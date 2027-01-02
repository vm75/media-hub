use super::*;

pub(super) fn migrate(db: &Connection) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > 35 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    if version == 0 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(include_str!("../schema.sql"))?;
        tx.execute_batch("
            CREATE TABLE IF NOT EXISTS series_episodes(
                account TEXT NOT NULL, series TEXT NOT NULL, season TEXT NOT NULL,
                id TEXT NOT NULL, title TEXT NOT NULL, season_order INTEGER NOT NULL,
                episode_order INTEGER NOT NULL, PRIMARY KEY(account,series,season,id));
            CREATE TABLE IF NOT EXISTS episode_identity(account TEXT NOT NULL, series TEXT NOT NULL, season TEXT NOT NULL, id TEXT NOT NULL, watch_id TEXT NOT NULL, PRIMARY KEY(account,series,season,id));
            CREATE TABLE IF NOT EXISTS series_coverage(
                account TEXT NOT NULL, series TEXT NOT NULL, complete INTEGER NOT NULL,
                PRIMARY KEY(account,series));
            CREATE INDEX IF NOT EXISTS watch_recent ON watch(profile,last_played);
            CREATE INDEX IF NOT EXISTS media_title ON media(account,kind,title);
            PRAGMA user_version=1;
        ")?;
        tx.commit()?;
    }
    if version < 2 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS catalog_order(account TEXT NOT NULL,kind TEXT NOT NULL,category TEXT NOT NULL,id TEXT NOT NULL,rank INTEGER NOT NULL,PRIMARY KEY(account,kind,category,id));
            CREATE TABLE IF NOT EXISTS series_nodes(account TEXT NOT NULL,series TEXT NOT NULL,season TEXT NOT NULL,id TEXT NOT NULL,title TEXT NOT NULL,number TEXT,rank INTEGER NOT NULL,PRIMARY KEY(account,series,season,id));
            CREATE TABLE IF NOT EXISTS series_scopes(account TEXT NOT NULL,series TEXT NOT NULL,season TEXT NOT NULL,PRIMARY KEY(account,series,season));
            CREATE TABLE IF NOT EXISTS metadata(account TEXT NOT NULL,kind TEXT NOT NULL,id TEXT NOT NULL,payload TEXT NOT NULL,updated INTEGER NOT NULL,PRIMARY KEY(account,kind,id));
            PRAGMA user_version=2;")?;
        tx.commit()?;
    }
    if version < 3 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE watch_sessions(id INTEGER PRIMARY KEY,profile INTEGER NOT NULL REFERENCES profiles(id),kind TEXT NOT NULL,media_id TEXT NOT NULL,title TEXT NOT NULL,started INTEGER NOT NULL DEFAULT(unixepoch()),ended INTEGER,position INTEGER NOT NULL DEFAULT 0,duration INTEGER NOT NULL DEFAULT 0,played INTEGER NOT NULL DEFAULT 0,finished INTEGER NOT NULL DEFAULT 0);
            CREATE INDEX watch_sessions_recent ON watch_sessions(profile,kind,started DESC);
            CREATE TABLE profile_preferences(profile INTEGER NOT NULL REFERENCES profiles(id),key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(profile,key));
            CREATE TABLE portal_favorites(account TEXT NOT NULL,id TEXT NOT NULL,PRIMARY KEY(account,id));
            ALTER TABLE collection_items ADD COLUMN rank INTEGER NOT NULL DEFAULT 0;
            INSERT OR IGNORE INTO series_episodes(account,series,season,id,title,season_order,episode_order)
                SELECT n.account,n.series,n.season,n.id,n.title,COALESCE(s.rank,0),n.rank FROM series_nodes n LEFT JOIN series_nodes s ON s.account=n.account AND s.series=n.series AND s.season='' AND s.id=n.season WHERE n.season!='';
            INSERT OR IGNORE INTO episode_identity(account,series,season,id,watch_id) SELECT account,series,season,id,json_array(series,season,id) FROM series_nodes WHERE season!='';
            PRAGMA user_version=3;")?;
        tx.commit()?;
    }
    if version < 4 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE epg_programs(account TEXT NOT NULL,channel TEXT NOT NULL,start INTEGER NOT NULL,end INTEGER NOT NULL,title TEXT NOT NULL,description TEXT NOT NULL,PRIMARY KEY(account,channel,start,end,title));
            CREATE TABLE epg_refresh(account TEXT NOT NULL,channel TEXT NOT NULL,fetched INTEGER NOT NULL,PRIMARY KEY(account,channel));
            PRAGMA user_version=4;")?;
        tx.commit()?;
    }
    if version < 5 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE transfers(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account TEXT NOT NULL,
            kind TEXT NOT NULL CHECK(kind IN ('movie','episode','live')),
            media_id TEXT NOT NULL,
            episode_number TEXT,
            title TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'queued' CHECK(state IN ('queued','running','stopping','complete','failed','canceled')),
            bytes INTEGER NOT NULL DEFAULT 0,
            error TEXT
        );
        CREATE UNIQUE INDEX transfer_vod ON transfers(account,kind,media_id) WHERE kind!='live';
        CREATE UNIQUE INDEX transfer_live ON transfers(account) WHERE kind='live' AND state IN ('queued','running','stopping');
        CREATE INDEX transfer_queue ON transfers(account,state,id);
        PRAGMA user_version=5;")?;
        tx.commit()?;
    }
    if version < 6 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "ALTER TABLE transfers ADD COLUMN filename TEXT;
            CREATE UNIQUE INDEX transfer_filename ON transfers(filename COLLATE NOCASE);
            PRAGMA user_version=6;",
        )?;
        tx.commit()?;
    }
    if version < 7 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "PRAGMA defer_foreign_keys=ON;
            PRAGMA secure_delete=ON;
            ALTER TABLE portal_favorites RENAME TO portal_favorites_live;
            CREATE TABLE portal_favorites(
                account TEXT NOT NULL, scope TEXT NOT NULL CHECK(scope IN ('live','vod')),
                id TEXT NOT NULL, PRIMARY KEY(account,scope,id));
            INSERT INTO portal_favorites SELECT account,'live',id FROM portal_favorites_live;
            DROP TABLE portal_favorites_live;",
        )?;
        migrate_portal_account_keys(&tx)?;
        // The previous provider did not verify all pages or classify the raw title rows.
        tx.execute_batch(
            "UPDATE sync_state SET complete=0;
            PRAGMA user_version=7;",
        )?;
        tx.commit()?;
    }
    if version < 8 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS client_profiles(
            client TEXT NOT NULL, base_profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
            profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
            PRIMARY KEY(client,base_profile,profile), UNIQUE(profile));
            CREATE TABLE IF NOT EXISTS server_favorites(account TEXT NOT NULL,kind TEXT NOT NULL,id TEXT NOT NULL,
            PRIMARY KEY(account,kind,id));
            INSERT OR IGNORE INTO server_favorites SELECT p.account,f.kind,f.id FROM favorites f JOIN profiles p ON p.id=f.profile;
            PRAGMA user_version=8;")?;
        tx.commit()?;
    }
    if version < 9 {
        let tx = db.unchecked_transaction()?;
        // Match the canonical provider video identity, even when catalog IDs differ.
        tx.execute_batch(&format!("CREATE INDEX IF NOT EXISTS media_provider_video ON media(account,kind,{});
            CREATE TABLE IF NOT EXISTS portal_favorite_refresh(account TEXT NOT NULL,scope TEXT NOT NULL,fetched INTEGER NOT NULL,PRIMARY KEY(account,scope));
            PRAGMA user_version=9;", SERIES_ID.replace("m.", "")))?;
        tx.commit()?;
    }
    if version < 10 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE INDEX IF NOT EXISTS media_browse_name ON media(account,kind,title COLLATE NOCASE,id);
            CREATE TABLE IF NOT EXISTS server_favorite_import(account TEXT NOT NULL,scope TEXT NOT NULL,PRIMARY KEY(account,scope));
            PRAGMA user_version=10;")?;
        tx.commit()?;
    }
    if version < 11 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("ALTER TABLE media ADD COLUMN updated_at INTEGER;
            CREATE INDEX media_browse_updated ON media(account,kind,COALESCE(updated_at,added,first_seen) DESC,id);
            PRAGMA user_version=11;")?;
        tx.commit()?;
    }
    if version < 12 {
        let tx = db.unchecked_transaction()?;
        let number = CHANNEL_NUMBER.replace("m.", "");
        tx.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS media_browse_channel_asc
            ON media(account,kind,({number}) IS NULL,{number},id) WHERE kind='live';
            CREATE INDEX IF NOT EXISTS media_browse_channel_desc
            ON media(account,kind,({number}) IS NULL,{number} DESC,id) WHERE kind='live';
            PRAGMA user_version=12;"
        ))?;
        tx.commit()?;
    }
    if version < 13 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS client_passwords(
            client TEXT PRIMARY KEY NOT NULL,
            binding BLOB NOT NULL CHECK(length(binding)=32),
            hash TEXT NOT NULL
        );
        PRAGMA user_version=13;",
        )?;
        tx.commit()?;
    }
    if version < 14 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS parental_pin(singleton INTEGER PRIMARY KEY CHECK(singleton=1),hash TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS adult_overrides(account TEXT NOT NULL,target TEXT NOT NULL CHECK(target IN ('category','channel')),
                id TEXT NOT NULL,protected INTEGER NOT NULL CHECK(protected IN(0,1)),PRIMARY KEY(account,target,id));
            PRAGMA user_version=14;")?;
        tx.commit()?;
    }
    if version < 15 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE INDEX episode_identity_by_watch ON episode_identity(account,watch_id);
            PRAGMA user_version=15;",
        )?;
        tx.commit()?;
    }
    if version < 16 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("ALTER TABLE transfers RENAME TO transfers_v15;
            CREATE TABLE transfers(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                account TEXT NOT NULL,
                kind TEXT NOT NULL CHECK(kind IN ('movie','episode','live','catchup')),
                media_id TEXT NOT NULL,
                episode_number TEXT,
                title TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'queued' CHECK(state IN ('queued','running','stopping','complete','failed','canceled')),
                bytes INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                filename TEXT,
                archive_channel_title TEXT,
                archive_start INTEGER
            );
            INSERT INTO transfers(id,account,kind,media_id,episode_number,title,state,bytes,error,filename)
                SELECT id,account,kind,media_id,episode_number,title,state,bytes,error,filename FROM transfers_v15;
            DELETE FROM sqlite_sequence WHERE name='transfers';
            UPDATE sqlite_sequence SET name='transfers' WHERE name='transfers_v15';
            DROP TABLE transfers_v15;
            CREATE UNIQUE INDEX transfer_vod ON transfers(account,kind,media_id) WHERE kind!='live';
            CREATE UNIQUE INDEX transfer_live ON transfers(account) WHERE kind='live' AND state IN ('queued','running','stopping');
            CREATE INDEX transfer_queue ON transfers(account,state,id);
            CREATE UNIQUE INDEX transfer_filename ON transfers(filename COLLATE NOCASE);
            PRAGMA user_version=16;")?;
        tx.commit()?;
    }
    if version < 17 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE client_sessions(
            digest BLOB PRIMARY KEY NOT NULL CHECK(length(digest)=32),
            client TEXT NOT NULL REFERENCES client_passwords(client) ON DELETE CASCADE
        );
        CREATE INDEX client_sessions_client ON client_sessions(client);
        PRAGMA user_version=17;",
        )?;
        tx.commit()?;
    }
    if version < 18 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "DROP TABLE IF EXISTS adult_overrides;
            PRAGMA user_version=18;",
        )?;
        tx.commit()?;
    }
    if version < 19 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS archive_availability(
            scope TEXT NOT NULL, channel TEXT NOT NULL, available INTEGER NOT NULL,
            PRIMARY KEY(scope,channel));
            CREATE TABLE IF NOT EXISTS archive_scan(scope TEXT PRIMARY KEY, day TEXT NOT NULL);
            PRAGMA user_version=19;",
        )?;
        tx.commit()?;
    }
    if version < 20 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS archive_guide_cache(
            scope TEXT NOT NULL, channel TEXT NOT NULL, day TEXT NOT NULL,
            fetched INTEGER NOT NULL, payload TEXT NOT NULL,
            PRIMARY KEY(scope,channel,day));
            CREATE INDEX IF NOT EXISTS archive_guide_fetched ON archive_guide_cache(fetched);
            PRAGMA user_version=20;",
        )?;
        tx.commit()?;
    }
    if version < 21 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS watch_delivery(
            profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,id TEXT NOT NULL,session INTEGER UNIQUE,receipt TEXT,
            eligible INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(profile,kind,id));
            PRAGMA user_version=21;",
        )?;
        tx.commit()?;
    }
    if version < 22 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(include_str!("remote-schema.sql"))?;
        tx.commit()?;
    }
    if version < 23 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(include_str!("remote-search-schema.sql"))?;
        tx.commit()?;
    }
    if version < 24 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("ALTER TABLE remote_devices ADD COLUMN last_profile INTEGER REFERENCES profiles(id) ON DELETE SET NULL;
            PRAGMA user_version=24;")?;
        tx.commit()?;
    }
    if version < 25 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS catalog_scan(
            account TEXT NOT NULL,scope TEXT NOT NULL,kind TEXT NOT NULL,category TEXT NOT NULL,
            checkpoint TEXT NOT NULL,updated INTEGER NOT NULL,
            PRIMARY KEY(account,scope,kind,category));
            CREATE TABLE IF NOT EXISTS catalog_scan_rows(
            account TEXT NOT NULL,scope TEXT NOT NULL,kind TEXT NOT NULL,category TEXT NOT NULL,
            id TEXT NOT NULL,rank INTEGER NOT NULL,raw TEXT NOT NULL,
            PRIMARY KEY(account,scope,kind,category,id),
            FOREIGN KEY(account,scope,kind,category) REFERENCES catalog_scan(account,scope,kind,category) ON DELETE CASCADE);
            CREATE INDEX IF NOT EXISTS catalog_scan_rank ON catalog_scan_rows(account,scope,kind,category,rank);
            PRAGMA user_version=25;")?;
        tx.commit()?;
    }
    if version < 26 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS catalog_categories_refresh(account TEXT NOT NULL,scope TEXT NOT NULL,kind TEXT NOT NULL,fetched INTEGER NOT NULL,PRIMARY KEY(account,scope,kind));
            PRAGMA user_version=26;")?;
        tx.commit()?;
    }
    if version < 27 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS catalog_legacy_owner(account TEXT PRIMARY KEY NOT NULL,identity TEXT);
            CREATE TABLE IF NOT EXISTS catalog_profile_map(logical_profile INTEGER NOT NULL REFERENCES profiles(id),namespace TEXT NOT NULL,
                profile INTEGER NOT NULL UNIQUE REFERENCES profiles(id),PRIMARY KEY(logical_profile,namespace));
            PRAGMA user_version=27;")?;
        tx.commit()?;
    }
    if version < 28 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS series_scope_refresh(account TEXT NOT NULL,series TEXT NOT NULL,season TEXT NOT NULL,fetched INTEGER NOT NULL,PRIMARY KEY(account,series,season));
            PRAGMA user_version=28;")?;
        tx.commit()?;
    }
    if version < 29 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS series_watch_probe(account TEXT NOT NULL,series TEXT NOT NULL,season TEXT NOT NULL,checked INTEGER NOT NULL,reconcile_after INTEGER NOT NULL,PRIMARY KEY(account,series,season));
            INSERT OR IGNORE INTO series_watch_probe SELECT account,series,season,fetched,fetched+86400 FROM series_scope_refresh;
            PRAGMA user_version=29;")?;
        tx.commit()?;
    }
    if version < 30 {
        let tx = db.unchecked_transaction()?;
        // Reserve the high-water mark before deleting old history rows.
        tx.execute_batch("CREATE TABLE IF NOT EXISTS playback_session_sequence(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),last_id INTEGER NOT NULL);
            INSERT INTO playback_session_sequence SELECT 1,COALESCE(MAX(id),0) FROM watch_sessions WHERE 1
            ON CONFLICT(singleton) DO UPDATE SET last_id=MAX(playback_session_sequence.last_id,excluded.last_id);")?;
        super::parental::purge_adult_live_history(&tx, None)?;
        tx.execute_batch("PRAGMA user_version=30;")?;
        tx.commit()?;
    }
    if version < 31 {
        let tx = db.unchecked_transaction()?;
        // Preserve both the history threshold and sub-threshold browse recency.
        // IDs, rather than wall-clock seconds, break browse recency ties.
        tx.execute_batch("CREATE TABLE IF NOT EXISTS watch_recency(
            profile INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
            kind TEXT NOT NULL, media_id TEXT NOT NULL, last INTEGER, latest INTEGER NOT NULL,
            last_session INTEGER NOT NULL, PRIMARY KEY(profile,kind,media_id));
            CREATE INDEX IF NOT EXISTS watch_recency_recent ON watch_recency(profile,kind,last DESC,media_id);
            CREATE INDEX IF NOT EXISTS watch_sessions_ended ON watch_sessions(ended) WHERE ended IS NOT NULL;
            INSERT INTO watch_recency(profile,kind,media_id,last,latest,last_session)
                SELECT profile,kind,media_id,MAX(CASE WHEN played>=30 OR finished=1 THEN started END),MAX(started),MAX(id)
                FROM watch_sessions WHERE played>0 OR finished=1 GROUP BY profile,kind,media_id
                ON CONFLICT(profile,kind,media_id) DO UPDATE SET
                    last=CASE WHEN excluded.last IS NULL THEN watch_recency.last ELSE MAX(COALESCE(watch_recency.last,excluded.last),excluded.last) END,
                    latest=MAX(watch_recency.latest,excluded.latest),
                    last_session=MAX(watch_recency.last_session,excluded.last_session);
            PRAGMA user_version=31;")?;
        super::parental::purge_adult_live_history(&tx, None)?;
        tx.commit()?;
    }
    if version < 32 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS local_library_roots(
            account TEXT NOT NULL,root TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN ('movie','series')),
            dev INTEGER NOT NULL DEFAULT 0,ino INTEGER NOT NULL DEFAULT 0,
            available INTEGER NOT NULL DEFAULT 0,generation INTEGER NOT NULL DEFAULT 0,
            count INTEGER NOT NULL DEFAULT 0,examined INTEGER NOT NULL DEFAULT 0,
            skipped INTEGER NOT NULL DEFAULT 0,last_success INTEGER,code TEXT,
            PRIMARY KEY(account,root));
            CREATE TABLE IF NOT EXISTS local_library_files(
            account TEXT NOT NULL,root TEXT NOT NULL,path TEXT NOT NULL,kind TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'video',item_id TEXT NOT NULL,
            parent_id TEXT NOT NULL DEFAULT '',season_id TEXT NOT NULL DEFAULT '',
            version_id TEXT NOT NULL,label TEXT NOT NULL DEFAULT '',mime TEXT NOT NULL DEFAULT '',
            dev INTEGER NOT NULL DEFAULT 0,ino INTEGER NOT NULL DEFAULT 0,
            size INTEGER NOT NULL DEFAULT 0,modified INTEGER NOT NULL DEFAULT 0,
            sidecar TEXT NOT NULL DEFAULT '',
            PRIMARY KEY(account,root,path,role));
            CREATE INDEX IF NOT EXISTS local_library_item ON local_library_files(account,kind,item_id,role);
            CREATE INDEX IF NOT EXISTS local_library_identity ON local_library_files(account,root,dev,ino,size,modified);
            PRAGMA user_version=32;")?;
        tx.commit()?;
    }
    if version < 33 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("ALTER TABLE local_library_files RENAME TO local_files_v32;
            DROP INDEX IF EXISTS local_library_item;
            DROP INDEX IF EXISTS local_library_identity;
            CREATE TABLE IF NOT EXISTS local_library_files(
            account TEXT NOT NULL,root TEXT NOT NULL,path TEXT NOT NULL,kind TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'video',item_id TEXT NOT NULL,
            parent_id TEXT NOT NULL DEFAULT '',season_id TEXT NOT NULL DEFAULT '',
            version_id TEXT NOT NULL,label TEXT NOT NULL DEFAULT '',mime TEXT NOT NULL DEFAULT '',
            dev INTEGER NOT NULL DEFAULT 0,ino INTEGER NOT NULL DEFAULT 0,
            size INTEGER NOT NULL DEFAULT 0,modified INTEGER NOT NULL DEFAULT 0,
            sidecar TEXT NOT NULL DEFAULT '',
            PRIMARY KEY(account,root,path,role,item_id));
            CREATE INDEX IF NOT EXISTS local_library_item ON local_library_files(account,kind,item_id,role);
            CREATE INDEX IF NOT EXISTS local_library_identity ON local_library_files(account,root,dev,ino,size,modified);
INSERT INTO local_library_files SELECT * FROM local_files_v32;
            DROP TABLE local_files_v32;
            CREATE TABLE IF NOT EXISTS local_imports(account TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS local_categories(
                account TEXT NOT NULL, id TEXT NOT NULL, label TEXT NOT NULL,
                kind TEXT NOT NULL CHECK(kind IN ('movie','series')), path TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 1, PRIMARY KEY(account,id));
            CREATE TABLE IF NOT EXISTS local_access(
                account TEXT NOT NULL, client TEXT NOT NULL,
                level INTEGER NOT NULL CHECK(level BETWEEN 0 AND 3),
                PRIMARY KEY(account,client));
            PRAGMA user_version=33;")?;
        tx.commit()?;
    }
    if version < 34 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS local_edits(
            account TEXT, kind TEXT, id TEXT, title TEXT NOT NULL, raw TEXT NOT NULL,
            patch TEXT NOT NULL, poster TEXT, backdrop TEXT,
            PRIMARY KEY(account,kind,id));
            CREATE TRIGGER IF NOT EXISTS discard_local_edits AFTER DELETE ON media BEGIN
                DELETE FROM local_edits WHERE account=OLD.account AND kind=OLD.kind AND id=OLD.id;
            END;
            PRAGMA user_version=34;")?;
        tx.commit()?;
    }
    if version < 35 {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM local_access WHERE level=0;
            PRAGMA user_version=35;")?;
        tx.commit()?;
    }
    Ok(())
}

