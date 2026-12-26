//! Background scanner, status/control routes, and Range file streaming for
//! administrator-configured, read-only local libraries.
use crate::{
    api::{self, Error, Result},
    config::{LocalLibraryAccess, LocalLibraryRoot},
    state::{App, Shared},
};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use media_hub_core::local_library::{self, Discovery, FileIdentity};
use media_hub_library::{
    local_library_namespace, LocalCatalogItem, LocalEpisodeRow, LocalMediaFile, LocalRootBatch,
    LocalSeasonRow,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::sync::mpsc;

const MAX_LOCAL_ENTRIES: usize = 50_000;
const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug)]
struct JobRecord {
    job_id: String,
    account: String,
    state: &'static str,
    examined: usize,
    skipped: usize,
    count: usize,
    code: Option<&'static str>,
    cancel: Arc<AtomicBool>,
    committing: Arc<AtomicBool>,
}

struct ScanCommand {
    account: String,
    root: LocalLibraryRoot,
    cancel: Arc<AtomicBool>,
    committing: Arc<AtomicBool>,
}

pub struct LocalScanner {
    next_id: AtomicU64,
    jobs: Mutex<HashMap<(String, String), JobRecord>>,
    tx: Mutex<Option<mpsc::UnboundedSender<ScanCommand>>>,
}

impl Default for LocalScanner {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalScanner {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            jobs: Mutex::new(HashMap::new()),
            tx: Mutex::new(None),
        }
    }

    /// Starts the single background worker once an `Arc<App>` exists.
    pub fn start(&self, app: &Shared) {
        let mut guard = self.tx.lock().unwrap();
        if guard.is_some() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<ScanCommand>();
        *guard = Some(tx);
        drop(guard);

        let weak = Arc::downgrade(app);
        tokio::spawn(async move {
            while let Some(cmd) = rx.recv().await {
                let Some(app) = weak.upgrade() else {
                    break;
                };
                run_one_scan(app, cmd).await;
            }
        });
    }

    /// Queues a scan for `(account, root)`, coalescing if already queued or running.
    /// Returns `(job_id, state)`.
    pub fn enqueue(
        &self,
        app: &Shared,
        account: &str,
        root: LocalLibraryRoot,
    ) -> (String, &'static str) {
        self.start(app);
        let key = (account.to_owned(), root.id.clone());
        let mut jobs = self.jobs.lock().unwrap();
        if let Some(existing) = jobs.get(&key) {
            if matches!(existing.state, "queued" | "running" | "canceling") {
                return (existing.job_id.clone(), existing.state);
            }
        }
        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let job_id = format!("local-{}-{seq}", root.id);
        let cancel = Arc::new(AtomicBool::new(false));
        let committing = Arc::new(AtomicBool::new(false));
        jobs.insert(
            key,
            JobRecord {
                job_id: job_id.clone(),
                account: account.to_owned(),
                state: "queued",
                examined: 0,
                skipped: 0,
                count: 0,
                code: None,
                cancel: cancel.clone(),
                committing: committing.clone(),
            },
        );
        drop(jobs);
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(ScanCommand {
                account: account.to_owned(),
                root,
                cancel,
                committing,
            });
        }
        (job_id, "queued")
    }

    fn snapshot(&self, account: &str, root: &str) -> Option<JobRecord> {
        self.jobs
            .lock()
            .unwrap()
            .get(&(account.to_owned(), root.to_owned()))
            .cloned()
    }

    fn update<F: FnOnce(&mut JobRecord)>(&self, account: &str, root: &str, f: F) {
        if let Some(rec) = self
            .jobs
            .lock()
            .unwrap()
            .get_mut(&(account.to_owned(), root.to_owned()))
        {
            f(rec);
        }
    }

    fn cancel_job(&self, account: &str, job_id: &str) -> std::result::Result<&'static str, StatusCode> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(rec) = jobs
            .values_mut()
            .find(|r| r.account == account && r.job_id == job_id)
        else {
            return Err(StatusCode::NOT_FOUND);
        };
        if !matches!(rec.state, "queued" | "running" | "canceling") {
            return Err(StatusCode::CONFLICT);
        }
        if rec.committing.load(Ordering::Acquire) {
            return Err(StatusCode::CONFLICT);
        }
        rec.cancel.store(true, Ordering::Release);
        rec.state = "canceling";
        Ok("canceling")
    }
}

