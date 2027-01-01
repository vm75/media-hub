//! Scoped adapters for the existing catalog, metadata and personalization services.
use crate::{
    api::{self, Error, Result},
    state::{Grant, Shared},
};
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use media_hub_core::{kind_name, Command};
use media_hub_library::Entry;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

pub async fn visible(app: &Shared, grant: &Grant, kind: &str, id: &str) -> Result<Entry> {
    if !api::identifier(id) {
        return Err(Error::invalid());
    }
    if !app.catalog_current(grant) {
        return Err(Error::missing());
    }
    let locked = grant.adult_session.is_none();
    let (profile, kind, id) = (grant.catalog_profile(), kind.to_owned(), id.to_owned());
    let row = app
        .reads
        .run(move |db| db.with_parental_lock(locked, |db| db.entry(profile, &kind, &id)))
        .await
        .map_err(|_| Error::internal())?
        .ok_or_else(Error::missing)?;
    if !app.catalog_current(grant) {
        return Err(Error::missing());
    }
    Ok(row)
}

pub fn series_id(row: &Entry) -> String {
    serde_json::from_str::<Value>(&row.item.raw)
        .ok()
        .and_then(|v| media_hub_providers::stalker::video_id(&v))
        .unwrap_or_else(|| row.item.id.clone())
}

#[derive(Deserialize)]
pub struct ItemQuery {
    kind: String,
    id: String,
    #[serde(default)]
    source: Option<String>,
}

pub async fn details(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ItemQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    if q.source.as_deref() == Some("local") {
        if grant.local_library == crate::config::LocalLibraryAccess::None {
            return Err(Error::forbidden());
        }
        let kind = match q.kind.as_str() {
            "movie" | "series" => q.kind.clone(),
            _ => return Err(Error::invalid()),
        };
        let ns = media_hub_library::local_library_namespace(&grant.account);
        let id = q.id.clone();
        let profile=crate::local_library::profile(&app,&grant).await?;
        let details = app.reads.run(move|db|{
            let Some(entry)=db.entry(profile,&kind,&id)? else{return Ok::<_,rusqlite::Error>(None)};
            let mut data=if kind=="series"{db.local_series_details(&ns,&id)?}else{db.local_movie_details(&ns,&id)?};
            if let Some(value)=&mut data{
                value["favorite"]=json!(entry.favorite);
                value["position"]=json!(entry.position);
                value["watched"]=json!(entry.watched);
                if kind=="series"{
                    value["watch_next_tracked"]=json!(db.watch_next_tracked(profile,&id)?&&!db.watch_next_hidden(profile,&id)?);
                }
                if let Some(seasons)=value.get_mut("seasons").and_then(Value::as_array_mut){
                    for season in seasons{
                        if let Some(episodes)=season["episodes"].as_array_mut(){
                            for ep in episodes{
                                let key=json!([id,ep["season"],ep["id"]]).to_string();
                                if let Some((position,watched))=db.watch_state(profile,"episode",&key)?{
                                    ep["position"]=json!(position);
                                    ep["watched"]=json!(watched);
                                }
                            }
                        }
                    }
                }
            }
            Ok(data)
        })
            .await
            .map_err(|_| Error::internal())?
            .ok_or_else(Error::missing)?;
        return Ok(Json(details));
    }
    let row = visible(&app, &grant, kind_name(api::kind(&q.kind)?), &q.id).await?;
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().0.clone();
    let generation = grant.catalog_scope().clone();
    let key = (
        generation.clone(),
        row.item.kind.clone(),
        row.item.id.clone(),
    );
    let result = portal
        .metadata
        .run(key, load_details(app, grant, row, scope))
        .await;
    if portal.remote_scope() != generation {
        return Err(Error::missing());
    }
    result
}

async fn load_details(app: Shared, grant: Grant, row: Entry, scope: String) -> Result<Json<Value>> {
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    let mut acquired = None;
    let mut connection = loop {
        let (account, kind, id) = (
            grant.catalog_account().to_owned(),
            row.item.kind.clone(),
            row.item.id.clone(),
        );
        let cached = app
            .reads
            .run(move |db| db.cached_metadata(&account, &kind, &id))
            .await
            .map_err(|_| Error::internal())?;
        if let Some(raw) = cached {
            if let Ok(data) = serde_json::from_str::<Value>(&raw) {
                let artwork = api::entry_artwork(&raw, &artwork_base)
                    .or_else(|| api::entry_artwork(&row.item.raw, &artwork_base));
                media_hub_core::diagnostics::log(format_args!(
                    "details cache hit deduplicated={}",
                    acquired.is_some()
                ));
                return Ok(Json(
                    json!({"details": media_hub_core::format_details(&data), "artwork": artwork}),
                ));
            }
        }

        if let Some(guard) = acquired {
            break guard;
        }
        media_hub_core::diagnostics::log(format_args!("details cache miss"));
        acquired = Some(portal.interactive_lock().await?);
        if portal.remote_scope() != *grant.catalog_scope() || scope != portal.archive_scope() {
            return Err(Error::missing());
        }
    };
    tokio::spawn(async move {
        let kind = row.item.kind.clone();
        let id = row.item.id.clone();
        let catalog_artwork = api::entry_artwork(&row.item.raw, &artwork_base);

        // The persistent metadata cache was checked above. Report actual connection errors.
        portal
            .connect(&mut connection, grant.catalog_profile())
            .await
            .map_err(Error::provider_failure)?;
        let (reply, done) = oneshot::channel();
        portal
            .commands
            .send(Command::DetailsReply(grant.catalog_profile(), row, reply))
            .map_err(|_| Error::portal())?;
        let text = done
            .await
            .map_err(|_| Error::portal())?
            .map_err(Error::provider_failure)?;
        drop(connection);
        let account = grant.catalog_account().to_owned();
        let cached = app
            .store
            .run(move |db| db.cached_metadata(&account, &kind, &id))
            .await
            .map_err(|_| Error::internal())?;
        let artwork = cached
            .and_then(|raw| api::entry_artwork(&raw, &artwork_base))
            .or(catalog_artwork);
        Ok(Json(json!({"details":text, "artwork":artwork})))
    })
    .await
    .map_err(|_| Error::internal())?
}

