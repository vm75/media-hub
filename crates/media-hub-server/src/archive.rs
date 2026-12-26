//! Daily, rate-limited verification of advertised Stalker catch-up.
use crate::{
    api::{self, Error, Result},
    state::{Grant, Shared},
};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use media_hub_core::Command;
use media_hub_library::CatchupOptions;
use media_hub_providers::stalker::archive_enabled;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio::sync::oneshot;

pub(crate) struct ArchiveCache(Mutex<HashMap<(String, String), bool>>);
impl ArchiveCache {
    pub(crate) fn new(rows: Vec<(String, String, bool)>) -> Self {
        Self(Mutex::new(
            rows.into_iter()
                .map(|(scope, id, available)| ((scope, id), available))
                .collect(),
        ))
    }
    pub(crate) fn available(&self, scope: &str, id: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(scope.to_owned(), id.to_owned()))
            .copied()
            .unwrap_or(true)
    }
    fn set(&self, scope: String, id: String, available: bool) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((scope, id), available);
    }
}

fn valid_time(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 2 || c.is_ascii_digit())
        && value[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && value[3..].parse::<u8>().is_ok_and(|m| m < 60)
}
pub(crate) fn refresh_time() -> std::result::Result<String, String> {
    let value = std::env::var("MEDIA_HUB_CATCHUP_REFRESH_TIME").unwrap_or_else(|_| "04:00".into());
    if valid_time(&value) {
        Ok(value)
    } else {
        Err("MEDIA_HUB_CATCHUP_REFRESH_TIME must be HH:MM (24-hour server local time)".into())
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct ChannelQuery {
    #[serde(default)]
    window: bool,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
    revision: Option<String>,
    anchor: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    pin_favorites: Option<bool>,
}
pub(crate) async fn channels(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ChannelQuery>,
) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    let artwork_base = portal.artwork_base();
    let profile = grant.catalog_profile();
    let locked = grant.adult_session.is_none();
    let query = q.q.unwrap_or_default();
    if query.len() > 512 {
        return Err(Error::invalid());
    }
    let order = api::browse_sort(
        Some(q.sort.as_deref().unwrap_or("channel_number")),
        Some("live"),
    )?;
    let pin_favorites = q.pin_favorites.unwrap_or(true);
    let scope = portal.archive_scope();
    let limit = if q.window {
        q.limit.unwrap_or(100).clamp(1, 100)
    } else {
        usize::MAX
    };
    let (rows, total, digest, offset, anchor) = app
        .reads
        .run(move |db| {
            db.with_parental_lock(locked, |db| {
                db.server_catchup_window(
                    profile,
                    &scope,
                    if q.window { q.offset } else { 0 },
                    limit,
                    if q.window { q.anchor.as_deref() } else { None },
                    CatchupOptions {
                        query: &query,
                        order,
                        pin_favorites,
                    },
                )
            })
        })
        .await
        .map_err(|_| Error::internal())?;
    if !app.catalog_current(&grant) {
        return Err(api::stale_catalog());
    }
    let revision = crate::media::window_revision(grant.catalog_scope(), &digest);
    if q.revision.as_ref().is_some_and(|r| r != &revision) {
        return Err(api::stale_catalog());
    }
    let items: Vec<_> = rows
        .into_iter()
        .map(|row| api::entry(&app, row, &artwork_base, &portal))
        .collect();
    if q.window {
        return Ok(Json(
            json!({"items":items,"total":total,"revision":revision,"limit":limit,"offset":offset,"anchor":anchor}),
        ));
    }
    Ok(Json(json!({"items":items})))
}
pub(crate) async fn status(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let grant = api::auth(&app, &headers).await?;
    let portal = app.portal(&grant);
    Ok(Json(
        json!({"running":portal.archive_sync.available_permits()==0}),
    ))
}
pub(crate) async fn refresh(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    crate::login::check_origin(&headers)?;
    let grant = api::auth(&app, &headers).await?;
    start(app, grant, true);
    Ok(Json(json!({"running":true})))
}
pub(crate) async fn maintain(app: Shared, grant: Grant, time: String) {
    let mut shutdown = app.shutdown.subscribe();
    // Check the local calendar, including after a restart or DST transition.
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Ok((_, clock, _)) = app.reads.run(|db| db.archive_clock()).await {
            if clock >= time {
                start(app.clone(), grant.clone(), false);
            }
        }
        tokio::select! {
            _=shutdown.changed()=>return,
            _=tokio::time::sleep(Duration::from_secs(60))=>{},
        }
    }
}
fn start(app: Shared, grant: Grant, force: bool) {
    let portal = app.portal(&grant);
    let Ok(permit) = portal.archive_sync.clone().try_acquire_owned() else {
        return;
    };
    tokio::spawn(async move {
        let _permit = permit;
        let mut shutdown = app.shutdown.subscribe();
        if *shutdown.borrow() {
            return;
        }
        let Ok(grant) = app.bind_catalog(grant).await else {
            return;
        };
        let scope = grant.catalog_scope().0.clone();
        let Ok((day, _, yesterday)) = app.reads.run(|db| db.archive_clock()).await else {
            return;
        };
        if !force {
            let key = scope.clone();
            match app.reads.run(move |db| db.archive_scan_day(&key)).await {
                Ok(Some(last)) if last == day => return,
                Err(_) => return,
                _ => {}
            }
        }
        let account = grant.catalog_account().to_owned();
        let Ok(rows) = app
            .reads
            .run(move |db| db.archive_candidates(&account))
            .await
        else {
            return;
        };
        let candidates: Vec<_> = rows
            .into_iter()
            .filter_map(|(id, raw)| {
                let raw: Value = serde_json::from_str(&raw).ok()?;
                archive_enabled(&raw).then_some(id)
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let mut completed = true;
        'channels: for id in candidates {
            let mut outcome = None;
            for page in 1..=200 {
                if *shutdown.borrow() {
                    return;
                }
                let result = {
                    let mut connection = tokio::select! {
                        _=shutdown.changed()=>return,
                        lock=portal.background_lock()=>lock,
                    };
                    if portal.remote_scope() != *grant.catalog_scope()
                        || portal.archive_scope() != scope
                    {
                        completed = false;
                        break 'channels;
                    }
                    if portal
                        .connect(&mut connection, grant.catalog_base_profile())
                        .await
                        .is_err()
                    {
                        break 'channels;
                    }
                    let (reply, done) = oneshot::channel();
                    if portal
                        .commands
                        .send(Command::ArchiveProbe {
                            profile: grant.catalog_base_profile(),
                            channel: id.clone(),
                            date: yesterday.clone(),
                            page,
                            reply,
                        })
                        .is_err()
                    {
                        break 'channels;
                    }
                    // Wait only for one provider page, then release the lock.
                    done.await
                };
                // Rate-limit each page request, not just each channel, and
                // allow foreground work to acquire the portal during the gap.
                tokio::select! {
                    _=shutdown.changed()=>return,
                    _=tokio::time::sleep(Duration::from_secs(1))=>{},
                }
                match result {
                    Ok(Ok(Some(available))) => {
                        outcome = Some(available);
                        break;
                    }
                    Ok(Ok(None)) => continue,
                    _ => {
                        completed = false;
                        break;
                    } // Preserve the last verified value.
                }
            }
            if outcome.is_none() {
                completed = false;
            }
            if let Some(available) = outcome {
                let (key, channel) = (scope.clone(), id.clone());
                if app
                    .store
                    .run(move |db| db.set_archive_availability(&key, &channel, available))
                    .await
                    .is_ok()
                {
                    app.archive_cache.set(scope.clone(), id, available);
                }
            }
        }
        if completed && portal.archive_scope() == scope {
            let _ = app
                .store
                .run(move |db| db.set_archive_scan_day(&scope, &day))
                .await;
        }
        drop(_permit);
        app.events.publish(grant.account, None, "catchup");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_configuration_is_strict() {
        for value in ["04:00", "00:00", "23:59"] {
            assert!(valid_time(value));
        }
        for value in ["4:00", "24:00", "04:60", "abcde", "04:00:00"] {
            assert!(!valid_time(value));
        }
    }
    #[test]
    fn persistent_results_are_portal_scoped_and_unknown_stays_available() {
        let db = media_hub_library::Library::memory().unwrap();
        db.set_archive_availability("portal-a", "42", false)
            .unwrap();
        db.set_archive_scan_day("portal-a", "2026-12-11").unwrap();
        let cache = ArchiveCache::new(db.archive_availability().unwrap());
        assert!(!cache.available("portal-a", "42"));
        assert!(cache.available("portal-b", "42"));
        assert!(cache.available("portal-a", "43"));
        assert_eq!(
            db.archive_scan_day("portal-a").unwrap().as_deref(),
            Some("2026-12-11")
        );
        cache.set("portal-a".into(), "42".into(), true);
        assert!(cache.available("portal-a", "42"));
    }
}
