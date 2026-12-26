use crate::{Stalker, Store};
use media_hub_library::{EpisodeRecord, SeriesNode};
use media_hub_providers::stalker::{SeriesEntry, SeriesPages};
use std::collections::VecDeque;

#[derive(Default)]
pub struct SeriesSync {
    pages: SeriesPages,
    newest_first: bool,
    seasons: VecDeque<(usize, String)>,
    records: Vec<EpisodeRecord>,
}

impl SeriesSync {
    pub fn with_order(newest_first: bool) -> Self {
        Self {
            pages: SeriesPages::with_order(newest_first),
            newest_first,
            ..Self::default()
        }
    }

    /// Return the final count only after committing the entire hierarchy.
    pub(crate) async fn advance(
        &mut self,
        store: &Store,
        portal: &mut Stalker,
        account: String,
        movie: String,
    ) -> Result<Option<usize>, String> {
        let season = self.seasons.front().map(|(_, id)| id.clone());
        let Some(entries) = self
            .pages
            .advance(portal, &movie, season.as_deref())
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        cache_list(store, account.clone(), movie.clone(), season, &entries).await?;
        if let Some((si, season)) = self.seasons.pop_front() {
            for (ei, e) in entries.into_iter().enumerate() {
                self.records.push(EpisodeRecord {
                    watch_id: serde_json::json!([movie, season, e.id]).to_string(),
                    season: season.clone(),
                    id: e.id,
                    title: e.title,
                    season_order: si as i64,
                    episode_order: ei as i64,
                });
            }
        } else {
            self.seasons = entries.into_iter().map(|e| e.id).enumerate().collect();
            if self.newest_first {
                self.seasons.make_contiguous().reverse();
            }
        }
        if !self.seasons.is_empty() {
            return Ok(None);
        }
        let records = std::mem::take(&mut self.records);
        let count = records.len();
        store
            .run(move |db| db.merge_series(&account, &movie, &records, true))
            .await?;
        Ok(Some(count))
    }
}

pub(crate) async fn cache_list(
    store: &Store,
    account: String,
    movie: String,
    season: Option<String>,
    entries: &[SeriesEntry],
) -> Result<(), String> {
    let nodes: Vec<_> = entries
        .iter()
        .map(|entry| SeriesNode {
            id: entry.id.clone(),
            title: entry.title.clone(),
            number: entry.number.clone(),
        })
        .collect();
    store
        .run(move |db| db.cache_series_nodes(&account, &movie, season.as_deref(), &nodes))
        .await
}