#[derive(Deserialize)]
pub struct EpgQuery {
    id: String,
    #[serde(default)]
    force: bool,
}

pub async fn epg(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<EpgQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    visible(&app, &grant, "live", &q.id).await?;
    let portal = app.portal(&grant);
    let (account, channel) = (grant.catalog_account().to_owned(), q.id.clone());
    let cached = app
        .reads
        .run(move |db| db.guide(&account, &channel))
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    if !q.force
        && cached
            .as_ref()
            .is_some_and(|g| g.is_fresh(media_hub_core::epg::unix_now()))
    {
        return Ok(Json(guide_json(cached.expect("fresh guide"))));
    }
    let scope = grant.catalog_scope().0.clone();
    let generation = grant.catalog_scope().clone();
    let result = portal
        .epg
        .run(
            (generation.clone(), q.id.clone(), q.force),
            refresh_epg(app, grant, q, scope.clone()),
        )
        .await;
    if portal.remote_scope() != generation {
        return Err(Error::missing());
    }
    match result {
        Err(error) if error.guide_fallback() && scope == portal.archive_scope() => {
            let Some(guide) = cached else {
                return Err(error);
            };
            let mut value = guide_json(guide);
            value["refresh_failed"] = json!(true);
            value["refresh_message"] = json!(error.message());
            Ok(Json(value))
        }
        other => other,
    }
}

async fn refresh_epg(
    app_for_task: Shared,
    grant: Grant,
    q: EpgQuery,
    scope: String,
) -> Result<Json<Value>> {
    let portal = app_for_task.portal(&grant);
    // Tuning often owns the session when the guide opens. Queue behind it,
    // including explicit retries, and let navigation cancel the pending ticket.
    let mut connection = portal.lock().await?;
    if portal.remote_scope() != *grant.catalog_scope() || scope != portal.archive_scope() {
        return Err(Error::missing());
    }
    tokio::spawn(async move {
        if !q.force {
            let (account, channel) = (grant.catalog_account().to_owned(), q.id.clone());
            let cached = app_for_task
                .reads
                .run(move |db| db.guide(&account, &channel))
                .await
                .map_err(|_| Error::internal())?;
            if let Some(g) = cached.filter(|g| g.is_fresh(media_hub_core::epg::unix_now())) {
                return Ok(Json(guide_json(g)));
            }
        }
        portal
            .connect(&mut connection, grant.catalog_profile())
            .await
            .map_err(Error::provider_failure)?;
        let (reply, done) = oneshot::channel();
        portal
            .commands
            .send(Command::Epg {
                account: grant.catalog_account().to_owned(),
                channel: q.id,
                force: q.force,
                reply,
            })
            .map_err(|_| Error::portal())?;
        let g = done
            .await
            .map_err(|_| Error::portal())?
            .map_err(Error::provider_failure)?;
        Ok(Json(guide_json(g)))
    })
    .await
    .map_err(|_| Error::internal())?
}

fn guide_json(g: media_hub_library::Guide) -> Value {
    let mut value = json!({"fetched":g.fetched, "refresh_failed":g.refresh_error.is_some(),
        "programs":g.programs.into_iter().map(|p| json!({"start":p.start,"end":p.end,"title":p.title,"description":p.description})).collect::<Vec<_>>() });
    if let Some(reason) = g.refresh_error {
        value["refresh_message"] = json!(Error::provider_failure(reason).message());
    }
    value
}

#[derive(Deserialize)]
pub struct ArchiveQuery {
    id: String,
    date: String,
    #[serde(default)]
    force: bool,
}

async fn cached_archive(
    app: &Shared,
    scope: &str,
    q: &ArchiveQuery,
) -> Result<Option<(Value, bool)>> {
    let (scope, id, date) = (scope.to_owned(), q.id.clone(), q.date.clone());
    let row = app
        .reads
        .run(move |db| db.cached_archive_guide(&scope, &id, &date))
        .await
        .map_err(|_| Error::internal())?;
    Ok(row.and_then(|(raw, fresh)| serde_json::from_str(&raw).ok().map(|value| (value, fresh))))
}

pub async fn archive(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ArchiveQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    archive_channel(&app, &grant, &q.id).await?;
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().0.clone();
    let generation = grant.catalog_scope().clone();
    let key = (generation.clone(), q.id.clone(), q.date.clone());
    let cached = cached_archive(&app, &scope, &q).await?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    if !q.force {
        if let Some((mut value, fresh)) = cached {
            media_hub_core::diagnostics::log(format_args!(
                "archive cache {}",
                if fresh { "hit" } else { "stale" }
            ));
            if !fresh {
                value["stale"] = json!(true);
                tokio::spawn(async move {
                    // Publish even when programs are unchanged: freshness changed.
                    if portal
                        .guides
                        .run(key, async {
                            let connection =
                                portal.try_background_lock().ok_or_else(Error::busy)?;
                            refresh_archive(&app, &grant, &scope, q, true, connection).await
                        })
                        .await
                        .is_ok()
                    {
                        app.events.publish(grant.account, None, "archive-guide");
                    }
                });
            }
            return Ok(Json(value));
        }
    }
    media_hub_core::diagnostics::log(format_args!("archive cache miss or forced refresh"));
    let result = portal
        .guides
        .run(key, async {
            let connection = portal.lock().await?;
            refresh_archive(&app, &grant, &scope, q, false, connection).await
        })
        .await;
    if portal.remote_scope() != generation {
        return Err(Error::missing());
    }
    result.map(Json)
}

