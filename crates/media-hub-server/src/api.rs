use crate::{
    portals::Portal,
    state::{Grant, Shared},
};
use axum::{
    extract::{
        ws::{Message, WebSocket},
        MatchedPath, Path, Query, Request, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use media_hub_core::{diagnostics, kind_name, Command};
use media_hub_library::{BrowseOrder, BrowseSort, Entry, PersonalView};
use media_hub_providers::stalker::Kind;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, oneshot};

pub fn router(app: Shared) -> Router {
    let router = Router::new()
        .route("/api/v1/health", get(health))
        .route(
            "/api/v1/login",
            post(crate::login::login).delete(crate::login::logout),
        )
        .route(
            "/api/v1/password",
            get(crate::login::password_status).put(crate::login::set_password),
        )
        .route(
            "/api/v1/parental",
            get(crate::parental::status).put(crate::parental::set_pin),
        )
        .route(
            "/api/v1/parental/unlock",
            post(crate::parental::unlock).delete(crate::parental::lock),
        )
        .route("/api/v1/youtube/status", get(crate::youtube::status))
        .route(
            "/api/v1/youtube/connect",
            post(crate::youtube::connect).delete(crate::youtube::disconnect),
        )
        .route("/api/v1/youtube/playlists", get(crate::youtube::playlists))
        .route(
            "/api/v1/youtube/playlist-link",
            put(crate::youtube::playlist_link),
        )
        .route(
            "/api/v1/youtube/playlist-items",
            get(crate::youtube::playlist_items),
        )
        .route(
            "/api/v1/youtube/playlist-favorite",
            put(crate::youtube::playlist_favorite),
        )
        .route(
            "/api/v1/youtube/subscriptions",
            get(crate::youtube::subscriptions),
        )
        .route("/api/v1/youtube/videos", get(crate::youtube::videos))
        .route(
            "/api/v1/youtube/queue",
            get(crate::youtube::queue).put(crate::youtube::set_queue),
        )
        .route(
            "/api/v1/youtube/watch-next",
            put(crate::youtube::change_watch_next),
        )
        .route("/api/v1/youtube/watched", put(crate::youtube::watched))
        .route("/api/v1/youtube/favorite", put(crate::youtube::favorite))
        .route("/api/v1/youtube/library", get(crate::youtube::library))
        .route("/api/v1/capabilities", get(capabilities))
        .route(
            "/api/v1/local-library/roots",
            get(crate::local_library::roots).post(crate::local_library::save),
        )
        .route("/api/v1/local-library/folders",get(crate::local_library::folders))
        .route("/api/v1/local-library/details/{kind}/{id}",
            get(crate::local_library::read_details).put(crate::local_library::save_details)
                .layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)))
        .route("/api/v1/local-library/access",get(crate::local_library::access).put(crate::local_library::set_access))
        .route("/api/v1/local-library/roots/{id}",put(crate::local_library::edit).delete(crate::local_library::remove),
        )
        .route(
            "/api/v1/local-library/roots/{id}/scan",
            post(crate::local_library::scan),
        )
        .route(
            "/api/v1/local-library/scans/{job}",
            delete(crate::local_library::cancel),
        )
        .route("/api/v1/portals", get(portals).post(create_portal))
        .route(
            "/api/v1/portals/{id}",
            get(portal_details).put(update_portal).delete(delete_portal),
        )
        .route(
            "/api/v1/portals/{id}/connection",
            get(connection).post(connect).delete(disconnect),
        )
        .route("/api/v1/profiles", get(profiles).post(create_profile))
        .route("/api/v1/profiles/{id}", put(rename_profile))
        .route(
            "/api/v1/categories",
            get(categories).put(category_visibility),
        )
        .route("/api/v1/catalog", get(catalog))
        .route("/api/v1/catalog/index", get(catalog_index))
        .route("/api/v1/catalog/items", post(catalog_items))
        .route("/api/v1/live/adjacent", get(adjacent_live_channel))
        .route("/api/v1/catalog/counts", get(catalog_counts))
        .route("/api/v1/catalog/status", get(catalog_status))
        .route("/api/v1/catalog/refresh", post(refresh))
        .route("/api/v1/catalog/sync", post(sync))
        .route(
            "/api/v1/catalog/sync/{id}",
            get(sync_status).delete(cancel_sync),
        )
        .route("/api/v1/watch", get(watch).put(mark))
        .route("/api/v1/watch-next", put(change_watch_next))
        .route(
            "/api/v1/watch-next/refresh",
            post(crate::media::refresh_watch_next),
        )
        .route(
            "/api/v1/watch-next/refresh/{id}",
            delete(crate::media::cancel_watch_next_refresh),
        )
        .route("/api/v1/history", get(history))
        .route("/api/v1/events", get(events))
        .route("/api/v1/browser/events", get(browser_events))
        .route("/api/v1/browser/artwork", get(crate::artwork::get))
        .route("/api/v1/artwork", get(crate::artwork::get))
        .route(
            "/api/v1/browser/playback",
            post(crate::sessions::start_browser),
        )
        .route(
            "/api/v1/browser/stream/{client}/{ticket}",
            get(crate::browser_media::stream),
        )
        .route("/api/v1/details", get(crate::media::details))
        .route("/api/v1/epg", get(crate::media::epg))
        .route("/api/v1/catchup", get(crate::media::archive))
        .route("/api/v1/catchup/channels", get(crate::archive::channels))
        .route(
            "/api/v1/catchup/refresh",
            get(crate::archive::status).post(crate::archive::refresh),
        )
        .route(
            "/api/v1/transfers",
            get(crate::transfers::list).post(crate::transfers::enqueue),
        )
        .route(
            "/api/v1/transfers/{id}",
            put(crate::transfers::change).delete(crate::transfers::remove),
        )
        .route(
            "/api/v1/saved/stream/{client}/{ticket}",
            get(crate::transfers::stream),
        )
        .route(
            "/api/v1/series",
            get(crate::media::series).post(crate::media::sync_series),
        )
        .route(
            "/api/v1/series/refresh/{id}",
            delete(crate::media::cancel_series_refresh),
        )
        .route("/api/v1/search", get(crate::media::search))
        .route(
            "/api/v1/favorites",
            get(crate::media::favorites).put(crate::media::favorite),
        )
        .route(
            "/api/v1/portal-favorites",
            get(crate::media::portal_favorites).post(crate::media::refresh_portal_favorites),
        )
        .route("/api/v1/playback", post(crate::sessions::start))
        .route(
            "/api/v1/playback/{id}",
            get(crate::sessions::describe)
                .put(crate::sessions::checkpoint)
                .delete(crate::sessions::stop),
        );
    let router = if app.remote.settings.enabled {
        router.merge(crate::remote::routes())
    } else {
        router
    };
    let router = if app.remote.settings.mcp {
        router.merge(crate::remote::mcp::routes())
    } else {
        router
    };
    router
        .route_layer(middleware::from_fn(log_slow_request))
        .with_state(app)
}

// Record latency without logging bearer tokens, query strings, IDs or stream URLs.
async fn log_slow_request(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let browser_session = request
        .headers()
        .contains_key(crate::login::BROWSER_GRANT_HEADER);
    let started = std::time::Instant::now();
    let id = diagnostics::id();
    diagnostics::log(format_args!(
        "api start id={id} method={method} route={route}"
    ));
    let mut response = if diagnostics::enabled() {
        let future = next.run(request);
        tokio::pin!(future);
        loop {
            tokio::select! {
                response = &mut future => break response,
                _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {
                    diagnostics::log(format_args!("api pending id={id} method={method} route={route} elapsed_ms={}", started.elapsed().as_millis()));
                }
            }
        }
    } else {
        next.run(request).await
    };
    if browser_session || route == "/api/v1/login" {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("private, no-store"),
        );
    }
    let elapsed = started.elapsed().as_millis();
    diagnostics::log(format_args!(
        "api end id={id} method={method} route={route} status={} elapsed_ms={elapsed}",
        response.status().as_u16()
    ));
    if elapsed >= 500 {
        eprintln!(
            "slow API: {method} {route} status={} duration_ms={elapsed}",
            response.status().as_u16()
        );
    }
    response
}

#[derive(Clone)]
pub(crate) struct Error(
    StatusCode,
    &'static str,
    std::borrow::Cow<'static, str>,
    bool,
    Option<u64>,
);
pub(crate) type Result<T> = std::result::Result<T, Error>;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let mut response=(self.0, Json(json!({"error": {"code": self.1, "message": self.2, "retryable": self.3,"retry_after":self.4}}))).into_response();
        if let Some(seconds) = self.4 {
            response.headers_mut().insert(
                header::RETRY_AFTER,
                header::HeaderValue::from_str(&seconds.to_string()).expect("numeric header"),
            );
        }
        response
    }
}