impl Library {
    /// Visibility must be checked before serving any cached response.
    pub fn cached_archive_guide(
        &self,
        scope: &str,
        channel: &str,
        day: &str,
    ) -> Result<Option<(String, bool)>> {
        self.db.query_row("SELECT payload, fetched <= unixepoch() AND
            unixepoch()-fetched < CASE WHEN day >= date('now','localtime','-1 day') THEN 300 ELSE 86400 END
            FROM archive_guide_cache WHERE scope=?1 AND channel=?2 AND day=?3",
            params![scope,channel,day], |r| Ok((r.get(0)?,r.get(1)?))).optional()
    }
    pub fn save_archive_guide(
        &self,
        scope: &str,
        channel: &str,
        day: &str,
        payload: &str,
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute("INSERT INTO archive_guide_cache VALUES(?1,?2,?3,unixepoch(),?4)
            ON CONFLICT(scope,channel,day) DO UPDATE SET fetched=excluded.fetched,payload=excluded.payload",
            params![scope,channel,day,payload])?;
        tx.execute(
            "DELETE FROM archive_guide_cache WHERE fetched < unixepoch()-2592000",
            [],
        )?;
        tx.commit()
    }
    pub fn archive_availability(&self) -> Result<Vec<(String, String, bool)>> {
        let mut stmt = self
            .db
            .prepare("SELECT scope,channel,available FROM archive_availability")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    }
    pub fn set_archive_availability(
        &self,
        scope: &str,
        channel: &str,
        available: bool,
    ) -> Result<()> {
        self.db.execute(
            "INSERT INTO archive_availability VALUES(?1,?2,?3)
            ON CONFLICT(scope,channel) DO UPDATE SET available=excluded.available",
            params![scope, channel, available],
        )?;
        Ok(())
    }
    pub fn archive_scan_day(&self, scope: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT day FROM archive_scan WHERE scope=?1",
                [scope],
                |r| r.get(0),
            )
            .optional()
    }
    pub fn set_archive_scan_day(&self, scope: &str, day: &str) -> Result<()> {
        self.db.execute("INSERT INTO archive_scan VALUES(?1,?2) ON CONFLICT(scope) DO UPDATE SET day=excluded.day",params![scope,day])?;
        Ok(())
    }
    pub fn archive_clock(&self) -> Result<(String, String, String)> {
        self.db.query_row("SELECT date('now','localtime'),strftime('%H:%M','now','localtime'),date('now','localtime','-1 day')",[],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
    }
    // Check only real categories enabled by at least one account profile.
    // A channel belonging to multiple enabled categories is still scanned once.
    pub fn archive_candidates(&self, account: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self.db.prepare(
            "SELECT m.id,m.raw FROM media m
            WHERE m.account=?1 AND m.kind='live' AND EXISTS(
                SELECT 1 FROM membership c JOIN profiles p ON p.account=c.account
                WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id
                AND c.category!='*' AND NOT EXISTS(
                    SELECT 1 FROM exclusions x WHERE x.profile=p.id
                    AND x.kind=c.kind AND x.category=c.category))
            ORDER BY m.id",
        )?;
        let rows = stmt.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// Server authentication only: the binding ties a password to its provisioned grant.
    pub fn client_password(&self, client: &str, binding: &[u8; 32]) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT hash FROM client_passwords WHERE client=?1 AND binding=?2",
                params![client, &binding[..]],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn set_client_password(&self, client: &str, binding: &[u8; 32], hash: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO client_passwords(client,binding,hash) VALUES(?1,?2,?3)
            ON CONFLICT(client) DO UPDATE SET binding=excluded.binding,hash=excluded.hash",
            params![client, &binding[..], hash],
        )?;
        tx.execute("DELETE FROM client_sessions WHERE client=?1", [client])?;
        tx.commit()
    }

    pub fn restore_client_sessions(
        &self,
        bindings: &std::collections::HashMap<&str, [u8; 32]>,
    ) -> Result<Vec<([u8; 32], String)>> {
        let tx = self.db.unchecked_transaction()?;
        let stored = {
            let mut statement = tx.prepare(
                "SELECT s.digest, s.client, p.binding
                FROM client_sessions s LEFT JOIN client_passwords p ON p.client=s.client",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, [u8; 32]>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<[u8; 32]>>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>>>()?
        };
        let mut sessions = Vec::new();
        for (digest, client, binding) in stored {
            if binding
                .as_ref()
                .is_some_and(|binding| bindings.get(client.as_str()) == Some(binding))
            {
                sessions.push((digest, client));
            } else {
                tx.execute("DELETE FROM client_sessions WHERE digest=?1", [&digest[..]])?;
            }
        }
        tx.commit()?;
        Ok(sessions)
    }

    pub fn save_client_session(&self, digest: &[u8; 32], client: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO client_sessions(digest,client) VALUES(?1,?2)",
            params![&digest[..], client],
        )?;
        Ok(())
    }

    pub fn remove_client_session(&self, digest: &[u8; 32]) -> Result<bool> {
        self.db
            .execute("DELETE FROM client_sessions WHERE digest=?1", [&digest[..]])
            .map(|count| count != 0)
    }
}

