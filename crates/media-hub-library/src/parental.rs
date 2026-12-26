//! Server-scoped protection for adult live channels. Rules are independent of
//! profile exclusions and are evaluated before pagination or counts.
use super::*;

fn category_protected(alias: &str) -> String {
    format!(
        "(lower({alias}.name) LIKE '%adult%' OR lower({alias}.name) LIKE '%xxx%'
         OR lower({alias}.name) LIKE '%18+%' OR lower({alias}.name) LIKE '%porn%'
         OR lower({alias}.name) LIKE '%erotic%')"
    )
}

// Confirmed classification excludes uncertainty about incomplete category sync.
fn item_confirmed_protected() -> String {
    let category = category_protected("ac");
    format!(
        "((CASE WHEN json_valid(m.raw) THEN
            COALESCE(CAST(json_extract(m.raw,'$.censored') AS TEXT) IN ('1','true'),0)
            OR COALESCE(CAST(json_extract(m.raw,'$.is_adult') AS TEXT) IN ('1','true'),0)
            OR COALESCE(CAST(json_extract(m.raw,'$.adult') AS TEXT) IN ('1','true'),0)
            ELSE 0 END)
         OR EXISTS(SELECT 1 FROM membership am JOIN categories ac
            ON ac.account=am.account AND ac.kind=am.kind AND ac.id=am.category
            WHERE am.account=m.account AND am.kind='live' AND am.id=m.id AND {category}))"
    )
}

fn item_protected() -> String {
    let confirmed = item_confirmed_protected();
    let category = category_protected("ac");
    format!(
        "({confirmed} OR EXISTS(SELECT 1 FROM categories ac
            WHERE ac.account=m.account AND ac.kind='live' AND {category}
              AND NOT EXISTS(SELECT 1 FROM sync_state ss WHERE ss.account=ac.account
                AND ss.kind=ac.kind AND ss.category=ac.id AND ss.complete=1)))"
    )
}

/// Remove existing history only for channels positively identified as adult.
/// Missing catalog data is not evidence that old normal history should be deleted.
pub(super) fn purge_adult_live_history(db: &Connection, account: Option<&str>) -> Result<()> {
    let protected = item_confirmed_protected();
    let matching = format!(
        "EXISTS(SELECT 1 FROM profiles p JOIN media m ON m.account=p.account
        WHERE p.id=h.profile AND (?1 IS NULL OR p.account=?1) AND m.kind='live'
          AND m.id=h.media_id AND {protected})"
    );
    db.execute(
        &format!("DELETE FROM watch_sessions AS h WHERE h.kind='live' AND {matching}"),
        [account],
    )?;
    // Migration 30 invokes this before the summary table exists.
    let summarized: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='watch_recency')",
        [],
        |r| r.get(0),
    )?;
    if summarized {
        db.execute(
            &format!("DELETE FROM watch_recency AS h WHERE h.kind='live' AND {matching}"),
            [account],
        )?;
    }
    let matching = matching.replace("h.media_id", "h.id");
    db.execute(
        &format!("DELETE FROM watch AS h WHERE h.kind='live' AND {matching}"),
        [account],
    )?;
    Ok(())
}

