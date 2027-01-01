//! Narrow Streamable HTTP MCP adapter. Stateless JSON responses, protocol
//! 2025-11-25, operator-issued scoped bearer credentials (not OAuth).
use super::{
    authorization::{self, Agent, Result},
    broker::{Action, Phase, Receipt},
    lookup,
    transport::{self, Live},
};
use crate::state::Shared;
use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const VERSION: &str = "2025-11-25";
const BODY_LIMIT: usize = 64 * 1024;
pub(crate) fn routes() -> Router<Shared> {
    Router::new().route("/mcp", post(rpc).get(unsupported).delete(unsupported))
}
fn http_error(status: StatusCode, reason: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"error":reason})),
    )
        .into_response()
}
fn rate(app: &Shared, agent: &Agent) -> bool {
    let now = Instant::now();
    let mut rates = app.remote.rate.lock().unwrap_or_else(|e| e.into_inner());
    rates.retain(|_, (start, _)| now.saturating_duration_since(*start) < Duration::from_secs(60));
    let key = agent.principal();
    if rates.len() >= 256 && !rates.contains_key(&key) {
        return false;
    }
    let (_, count) = rates.entry(key).or_insert((now, 0));
    if *count >= 120 {
        return false;
    }
    *count += 1;
    true
}
async fn authenticate(app: &Shared, headers: &HeaderMap) -> std::result::Result<Agent, Response> {
    if !app.remote.settings.mcp {
        return Err(http_error(StatusCode::NOT_FOUND, "not_found"));
    }
    app.remote
        .settings
        .check(headers)
        .map_err(IntoResponse::into_response)?;
    let token = super::bearer(headers).map_err(IntoResponse::into_response)?;
    let agent = authorization::authenticate(app, token)
        .await
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    if !rate(app, &agent) {
        return Err(http_error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    }
    Ok(agent)
}
async fn unsupported(State(app): State<Shared>, headers: HeaderMap) -> Response {
    let Ok(_permit) = app.remote.requests.try_acquire() else {
        return http_error(StatusCode::TOO_MANY_REQUESTS, "server_busy");
    };
    if let Err(response) = authenticate(&app, &headers).await {
        return response;
    }
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "POST"), (header::CACHE_CONTROL, "no-store")],
    )
        .into_response()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rpc {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    params: Option<Value>,
}
fn rpc_response(id: Value, result: Value) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"jsonrpc":"2.0","id":id,"result":result})),
    )
        .into_response()
}
fn rpc_error(id: Value, code: i32, message: &str) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})),
    )
        .into_response()
}
fn tool_ok(result: Value) -> Value {
    json!({"isError":false,"structuredContent":result,"content":[{"type":"text","text":result.to_string()}]})
}
fn tool_error(reason: &str) -> Value {
    json!({"isError":true,"content":[{"type":"text","text":reason}],"structuredContent":{"error":reason}})
}
async fn rpc(State(app): State<Shared>, headers: HeaderMap, request: Request) -> Response {
    let Ok(_permit) = app.remote.requests.try_acquire() else {
        return http_error(StatusCode::TOO_MANY_REQUESTS, "server_busy");
    };
    let agent = match authenticate(&app, &headers).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    if !headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.split(';').next() == Some("application/json"))
    {
        return http_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "expected_json");
    }
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !accept
        .split(',')
        .any(|v| v.trim().split(';').next() == Some("application/json"))
        || !accept
            .split(',')
            .any(|v| v.trim().split(';').next() == Some("text/event-stream"))
    {
        return http_error(StatusCode::NOT_ACCEPTABLE, "expected_mcp_accept");
    }
    let Ok(Ok(bytes)) = tokio::time::timeout(
        Duration::from_secs(5),
        to_bytes(request.into_body(), BODY_LIMIT),
    )
    .await
    else {
        return http_error(StatusCode::BAD_REQUEST, "invalid_body");
    };
    let raw: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return rpc_error(Value::Null, -32700, "Parse error"),
    };
    let id = raw.get("id").cloned().unwrap_or(Value::Null);
    let call: Rpc = match serde_json::from_value(raw) {
        Ok(c) => c,
        Err(_) => return rpc_error(id, -32600, "Invalid Request"),
    };
    if call.jsonrpc != "2.0"
        || call.method.len() > 128
        || call.id.as_ref().is_some_and(|id| {
            !id.is_string() && !id.is_i64() && !id.is_u64()
                || id.as_str().is_some_and(|s| s.len() > 256)
        })
    {
        return rpc_error(Value::Null, -32600, "Invalid Request");
    }
    let revision = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok());
    if (call.method != "initialize" && revision != Some(VERSION))
        || revision.is_some_and(|v| v != VERSION)
    {
        return http_error(StatusCode::BAD_REQUEST, "unsupported_protocol_version");
    }
    let params = call.params.unwrap_or_else(|| json!({}));
    if !params.is_object() {
        return rpc_error(id, -32602, "Invalid params");
    }
    if call.id.is_none() {
        // No request ID means a notification. Never execute a tool mutation
        // from a notification and never send a JSON-RPC response to one.
        return StatusCode::ACCEPTED.into_response();
    }
    let result = match call.method.as_str() {
        "initialize" => {
            if !params.get("protocolVersion").is_some_and(Value::is_string)
                || !params.get("capabilities").is_some_and(Value::is_object)
                || !params.get("clientInfo").is_some_and(Value::is_object)
            {
                return rpc_error(id, -32602, "Invalid params");
            }
            json!({"protocolVersion":VERSION,"capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"media-hub","version":env!("CARGO_PKG_VERSION")},
                "instructions":"Use list_clients, search within the chosen TV scope, and confirm ambiguous titles. Only explicit play launches the app. Poll command status; unknown is not a failure or permission to replay."})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Call {
                name: String,
                #[serde(default)]
                arguments: Option<Value>,
                #[serde(rename = "_meta")]
                _meta: Option<Value>,
            }
            let Ok(call) = serde_json::from_value::<Call>(params) else {
                return rpc_error(id, -32602, "Invalid params");
            };
            if !NAMES.contains(&call.name.as_str()) {
                return rpc_error(id, -32602, "Unknown tool");
            }
            match tokio::time::timeout(
                Duration::from_secs(8),
                invoke(
                    &app,
                    &agent,
                    &call.name,
                    call.arguments.unwrap_or_else(|| json!({})),
                ),
            )
            .await
            {
                Ok(Ok(value)) => tool_ok(value),
                Ok(Err(reason)) => tool_error(reason),
                Err(_) => tool_error("server_busy"),
            }
        }
        _ => return rpc_error(id, -32601, "Method not found"),
    };
    rpc_response(id, result)
}