impl Error {
    pub(crate) fn guide_fallback(&self) -> bool {
        self.1.starts_with("portal_")
    }
    pub(crate) fn catalog_retryable(&self) -> bool {
        self.3 && self.4.is_none() && self.1.starts_with("portal_")
    }
    pub(crate) fn retryable(&self) -> bool {
        self.3
    }
    pub(crate) fn code(&self) -> &'static str {
        self.1
    }
    pub(crate) fn retry_after(&self) -> Option<u64> {
        self.4
    }
    pub(crate) fn rate_limited(seconds: u64) -> Self {
        Self(
            StatusCode::TOO_MANY_REQUESTS,
            "portal_rate_limited",
            "The IPTV portal is rate limiting requests. Retry after the cooldown.".into(),
            true,
            Some(seconds),
        )
    }
    pub(crate) fn catalog_canceled() -> Self {
        Self(
            StatusCode::CONFLICT,
            "catalog_canceled",
            "Catalog refresh was withdrawn".into(),
            false,
            None,
        )
    }
    pub(crate) fn message(&self) -> &str {
        &self.2
    }
    pub(crate) fn unauthorized() -> Self {
        Self(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Valid client token required".into(),
            false,
            None,
        )
    }
    pub(crate) fn forbidden() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Scope is not authorized".into(),
            false,
            None,
        )
    }
    pub(crate) fn invalid_token() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "invalid_client_token",
            "Invalid client token".into(),
            false,
            None,
        )
    }
    pub(crate) fn invalid() -> Self {
        Self(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Invalid request".into(),
            false,
            None,
        )
    }
    pub(crate) fn playlist_unavailable() -> Self {
        Self(
            StatusCode::UNPROCESSABLE_ENTITY,
            "playlist_unavailable",
            "YouTube did not return a public or unlisted playlist for this ID.".into(),
            false,
            None,
        )
    }
    pub(crate) fn internal() -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_error",
            "Library operation failed".into(),
            true,
            None,
        )
    }
    pub(crate) fn playing() -> Self {
        Self(StatusCode::TOO_MANY_REQUESTS, "playback_active", "This portal account is in use. Stop playback on the other device or tab, or wait for the active recording or download to finish. A disconnected player's session may take about two minutes to expire.".into(), false, None)
    }
    pub(crate) fn busy() -> Self {
        Self(
            StatusCode::TOO_MANY_REQUESTS,
            "portal_busy",
            "The IPTV portal is handling another request. Retry shortly.".into(),
            true,
            None,
        )
    }
    pub(crate) fn portal() -> Self {
        Self(
            StatusCode::BAD_GATEWAY,
            "portal_error",
            "The upstream service could not complete this request.".into(),
            true,
            None,
        )
    }
    // Worker errors are strings. Only translate known provider categories, never
    // expose arbitrary upstream text, URLs, credentials or response bodies.
    pub(crate) fn provider_failure(reason: String) -> Self {
        match reason.as_str() {
            "portal request timed out" => Self(
                StatusCode::GATEWAY_TIMEOUT,
                "portal_timeout",
                "The IPTV portal did not respond in time.".into(),
                true,
                None,
            ),
            "portal transport failed" => Self(
                StatusCode::BAD_GATEWAY,
                "portal_unreachable",
                "Media Hub could not reach the IPTV portal.".into(),
                true,
                None,
            ),
            "portal authorization failed" => Self(
                StatusCode::BAD_GATEWAY,
                "portal_authentication",
                "The IPTV portal rejected its credentials. Check Portal Management settings."
                    .into(),
                false,
                None,
            ),
            _ if reason.starts_with("portal rate limited; retry after ") => {
                let seconds = reason
                    .strip_prefix("portal rate limited; retry after ")
                    .and_then(|s| s.strip_suffix(" seconds"))
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(60)
                    .clamp(1, 86400);
                Self::rate_limited(seconds)
            }
            _ if reason.starts_with("unexpected portal response:") => Self(
                StatusCode::BAD_GATEWAY,
                "portal_invalid_response",
                "The IPTV portal returned an invalid response.".into(),
                true,
                None,
            ),
            _ if reason.starts_with("portal returned HTTP ") => {
                let status = reason["portal returned HTTP ".len()..]
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u16>().ok());
                if let Some(code @ 100..=599) = status {
                    Self(
                        StatusCode::BAD_GATEWAY,
                        "portal_http_error",
                        format!("The IPTV portal returned HTTP {code}.").into(),
                        true,
                        None,
                    )
                } else {
                    Self::portal()
                }
            }
            _ => Self::portal(),
        }
    }
    pub(crate) fn library_conflict()->Self{
        Self(StatusCode::CONFLICT,"library_conflict","Category changed, scanning is active, or the name or folder is in use. Refresh and try again.".into(),false,None)
    }
    pub(crate) fn conflict() -> Self {
        Self(
            StatusCode::CONFLICT,
            "idempotency_conflict",
            "Idempotency key was already used for another selection".into(),
            false,
            None,
        )
    }
    pub(crate) fn version_required() -> Self {
        Self(
            StatusCode::CONFLICT,
            "version_required",
            "Multiple versions available; select one to play".into(),
            false,
            None,
        )
    }
    pub(crate) fn local_unavailable() -> Self {
        Self(
            StatusCode::CONFLICT,
            "local_media_unavailable",
            "Local media file is unavailable or has changed".into(),
            false,
            None,
        )
    }
    pub(crate) fn media_origin() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "browser_media_origin",
            "Provider media uses a destination that requires explicit approval".into(),
            false,
            None,
        )
    }
    pub(crate) fn media_format() -> Self {
        Self(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "browser_media_format",
            "Provider media format requires direct playback".into(),
            false,
            None,
        )
    }
    pub(crate) fn missing() -> Self {
        Self(
            StatusCode::NOT_FOUND,
            "not_found",
            "Item not found in this profile".into(),
            false,
            None,
        )
    }
}

fn map_portal_error(error: crate::portals::PortalConfigError) -> Error {
    use crate::portals::PortalConfigError as E;
    match error {
        E::Invalid(code, msg) => Error(StatusCode::BAD_REQUEST, code, msg.into(), false, None),
        E::Duplicate => Error(
            StatusCode::CONFLICT,
            "duplicate_portal",
            "A portal with this URL and MAC address already exists.".into(),
            false,
            None,
        ),
        E::Limit => Error(
            StatusCode::CONFLICT,
            "portal_limit",
            "Portal limit reached.".into(),
            false,
            None,
        ),
        E::Busy => Error::busy(),
        E::Forbidden => Error::forbidden(),
        E::Storage => Error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_error",
            "Cannot save portal configuration.".into(),
            false,
            None,
        ),
        E::Portal => Error::portal(),
    }
}

pub(crate) async fn auth(app: &Shared, headers: &HeaderMap) -> Result<Grant> {
    let all_values = headers.get_all(header::AUTHORIZATION);
    let mut values = all_values.iter();
    let browser_id = crate::login::browser_grant(headers)?;
    let token = match (values.next(), browser_id) {
        (Some(value), None) if values.next().is_none() => value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(Error::unauthorized)?,
        (None, Some(id)) => crate::login::browser_token(headers, id)?,
        _ => return Err(Error::unauthorized()),
    };
    let mut grant = app.authenticate(token).ok_or_else(Error::unauthorized)?;
    if browser_id.is_some() && grant.session_key.is_none() {
        return Err(Error::unauthorized());
    }
    let all = headers.get_all("x-profile-id");
    let mut selected = all.iter();
    if let Some(value) = selected.next() {
        let id = value
            .to_str()
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .ok_or_else(Error::invalid)?;
        if selected.next().is_some() {
            return Err(Error::invalid());
        }
        if id != grant.base_profile {
            let (account, client, base) = (
                app.portal(&grant).key.clone(),
                grant.client.clone(),
                grant.base_profile,
            );
            let profile = app
                .reads
                .run(move |db| db.connection_profiles(&account, &client, base))
                .await
                .map_err(|_| Error::internal())?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(Error::forbidden)?;
            grant.profile = profile.id;
            grant.profile_name = profile.name;
        }
    }
    if let Some(token) = headers.get("x-adult-session").and_then(|v| v.to_str().ok()) {
        grant.adult_session = app.parental.authorize(&grant, token);
    }
    {
        use crate::config::LocalLibraryAccess::*;
        grant.local_library=match crate::local_library::level(app,&grant).await?{1=>Read,2|3=>Manage,_=>None};
    }
    app.bind_catalog(grant).await
}

async fn scoped(app: &Shared, headers: &HeaderMap, id: &str) -> Result<Grant> {
    let grant = auth(app, headers).await?;
    if !app.portal(&grant).has_entry(id) {
        return Err(Error::forbidden());
    }
    Ok(grant)
}

pub(crate) fn kind(value: &str) -> Result<Kind> {
    match value {
        "live" => Ok(Kind::Live),
        "movie" => Ok(Kind::Movie),
        "series" => Ok(Kind::Series),
        _ => Err(Error::invalid()),
    }
}

pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}

// The raw provider JSON may contain commands, credentials or signed URLs.
pub(crate) fn entry(
    app: &Shared,
    row: Entry,
    artwork_base: &str,
    portal: &crate::portals::Portal,
) -> Value {
    let raw = serde_json::from_str(&row.item.raw).unwrap_or(Value::Null);
    let artwork = resolve_entry_artwork(&raw, artwork_base);
    let logo_available =
        row.item.kind == "live" && app.channel_logos.has_logo(&row.item.title, &raw);
    let catchup = row.item.kind == "live"
        && media_hub_providers::stalker::archive_enabled(&raw)
        && app
            .archive_cache
            .available(&portal.archive_scope(), &row.item.id);
    let year = media_hub_providers::stalker::field(&raw, &["year"]);
    let mut obj = json!({"id": row.item.id, "kind": row.item.kind, "parent": row.item.parent,
        "title": row.item.title, "channel_number": row.channel_number, "added": row.item.added, "favorite": row.favorite, "portal_favorite": row.portal_favorite,
        "watched": row.watched, "position": row.position, "artwork": artwork, "logo_available": logo_available,"catchup":catchup});
    if let Some(year) = year {
        obj["year"] = json!(year);
    }
    obj
}

pub(crate) fn entry_with_extras(
    app: &Shared,
    row: Entry,
    artwork_base: &str,
    portal: &crate::portals::Portal,
    progress: Option<f32>,
    seasons: Option<usize>,
) -> Value {
    let mut obj = entry(app, row, artwork_base, portal);
    if let Some(progress) = progress {
        obj["progress"] = json!(progress);
    }
    if let Some(seasons) = seasons {
        obj["seasons"] = json!(seasons);
    }
    obj
}

pub(crate) fn entry_artwork(raw: &str, base: &str) -> Option<String> {
    resolve_entry_artwork(&serde_json::from_str(raw).ok()?, base)
}

fn resolve_entry_artwork(raw: &Value, base: &str) -> Option<String> {
    let artwork = media_hub_core::artwork::artwork_url(raw)?;
    media_hub_core::artwork::resolve_artwork_url(base, &artwork)
}

async fn health(State(app): State<Shared>) -> Result<Json<Value>> {
    app.reads
        .run(|_| Ok::<_, std::convert::Infallible>(()))
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(
        json!({"status": "ready", "api": 1, "version": env!("CARGO_PKG_VERSION")}),
    ))
}