async fn refresh_archive(
    app: &Shared,
    grant: &Grant,
    scope: &str,
    q: ArchiveQuery,
    background: bool,
    mut connection: crate::scheduler::Guard<crate::portals::Connection>,
) -> Result<Value> {
    let portal = app.portal(grant);
    if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
        return Err(Error::missing());
    }
    if !q.force {
        if let Some((value, true)) = cached_archive(app, scope, &q).await? {
            return Ok(value);
        }
    }
    let mut pages = Default::default();
    let profile = grant.catalog_profile();
    let rows = loop {
        let worker = portal.clone();
        let (channel, date) = (q.id.clone(), q.date.clone());
        let (guard, page) = crate::scheduler::run_page(async move {
            worker
                .connect(&mut connection, profile)
                .await
                .map_err(Error::provider_failure)?;
            let (reply, done) = oneshot::channel();
            worker
                .commands
                .send(Command::ArchivePage {
                    profile,
                    channel,
                    date,
                    pages,
                    reply,
                })
                .map_err(|_| Error::portal())?;
            let page = done
                .await
                .map_err(|_| Error::portal())?
                .map_err(Error::provider_failure)?;
            Ok((connection, page))
        })
        .await?;
        connection = guard;
        pages = match page.finish() {
            Ok(rows) => break rows,
            Err(next) => next,
        };
        drop(connection);
        connection = if background {
            portal.background_lock().await
        } else {
            portal.lock().await?
        };
        if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
            return Err(Error::missing());
        }
    };
    let value = json!({"items":rows.into_iter().map(|p|json!({"id":p.id,"title":p.title,"start":p.start,"end":p.end})).collect::<Vec<_>>()});
    let (scope, id, date, payload) = (scope.to_owned(), q.id, q.date, value.to_string());
    app.store
        .run(move |db| db.save_archive_guide(&scope, &id, &date, &payload))
        .await
        .map_err(|_| Error::internal())?;
    drop(connection);
    Ok(value)
}

pub(crate) async fn archive_channel(app: &Shared, grant: &Grant, id: &str) -> Result<Entry> {
    let row = visible(app, grant, "live", id).await?;
    let raw: Value = serde_json::from_str(&row.item.raw).unwrap_or_default();
    if !media_hub_providers::stalker::archive_enabled(&raw) {
        return Err(Error::missing());
    }
    Ok(row)
}

/// Look up an action target in a fresh snapshot for the selected channel
/// and date. Playback and download never accept a provider command from a client.
pub(crate) async fn archive_program(
    app: &Shared,
    grant: &Grant,
    scope: &str,
    channel: &str,
    date: &str,
    program: &str,
) -> Result<media_hub_providers::stalker::ArchiveProgram> {
    let portal = app.portal(grant);
    let query = ArchiveQuery {
        id: channel.to_owned(),
        date: date.to_owned(),
        force: false,
    };
    let value = match cached_archive(app, scope, &query).await? {
        Some((value, true)) => value,
        _ => {
            let key = (
                grant.catalog_scope().clone(),
                query.id.clone(),
                query.date.clone(),
            );
            portal
                .guides
                .run(key, async {
                    let connection = portal.lock().await?;
                    refresh_archive(app, grant, scope, query, false, connection).await
                })
                .await?
        }
    };
    if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
        return Err(Error::missing());
    }
    let item = value["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] == program))
        .ok_or_else(Error::missing)?;
    Ok(media_hub_providers::stalker::ArchiveProgram {
        id: program.to_owned(),
        title: item["title"]
            .as_str()
            .ok_or_else(Error::internal)?
            .to_owned(),
        start: item["start"].as_i64().ok_or_else(Error::internal)?,
        end: item["end"].as_i64().ok_or_else(Error::internal)?,
    })
}

#[derive(Deserialize)]
pub struct SeriesQuery {
    id: String,
    #[serde(default)]
    browse: bool,
    season: Option<String>,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    full: bool,
    newest_first: Option<bool>,
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub(crate) enum SeriesRead {
    Hierarchy(bool),
    Seasons,
    Episodes(String),
    RefreshSeasons(bool),
    RefreshEpisodes(String, bool),
    WatchNext(Option<String>),
}

async fn cached_series_list(
    app: &Shared,
    account: &str,
    movie: &str,
    season: Option<&str>,
) -> Result<Option<Vec<media_hub_library::SeriesNode>>> {
    let (account, movie, season) = (
        account.to_owned(),
        movie.to_owned(),
        season.map(str::to_owned),
    );
    app.reads
        .run(move |db| db.cached_series_nodes(&account, &movie, season.as_deref()))
        .await
        .map_err(|_| Error::internal())
}

async fn ensure_series_list(
    app: &Shared,
    grant: &Grant,
    movie: &str,
    season: Option<&str>,
) -> Result<Vec<media_hub_library::SeriesNode>> {
    fetch_series_list(app, grant, movie, season, None, false, false).await
}

pub(crate) async fn fill_missing_seasons(app: Shared, grant: Grant, series: String) {
    let Ok(seasons) = ensure_series_list(&app, &grant, &series, None).await else {
        return;
    };
    for season in seasons {
        if !app.catalog_current(&grant) {
            return;
        }
        // A malformed season must not prevent the others from loading.
        if let Err(error) = ensure_series_list(&app, &grant, &series, Some(&season.id)).await {
            if error.code() != "portal_invalid_response" {
                break;
            }
        }
    }
    app.events.publish(grant.account, None, "series");
}

async fn fetch_series_list(
    app: &Shared,
    grant: &Grant,
    movie: &str,
    season: Option<&str>,
    job: Option<&crate::catalog_jobs::Key>,
    newest_first: bool,
    watch_only: bool,
) -> Result<Vec<media_hub_library::SeriesNode>> {
    let force = job.is_some() || watch_only;
    let portal = app.portal(grant);
    let scope = grant.catalog_scope().0.clone();
    if !force {
        if let Some(list) = cached_series_list(app, grant.catalog_account(), movie, season).await? {
            return Ok(list);
        }
    }
    let read = if watch_only {
        SeriesRead::WatchNext(season.map(str::to_owned))
    } else if force {
        season.map_or(SeriesRead::RefreshSeasons(newest_first), |id| {
            SeriesRead::RefreshEpisodes(id.to_owned(), newest_first)
        })
    } else {
        season.map_or(SeriesRead::Seasons, |id| {
            SeriesRead::Episodes(id.to_owned())
        })
    };
    portal
        .series
        .run(
            (grant.catalog_scope().clone(), movie.to_owned(), read),
            async {
                let tail_probe = if watch_only {
                    let (account, id, season) = (
                        grant.catalog_account().to_owned(),
                        movie.to_owned(),
                        season.map(str::to_owned),
                    );
                    let (recent, allow_tail) = app
                        .reads
                        .run(move |db| db.watch_probe_plan(&account, &id, season.as_deref()))
                        .await
                        .map_err(|_| Error::internal())?;
                    if recent {
                        return Ok(0);
                    }
                    allow_tail
                } else {
                    false
                };
                let ui_waiting = || {
                    watch_only
                        && [true, false].into_iter().any(|order| {
                            portal
                                .series_jobs
                                .interested(&series_job_key(grant, movie, season, false, order))
                                || portal
                                    .series_jobs
                                    .interested(&series_job_key(grant, movie, None, true, order))
                        })
                };
                let mut pages = Box::new(media_hub_providers::stalker::SeriesPages::with_order(
                    newest_first,
                ));
                let mut last_event: Option<std::time::Instant> = None;
                let mut dirty = false;
                loop {
                    if !app.catalog_current(grant) {
                        return Err(Error::missing());
                    }
                    let mut attempts = 0;
                    let mut connection = loop {
                        if ui_waiting() || job.is_some_and(|key| !portal.series_jobs.demanded(key))
                        {
                            return Err(Error::catalog_canceled());
                        }
                        if !app.catalog_current(grant) {
                            return Err(Error::missing());
                        }
                        let acquired = if watch_only {
                            portal.watch_next_lock().await
                        } else {
                            portal.interactive_lock().await
                        };
                        match acquired {
                            Ok(guard) => break guard,
                            Err(error)
                                if force && error.code() == "portal_busy" && attempts < 3 =>
                            {
                                attempts += 1;
                                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                            }
                            Err(error) => return Err(error),
                        }
                    };
                    if ui_waiting() || job.is_some_and(|key| !portal.series_jobs.demanded(key)) {
                        return Err(Error::catalog_canceled());
                    }
                    if portal.remote_scope() != *grant.catalog_scope()
                        || portal.archive_scope() != scope
                    {
                        return Err(Error::missing());
                    }
                    if !force {
                        if let Some(list) =
                            cached_series_list(app, grant.catalog_account(), movie, season).await?
                        {
                            return Ok(list.len());
                        }
                    }
                    let worker = portal.clone();
                    let profile = grant.catalog_profile();
                    let movie = movie.to_owned();
                    let season = season.map(str::to_owned);
                    let (step, changed) = crate::scheduler::run_page(async move {
                        worker
                            .connect(&mut connection, profile)
                            .await
                            .map_err(Error::provider_failure)?;
                        let (reply, done) = oneshot::channel();
                        worker
                            .commands
                            .send(Command::SeriesListPage {
                                profile,
                                movie,
                                season,
                                pages,
                                tail_probe: tail_probe && watch_only,
                                reply,
                            })
                            .map_err(|_| Error::portal())?;
                        done.await
                            .map_err(|_| Error::portal())?
                            .map_err(Error::provider_failure)
                    })
                    .await?;
                    dirty |= changed;
                    if watch_only
                        && dirty
                        && (step.is_ok()
                            || last_event
                                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(3)))
                    {
                        app.events.publish(grant.account.clone(), None, "series");
                        last_event = Some(std::time::Instant::now());
                        dirty = false;
                    }
                    match step {
                        Ok(count) => return Ok(count),
                        Err(next) => pages = next,
                    }
                }
            },
        )
        .await?;
    if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
        return Err(Error::missing());
    }
    cached_series_list(app, grant.catalog_account(), movie, season)
        .await?
        .ok_or_else(Error::missing)
}

