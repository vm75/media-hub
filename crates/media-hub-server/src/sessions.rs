//! Client-owned playback leases; provider commands and watch persistence stay in shared core.
use crate::{
    api::{self, Error, Result},
    media,
    portals::Portal,
    state::{App, Grant, Shared},
};
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap},
    response::IntoResponse,
    Json,
};
use media_hub_core::{playback::StreamPermit, Command, PlaybackSession, Selection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::{oneshot, watch, Mutex, OwnedSemaphorePermit, Semaphore};

const LEASE: Duration = Duration::from_secs(120);
pub type Sessions = HashMap<String, ClientSessions>;

#[derive(Default)]
pub struct ClientSessions {
    start: Mutex<()>,
    active: Mutex<HashMap<i64, Active>>,
}

pub struct LocalLease {
    pub root_path: std::path::PathBuf,
    pub relative: String,
    pub mime: String,
    pub identity: media_hub_core::local_library::FileIdentity,
}

pub struct Active {
    id: i64,
    portal: Arc<Portal>,
    link: Option<PlaybackSession>,
    saved: Option<std::path::PathBuf>,
    local: Option<LocalLease>,
    grant: Grant,
    last: Instant,
    progress: Progress,
    last_published: Option<Progress>,
    _account_slot: Option<StreamPermit>,
    request_key: Option<String>,
    selection: Start,
    descriptor: Value,
    browser: bool,
    relay: Option<Relay>,
}
struct Relay {
    ticket: [u8; 32],
    closed: watch::Sender<()>,
    requests: Arc<Semaphore>,
    resources: crate::browser_media::Resources,
    mpegts: Option<crate::browser_media::MpegtsIndex>,
}

impl Relay {
    fn new() -> Result<Self> {
        let mut ticket = [0; 32];
        getrandom::fill(&mut ticket).map_err(|_| Error::internal())?;
        Ok(Self {
            ticket,
            closed: watch::channel(()).0,
            requests: Arc::new(Semaphore::new(8)),
            resources: Default::default(),
            mpegts: None,
        })
    }

    fn path(&self, client: &str) -> String {
        let ticket: String = self
            .ticket
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("/api/v1/browser/stream/{client}/{ticket}")
    }

    fn saved_path(&self, client: &str) -> String {
        self.path(client)
            .replace("/browser/stream/", "/saved/stream/")
    }
}

async fn selection_allowed(app: &App, grant: &Grant, selection: &Start) -> bool {
    if selection.source.as_deref() == Some("local") {
        if !app.session_current(grant)||!crate::local_library::level(app,grant).await.is_ok_and(|level|level>0){return false}
        let (kind,id)=(selection.kind.clone(),selection.id.clone());
        let Ok(profile)=crate::local_library::profile(app,grant).await else{return false};
        return app.reads.run(move|db|db.entry(profile,&kind,&id)).await.is_ok_and(|e|e.is_some());
    }
    // Existing leases survive changes to stream limits and other same-provider settings.
    if !app.session_current(grant)
        || app.portal(grant).catalog_namespace() != grant.catalog_account()
    {
        return false;
    }
    if grant.adult_session.is_some() {
        return true;
    }
    if selection.kind == "saved" {
        let Ok(id) = selection.id.parse::<i64>() else {
            return false;
        };
        return crate::transfers::saved_visible(app, grant, id)
            .await
            .is_ok();
    }
    if matches!(selection.kind.as_str(), "live" | "catchup") {
        let (profile, id) = (grant.catalog_profile(), selection.id.clone());
        return app
            .reads
            .run(move |db| db.adult_channel(profile, &id))
            .await
            .is_ok_and(|adult| !adult);
    }
    true
}

pub async fn browser_stream(
    app: &App,
    client: &str,
    ticket: &str,
) -> Result<(
    reqwest::Url,
    String,
    Arc<Portal>,
    watch::Receiver<()>,
    OwnedSemaphorePermit,
    crate::browser_media::Resources,
    Option<crate::browser_media::MpegtsIndex>,
)> {
    let mut bytes = [0; 32];
    if ticket.len() != bytes.len() * 2 || !ticket.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::missing());
    }
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&ticket[index * 2..index * 2 + 2], 16)
            .map_err(|_| Error::missing())?;
    }
    let slot = app
        .sessions
        .get(client)
        .ok_or_else(Error::missing)?
        .active
        .lock()
        .await;
    let active = stream_for_ticket(&slot, &bytes).ok_or_else(Error::missing)?;
    if !selection_allowed(app, &active.grant, &active.selection).await {
        return Err(Error::missing());
    }
    let relay = active.relay.as_ref().ok_or_else(Error::missing)?;
    let permit = relay
        .requests
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    let playback = active.link.as_ref().ok_or_else(Error::missing)?.playback();
    Ok((
        playback.url.clone(),
        playback.media_user_agent.clone(),
        active.portal.clone(),
        relay.closed.subscribe(),
        permit,
        relay.resources.clone(),
        relay.mpegts,
    ))
}

