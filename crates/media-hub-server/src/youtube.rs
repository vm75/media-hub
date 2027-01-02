//! Official Google OAuth and YouTube Data API. No stream extraction.
use crate::{
    api::{self, Error, Result},
    state::Shared,
};
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Url};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

const SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
const MAX_RESPONSE: usize = 2 * 1024 * 1024;

struct Settings {
    id: String,
    secret: String,
    key: LessSafeKey,
    path: PathBuf,
}
struct Pending {
    device_code: String,
    user_code: String,
    url: String,
    until: Instant,
    next_poll: Instant,
    interval: Duration,
}
struct Access {
    token: String,
    until: Instant,
}
#[derive(Default)]
struct Account {
    refresh: Option<String>,
    access: Option<Access>,
    pending: Option<Pending>,
    reauthorization_required: bool,
}

pub struct Youtube {
    http: Client,
    config: Option<Settings>,
    profiles: Mutex<HashMap<i64, Arc<ProfileYoutube>>>,
}

#[derive(Default)]
struct ProfileYoutube {
    account: Mutex<Account>,
    cache: Mutex<HashMap<String, (Instant, Value)>>,
    feed: Mutex<Option<(Instant, Value)>>,
    requests: crate::scheduler::Flights<(String, String), Value>,
}

fn credential_path(config: &Settings, profile: i64) -> PathBuf {
    config.path.with_extension(format!("profile-{profile}.enc"))
}
fn credential_aad(profile: i64) -> String {
    format!("media-hub-youtube-profile-v2:{profile}")
}

fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::internal())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
fn key_from_hex(value: &str) -> std::result::Result<LessSafeKey, String> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid YouTube encryption key".into());
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid YouTube encryption key")?;
    }
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| "Invalid YouTube encryption key")?,
    ))
}
fn seal(key: &LessSafeKey, profile: i64, token: &str) -> std::result::Result<Vec<u8>, String> {
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).map_err(|_| "Cannot generate nonce")?;
    let mut data = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(credential_aad(profile).as_bytes()),
        &mut data,
    )
    .map_err(|_| "Cannot encrypt YouTube credentials")?;
    let mut out = nonce.to_vec();
    out.extend(data);
    Ok(out)
}
fn unseal(key: &LessSafeKey, profile: i64, data: Vec<u8>) -> std::result::Result<String, String> {
    if data.len() < 28 || data.len() > 16384 {
        return Err("Invalid encrypted credentials".into());
    }
    let nonce: [u8; 12] = data[..12].try_into().map_err(|_| "Invalid nonce")?;
    let open = |aad: &str| {
        let mut ciphertext = data[12..].to_vec();
        let token = key.open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad.as_bytes()),
            &mut ciphertext,
        )?;
        Ok::<_, ring::error::Unspecified>(token.to_vec())
    };
    // The rebrand changed the authenticated label for existing profile credentials.
    let token = open(&credential_aad(profile))
        .or_else(|_| open(&format!("iptv-youtube-profile-v2:{profile}")))
        .map_err(|_| "Cannot decrypt YouTube credentials")?;
    String::from_utf8(token).map_err(|_| "Invalid YouTube credentials".into())
}
fn load_account(config: &Settings, profile: i64) -> std::result::Result<Account, String> {
    let path = credential_path(config, profile);
    let file = match fs::symlink_metadata(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Account::default()),
        Err(_) => return Err("Cannot inspect YouTube credentials".into()),
    };
    if !file.is_file() || file.len() > 16384 {
        return Err("Invalid YouTube credential file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.permissions().mode() & 0o077 != 0 {
            return Err("YouTube credentials must be owner-only".into());
        }
    }
    let data = fs::read(&path).map_err(|_| "Cannot read YouTube credentials")?;
    match unseal(&config.key, profile, data) {
        Ok(refresh) => Ok(Account {
            refresh: Some(refresh),
            ..Account::default()
        }),
        Err(error) => {
            eprintln!("YouTube profile {profile}: {error}; authorization required");
            Ok(Account {
                reauthorization_required: true,
                ..Account::default()
            })
        }
    }
}
fn save_token(config: &Settings, profile: i64, token: &str) -> Result<()> {
    let path = credential_path(config, profile);
    let bytes = seal(&config.key, profile, token).map_err(|_| Error::internal())?;
    let temp = path.with_extension(format!("tmp-{}", random()?));
    let result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(Error::internal());
    }
    Ok(())
}
fn valid_video(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn valid_channel(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Youtube {
    pub fn new(database: &FsPath) -> std::result::Result<Self, String> {
        let config = match std::env::var("MEDIA_HUB_YOUTUBE_CLIENT_ID") {
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err("Invalid YouTube configuration".into()),
            Ok(id) => {
                let env = |name: &str| std::env::var(name).map_err(|_| format!("Missing {name}"));
                if database.as_os_str() == ":memory:" {
                    return Err("YouTube requires a persistent database".into());
                }
                let secret = env("MEDIA_HUB_YOUTUBE_CLIENT_SECRET")?;
                if id.is_empty() || secret.is_empty() {
                    return Err("Invalid YouTube configuration".into());
                }
                Some(Settings {
                    id,
                    secret,
                    key: key_from_hex(&env("MEDIA_HUB_YOUTUBE_TOKEN_KEY")?)?,
                    path: database.with_extension("youtube-device.enc"),
                })
            }
        };
        Self::from_settings(config)
    }

    #[cfg(test)]
    pub(crate) fn disabled() -> std::result::Result<Self, String> {
        Self::from_settings(None)
    }

    fn from_settings(config: Option<Settings>) -> std::result::Result<Self, String> {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| "Cannot initialize YouTube HTTP client")?;
        Ok(Self {
            http,
            config,
            profiles: Mutex::new(HashMap::new()),
        })
    }
    pub fn is_configured(&self) -> bool {
        self.config.is_some()
    }
    fn configured(&self) -> Result<&Settings> {
        self.config.as_ref().ok_or_else(Error::forbidden)
    }
    async fn profile(&self, profile: i64) -> Result<Arc<ProfileYoutube>> {
        let mut profiles = self.profiles.lock().await;
        if let Some(state) = profiles.get(&profile) {
            return Ok(state.clone());
        }
        // Never import a server-wide refresh token into an arbitrary profile.
        let account = self
            .config
            .as_ref()
            .map(|config| load_account(config, profile))
            .transpose()
            .map_err(|error| {
                eprintln!("YouTube profile {profile}: {error}");
                Error::internal()
            })?
            .unwrap_or_default();
        let state = Arc::new(ProfileYoutube {
            account: Mutex::new(account),
            ..Default::default()
        });
        profiles.insert(profile, state.clone());
        Ok(state)
    }
    async fn access(
        &self,
        account: &mut Account,
        config: &Settings,
        profile: i64,
    ) -> Result<String> {
        if let Some(access) = &account.access {
            if access.until > Instant::now() {
                return Ok(access.token.clone());
            }
        }
        let refresh = account.refresh.as_deref().ok_or_else(Error::forbidden)?;
        let response = self
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("client_id", config.id.as_str()),
                ("client_secret", config.secret.as_str()),
                ("refresh_token", refresh),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .map_err(|_| Error::portal())?;
        let status = response.status();
        let value = read_json(response).await?;
        if !status.is_success() {
            if value["error"] == "invalid_grant" {
                eprintln!("YouTube profile {profile}: Google rejected the saved authorization (invalid_grant); authorization required");
                account.refresh = None;
                account.access = None;
                account.reauthorization_required = true;
            }
            return Err(Error::portal());
        }
        if let Some(rotated) = value["refresh_token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 8192 && *s != refresh)
        {
            if save_token(config, profile, rotated).is_ok() {
                account.refresh = Some(rotated.into());
            } else {
                eprintln!("YouTube profile {profile}: failed to save rotated refresh token");
            }
        }
        let token = access_from(&value)?;
        let result = token.token.clone();
        account.access = Some(token);
        Ok(result)
    }
}
async fn response_json(response: reqwest::Response) -> Result<Value> {
    if !response.status().is_success() {
        return Err(Error::portal());
    }
    read_json(response).await
}
async fn read_json(mut response: reqwest::Response) -> Result<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::portal())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(Error::portal());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::portal())
}
fn access_from(value: &Value) -> Result<Access> {
    let token = value["access_token"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 8192)
        .ok_or_else(Error::portal)?;
    let seconds = value["expires_in"].as_u64().unwrap_or(0).min(3600);
    if seconds < 60 {
        return Err(Error::portal());
    }
    Ok(Access {
        token: token.into(),
        until: Instant::now() + Duration::from_secs(seconds - 30),
    })
}
fn device_status(p: &Pending) -> Value {
    json!({"url":p.url,"user_code":p.user_code,"expires_seconds":p.until.saturating_duration_since(Instant::now()).as_secs()})
}
pub async fn status(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let state = app.youtube.profile(grant.profile).await?;
    let account = state.account.lock().await;
    Ok(Json(
        json!({"configured":app.youtube.config.is_some(),"connected":account.refresh.is_some(),
        "can_manage":app.youtube.config.is_some(),"pending":account.pending.as_ref().is_some_and(|p| p.until > Instant::now()),
        "reauthorization_required":account.reauthorization_required}),
    ))
}
fn google_error_code(value: &Value) -> &'static str {
    match value["error"].as_str() {
        Some("invalid_client") => "invalid_client",
        Some("unauthorized_client") => "unauthorized_client",
        Some("invalid_scope") => "invalid_scope",
        Some("invalid_request") => "invalid_request",
        Some("access_denied") => "access_denied",
        Some("expired_token") => "expired_token",
        Some("rate_limit_exceeded") => "rate_limit_exceeded",
        Some("admin_policy_enforced") => "admin_policy_enforced",
        _ => "unknown_error",
    }
}

