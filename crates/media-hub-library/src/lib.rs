use rusqlite::{params, Connection, OptionalExtension, Result};
use std::{collections::HashSet, path::Path};
mod epg;
mod local_library;
mod parental;
mod personalization;
mod remote;
mod remote_search;
mod services;
mod transfers;
pub use epg::*;
pub use local_library::*;
pub use personalization::*;
pub use remote::*;
pub use remote_search::*;
pub use services::*;
pub use transfers::*;
/// The stable account owns logical profiles. Catalog namespaces never share
/// provider IDs across identities. Legacy storage can be reused only when
/// its ownership was established before a switch.
pub fn catalog_namespace_prefix(account: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("catalog-v1/{:x}/", Sha256::digest(account.as_bytes()))
}
pub fn catalog_namespace(account: &str, identity: &str, legacy_owner: Option<&str>) -> String {
    if legacy_owner == Some(identity) {
        account.to_owned()
    } else {
        format!("{}{identity}", catalog_namespace_prefix(account))
    }
}
pub struct Library {
    db: Connection,
    server_favorites: bool,
    adult_locked: bool,
    window_digests:
        Option<std::cell::RefCell<std::collections::VecDeque<(i64, String, usize, String)>>>,
    compact_projections: Option<
        std::cell::RefCell<
            std::collections::VecDeque<(i64, String, std::sync::Arc<CompactProjection>)>,
        >,
    >,
    catchup_projections: Option<
        std::cell::RefCell<
            std::collections::VecDeque<(i64, String, std::sync::Arc<CatchupProjection>)>,
        >,
    >,
    search_projections: Option<
        std::cell::RefCell<
            std::collections::VecDeque<(i64, String, std::sync::Arc<SearchProjection>)>,
        >,
    >,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub parent: Option<String>,
    pub title: String,
    pub raw: String,
    pub added: Option<i64>,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub item: Item,
    pub channel_number: Option<i64>,
    pub favorite: bool,
    pub portal_favorite: bool,
    pub watched: bool,
    pub position: i64,
}
#[derive(Clone, Debug)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub hidden: bool,
}
pub const CATALOG_INDEX_LIMIT: u32 = 10_000;
#[derive(Clone, Debug)]
pub struct CatalogTitle {
    pub id: String,
    pub title: String,
    pub channel_number: Option<i64>,
}
struct CompactProjection {
    titles: std::sync::Arc<Vec<CatalogTitle>>,
    allowed: HashSet<String>,
    digest: String,
    bounded: bool,
}
#[derive(Clone)]
struct CatchupRow {
    rowid: i64,
    id: String,
    title: String,
    favorite: bool,
    channel_number: Option<i64>,
}
struct CatchupProjection {
    rows: Vec<CatchupRow>,
    digest: String,
}
struct SearchProjection {
    rowids: Vec<i64>,
    digest: String,
}

// Length-prefix fields so arbitrary title/ID contents cannot collide at boundaries.
fn hash_field(hash: &mut sha2::Sha256, value: &[u8]) {
    use sha2::Digest;
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}
pub struct CatalogSnapshot {
    pub titles: std::sync::Arc<Vec<CatalogTitle>>,
    pub digest: String,
    pub rows: Vec<Entry>,
    pub bounded: bool,
    pub complete: bool,
}
#[derive(Debug)]
pub struct CatalogCoverage {
    pub available: u64,
    pub complete: bool,
    pub last_success: Option<i64>,
    pub observed_rows: Option<u64>,
    pub reported_rows: Option<u64>,
    pub last_progress: Option<i64>,
}
pub struct CatalogCounts {
    pub all: u64,
    pub favorites: u64,
    pub categories: std::collections::HashMap<String, u64>,
}

#[derive(Clone, Copy)]
pub enum Sort {
    Name,
    NameDescending,
    Added,
    Watched,
    Provider,
}
/// Server browse order; legacy clients retain their existing Sort modes.
#[derive(Clone, Copy, Debug, Default)]
pub enum BrowseSort {
    #[default]
    Name,
    NameDescending,
    Updated,
    UpdatedAscending,
    ChannelNumber,
    ChannelNumberDescending,
}
#[derive(Clone, Copy, Debug)]
pub struct BrowseOrder {
    pub fallback: BrowseSort,
    pub recent: bool,
}
pub struct CatchupOptions<'a> {
    pub query: &'a str,
    pub order: BrowseOrder,
    pub pin_favorites: bool,
}
impl Default for CatchupOptions<'_> {
    fn default() -> Self {
        Self {
            query: "",
            order: BrowseSort::ChannelNumber.into(),
            pin_favorites: true,
        }
    }
}
impl From<BrowseSort> for BrowseOrder {
    fn from(fallback: BrowseSort) -> Self {
        Self {
            fallback,
            recent: false,
        }
    }
}
impl BrowseOrder {
    // Session IDs break ties even when two plays start in the same second.
    // Aggregate once per profile before limiting either group of titles.
    fn recency(self, kind: Option<&str>, profile: &str) -> Result<(String, String, &'static str)> {
        if !self.recent {
            return Ok((String::new(), String::new(), "NULL"));
        }
        let (key, source, session_kind, target) = match kind {
            Some("live") => ("s.media_id", "", "live", "m.id"),
            Some("series") => (
                "i.series",
                "JOIN episode_identity i ON i.account=?1 AND i.watch_id=s.media_id",
                "episode",
                SERIES_ID,
            ),
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok((format!("played AS MATERIALIZED (
            SELECT {key} AS media_key, MAX(s.last_session) AS last_session FROM watch_recency s {source}
            WHERE s.profile={profile} AND s.kind='{session_kind}'
            GROUP BY {key}),"),
            format!("LEFT JOIN played ON played.media_key={target}"), "played.last_session"))
    }
}
impl BrowseSort {
    pub fn order(self, alias: &str, updated: &str, number: &str, missing: &str) -> String {
        match self {
            Self::Name => format!("{alias}title COLLATE NOCASE,{alias}id"),
            Self::NameDescending => format!("{alias}title COLLATE NOCASE DESC,{alias}id DESC"),
            Self::Updated => format!("{updated} DESC,{alias}id"),
            Self::UpdatedAscending => format!("{updated} ASC,{alias}id"),
            Self::ChannelNumber => format!("{missing},{number},{alias}id"),
            Self::ChannelNumberDescending => format!("{missing},{number} DESC,{alias}id"),
        }
    }
    pub fn is_channel_number(self) -> bool {
        matches!(self, Self::ChannelNumber | Self::ChannelNumberDescending)
    }
    fn index(self) -> &'static str {
        match self {
            Self::Updated | Self::UpdatedAscending => "media_browse_updated",
            Self::ChannelNumber => "media_browse_channel_asc",
            Self::ChannelNumberDescending => "media_browse_channel_desc",
            _ => "media_browse_name",
        }
    }
}
const BROWSE_UPDATED: &str = "COALESCE(m.updated_at,m.added,m.first_seen)";
// Stalker channel numbers are distinct from opaque channel IDs. Accept positive
// integral numbers (including strings); malformed and missing values sort last.
const CHANNEL_NUMBER: &str = "CASE WHEN json_valid(m.raw) THEN
    CASE WHEN trim(CAST(json_extract(m.raw,'$.number') AS TEXT)) NOT GLOB '*[^0-9]*'
      AND CAST(json_extract(m.raw,'$.number') AS INTEGER)>0
    THEN CAST(json_extract(m.raw,'$.number') AS INTEGER) END END";

// These expressions assume the membership alias c and a profile parameter.
fn visible_membership(profile: &str) -> String {
    format!(
        "c.category!='*' AND NOT EXISTS(SELECT 1 FROM exclusions x
        WHERE x.profile={profile} AND x.kind=c.kind AND x.category=c.category)"
    )
}

fn visible_favorite(profile: &str) -> String {
    let visible = visible_membership(profile);
    let membership = "c.account=m.account AND c.kind=m.kind AND c.id=m.id";
    format!(
        "(EXISTS(SELECT 1 FROM membership c WHERE {membership} AND {visible}) OR
        (NOT EXISTS(SELECT 1 FROM membership c WHERE {membership} AND c.category!='*')
        AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile={profile} AND x.kind=m.kind)))"
    )
}

