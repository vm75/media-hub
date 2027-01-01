use media_hub_core::{
    playback::StreamLimit,
    portal_settings::{write_private_file, PortalSettings},
    Command, Event, PortalSender, Store,
};
use media_hub_library::portal_account_key;
use media_hub_providers::stalker::{Config, Stalker};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
};
use tokio::sync::{mpsc, oneshot, Mutex, Semaphore};

const MAX_PORTALS_PER_ACCOUNT: usize = 16;

#[derive(Clone)]
pub struct PortalEntry {
    pub id: String,
    pub label: String,
    pub settings: PortalSettings,
    pub config: Config,
    pub identity: String,
    pub browser_media_origins: Vec<reqwest::Url>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredPortal {
    id: String,
    label: String,
    settings: PortalSettings,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ManagedPortals {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_key: Option<String>,
    active: String,
    primary_label: String,
    extra: Vec<StoredPortal>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalInput {
    pub label: String,
    pub url: String,
    pub mac: String,
    #[serde(default)]
    pub mag520: bool,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub device_id2: Option<String>,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub prehash: Option<String>,
    #[serde(default)]
    pub hw_version_2: Option<String>,
    #[serde(default)]
    pub adid: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub hw_version: Option<String>,
    #[serde(default)]
    pub image_version: Option<String>,
    #[serde(default)]
    pub portal_version: Option<String>,
    #[serde(default)]
    pub media_user_agent: Option<String>,
    #[serde(default)]
    pub allow_http_media: bool,
    #[serde(default)]
    pub allow_multiple_streams: Option<bool>,
}

#[derive(Debug)]
pub enum PortalConfigError {
    Invalid(&'static str, String),
    Duplicate,
    Limit,
    Busy,
    Forbidden,
    Storage,
    Portal,
}

struct PortalRuntime {
    account_key: String,
    primary_id: String,
    settings_path: PathBuf,
    managed_path: PathBuf,
    allowed_media_origins: Vec<String>,
    active_id: String,
    entries: Vec<PortalEntry>,
    remote_revision: u64,
}

pub struct Portal {
    pub key: String,
    legacy_owner: Option<String>,
    store: Store,
    catalog_profiles: std::sync::Mutex<HashMap<(String, i64), i64>>,
    pub(crate) metadata:
        crate::scheduler::Flights<((String, u64), String, String), axum::Json<Value>>,
    pub(crate) epg: crate::scheduler::Flights<((String, u64), String, bool), axum::Json<Value>>,
    pub(crate) guides: crate::scheduler::Flights<((String, u64), String, String), Value>,
    pub(crate) series:
        crate::scheduler::Flights<((String, u64), String, crate::media::SeriesRead), usize>,
    pub(crate) series_jobs: crate::catalog_jobs::Jobs,
    pub(crate) watch_next_jobs: crate::catalog_jobs::Jobs,
    pub(crate) archive_sync: Arc<Semaphore>,
    runtime: RwLock<PortalRuntime>,
    pub commands: PortalSender,
    pub stream_limit: Arc<StreamLimit>,
    pub saved_media: Mutex<()>,
    pub catalog_sync: Arc<Semaphore>,
    pub(crate) catalog_jobs: crate::catalog_jobs::Jobs,
    pub(crate) catalog_flights: crate::scheduler::Flights<crate::catalog_jobs::Key, usize>,
    pub favorite_sync: tokio::sync::Notify,
    connected: AtomicBool,
    connecting: AtomicBool,
    state: Arc<crate::scheduler::Scheduler<Connection>>,
}

pub struct Connection {
    pub connected: bool,
    events: mpsc::UnboundedReceiver<Event>,
}

fn managed_path(settings_path: &Path) -> PathBuf {
    let mut name = settings_path
        .file_name()
        .map(|value| value.to_os_string())
        .unwrap_or_else(|| "portal.json".into());
    name.push(".managed.json");
    settings_path.with_file_name(name)
}

fn clean_override(value: Option<&str>) -> std::result::Result<Option<String>, PortalConfigError> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 256 || trimmed.chars().any(char::is_control) {
        return Err(PortalConfigError::Invalid(
            "invalid_portal",
            "Request header overrides must be 256 characters or fewer without control characters."
                .into(),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn clean_secret(
    incoming: Option<&str>,
    existing: Option<&str>,
) -> std::result::Result<String, PortalConfigError> {
    let selected = match incoming.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => value,
        None => existing.unwrap_or("").trim(),
    };
    if selected.len() > 256 || selected.chars().any(char::is_control) {
        return Err(PortalConfigError::Invalid(
            "invalid_portal",
            "Device identity fields must be 256 characters or fewer without control characters."
                .into(),
        ));
    }
    Ok(selected.to_owned())
}

fn build_entry(
    id: String,
    label: String,
    settings: PortalSettings,
    allowed_media_origins: &[String],
) -> std::result::Result<PortalEntry, String> {
    let config = settings
        .config()
        .map_err(|_| "Invalid portal URL".to_owned())?;
    let endpoint = config
        .portal_endpoint()
        .map_err(|_| "Invalid portal endpoint".to_owned())?;
    let identity = portal_account_key(endpoint.as_str(), &config.mac);
    Stalker::new(config.clone()).map_err(|_| "Invalid portal device configuration".to_owned())?;
    let browser_media_origins = crate::browser_media::origins(&endpoint, allowed_media_origins)?;
    Ok(PortalEntry {
        id,
        label,
        settings,
        config,
        identity,
        browser_media_origins,
    })
}

fn validate_entry(
    id: String,
    input: PortalInput,
    existing: Option<&PortalSettings>,
    allowed_media_origins: &[String],
) -> std::result::Result<PortalEntry, PortalConfigError> {
    let label = input.label.trim().to_owned();
    if label.is_empty() || label.len() > 128 || label.chars().any(char::is_control) {
        return Err(PortalConfigError::Invalid(
            "invalid_portal",
            "Enter a portal name (1–128 characters).".into(),
        ));
    }
    let endpoint = input.url.trim().to_owned();
    let parsed = reqwest::Url::parse(&endpoint).ok();
    let is_http = parsed.as_ref().is_some_and(|url| url.scheme() == "http");
    if parsed.as_ref().is_none_or(|url| {
        !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
    }) {
        return Err(PortalConfigError::Invalid(
            "invalid_portal",
            "Enter an HTTP or HTTPS portal URL without credentials, a query, or a fragment.".into(),
        ));
    }
    let mac = input.mac.trim().to_owned();
    let mac_bytes = mac.as_bytes();
    if mac_bytes.len() != 17
        || !mac_bytes.iter().enumerate().all(|(i, b)| {
            if i % 3 == 2 {
                *b == b':'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Err(PortalConfigError::Invalid(
            "invalid_portal",
            "Enter a valid MAC address (six colon-separated hex pairs).".into(),
        ));
    }
    let settings = PortalSettings {
        endpoint,
        mac,
        serial: clean_secret(input.serial.as_deref(), existing.map(|s| s.serial.as_str()))?,
        device_id: clean_secret(
            input.device_id.as_deref(),
            existing.map(|s| s.device_id.as_str()),
        )?,
        device_id2: clean_secret(
            input.device_id2.as_deref(),
            existing.map(|s| s.device_id2.as_str()),
        )?,
        signature: clean_secret(
            input.signature.as_deref(),
            existing.map(|s| s.signature.as_str()),
        )?,
        prehash: clean_secret(
            input.prehash.as_deref(),
            existing.map(|s| s.prehash.as_str()),
        )?,
        hw_version_2: clean_secret(
            input.hw_version_2.as_deref(),
            existing.map(|s| s.hw_version_2.as_str()),
        )?,
        adid: clean_secret(input.adid.as_deref(), existing.map(|s| s.adid.as_str()))?,
        profile: existing
            .map(|s| s.profile.clone())
            .unwrap_or_else(|| "Default".into()),
        profile_id: existing.and_then(|s| s.profile_id),
        mag520: input.mag520,
        timezone: clean_override(input.timezone.as_deref())?,
        user_agent: clean_override(input.user_agent.as_deref())?,
        hw_version: clean_override(input.hw_version.as_deref())?,
        image_version: clean_override(input.image_version.as_deref())?,
        portal_version: clean_override(input.portal_version.as_deref())?,
        media_user_agent: clean_override(input.media_user_agent.as_deref())?,
        allow_http_media: is_http && input.allow_http_media,
        allow_multiple_streams: input
            .allow_multiple_streams
            .or_else(|| existing.and_then(|settings| settings.allow_multiple_streams)),
    };
    if settings.mag520 {
        let serial_ok = settings.serial.len() == 13
            && settings.serial.bytes().all(|c| c.is_ascii_alphanumeric());
        let dev_ok = settings.device_id.len() == 64
            && settings.device_id.bytes().all(|c| c.is_ascii_hexdigit());
        let prehash_ok =
            settings.prehash.len() == 40 && settings.prehash.bytes().all(|c| c.is_ascii_hexdigit());
        let required_ok = [
            &settings.device_id2,
            &settings.signature,
            &settings.hw_version_2,
        ]
        .iter()
        .all(|s| !s.trim().is_empty());
        if !serial_ok || !dev_ok || !prehash_ok || !required_ok {
            return Err(PortalConfigError::Invalid(
                "invalid_portal",
                "MAG520 / STBEmu requires Serial number (13 alphanumeric), Device ID (64 hex), Prehash (40 hex), Device ID 2, Signature, and Hardware version 2.".into(),
            ));
        }
    }
    build_entry(id, label, settings, allowed_media_origins)
        .map_err(|msg| PortalConfigError::Invalid("invalid_portal", msg))
}

fn new_portal_id(existing: &[PortalEntry]) -> std::result::Result<String, PortalConfigError> {
    for _ in 0..8 {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| PortalConfigError::Storage)?;
        let candidate = format!(
            "portal_{}",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        if !existing.iter().any(|entry| entry.id == candidate) {
            return Ok(candidate);
        }
    }
    Err(PortalConfigError::Storage)
}

fn persist_runtime(
    runtime: &PortalRuntime,
    write_primary_settings: bool,
) -> std::result::Result<(), PortalConfigError> {
    if write_primary_settings {
        if let Some(primary) = runtime
            .entries
            .iter()
            .find(|entry| entry.id == runtime.primary_id)
        {
            primary
                .settings
                .save_plain(&runtime.settings_path)
                .map_err(|_| PortalConfigError::Storage)?;
        }
    }
    let primary_label = runtime
        .entries
        .iter()
        .find(|entry| entry.id == runtime.primary_id)
        .map(|entry| entry.label.clone())
        .unwrap_or_default();
    let extra: Vec<StoredPortal> = runtime
        .entries
        .iter()
        .filter(|entry| entry.id != runtime.primary_id)
        .map(|entry| StoredPortal {
            id: entry.id.clone(),
            label: entry.label.clone(),
            settings: entry.settings.clone(),
        })
        .collect();
    let managed = ManagedPortals {
        account_key: Some(runtime.account_key.clone()),
        active: runtime.active_id.clone(),
        primary_label,
        extra,
    };
    let bytes = serde_json::to_vec(&managed).map_err(|_| PortalConfigError::Storage)?;
    write_private_file(&runtime.managed_path, &bytes).map_err(|_| PortalConfigError::Storage)?;
    Ok(())
}

pub fn load_account_entries(
    account_id: String,
    account_label: String,
    settings_path: &Path,
    allowed_media_origins: &[String],
) -> std::result::Result<(String, String, PathBuf, Vec<PortalEntry>), String> {
    let primary_settings: PortalSettings = crate::config::private_json(settings_path)?;
    let managed_file = managed_path(settings_path);
    let managed: Option<ManagedPortals> = if managed_file.exists() {
        Some(crate::config::private_json(&managed_file)?)
    } else {
        None
    };
    let primary_label = managed
        .as_ref()
        .map(|m| m.primary_label.clone())
        .filter(|label| !label.trim().is_empty() && label.len() <= 128)
        .unwrap_or(account_label);
    let mut entries = vec![build_entry(
        account_id.clone(),
        primary_label,
        primary_settings,
        allowed_media_origins,
    )?];
    if let Some(managed) = &managed {
        if managed.extra.len() >= MAX_PORTALS_PER_ACCOUNT {
            return Err("Too many managed portals configured".into());
        }
        for stored in &managed.extra {
            if !crate::config::valid_id(&stored.id)
                || stored.label.trim().is_empty()
                || stored.label.len() > 128
                || entries.iter().any(|entry| entry.id == stored.id)
            {
                return Err("Invalid or duplicate managed portal entry".into());
            }
            entries.push(build_entry(
                stored.id.clone(),
                stored.label.clone(),
                stored.settings.clone(),
                allowed_media_origins,
            )?);
        }
    }
    let account_key = managed
        .as_ref()
        .and_then(|m| m.account_key.clone())
        .filter(|key| !key.trim().is_empty())
        .unwrap_or_else(|| entries[0].identity.clone());
    let active_id = managed
        .map(|m| m.active)
        .filter(|id| entries.iter().any(|entry| entry.id == *id))
        .unwrap_or(account_id);
    Ok((account_key, active_id, managed_file, entries))
}

impl Portal {
    pub fn new(
        key: String,
        primary_id: String,
        settings_path: PathBuf,
        managed_path: PathBuf,
        allowed_media_origins: Vec<String>,
        active_id: String,
        entries: Vec<PortalEntry>,
        legacy_owner: Option<String>,
        store: Store,
    ) -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::unbounded_channel();
        let worker_store = store.clone();
        std::thread::Builder::new()
            .name("media-hub-portal".into())
            .spawn(move || media_hub_core::worker_with_store(Some(worker_store), receiver, events))
            .expect("portal worker");
        let runtime = PortalRuntime {
            account_key: key.clone(),
            primary_id,
            settings_path,
            managed_path,
            allowed_media_origins,
            active_id,
            entries,
            remote_revision: getrandom::u64().unwrap_or_else(|_| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as u64
            }),
        };
        let allow_multiple = Self::active_entry(&runtime)
            .settings
            .allow_multiple_streams
            .unwrap_or(true);
        Self {
            key,
            legacy_owner,
            store,
            catalog_profiles: Default::default(),
            metadata: Default::default(),
            epg: Default::default(),
            guides: crate::scheduler::Flights::new(),
            series: crate::scheduler::Flights::new(),
            series_jobs: Default::default(),
            watch_next_jobs: Default::default(),
            archive_sync: Arc::new(Semaphore::new(1)),
            runtime: RwLock::new(runtime),
            commands,
            stream_limit: Arc::new(StreamLimit::new(allow_multiple)),
            saved_media: Mutex::new(()),
            catalog_sync: Arc::new(Semaphore::new(1)),
            catalog_jobs: Default::default(),
            catalog_flights: Default::default(),
            favorite_sync: tokio::sync::Notify::new(),
            connected: AtomicBool::new(false),
            connecting: AtomicBool::new(false),
            state: crate::scheduler::Scheduler::new(Connection {
                connected: false,
                events: incoming,
            }),
        }
    }

    pub fn try_lock(&self) -> Option<crate::scheduler::Guard<Connection>> {
        let lock = self.state.try_lock();
        if lock.is_none() {
            media_hub_core::diagnostics::log(format_args!("portal lock busy"));
        }
        lock
    }

    fn read_runtime(&self) -> std::sync::RwLockReadGuard<'_, PortalRuntime> {
        self.runtime.read().unwrap_or_else(|e| e.into_inner())
    }

    fn active_entry(runtime: &PortalRuntime) -> &PortalEntry {
        runtime
            .entries
            .iter()
            .find(|entry| entry.id == runtime.active_id)
            .unwrap_or(&runtime.entries[0])
    }

    pub(crate) fn archive_scope(&self) -> String {
        Self::active_entry(&self.read_runtime()).identity.clone()
    }

    pub(crate) fn catalog_namespace(&self) -> String {
        let runtime = self.read_runtime();
        media_hub_library::catalog_namespace(
            &self.key,
            &Self::active_entry(&runtime).identity,
            self.legacy_owner.as_deref(),
        )
    }

    pub(crate) async fn mapped_profile(&self, namespace: &str, logical: i64) -> Result<i64, String> {
        if namespace == self.key {
            return Ok(logical);
        }
        let key = (namespace.to_owned(), logical);
        if let Some(profile) = self.catalog_profiles.lock().unwrap().get(&key).copied() {
            return Ok(profile);
        }
        let (account, ns) = (self.key.clone(), namespace.to_owned());
        let profile = self
            .store
            .run(move |db| db.catalog_profile(&account, &ns, logical))
            .await?;
        let mut cache = self.catalog_profiles.lock().unwrap();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, profile);
        Ok(profile)
    }

    pub(crate) async fn bind_catalog(
        &self,
        profile: i64,
        base_profile: i64,
    ) -> Result<crate::state::CatalogBinding, String> {
        let (scope, account) = {
            let runtime = self.read_runtime();
            let identity = Self::active_entry(&runtime).identity.clone();
            let account = media_hub_library::catalog_namespace(
                &self.key,
                &identity,
                self.legacy_owner.as_deref(),
            );
            ((identity, runtime.remote_revision), account)
        };
        let profile = self.mapped_profile(&account, profile).await?;
        let base_profile = self.mapped_profile(&account, base_profile).await?;
        if self.remote_scope() != scope {
            return Err("Portal changed while authorizing catalog".into());
        }
        Ok(crate::state::CatalogBinding {
            scope,
            account,
            profile,
            base_profile,
        })
    }

    pub(crate) fn remote_scope(&self) -> (String, u64) {
        let runtime = self.read_runtime();
        (
            Self::active_entry(&runtime).identity.clone(),
            runtime.remote_revision,
        )
    }

    /// Hold the runtime read guard through a catalog commit to prevent a switch
    /// or active configuration replacement between the generation check and write.
    pub(crate) fn with_catalog_scope<T>(
        &self,
        expected: &(String, u64),
        write: impl FnOnce() -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Option<T>> {
        let runtime = self.read_runtime();
        if Self::active_entry(&runtime).identity != expected.0
            || runtime.remote_revision != expected.1
        {
            return Ok(None);
        }
        let result = write();
        drop(runtime);
        result.map(Some)
    }

    pub fn artwork_base(&self) -> String {
        Self::active_entry(&self.read_runtime())
            .config
            .endpoint
            .to_string()
    }

    pub fn browser_media_origins(&self) -> Vec<reqwest::Url> {
        Self::active_entry(&self.read_runtime())
            .browser_media_origins
            .clone()
    }

    pub fn allow_http_media(&self) -> bool {
        Self::active_entry(&self.read_runtime())
            .settings
            .allow_http_media
    }

    fn update_stream_limit(&self, runtime: &PortalRuntime) {
        self.stream_limit.set_allow_multiple(
            Self::active_entry(runtime)
                .settings
                .allow_multiple_streams
                .unwrap_or(true),
        );
    }

    pub fn has_entry(&self, id: &str) -> bool {
        self.read_runtime()
            .entries
            .iter()
            .any(|entry| entry.id == id)
    }

    pub fn identities(&self, exclude_entry: Option<&str>) -> Vec<String> {
        self.read_runtime()
            .entries
            .iter()
            .filter(|entry| exclude_entry != Some(entry.id.as_str()))
            .map(|entry| entry.identity.clone())
            .collect()
    }

    pub fn list_summaries(&self, can_manage: bool) -> Vec<Value> {
        let connected = self.connected.load(Ordering::Acquire);
        let connecting = self.connecting.load(Ordering::Acquire);
        let runtime = self.read_runtime();
        runtime
            .entries
            .iter()
            .map(|entry| {
                let active = entry.id == runtime.active_id;
                json!({
                    "id": entry.id,
                    "label": entry.label,
                    "url": entry.settings.endpoint,
                    "active": active,
                    "catalog_generation": runtime.remote_revision.to_string(),
                    "connected": active && connected,
                    "busy": active && connecting,
                    "can_manage": can_manage,
                    "allow_http_media": entry.settings.allow_http_media,
                    "allow_multiple_streams": entry.settings.allow_multiple_streams.unwrap_or(true),
                })
            })
            .collect()
    }

    pub fn inspect(&self, id: &str) -> Option<Value> {
        let runtime = self.read_runtime();
        let entry = runtime.entries.iter().find(|entry| entry.id == id)?;
        let s = &entry.settings;
        Some(json!({
            "id": entry.id,
            "label": entry.label,
            "url": s.endpoint,
            "mac": s.mac,
            "mag520": s.mag520,
            "timezone": s.timezone,
            "user_agent": s.user_agent,
            "hw_version": s.hw_version,
            "image_version": s.image_version,
            "portal_version": s.portal_version,
            "media_user_agent": s.media_user_agent,
            "allow_http_media": s.allow_http_media,
            "allow_multiple_streams": s.allow_multiple_streams.unwrap_or(true),
            "configured": {
                "serial": !s.serial.is_empty(),
                "device_id": !s.device_id.is_empty(),
                "device_id2": !s.device_id2.is_empty(),
                "signature": !s.signature.is_empty(),
                "prehash": !s.prehash.is_empty(),
                "hw_version_2": !s.hw_version_2.is_empty(),
                "adid": !s.adid.is_empty(),
            }
        }))
    }

    pub fn entry_connection(&self, id: &str) -> Option<Value> {
        let connected = self.connected.load(Ordering::Acquire);
        let connecting = self.connecting.load(Ordering::Acquire);
        let runtime = self.read_runtime();
        if !runtime.entries.iter().any(|entry| entry.id == id) {
            return None;
        }
        let active = id == runtime.active_id;
        Some(json!({
            "connected": active && connected,
            "busy": active && connecting,
        }))
    }

    pub(crate) fn try_background_lock(&self) -> Option<crate::scheduler::Guard<Connection>> {
        self.state.try_lock()
    }

    pub(crate) async fn background_lock(&self) -> crate::scheduler::Guard<Connection> {
        loop {
            if let Some(guard) = self
                .state
                .acquire(crate::scheduler::Priority::Background)
                .await
            {
                return guard;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }

    /// A catalog page waiting in the background queue is promoted immediately
    /// when a browsing client joins it. Dropping the old ticket removes it.
    pub(crate) async fn catalog_lock(
        &self,
        key: &crate::catalog_jobs::Key,
        background: bool,
    ) -> crate::api::Result<crate::scheduler::Guard<Connection>> {
        use crate::{api::Error, scheduler::Priority};
        loop {
            let changed = self.catalog_jobs.changed();
            if self.remote_scope() != (key.0.clone(), key.1) {
                return Err(Error::missing());
            }
            if !self.catalog_jobs.demanded(key) {
                return Err(Error::catalog_canceled());
            }
            let priority = if background && !self.catalog_jobs.interested(key) {
                Priority::Background
            } else {
                Priority::Catalog
            };
            tokio::select! {
                _=changed=>continue,
                guard=self.state.acquire(priority)=>{
                    if let Some(guard)=guard{return Ok(guard);}
                    if priority!=Priority::Background{return Err(Error::busy());}
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }
    pub(crate) async fn watch_next_lock(
        &self,
    ) -> Result<crate::scheduler::Guard<Connection>, crate::api::Error> {
        self.state
            .acquire(crate::scheduler::Priority::WatchNext)
            .await
            .ok_or_else(crate::api::Error::busy)
    }

    pub(crate) async fn interactive_lock(
        &self,
    ) -> Result<crate::scheduler::Guard<Connection>, crate::api::Error> {
        self.state
            .acquire(crate::scheduler::Priority::Interactive)
            .await
            .ok_or_else(crate::api::Error::busy)
    }

    pub async fn lock(&self) -> Result<crate::scheduler::Guard<Connection>, crate::api::Error> {
        self.state
            .acquire(crate::scheduler::Priority::Read)
            .await
            .ok_or_else(crate::api::Error::busy)
    }

    pub async fn playback_lock(
        &self,
    ) -> Result<crate::scheduler::Guard<Connection>, crate::api::Error> {
        self.state
            .acquire(crate::scheduler::Priority::Playback)
            .await
            .ok_or_else(crate::api::Error::busy)
    }

    pub async fn connect(&self, state: &mut Connection, profile: i64) -> Result<(), String> {
        let account = self.catalog_namespace();
        // The worker's physical account is the final provider-identity check.
        let cached = self
            .catalog_profiles
            .lock()
            .unwrap()
            .iter()
            .any(|((namespace, _), mapped)| namespace == &account && *mapped == profile);
        let authorized = if cached {
            account.clone()
        } else {
            self.store
                .run(move |db| db.profile_account(profile))
                .await?
        };
        if authorized != account {
            return Err("Connect to this title's portal first".into());
        }
        if state.connected {
            self.connected.store(true, Ordering::Release);
            return Ok(());
        }
        struct ConnectingGuard<'a>(&'a AtomicBool);
        impl Drop for ConnectingGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        self.connecting.store(true, Ordering::Release);
        let _guard = ConnectingGuard(&self.connecting);
        let config = Self::active_entry(&self.read_runtime()).config.clone();
        let _trace = media_hub_core::diagnostics::Span::new("portal.connect");
        self.commands
            .send(Command::Connect {
                config,
                account: account.clone(),
                profile,
            })
            .map_err(|_| "Portal worker unavailable")?;
        match state.events.recv().await {
            Some(Event::Connected {
                account: connected_account,
                ..
            }) if connected_account == account => {
                state.connected = true;
                self.connected.store(true, Ordering::Release);
                Ok(())
            }
            Some(Event::ConnectFailed(reason)) => Err(reason),
            _ => Err("Portal connection failed".into()),
        }
    }

    pub async fn connect_entry(
        &self,
        id: &str,
        profile: i64,
    ) -> std::result::Result<(), PortalConfigError> {
        let mut state = self.try_lock().ok_or(PortalConfigError::Busy)?;
        let switching = {
            let runtime = self.read_runtime();
            if !runtime.entries.iter().any(|entry| entry.id == id) {
                return Err(PortalConfigError::Forbidden);
            }
            runtime.active_id != id
        };
        if switching {
            let mut runtime = self.runtime.write().unwrap_or_else(|e| e.into_inner());
            let previous = runtime.active_id.clone();
            runtime.active_id = id.to_owned();
            if persist_runtime(&runtime, false).is_err() {
                runtime.active_id = previous;
                return Err(PortalConfigError::Storage);
            }
            runtime.remote_revision = runtime.remote_revision.wrapping_add(1);
            self.update_stream_limit(&runtime);
            let _ = self.commands.send(Command::Disconnect);
            state.connected = false;
            self.connected.store(false, Ordering::Release);
        }
        let binding = self
            .bind_catalog(profile, profile)
            .await
            .map_err(|_| PortalConfigError::Storage)?;
        self.connect(&mut state, binding.profile)
            .await
            .map_err(|_| PortalConfigError::Portal)
    }

    pub async fn disconnect_entry(&self, id: &str) -> std::result::Result<bool, PortalConfigError> {
        let mut state = self.try_lock().ok_or(PortalConfigError::Busy)?;
        let active = {
            let runtime = self.read_runtime();
            if !runtime.entries.iter().any(|entry| entry.id == id) {
                return Err(PortalConfigError::Forbidden);
            }
            runtime.active_id == id
        };
        if active && state.connected {
            let _ = self.commands.send(Command::Disconnect);
            state.connected = false;
            self.connected.store(false, Ordering::Release);
        }
        Ok(false)
    }

    pub fn create_entry(
        &self,
        input: PortalInput,
        other_identities: &HashSet<String>,
    ) -> std::result::Result<Value, PortalConfigError> {
        let mut runtime = self.runtime.write().unwrap_or_else(|e| e.into_inner());
        if runtime.entries.len() >= MAX_PORTALS_PER_ACCOUNT {
            return Err(PortalConfigError::Limit);
        }
        let id = new_portal_id(&runtime.entries)?;
        let entry = validate_entry(id.clone(), input, None, &runtime.allowed_media_origins)?;
        if other_identities.contains(&entry.identity)
            || runtime
                .entries
                .iter()
                .any(|existing| existing.identity == entry.identity)
        {
            return Err(PortalConfigError::Duplicate);
        }
        let summary = json!({
            "id": entry.id,
            "label": entry.label,
            "url": entry.settings.endpoint,
            "active": false,
            "connected": false,
            "busy": false,
            "can_manage": true,
            "allow_http_media": entry.settings.allow_http_media,
            "allow_multiple_streams": entry.settings.allow_multiple_streams.unwrap_or(true),
        });
        runtime.entries.push(entry);
        if let Err(error) = persist_runtime(&runtime, false) {
            runtime.entries.pop();
            return Err(error);
        }
        Ok(summary)
    }

    pub async fn update_entry(
        &self,
        id: &str,
        input: PortalInput,
        other_identities: &HashSet<String>,
        profile: i64,
    ) -> std::result::Result<Value, PortalConfigError> {
        let mut state = self.try_lock().ok_or(PortalConfigError::Busy)?;
        let (reconnect, mut summary) = {
            let mut runtime = self.runtime.write().unwrap_or_else(|e| e.into_inner());
            let Some(index) = runtime.entries.iter().position(|entry| entry.id == id) else {
                return Err(PortalConfigError::Forbidden);
            };
            let updated = validate_entry(
                id.to_owned(),
                input,
                Some(&runtime.entries[index].settings),
                &runtime.allowed_media_origins,
            )?;
            if other_identities.contains(&updated.identity)
                || runtime
                    .entries
                    .iter()
                    .enumerate()
                    .any(|(i, existing)| i != index && existing.identity == updated.identity)
            {
                return Err(PortalConfigError::Duplicate);
            }
            let previous = runtime.entries[index].clone();
            let active = id == runtime.active_id;
            let write_primary = id == runtime.primary_id;
            let mut previous_connection = previous.settings.clone();
            previous_connection.allow_multiple_streams = updated.settings.allow_multiple_streams;
            let reconnect = active && state.connected && previous_connection != updated.settings;
            runtime.entries[index] = updated;
            if let Err(error) = persist_runtime(&runtime, write_primary) {
                runtime.entries[index] = previous;
                return Err(error);
            }
            if active {
                runtime.remote_revision = runtime.remote_revision.wrapping_add(1);
                self.update_stream_limit(&runtime);
            }
            if reconnect {
                let _ = self.commands.send(Command::Disconnect);
                state.connected = false;
                self.connected.store(false, Ordering::Release);
            }
            let current = &runtime.entries[index];
            let summary = json!({
                "id": current.id,
                "label": current.label,
                "url": current.settings.endpoint,
                "active": active,
                "connected": active && state.connected,
                "busy": false,
                "can_manage": true,
                "allow_http_media": current.settings.allow_http_media,
                "allow_multiple_streams": current.settings.allow_multiple_streams.unwrap_or(true),
            });
            (reconnect, summary)
        };
        if reconnect {
            if let Ok(binding) = self.bind_catalog(profile, profile).await {
                if self.connect(&mut state, binding.profile).await.is_ok() {
                    summary["connected"] = json!(true);
                }
            }
        }
        Ok(summary)
    }

    pub fn remove_entry(&self, id: &str) -> std::result::Result<(), PortalConfigError> {
        let mut state = self.try_lock().ok_or(PortalConfigError::Busy)?;
        let mut runtime = self.runtime.write().unwrap_or_else(|e| e.into_inner());
        if runtime.entries.len() <= 1 {
            return Err(PortalConfigError::Forbidden);
        }
        let Some(index) = runtime.entries.iter().position(|entry| entry.id == id) else {
            return Err(PortalConfigError::Forbidden);
        };
        let previous_entries = runtime.entries.clone();
        let previous_primary = runtime.primary_id.clone();
        let previous_active = runtime.active_id.clone();
        let was_active = id == runtime.active_id;
        let was_primary = id == runtime.primary_id;
        runtime.entries.remove(index);
        if was_primary {
            runtime.primary_id = runtime.entries[0].id.clone();
        }
        if was_active {
            runtime.active_id = runtime.entries[0].id.clone();
        }
        if let Err(error) = persist_runtime(&runtime, was_primary) {
            runtime.entries = previous_entries;
            runtime.primary_id = previous_primary;
            runtime.active_id = previous_active;
            return Err(error);
        }
        if was_active {
            runtime.remote_revision = runtime.remote_revision.wrapping_add(1);
            self.update_stream_limit(&runtime);
        }
        if was_active && state.connected {
            let _ = self.commands.send(Command::Disconnect);
            state.connected = false;
            self.connected.store(false, Ordering::Release);
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        let (reply, done) = oneshot::channel();
        if self.commands.send(Command::Shutdown(reply)).is_ok() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(10), done).await;
        }
    }
}