async fn capabilities(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let manager=crate::local_library::level(&app,&grant).await?==3;
    Ok(Json(
        json!({"api": 1, "catchup": true, "transfers": app.transfers.contains_key(&grant.account), "cached_catalog": true, "catalog_refresh": true, "catalog_index": true, "catalog_window":true, "catalog_status":true, "result_windows":true, "catchup_window":true, "catchup_tools":true, "scoped_catalog_sync": true,
        "watch_mark": true, "events": true, "playback_sessions": true, "series": true, "epg": true, "search": true, "favorites": true, "remote_control": app.remote.settings.enabled,
        "local_library": grant.local_library != crate::config::LocalLibraryAccess::None,
        "local_categories": manager,
        "local_library_manage": grant.local_library == crate::config::LocalLibraryAccess::Manage}),
    ))
}

async fn portals(State(app): State<Shared>, headers: HeaderMap) -> Result<Response> {
    let grant = auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    let mut response =
        Json(json!(portal.list_summaries(grant.session_key.is_none()))).into_response();
    crate::login::renew_browser_cookie(&headers, &mut response)?;
    Ok(response)
}

async fn create_portal(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<crate::portals::PortalInput>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = auth(&app, &headers).await?;
    crate::login::verify_recovery_grant(&grant)?;
    let portal = app.portal(&grant);
    let others = app.other_portal_identities(&grant.account, None);
    let entry = portal
        .create_entry(input, &others)
        .map_err(map_portal_error)?;
    app.events.publish(grant.account, None, "portals");
    Ok(Json(entry))
}

async fn portal_details(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let grant = scoped(&app, &headers, &id).await?;
    crate::login::verify_recovery_grant(&grant)?;
    let details = app
        .portal(&grant)
        .inspect(&id)
        .ok_or_else(Error::forbidden)?;
    Ok(Json(details))
}

async fn update_portal(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<crate::portals::PortalInput>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = scoped(&app, &headers, &id).await?;
    crate::login::verify_recovery_grant(&grant)?;
    let portal = app.portal(&grant);
    let others = app.other_portal_identities(&grant.account, Some(&id));
    let events = app.events.clone();
    tokio::spawn(async move {
        let entry = portal
            .update_entry(&id, input, &others, grant.profile)
            .await
            .map_err(map_portal_error)?;
        events.publish(grant.account, None, "portals");
        Ok(Json(entry))
    })
    .await
    .map_err(|_| Error::internal())?
}

async fn delete_portal(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = scoped(&app, &headers, &id).await?;
    crate::login::verify_recovery_grant(&grant)?;
    app.portal(&grant)
        .remove_entry(&id)
        .map_err(map_portal_error)?;
    app.events.publish(grant.account, None, "portals");
    Ok(Json(json!({"updated": true})))
}

fn profile_json(grant: &Grant, profile: media_hub_library::Named) -> Value {
    json!({"id":profile.id,"name":profile.name,"account":grant.account,"client":grant.client,
        "default":profile.id==grant.base_profile})
}

async fn profiles(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let (account, client, base) = (
        app.portal(&grant).key.clone(),
        grant.client.clone(),
        grant.base_profile,
    );
    let rows = app
        .reads
        .run(move |db| db.connection_profiles(&account, &client, base))
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|p| profile_json(&grant, p))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileName {
    name: String,
}

async fn create_profile(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<ProfileName>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    if input.name.trim().is_empty()
        || input.name.len() > 128
        || input.name.chars().any(char::is_control)
    {
        return Err(Error::invalid());
    }
    let (account, client, base) = (
        app.portal(&grant).key.clone(),
        grant.client.clone(),
        grant.base_profile,
    );
    let profile = app
        .store
        .run(move |db| db.create_connection_profile(&account, &client, base, &input.name))
        .await
        .map_err(|_| Error::internal())?
        .ok_or_else(|| {
            Error(
                StatusCode::CONFLICT,
                "profile_unavailable",
                "Profile name unavailable or limit reached".into(),
                false,
                None,
            )
        })?;
    Ok(Json(profile_json(&grant, profile)))
}

async fn rename_profile(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<ProfileName>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    if id <= 0
        || input.name.trim().is_empty()
        || input.name.len() > 128
        || input.name.chars().any(char::is_control)
    {
        return Err(Error::invalid());
    }
    let (account, client, base) = (
        app.portal(&grant).key.clone(),
        grant.client.clone(),
        grant.base_profile,
    );
    let updated = app
        .store
        .run(move |db| db.rename_connection_profile(&account, &client, base, id, &input.name))
        .await
        .map_err(|_| Error::internal())?;
    if !updated {
        return Err(Error(
            StatusCode::CONFLICT,
            "profile_unavailable",
            "Profile cannot be renamed or name unavailable".into(),
            false,
            None,
        ));
    }
    Ok(Json(json!({"updated":true})))
}

async fn connection(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let grant = scoped(&app, &headers, &id).await?;
    let value = app
        .portal(&grant)
        .entry_connection(&id)
        .ok_or_else(Error::forbidden)?;
    Ok(Json(value))
}

async fn connect(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = scoped(&app, &headers, &id).await?;
    let portal = app.portal(&grant);
    let events = app.events.clone();
    // Own the operation independently of the HTTP response; a disconnect
    // cannot leave an unconsumed Connect event for the next request.
    tokio::spawn(async move {
        let before = portal.remote_scope();
        let connected = portal.connect_entry(&id, grant.profile).await;
        if connected.is_ok() || before != portal.remote_scope() {
            events.publish(grant.account, None, "portals");
        }
        connected.map_err(map_portal_error)?;
        // Connection and background catalog sync are separate operations.
        // Explicit refresh clients must not race an unsolicited sync.
        Ok(Json(json!({"connected": true})))
    })
    .await
    .map_err(|_| Error::internal())?
}

async fn disconnect(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = scoped(&app, &headers, &id).await?;
    let portal = app.portal(&grant);
    let connected = portal
        .disconnect_entry(&id)
        .await
        .map_err(map_portal_error)?;
    app.events.publish(grant.account, None, "portals");
    Ok(Json(json!({"connected": connected})))
}

#[derive(Deserialize)]
struct MediaSource {source:Option<String>}
#[derive(Deserialize)]
struct CategoryQuery {
    kind: String,
}

async fn categories(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<CategoryQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&query.kind)?);
    let locked = grant.adult_session.is_none();
    let profile = grant.catalog_profile();
    let rows = app
        .reads
        .run(move |db| db.with_parental_lock(locked, |db| db.cached_categories(profile, kind)))
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(stale_catalog());
    }
    Ok(Json(json!(rows
        .into_iter()
        .map(|r| json!({"id": r.id, "name": r.name,
        "hidden": r.hidden}))
        .collect::<Vec<_>>())))
}

