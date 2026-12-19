use super::*;

type Ids = BTreeSet<String>;
type Catalog = (Ids, Vec<(Kind, Value)>);

/// One list page per step. Reject an incomplete/unfiltered snapshot before any write.
#[derive(Default)]
pub struct FavoritePages {
    pages: OrderedPages,
    ids: Ids,
    entries: Vec<(Kind, Value)>,
    fallback: Option<CatalogPages>,
    live_loaded: bool,
}

impl FavoritePages {
    pub async fn advance(
        &mut self,
        portal: &mut Stalker,
        kind: Kind,
        with_titles: bool,
    ) -> Result<Option<Catalog>> {
        if kind == Kind::Live {
            if !self.live_loaded {
                self.ids = favorite_ids(portal.live_favorite_ids().await?)?;
                self.live_loaded = true;
                if with_titles && !self.ids.is_empty() {
                    return Ok(None);
                }
            } else if let Some(progress) = &mut self.fallback {
                let Some(rows) = portal.catalog_step(kind, "*", progress).await? else {
                    return Ok(None);
                };
                self.live_rows(rows);
            } else {
                let args = vec![("fav", "1".into()), ("force_ch_link_check", "".into())];
                let rows = portal
                    .request("itv", "get_all_fav_channels", args)
                    .await
                    .and_then(page)
                    .map(|page| page.rows)
                    .unwrap_or_default();
                let covered = rows
                    .iter()
                    .filter_map(|row| catalog_id(row, kind))
                    .collect::<Ids>();
                if !self.ids.is_subset(&covered) {
                    self.fallback = Some(CatalogPages::default());
                    return Ok(None);
                }
                self.live_rows(rows);
            }
        } else {
            let data = page(
                portal
                    .request(
                        "vod",
                        "get_ordered_list",
                        vec![
                            ("category", "*".into()),
                            ("fav", "1".into()),
                            ("p", self.pages.next().to_string()),
                        ],
                    )
                    .await?,
            )?;
            if !self.pages.accept(data, |rows| {
                for row in rows {
                    let id = video_id(row).filter(|id| numeric_id(id));
                    if !enabled(&row["fav"]) || !id.is_some_and(|id| self.ids.insert(id)) {
                        return Err(Error::Response("invalid VOD favourites list"));
                    }
                    if with_titles {
                        if let Some(kind) = [Kind::Movie, Kind::Series]
                            .into_iter()
                            .find(|kind| catalog_kind(row, *kind))
                        {
                            self.entries.push((kind, row.clone()));
                        }
                    }
                }
                Ok(())
            })? {
                return Ok(None);
            }
        }
        let completed = std::mem::take(self);
        Ok(Some((completed.ids, completed.entries)))
    }

    fn live_rows(&mut self, rows: Vec<Value>) {
        self.entries = rows
            .into_iter()
            .filter_map(|row| {
                self.ids
                    .contains(&catalog_id(&row, Kind::Live)?)
                    .then_some((Kind::Live, row))
            })
            .collect();
    }
}

#[derive(Default)]
pub struct FavoriteSync {
    read: FavoritePages,
    expected: Option<Ids>,
    changes: std::collections::VecDeque<(bool, String)>,
    live: bool,
}

impl FavoriteSync {
    pub async fn advance(
        &mut self,
        portal: &mut Stalker,
        kind: Kind,
        desired: &Ids,
    ) -> Result<Option<(Ids, bool)>> {
        if desired.iter().any(|id| !numeric_id(id)) {
            return Err(Error::Configuration);
        }
        if let Some(expected) = &mut self.expected {
            if self.live {
                let raw = portal.live_favorite_ids().await?;
                if favorite_ids(raw.clone())? != *expected {
                    return Err(Error::Response("favorite list changed"));
                }
                let mut order: Vec<_> = raw
                    .as_array()
                    .ok_or(Error::Response("favorite IDs"))?
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })
                    .filter(|id| desired.contains(id))
                    .collect();
                order.extend(desired.difference(expected).cloned());
                portal
                    .request("itv", "set_fav", vec![("fav_ch", order.join(","))])
                    .await?;
                *expected = desired.clone();
                self.live = false;
                return Ok(None);
            }
            if let Some((add, id)) = self.changes.pop_front() {
                portal
                    .request(
                        "vod",
                        if add { "set_fav" } else { "del_fav" },
                        vec![("video_id", id.clone())],
                    )
                    .await?;
                if add {
                    expected.insert(id);
                } else {
                    expected.remove(&id);
                }
                return Ok(None);
            }
        }
        let Some((actual, _)) = self.read.advance(portal, kind, false).await? else {
            return Ok(None);
        };
        if let Some(expected) = &self.expected {
            if &actual != expected {
                return Err(Error::Response("favorite write unconfirmed"));
            }
            let done = &actual == desired;
            return Ok(Some((actual, done)));
        }
        if &actual == desired {
            return Ok(Some((actual, true)));
        }
        self.live = kind == Kind::Live;
        if !self.live {
            self.changes = desired
                .difference(&actual)
                .map(|id| (true, id.clone()))
                .chain(actual.difference(desired).map(|id| (false, id.clone())))
                .take(20)
                .collect();
        }
        self.expected = Some(actual);
        Ok(None)
    }
}