pub async fn saved_in_use(app: &App, account: &str, id: i64) -> Result<bool> {
    for slot in app.sessions.values() {
        let slot = slot.active.try_lock().map_err(|_| Error::busy())?;
        if slot.values().any(|active| {
            active.grant.account == account
                && active.selection.kind == "saved"
                && active.selection.id.parse::<i64>() == Ok(id)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub async fn local_stream(
    app: &App,
    client: &str,
    ticket: &str,
) -> Result<(
    LocalLease,
    watch::Receiver<()>,
    OwnedSemaphorePermit,
)> {
    let mut bytes = [0u8; 32];
    if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::missing());
    }
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&ticket[i * 2..i * 2 + 2], 16).map_err(|_| Error::missing())?;
    }
    let slot = app
        .sessions
        .get(client)
        .ok_or_else(Error::missing)?
        .active
        .lock()
        .await;
    let active = stream_for_ticket(&slot, &bytes).ok_or_else(Error::missing)?;
    if !selection_allowed(app, &active.grant, &active.selection).await {
        return Err(Error::missing());
    }
    let local = active.local.as_ref().ok_or_else(Error::missing)?;
    if !app.local_libraries.read().unwrap().get(&active.grant.account).is_some_and(|roots|roots.iter().any(|root|root.path==local.root_path)){return Err(Error::missing())}
    let relay = active.relay.as_ref().ok_or_else(Error::missing)?;
    let permit = relay
        .requests
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    Ok((
        LocalLease {
            root_path: local.root_path.clone(),
            relative: local.relative.clone(),
            mime: local.mime.clone(),
            identity: local.identity,
        },
        relay.closed.subscribe(),
        permit,
    ))
}

pub async fn saved_stream(
    app: &App,
    client: &str,
    ticket: &str,
) -> Result<(
    std::path::PathBuf,
    watch::Receiver<()>,
    OwnedSemaphorePermit,
)> {
    let mut bytes = [0u8; 32];
    if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::missing());
    }
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&ticket[i * 2..i * 2 + 2], 16).map_err(|_| Error::missing())?;
    }
    let slot = app
        .sessions
        .get(client)
        .ok_or_else(Error::missing)?
        .active
        .lock()
        .await;
    let active = stream_for_ticket(&slot, &bytes).ok_or_else(Error::missing)?;
    if !selection_allowed(app, &active.grant, &active.selection).await {
        return Err(Error::missing());
    }
    let path = active.saved.as_ref().ok_or_else(Error::missing)?;
    let relay = active.relay.as_ref().ok_or_else(Error::missing)?;
    let permit = relay
        .requests
        .clone()
        .try_acquire_owned()
        .map_err(|_| Error::busy())?;
    Ok((path.clone(), relay.closed.subscribe(), permit))
}