async fn catalog_counts(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<CategoryQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&query.kind)?);
    let locked = grant.adult_session.is_none();
    let profile = grant.catalog_profile();
    let local=if crate::local_library::enabled(&app,&grant,Some(kind)){Some(crate::local_library::profile(&app,&grant).await?)}else{None};
    let counts = app
        .count_reads
        .run(move |db| db.with_parental_lock(locked, |db| {
            let mut counts=db.catalog_counts(profile,kind)?;
            if let Some(local)=local{
                let extra=db.catalog_counts(local,kind)?;
                counts.all+=extra.all;counts.favorites+=extra.favorites;
            }
            Ok::<_,rusqlite::Error>(counts)
        }))
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(stale_catalog());
    }
    Ok(Json(
        json!({"all": counts.all, "favorites": counts.favorites, "categories": counts.categories}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryVisibility {
    kind: String,
    id: String,
    hidden: bool,
}

async fn category_visibility(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(source):Query<MediaSource>,
    Json(input): Json<CategoryVisibility>,
) -> Result<Json<Value>> {
    let mut grant=auth(&app,&headers).await?;
    if source.source.as_deref()==Some("local"){
        let profile=crate::local_library::profile(&app,&grant).await?;
        grant.catalog.as_mut().ok_or_else(Error::internal)?.profile=profile;
    }else if source.source.as_deref().is_some_and(|v|v!="portal"){return Err(Error::invalid())}

    let kind = kind_name(kind(&input.kind)?);
    if input.id == "*" || !identifier(&input.id) {
        return Err(Error::invalid());
    }
    let events = app.events.clone();
    let locked = grant.adult_session.is_none();
    let updated = app
        .store
        .run(move |db| {
            if !db
                .with_parental_lock(locked, |db| {
                    db.cached_categories(grant.catalog_profile(), kind)
                })?
                .iter()
                .any(|row| row.id == input.id)
            {
                return Ok(false);
            }
            db.exclude(grant.catalog_profile(), kind, &input.id, input.hidden)?;
            events.publish(grant.account, Some(grant.profile), "catalog");
            Ok::<_, rusqlite::Error>(true)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !updated {
        return Err(Error::missing());
    }
    Ok(Json(json!({"updated": true})))
}

#[derive(Deserialize)]
struct CatalogQuery {
    kind: String,
    sort: Option<String>,
    pin_favorites: Option<bool>,
    category: Option<String>,
    #[serde(default)]
    q: String,
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    window: bool,
    revision: Option<String>,
    source: Option<String>,
}

pub(crate) fn browse_sort(value: Option<&str>, kind: Option<&str>) -> Result<BrowseOrder> {
    parse_sort(value, kind, false)
}

pub(crate) fn favorite_sort(value: Option<&str>, kind: Option<&str>) -> Result<BrowseOrder> {
    parse_sort(value, kind, true)
}

fn parse_sort(value: Option<&str>, kind: Option<&str>, favorites: bool) -> Result<BrowseOrder> {
    let base = value.and_then(|v| v.strip_prefix("recent_"));
    if base.is_some() && !matches!(kind, Some("live" | "series")) {
        return Err(Error::invalid());
    }
    let fallback = match base.or(value) {
        None | Some("name") => Ok(BrowseSort::Name),
        Some("name_desc") => Ok(BrowseSort::NameDescending),
        Some("updated") if favorites || kind != Some("live") => Ok(BrowseSort::Updated),
        Some("updated_asc") if favorites => Ok(BrowseSort::UpdatedAscending),
        Some("channel_number") if kind == Some("live") => Ok(BrowseSort::ChannelNumber),
        Some("channel_number_desc") if kind == Some("live") => {
            Ok(BrowseSort::ChannelNumberDescending)
        }
        _ => Err(Error::invalid()),
    }?;
    Ok(BrowseOrder {
        fallback,
        recent: base.is_some(),
    })
}

async fn catalog(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<CatalogQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&query.kind)?);
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit)
        || query.q.len() > 512
        || query
            .revision
            .as_ref()
            .is_some_and(|r| !query.window || r.len() != 64)
        || query
            .category
            .as_ref()
            .is_some_and(|c| c == "*" || !identifier(c))
    {
        return Err(Error::invalid());
    }
    if query
        .source
        .as_deref()
        .is_some_and(|s| !matches!(s, "portal" | "local" | "all"))
        || (query.source.as_deref() == Some("all") && query.category.is_some())
    {
        return Err(Error::invalid());
    }
    if query.source.as_deref() == Some("local") {
        if grant.local_library == crate::config::LocalLibraryAccess::None {
            return Err(Error::forbidden());
        }
        let roots = app
            .local_libraries.read().unwrap()
            .get(&grant.account)
            .cloned()
            .unwrap_or_default();
        let matching_roots: Vec<_> = roots
            .into_iter()
            .filter(|r| r.kind == kind && query.category.as_ref().is_none_or(|id| id == &r.id))
            .collect();
        if query.category.is_some() && matching_roots.is_empty() {
            return Err(Error::missing());
        }
    }
    if query.source.as_deref()==Some("local")|| (query.source.as_deref()==Some("all")&&crate::local_library::enabled(&app,&grant,Some(kind))){
        let local=crate::local_library::profile(&app,&grant).await?;
        return crate::local_library::combined(&app,&grant,media_hub_library::CombinedQuery{
            local,portal:(query.source.as_deref()==Some("all")).then(||grant.catalog_profile()),kind:Some(kind.into()),category:query.category,text:query.q,limit,offset:query.offset,
            order:browse_sort(query.sort.as_deref(),Some(kind))?,pin:query.pin_favorites.unwrap_or(true),search:false,favorites:false
        },query.revision,false).await
    }
    diagnostics::log(format_args!(
        "catalog read kind={kind} category_selected={} filtered={} limit={limit} offset={}",
        query.category.is_some(),
        !query.q.is_empty(),
        query.offset
    ));
    let sort = browse_sort(query.sort.as_deref(), Some(kind))?;
    let pin = query.pin_favorites.unwrap_or(true);
    diagnostics::log(format_args!(
        "catalog order sort={sort:?} pin_favorites={pin}"
    ));
    let locked = grant.adult_session.is_none();
    let portal = app.portal(&grant);
    let account = grant.catalog_account().to_owned();
    let profile = grant.catalog_profile();
    let scope = grant.catalog_scope().clone();
    let (rows, progresses, season_counts, window) = app
        .reads
        .run(move |db| {
            let (rows, window) = if query.window {
                let (rows, total, digest) = db.with_parental_lock(locked, |db| {
                    db.server_catalog_window(
                        profile,
                        kind,
                        query.category.as_deref(),
                        &query.q,
                        limit,
                        query.offset,
                        sort,
                        pin,
                    )
                })?;
                use sha2::{Digest, Sha256};
                let revision = format!("{:x}", Sha256::digest(json!([scope, digest]).to_string()));
                (rows, Some((total, revision, query.revision)))
            } else {
                (
                    db.with_parental_lock(locked, |db| {
                        db.server_catalog(
                            profile,
                            kind,
                            query.category.as_deref(),
                            &query.q,
                            limit,
                            query.offset,
                            sort,
                            pin,
                        )
                    })?,
                    None,
                )
            };
            let progresses = if kind == "movie" {
                let ids: Vec<_> = rows.iter().map(|row| row.item.id.clone()).collect();
                db.resume_progresses_for_ids(profile, kind, &ids)?
            } else {
                Default::default()
            };
            let season_counts = if kind == "series" {
                let ids: Vec<_> = rows.iter().map(crate::media::series_id).collect();
                db.cached_season_counts_for_ids(&account, &ids)?
            } else {
                Default::default()
            };
            Ok::<_, rusqlite::Error>((rows, progresses, season_counts, window))
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(stale_catalog());
    }
    if window
        .as_ref()
        .is_some_and(|(_, revision, expected)| expected.as_ref().is_some_and(|e| e != revision))
    {
        return Err(stale_catalog());
    }
    let artwork_base = portal.artwork_base();
    diagnostics::log(format_args!(
        "catalog result kind={kind} rows={}",
        rows.len()
    ));
    let _trace = diagnostics::Span::new("catalog.serialize");
    let mut value = json!({"items": rows.into_iter().map(|row| {
        let progress = progresses.get(&(row.item.kind.clone(), row.item.id.clone())).copied();
        let seasons = if row.item.kind == "series" { season_counts.get(&crate::media::series_id(&row)).copied() } else { None };
        entry_with_extras(&app, row, &artwork_base, &portal, progress, seasons)
    }).collect::<Vec<_>>(), "limit": limit});
    if let Some((total, revision, _)) = window {
        value["total"] = json!(total);
        value["revision"] = json!(revision);
    }
    Ok(Json(value))
}

#[derive(Deserialize)]
struct IndexQuery {
    kind: String,
    category: Option<String>,
    sort: Option<String>,
    pin_favorites: Option<bool>,
    offset: Option<usize>,
    limit: Option<usize>,
    revision: Option<String>,
}
#[derive(Deserialize)]
struct CatalogItems {
    kind: String,
    category: Option<String>,
    sort: Option<String>,
    pin_favorites: Option<bool>,
    revision: String,
    ids: Vec<String>,
}

fn snapshot_revision(
    scope: &(String, u64),
    profile: i64,
    locked: bool,
    kind: &str,
    category: Option<&str>,
    sort: BrowseOrder,
    pin: bool,
    projection_digest: &str,
) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "{:x}",
        Sha256::digest(
            json!([
                scope,
                profile,
                locked,
                kind,
                category,
                format!("{sort:?}"),
                pin,
                projection_digest
            ])
            .to_string()
        )
    )
}
pub(crate) fn stale_catalog() -> Error {
    Error(
        StatusCode::CONFLICT,
        "catalog_revision_changed",
        "The catalog has changed. Reload the current list.".into(),
        true,
        None,
    )
}
async fn catalog_index(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<IndexQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&q.kind)?);
    if q.category
        .as_ref()
        .is_some_and(|id| id == "*" || !identifier(id))
        || q.limit.is_some_and(|n| !(1..=2000).contains(&n))
        || q.offset
            .is_some_and(|n| n > media_hub_library::CATALOG_INDEX_LIMIT as usize)
        || q.revision.as_ref().is_some_and(|r| r.len() != 64)
    {
        return Err(Error::invalid());
    }
    let sort = browse_sort(q.sort.as_deref(), Some(kind))?;
    let pin = q.pin_favorites.unwrap_or(true);
    let locked = grant.adult_session.is_none();
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().clone();
    let profile = grant.catalog_profile();
    let category = q.category;
    let revision_scope = scope.clone();
    let result = app
        .reads
        .run(move |db| {
            let snapshot = db
                .with_parental_lock(locked, |db| {
                    db.server_catalog_snapshot(profile, kind, category.as_deref(), sort, pin, None)
                })?
                .ok_or(rusqlite::Error::InvalidQuery)?;
            let revision = snapshot_revision(
                &revision_scope,
                profile,
                locked,
                kind,
                category.as_deref(),
                sort,
                pin,
                &snapshot.digest,
            );
            Ok::<_, rusqlite::Error>((snapshot, revision))
        })
        .await
        .map_err(|_| Error::internal())?;
    if portal.remote_scope() != scope || !app.catalog_current(&grant) {
        return Err(stale_catalog());
    }
    let (snapshot, revision) = result;
    if !snapshot.bounded {
        return Ok(Json(
            json!({"bounded":false,"complete":snapshot.complete,"items":[]}),
        ));
    }
    if q.revision
        .as_ref()
        .is_some_and(|expected| expected != &revision)
    {
        return Err(stale_catalog());
    }
    let available = snapshot.titles.len();
    let offset = q.offset.unwrap_or(0);
    let limit = q
        .limit
        .unwrap_or(media_hub_library::CATALOG_INDEX_LIMIT as usize);
    let next_offset = (offset.saturating_add(limit) < available).then_some(offset + limit);
    let items = snapshot
        .titles
        .iter()
        .skip(offset)
        .take(limit)
        .map(|t| json!({"id":t.id,"title":t.title,"channel_number":t.channel_number}))
        .collect::<Vec<_>>();
    if serde_json::to_vec(&items)
        .map_err(|_| Error::internal())?
        .len()
        > 2 * 1024 * 1024
    {
        return Ok(Json(
            json!({"bounded":false,"complete":snapshot.complete,"available":available,"items":[]}),
        ));
    }
    Ok(Json(
        json!({"bounded":true,"complete":snapshot.complete,"revision":revision,
        "available":available,"offset":offset,"next_offset":next_offset,"items":items}),
    ))
}
async fn catalog_items(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<CatalogItems>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&q.kind)?);
    if q.ids.is_empty()
        || q.ids.len() > 200
        || q.ids.iter().any(|id| !identifier(id))
        || q.revision.len() != 64
        || q.category
            .as_ref()
            .is_some_and(|id| id == "*" || !identifier(id))
    {
        return Err(Error::invalid());
    }
    let sort = browse_sort(q.sort.as_deref(), Some(kind))?;
    let pin = q.pin_favorites.unwrap_or(true);
    let locked = grant.adult_session.is_none();
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().clone();
    let profile = grant.catalog_profile();
    let account = grant.catalog_account().to_owned();
    let revision_scope = scope.clone();
    let result = app
        .reads
        .run(move |db| {
            let Some(snapshot) = db.with_parental_lock(locked, |db| {
                db.server_catalog_snapshot(
                    profile,
                    kind,
                    q.category.as_deref(),
                    sort,
                    pin,
                    Some(&q.ids),
                )
            })?
            else {
                return Ok::<_, rusqlite::Error>(None);
            };
            if snapshot_revision(
                &revision_scope,
                profile,
                locked,
                kind,
                q.category.as_deref(),
                sort,
                pin,
                &snapshot.digest,
            ) != q.revision
            {
                return Ok(None);
            }
            let rows = snapshot.rows;
            let progresses = if kind == "movie" {
                db.resume_progresses_for_ids(profile, kind, &q.ids)?
            } else {
                Default::default()
            };
            let season_counts = if kind == "series" {
                db.cached_season_counts_for_ids(
                    &account,
                    &rows.iter().map(crate::media::series_id).collect::<Vec<_>>(),
                )?
            } else {
                Default::default()
            };
            Ok(Some((rows, progresses, season_counts)))
        })
        .await
        .map_err(|_| Error::internal())?;
    if portal.remote_scope() != scope || !app.catalog_current(&grant) {
        return Err(stale_catalog());
    }
    let (rows, progresses, seasons) = result.ok_or_else(stale_catalog)?;
    let artwork_base = portal.artwork_base();
    Ok(Json(json!({"items":rows.into_iter().map(|row|{
        let progress=progresses.get(&(row.item.kind.clone(),row.item.id.clone())).copied();
        let count=if row.item.kind=="series"{seasons.get(&crate::media::series_id(&row)).copied()}else{None};
        entry_with_extras(&app,row,&artwork_base,&portal,progress,count)
    }).collect::<Vec<_>>()})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    kind: String,
    category: Option<String>,
}

#[derive(Deserialize)]
struct AdjacentLiveChannel {
    id: String,
    category: Option<String>,
    sort: Option<String>,
    pin_favorites: Option<bool>,
    filter: Option<String>,
    #[serde(default)]
    previous: bool,
}

async fn adjacent_live_channel(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<AdjacentLiveChannel>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    if !identifier(&query.id)
        || query
            .category
            .as_ref()
            .is_some_and(|category| !identifier(category))
        || query
            .filter
            .as_ref()
            .is_some_and(|filter| filter.len() > 512)
    {
        return Err(Error::invalid());
    }
    let sort = browse_sort(query.sort.as_deref(), Some("live"))?;
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    let locked = grant.adult_session.is_none();
    let adjacent = app
        .reads
        .run(move |db| {
            let mut rows = db.with_parental_lock(locked, |db| {
                if query.category.as_deref() == Some("favorites") {
                    db.server_favorite_entries_sorted(
                        grant.catalog_profile(),
                        Some("live"),
                        false,
                        u32::MAX,
                        0,
                        sort,
                    )
                } else {
                    db.server_catalog(
                        grant.catalog_profile(),
                        "live",
                        query.category.as_deref(),
                        "",
                        u32::MAX,
                        0,
                        sort,
                        query.pin_favorites.unwrap_or(true),
                    )
                }
            })?;
            if let Some(filter) = query.filter {
                let filter = filter.to_lowercase();
                rows.retain(|row| row.item.title.to_lowercase().contains(&filter));
            }
            let index = match rows.iter().position(|row| row.item.id == query.id) {
                Some(_) if rows.len() == 1 => None,
                Some(index) if query.previous => {
                    Some(index.checked_sub(1).unwrap_or(rows.len() - 1))
                }
                Some(index) => Some((index + 1) % rows.len()),
                None if rows.is_empty() => None,
                None if query.previous => Some(rows.len() - 1),
                None => Some(0),
            };
            Ok::<_, rusqlite::Error>(index.map(|index| rows.swap_remove(index)))
        })
        .await
        .map_err(|_| Error::internal())?;
    Ok(Json(adjacent.map_or(Value::Null, |row| {
        entry(&app, row, &artwork_base, &portal)
    })))
}

async fn authorize_catalog_scope(
    app: &Shared,
    grant: &Grant,
    kind: Kind,
    category: Option<&str>,
) -> Result<()> {
    if let Some(id) = category {
        if id == "*" || !identifier(id) {
            return Err(Error::invalid());
        }
        let (id, profile, locked) = (
            id.to_owned(),
            grant.catalog_profile(),
            grant.adult_session.is_none(),
        );
        let visible = app
            .reads
            .run(move |db| {
                db.with_parental_lock(locked, |db| db.cached_categories(profile, kind_name(kind)))
            })
            .await
            .map_err(|_| Error::internal())?;
        if !visible.iter().any(|row| row.id == id && !row.hidden) {
            return Err(Error::missing());
        }
    }
    Ok(())
}

async fn refresh(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(input): Json<Refresh>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind(&input.kind)?;
    authorize_catalog_scope(&app, &grant, kind, input.category.as_deref()).await?;
    tokio::spawn(async move {
        refresh_scope(
            &app,
            &grant,
            kind,
            input.category.clone(),
            false,
            kind == Kind::Live,
            true,
            true,
        )
        .await?;
        let count = visible_coverage(&app, &grant, kind, input.category).await?;
        Ok(Json(json!({"count":count})))
    })
    .await
    .map_err(|_| Error::internal())?
}

async fn refresh_scope(
    app: &Shared,
    grant: &Grant,
    kind: Kind,
    category: Option<String>,
    background: bool,
    refresh_live: bool,
    notify: bool,
    required: bool,
) -> Result<usize> {
    let portal = app.portal(grant);
    let scope = grant.catalog_scope().clone();
    let key = (scope.0.clone(), scope.1, kind_name(kind), category.clone());
    if let Some(seconds) = portal.catalog_jobs.provider_cooldown(&key) {
        return Err(Error::rate_limited(seconds));
    }
    if background && portal.catalog_jobs.cooling_down(&key) {
        return Err(Error::busy());
    }
    let _demand = required.then(|| portal.catalog_jobs.require(key.clone()));
    portal
        .catalog_flights
        .run(key.clone(), async {
            let mut attempt = 0;
            let result = loop {
                if portal.remote_scope() != scope {
                    return Err(Error::missing());
                }
                if !portal.catalog_jobs.demanded(&key) {
                    return Err(Error::catalog_canceled());
                }
                let result = if let Some(category) = category.clone() {
                    refresh_items(
                        app,
                        &portal,
                        grant,
                        kind,
                        category,
                        refresh_live,
                        notify,
                        background,
                        key.clone(),
                    )
                    .await
                } else {
                    refresh_categories(app, &portal, grant, kind, background, &key).await
                };
                // Resume durable scans after a transient failure without holding
                // portal admission during backoff. Background maintenance uses
                // the registry cooldown instead of retrying in-place.
                if background
                    || attempt >= 1
                    || !result.as_ref().err().is_some_and(Error::catalog_retryable)
                {
                    break result;
                }
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            };
            portal.catalog_jobs.record(&key, &result);
            result
        })
        .await
}

async fn refresh_categories(
    app: &Shared,
    portal: &Portal,
    grant: &Grant,
    kind: Kind,
    background: bool,
    job_key: &crate::catalog_jobs::Key,
) -> Result<usize> {
    let _trace = diagnostics::Span::new("catalog.refresh_categories");
    let scope = (job_key.0.clone(), job_key.1);
    let mut guard = portal.catalog_lock(job_key, background).await?;
    if portal.remote_scope() != scope {
        return Err(Error::missing());
    }
    if !portal.catalog_jobs.demanded(job_key) {
        return Err(Error::catalog_canceled());
    }
    let owner = app.portal(grant);
    let key = grant.catalog_account().to_owned();
    let profile = grant.catalog_profile();
    let rows = crate::scheduler::run_page(async move {
        owner
            .connect(&mut guard, profile)
            .await
            .map_err(Error::provider_failure)?;
        let (reply, result) = oneshot::channel();
        owner
            .commands
            .send(Command::Categories(key, kind, reply))
            .map_err(|_| Error::portal())?;
        let rows = result
            .await
            .map_err(|_| Error::portal())?
            .map_err(Error::provider_failure)?;
        drop(guard);
        Ok(rows)
    })
    .await?;
    let (key, account, profile, events) = (
        grant.catalog_account().to_owned(),
        grant.account.clone(),
        grant.catalog_profile(),
        app.events.clone(),
    );
    let owner = app.portal(grant);
    app.store
        .run(move |db| {
            owner.with_catalog_scope(&scope, || {
                let rows =
                    db.register_catalog_categories(&key, &scope.0, profile, kind_name(kind), rows)?;
                events.publish_catalog(account, kind_name(kind), None);
                Ok(rows.len())
            })
        })
        .await
        .map_err(|_| Error::internal())?
        .ok_or_else(Error::missing)
}

async fn refresh_items(
    app: &Shared,
    portal: &Portal,
    grant: &Grant,
    kind: Kind,
    category: String,
    mut refresh_live: bool,
    notify: bool,
    background: bool,
    job_key: crate::catalog_jobs::Key,
) -> Result<usize> {
    let _trace = diagnostics::Span::new("catalog.refresh_items");
    diagnostics::log(format_args!(
        "catalog refresh items kind={} notify={notify}",
        kind_name(kind)
    ));
    let scope = (job_key.0.clone(), job_key.1);
    let key = grant.catalog_account().to_owned();
    let kind_text = kind_name(kind);
    let mut pages = if kind == Kind::Live {
        Box::default()
    } else {
        Box::new(media_hub_providers::stalker::CatalogPages::staged())
    };
    if kind != Kind::Live {
        let (scan_key, identity, scan_category) = (key.clone(), scope.0.clone(), category.clone());
        let restored = app
            .reads
            .run(move |db| {
                db.load_catalog_scan_state(&scan_key, &identity, kind_text, &scan_category)
            })
            .await
            .map_err(|_| Error::internal())?;
        if let Some((checkpoint, seen, bytes)) = restored {
            if let Some(restored) =
                media_hub_providers::stalker::CatalogPages::restore_staged(&checkpoint, seen, bytes)
            {
                pages = Box::new(restored);
            } else {
                let (key, identity, category) = (
                    grant.catalog_account().to_owned(),
                    scope.0.clone(),
                    category.clone(),
                );
                app.store
                    .run(move |db| db.discard_catalog_scan(&key, &identity, kind_text, &category))
                    .await
                    .map_err(|_| Error::internal())?;
            }
        } else {
            // Expired checkpoints may still have staging rows.
            let (key, identity, category) = (
                grant.catalog_account().to_owned(),
                scope.0.clone(),
                category.clone(),
            );
            app.store
                .run(move |db| db.discard_catalog_scan(&key, &identity, kind_text, &category))
                .await
                .map_err(|_| Error::internal())?;
        }
    }
    let mut last_event = std::time::Instant::now() - std::time::Duration::from_secs(2);
    loop {
        if portal.remote_scope() != scope {
            return Err(Error::missing());
        }
        if !portal.catalog_jobs.demanded(&job_key) {
            return Err(Error::catalog_canceled());
        }
        // A selected category joins or promotes the same scan; admission is
        // released after each provider page, before SQLite staging.
        let mut guard = portal.catalog_lock(&job_key, background).await?;
        if portal.remote_scope() != scope {
            return Err(Error::missing());
        }
        if !portal.catalog_jobs.demanded(&job_key) {
            return Err(Error::catalog_canceled());
        }
        let owner = app.portal(grant);
        let account = key.clone();
        let id = category.clone();
        let profile = grant.catalog_profile();
        let response = crate::scheduler::run_page(async move {
            owner
                .connect(&mut guard, profile)
                .await
                .map_err(Error::provider_failure)?;
            let (reply, result) = oneshot::channel();
            owner
                .commands
                .send(Command::CategoryStep {
                    account,
                    kind,
                    id,
                    refresh_live,
                    pages,
                    reply,
                })
                .map_err(|_| Error::portal())?;
            let response = result.await.map_err(|_| Error::portal())?;
            drop(guard);
            Ok(response)
        })
        .await?;
        match response {
            Err(reason) => {
                if reason.starts_with("unexpected portal response:") {
                    let (key, identity, category) =
                        (key.clone(), scope.0.clone(), category.clone());
                    app.store
                        .run(move |db| {
                            db.discard_catalog_scan(&key, &identity, kind_text, &category)
                        })
                        .await
                        .map_err(|_| Error::internal())?;
                }
                return Err(Error::provider_failure(reason));
            }
            Ok(Ok(rows)) => {
                let (key, category, account, events) = (
                    key.clone(),
                    category.clone(),
                    grant.account.clone(),
                    app.events.clone(),
                );
                let expected = scope.clone();
                let owner = app.portal(grant);
                let committed = app
                    .store
                    .run(move |db| {
                        owner.with_catalog_scope(&expected, || {
                            // Shared media metadata can change in other categories.
                            let (count, overlap) = if kind == Kind::Live {
                                let overlap =
                                    db.catalog_has_overlaps(&key, kind_text, &category, &rows)?;
                                db.finish_catalog_scan(
                                    &key,
                                    &expected.0,
                                    kind_text,
                                    &category,
                                    &rows,
                                )?;
                                (rows.len(), overlap)
                            } else {
                                db.finish_staged_catalog_scan(
                                    &key,
                                    &expected.0,
                                    kind_text,
                                    &category,
                                    &rows,
                                    |raw| {
                                        media_hub_core::catalog_item(
                                            serde_json::from_str(raw).ok()?,
                                            kind,
                                        )
                                    },
                                )?
                            };
                            events.publish_catalog(
                                account,
                                kind_text,
                                (!overlap).then_some(category),
                            );
                            Ok(count)
                        })
                    })
                    .await
                    .map_err(|_| Error::internal())?;
                return committed.ok_or_else(Error::missing);
            }
            Ok(Err((next, rows))) => {
                if kind != Kind::Live {
                    if let Some(checkpoint) = next.checkpoint() {
                        let (key, category, account, events) = (
                            key.clone(),
                            category.clone(),
                            grant.account.clone(),
                            app.events.clone(),
                        );
                        let expected = scope.clone();
                        let owner = app.portal(grant);
                        let publish = last_event.elapsed().as_secs() >= 2;
                        let committed = app
                            .store
                            .run(move |db| {
                                owner.with_catalog_scope(&expected, || {
                                    let partial = db.save_catalog_scan_page(
                                        &key,
                                        &expected.0,
                                        kind_text,
                                        &category,
                                        &checkpoint,
                                        &rows,
                                    )?;
                                    if publish && partial {
                                        events.publish_catalog(account, kind_text, Some(category));
                                    }
                                    Ok(partial)
                                })
                            })
                            .await
                            .map_err(|_| Error::internal())?;
                        if committed.is_none() {
                            return Err(Error::missing());
                        }
                        if publish && committed == Some(true) {
                            last_event = std::time::Instant::now();
                        }
                    }
                }
                pages = next;
            }
        }
        refresh_live = false;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncInput {
    kind: Option<String>,
    category: Option<String>,
    intent: Option<String>,
}
async fn sync(
    State(app): State<Shared>,
    headers: HeaderMap,
    input: Option<Json<SyncInput>>,
) -> Result<impl IntoResponse> {
    crate::login::check_origin(&headers)?;
    let grant = auth(&app, &headers).await?;
    let Some(Json(input)) = input else {
        start_catalog_sync(app, grant);
        return Ok((StatusCode::ACCEPTED, Json(json!({"scheduled":true}))));
    };
    let Some(kind_text) = input.kind else {
        if input.category.is_some() || input.intent.is_some() {
            return Err(Error::invalid());
        }
        start_catalog_sync(app, grant);
        return Ok((StatusCode::ACCEPTED, Json(json!({"scheduled":true}))));
    };
    let kind = kind(&kind_text)?;
    if !matches!(input.intent.as_deref(), Some("browse" | "refresh"))
        || (input.intent.as_deref() == Some("browse") && input.category.is_none())
    {
        return Err(Error::invalid());
    }
    authorize_catalog_scope(&app, &grant, kind, input.category.as_deref()).await?;
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().clone();
    let key = (scope.0, scope.1, kind_name(kind), input.category.clone());
    let (id, job, created) =
        portal
            .catalog_jobs
            .admit(&grant, key, input.intent.as_deref().unwrap_or("refresh"))?;
    let status = job.status();
    if created {
        tokio::spawn(async move {
            if !job.start() {
                return;
            }
            if portal.remote_scope() != (job.key.0.clone(), job.key.1) {
                job.finish(Err(Error::missing()));
                return;
            }
            let result = refresh_scope(
                &app,
                &grant,
                kind,
                input.category,
                false,
                kind == Kind::Live,
                true,
                false,
            )
            .await;
            job.finish(result);
        });
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"scheduled":true,"id":id,"status":status})),
    ))
}