pub(crate) async fn playback_episode(
    app: &Shared,
    grant: &Grant,
    movie: String,
    season: String,
    id: String,
) -> Result<(media_hub_core::Episode, String)> {
    let portal = app.portal(grant);
    let scope = grant.catalog_scope().0.clone();
    let (account, m, s, e) = (
        grant.catalog_account().to_owned(),
        movie.clone(),
        season.clone(),
        id.clone(),
    );
    let cached = app
        .reads
        .run(move |db| db.cached_series_episode(&account, &m, &s, &e))
        .await
        .map_err(|_| Error::internal())?;
    let node = if let Some(node) = cached {
        node
    } else {
        let seasons = ensure_series_list(app, grant, &movie, None).await?;
        if !seasons.iter().any(|entry| entry.id == season) {
            return Err(Error::missing());
        }
        ensure_series_list(app, grant, &movie, Some(&season))
            .await?
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(Error::missing)?
    };
    if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
        return Err(Error::missing());
    }
    Ok((
        media_hub_core::Episode {
            movie,
            season,
            id,
            number: node.number,
        },
        node.title,
    ))
}

async fn series_status(
    app: &Shared,
    profile: i64,
    id: &str,
) -> Result<media_hub_library::SeriesStatus> {
    let id = id.to_owned();
    app.reads
        .run(move |db| db.series_status(profile, &id))
        .await
        .map_err(|_| Error::internal())
}

pub async fn series(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<SeriesQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let row = visible(&app, &grant, "series", &q.id).await?;
    let id = series_id(&row);
    if q.browse {
        return browse_series(&app, &grant, &id, q.newest_first.unwrap_or(true)).await;
    }
    let mut status = series_status(&app, grant.catalog_profile(), &id).await?;
    let mut refresh_failed = false;
    if !status.complete {
        // Complete cold or partially populated hierarchies using the same
        // worker and persistence as an explicit refresh.
        match refresh_series(app.clone(), grant.clone(), id.clone(), true).await {
            Ok(_) => status = series_status(&app, grant.catalog_profile(), &id).await?,
            Err(error) if status.episodes.is_empty() => return Err(error),
            Err(_) => refresh_failed = true,
        }
    }
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    Ok(Json(
        json!({"complete":status.complete, "caught_up":status.caught_up(), "refresh_failed":refresh_failed,
        "episodes":status.episodes.into_iter().map(|e| json!({"season":e.episode.season,"id":e.episode.id,
        "watch_id":e.episode.watch_id,"title":e.episode.title,"season_order":e.episode.season_order,"episode_order":e.episode.episode_order,"watched":e.watched,"position":e.position,
        "favorite":e.favorite})).collect::<Vec<_>>() }),
    ))
}

pub(crate) async fn refresh_series(
    app: Shared,
    grant: Grant,
    id: String,
    only_if_incomplete: bool,
) -> Result<usize> {
    refresh_series_ordered(app, grant, id, only_if_incomplete, false).await
}

