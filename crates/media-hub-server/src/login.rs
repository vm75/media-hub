//! Password exchange for server-provisioned client identities. Passwords are
//! verified against stored hashes, and the database holds only session digests.
use crate::{
    api::{self, Error, Result},
    config,
    state::{Grant, Shared},
};
use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use media_hub_library::Library;
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ROUNDS: u32 = 600_000;
const WINDOW: Duration = Duration::from_secs(60);
type Digest32 = [u8; 32];

fn digest(token: &str) -> Digest32 {
    Sha256::digest(token.as_bytes()).into()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn decode<const N: usize>(value: &str) -> Option<[u8; N]> {
    if value.len() != N * 2 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; N];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}
fn iterations() -> NonZeroU32 {
    NonZeroU32::new(ROUNDS).unwrap()
}
fn valid_password(password: &str) -> bool {
    (12..=256).contains(&password.len())
}

#[derive(Clone)]
pub(crate) struct Password {
    salt: [u8; 16],
    hash: Digest32,
}
impl Password {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.split('$');
        if parts.next()? != "pbkdf2-sha256" || parts.next()? != "600000" {
            return None;
        }
        let result = Self {
            salt: decode(parts.next()?)?,
            hash: decode(parts.next()?)?,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(result)
    }
    pub(crate) fn verify(&self, password: &str) -> bool {
        pbkdf2::verify(
            PBKDF2_HMAC_SHA256,
            iterations(),
            &self.salt,
            password.as_bytes(),
            &self.hash,
        )
        .is_ok()
    }
}

pub fn hash_password(password: &str) -> std::result::Result<String, String> {
    if !valid_password(password) {
        return Err("Password must be 12–256 UTF-8 bytes".into());
    }
    hash_secret(password)
}
pub(crate) fn hash_secret(password: &str) -> std::result::Result<String, String> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| "Cannot generate password salt")?;
    let mut hash = [0; 32];
    pbkdf2::derive(
        PBKDF2_HMAC_SHA256,
        iterations(),
        &salt,
        password.as_bytes(),
        &mut hash,
    );
    Ok(format!(
        "pbkdf2-sha256${ROUNDS}${}${}",
        hex(&salt),
        hex(&hash)
    ))
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<Digest32, String>,
    attempts: Vec<Instant>,
    clients: HashMap<String, Vec<Instant>>,
    recovery_failures: Vec<Instant>,
    client_recovery_failures: HashMap<String, Vec<Instant>>,
}
pub struct Login {
    inner: Mutex<Inner>,
    capacity: Arc<tokio::sync::Semaphore>,
}
impl Login {
    pub fn new(sessions: Vec<(Digest32, String)>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                sessions: sessions.into_iter().collect(),
                ..Inner::default()
            }),
            capacity: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
    fn attempt(&self, client: &str, known: bool) -> Result<()> {
        let now = Instant::now();
        let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
        inner
            .attempts
            .retain(|when| now.duration_since(*when) < WINDOW);
        if inner.attempts.len() >= 30 {
            return Err(Error::busy());
        }
        inner.attempts.push(now);
        // Unknown names use the global limit; never grow a map from untrusted names.
        if known {
            let attempts = inner.clients.entry(client.to_owned()).or_default();
            attempts.retain(|when| now.duration_since(*when) < WINDOW);
            if attempts.len() >= 5 {
                return Err(Error::busy());
            }
            attempts.push(now);
        }
        Ok(())
    }
    async fn exchange(app: &Shared, client: Option<String>, password: String) -> Result<String> {
        if let Some(client) = client {
            let binding = app.password_binding(&client);
            app.login.attempt(&client, binding.is_some())?;
            let permit = app
                .login
                .capacity
                .clone()
                .try_acquire_owned()
                .map_err(|_| Error::busy())?;
            let known = if let Some(binding) = binding {
                let name = client.clone();
                app.store
                    .run(move |db| db.client_password(&name, &binding))
                    .await
                    .map_err(|_| Error::internal())?
            } else {
                None
            };
            // Verify a dummy hash for an unknown or unconfigured client.
            let hash = known.as_deref().and_then(Password::parse);
            let exists = hash.is_some();
            let hash = hash.unwrap_or(Password {
                salt: [0; 16],
                hash: [0; 32],
            });
            let valid = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                hash.verify(&password)
            })
            .await
            .map_err(|_| Error::internal())?;
            if !exists || !valid {
                return Err(Error::unauthorized());
            }
            let binding = binding.ok_or_else(Error::unauthorized)?;
            // Check the exact salted hash again on the serialized writer before
            // issuing a session. A concurrent reset must not admit an old password.
            let state = app.clone();
            return app
                .store
                .run(move |db| {
                    let current = db.client_password(&client, &binding)?;
                    Ok::<_, rusqlite::Error>(if current == known {
                        state.login.issue(db, client)
                    } else {
                        Err(Error::unauthorized())
                    })
                })
                .await
                .map_err(|_| Error::internal())?;
        }
        app.login.attempt("", false)?;
        let permit = app
            .login
            .capacity
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::busy())?;
        let candidates: Vec<(String, [u8; 32])> = app.client_password_bindings();
        let stored = app
            .store
            .run(move |db| {
                let mut entries = Vec::new();
                for (name, binding) in candidates {
                    if let Some(raw) = db.client_password(&name, &binding)? {
                        entries.push((name, binding, raw));
                    }
                }
                Ok::<_, rusqlite::Error>(entries)
            })
            .await
            .map_err(|_| Error::internal())?;
        let matched = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if stored.is_empty() {
                let dummy = Password {
                    salt: [0; 16],
                    hash: [0; 32],
                };
                let _ = dummy.verify(&password);
                return Vec::new();
            }
            stored
                .into_iter()
                .filter(|(_, _, raw)| {
                    Password::parse(raw).is_some_and(|parsed| parsed.verify(&password))
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|_| Error::internal())?;
        if matched.len() != 1 {
            return Err(Error::unauthorized());
        }
        let (client, binding, known) = matched.into_iter().next().unwrap();
        let state = app.clone();
        app.store
            .run(move |db| {
                let current = db.client_password(&client, &binding)?;
                Ok::<_, rusqlite::Error>(if current.as_deref() == Some(known.as_str()) {
                    state.login.issue(db, client)
                } else {
                    Err(Error::unauthorized())
                })
            })
            .await
            .map_err(|_| Error::internal())?
    }

    fn issue(&self, db: &Library, client: String) -> Result<String> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::internal())?;
        let token = hex(&bytes);
        let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
        if inner.sessions.len() >= 512
            || inner
                .sessions
                .values()
                .filter(|name| **name == client)
                .count()
                >= 32
        {
            return Err(Error::busy());
        }
        let key = digest(&token);
        db.save_client_session(&key, &client)
            .map_err(|_| Error::internal())?;
        inner.sessions.insert(key, client);
        Ok(token)
    }
    fn revoke_client(&self, client: &str) {
        // A successful password reset invalidates all password sessions for
        // this client, even if the initiating HTTP request is disconnected.
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.sessions.retain(|_, name| name != client);
    }
    pub fn client(&self, token: &str) -> Option<(String, Digest32)> {
        let key = digest(token);
        let inner = self.inner.lock().ok()?;
        Some((inner.sessions.get(&key)?.clone(), key))
    }
    pub fn valid(&self, key: &Digest32) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.sessions.contains_key(key))
    }
    fn revoke(&self, db: &Library, key: &Digest32) -> rusqlite::Result<bool> {
        let revoked = db.remove_client_session(key)?;
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.sessions.remove(key);
        Ok(revoked)
    }
    pub(crate) fn verify_client_recovery_token(
        &self,
        app: &crate::state::App,
        client: &str,
        token: &str,
    ) -> Result<()> {
        let now = Instant::now();
        {
            let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
            inner
                .recovery_failures
                .retain(|when| now.duration_since(*when) < WINDOW);
            if inner.recovery_failures.len() >= 20 {
                return Err(Error::busy());
            }
            if let Some(list) = inner.client_recovery_failures.get_mut(client) {
                list.retain(|when| now.duration_since(*when) < WINDOW);
                if list.len() >= 5 {
                    return Err(Error::busy());
                }
            }
        }
        if app.verify_client_token(client, token.trim()) {
            return Ok(());
        }
        let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
        let now = Instant::now();
        inner.recovery_failures.push(now);
        inner
            .client_recovery_failures
            .entry(client.to_owned())
            .or_default()
            .push(now);
        Err(Error::invalid_token())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    #[serde(default)]
    client: Option<String>,
    password: String,
    browser_grant: Option<String>,
}