const NAMES: [&str; 7] = [
    "list_clients",
    "search_media",
    "play_media",
    "play_next_episode",
    "control_playback",
    "get_playback_status",
    "get_command_status",
];
fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","additionalProperties":false,"properties":props,"required":required})
}
fn tool(name: &str, description: &str, input: Value, read: bool, open: bool) -> Value {
    json!({"name":name,"description":description,"inputSchema":input,
        "annotations":{"readOnlyHint":read,"destructiveHint":!read,"idempotentHint":true,"openWorldHint":open}})
}
fn tools() -> Vec<Value> {
    let target = json!({"type":"string","minLength":1,"maxLength":64});
    let opaque = json!({"type":"string","minLength":1,"maxLength":4096});
    let key = json!({"type":"string","minLength":1,"maxLength":128});
    vec![
        tool("list_clients","List only TVs authorized for this agent. Choose by client_id, not display name.",schema(json!({}),&[]),true,false),
        tool("search_media","Search cached visible movies/series, or page a chosen series' cached episodes. Clarify ambiguous results.",
            schema(json!({"client_id":target,"scope_id":target,"query":{"type":"string","minLength":1,"maxLength":128},
                "series_id":opaque,"media_type":{"enum":["movie","series"]},"year":{"type":"integer","minimum":1800,"maximum":3000},
                "limit":{"type":"integer","minimum":1,"maximum":20,"default":10},"cursor":opaque}),&["client_id","scope_id"]),true,false),
        tool("play_media","Start the selected movie or episode. Receipt is not a playback success.",
            schema(json!({"client_id":target,"scope_id":target,"media_id":opaque,"media_type":{"enum":["movie","episode"]},
                "idempotency_key":key,"start":{"enum":["resume","beginning"],"default":"resume"}}),
                &["client_id","scope_id","media_id","media_type","idempotency_key"]),false,true),
        tool("play_next_episode","Resolve next episode once for the current profile. Reuse the same idempotency key for retries.",
            schema(json!({"client_id":target,"scope_id":target,"series_id":opaque,"idempotency_key":key}),
                &["client_id","scope_id","series_id","idempotency_key"]),false,true),
        tool("control_playback","Control current Media Hub playback. Obtain fresh playback_generation first. Seek requires position_ms.",
            schema(json!({"client_id":target,"scope_id":target,"action":{"enum":["pause","resume","stop","mute","unmute","seek"]},
                "playback_generation":{"type":"integer","minimum":0},"position_ms":{"type":"integer","minimum":0},"idempotency_key":key}),
                &["client_id","scope_id","action","playback_generation","idempotency_key"]),false,false),
        tool("get_playback_status","Read authorized current playback or offline state without launching UI.",
            schema(json!({"client_id":target}),&["client_id"]),true,false),
        tool("get_command_status","Poll your own command by request_id. Never automatically replay an unknown outcome.",
            schema(json!({"request_id":target}),&["request_id"]),true,false),
    ]
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    client_id: String,
    scope_id: String,
    query: Option<String>,
    series_id: Option<String>,
    media_type: Option<String>,
    year: Option<i64>,
    limit: Option<usize>,
    cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Play {
    client_id: String,
    scope_id: String,
    media_id: String,
    media_type: String,
    idempotency_key: String,
    start: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Next {
    client_id: String,
    scope_id: String,
    series_id: String,
    idempotency_key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    client_id: String,
    scope_id: String,
    action: String,
    playback_generation: u64,
    position_ms: Option<u64>,
    idempotency_key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Client {
    client_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    request_id: String,
}
fn args<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|_| "invalid_request")
}
fn id(value: &str) -> Result<()> {
    if !crate::config::valid_id(value) {
        return Err("invalid_request");
    }
    Ok(())
}
fn opaque(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 4096 {
        return Err("invalid_request");
    }
    Ok(())
}
fn valid_key(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
        return Err("invalid_request");
    }
    Ok(())
}
async fn scope(
    app: &Shared,
    agent: &Agent,
    device: &str,
    scope: &str,
) -> Result<(Live, media_hub_library::RemotePermission)> {
    id(device)?;
    id(scope)?;
    // Check permission before distinguishing a stale scope from a valid one.
    let live = match transport::get_live(app, device) {
        Some(l) => l,
        None => {
            let id = device.to_owned();
            let d = app
                .reads
                .run(move |db| {
                    Ok::<_, rusqlite::Error>(db.remote_devices()?.into_iter().find(|d| d.id == id))
                })
                .await
                .map_err(|_| "storage_error")?
                .ok_or("forbidden")?;
            authorization::offline_allowed(
                app,
                agent,
                &d,
                d.last_profile.unwrap_or(d.base_profile),
            )
            .await?;
            return Err("device_offline");
        }
    };
    authorization::permission(app, agent, device, live.target.profile).await?;
    if live.target.scope != scope {
        return Err("profile_changed");
    }
    authorization::scoped(app, agent, &live.target).await
}
fn receipt_value(receipt: &Receipt) -> Value {
    json!({"request_id":receipt.request_id,"state":receipt.state,"remaining_ms":receipt.remaining_ms,
        "reason":receipt.reason,"retry_guidance":if receipt.state==Phase::Unknown{"Check actual playback; do not replay automatically."}
        else if matches!(receipt.state,Phase::Accepted|Phase::Dispatched|Phase::Executing){"Poll get_command_status."}else{"Terminal outcome."}})
}
async fn retry(
    app: &Shared,
    agent: &Agent,
    live: &Live,
    key: &str,
    intent: &str,
) -> Result<Option<Value>> {
    let principal = agent.principal();
    let receipt = {
        app.remote
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .broker
            .retry(&principal, key, intent, Instant::now())?
    };
    let Some(r) = receipt else { return Ok(None) };
    let mut value = receipt_value(&r);
    if let Action::Play { selection, .. } = &r.action {
        value["selected_media"] = lookup::display_selection(app, live, selection).await?;
    }
    Ok(Some(value))
}
async fn admit(
    app: &Shared,
    agent: &Agent,
    live: &Live,
    key: &str,
    intent: &str,
    action: Action,
) -> Result<Value> {
    let principal = agent.principal();
    authorization::action_current(app, &live.target, &principal, &action).await?;
    let selected = if let Action::Play { selection, .. } = &action {
        Some(lookup::display_selection(app, live, selection).await?)
    } else {
        None
    };
    let request = super::identity::secret().map_err(|_| "storage_error")?;
    let receipt = {
        let mut registry = app
            .remote
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        registry.broker.admit(
            &principal,
            key,
            intent,
            request,
            live.target.clone(),
            action,
            Instant::now(),
        )?
    };
    live.notify.notify_one();
    let mut result = receipt_value(&receipt);
    if let Some(selected) = selected {
        result["selected_media"] = selected;
    }
    Ok(result)
}
async fn invoke(app: &Shared, agent: &Agent, name: &str, value: Value) -> Result<Value> {
    match name {
        "list_clients" => {
            let _: Empty = args(value)?;
            let (id, generation) = (agent.id.clone(), agent.generation);
            let rows = app
                .reads
                .run(move |db| {
                    let ids = db.remote_agent_device_ids(&id, generation)?;
                    Ok::<_, rusqlite::Error>(
                        db.remote_devices()?
                            .into_iter()
                            .filter(|d| ids.contains(&d.id))
                            .collect::<Vec<_>>(),
                    )
                })
                .await
                .map_err(|_| "storage_error")?;
            let mut clients = Vec::new();
            for d in rows {
                if let Some(live) = transport::get_live(app, &d.id) {
                    if authorization::scoped(app, agent, &live.target)
                        .await
                        .is_ok()
                    {
                        clients.push(json!({"client_id":d.id,"name":d.label,"online":true,"scope_id":live.target.scope,
                            "profile":live.grant.profile_name,"last_seen":d.last_seen,"capabilities":live.capabilities}));
                        continue;
                    }
                }
                let profile = d.last_profile.unwrap_or(d.base_profile);
                if authorization::offline_allowed(app, agent, &d, profile)
                    .await
                    .is_ok()
                {
                    clients.push(json!({"client_id":d.id,"name":d.label,"online":false,"last_seen":d.last_seen}));
                }
            }
            Ok(json!({"clients":clients}))
        }
        "search_media" => {
            let q: Search = args(value)?;
            let limit = q.limit.unwrap_or(10);
            if !(1..=20).contains(&limit) {
                return Err("invalid_request");
            }
            let (live, _) = scope(app, agent, &q.client_id, &q.scope_id).await?;
            let result = match (q.query, q.series_id) {
                (Some(query), None) => {
                    if query.chars().count() > 128
                        || !query.chars().any(char::is_alphanumeric)
                        || q.cursor.is_some()
                        || q.media_type
                            .as_deref()
                            .is_some_and(|s| !matches!(s, "movie" | "series"))
                        || q.year.is_some_and(|y| !(1800..=3000).contains(&y))
                    {
                        return Err("invalid_request");
                    }
                    lookup::titles(app, &live, query, q.media_type, q.year, limit).await?
                }
                (None, Some(series)) => {
                    if q.media_type.is_some() || q.year.is_some() {
                        return Err("invalid_request");
                    }
                    opaque(&series)?;
                    if let Some(cursor) = q.cursor.as_deref() {
                        opaque(cursor)?;
                    }
                    lookup::episodes(app, &live, &series, q.cursor.as_deref(), limit).await?
                }
                _ => return Err("invalid_request"),
            };
            authorization::scoped(app, agent, &live.target).await?;
            Ok(result)
        }
        "play_media" => {
            let q: Play = args(value)?;
            valid_key(&q.idempotency_key)?;
            opaque(&q.media_id)?;
            if !matches!(q.media_type.as_str(), "movie" | "episode") {
                return Err("invalid_request");
            }
            let start = q.start.as_deref().unwrap_or("resume");
            if !matches!(start, "resume" | "beginning") {
                return Err("invalid_request");
            }
            // The bounded async admission lane reserves the intent before
            // resolving it. No registry lock is held during library reads.
            let _admission =
                tokio::time::timeout(Duration::from_secs(2), app.remote.admission.lock())
                    .await
                    .map_err(|_| "device_busy")?;
            let (live, p) = scope(app, agent, &q.client_id, &q.scope_id).await?;
            if !p.play {
                return Err("forbidden");
            }
            let intent =
                json!({"tool":name,"client":q.client_id,"scope":q.scope_id,"id":q.media_id,
                "type":q.media_type,"start":start})
                .to_string();
            if let Some(r) = retry(app, agent, &live, &q.idempotency_key, &intent).await? {
                return Ok(r);
            }
            let selection =
                lookup::selection(app, &live, &q.media_id, &q.media_type, start == "beginning")
                    .await?;
            admit(
                app,
                agent,
                &live,
                &q.idempotency_key,
                &intent,
                Action::Play {
                    selection,
                    next_series: None,
                },
            )
            .await
        }
        "play_next_episode" => {
            let q: Next = args(value)?;
            valid_key(&q.idempotency_key)?;
            opaque(&q.series_id)?;
            let _admission =
                tokio::time::timeout(Duration::from_secs(2), app.remote.admission.lock())
                    .await
                    .map_err(|_| "device_busy")?;
            let (live, p) = scope(app, agent, &q.client_id, &q.scope_id).await?;
            if !p.play {
                return Err("forbidden");
            }
            let intent =
                json!({"tool":name,"client":q.client_id,"scope":q.scope_id,"series":q.series_id})
                    .to_string();
            if let Some(r) = retry(app, agent, &live, &q.idempotency_key, &intent).await? {
                return Ok(r);
            }
            let (selection, series) = lookup::next(app, &live, &q.series_id).await?;
            admit(
                app,
                agent,
                &live,
                &q.idempotency_key,
                &intent,
                Action::Play {
                    selection,
                    next_series: Some(series),
                },
            )
            .await
        }
        "control_playback" => {
            let q: Control = args(value)?;
            valid_key(&q.idempotency_key)?;
            if (q.action == "seek") != q.position_ms.is_some() {
                return Err("invalid_request");
            }
            let generation = q.playback_generation;
            let action = match q.action.as_str() {
                "pause" => Action::Pause { generation },
                "resume" => Action::Resume { generation },
                "stop" => Action::Stop { generation },
                "mute" => Action::Mute { generation },
                "unmute" => Action::Unmute { generation },
                "seek" => Action::Seek {
                    generation,
                    position_ms: q.position_ms.ok_or("invalid_request")?,
                },
                _ => return Err("invalid_request"),
            };
            let _admission =
                tokio::time::timeout(Duration::from_secs(2), app.remote.admission.lock())
                    .await
                    .map_err(|_| "device_busy")?;
            let (live, p) = scope(app, agent, &q.client_id, &q.scope_id).await?;
            if !p.control {
                return Err("forbidden");
            }
            let intent =
                json!({"tool":name,"client":q.client_id,"scope":q.scope_id,"action":action})
                    .to_string();
            if let Some(r) = retry(app, agent, &live, &q.idempotency_key, &intent).await? {
                return Ok(r);
            }
            admit(app, agent, &live, &q.idempotency_key, &intent, action).await
        }
        "get_playback_status" => {
            let q: Client = args(value)?;
            id(&q.client_id)?;
            if let Some(live) = transport::get_live(app, &q.client_id) {
                let (live, _) = authorization::scoped(app, agent, &live.target).await?;
                let mut result = json!({"client_id":q.client_id,"online":true,"scope_id":live.target.scope,
                    "profile":live.grant.profile_name,"fresh":false,"state":"unavailable"});
                if let Some((p, t)) = live
                    .playback
                    .as_ref()
                    .filter(|(_, t)| t.elapsed() < Duration::from_secs(35))
                {
                    if let Some(media) = p.media.as_ref() {
                        if let Ok(media) = lookup::display_media(app, &live, media).await {
                            result["media"] = media;
                            result["state"] = json!(p.state);
                            result["position_ms"] = json!(p.position_ms);
                            result["duration_ms"] = json!(p.duration_ms);
                            result["muted"] = json!(p.muted);
                            result["playback_generation"] = json!(p.playback_generation);
                            result["fresh"] = json!(true);
                        }
                    } else if p.state == "idle" {
                        result["state"] = json!("idle");
                        result["fresh"] = json!(true);
                    }
                    result["state_age_ms"] = json!(t.elapsed().as_millis() as u64);
                }
                authorization::scoped(app, agent, &live.target).await?;
                return Ok(result);
            }
            let device = q.client_id.clone();
            let d = app
                .reads
                .run(move |db| {
                    Ok::<_, rusqlite::Error>(
                        db.remote_devices()?.into_iter().find(|d| d.id == device),
                    )
                })
                .await
                .map_err(|_| "storage_error")?
                .ok_or("forbidden")?;
            authorization::offline_allowed(
                app,
                agent,
                &d,
                d.last_profile.unwrap_or(d.base_profile),
            )
            .await?;
            Ok(
                json!({"client_id":q.client_id,"online":false,"last_seen":d.last_seen,"fresh":false}),
            )
        }
        "get_command_status" => {
            let q: Command = args(value)?;
            id(&q.request_id)?;
            let principal = agent.principal();
            let target = {
                app.remote
                    .registry
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .broker
                    .record_target(&principal, &q.request_id, Instant::now())
            }
            .ok_or("outcome_unknown")?;
            let device = target.device.clone();
            let d = app
                .reads
                .run(move |db| {
                    Ok::<_, rusqlite::Error>(
                        db.remote_devices()?.into_iter().find(|d| d.id == device),
                    )
                })
                .await
                .map_err(|_| "storage_error")?
                .ok_or("forbidden")?;
            authorization::offline_allowed(app, agent, &d, target.profile).await?;
            let receipt = {
                app.remote
                    .registry
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .broker
                    .status(&principal, &q.request_id, Instant::now())
            }
            .ok_or("outcome_unknown")?;
            Ok(receipt_value(&receipt))
        }
        _ => Err("invalid_request"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seven_tools_and_strict_shapes() {
        let list = tools();
        assert_eq!(list.len(), 7);
        for (tool, name) in list.iter().zip(NAMES) {
            assert_eq!(tool["name"], name);
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        assert!(args::<Empty>(json!({"extra":1})).is_err());
        assert!(args::<Control>(json!({"client_id":"c","scope_id":"s","action":"seek","playback_generation":-1,"idempotency_key":"k"})).is_err());
        assert!(valid_key("").is_err());
    }
}