impl Library {
    /// Store closures are serialized. Never persist the request's session
    /// authorization as a profile exclusion or share it with another reader.
    pub fn with_parental_lock<T, E>(
        &mut self,
        locked: bool,
        read: impl FnOnce(&mut Self) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let previous = std::mem::replace(&mut self.adult_locked, locked);
        let result = read(self);
        self.adult_locked = previous;
        result
    }
    pub(super) fn adult_item_visible_sql(&self) -> String {
        if !self.adult_locked {
            return "1".into();
        }
        self.non_adult_item_visible_sql()
    }
    /// History must use the protected-channel policy even during an unlocked session.
    pub(super) fn non_adult_item_visible_sql(&self) -> String {
        format!("(m.kind!='live' OR NOT ({}))", item_protected())
    }
    pub(super) fn adult_category_visible_sql(&self, alias: &str) -> String {
        if !self.adult_locked {
            return "1".into();
        }
        format!(
            "({alias}.kind!='live' OR NOT ({}))",
            category_protected(alias)
        )
    }
    pub(super) fn adult_membership_visible_sql(&self, alias: &str) -> String {
        if !self.adult_locked {
            return "1".into();
        }
        format!("({alias}.kind!='live' OR NOT EXISTS(SELECT 1 FROM categories ac
            WHERE ac.account={alias}.account AND ac.kind={alias}.kind AND ac.id={alias}.category AND {}))",category_protected("ac"))
    }
    pub fn parental_pin(&self) -> Result<Option<String>> {
        self.db
            .query_row("SELECT hash FROM parental_pin WHERE singleton=1", [], |r| {
                r.get(0)
            })
            .optional()
    }
    pub fn set_parental_pin(&self, hash: &str) -> Result<()> {
        self.db.execute("INSERT INTO parental_pin VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET hash=excluded.hash",[hash])?;
        Ok(())
    }
    /// Unknown/deleted channels cannot authorize a saved recording while locked.
    pub fn adult_channel(&self, profile: i64, id: &str) -> Result<bool> {
        let sql = format!(
            "SELECT {} FROM profiles p JOIN media m ON m.account=p.account
            WHERE p.id=?1 AND m.kind='live' AND m.id=?2",
            item_protected()
        );
        Ok(self
            .db
            .query_row(&sql, params![profile, id], |r| r.get::<_, bool>(0))
            .optional()?
            .unwrap_or(true))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_catalog_does_not_expose_cross_category_adult_channels() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("portal", "A").unwrap();
        db.category("portal", "live", "normal", "General").unwrap();
        db.category("portal", "live", "adult", "18+ Adult").unwrap();
        let row = |id: &str| Item {
            id: id.into(),
            kind: "live".into(),
            title: id.into(),
            parent: None,
            raw: "{}".into(),
            added: None,
        };
        db.merge_category(
            "portal",
            "live",
            "normal",
            &[row("normal"), row("restricted")],
            true,
        )
        .unwrap();
        db.merge_category("portal", "live", "adult", &[row("restricted")], true)
            .unwrap();
        db.favorite(p, "live", "restricted", true).unwrap();
        assert!(db.adult_channel(p, "restricted").unwrap());
        db.with_parental_lock(true, |db| -> Result<()> {
            assert_eq!(db.cached_categories(p, "live")?.len(), 1);
            assert_eq!(db.catalog_counts(p, "live")?.all, 1);
            assert_eq!(
                db.server_catalog(p, "live", None, "", 20, 0, BrowseSort::Name, true)?
                    .len(),
                1
            );
            assert!(db
                .server_favorite_entries(p, None, false, 20, 0)?
                .is_empty());
            assert!(db.search(p, "restricted", 20, 0)?.is_empty());
            assert!(db.entry(p, "live", "restricted")?.is_none());
            Ok(())
        })
        .unwrap();
        assert!(db.entry(p, "live", "restricted").unwrap().is_some());
        assert!(db.adult_channel(p, "restricted").unwrap());
        db.merge_category(
            "portal",
            "live",
            "normal",
            &[
                Item {
                    id: "flagged".into(),
                    kind: "live".into(),
                    title: "Flagged".into(),
                    parent: None,
                    raw: r#"{"censored":1}"#.into(),
                    added: None,
                },
                row("normal"),
                row("restricted"),
            ],
            true,
        )
        .unwrap();
        assert!(db.adult_channel(p, "flagged").unwrap());
        assert!(!db.adult_channel(p, "normal").unwrap());
        db.with_parental_lock(true, |db| -> Result<()> {
            assert!(db.entry(p, "live", "flagged")?.is_none());
            assert!(db.entry(p, "live", "normal")?.is_some());
            Ok(())
        })
        .unwrap();
        assert!(db.entry(p, "live", "flagged").unwrap().is_some());
    }
}
