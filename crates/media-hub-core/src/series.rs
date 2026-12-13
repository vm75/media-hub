use crate::{Stalker, Store};
use media_hub_library::{EpisodeRecord, SeriesNode};
use media_hub_providers::stalker::SeriesPages;
use std::collections::VecDeque;

#[derive(Default)]
pub struct SeriesSync {
    pages: SeriesPages,
    seasons: VecDeque<(usize, String)>,
    records: Vec<EpisodeRecord>,
}

impl SeriesSync {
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
        let nodes: Vec<_> = entries
            .iter()
            .map(|e| SeriesNode {
                id: e.id.clone(),
                title: e.title.clone(),
                number: e.number.clone(),
            })
            .collect();
        let (a, m) = (account.clone(), movie.clone());
        store
            .run(move |db| db.cache_series_nodes(&a, &m, season.as_deref(), &nodes))
            .await?;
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
