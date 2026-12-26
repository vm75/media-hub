//! Server-owned, account-scoped transfer queue. Clients never supply a path or URL.
use crate::{
    api::{self, Error, Result},
    media,
    state::{App, Grant, Shared},
};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use media_hub_core::{transfers::Transfers, Selection};
use media_hub_library::{Entry, Transfer, TransferState, TransferTarget};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

fn worker<'a>(app: &'a Shared, grant: &Grant) -> Result<&'a Transfers> {
    app.transfers
        .get(&grant.account)
        .ok_or_else(Error::forbidden)
}

fn row(job: Transfer) -> Value {
    let state = match job.state {
        TransferState::Queued => "queued",
        TransferState::Running => "running",
        TransferState::Stopping => "stopping",
        TransferState::Complete => "complete",
        TransferState::Failed => "failed",
        TransferState::Canceled => "canceled",
    };
    let mut value = json!({"id":job.id,"title":job.title,"kind":job.target.kind(),"state":state,"bytes":job.bytes,"error":job.error});
    if let TransferTarget::Catchup {
        channel,
        channel_title,
        start,
        ..
    } = &job.target
    {
        value["archive"] = json!({"channel":channel,"channel_title":channel_title,"start":start});
    }
    value
}

pub async fn maintain(app: Shared, grant: Grant) {
    let mut shutdown = app.shutdown.subscribe();
    let portal = app.portal(&grant);
    while !*shutdown.borrow() {
        if let Ok(bound) = app.bind_catalog(grant.clone()).await {
            let result = tokio::time::timeout(Duration::from_secs(30), async {
                let mut connection = portal.background_lock().await;
                if !app.catalog_current(&bound) {
                    return Err("Portal changed".into());
                }
                portal
                    .connect(&mut connection, bound.catalog_profile())
                    .await
            })
            .await;
            if let Some(worker) = app.transfers.get(&grant.account) {
                if matches!(result, Ok(Ok(()))) && app.catalog_current(&bound) {
                    worker.connected(bound.catalog_account().to_owned());
                } else {
                    worker.disconnected();
                }
            }
        }
        tokio::select! { _ = tokio::time::sleep(Duration::from_secs(30)) => {}, _ = shutdown.changed() => return }
    }
}

pub(crate) async fn allow_saved(app: &App, grant: &Grant, id: i64) -> Result<()> {
    if !app.catalog_current(grant) {
        return Err(Error::missing());
    }
    saved_visible(app, grant, id).await
}

pub(crate) async fn saved_visible(app: &App, grant: &Grant, id: i64) -> Result<()> {
    if !app.session_current(grant) {
        return Err(Error::missing());
    }
    if grant.adult_session.is_some() {
        return Ok(());
    }
    let (account, profile) = (grant.catalog_account().to_owned(), grant.catalog_profile());
    let allowed = app
        .reads
        .run(move |db| {
            let job = db.transfer(&account, id)?;
            match job.target.channel_id() {
                Some(channel) => db.adult_channel(profile, channel).map(|adult| !adult),
                None => Ok(true),
            }
        })
        .await
        .map_err(|_| Error::missing())?;
    if allowed {
        Ok(())
    } else {
        Err(Error::missing())
    }
}