async fn run_one_scan(app: Shared, cmd: ScanCommand) {
    let account = cmd.account.clone();
    let root_id = cmd.root.id.clone();
    let ns = local_library_namespace(&account);
    if cmd.cancel.load(Ordering::Acquire) {
        app.local_scanner.update(&account, &root_id, |r| {
            r.state = "canceled";
            r.code = Some("canceled");
        });
        return;
    }
    app.local_scanner.update(&account, &root_id, |r| {
        r.state = "running";
        r.code = None;
    });

    // Read previous files for stable rename/replacement ID assignment.
    let ns_prev = ns.clone();
    let root_prev = root_id.clone();
    let prev_files = app
        .reads
        .run(move |db| db.local_files_for_root(&ns_prev, &root_prev))
        .await
        .unwrap_or_default();

    let path = cmd.root.path.clone();
    let kind = cmd.root.kind.clone();
    let cancel_bg = cmd.cancel.clone();
    let discovered = tokio::task::spawn_blocking(move || {
        local_library::discover(&path, &kind, Some(&cancel_bg), MAX_LOCAL_ENTRIES)
    })
    .await;

    let discovery = match discovered {
        Ok(Ok(d)) => d,
        Ok(Err(msg)) => {
            let canceled = cmd.cancel.load(Ordering::Acquire) || msg == "Scan canceled";
            let code = if canceled {
                "canceled"
            } else if msg.contains("ignore") {
                "invalid_ignore"
            } else if msg.contains("limit") {
                "limit_exceeded"
            } else {
                "root_unavailable"
            };
            app.local_scanner.update(&account, &root_id, |r| {
                r.state = if canceled { "canceled" } else { "failed" };
                r.code = Some(code);
            });
            if !canceled && code == "root_unavailable" {
                let ns_u = ns.clone();
                let rid_u = root_id.clone();
                let rkind_u = cmd.root.kind.clone();
                let changed = app
                    .store
                    .run(move |db| {
                        db.set_local_root_availability(&ns_u, &rid_u, &rkind_u, false, Some(code))
                    })
                    .await
                    .unwrap_or(false);
                if changed {
                    publish_event(&app, &account);
                }
            }
            return;
        }
        Err(_) => {
            app.local_scanner.update(&account, &root_id, |r| {
                r.state = "failed";
                r.code = Some("scan_failed");
            });
            return;
        }
    };

    if cmd.cancel.load(Ordering::Acquire) {
        app.local_scanner.update(&account, &root_id, |r| {
            r.state = "canceled";
            r.code = Some("canceled");
        });
        return;
    }

    // Recheck mount identity right before committing so a swapped mount never commits.
    let recheck_path = cmd.root.path.clone();
    let recheck = tokio::task::spawn_blocking(move || local_library::root_identity(&recheck_path))
        .await
        .ok()
        .and_then(|r| r.ok());
    let Some(root_id_meta) = recheck.filter(|id| Some(*id) == discovery.root_identity) else {
        app.local_scanner.update(&account, &root_id, |r| {
            r.state = "failed";
            r.code = Some("root_unavailable");
        });
        return;
    };

    let (examined, skipped) = (discovery.examined, discovery.skipped);
    let batch = build_batch(&cmd.root.id, &cmd.root.kind, discovery, &prev_files);
    let count = batch.items.len();

    cmd.committing.store(true, Ordering::Release);
    let ns_pub = ns.clone();
    let root_id_pub = root_id.clone();
    let label_pub = cmd.root.label.clone();
    let kind_pub = cmd.root.kind.clone();
    let result = app
        .store
        .run(move |db| {
            db.publish_local_root(
                &ns_pub,
                &root_id_pub,
                &label_pub,
                &kind_pub,
                root_id_meta.dev,
                root_id_meta.ino,
                examined,
                skipped,
                &batch,
            )
        })
        .await;
    cmd.committing.store(false, Ordering::Release);

    match result {
        Ok((_gen, changed)) => {
            app.local_scanner.update(&account, &root_id, |r| {
                r.state = "completed";
                r.examined = examined;
                r.skipped = skipped;
                r.count = count;
                r.code = None;
            });
            if changed {
                publish_event(&app, &account);
            }
        }
        Err(_) => {
            app.local_scanner.update(&account, &root_id, |r| {
                r.state = "failed";
                r.code = Some("commit_failed");
            });
        }
    }
}

