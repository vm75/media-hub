//! Authenticated TV enrollment and outbound socket ownership. Every
//! registration is bound to an existing grant, profile and portal revision.
use super::{
    authorization,
    broker::{Action, Broker, Phase, Selection, Target},
    identity, lookup,
};
use crate::{
    api::{self, Error, Result},
    state::{Grant, Shared},
};
use axum::{
    extract::{
        ws::{Message, WebSocket},
        State, WebSocketUpgrade,
    },
    http::HeaderMap,
    response::Response,
    Json,
};
use media_hub_library::RemoteDevice;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const FRAME: usize = 64 * 1024;
const STALE: Duration = Duration::from_secs(90);
const HEARTBEAT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Media {
    pub kind: String,
    pub id: String,
    pub season: Option<String>,
    pub episode: Option<String>,
}
impl Media {
    pub(crate) fn valid(&self) -> bool {
        api::identifier(&self.id)
            && match self.kind.as_str() {
                "movie" => self.season.is_none() && self.episode.is_none(),
                "series" => {
                    self.season.as_deref().is_some_and(api::identifier)
                        && self.episode.as_deref().is_some_and(api::identifier)
                }
                _ => false,
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Playback {
    pub sequence: u64,
    pub playback_generation: u64,
    pub state: String,
    pub muted: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub media: Option<Media>,
}
impl Playback {
    fn valid(&self) -> bool {
        matches!(
            self.state.as_str(),
            "idle"
                | "loading"
                | "buffering"
                | "playing"
                | "paused"
                | "ended"
                | "error"
                | "unavailable"
        ) && self.media.as_ref().is_none_or(Media::valid)
            && (self.media.is_some() || matches!(self.state.as_str(), "idle" | "unavailable"))
            && self.position_ms <= self.duration_ms.max(self.position_ms.min(86_400_000))
            && self.duration_ms <= 86_400_000
    }
}

#[derive(Clone)]
pub(crate) struct Live {
    pub device: RemoteDevice,
    pub target: Target,
    pub grant: Grant,
    pub portal: (String, u64),
    pub capabilities: Vec<String>,
    pub playback: Option<(Playback, Instant)>,
    pub seen: Instant,
    pub notify: Arc<Notify>,
}
#[derive(Default)]
pub(crate) struct Registry {
    pub broker: Broker,
    pub live: HashMap<String, Live>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Enrollment {
    installation: String,
    label: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rename {
    label: String,
}
fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}
fn valid_installation(s: &str) -> bool {
    s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}
pub(crate) async fn enroll(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Enrollment>,
) -> Result<Json<Value>> {
    app.remote.settings.check(&headers)?;
    super::bearer(&headers)?;
    let _permit = app
        .remote
        .requests
        .try_acquire()
        .map_err(|_| Error::busy())?;
    if !valid_installation(&input.installation) || !label(&input.label) {
        return Err(Error::invalid());
    }
    let grant = api::auth(&app, &headers).await?;
    if !app.session_current(&grant) {
        return Err(Error::unauthorized());
    }
    let binding = app
        .password_binding(&grant.client)
        .ok_or_else(Error::forbidden)?;
    let id = identity::secret().map_err(|_| Error::internal())?;
    let token = identity::secret().map_err(|_| Error::internal())?;
    let device = RemoteDevice {
        id: id.clone(),
        installation: input.installation,
        label: input.label.trim().into(),
        owner_client: grant.client,
        base_profile: grant.base_profile,
        owner_binding: binding,
        owner_session: grant.session_key,
        credential_digest: identity::digest("device", &token).ok_or_else(Error::internal)?,
        generation: 1,
        last_profile: None,
        last_seen: None,
    };
    let profile = grant.profile;
    let saved = app
        .store
        .run(move |db| {
            if !db.insert_remote_device(&device)? {
                return Ok::<_, rusqlite::Error>(false);
            }
            db.touch_remote_device(&device.id, device.generation, profile)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !saved {
        return Err(Error::busy());
    }
    Ok(Json(
        json!({"client_id":id,"token":token,"profile_id":profile}),
    ))
}
async fn authenticate_device(app: &Shared, headers: &HeaderMap) -> Result<RemoteDevice> {
    app.remote.settings.check(headers)?;
    let token = super::bearer(headers)?.to_owned();
    let rows = app
        .reads
        .run(|db| db.remote_devices())
        .await
        .map_err(|_| Error::internal())?;
    let device = identity::device_match(rows, &token).ok_or_else(Error::unauthorized)?;
    if !app.remote_owner_session_current(&device) {
        revoke_invalid_owner_session(app, &device.id).await;
        return Err(Error::unauthorized());
    }
    if app
        .remote_owner_grant(&device, device.base_profile)
        .await
        .is_none()
    {
        return Err(Error::unauthorized());
    }
    Ok(device)
}
pub(crate) async fn rotate(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let device = authenticate_device(&app, &headers).await?;
    let id = device.id.clone();
    let token = identity::secret().map_err(|_| Error::internal())?;
    let digest = identity::digest("device", &token).ok_or_else(Error::internal)?;
    if !app
        .store
        .run(move |db| {
            db.rotate_remote_device(
                &device.id,
                device.generation,
                &device.credential_digest,
                &digest,
            )
        })
        .await
        .map_err(|_| Error::internal())?
    {
        return Err(Error::forbidden());
    }
    remove(&app, &id, None);
    Ok(Json(json!({"client_id":id,"token":token})))
}
pub(crate) async fn revoke(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    // Even a device whose owner logged out may revoke its own credential.
    app.remote.settings.check(&headers)?;
    let token = super::bearer(&headers)?.to_owned();
    let rows = app
        .reads
        .run(|db| db.remote_devices())
        .await
        .map_err(|_| Error::internal())?;
    let device = identity::device_match(rows, &token).ok_or_else(Error::unauthorized)?;
    let id = device.id.clone();
    app.store
        .run(move |db| db.revoke_remote_device(&device.id))
        .await
        .map_err(|_| Error::internal())?;
    remove(&app, &id, None);
    Ok(Json(json!({"ok":true})))
}
pub(crate) async fn rename(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Rename>,
) -> Result<Json<Value>> {
    let device = authenticate_device(&app, &headers).await?;
    if !label(&input.label) {
        return Err(Error::invalid());
    }
    let id = device.id.clone();
    let name = input.label.trim().to_owned();
    let saved = name.clone();
    if !app
        .store
        .run(move |db| db.rename_remote_device(&device.id, device.generation, &saved))
        .await
        .map_err(|_| Error::internal())?
    {
        return Err(Error::forbidden());
    }
    if let Some(live) = app
        .remote
        .registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .live
        .get_mut(&id)
    {
        live.device.label = name;
    }
    Ok(Json(json!({"ok":true})))
}
pub(crate) fn remove(app: &Shared, id: &str, scope: Option<&str>) -> bool {
    let mut registry = app
        .remote
        .registry
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if registry
        .live
        .get(id)
        .is_some_and(|l| scope.is_none_or(|s| s == l.target.scope))
    {
        if let Some(l) = registry.live.remove(id) {
            registry.broker.disconnect(&l.target, Instant::now());
            l.notify.notify_one();
            return true;
        }
    }
    false
}
pub(crate) async fn upgrade(
    State(app): State<Shared>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let _permit = app
        .remote
        .requests
        .try_acquire()
        .map_err(|_| Error::busy())?;
    let device = authenticate_device(&app, &headers).await?;
    drop(_permit);
    Ok(ws
        .max_frame_size(FRAME)
        .max_message_size(FRAME)
        .on_upgrade(move |socket| session(app, device, socket)))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Incoming {
    Register {
        v: u8,
        profile_id: i64,
        app_version: String,
        capabilities: Vec<String>,
    },
    PlaybackState {
        v: u8,
        scope_id: String,
        sequence: u64,
        playback_generation: u64,
        state: String,
        muted: bool,
        position_ms: u64,
        duration_ms: u64,
        media: Option<Media>,
        #[serde(default = "default_ready")]
        ready: bool,
    },
    CommandAck {
        v: u8,
        request_id: String,
        accepted: bool,
    },
    CommandResult {
        v: u8,
        request_id: String,
        status: String,
        playback_generation: Option<u64>,
        reason: Option<String>,
    },
}
fn default_ready() -> bool {
    true
}
fn capability(s: &str) -> bool {
    matches!(
        s,
        "play" | "pause" | "resume" | "stop" | "mute" | "unmute" | "seek" | "background_launch"
    )
}
async fn send(socket: &mut WebSocket, value: Value) -> bool {
    tokio::time::timeout(
        Duration::from_secs(2),
        socket.send(Message::Text(value.to_string().into())),
    )
    .await
    .is_ok_and(|r| r.is_ok())
}
async fn current(app: &Shared, live: &Live) -> bool {
    let (id, generation) = (live.device.id.clone(), live.device.generation);
    if !app
        .reads
        .run(move |db| db.remote_device_current(&id, generation))
        .await
        .unwrap_or(false)
    {
        return false;
    }
    if !app.remote_owner_session_current(&live.device) {
        revoke_invalid_owner_session(app, &live.device.id).await;
        return false;
    }
    let Some(grant) = app
        .remote_owner_grant(&live.device, live.grant.profile)
        .await
    else {
        return false;
    };
    app.portal(&grant).remote_scope() == live.portal
}
async fn revoke_invalid_owner_session(app: &Shared, id: &str) {
    let device = id.to_owned();
    if app
        .store
        .run(move |db| db.revoke_remote_device(&device))
        .await
        .unwrap_or(false)
    {
        remove(app, id, None);
    }
}
pub(crate) async fn live_current(app: &Shared, live: &Live) -> bool {
    if !current(app, live).await {
        return false;
    }
    app.remote
        .registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .live
        .get(&live.device.id)
        .is_some_and(|l| l.target == live.target && l.seen.elapsed() < STALE)
}

async fn session(app: Shared, device: RemoteDevice, mut socket: WebSocket) {
    // A websocket upgrade alone is never a registered device.
    let first = tokio::time::timeout(Duration::from_secs(5), socket.recv()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return;
    };
    let Ok(Incoming::Register {
        v: 1,
        profile_id,
        app_version,
        capabilities,
    }) = serde_json::from_str(&text)
    else {
        return;
    };
    if app_version.is_empty()
        || app_version.len() > 32
        || capabilities.len() > 8
        || !capabilities.iter().all(|s| capability(s))
    {
        return;
    }
    let Some(grant) = app.remote_owner_grant(&device, profile_id).await else {
        return;
    };
    let Ok(scope) = identity::secret() else {
        return;
    };
    let target = Target {
        device: device.id.clone(),
        scope,
        profile: profile_id,
    };
    let notify = Arc::new(Notify::new());
    let live = Live {
        device: device.clone(),
        target: target.clone(),
        portal: app.portal(&grant).remote_scope(),
        grant,
        capabilities,
        playback: None,
        seen: Instant::now(),
        notify: notify.clone(),
    };
    {
        let mut registry = app
            .remote
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if registry
            .broker
            .register(target.clone(), Instant::now())
            .is_err()
        {
            return;
        }
        if let Some(old) = registry.live.insert(device.id.clone(), live.clone()) {
            old.notify.notify_one();
        }
    }
    let d = device.clone();
    let touched = app
        .store
        .run(move |db| db.touch_remote_device(&d.id, d.generation, profile_id))
        .await
        .unwrap_or(false);
    if !touched
        || !send(
            &mut socket,
            json!({"v":1,"type":"registered","scope_id":target.scope,"heartbeat_seconds":30}),
        )
        .await
    {
        remove(&app, &device.id, Some(&target.scope));
        return;
    }
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping = Instant::now();
    let mut validated = Instant::now();
    let mut shutdown = app.shutdown.subscribe();
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            _=shutdown.changed()=>break,
            _=notify.notified()=>{},
            _=tick.tick()=>{
                if ping.elapsed()>=HEARTBEAT {
                    if !tokio::time::timeout(Duration::from_secs(2),socket.send(Message::Ping(Vec::new().into()))).await.is_ok_and(|r|r.is_ok()){break}
                    ping=Instant::now();
                }
            },
            message=socket.recv()=>{
                let Some(Ok(message))=message else{break};
                match message {
                    Message::Close(_)=>break,
                    Message::Pong(_)|Message::Ping(_)=>{},
                    Message::Text(text)=>{
                        let Ok(message)=serde_json::from_str::<Incoming>(&text) else{break};
                        match message {
                            Incoming::PlaybackState{v:1,scope_id,sequence,playback_generation,state,muted,position_ms,duration_ms,media,ready}=>{
                                if scope_id!=target.scope{break}
                                let playback=Playback{sequence,playback_generation,state,muted,position_ms,duration_ms,media};
                                if !playback.valid(){break}
                                let mut registry=app.remote.registry.lock().unwrap_or_else(|e|e.into_inner());
                                let Some(l)=registry.live.get_mut(&device.id) else{break};
                                if l.target!=target{break}
                                if l.playback.as_ref().is_some_and(|(old,_)|old.sequence>=sequence){break}
                                l.playback=Some((playback,Instant::now()));
                                if ready {registry.broker.ready(&target);}
                            }
                            Incoming::CommandAck{v:1,request_id,accepted}=>{
                                if !api::identifier(&request_id){break}
                                let record={app.remote.registry.lock().unwrap_or_else(|e|e.into_inner()).broker.active_record(
                                    &target,&request_id,Phase::Dispatched,Instant::now())};
                                if let Some((principal,action))=record {
                                    let allowed=accepted && authorization::action_current(&app,&target,&principal,&action).await.is_ok();
                                    let remaining={app.remote.registry.lock().unwrap_or_else(|e|e.into_inner()).broker.ack(
                                        &target,&request_id,accepted,allowed,Instant::now())};
                                    if let Some(remaining_ms)=remaining {
                                        if !send(&mut socket,json!({"v":1,"type":"execute","request_id":request_id,
                                            "scope_id":target.scope,"remaining_ms":remaining_ms})).await{break}
                                    }
                                }
                            }
                            Incoming::CommandResult{v:1,request_id,status,playback_generation,reason}=>{
                                if !api::identifier(&request_id){break}
                                let mut registry=app.remote.registry.lock().unwrap_or_else(|e|e.into_inner());
                                let Some((_,action))=registry.broker.active_record(&target,&request_id,Phase::Executing,Instant::now()) else{continue};
                                let observed=registry.live.get(&device.id).and_then(|l|l.playback.as_ref())
                                    .is_some_and(|(p,t)|t.elapsed()<Duration::from_secs(5) && playback_generation==Some(p.playback_generation)
                                        && outcome_observed(p,&action));
                                let (phase,reason)=match status.as_str(){
                                    "succeeded" if observed=>(Phase::Succeeded,None),
                                    "succeeded"|"unknown"=>(Phase::Unknown,Some("outcome_unknown")),
                                    "cancelled"=>(Phase::Cancelled,Some("command_cancelled")),
                                    "failed"=>(Phase::Failed,Some(safe_reason(reason.as_deref()))),
                                    _=>break,
                                };
                                registry.broker.finish_result(&target,&request_id,phase,reason,Instant::now());
                            }
                            _=>break,
                        }
                    }
                    _=>break,
                }
                let mut registry=app.remote.registry.lock().unwrap_or_else(|e|e.into_inner());
                if let Some(l)=registry.live.get_mut(&device.id).filter(|l|l.target==target){l.seen=Instant::now();}else{break}
            },
        }
        let active = {
            app.remote
                .registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .live
                .get(&device.id)
                .filter(|l| l.target == target && l.seen.elapsed() < STALE)
                .cloned()
        };
        let Some(active) = active else { break };
        if validated.elapsed() >= Duration::from_secs(5) {
            if !current(&app, &active).await {
                break;
            }
            validated = Instant::now();
        }
        let next = {
            app.remote
                .registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .broker
                .next(&target, Instant::now())
        };
        if let Some((id, principal, action)) = next {
            let allowed = authorization::action_current(&app, &target, &principal, &action)
                .await
                .is_ok();
            let mut command = wire_command(&target, &id, &action);
            if allowed {
                if let Action::Play { selection, .. } = &action {
                    if let Ok(display) = lookup::display_selection(&app, &active, selection).await {
                        if let Some(title) = display["title"].as_str() {
                            command["payload"]["title"] =
                                json!(title.chars().take(256).collect::<String>());
                        }
                    }
                }
            }
            let dispatched = {
                app.remote
                    .registry
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .broker
                    .dispatch(&target, &id, allowed, Instant::now())
            };
            if dispatched.is_some() && !send(&mut socket, command).await {
                break;
            }
        }
    }
    if remove(&app, &device.id, Some(&target.scope)) {
        let d = device.clone();
        let _ = app
            .store
            .run(move |db| db.touch_remote_device(&d.id, d.generation, profile_id))
            .await;
    }
}

pub(crate) fn get_live(app: &Shared, device: &str) -> Option<Live> {
    app.remote
        .registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .live
        .get(device)
        .filter(|l| l.seen.elapsed() < STALE)
        .cloned()
}

fn wire_command(target: &Target, id: &str, action: &Action) -> Value {
    let (name, payload) = match action {
        Action::Play {
            selection: Selection::Movie { id, beginning },
            ..
        } => (
            "play",
            json!({"kind":"movie","id":id,
            "start":if *beginning{"beginning"}else{"resume"}}),
        ),
        Action::Play {
            selection:
                Selection::Episode {
                    id,
                    season,
                    episode,
                    beginning,
                },
            ..
        } => (
            "play",
            json!({"kind":"series","id":id,
            "season":season,"episode":episode,"start":if *beginning{"beginning"}else{"resume"}}),
        ),
        Action::Pause { generation } => ("pause", json!({"playback_generation":generation})),
        Action::Resume { generation } => ("resume", json!({"playback_generation":generation})),
        Action::Stop { generation } => ("stop", json!({"playback_generation":generation})),
        Action::Mute { generation } => ("mute", json!({"playback_generation":generation})),
        Action::Unmute { generation } => ("unmute", json!({"playback_generation":generation})),
        Action::Seek {
            generation,
            position_ms,
        } => (
            "seek",
            json!({"playback_generation":generation,"position_ms":position_ms}),
        ),
    };
    json!({"v":1,"type":"command","scope_id":target.scope,"request_id":id,"action":name,"payload":payload})
}
fn safe_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("launch_blocked") => "launch_blocked",
        Some("portal_busy") => "portal_busy",
        Some("playback_active") => "playback_active",
        Some("profile_changed") => "profile_changed",
        Some("stale_selection") => "stale_selection",
        Some("no_active_player") => "no_active_player",
        Some("command_timeout") => "command_timeout",
        _ => "playback_error",
    }
}
fn outcome_observed(p: &Playback, action: &Action) -> bool {
    match action {
        Action::Play { selection, .. } => {
            p.state == "playing"
                && p.position_ms > 0
                && p.media
                    .as_ref()
                    .is_some_and(|m| lookup::matches_media(selection, m))
        }
        Action::Pause { generation } => p.state == "paused" && p.playback_generation == *generation,
        Action::Resume { generation } => {
            p.state == "playing" && p.playback_generation == *generation
        }
        Action::Stop { .. } => p.state == "idle" && p.media.is_none(),
        Action::Mute { generation } => p.muted && p.playback_generation == *generation,
        Action::Unmute { generation } => !p.muted && p.playback_generation == *generation,
        Action::Seek {
            generation,
            position_ms,
        } => p.position_ms.abs_diff(*position_ms) <= 2000 && p.playback_generation == *generation,
    }
}
