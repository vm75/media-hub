use crate::{catalog_item, field, Kind, Stalker, Store};
use media_hub_providers::stalker::{FavoritePages, FavoriteSync};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct FavoriteWork {
    pages: FavoritePages,
    sync: FavoriteSync,
    desired: Option<BTreeSet<String>>,
}

impl FavoriteWork {
    /// None requests a catalog refresh only. A profile imports and reconciles the union.
    pub(crate) async fn advance(
        &mut self,
        portal: &mut Stalker,
        store: &Store,
        account: String,
        kind: Kind,
        profile: Option<i64>,
    ) -> Result<Option<(usize, bool)>, String> {
        let vod = kind != Kind::Live;
        if self.desired.is_none() {
            let key = account.clone();
            if profile.is_none()
                || store
                    .run(move |db| db.needs_favorite_import(&key, vod))
                    .await?
            {
                let Some((ids, rows)) = self
                    .pages
                    .advance(portal, kind, true)
                    .await
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(None);
                };
                let entries: Vec<_> = rows
                    .into_iter()
                    .filter_map(|(kind, row)| {
                        let name = if kind == Kind::Live {
                            "tv_genre_id"
                        } else {
                            "category_id"
                        };
                        let categories = field(&row, &[name])
                            .unwrap_or_default()
                            .split(',')
                            .map(str::trim)
                            .filter(|id| !matches!(*id, "" | "*" | "0"))
                            .map(str::to_owned)
                            .collect();
                        Some((catalog_item(row, kind)?, categories))
                    })
                    .collect();
                let ids: Vec<_> = ids.into_iter().collect();
                let count = ids.len();
                let key = account.clone();
                let imported = store
                    .run(move |db| {
                        db.cache_portal_favorites(&key, vod, &ids, &entries)?;
                        match profile {
                            Some(profile) => db.import_portal_favorites(&key, profile, vod),
                            None => Ok(true),
                        }
                    })
                    .await?;
                if !imported {
                    return Err(
                        "Provider favourites contain unresolved titles; retry without removing them"
                            .into(),
                    );
                }
                if profile.is_none() {
                    return Ok(Some((count, true)));
                }
                return Ok(None);
            }
            let key = account.clone();
            self.desired = Some(
                store
                    .run(move |db| db.desired_portal_favorites(&key, vod))
                    .await?
                    .ok_or("Favourite titles missing from the catalog")?,
            );
        }
        let Some((actual, complete)) = self
            .sync
            .advance(portal, kind, self.desired.as_ref().unwrap())
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let ids: Vec<_> = actual.into_iter().collect();
        let count = ids.len();
        store
            .run(move |db| db.replace_portal_favorites(&account, vod, &ids))
            .await?;
        Ok(Some((count, complete)))
    }
}