fn publish_event(app: &App, account: &str) {
    app.events
        .publish_catalog(account.to_owned(), "local-library", None);
}

fn build_batch(
    root_id: &str,
    _kind: &str,
    discovery: Discovery,
    prev_files: &[LocalMediaFile],
) -> LocalRootBatch {
    let mut by_path: HashMap<&str, &LocalMediaFile> = HashMap::new();
    let mut by_ident: HashMap<(u64, u64, u64, i64), Vec<&LocalMediaFile>> = HashMap::new();
    for f in prev_files {
        if f.role == "video" {
            by_path.insert(f.path.as_str(), f);
            by_ident
                .entry((f.dev, f.ino, f.size, f.modified))
                .or_default()
                .push(f);
        }
    }

    let resolve_version = |path: &str, ident: FileIdentity, prefix: &str| -> String {
        if let Some(prev) = by_path.get(path) {
            if prev.dev == ident.dev
                && prev.ino == ident.ino
                && prev.size == ident.size
                && prev.modified == ident.modified
            {
                return prev.version_id.clone();
            }
            // Unrelated replacement at the same path gets a fresh ID.
            return local_library::opaque(
                prefix,
                &format!("{root_id}:{path}:{}:{}:{}", ident.dev, ident.ino, ident.modified),
            );
        }
        if let Some(matches) = by_ident.get(&(ident.dev, ident.ino, ident.size, ident.modified)) {
            if matches.len() == 1 {
                // Unambiguous same-root rename preserves version ID.
                return matches[0].version_id.clone();
            }
        }
        local_library::opaque(
            prefix,
            &format!("{root_id}:{path}:{}:{}:{}", ident.dev, ident.ino, ident.modified),
        )
    };

    let resolve_parent_item = |versions: &[local_library::DiscoveredVersion], prefix: &str, fallback_seed: &str| -> String {
        // Preserve item ID if any surviving version already maps to an item ID.
        let mut candidates = HashSet::new();
        for v in versions {
            if let Some(prev) = by_path.get(v.relative.as_str()) {
                if prev.dev == v.identity.dev
                    && prev.ino == v.identity.ino
                    && prev.size == v.identity.size
                    && prev.modified == v.identity.modified
                {
                    candidates.insert(prev.item_id.as_str());
                }
            } else if let Some(matches) = by_ident.get(&(v.identity.dev, v.identity.ino, v.identity.size, v.identity.modified)) {
                if matches.len() == 1 {
                    candidates.insert(matches[0].item_id.as_str());
                }
            }
        }
        if candidates.len() == 1 {
            return (*candidates.iter().next().unwrap()).to_owned();
        }
        local_library::opaque(prefix, fallback_seed)
    };

    let mut batch = LocalRootBatch::default();

    for movie in discovery.movies {
        let fallback_seed = if let Some(first) = movie.versions.first() {
            format!(
                "{root_id}:m:{}:{}:{}:{}",
                movie.folder, first.identity.dev, first.identity.ino, first.identity.modified
            )
        } else {
            format!("{root_id}:m:{}", movie.folder)
        };
        let item_id = resolve_parent_item(&movie.versions, "m", &fallback_seed);
        let mut version_meta = Vec::new();
        for v in &movie.versions {
            let version_id = resolve_version(&v.relative, v.identity, "v");
            version_meta.push(json!({"id": version_id, "label": v.label, "mime": v.mime}));
            batch.files.push(LocalMediaFile {
                root: root_id.to_owned(),
                path: v.relative.clone(),
                kind: "movie".to_owned(),
                role: "video".to_owned(),
                item_id: item_id.clone(),
                parent_id: String::new(),
                season_id: String::new(),
                version_id,
                label: v.label.clone(),
                mime: v.mime.to_owned(),
                dev: v.identity.dev,
                ino: v.identity.ino,
                size: v.identity.size,
                modified: v.identity.modified,
                sidecar: movie.sidecar_stamp.clone(),
            });
        }
        for (role, path_opt) in [("poster", &movie.art.poster), ("backdrop", &movie.art.backdrop)] {
            if let Some(rel) = path_opt {
                batch.files.push(LocalMediaFile {
                    root: root_id.to_owned(),
                    path: rel.clone(),
                    kind: "movie".to_owned(),
                    role: role.to_owned(),
                    item_id: item_id.clone(),
                    parent_id: String::new(),
                    season_id: String::new(),
                    version_id: String::new(),
                    label: String::new(),
                    mime: String::new(),
                    dev: 0,
                    ino: 0,
                    size: 0,
                    modified: 0,
                    sidecar: movie.sidecar_stamp.clone(),
                });
            }
        }
        let meta = json!({
            "source": "local",
            "year": movie.year,
            "plot": movie.plot,
            "runtime": movie.runtime,
            "genres": movie.genres,
            "ids": {
                "imdb": movie.ids.imdb,
                "tmdb": movie.ids.tmdb,
                "tvdb": movie.ids.tvdb,
            },
            "versions": version_meta,
        });
        batch.items.push(LocalCatalogItem {
            id: item_id,
            title: movie.title,
            metadata: meta.to_string(),
        });
    }

    for show in discovery.shows {
        let show_id = local_library::opaque("s", &format!("{root_id}:s:{}", show.folder));
        for (role, path_opt) in [("poster", &show.art.poster), ("backdrop", &show.art.backdrop)] {
            if let Some(rel) = path_opt {
                batch.files.push(LocalMediaFile {
                    root: root_id.to_owned(),
                    path: rel.clone(),
                    kind: "series".to_owned(),
                    role: role.to_owned(),
                    item_id: show_id.clone(),
                    parent_id: String::new(),
                    season_id: String::new(),
                    version_id: String::new(),
                    label: String::new(),
                    mime: String::new(),
                    dev: 0,
                    ino: 0,
                    size: 0,
                    modified: 0,
                    sidecar: show.sidecar_stamp.clone(),
                });
            }
        }
        for season in show.seasons {
            let season_id =
                local_library::opaque("n", &format!("{root_id}:{}:season:{}", show.folder, season.season));
            let s_rank = season.season as i64;
            let s_meta = json!({
                "source": "local",
                "is_special": season.season == 0,
                "plot": season.plot,
            });
            batch.seasons.push(LocalSeasonRow {
                show_id: show_id.clone(),
                season_id: season_id.clone(),
                title: season.title,
                number: season.season.to_string(),
                rank: s_rank,
                metadata: s_meta.to_string(),
            });
            for (role, path_opt) in [("poster", &season.art.poster), ("backdrop", &season.art.backdrop)] {
                if let Some(rel) = path_opt {
                    batch.files.push(LocalMediaFile {
                        root: root_id.to_owned(),
                        path: rel.clone(),
                        kind: "season".to_owned(),
                        role: role.to_owned(),
                        item_id: season_id.clone(),
                        parent_id: show_id.clone(),
                        season_id: String::new(),
                        version_id: String::new(),
                        label: String::new(),
                        mime: String::new(),
                        dev: 0,
                        ino: 0,
                        size: 0,
                        modified: 0,
                        sidecar: String::new(),
                    });
                }
            }
            for ep in season.episodes {
                let fallback_seed = format!(
                    "{root_id}:{}:s{}e{}-{}",
                    show.folder, ep.season, ep.episode_start, ep.episode_end
                );
                let ep_id = resolve_parent_item(&ep.versions, "e", &fallback_seed);
                let mut version_meta = Vec::new();
                for v in &ep.versions {
                    let version_id = resolve_version(&v.relative, v.identity, "v");
                    version_meta.push(json!({"id": version_id, "label": v.label, "mime": v.mime}));
                    batch.files.push(LocalMediaFile {
                        root: root_id.to_owned(),
                        path: v.relative.clone(),
                        kind: "episode".to_owned(),
                        role: "video".to_owned(),
                        item_id: ep_id.clone(),
                        parent_id: show_id.clone(),
                        season_id: season_id.clone(),
                        version_id,
                        label: v.label.clone(),
                        mime: v.mime.to_owned(),
                        dev: v.identity.dev,
                        ino: v.identity.ino,
                        size: v.identity.size,
                        modified: v.identity.modified,
                        sidecar: ep.sidecar_stamp.clone(),
                    });
                }
                for (role, path_opt) in [
                    ("thumb", &ep.art.thumb),
                    ("poster", &ep.art.poster),
                    ("backdrop", &ep.art.backdrop),
                ] {
                    if let Some(rel) = path_opt {
                        batch.files.push(LocalMediaFile {
                            root: root_id.to_owned(),
                            path: rel.clone(),
                            kind: "episode".to_owned(),
                            role: role.to_owned(),
                            item_id: ep_id.clone(),
                            parent_id: show_id.clone(),
                            season_id: season_id.clone(),
                            version_id: String::new(),
                            label: String::new(),
                            mime: String::new(),
                            dev: 0,
                            ino: 0,
                            size: 0,
                            modified: 0,
                            sidecar: ep.sidecar_stamp.clone(),
                        });
                    }
                }
                let ep_meta = json!({
                    "source": "local",
                    "episode_start": ep.episode_start,
                    "episode_end": ep.episode_end,
                    "is_special": ep.is_special,
                    "plot": ep.plot,
                    "runtime": ep.runtime,
                    "ids": {
                        "imdb": ep.ids.imdb,
                        "tmdb": ep.ids.tmdb,
                        "tvdb": ep.ids.tvdb,
                    },
                    "versions": version_meta,
                });
                batch.episodes.push(LocalEpisodeRow {
                    show_id: show_id.clone(),
                    season_id: season_id.clone(),
                    episode_id: ep_id,
                    title: ep.title,
                    season_order: s_rank,
                    episode_order: ep.episode_start as i64,
                    ep_start: ep.episode_start,
                    ep_end: ep.episode_end,
                    is_special: ep.is_special,
                    metadata: ep_meta.to_string(),
                });
            }
        }
        let show_meta = json!({
            "source": "local",
            "year": show.year,
            "plot": show.plot,
            "runtime": show.runtime,
            "genres": show.genres,
            "ids": {
                "imdb": show.ids.imdb,
                "tmdb": show.ids.tmdb,
                "tvdb": show.ids.tvdb,
            },
        });
        batch.items.push(LocalCatalogItem {
            id: show_id,
            title: show.title,
            metadata: show_meta.to_string(),
        });
    }

    batch
}