fn stream_for_ticket<'a>(slot: &'a HashMap<i64, Active>, bytes: &[u8; 32]) -> Option<&'a Active> {
    slot.values().find(|active| {
        active.last.elapsed() < LEASE
            && active
                .relay
                .as_ref()
                .is_some_and(|relay| bool::from(relay.ticket.ct_eq(bytes)))
    })
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    position: i64,
    duration: i64,
    played: i64,
    #[serde(default)]
    finished: bool,
}
impl Progress {
    fn valid(self) -> bool {
        self.position >= 0 && self.duration >= 0 && self.played >= 0
    }
}
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    kind: String,
    id: String,
    season: Option<String>,
    episode: Option<String>,
    date: Option<String>,
    program: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    version: Option<String>,
}

pub async fn start(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<Start>,
) -> Result<impl IntoResponse> {
    start_playback(app, headers, q, false).await
}

pub async fn start_browser(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<Start>,
) -> Result<impl IntoResponse> {
    if app.browser_media.is_none() {
        return Err(Error::missing());
    }
    start_playback(app, headers, q, true).await
}

async fn start_playback(
    app: Shared,
    headers: HeaderMap,
    q: Start,
    browser: bool,
) -> Result<impl IntoResponse> {
    let mut grant = api::auth(&app, &headers).await?;
    if !matches!(
        q.kind.as_str(),
        "live" | "movie" | "series" | "catchup" | "saved"
    ) || (q.kind == "series") != (q.season.is_some() && q.episode.is_some())
        || (q.kind != "series" && (q.season.is_some() || q.episode.is_some()))
        || (q.kind == "catchup") != (q.date.is_some() && q.program.is_some())
        || (q.kind != "catchup" && (q.date.is_some() || q.program.is_some()))
    {
        return Err(Error::invalid());
    }
    if q.source.as_deref()==Some("local"){
        if !matches!(q.kind.as_str(),"movie"|"series"){return Err(Error::invalid())}
        if !selection_allowed(&app,&grant,&q).await{return Err(Error::missing())}
        let profile=crate::local_library::profile(&app,&grant).await?;
        grant.catalog.as_mut().ok_or_else(Error::internal)?.profile=profile;
    }
    let key = headers
        .get("idempotency-key")
        .map(|v| {
            v.to_str()
                .ok()
                .filter(|v| api::identifier(v) && v.len() <= 128)
                .map(str::to_owned)
                .ok_or_else(Error::invalid)
        })
        .transpose()?;
    let remote_request = key
        .as_deref()
        .and_then(|k| k.strip_prefix("remote:"))
        .map(str::to_owned);
    let remote_beginning = if let Some(request) = remote_request.as_deref() {
        if q.source.as_deref()==Some("local") || browser || !app.remote.settings.enabled || !crate::config::valid_id(request) {
            return Err(Error::forbidden());
        }
        grant.adult_session = None;
        crate::remote::authorization::validate_lease(
            &app,
            &grant,
            request,
            &q.kind,
            &q.id,
            q.season.as_deref(),
            q.episode.as_deref(),
        )
        .await
        .map_err(|_| Error::forbidden())?
    } else {
        false
    };
    // Metadata may stop between pages when a client leaves. Once link
    // resolution starts, the task still owns lease creation and cleanup.
    let (caller, mut abandoned) = oneshot::channel::<()>();
    let result = tokio::spawn(async move {
        let saved_portal = app.portal(&grant);
        let _saved_guard = if q.kind == "saved" { Some(saved_portal.saved_media.lock().await) } else { None };
        let sessions = &app.sessions[&grant.client];
        // Keep idempotent starts serialized while existing streams continue to serve media.
        let _start = sessions.start.lock().await;
        if let Some(request)=remote_request.as_deref(){
            crate::remote::authorization::validate_lease(&app,&grant,request,&q.kind,&q.id,q.season.as_deref(),q.episode.as_deref())
                .await.map_err(|_|Error::forbidden())?;
        }
        let mut slot = sessions.active.lock().await;
        if let Some(active) = slot.values_mut().find(|active| key.is_some() && active.request_key == key
            && active.grant.profile == grant.profile && active.grant.session_key == grant.session_key
            && active.grant.adult_session == grant.adult_session && active.grant.catalog_account()==grant.catalog_account()) {
            if active.selection != q || active.browser != browser { return Err(Error::conflict()); }
            if !selection_allowed(&app,&grant,&q).await { return Err(Error::missing()); }
            active.last=Instant::now();
            return Ok(active.descriptor.clone());
        }
        drop(slot);
        let _trace=media_hub_core::diagnostics::Span::new("playback.start");
        media_hub_core::diagnostics::log(format_args!("playback selection kind={}",q.kind));
        let selection=q.clone();
        let receipt=key.as_ref().map(|k|if grant.catalog_profile()==grant.profile {format!("{}:{k}",grant.client)}else{format!("{}:{}:{k}",grant.client,grant.catalog_profile())});
        let portal = app.portal(&grant);
        if q.source.as_deref() == Some("local") {
            if grant.local_library == crate::config::LocalLibraryAccess::None {
                return Err(Error::forbidden());
            }
            if !matches!(q.kind.as_str(), "movie" | "series") {
                return Err(Error::invalid());
            }
            let ns = media_hub_library::local_library_namespace(&grant.account);
            let kind_q = q.kind.clone();
            let id_q = q.id.clone();
            let season_q = q.season.clone();
            let ep_q = q.episode.clone();
            let ver_q = q.version.clone();
            let resolved = app
                .reads
                .run(move |db| {
                    db.resolve_local_playback(
                        &ns,
                        &kind_q,
                        &id_q,
                        season_q.as_deref(),
                        ep_q.as_deref(),
                        ver_q.as_deref(),
                    )
                })
                .await
                .map_err(|_| Error::internal())?;
            let f = match resolved {
                media_hub_library::LocalPlaybackResolution::Found(f) => f,
                media_hub_library::LocalPlaybackResolution::VersionRequired(_) => {
                    return Err(Error::version_required());
                }
                media_hub_library::LocalPlaybackResolution::Unavailable => {
                    return Err(Error::local_unavailable());
                }
                media_hub_library::LocalPlaybackResolution::Missing => {
                    return Err(Error::missing());
                }
            };
            let root_path = app
                .local_libraries.read().unwrap()
                .get(&grant.account)
                .and_then(|roots| roots.iter().find(|r| r.id == f.root))
                .map(|r| r.path.clone())
                .ok_or_else(Error::missing)?;
            let expected_identity = media_hub_core::local_library::FileIdentity {
                dev: f.dev,
                ino: f.ino,
                size: f.size,
                modified: f.modified,
            };
            let check_root = root_path.clone();
            let check_rel = f.path.clone();
            let opened = tokio::task::spawn_blocking(move || {
                media_hub_core::local_library::open_relative_with_identity(
                    &check_root,
                    std::path::Path::new(&check_rel),
                )
            })
            .await
            .map_err(|_| Error::internal())?;
            let (_, actual_id) = opened.map_err(|_| Error::local_unavailable())?;
            if actual_id != expected_identity {
                return Err(Error::local_unavailable());
            }
            let watch_kind = if q.kind == "series" {
                "episode".to_owned()
            } else {
                "movie".to_owned()
            };
            let watch_id = if q.kind == "series" {
                json!([q.id, q.season, q.episode]).to_string()
            } else {
                f.item_id.clone()
            };
            let title = f.title.clone();
            let profile = grant.catalog_profile();
            let (id, resume) = app
                .store
                .run(move |db| {
                    db.begin_playback(profile, &watch_kind, &watch_id, &title, receipt.as_deref())
                })
                .await
                .map_err(|_| Error::internal())?;
            let relay = Relay::new()?;
            let response = json!({
                "id": id,
                "url": relay.saved_path(&grant.client),
                "hls": false,
                "mime": f.mime,
                "source": "local",
                "version": f.version_id,
                "user_agent": "IPTV-Server",
                "resume": resume,
                "lease_seconds": LEASE.as_secs()
            });
            sessions.active.lock().await.insert(
                id,
                Active {
                    id,
                    portal,
                    link: None,
                    saved: None,
                    local: Some(LocalLease {
                        root_path,
                        relative: f.path,
                        mime: f.mime,
                        identity: expected_identity,
                    }),
                    grant: grant.clone(),
                    last: Instant::now(),
                    progress: Progress {
                        position: resume,
                        ..Progress::default()
                    },
                    last_published: None,
                    _account_slot: None,
                    request_key: key,
                    selection,
                    descriptor: response.clone(),
                    browser,
                    relay: Some(relay),
                },
            );
            return Ok(response);
        }
        if q.kind == "saved" {
            let transfer_id = q.id.parse::<i64>().ok().filter(|id| *id > 0).ok_or_else(Error::invalid)?;
            crate::transfers::allow_saved(&app,&grant,transfer_id).await?;
            let worker = app.transfers.get(&grant.account).ok_or_else(Error::missing)?;
            let (saved,path) = worker.offline(grant.catalog_account().to_owned(),transfer_id).await.map_err(|_|Error::missing())?;
            let item = saved.entry.item;
            let profile = grant.catalog_profile();
            let (id,resume) = app.store.run(move |db| {
                db.begin_playback(profile,&item.kind,&item.id,&item.title,receipt.as_deref())
            }).await.map_err(|_|Error::internal())?;
            let relay = Relay::new()?;
            let response = json!({"id":id,"url":relay.saved_path(&grant.client),"hls":false,
                "user_agent":"IPTV-Server","resume":resume,"lease_seconds":LEASE.as_secs()});
            sessions.active.lock().await.insert(id, Active { id,portal,link:None,saved:Some(path),local:None,grant:grant.clone(),last:Instant::now(),
                progress:Progress { position:resume,..Progress::default() },last_published:None,_account_slot:None,
                request_key:key,selection,descriptor:response.clone(),browser,relay:Some(relay) });
            return Ok(response);
        }
        let archive_scope = (q.kind == "catchup").then(|| grant.catalog_scope().0.clone());
        let mut archive = None;
        let row = if let Some(scope) = &archive_scope {
            let mut row = media::archive_channel(&app, &grant, &q.id).await?;
            let date = q.date.as_deref().ok_or_else(Error::invalid)?;
            let program = q.program.as_deref().ok_or_else(Error::invalid)?;
            let listed = tokio::select! {
                biased;
                _ = &mut abandoned => return Err(Error::missing()),
                result = media::archive_program(&app, &grant, scope, &q.id, date, program) => result?,
            };
            row.item.title = listed.title.clone();
            archive = Some(listed);
            row.item.kind = "catchup".into();
            row.item.raw = json!({"date":q.date,"program":q.program}).to_string();
            row
        } else {
            media::visible(&app, &grant, &q.kind, &q.id).await?
        };
        let mut title = row.item.title.clone();
        let mut watch_id = row.item.id.clone();
        let mut watch_kind = q.kind.clone();
        if q.kind == "catchup" {
            watch_kind = "recording".into();
            watch_id = json!(["catchup",q.id,q.date,q.program]).to_string();
        }
        let episode = if let (Some(season),Some(id)) = (q.season,q.episode) {
            if !api::identifier(&season) || !api::identifier(&id) {return Err(Error::invalid());}
            let (episode, episode_title) = tokio::select! {
                biased;
                _ = &mut abandoned => return Err(Error::missing()),
                result = media::playback_episode(&app, &grant, media::series_id(&row), season, id) => result?,
            };
            watch_id = json!([episode.movie,episode.season,episode.id]).to_string();
            watch_kind = "episode".into();
            title = episode_title;
            Some(episode)
        } else { None };
        // Metadata and guide requests can already be running when Play is pressed.
        let mut connection = portal.playback_lock().await?;
        if !app.catalog_current(&grant) || archive_scope.is_some_and(|scope| portal.archive_scope() != scope) {
            return Err(Error::missing());
        }
        if let Some(request)=remote_request.as_deref(){
            crate::remote::authorization::validate_lease(&app,&grant,request,&selection.kind,&selection.id,selection.season.as_deref(),selection.episode.as_deref())
                .await.map_err(|_|Error::forbidden())?;
        }
        let account_slot = portal.stream_limit.try_acquire().ok_or_else(Error::playing)?;
        portal.connect(&mut connection,grant.catalog_profile()).await.map_err(Error::provider_failure)?;
        if let Some(request)=remote_request.as_deref(){
            crate::remote::authorization::validate_lease(&app,&grant,request,&selection.kind,&selection.id,selection.season.as_deref(),selection.episode.as_deref())
                .await.map_err(|_|Error::forbidden())?;
        }
        let resolving=media_hub_core::diagnostics::Span::new("playback.resolve_link");
        let (reply,done) = oneshot::channel();
        portal.commands.send(Command::Play(grant.catalog_profile(),Selection{entry:row,episode},archive,reply)).map_err(|_| Error::portal())?;
        let (link,accept) = done.await.map_err(|_|Error::portal())?.map_err(Error::provider_failure)?;
        drop(resolving);
        if let Some(request)=remote_request.as_deref(){
            crate::remote::authorization::validate_lease(&app,&grant,request,&selection.kind,&selection.id,selection.season.as_deref(),selection.episode.as_deref())
                .await.map_err(|_|Error::forbidden())?;
        }
        drop(connection);
        let source = &link.playback().url;
        let path_lower = source.path().to_ascii_lowercase();
        let playlist = path_lower.ends_with(".m3u8");
        let origins = portal.browser_media_origins();
        let mut relay = if !browser { None }
            else if crate::browser_media::allowed(source, &origins) || crate::browser_media::public_target(source, source) { Some(Relay::new()?) }
            else { return Err(Error::media_origin()); };
        if let (Some(relay), Some(browser_media)) = (relay.as_mut(), app.browser_media.as_ref()) {
            if !playlist && q.kind != "live" && path_lower.ends_with(".ts") {
                relay.mpegts = browser_media
                    .probe_mpegts(source, &origins, &link.playback().media_user_agent)
                    .await;
            }
        }
        let mpegts_duration_ms = relay
            .as_ref()
            .and_then(|r| r.mpegts)
            .map(|idx| (idx.duration_secs * 1000.0).round() as u64);
        let profile = grant.catalog_profile();
        let (id,resume) = app.store.run(move |db| {
            db.begin_playback(profile,&watch_kind,&watch_id,&title,receipt.as_deref())
        }).await.map_err(|_|Error::internal())?;
        let resume=if remote_beginning {0}else{resume};
        let url = relay.as_ref().map(|relay| relay.path(&grant.client)).unwrap_or_else(|| source.to_string());
        let response = if browser {
            let mut value = json!({"id":id,"url":url,"hls":playlist,"resume":resume,"lease_seconds":LEASE.as_secs()});
            if let Some(duration_ms) = mpegts_duration_ms {
                value["duration_ms"] = json!(duration_ms);
                value["remux_seek"] = json!(true);
            }
            value
        } else {
            json!({"id":id,"url":url,"user_agent":link.playback().media_user_agent,"resume":resume,"lease_seconds":LEASE.as_secs(),"allow_http_media":portal.allow_http_media()})
        };
        if !selection_allowed(&app,&grant,&selection).await { return Err(Error::missing()); }
        if let Some(request)=remote_request.as_deref(){
            crate::remote::authorization::validate_lease(&app,&grant,request,&selection.kind,&selection.id,selection.season.as_deref(),selection.episode.as_deref())
                .await.map_err(|_|Error::forbidden())?;
        }
        // Accept only after the durable watch session exists. Otherwise core releases the link.
        accept.send(()).map_err(|_|Error::portal())?;
        sessions.active.lock().await.insert(id, Active{id,portal,link:Some(link),saved:None,local:None,grant:grant.clone(),last:Instant::now(),progress:Progress { position: resume, ..Progress::default() },last_published:None,_account_slot:Some(account_slot),request_key:key,selection,descriptor:response.clone(),browser,relay});
        Ok::<_,Error>(response)
    }).await.map_err(|_|Error::internal())??;
    drop(caller);
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

fn checkpoint_watch_changed(
    live: bool,
    current: Progress,
    previous: Option<Progress>,
    end: bool,
) -> bool {
    if end {
        return live || current.played > 0 || current.finished;
    }
    if live || (current.played == 0 && !current.finished) {
        return false;
    }
    previous.is_none_or(|prev| {
        current.position != prev.position
            || current.finished != prev.finished
            || (current.played >= 30) != (prev.played >= 30)
            || (prev.played == 0 && current.played > 0)
    })
}

async fn persist(app: &App, active: &mut Active, end: bool) -> Result<()> {
    let id = active.id;
    let p = active.progress;
    let grant = active.grant.clone();
    let events = app.events.clone();
    let live = active.selection.kind == "live";
    let publish = checkpoint_watch_changed(
        active.selection.kind == "live",
        p,
        active.last_published,
        end,
    );
    if publish {
        active.last_published = Some(p);
    }
    app.store
        .run(move |db| {
            if live {
                db.checkpoint_session(id, p.position, p.duration, p.played, p.finished, end)?;
            } else {
                db.save_playback(
                    id,
                    grant.catalog_profile(),
                    None,
                    (p.position, p.duration, p.played, p.finished),
                    end,
                )?;
            }
            if publish {
                events.publish(grant.account, Some(grant.profile), "watch");
            }
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|_| Error::internal())
}

async fn release(app: &App, mut active: Active) -> Result<()> {
    drop(active.relay.take());
    let result = persist(app, &mut active, true).await;
    // Always release, including on database errors, via the originating portal worker.
    let sent = active.link.take().map(|link| {
        active
            .portal
            .commands
            .send(Command::Finish(link, Some(active.progress.position as u64)))
    });
    result?;
    if let Some(sent) = sent {
        sent.map_err(|_| Error::portal())?;
    }
    Ok(())
}

pub async fn checkpoint(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(p): Json<Progress>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    if !p.valid() {
        return Err(Error::invalid());
    }
    let mut slot = app.sessions[&grant.client].active.lock().await;
    if !slot.contains_key(&id) {
        drop(slot);
        let key = headers
            .get("idempotency-key")
            .and_then(|v| v.to_str().ok())
            .filter(|k| api::identifier(k) && k.len() <= 128)
            .ok_or_else(Error::missing)?;
        let receipt = if grant.catalog_profile() == grant.profile {
            format!("{}:{key}", grant.client)
        } else {
            format!("{}:{}:{key}", grant.client, grant.catalog_profile())
        };
        let local=if grant.local_library!=crate::config::LocalLibraryAccess::None{
            let profile=crate::local_library::profile(&app,&grant).await?;
            Some((profile,format!("{}:{profile}:{key}",grant.client)))
        }else{None};
        let events = app.events.clone();
        let updated = app
            .store
            .run(move |db| {
                let mut updated = db.save_playback(
                    id,
                    grant.catalog_profile(),
                    Some(&receipt),
                    (p.position, p.duration, p.played, p.finished),
                    true,
                )?;
                if !updated {
                    if let Some((profile,receipt))=local {
                        updated=db.save_playback(id,profile,Some(&receipt),(p.position,p.duration,p.played,p.finished),true)?;
                    }
                }
                if updated {
                    events.publish(grant.account, Some(grant.profile), "watch");
                }
                Ok::<_, rusqlite::Error>(updated)
            })
            .await
            .map_err(|_| Error::internal())?;
        if !updated {
            return Err(Error::missing());
        }
        return Ok(Json(json!({"updated":true})));
    }
    let active = slot
        .get_mut(&id)
        .filter(|a| {
            a.grant.profile == grant.profile
                && a.grant.session_key == grant.session_key
                && a.grant.adult_session == grant.adult_session
        })
        .ok_or_else(Error::missing)?;
    if !selection_allowed(&app, &active.grant, &active.selection).await {
        return Err(Error::missing());
    }
    if let Some(key) = headers.get("idempotency-key") {
        if active.request_key.as_deref() != key.to_str().ok() {
            return Err(Error::missing());
        }
    }
    if p.played < active.progress.played {
        return Err(Error::invalid());
    }
    active.progress = p;
    active.last = Instant::now();
    persist(&app, active, false).await?;
    Ok(Json(json!({"updated":true})))
}

pub async fn stop(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    tokio::spawn(async move {
        let mut slot = app.sessions[&grant.client].active.lock().await;
        if !slot.get(&id).is_some_and(|a| {
            a.grant.profile == grant.profile && a.grant.session_key == grant.session_key
        }) {
            return Err(Error::missing());
        }
        release(&app, slot.remove(&id).unwrap()).await?;
        Ok(Json(json!({"closed":true})))
    })
    .await
    .map_err(|_| Error::internal())?
}

pub async fn close_revoked(app: &App) {
    prune(app, false).await;
}

async fn prune(app: &App, expire_idle: bool) {
    for slot in app.sessions.values() {
        if let Ok(mut slot) = slot.active.try_lock() {
            let mut remove = Vec::new();
            for active in slot.values() {
                if (expire_idle && active.last.elapsed() >= LEASE)
                    || !selection_allowed(app, &active.grant, &active.selection).await
                {
                    remove.push(active.id);
                }
            }
            for id in remove {
                let _ = release(app, slot.remove(&id).unwrap()).await;
            }
        }
    }
}

pub async fn close_all(app: &App) {
    for sessions in app.sessions.values() {
        let _start = sessions.start.lock().await;
        let mut slot = sessions.active.lock().await;
        for (_, active) in slot.drain() {
            let _ = release(app, active).await;
        }
    }
}

pub async fn reap(app: Shared) {
    let mut shutdown = app.shutdown.subscribe();
    let mut ticks = tokio::time::interval(Duration::from_secs(15));
    let mut retention = tokio::time::interval(Duration::from_secs(86400));
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            _=shutdown.changed()=>break,
            _=ticks.tick()=>prune(&app, true).await,
            _=retention.tick()=>{
                // The summary was backfilled before the first retention pass.
                let _=app.store.run(|db|db.prune_watch_sessions()).await;
            },
        }
    }
}