pub async fn connect(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let config = app.youtube.configured()?;
    let profile = grant.profile;
    let state = app.youtube.profile(profile).await?;
    let mut account = state.account.lock().await;
    if account.refresh.is_some() {
        return Err(Error::conflict());
    }
    if let Some(p) = account
        .pending
        .as_ref()
        .filter(|p| p.until > Instant::now())
    {
        return Ok(Json(device_status(p)));
    }
    let response = app
        .youtube
        .http
        .post("https://oauth2.googleapis.com/device/code")
        .form(&[("client_id", config.id.as_str()), ("scope", SCOPE)])
        .send()
        .await
        .map_err(|e| {
            eprintln!(
                "YouTube device authorization: Google request failed (timeout={}, connect={})",
                e.is_timeout(),
                e.is_connect()
            );
            Error::portal()
        })?;
    let status = response.status();
    let value = read_json(response).await.map_err(|e| {
        eprintln!(
            "YouTube device authorization: Google returned unreadable response (HTTP {status})"
        );
        e
    })?;
    if !status.is_success() {
        // Log only known error codes, never response bodies, tokens, or device codes.
        let code = google_error_code(&value);
        eprintln!("YouTube device authorization: Google HTTP {status}, error={code}");
        return Err(Error::portal());
    }
    let field = |key: &str| -> Result<String> {
        value[key]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            .map(str::to_owned)
            .ok_or_else(|| {
                eprintln!("YouTube device authorization: missing or invalid {key}");
                Error::portal()
            })
    };
    let url = if value["verification_url"].is_string() {
        field("verification_url")?
    } else {
        field("verification_uri")?
    };
    if !Url::parse(&url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "google.com" || h.ends_with(".google.com"))
            && u.username().is_empty()
            && u.password().is_none()
    }) {
        eprintln!("YouTube device authorization: rejected verification URL");
        return Err(Error::portal());
    }
    let now = Instant::now();
    let interval = Duration::from_secs(value["interval"].as_u64().unwrap_or(5).clamp(1, 3600));
    let expires = value["expires_in"]
        .as_u64()
        .filter(|n| *n > 0 && *n <= 86400)
        .ok_or_else(|| {
            eprintln!("YouTube device authorization: invalid expires_in");
            Error::portal()
        })?;
    let p = Pending {
        device_code: field("device_code")?,
        user_code: field("user_code")?,
        url,
        until: now + Duration::from_secs(expires),
        next_poll: now + interval,
        interval,
    };
    let result = device_status(&p);
    account.pending = Some(p);
    Ok(Json(result))
}
async fn poll(app: &Shared, profile: i64) -> Result<()> {
    let config = app.youtube.configured()?;
    let state = app.youtube.profile(profile).await?;
    let mut account = state.account.lock().await;
    let Some(p) = account.pending.as_mut() else {
        return Ok(());
    };
    let now = Instant::now();
    if now >= p.until {
        account.pending = None;
        return Ok(());
    }
    if now < p.next_poll {
        return Ok(());
    }
    p.next_poll = now + p.interval;
    let response = match app
        .youtube
        .http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", config.id.as_str()),
            ("client_secret", config.secret.as_str()),
            ("device_code", p.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            p.interval = (p.interval * 2).min(Duration::from_secs(300));
            p.next_poll = Instant::now() + p.interval;
            return Err(Error::portal());
        }
    };
    let status = response.status();
    let success = status.is_success();
    let transient = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
    let value = read_json(response).await?;
    if !success {
        match value["error"].as_str() {
            Some("authorization_pending") => (),
            Some("slow_down") => {
                p.interval += Duration::from_secs(5);
                p.next_poll = Instant::now() + p.interval;
            }
            _ if transient => {
                p.interval = (p.interval * 2).min(Duration::from_secs(300));
                p.next_poll = Instant::now() + p.interval;
            }
            _ => {
                eprintln!(
                    "YouTube token polling: Google HTTP {status}, error={}",
                    google_error_code(&value)
                );
                account.pending = None;
            }
        }
        return Ok(());
    }
    account.pending = None;
    if !value["scope"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .any(|s| s == SCOPE)
    {
        eprintln!("YouTube token polling: authorized scope mismatch");
        return Err(Error::forbidden());
    }
    let refresh = value["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 8192)
        .ok_or_else(|| {
            eprintln!("YouTube token polling: missing refresh_token");
            Error::portal()
        })?;
    let access = access_from(&value)?;
    save_token(config, profile, refresh)?;
    let _ = app
        .store
        .run(move |db| db.set_preference(profile, FEED_KEY, ""))
        .await;
    state.cache.lock().await.clear();
    *state.feed.lock().await = None;
    account.refresh = Some(refresh.into());
    account.access = Some(access);
    account.reauthorization_required = false;
    for account in app.portals.keys() {
        app.events
            .publish(account.clone(), Some(profile), "youtube");
    }
    Ok(())
}
pub async fn maintain(app: Shared) {
    if app.youtube.config.is_none() {
        return;
    }
    // Load credentials for configured, accessible profiles before any client opens YouTube.
    for profile in app.youtube_profile_ids().await {
        let _ = app.youtube.profile(profile).await;
    }
    let mut shutdown = app.shutdown.subscribe();
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    let mut refresh = tokio::time::interval(Duration::from_secs(900));
    let mut feed_task: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let profiles: Vec<_> = app.youtube.profiles.lock().await.keys().copied().collect();
                use futures_util::{stream, StreamExt};
                let shared = app.clone();
                stream::iter(profiles).for_each_concurrent(4, |profile| {
                    let app = shared.clone();
                    async move { let _ = poll(&app, profile).await; }
                }).await;
            }
            _ = refresh.tick() => {
                if feed_task.as_ref().is_none_or(|task| task.is_finished()) {
                    let app = app.clone();
                    feed_task = Some(tokio::spawn(async move {
                        use futures_util::{stream, StreamExt};
                        let profiles: Vec<_> = app.youtube.profiles.lock().await.keys().copied().collect();
                        stream::iter(profiles).for_each_concurrent(2, |profile| {
                            let app = app.clone();
                            async move { let _ = refresh_feed(&app, profile, false).await; }
                        }).await;
                    }));
                }
            }
            _ = shutdown.changed() => { if *shutdown.borrow() { break; } }
        }
    }
    if let Some(task) = feed_task {
        task.abort();
        let _ = task.await;
    }
}
pub async fn disconnect(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let config = app.youtube.configured()?;
    let profile = grant.profile;
    let state = app.youtube.profile(profile).await?;
    let mut account = state.account.lock().await;
    // Local disconnect only. Revoking a Google grant can invalidate another
    // profile using the same Google account and OAuth application.
    let revoked = false;
    match fs::remove_file(credential_path(config, profile)) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(Error::internal()),
    }
    *account = Account::default();
    let _ = app
        .store
        .run(move |db| db.set_preference(profile, FEED_KEY, ""))
        .await;
    state.cache.lock().await.clear();
    *state.feed.lock().await = None;
    app.events.publish(grant.account, Some(profile), "youtube");
    Ok(Json(json!({"connected":false,"revoked":revoked})))
}
#[derive(Deserialize)]
pub struct Browse {
    #[serde(default)]
    force: bool,
    playlist: Option<String>,
    channel: Option<String>,
    q: Option<String>,
    page: Option<String>,
    favorites_only: Option<bool>,
}
fn page_params<'a>(query: &'a Browse, part: &'static str) -> Result<Vec<(&'static str, &'a str)>> {
    let mut pairs = vec![("part", part), ("maxResults", "25")];
    if let Some(page) = query.page.as_deref() {
        if page.is_empty() || page.len() > 512 || page.chars().any(char::is_control) {
            return Err(Error::invalid());
        }
        pairs.push(("pageToken", page));
    }
    Ok(pairs)
}
async fn data(
    app: &Shared,
    headers: &HeaderMap,
    resource: &str,
    params: &[(&str, &str)],
    force: bool,
) -> Result<Value> {
    let grant = api::auth(app, headers).await?;
    let profile = grant.profile;
    let config = app.youtube.configured()?;
    let state = app.youtube.profile(profile).await?;
    let key = format!("{resource}:{params:?}");
    let identity = account_identity(&*state.account.lock().await)?;
    state
        .requests
        .run((identity.clone(), key.clone()), async {
            let token = {
                let mut account = state.account.lock().await;
                if account_identity(&account)? != identity {
                    return Err(Error::forbidden());
                }
                if let Some((until, value)) = state.cache.lock().await.get(&key) {
                    if !force && *until > Instant::now() {
                        return Ok(value.clone());
                    }
                }
                app.youtube.access(&mut account, config, profile).await?
            };
            let response = app
                .youtube
                .http
                .get(format!("https://www.googleapis.com/youtube/v3/{resource}"))
                .bearer_auth(&token)
                .query(params)
                .send()
                .await
                .map_err(|_| Error::portal())?;
            if response.status() == StatusCode::UNAUTHORIZED {
                let mut account = state.account.lock().await;
                if account
                    .access
                    .as_ref()
                    .is_some_and(|access| access.token == token)
                {
                    account.access = None;
                }
            }
            let value = response_json(response).await?;
            let account = state.account.lock().await;
            if account_identity(&account)? != identity {
                return Err(Error::forbidden());
            }
            let mut cache = state.cache.lock().await;
            cache.retain(|_, (until, _)| *until > Instant::now());
            if cache.len() >= 256 {
                if let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (until, _))| *until)
                    .map(|(key, _)| key.clone())
                {
                    cache.remove(&oldest);
                }
            }
            cache.insert(
                key,
                (Instant::now() + Duration::from_secs(900), value.clone()),
            );
            Ok(value)
        })
        .await
}
async fn fetch_data(
    http: &Client,
    token: &str,
    resource: &str,
    params: &[(&str, &str)],
) -> Result<Value> {
    response_json(
        http.get(format!("https://www.googleapis.com/youtube/v3/{resource}"))
            .bearer_auth(token)
            .query(params)
            .send()
            .await
            .map_err(|_| Error::portal())?,
    )
    .await
}
fn read_watch_times(raw: Option<String>) -> HashMap<String, u64> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn library_ids(ids: &HashSet<String>, times: &HashMap<String, u64>, history: bool) -> Vec<String> {
    let mut rows: Vec<_> = ids
        .iter()
        .filter(|id| {
            if history {
                valid_video(id)
            } else {
                valid_channel(id)
            }
        })
        .cloned()
        .collect();
    rows.sort_by(|a, b| times.get(b).cmp(&times.get(a)).then_with(|| a.cmp(b)));
    rows
}
fn video_row(row: &Value) -> Option<Value> {
    let s = &row["snippet"];
    let id = row["id"]["videoId"]
        .as_str()
        .or_else(|| s["resourceId"]["videoId"].as_str())
        .or_else(|| row["id"].as_str())
        .filter(|s| valid_video(s))?;
    if s["title"] == "Private video" || s["title"] == "Deleted video" {
        return None;
    }
    Some(
        json!({"id":id,"title":text(s,"title"),"channel":s["videoOwnerChannelTitle"].as_str().unwrap_or_else(||s["channelTitle"].as_str().unwrap_or("")),"channel_id":s["videoOwnerChannelId"].as_str().or_else(||s["channelId"].as_str()).filter(|id|valid_channel(id)),"published":row["contentDetails"]["videoPublishedAt"].as_str().unwrap_or_else(|| s["publishedAt"].as_str().unwrap_or("")),"artwork":thumbnail(s)}),
    )
}
const FEED_KEY: &str = "youtube.feed.v1";