fn migrate_portal_account_keys(db: &Connection) -> Result<()> {
    const TABLES: &[&str] = &[
        "profiles",
        "categories",
        "media",
        "membership",
        "sync_state",
        "series_episodes",
        "episode_identity",
        "series_coverage",
        "catalog_order",
        "series_nodes",
        "series_scopes",
        "metadata",
        "portal_favorites",
        "epg_programs",
        "epg_refresh",
        "transfers",
    ];
    let mut tables = Vec::new();
    for &table in TABLES {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            tables.push(table);
        }
    }
    let accounts = {
        let sql = tables
            .iter()
            .map(|table| format!("SELECT account FROM {table}"))
            .collect::<Vec<_>>()
            .join(" UNION ");
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map([], |row| row.get::<_, Option<String>>(0))?;
        rows.collect::<Result<Vec<_>>>()?
    };
    for old in accounts.into_iter().flatten() {
        let Some((endpoint, mac)) = old.rsplit_once('|') else {
            continue;
        };
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            continue;
        }
        let new = portal_account_key(endpoint, mac);
        for table in &tables {
            db.execute(
                &format!("UPDATE {table} SET account=?1 WHERE account=?2"),
                params![new, old],
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpisodeRecord {
    pub season: String,
    pub id: String,
    // Same JSON tuple identity used by the existing desktop player.
    pub watch_id: String,
    pub title: String,
    pub season_order: i64,
    pub episode_order: i64,
}

#[derive(Clone, Debug)]
pub struct EpisodeState {
    pub episode: EpisodeRecord,
    pub watched: bool,
    pub position: i64,
    pub favorite: bool,
}

#[derive(Clone, Debug)]
pub struct SeriesStatus {
    pub episodes: Vec<EpisodeState>,
    pub complete: bool,
}
impl SeriesStatus {
    pub fn next_unwatched(&self) -> Option<&EpisodeState> {
        self.episodes.iter().find(|e| !e.watched)
    }
    pub fn caught_up(&self) -> bool {
        self.complete && !self.episodes.is_empty() && self.next_unwatched().is_none()
    }
}

impl Library {
    // Called inside the cache write transaction, including on later retries.
    fn apply_pending_start(&self, account: &str, series: &str) -> Result<()> {
        let key = format!("start_from:{series}");
        let mut query = self.db.prepare(
            "SELECT p.id,x.value FROM profiles p JOIN profile_preferences x
            ON x.profile=p.id WHERE p.account=?1 AND x.key=?2",
        )?;
        let pending = query
            .query_map(params![account, key], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>>>()?;
        for (profile, target) in pending {
            let status = self.series_status(profile, series)?;
            if let Some(index) = status
                .episodes
                .iter()
                .position(|e| e.episode.watch_id == target)
            {
                // Never replay the reset over newer marks or playback progress.
                let mut mark = self.db.prepare(
                    "INSERT OR IGNORE INTO watch(profile,kind,id,position,duration,watched)
                    VALUES(?1,'episode',?2,0,0,1)",
                )?;
                for row in &status.episodes[..index] {
                    mark.execute(params![profile, row.episode.watch_id])?;
                }
            }
            if status.complete {
                self.db.execute(
                    "DELETE FROM profile_preferences WHERE profile=?1 AND key=?2",
                    params![profile, key],
                )?;
            }
        }
        Ok(())
    }

    /// Replace the hierarchy only after a complete traversal; partial refreshes
    /// merge known rows without deleting cached episodes or watch state.
    pub fn merge_series(
        &mut self,
        account: &str,
        series: &str,
        episodes: &[EpisodeRecord],
        complete: bool,
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        if complete {
            for table in ["series_episodes", "episode_identity"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE account=?1 AND series=?2"),
                    params![account, series],
                )?;
            }
        }
        for e in episodes {
            tx.execute("INSERT INTO series_episodes VALUES(?1,?2,?3,?4,?5,?6,?7)
                ON CONFLICT(account,series,season,id) DO UPDATE SET title=excluded.title,season_order=excluded.season_order,episode_order=excluded.episode_order",
                params![account,series,e.season,e.id,e.title,e.season_order,e.episode_order])?;
            tx.execute(
                "INSERT INTO episode_identity VALUES(?1,?2,?3,?4,?5)
                ON CONFLICT(account,series,season,id) DO UPDATE SET watch_id=excluded.watch_id",
                params![account, series, e.season, e.id, e.watch_id],
            )?;
        }
        tx.execute("INSERT INTO series_coverage VALUES(?1,?2,?3) ON CONFLICT(account,series) DO UPDATE SET complete=excluded.complete",params![account,series,complete])?;
        self.apply_pending_start(account, series)?;
        tx.commit()
    }

    pub fn series_complete(&self, profile: i64, series: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT c.complete FROM series_coverage c JOIN profiles p ON p.account=c.account WHERE p.id=?1 AND c.series=?2",
            params![profile, series], |r| r.get(0),
        ).optional()?.unwrap_or(false))
    }

    pub fn series_status(&self, profile: i64, series: &str) -> Result<SeriesStatus> {
        let complete = self.series_complete(profile, series)?;
        let favorite_join = self.favorite_join("p.id", "e.account", "'episode'", "i.watch_id");
        let mut stmt = self.db.prepare(&format!("SELECT e.season,e.id,i.watch_id,e.title,e.season_order,e.episode_order,COALESCE(w.watched,0),COALESCE(w.position,0),f.id IS NOT NULL
            FROM profiles p JOIN series_episodes e ON e.account=p.account
            JOIN episode_identity i ON i.account=e.account AND i.series=e.series AND i.season=e.season AND i.id=e.id
            LEFT JOIN watch w ON w.profile=p.id AND w.kind='episode' AND w.id=i.watch_id
            {favorite_join}
            WHERE p.id=?1 AND e.series=?2 ORDER BY e.season_order,e.episode_order,e.season,e.id"))?;
        let episodes = stmt
            .query_map(params![profile, series], |r| {
                Ok(EpisodeState {
                    episode: EpisodeRecord {
                        season: r.get(0)?,
                        id: r.get(1)?,
                        watch_id: r.get(2)?,
                        title: r.get(3)?,
                        season_order: r.get(4)?,
                        episode_order: r.get(5)?,
                    },
                    watched: r.get(6)?,
                    position: r.get(7)?,
                    favorite: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(SeriesStatus { episodes, complete })
    }

    /// Mark only known episodes; a future episode starts unwatched.
    /// through is an inclusive episode watch identity.
    pub fn mark_series(
        &mut self,
        profile: i64,
        series: &str,
        season: Option<&str>,
        through: Option<&str>,
        watched: bool,
    ) -> Result<usize> {
        let status = self.series_status(profile, series)?;
        let mut selected: Vec<_> = status
            .episodes
            .iter()
            .filter(|e| season.map_or(true, |s| e.episode.season == s))
            .collect();
        if let Some(id) = through {
            let end = selected
                .iter()
                .position(|e| e.episode.watch_id == id)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            selected.truncate(end + 1);
        }
        let tx = self.db.transaction()?;
        for e in &selected {
            tx.execute(
                "DELETE FROM watch_delivery WHERE profile=?1 AND kind='episode' AND id=?2",
                params![profile, e.episode.watch_id],
            )?;
            tx.execute("INSERT INTO watch(profile,kind,id,position,duration,watched) VALUES(?1,'episode',?2,0,0,?3)
                ON CONFLICT(profile,kind,id) DO UPDATE SET watched=excluded.watched,position=CASE WHEN excluded.watched=0 THEN 0 ELSE watch.position END",
                params![profile,e.episode.watch_id,watched])?;
        }
        tx.commit()?;
        Ok(selected.len())
    }

    pub fn catalog_coverage(&self, profile: i64, kind: &str) -> Result<(u64, u64)> {
        self.db.query_row("SELECT COUNT(*),COALESCE(SUM(CASE WHEN s.complete=1 THEN 1 ELSE 0 END),0)
            FROM profiles p JOIN categories c ON c.account=p.account
            LEFT JOIN sync_state s ON s.account=c.account AND s.kind=c.kind AND s.category=c.id
            WHERE p.id=?1 AND c.kind=?2 AND c.id!='*' AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.id)",
            params![profile,kind],|r|Ok((r.get(0)?,r.get(1)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn episode(season: &str, n: i64) -> EpisodeRecord {
        EpisodeRecord {
            season: season.into(),
            id: n.to_string(),
            watch_id: format!("{season}/{n}"),
            title: format!("Episode {n}"),
            season_order: season.parse().unwrap(),
            episode_order: n,
        }
    }
    #[test]
    fn series_marks_are_scoped_and_new_episodes_reopen_completion() {
        let mut db = Library::memory().unwrap();
        let a = db.profile("portal", "A").unwrap();
        let b = db.profile("portal", "B").unwrap();
        let mut episodes = vec![episode("1", 1), episode("2", 1)];
        db.merge_series("portal", "show", &episodes, true).unwrap();
        db.mark_series(a, "show", Some("1"), None, true).unwrap();
        assert_eq!(
            db.series_status(a, "show")
                .unwrap()
                .next_unwatched()
                .unwrap()
                .episode
                .season,
            "2"
        );
        db.mark_series(a, "show", None, None, true).unwrap();
        assert!(db.series_status(a, "show").unwrap().caught_up());
        assert!(!db.series_status(b, "show").unwrap().caught_up());
        episodes.push(episode("2", 2));
        db.merge_series("portal", "show", &episodes, true).unwrap();
        assert!(!db.series_status(a, "show").unwrap().caught_up());
        db.merge_series("portal", "show", &[], false).unwrap();
        assert_eq!(db.series_status(a, "show").unwrap().episodes.len(), 3);
    }
    #[test]
    fn unknown_series_is_not_caught_up() {
        let db = Library::memory().unwrap();
        let p = db.profile("portal", "A").unwrap();
        assert!(!db.series_status(p, "missing").unwrap().caught_up());
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    #[test]
    fn v6_upgrade_preserves_account_data_under_the_private_key() {
        let endpoint = "https://portal.invalid/stalker_portal/server/load.php";
        let mac = "02:00:00:00:00:01";
        let old = format!("{endpoint}|{mac}");
        let key = portal_account_key(endpoint, mac);
        let mut lib = Library::memory().unwrap();
        let profile = lib.profile(&old, "Fixture").unwrap();
        lib.category(&old, "live", "8", "News").unwrap();
        lib.merge_category(
            &old,
            "live",
            "8",
            &[Item {
                id: "42".into(),
                kind: "live".into(),
                title: "Channel".into(),
                parent: None,
                raw: "{}".into(),
                added: None,
            }],
            true,
        )
        .unwrap();
        lib.enqueue_transfer(&old, &crate::TransferTarget::Live("42".into()), "Channel")
            .unwrap();
        lib.db.execute_batch("DROP TABLE client_sessions;
            DROP INDEX episode_identity_by_watch;
            DROP INDEX media_browse_updated;
            ALTER TABLE media DROP COLUMN updated_at;
            DROP TABLE portal_favorites;
            CREATE TABLE portal_favorites(account TEXT NOT NULL,id TEXT NOT NULL,PRIMARY KEY(account,id));
            ALTER TABLE remote_devices DROP COLUMN last_profile;
            PRAGMA user_version=6;").unwrap();
        lib.db
            .execute("INSERT INTO portal_favorites VALUES(?1,'42')", [&old])
            .unwrap();

        migrate(&lib.db).unwrap();

        assert_eq!(lib.profile_account(profile).unwrap(), key);
        assert_eq!(lib.profile(&key, "Fixture").unwrap(), profile);
        assert!(lib.profiles(&old).unwrap().is_empty());
        assert_eq!(lib.cached_categories(profile, "live").unwrap().len(), 1);
        assert_eq!(
            lib.personal_items(profile, crate::PersonalView::PortalFavorites, 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(lib.transfers(&key).unwrap().len(), 1);
        assert!(!lib.category_synced(&key, "live", "8").unwrap());
        assert!(lib
            .db
            .prepare("PRAGMA foreign_key_check")
            .unwrap()
            .query([])
            .unwrap()
            .next()
            .unwrap()
            .is_none());
    }

    #[test]
    fn archive_scan_respects_union_of_enabled_profile_categories() {
        let lib = Library::memory().unwrap();
        let a = lib.profile("portal", "Default").unwrap();
        let b = lib.profile("portal", "Other").unwrap();
        lib.profile("different", "Unrelated").unwrap();
        lib.db.execute_batch("INSERT INTO categories(account,kind,id,name) VALUES
          ('portal','live','sports','Sports'),('portal','live','news','News'),('portal','live','*','All');
          INSERT INTO media(account,kind,id,title,raw) VALUES
          ('portal','live','sports-only','Sports only','{}'),
          ('portal','live','shared','Shared','{}'),
          ('portal','live','all-only','All only','{}');
          INSERT INTO membership VALUES
          ('portal','live','sports-only','sports'),('portal','live','shared','sports'),
          ('portal','live','shared','news'),('portal','live','all-only','*');").unwrap();
        let ids = || {
            lib.archive_candidates("portal")
                .unwrap()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        lib.exclude(a, "live", "sports", true).unwrap();
        assert_eq!(ids(), vec!["shared", "sports-only"]);
        lib.exclude(b, "live", "sports", true).unwrap();
        assert_eq!(ids(), vec!["shared"]);
        lib.exclude(a, "live", "news", true).unwrap();
        lib.exclude(b, "live", "news", true).unwrap();
        assert!(ids().is_empty());
    }
    #[test]
    fn legacy_database_preserves_watch_and_is_idempotent() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../schema.sql")).unwrap();
        db.execute("INSERT INTO profiles VALUES(1,'account','Default')", [])
            .unwrap();
        db.execute("INSERT INTO watch VALUES(1,'movie','1',120,600,0,1)", [])
            .unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        let lib = Library {
            db,
            server_favorites: false,
            adult_locked: false,
            window_digests: None,
            compact_projections: None,
            catchup_projections: None,
            search_projections: None,
        };
        assert_eq!(
            lib.watch_state(1, "movie", "1").unwrap(),
            Some((120, false))
        );
        assert_eq!(
            lib.db
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            35
        );
    }
    #[test]
    fn v29_upgrade_purges_adult_history_and_preserves_lease_high_water_mark() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        db.execute_batch(
            "INSERT INTO profiles(account,name) VALUES('account','Default');
            INSERT INTO categories VALUES('account','live','adult','Adult');
            INSERT INTO media(account,kind,id,title,raw) VALUES
              ('account','live','restricted','Restricted','{}'),
              ('account','live','normal','Normal','{}');
            INSERT INTO membership VALUES('account','live','restricted','adult');
            INSERT INTO watch_sessions(id,profile,kind,media_id,title,played) VALUES
              (10,1,'live','normal','Normal',35),(20,1,'live','restricted','Restricted',35);
            DROP TABLE playback_session_sequence;
            PRAGMA user_version=29;",
        )
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM watch_sessions WHERE media_id='restricted'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM watch_sessions WHERE media_id='normal'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT last_id FROM playback_session_sequence", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            20
        );
        db.execute_batch(
            "UPDATE playback_session_sequence SET last_id=50; PRAGMA user_version=29;",
        )
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(
            db.query_row("SELECT last_id FROM playback_session_sequence", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            50
        );
    }

    #[test]
    fn v30_history_migration_preserves_qualified_and_short_recency() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        db.execute_batch(
            "INSERT INTO profiles(account,name) VALUES('account','Default');
            INSERT INTO watch_sessions(id,profile,kind,media_id,title,started,ended,played) VALUES
              (10,1,'movie','one','One',100,110,40),(11,1,'movie','one','One',200,210,10),
              (12,1,'movie','two','Two',300,310,0);
            DROP TABLE watch_recency;
            PRAGMA user_version=30;",
        )
        .unwrap();
        migrate(&db).unwrap();
        let row: (i64, i64, i64) = db
            .query_row(
                "SELECT last,latest,last_session FROM watch_recency WHERE media_id='one'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (100, 200, 11));
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM watch_recency", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn v17_upgrade_removes_manual_adult_rules_and_preserves_pin() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        db.execute_batch(
            "CREATE TABLE adult_overrides(account TEXT,target TEXT,id TEXT,protected INTEGER);
            INSERT INTO adult_overrides VALUES('account','category','adult',0);
            INSERT INTO parental_pin VALUES(1,'saved-pin-hash');
            ALTER TABLE remote_devices DROP COLUMN last_profile;
            PRAGMA user_version=17;",
        )
        .unwrap();
        migrate(&db).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='adult_overrides'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT hash FROM parental_pin WHERE singleton=1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "saved-pin-hash"
        );
    }
    #[test]
    fn v2_episode_cache_and_legacy_watch_upgrade_without_losing_state() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../schema.sql")).unwrap();
        db.execute_batch("CREATE TABLE series_episodes(account TEXT,series TEXT,season TEXT,id TEXT,title TEXT,season_order INTEGER,episode_order INTEGER,PRIMARY KEY(account,series,season,id));
            CREATE TABLE episode_identity(account TEXT,series TEXT,season TEXT,id TEXT,watch_id TEXT,PRIMARY KEY(account,series,season,id));
            CREATE TABLE series_coverage(account TEXT,series TEXT,complete INTEGER,PRIMARY KEY(account,series));
            CREATE TABLE series_nodes(account TEXT,series TEXT,season TEXT,id TEXT,title TEXT,number TEXT,rank INTEGER,PRIMARY KEY(account,series,season,id));
            INSERT INTO profiles VALUES(1,'a','Default');
            INSERT INTO series_nodes VALUES('a','s','','1','Season 1','1',0);
            INSERT INTO series_nodes VALUES('a','s','1','2','Episode 2','2',0);
            PRAGMA user_version=2;").unwrap();
        let id = serde_json::json!(["s", "1", "2"]).to_string();
        db.execute("INSERT INTO watch VALUES(1,'episode',?1,50,100,0,1)", [&id])
            .unwrap();
        db.execute("INSERT INTO collections VALUES(1,1,'Saved')", [])
            .unwrap();
        db.execute("INSERT INTO collection_items VALUES(1,'episode',?1)", [&id])
            .unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        let lib = Library {
            db,
            server_favorites: false,
            adult_locked: false,
            window_digests: None,
            compact_projections: None,
            catchup_projections: None,
            search_projections: None,
        };
        assert_eq!(
            lib.watch_state(1, "episode", &id).unwrap(),
            Some((50, false))
        );
        assert_eq!(
            lib.series_status(1, "s").unwrap().episodes[0]
                .episode
                .watch_id,
            id
        );
        assert!(lib.collection_member(1, 1, "episode", &id).unwrap());
    }
    #[test]
    fn future_database_is_rejected() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA user_version=999").unwrap();
        assert!(migrate(&db).is_err());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesNode {
    pub id: String,
    pub title: String,
    pub number: Option<String>,
}

impl Library {
    pub fn visible_categories(&self, profile: i64, kind: &str) -> Result<Vec<String>> {
        let mut stmt=self.db.prepare("SELECT c.id FROM profiles p JOIN categories c ON c.account=p.account WHERE p.id=?1 AND c.kind=?2 AND c.id!='*' AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.id) ORDER BY c.id")?;
        let rows = stmt.query_map(params![profile, kind], |r| r.get(0))?;
        rows.collect()
    }
    /// Search all visible content types, independent of the current quick filter.
    pub fn search(&self, profile: i64, term: &str, limit: u32, offset: u32) -> Result<Vec<Entry>> {
        self.search_kind(profile, term, limit, offset, None)
    }
    fn search_sql(&self, term: &str, compact: bool) -> (String, Option<String>) {
        let portal_favorite = portal_favorite_sql();
        let favorite_join = self.favorite_join("p.id", "m.account", "m.kind", "m.id");
        let adult = self.adult_item_visible_sql();
        // Quoted trigram phrases are literal, never user-supplied FTS syntax.
        // Keep the legacy substring semantics for short/non-ASCII terms and metadata.
        let indexed =
            term.len() >= 3 && term.is_ascii() && !term.bytes().any(|c| c.is_ascii_control());
        let phrase = format!("\"{}\"", term.replace('"', "\"\""));
        let (prefix, source, matching) = if indexed {
            ("WITH candidates AS MATERIALIZED (
                SELECT m.rowid FROM remote_title_index CROSS JOIN media m ON m.rowid=remote_title_index.rowid
                    JOIN profiles p ON p.id=?1 AND p.account=m.account
                    WHERE remote_title_index MATCH ?5 AND instr(lower(m.title),lower(?2))>0
                UNION SELECT m.rowid FROM profiles p JOIN media m ON m.account=p.account
                    WHERE p.id=?1 AND m.kind NOT IN ('movie','series') AND instr(lower(m.title),lower(?2))>0
                UNION SELECT m.rowid FROM profiles p JOIN metadata d ON d.account=p.account
                    JOIN media m ON m.account=d.account AND m.kind=d.kind AND m.id=d.id
                    WHERE p.id=?1 AND instr(lower(d.payload),lower(?2))>0
            )",
            "candidates CROSS JOIN media m ON m.rowid=candidates.rowid JOIN profiles p ON p.id=?1 AND p.account=m.account",
            "1")
        } else {
            ("","profiles p JOIN media m ON m.account=p.account LEFT JOIN metadata d ON d.account=m.account AND d.kind=m.kind AND d.id=m.id",
             "(instr(lower(m.title),lower(?2))>0 OR instr(lower(COALESCE(d.payload,'')),lower(?2))>0)")
        };
        let projection = if compact {
            "m.id,m.kind,m.title,m.rowid".to_owned()
        } else {
            format!("m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{},COALESCE(w.position,0),{portal_favorite}",series_watched_sql("p.id"))
        };
        let watch = if compact {
            ""
        } else {
            "LEFT JOIN watch w ON w.profile=p.id AND w.kind=m.kind AND w.id=m.id"
        };
        let sql=format!("{prefix} SELECT {projection}
            FROM {source}
            {favorite_join}
            {watch}
            WHERE p.id=?1 AND {adult} AND {matching} AND (?6 IS NULL OR m.kind=?6)
            AND EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*' AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.category))
            ORDER BY (f.id IS NOT NULL) DESC,
            CASE WHEN lower(m.title)=lower(?2) THEN 0 WHEN instr(lower(m.title),lower(?2))=1 THEN 1 ELSE 2 END,
            m.title COLLATE NOCASE,m.kind,m.id LIMIT ?3 OFFSET ?4");
        (sql, indexed.then_some(phrase))
    }
    pub fn search_kind(
        &self,
        profile: i64,
        term: &str,
        limit: u32,
        offset: u32,
        kind: Option<&str>,
    ) -> Result<Vec<Entry>> {
        let (sql, phrase) = self.search_sql(term, false);
        let mut stmt = self.db.prepare_cached(&sql)?;
        let parse = Self::search_entry;
        let rows = stmt
            .query_map(params![profile, term, limit, offset, phrase, kind], parse)?
            .collect();
        rows
    }
    fn search_entry(r: &rusqlite::Row<'_>) -> Result<Entry> {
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
            watched: r.get(7)?,
            position: r.get(8)?,
            portal_favorite: r.get(9)?,
        })
    }
    pub fn search_window(
        &self,
        profile: i64,
        term: &str,
        limit: u32,
        offset: u32,
        kind: Option<&str>,
    ) -> Result<(Vec<Entry>, usize, String)> {
        use sha2::{Digest, Sha256};
        // The compact ordered rowid projection is reused for subsequent windows.
        // Cache at most four 250k-row projections (8 MiB of rowids per reader).
        // Larger results stream the digest and retain just the requested window.
        const MAX_CACHED_ROWS: usize = 250_000;
        let before: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let tx = self.db.unchecked_transaction()?;
        let account = self.profile_account(profile)?;
        let version: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let key = serde_json::json!([account, profile, self.adult_locked, "search", term, kind])
            .to_string();
        let cached = self.search_projections.as_ref().and_then(|cache| {
            let mut cache = cache.borrow_mut();
            cache.retain(|(v, _, _)| *v == version);
            cache
                .iter()
                .find(|(v, k, _)| *v == before && k == &key)
                .map(|(_, _, p)| p.clone())
        });
        let mut new_projection = None;
        let (ids, total, digest) = if let Some(hit) = cached {
            (
                hit.rowids
                    .iter()
                    .skip(offset as usize)
                    .take(limit as usize)
                    .copied()
                    .collect::<Vec<_>>(),
                hit.rowids.len(),
                hit.digest.clone(),
            )
        } else {
            let (sql, phrase) = self.search_sql(term, true);
            let mut stmt = tx.prepare_cached(&sql)?;
            let mut records = stmt.query(params![profile, term, u32::MAX, 0, phrase, kind])?;
            let mut hash = Sha256::new();
            hash_field(&mut hash, key.as_bytes());
            let mut rowids = Vec::new();
            let mut page = Vec::new();
            let mut total = 0usize;
            while let Some(r) = records.next()? {
                for i in 0..3 {
                    let value: String = r.get(i)?;
                    hash_field(&mut hash, value.as_bytes());
                }
                let rowid: i64 = r.get(3)?;
                if total < MAX_CACHED_ROWS {
                    rowids.push(rowid);
                }
                if total >= offset as usize && page.len() < limit as usize {
                    page.push(rowid);
                }
                total += 1;
            }
            let digest = format!("{:x}", hash.finalize());
            if total <= MAX_CACHED_ROWS {
                new_projection = Some(std::sync::Arc::new(SearchProjection {
                    rowids,
                    digest: digest.clone(),
                }));
            }
            (page, total, digest)
        };
        // Only rowids selected in the authorized snapshot can reach hydration.
        // Preserve ordered offsets without another FTS scan or sort.
        let favorite_join = self.favorite_join("p.id", "m.account", "m.kind", "m.id");
        let watched = series_watched_sql("p.id");
        let portal_favorite = portal_favorite_sql();
        let sql=format!("SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{watched},COALESCE(w.position,0),{portal_favorite}
            FROM json_each(?2) page CROSS JOIN media m ON m.rowid=page.value
            JOIN profiles p ON p.id=?1 AND p.account=m.account
            {favorite_join} LEFT JOIN watch w ON w.profile=p.id AND w.kind=m.kind AND w.id=m.id
            ORDER BY CAST(page.key AS INTEGER)");
        let rows = {
            let mut stmt = tx.prepare_cached(&sql)?;
            let mapped = stmt.query_map(
                params![profile, serde_json::json!(ids).to_string()],
                Self::search_entry,
            )?;
            mapped.collect::<Result<Vec<_>>>()?
        };
        tx.commit()?;
        let after: i64 = self.db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if before == version && version == after {
            if let (Some(cache), Some(projection)) = (&self.search_projections, new_projection) {
                let mut cache = cache.borrow_mut();
                cache.push_back((version, key, projection));
                while cache.len() > 4 {
                    cache.pop_front();
                }
            }
        }
        Ok((rows, total, digest))
    }
    pub fn cache_metadata(&self, account: &str, kind: &str, id: &str, payload: &str) -> Result<()> {
        self.db.execute("INSERT INTO metadata VALUES(?1,?2,?3,?4,unixepoch()) ON CONFLICT(account,kind,id) DO UPDATE SET payload=excluded.payload,updated=excluded.updated",params![account,kind,id,payload])?;
        Ok(())
    }
    pub fn cached_metadata(&self, account: &str, kind: &str, id: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT payload FROM metadata WHERE account=?1 AND kind=?2 AND id=?3",
                params![account, kind, id],
                |r| r.get(0),
            )
            .optional()
    }
    pub fn fresh_metadata(&self, account: &str, kind: &str, id: &str) -> Result<Option<String>> {
        self.db.query_row("SELECT payload FROM metadata WHERE account=?1 AND kind=?2 AND id=?3 AND updated>=unixepoch()-3600",params![account,kind,id],|r|r.get(0)).optional()
    }
    /// Publish validated observations without deleting a warm snapshot or
    /// claiming completeness. A failed scan can leave useful new episodes.
    pub fn merge_series_page(
        &mut self,
        account: &str,
        series: &str,
        season: Option<&str>,
        offset: usize,
        nodes: &[SeriesNode],
    ) -> Result<usize> {
        let scope = season.unwrap_or("");
        let tx = self.db.unchecked_transaction()?;
        // A partial replacement is not a completed/fresh scope.
        tx.execute(
            "DELETE FROM series_scope_refresh WHERE account=?1 AND series=?2 AND season=?3",
            params![account, series, scope],
        )?;
        let season_rank: i64 = if let Some(season) = season {
            tx.query_row("SELECT rank FROM series_nodes WHERE account=?1 AND series=?2 AND season='' AND id=?3",params![account,series,season],|r|r.get(0)).optional()?.unwrap_or(0)
        } else {
            0
        };
        let mut changes = 0;
        for (index, node) in nodes.iter().enumerate() {
            let rank = (offset + index) as i64;
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO series_nodes VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    account,
                    series,
                    scope,
                    node.id,
                    node.title,
                    node.number,
                    rank
                ],
            )?;
            changes += inserted;
            if let Some(season) = season {
                let added = tx.execute(
                    "INSERT OR IGNORE INTO series_episodes VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        account,
                        series,
                        season,
                        node.id,
                        node.title,
                        season_rank,
                        rank
                    ],
                )?;
                let watch_id = serde_json::json!([series, season, node.id]).to_string();
                tx.execute(
                    "INSERT OR IGNORE INTO episode_identity VALUES(?1,?2,?3,?4,?5)",
                    params![account, series, season, node.id, watch_id],
                )?;
                changes += added;
                if added > 0 {
                    tx.execute(
                        "UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2",
                        params![account, series],
                    )?;
                }
            } else if inserted > 0 {
                tx.execute("UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2 AND NOT EXISTS(SELECT 1 FROM series_scopes WHERE account=?1 AND series=?2 AND season=?3)",params![account,series,node.id])?;
            }
        }
        self.apply_pending_start(account, series)?;
        tx.commit()?;
        Ok(changes)
    }

    /// A tail check is not a complete refresh. Keep its cadence and periodic
    /// reconciliation deadline separate from the full-scope freshness stamp.
    pub fn watch_probe_plan(
        &self,
        account: &str,
        series: &str,
        season: Option<&str>,
    ) -> Result<(bool, bool)> {
        let scope = season.unwrap_or("");
        let state:Option<(bool,bool)>=self.db.query_row("SELECT checked BETWEEN unixepoch()-1800 AND unixepoch(),reconcile_after>unixepoch()
            FROM series_watch_probe WHERE account=?1 AND series=?2 AND season=?3",params![account,series,scope],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        // Legacy or incomplete scopes receive a complete scan first.
        Ok(state.unwrap_or((false, false)))
    }

    pub fn series_page_matches(
        &self,
        account: &str,
        series: &str,
        season: &str,
        offset: usize,
        nodes: &[SeriesNode],
    ) -> Result<bool> {
        if nodes.is_empty() {
            return Ok(false);
        }
        let mut stmt=self.db.prepare("SELECT id,title,number,rank FROM series_nodes WHERE account=?1 AND series=?2 AND season=?3 AND rank>=?4 AND rank<?5 ORDER BY rank,id")?;
        let rows = stmt
            .query_map(
                params![
                    account,
                    series,
                    season,
                    offset as i64,
                    (offset + nodes.len()) as i64
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )?
            .collect::<Result<Vec<_>>>()?;
        Ok(rows.len() == nodes.len()
            && rows
                .iter()
                .zip(nodes)
                .enumerate()
                .all(|(i, ((id, title, number, rank), n))| {
                    id == &n.id
                        && title == &n.title
                        && number == &n.number
                        && *rank == (offset + i) as i64
                }))
    }

    pub fn record_watch_probe(&self, account: &str, series: &str, season: &str) -> Result<()> {
        self.db.execute("UPDATE series_watch_probe SET checked=unixepoch() WHERE account=?1 AND series=?2 AND season=?3",params![account,series,season])?;
        Ok(())
    }

    pub fn series_scope_fetched(
        &self,
        account: &str,
        series: &str,
        season: Option<&str>,
    ) -> Result<Option<i64>> {
        self.db.query_row("SELECT fetched FROM series_scope_refresh WHERE account=?1 AND series=?2 AND season=?3",params![account,series,season.unwrap_or("")],|r|r.get(0)).optional()
    }

    pub fn series_scope_fresh(
        &self,
        account: &str,
        series: &str,
        season: Option<&str>,
    ) -> Result<bool> {
        Ok(self.db.query_row("SELECT fetched>=unixepoch()-3600 AND fetched<=unixepoch() FROM series_scope_refresh WHERE account=?1 AND series=?2 AND season=?3",params![account,series,season.unwrap_or("")],|r|r.get(0)).optional()?.unwrap_or(false))
    }

    pub fn browse_series_season_ranks(
        &self,
        account: &str,
        series: &str,
    ) -> Result<Vec<(String, i64)>> {
        let mut stmt=self.db.prepare("SELECT id,rank FROM series_nodes WHERE account=?1 AND series=?2 AND season='' ORDER BY rank,id")?;
        let rows = stmt
            .query_map(params![account, series], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn browse_series_seasons(&self, account: &str, series: &str) -> Result<Vec<String>> {
        let mut stmt=self.db.prepare("SELECT id FROM series_nodes WHERE account=?1 AND series=?2 AND season='' ORDER BY rank,id")?;
        let rows = stmt
            .query_map(params![account, series], |r| r.get(0))?
            .collect::<Result<Vec<String>>>()?;
        Ok(rows)
    }

    pub fn cache_series_nodes(
        &mut self,
        account: &str,
        series: &str,
        season: Option<&str>,
        nodes: &[SeriesNode],
    ) -> Result<()> {
        let scope = season.unwrap_or("");
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM series_nodes WHERE account=?1 AND series=?2 AND season=?3",
            params![account, series, scope],
        )?;
        for (rank, n) in nodes.iter().enumerate() {
            tx.execute(
                "INSERT INTO series_nodes VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![account, series, scope, n.id, n.title, n.number, rank as i64],
            )?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO series_scopes VALUES(?1,?2,?3)",
            params![account, series, scope],
        )?;
        tx.execute("INSERT INTO series_scope_refresh VALUES(?1,?2,?3,unixepoch()) ON CONFLICT(account,series,season) DO UPDATE SET fetched=excluded.fetched",params![account,series,scope])?;
        tx.execute("INSERT INTO series_watch_probe VALUES(?1,?2,?3,unixepoch(),unixepoch()+86400) ON CONFLICT(account,series,season) DO UPDATE SET checked=excluded.checked,reconcile_after=excluded.reconcile_after",params![account,series,scope])?;
        if let Some(season) = season {
            let season_rank:i64=tx.query_row("SELECT rank FROM series_nodes WHERE account=?1 AND series=?2 AND season='' AND id=?3",params![account,series,season],|r|r.get(0)).optional()?.unwrap_or(0);
            // A new episode makes existing full coverage uncertain until all seasons
            // have been checked. Never erase watch rows.
            let changed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM series_nodes n WHERE n.account=?1 AND n.series=?2 AND n.season=?3 AND NOT EXISTS(SELECT 1 FROM series_episodes e WHERE e.account=n.account AND e.series=n.series AND e.season=n.season AND e.id=n.id))",params![account,series,season],|r|r.get(0))?;
            if changed {
                tx.execute(
                    "UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2",
                    params![account, series],
                )?;
            }
            for (rank, node) in nodes.iter().enumerate() {
                let watch_id = serde_json::json!([series, season, node.id]).to_string();
                tx.execute("INSERT INTO series_episodes VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(account,series,season,id) DO UPDATE SET title=excluded.title,season_order=excluded.season_order,episode_order=excluded.episode_order",params![account,series,season,node.id,node.title,season_rank,rank as i64])?;
                tx.execute("INSERT INTO episode_identity VALUES(?1,?2,?3,?4,?5) ON CONFLICT(account,series,season,id) DO UPDATE SET watch_id=excluded.watch_id",params![account,series,season,node.id,watch_id])?;
            }
        } else {
            let unknown:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM series_nodes n WHERE n.account=?1 AND n.series=?2 AND n.season='' AND NOT EXISTS(SELECT 1 FROM series_scopes c WHERE c.account=n.account AND c.series=n.series AND c.season=n.id))",params![account,series],|r|r.get(0))?;
            if unknown {
                tx.execute(
                    "UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2",
                    params![account, series],
                )?;
            }
        }
        // Only a verified, fresh season list and a verified list for every
        // season may certify the full hierarchy. Never infer deletions from
        // partial pages; leave legacy extras for an explicit full refresh.
        let all_fresh:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM series_scope_refresh WHERE account=?1 AND series=?2 AND season='' AND fetched BETWEEN unixepoch()-3600 AND unixepoch())
            AND NOT EXISTS(SELECT 1 FROM series_nodes n WHERE n.account=?1 AND n.series=?2 AND n.season='' AND NOT EXISTS(SELECT 1 FROM series_scope_refresh r WHERE r.account=n.account AND r.series=n.series AND r.season=n.id AND r.fetched BETWEEN unixepoch()-3600 AND unixepoch()))
            AND NOT EXISTS(SELECT 1 FROM series_episodes e WHERE e.account=?1 AND e.series=?2 AND NOT EXISTS(SELECT 1 FROM series_nodes s JOIN series_nodes n ON n.account=s.account AND n.series=s.series AND n.season=s.id WHERE s.account=e.account AND s.series=e.series AND s.season='' AND s.id=e.season AND n.id=e.id))",
            params![account,series],|r|r.get(0))?;
        if all_fresh {
            tx.execute("INSERT INTO series_coverage VALUES(?1,?2,1) ON CONFLICT(account,series) DO UPDATE SET complete=1",params![account,series])?;
        } else {
            // A validated scope that omitted old records must not leave an
            // inaccurate full-coverage flag. Keep the old rows for recovery.
            if let Some(season) = season {
                tx.execute("UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2 AND EXISTS(SELECT 1 FROM series_episodes e WHERE e.account=?1 AND e.series=?2 AND e.season=?3 AND NOT EXISTS(SELECT 1 FROM series_nodes n WHERE n.account=e.account AND n.series=e.series AND n.season=e.season AND n.id=e.id))",params![account,series,season])?;
            } else {
                tx.execute("UPDATE series_coverage SET complete=0 WHERE account=?1 AND series=?2 AND EXISTS(SELECT 1 FROM series_episodes e WHERE e.account=?1 AND e.series=?2 AND NOT EXISTS(SELECT 1 FROM series_nodes n WHERE n.account=e.account AND n.series=e.series AND n.season='' AND n.id=e.season))",params![account,series])?;
            }
        }
        self.apply_pending_start(account, series)?;
        tx.commit()
    }
    pub fn cached_series_nodes(
        &self,
        account: &str,
        series: &str,
        season: Option<&str>,
    ) -> Result<Option<Vec<SeriesNode>>> {
        let scope = season.unwrap_or("");
        if !self.db.query_row("SELECT EXISTS(SELECT 1 FROM series_scopes WHERE account=?1 AND series=?2 AND season=?3)",params![account,series,scope],|r|r.get::<_,bool>(0))? {return Ok(None);}
        let mut stmt=self.db.prepare("SELECT id,title,number FROM series_nodes WHERE account=?1 AND series=?2 AND season=?3 ORDER BY rank,id")?;
        let rows = stmt.query_map(params![account, series, scope], |r| {
            Ok(SeriesNode {
                id: r.get(0)?,
                title: r.get(1)?,
                number: r.get(2)?,
            })
        })?;
        Ok(Some(rows.collect::<Result<Vec<_>>>()?))
    }

    /// Resolve a selected episode only when both cached lists confirm it.
    pub fn cached_series_episode(
        &self,
        account: &str,
        series: &str,
        season: &str,
        id: &str,
    ) -> Result<Option<SeriesNode>> {
        self.db.prepare_cached("SELECT e.id,e.title,e.number FROM series_nodes e
            WHERE e.account=?1 AND e.series=?2 AND e.season=?3 AND e.id=?4
            AND EXISTS(SELECT 1 FROM series_nodes s WHERE s.account=e.account AND s.series=e.series AND s.season='' AND s.id=e.season)
            AND EXISTS(SELECT 1 FROM series_scopes s WHERE s.account=e.account AND s.series=e.series AND s.season='')
            AND EXISTS(SELECT 1 FROM series_scopes s WHERE s.account=e.account AND s.series=e.series AND s.season=e.season)")?
            .query_row(params![account,series,season,id], |r| Ok(SeriesNode { id:r.get(0)?, title:r.get(1)?, number:r.get(2)? }))
            .optional()
    }
}

#[cfg(test)]
mod catalog_v2_tests {
    use super::*;
    fn item(id: &str, kind: &str, title: &str) -> Item {
        Item {
            id: id.into(),
            kind: kind.into(),
            parent: None,
            title: title.into(),
            raw: "{}".into(),
            added: None,
        }
    }
    #[test]
    fn global_search_and_provider_order_respect_visibility() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("a", "p").unwrap();
        db.category("a", "movie", "x", "X").unwrap();
        db.category("a", "movie", "y", "Y").unwrap();
        db.category("a", "live", "z", "Z").unwrap();
        let a = item("1", "movie", "Alpha");
        let b = item("2", "movie", "Beta");
        db.merge_category("a", "movie", "x", &[b.clone(), a.clone()], true)
            .unwrap();
        db.merge_category("a", "movie", "y", &[a], true).unwrap();
        db.merge_category(
            "a",
            "live",
            "z",
            &[item("1", "live", "Alpha channel")],
            true,
        )
        .unwrap();
        assert_eq!(
            db.query(p, "movie", Some("x"), "", Sort::Provider, 20, 0)
                .unwrap()[0]
                .item
                .id,
            "2"
        );
        db.favorite(p, "movie", "1", true).unwrap();
        assert_eq!(
            db.query(p, "movie", Some("x"), "", Sort::Provider, 20, 0)
                .unwrap()[0]
                .item
                .id,
            "1"
        );
        assert_eq!(db.search(p, "alpha", 20, 0).unwrap().len(), 2);
        db.exclude(p, "movie", "x", true).unwrap();
        assert_eq!(db.search(p, "alpha", 20, 0).unwrap().len(), 2);
        db.exclude(p, "movie", "y", true).unwrap();
        assert_eq!(db.search(p, "alpha", 20, 0).unwrap().len(), 1);
    }
    #[test]
    fn partial_series_pages_preserve_cache_and_do_not_claim_freshness() {
        let mut db = Library::memory().unwrap();
        let node = |id: &str| SeriesNode {
            id: id.into(),
            title: id.into(),
            number: None,
        };
        db.cache_series_nodes("a", "s", None, &[node("season")])
            .unwrap();
        db.merge_series_page("a", "s", Some("season"), 0, &[node("first")])
            .unwrap();
        assert!(db
            .series_scope_fetched("a", "s", Some("season"))
            .unwrap()
            .is_none());
        assert!(db
            .cached_series_nodes("a", "s", Some("season"))
            .unwrap()
            .is_none());
        db.merge_series_page("a", "s", Some("season"), 1, &[node("second")])
            .unwrap();
        db.cache_series_nodes("a", "s", Some("season"), &[node("first"), node("second")])
            .unwrap();
        assert!(db.series_scope_fresh("a", "s", Some("season")).unwrap());
        assert_eq!(
            db.watch_probe_plan("a", "s", Some("season")).unwrap(),
            (true, true)
        );
        assert!(db
            .series_page_matches("a", "s", "season", 1, &[node("second")])
            .unwrap());
        assert!(!db
            .series_page_matches("a", "s", "season", 0, &[node("second")])
            .unwrap());
        assert_eq!(
            db.cached_series_nodes("a", "s", Some("season"))
                .unwrap()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn series_cache_and_metadata_survive_reopen() {
        let path = std::env::temp_dir().join(format!(
            "media-hub-m2-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let mut db = Library::open(&path).unwrap();
            let nodes = [SeriesNode {
                id: "1".into(),
                title: "Season 1".into(),
                number: Some("1".into()),
            }];
            db.cache_series_nodes("a", "s", None, &nodes).unwrap();
            db.cache_series_nodes("a", "s", Some("1"), &[]).unwrap();
            db.cache_metadata("a", "series", "s", r#"{"plot":"test"}"#)
                .unwrap();
        }
        {
            let db = Library::open(&path).unwrap();
            assert_eq!(
                db.cached_series_nodes("a", "s", None).unwrap().unwrap()[0].title,
                "Season 1"
            );
            assert_eq!(
                db.cached_series_nodes("a", "s", Some("1")).unwrap(),
                Some(vec![])
            );
            assert_eq!(db.cached_series_nodes("b", "s", None).unwrap(), None);
            assert_eq!(
                db.cached_metadata("a", "series", "s").unwrap().as_deref(),
                Some(r#"{"plot":"test"}"#)
            );
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod archive_guide_cache_tests {
    use super::*;
    #[test]
    fn archive_guide_cache_is_scoped_and_retains_stale_and_empty_results() {
        let db = Library::memory().unwrap();
        let (day, _, _) = db.archive_clock().unwrap();
        db.save_archive_guide("a", "1", &day, "{\"items\":[]}")
            .unwrap();
        assert_eq!(
            db.cached_archive_guide("a", "1", &day).unwrap(),
            Some(("{\"items\":[]}".into(), true))
        );
        assert!(db.cached_archive_guide("b", "1", &day).unwrap().is_none());
        assert!(db.cached_archive_guide("a", "2", &day).unwrap().is_none());
        db.db
            .execute(
                "UPDATE archive_guide_cache SET fetched=unixepoch()-90000",
                [],
            )
            .unwrap();
        assert_eq!(
            db.cached_archive_guide("a", "1", &day).unwrap(),
            Some(("{\"items\":[]}".into(), false))
        );
    }
}