#[derive(Deserialize)]
struct CoverageQuery {
    kind: String,
    category: Option<String>,
}
async fn add_coverage(
    app: &Shared,
    grant: &Grant,
    kind: Kind,
    category: Option<String>,
    mut value: Value,
) -> Result<Value> {
    let (profile, locked, scope) = (
        grant.catalog_profile(),
        grant.adult_session.is_none(),
        grant.catalog_scope().0.clone(),
    );
    let coverage = app
        .count_reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                db.catalog_scope_coverage(profile, &scope, kind_name(kind), category.as_deref())
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(grant) || !app.session_current(grant) {
        return Err(stale_catalog());
    }
    if value["state"] == "completed" {
        value["count"] = json!(coverage.available);
    }
    value["available"] = json!(coverage.available);
    value["complete"] = json!(coverage.complete);
    value["last_success"] = json!(coverage.last_success);
    // Provider checkpoints are shared across profiles and cannot be safely attributed
    // to the viewer. Keep the optional fields null; available is the authorized count.
    value["observed_rows"] = Value::Null;
    value["reported_rows"] = Value::Null;
    value["last_progress"] = json!(coverage.last_progress);
    Ok(value)
}
async fn visible_coverage(
    app: &Shared,
    grant: &Grant,
    kind: Kind,
    category: Option<String>,
) -> Result<u64> {
    let (profile, locked, scope) = (
        grant.catalog_profile(),
        grant.adult_session.is_none(),
        grant.catalog_scope().0.clone(),
    );
    let coverage = app
        .count_reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                db.catalog_scope_coverage(profile, &scope, kind_name(kind), category.as_deref())
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(grant) || !app.session_current(grant) {
        return Err(stale_catalog());
    }
    Ok(coverage.available)
}
async fn catalog_status(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<CoverageQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind(&q.kind)?;
    authorize_catalog_scope(&app, &grant, kind, q.category.as_deref()).await?;
    let scope = grant.catalog_scope().clone();
    let key = (scope.0, scope.1, kind_name(kind), q.category.clone());
    let status = app.portal(&grant).catalog_jobs.status(&key);
    Ok(Json(
        add_coverage(&app, &grant, kind, q.category, status).await?,
    ))
}
async fn sync_status(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    let job = portal
        .catalog_jobs
        .get(&grant, &id)
        .ok_or_else(Error::missing)?;
    if portal.remote_scope() != (job.key.0.clone(), job.key.1) {
        return Err(Error::missing());
    }
    let kind = kind(job.key.2)?;
    authorize_catalog_scope(&app, &grant, kind, job.key.3.as_deref()).await?;
    Ok(Json(
        add_coverage(&app, &grant, kind, job.key.3.clone(), job.status()).await?,
    ))
}
async fn cancel_sync(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = auth(&app, &headers).await?;
    if !app.portal(&grant).catalog_jobs.withdraw(&grant, &id) {
        return Err(Error::missing());
    }
    Ok(Json(json!({"withdrawn":true})))
}