pub async fn describe(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse> {
    let grant = api::auth(&app, &headers).await?;
    let slot = app.sessions[&grant.client].active.lock().await;
    let active = slot
        .get(&id)
        .filter(|a| {
            a.grant.profile == grant.profile
                && a.grant.session_key == grant.session_key
                && a.grant.adult_session == grant.adult_session
        })
        .ok_or_else(Error::missing)?;
    if !selection_allowed(&app, &active.grant, &active.selection).await {
        return Err(Error::missing());
    }
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(active.descriptor.clone()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_heartbeats_and_paused_checkpoints_do_not_publish_watch_events() {
        let paused = Progress {
            position: 42,
            duration: 100,
            played: 0,
            finished: false,
        };
        assert!(!checkpoint_watch_changed(true, paused, None, false));
        assert!(checkpoint_watch_changed(true, paused, None, true));
        assert!(!checkpoint_watch_changed(false, paused, None, false));

        let playing = Progress {
            position: 45,
            duration: 100,
            played: 20,
            finished: false,
        };
        assert!(checkpoint_watch_changed(false, playing, None, false));
        assert!(!checkpoint_watch_changed(
            false,
            playing,
            Some(playing),
            false
        ));

        let milestone = Progress {
            position: 45,
            duration: 100,
            played: 30,
            finished: false,
        };
        assert!(checkpoint_watch_changed(
            false,
            milestone,
            Some(playing),
            false
        ));
        assert!(checkpoint_watch_changed(
            false,
            playing,
            Some(playing),
            true
        ));
    }
}