pub(crate) const BROWSER_GRANT_HEADER: &str = "x-browser-grant";
const BROWSER_COOKIE_AGE: u32 = 400 * 24 * 3600;

fn valid_browser_grant(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
}

pub(crate) fn browser_grant(headers: &HeaderMap) -> Result<Option<&str>> {
    let Some(id) = headers.get(BROWSER_GRANT_HEADER) else {
        return Ok(None);
    };
    let id = id
        .to_str()
        .ok()
        .filter(|id| valid_browser_grant(id))
        .ok_or_else(Error::unauthorized)?;
    if headers.get_all(BROWSER_GRANT_HEADER).iter().count() != 1 {
        return Err(Error::unauthorized());
    }
    check_origin(headers)?;
    Ok(Some(id))
}

pub(crate) fn browser_token<'a>(headers: &'a HeaderMap, id: &str) -> Result<&'a str> {
    let name = format!("media_hub_session_{id}");
    let mut tokens = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter_map(|(key, value)| (key == name).then_some(value));
    let token = tokens
        .next()
        .filter(|token| config::valid_token(token))
        .ok_or_else(Error::unauthorized)?;
    if tokens.next().is_some() {
        return Err(Error::unauthorized());
    }
    Ok(token)
}

fn session_cookie(headers: &HeaderMap, id: &str, token: &str) -> Result<HeaderValue> {
    let loopback = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .is_some_and(|host| matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]"));
    let secure = if loopback { "" } else { "; Secure" };
    let age = if token.is_empty() {
        0
    } else {
        BROWSER_COOKIE_AGE
    };
    HeaderValue::from_str(&format!("media_hub_session_{id}={token}; Path=/api/v1; HttpOnly; SameSite=Strict; Max-Age={age}{secure}"))
        .map_err(|_| Error::internal())
}