pub async fn maintain_catalog(app: Shared, grant: Grant) {
    let mut shutdown = app.shutdown.subscribe();
    // Give explicit startup callers priority; cached reads are available immediately.
    tokio::select! { _=shutdown.changed()=>return, _=tokio::time::sleep(std::time::Duration::from_secs(5))=>{} }
    loop {
        if *shutdown.borrow() {
            break;
        }
        start_catalog_sync(app.clone(), grant.clone());
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
        }
    }
}

fn start_catalog_sync(app: Shared, grant: Grant) {
    let portal = app.portal(&grant);
    let Ok(permit) = portal.catalog_sync.clone().try_acquire_owned() else {
        diagnostics::log(format_args!("catalog sync already running"));
        return;
    };
    tokio::spawn(async move {
        let _permit = permit;
        let _trace = diagnostics::Span::new("catalog.background_sync");
        let mut shutdown = app.shutdown.subscribe();
        if *shutdown.borrow() {
            return;
        }
        let Ok(grant) = app.bind_catalog(grant).await else {
            return;
        };
        tokio::select! {
            _ = shutdown.changed() => {},
            _ = async {
                let scope=grant.catalog_scope().clone();
                let _=app.store.run(|db|db.prune_catalog_scans()).await;
                for kind in [Kind::Live,Kind::Movie,Kind::Series]{
                    if portal.remote_scope()!=scope{return;}
                    let (account,identity)=(grant.catalog_account().to_owned(),scope.0.clone());
                    let categories_fresh=app.reads.run(move|db|db.catalog_categories_fresh(&account,&identity,kind_name(kind))).await.unwrap_or(false);
                    if !categories_fresh{
                        let _=refresh_scope(&app,&grant,kind,None,true,false,true,true).await;
                    }
                    let account=grant.catalog_account().to_owned();
                    let rows=app.reads.run(move|db|db.enabled_catalog_categories(&account,kind_name(kind))).await.unwrap_or_default();
                    let mut refresh_live=kind==Kind::Live;
                    for category in rows{
                        if portal.remote_scope()!=scope{return;}
                        let (account,id)=(grant.catalog_account().to_owned(),category.clone());
                        if app.reads.run(move|db|db.category_fresh(&account,kind_name(kind),&id)).await.unwrap_or(false){continue;}
                        if refresh_scope(&app,&grant,kind,Some(category),true,refresh_live,true,true).await.is_ok(){refresh_live=false;}
                    }
                }
            } => {},
        }
    });
}

