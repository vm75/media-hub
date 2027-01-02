use crate::{
    config::{self, Config},
    portals::Portal,
};
use media_hub_core::Store;
use media_hub_library::Library;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use subtle::ConstantTimeEq;
use tokio::sync::{broadcast, watch};

#[derive(Clone)]
pub(crate) struct CatalogBinding {
    pub scope: (String, u64),
    pub account: String,
    pub profile: i64,
    pub base_profile: i64,
}

#[derive(Clone)]
pub struct Grant {
    pub client: String,
    pub account: String,
    pub profile: i64,
    pub base_profile: i64,
    pub profile_name: String,
    pub(crate) local_library: crate::config::LocalLibraryAccess,
    digest: [u8; 32],
    pub session_key: Option<[u8; 32]>,
    pub adult_session: Option<[u8; 32]>,
    pub(crate) catalog: Option<CatalogBinding>,
}
impl Grant {
    pub(crate) fn catalog_profile(&self) -> i64 {
        self.catalog.as_ref().expect("catalog-bound grant").profile
    }
    pub(crate) fn catalog_base_profile(&self) -> i64 {
        self.catalog
            .as_ref()
            .expect("catalog-bound grant")
            .base_profile
    }
    pub(crate) fn catalog_account(&self) -> &str {
        &self.catalog.as_ref().expect("catalog-bound grant").account
    }
    pub(crate) fn catalog_scope(&self) -> &(String, u64) {
        &self.catalog.as_ref().expect("catalog-bound grant").scope
    }
}

#[derive(Clone, Serialize)]
pub struct Event {
    pub revision: u64,
    pub account: String,
    pub profile: Option<i64>,
    pub topic: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<EventItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog_scope: Option<CatalogScope>,
}

#[derive(Clone, Serialize)]
struct EventItem {
    kind: &'static str,
    id: String,
}

#[derive(Clone, Serialize)]
struct CatalogScope {
    kind: &'static str,
    category: Option<String>,
}

#[derive(Clone)]
pub struct Events {
    tx: broadcast::Sender<Event>,
    revision: Arc<AtomicU64>,
}