pub async fn prune_and_startup_scan(app: &Shared) {
    app.local_scanner.start(app);
    for (account, roots) in &app.local_libraries {
        let ns = local_library_namespace(account);
        let active: Vec<String> = roots.iter().map(|r| r.id.clone()).collect();
        let ns_p = ns.clone();
        let _ = app
            .store
            .run(move |db| db.prune_removed_local_roots(&ns_p, &active))
            .await;
        for root in roots {
            app.local_scanner.enqueue(app, account, root.clone());
        }
    }
}

pub async fn roots(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let roots = app
        .local_libraries
        .get(&grant.account)
        .cloned()
        .unwrap_or_default();
    if grant.local_library == LocalLibraryAccess::None || roots.is_empty() {
        return Ok(Json(json!({"items": []})));
    }
    let ns = local_library_namespace(&grant.account);
    let states = app
        .reads
        .run(move |db| db.local_root_states(&ns))
        .await
        .unwrap_or_default();
    let state_map: HashMap<_, _> = states.into_iter().map(|s| (s.root.clone(), s)).collect();
    let is_manager = grant.local_library == LocalLibraryAccess::Manage;

    let mut items = Vec::with_capacity(roots.len());
    for root in roots {
        let path = root.path.clone();
        let fs_available = tokio::task::spawn_blocking(move || {
            local_library::root_identity(&path).is_ok()
        })
        .await
        .unwrap_or(false);
        let persisted = state_map.get(&root.id);
        let active_job = app.local_scanner.snapshot(&grant.account, &root.id);
        let state = active_job.as_ref().map(|j| j.state).unwrap_or("idle");
        let examined = active_job
            .as_ref()
            .map(|j| j.examined as u64)
            .filter(|&v| v > 0)
            .or_else(|| persisted.map(|s| s.examined))
            .unwrap_or(0);
        let skipped = active_job
            .as_ref()
            .map(|j| j.skipped as u64)
            .or_else(|| persisted.map(|s| s.skipped))
            .unwrap_or(0);
        let count = persisted.map(|s| s.count).unwrap_or(0);
        let last_success = persisted.and_then(|s| s.last_success);
        let code = active_job
            .as_ref()
            .and_then(|j| j.code)
            .or_else(|| persisted.and_then(|s| s.code.as_deref()));

        let mut obj = json!({
            "id": root.id,
            "label": root.label,
            "kind": root.kind,
            "available": fs_available,
            "count": count,
            "last_success": last_success,
            "state": state,
            "examined": examined,
            "skipped": skipped,
            "code": code,
        });
        if is_manager {
            if let Some(j) = active_job.filter(|j| matches!(j.state, "queued" | "running" | "canceling")) {
                obj["job"] = json!(j.job_id);
            }
        }
        items.push(obj);
    }
    Ok(Json(json!({"items": items})))
}