#[derive(Deserialize)]
struct WatchQuery {
    kind: String,
    id: String,
}

async fn watch(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<WatchQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let kind = kind_name(kind(&query.kind)?);
    if !identifier(&query.id) {
        return Err(Error::invalid());
    }
    let locked = grant.adult_session.is_none();
    let profile = grant.catalog_profile();
    let (row, hidden, tracked, progress) = app
        .reads
        .run(move |db| {
            let Some(row) =
                db.with_parental_lock(locked, |db| db.entry(profile, kind, &query.id))?
            else {
                return Ok::<_, rusqlite::Error>(None);
            };
            let hidden = kind == "series"
                && db.watch_next_hidden(profile, &crate::media::series_id(&row))?;
            let tracked = kind == "series"
                && db.watch_next_tracked(profile, &crate::media::series_id(&row))?;
            let progress = db.resume_progress(profile, kind, &query.id)?;
            Ok(Some((row, hidden, tracked, progress)))
        })
        .await
        .map_err(|_| Error::internal())?
        .ok_or_else(Error::missing)?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    let mut value = entry_with_extras(&app, row, &artwork_base, &portal, progress, None);
    value["watch_next_hidden"] = json!(hidden);
    value["watch_next_tracked"] = json!(tracked);
    Ok(Json(value))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchNextChange {
    id: String,
    action: String,
}
async fn change_watch_next(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(source):Query<MediaSource>,
    Json(input): Json<WatchNextChange>,
) -> Result<Json<Value>> {
    let mut grant=auth(&app,&headers).await?;
    if source.source.as_deref()==Some("local"){
        let profile=crate::local_library::profile(&app,&grant).await?;
        grant.catalog.as_mut().ok_or_else(Error::internal)?.profile=profile;
    }else if source.source.as_deref().is_some_and(|v|v!="portal"){return Err(Error::invalid())}

    if !identifier(&input.id)
        || !matches!(input.action.as_str(), "hide" | "restore" | "latest" | "add")
    {
        return Err(Error::invalid());
    }
    // Watch Next acts on cached episodes. Active-profile refresh discovers new metadata independently.
    let events = app.events.clone();
    let changed = app
        .store
        .run(move |db| {
            let Some(row) = db.with_parental_lock(grant.adult_session.is_none(), |db| {
                db.entry(grant.catalog_profile(), "series", &input.id)
            })?
            else {
                return Ok::<_, rusqlite::Error>(false);
            };
            let series = crate::media::series_id(&row);
            match input.action.as_str() {
                "hide" => db.set_watch_next_hidden(grant.catalog_profile(), &series, true)?,
                "restore" | "add" => db.add_watch_next(grant.catalog_profile(), &series)?,
                "latest" => {
                    if !db.catch_up_watch_next(grant.catalog_profile(), &series)? {
                        return Ok(false);
                    }
                }
                _ => unreachable!(),
            }
            events.publish_item(grant.account, grant.profile, "watch", "series", input.id);
            Ok(true)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !changed {
        return Err(Error::missing());
    }
    Ok(Json(json!({"updated":true})))
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Mark {
    #[serde(rename = "clear_live_history")]
    ClearLiveHistory {
        id: String,
    },
    StartFrom {
        id: String,
        season: String,
        episode: String,
    },
    Dismiss {
        id: String,
        season: Option<String>,
        episode: Option<String>,
    },
    Movie {
        id: String,
        watched: bool,
    },
    Episode {
        id: String,
        season: String,
        episode: String,
        watched: bool,
    },
    Season {
        id: String,
        season: String,
        watched: bool,
    },
    Series {
        id: String,
        watched: bool,
    },
}

async fn mark(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(source):Query<MediaSource>,
    Json(input): Json<Mark>,
) -> Result<Json<Value>> {
    let mut grant=auth(&app,&headers).await?;
    if source.source.as_deref()==Some("local"){
        let profile=crate::local_library::profile(&app,&grant).await?;
        grant.catalog.as_mut().ok_or_else(Error::internal)?.profile=profile;
    }else if source.source.as_deref().is_some_and(|v|v!="portal"){return Err(Error::invalid())}

    if let Mark::ClearLiveHistory { id } = &input {
        if !identifier(id) {
            return Err(Error::invalid());
        }
        let id = id.clone();
        let events = app.events.clone();
        let changed = app
            .store
            .run(move |db| {
                let visible = db
                    .with_parental_lock(grant.adult_session.is_none(), |db| {
                        db.entry(grant.catalog_profile(), "live", &id)
                    })?
                    .is_some();
                if !visible {
                    return Ok::<_, rusqlite::Error>(false);
                }
                db.clear_live_history(grant.catalog_profile(), &id)?;
                events.publish_item(grant.account, grant.profile, "watch", "live", id);
                Ok(true)
            })
            .await
            .map_err(|_| Error::internal())?;
        if !changed {
            return Err(Error::missing());
        }
        return Ok(Json(json!({"updated": true})));
    }
    if let Mark::StartFrom {
        id,
        season,
        episode,
    } = input
    {
        if !identifier(&id) || !identifier(&season) || !identifier(&episode) {
            return Err(Error::invalid());
        }
        let profile = grant.catalog_profile();
        let target = app
            .store
            .run(move |db| {
                let Some(row) = db.entry(profile, "series", &id)? else {
                    return Ok::<_, rusqlite::Error>(None);
                };
                let series = crate::media::series_id(&row);
                if !db.start_from(profile, &series, &season, &episode)? {
                    return Ok(None);
                }
                let complete = db.series_complete(profile, &series)?;
                Ok(Some((id, series, complete)))
            })
            .await
            .map_err(|_| Error::internal())?;
        let Some((id, series, complete)) = target else {
            return Err(Error::missing());
        };
        app.events
            .publish_item(grant.account.clone(), grant.profile, "watch", "series", id);
        if !complete && source.source.as_deref()!=Some("local") {
            tokio::spawn(crate::media::fill_missing_seasons(app, grant, series));
        }
        return Ok(Json(json!({"updated":true})));
    }
    let dismiss = matches!(input, Mark::Dismiss { .. });
    let (id, is_series, season, episode, watched) = match input {
        Mark::Dismiss {
            id,
            season: None,
            episode: None,
        } => (id, false, None, None, false),
        Mark::Dismiss {
            id,
            season: Some(season),
            episode: Some(episode),
        } if identifier(&season) && identifier(&episode) => {
            (id, true, Some(season), Some(episode), false)
        }
        Mark::Movie { id, watched } => (id, false, None, None, watched),
        Mark::Episode {
            id,
            season,
            episode,
            watched,
        } if identifier(&season) && identifier(&episode) => {
            (id, true, Some(season), Some(episode), watched)
        }
        Mark::Season {
            id,
            season,
            watched,
        } if identifier(&season) => (id, true, Some(season), None, watched),
        Mark::Series { id, watched } => (id, true, None, None, watched),
        _ => return Err(Error::invalid()),
    };
    if !identifier(&id) {
        return Err(Error::invalid());
    }
    let events = app.events.clone();
    let changed = app
        .store
        .run(move |db| {
            if is_series {
                let Some(series) = db.entry(grant.catalog_profile(), "series", &id)? else {
                    return Ok(false);
                };
                let series = crate::media::series_id(&series);
                let status = db.series_status(grant.catalog_profile(), &series)?;
                if let Some(episode) = episode {
                    let Some(row) = status.episodes.into_iter().find(|row| {
                        Some(row.episode.season.as_str()) == season.as_deref()
                            && row.episode.id == episode
                    }) else {
                        return Ok(false);
                    };
                    if dismiss {
                        db.dismiss_resume(
                            grant.catalog_profile(),
                            "episode",
                            &row.episode.watch_id,
                        )?;
                    } else {
                        db.mark(
                            grant.catalog_profile(),
                            "episode",
                            &row.episode.watch_id,
                            watched,
                        )?;
                    }
                } else {
                    // Bulk actions require a complete provider traversal. Future uploads remain unwatched.
                    if !status.complete {
                        return Ok(false);
                    }
                    if db.mark_series(
                        grant.catalog_profile(),
                        &series,
                        season.as_deref(),
                        None,
                        watched,
                    )? == 0
                    {
                        return Ok(false);
                    }
                }
            } else {
                if db.entry(grant.catalog_profile(), "movie", &id)?.is_none() {
                    return Ok(false);
                }
                if dismiss {
                    db.dismiss_resume(grant.catalog_profile(), "movie", &id)?;
                } else {
                    db.mark(grant.catalog_profile(), "movie", &id, watched)?;
                }
            }
            events.publish_item(
                grant.account,
                grant.profile,
                "watch",
                if is_series { "series" } else { "movie" },
                id,
            );
            Ok::<_, rusqlite::Error>(true)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !changed {
        return Err(Error::missing());
    }
    Ok(Json(json!({"updated": true})))
}

#[derive(Deserialize)]
struct HistoryQuery {
    after_source:Option<String>,
    after_series: Option<String>,
    after_download: Option<i64>,
    view: Option<String>,
    offset: Option<u32>,
    kind: Option<String>,
}

async fn history(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Value>> {
    let grant = auth(&app, &headers).await?;
    let paged = query.offset.is_some();
    let offset = query.offset.unwrap_or(0);
    let kind = match query.kind.as_deref() {
        None => None,
        Some("movie") => Some("movie"),
        Some("series") => Some("episode"),
        Some("live") => Some("live"),
        _ => return Err(Error::invalid()),
    };
    if (paged || kind.is_some()) && !matches!(query.view.as_deref(), None | Some("recent")) {
        return Err(Error::invalid());
    }
    let view = match query.view.as_deref() {
        None | Some("recent") if kind == Some("live") => PersonalView::LiveHistory,
        None | Some("recent") => PersonalView::Recent,
        Some("live") => PersonalView::LiveHistory,
        Some("resume") => PersonalView::Resume,
        Some("next") => PersonalView::ContinueSeries,
        _ => return Err(Error::invalid()),
    };
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    diagnostics::log(format_args!(
        "history read view={}",
        query
            .view
            .as_deref()
            .filter(|v| matches!(*v, "recent" | "live" | "resume" | "next"))
            .unwrap_or("recent")
    ));
    let locked = grant.adult_session.is_none();
    let local=if kind!=Some("live")&&crate::local_library::enabled(&app,&grant,None){Some(crate::local_library::profile(&app,&grant).await?)}else{None};
    let rows = app.history_reads.clone().run(move |db| db.with_parental_lock(locked,|db|{
        let mut rows = Vec::new();
        let watch_next = matches!(view, PersonalView::ContinueSeries);
        let mut seen_series = std::collections::HashSet::new();
        let candidate_limit = if watch_next { u32::MAX } else if paged { 51 } else { 50 };
        let profile = grant.catalog_profile();
        let first=if local.is_some(){0}else{offset};
        let take=candidate_limit.saturating_add(offset-first);
        let mut candidates = db.personal_items_page(profile,view,take,first,kind)?.into_iter().map(|r|(profile,r)).collect::<Vec<_>>();
        if let Some(other)=local{
            candidates.extend(db.personal_items_page(other,view,take,first,kind)?.into_iter().map(|r|(other,r)));
            candidates.sort_by_key(|(_,r)|std::cmp::Reverse(r.last_played));
            candidates.drain(..(offset as usize).min(candidates.len()));
        }
        // Put the just-finished show ahead of the shelf limit, without subscribing.
        let mut continuation = None;
        if watch_next {
            let catalog_id = if let Some(id) = query.after_download {
                match db.transfer(grant.catalog_account(), id) {
                    Ok(job) => match job.target {
                        media_hub_library::TransferTarget::Episode { movie, .. } => db.series_catalog_id(profile, &movie)?,
                        _ => None,
                    },
                    Err(rusqlite::Error::QueryReturnedNoRows) => None,
                    Err(error) => return Err(error),
                }
            } else { query.after_series };
            let target=if query.after_source.as_deref()==Some("local"){local}else{Some(profile)};
            if let (Some(id),Some(profile)) = (catalog_id,target) {
                if let Some(entry) = db.entry(profile, "series", &id)? {
                    continuation = Some((profile,crate::media::series_id(&entry)));
                    candidates.insert(0, (profile,media_hub_library::PersonalItem { entry, episode: None, last_played: 0 }));
                }
            }
        }
        for (profile,mut row) in candidates {
            let mut known_catalog_id = None;
            let mut episode_title = None;
            if matches!(view, PersonalView::ContinueSeries) {
                let series = crate::media::series_id(&row.entry);
                if !seen_series.insert((profile,series.clone())) { continue; }
                let next = if continuation.as_ref() == Some(&(profile,series.clone())) {
                    db.following_episode(profile, &series)?
                } else { db.watch_next_episode(profile, &series)? };
                let Some(mut next) = next else { continue; };
                known_catalog_id = db.series_catalog_id(profile, &series)?;
                if let Some(id) = &known_catalog_id {
                    if let Some(entry) = db.entry(profile, "series", id)? { row.entry = entry; }
                }
                episode_title = Some(next.entry.item.title.clone());
                next.entry.item.title = format!("{} · {}", row.entry.item.title, next.entry.item.title);
                next.entry.item.raw = row.entry.item.raw;
                row = next;
            }
            let catalog_id = match (known_catalog_id, &row.episode) {
                (Some(id), _) => Some(id),
                (None, Some(e)) => db.series_catalog_id(profile, &e.0)?,
                (None, None) => None,
            };
            let progress = if row.entry.item.kind=="live" { None } else {
                db.resume_progress(profile, &row.entry.item.kind, &row.entry.item.id)?.filter(|p|*p>0.0)
            };
            let mut item=entry_with_extras(&app,row.entry,&artwork_base,&portal,progress,None);
            if Some(profile)==local{item["source"]=json!("local");}
            let season_number = match &row.episode {
                Some(e) => db.season_number(profile,&e.0,&e.1)?,
                None => None,
            };
            rows.push(json!({"item": item, "episode": row.episode, "season_number":season_number,
                "catalog_id": catalog_id, "episode_title": episode_title, "last_played": row.last_played}));
            if rows.len() == (if paged { 51 } else { 50 }) { break; }
        }
        Ok::<_, rusqlite::Error>(rows)
    })).await.map_err(|_| Error::internal())?;
    if paged {
        let mut rows = rows;
        let more = rows.len() > 50;
        rows.truncate(50);
        Ok(Json(
            json!({"items":rows,"next_offset":if more {offset.checked_add(50)} else {None}}),
        ))
    } else {
        Ok(Json(json!(rows)))
    }
}

async fn events(
    State(app): State<Shared>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let grant = auth(&app, &headers).await?;
    if headers.contains_key(header::ORIGIN) {
        return Err(Error::forbidden());
    }
    let incoming = app.events.subscribe();
    let shutdown = app.shutdown.subscribe();
    Ok(ws
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| event_socket(socket, app, grant, incoming, shutdown)))
}

#[derive(Deserialize)]
struct BrowserEventGrant {
    token: Option<String>,
    browser_grant: Option<String>,
    profile_id: Option<i64>,
}

async fn browser_events(
    State(app): State<Shared>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .ok_or_else(Error::forbidden)?;
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(Error::forbidden)?;
    let local = matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]");
    let allowed = origin.eq_ignore_ascii_case(&format!("https://{host}"))
        || (local && origin.eq_ignore_ascii_case(&format!("http://{host}")));
    if !allowed {
        return Err(Error::forbidden());
    }
    Ok(ws
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| browser_socket(app, socket, headers)))
}

async fn browser_socket(app: Shared, mut socket: WebSocket, handshake: HeaderMap) {
    use axum::extract::ws::CloseFrame;
    use std::time::Duration;

    // Select the browser cookie or the legacy bearer in the first frame.
    let grant = async {
        let Message::Text(text) = socket.recv().await?.ok()? else {
            return None;
        };
        let request: BrowserEventGrant = serde_json::from_str(&text).ok()?;
        let mut headers = HeaderMap::new();
        match (request.token, request.browser_grant) {
            (Some(token), None) => {
                headers.insert(
                    header::AUTHORIZATION,
                    format!("Bearer {token}").parse().ok()?,
                );
            }
            (None, Some(id)) => {
                headers.insert(crate::login::BROWSER_GRANT_HEADER, id.parse().ok()?);
                for name in [header::HOST, header::ORIGIN, header::COOKIE] {
                    for value in handshake.get_all(&name) {
                        headers.append(name.clone(), value.clone());
                    }
                }
            }
            _ => return None,
        }
        if let Some(id) = request.profile_id {
            headers.insert("x-profile-id", id.into());
        }
        auth(&app, &headers).await.ok()
    };
    let Ok(Some(grant)) = tokio::time::timeout(Duration::from_secs(5), grant).await else {
        let _ = socket
            .send(Message::Close(Some(CloseFrame {
                code: 1008,
                reason: "Unauthorized".into(),
            })))
            .await;
        return;
    };
    let incoming = app.events.subscribe();
    let shutdown = app.shutdown.subscribe();
    if !matches!(
        tokio::time::timeout(
            Duration::from_secs(5),
            socket.send(Message::Text(r#"{"topic":"resync"}"#.into()))
        )
        .await,
        Ok(Ok(()))
    ) {
        return;
    }
    event_socket(socket, app, grant, incoming, shutdown).await;
}

async fn event_socket(
    mut socket: WebSocket,
    app: Shared,
    grant: Grant,
    mut incoming: broadcast::Receiver<crate::state::Event>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    if *shutdown.borrow() {
        return;
    }
    let mut session_check = tokio::time::interval(std::time::Duration::from_secs(10));
    loop {
        if !app.session_current(&grant) {
            let _ = socket
                .send(Message::Close(Some(axum::extract::ws::CloseFrame {
                    code: 1008,
                    reason: "Session revoked".into(),
                })))
                .await;
            break;
        }
        tokio::select! {
            _ = session_check.tick() => continue,
            _ = shutdown.changed() => break,
            message = socket.recv() => match message {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                _ => {}
            },
            event = incoming.recv() => {
                let payload = match event {
                    Ok(event) if event.account == grant.account &&
                        event.profile.is_none_or(|profile| profile == grant.profile) =>
                        serde_json::to_string(&event).ok(),
                    Ok(_) => None,
                    Err(broadcast::error::RecvError::Lagged(_)) =>
                        Some(json!({"topic": "resync"}).to_string()),
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                if let Some(payload) = payload {
                    if tokio::time::timeout(std::time::Duration::from_secs(5),
                        socket.send(Message::Text(payload.into()))).await
                        .map_or(true, |result| result.is_err()) { break; }
                }
            }
        }
    }
}

#[cfg(test)]
mod provider_error_tests {
    use super::*;
    #[test]
    fn worker_error_translation_is_safe_and_actionable() {
        let timeout = Error::provider_failure("portal request timed out".into());
        assert_eq!(timeout.0, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(timeout.1, "portal_timeout");
        let auth = Error::provider_failure("portal authorization failed".into());
        assert_eq!(auth.1, "portal_authentication");
        assert!(!auth.3);
        let http = Error::provider_failure("portal returned HTTP 503 Service Unavailable".into());
        assert_eq!(http.1, "portal_http_error");
        assert!(http.2.contains("503"));
        let secret = Error::provider_failure("unexpected portal response: secret-token".into());
        assert_eq!(secret.1, "portal_invalid_response");
        assert!(!secret.2.contains("secret-token"));
    }
}