async fn refresh_series_ordered(
    app: Shared,
    grant: Grant,
    id: String,
    only_if_incomplete: bool,
    newest_first: bool,
) -> Result<usize> {
    let portal = app.portal(&grant);
    let scope = grant.catalog_scope().0.clone();
    portal
        .series
        .run(
            (
                grant.catalog_scope().clone(),
                id.clone(),
                SeriesRead::Hierarchy(newest_first),
            ),
            async {
                let connection = portal.lock().await?;
                if portal.remote_scope() != *grant.catalog_scope()
                    || portal.archive_scope() != scope
                {
                    return Err(Error::missing());
                }
                sync_hierarchy(app, grant, id, only_if_incomplete, newest_first, connection).await
            },
        )
        .await
}

async fn sync_hierarchy(
    app: Shared,
    grant: Grant,
    id: String,
    only_if_incomplete: bool,
    newest_first: bool,
    mut connection: crate::scheduler::Guard<crate::portals::Connection>,
) -> Result<usize> {
    let portal = app.portal(&grant);
    if only_if_incomplete {
        // Another client may have completed the hierarchy while we waited.
        let status = series_status(&app, grant.catalog_profile(), &id).await?;
        if status.complete {
            return Ok(status.episodes.len());
        }
    }
    let scope = grant.catalog_scope().0.clone();
    let profile = grant.catalog_profile();
    let mut sync = Box::new(media_hub_core::SeriesSync::with_order(newest_first));
    loop {
        if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
            return Err(Error::missing());
        }
        let worker = portal.clone();
        let series = id.clone();
        let events = app.events.clone();
        let account = grant.account.clone();
        let step = crate::scheduler::run_page(async move {
            worker
                .connect(&mut connection, profile)
                .await
                .map_err(Error::provider_failure)?;
            let (reply, done) = oneshot::channel();
            worker
                .commands
                .send(Command::SeriesStep(profile, series, sync, reply))
                .map_err(|_| Error::portal())?;
            let step = done
                .await
                .map_err(|_| Error::portal())?
                .map_err(Error::provider_failure)?;
            // Publish a final commit even if the initiating client disconnected.
            if let Ok(count) = &step {
                if !only_if_incomplete || *count > 0 {
                    events.publish(account, None, "series");
                }
            }
            Ok(step)
        })
        .await?;
        sync = match step {
            Ok(count) => return Ok(count),
            Err(next) => next,
        };
        connection = portal.lock().await?;
    }
}

fn series_job_key(
    grant: &Grant,
    id: &str,
    season: Option<&str>,
    full: bool,
    newest_first: bool,
) -> crate::catalog_jobs::Key {
    let (scope, generation) = grant.catalog_scope().clone();
    (
        scope,
        generation,
        "series",
        Some(json!([id, season, full, newest_first]).to_string()),
    )
}

async fn browse_series(
    app: &Shared,
    grant: &Grant,
    id: &str,
    newest_first: bool,
) -> Result<Json<Value>> {
    let (account, movie, profile) = (
        grant.catalog_account().to_owned(),
        id.to_owned(),
        grant.catalog_profile(),
    );
    let (status, mut seasons) = app
        .reads
        .run(move |db| {
            let status = db.series_status(profile, &movie)?;
            let seasons = db.browse_series_season_ranks(&account, &movie)?;
            Ok::<_, rusqlite::Error>((status, seasons))
        })
        .await
        .map_err(|_| Error::internal())?;
    for episode in &status.episodes {
        if !seasons.iter().any(|(id, _)| id == &episode.episode.season) {
            seasons.push((episode.episode.season.clone(), episode.episode.season_order));
        }
    }
    if !app.catalog_current(grant) {
        return Err(Error::missing());
    }
    let portal = app.portal(grant);
    seasons.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let refreshes:Vec<_>=seasons.iter().map(|(season,rank)|json!({"id":season,"rank":rank,
        "refresh":portal.series_jobs.status(&series_job_key(grant,id,Some(season),false,newest_first))})).collect();
    Ok(Json(
        json!({"browse":true,"complete":status.complete,"caught_up":status.caught_up(),
        "seasons":refreshes,
        "seasons_refresh":portal.series_jobs.status(&series_job_key(grant,id,None,false,newest_first)),
        "full_refresh":portal.series_jobs.status(&series_job_key(grant,id,None,true,newest_first)),
        "episodes":status.episodes.into_iter().map(|e|json!({"season":e.episode.season,"id":e.episode.id,
        "watch_id":e.episode.watch_id,"title":e.episode.title,"season_order":e.episode.season_order,"episode_order":e.episode.episode_order,"watched":e.watched,"position":e.position,
        "favorite":e.favorite})).collect::<Vec<_>>() }),
    ))
}

pub async fn sync_series(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<SeriesQuery>,
) -> Result<(StatusCode, Json<Value>)> {
    let grant = api::auth(&app, &headers).await?;
    let row = visible(&app, &grant, "series", &q.id).await?;
    let id = series_id(&row);
    if !q.browse {
        let count = refresh_series(app, grant, id, false).await?;
        return Ok((StatusCode::OK, Json(json!({"count":count}))));
    }
    if q.full && q.season.is_some() {
        return Err(Error::invalid());
    }
    if q.season.as_ref().is_some_and(|s| !api::identifier(s)) {
        return Err(Error::invalid());
    }
    let (account, movie, season, profile) = (
        grant.catalog_account().to_owned(),
        id.clone(),
        q.season.clone(),
        grant.catalog_profile(),
    );
    let (known, fresh) = app
        .reads
        .run(move |db| {
            let known = match season.as_deref() {
                None => true,
                Some(season) => {
                    db.browse_series_seasons(&account, &movie)?
                        .iter()
                        .any(|s| s == season)
                        || db
                            .series_status(profile, &movie)?
                            .episodes
                            .iter()
                            .any(|e| e.episode.season == season)
                }
            };
            Ok::<_, rusqlite::Error>((
                known,
                db.series_scope_fresh(&account, &movie, season.as_deref())?,
            ))
        })
        .await
        .map_err(|_| Error::internal())?;
    if !known || !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    let portal = app.portal(&grant);
    let newest_first = q.newest_first.unwrap_or(true);
    let key = series_job_key(&grant, &id, q.season.as_deref(), q.full, newest_first);
    if !q.force && !q.full && fresh {
        return Ok((
            StatusCode::OK,
            Json(json!({"scheduled":false,"status":{"state":"completed"}})),
        ));
    }
    if let Some(seconds) = portal.series_jobs.provider_cooldown(&key) {
        return Err(Error::rate_limited(seconds));
    }
    if !q.force && portal.series_jobs.cooling_down(&key) {
        return Ok((
            StatusCode::OK,
            Json(json!({"scheduled":false,"status":portal.series_jobs.status(&key)})),
        ));
    }
    let (handle, job, created) = portal.series_jobs.admit(&grant, key.clone(), "refresh")?;
    let status = job.status();
    if created {
        tokio::spawn(async move {
            if !job.start() {
                return;
            }
            let result = if !app.catalog_current(&grant) {
                Err(Error::missing())
            } else if q.full {
                refresh_series_ordered(app.clone(), grant.clone(), id, false, newest_first).await
            } else {
                fetch_series_list(
                    &app,
                    &grant,
                    &id,
                    q.season.as_deref(),
                    Some(&key),
                    newest_first,
                    false,
                )
                .await
                .map(|rows| rows.len())
            };
            portal.series_jobs.record(&key, &result);
            job.finish(result);
            app.events.publish(grant.account.clone(), None, "series");
        });
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"scheduled":true,"id":handle,"status":status})),
    ))
}