pub async fn scan(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Value>)> {
    let grant = api::auth(&app, &headers).await?;
    if grant.local_library != LocalLibraryAccess::Manage {
        return Err(Error::forbidden());
    }
    if !crate::config::valid_id(&id) {
        return Err(Error::invalid());
    }
    let root = app
        .local_libraries
        .get(&grant.account)
        .and_then(|r| r.iter().find(|r| r.id == id))
        .cloned()
        .ok_or_else(Error::missing)?;
    let (job, state) = app.local_scanner.enqueue(&app, &grant.account, root);
    Ok((StatusCode::ACCEPTED, Json(json!({"job": job, "state": state}))))
}

pub async fn cancel(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(job): Path<String>,
) -> Result<(StatusCode, Json<Value>)> {
    let grant = api::auth(&app, &headers).await?;
    if grant.local_library != LocalLibraryAccess::Manage {
        return Err(Error::forbidden());
    }
    match app.local_scanner.cancel_job(&grant.account, &job) {
        Ok(state) => Ok((StatusCode::ACCEPTED, Json(json!({"job": job, "state": state})))),
        Err(StatusCode::NOT_FOUND) => Err(Error::missing()),
        Err(_) => Err(Error::conflict()),
    }
}

/// Streams a verified, already-opened local media file with HTTP byte-range support.
/// Handles full 200, single-range 206, and unsatisfiable 416 responses cleanly.
pub fn stream_file(mut file: File, mime: &str, size: u64, headers: &HeaderMap) -> Response {
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (status, start, end, content_range) = if let Some(raw) = range_header {
        match parse_byte_range(raw, size) {
            Some((s, e)) => (
                StatusCode::PARTIAL_CONTENT,
                s,
                e,
                Some(format!("bytes {s}-{e}/{size}")),
            ),
            None => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                    .body(Body::empty())
                    .expect("static 416 headers");
            }
        }
    } else if size == 0 {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, "0")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Body::empty())
            .expect("static 200 empty headers");
    } else {
        (StatusCode::OK, 0, size - 1, None)
    };

    if file.seek(SeekFrom::Start(start)).is_err() {
        return Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::empty())
            .expect("static 500 headers");
    }
    let total_len = end - start + 1;
    let stream = futures_util::stream::unfold((file, total_len), |(mut f, mut rem)| async move {
        if rem == 0 {
            return None;
        }
        let to_read = rem.min(CHUNK_SIZE as u64) as usize;
        let mut buf = vec![0u8; to_read];
        match f.read(&mut buf) {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                rem -= n as u64;
                Some((Ok::<_, std::io::Error>(axum::body::Bytes::from(buf)), (f, rem)))
            }
            Err(e) => Some((Err(e), (f, 0))),
        }
    });

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, total_len.to_string())
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(cr) = content_range {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }
    builder.body(Body::from_stream(stream)).expect("static stream headers")
}

fn parse_byte_range(header_value: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header_value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || size == 0 {
        return None;
    }
    let (start_str, end_str) = spec.split_once('-')?;
    if start_str.is_empty() {
        let suffix: u64 = end_str.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = size.saturating_sub(suffix);
        return Some((start, size - 1));
    }
    let start: u64 = start_str.trim().parse().ok()?;
    if start >= size {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        size - 1
    } else {
        let parsed: u64 = end_str.trim().parse().ok()?;
        if parsed < start {
            return None;
        }
        parsed.min(size - 1)
    };
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_byte_range_handles_206_and_416_cases() {
        assert_eq!(parse_byte_range("bytes=10-19", 1024), Some((10, 19)));
        assert_eq!(parse_byte_range("bytes=1024-", 1024), None);
        assert_eq!(parse_byte_range("bytes=1000-", 1024), Some((1000, 1023)));
        assert_eq!(parse_byte_range("bytes=-16", 1024), Some((1008, 1023)));
        assert_eq!(parse_byte_range("bytes=50-40", 1024), None);
    }
}