fn account_identity(account: &Account) -> Result<String> {
    let token = account.refresh.as_ref().ok_or_else(Error::forbidden)?;
    Ok(URL_SAFE_NO_PAD.encode(ring::digest::digest(
        &ring::digest::SHA256,
        token.as_bytes(),
    )))
}

// Keep subscription metadata private and bind it to the exact authorization.
fn encode_feed(
    key: &LessSafeKey,
    profile: i64,
    identity: &str,
    until: u64,
    value: &Value,
) -> Option<String> {
    let mut bytes = serde_json::to_vec(&(until, value)).ok()?;
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).ok()?;
    let aad = format!("{FEED_KEY}:{profile}:{identity}");
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad.as_bytes()),
        &mut bytes,
    )
    .ok()?;
    Some(URL_SAFE_NO_PAD.encode([nonce.as_slice(), &bytes].concat()))
}

fn decode_feed(
    key: &LessSafeKey,
    profile: i64,
    identity: &str,
    encoded: &str,
    now: u64,
) -> Option<(Instant, Value)> {
    let mut bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let nonce = bytes.get(..12)?.try_into().ok()?;
    let aad = format!("{FEED_KEY}:{profile}:{identity}");
    let raw = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(aad.as_bytes()),
            &mut bytes[12..],
        )
        .ok()?;
    let (until, value): (u64, Value) = serde_json::from_slice(raw).ok()?;
    let left = until.checked_sub(now)?;
    if left == 0 || left > 86400 {
        return None;
    }
    Some((Instant::now() + Duration::from_secs(left), value))
}

async fn refresh_feed(app: &Shared, profile: i64, force: bool) -> Result<Value> {
    let config = app.youtube.configured()?;
    let state = app.youtube.profile(profile).await?;
    let identity = account_identity(&*state.account.lock().await)?;
    state
        .requests
        .run((identity.clone(), FEED_KEY.into()), async {
            if let Some((until, value)) = state.feed.lock().await.as_ref() {
                if !force && *until > Instant::now() {
                    return Ok(value.clone());
                }
            }
            let saved = if force {
                None
            } else {
                app.reads
                    .run(move |db| db.preference(profile, FEED_KEY))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|raw| decode_feed(&config.key, profile, &identity, &raw, epoch()))
            };
            let token = {
                let mut account = state.account.lock().await;
                if account_identity(&account)? != identity {
                    return Err(Error::forbidden());
                }
                if let Some((until, value)) = saved {
                    *state.feed.lock().await = Some((until, value.clone()));
                    return Ok(value);
                }
                app.youtube.access(&mut account, config, profile).await?
            };
            let (value, seconds) = fetch_feed(app, token).await?;
            let saved = encode_feed(&config.key, profile, &identity, epoch() + seconds, &value);
            let account = state.account.lock().await;
            if account_identity(&account)? != identity {
                return Err(Error::forbidden());
            }
            if let Some(saved) = saved {
                let _ = app
                    .store
                    .run(move |db| db.set_preference(profile, FEED_KEY, &saved))
                    .await;
            }
            let mut cache = state.feed.lock().await;
            let changed = cache
                .as_ref()
                .is_none_or(|(_, previous)| *previous != value);
            *cache = Some((Instant::now() + Duration::from_secs(seconds), value.clone()));
            if changed {
                for account in app.portals.keys() {
                    app.events
                        .publish(account.clone(), Some(profile), "youtube");
                }
            }
            Ok(value)
        })
        .await
}

async fn fetch_feed(app: &Shared, token: String) -> Result<(Value, u64)> {
    use futures_util::{stream, StreamExt};
    let mut ids = Vec::new();
    let mut next = None::<String>;
    for _ in 0..20 {
        let mut params = vec![("part", "snippet"), ("maxResults", "50"), ("mine", "true")];
        if let Some(page) = &next {
            params.push(("pageToken", page));
        }
        let subs = fetch_data(&app.youtube.http, &token, "subscriptions", &params).await?;
        ids.extend(
            subs["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    row["snippet"]["resourceId"]["channelId"]
                        .as_str()
                        .filter(|s| valid_channel(s))
                        .map(str::to_owned)
                }),
        );
        next = subs["nextPageToken"].as_str().map(str::to_owned);
        if next.is_none() || ids.len() >= 1000 {
            break;
        }
    }
    let mut playlists = Vec::new();
    for chunk in ids.chunks(50) {
        let channels = fetch_data(
            &app.youtube.http,
            &token,
            "channels",
            &[("part", "contentDetails"), ("id", &chunk.join(","))],
        )
        .await?;
        playlists.extend(
            channels["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    row["contentDetails"]["relatedPlaylists"]["uploads"]
                        .as_str()
                        .map(str::to_owned)
                }),
        );
    }
    let http = app.youtube.http.clone();
    let pages = stream::iter(playlists)
        .map(move |playlist: String| {
            let http = http.clone();
            let token = token.clone();
            async move {
                fetch_data(
                    &http,
                    &token,
                    "playlistItems",
                    &[
                        ("part", "snippet,contentDetails"),
                        ("maxResults", "10"),
                        ("playlistId", &playlist),
                    ],
                )
                .await
            }
        })
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;
    let mut partial = next.is_some();
    let mut rows = Vec::new();
    let mut latest = Vec::new();
    for result in pages {
        match result {
            Ok(value) => {
                let mut uploads: Vec<_> = value["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(video_row)
                    .collect();
                sort_uploads(&mut uploads);
                if let Some(first) = uploads.first() {
                    latest.push(first.clone());
                }
                rows.extend(uploads);
            }
            Err(_) => partial = true,
        }
    }
    if partial && rows.is_empty() {
        return Err(Error::portal());
    }
    sort_uploads(&mut rows);
    sort_uploads(&mut latest);
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row["id"].as_str().unwrap_or("").to_owned()));
    let value = json!({"items":rows,"latest":latest,"next":null,"partial":partial});
    // Scale the interval with subscription count to protect the daily quota.
    Ok((value, (ids.len() as u64 * 86400 / 8000).max(900)))
}
fn upload_order(a: &Value, b: &Value) -> std::cmp::Ordering {
    b["published"]
        .as_str()
        .cmp(&a["published"].as_str())
        .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
}

fn sort_uploads(rows: &mut [Value]) {
    rows.sort_by(upload_order);
}

fn next_upload<'a>(uploads: &'a [Value], boundary: Option<&Value>) -> Option<&'a Value> {
    match boundary {
        Some(watched) => uploads
            .iter()
            .filter(|row| upload_order(row, watched).is_lt())
            .last(),
        None => uploads.first(),
    }
}

const TRACKED_KEY: &str = "youtube_watch_next_channels";
const STARTS_KEY: &str = "youtube_start_from";

#[derive(Serialize, Deserialize)]
struct VideoStart {
    id: String,
    published: String,
    // Apply the cutoff once per upload so later manual changes take priority.
    earlier: HashSet<String>,
    from: HashSet<String>,
}
type Starts = HashMap<String, VideoStart>;

impl VideoStart {
    // Before any upload at or after the selected video is watched, the
    // selected ID is authoritative even outside the recent subscription feed.
    fn pending(&self, watched: &HashSet<String>) -> bool {
        self.from.is_disjoint(watched)
    }
}

fn apply_video_starts(
    db: &media_hub_library::Library,
    profile: i64,
    uploads: &[Value],
    reset: Option<(&str, &str)>,
) -> rusqlite::Result<Option<(HashSet<String>, Starts)>> {
    let mut starts: Starts = db
        .preference(profile, STARTS_KEY)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let mut watched = read_ids(db.preference(profile, WATCHED_KEY)?);
    let mut updates = Vec::new();
    if let Some((channel, id)) = reset {
        let Some(target) = uploads
            .iter()
            .find(|v| v["channel_id"] == channel && v["id"] == id)
        else {
            return Ok(None);
        };
        let Some(date) = target["published"].as_str().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        starts.insert(
            channel.to_owned(),
            VideoStart {
                id: id.to_owned(),
                published: date.to_owned(),
                earlier: HashSet::new(),
                from: HashSet::new(),
            },
        );
        let mut tracked = read_ids(db.preference(profile, TRACKED_KEY)?);
        tracked.insert(channel.to_owned());
        updates.push((TRACKED_KEY, json!(tracked).to_string()));
    }
    if starts.is_empty() {
        return Ok(Some((watched, starts)));
    }
    let mut times = read_watch_times(db.preference(profile, WATCHED_AT_KEY)?);
    let mut changed = false;
    for row in uploads {
        let Some(start) = row["channel_id"].as_str().and_then(|c| starts.get_mut(c)) else {
            continue;
        };
        let Some(id) = row["id"].as_str().filter(|id| valid_video(id)) else {
            continue;
        };
        if row["published"].as_str().is_none_or(str::is_empty)
            || start.earlier.contains(id)
            || start.from.contains(id)
        {
            continue;
        }
        changed = true;
        let selected = json!({"published":start.published,"id":start.id});
        if id != start.id && upload_order(row, &selected).is_gt() {
            start.earlier.insert(id.to_owned());
            watched.insert(id.to_owned());
            times.entry(id.to_owned()).or_insert_with(epoch);
        } else {
            start.from.insert(id.to_owned());
            watched.remove(id);
            times.remove(id);
        }
    }
    if changed {
        let mut queue = read_queue(db.preference(profile, QUEUE_KEY)?, epoch());
        queue.retain(|row| !watched.contains(&row.id));
        updates.extend([
            (STARTS_KEY, json!(starts).to_string()),
            (WATCHED_KEY, json!(watched).to_string()),
            (WATCHED_AT_KEY, json!(times).to_string()),
            (QUEUE_KEY, queue_json(&queue)),
        ]);
        db.set_preferences(profile, &updates)?;
    }
    Ok(Some((watched, starts)))
}

// Resolve each page once, including older IDs reached through history or
// the manual queue. The same cutoff applies regardless of the entry point.
async fn upload_progress(
    app: &Shared,
    profile: i64,
    rows: Vec<Value>,
) -> Result<(Vec<Value>, HashSet<String>)> {
    app.store
        .run(move |db| {
            let (watched, _) = apply_video_starts(db, profile, &rows, None)?
                .ok_or(rusqlite::Error::InvalidQuery)?;
            Ok::<_, rusqlite::Error>((rows, watched))
        })
        .await
        .map_err(|_| Error::internal())
}