pub(crate) fn renew_browser_cookie(headers: &HeaderMap, response: &mut Response) -> Result<()> {
    if !headers.contains_key(header::AUTHORIZATION) {
        if let Some(id) = browser_grant(headers)? {
            let token = browser_token(headers, id)?;
            response
                .headers_mut()
                .append(header::SET_COOKIE, session_cookie(headers, id, token)?);
        }
    }
    Ok(())
}

pub(crate) fn check_origin(headers: &HeaderMap) -> Result<()> {
    // A browser login is same-origin; native clients send no Origin and enforce HTTPS.
    if let Some(origin) = headers.get(header::ORIGIN) {
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.parse::<axum::http::uri::Authority>().ok())
            .ok_or_else(Error::forbidden)?;
        let origin = origin.to_str().map_err(|_| Error::forbidden())?;
        let local = matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]");
        if !origin.eq_ignore_ascii_case(&format!("https://{host}"))
            && !(local && origin.eq_ignore_ascii_case(&format!("http://{host}")))
        {
            return Err(Error::forbidden());
        }
    }
    Ok(())
}

pub async fn login(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<LoginRequest>,
) -> Result<Response> {
    check_origin(&headers)?;
    if input
        .browser_grant
        .as_ref()
        .is_some_and(|id| !valid_browser_grant(id) || !headers.contains_key(header::ORIGIN))
    {
        return Err(Error::forbidden());
    }
    let client = input
        .client
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    if client.as_deref().is_some_and(|c| !config::valid_id(c)) || !valid_password(&input.password) {
        return Err(Error::unauthorized());
    }
    let token = Login::exchange(&app, client, input.password).await?;
    if let Some(id) = input.browser_grant {
        let mut response = Json(json!({"connected":true})).into_response();
        response
            .headers_mut()
            .append(header::SET_COOKIE, session_cookie(&headers, &id, &token)?);
        Ok(response)
    } else {
        Ok(Json(json!({"token":token})).into_response())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordRequest {
    password: String,
    token: String,
}

/// Only an authenticated original provisioned token authorizes credential resets.
pub(crate) fn verify_recovery_grant(grant: &Grant) -> Result<()> {
    if grant.session_key.is_some() {
        return Err(Error::forbidden());
    }
    Ok(())
}

pub async fn password_status(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let binding = app
        .password_binding(&grant.client)
        .ok_or_else(Error::unauthorized)?;
    let client = grant.client;
    let configured = app
        .store
        .run(move |db| db.client_password(&client, &binding))
        .await
        .map_err(|_| Error::internal())?
        .is_some();
    Ok(Json(json!({"configured": configured, "can_reset": true})))
}

pub async fn set_password(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<PasswordRequest>,
) -> Result<Json<Value>> {
    check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    app.login
        .verify_client_recovery_token(&app, &grant.client, &input.token)?;
    if !valid_password(&input.password) {
        return Err(Error::invalid());
    }
    let binding = app
        .password_binding(&grant.client)
        .ok_or_else(Error::unauthorized)?;
    let permit = app
        .login
        .capacity
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let hash = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password(&input.password)
    })
    .await
    .map_err(|_| Error::internal())?
    .map_err(|_| Error::internal())?;
    let state = app.clone();
    let client = grant.client;
    app.store
        .run(move |db| {
            db.set_client_password(&client, &binding, &hash)?;
            state.login.revoke_client(&client);
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(json!({"configured":true,"can_reset":true})))
}

pub async fn logout(State(app): State<Shared>, headers: HeaderMap) -> Result<Response> {
    let browser_id = if headers.contains_key(header::AUTHORIZATION) {
        None
    } else {
        browser_grant(&headers)?
    };
    let grant = match api::auth(&app, &headers).await {
        Ok(grant) => grant,
        Err(error) => {
            let mut response = error.into_response();
            if response.status() == axum::http::StatusCode::UNAUTHORIZED {
                if let Some(id) = browser_id {
                    response
                        .headers_mut()
                        .append(header::SET_COOKIE, session_cookie(&headers, id, "")?);
                }
            }
            return Ok(response);
        }
    };
    app.parental.revoke_scope(&grant);
    let revoked = if let Some(key) = grant.session_key {
        let state = app.clone();
        app.store
            .run(move |db| state.login.revoke(db, &key))
            .await
            .map_err(|_| Error::internal())?
    } else {
        false
    };
    let mut response = Json(json!({"revoked":revoked})).into_response();
    if let Some(id) = browser_id {
        response
            .headers_mut()
            .append(header::SET_COOKIE, session_cookie(&headers, id, "")?);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_hash_roundtrip() {
        let raw = hash_password("example-password").unwrap();
        let password = Password::parse(&raw).unwrap();
        assert!(password.verify("example-password"));
        assert!(!password.verify("another-password"));
        assert!(!raw.contains("example-password"));
        assert!(Password::parse("invalid").is_none());
    }
}