impl Events {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(128);
        Self {
            tx,
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    // Call from the serialized Store job, only after the SQLite write commits.
    pub fn publish(&self, account: String, profile: Option<i64>, topic: &'static str) {
        self.emit(account, profile, topic, None, None);
    }

    pub fn publish_item(
        &self,
        account: String,
        profile: i64,
        topic: &'static str,
        kind: &'static str,
        id: String,
    ) {
        // Live IDs can identify channels hidden by the parental lock on another client.
        let item = matches!(kind, "movie" | "series").then_some(EventItem { kind, id });
        self.emit(account, Some(profile), topic, item, None);
    }

    pub fn publish_catalog(&self, account: String, kind: &'static str, category: Option<String>) {
        // Never publish restricted live-category identifiers to other clients.
        let category = if kind == "live" { None } else { category };
        self.emit(
            account,
            None,
            "catalog",
            None,
            Some(CatalogScope { kind, category }),
        );
    }

    fn emit(
        &self,
        account: String,
        profile: Option<i64>,
        topic: &'static str,
        item: Option<EventItem>,
        catalog_scope: Option<CatalogScope>,
    ) {
        let revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        media_hub_core::diagnostics::log(format_args!(
            "event publish topic={topic} revision={revision} scoped={}",
            profile.is_some()
        ));
        let _ = self.tx.send(Event {
            revision,
            account,
            profile,
            topic,
            item,
            catalog_scope,
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
}

pub struct App {
    pub youtube: crate::youtube::Youtube,
    pub login: crate::login::Login,
    pub parental: crate::parental::Parental,
    pub(crate) archive_cache: crate::archive::ArchiveCache,
    pub transfers: HashMap<String, media_hub_core::transfers::Transfers>,
    _transfer_root_lock: Option<std::fs::File>,
    pub store: Store,
    pub reads: Store,
    pub history_reads: Store,
    pub count_reads: Store,
    pub portals: HashMap<String, Arc<Portal>>,
    pub(crate) local_libraries: std::sync::RwLock<HashMap<String, Vec<crate::config::LocalLibraryRoot>>>,
    pub(crate) folders: crate::local_library::Folders,
    pub(crate) protected: Vec<std::path::PathBuf>,
    pub(crate) local_scanner: Arc<crate::local_library::LocalScanner>,
    pub(crate) grants: Vec<Grant>,
    pub channel_logos: crate::channel_logos::ChannelLogos,
    pub artwork: crate::artwork::ArtworkRelay,
    pub browser_media: Option<crate::browser_media::BrowserMedia>,
    pub sessions: crate::sessions::Sessions,
    pub(crate) remote: crate::remote::Runtime,
    pub events: Events,
    pub shutdown: watch::Sender<bool>,
}

pub type Shared = Arc<App>;

impl App {
    pub fn new(config: Config) -> Result<Shared, String> {
        let youtube = crate::youtube::Youtube::new(&config.database)?;
        let download_dir = std::env::var_os("MEDIA_HUB_DOWNLOAD_DIR").map(std::path::PathBuf::from);
        Self::new_with_services(
            config,
            download_dir,
            youtube,
            crate::remote::Settings::load()?,
        )
    }

    // Fixture configuration is explicit. Never mutate process environment
    // while Rust tests run concurrently or reuse an operator's credentials.
    #[cfg(test)]
    pub(crate) fn new_for_test(
        config: Config,
        download_dir: Option<std::path::PathBuf>,
    ) -> Result<Shared, String> {
        Self::new_with_services(
            config,
            download_dir,
            crate::youtube::Youtube::disabled()?,
            crate::remote::Settings::default(),
        )
    }

    fn new_with_services(
        mut config: Config,
        download_dir: Option<std::path::PathBuf>,
        youtube: crate::youtube::Youtube,
        remote_settings: crate::remote::Settings,
    ) -> Result<Shared, String> {
        if config.accounts.len() > 32 || config.clients.is_empty() || config.clients.len() > 128 {
            return Err("Invalid server configuration or account/client limits".into());
        }
        let mut accounts = HashMap::new();
        let mut keys = HashSet::new();
        let protected=config.accounts.iter().map(|a|&a.settings).chain([&config.database]).filter_map(|p|p.parent().map(|d|d.to_owned())).chain(config.web_ui.clone()).chain(download_dir.clone()).map(|p|p.canonicalize().unwrap_or(p)).collect();
        let mut configured_roots = Vec::new();
        let browser_media = config
            .web_ui
            .as_ref()
            .map(|_| crate::browser_media::BrowserMedia::new())
            .transpose()?;
        let artwork = crate::artwork::ArtworkRelay::new(&config.database)?;
        let migration = media_hub_core::diagnostics::Span::new("server.open_migrate_db");
        let mut library =
            Library::open(&config.database).map_err(|_| "Cannot migrate/open library")?;
        drop(migration);
        library.enable_server_favorites();
        for mut account in config.accounts {
            if library.local_imported(&account.id).map_err(|_|"Cannot check local import")? {
                account.local_libraries=library.local_categories(&account.id).map_err(|_|"Cannot read local categories")?.into_iter().map(|r|crate::config::LocalLibraryRoot{id:r.id,label:r.label,kind:r.kind,path:r.path}).collect();
            }
            if !config::valid_id(&account.id)
                || account.label.trim().is_empty()
                || account.label.len() > 128
                || accounts.contains_key(&account.id)
            {
                return Err("Invalid or duplicate account".into());
            }
            let mut root_ids = HashSet::new();
            for root in &account.local_libraries {
                if !config::valid_id(&root.id)
                    || root.label.trim().is_empty()
                    || root.label.len() > 128
                    || !matches!(root.kind.as_str(), "movie" | "series")
                    || !root.path.is_absolute()
                    || !root_ids.insert(root.id.clone())
                    || paths_overlap(&root.path, &config.database)
                    || paths_overlap(&root.path, &account.settings)
                    || config
                        .web_ui
                        .as_ref()
                        .is_some_and(|path| paths_overlap(&root.path, path))
                    || download_dir
                        .as_ref()
                        .is_some_and(|path| paths_overlap(&root.path, path))
                {
                    return Err("Invalid local library root".into());
                }
                if configured_roots
                    .iter()
                    .any(|other: &std::path::PathBuf| paths_overlap(&root.path, other))
                {
                    return Err("Overlapping local library roots".into());
                }
                configured_roots.push(root.path.clone());
            }
            for (i, left) in account.local_libraries.iter().enumerate() {
                for right in account.local_libraries.iter().skip(i + 1) {
                    if left.path.starts_with(&right.path) || right.path.starts_with(&left.path) {
                        return Err("Overlapping local library roots".into());
                    }
                }
            }
            let (account_key, active_id, managed_file, entries) =
                crate::portals::load_account_entries(
                    account.id.clone(),
                    account.label,
                    &account.settings,
                    &account.browser_media_origins,
                )?;
            for entry in &entries {
                if !keys.insert(entry.identity.clone()) {
                    return Err("Duplicate portal identity".into());
                }
            }
            accounts.insert(
                account.id,
                (
                    account_key,
                    account.settings,
                    managed_file,
                    account.browser_media_origins,
                    active_id,
                    entries,
                    account.local_libraries,
                ),
            );
        }

        let mut seen_clients = HashSet::new();
        let mut seen_tokens = HashSet::new();
        for client in &config.clients {
            if !config::valid_id(&client.id)
                || !config::valid_token(&client.token)
                || !seen_clients.insert(client.id.clone())
                || !seen_tokens.insert(token_digest(&client.token))
                || !accounts.contains_key(&client.account)
                || client.profile.trim().is_empty()
                || client.profile.len() > 128
            {
                return Err("Invalid or duplicate client grant".into());
            }
        }

        for (account,(key,_,_,_,_,_,roots)) in &accounts {
            library.migrate_local_playback(account,key).map_err(|_|"Cannot migrate local playback")?;
            let defs=roots.iter().map(|r|media_hub_library::LocalCategory{id:r.id.clone(),label:r.label.clone(),kind:r.kind.clone(),path:r.path.clone(),revision:1}).collect::<Vec<_>>();
            let access=config.clients.iter()
                .filter_map(|c| {
                    if &c.account != account { return None; }
                    let level = match c.local_library? {
                        crate::config::LocalLibraryAccess::None => 0,
                        crate::config::LocalLibraryAccess::Read => 1,
                        crate::config::LocalLibraryAccess::Manage => 3,
                    };
                    Some((c.id.as_str(), level))
                })
                .collect::<Vec<_>>();
            library.import_local_categories(account,&defs,&access).map_err(|_|"Cannot import local categories")?;
        }
        for client in &mut config.clients {
            use crate::config::LocalLibraryAccess::*;
            client.local_library=match library.local_access(&client.account,&client.id).map_err(|_|"Cannot load library access")? {1=>Some(Read),2|3=>Some(Manage),_=>Some(None)};
        }
        let mut legacy_owners = HashMap::new();
        for (id, (key, _, _, _, _, entries, _)) in &accounts {
            let known = (entries.len() == 1 && entries[0].identity == *key)
                .then(|| entries[0].identity.as_str());
            let owner = library
                .establish_catalog_owner(key, known)
                .map_err(|_| "Cannot establish catalog provenance")?;
            legacy_owners.insert(id.clone(), owner);
        }
        if remote_settings.mcp
            && library
                .remote_agents()
                .map_err(|_| "Cannot read remote agent credentials")?
                .is_empty()
        {
            return Err("MCP requires at least one provisioned remote agent".into());
        }
        let remote = crate::remote::Runtime::new(remote_settings)?;
        let mut grants = Vec::new();
        for client in config.clients {
            let key = &accounts[&client.account].0;
            // An explicitly supplied ID must already belong to this account.
            let profile = match client.profile_id {
                Some(id) => library
                    .profiles(key)
                    .map_err(|_| "Cannot read profiles")?
                    .into_iter()
                    .find(|p| p.id == id)
                    .ok_or("Profile outside account")?,
                None => library
                    .resolve_connection_profile(key, &client.id, &client.profile)
                    .map_err(|_| "Cannot create profile")?,
            };
            grants.push(Grant {
                client: client.id,
                account: client.account,
                profile: profile.id,
                base_profile: profile.id,
                profile_name: profile.name,
                digest: token_digest(&client.token),
                session_key: None,
                adult_session: None,
                catalog: None,
                local_library: client.local_library.unwrap_or(crate::config::LocalLibraryAccess::Manage),
            });
        }
        let mut migrated = HashSet::new();
        for grant in &grants {
            if migrated.insert(grant.account.clone()) {
                library
                    .migrate_shared_favorites(&accounts[&grant.account].0, grant.base_profile)
                    .map_err(|_| "Cannot migrate shared favourites")?;
                library
                    .migrate_collection_favorites(&accounts[&grant.account].0)
                    .map_err(|_| "Cannot migrate collection favourites")?;
            }
        }
        let bindings = grants
            .iter()
            .map(|grant| {
                (
                    grant.client.as_str(),
                    password_binding(grant, &accounts[&grant.account].0),
                )
            })
            .collect();
        let login = crate::login::Login::new(
            library
                .restore_client_sessions(&bindings)
                .map_err(|_| "Cannot restore password sessions")?,
        );
        let readers = media_hub_core::diagnostics::Span::new("server.open_readers");
        library
            .enable_server_wal()
            .map_err(|_| "Cannot enable SQLite WAL")?;
        let (reads, history_reads, count_reads) = if config.database.as_os_str() == ":memory:" {
            (None, None, None)
        } else {
            (
                Some(Store::named(
                    Library::open_server_reader(&config.database)
                        .map_err(|_| "Cannot open catalog reader")?,
                    "browse",
                )),
                Some(Store::named(
                    Library::open_server_reader(&config.database)
                        .map_err(|_| "Cannot open history reader")?,
                    "history",
                )),
                Some(Store::named(
                    Library::open_server_reader(&config.database)
                        .map_err(|_| "Cannot open counts reader")?,
                    "counts",
                )),
            )
        };
        let archive_cache = crate::archive::ArchiveCache::new(
            library
                .archive_availability()
                .map_err(|_| "Cannot restore archive availability")?,
        );
        let store = Store::named(library, "writer");
        let reads = reads.unwrap_or_else(|| store.clone());
        let history_reads = history_reads.unwrap_or_else(|| store.clone());
        let count_reads = count_reads.unwrap_or_else(|| store.clone());
        drop(readers);
        let mut local_libraries = HashMap::new();
        let portals: HashMap<_, _> = accounts
            .into_iter()
            .map(
                |(
                    id,
                    (key, settings_path, managed_path, allowed_origins, active_id, entries, roots),
                )| {
                    let owner = legacy_owners.remove(&id).flatten();
                    local_libraries.insert(id.clone(), roots);
                    (
                        id.clone(),
                        Arc::new(Portal::new(
                            key,
                            id,
                            settings_path,
                            managed_path,
                            allowed_origins,
                            active_id,
                            entries,
                            owner,
                            store.clone(),
                        )),
                    )
                },
            )
            .collect();
        let mut transfers = HashMap::new();
        let mut transfer_root_lock = None;
        if let Some(root) = download_dir {
            if !root.is_absolute() || config.database.as_os_str() == ":memory:" {
                return Err(
                    "Downloads require an absolute media directory and persistent database".into(),
                );
            }
            let mut directory = std::fs::DirBuilder::new();
            directory.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                directory.mode(0o700);
            }
            directory
                .create(&root)
                .map_err(|_| "Cannot create server download directory")?;
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join(".lock"))
                .map_err(|_| "Cannot open server download lock")?;
            lock.try_lock()
                .map_err(|_| "Download directory is already in use")?;
            transfer_root_lock = Some(lock);
            for (id, portal) in &portals {
                let worker = media_hub_core::transfers::Transfers::open_catalog_scoped(
                    root.clone(),
                    store.clone(),
                    portal.commands.clone(),
                    portal.key.clone(),
                    portal.stream_limit.clone(),
                )?;
                transfers.insert(id.clone(), worker);
            }
        }
        let (shutdown, _) = watch::channel(false);
        let sessions = grants
            .iter()
            .map(|grant| (grant.client.clone(), Default::default()))
            .collect();
        Ok(Arc::new(Self {
            youtube,
            login,
            remote,
            archive_cache,
            parental: crate::parental::Parental::new(),
            transfers,
            _transfer_root_lock: transfer_root_lock,
            store,
            reads,
            history_reads,
            count_reads,
            portals,
            local_libraries:std::sync::RwLock::new(local_libraries),
            folders:Default::default(),protected,
            local_scanner: Arc::new(crate::local_library::LocalScanner::new()),
            grants,
            sessions,
            browser_media,
            artwork,
            channel_logos: Default::default(),
            events: Events::new(),
            shutdown,
        }))
    }

    /// Deterministic default: the first configured grant on each account.
    pub fn default_grants(&self) -> Vec<Grant> {
        let mut seen = HashSet::new();
        self.grants
            .iter()
            .filter(|g| seen.insert(g.account.clone()))
            .cloned()
            .collect()
    }

    pub async fn youtube_profile_ids(&self) -> Vec<i64> {
        let scopes: Vec<_> = self
            .grants
            .iter()
            .map(|grant| {
                (
                    self.portal(grant).key.clone(),
                    grant.client.clone(),
                    grant.base_profile,
                )
            })
            .collect();
        self.reads
            .run(move |db| {
                let mut ids = HashSet::new();
                for (account, client, base) in scopes {
                    ids.extend(
                        db.connection_profiles(&account, &client, base)?
                            .into_iter()
                            .map(|profile| profile.id),
                    );
                }
                Ok::<_, rusqlite::Error>(ids.into_iter().collect())
            })
            .await
            .unwrap_or_default()
    }

    /// A replaced token, portal identity or base profile invalidates the old
    /// password credential; an administrator can set a new one with the new token.
    pub(crate) fn password_binding(&self, client: &str) -> Option<[u8; 32]> {
        let grant = self.grants.iter().find(|grant| grant.client == client)?;
        Some(password_binding(grant, &self.portals[&grant.account].key))
    }

    pub(crate) fn client_password_bindings(&self) -> Vec<(String, [u8; 32])> {
        self.grants
            .iter()
            .filter_map(|grant| {
                self.password_binding(&grant.client)
                    .map(|binding| (grant.client.clone(), binding))
            })
            .collect()
    }

    pub fn verify_client_token(&self, client: &str, token: &str) -> bool {
        if !config::valid_token(token) {
            return false;
        }
        let digest = token_digest(token);
        self.grants
            .iter()
            .any(|grant| grant.client == client && bool::from(grant.digest.ct_eq(&digest)))
    }

    pub fn authenticate(&self, token: &str) -> Option<Grant> {
        if !config::valid_token(token) {
            return None;
        }
        let digest = token_digest(token);
        let mut result = None;
        for grant in &self.grants {
            if bool::from(grant.digest.ct_eq(&digest)) {
                result = Some(grant.clone());
            }
        }
        if result.is_some() {
            return result;
        }
        let (client, key) = self.login.client(token)?;
        let mut grant = self
            .grants
            .iter()
            .find(|grant| grant.client == client)?
            .clone();
        grant.session_key = Some(key);
        Some(grant)
    }

    pub fn session_current(&self, grant: &Grant) -> bool {
        grant
            .session_key
            .as_ref()
            .is_none_or(|key| self.login.valid(key))
            && (grant.adult_session.is_none() || self.parental.current(grant))
    }

    /// Check only the enrollment owner's credential and login session. This is
    /// independent of whether a selected playback profile is still available.
    pub(crate) fn remote_owner_session_current(
        &self,
        device: &media_hub_library::RemoteDevice,
    ) -> bool {
        let Some(owner) = self
            .grants
            .iter()
            .find(|g| g.client == device.owner_client && g.base_profile == device.base_profile)
        else {
            return false;
        };
        let Some(binding) = self.password_binding(&owner.client) else {
            return false;
        };
        if !bool::from(binding.ct_eq(&device.owner_binding)) {
            return false;
        }
        let mut session = owner.clone();
        session.session_key = device.owner_session;
        self.session_current(&session)
    }

    /// Recover only a current enrolled owner's existing grant, with the
    /// selected profile verified against that exact connection and locked.
    pub(crate) async fn remote_owner_grant(
        &self,
        device: &media_hub_library::RemoteDevice,
        profile: i64,
    ) -> Option<Grant> {
        let mut grant = self
            .grants
            .iter()
            .find(|g| g.client == device.owner_client && g.base_profile == device.base_profile)?
            .clone();
        let binding = self.password_binding(&grant.client)?;
        if !bool::from(binding.ct_eq(&device.owner_binding)) {
            return None;
        }
        grant.session_key = device.owner_session;
        grant.adult_session = None;
        if !self.session_current(&grant) {
            return None;
        }
        let (account, client, base) = (
            self.portal(&grant).key.clone(),
            grant.client.clone(),
            grant.base_profile,
        );
        let selected = self
            .reads
            .run(move |db| db.connection_profiles(&account, &client, base))
            .await
            .ok()?
            .into_iter()
            .find(|p| p.id == profile)?;
        grant.profile = selected.id;
        grant.profile_name = selected.name;
        self.bind_catalog(grant).await.ok()
    }

    pub(crate) async fn bind_catalog(&self, mut grant: Grant) -> crate::api::Result<Grant> {
        grant.catalog = Some(
            self.portal(&grant)
                .bind_catalog(grant.profile, grant.base_profile)
                .await
                .map_err(|_| crate::api::Error::internal())?,
        );
        Ok(grant)
    }
    pub(crate) fn catalog_current(&self, grant: &Grant) -> bool {
        self.session_current(grant)
            && grant
                .catalog
                .as_ref()
                .is_some_and(|binding| self.portal(grant).remote_scope() == binding.scope)
    }

    pub fn portal(&self, grant: &Grant) -> Arc<Portal> {
        self.portals[&grant.account].clone()
    }

    pub(crate) fn other_portal_identities(
        &self,
        account_id: &str,
        exclude_entry: Option<&str>,
    ) -> HashSet<String> {
        let mut identities = HashSet::new();
        for (id, portal) in &self.portals {
            identities.extend(portal.identities(if id == account_id {
                exclude_entry
            } else {
                None
            }));
        }
        identities
    }

    pub async fn stop(&self) {
        self.shutdown.send_replace(true);
        crate::sessions::close_all(self).await;
        for worker in self.transfers.values() {
            worker.shutdown().await;
        }
        for portal in self.portals.values() {
            portal.shutdown().await;
        }
        self.store.flush();
    }
}

fn paths_overlap(left: &std::path::Path, right: &std::path::Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

fn password_binding(grant: &Grant, account_key: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"media-hub-client-password-v1");
    hash.update(grant.digest);
    hash.update(grant.base_profile.to_be_bytes());
    hash.update(account_key.as_bytes());
    hash.finalize().into()
}

fn token_digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}