fn video_rows(page: &Value) -> Vec<Value> {
    page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(video_row)
        .collect()
}

const WATCHED_KEY: &str = "youtube_watched";
// Launch history is independent of manual watched/unwatched changes.
// Video and channel IDs have distinct lengths and share one profile map.
const PLAYED_KEY: &str = "youtube_played_at";
async fn play_times(app: &Shared, profile: i64) -> Result<HashMap<String, u64>> {
    app.store
        .run(move |db| db.preference(profile, PLAYED_KEY).map(read_watch_times))
        .await
        .map_err(|_| Error::internal())
}
const WATCHED_AT_KEY: &str = "youtube_watched_at";
const PLAYLIST_FAVORITES: &str = "youtube_playlist_favorites";
const PLAYLIST_LINKS: &str = "youtube_playlist_links";
const FAVORITES_KEY: &str = "youtube_favorites";
fn read_ids(raw: Option<String>) -> HashSet<String> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
async fn profile_ids(app: &Shared, profile: i64, key: &'static str) -> Result<HashSet<String>> {
    app.store
        .run(move |db| db.preference(profile, key).map(read_ids))
        .await
        .map_err(|_| Error::internal())
}
// Select latest available uploads before applying any watched filter.
fn latest_subscription_items(
    feed: &Value,
    watched: &HashSet<String>,
    favorites: &HashSet<String>,
    favorites_only: bool,
) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut rows: Vec<_> = feed["latest"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row["id"].as_str()?;
            let channel = row["channel_id"].as_str().filter(|id| valid_channel(id))?;
            if (favorites_only && !favorites.contains(channel)) || !seen.insert(channel.to_owned())
            {
                return None;
            }
            let mut item = row.clone();
            item["watched"] = json!(watched.contains(id));
            Some(item)
        })
        .collect();
    sort_uploads(&mut rows);
    rows
}
async fn subscription_feed(
    app: &Shared,
    headers: &HeaderMap,
    query: &Browse,
) -> Result<Json<Value>> {
    let grant = api::auth(app, headers).await?;
    let value = refresh_feed(app, grant.profile, query.force).await?;
    let (_, watched) = upload_progress(
        app,
        grant.profile,
        value["items"].as_array().cloned().unwrap_or_default(),
    )
    .await?;
    let favorites = profile_ids(app, grant.profile, FAVORITES_KEY).await?;
    let plays = play_times(app, grant.profile).await?;
    let mut items = latest_subscription_items(
        &value,
        &watched,
        &favorites,
        query.favorites_only.unwrap_or(false),
    );
    for item in &mut items {
        let channel = item["channel_id"].as_str().unwrap_or_default();
        let played = plays.get(channel);
        let favorite = favorites.contains(channel);
        item["channel_played_at"] = json!(played);
        item["channel_favorite"] = json!(favorite);
    }
    Ok(Json(
        json!({"items":items,"next":null,"partial":value["partial"]}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagChange {
    id: String,
    value: bool,
    #[serde(default)]
    launched: bool,
    channel: Option<String>,
}
async fn set_flag(
    app: Shared,
    headers: HeaderMap,
    input: FlagChange,
    key: &'static str,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    app.youtube.configured()?;
    let valid = match key {
        FAVORITES_KEY => valid_channel(&input.id),
        PLAYLIST_FAVORITES => valid_playlist(&input.id),
        _ => valid_video(&input.id),
    };
    if !valid {
        return Err(Error::invalid());
    }
    if input.launched
        && (key != WATCHED_KEY
            || !input.value
            || input
                .channel
                .as_deref()
                .is_some_and(|id| !valid_channel(id)))
    {
        return Err(Error::invalid());
    }
    let events = app.events.clone();
    app.store
        .run(move |db| {
            if input.launched {
                let mut plays = read_watch_times(db.preference(grant.profile, PLAYED_KEY)?);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                plays.insert(input.id.clone(), now);
                if let Some(channel) = input.channel {
                    plays.insert(channel, now);
                }
                db.set_preference(
                    grant.profile,
                    PLAYED_KEY,
                    &serde_json::to_string(&plays).expect("serializable timestamps"),
                )?;
            }
            let mut ids = read_ids(db.preference(grant.profile, key)?);
            if key == FAVORITES_KEY {
                ids.retain(|id| valid_channel(id));
            }
            if input.value {
                ids.insert(input.id.clone());
            } else {
                ids.remove(&input.id);
            }
            let raw = serde_json::to_string(&ids).expect("serializable IDs");
            db.set_preference(grant.profile, key, &raw)?;
            if key == WATCHED_KEY {
                let mut times = read_watch_times(db.preference(grant.profile, WATCHED_AT_KEY)?);
                if input.value {
                    times.insert(input.id.clone(), epoch());
                } else {
                    times.remove(&input.id);
                }
                db.set_preference(
                    grant.profile,
                    WATCHED_AT_KEY,
                    &serde_json::to_string(&times).expect("serializable timestamps"),
                )?;
            }
            if key == WATCHED_KEY && input.value {
                let mut queue = read_queue(db.preference(grant.profile, QUEUE_KEY)?, epoch());
                queue.retain(|row| row.id != input.id);
                db.set_preference(grant.profile, QUEUE_KEY, &queue_json(&queue))?;
            }
            events.publish(grant.account, Some(grant.profile), "youtube");
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(json!({"updated":true})))
}
pub async fn watched(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<FlagChange>,
) -> Result<Json<Value>> {
    set_flag(app, headers, input, WATCHED_KEY).await
}
pub async fn favorite(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<FlagChange>,
) -> Result<Json<Value>> {
    set_flag(app, headers, input, FAVORITES_KEY).await
}
fn thumbnail(s: &Value) -> Option<&str> {
    ["medium", "high", "default"].iter().find_map(|k| {
        s["thumbnails"][*k]["url"].as_str().filter(|u| {
            Url::parse(u).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host_str().is_some_and(|h| {
                        h == "i.ytimg.com" || h.ends_with(".googleusercontent.com")
                    })
            })
        })
    })
}
fn text(s: &Value, key: &str) -> String {
    s[key].as_str().unwrap_or("").chars().take(512).collect()
}
fn page(value: &Value, convert: impl Fn(&Value) -> Option<Value>) -> Json<Value> {
    let items: Vec<_> = value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(convert)
        .collect();
    Json(json!({"items":items,"next":value["nextPageToken"].as_str()}))
}
// Google returns channel statistics.videoCount as a decimal string.
// Missing statistics are distinct from a genuine zero-video channel.
fn public_video_count(row: &Value) -> Option<u64> {
    row["statistics"]["videoCount"]
        .as_str()
        .and_then(|count| count.parse().ok())
        .or_else(|| row["statistics"]["videoCount"].as_u64())
}
fn valid_playlist(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub async fn playlist_favorite(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<FlagChange>,
) -> Result<Json<Value>> {
    set_flag(app, headers, input, PLAYLIST_FAVORITES).await
}

fn linked_playlist_id(input: &str) -> Option<String> {
    let input = input.trim();
    if valid_playlist(input) {
        return Some(input.to_owned());
    }
    let url = Url::parse(input).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "https" | "http")
        || !(matches!(host, "youtube.com" | "youtu.be") || host.ends_with(".youtube.com"))
    {
        return None;
    }
    url.query_pairs()
        .find(|(key, _)| key == "list")
        .map(|(_, value)| value.into_owned())
        .filter(|id| valid_playlist(id))
}

async fn playlist_metadata(
    app: &Shared,
    headers: &HeaderMap,
    ids: &str,
    force: bool,
) -> Result<Value> {
    data(
        app,
        headers,
        "playlists",
        &[
            ("part", "snippet,contentDetails,status"),
            ("id", ids),
            ("maxResults", "50"),
        ],
        force,
    )
    .await
}

pub async fn playlist_link(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<IdChange>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let profile = grant.profile;
    let id = linked_playlist_id(&input.id).ok_or_else(Error::invalid)?;
    if input.add {
        let value = playlist_metadata(&app, &headers, &id, true).await?;
        let row = &value["items"][0];
        if row["id"] != id
            || !matches!(
                row["status"]["privacyStatus"].as_str(),
                Some("public" | "unlisted")
            )
        {
            return Err(Error::playlist_unavailable());
        }
        let mine = data(
            &app,
            &headers,
            "channels",
            &[("part", "id"), ("mine", "true")],
            false,
        )
        .await?;
        if mine["items"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c["id"] == row["snippet"]["channelId"])
        {
            return Ok(Json(json!({"updated":false})));
        }
    }
    let updated = app
        .store
        .run(move |db| {
            let mut links = read_ids(db.preference(profile, PLAYLIST_LINKS)?);
            let changed = if input.add {
                links.insert(id.clone())
            } else {
                links.remove(&id)
            };
            if changed {
                let mut values = vec![(PLAYLIST_LINKS, json!(links).to_string())];
                if !input.add {
                    let mut favorites = read_ids(db.preference(profile, PLAYLIST_FAVORITES)?);
                    if favorites.remove(&id) {
                        values.push((PLAYLIST_FAVORITES, json!(favorites).to_string()));
                    }
                }
                db.set_preferences(profile, &values)?;
            }
            Ok::<_, rusqlite::Error>(changed)
        })
        .await
        .map_err(|_| Error::internal())?;
    if updated {
        app.events.publish(grant.account, Some(profile), "youtube");
    }
    Ok(Json(json!({"updated":updated})))
}

pub async fn playlists(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Browse>,
) -> Result<Json<Value>> {
    let mut params = page_params(&query, "snippet,contentDetails")?;
    params.push(("mine", "true"));
    let value = data(&app, &headers, "playlists", &params, query.force).await?;
    let profile = api::auth(&app, &headers).await?.profile;
    let favorites = profile_ids(&app, profile, PLAYLIST_FAVORITES).await?;
    let convert = |row: &Value| {
        let id = row["id"].as_str().filter(|id| valid_playlist(id))?;
        let snippet = &row["snippet"];
        Some(
            json!({"id":id, "title":text(snippet,"title"), "artwork":thumbnail(snippet),
            "video_count":row["contentDetails"]["itemCount"].as_u64(), "favorite":favorites.contains(id)}),
        )
    };
    let mut result = page(&value, convert);
    let links = profile_ids(&app, profile, PLAYLIST_LINKS).await?;
    // YouTube's authenticated Liked videos playlist is separate from playlists.list.
    if query.page.is_none() {
        let mut items = vec![json!({
            "id":"LL", "title":"Liked videos", "favorite":favorites.contains("LL")
        })];
        let mut ids: Vec<_> = links.iter().map(String::as_str).collect();
        ids.sort_unstable();
        for chunk in ids.chunks(50) {
            let metadata = playlist_metadata(&app, &headers, &chunk.join(","), query.force).await;
            let rows = metadata.as_ref().ok().and_then(|v| v["items"].as_array());
            for &id in chunk {
                // Keep inaccessible links removable even when YouTube omits them.
                let mut item = rows
                    .and_then(|rows| rows.iter().find(|row| row["id"] == id))
                    .and_then(convert)
                    .unwrap_or_else(
                        || json!({"id":id, "title":id, "favorite":favorites.contains(id)}),
                    );
                item["linked"] = json!(true);
                items.push(item);
            }
        }
        items.append(result.0["items"].as_array_mut().unwrap());
        result.0["items"] = Value::Array(items);
    }
    result.0["total"] = json!(value["pageInfo"]["totalResults"]
        .as_u64()
        .map(|n| n.saturating_add(1 + links.len() as u64)));
    Ok(result)
}

fn playlist_entry(row: &Value, watched: &HashSet<String>) -> Option<Value> {
    let mut video = video_row(row)?;
    video["entry_id"] = json!(row["id"].as_str()?);
    video["position"] = json!(row["snippet"]["position"].as_u64()?);
    video["watched"] = json!(watched.contains(video["id"].as_str()?));
    Some(video)
}

pub async fn playlist_items(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Browse>,
) -> Result<Json<Value>> {
    let id = query
        .playlist
        .as_deref()
        .filter(|id| valid_playlist(id))
        .ok_or_else(Error::invalid)?;
    let mut params = page_params(&query, "snippet,contentDetails")?;
    params.push(("playlistId", id));
    let value = data(&app, &headers, "playlistItems", &params, query.force).await?;
    let profile = api::auth(&app, &headers).await?.profile;
    let watched = profile_ids(&app, profile, WATCHED_KEY).await?;
    Ok(page(&value, |row| playlist_entry(row, &watched)))
}

pub async fn subscriptions(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Browse>,
) -> Result<Json<Value>> {
    let mut params = page_params(&query, "snippet")?;
    params.extend([("mine", "true"), ("order", "alphabetical")]);
    let value = data(&app, &headers, "subscriptions", &params, query.force).await?;
    let grant = api::auth(&app, &headers).await?;
    let favorites = profile_ids(&app, grant.profile, FAVORITES_KEY).await?;
    let tracked = profile_ids(&app, grant.profile, TRACKED_KEY).await?;
    let mut ids: Vec<_> = value["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            row["snippet"]["resourceId"]["channelId"]
                .as_str()
                .filter(|id| valid_channel(id))
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // One cached statistics request per subscription page, not one per channel.
    // A statistics failure must not prevent browsing the subscriptions themselves.
    let mut counts = HashMap::new();
    for chunk in ids.chunks(50) {
        let joined = chunk.join(",");
        if let Ok(stats) = data(
            &app,
            &headers,
            "channels",
            &[("part", "statistics"), ("id", &joined)],
            query.force,
        )
        .await
        {
            for row in stats["items"].as_array().into_iter().flatten() {
                if let (Some(id), Some(count)) = (
                    row["id"].as_str().filter(|id| valid_channel(id)),
                    public_video_count(row),
                ) {
                    counts.insert(id.to_owned(), count);
                }
            }
        }
    }
    let plays = play_times(&app, grant.profile).await?;
    let mut response = page(&value, |row| {
        let s = &row["snippet"];
        let id = s["resourceId"]["channelId"]
            .as_str()
            .filter(|s| valid_channel(s))?;
        Some(
            json!({"id":id,"title":text(s,"title"),"artwork":thumbnail(s),"favorite":favorites.contains(id),
            "played_at":plays.get(id),"watch_next_tracked":tracked.contains(id),"video_count":counts.get(id)}),
        )
    });
    response.0["total"] = json!(value["pageInfo"]["totalResults"].as_u64());
    Ok(response)
}
fn parse_rfc3339_seconds(value: &str) -> Option<i64> {
    let date = value.get(..10)?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse for UTC epoch days.
    let adj_year = year - i64::from(month <= 2);
    let era = adj_year.div_euclid(400);
    let yoe = adj_year.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let rest = value.get(10..).unwrap_or("");
    if rest.is_empty() {
        return Some(days * 86400);
    }
    let time = rest.strip_prefix('T').or_else(|| rest.strip_prefix('t'))?;
    let hour: i64 = time.get(0..2)?.parse().ok()?;
    let min: i64 = time.get(3..5)?.parse().ok()?;
    let sec: i64 = time.get(6..8)?.parse().ok()?;
    if time.as_bytes().get(2) != Some(&b':')
        || time.as_bytes().get(5) != Some(&b':')
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=60).contains(&sec)
    {
        return None;
    }
    let tz_start = time[8..].find(|c: char| matches!(c, 'Z' | 'z' | '+' | '-'))?;
    let tz = &time[8 + tz_start..];
    let offset_secs = if tz.eq_ignore_ascii_case("z") {
        0
    } else {
        let sign = if tz.starts_with('+') {
            1
        } else if tz.starts_with('-') {
            -1
        } else {
            return None;
        };
        let tz_h: i64 = tz.get(1..3)?.parse().ok()?;
        let tz_m: i64 = tz.get(4..6)?.parse().ok()?;
        sign * (tz_h * 3600 + tz_m * 60)
    };
    Some(days * 86400 + hour * 3600 + min * 60 + sec - offset_secs)
}

#[derive(Deserialize)]
pub struct LibraryQuery {
    view: String,
    page: Option<String>,
}
/// Resolve saved IDs directly, not just the latest feed or current subscriptions.
pub async fn library(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let history = match query.view.as_str() {
        "history" => true,
        "favorites" => false,
        _ => return Err(Error::invalid()),
    };
    let offset = match query.page.as_deref() {
        Some(v) => v.parse::<usize>().map_err(|_| Error::invalid())?,
        None => 0,
    };
    let state = app.youtube.profile(grant.profile).await?;
    if app.youtube.config.is_none() || state.account.lock().await.refresh.is_none() {
        return Ok(Json(json!({"items":[]})));
    }
    let profile = grant.profile;
    let (watched, favorites, times, tracked) = app
        .store
        .run(move |db| {
            Ok::<_, rusqlite::Error>((
                read_ids(db.preference(profile, WATCHED_KEY)?),
                read_ids(db.preference(profile, FAVORITES_KEY)?),
                read_watch_times(db.preference(profile, WATCHED_AT_KEY)?),
                read_ids(db.preference(profile, TRACKED_KEY)?),
            ))
        })
        .await
        .map_err(|_| Error::internal())?;
    let empty = HashMap::new();
    let ids = library_ids(
        if history { &watched } else { &favorites },
        if history { &times } else { &empty },
        history,
    );
    let selected: Vec<_> = ids.iter().skip(offset).take(50).collect();
    let mut rows = HashMap::new();
    let video_ids = selected
        .iter()
        .filter(|id| valid_video(id))
        .map(|id| id.as_str())
        .collect::<Vec<_>>()
        .join(",");
    if !video_ids.is_empty() {
        let result = data(
            &app,
            &headers,
            "videos",
            &[("part", "snippet"), ("id", &video_ids)],
            false,
        )
        .await?;
        let (videos, current) = upload_progress(&app, profile, video_rows(&result)).await?;
        for mut video in videos {
            let id = video["id"].as_str().unwrap_or("").to_owned();
            if !current.contains(&id) {
                continue;
            }
            video["kind"] = json!("video");
            video["watched"] = json!(true);
            video["watched_at"] = json!(times.get(&id));
            rows.insert(id, video);
        }
    }
    let channel_ids = selected
        .iter()
        .filter(|id| valid_channel(id))
        .map(|id| id.as_str())
        .collect::<Vec<_>>()
        .join(",");
    if !channel_ids.is_empty() {
        let mut channel_updated: HashMap<String, i64> = HashMap::new();
        if !history {
            let cached_feed = state.feed.lock().await.as_ref().map(|(_, v)| v.clone());
            let feed = match cached_feed {
                Some(v) => Some(v),
                None => {
                    let identity = account_identity(&*state.account.lock().await).ok();
                    if let (Some(config), Some(identity)) = (app.youtube.config.as_ref(), identity)
                    {
                        app.reads
                            .run(move |db| db.preference(profile, FEED_KEY))
                            .await
                            .ok()
                            .flatten()
                            .and_then(|raw| {
                                decode_feed(&config.key, profile, &identity, &raw, epoch())
                            })
                            .map(|(_, v)| v)
                    } else {
                        None
                    }
                }
            };
            if let Some(feed) = feed {
                for row in feed["latest"].as_array().into_iter().flatten() {
                    if let (Some(cid), Some(pub_str)) =
                        (row["channel_id"].as_str(), row["published"].as_str())
                    {
                        if let Some(ts) = parse_rfc3339_seconds(pub_str) {
                            channel_updated
                                .entry(cid.to_owned())
                                .and_modify(|prev| *prev = (*prev).max(ts))
                                .or_insert(ts);
                        }
                    }
                }
            }
        }
        let result = data(
            &app,
            &headers,
            "channels",
            &[("part", "snippet"), ("id", &channel_ids)],
            false,
        )
        .await?;
        for row in result["items"].as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_str().filter(|id| valid_channel(id)) else {
                continue;
            };
            let snippet = &row["snippet"];
            let mut obj = json!({"kind":"channel","id":id,"title":text(snippet,"title"),
                "artwork":thumbnail(snippet),"favorite":true,"watch_next_tracked":tracked.contains(id)});
            if let Some(updated) = channel_updated.get(id) {
                obj["updated"] = json!(updated);
            }
            rows.insert(id.to_owned(), obj);
        }
    }
    // Unavailable/private/deleted videos are omitted, without deleting saved IDs.
    let items: Vec<_> = selected
        .iter()
        .filter_map(|id| rows.remove(id.as_str()))
        .collect();
    let next = offset.saturating_add(selected.len());
    Ok(Json(
        json!({"items":items,"next":if next<ids.len(){Some(next.to_string())}else{None}}),
    ))
}

pub async fn videos(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<Browse>,
) -> Result<Json<Value>> {
    if query.channel.is_none() && query.q.as_deref().is_none_or(|q| q.trim().is_empty()) {
        return subscription_feed(&app, &headers, &query).await;
    }
    let search = query.q.as_deref().filter(|q| !q.trim().is_empty());
    let mut params = page_params(
        &query,
        if search.is_some() {
            "snippet"
        } else {
            "snippet,contentDetails"
        },
    )?;
    let value;
    if let Some(q) = search {
        if q.len() > 200 || q.chars().any(char::is_control) {
            return Err(Error::invalid());
        }
        params.extend([("type", "video"), ("q", q)]);
        if let Some(channel) = query.channel.as_deref() {
            if !valid_channel(channel) {
                return Err(Error::invalid());
            }
            params.push(("channelId", channel));
        }
        value = data(&app, &headers, "search", &params, query.force).await?;
    } else {
        let channel = query
            .channel
            .as_deref()
            .filter(|s| valid_channel(s))
            .ok_or_else(Error::invalid)?;
        // Obtain uploads playlist from channels.list rather than assuming a private ID convention.
        let detail = data(
            &app,
            &headers,
            "channels",
            &[("part", "contentDetails"), ("id", channel)],
            false,
        )
        .await?;
        let playlist = detail["items"][0]["contentDetails"]["relatedPlaylists"]["uploads"]
            .as_str()
            .ok_or_else(Error::missing)?;
        params.push(("playlistId", playlist));
        value = data(&app, &headers, "playlistItems", &params, query.force).await?;
    }
    let grant = api::auth(&app, &headers).await?;
    let (mut rows, watched) = upload_progress(&app, grant.profile, video_rows(&value)).await?;
    let plays = play_times(&app, grant.profile).await?;
    for video in &mut rows {
        let id = video["id"].as_str().unwrap_or_default();
        let played = plays.get(id);
        let seen = watched.contains(id);
        video["played_at"] = json!(played);
        video["watched"] = json!(seen);
    }
    Ok(Json(
        json!({"items":rows,"next":value["nextPageToken"].as_str()}),
    ))
}
// Individual video additions are independent of tracked subscriptions.
// Manual IDs expire after 30 days; no titles, thumbnails or positions are persisted.
#[derive(Clone, Serialize, Deserialize)]
struct Queued {
    id: String,
    added: u64,
}
const QUEUE_KEY: &str = "youtube_watch_next";
const QUEUE_LIMIT: usize = 50;
const QUEUE_TTL: u64 = 30 * 24 * 3600;
fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn read_queue(raw: Option<String>, now: u64) -> Vec<Queued> {
    let mut rows: Vec<Queued> = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    rows.retain(|row| valid_video(&row.id) && row.added <= now && now - row.added < QUEUE_TTL);
    rows.truncate(QUEUE_LIMIT);
    rows
}
fn queue_json(rows: &[Queued]) -> String {
    serde_json::to_string(rows).expect("serializable queue")
}
#[derive(Deserialize)]
pub struct QueueQuery {
    after_channel: Option<String>,
}

pub async fn queue(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<QueueQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let state = app.youtube.profile(grant.profile).await?;
    if app.youtube.config.is_none() || state.account.lock().await.refresh.is_none() {
        return Ok(Json(json!({"items":[]})));
    }
    let feed = refresh_feed(&app, grant.profile, false).await?;
    let profile = grant.profile;
    let uploads = feed["items"].as_array().cloned().unwrap_or_default();
    let (rows, watched, mut tracked, starts) = app
        .store
        .run(move |db| {
            let (watched, starts) = apply_video_starts(db, profile, &uploads, None)?
                .ok_or(rusqlite::Error::InvalidQuery)?;
            let mut rows = read_queue(db.preference(profile, QUEUE_KEY)?, epoch());
            rows.retain(|row| !watched.contains(&row.id));
            db.set_preference(profile, QUEUE_KEY, &queue_json(&rows))?;
            let tracked = read_ids(db.preference(profile, TRACKED_KEY)?);
            Ok::<_, rusqlite::Error>((rows, watched, tracked, starts))
        })
        .await
        .map_err(|_| Error::internal())?;
    // Include this subscription for the return to Home only.
    if let Some(channel) = query.after_channel.filter(|id| valid_channel(id)) {
        tracked.insert(channel);
    }
    let (mut items, partial) =
        tracked_uploads(&app, &headers, &feed, &watched, &tracked, &starts).await;
    let mut seen: HashSet<String> = items
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect();
    // Reuse the feed metadata where possible; only look up explicit additions outside the cache.
    let cached: HashMap<_, _> = feed["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect();
    let mut missing = Vec::new();
    for row in rows {
        if !seen.insert(row.id.clone()) {
            continue;
        }
        if let Some(item) = cached.get(row.id.as_str()) {
            items.push((*item).clone());
        } else {
            missing.push(row.id);
        }
    }
    if !missing.is_empty() {
        let ids = missing.join(",");
        let value = data(
            &app,
            &headers,
            "videos",
            &[("part", "snippet"), ("id", &ids)],
            false,
        )
        .await?;
        let (videos, current) = upload_progress(&app, profile, video_rows(&value)).await?;
        items.extend(
            videos
                .into_iter()
                .filter(|v| !is_watched_upload(v, &current)),
        );
    }
    sort_uploads(&mut items);
    Ok(Json(json!({"items":items,"partial":partial})))
}
// The feed contains only the recent uploads. Resolve older watched IDs to
// locate each tracked channel's boundary before asking for more playlist pages.
async fn tracked_uploads(
    app: &Shared,
    headers: &HeaderMap,
    feed: &Value,
    watched: &HashSet<String>,
    tracked: &HashSet<String>,
    starts: &Starts,
) -> (Vec<Value>, bool) {
    let mut partial = feed["partial"].as_bool().unwrap_or(false);
    let mut channels: std::collections::BTreeMap<&str, Vec<Value>> = Default::default();
    let mut cached_watched = HashSet::new();
    for upload in feed["items"].as_array().into_iter().flatten() {
        let (Some(channel), Some(id)) = (upload["channel_id"].as_str(), upload["id"].as_str())
        else {
            continue;
        };
        if watched.contains(id) {
            cached_watched.insert(id);
        }
        if tracked.contains(channel) {
            channels.entry(channel).or_default().push(upload.clone());
        }
    }
    let mut items = Vec::new();
    for (channel, start) in starts {
        // Bulk-marked history cannot advance the boundary. Avoid resolving
        // potentially thousands of older IDs through videos.list.
        cached_watched.extend(start.earlier.iter().map(String::as_str));
        if !tracked.contains(channel) || !start.pending(watched) {
            continue;
        }
        let mut target = channels
            .remove(channel.as_str())
            .and_then(|uploads| uploads.into_iter().find(|row| row["id"] == start.id));
        if target.is_none() {
            if let Ok(result) = data(
                app,
                headers,
                "videos",
                &[("part", "snippet"), ("id", &start.id)],
                false,
            )
            .await
            {
                target = video_row(&result["items"][0]).filter(|row| row["channel_id"] == *channel);
            }
        }
        if let Some(mut row) = target {
            row["automatic_next"] = json!(true);
            items.push(row);
        } else {
            partial = true;
        }
    }
    if channels.is_empty() {
        return (items, partial);
    }

    let mut older: HashMap<String, Value> = HashMap::new();
    if channels
        .values()
        .any(|rows| rows.iter().all(|row| !is_watched_upload(row, watched)))
    {
        let mut ids: Vec<_> = watched
            .iter()
            .map(String::as_str)
            .filter(|id| valid_video(id) && !cached_watched.contains(id))
            .collect();
        ids.sort_unstable();
        for chunk in ids.chunks(50) {
            let joined = chunk.join(",");
            let Ok(response) = data(
                app,
                headers,
                "videos",
                &[("part", "snippet"), ("id", &joined)],
                false,
            )
            .await
            else {
                partial = true;
                // Without the watched metadata, only channels with a boundary
                // already in the recent feed can be resolved.
                channels.retain(|_, rows| rows.iter().any(|row| is_watched_upload(row, watched)));
                break;
            };
            for row in response["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(video_row)
            {
                let Some(channel) = row["channel_id"]
                    .as_str()
                    .filter(|id| channels.contains_key(id))
                else {
                    continue;
                };
                if starts
                    .get(channel)
                    .is_some_and(|start| !start.from.contains(row["id"].as_str().unwrap_or("")))
                {
                    continue;
                }
                if older
                    .get(channel)
                    .is_none_or(|old| upload_order(&row, old).is_lt())
                {
                    older.insert(channel.to_owned(), row);
                }
            }
        }
    }

    for (channel, mut uploads) in channels {
        sort_uploads(&mut uploads);
        let boundary = uploads
            .iter()
            .find(|row| is_watched_upload(row, watched))
            .cloned()
            .or_else(|| older.remove(channel));
        if let Some(boundary) = &boundary {
            let before_boundary =
                |row: &Value| row["published"].as_str() < boundary["published"].as_str();
            if uploads
                .first()
                .is_some_and(|row| !upload_order(row, boundary).is_lt())
            {
                // No upload can follow a boundary at the head of the feed.
                continue;
            }
            if !uploads.last().is_some_and(before_boundary) {
                match uploads_through(app, headers, channel, before_boundary).await {
                    Ok(rows) => uploads = rows,
                    Err(_) => {
                        partial = true;
                        continue;
                    }
                }
            }
        }
        if let Some(upload) = next_upload(&uploads, boundary.as_ref()) {
            let mut item = upload.clone();
            item["automatic_next"] = json!(true);
            items.push(item);
        }
    }
    (items, partial)
}

fn is_watched_upload(upload: &Value, watched: &HashSet<String>) -> bool {
    upload["id"].as_str().is_some_and(|id| watched.contains(id))
}

async fn uploads_through(
    app: &Shared,
    headers: &HeaderMap,
    channel: &str,
    before_boundary: impl Fn(&Value) -> bool,
) -> Result<Vec<Value>> {
    let detail = data(
        app,
        headers,
        "channels",
        &[("part", "contentDetails"), ("id", channel)],
        false,
    )
    .await?;
    let playlist = detail["items"][0]["contentDetails"]["relatedPlaylists"]["uploads"]
        .as_str()
        .ok_or_else(Error::missing)?;
    let mut next = None::<String>;
    let mut uploads = Vec::new();
    let mut seen_pages = HashSet::new();
    loop {
        let mut params = vec![
            ("part", "snippet,contentDetails"),
            ("maxResults", "50"),
            ("playlistId", playlist),
        ];
        if let Some(page) = &next {
            params.push(("pageToken", page));
        }
        let value = data(app, headers, "playlistItems", &params, false).await?;
        let mut crossed_boundary = false;
        for row in value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(video_row)
        {
            crossed_boundary |= before_boundary(&row);
            uploads.push(row);
        }
        let Some(token) = value["nextPageToken"]
            .as_str()
            .filter(|_| !crossed_boundary)
        else {
            sort_uploads(&mut uploads);
            return Ok(uploads);
        };
        if !seen_pages.insert(token.to_owned()) {
            return Err(Error::portal());
        }
        next = Some(token.to_owned());
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelWatchNextChange {
    id: String,
    action: String,
    video: Option<String>,
}
pub async fn change_watch_next(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<ChannelWatchNextChange>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    app.youtube.configured()?;
    if input.action == "startfrom" {
        let video = input
            .video
            .filter(|id| valid_video(id))
            .ok_or_else(Error::invalid)?;
        if !valid_channel(&input.id) {
            return Err(Error::invalid());
        }
        let profile = grant.profile;
        let state = app.youtube.profile(profile).await?;
        let identity = account_identity(&*state.account.lock().await)?;
        // Use only metadata fetched by this profile. Never trust client dates
        // or require a full playlist traversal for a local progress change.
        let mut rows: Vec<_> = state
            .cache
            .lock()
            .await
            .values()
            .flat_map(|(_, page)| {
                page["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(video_row)
            })
            .filter(|row| row["channel_id"] == input.id)
            .collect();
        if let Some((_, feed)) = state.feed.lock().await.as_ref() {
            rows.extend(
                feed["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|row| row["channel_id"] == input.id)
                    .cloned(),
            );
        }
        if !rows.iter().any(|row| row["id"] == video) {
            // The client can outlive the server's in-memory playlist cache.
            let page = data(
                &app,
                &headers,
                "videos",
                &[("part", "snippet"), ("id", &video)],
                false,
            )
            .await?;
            rows.extend(video_rows(&page));
        }
        let account = state.account.lock().await;
        if account_identity(&account)? != identity {
            return Err(Error::forbidden());
        }
        app.store
            .run(move |db| {
                apply_video_starts(db, profile, &rows, Some((&input.id, &video)))
                    .map(|v| v.map(|_| ()))
            })
            .await
            .map_err(|_| Error::internal())?
            .ok_or_else(Error::missing)?;
        app.events.publish(grant.account, Some(profile), "youtube");
        return Ok(Json(json!({"updated":true})));
    }
    if input.video.is_some() {
        return Err(Error::invalid());
    }
    if !valid_channel(&input.id)
        || !matches!(input.action.as_str(), "hide" | "restore" | "add" | "latest")
    {
        return Err(Error::invalid());
    }
    if input.action == "latest" {
        let feed = refresh_feed(&app, grant.profile, false).await?;
        let id = feed["latest"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["channel_id"].as_str() == Some(input.id.as_str()))
            .and_then(|row| row["id"].as_str())
            .filter(|id| valid_video(id))
            .ok_or_else(Error::missing)?
            .to_owned();
        return set_flag(
            app,
            headers,
            FlagChange {
                id,
                value: true,
                launched: false,
                channel: None,
            },
            WATCHED_KEY,
        )
        .await;
    }
    let events = app.events.clone();
    app.store
        .run(move |db| {
            let mut tracked = read_ids(db.preference(grant.profile, TRACKED_KEY)?);
            if input.action == "hide" {
                tracked.remove(&input.id);
            } else {
                tracked.insert(input.id);
            }
            db.set_preference(
                grant.profile,
                TRACKED_KEY,
                &serde_json::to_string(&tracked).expect("serializable IDs"),
            )?;
            events.publish(grant.account, Some(grant.profile), "youtube");
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(json!({"updated":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdChange {
    id: String,
    add: bool,
}
pub async fn set_queue(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<IdChange>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let config = app.youtube.configured()?;
    if !valid_video(&input.id) {
        return Err(Error::invalid());
    }
    let profile = grant.profile;
    let state = app.youtube.profile(profile).await?;
    let mut account = state.account.lock().await;
    if input.add {
        let token = app.youtube.access(&mut account, config, profile).await?;
        let value = fetch_data(
            &app.youtube.http,
            &token,
            "videos",
            &[("part", "id"), ("id", &input.id)],
        )
        .await?;
        if !value["items"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|row| row["id"].as_str() == Some(input.id.as_str()))
        }) {
            return Err(Error::missing());
        }
    }
    let events = app.events.clone();
    let account_id = grant.account;
    let full = app
        .store
        .run(move |db| {
            let mut rows = read_queue(db.preference(profile, QUEUE_KEY)?, epoch());
            let exists = rows.iter().any(|row| row.id == input.id);
            if input.add && !exists {
                if read_ids(db.preference(profile, WATCHED_KEY)?).contains(&input.id) {
                    return Ok::<_, rusqlite::Error>(true);
                }
                if rows.len() >= QUEUE_LIMIT {
                    return Ok::<_, rusqlite::Error>(true);
                }
                rows.push(Queued {
                    id: input.id,
                    added: epoch(),
                });
            } else if !input.add {
                rows.retain(|row| row.id != input.id);
            }
            db.set_preference(profile, QUEUE_KEY, &queue_json(&rows))?;
            events.publish(account_id, Some(profile), "youtube");
            Ok(false)
        })
        .await
        .map_err(|_| Error::internal())?;
    if full {
        return Err(Error::conflict());
    }
    Ok(Json(json!({"updated":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playlist_order_and_repeated_videos_keep_entry_identity() {
        let watched = HashSet::from(["abcdefghijk".to_owned()]);
        let entry = |id: &str, position: u64, title: &str| {
            json!({"id":id, "snippet":{
                "position":position, "title":title, "resourceId":{"videoId":"abcdefghijk"},
                "videoOwnerChannelTitle":"Creator", "channelTitle":"Playlist owner"
            }})
        };
        let input = json!({"items":[entry("a",0,"First"), entry("b",1,"Deleted video"), entry("c",2,"First")],
            "nextPageToken":"more"});
        let result = page(&input, |row| playlist_entry(row, &watched)).0;
        assert_eq!(result["next"], "more");
        let rows = result["items"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["entry_id"], "a");
        assert_eq!(rows[1]["entry_id"], "c");
        assert_eq!(rows[1]["position"], 2);
        assert_eq!(rows[1]["channel"], "Creator");
        assert_eq!(rows[1]["watched"], true);
        assert!(valid_playlist("LL") && valid_playlist("PL_a-b"));
        assert!(!valid_playlist("") && !valid_playlist("PL&other"));
    }

    #[test]
    fn feed_cache_requires_matching_profile_authorization_and_freshness() {
        let key = key_from_hex(&"ab".repeat(32)).unwrap();
        let payload = json!({"items":[{"title":"sample upload"}]});
        let encoded = encode_feed(&key, 1, "first", 100, &payload).unwrap();
        assert_eq!(
            decode_feed(&key, 1, "first", &encoded, 99).unwrap().1,
            payload
        );
        assert!(decode_feed(&key, 1, "first", &encoded, 100).is_none());
        assert!(decode_feed(&key, 1, "other", &encoded, 99).is_none());
        assert!(decode_feed(&key, 2, "first", &encoded, 99).is_none());
        let mut bytes = URL_SAFE_NO_PAD.decode(encoded).unwrap();
        bytes[15] ^= 1;
        assert!(decode_feed(&key, 1, "first", &URL_SAFE_NO_PAD.encode(bytes), 99).is_none());
    }
    #[test]
    fn encrypted_token_roundtrip_and_tamper() {
        let key = key_from_hex(&"ab".repeat(32)).unwrap();
        let mut encrypted = seal(&key, 1, "test refresh token").unwrap();
        assert!(!encrypted.windows(18).any(|s| s == b"test refresh token"));
        assert_eq!(
            unseal(&key, 1, encrypted.clone()).unwrap(),
            "test refresh token"
        );
        assert!(unseal(&key, 2, encrypted.clone()).is_err());
        encrypted[15] ^= 1;
        assert!(unseal(&key, 1, encrypted).is_err());
        assert!(key_from_hex(&"x".repeat(64)).is_err());
    }
    #[test]
    fn opens_pre_rebrand_credentials_for_the_same_profile() {
        let key = key_from_hex(&"ab".repeat(32)).unwrap();
        let nonce = [42; 12];
        let mut ciphertext = b"old refresh token".to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"iptv-youtube-profile-v2:1"),
            &mut ciphertext,
        )
        .unwrap();
        let mut saved = nonce.to_vec();
        saved.extend(ciphertext);

        assert_eq!(unseal(&key, 1, saved.clone()).unwrap(), "old refresh token");
        assert!(unseal(&key, 2, saved).is_err());
    }
    #[tokio::test]
    async fn connection_state_is_profile_scoped() {
        let service = Youtube {
            http: Client::new(),
            config: None,
            profiles: Mutex::new(HashMap::new()),
        };
        let one = service.profile(1).await.ok().unwrap();
        let two = service.profile(2).await.ok().unwrap();
        one.account.lock().await.refresh = Some("first".into());
        *one.feed.lock().await = Some((Instant::now(), json!({"items":[1]})));
        one.cache
            .lock()
            .await
            .insert("key".into(), (Instant::now(), json!(1)));
        assert!(two.account.lock().await.refresh.is_none());
        assert!(two.feed.lock().await.is_none());
        assert!(two.cache.lock().await.is_empty());
        assert!(Arc::ptr_eq(&one, &service.profile(1).await.ok().unwrap()));
        *one.account.lock().await = Account::default();
        two.account.lock().await.refresh = Some("second".into());
        assert!(one.account.lock().await.refresh.is_none());
        assert_eq!(two.account.lock().await.refresh.as_deref(), Some("second"));
    }
    #[test]
    fn stored_credentials_are_distinct_and_legacy_token_is_not_imported() {
        let dir =
            std::env::temp_dir().join(format!("media-hub-youtube-test-{}", random().ok().unwrap()));
        fs::create_dir(&dir).unwrap();
        let config = Settings {
            id: "client".into(),
            secret: "secret".into(),
            key: key_from_hex(&"ab".repeat(32)).unwrap(),
            path: dir.join("library.youtube-device.enc"),
        };
        fs::write(&config.path, b"legacy file must not be imported").unwrap();
        let account = load_account(&config, 1).unwrap();
        assert!(account.refresh.is_none());
        assert!(!account.reauthorization_required);
        save_token(&config, 1, "one").ok().unwrap();
        save_token(&config, 2, "two").ok().unwrap();
        assert_eq!(
            load_account(&config, 1).unwrap().refresh.as_deref(),
            Some("one")
        );
        assert_eq!(
            load_account(&config, 2).unwrap().refresh.as_deref(),
            Some("two")
        );
        fs::remove_file(credential_path(&config, 1)).unwrap();
        assert!(load_account(&config, 1).unwrap().refresh.is_none());
        assert_eq!(
            load_account(&config, 2).unwrap().refresh.as_deref(),
            Some("two")
        );
        assert!(config.path.exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn saved_token_with_wrong_key_allows_reauthorization() {
        let dir =
            std::env::temp_dir().join(format!("media-hub-youtube-test-{}", random().ok().unwrap()));
        fs::create_dir(&dir).unwrap();
        let mut config = Settings {
            id: "client".into(),
            secret: "secret".into(),
            key: key_from_hex(&"ab".repeat(32)).unwrap(),
            path: dir.join("library.youtube-device.enc"),
        };
        save_token(&config, 1, "old token").ok().unwrap();
        let path = credential_path(&config, 1);
        let original = fs::read(&path).unwrap();
        config.key = key_from_hex(&"cd".repeat(32)).unwrap();
        save_token(&config, 2, "other profile").ok().unwrap();

        let account = load_account(&config, 1).unwrap();
        assert!(account.refresh.is_none());
        assert!(account.reauthorization_required);
        assert_eq!(fs::read(&path).unwrap(), original);

        save_token(&config, 1, "new token").ok().unwrap();
        let account = load_account(&config, 1).unwrap();
        assert_eq!(account.refresh.as_deref(), Some("new token"));
        assert!(!account.reauthorization_required);
        assert_eq!(
            load_account(&config, 2).unwrap().refresh.as_deref(),
            Some("other profile")
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn local_queue_drops_expired_and_invalid_rows() {
        let now = QUEUE_TTL + 100;
        let input = json!([{"id":"abcdefghijk","added":now-1},{"id":"zzzzzzzzzzz","added":1},
            {"id":"invalid","added":now},{"id":"yyyyyyyyyyy","added":now+1}]);
        let rows = read_queue(Some(input.to_string()), now);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "abcdefghijk");
    }
    #[test]
    fn saved_youtube_ids_include_channels_and_old_watched_flags() {
        let channel = "UCaaaaaaaaaaaaaaaaaaaaaa".to_owned();
        let old = "aaaaaaaaaaa".to_owned();
        let recent = "bbbbbbbbbbb".to_owned();
        let ids = HashSet::from([channel.clone(), old.clone(), recent.clone(), "bad".into()]);
        let times = HashMap::from([(recent.clone(), 100)]);
        assert_eq!(
            library_ids(&ids, &times, true),
            vec![recent.clone(), old.clone()]
        );
        assert_eq!(library_ids(&ids, &HashMap::new(), false), vec![channel]);
        assert!(
            video_row(&json!({"id":"abcdefghijk","snippet":{"title":"Saved video"}})).is_some()
        );
    }
    #[test]
    fn channel_video_counts_distinguish_zero_and_missing() {
        assert_eq!(
            public_video_count(&json!({"statistics":{"videoCount":"12345"}})),
            Some(12345)
        );
        assert_eq!(
            public_video_count(&json!({"statistics":{"videoCount":"0"}})),
            Some(0)
        );
        assert_eq!(public_video_count(&json!({"statistics":{}})), None);
        assert_eq!(
            public_video_count(&json!({"statistics":{"videoCount":"unknown"}})),
            None
        );
    }
    #[test]
    fn start_from_video_uses_publication_order_and_applies_to_later_pages_once() {
        let db = media_hub_library::Library::open(":memory:").unwrap();
        let profile = db.profile("portal", "one").unwrap();
        let other = db.profile("portal", "two").unwrap();
        let channel = "UC1234567890123456789012";
        let upload = |id: &str, date: &str| json!({"id":id,"published":date,"channel_id":channel});
        let target = "bbbbbbbbbbb";
        let rows = vec![
            upload("ccccccccccc", "2025-01-02"),
            upload("aaaaaaaaaaa", "2025-01-03"),
            upload(target, "2025-01-02"),
            json!({"id":"ddddddddddd","published":"2025-01-01","channel_id":"other"}),
        ];
        db.set_preference(
            profile,
            WATCHED_KEY,
            &json!([target, "aaaaaaaaaaa", "ddddddddddd"]).to_string(),
        )
        .unwrap();
        db.set_preference(
            profile,
            QUEUE_KEY,
            &queue_json(&[Queued {
                id: "ccccccccccc".into(),
                added: epoch(),
            }]),
        )
        .unwrap();
        assert!(
            apply_video_starts(&db, profile, &rows, Some(("other", target)))
                .unwrap()
                .is_none()
        );
        let (mut watched, starts) =
            apply_video_starts(&db, profile, &rows, Some((channel, target)))
                .unwrap()
                .unwrap();
        assert_eq!(
            watched,
            HashSet::from(["ccccccccccc".into(), "ddddddddddd".into()])
        );
        assert!(read_ids(db.preference(profile, TRACKED_KEY).unwrap()).contains(channel));
        assert!(read_queue(db.preference(profile, QUEUE_KEY).unwrap(), epoch()).is_empty());
        assert!(db.preference(profile, PLAYED_KEY).unwrap().is_none());
        assert!(db.preference(other, STARTS_KEY).unwrap().is_none());
        assert!(starts[channel].pending(&watched));
        watched.remove("ccccccccccc");
        watched.insert(target.into());
        assert!(!starts[channel].pending(&watched));
        db.set_preference(profile, WATCHED_KEY, &json!(watched).to_string())
            .unwrap();
        let (updated, _) = apply_video_starts(
            &db,
            profile,
            &[
                rows[0].clone(),
                rows[2].clone(),
                upload("eeeeeeeeeee", "2025-01-01"),
                upload("fffffffffff", "2025-01-04"),
            ],
            None,
        )
        .unwrap()
        .unwrap();
        watched.insert("eeeeeeeeeee".into());
        assert_eq!(updated, watched);
        let (reset, _) = apply_video_starts(&db, profile, &rows, Some((channel, "aaaaaaaaaaa")))
            .unwrap()
            .unwrap();
        assert!(reset.contains(target) && reset.contains("ccccccccccc"));
    }

    #[test]
    fn profile_flags_and_upload_dates() {
        let ids = read_ids(Some(r#"["abcdefghijk","zzzzzzzzzzz"]"#.into()));
        assert!(ids.contains("abcdefghijk"));
        assert!(!ids.contains("missing"));
        assert!(read_ids(Some("invalid".into())).is_empty());
        assert!(valid_video("abcdefghijk"));
        assert!(!valid_video("../abcdefgh"));
        let upload = video_row(&json!({"snippet":{"title":"Video","resourceId":{"videoId":"abcdefghijk"},
            "publishedAt":"2025-02-02T00:00:00Z"},"contentDetails":{"videoPublishedAt":"2025-01-01T00:00:00Z"}})).unwrap();
        assert_eq!(upload["published"], "2025-01-01T00:00:00Z");
    }
    #[test]
    fn device_response_never_exposes_device_code() {
        let now = Instant::now();
        let pending = Pending {
            device_code: "secret".into(),
            user_code: "ABCD-EFGH".into(),
            url: "https://www.google.com/device".into(),
            until: now + Duration::from_secs(60),
            next_poll: now + Duration::from_secs(5),
            interval: Duration::from_secs(5),
        };
        let status = device_status(&pending);
        assert_eq!(status["user_code"], "ABCD-EFGH");
        assert!(status.get("device_code").is_none());
        assert!(!status.to_string().contains("secret"));
    }

    #[test]
    fn subscription_views_keep_watched_latest_and_filter_channels_not_videos() {
        let a = "UCaaaaaaaaaaaaaaaaaaaaaa";
        let b = "UCbbbbbbbbbbbbbbbbbbbbbb";
        let feed = json!({"latest":[{"id":"aaaaaaaaaaa","channel_id":a,"published":"2026-12-10"},
            {"id":"bbbbbbbbbbb","channel_id":b,"published":"2026-12-09"}],
            "items":[{"id":"ccccccccccc","channel_id":a,"published":"2026-12-01"}]});
        let watched = HashSet::from(["aaaaaaaaaaa".to_owned()]);
        let favorites = HashSet::from([a.to_owned(), "bbbbbbbbbbb".to_owned()]);
        let all = latest_subscription_items(&feed, &watched, &favorites, false);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["watched"], true);
        assert_eq!(all[0]["id"], "aaaaaaaaaaa");
        let only = latest_subscription_items(&feed, &watched, &favorites, true);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0]["id"], "aaaaaaaaaaa");
        assert!(only.iter().all(|row| row.get("favorite").is_none()));
    }
    #[test]
    fn watch_next_uses_publication_order_and_skips_older_gaps() {
        let mut uploads = vec![
            json!({"id":"aaaaaaaaaaa","published":"2026-12-07"}),
            json!({"id":"bbbbbbbbbbb","published":"2026-12-08"}),
            json!({"id":"ccccccccccc","published":"2026-12-09"}),
            json!({"id":"ddddddddddd","published":"2026-12-10"}),
        ];
        sort_uploads(&mut uploads);
        assert_eq!(next_upload(&uploads, None).unwrap()["id"], "ddddddddddd");
        assert_eq!(
            next_upload(&uploads, Some(&uploads[2])).unwrap()["id"],
            "ccccccccccc"
        );
        assert!(next_upload(&uploads, Some(&uploads[0])).is_none());
        let older = json!({"id":"eeeeeeeeeee","published":"2026-12-06"});
        assert_eq!(
            next_upload(&uploads, Some(&older)).unwrap()["id"],
            "aaaaaaaaaaa"
        );
    }
    #[test]
    fn rfc3339_timestamps_parse_utc_and_offsets() {
        assert_eq!(parse_rfc3339_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_seconds("2026-12-10T12:30:00Z"),
            Some(1796905800)
        );
        assert_eq!(
            parse_rfc3339_seconds("2026-12-10T14:30:00.500+02:00"),
            Some(1796905800)
        );
        assert_eq!(parse_rfc3339_seconds("2026-12-10"), Some(1796860800));
        assert_eq!(parse_rfc3339_seconds("invalid"), None);
    }
}