impl Library {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }
    /// The server opens independent read connections after the writer migrates.
    pub fn open_server_reader(path: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA query_only=ON; PRAGMA busy_timeout=3000; PRAGMA cache_size=-16384; PRAGMA temp_store=MEMORY;")?;
        Ok(Self {
            db,
            server_favorites: true,
            adult_locked: false,
            window_digests: Some(Default::default()),
            compact_projections: Some(Default::default()),
            catchup_projections: Some(Default::default()),
            search_projections: Some(Default::default()),
        })
    }
    pub fn enable_server_wal(&self) -> Result<()> {
        self.db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=3000; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-16384; PRAGMA temp_store=MEMORY;")
    }
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }
    fn init(db: Connection) -> Result<Self> {
        db.execute_batch("PRAGMA foreign_keys=ON;")?;
        services::migrate(&db)?;
        Ok(Self {
            db,
            server_favorites: false,
            adult_locked: false,
            window_digests: None,
            compact_projections: None,
            catchup_projections: None,
            search_projections: None,
        })
    }
    /// Enable server-specific visibility for titles imported from provider favorites.
    pub fn enable_server_favorites(&mut self) {
        self.server_favorites = true;
    }
    pub(crate) fn favorite_join(
        &self,
        profile: &str,
        account: &str,
        kind: &str,
        id: &str,
    ) -> String {
        let _ = account;
        format!("LEFT JOIN favorites f ON f.profile={profile} AND f.kind={kind} AND f.id={id}")
    }
    pub fn profile(&self, account: &str, name: &str) -> Result<i64> {
        self.db.execute(
            "INSERT OR IGNORE INTO profiles(account,name) VALUES(?1,?2)",
            params![account, name],
        )?;
        self.db.query_row(
            "SELECT id FROM profiles WHERE account=?1 AND name=?2",
            params![account, name],
            |r| r.get(0),
        )
    }
    pub fn establish_catalog_owner(
        &mut self,
        account: &str,
        known_identity: Option<&str>,
    ) -> Result<Option<String>> {
        // An explicit NULL means the old catalog is ambiguous and must never
        // be attributed to whichever provider happens to be active later.
        self.db.execute(
            "INSERT OR IGNORE INTO catalog_legacy_owner VALUES(?1,?2)",
            params![account, known_identity],
        )?;
        self.db.query_row(
            "SELECT identity FROM catalog_legacy_owner WHERE account=?1",
            [account],
            |r| r.get(0),
        )
    }
    pub fn catalog_profile(
        &mut self,
        logical_account: &str,
        namespace: &str,
        logical: i64,
    ) -> Result<i64> {
        if self.profile_account(logical)? != logical_account {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if namespace == logical_account {
            return Ok(logical);
        }
        let tx = self.db.transaction()?;
        let existing = tx
            .query_row(
                "SELECT profile FROM catalog_profile_map WHERE logical_profile=?1 AND namespace=?2",
                params![logical, namespace],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        let profile = if let Some(profile) = existing {
            profile
        } else {
            let name = format!("catalog profile {logical}");
            tx.execute(
                "INSERT OR IGNORE INTO profiles(account,name) VALUES(?1,?2)",
                params![namespace, name],
            )?;
            let profile = tx.query_row(
                "SELECT id FROM profiles WHERE account=?1 AND name=?2",
                params![namespace, name],
                |r| r.get::<_, i64>(0),
            )?;
            tx.execute(
                "INSERT INTO catalog_profile_map VALUES(?1,?2,?3)",
                params![logical, namespace, profile],
            )?;
            profile
        };
        tx.commit()?;
        Ok(profile)
    }
    pub fn profile_account(&self, profile: i64) -> Result<String> {
        self.db.query_row(
            "SELECT account FROM profiles WHERE id=?1",
            [profile],
            |row| row.get(0),
        )
    }

    pub fn cached_categories(&self, profile: i64, kind: &str) -> Result<Vec<Category>> {
        let adult = self.adult_category_visible_sql("c");
        let mut stmt = self.db.prepare(&format!(
            "SELECT c.id,c.name,x.category IS NOT NULL
             FROM profiles p JOIN categories c ON c.account=p.account
             LEFT JOIN exclusions x ON x.profile=p.id AND x.kind=c.kind AND x.category=c.id
             WHERE p.id=?1 AND c.kind=?2 AND c.id!='*' AND {adult} ORDER BY c.name COLLATE NOCASE,c.id",
        ))?;
        let rows = stmt.query_map(params![profile, kind], |row| {
            Ok(Category {
                id: row.get(0)?,
                name: row.get(1)?,
                hidden: row.get(2)?,
            })
        })?;
        rows.collect()
    }
    pub fn catalog_counts(&self, profile: i64, kind: &str) -> Result<CatalogCounts> {
        let account = self.profile_account(profile)?;
        let visible = visible_membership("?2");
        let favorite = visible_favorite("?2");
        let adult = self.adult_item_visible_sql();
        let adult_category = self.adult_membership_visible_sql("c");
        let mut stmt = self.db.prepare_cached(&format!(
            "WITH visible_items AS MATERIALIZED (
                SELECT c.id,c.category FROM membership c
                JOIN media m ON m.account=c.account AND m.kind=c.kind AND m.id=c.id
                WHERE c.account=?1 AND c.kind=?3 AND {visible} AND {adult} AND {adult_category}
             )
             SELECT 'all',NULL,COUNT(DISTINCT id) FROM visible_items
             UNION ALL
             SELECT 'category',category,COUNT(*) FROM visible_items GROUP BY category
             UNION ALL
             SELECT 'favorites',NULL,COUNT(*) FROM favorites f
             JOIN media m ON m.account=?1 AND m.kind=f.kind AND m.id=f.id
             WHERE f.profile=?2 AND f.kind=?3 AND {favorite} AND {adult}",
        ))?;
        let mut counts = CatalogCounts {
            all: 0,
            favorites: 0,
            categories: Default::default(),
        };
        let mut rows = stmt.query(params![account, profile, kind])?;
        while let Some(row) = rows.next()? {
            let count = row.get(2)?;
            match row.get_ref(0)?.as_str()? {
                "all" => counts.all = count,
                "favorites" => counts.favorites = count,
                _ => {
                    counts.categories.insert(row.get(1)?, count);
                }
            }
        }
        Ok(counts)
    }

    pub fn category(&self, account: &str, kind: &str, id: &str, name: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute("INSERT INTO categories VALUES(?1,?2,?3,?4) ON CONFLICT(account,kind,id) DO UPDATE SET name=excluded.name",params![account,kind,id,name])?;
        if kind == "live" {
            parental::purge_adult_live_history(&tx, Some(account))?;
        }
        tx.commit()
    }
    pub fn register_categories(
        &mut self,
        account: &str,
        profile: i64,
        kind: &str,
        names: Vec<(String, String)>,
    ) -> Result<Vec<Category>> {
        let tx = self.db.transaction()?;
        let categories = {
            let mut excluded =
                tx.prepare("SELECT category FROM exclusions WHERE profile=?1 AND kind=?2")?;
            let hidden: HashSet<String> = excluded
                .query_map(params![profile, kind], |row| row.get(0))?
                .collect::<Result<_>>()?;
            let mut insert = tx.prepare("INSERT INTO categories VALUES(?1,?2,?3,?4) ON CONFLICT(account,kind,id) DO UPDATE SET name=excluded.name")?;
            let mut seen = HashSet::new();
            let mut categories = Vec::new();
            for (id, name) in names {
                if seen.insert(id.clone()) {
                    insert.execute(params![account, kind, id, name])?;
                    categories.push(Category {
                        hidden: hidden.contains(&id),
                        id,
                        name,
                    });
                }
            }
            categories
        };
        if kind == "live" {
            parental::purge_adult_live_history(&tx, Some(account))?;
        }
        tx.commit()?;
        Ok(categories)
    }
    pub fn register_catalog_categories(
        &mut self,
        account: &str,
        scope: &str,
        profile: i64,
        kind: &str,
        names: Vec<(String, String)>,
    ) -> Result<Vec<Category>> {
        let rows = self.register_categories(account, profile, kind, names)?;
        self.db.execute("INSERT INTO catalog_categories_refresh VALUES(?1,?2,?3,unixepoch()) ON CONFLICT(account,scope,kind) DO UPDATE SET fetched=excluded.fetched",params![account,scope,kind])?;
        Ok(rows)
    }
    pub fn catalog_categories_fresh(&self, account: &str, scope: &str, kind: &str) -> Result<bool> {
        self.db.query_row("SELECT fetched>=unixepoch()-21600 FROM catalog_categories_refresh WHERE account=?1 AND scope=?2 AND kind=?3",
            params![account,scope,kind],|r|r.get(0)).optional().map(|v|v.unwrap_or(false))
    }
    pub fn enabled_catalog_categories(&self, account: &str, kind: &str) -> Result<Vec<String>> {
        // Live categories also establish cross-category parental membership.
        let mut stmt=self.db.prepare_cached("SELECT c.id FROM categories c WHERE c.account=?1 AND c.kind=?2 AND c.id!='*'
            AND (?2='live' OR EXISTS(SELECT 1 FROM profiles p WHERE p.account=c.account AND NOT EXISTS(
                SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.id)))
            ORDER BY c.name COLLATE NOCASE,c.id")?;
        let rows = stmt.query_map(params![account, kind], |r| r.get(0))?;
        rows.collect()
    }
    pub fn prune_catalog_scans(&mut self) -> Result<usize> {
        // Only expired staging rows are removed, never published snapshots.
        self.db.execute("DELETE FROM catalog_scan WHERE rowid IN(SELECT rowid FROM catalog_scan WHERE updated<unixepoch()-604800 ORDER BY updated LIMIT 64)",[])
    }
    pub fn catalog_scope_coverage(
        &self,
        profile: i64,
        scope: &str,
        kind: &str,
        category: Option<&str>,
    ) -> Result<CatalogCoverage> {
        let tx = self.db.unchecked_transaction()?;
        let account = self.profile_account(profile)?;
        let counts = self.catalog_counts(profile, kind)?;
        let (available, complete, last_success, observed_rows, reported_rows, last_progress) =
            if let Some(id) = category {
                let success:Option<i64>=tx.query_row("SELECT updated FROM sync_state WHERE account=?1 AND kind=?2 AND category=?3 AND complete=1",
                params![account,kind,id],|r|r.get(0)).optional()?;
                let progress:Option<(Option<u64>,Option<u64>,i64)>=tx.query_row(
                "SELECT json_extract(checkpoint,'$.count'),json_extract(checkpoint,'$.total'),updated FROM catalog_scan
                 WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4 AND json_valid(checkpoint)",
                params![account,scope,kind,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
                let (observed, reported, last) =
                    progress.map_or((None, None, None), |(o, r, t)| (o, r, Some(t)));
                (
                    counts.categories.get(id).copied().unwrap_or(0),
                    success.is_some(),
                    success,
                    observed,
                    reported,
                    last,
                )
            } else {
                let categories = self.cached_categories(profile, kind)?;
                let visible: Vec<_> = categories.iter().filter(|c| !c.hidden).collect();
                let mut complete = !visible.is_empty();
                let mut earliest: Option<i64> = None;
                for category in visible {
                    let success:Option<i64>=tx.query_row("SELECT updated FROM sync_state WHERE account=?1 AND kind=?2 AND category=?3 AND complete=1",
                    params![account,kind,category.id],|r|r.get(0)).optional()?;
                    if let Some(time) = success {
                        earliest = Some(earliest.map_or(time, |old| old.min(time)));
                    } else {
                        complete = false;
                    }
                }
                (
                    counts.all,
                    complete,
                    if complete { earliest } else { None },
                    None,
                    None,
                    None,
                )
            };
        tx.commit()?;
        Ok(CatalogCoverage {
            available,
            complete,
            last_success,
            observed_rows,
            reported_rows,
            last_progress,
        })
    }
    pub fn category_synced(&self, account: &str, kind: &str, category: &str) -> Result<bool> {
        Ok(self
            .db
            .query_row(
                "SELECT complete FROM sync_state WHERE account=?1 AND kind=?2 AND category=?3",
                params![account, kind, category],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }
    /// A completed snapshot remains usable while automatic sync skips recent work.
    pub fn category_fresh(&self, account: &str, kind: &str, category: &str) -> Result<bool> {
        self.db.query_row(
            "SELECT complete AND updated >= unixepoch()-CASE WHEN kind='live' THEN 21600 ELSE 604800 END FROM sync_state WHERE account=?1 AND kind=?2 AND category=?3",
            params![account, kind, category], |row| row.get(0),
        ).optional().map(|value| value.unwrap_or(false))
    }
    pub fn merge_category(
        &mut self,
        account: &str,
        kind: &str,
        category: &str,
        items: &[Item],
        complete: bool,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        Self::merge_category_tx(&tx, account, kind, category, items, complete)?;
        tx.commit()
    }
    fn merge_category_tx(
        tx: &rusqlite::Transaction<'_>,
        account: &str,
        kind: &str,
        category: &str,
        items: &[Item],
        complete: bool,
    ) -> Result<()> {
        if complete {
            tx.execute(
                "DELETE FROM catalog_order WHERE account=?1 AND kind=?2 AND category=?3",
                params![account, kind, category],
            )?;
            tx.execute(
                "DELETE FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
                params![account, kind, category],
            )?;
        }
        {
            let mut upsert = tx.prepare(UPSERT_MEDIA)?;
            let mut membership =
                tx.prepare("INSERT OR IGNORE INTO membership VALUES(?1,?2,?3,?4)")?;
            for (rank, i) in items.iter().enumerate() {
                if i.kind != kind {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                upsert.execute(params![
                    account, i.kind, i.id, i.parent, i.title, i.raw, i.added
                ])?;
                membership.execute(params![account, kind, i.id, category])?;
                if complete {
                    tx.execute(
                        "INSERT OR IGNORE INTO catalog_order VALUES(?1,?2,?3,?4,?5)",
                        params![account, kind, category, i.id, rank as i64],
                    )?;
                }
            }
        }
        tx.execute("INSERT INTO sync_state VALUES(?1,?2,?3,?4,unixepoch()) ON CONFLICT(account,kind,category) DO UPDATE SET complete=excluded.complete,updated=excluded.updated",params![account,kind,category,complete])?;
        if kind == "live" {
            parental::purge_adult_live_history(tx, Some(account))?;
        }
        Ok(())
    }
    pub fn load_catalog_scan(
        &self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
    ) -> Result<Option<(String, Vec<String>)>> {
        let checkpoint=self.db.query_row("SELECT checkpoint FROM catalog_scan WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4 AND updated>=unixepoch()-604800",
            params![account,scope,kind,category],|r|r.get::<_,String>(0)).optional()?;
        let Some(checkpoint) = checkpoint else {
            return Ok(None);
        };
        let mut stmt=self.db.prepare_cached("SELECT raw FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4 ORDER BY rank,id")?;
        let rows = stmt
            .query_map(params![account, scope, kind, category], |r| r.get(0))?
            .collect::<Result<Vec<String>>>()?;
        Ok(Some((checkpoint, rows)))
    }
    pub fn load_catalog_scan_state(
        &self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
    ) -> Result<Option<(String, std::collections::HashMap<String, [u8; 32]>, usize)>> {
        use sha2::{Digest, Sha256};
        let checkpoint=self.db.query_row("SELECT checkpoint FROM catalog_scan WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4 AND updated>=unixepoch()-604800",
            params![account,scope,kind,category],|r|r.get::<_,String>(0)).optional()?;
        let Some(checkpoint) = checkpoint else {
            return Ok(None);
        };
        let mut stmt=self.db.prepare_cached("SELECT id,raw FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4")?;
        let mut rows = stmt.query(params![account, scope, kind, category])?;
        let mut seen = std::collections::HashMap::new();
        let mut bytes = 0usize;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let raw = row.get_ref(1)?.as_str()?;
            bytes = bytes.saturating_add(raw.len());
            if seen.len() >= 250_000 || bytes > 256 * 1024 * 1024 || id.len() > 512 {
                return Ok(None);
            }
            seen.insert(id, Sha256::digest(raw.as_bytes()).into());
        }
        Ok(Some((checkpoint, seen, bytes)))
    }
    pub fn discard_catalog_scan(
        &mut self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",params![account,scope,kind,category])?;
        tx.execute(
            "DELETE FROM catalog_scan WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",
            params![account, scope, kind, category],
        )?;
        tx.commit()
    }
    /// Save a page and its continuation together. A warm snapshot is never partially overwritten.
    pub fn save_catalog_scan_page(
        &mut self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
        checkpoint: &str,
        items: &[Item],
    ) -> Result<bool> {
        let tx = self.db.transaction()?;
        let warm: bool = tx
            .query_row(
                "SELECT complete FROM sync_state WHERE account=?1 AND kind=?2 AND category=?3",
                params![account, kind, category],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false);
        tx.execute("INSERT INTO catalog_scan VALUES(?1,?2,?3,?4,?5,unixepoch()) ON CONFLICT(account,scope,kind,category) DO UPDATE SET checkpoint=excluded.checkpoint,updated=excluded.updated",
            params![account,scope,kind,category,checkpoint])?;
        let start:i64=tx.query_row("SELECT COALESCE(MAX(rank)+1,0) FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",
            params![account,scope,kind,category],|r|r.get(0))?;
        for (i, item) in items.iter().enumerate() {
            if item.kind != kind {
                return Err(rusqlite::Error::InvalidQuery);
            }
            tx.execute(
                "INSERT OR IGNORE INTO catalog_scan_rows VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    account,
                    scope,
                    kind,
                    category,
                    item.id,
                    start + i as i64,
                    item.raw
                ],
            )?;
            if !warm && kind != "live" {
                tx.execute("INSERT OR IGNORE INTO media(account,kind,id,parent,title,raw,added) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![account,kind,item.id,item.parent,item.title,item.raw,item.added])?;
                tx.execute(
                    "INSERT OR IGNORE INTO membership VALUES(?1,?2,?3,?4)",
                    params![account, kind, item.id, category],
                )?;
            }
        }
        if !warm && kind != "live" {
            tx.execute("INSERT INTO sync_state VALUES(?1,?2,?3,0,unixepoch()) ON CONFLICT(account,kind,category) DO UPDATE SET updated=excluded.updated",
                params![account,kind,category])?;
        }
        tx.commit()?;
        Ok(!warm && kind != "live" && !items.is_empty())
    }
    pub fn catalog_has_overlaps(
        &self,
        account: &str,
        kind: &str,
        category: &str,
        items: &[Item],
    ) -> Result<bool> {
        let ids = serde_json::to_string(&items.iter().map(|i| &i.id).collect::<Vec<_>>())
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM json_each(?4) j JOIN membership m
            ON m.account=?1 AND m.kind=?2 AND m.id=j.value WHERE m.category<>?3)",
            params![account, kind, category, ids],
            |r| r.get(0),
        )
    }
    /// Append the validated terminal page, then reconcile in a single write
    /// transaction. Decode one staged observation at a time instead of
    /// materializing the entire category in the server process.
    pub fn finish_staged_catalog_scan(
        &mut self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
        last: &[Item],
        decode: impl Fn(&str) -> Option<Item>,
    ) -> Result<(usize, bool)> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO catalog_scan VALUES(?1,?2,?3,?4,'',unixepoch())",
            params![account, scope, kind, category],
        )?;
        let start:i64=tx.query_row("SELECT COALESCE(MAX(rank)+1,0) FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",
            params![account,scope,kind,category],|r|r.get(0))?;
        for (i, item) in last.iter().enumerate() {
            if item.kind != kind {
                return Err(rusqlite::Error::InvalidQuery);
            }
            tx.execute(
                "INSERT OR IGNORE INTO catalog_scan_rows VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    account,
                    scope,
                    kind,
                    category,
                    item.id,
                    start + i as i64,
                    item.raw
                ],
            )?;
        }
        let overlap=tx.query_row("SELECT EXISTS(SELECT 1 FROM catalog_scan_rows s JOIN membership m
            ON m.account=s.account AND m.kind=s.kind AND m.id=s.id WHERE s.account=?1 AND s.scope=?2 AND s.kind=?3 AND s.category=?4 AND m.category<>?4)",
            params![account,scope,kind,category],|r|r.get::<_,bool>(0))?;
        tx.execute(
            "DELETE FROM catalog_order WHERE account=?1 AND kind=?2 AND category=?3",
            params![account, kind, category],
        )?;
        tx.execute(
            "DELETE FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
            params![account, kind, category],
        )?;
        let count = {
            let mut stmt=tx.prepare_cached("SELECT id,raw FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4 ORDER BY rank,id")?;
            let mut rows = stmt.query(params![account, scope, kind, category])?;
            let mut upsert = tx.prepare_cached(UPSERT_MEDIA)?;
            let mut membership = tx.prepare_cached("INSERT INTO membership VALUES(?1,?2,?3,?4)")?;
            let mut order =
                tx.prepare_cached("INSERT INTO catalog_order VALUES(?1,?2,?3,?4,?5)")?;
            let mut rank = 0usize;
            while let Some(row) = rows.next()? {
                let id = row.get_ref(0)?.as_str()?;
                let raw = row.get_ref(1)?.as_str()?;
                let item = decode(raw)
                    .filter(|i| i.kind == kind && i.id == id)
                    .ok_or(rusqlite::Error::InvalidQuery)?;
                upsert.execute(params![
                    account,
                    kind,
                    item.id,
                    item.parent,
                    item.title,
                    item.raw,
                    item.added
                ])?;
                membership.execute(params![account, kind, id, category])?;
                order.execute(params![account, kind, category, id, rank as i64])?;
                rank += 1;
            }
            rank
        };
        tx.execute("INSERT INTO sync_state VALUES(?1,?2,?3,1,unixepoch()) ON CONFLICT(account,kind,category) DO UPDATE SET complete=1,updated=excluded.updated",params![account,kind,category])?;
        tx.execute("DELETE FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",params![account,scope,kind,category])?;
        tx.execute(
            "DELETE FROM catalog_scan WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",
            params![account, scope, kind, category],
        )?;
        tx.commit()?;
        Ok((count, overlap))
    }
    pub fn finish_catalog_scan(
        &mut self,
        account: &str,
        scope: &str,
        kind: &str,
        category: &str,
        items: &[Item],
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        Self::merge_category_tx(&tx, account, kind, category, items, true)?;
        tx.execute("DELETE FROM catalog_scan_rows WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",params![account,scope,kind,category])?;
        tx.execute(
            "DELETE FROM catalog_scan WHERE account=?1 AND scope=?2 AND kind=?3 AND category=?4",
            params![account, scope, kind, category],
        )?;
        tx.commit()
    }
    pub fn exclude(&self, profile: i64, kind: &str, category: &str, hide: bool) -> Result<()> {
        set_exclusion(&self.db, profile, kind, category, hide)
    }
    pub fn set_exclusions(
        &mut self,
        profile: i64,
        kind: &str,
        changes: &[(String, bool)],
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        for (id, hidden) in changes {
            set_exclusion(&tx, profile, kind, id, *hidden)?;
        }
        tx.commit()
    }
    pub fn favorite(&self, profile: i64, kind: &str, id: &str, value: bool) -> Result<()> {
        if value {
            self.db.execute(
                "INSERT OR IGNORE INTO favorites VALUES(?1,?2,?3)",
                params![profile, kind, id],
            )?;
        } else {
            self.db.execute(
                "DELETE FROM favorites WHERE profile=?1 AND kind=?2 AND id=?3",
                params![profile, kind, id],
            )?;
        }
        Ok(())
    }
    pub fn progress(
        &self,
        profile: i64,
        kind: &str,
        id: &str,
        position: i64,
        duration: i64,
        finished: bool,
    ) -> Result<()> {
        let position = position.max(0);
        let duration = duration.max(0);
        let watched = finished || (duration > 0 && position as f64 / duration as f64 >= 0.9);
        self.db.execute("INSERT INTO watch VALUES(?1,?2,?3,?4,?5,?6,unixepoch()) ON CONFLICT(profile,kind,id) DO UPDATE SET position=excluded.position,duration=excluded.duration,watched=MAX(watch.watched,excluded.watched),last_played=excluded.last_played",params![profile,kind,id,position,duration,watched])?;
        Ok(())
    }
    pub fn mark(&self, profile: i64, kind: &str, id: &str, watched: bool) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM watch_delivery WHERE profile=?1 AND kind=?2 AND id=?3",
            params![profile, kind, id],
        )?;
        tx.execute("INSERT INTO watch(profile,kind,id,position,duration,watched) VALUES(?1,?2,?3,0,0,?4) ON CONFLICT(profile,kind,id) DO UPDATE SET watched=excluded.watched,position=CASE WHEN excluded.watched=0 THEN 0 ELSE watch.position END",params![profile,kind,id,watched])?;
        tx.commit()?;
        Ok(())
    }
    pub fn watch_state(&self, profile: i64, kind: &str, id: &str) -> Result<Option<(i64, bool)>> {
        self.db
            .query_row(
                "SELECT position, watched FROM watch WHERE profile=?1 AND kind=?2 AND id=?3",
                params![profile, kind, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
    }
    pub fn collection(&self, profile: i64, name: &str) -> Result<i64> {
        self.db.execute(
            "INSERT OR IGNORE INTO collections(profile,name) VALUES(?1,?2)",
            params![profile, name],
        )?;
        self.db.query_row(
            "SELECT id FROM collections WHERE profile=?1 AND name=?2",
            params![profile, name],
            |r| r.get(0),
        )
    }
    pub fn collect(&self, collection: i64, kind: &str, id: &str, add: bool) -> Result<()> {
        if add {
            self.db.execute("INSERT OR IGNORE INTO collection_items(collection,kind,id,rank) VALUES(?1,?2,?3,COALESCE((SELECT MAX(rank)+1 FROM collection_items WHERE collection=?1),0))",params![collection,kind,id])?;
        } else {
            self.db.execute(
                "DELETE FROM collection_items WHERE collection=?1 AND kind=?2 AND id=?3",
                params![collection, kind, id],
            )?;
        }
        Ok(())
    }
    pub fn query(
        &self,
        profile: i64,
        kind: &str,
        category: Option<&str>,
        filter: &str,
        sort: Sort,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Entry>> {
        self.query_filtered(profile, kind, category, filter, sort, limit, offset, false)
    }
    /// Query the active profile's local and portal favorites for one kind.
    pub fn query_favorites(
        &self,
        profile: i64,
        kind: &str,
        filter: &str,
        sort: Sort,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Entry>> {
        self.query_filtered(profile, kind, None, filter, sort, limit, offset, true)
    }
    fn query_filtered(
        &self,
        profile: i64,
        kind: &str,
        category: Option<&str>,
        filter: &str,
        sort: Sort,
        limit: u32,
        offset: u32,
        favorites_only: bool,
    ) -> Result<Vec<Entry>> {
        let order=match sort{Sort::Name=>"m.title COLLATE NOCASE",Sort::NameDescending=>"m.title COLLATE NOCASE DESC",Sort::Added=>"COALESCE(m.added,m.first_seen) DESC",Sort::Watched=>"w.last_played DESC",Sort::Provider=>"COALESCE((SELECT MIN(o.rank) FROM catalog_order o WHERE o.account=m.account AND o.kind=m.kind AND o.id=m.id AND (?3 IS NULL OR o.category=?3) AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=o.kind AND x.category=o.category)),9223372036854775807)"};
        let portal_favorite = portal_favorite_sql();
        let favorite_visibility = if favorites_only {
            format!("OR ({})", uncategorized_portal_favorite_sql())
        } else {
            String::new()
        };
        let (source, visibility) = if category.is_some() {
            (
                "profiles p JOIN membership c ON c.account=p.account AND c.kind=?2 AND c.category=?3
                 JOIN media m ON m.account=c.account AND m.kind=c.kind AND m.id=c.id",
                "NOT EXISTS(SELECT 1 FROM exclusions e WHERE e.profile=p.id AND e.kind=c.kind AND e.category=c.category)",
            )
        } else {
            // Legacy caches can contain the provider's wildcard category. Its membership cannot
            // establish visibility because that would bypass a profile's category exclusions.
            (
                "profiles p JOIN media m ON m.account=p.account AND m.kind=?2",
                "EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id
                 AND c.category!='*' AND NOT EXISTS(SELECT 1 FROM exclusions e
                  WHERE e.profile=p.id AND e.kind=c.kind AND e.category=c.category))",
            )
        };
        let favorite_join = self.favorite_join("p.id", "m.account", "m.kind", "m.id");
        let watched = series_watched_sql("p.id");
        let favorite_filter = if favorites_only {
            format!("AND (f.id IS NOT NULL OR {portal_favorite})")
        } else {
            String::new()
        };
        let adult = self.adult_item_visible_sql();
        let sql = format!(
            "SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{watched},COALESCE(w.position,0),{portal_favorite}
             FROM {source}
             {favorite_join}
             LEFT JOIN watch w ON w.profile=p.id AND w.kind=m.kind AND w.id=m.id
             WHERE p.id=?1 AND instr(lower(m.title),lower(?4))>0 AND ({visibility} {favorite_visibility}) {favorite_filter} AND {adult}
             ORDER BY (f.id IS NOT NULL) DESC,{order},m.id LIMIT ?5 OFFSET ?6"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map(
            params![profile, kind, category, filter, limit, offset],
            |r| {
                Ok(Entry {
                    channel_number: None,
                    item: Item {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        parent: r.get(2)?,
                        title: r.get(3)?,
                        raw: r.get(4)?,
                        added: r.get(5)?,
                    },
                    favorite: r.get(6)?,
                    portal_favorite: r.get(9)?,
                    watched: r.get(7)?,
                    position: r.get(8)?,
                })
            },
        )?;
        rows.collect()
    }
    /// Browse ordered IDs first, then hydrate only the requested page. In
    /// particular, do not calculate series watch completion for the full catalog.
    fn server_catalog_sql(
        &self,
        kind: &str,
        category: Option<&str>,
        order: BrowseOrder,
        pin_favorites: bool,
        compact: bool,
    ) -> Result<String> {
        let sort = order.fallback;
        let (played, join, recency) = order.recency(Some(kind), "?4")?;
        let visible_membership = visible_membership("?4");
        let category_match = if category.is_some() {
            "AND c.category=?3"
        } else {
            ""
        };
        let channel_constraint = if sort.is_channel_number() {
            if kind != "live" {
                return Err(rusqlite::Error::InvalidQuery);
            }
            "AND m.kind='live'"
        } else {
            ""
        };
        let adult = self.adult_item_visible_sql();
        let adult_category = if category.is_some() {
            self.adult_membership_visible_sql("c")
        } else {
            "1".into()
        };
        let visible=format!("EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account
            AND c.kind=m.kind AND c.id=m.id AND {visible_membership} {category_match} AND {adult_category})");
        let matches=format!("m.account=?1 AND m.kind=?2 {channel_constraint} AND (?5='' OR instr(lower(m.title),lower(?5))>0) AND {visible} AND {adult}");
        // Keep favorites-first ordering without sorting every title in All Movies.
        // For a narrow category start at its membership index instead.
        let regular_source = if category.is_some() {
            "membership mc INDEXED BY membership_category CROSS JOIN media m ON m.account=mc.account AND m.kind=mc.kind AND m.id=mc.id".to_owned()
        } else {
            format!("media m INDEXED BY {}", sort.index())
        };
        let category_constraint = if category.is_some() {
            "AND mc.account=?1 AND mc.kind=?2 AND mc.category=?3"
        } else {
            "AND ?3 IS ?3"
        };
        let number = if sort.is_channel_number() {
            CHANNEL_NUMBER
        } else {
            "NULL"
        };
        let missing = format!("({number}) IS NULL");
        let media_order = sort.order("m.", BROWSE_UPDATED, number, &missing);
        let page_order = sort.order("", "updated", "channel_number", "number_missing");
        let outer_order = sort.order(
            "m.",
            BROWSE_UPDATED,
            "page.channel_number",
            "page.number_missing",
        );
        let recent = if order.recent { "last_play DESC," } else { "" };
        let (prefix, page_source, priority_order, exclude_favorites) = if pin_favorites {
            (format!("preferred AS MATERIALIZED (
                SELECT {recency} AS last_play,m.id,m.title,{BROWSE_UPDATED} AS updated,{number} AS channel_number,{missing} AS number_missing,1 AS priority FROM favorites f
                CROSS JOIN media m ON m.account=?1 AND m.kind=f.kind AND m.id=f.id
                {join} WHERE f.profile=?4 AND f.kind=?2 AND {matches}
                ORDER BY {recent}{media_order} LIMIT (?6+?7)),"),
             "SELECT * FROM preferred UNION ALL SELECT * FROM regular", "priority DESC,",
             "AND NOT EXISTS(SELECT 1 FROM favorites f WHERE f.profile=?4 AND f.kind=m.kind AND f.id=m.id)")
        } else {
            (String::new(), "SELECT * FROM regular", "", "")
        };
        let outer_priority = if pin_favorites {
            "page.priority DESC,"
        } else {
            ""
        };
        let projection = if compact {
            format!(
                "SELECT m.id,m.title,CASE WHEN m.kind='live' THEN {CHANNEL_NUMBER} END
                FROM page CROSS JOIN media m ON m.account=?1 AND m.kind=?2 AND m.id=page.id"
            )
        } else {
            format!("SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{},COALESCE(w.position,0),
                CASE WHEN m.kind='live' THEN {CHANNEL_NUMBER} END
                FROM page CROSS JOIN media m ON m.account=?1 AND m.kind=?2 AND m.id=page.id
                LEFT JOIN favorites f ON f.profile=?4 AND f.kind=m.kind AND f.id=m.id
                LEFT JOIN watch w ON w.profile=?4 AND w.kind=m.kind AND w.id=m.id",series_watched_sql("?4"))
        };
        Ok(format!("WITH {played}{prefix}
          regular AS MATERIALIZED (
            SELECT {recency} AS last_play,m.id,m.title,{BROWSE_UPDATED} AS updated,{number} AS channel_number,{missing} AS number_missing,0 AS priority FROM {regular_source} {join}
            WHERE {matches} {category_constraint} {exclude_favorites}
            ORDER BY {recent}{media_order} LIMIT (?6+?7)),
          page AS MATERIALIZED (
            {page_source} ORDER BY {priority_order}{recent}{page_order} LIMIT ?6 OFFSET ?7)
            {projection}
            ORDER BY {outer_priority}{recent}{outer_order}"))
    }

    pub fn server_catalog(
        &self,
        profile: i64,
        kind: &str,
        category: Option<&str>,
        filter: &str,
        limit: u32,
        offset: u32,
        order: impl Into<BrowseOrder>,
        pin_favorites: bool,
    ) -> Result<Vec<Entry>> {
        let account = self.profile_account(profile)?;
        let sql = self.server_catalog_sql(kind, category, order.into(), pin_favorites, false)?;
        let mut stmt = self.db.prepare_cached(&sql)?;
        let rows = stmt.query_map(
            params![account, kind, category, profile, filter, limit, offset],
            |r| {
                Ok(Entry {
                    item: Item {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        parent: r.get(2)?,
                        title: r.get(3)?,
                        raw: r.get(4)?,
                        added: r.get(5)?,
                    },
                    favorite: r.get(6)?,
                    watched: r.get(7)?,
                    position: r.get(8)?,
                    portal_favorite: false,
                    channel_number: r.get(9)?,
                })
            },
        )?;
        rows.collect()
    }

    /// Read a catch-up page without materializing rich rows for the full live catalog.
    pub fn server_catchup_window(
        &self,
        profile: i64,
        scope: &str,
        offset: usize,
        limit: usize,
        anchor: Option<&str>,
        options: CatchupOptions<'_>,
    ) -> Result<(Vec<Entry>, usize, String, usize, Option<usize>)> {
        let before: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let tx = self.db.unchecked_transaction()?;
        let data_version: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let filter = options.query.trim().to_lowercase();
        let key = serde_json::json!([
            profile,
            scope,
            self.adult_locked,
            filter,
            format!("{:?}", options.order.fallback),
            options.order.recent,
            options.pin_favorites
        ])
        .to_string();
        let cached = self.catchup_projections.as_ref().and_then(|cache| {
            let mut cache = cache.borrow_mut();
            cache.retain(|(version, _, _)| *version == data_version);
            if before == data_version {
                cache
                    .iter()
                    .find(|(_, cached_key, _)| cached_key == &key)
                    .map(|(_, _, rows)| rows.clone())
            } else {
                None
            }
        });
        let was_cached = cached.is_some();
        let adult = self.adult_item_visible_sql();
        let membership = visible_membership("p.id");
        let projection = if let Some(hit) = cached {
            hit
        } else {
            // Match the provider's flag semantics; absent/null flags are false.
            // Duration is parsed as an unsigned integer rather than SQLite's
            // permissive CAST (which would accept e.g. "3days").
            let (played, join, recency) = options.order.recency(Some("live"), "?1")?;
            let prefix = if played.is_empty() {
                String::new()
            } else {
                format!("WITH {}", played.trim_end_matches(','))
            };
            let pin = if options.pin_favorites {
                "(f.id IS NOT NULL) DESC,"
            } else {
                ""
            };
            let recent = if options.order.recent {
                format!("{recency} DESC,")
            } else {
                String::new()
            };
            let order = options.order.fallback.order(
                "m.",
                "m.added",
                CHANNEL_NUMBER,
                &format!("({CHANNEL_NUMBER}) IS NULL"),
            );
            let sql=format!("{prefix} SELECT m.rowid,m.id,m.title,
                CASE WHEN json_valid(m.raw) THEN COALESCE(
                    lower(CAST(json_extract(m.raw,'$.archive') AS TEXT)) IN ('1','true') OR
                    lower(CAST(json_extract(m.raw,'$.enable_tv_archive') AS TEXT)) IN ('1','true') OR
                    lower(CAST(json_extract(m.raw,'$.tv_archive') AS TEXT)) IN ('1','true') OR
                    lower(CAST(json_extract(m.raw,'$.has_archive') AS TEXT)) IN ('1','true'),0) ELSE 0 END,
                CASE WHEN json_valid(m.raw) THEN
                    CASE WHEN json_type(m.raw,'$.tv_archive_duration') IN ('integer','text')
                    THEN CAST(json_extract(m.raw,'$.tv_archive_duration') AS TEXT) END END,
                (f.id IS NOT NULL),{CHANNEL_NUMBER}
                FROM profiles p JOIN media m ON m.account=p.account AND m.kind='live'
                LEFT JOIN favorites f ON f.profile=p.id AND f.kind=m.kind AND f.id=m.id
                {join}
                WHERE p.id=?1 AND {adult} AND EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account
                    AND c.kind=m.kind AND c.id=m.id AND {membership})
                AND NOT EXISTS(SELECT 1 FROM archive_availability a WHERE a.scope=?2 AND a.channel=m.id AND a.available=0)
                ORDER BY {pin}{recent}{order}");
            let mut stmt = tx.prepare_cached(&sql)?;
            let mut records = stmt.query(params![profile, scope])?;
            let mut rows = Vec::new();
            use sha2::{Digest, Sha256};
            let mut digest = Sha256::new();
            hash_field(&mut digest, key.as_bytes());
            while let Some(r) = records.next()? {
                let advertised: bool = r.get(3)?;
                let duration: Option<String> = r.get(4)?;
                if !advertised
                    && !duration
                        .as_deref()
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v > 0)
                {
                    continue;
                }
                let title: String = r.get(2)?;
                if !filter.is_empty() && !title.to_lowercase().contains(&filter) {
                    continue;
                }
                let row = CatchupRow {
                    rowid: r.get(0)?,
                    id: r.get(1)?,
                    title,
                    favorite: r.get(5)?,
                    channel_number: r.get(6)?,
                };
                hash_field(&mut digest, row.id.as_bytes());
                hash_field(&mut digest, row.title.as_bytes());
                digest.update([
                    u8::from(row.favorite),
                    u8::from(row.channel_number.is_some()),
                ]);
                digest.update(row.channel_number.unwrap_or(0).to_le_bytes());
                rows.push(row);
            }
            std::sync::Arc::new(CatchupProjection {
                rows,
                digest: format!("{:x}", digest.finalize()),
            })
        };
        let rows = &projection.rows;
        let anchor = anchor.and_then(|id| rows.iter().position(|r| r.id == id));
        let offset = anchor.map_or(offset, |i| i / limit.max(1) * limit.max(1));
        let total = rows.len();
        let mut entries = Vec::with_capacity(limit.min(total.saturating_sub(offset)));
        for r in rows.iter().skip(offset).take(limit) {
            let (parent, raw, added): (Option<String>, String, Option<i64>) = tx.query_row(
                "SELECT parent,raw,added FROM media WHERE rowid=?1",
                [r.rowid],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            entries.push(Entry {
                item: Item {
                    id: r.id.clone(),
                    kind: "live".into(),
                    parent,
                    title: r.title.clone(),
                    raw,
                    added,
                },
                favorite: r.favorite,
                watched: false,
                position: 0,
                portal_favorite: false,
                channel_number: r.channel_number,
            });
        }
        tx.commit()?;
        let after: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if before == data_version && data_version == after && !was_cached {
            if let Some(cache) = &self.catchup_projections {
                let mut cache = cache.borrow_mut();
                cache.push_back((data_version, key, projection.clone()));
                while cache.len() > 4 {
                    cache.pop_front();
                }
            }
        }
        Ok((entries, total, projection.digest.clone(), offset, anchor))
    }
    fn ordered_digest(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<(usize, String)> {
        use sha2::{Digest, Sha256};
        let mut stmt = self.db.prepare_cached(sql)?;
        let mut rows = stmt.query(parameters)?;
        let mut digest = Sha256::new();
        let mut total = 0;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let kind: String = row.get(1)?;
            let title: String = row.get(2)?;
            digest.update(serde_json::json!([kind, id, title]).to_string().as_bytes());
            digest.update(b"\n");
            total += 1;
        }
        Ok((total, format!("{:x}", digest.finalize())))
    }
    fn projected_window<T>(
        &self,
        profile: i64,
        key: String,
        project: impl FnOnce() -> Result<(usize, String)>,
        hydrate: impl FnOnce() -> Result<T>,
    ) -> Result<(T, usize, String)> {
        let before: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let tx = self.db.unchecked_transaction()?;
        let account = self.profile_account(profile)?;
        let key = serde_json::json!([account, profile, self.adult_locked, key]).to_string();
        let version: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let cached = self.window_digests.as_ref().and_then(|cache| {
            let cache = cache.borrow();
            cache
                .iter()
                .find(|(v, k, _, _)| *v == version && before == version && k == &key)
                .map(|(_, _, n, d)| (*n, d.clone()))
        });
        let (total, digest) = match cached {
            Some(hit) => hit,
            None => project()?,
        };
        let rows = hydrate()?;
        tx.commit()?;
        let after: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if before == version && version == after {
            if let Some(cache) = &self.window_digests {
                let mut cache = cache.borrow_mut();
                cache.retain(|(v, k, _, _)| *v == version && k != &key);
                cache.push_back((version, key.clone(), total, digest.clone()));
                while cache.len() > 16 {
                    cache.pop_front();
                }
            }
        }
        use sha2::{Digest, Sha256};
        Ok((
            rows,
            total,
            format!(
                "{:x}",
                Sha256::digest(serde_json::json!([key, digest]).to_string())
            ),
        ))
    }

    /// Random-access rich window for catalogs exceeding the client index budget.
    /// Hash the ordered compact projection without retaining a full title array.
    /// A read-only connection may reuse that digest within the same SQLite data
    /// version; the memory/writer path always computes it from the transaction.
    pub fn server_catalog_window(
        &self,
        profile: i64,
        kind: &str,
        category: Option<&str>,
        filter: &str,
        limit: u32,
        offset: u32,
        order: BrowseOrder,
        pin_favorites: bool,
    ) -> Result<(Vec<Entry>, usize, String)> {
        use sha2::{Digest, Sha256};
        let before: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let tx = self.db.unchecked_transaction()?;
        let account = self.profile_account(profile)?;
        let version: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let key = serde_json::json!([
            account,
            profile,
            kind,
            category,
            filter,
            format!("{order:?}"),
            pin_favorites,
            self.adult_locked
        ])
        .to_string();
        let cached = self.window_digests.as_ref().and_then(|cache| {
            let cache = cache.borrow();
            cache
                .iter()
                .find(|(v, k, _, _)| *v == version && version == before && k == &key)
                .map(|(_, _, n, d)| (*n, d.clone()))
        });
        let (total, digest) = if let Some(hit) = cached {
            hit
        } else {
            let sql = self.server_catalog_sql(kind, category, order, pin_favorites, true)?;
            let mut stmt = tx.prepare_cached(&sql)?;
            let mut rows = stmt.query(params![
                account,
                kind,
                category,
                profile,
                filter,
                u32::MAX,
                0
            ])?;
            let mut digest = Sha256::new();
            digest.update(key.as_bytes());
            let mut total = 0usize;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                let number: Option<i64> = row.get(2)?;
                digest.update(
                    serde_json::json!([id, title, number])
                        .to_string()
                        .as_bytes(),
                );
                digest.update(b"\n");
                total += 1;
            }
            (total, format!("{:x}", digest.finalize()))
        };
        let rows = self.server_catalog(
            profile,
            kind,
            category,
            filter,
            limit,
            offset,
            order,
            pin_favorites,
        )?;
        tx.commit()?;
        let after: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if before == version && version == after {
            if let Some(cache) = &self.window_digests {
                let mut cache = cache.borrow_mut();
                cache.retain(|(v, k, _, _)| *v == version && k != &key);
                cache.push_back((version, key, total, digest.clone()));
                while cache.len() > 16 {
                    cache.pop_front();
                }
            }
        }
        Ok((rows, total, digest))
    }

    /// Compact title projection and optional ordered hydration, in one read transaction.
    /// IDs must occur in the authorized title projection; callers cannot broaden its scope.
    pub fn server_catalog_snapshot(
        &self,
        profile: i64,
        kind: &str,
        category: Option<&str>,
        order: BrowseOrder,
        pin_favorites: bool,
        ids: Option<&[String]>,
    ) -> Result<Option<CatalogSnapshot>> {
        use sha2::{Digest, Sha256};
        let before: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let tx = self.db.unchecked_transaction()?;
        let account = self.profile_account(profile)?;
        let version: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let key = serde_json::json!([
            account,
            profile,
            kind,
            category,
            format!("{order:?}"),
            pin_favorites,
            self.adult_locked
        ])
        .to_string();
        let cached = self.compact_projections.as_ref().and_then(|cache| {
            let cache = cache.borrow();
            cache
                .iter()
                .find(|(v, k, _)| *v == version && version == before && k == &key)
                .map(|(_, _, p)| p.clone())
        });
        let projection = if let Some(hit) = cached {
            hit
        } else {
            let sql = self.server_catalog_sql(kind, category, order, pin_favorites, true)?;
            let mut stmt = tx.prepare_cached(&sql)?;
            let mut rows = stmt.query(params![
                account,
                kind,
                category,
                profile,
                "",
                CATALOG_INDEX_LIMIT + 1,
                0
            ])?;
            let mut titles = Vec::new();
            let mut allowed = HashSet::new();
            let mut digest = Sha256::new();
            let mut bytes = 0usize;
            let mut bounded = true;
            while let Some(row) = rows.next()? {
                let title = CatalogTitle {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    channel_number: row.get(2)?,
                };
                let encoded =
                    serde_json::json!([title.id, title.title, title.channel_number]).to_string();
                bytes = bytes.saturating_add(encoded.len() + 48);
                if titles.len() >= CATALOG_INDEX_LIMIT as usize || bytes > 2 * 1024 * 1024 {
                    bounded = false;
                    break;
                }
                digest.update(encoded.as_bytes());
                digest.update(b"\n");
                allowed.insert(title.id.clone());
                titles.push(title);
            }
            if !bounded {
                titles.clear();
                allowed.clear();
            }
            std::sync::Arc::new(CompactProjection {
                titles: std::sync::Arc::new(titles),
                allowed,
                digest: format!("{:x}", digest.finalize()),
                bounded,
            })
        };
        let bounded = projection.bounded;
        let complete = if let Some(category) = category {
            self.category_synced(&account, kind, category)?
        } else {
            let categories = self.cached_categories(profile, kind)?;
            let mut visible = categories.iter().filter(|c| !c.hidden).peekable();
            let mut complete = visible.peek().is_some();
            for c in visible {
                complete &= self.category_synced(&account, kind, &c.id)?;
            }
            complete
        };
        let mut rows = Vec::new();
        if let Some(ids) = ids {
            if !bounded {
                return Ok(None);
            }
            let mut seen = HashSet::new();
            if ids
                .iter()
                .any(|id| !projection.allowed.contains(id) || !seen.insert(id.as_str()))
            {
                return Ok(None);
            }
            let sql=format!("SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{},COALESCE(w.position,0),
                CASE WHEN m.kind='live' THEN {CHANNEL_NUMBER} END
                FROM json_each(?4) requested
                CROSS JOIN media m ON m.account=?1 AND m.kind=?2 AND m.id=requested.value
                LEFT JOIN favorites f ON f.profile=?3 AND f.kind=m.kind AND f.id=m.id
                LEFT JOIN watch w ON w.profile=?3 AND w.kind=m.kind AND w.id=m.id
                ORDER BY CAST(requested.key AS INTEGER)",series_watched_sql("?3"));
            let mut stmt = self.db.prepare_cached(&sql)?;
            rows = stmt
                .query_map(
                    params![account, kind, profile, serde_json::json!(ids).to_string()],
                    |r| {
                        Ok(Entry {
                            item: Item {
                                id: r.get(0)?,
                                kind: r.get(1)?,
                                parent: r.get(2)?,
                                title: r.get(3)?,
                                raw: r.get(4)?,
                                added: r.get(5)?,
                            },
                            favorite: r.get(6)?,
                            watched: r.get(7)?,
                            position: r.get(8)?,
                            portal_favorite: false,
                            channel_number: r.get(9)?,
                        })
                    },
                )?
                .collect::<Result<_>>()?;
        }
        tx.commit()?;
        let after: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if before == version && version == after {
            if let Some(cache) = &self.compact_projections {
                let mut cache = cache.borrow_mut();
                cache.retain(|(v, k, _)| *v == version && k != &key);
                cache.push_back((version, key, projection.clone()));
                while cache.len() > 4 {
                    cache.pop_front();
                }
            }
        }
        Ok(Some(CatalogSnapshot {
            titles: projection.titles.clone(),
            digest: projection.digest.clone(),
            rows,
            bounded,
            complete,
        }))
    }

    pub fn entry(&self, profile: i64, kind: &str, id: &str) -> Result<Option<Entry>> {
        let favorite_join = self.favorite_join("p.id", "m.account", "m.kind", "m.id");
        let watched = series_watched_sql("p.id");
        let portal_favorite = portal_favorite_sql();
        let uncategorized_favorite = if self.server_favorites {
            format!("({}) OR (f.id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*') AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=m.kind))",uncategorized_portal_favorite_sql())
        } else {
            uncategorized_portal_favorite_sql()
        };
        let adult = self.adult_item_visible_sql();
        self.db.query_row(
            &format!("SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{watched},COALESCE(w.position,0),{portal_favorite}
                FROM profiles p JOIN media m ON m.account=p.account AND m.kind=?2
                {favorite_join}
                LEFT JOIN watch w ON w.profile=p.id AND w.kind=m.kind AND w.id=m.id
                WHERE p.id=?1 AND m.id=?3 AND {adult} AND (EXISTS(
                    SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*'
                    AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.category)
                ) OR ({uncategorized_favorite})) LIMIT 1"),
            params![profile,kind,id],
            |r|Ok(Entry{channel_number:None,item:Item{id:r.get(0)?,kind:r.get(1)?,parent:r.get(2)?,title:r.get(3)?,raw:r.get(4)?,added:r.get(5)?},favorite:r.get(6)?,watched:r.get(7)?,position:r.get(8)?,portal_favorite:r.get(9)?}),
        ).optional()
    }
}

/// Keep the provisioned device identifier out of persisted account keys.
pub fn portal_account_key(endpoint: &str, mac: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("stalker:{:x}", Sha256::digest(format!("{endpoint}|{mac}")))
}

const UPSERT_MEDIA: &str = "INSERT INTO media(account,kind,id,parent,title,raw,added) VALUES(?1,?2,?3,?4,?5,?6,?7)
    ON CONFLICT(account,kind,id) DO UPDATE SET
    updated_at=CASE WHEN media.parent IS NOT excluded.parent OR media.title IS NOT excluded.title
        OR media.raw IS NOT excluded.raw OR (excluded.added IS NOT NULL AND media.added IS NOT excluded.added)
        THEN unixepoch() ELSE media.updated_at END,
    parent=excluded.parent,title=excluded.title,raw=excluded.raw,added=COALESCE(excluded.added,media.added)";

fn portal_favorite_sql() -> String {
    format!("m.kind IN ('live','movie','series') AND EXISTS(SELECT 1 FROM portal_favorites pf WHERE pf.account=m.account
        AND pf.scope=CASE WHEN m.kind='live' THEN 'live' ELSE 'vod' END
        AND pf.id=CASE WHEN m.kind='live' THEN m.id ELSE {SERIES_ID} END)")
}

fn uncategorized_portal_favorite_sql() -> String {
    let favorite = portal_favorite_sql();
    format!("{favorite}
        AND NOT EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*')
        AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=m.kind)")
}

pub(crate) const SERIES_ROW: &str = "(m.kind='series' OR (m.kind='movie' AND CASE WHEN json_valid(m.raw) THEN CAST(json_extract(m.raw,'$.is_series') AS TEXT)='1' ELSE 0 END))";
pub(crate) const SERIES_ID: &str = "COALESCE(CASE WHEN json_valid(m.raw) THEN COALESCE(
    NULLIF(NULLIF(CAST(json_extract(m.raw,'$.movie_id') AS TEXT),'0'),''),
    NULLIF(NULLIF(CAST(json_extract(m.raw,'$.video_id') AS TEXT),'0'),'')
    ) END,m.id)";
/// Derive the series badge from coverage and the episode-level watch state.
pub(crate) fn series_watched_sql(profile: &str) -> String {
    format!("CASE WHEN {SERIES_ROW} THEN
       EXISTS(SELECT 1 FROM series_coverage sc WHERE sc.account=m.account AND sc.series={SERIES_ID} AND sc.complete=1)
       AND EXISTS(SELECT 1 FROM episode_identity i WHERE i.account=m.account AND i.series={SERIES_ID})
       AND NOT EXISTS(SELECT 1 FROM episode_identity i LEFT JOIN watch ew ON ew.profile={profile} AND ew.kind='episode' AND ew.id=i.watch_id
           WHERE i.account=m.account AND i.series={SERIES_ID} AND COALESCE(ew.watched,0)=0)
       ELSE COALESCE(w.watched,0) END")
}

fn set_exclusion(
    db: &Connection,
    profile: i64,
    kind: &str,
    category: &str,
    hidden: bool,
) -> Result<()> {
    let sql = if hidden {
        "INSERT OR IGNORE INTO exclusions VALUES(?1,?2,?3)"
    } else {
        "DELETE FROM exclusions WHERE profile=?1 AND kind=?2 AND category=?3"
    };
    db.execute(sql, params![profile, kind, category])?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_catalog_index_and_literal_search_respect_scope() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("portal", "Default").unwrap();
        let other = db.profile("other", "Default").unwrap();
        db.category("portal", "movie", "a", "Movies").unwrap();
        db.category("portal", "movie", "b", "Hidden").unwrap();
        let item = |id: String, title: String| Item {
            id,
            kind: "movie".into(),
            parent: None,
            title,
            raw: "{}".into(),
            added: None,
        };
        let items = (0..6000)
            .map(|i| item(format!("{i:05}"), format!("Movie {i:05}")))
            .collect::<Vec<_>>();
        db.merge_category("portal", "movie", "a", &items, true)
            .unwrap();
        db.merge_category(
            "portal",
            "movie",
            "b",
            &[item("hidden".into(), "Movie 05999 hidden".into())],
            true,
        )
        .unwrap();
        db.exclude(p, "movie", "b", true).unwrap();
        let order = BrowseSort::Name.into();
        let index = db
            .server_catalog_snapshot(p, "movie", Some("a"), order, false, None)
            .unwrap()
            .unwrap();
        assert!(index.bounded && index.complete);
        assert_eq!(index.titles.len(), 6000);
        assert_eq!(index.titles.last().unwrap().id, "05999");
        let ids = vec!["05999".into(), "00000".into()];
        let batch = db
            .server_catalog_snapshot(p, "movie", Some("a"), order, false, Some(&ids))
            .unwrap()
            .unwrap();
        assert_eq!(
            batch
                .rows
                .iter()
                .map(|r| r.item.id.as_str())
                .collect::<Vec<_>>(),
            ["05999", "00000"]
        );
        assert!(db
            .server_catalog_snapshot(p, "movie", None, order, false, Some(&["hidden".into()]))
            .unwrap()
            .is_none());
        assert!(db
            .server_catalog_snapshot(other, "movie", None, order, false, Some(&ids))
            .unwrap()
            .is_none());
        assert!(db
            .server_catalog_snapshot(
                p,
                "movie",
                None,
                order,
                false,
                Some(&["00000".into(), "00000".into()])
            )
            .unwrap()
            .is_none());
        let found = db.search(p, "05999", 20, 0).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].item.id, "05999");
        db.cache_metadata(
            "portal",
            "movie",
            "00000",
            r#"{"description":"unique metadata"}"#,
        )
        .unwrap();
        assert_eq!(
            db.search(p, "unique metadata", 20, 0).unwrap()[0].item.id,
            "00000"
        );
        assert!(db.search(other, "Movie", 20, 0).unwrap().is_empty());
        assert!(db.search(p, "xyz \"OR\"", 20, 0).unwrap().is_empty());
    }

    #[test]
    fn cold_catalog_pages_publish_and_warm_pages_stage_until_finish() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("portal", "Default").unwrap();
        db.category("portal", "movie", "a", "Movies").unwrap();
        let item = |id: &str| Item {
            id: id.into(),
            kind: "movie".into(),
            parent: None,
            title: id.into(),
            raw: format!(r#"{{"id":"{id}"}}"#),
            added: None,
        };
        assert!(db
            .save_catalog_scan_page(
                "portal",
                "scope",
                "movie",
                "a",
                "checkpoint",
                &[item("first")]
            )
            .unwrap());
        assert!(!db.category_synced("portal", "movie", "a").unwrap());
        assert_eq!(
            db.load_catalog_scan("portal", "scope", "movie", "a")
                .unwrap()
                .unwrap()
                .0,
            "checkpoint"
        );
        let order = BrowseSort::Name.into();
        let cold = db
            .server_catalog_snapshot(p, "movie", Some("a"), order, false, None)
            .unwrap()
            .unwrap();
        assert_eq!(cold.titles.len(), 1);
        assert!(!cold.complete);
        db.finish_catalog_scan(
            "portal",
            "scope",
            "movie",
            "a",
            &[item("first"), item("second")],
        )
        .unwrap();
        assert!(db.category_synced("portal", "movie", "a").unwrap());
        assert!(db
            .load_catalog_scan("portal", "scope", "movie", "a")
            .unwrap()
            .is_none());
        assert!(!db
            .save_catalog_scan_page("portal", "scope", "movie", "a", "next", &[item("third")])
            .unwrap());
        let warm = db
            .server_catalog_snapshot(p, "movie", Some("a"), order, false, None)
            .unwrap()
            .unwrap();
        assert!(warm.complete);
        assert_eq!(
            warm.titles
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        db.finish_catalog_scan("portal", "scope", "movie", "a", &[item("third")])
            .unwrap();
        let done = db
            .server_catalog_snapshot(p, "movie", Some("a"), order, false, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            done.titles
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["third"]
        );
    }

    #[test]
    fn catalog_counts_deduplicate_memberships_and_respect_the_selected_profile() {
        let mut db = Library::memory().unwrap();
        let default = db.profile("portal", "Default").unwrap();
        let other = db.profile("portal", "Other").unwrap();
        db.category("portal", "live", "one", "One").unwrap();
        db.category("portal", "live", "two", "Two").unwrap();
        let item = |id: &str| Item {
            id: id.into(),
            kind: "live".into(),
            parent: None,
            title: id.into(),
            raw: "{}".into(),
            added: None,
        };
        db.merge_category(
            "portal",
            "live",
            "one",
            &[item("shared"), item("hidden")],
            true,
        )
        .unwrap();
        db.merge_category("portal", "live", "two", &[item("shared")], true)
            .unwrap();
        db.favorite(default, "live", "shared", true).unwrap();
        db.favorite(default, "live", "hidden", true).unwrap();
        db.exclude(default, "live", "one", true).unwrap();

        let counts = db.catalog_counts(default, "live").unwrap();
        assert_eq!((counts.all, counts.favorites), (1, 1));
        assert_eq!(counts.categories, [("two".into(), 1)].into());
        let counts = db.catalog_counts(other, "live").unwrap();
        assert_eq!((counts.all, counts.favorites), (2, 0));
        assert_eq!(
            counts.categories,
            [("one".into(), 2), ("two".into(), 1)].into()
        );
    }

    #[test]
    fn live_channel_numbers_sort_numerically_with_unknowns_last() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("portal", "Default").unwrap();
        db.category("portal", "live", "news", "News").unwrap();
        let items = [
            ("a", r#"{"number":"10"}"#),
            ("b", r#"{"number":2}"#),
            ("c", r#"{"number":"1"}"#),
            ("d", r#"{"number":"unknown"}"#),
            ("e", "{}"),
        ]
        .map(|(id, raw)| Item {
            id: id.into(),
            kind: "live".into(),
            parent: None,
            title: id.into(),
            raw: raw.into(),
            added: None,
        });
        db.merge_category("portal", "live", "news", &items, true)
            .unwrap();
        db.favorite(p, "live", "a", true).unwrap();
        let alphabetical = db
            .server_catalog(p, "live", None, "", 5, 0, BrowseSort::Name, false)
            .unwrap();
        assert_eq!(
            alphabetical
                .iter()
                .map(|row| row.channel_number)
                .collect::<Vec<_>>(),
            [Some(10), Some(2), Some(1), None, None]
        );
        for (sort, pin, expected) in [
            (BrowseSort::ChannelNumber, false, ["c", "b", "a", "d", "e"]),
            (BrowseSort::ChannelNumber, true, ["a", "c", "b", "d", "e"]),
            (
                BrowseSort::ChannelNumberDescending,
                false,
                ["a", "b", "c", "d", "e"],
            ),
            (
                BrowseSort::ChannelNumberDescending,
                true,
                ["a", "b", "c", "d", "e"],
            ),
        ] {
            for category in [None, Some("news")] {
                let mut ids = Vec::new();
                for offset in 0..5 {
                    let rows = db
                        .server_catalog(p, "live", category, "", 1, offset, sort, pin)
                        .unwrap();
                    ids.push(rows[0].item.id.clone());
                }
                assert_eq!(ids, expected);
            }
        }
        db.favorite(p, "live", "b", true).unwrap();
        let recent = BrowseOrder {
            recent: true,
            fallback: BrowseSort::ChannelNumberDescending,
        };
        for id in ["b", "e", "d"] {
            let session = db.begin_session(p, "live", id, id).unwrap();
            db.checkpoint_session(session, 0, 0, 5, false, true)
                .unwrap();
        }
        db.begin_session(p, "live", "a", "unplayed").unwrap();
        for (pin, expected) in [
            (true, ["b", "a", "d", "e", "c"]),
            (false, ["d", "e", "b", "a", "c"]),
        ] {
            for (offset, id) in expected.iter().enumerate() {
                assert_eq!(
                    &db.server_catalog(p, "live", Some("news"), "", 1, offset as u32, recent, pin)
                        .unwrap()[0]
                        .item
                        .id,
                    id
                );
            }
        }
        assert_eq!(
            db.server_favorite_entries_sorted(p, Some("live"), false, 1, 0, recent)
                .unwrap()[0]
                .item
                .id,
            "b"
        );
        assert_eq!(
            db.server_favorite_entries_sorted(
                p,
                Some("live"),
                false,
                1,
                0,
                BrowseSort::ChannelNumber
            )
            .unwrap()[0]
                .item
                .id,
            "b"
        );
        assert_eq!(
            db.server_favorite_entries_sorted(
                p,
                Some("live"),
                false,
                1,
                0,
                BrowseSort::ChannelNumberDescending
            )
            .unwrap()[0]
                .item
                .id,
            "a"
        );
    }

    #[test]
    fn server_browse_sort_and_pin_are_consistent_across_pages_and_profiles() {
        let mut db = Library::memory().unwrap();
        let a = db.profile("portal", "A").unwrap();
        let b = db.profile("portal", "B").unwrap();
        for kind in ["live", "movie", "series"] {
            db.category("portal", kind, "visible", "Visible").unwrap();
            db.category("portal", kind, "hidden", "Hidden").unwrap();
            let item = |id: &str, title: &str, added: i64| Item {
                id: id.into(),
                kind: kind.into(),
                parent: None,
                title: title.into(),
                raw: "{}".into(),
                added: Some(added),
            };
            let mut items = vec![
                item("a", "Alpha", 10),
                item("b", "Beta", 30),
                item("z", "Zulu", 20),
            ];
            db.merge_category("portal", kind, "visible", &items, true)
                .unwrap();
            db.merge_category("portal", kind, "hidden", &[item("h", "Aardvark", 40)], true)
                .unwrap();
            db.exclude(a, kind, "hidden", true).unwrap();
            db.favorite(a, kind, "z", true).unwrap();
            for (sort, pin, expected) in [
                (BrowseSort::Name, false, ["a", "b", "z"]),
                (BrowseSort::Name, true, ["z", "a", "b"]),
                (BrowseSort::NameDescending, false, ["z", "b", "a"]),
                (BrowseSort::Updated, false, ["b", "z", "a"]),
                (BrowseSort::Updated, true, ["z", "b", "a"]),
            ] {
                for category in [None, Some("visible")] {
                    let mut ids = Vec::new();
                    for offset in 0..3 {
                        let rows = db
                            .server_catalog(a, kind, category, "", 1, offset, sort, pin)
                            .unwrap();
                        assert_eq!(rows.len(), 1);
                        assert_eq!(rows[0].favorite, rows[0].item.id == "z");
                        ids.push(rows[0].item.id.clone());
                    }
                    assert_eq!(ids, expected);
                }
            }
            assert_eq!(
                db.server_catalog(b, kind, Some("visible"), "", 1, 0, BrowseSort::Name, true)
                    .unwrap()[0]
                    .item
                    .id,
                "a"
            );
            db.favorite(a, kind, "a", true).unwrap();
            assert_eq!(
                db.server_favorite_entries_sorted(
                    a,
                    Some(kind),
                    false,
                    1,
                    0,
                    BrowseSort::NameDescending
                )
                .unwrap()[0]
                    .item
                    .id,
                "z"
            );
            assert_eq!(
                db.server_favorite_entries_sorted(a, Some(kind), false, 1, 0, BrowseSort::Updated)
                    .unwrap()[0]
                    .item
                    .id,
                "z"
            );
            let asc = db
                .server_favorite_entries_with_updated(
                    a,
                    Some(kind),
                    false,
                    2,
                    0,
                    BrowseSort::UpdatedAscending,
                )
                .unwrap();
            assert_eq!(
                asc.iter()
                    .map(|(entry, _)| entry.item.id.as_str())
                    .collect::<Vec<_>>(),
                ["a", "z"]
            );
            assert!(asc[0].1.unwrap() <= asc[1].1.unwrap());
            if kind == "series" {
                db.db
                    .execute(
                        "INSERT INTO episode_identity VALUES('portal','a','1','2','episode-a')",
                        [],
                    )
                    .unwrap();
                let session = db
                    .begin_session(a, "episode", "episode-a", "Episode 2")
                    .unwrap();
                db.checkpoint_session(session, 5, 60, 5, false, true)
                    .unwrap();
                let recent = BrowseOrder {
                    recent: true,
                    fallback: BrowseSort::Updated,
                };
                let rows = db
                    .server_catalog(a, kind, None, "", 3, 0, recent, false)
                    .unwrap();
                assert_eq!(
                    rows.iter().map(|r| r.item.id.as_str()).collect::<Vec<_>>(),
                    ["a", "b", "z"]
                );
                assert_eq!(
                    db.server_catalog(b, kind, Some("visible"), "", 1, 0, recent, false)
                        .unwrap()[0]
                        .item
                        .id,
                    "b"
                );
            }
            // Refreshing identical records must not reorder them. A changed record does.
            db.merge_category("portal", kind, "visible", &items, true)
                .unwrap();
            assert_eq!(
                db.server_catalog(a, kind, None, "", 1, 0, BrowseSort::Updated, false)
                    .unwrap()[0]
                    .item
                    .id,
                "b"
            );
            items[0].title = "Alpha updated".into();
            db.merge_category("portal", kind, "visible", &items, true)
                .unwrap();
            assert_eq!(
                db.server_catalog(a, kind, None, "", 1, 0, BrowseSort::Updated, false)
                    .unwrap()[0]
                    .item
                    .id,
                "a"
            );
        }
    }

    #[test]
    fn category_visibility_stays_profile_scoped_and_catch_all_does_not_unhide_titles() {
        let mut library = Library::memory().unwrap();
        let a = library.profile("portal", "A").unwrap();
        let b = library.profile("portal", "B").unwrap();
        let names = || {
            vec![
                ("news".into(), "News".into()),
                ("sports".into(), "Sports".into()),
            ]
        };
        library
            .register_categories("portal", a, "live", names())
            .unwrap();
        library
            .category("portal", "live", "*", "All channels")
            .unwrap();
        let item = Item {
            id: "1".into(),
            kind: "live".into(),
            parent: None,
            title: "News channel".into(),
            raw: "{}".into(),
            added: None,
        };
        assert!(!library.category_synced("portal", "live", "news").unwrap());
        for id in ["news", "*"] {
            library
                .merge_category("portal", "live", id, std::slice::from_ref(&item), true)
                .unwrap();
        }
        assert!(library.category_synced("portal", "live", "news").unwrap());
        library
            .set_exclusions(a, "live", &[("news".into(), true)])
            .unwrap();
        assert!(
            library
                .register_categories("portal", a, "live", names())
                .unwrap()[0]
                .hidden
        );
        assert!(
            !library
                .register_categories("portal", b, "live", names())
                .unwrap()[0]
                .hidden
        );
        for category in [None, Some("news")] {
            assert!(library
                .query(a, "live", category, "", Sort::Name, 100, 0)
                .unwrap()
                .is_empty());
            assert_eq!(
                library
                    .query(b, "live", category, "", Sort::Name, 100, 0)
                    .unwrap()
                    .len(),
                1
            );
        }
        library
            .set_exclusions(a, "live", &[("news".into(), false)])
            .unwrap();
        assert_eq!(
            library
                .query(a, "live", None, "", Sort::Name, 100, 0)
                .unwrap()
                .len(),
            1
        );
        assert!(library.entry(a, "live", "1").unwrap().is_some());
        library
            .set_exclusions(a, "live", &[("news".into(), true)])
            .unwrap();
        assert!(library.entry(a, "live", "1").unwrap().is_none());
        assert!(library.entry(b, "live", "1").unwrap().is_some());
    }

    #[test]
    fn visibility_and_profiles() {
        let mut l = Library::memory().unwrap();
        let a = l.profile("account", "A").unwrap();
        let b = l.profile("account", "B").unwrap();
        for c in ["one", "two"] {
            l.category("account", "movie", c, c).unwrap();
        }
        let item = Item {
            id: "1".into(),
            kind: "movie".into(),
            parent: None,
            title: "Example".into(),
            raw: "{}".into(),
            added: None,
        };
        for c in ["one", "two"] {
            l.merge_category("account", "movie", c, std::slice::from_ref(&item), true)
                .unwrap();
        }
        l.exclude(a, "movie", "one", true).unwrap();
        l.favorite(a, "movie", "1", true).unwrap();
        l.progress(a, "movie", "1", 91, 100, false).unwrap();
        let q = |l: &Library, p| {
            l.query(p, "movie", None, "exa", Sort::Name, 100, 0)
                .unwrap()
        };
        assert_eq!(q(&l, a).len(), 1);
        assert!(q(&l, a)[0].watched);
        assert!(q(&l, a)[0].favorite);
        assert_eq!(
            l.query_favorites(a, "movie", "exa", Sort::Name, 100, 0)
                .unwrap()
                .len(),
            1
        );
        assert!(l
            .query_favorites(b, "movie", "exa", Sort::Name, 100, 0)
            .unwrap()
            .is_empty());
        assert!(!q(&l, b)[0].watched);
        assert!(!q(&l, b)[0].favorite);
        l.exclude(a, "movie", "two", true).unwrap();
        assert!(q(&l, a).is_empty());
        assert!(l
            .query_favorites(a, "movie", "", Sort::Name, 100, 0)
            .unwrap()
            .is_empty());
        l.merge_category("account", "movie", "two", &[], false)
            .unwrap();
        assert_eq!(q(&l, b).len(), 1);
    }

    #[test]
    fn catchup_window_orders_and_filters_the_eligible_projection() {
        let mut db = Library::memory().unwrap();
        let profile = db.profile("account", "Default").unwrap();
        db.category("account", "live", "news", "News").unwrap();
        let rows = [
            ("a", "News 10", Some(10)),
            ("b", "News 2", Some(2)),
            ("c", "Arts", None),
            ("d", "Kids 5", Some(5)),
        ]
        .map(|(id, title, number)| Item {
            id: id.into(),
            kind: "live".into(),
            parent: None,
            title: title.into(),
            raw: serde_json::json!({"archive":true,"number":number}).to_string(),
            added: None,
        });
        db.merge_category("account", "live", "news", &rows, true)
            .unwrap();
        for id in ["b", "c"] {
            db.favorite(profile, "live", id, true).unwrap();
        }
        for id in ["a", "d"] {
            let session = db.begin_session(profile, "live", id, id).unwrap();
            db.checkpoint_session(session, 0, 0, 5, false, true)
                .unwrap();
        }
        for (query, order, pin_favorites, expected) in [
            ("", BrowseSort::ChannelNumber.into(), true, "bcda"),
            (
                "",
                BrowseSort::ChannelNumberDescending.into(),
                false,
                "adbc",
            ),
            (
                "",
                BrowseOrder {
                    fallback: BrowseSort::ChannelNumber,
                    recent: true,
                },
                false,
                "dabc",
            ),
            (" NEWS ", BrowseSort::ChannelNumber.into(), true, "ba"),
        ] {
            let mut revision = None;
            for (rank, id) in expected.chars().enumerate() {
                let id = id.to_string();
                let (page, total, digest, offset, anchor) = db
                    .server_catchup_window(
                        profile,
                        "scope",
                        0,
                        1,
                        Some(&id),
                        CatchupOptions {
                            query,
                            order,
                            pin_favorites,
                        },
                    )
                    .unwrap();
                assert_eq!((total, offset, anchor), (expected.len(), rank, Some(rank)));
                assert_eq!(page[0].item.id, id);
                assert_eq!(revision.get_or_insert(digest.clone()), &digest);
            }
        }
        let (_, total, _, offset, anchor) = db
            .server_catchup_window(
                profile,
                "scope",
                1,
                1,
                Some("missing"),
                CatchupOptions::default(),
            )
            .unwrap();
        assert_eq!((total, offset, anchor), (4, 1, None));
    }

    #[test]
    fn catchup_window_filters_visibility_before_paging_and_hydrates_only_page() {
        let mut db = Library::memory().unwrap();
        let profile = db.profile("account", "Default").unwrap();
        db.category("account", "live", "news", "News").unwrap();
        db.category("account", "live", "adult", "Adult").unwrap();
        let rows = (1..=3)
            .map(|n| Item {
                id: n.to_string(),
                kind: "live".into(),
                parent: None,
                title: format!("Channel {n}"),
                raw: serde_json::json!({"archive":true,"number":n,"censored":n==2}).to_string(),
                added: None,
            })
            .collect::<Vec<_>>();
        db.merge_category("account", "live", "news", &rows, true)
            .unwrap();
        let excluded = Item {
            id: "hidden".into(),
            ..rows[0].clone()
        };
        db.merge_category("account", "live", "adult", &[excluded], true)
            .unwrap();
        db.exclude(profile, "live", "adult", true).unwrap();
        db.set_archive_availability("scope", "3", false).unwrap();
        let extra = [
            ("4", "{}"),
            ("5", r#"{"archive":false}"#),
            ("6", r#"{"tv_archive_duration":"3days"}"#),
            ("7", r#"{"archive":null}"#),
            ("8", r#"{"tv_archive_duration":"2"}"#),
            ("9", r#"{"archive":"TRUE"}"#),
        ];
        let mut all = rows.clone();
        all.extend(extra.into_iter().map(|(id, raw)| Item {
            id: id.into(),
            kind: "live".into(),
            parent: None,
            title: id.into(),
            raw: raw.into(),
            added: None,
        }));
        db.merge_category("account", "live", "news", &all, true)
            .unwrap();
        let locked = db
            .with_parental_lock(true, |db| {
                db.server_catchup_window(profile, "scope", 0, 1, None, CatchupOptions::default())
            })
            .unwrap();
        assert_eq!(locked.1, 3);
        assert_eq!(locked.0[0].item.id, "1");
        let unlocked = db
            .with_parental_lock(false, |db| {
                db.server_catchup_window(profile, "scope", 0, 1, None, CatchupOptions::default())
            })
            .unwrap();
        assert_eq!(unlocked.1, 4);
        let all = db
            .with_parental_lock(true, |db| {
                db.server_catchup_window(profile, "scope", 0, 10, None, CatchupOptions::default())
            })
            .unwrap();
        assert_eq!(
            all.0.iter().map(|r| r.item.id.as_str()).collect::<Vec<_>>(),
            vec!["1", "8", "9"]
        );
        db.category("account", "movie", "other", "Other").unwrap();
        let unchanged = db
            .with_parental_lock(true, |db| {
                db.server_catchup_window(profile, "scope", 0, 1, None, CatchupOptions::default())
            })
            .unwrap();
        assert_eq!(locked.2, unchanged.2);
        db.set_archive_availability("scope", "8", false).unwrap();
        let changed = db
            .with_parental_lock(true, |db| {
                db.server_catchup_window(profile, "scope", 0, 1, None, CatchupOptions::default())
            })
            .unwrap();
        assert_ne!(locked.2, changed.2);
        assert_eq!(unlocked.0.len(), 1);
    }
}

#[cfg(test)]
mod catalog_namespace_tests {
    use super::*;
    #[test]
    fn provider_profiles_preserve_identity_and_do_not_share_state() {
        let mut db = Library::open(":memory:").unwrap();
        let p = db.profile("logical", "Default").unwrap();
        let owner = db.establish_catalog_owner("logical", Some("a")).unwrap();
        assert_eq!(owner.as_deref(), Some("a"));
        let a = catalog_namespace("logical", "a", owner.as_deref());
        let b = catalog_namespace("logical", "b", owner.as_deref());
        assert_ne!(a, b);
        let pa = db.catalog_profile("logical", &a, p).unwrap();
        let pb = db.catalog_profile("logical", &b, p).unwrap();
        assert_eq!(pa, p);
        assert_ne!(pa, pb);
        assert_eq!(db.catalog_profile("logical", &b, p).unwrap(), pb);
        assert_eq!(db.profile_account(pb).unwrap(), b);
        assert_eq!(
            db.establish_catalog_owner("logical", Some("b")).unwrap(),
            owner
        );
        assert_eq!(db.establish_catalog_owner("ambiguous", None).unwrap(), None);
        assert_eq!(
            db.establish_catalog_owner("ambiguous", Some("a")).unwrap(),
            None
        );
    }
}
