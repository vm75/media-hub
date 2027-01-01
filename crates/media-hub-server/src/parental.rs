//! Global parental PIN. Unlock credentials are short opaque, process-local
//! grants bound to a single authenticated client/profile, never persisted.
use crate::{
    api::{self, Error, Result},
    login::{self, Password},
    state::{Grant, Shared},
};
use axum::{
    extract::State,
    http::{header, HeaderMap},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Key = [u8; 32];
#[derive(Clone, PartialEq, Eq)]
struct Scope {
    client: String,
    profile: i64,
    session: Option<Key>,
}
impl Scope {
    fn of(grant: &Grant) -> Self {
        Self {
            client: grant.client.clone(),
            profile: grant.profile,
            session: grant.session_key,
        }
    }
}
#[derive(Default)]
struct Inner {
    unlocks: HashMap<Key, Scope>,
    attempts: Vec<Instant>,
    clients: HashMap<String, Vec<Instant>>,
}
pub struct Parental {
    inner: Mutex<Inner>,
    capacity: Arc<tokio::sync::Semaphore>,
}
impl Parental {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            capacity: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
    fn attempt(&self, client: &str) -> Result<()> {
        let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
        let now = Instant::now();
        inner
            .attempts
            .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if inner.attempts.len() >= 20 {
            return Err(Error::busy());
        }
        inner.attempts.push(now);
        let attempts = inner.clients.entry(client.to_owned()).or_default();
        attempts.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if attempts.len() >= 5 {
            return Err(Error::busy());
        }
        attempts.push(now);
        Ok(())
    }
    fn issue(&self, grant: &Grant) -> Result<String> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::internal())?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let scope = Scope::of(grant);
        let mut inner = self.inner.lock().map_err(|_| Error::internal())?;
        inner.unlocks.retain(|_, s| s != &scope);
        if inner.unlocks.len() >= 512 {
            return Err(Error::busy());
        }
        inner.unlocks.insert(digest(&token), scope);
        Ok(token)
    }
    pub fn authorize(&self, grant: &Grant, token: &str) -> Option<Key> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let key = digest(token);
        self.inner
            .lock()
            .ok()?
            .unlocks
            .get(&key)
            .filter(|s| *s == &Scope::of(grant))
            .map(|_| key)
    }
    pub fn current(&self, grant: &Grant) -> bool {
        grant.adult_session.as_ref().is_some_and(|key| {
            self.inner
                .lock()
                .is_ok_and(|inner| inner.unlocks.get(key) == Some(&Scope::of(grant)))
        })
    }
    pub fn revoke_scope(&self, grant: &Grant) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unlocks
            .retain(|_, s| s != &Scope::of(grant));
    }
    fn revoke_all(&self) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unlocks
            .clear();
    }
}
fn digest(token: &str) -> Key {
    Sha256::digest(token.as_bytes()).into()
}
fn valid_pin(pin: &str) -> bool {
    pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit())
}
async fn verify(app: &Shared, grant: &Grant, secret: String, raw: Option<String>) -> Result<()> {
    app.parental.attempt(&grant.client)?;
    let permit = app
        .parental
        .capacity
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let password = raw
        .as_deref()
        .and_then(Password::parse)
        .ok_or_else(Error::forbidden)?;
    let valid = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        password.verify(&secret)
    })
    .await
    .map_err(|_| Error::internal())?;
    if valid {
        Ok(())
    } else {
        Err(Error::forbidden())
    }
}
pub async fn status(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let configured = app
        .reads
        .run(|db| db.parental_pin())
        .await
        .map_err(|_| Error::internal())?
        .is_some();
    Ok(Json(
        json!({"configured":configured,"unlocked":app.parental.current(&grant),"can_reset":true}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPin {
    pin: String,
    token: String,
}
pub async fn set_pin(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<SetPin>,
) -> Result<Json<Value>> {
    login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    app.login
        .verify_client_recovery_token(&app, &grant.client, &input.token)?;
    if !valid_pin(&input.pin) {
        return Err(Error::invalid());
    }
    let old = app
        .store
        .run(|db| db.parental_pin())
        .await
        .map_err(|_| Error::internal())?;
    let permit = app
        .parental
        .capacity
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let hash = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        login::hash_secret(&input.pin)
    })
    .await
    .map_err(|_| Error::internal())?
    .map_err(|_| Error::internal())?;
    let state = app.clone();
    let changed = app
        .store
        .run(move |db| {
            if db.parental_pin()? != old {
                return Ok::<_, rusqlite::Error>(false);
            }
            db.set_parental_pin(&hash)?;
            state.parental.revoke_all();
            Ok(true)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !changed {
        return Err(Error::conflict());
    }
    crate::sessions::close_revoked(&app).await;
    for account in app.portals.keys() {
        app.events.publish(account.clone(), None, "parental");
    }
    Ok(Json(
        json!({"configured":true,"unlocked":false,"can_reset":true}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unlock {
    pin: String,
}
pub async fn unlock(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Unlock>,
) -> Result<impl IntoResponse> {
    login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    if !valid_pin(&input.pin) {
        return Err(Error::invalid());
    }
    let old = app
        .store
        .run(|db| db.parental_pin())
        .await
        .map_err(|_| Error::internal())?;
    verify(&app, &grant, input.pin, old.clone()).await?;
    let state = app.clone();
    let token = app
        .store
        .run(move |db| {
            Ok::<_, rusqlite::Error>(
                if db.parental_pin()? == old && state.session_current(&grant) {
                    state.parental.issue(&grant)
                } else {
                    Err(Error::forbidden())
                },
            )
        })
        .await
        .map_err(|_| Error::internal())??;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"session":token})),
    ))
}
pub async fn lock(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    app.parental.revoke_scope(&grant);
    crate::sessions::close_revoked(&app).await;
    Ok(Json(json!({"unlocked":false})))
}