pub async fn cancel_series_refresh(
    State(app): State<Shared>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    if !app.portal(&grant).series_jobs.withdraw(&grant, &id) {
        return Err(Error::missing());
    }
    Ok(Json(json!({"withdrawn":true})))
}

/// Profile-scoped admission; the task is independent of HTTP and bounded by
/// caller demand, portal generation, authorization and a 30-minute deadline.
pub async fn refresh_watch_next(
    State(app): State<Shared>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Value>)> {
    crate::login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    let (scope, generation) = grant.catalog_scope().clone();
    let key = (
        scope,
        generation,
        "watch-next",
        Some(json!([grant.profile, grant.adult_session.is_none()]).to_string()),
    );
    let (handle, job, created) = portal
        .watch_next_jobs
        .admit(&grant, key.clone(), "refresh")?;
    let status = job.status();
    if created {
        tokio::spawn(async move {
            if !job.start() {
                return;
            }
            let mut shutdown = app.shutdown.subscribe();
            let withdrawn = async {
                loop {
                    let changed = portal.watch_next_jobs.changed();
                    if !portal.watch_next_jobs.demanded(&key) || !app.catalog_current(&grant) {
                        return;
                    }
                    tokio::select! {
                        _=changed=>{},
                        _=tokio::time::sleep(std::time::Duration::from_secs(1))=>{},
                    }
                }
            };
            let result = tokio::select! {
                _=withdrawn=>Err(Error::catalog_canceled()),
                _=shutdown.changed()=>Err(Error::catalog_canceled()),
                _=tokio::time::sleep(std::time::Duration::from_secs(30*60))=>Err(Error::busy()),
                result=refresh_tracked_series(&app,&grant)=>result,
            };
            job.finish(result);
        });
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"scheduled":true,"id":handle,"status":status})),
    ))
}

pub async fn cancel_watch_next_refresh(
    State(app): State<Shared>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    if !app.portal(&grant).watch_next_jobs.withdraw(&grant, &id) {
        return Err(Error::missing());
    }
    Ok(Json(json!({"withdrawn":true})))
}

async fn refresh_tracked_series(app: &Shared, grant: &Grant) -> Result<usize> {
    let (account, profile, locked) = (
        grant.catalog_account().to_owned(),
        grant.catalog_profile(),
        grant.adult_session.is_none(),
    );
    let ids = app
        .reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                let ids = db.tracked_watch_next_series(profile)?;
                // Unchecked/oldest first. Do not let a long list starve its tail.
                let mut work = Vec::new();
                for id in ids {
                    let (recent, _) = db.watch_probe_plan(&account, &id, None)?;
                    work.push((recent, id));
                }
                work.sort();
                Ok::<_, rusqlite::Error>(work.into_iter().map(|(_, id)| id).collect::<Vec<_>>())
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    let mut refreshed = 0;
    let mut first_error = None;
    for id in ids {
        if !app.catalog_current(grant) {
            return Err(Error::missing());
        }
        // The user may have removed a show or changed visibility while the
        // batch was queued. Recheck before each show.
        let (movie, profile, locked) = (
            id.clone(),
            grant.catalog_profile(),
            grant.adult_session.is_none(),
        );
        let still_tracked = app
            .reads
            .run(move |db| {
                db.with_parental_lock(locked, |db| {
                    if !db.watch_next_tracked(profile, &movie)? {
                        return Ok::<_, rusqlite::Error>(false);
                    }
                    let Some(catalog_id) = db.series_catalog_id(profile, &movie)? else {
                        return Ok(false);
                    };
                    Ok(db.entry(profile, "series", &catalog_id)?.is_some())
                })
            })
            .await
            .map_err(|_| Error::internal())?;
        if !still_tracked {
            continue;
        }
        let result = async {
            let seasons = fetch_series_list(app, grant, &id, None, None, true, true).await?;
            if let Some(latest) = seasons.last() {
                fetch_series_list(app, grant, &id, Some(&latest.id), None, true, true).await?;
            }
            Ok::<_, Error>(())
        }
        .await;
        match result {
            Ok(()) => {
                refreshed += 1;
            }
            Err(error) if error.code() == "catalog_canceled" => {}
            Err(error) => {
                if error.retry_after().is_some() || error.code() == "portal_authentication" {
                    return Err(error);
                }
                if first_error.is_none() {
                    first_error = Some(error);
                }
                app.events.publish(grant.account.clone(), None, "series");
            }
        }
    }
    if let Some(error) = first_error {
        Err(error)
    } else {
        Ok(refreshed)
    }
}

#[derive(Deserialize)]
pub struct SearchQuery {
    q: String,
    kind: Option<String>,
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    window: bool,
    revision: Option<String>,
}
pub(crate) fn window_revision(scope: &(String, u64), digest: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(json!([scope, digest]).to_string()))
}