pub async fn list(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let jobs = worker(&app, &grant)?
        .list(grant.catalog_account().to_owned())
        .await
        .map_err(|_| Error::internal())?;
    let jobs = if grant.adult_session.is_none() {
        let profile = grant.catalog_profile();
        app.reads
            .run(move |db| {
                let mut visible = Vec::new();
                for job in jobs {
                    if let Some(channel) = job.target.channel_id() {
                        if db.adult_channel(profile, channel)? {
                            continue;
                        }
                    }
                    visible.push(job);
                }
                Ok::<_, rusqlite::Error>(visible)
            })
            .await
            .map_err(|_| Error::internal())?
    } else {
        jobs
    };
    Ok(Json(
        json!({"items":jobs.into_iter().map(row).collect::<Vec<_>>()}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enqueue {
    kind: String,
    id: String,
    season: Option<String>,
    episode: Option<String>,
    date: Option<String>,
    program: Option<String>,
}

pub async fn enqueue(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<Enqueue>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let worker = worker(&app, &grant)?;
    if !matches!(q.kind.as_str(), "movie" | "series" | "live" | "catchup")
        || (q.kind != "series" && (q.season.is_some() || q.episode.is_some()))
        || (q.kind == "catchup" && (q.date.is_none() || q.program.is_none()))
        || (q.kind != "catchup" && (q.date.is_some() || q.program.is_some()))
        || (q.episode.is_some() && q.season.is_none())
        || q.season.as_deref().is_some_and(|id| !api::identifier(id))
        || q.episode.as_deref().is_some_and(|id| !api::identifier(id))
    {
        return Err(Error::invalid());
    }
    let entry = if q.kind == "catchup" {
        media::archive_channel(&app, &grant, &q.id).await?
    } else {
        media::visible(&app, &grant, &q.kind, &q.id).await?
    };
    if q.kind == "series" {
        return enqueue_series(&app, grant, q, entry).await;
    }
    let portal = app.portal(&grant);
    if let (Some(date), Some(program)) = (q.date, q.program) {
        let scope = grant.catalog_scope().0.clone();
        let programme =
            media::archive_program(&app, &grant, &scope, &q.id, &date, &program).await?;
        let id = worker
            .enqueue_catchup(
                grant.catalog_account().to_owned(),
                entry.item,
                date,
                programme,
            )
            .await
            .map_err(|_| Error::internal())?;
        app.events.publish(grant.account, None, "transfers");
        return Ok(Json(json!({"id":id})));
    }
    let mut connection = portal.lock().await?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    portal
        .connect(&mut connection, grant.catalog_profile())
        .await
        .map_err(|_| Error::portal())?;
    worker.connected(grant.catalog_account().to_owned());
    let id = worker
        .enqueue(
            grant.catalog_account().to_owned(),
            Selection {
                entry,
                episode: None,
            },
        )
        .await
        .map_err(|_| Error::conflict())?;
    app.events.publish(grant.account, None, "transfers");
    Ok(Json(json!({"id":id})))
}

async fn enqueue_series(
    app: &Shared,
    grant: Grant,
    query: Enqueue,
    entry: Entry,
) -> Result<Json<Value>> {
    let movie = media::series_id(&entry);
    let account = grant.catalog_account().to_owned();
    let profile = grant.catalog_profile();
    let cached_movie = movie.clone();
    let complete = app
        .reads
        .run(move |db| db.series_complete(profile, &cached_movie))
        .await
        .map_err(|_| Error::internal())?;
    if !complete {
        // Reuse the metadata refresh so a cold download yields to playback
        // between pages just as opening the series does.
        media::refresh_series(app.clone(), grant.clone(), movie.clone(), false).await?;
        worker(app, &grant)?.connected(account.clone());
    }
    let result = app
        .store
        .run(move |db| {
            if db.profile_account(profile)? != account || !db.series_complete(profile, &movie)? {
                return Ok(None);
            }
            let Some(seasons) = db.cached_series_nodes(&account, &movie, None)? else {
                return Ok(None);
            };
            let mut episodes = Vec::new();
            for season in seasons
                .into_iter()
                .filter(|season| query.season.as_ref().is_none_or(|id| *id == season.id))
            {
                let Some(nodes) = db.cached_series_nodes(&account, &movie, Some(&season.id))?
                else {
                    return Ok(None);
                };
                for episode in nodes
                    .into_iter()
                    .filter(|episode| query.episode.as_ref().is_none_or(|id| *id == episode.id))
                {
                    let title = format!(
                        "{} · {} · {}",
                        entry.item.title, season.title, episode.title
                    );
                    let target = TransferTarget::Episode {
                        movie: movie.clone(),
                        season: season.id.clone(),
                        episode: episode.id,
                        number: episode.number,
                    };
                    episodes.push((target, title));
                }
            }
            if episodes.is_empty() {
                return Ok(None);
            }
            if query.episode.is_some() {
                let (target, title) = &episodes[0];
                return db
                    .enqueue_transfer(&account, target, title)
                    .map(|id| id.map(|id| json!({"id":id})));
            }
            db.enqueue_episode_batch(&account, &episodes)
                .map(|added| Some(json!({"added":added})))
        })
        .await
        .map_err(|_| Error::internal())?
        .ok_or_else(Error::missing)?;
    app.events.publish(grant.account, None, "transfers");
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Stop,
    Retry,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    action: Action,
}

pub async fn change(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(q): Json<Change>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let worker = worker(&app, &grant)?;
    let key = grant.catalog_account().to_owned();
    allow_saved(&app, &grant, id).await?;
    let result = match q.action {
        Action::Stop => worker.stop(key, id).await,
        Action::Retry => worker.retry(key, id).await,
    };
    result.map_err(|_| Error::missing())?;
    app.events.publish(grant.account, None, "transfers");
    Ok(Json(json!({"updated":true})))
}

pub async fn remove(
    State(app): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    let _guard = portal.saved_media.lock().await;
    allow_saved(&app, &grant, id).await?;
    if crate::sessions::saved_in_use(&app, &grant.account, id).await? {
        return Err(Error::busy());
    }
    worker(&app, &grant)?
        .remove(grant.catalog_account().to_owned(), id)
        .await
        .map_err(|_| Error::conflict())?;
    app.events.publish(grant.account, None, "transfers");
    Ok(Json(json!({"updated":true})))
}

// Single HTTP byte range, including suffix ranges; reject malformed/multipart ranges.
fn byte_range(raw: Option<&str>, len: u64) -> Option<(u64, u64, bool)> {
    if len == 0 {
        return None;
    }
    let Some(raw) = raw else {
        return Some((0, len - 1, false));
    };
    let (start, end) = raw.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let count: u64 = end.parse().ok()?;
        if count == 0 {
            return None;
        }
        return Some((len.saturating_sub(count), len - 1, true));
    }
    let start: u64 = start.parse().ok()?;
    let end = if end.is_empty() {
        len - 1
    } else {
        end.parse::<u64>().ok()?.min(len - 1)
    };
    (start <= end && start < len).then_some((start, end, true))
}

pub async fn stream(
    State(app): State<Shared>,
    Path((client, ticket)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    if let Ok((local, _closed, _permit)) = crate::sessions::local_stream(&app, &client, &ticket).await {
        let root_path = local.root_path.clone();
        let rel = local.relative.clone();
        let (file, actual_id) = tokio::task::spawn_blocking(move || {
            media_hub_core::local_library::open_relative_with_identity(
                &root_path,
                std::path::Path::new(&rel),
            )
        })
        .await
        .map_err(|_| Error::internal())?
        .map_err(|_| Error::missing())?;
        if actual_id != local.identity {
            return Err(Error::missing());
        }
        return Ok(crate::local_library::stream_file(
            file,
            &local.mime,
            actual_id.size,
            &headers,
        ));
    }
    let (path, closed, permit) = crate::sessions::saved_stream(&app, &client, &ticket).await?;
    if !tokio::fs::symlink_metadata(&path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        return Err(Error::missing());
    }
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| Error::missing())?;
    let len = file.metadata().await.map_err(|_| Error::missing())?.len();
    let range = match headers.get(header::RANGE) {
        Some(v) => Some(v.to_str().map_err(|_| Error::invalid())?),
        None => None,
    };
    let Some((start, end, partial)) = byte_range(range, len) else {
        return Ok((
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, format!("bytes */{len}"))],
        )
            .into_response());
    };
    file.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|_| Error::internal())?;
    let size = end - start + 1;
    let stream = futures_util::stream::try_unfold(
        (file.take(size), closed, permit),
        |(mut file, mut closed, permit)| async move {
            let mut buffer = vec![0u8; 64 * 1024];
            let n = tokio::select! {
                biased;
                _ = closed.changed() => return Ok::<_,std::io::Error>(None),
                result = file.read(&mut buffer) => result?,
            };
            if n == 0 {
                return Ok(None);
            }
            buffer.truncate(n);
            Ok(Some((
                axum::body::Bytes::from(buffer),
                (file, closed, permit),
            )))
        },
    );
    let mut response = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, "video/x-matroska")
        .header(header::CONTENT_LENGTH, size)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff");
    if partial {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response
        .body(Body::from_stream(stream))
        .map_err(|_| Error::internal())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_are_bounded() {
        assert_eq!(byte_range(None, 100), Some((0, 99, false)));
        assert_eq!(byte_range(Some("bytes=10-19"), 100), Some((10, 19, true)));
        assert_eq!(byte_range(Some("bytes=-10"), 100), Some((90, 99, true)));
        assert_eq!(byte_range(Some("bytes=90-999"), 100), Some((90, 99, true)));
        assert!(byte_range(Some("bytes=100-"), 100).is_none());
        assert!(byte_range(Some("bytes=0-1,2-3"), 100).is_none());
    }
}
