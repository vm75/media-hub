//! Scope-bound opaque IDs and cache-only media resolution.
use super::{
    authorization::Result,
    broker::Selection,
    transport::{Live, Media},
};
use crate::{media, state::Shared};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use media_hub_library::RemoteNext;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    scope: String,
    kind: String,
    id: String,
    season: Option<String>,
    episode: Option<String>,
    offset: Option<usize>,
}
fn cipher(app: &Shared) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &app.remote.selection_key).map_err(|_| "storage_error")?,
    ))
}
fn seal(app: &Shared, value: Reference) -> Result<String> {
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut nonce).map_err(|_| "storage_error")?;
    let mut data = serde_json::to_vec(&value).map_err(|_| "storage_error")?;
    cipher(app)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"remote-reference-v1"),
            &mut data,
        )
        .map_err(|_| "storage_error")?;
    let mut out = nonce.to_vec();
    out.extend(data);
    Ok(URL_SAFE_NO_PAD.encode(out))
}
fn open(app: &Shared, live: &Live, token: &str) -> Result<Reference> {
    if token.len() > 4096 {
        return Err("stale_selection");
    }
    let mut data = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| "stale_selection")?;
    if data.len() < 28 {
        return Err("stale_selection");
    }
    let nonce: [u8; 12] = data[..12].try_into().map_err(|_| "stale_selection")?;
    let plaintext = cipher(app)?
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"remote-reference-v1"),
            &mut data[12..],
        )
        .map_err(|_| "stale_selection")?;
    let value: Reference = serde_json::from_slice(plaintext).map_err(|_| "stale_selection")?;
    if value.scope != live.target.scope {
        return Err("stale_selection");
    }
    Ok(value)
}
fn reference(live: &Live, kind: &str, id: &str) -> Reference {
    Reference {
        scope: live.target.scope.clone(),
        kind: kind.into(),
        id: id.into(),
        season: None,
        episode: None,
        offset: None,
    }
}
async fn visible(
    app: &Shared,
    live: &Live,
    kind: &str,
    id: &str,
) -> Result<media_hub_library::Entry> {
    media::visible(app, &live.grant, kind, id)
        .await
        .map_err(|_| "stale_selection")
}
async fn hierarchy(
    app: &Shared,
    live: &Live,
    id: &str,
) -> Result<(String, media_hub_library::SeriesStatus)> {
    let row = visible(app, live, "series", id).await?;
    let canonical = media::series_id(&row);
    let key = canonical.clone();
    let profile = live.grant.catalog_profile();
    let status = app
        .reads
        .run(move |db| db.series_status(profile, &key))
        .await
        .map_err(|_| "storage_error")?;
    Ok((canonical, status))
}
pub(crate) async fn titles(
    app: &Shared,
    live: &Live,
    query: String,
    kind: Option<String>,
    year: Option<i64>,
    limit: usize,
) -> Result<Value> {
    let profile = live.grant.catalog_profile();
    let (rows, (updated, complete)) = app
        .reads
        .run(move |db| {
            Ok::<_, rusqlite::Error>((
                db.remote_titles(profile, &query, kind.as_deref(), year, limit)?,
                db.remote_freshness(profile, kind.as_deref())?,
            ))
        })
        .await
        .map_err(|_| "storage_error")?;
    let items=rows.items.into_iter().map(|r|{
        let id=seal(app,reference(live,&r.kind,&r.id))?;
        let mut item=json!({"title":r.title,"media_type":r.kind,"year":r.year,"score":r.score,"match_reason":r.reason});
        item[if r.kind=="series"{"series_id"}else{"media_id"}]=json!(id);
        Ok(item)
    }).collect::<Result<Vec<_>>>()?;
    Ok(
        json!({"items":items,"ambiguous":rows.ambiguous,"candidate_limit_reached":rows.candidate_limit_reached,
        "cache":{"updated":updated,"complete":complete}}),
    )
}
pub(crate) async fn episodes(
    app: &Shared,
    live: &Live,
    series: &str,
    cursor: Option<&str>,
    limit: usize,
) -> Result<Value> {
    let value = open(app, live, series)?;
    if value.kind != "series" || value.offset.is_some() {
        return Err("stale_selection");
    }
    let start = if let Some(cursor) = cursor {
        let c = open(app, live, cursor)?;
        if c.kind != "cursor" || c.id != value.id {
            return Err("stale_selection");
        }
        c.offset.ok_or("stale_selection")?
    } else {
        0
    };
    let (_, status) = hierarchy(app, live, &value.id).await?;
    if !status.complete {
        return Err("catalog_incomplete");
    }
    if start > status.episodes.len() {
        return Err("stale_selection");
    }
    let items = status
        .episodes
        .iter()
        .skip(start)
        .take(limit)
        .map(|e| {
            let mut r = reference(live, "episode", &value.id);
            r.season = Some(e.episode.season.clone());
            r.episode = Some(e.episode.id.clone());
            Ok(
                json!({"media_id":seal(app,r)?,"media_type":"episode","season":e.episode.season,
            "episode":e.episode.id,"title":e.episode.title,"watched":e.watched}),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let next = if start + items.len() < status.episodes.len() {
        let mut r = reference(live, "cursor", &value.id);
        r.offset = Some(start + items.len());
        Some(seal(app, r)?)
    } else {
        None
    };
    Ok(json!({"items":items,"next_cursor":next,"cache":{"complete":true}}))
}
pub(crate) async fn selection(
    app: &Shared,
    live: &Live,
    token: &str,
    kind: &str,
    beginning: bool,
) -> Result<Selection> {
    let value = open(app, live, token)?;
    if value.kind != kind || value.offset.is_some() {
        return Err("stale_selection");
    }
    let selection = match value.kind.as_str() {
        "movie" => Selection::Movie {
            id: value.id,
            beginning,
        },
        "episode" => Selection::Episode {
            id: value.id,
            season: value.season.ok_or("stale_selection")?,
            episode: value.episode.ok_or("stale_selection")?,
            beginning,
        },
        _ => return Err("invalid_request"),
    };
    validate_selection(app, live, &selection, None).await?;
    Ok(selection)
}
pub(crate) async fn next(app: &Shared, live: &Live, token: &str) -> Result<(Selection, String)> {
    let value = open(app, live, token)?;
    if value.kind != "series" || value.offset.is_some() {
        return Err("stale_selection");
    }
    let selected = next_for_id(app, live, &value.id).await?;
    Ok((selected, value.id))
}
async fn next_for_id(app: &Shared, live: &Live, id: &str) -> Result<Selection> {
    let row = visible(app, live, "series", id).await?;
    let canonical = media::series_id(&row);
    let profile = live.grant.catalog_profile();
    match app
        .reads
        .run(move |db| db.remote_next_episode(profile, &canonical))
        .await
        .map_err(|_| "storage_error")?
    {
        RemoteNext::Inaccessible => Err("stale_selection"),
        RemoteNext::Incomplete => Err("catalog_incomplete"),
        RemoteNext::CaughtUp => Err("no_next_episode"),
        RemoteNext::Episode(e) => Ok(Selection::Episode {
            id: id.into(),
            season: e.episode.season,
            episode: e.episode.id,
            beginning: e.position <= 0,
        }),
    }
}
pub(crate) async fn validate_selection(
    app: &Shared,
    live: &Live,
    selection: &Selection,
    next_series: Option<&str>,
) -> Result<()> {
    match selection {
        Selection::Movie { id, .. } => {
            visible(app, live, "movie", id).await?;
        }
        Selection::Episode {
            id,
            season,
            episode,
            ..
        } => {
            if let Some(series) = next_series {
                if series != id || next_for_id(app, live, series).await? != *selection {
                    return Err("stale_selection");
                }
            } else {
                let (_, status) = hierarchy(app, live, id).await?;
                if !status.complete {
                    return Err("catalog_incomplete");
                }
                if !status
                    .episodes
                    .iter()
                    .any(|e| e.episode.season == *season && e.episode.id == *episode)
                {
                    return Err("stale_selection");
                }
            }
        }
    }
    Ok(())
}
pub(crate) async fn validate_media(app: &Shared, live: &Live, media: &Media) -> Result<()> {
    let selection = match media.kind.as_str() {
        "movie" => Selection::Movie {
            id: media.id.clone(),
            beginning: false,
        },
        "series" => Selection::Episode {
            id: media.id.clone(),
            season: media.season.clone().ok_or("stale_selection")?,
            episode: media.episode.clone().ok_or("stale_selection")?,
            beginning: false,
        },
        _ => return Err("stale_selection"),
    };
    validate_selection(app, live, &selection, None).await
}
pub(crate) fn matches_media(selection: &Selection, media: &Media) -> bool {
    match selection {
        Selection::Movie { id, .. } => media.kind == "movie" && media.id == *id,
        Selection::Episode {
            id,
            season,
            episode,
            ..
        } => {
            media.kind == "series"
                && media.id == *id
                && media.season.as_deref() == Some(season.as_str())
                && media.episode.as_deref() == Some(episode.as_str())
        }
    }
}
pub(crate) async fn display_selection(
    app: &Shared,
    live: &Live,
    selection: &Selection,
) -> Result<Value> {
    match selection {
        Selection::Movie { id, beginning } => {
            let row = visible(app, live, "movie", id).await?;
            Ok(
                json!({"media_type":"movie","media_id":seal(app,reference(live,"movie",id))?,
                "title":row.item.title,"start":if *beginning{"beginning"}else{"resume"}}),
            )
        }
        Selection::Episode {
            id,
            season,
            episode,
            beginning,
        } => {
            let (_, status) = hierarchy(app, live, id).await?;
            let e = status
                .episodes
                .iter()
                .find(|e| e.episode.season == *season && e.episode.id == *episode)
                .ok_or("stale_selection")?;
            let mut r = reference(live, "episode", id);
            r.season = Some(season.clone());
            r.episode = Some(episode.clone());
            Ok(
                json!({"media_type":"episode","media_id":seal(app,r)?,"title":e.episode.title,
                "season":season,"episode":episode,"start":if *beginning{"beginning"}else{"resume"}}),
            )
        }
    }
}
pub(crate) async fn display_media(app: &Shared, live: &Live, media: &Media) -> Result<Value> {
    let selection = match media.kind.as_str() {
        "movie" => Selection::Movie {
            id: media.id.clone(),
            beginning: false,
        },
        "series" => Selection::Episode {
            id: media.id.clone(),
            season: media.season.clone().ok_or("stale_selection")?,
            episode: media.episode.clone().ok_or("stale_selection")?,
            beginning: false,
        },
        _ => return Err("stale_selection"),
    };
    validate_selection(app, live, &selection, None).await?;
    display_selection(app, live, &selection).await
}