pub async fn search(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let limit = q.limit.unwrap_or(50);
    if !(1..=200).contains(&limit)
        || q.q.len() > 512
        || q.revision
            .as_ref()
            .is_some_and(|r| !q.window || r.len() != 64)
    {
        return Err(Error::invalid());
    }
    let locked = grant.adult_session.is_none();
    let kind = q.kind.as_deref().map(api::kind).transpose()?.map(kind_name);
    if crate::local_library::enabled(&app,&grant,q.kind.as_deref()){
        let local=crate::local_library::profile(&app,&grant).await?;
        return crate::local_library::combined(&app,&grant,media_hub_library::CombinedQuery{
            local,portal:Some(grant.catalog_profile()),kind:q.kind,category:None,text:q.q,limit,offset:q.offset,
            order:media_hub_library::BrowseSort::Name.into(),pin:true,search:true,favorites:!true
        },q.revision,false).await
    }
    let profile = grant.catalog_profile();
    let window = q.window;
    let expected = q.revision.clone();
    let (rows, info) = app
        .reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                if window {
                    let (rows, total, digest) =
                        db.search_window(profile, &q.q, limit, q.offset, kind)?;
                    Ok::<_, rusqlite::Error>((rows, Some((total, digest))))
                } else {
                    Ok((db.search_kind(profile, &q.q, limit, q.offset, kind)?, None))
                }
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    let mut value = json!({"items":rows.into_iter().map(|row| api::entry(&app, row, &artwork_base, &portal)).collect::<Vec<_>>(),"limit":limit});
    if let Some((total, digest)) = info {
        let revision = window_revision(grant.catalog_scope(), &digest);
        if expected.as_ref().is_some_and(|e| e != &revision) {
            return Err(api::stale_catalog());
        }
        value["total"] = json!(total);
        value["revision"] = json!(revision);
    }
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct FavoriteQuery {
    kind: Option<String>,
    sort: Option<String>,
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    window: bool,
    #[serde(default)]
    q: String,
    revision: Option<String>,
}

pub async fn favorites(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<FavoriteQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    if let Some(kind) = q.kind.as_deref() {
        api::kind(kind)?;
    }
    let limit = q.limit.unwrap_or(200);
    if !(1..=200).contains(&limit)
        || q.q.len() > 512
        || q.revision
            .as_ref()
            .is_some_and(|r| !q.window || r.len() != 64)
    {
        return Err(Error::invalid());
    }
    let portal = app.portal(&grant);
    media_hub_core::diagnostics::log(format_args!(
        "favorites read kind={} limit={limit} offset={}",
        q.kind.as_deref().unwrap_or("all"),
        q.offset
    ));
    let sort = api::favorite_sort(q.sort.as_deref(), q.kind.as_deref())?;
    if crate::local_library::enabled(&app,&grant,q.kind.as_deref()){
        let local=crate::local_library::profile(&app,&grant).await?;
        return crate::local_library::combined(&app,&grant,media_hub_library::CombinedQuery{
            local,portal:Some(grant.catalog_profile()),kind:q.kind,category:None,text:q.q,limit,offset:q.offset,
            order:sort,pin:false,search:false,favorites:!false
        },q.revision,!q.window).await
    }
    let locked = grant.adult_session.is_none();
    let account = grant.catalog_account().to_owned();
    let kind_filter = q.kind.clone();
    let profile = grant.catalog_profile();
    let window = q.window;
    let expected = q.revision.clone();
    let (rows, progresses, season_counts, info) = app
        .reads
        .run(move |db| {
            let (rows, info) = db.with_parental_lock(locked, |db| {
                if window {
                    let (rows, total, digest) = db.server_favorite_window_with_updated(
                        profile,
                        kind_filter.as_deref(),
                        &q.q,
                        limit,
                        q.offset,
                        sort,
                    )?;
                    Ok::<_, rusqlite::Error>((rows, Some((total, digest))))
                } else {
                    Ok((
                        db.server_favorite_entries_with_updated(
                            profile,
                            kind_filter.as_deref(),
                            false,
                            limit,
                            q.offset,
                            sort,
                        )?,
                        None,
                    ))
                }
            })?;
            let movie_ids = rows
                .iter()
                .filter(|(r, _)| r.item.kind == "movie")
                .map(|(r, _)| r.item.id.clone())
                .collect::<Vec<_>>();
            let series_ids = rows
                .iter()
                .filter(|(r, _)| r.item.kind == "series")
                .map(|(r, _)| series_id(r))
                .collect::<Vec<_>>();
            let progresses = db.resume_progresses_for_ids(profile, "movie", &movie_ids)?;
            let season_counts = db.cached_season_counts_for_ids(&account, &series_ids)?;
            Ok::<_, rusqlite::Error>((rows, progresses, season_counts, info))
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(api::stale_catalog());
    }
    media_hub_core::diagnostics::log(format_args!("favorites result rows={}", rows.len()));
    let artwork_base = portal.artwork_base();
    let items = rows
        .into_iter()
        .map(|(r, updated)| {
            let progress = progresses
                .get(&(r.item.kind.clone(), r.item.id.clone()))
                .copied();
            let seasons = if r.item.kind == "series" {
                season_counts.get(&series_id(&r)).copied()
            } else {
                None
            };
            let mut obj =
                api::entry_with_extras(&app, r, &artwork_base, &portal, progress, seasons);
            if let Some(updated) = updated {
                obj["updated"] = json!(updated);
            }
            obj
        })
        .collect::<Vec<_>>();
    if let Some((total, digest)) = info {
        let revision = window_revision(grant.catalog_scope(), &digest);
        if expected.as_ref().is_some_and(|e| e != &revision) {
            return Err(api::stale_catalog());
        }
        Ok(Json(
            json!({"items":items,"total":total,"revision":revision,"limit":limit}),
        ))
    } else {
        Ok(Json(json!(items)))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Favorite {
    source: Option<String>,
    kind: String,
    id: String,
    value: bool,
}

pub async fn favorite(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<Favorite>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let kind = kind_name(api::kind(&q.kind)?);
    if !api::identifier(&q.id) {
        return Err(Error::invalid());
    }
    let events = app.events.clone();
    if q.source.as_deref()==Some("local"){
        let profile=crate::local_library::profile(&app,&grant).await?;
        let changed=app.store.run(move|db|{
            if db.entry(profile,kind,&q.id)?.is_none(){return Ok(false)}
            db.favorite(profile,kind,&q.id,q.value)?;
            events.publish_item(grant.account,grant.profile,"favorites",kind,q.id);
            Ok::<_,rusqlite::Error>(true)
        }).await.map_err(|_|Error::internal())?;
        if !changed{return Err(Error::missing())}
        return Ok(Json(json!({"updated":true})))
    }
    if q.source.as_deref().is_some_and(|s|s!="portal"){return Err(Error::invalid())}
    let portal = app.portal(&grant);
    let locked = grant.adult_session.is_none();
    let changed = app
        .store
        .run(move |db| {
            if db
                .with_parental_lock(locked, |db| db.entry(grant.catalog_profile(), kind, &q.id))?
                .is_none()
            {
                return Ok(false);
            }
            db.favorite(grant.catalog_profile(), kind, &q.id, q.value)?;
            events.publish_item(grant.account, grant.profile, "favorites", kind, q.id);
            Ok::<_, rusqlite::Error>(true)
        })
        .await
        .map_err(|_| Error::internal())?;
    if !changed {
        return Err(Error::missing());
    }
    portal.favorite_sync.notify_one();
    Ok(Json(json!({"updated":true})))
}

pub async fn portal_favorites(
    State(app): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let locked = grant.adult_session.is_none();
    let profile = grant.catalog_profile();
    let rows = app
        .reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                db.server_favorite_entries(profile, None, true, 200, 0)
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(Error::missing());
    }
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    Ok(Json(json!(rows
        .into_iter()
        .map(|r| api::entry(&app, r, &artwork_base, &portal))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalFavorite {
    kind: String,
    toggle: Option<String>,
}

pub async fn refresh_portal_favorites(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(q): Json<PortalFavorite>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let kind = api::kind(&q.kind)?;
    if let Some(id) = q.toggle {
        let row = visible(&app, &grant, kind_name(kind), &id).await?;
        let portal = app.portal(&grant);
        let events = app.events.clone();
        app.store
            .run(move |db| {
                db.favorite(grant.catalog_profile(), kind_name(kind), &id, !row.favorite)?;
                events.publish_item(
                    grant.account,
                    grant.profile,
                    "favorites",
                    kind_name(kind),
                    id,
                );
                Ok::<_, rusqlite::Error>(())
            })
            .await
            .map_err(|_| Error::internal())?;
        portal.favorite_sync.notify_one();
        return Ok(Json(json!({"scheduled":true})));
    }
    let count = favorite_work(&app, &grant, kind, false).await?.0;
    Ok(Json(json!({"count":count})))
}

async fn favorite_work(
    app: &Shared,
    grant: &Grant,
    kind: media_hub_providers::stalker::Kind,
    background: bool,
) -> Result<(usize, bool)> {
    let portal = app.portal(grant);
    let scope = grant.catalog_scope().0.clone();
    let mut work = Box::default();
    let mut first = true;
    loop {
        let mut connection = if !background {
            portal.lock().await?
        } else if first {
            portal.try_background_lock().ok_or_else(Error::busy)?
        } else {
            portal.background_lock().await
        };
        if portal.remote_scope() != *grant.catalog_scope() || portal.archive_scope() != scope {
            return Err(Error::missing());
        }
        first = false;
        portal
            .connect(&mut connection, grant.catalog_profile())
            .await
            .map_err(Error::provider_failure)?;
        let (reply, done) = oneshot::channel();
        portal
            .commands
            .send(Command::ReconcileFavorites {
                account: grant.catalog_account().to_owned(),
                default_profile: background.then_some(grant.catalog_base_profile()),
                kind,
                work,
                reply,
            })
            .map_err(|_| Error::portal())?;
        work = match done
            .await
            .map_err(|_| Error::portal())?
            .map_err(Error::provider_failure)?
        {
            Ok(done) => return Ok(done),
            Err(next) => next,
        };
    }
}

pub(crate) async fn reconcile_once(
    app: &Shared,
    grant: &Grant,
    kind: media_hub_providers::stalker::Kind,
) -> Result<bool> {
    let _trace = media_hub_core::diagnostics::Span::new("favorites.reconcile");
    media_hub_core::diagnostics::log(format_args!("favorites reconcile kind={}", kind_name(kind)));
    let account = grant.catalog_account().to_owned();
    let vod = kind != media_hub_providers::stalker::Kind::Live;
    let importing = app
        .reads
        .run(move |db| db.needs_favorite_import(&account, vod))
        .await
        .map_err(|_| Error::internal())?;
    let result = favorite_work(app, grant, kind, true)
        .await
        .map(|(_, complete)| complete);
    if importing {
        let account = grant.catalog_account().to_owned();
        if app
            .reads
            .run(move |db| db.needs_favorite_import(&account, vod))
            .await
            == Ok(false)
        {
            app.events
                .publish(grant.account.clone(), Some(grant.base_profile), "favorites");
        }
    }
    result
}

/// One reconciler per portal. The durable profile union is the source of
/// truth; failed or interrupted writes are retried after restart.
pub async fn maintain_favorites(app: Shared, grant: Grant) {
    let portal = app.portal(&grant);
    let mut shutdown = app.shutdown.subscribe();
    let mut delay = std::time::Duration::from_secs(5);
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            _=shutdown.changed()=>break,
            _=portal.favorite_sync.notified()=>{},
            _=tokio::time::sleep(delay)=>{},
        }
        if *shutdown.borrow() {
            break;
        }
        let Ok(bound) = app.bind_catalog(grant.clone()).await else {
            continue;
        };
        let mut complete = true;
        for kind in [
            media_hub_providers::stalker::Kind::Movie,
            media_hub_providers::stalker::Kind::Live,
        ] {
            if *shutdown.borrow() {
                return;
            }
            match reconcile_once(&app, &bound, kind).await {
                Ok(done) => complete &= done,
                Err(_) => {
                    complete = false;
                    media_hub_core::diagnostics::log(format_args!(
                        "portal favourites sync deferred"
                    ));
                }
            }
        }
        delay = if complete {
            std::time::Duration::from_secs(300)
        } else {
            (delay * 2)
                .max(std::time::Duration::from_secs(30))
                .min(std::time::Duration::from_secs(300))
        };
    }
}
