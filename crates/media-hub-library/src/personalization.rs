use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: i64,
    pub name: String,
}
#[derive(Clone, Copy, Debug)]
pub enum PersonalView {
    Recent,
    Resume,
    LiveHistory,
    Favorites,
    PortalFavorites,
    AllFavorites,
    ContinueSeries,
    Collection(i64),
}
#[derive(Clone, Debug)]
pub struct PersonalItem {
    pub entry: Entry,
    pub episode: Option<(String, String, String, Option<String>)>,
    pub last_played: i64,
}

fn episode_parent_rows() -> String {
    format!(
        "SELECT direct.rowid FROM media direct WHERE direct.account=e.account
                AND direct.kind IN ('movie','series') AND direct.id=e.series
             UNION
             SELECT m.rowid FROM media m INDEXED BY media_provider_video WHERE m.account=e.account
                AND m.kind IN ('movie','series') AND {SERIES_ID}=+e.series"
    )
}

impl Library {
    /// Restore a stable local profile only within its own portal account.
    /// Legacy settings store only the profile name; create that name if missing.
    pub fn resolve_profile(&self, account: &str, id: Option<i64>, name: &str) -> Result<Named> {
        if let Some(id) = id {
            if let Some(profile) = self
                .profiles(account)?
                .into_iter()
                .find(|profile| profile.id == id)
            {
                return Ok(profile);
            }
        }
        let name = if name.trim().is_empty() {
            "Default"
        } else {
            name.trim()
        };
        Ok(Named {
            id: self.profile(account, name)?,
            name: name.to_owned(),
        })
    }

    pub fn profiles(&self, account: &str) -> Result<Vec<Named>> {
        let mut s = self.db.prepare(
            "SELECT id,name FROM profiles WHERE account=?1 ORDER BY name COLLATE NOCASE,id",
        )?;
        let rows = s.query_map([account], |r| {
            Ok(Named {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        rows.collect()
    }
    /// The configured default profile and profiles created by this exact connection.
    pub fn connection_profiles(
        &self,
        account: &str,
        client: &str,
        base: i64,
    ) -> Result<Vec<Named>> {
        let mut stmt = self.db.prepare("SELECT p.id,p.name FROM profiles p WHERE p.account=?1 AND
            (p.id=?3 OR EXISTS(SELECT 1 FROM client_profiles c WHERE c.client=?2 AND c.base_profile=?3 AND c.profile=p.id))
            ORDER BY (p.id=?3) DESC,p.name COLLATE NOCASE,p.id")?;
        let rows = stmt.query_map(params![account, client, base], |r| {
            Ok(Named {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        rows.collect()
    }
    pub fn create_connection_profile(
        &mut self,
        account: &str,
        client: &str,
        base: i64,
        name: &str,
    ) -> Result<Option<Named>> {
        let name = name.trim();
        if name.is_empty() || name.len() > 128 {
            return Ok(None);
        }
        let tx = self.db.transaction()?;
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM profiles WHERE account=?1 AND id=?2)",
            params![account, base],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM client_profiles WHERE client=?1 AND base_profile=?2",
            params![client, base],
            |r| r.get(0),
        )?;
        if count >= 31
            || tx.execute(
                "INSERT OR IGNORE INTO profiles(account,name) VALUES(?1,?2)",
                params![account, name],
            )? != 1
        {
            return Ok(None);
        }
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO client_profiles(client,base_profile,profile) VALUES(?1,?2,?3)",
            params![client, base, id],
        )?;
        tx.commit()?;
        Ok(Some(Named {
            id,
            name: name.to_owned(),
        }))
    }
    /// Keep a name-configured connection bound to its original profile after a display-name rename.
    pub fn resolve_connection_profile(
        &self,
        account: &str,
        client: &str,
        name: &str,
    ) -> Result<Named> {
        let key = format!(
            "connection_base:{}",
            serde_json::json!([client, name.trim()])
        );
        if let Some(profile) = self.db.query_row("SELECT p.id,p.name FROM profiles p
            JOIN profile_preferences x ON x.profile=p.id WHERE p.account=?1 AND x.key=?2 AND x.value='1'",
            params![account,key], |r| Ok(Named{id:r.get(0)?,name:r.get(1)?})).optional()? {
            return Ok(profile);
        }
        let profile = self.resolve_profile(account, None, name)?;
        self.set_preference(profile.id, &key, "1")?;
        Ok(profile)
    }
    pub fn rename_connection_profile(
        &self,
        account: &str,
        client: &str,
        base: i64,
        id: i64,
        name: &str,
    ) -> Result<bool> {
        let name = name.trim();
        if name.is_empty() || name.len() > 128 {
            return Ok(false);
        }
        Ok(self.db.execute("UPDATE OR IGNORE profiles SET name=?5 WHERE account=?1 AND id=?4 AND
            (id=?3 OR EXISTS(SELECT 1 FROM client_profiles WHERE client=?2 AND base_profile=?3 AND profile=?4))",
            params![account,client,base,id,name])? == 1)
    }
    pub fn rename_profile(&self, account: &str, id: i64, name: &str) -> Result<()> {
        if name.trim().is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if self.db.execute(
            "UPDATE profiles SET name=?3 WHERE account=?1 AND id=?2",
            params![account, id, name.trim()],
        )? != 1
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }
    /// Delete only the specified inactive profile, not its shared catalog.
    pub fn delete_profile(&mut self, account: &str, id: i64, active: i64) -> Result<()> {
        if id == active {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let tx = self.db.transaction()?;
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM profiles WHERE account=?1 AND id=?2)",
            params![account, id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let mut profiles={
            let mut stmt=tx.prepare("SELECT profile FROM catalog_profile_map WHERE logical_profile=?1")?;
            let rows=stmt.query_map([id],|r|r.get::<_,i64>(0))?;
            rows.collect::<Result<Vec<_>>>()?
        };
        tx.execute("DELETE FROM catalog_profile_map WHERE logical_profile=?1",[id])?;
        profiles.push(id);
        for id in profiles {
        tx.execute("DELETE FROM collection_items WHERE collection IN(SELECT id FROM collections WHERE profile=?1)",[id])?;
        for table in [
            "collections",
            "watch_sessions",
            "watch_recency",
            "watch",
            "favorites",
            "exclusions",
            "profile_preferences",
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE profile=?1"), [id])?;
        }
        tx.execute("DELETE FROM profiles WHERE id=?1", [id])?;
        }
        tx.commit()
    }
    /// Resume progress is known only when a positive playback duration was saved.
    pub fn resume_progress(&self, profile: i64, kind: &str, id: &str) -> Result<Option<f32>> {
        self.db.query_row(
            "SELECT position, duration FROM watch WHERE profile=?1 AND kind=?2 AND id=?3 AND duration>0",
            params![profile, kind, id],
            |row| {
                let position: i64 = row.get(0)?;
                let duration: i64 = row.get(1)?;
                Ok((position as f32 / duration as f32).clamp(0.0, 1.0))
            },
        ).optional()
    }
    pub fn resume_progresses(
        &self,
        profile: i64,
        kind: Option<&str>,
    ) -> Result<std::collections::HashMap<(String, String), f32>> {
        let mut map = std::collections::HashMap::new();
        let sql = if kind.is_some() {
            "SELECT kind, id, position, duration FROM watch WHERE profile=?1 AND kind=?2 AND duration>0 AND position>0"
        } else {
            "SELECT kind, id, position, duration FROM watch WHERE profile=?1 AND duration>0 AND position>0"
        };
        let mut stmt = self.db.prepare_cached(sql)?;
        let parse = |row: &rusqlite::Row<'_>| -> rusqlite::Result<((String, String), f32)> {
            let k: String = row.get(0)?;
            let id: String = row.get(1)?;
            let pos: i64 = row.get(2)?;
            let dur: i64 = row.get(3)?;
            Ok(((k, id), (pos as f32 / dur as f32).clamp(0.0, 1.0)))
        };
        let rows = if let Some(kind) = kind {
            stmt.query_map(params![profile, kind], parse)?
        } else {
            stmt.query_map(params![profile], parse)?
        };
        for row in rows {
            let (key, value) = row?;
            map.insert(key, value);
        }
        Ok(map)
    }
    /// Catalog overlays must read only the already-authorized page of IDs.
    pub fn resume_progresses_for_ids(
        &self,
        profile: i64,
        kind: &str,
        ids: &[String],
    ) -> Result<std::collections::HashMap<(String, String), f32>> {
        if ids.is_empty() {
            return Ok(Default::default());
        }
        let mut stmt = self.db.prepare_cached(
            "SELECT kind, id, position, duration FROM watch
             WHERE profile=?1 AND kind=?2 AND duration>0 AND position>0
               AND id IN (SELECT value FROM json_each(?3))",
        )?;
        let rows = stmt.query_map(
            params![profile, kind, serde_json::json!(ids).to_string()],
            |row| {
                let pos: i64 = row.get(2)?;
                let dur: i64 = row.get(3)?;
                Ok((
                    (row.get(0)?, row.get(1)?),
                    (pos as f32 / dur as f32).clamp(0.0, 1.0),
                ))
            },
        )?;
        rows.collect()
    }

    /// The IDs here are canonical series identities, not necessarily catalog IDs.
    pub fn cached_season_counts_for_ids(
        &self,
        account: &str,
        ids: &[String],
    ) -> Result<std::collections::HashMap<String, usize>> {
        if ids.is_empty() {
            return Ok(Default::default());
        }
        let mut stmt = self.db.prepare_cached(
            "SELECT series, COUNT(DISTINCT id) FROM series_nodes
             WHERE account=?1 AND season=''
               AND series IN (SELECT value FROM json_each(?2))
             GROUP BY series",
        )?;
        let rows = stmt.query_map(
            params![account, serde_json::json!(ids).to_string()],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)?.max(0) as usize)),
        )?;
        rows.collect()
    }

    pub fn cached_season_counts(
        &self,
        account: &str,
    ) -> Result<std::collections::HashMap<String, usize>> {
        let mut map = std::collections::HashMap::new();
        let mut stmt = self.db.prepare_cached(
            "SELECT series, COUNT(DISTINCT id) FROM series_nodes WHERE account=?1 AND season='' GROUP BY series",
        )?;
        let rows = stmt.query_map(params![account], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?.max(0) as usize,
            ))
        })?;
        for row in rows {
            let (series, count) = row?;
            if count > 0 {
                map.insert(series, count);
            }
        }
        Ok(map)
    }
    pub fn preference(&self, profile: i64, key: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT value FROM profile_preferences WHERE profile=?1 AND key=?2",
                params![profile, key],
                |r| r.get(0),
            )
            .optional()
    }
    pub fn set_preference(&self, profile: i64, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT INTO profile_preferences VALUES(?1,?2,?3) ON CONFLICT(profile,key) DO UPDATE SET value=excluded.value",params![profile,key,value])?;
        Ok(())
    }
    pub fn set_preferences(&self, profile: i64, values: &[(&str, String)]) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        for (key, value) in values {
            self.set_preference(profile, key, value)?;
        }
        tx.commit()
    }
    pub fn begin_session(&self, profile: i64, kind: &str, id: &str, title: &str) -> Result<i64> {
        if !matches!(kind, "live" | "movie" | "episode" | "recording") {
            return Err(rusqlite::Error::InvalidQuery);
        }
        // A lease ID must remain unique even when no history row is created or
        // an existing row is deleted after a channel is classified as adult.
        let session: i64 = self.db.query_row(
            "UPDATE playback_session_sequence
            SET last_id=MAX(last_id,(SELECT COALESCE(MAX(id),0) FROM watch_sessions))+1
            WHERE singleton=1 RETURNING last_id",
            [],
            |r| r.get(0),
        )?;
        if kind == "live" && self.adult_channel(profile, id)? {
            return Ok(session);
        }
        self.db.execute(
            "INSERT INTO watch_sessions(id,profile,kind,media_id,title)
            VALUES(?1,?2,?3,?4,?5)",
            params![session, profile, kind, id, title],
        )?;
        Ok(session)
    }
    pub fn begin_playback(
        &mut self,
        profile: i64,
        kind: &str,
        id: &str,
        title: &str,
        receipt: Option<&str>,
    ) -> Result<(i64, i64)> {
        let resume = self
            .watch_state(profile, kind, id)?
            .filter(|(_, watched)| !watched)
            .map_or(0, |(p, _)| p);
        let tx = self.db.unchecked_transaction()?;
        let session = self.begin_session(profile, kind, id, title)?;
        if kind != "live" {
            self.db.execute(
                "INSERT INTO watch_delivery(profile,kind,id,session,receipt,eligible)
                VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(profile,kind,id) DO UPDATE SET
                session=excluded.session,receipt=excluded.receipt",
                params![profile, kind, id, session, receipt, resume > 0],
            )?;
        }
        tx.commit()?;
        Ok((session, resume))
    }

    /// Forget live-channel recency without changing favorites or blocking future sessions.
    /// Retain session IDs and close old history records so late checkpoints cannot restore them
    /// or be applied to another session if SQLite reuses a deleted row ID.
    pub fn clear_live_history(&self, profile: i64, id: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute("UPDATE watch_sessions SET played=0,finished=0,position=0,duration=0,ended=COALESCE(ended,unixepoch())
            WHERE profile=?1 AND kind='live' AND media_id=?2",params![profile,id])?;
        tx.execute(
            "DELETE FROM watch_recency WHERE profile=?1 AND kind='live' AND media_id=?2",
            params![profile, id],
        )?;
        tx.commit()
    }

    pub fn dismiss_resume(&self, profile: i64, kind: &str, id: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO watch_delivery(profile,kind,id) VALUES(?1,?2,?3)
            ON CONFLICT(profile,kind,id) DO UPDATE SET session=NULL,receipt=NULL,eligible=0",
            params![profile, kind, id],
        )?;
        Ok(())
    }

    pub fn start_from(
        &mut self,
        profile: i64,
        series: &str,
        season: &str,
        episode: &str,
    ) -> Result<bool> {
        let status = self.series_status(profile, series)?;
        let Some(index) = status
            .episodes
            .iter()
            .position(|e| e.episode.season == season && e.episode.id == episode)
        else {
            return Ok(false);
        };
        let tx = self.db.transaction()?;
        {
            let mut clear = tx.prepare(
                "DELETE FROM watch_delivery WHERE profile=?1 AND kind='episode' AND id=?2",
            )?;
            let mut mark=tx.prepare("INSERT INTO watch(profile,kind,id,position,duration,watched) VALUES(?1,'episode',?2,0,0,?3)
                ON CONFLICT(profile,kind,id) DO UPDATE SET watched=excluded.watched,position=0")?;
            for (i, row) in status.episodes.iter().enumerate() {
                clear.execute(params![profile, row.episode.watch_id])?;
                mark.execute(params![profile, row.episode.watch_id, i < index])?;
            }
        }
        let key = format!("start_from:{series}");
        if !status.complete {
            // Watch rows can outlive evicted episode identities. Remove those
            // stale rows now so subsequent user edits always take precedence.
            let prefix = format!("[{},", serde_json::json!(series));
            for table in ["watch_delivery", "watch"] {
                tx.execute(&format!("DELETE FROM {table} WHERE profile=?1 AND kind='episode'
                    AND substr(id,1,length(?2))=?2 AND id NOT IN (
                        SELECT i.watch_id FROM episode_identity i JOIN profiles p ON p.account=i.account
                        WHERE p.id=?1 AND i.series=?3)"),params![profile,prefix,series])?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO profile_preferences VALUES(?1,?2,?3)",
                params![profile, key, status.episodes[index].episode.watch_id],
            )?;
        }
        tx.execute(
            "DELETE FROM profile_preferences WHERE profile=?1 AND key=?2",
            params![profile, format!("watch_next_hidden:{series}")],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO profile_preferences VALUES(?1,?2,'1')",
            params![profile, format!("watch_next_added:{series}")],
        )?;
        tx.commit()?;
        Ok(true)
    }

    // A receipt identifies only the latest session for this title and profile.
    pub fn save_playback(
        &mut self,
        session: i64,
        profile: i64,
        receipt: Option<&str>,
        progress: (i64, i64, i64, bool),
        end: bool,
    ) -> Result<bool> {
        let (position, duration, played, finished) = progress;
        let valid:bool=self.db.query_row("SELECT EXISTS(SELECT 1 FROM watch_delivery d JOIN watch_sessions s ON s.id=d.session
            WHERE d.profile=?1 AND d.session=?2 AND (?3 IS NULL OR d.receipt=?3) AND s.played<=?4 AND (s.finished=0 OR ?5))",
            params![profile,session,receipt,played,finished],|r|r.get(0))?;
        if !valid {
            if end && receipt.is_none() {
                self.db.execute("UPDATE watch_sessions SET ended=unixepoch() WHERE id=?1 AND profile=?2 AND ended IS NULL",params![session,profile])?;
            }
            return Ok(false);
        }
        self.write_checkpoint(session, position, duration, played, finished, end, true)?;
        Ok(true)
    }

    /// played is actual accumulated playing time, not the media seek position.
    pub fn checkpoint_session(
        &mut self,
        session: i64,
        position: i64,
        duration: i64,
        played: i64,
        finished: bool,
        end: bool,
    ) -> Result<()> {
        self.write_checkpoint(session, position, duration, played, finished, end, false)
    }
    fn write_checkpoint(
        &mut self,
        session: i64,
        position: i64,
        duration: i64,
        played: i64,
        finished: bool,
        end: bool,
        delivery: bool,
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let row:Option<(i64,String,String)>=tx.query_row("SELECT profile,kind,media_id FROM watch_sessions WHERE id=?1 AND (ended IS NULL OR ?2)",params![session,delivery],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let Some((profile, kind, id)) = row else {
            return Ok(());
        };
        // Recheck in the same transaction in case a catalog refresh classified
        // the channel as protected after playback started.
        if kind == "live" && self.adult_channel(profile, &id)? {
            tx.execute("DELETE FROM watch_sessions WHERE id=?1", [session])?;
            return tx.commit();
        }
        let (position, duration, played) = (position.max(0), duration.max(0), played.max(0));
        tx.execute("UPDATE watch_sessions SET position=?2,duration=?3,played=MAX(played,?4),finished=MAX(finished,?5),ended=CASE WHEN ?6 THEN unixepoch() ELSE NULL END WHERE id=?1",params![session,position,duration,played,finished,end])?;
        // Fold each checkpoint into a durable per-title summary; pruning raw
        // sessions must not erase recency, watched state or resume eligibility.
        tx.execute("INSERT INTO watch_recency(profile,kind,media_id,last,latest,last_session)
            SELECT profile,kind,media_id,CASE WHEN played>=30 OR finished=1 THEN started END,started,id
            FROM watch_sessions WHERE id=?1 AND (played>0 OR finished=1)
            ON CONFLICT(profile,kind,media_id) DO UPDATE SET
                last=CASE WHEN excluded.last IS NULL THEN watch_recency.last ELSE MAX(COALESCE(watch_recency.last,excluded.last),excluded.last) END,
                latest=MAX(watch_recency.latest,excluded.latest),last_session=MAX(watch_recency.last_session,excluded.last_session)",[session])?;
        if kind != "live" && (played > 0 || finished) {
            if delivery && (played >= 30 || finished) {
                tx.execute(
                    "UPDATE watch_delivery SET eligible=1 WHERE session=?1",
                    [session],
                )?;
            }
            let watched = finished
                || ((!delivery || played >= 30)
                    && duration > 0
                    && position as f64 / duration as f64 >= 0.9);
            tx.execute("INSERT INTO watch VALUES(?1,?2,?3,?4,?5,?6,CASE WHEN ?7 THEN unixepoch() ELSE NULL END) ON CONFLICT(profile,kind,id) DO UPDATE SET position=excluded.position,duration=CASE WHEN excluded.duration>0 THEN excluded.duration ELSE watch.duration END,watched=CASE WHEN ?8 AND ?7 THEN excluded.watched ELSE MAX(watch.watched,excluded.watched) END,last_played=COALESCE(excluded.last_played,watch.last_played)",params![profile,kind,id,position,duration,watched,played>=30||finished,delivery])?;
        }
        tx.commit()
    }
    pub fn collections(&self, profile: i64) -> Result<Vec<Named>> {
        let mut s = self.db.prepare(
            "SELECT id,name FROM collections WHERE profile=?1 ORDER BY name COLLATE NOCASE,id",
        )?;
        let rows = s.query_map([profile], |r| {
            Ok(Named {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        rows.collect()
    }
    pub fn create_collection(&self, profile: i64, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.db.execute(
            "INSERT INTO collections(profile,name) VALUES(?1,?2)",
            params![profile, name],
        )?;
        Ok(self.db.last_insert_rowid())
    }
    pub fn rename_collection(&self, profile: i64, id: i64, name: &str) -> Result<()> {
        if name.trim().is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if self.db.execute(
            "UPDATE collections SET name=?3 WHERE profile=?1 AND id=?2",
            params![profile, id, name.trim()],
        )? != 1
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }
    pub fn delete_collection(&mut self, profile: i64, id: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM collection_items WHERE collection IN(SELECT id FROM collections WHERE profile=?1 AND id=?2)",params![profile,id])?;
        tx.execute(
            "DELETE FROM collections WHERE profile=?1 AND id=?2",
            params![profile, id],
        )?;
        tx.commit()
    }
    pub fn collection_member(
        &self,
        profile: i64,
        collection: i64,
        kind: &str,
        id: &str,
    ) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM collection_items i JOIN collections c ON c.id=i.collection WHERE c.profile=?1 AND c.id=?2 AND i.kind=?3 AND i.id=?4)",params![profile,collection,kind,id],|r|r.get(0))
    }
    pub fn set_collection_member(
        &self,
        profile: i64,
        collection: i64,
        kind: &str,
        id: &str,
        add: bool,
    ) -> Result<()> {
        if !self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM collections WHERE profile=?1 AND id=?2)",
            params![profile, collection],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.collect(collection, kind, id, add)
    }
    pub fn move_collection_item(
        &mut self,
        profile: i64,
        collection: i64,
        kind: &str,
        id: &str,
        up: bool,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        let mut items = {
            let mut s=tx.prepare("SELECT i.kind,i.id FROM collection_items i JOIN collections c ON c.id=i.collection WHERE c.profile=?1 AND c.id=?2 ORDER BY i.rank,i.kind,i.id")?;
            let rows = s.query_map(params![profile, collection], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            rows.collect::<Result<Vec<_>>>()?
        };
        let index = items
            .iter()
            .position(|(k, i)| k == kind && i == id)
            .ok_or(rusqlite::Error::InvalidQuery)?;
        let other = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1).filter(|i| *i < items.len())
        };
        if let Some(other) = other {
            items.swap(index, other);
        }
        for (rank, (k, i)) in items.iter().enumerate() {
            tx.execute(
                "UPDATE collection_items SET rank=?4 WHERE collection=?1 AND kind=?2 AND id=?3",
                params![collection, k, i, rank as i64],
            )?;
        }
        tx.commit()
    }
    pub fn toggle_local_favorite(&mut self, profile: i64, kind: &str, id: &str) -> Result<bool> {
        let tx = self.db.transaction()?;
        let removed = tx.execute(
            "DELETE FROM favorites WHERE profile=?1 AND kind=?2 AND id=?3",
            params![profile, kind, id],
        )?;
        if removed == 0 {
            tx.execute(
                "INSERT INTO favorites VALUES(?1,?2,?3)",
                params![profile, kind, id],
            )?;
        }
        tx.commit()?;
        Ok(removed == 0)
    }
    pub fn replace_portal_favorites(
        &mut self,
        account: &str,
        vod: bool,
        ids: &[String],
    ) -> Result<()> {
        self.cache_portal_favorites(account, vod, ids, &[])
    }
    pub fn cache_portal_favorites(
        &mut self,
        account: &str,
        vod: bool,
        ids: &[String],
        entries: &[(Item, Vec<String>)],
    ) -> Result<()> {
        let scope = if vod { "vod" } else { "live" };
        let tx = self.db.transaction()?;
        {
            let mut upsert = tx.prepare(UPSERT_MEDIA)?;
            let mut membership = tx.prepare(
                "INSERT OR IGNORE INTO membership
                 SELECT ?1,?2,?3,id FROM categories WHERE account=?1 AND kind=?2 AND id=?4",
            )?;
            for (item, categories) in entries {
                upsert.execute(params![
                    account,
                    item.kind,
                    item.id,
                    item.parent,
                    item.title,
                    item.raw,
                    item.added
                ])?;
                for category in categories {
                    membership.execute(params![account, item.kind, item.id, category])?;
                }
            }
        }
        tx.execute(
            "DELETE FROM portal_favorites WHERE account=?1 AND scope=?2",
            params![account, scope],
        )?;
        for id in ids {
            tx.execute(
                "INSERT OR IGNORE INTO portal_favorites VALUES(?1,?2,?3)",
                params![account, scope, id],
            )?;
        }
        tx.execute("INSERT INTO portal_favorite_refresh VALUES(?1,?2,unixepoch()) ON CONFLICT(account,scope) DO UPDATE SET fetched=excluded.fetched",params![account,scope])?;
        tx.commit()
    }

    pub fn portal_favorites_fresh(&self, account: &str, vod: bool) -> Result<Option<bool>> {
        self.db.query_row("SELECT fetched >= unixepoch()-300 FROM portal_favorite_refresh WHERE account=?1 AND scope=?2",
            params![account, if vod {"vod"} else {"live"}], |r|r.get(0)).optional()
    }

    /// Preserve old per-profile rows and assign formerly shared favorites
    /// without an owner to the configured default profile, once per account.
    pub fn migrate_shared_favorites(&mut self, account: &str, _default: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("INSERT OR IGNORE INTO favorites(profile,kind,id)
            SELECT owner.id,s.kind,s.id FROM server_favorites s JOIN profiles owner ON owner.account=s.account WHERE s.account=?1
            AND NOT EXISTS(SELECT 1 FROM profiles p JOIN favorites f ON f.profile=p.id
                WHERE p.account=s.account AND f.kind=s.kind AND f.id=s.id)",[account])?;
        tx.execute("DELETE FROM server_favorites WHERE account=?1", [account])?;
        tx.commit()
    }
    /// Convert old collection membership into profile favorites exactly once.
    /// Retain the legacy rows for reference clients and backup/recovery.
    pub fn migrate_collection_favorites(&mut self, account: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("INSERT OR IGNORE INTO favorites(profile,kind,id)
            SELECT c.profile,i.kind,i.id FROM collections c JOIN collection_items i ON i.collection=c.id
            JOIN profiles p ON p.id=c.profile
            WHERE p.account=?1 AND i.kind IN ('live','movie','series','episode')
            AND NOT EXISTS(SELECT 1 FROM profile_preferences x WHERE x.profile=p.id AND x.key='collections_migrated_a52a')",[account])?;
        // The production Favorites page is catalog based. Legacy episode
        // shortcuts also contribute their parent series where it is known.
        tx.execute(&format!("INSERT OR IGNORE INTO favorites(profile,kind,id)
            SELECT DISTINCT c.profile,m.kind,m.id FROM collections c JOIN collection_items i ON i.collection=c.id
            JOIN profiles p ON p.id=c.profile JOIN episode_identity e ON e.account=p.account AND e.watch_id=i.id
            JOIN media m ON m.account=p.account AND m.kind IN ('series','movie') AND {SERIES_ID}=e.series
            WHERE p.account=?1 AND i.kind='episode' AND {SERIES_ROW}
            AND NOT EXISTS(SELECT 1 FROM profile_preferences x WHERE x.profile=p.id AND x.key='collections_migrated_a52a')"),[account])?;
        tx.execute(
            "INSERT OR IGNORE INTO profile_preferences(profile,key,value)
            SELECT id,'collections_migrated_a52a','1' FROM profiles WHERE account=?1",
            [account],
        )?;
        tx.commit()
    }
    pub fn needs_favorite_import(&self, account: &str, vod: bool) -> Result<bool> {
        self.db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM server_favorite_import WHERE account=?1 AND scope=?2)",
            params![account, if vod { "vod" } else { "live" }],
            |r| r.get(0),
        )
    }
    /// Import the first verified provider snapshot into existing profiles only.
    /// Never mark the import complete if any provider ID cannot be mapped.
    pub fn import_portal_favorites(
        &mut self,
        account: &str,
        _default: i64,
        vod: bool,
    ) -> Result<bool> {
        let scope = if vod { "vod" } else { "live" };
        let tx = self.db.transaction()?;
        let match_sql = if vod {
            format!("SELECT 1 FROM media m INDEXED BY media_provider_video WHERE m.account=pf.account AND m.kind IN ('movie','series') AND {SERIES_ID}=+pf.id")
        } else {
            "SELECT 1 FROM media m WHERE m.account=pf.account AND m.kind='live' AND m.id=pf.id"
                .into()
        };
        let missing=tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM portal_favorites pf WHERE pf.account=?1 AND pf.scope=?2
            AND NOT EXISTS({match_sql}))"),
            params![account,scope],|r|r.get::<_,bool>(0))?;
        if missing {
            return Ok(false);
        }
        tx.execute(&format!("INSERT OR IGNORE INTO favorites(profile,kind,id)
            SELECT owner.id,m.kind,m.id FROM portal_favorites pf JOIN profiles owner ON owner.account=pf.account CROSS JOIN media m
            ON m.account=pf.account AND m.kind='live' AND m.id=pf.id
            WHERE pf.account=?1 AND pf.scope=?2 AND pf.scope='live'
            UNION
            SELECT owner.id,m.kind,m.id FROM portal_favorites pf JOIN profiles owner ON owner.account=pf.account CROSS JOIN media m INDEXED BY media_provider_video
            ON m.account=pf.account AND m.kind IN ('movie','series') AND {SERIES_ID}=+pf.id
            WHERE pf.account=?1 AND pf.scope=?2 AND pf.scope='vod'"),params![account,scope])?;
        tx.execute(
            "INSERT OR IGNORE INTO server_favorite_import VALUES(?1,?2)",
            params![account, scope],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Desired portal IDs are the union across ALL profiles, not the current
    /// client's visible categories or profile. Missing media blocks destructive sync.
    pub fn desired_portal_favorites(
        &self,
        account: &str,
        vod: bool,
    ) -> Result<Option<std::collections::BTreeSet<String>>> {
        let kinds = if vod {
            "f.kind IN ('movie','series')"
        } else {
            "f.kind='live'"
        };
        let sql=format!("SELECT CASE WHEN m.id IS NULL THEN NULL WHEN m.kind='live' THEN m.id ELSE {SERIES_ID} END
            FROM profiles p JOIN favorites f ON f.profile=p.id
            LEFT JOIN media m ON m.account=p.account AND m.kind=f.kind AND m.id=f.id
            WHERE p.account=?1 AND {kinds}");
        let mut stmt = self.db.prepare_cached(&sql)?;
        let mut result = std::collections::BTreeSet::new();
        for id in stmt.query_map([account], |r| r.get::<_, Option<String>>(0))? {
            let Some(id) = id? else {
                return Ok(None);
            };
            result.insert(id);
        }
        Ok(Some(result))
    }

    /// Normal server reads are strictly profile-owned. The provider snapshot
    /// is available only through the separate diagnostic endpoint.
    pub fn server_favorite_entries(
        &self,
        profile: i64,
        kind: Option<&str>,
        portal_only: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Entry>> {
        self.server_favorite_entries_sorted(
            profile,
            kind,
            portal_only,
            limit,
            offset,
            BrowseSort::Name,
        )
    }

    pub fn server_favorite_entries_sorted(
        &self,
        profile: i64,
        kind: Option<&str>,
        portal_only: bool,
        limit: u32,
        offset: u32,
        order: impl Into<BrowseOrder>,
    ) -> Result<Vec<Entry>> {
        Ok(self
            .favorite_entries_filtered(profile, kind, portal_only, limit, offset, order.into(), "")?
            .into_iter()
            .map(|(entry, _)| entry)
            .collect())
    }
    pub fn server_favorite_entries_with_updated(
        &self,
        profile: i64,
        kind: Option<&str>,
        portal_only: bool,
        limit: u32,
        offset: u32,
        order: impl Into<BrowseOrder>,
    ) -> Result<Vec<(Entry, Option<i64>)>> {
        self.favorite_entries_filtered(profile, kind, portal_only, limit, offset, order.into(), "")
    }
    fn favorite_entries_sql(
        &self,
        kind: Option<&str>,
        portal_only: bool,
        order: BrowseOrder,
        compact: bool,
    ) -> Result<String> {
        let sort = order.fallback;
        let (played, join, recency) = order.recency(kind, "?3")?;
        let recent = if order.recent {
            format!("{recency} DESC,")
        } else {
            String::new()
        };
        if sort.is_channel_number() && kind != Some("live") {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let order = sort.order(
            "m.",
            BROWSE_UPDATED,
            CHANNEL_NUMBER,
            &format!("({CHANNEL_NUMBER}) IS NULL"),
        );
        let candidates = if portal_only {
            format!(
                "SELECT m.kind,m.id FROM portal_favorites pf
              CROSS JOIN media m ON m.account=pf.account AND m.kind='live' AND m.id=pf.id
              WHERE pf.account=?1 AND pf.scope='live' AND (?2 IS NULL OR ?2='live')
            UNION
            SELECT m.kind,m.id FROM portal_favorites pf
              CROSS JOIN media m INDEXED BY media_provider_video ON m.account=pf.account
                  AND m.kind IN ('movie','series') AND {SERIES_ID}=+pf.id
              WHERE pf.account=?1 AND pf.scope='vod' AND (?2 IS NULL OR m.kind=?2)"
            )
        } else {
            "SELECT kind,id FROM favorites WHERE profile=?3 AND kind IN ('live','movie','series') AND (?2 IS NULL OR kind=?2)".to_owned()
        };
        let visible = visible_favorite("?3");
        let adult = self.adult_item_visible_sql();
        let portal_flag = if portal_only {
            portal_favorite_sql()
        } else {
            "0".into()
        };
        let projection = if compact {
            "m.id,m.kind,m.title".to_owned()
        } else {
            format!("m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{},COALESCE(w.position,0),{portal_flag},
                CASE WHEN m.kind='live' THEN {CHANNEL_NUMBER} END,{BROWSE_UPDATED}",series_watched_sql("p.id"))
        };
        let watch = if compact {
            ""
        } else {
            "LEFT JOIN watch w ON w.profile=p.id AND w.kind=m.kind AND w.id=m.id"
        };
        Ok(format!("WITH {played}candidates AS MATERIALIZED ({candidates})
          SELECT {projection}
          FROM candidates c CROSS JOIN media m ON m.account=?1 AND m.kind=c.kind AND m.id=c.id {join}
          JOIN profiles p ON p.id=?3 AND p.account=m.account
          LEFT JOIN favorites f ON f.profile=p.id AND f.kind=m.kind AND f.id=m.id
          {watch}
          WHERE {visible} AND {adult} AND (?6='' OR instr(lower(m.title),lower(?6))>0)
          ORDER BY {recent}{order},m.kind LIMIT ?4 OFFSET ?5"))
    }
    fn favorite_entries_filtered(
        &self,
        profile: i64,
        kind: Option<&str>,
        portal_only: bool,
        limit: u32,
        offset: u32,
        order: BrowseOrder,
        filter: &str,
    ) -> Result<Vec<(Entry, Option<i64>)>> {
        let account = self.profile_account(profile)?;
        let sql = self.favorite_entries_sql(kind, portal_only, order, false)?;
        let mut stmt = self.db.prepare_cached(&sql)?;
        let rows = stmt.query_map(
            params![account, kind, profile, limit, offset, filter],
            |r| {
                Ok((
                    Entry {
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
                        channel_number: r.get(10)?,
                    },
                    r.get(11)?,
                ))
            },
        )?;
        rows.collect()
    }
    pub fn server_favorite_window(
        &self,
        profile: i64,
        kind: Option<&str>,
        filter: &str,
        limit: u32,
        offset: u32,
        order: BrowseOrder,
    ) -> Result<(Vec<Entry>, usize, String)> {
        let (rows, total, digest) =
            self.server_favorite_window_with_updated(profile, kind, filter, limit, offset, order)?;
        Ok((
            rows.into_iter().map(|(entry, _)| entry).collect(),
            total,
            digest,
        ))
    }
    pub fn server_favorite_window_with_updated(
        &self,
        profile: i64,
        kind: Option<&str>,
        filter: &str,
        limit: u32,
        offset: u32,
        order: BrowseOrder,
    ) -> Result<(Vec<(Entry, Option<i64>)>, usize, String)> {
        let key = serde_json::json!(["favorites", kind, filter, format!("{order:?}")]).to_string();
        self.projected_window(
            profile,
            key,
            || {
                let account = self.profile_account(profile)?;
                let sql = self.favorite_entries_sql(kind, false, order, true)?;
                self.ordered_digest(&sql, params![account, kind, profile, u32::MAX, 0, filter])
            },
            || self.favorite_entries_filtered(profile, kind, false, limit, offset, order, filter),
        )
    }
    /// Collections are driven by their own small membership set, never by
    /// expansion of the entire visible catalog/series hierarchy.
    fn collection_items(
        &self,
        profile: i64,
        collection: i64,
        limit: u32,
    ) -> Result<Vec<PersonalItem>> {
        let watched = series_watched_sql("?1");
        let portal_favorites = portal_favorite_sql();
        let parents = episode_parent_rows();
        let sql = format!("WITH members AS MATERIALIZED (
            SELECT p.account,ci.kind,ci.id,ci.rank
            FROM collections co JOIN profiles p ON p.id=co.profile
            CROSS JOIN collection_items ci ON ci.collection=co.id
            WHERE co.profile=?1 AND co.id=?3
        ), items AS (
            SELECT m.account,m.kind,m.id,m.parent,m.title,m.raw,m.added,
                NULL AS series,NULL AS season,NULL AS episode,NULL AS number,k.rank
            FROM members k CROSS JOIN media m ON m.account=k.account AND m.kind=k.kind AND m.id=k.id
            WHERE k.kind IN ('live','movie','series') AND EXISTS(
                SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*'
                AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=?1 AND x.kind=c.kind AND x.category=c.category))
            UNION ALL
            -- Legacy collections may contain episodes. Resolve only their stored
            -- canonical identities, rather than visiting every cached episode.
            SELECT e.account,'episode',i.watch_id,e.series,MIN(m.title)||' · '||e.title,'{{}}',NULL,
                e.series,e.season,e.id,n.number,k.rank
            FROM members k CROSS JOIN episode_identity i ON k.kind='episode' AND i.account=k.account
                AND i.series=CASE WHEN json_valid(k.id) THEN json_extract(k.id,'$[0]') END
                AND i.season=CASE WHEN json_valid(k.id) THEN json_extract(k.id,'$[1]') END
                AND i.id=CASE WHEN json_valid(k.id) THEN json_extract(k.id,'$[2]') END AND i.watch_id=k.id
            CROSS JOIN series_episodes e ON e.account=i.account AND e.series=i.series AND e.season=i.season AND e.id=i.id
            CROSS JOIN media m ON m.rowid IN ({parents})
            LEFT JOIN series_nodes n ON n.account=e.account AND n.series=e.series AND n.season=e.season AND n.id=e.id
            WHERE {SERIES_ROW} AND EXISTS(
                SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*'
                AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=?1 AND x.kind=c.kind AND x.category=c.category))
            GROUP BY e.account,e.series,e.season,e.id,i.watch_id,e.title,n.number,k.rank
        )
        SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,{watched},COALESCE(w.position,0),
            m.series,m.season,m.episode,m.number,
            COALESCE((SELECT s.last FROM watch_recency s WHERE s.profile=?1 AND s.kind=m.kind AND s.media_id=m.id),w.last_played,0),{portal_favorites},
            CASE WHEN m.kind='live' THEN {CHANNEL_NUMBER} END
        FROM items m LEFT JOIN watch w ON w.profile=?1 AND w.kind=m.kind AND w.id=m.id
        LEFT JOIN favorites f ON f.profile=?1 AND f.kind=m.kind AND f.id=m.id
        ORDER BY m.rank,m.kind,m.id LIMIT ?2");
        let mut stmt = self.db.prepare_cached(&sql)?;
        let rows = stmt.query_map(params![profile, limit, collection], |r| {
            let series: Option<String> = r.get(9)?;
            let episode = if let Some(series) = series {
                Some((series, r.get(10)?, r.get(11)?, r.get(12)?))
            } else {
                None
            };
            Ok(PersonalItem {
                entry: Entry {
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
                    portal_favorite: r.get(14)?,
                    channel_number: r.get(15)?,
                },
                episode,
                last_played: r.get(13)?,
            })
        })?;
        rows.collect()
    }

    /// Remove only expired, closed raw sessions, never the durable watch state.
    /// Late receipts for expired sessions are rejected by the session join.
    pub fn prune_watch_sessions(&self) -> Result<usize> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "UPDATE watch_delivery SET session=NULL,receipt=NULL WHERE session IN
            (SELECT id FROM watch_sessions WHERE ended<unixepoch()-2592000)",
            [],
        )?;
        let removed = tx.execute(
            "DELETE FROM watch_sessions WHERE ended<unixepoch()-2592000",
            [],
        )?;
        tx.commit()?;
        Ok(removed)
    }
    pub fn personal_items(
        &self,
        profile: i64,
        view: PersonalView,
        limit: u32,
    ) -> Result<Vec<PersonalItem>> {
        self.personal_items_page(profile, view, limit, 0, None)
    }
    pub fn personal_items_page(
        &self,
        profile: i64,
        view: PersonalView,
        limit: u32,
        offset: u32,
        kind: Option<&str>,
    ) -> Result<Vec<PersonalItem>> {
        if let PersonalView::Collection(collection) = view {
            return self.collection_items(profile, collection, limit);
        }
        let portal_favorites = portal_favorite_sql();
        let favorite_join = self.favorite_join("?1", "m.account", "m.kind", "m.id");
        // A visible parent series gives its episodes visibility. Match both catalog ID
        // and portal movie_id because some Stalker portals use different identifiers.
        let favorite_visibility = if matches!(
            view,
            PersonalView::PortalFavorites | PersonalView::AllFavorites
        ) {
            format!("OR ({})", uncategorized_portal_favorite_sql())
        } else {
            String::new()
        };
        // Drive history from watch IDs so sparse profiles visit only their own
        // catalog items and episodes.
        let candidates = match view {
            PersonalView::Recent => Some("SELECT kind,id FROM watch WHERE profile=?1 AND last_played IS NOT NULL
                UNION SELECT kind,media_id FROM recent WHERE last IS NOT NULL"),
            PersonalView::Resume => Some("SELECT kind,id FROM watch WHERE profile=?1 AND position>0 AND watched=0 AND NOT EXISTS(
                SELECT 1 FROM watch_delivery d WHERE d.profile=watch.profile AND d.kind=watch.kind AND d.id=watch.id AND d.eligible=0)"),
            PersonalView::LiveHistory => Some("SELECT kind,media_id AS id FROM recent WHERE kind='live' AND last IS NOT NULL"),
            _ => None,
        };
        let candidates_cte = candidates.map_or_else(String::new, |sql| {
            format!("candidates AS MATERIALIZED ({sql}),")
        });
        // Live and Watch Next return only catalog rows. Expanding the entire
        // episode hierarchy for these views wastes CPU and blocks the shared store.
        let catalog_only = matches!(
            view,
            PersonalView::LiveHistory | PersonalView::ContinueSeries
        );
        // Use explicit profile selections and the indexed provider ID, including movie aliases.
        let catalog_source = if matches!(view, PersonalView::ContinueSeries) {
            format!(
                "(SELECT p.account,substr(x.key,length('watch_next_added:')+1) AS series
                FROM profiles p JOIN profile_preferences x ON x.profile=p.id WHERE p.id=?1
                AND x.key GLOB 'watch_next_added:*' AND x.value='1') tracked
                CROSS JOIN media m INDEXED BY media_provider_video ON m.account=tracked.account
                AND m.kind IN ('movie','series') AND {SERIES_ID}=+tracked.series"
            )
        } else if candidates.is_some() {
            let kind = if matches!(view, PersonalView::LiveHistory) {
                "live"
            } else {
                "movie"
            };
            format!("candidates k CROSS JOIN profiles p ON p.id=?1
                CROSS JOIN media m ON m.account=p.account AND m.kind='{kind}' AND k.kind=m.kind AND k.id=m.id")
        } else {
            "profiles p JOIN media m ON m.account=p.account AND p.id=?1".to_owned()
        };
        let visible_filter = match view {
            PersonalView::ContinueSeries => format!("AND {SERIES_ROW} AND NOT EXISTS(SELECT 1 FROM profile_preferences x WHERE x.profile=?1 AND x.key=\'watch_next_hidden:\'||{SERIES_ID} AND x.value=\'1\')"),
            _ => String::new(),
        };
        let adult = if matches!(view, PersonalView::LiveHistory) {
            self.non_adult_item_visible_sql()
        } else {
            self.adult_item_visible_sql()
        };
        let visibility = format!("{adult} AND (EXISTS(
            SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND c.category!='*'
            AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=?1 AND x.kind=c.kind AND x.category=c.category)) {favorite_visibility})");
        let episode_rows = if catalog_only {
            String::new()
        } else {
            let (from, episode_visibility) = if candidates.is_some() {
                let parents = episode_parent_rows();
                (format!("candidates k CROSS JOIN profiles p ON p.id=?1
                    CROSS JOIN episode_identity i ON k.kind='episode' AND i.account=p.account AND i.watch_id=k.id
                    CROSS JOIN series_episodes e ON e.account=i.account AND e.series=i.series AND e.season=i.season AND e.id=i.id
                    CROSS JOIN media m ON m.rowid IN ({parents})"), format!("AND {visibility}"))
            } else {
                (format!("visible m JOIN series_episodes e ON e.account=m.account AND (e.series=m.id OR e.series={SERIES_ID})
                    JOIN episode_identity i ON i.account=e.account AND i.series=e.series AND i.season=e.season AND i.id=e.id"), String::new())
            };
            format!("
            UNION ALL
            SELECT e.account,'episode',i.watch_id,e.series,MIN(m.title)||' · '||e.title,
                COALESCE(MIN(CASE WHEN m.kind='series' AND m.id=e.series THEN m.raw END),MIN(CASE WHEN m.kind='series' THEN m.raw END),MIN(m.raw)),
                NULL,e.series,e.season,e.id,n.number
            FROM {from}
            LEFT JOIN series_nodes n ON n.account=e.account AND n.series=e.series AND n.season=e.season AND n.id=e.id
            WHERE {SERIES_ROW} {episode_visibility}
            GROUP BY e.account,e.series,e.season,e.id,i.watch_id,e.title,n.number")
        };
        let source=format!("WITH recent AS (
          SELECT kind,media_id,last,latest FROM watch_recency WHERE profile=?1),
          {candidates_cte}
          visible AS NOT MATERIALIZED (
          SELECT m.* FROM {catalog_source} WHERE {visibility} {visible_filter}),
          items AS (
            SELECT m.account,m.kind,m.id,m.parent,m.title,m.raw,m.added,NULL AS series,NULL AS season,NULL AS episode,NULL AS number FROM visible m
            {episode_rows})
          SELECT m.id,m.kind,m.parent,m.title,m.raw,m.added,f.id IS NOT NULL,COALESCE(w.watched,0),COALESCE(w.position,0),m.series,m.season,m.episode,m.number,COALESCE(r.last,w.last_played,0),{portal_favorites}
          FROM items m LEFT JOIN watch w ON w.profile=?1 AND w.kind=m.kind AND w.id=m.id
          {favorite_join}
          LEFT JOIN recent r ON r.kind=m.kind AND r.media_id=m.id").replace("COALESCE(w.watched,0)",&series_watched_sql("?1"));
        let continue_condition = format!("NOT ({})", series_watched_sql("?1"));
        let all_favorites = format!("(f.id IS NOT NULL OR {portal_favorites})");
        let (condition, order, collection) = match view {
            PersonalView::Recent => ("1", "COALESCE(r.last,w.last_played,0) DESC", 0),
            PersonalView::Resume => ("1", "COALESCE(r.latest,w.last_played,0) DESC", 0),
            PersonalView::LiveHistory => ("m.kind='live' AND r.last IS NOT NULL", "r.last DESC", 0),
            PersonalView::Favorites => ("f.id IS NOT NULL", "m.title COLLATE NOCASE", 0),
            PersonalView::PortalFavorites => {
                (portal_favorites.as_str(), "m.title COLLATE NOCASE", 0)
            }
            PersonalView::AllFavorites => (all_favorites.as_str(), "m.title COLLATE NOCASE", 0),
            PersonalView::Collection(_) => unreachable!("collection uses its indexed query"),
            PersonalView::ContinueSeries => {
                (continue_condition.as_str(), "m.title COLLATE NOCASE", 0)
            }
        };
        let sql=format!("{source} WHERE {condition} AND ?3>=0 AND (?5 IS NULL OR m.kind=?5) ORDER BY {order},m.kind,m.id LIMIT ?2 OFFSET ?4");
        let mut s = self.db.prepare_cached(&sql)?;
        let rows = s.query_map(params![profile, limit, collection, offset, kind], |r| {
            let series: Option<String> = r.get(9)?;
            let episode = if let Some(series) = series {
                Some((series, r.get(10)?, r.get(11)?, r.get(12)?))
            } else {
                None
            };
            Ok(PersonalItem {
                entry: Entry {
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
                    portal_favorite: r.get(14)?,
                },
                episode,
                last_played: r.get(13)?,
            })
        })?;
        rows.collect()
    }
    /// Explicit inclusion is independent of playback and does not mark any episodes watched.
    pub fn add_watch_next(&mut self, profile: i64, series: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        for (key, value) in [
            (format!("watch_next_added:{series}"), "1"),
            (format!("watch_next_hidden:{series}"), "0"),
        ] {
            tx.execute("INSERT INTO profile_preferences VALUES(?1,?2,?3) ON CONFLICT(profile,key) DO UPDATE SET value=excluded.value",
                params![profile,key,value])?;
        }
        tx.commit()
    }
    /// Include caught-up shows, not just the currently displayed Watch Next
    /// cards. Filter the profile's hidden, excluded and adult-restricted rows.
    pub fn tracked_watch_next_series(&self, profile: i64) -> Result<Vec<String>> {
        let mut stmt=self.db.prepare("SELECT substr(p.key,length('watch_next_added:')+1)
            FROM profile_preferences p WHERE p.profile=?1 AND p.key GLOB 'watch_next_added:*' AND p.value='1'
            AND NOT EXISTS(SELECT 1 FROM profile_preferences h WHERE h.profile=p.profile
              AND h.key='watch_next_hidden:'||substr(p.key,length('watch_next_added:')+1) AND h.value='1')
            ORDER BY p.key")?;
        let ids = stmt
            .query_map([profile], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>>>()?;
        let mut visible = Vec::new();
        for series in ids {
            if let Some(id) = self.series_catalog_id(profile, &series)? {
                if self.entry(profile, "series", &id)?.is_some() {
                    visible.push(series);
                }
            }
        }
        Ok(visible)
    }

    pub fn watch_next_tracked(&self, profile: i64, series: &str) -> Result<bool> {
        if self.watch_next_hidden(profile, series)? {
            return Ok(false);
        }
        Ok(self
            .preference(profile, &format!("watch_next_added:{series}"))?
            .as_deref()
            == Some("1"))
    }
    /// A persistent Watch Next opt-out is independent of playback and watched flags.
    pub fn watch_next_hidden(&self, profile: i64, series: &str) -> Result<bool> {
        Ok(self
            .preference(profile, &format!("watch_next_hidden:{series}"))?
            .as_deref()
            == Some("1"))
    }
    pub fn set_watch_next_hidden(&self, profile: i64, series: &str, hidden: bool) -> Result<()> {
        self.set_preference(
            profile,
            &format!("watch_next_hidden:{series}"),
            if hidden { "1" } else { "0" },
        )
    }
    /// Mark just the latest cached episode, even with partial series coverage.
    /// Older unwatched episodes remain available in details; refresh is independent.
    pub fn catch_up_watch_next(&mut self, profile: i64, series: &str) -> Result<bool> {
        let status = self.series_status(profile, series)?;
        let Some(last) = status.episodes.last() else {
            return Ok(false);
        };
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM watch_delivery WHERE profile=?1 AND kind='episode' AND id=?2",
            params![profile, last.episode.watch_id],
        )?;
        tx.execute("INSERT INTO watch(profile,kind,id,position,duration,watched) VALUES(?1,'episode',?2,0,0,1)
            ON CONFLICT(profile,kind,id) DO UPDATE SET watched=1",params![profile,last.episode.watch_id])?;
        tx.commit()?;
        Ok(true)
    }
    pub fn watch_next_episode(&self, profile: i64, series: &str) -> Result<Option<PersonalItem>> {
        if !self.watch_next_tracked(profile, series)? {
            return Ok(None);
        }
        self.following_episode(profile, series)
    }
    /// A one-visit continuation does not change Watch Next membership.
    pub fn following_episode(&self, profile: i64, series: &str) -> Result<Option<PersonalItem>> {
        if !self.series_visible(profile, series)? {
            return Ok(None);
        }
        let status = self.series_status(profile, series)?;
        if self.db.query_row("SELECT EXISTS(SELECT 1 FROM profiles p JOIN episode_identity i ON i.account=p.account
            JOIN watch w ON w.profile=p.id AND w.kind='episode' AND w.id=i.watch_id
            LEFT JOIN watch_delivery d ON d.profile=w.profile AND d.kind=w.kind AND d.id=w.id
            WHERE p.id=?1 AND i.series=?2 AND w.watched=0 AND w.position>0 AND COALESCE(d.eligible,1)=1)",
            params![profile,series], |r|r.get::<_,bool>(0))? {return Ok(None);}
        let start = status
            .episodes
            .iter()
            .rposition(|e| e.watched)
            .map_or(0, |i| i + 1);
        let Some(e) = status.episodes.iter().skip(start).find(|e| !e.watched) else {
            return Ok(None);
        };
        self.episode_item(profile, series, e).map(Some)
    }
    pub fn next_episode(&self, profile: i64, series: &str) -> Result<Option<PersonalItem>> {
        if !self.series_visible(profile, series)? {
            return Ok(None);
        }
        let status = self.series_status(profile, series)?;
        let Some(e) = status.next_unwatched() else {
            return Ok(None);
        };
        self.episode_item(profile, series, e).map(Some)
    }
    /// Resolve a canonical episode parent to a visible series catalog selection.
    pub fn series_catalog_id(&self, profile: i64, series: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                &self.visible_series_sql(true),
                params![profile, series],
                |r| r.get(0),
            )
            .optional()
    }
    fn series_visible(&self, profile: i64, series: &str) -> Result<bool> {
        self.db.query_row(
            &format!("SELECT EXISTS({})", self.visible_series_sql(false)),
            params![profile, series],
            |r| r.get(0),
        )
    }
    fn visible_series_sql(&self, catalog_only: bool) -> String {
        let kind = if catalog_only {
            "m.kind='series'"
        } else {
            SERIES_ROW
        };
        // Split the two IDs into indexed lookups. Combining them with OR can
        // make SQLite scan and parse every provider record for each episode.
        format!("WITH candidates AS (
            SELECT m.rowid AS rid,0 AS priority FROM profiles p JOIN media m
              ON m.account=p.account AND m.kind IN ('series','movie') AND m.id=?2 WHERE p.id=?1
            UNION ALL
            SELECT m.rowid,1 FROM profiles p JOIN media m INDEXED BY media_provider_video
              ON m.account=p.account AND m.kind IN ('series','movie') AND {SERIES_ID}=?2 WHERE p.id=?1)
            SELECT m.id FROM candidates c CROSS JOIN media m ON m.rowid=c.rid
            WHERE {kind} AND EXISTS(SELECT 1 FROM membership mc WHERE mc.account=m.account
                AND mc.kind=m.kind AND mc.id=m.id AND mc.category!='*' AND NOT EXISTS(
                SELECT 1 FROM exclusions x WHERE x.profile=?1 AND x.kind=mc.kind AND x.category=mc.category))
            ORDER BY c.priority,m.id LIMIT 1")
    }
    fn episode_item(&self, profile: i64, series: &str, e: &EpisodeState) -> Result<PersonalItem> {
        let number=self.db.query_row("SELECT n.number FROM profiles p JOIN series_nodes n ON n.account=p.account WHERE p.id=?1 AND n.series=?2 AND n.season=?3 AND n.id=?4",params![profile,series,e.episode.season,e.episode.id],|r|r.get::<_,Option<String>>(0)).optional()?.flatten();
        Ok(PersonalItem {
            entry: Entry {
                channel_number: None,
                item: Item {
                    id: e.episode.watch_id.clone(),
                    kind: "episode".into(),
                    parent: Some(series.into()),
                    title: e.episode.title.clone(),
                    raw: "{}".into(),
                    added: None,
                },
                favorite: e.favorite,
                watched: e.watched,
                position: e.position,
                portal_favorite: false,
            },
            episode: Some((
                series.into(),
                e.episode.season.clone(),
                e.episode.id.clone(),
                number,
            )),
            last_played: 0,
        })
    }
    pub fn adjacent_media(
        &self,
        profile: i64,
        kind: &str,
        id: &str,
        series: Option<&str>,
        direction: i32,
    ) -> Result<Option<PersonalItem>> {
        if !matches!(direction, -1 | 1) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if kind == "live" {
            let entries = self.query(profile, "live", None, "", Sort::Provider, u32::MAX, 0)?;
            let Some(index) = entries.iter().position(|e| e.item.id == id) else {
                return Ok(None);
            };
            let target = if direction < 0 {
                index.checked_sub(1)
            } else {
                index.checked_add(1)
            };
            return Ok(target
                .and_then(|i| entries.get(i))
                .cloned()
                .map(|entry| PersonalItem {
                    entry,
                    episode: None,
                    last_played: 0,
                }));
        }
        let Some(series) = series.filter(|_| kind == "episode") else {
            return Ok(None);
        };
        if !self.series_visible(profile, series)? {
            return Ok(None);
        }
        let status = self.series_status(profile, series)?;
        let Some(index) = status
            .episodes
            .iter()
            .position(|e| e.episode.watch_id == id)
        else {
            return Ok(None);
        };
        let target = if direction < 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        };
        target
            .and_then(|i| status.episodes.get(i))
            .map(|e| self.episode_item(profile, series, e))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(kind: &str, id: &str, title: &str) -> Item {
        Item {
            id: id.into(),
            kind: kind.into(),
            title: title.into(),
            parent: None,
            raw: "{}".into(),
            added: None,
        }
    }
    fn fixture() -> (Library, i64, i64) {
        let mut db = Library::memory().unwrap();
        let a = db.profile("portal", "A").unwrap();
        let b = db.profile("portal", "B").unwrap();
        for (kind, id, title) in [
            ("movie", "m", "Movie"),
            ("live", "l", "Channel"),
            ("series", "s", "Show"),
        ] {
            db.category("portal", kind, "c", "Category").unwrap();
            db.merge_category("portal", kind, "c", &[item(kind, id, title)], true)
                .unwrap();
        }
        (db, a, b)
    }
    fn node(id: &str, title: &str) -> SeriesNode {
        SeriesNode {
            id: id.into(),
            title: title.into(),
            number: Some(id.into()),
        }
    }
    #[test]
    fn catalog_overlays_are_limited_to_requested_ids_and_scope() {
        let (mut db, a, b) = fixture();
        let (session, _) = db
            .begin_playback(a, "movie", "m", "Movie", Some("first"))
            .unwrap();
        assert!(db
            .save_playback(session, a, Some("first"), (30, 200, 30, false), true)
            .unwrap());
        let ids = vec!["m".into(), "m".into(), "missing".into()];
        assert_eq!(
            db.resume_progresses_for_ids(a, "movie", &ids).unwrap(),
            db.resume_progresses(a, Some("movie")).unwrap()
        );
        assert!(db
            .resume_progresses_for_ids(a, "movie", &["missing".into()])
            .unwrap()
            .is_empty());
        assert!(db
            .resume_progresses_for_ids(b, "movie", &ids)
            .unwrap()
            .is_empty());
        assert!(db
            .resume_progresses_for_ids(a, "live", &ids)
            .unwrap()
            .is_empty());
        assert!(db
            .resume_progresses_for_ids(a, "movie", &[])
            .unwrap()
            .is_empty());

        db.cache_series_nodes("portal", "s", None, &[node("1", "One"), node("2", "Two")])
            .unwrap();
        db.cache_series_nodes("portal", "other", None, &[node("1", "One")])
            .unwrap();
        let series = vec!["s".into(), "s".into(), "missing".into()];
        let counts = db.cached_season_counts_for_ids("portal", &series).unwrap();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts.get("s"), Some(&2));
        assert!(db
            .cached_season_counts_for_ids("other-account", &series)
            .unwrap()
            .is_empty());
        assert!(db
            .cached_season_counts_for_ids("portal", &[])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn replay_recovery_and_dismissal_are_scoped_to_the_latest_session() {
        let (mut db, a, b) = fixture();
        db.mark(a, "movie", "m", true).unwrap();
        let (id, resume) = db
            .begin_playback(a, "movie", "m", "Movie", Some("first"))
            .unwrap();
        assert_eq!(resume, 0);
        db.save_playback(id, a, None, (12, 200, 12, false), true)
            .unwrap();
        assert!(db
            .personal_items(a, PersonalView::Resume, 20)
            .unwrap()
            .is_empty());
        assert!(!db
            .save_playback(id, b, Some("first"), (30, 200, 30, false), true)
            .unwrap());
        assert!(!db
            .save_playback(id, a, Some("bad"), (30, 200, 30, false), true)
            .unwrap());
        assert!(db
            .save_playback(id, a, Some("first"), (30, 200, 30, false), true)
            .unwrap());
        assert_eq!(
            db.personal_items(a, PersonalView::Resume, 20).unwrap()[0]
                .entry
                .position,
            30
        );
        let (next, resume) = db
            .begin_playback(a, "movie", "m", "Movie", Some("second"))
            .unwrap();
        assert_eq!(resume, 30);
        assert!(!db
            .save_playback(id, a, Some("first"), (100, 200, 100, false), true)
            .unwrap());
        db.dismiss_resume(a, "movie", "m").unwrap();
        assert!(!db
            .save_playback(next, a, None, (55, 200, 35, false), true)
            .unwrap());
        assert!(db
            .personal_items(a, PersonalView::Resume, 20)
            .unwrap()
            .is_empty());
        assert_eq!(db.watch_state(a, "movie", "m").unwrap(), Some((30, false)));
        assert_eq!(
            db.personal_items(a, PersonalView::Recent, 20)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn partial_start_from_preserves_newer_edits_and_expires_on_completion() {
        let (mut db, a, b) = fixture();
        db.cache_series_nodes("portal", "s", None, &[node("1", "One"), node("2", "Two")])
            .unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("2"),
            &[node("1", "First"), node("2", "Second")],
        )
        .unwrap();
        assert!(!db.start_from(a, "s", "2", "unknown").unwrap());
        assert!(db.start_from(a, "s", "2", "1").unwrap());
        assert!(db.start_from(a, "s", "2", "2").unwrap());
        let first = serde_json::json!(["s", "2", "1"]).to_string();
        db.mark(a, "episode", &first, false).unwrap();
        let earlier = [node("1", "Earlier")];
        db.merge_series_page("portal", "s", Some("1"), 0, &earlier)
            .unwrap();
        assert!(db.series_status(a, "s").unwrap().episodes[0].watched);
        db.cache_series_nodes("portal", "s", Some("1"), &earlier)
            .unwrap();
        let status = db.series_status(a, "s").unwrap();
        assert!(status.complete);
        assert_eq!(
            status
                .episodes
                .iter()
                .map(|e| e.watched)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
        assert!(db
            .series_status(b, "s")
            .unwrap()
            .episodes
            .iter()
            .all(|e| !e.watched));
        assert!(db.preference(a, "start_from:s").unwrap().is_none());
    }

    #[test]
    fn start_from_resets_later_seasons_and_moves_between_shelves() {
        let (mut db, a, b) = fixture();
        db.cache_series_nodes(
            "portal",
            "s",
            None,
            &[node("1", "Season 1"), node("2", "Season 2")],
        )
        .unwrap();
        for season in ["1", "2"] {
            db.cache_series_nodes(
                "portal",
                "s",
                Some(season),
                &[node("1", "One"), node("2", "Two")],
            )
            .unwrap();
        }
        let known: Vec<_> = db
            .series_status(a, "s")
            .unwrap()
            .episodes
            .into_iter()
            .map(|e| e.episode)
            .collect();
        db.merge_series("portal", "s", &known, true).unwrap();
        db.catch_up_watch_next(a, "s").unwrap();
        db.set_watch_next_hidden(a, "s", true).unwrap();
        assert!(!db.start_from(a, "s", "1", "missing").unwrap());
        assert!(db.start_from(a, "s", "1", "2").unwrap());
        let status = db.series_status(a, "s").unwrap();
        assert_eq!(
            status
                .episodes
                .iter()
                .map(|e| e.watched)
                .collect::<Vec<_>>(),
            [true, false, false, false]
        );
        assert!(db
            .series_status(b, "s")
            .unwrap()
            .episodes
            .iter()
            .all(|e| !e.watched));
        let selected = &known[1].watch_id;
        assert_eq!(
            &db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .entry
                .item
                .id,
            selected
        );
        let (id, _) = db
            .begin_playback(a, "episode", selected, "Two", None)
            .unwrap();
        db.save_playback(id, a, None, (30, 100, 30, false), false)
            .unwrap();
        assert!(db.watch_next_episode(a, "s").unwrap().is_none());
        db.save_playback(id, a, None, (100, 100, 100, true), true)
            .unwrap();
        assert_eq!(
            db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .entry
                .item
                .id,
            known[2].watch_id
        );
    }

    #[test]
    fn adult_channels_never_enter_live_history_even_when_unlocked() {
        let (mut db, a, b) = fixture();
        let ordinary = item("live", "l", "Channel");
        let restricted = item("live", "restricted", "Restricted");
        let mut flagged = item("live", "flagged", "Flagged");
        flagged.raw = r#"{"censored":1}"#.into();
        db.merge_category(
            "portal",
            "live",
            "c",
            &[ordinary.clone(), restricted.clone(), flagged.clone()],
            true,
        )
        .unwrap();
        // Existing history from before the channel was classified must be hidden.
        let old = db
            .begin_session(a, "live", "restricted", "Restricted")
            .unwrap();
        db.checkpoint_session(old, 0, 0, 35, false, true).unwrap();
        let active = db
            .begin_session(a, "live", "restricted", "Restricted")
            .unwrap();
        db.checkpoint_session(active, 0, 0, 35, false, false)
            .unwrap();
        db.category("portal", "live", "adult", "18+ Adult").unwrap();
        db.merge_category("portal", "live", "adult", &[restricted], true)
            .unwrap();
        db.checkpoint_session(active, 0, 0, 60, false, true)
            .unwrap();
        for profile in [a, b] {
            let (normal, _) = db
                .begin_playback(profile, "live", "l", "Channel", None)
                .unwrap();
            db.checkpoint_session(normal, 0, 0, 35, false, true)
                .unwrap();
            for id in ["restricted", "flagged"] {
                let (session, _) = db.begin_playback(profile, "live", id, id, None).unwrap();
                db.checkpoint_session(session, 0, 0, 35, false, false)
                    .unwrap();
                db.checkpoint_session(session, 0, 0, 60, true, true)
                    .unwrap();
                let stored: bool = db
                    .db
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM watch_sessions WHERE id=?1)",
                        [session],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert!(!stored);
            }
            for locked in [true, false] {
                db.with_parental_lock(locked, |db| -> Result<()> {
                    let rows = db.personal_items(profile, PersonalView::LiveHistory, 1)?;
                    assert_eq!(rows.len(), 1);
                    assert_eq!(rows[0].entry.item.id, "l");
                    assert_eq!(
                        db.personal_items(profile, PersonalView::LiveHistory, 20)?
                            .len(),
                        1
                    );
                    assert_eq!(db.entry(profile, "live", "restricted")?.is_some(), !locked);
                    Ok(())
                })
                .unwrap();
            }
        }
        let count:i64=db.db.query_row("SELECT COUNT(*) FROM watch_sessions WHERE kind='live' AND media_id IN ('restricted','flagged')",[],|r|r.get(0)).unwrap();
        assert_eq!(count, 0);
        // Deleting history must never let a late checkpoint target a new lease.
        let next = db.begin_session(a, "live", "l", "Channel").unwrap();
        assert!(next > active && next > old);
        db.checkpoint_session(active, 0, 0, 99, true, true).unwrap();
        let played: i64 = db
            .db
            .query_row(
                "SELECT played FROM watch_sessions WHERE id=?1",
                [next],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(played, 0);
    }

    #[test]
    fn clearing_live_history_is_profile_scoped_and_rewatchable() {
        let (mut db, a, b) = fixture();
        let old = db.begin_session(a, "live", "l", "Channel").unwrap();
        db.checkpoint_session(old, 0, 0, 35, false, false).unwrap();
        let other = db.begin_session(b, "live", "l", "Channel").unwrap();
        db.checkpoint_session(other, 0, 0, 35, false, true).unwrap();
        db.clear_live_history(a, "l").unwrap();
        assert!(db
            .personal_items(a, PersonalView::LiveHistory, 20)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.personal_items(b, PersonalView::LiveHistory, 20)
                .unwrap()
                .len(),
            1
        );
        db.checkpoint_session(old, 0, 0, 60, false, true).unwrap();
        assert!(db
            .personal_items(a, PersonalView::LiveHistory, 20)
            .unwrap()
            .is_empty());
        let new = db.begin_session(a, "live", "l", "Channel").unwrap();
        db.checkpoint_session(new, 0, 0, 35, false, true).unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::LiveHistory, 20)
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn history_resume_and_live_are_separate_and_scoped() {
        let (mut db, a, b) = fixture();
        let short = db.begin_session(a, "movie", "m", "Movie").unwrap();
        db.checkpoint_session(short, 15, 100, 15, false, true)
            .unwrap();
        assert!(db
            .personal_items(a, PersonalView::Recent, 20)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.personal_items(a, PersonalView::Resume, 20).unwrap()[0]
                .entry
                .position,
            15
        );
        assert_eq!(db.resume_progress(a, "movie", "m").unwrap(), Some(0.15));
        assert_eq!(db.resume_progress(b, "movie", "m").unwrap(), None);
        let session = db.begin_session(a, "movie", "m", "Movie").unwrap();
        db.checkpoint_session(session, 55, 100, 40, false, false)
            .unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Recent, 20)
                .unwrap()
                .len(),
            1
        );
        db.checkpoint_session(session, 91, 100, 70, false, true)
            .unwrap();
        assert!(db
            .personal_items(a, PersonalView::Resume, 20)
            .unwrap()
            .is_empty());
        assert_eq!(db.watch_state(a, "movie", "m").unwrap(), Some((91, true)));
        db.checkpoint_session(session, 0, 100, 80, false, true)
            .unwrap();
        assert_eq!(db.watch_state(a, "movie", "m").unwrap(), Some((91, true)));
        let live = db.begin_session(a, "live", "l", "Channel").unwrap();
        db.checkpoint_session(live, 0, 0, 35, false, true).unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::LiveHistory, 20)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.personal_items(a, PersonalView::Recent, 20)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .personal_items(b, PersonalView::Recent, 20)
            .unwrap()
            .is_empty());
        assert!(db
            .personal_items(b, PersonalView::LiveHistory, 20)
            .unwrap()
            .is_empty());
        assert!(db.watch_state(a, "live", "l").unwrap().is_none());
        db.exclude(a, "movie", "c", true).unwrap();
        assert!(db
            .personal_items(a, PersonalView::Recent, 20)
            .unwrap()
            .is_empty());
        db.exclude(a, "movie", "c", false).unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Recent, 20)
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn next_episode_and_bulk_marks_cross_seasons_and_new_episodes_reopen() {
        let (mut db, a, b) = fixture();
        db.cache_series_nodes(
            "portal",
            "s",
            None,
            &[node("1", "Season 1"), node("2", "Season 2")],
        )
        .unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("1"),
            &[node("1", "Episode 1"), node("2", "Episode 2")],
        )
        .unwrap();
        db.cache_series_nodes("portal", "s", Some("2"), &[node("1", "Episode 1")])
            .unwrap();
        let known: Vec<_> = db
            .series_status(a, "s")
            .unwrap()
            .episodes
            .into_iter()
            .map(|e| e.episode)
            .collect();
        db.merge_series("portal", "s", &known, true).unwrap();
        let through = serde_json::json!(["s", "1", "2"]).to_string();
        assert_eq!(
            db.mark_series(a, "s", None, Some(&through), true).unwrap(),
            2
        );
        let adjacent = db
            .adjacent_media(a, "episode", &through, Some("s"), 1)
            .unwrap()
            .unwrap();
        assert_eq!(adjacent.episode.as_ref().unwrap().1, "2");
        let previous = db
            .adjacent_media(a, "episode", &adjacent.entry.item.id, Some("s"), -1)
            .unwrap()
            .unwrap();
        assert_eq!(previous.entry.item.id, through);
        let next = db.next_episode(a, "s").unwrap().unwrap();
        assert_eq!(
            next.episode,
            Some(("s".into(), "2".into(), "1".into(), Some("1".into())))
        );
        assert_eq!(
            db.next_episode(b, "s").unwrap().unwrap().episode.unwrap().1,
            "1"
        );
        db.add_watch_next(a, "s").unwrap();
        db.mark_series(a, "s", None, None, true).unwrap();
        assert!(db.series_status(a, "s").unwrap().caught_up());
        assert!(db.query(a, "series", None, "", Sort::Name, 20, 0).unwrap()[0].watched);
        assert!(!db.query(b, "series", None, "", Sort::Name, 20, 0).unwrap()[0].watched);
        assert!(db.search(a, "Show", 20, 0).unwrap()[0].watched);
        assert!(db
            .personal_items(a, PersonalView::ContinueSeries, 20)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.tracked_watch_next_series(a).unwrap(),
            vec!["s".to_owned()]
        );
        assert!(db.tracked_watch_next_series(b).unwrap().is_empty());
        db.cache_series_nodes(
            "portal",
            "s",
            Some("2"),
            &[node("1", "Episode 1"), node("2", "New")],
        )
        .unwrap();
        assert!(!db.series_status(a, "s").unwrap().caught_up());
        assert!(!db.query(a, "series", None, "", Sort::Name, 20, 0).unwrap()[0].watched);
        assert_eq!(
            db.next_episode(a, "s").unwrap().unwrap().episode.unwrap().2,
            "2"
        );
        assert_eq!(
            db.personal_items(a, PersonalView::ContinueSeries, 20)
                .unwrap()
                .len(),
            1
        );
        let id = serde_json::json!(["s", "2", "2"]).to_string();
        let session = db.begin_session(a, "episode", &id, "New").unwrap();
        db.checkpoint_session(session, 45, 100, 45, false, true)
            .unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Resume, 20).unwrap()[0]
                .episode
                .as_ref()
                .unwrap()
                .2,
            "2"
        );
        db.exclude(a, "series", "c", true).unwrap();
        assert!(db
            .adjacent_media(a, "episode", &through, Some("s"), 1)
            .unwrap()
            .is_none());
        assert!(db.next_episode(a, "s").unwrap().is_none());
        assert!(db
            .personal_items(a, PersonalView::Resume, 20)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.watch_state(a, "episode", &id).unwrap(),
            Some((45, false))
        );
    }
    #[test]
    fn explicitly_added_series_is_profile_scoped_and_does_not_change_watch_state() {
        let (mut db, a, b) = fixture();
        db.cache_series_nodes("portal", "s", None, &[node("1", "Season 1")])
            .unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("1"),
            &[node("1", "One"), node("2", "Two")],
        )
        .unwrap();
        assert!(!db.watch_next_tracked(a, "s").unwrap());
        assert!(db
            .personal_items(a, PersonalView::ContinueSeries, 20)
            .unwrap()
            .is_empty());
        db.add_watch_next(a, "s").unwrap();
        assert!(db.watch_next_tracked(a, "s").unwrap());
        assert_eq!(
            db.personal_items(a, PersonalView::ContinueSeries, 20)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .episode
                .unwrap()
                .2,
            "1"
        );
        assert!(db
            .series_status(a, "s")
            .unwrap()
            .episodes
            .iter()
            .all(|e| !e.watched));
        assert!(db
            .personal_items(b, PersonalView::ContinueSeries, 20)
            .unwrap()
            .is_empty());
        db.set_watch_next_hidden(a, "s", true).unwrap();
        assert!(db
            .personal_items(a, PersonalView::ContinueSeries, 20)
            .unwrap()
            .is_empty());
        db.add_watch_next(a, "s").unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::ContinueSeries, 20)
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn watch_next_toggles_with_only_the_latest_season_cached() {
        let (mut db, a, b) = fixture();
        db.add_watch_next(a, "s").unwrap();
        assert!(!db.catch_up_watch_next(a, "s").unwrap());
        db.cache_series_nodes(
            "portal",
            "s",
            None,
            &[node("1", "Season 1"), node("2", "Season 2")],
        )
        .unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("2"),
            &[node("1", "Previous"), node("2", "Latest")],
        )
        .unwrap();
        let status = db.series_status(a, "s").unwrap();
        assert!(!status.complete);
        let previous = &status.episodes[0].episode.watch_id;
        let latest = &status.episodes[1].episode.watch_id;
        db.mark(a, "episode", previous, true).unwrap();
        assert_eq!(
            &db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .entry
                .item
                .id,
            latest
        );
        assert!(db.catch_up_watch_next(a, "s").unwrap());
        assert!(db.watch_next_episode(a, "s").unwrap().is_none());
        assert!(!db.series_complete(a, "s").unwrap());
        assert_eq!(db.watch_state(b, "episode", latest).unwrap(), None);
        db.mark(a, "episode", latest, false).unwrap();
        assert_eq!(
            &db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .entry
                .item
                .id,
            latest
        );
        db.mark(a, "episode", latest, true).unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("2"),
            &[node("1", "Previous"), node("2", "Latest"), node("3", "New")],
        )
        .unwrap();
        assert_eq!(
            db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .episode
                .unwrap()
                .2,
            "3"
        );
        assert!(!db.series_complete(a, "s").unwrap());
    }
    #[test]
    fn watch_next_opt_out_and_catch_up_are_independent_and_scoped() {
        let (mut db, a, b) = fixture();
        db.cache_series_nodes("portal", "s", None, &[node("1", "Season 1")])
            .unwrap();
        db.cache_series_nodes(
            "portal",
            "s",
            Some("1"),
            &[node("1", "One"), node("2", "Two")],
        )
        .unwrap();
        let known: Vec<_> = db
            .series_status(a, "s")
            .unwrap()
            .episodes
            .into_iter()
            .map(|e| e.episode)
            .collect();
        db.merge_series("portal", "s", &known, true).unwrap();
        db.add_watch_next(a, "s").unwrap();
        assert!(db.watch_next_episode(b, "s").unwrap().is_none());
        db.add_watch_next(b, "s").unwrap();
        assert!(db.catch_up_watch_next(a, "s").unwrap());
        assert!(db.watch_next_episode(a, "s").unwrap().is_none());
        assert!(!db.series_status(a, "s").unwrap().episodes[0].watched);
        assert!(db.watch_next_episode(b, "s").unwrap().is_some());
        db.cache_series_nodes(
            "portal",
            "s",
            Some("1"),
            &[node("1", "One"), node("2", "Two"), node("3", "Three")],
        )
        .unwrap();
        assert_eq!(
            db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .episode
                .unwrap()
                .2,
            "3"
        );
        db.set_watch_next_hidden(a, "s", true).unwrap();
        assert!(db
            .personal_items(a, PersonalView::ContinueSeries, 20)
            .unwrap()
            .is_empty());
        assert!(db.watch_next_episode(a, "s").unwrap().is_none());
        db.mark(a, "episode", &known[0].watch_id, true).unwrap();
        assert!(db.watch_next_episode(a, "s").unwrap().is_none());
        db.set_watch_next_hidden(a, "s", false).unwrap();
        assert_eq!(
            db.watch_next_episode(a, "s")
                .unwrap()
                .unwrap()
                .episode
                .unwrap()
                .2,
            "3"
        );
    }
    #[test]
    fn collection_migration_is_profile_owned_and_does_not_resurrect_removed_favorites() {
        let (mut db, a, b) = fixture();
        let c = db.create_collection(a, "Saved").unwrap();
        db.set_collection_member(a, c, "movie", "m", true).unwrap();
        db.migrate_collection_favorites("portal").unwrap();
        assert_eq!(
            db.server_favorite_entries(a, None, false, 20, 0)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .server_favorite_entries(b, None, false, 20, 0)
            .unwrap()
            .is_empty());
        db.favorite(a, "movie", "m", false).unwrap();
        db.migrate_collection_favorites("portal").unwrap();
        assert!(db
            .server_favorite_entries(a, None, false, 20, 0)
            .unwrap()
            .is_empty());
    }
    #[test]
    fn indexed_server_favorites_match_provider_video_ids_and_keep_scope() {
        let mut db = Library::memory().unwrap();
        db.enable_server_favorites();
        let p = db.profile("portal", "Default").unwrap();
        let other = db.profile("other", "Default").unwrap();
        let mut movie = item("movie", "catalog-movie", "Movie");
        movie.raw = r#"{"movie_id":"700"}"#.into();
        let mut series = item("series", "catalog-series", "Series");
        series.raw = r#"{"video_id":"900"}"#.into();
        db.cache_portal_favorites(
            "portal",
            true,
            &["700".into(), "900".into()],
            &[(movie.clone(), vec![]), (series.clone(), vec![])],
        )
        .unwrap();
        assert_eq!(
            db.portal_favorites_fresh("portal", true).unwrap(),
            Some(true)
        );
        assert_eq!(db.portal_favorites_fresh("other", true).unwrap(), None);
        let second = db.profile("portal", "Other profile").unwrap();
        assert!(db
            .server_favorite_entries(p, None, false, 100, 0)
            .unwrap()
            .is_empty());
        assert!(db.import_portal_favorites("portal", p, true).unwrap());
        assert!(!db.needs_favorite_import("portal", true).unwrap());
        for (kind, id) in [("movie", "catalog-movie"), ("series", "catalog-series")] {
            let rows = db
                .server_favorite_entries(p, Some(kind), false, 100, 0)
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].item.id, id);
            assert!(rows[0].favorite);
            assert!(!rows[0].portal_favorite);
            assert_eq!(
                db.server_favorite_entries(second, Some(kind), false, 100, 0)
                    .unwrap()
                    .len(),
                1
            );
            assert!(db
                .server_favorite_entries(other, Some(kind), false, 100, 0)
                .unwrap()
                .is_empty());
        }
        assert_eq!(
            db.server_favorite_entries(p, None, false, 1, 1)
                .unwrap()
                .len(),
            1
        );
        db.favorite(second, "movie", "catalog-movie", true).unwrap();
        db.favorite(p, "movie", "catalog-movie", false).unwrap();
        assert!(db
            .desired_portal_favorites("portal", true)
            .unwrap()
            .unwrap()
            .contains("700"));
        db.favorite(second, "movie", "catalog-movie", false)
            .unwrap();
        assert_eq!(
            db.desired_portal_favorites("portal", true)
                .unwrap()
                .unwrap(),
            ["900".to_owned()].into_iter().collect()
        );
        let query=format!("EXPLAIN QUERY PLAN SELECT m.id FROM portal_favorites pf
            CROSS JOIN media m INDEXED BY media_provider_video ON m.account=pf.account AND m.kind IN ('movie','series') AND {SERIES_ID}=+pf.id
            WHERE pf.account=?1 AND pf.scope='vod'");
        let mut stmt = db.db.prepare(&query).unwrap();
        let plan = stmt
            .query_map(["portal"], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.contains("media_provider_video") && line.contains("<expr>=?")),
            "{plan:?}"
        );
    }
    #[test]
    fn portal_favorites_fill_an_empty_catalog_and_respect_profile_visibility() {
        let mut db = Library::memory().unwrap();
        let profile = db.profile("portal", "Default").unwrap();
        let other = db.profile("other", "Default").unwrap();
        let movie = Item {
            id: "10".into(),
            kind: "movie".into(),
            parent: None,
            title: "Favourite title".into(),
            raw: r#"{"movie_id":"20"}"#.into(),
            added: None,
        };
        db.cache_portal_favorites(
            "portal",
            true,
            &["20".into()],
            &[(movie.clone(), vec!["3".into()])],
        )
        .unwrap();
        assert!(!db.category_synced("portal", "movie", "3").unwrap());
        assert!(db.entry(profile, "movie", "10").unwrap().is_some());
        let rows = db
            .query_favorites(profile, "movie", "", Sort::Name, 100, 0)
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].favorite);
        assert!(rows[0].portal_favorite);
        assert!(
            db.entry(profile, "movie", "10")
                .unwrap()
                .unwrap()
                .portal_favorite
        );
        assert!(
            db.personal_items(profile, PersonalView::AllFavorites, 100)
                .unwrap()[0]
                .entry
                .portal_favorite
        );
        assert!(db
            .personal_items(other, PersonalView::AllFavorites, 100)
            .unwrap()
            .is_empty());
        db.register_categories(
            "portal",
            profile,
            "movie",
            vec![("3".into(), "Movies".into())],
        )
        .unwrap();
        db.cache_portal_favorites("portal", true, &["20".into()], &[(movie, vec!["3".into()])])
            .unwrap();
        assert!(db.search(profile, "Favourite title", 100, 0).unwrap()[0].portal_favorite);
        db.favorite(profile, "movie", "10", true).unwrap();
        assert_eq!(
            db.personal_items(profile, PersonalView::AllFavorites, 100)
                .unwrap()
                .len(),
            1
        );
        db.exclude(profile, "movie", "3", true).unwrap();
        assert!(db
            .query_favorites(profile, "movie", "", Sort::Name, 100, 0)
            .unwrap()
            .is_empty());
        assert!(db
            .personal_items(profile, PersonalView::AllFavorites, 100)
            .unwrap()
            .is_empty());
        db.exclude(profile, "movie", "3", false).unwrap();
        db.replace_portal_favorites("portal", true, &[]).unwrap();
        assert!(db
            .personal_items(profile, PersonalView::PortalFavorites, 100)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.personal_items(profile, PersonalView::AllFavorites, 100)
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn profile_reads_do_not_expand_unrelated_series() {
        let (mut db, a, b) = fixture();
        // A large provider snapshot with many unrelated series and episodes.
        db.db.execute_batch("
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
            INSERT INTO media(account,kind,id,title,raw) SELECT 'portal','series','bulk-'||i,'Unrelated show','{}' FROM n;
            INSERT INTO membership(account,kind,id,category)
                SELECT account,kind,id,'c' FROM media WHERE kind='series' AND id LIKE 'bulk-%';
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<50000)
            INSERT INTO series_episodes(account,series,season,id,title,season_order,episode_order)
                SELECT 'portal','bulk-'||((i-1)%5000+1),'1',CAST(i AS TEXT),'Unrelated episode',1,i FROM n;
            INSERT INTO episode_identity(account,series,season,id,watch_id)
                SELECT account,series,season,id,json_array(series,season,id) FROM series_episodes;
            INSERT INTO series_episodes VALUES('portal','s','1','2','Selected episode',1,2);
            INSERT INTO episode_identity VALUES('portal','s','1','2',json_array('s','1','2'));
        ").unwrap();
        let c = db.create_collection(a, "Small list").unwrap();
        let start = std::time::Instant::now();
        assert!(db
            .personal_items(a, PersonalView::Collection(c), 500)
            .unwrap()
            .is_empty());
        db.set_collection_member(a, c, "movie", "m", true).unwrap();
        db.set_collection_member(a, c, "series", "s", true).unwrap();
        let episode_id = serde_json::json!(["s", "1", "2"]).to_string();
        db.set_collection_member(a, c, "episode", &episode_id, true)
            .unwrap();
        let items = db
            .personal_items(a, PersonalView::Collection(c), 500)
            .unwrap();
        assert_eq!(
            items
                .iter()
                .map(|row| row.entry.item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["m", "s", episode_id.as_str()]
        );
        assert_eq!(items[2].episode.as_ref().unwrap().2, "2");
        assert_eq!(
            db.personal_items(a, PersonalView::Collection(c), 1)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .personal_items(b, PersonalView::Collection(c), 500)
            .unwrap()
            .is_empty());
        db.exclude(a, "series", "c", true).unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Collection(c), 500)
                .unwrap()
                .len(),
            1
        );
        // Generous guard against the original catalog x hierarchy join; setup is excluded.
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "collection queries exceeded five seconds: {:?}",
            start.elapsed()
        );

        let mut alias = item("movie", "alias", "Provider series");
        alias.raw = r#"{"is_series":1,"movie_id":"s"}"#.into();
        db.merge_category("portal", "movie", "c", &[alias], true)
            .unwrap();
        let legacy_id = "legacy/2";
        db.db
            .execute(
                "UPDATE episode_identity SET watch_id=?1 WHERE account='portal' AND watch_id=?2",
                params![legacy_id, episode_id],
            )
            .unwrap();
        let session = db
            .begin_session(a, "episode", legacy_id, "Selected episode")
            .unwrap();
        db.checkpoint_session(session, 40, 100, 40, false, true)
            .unwrap();
        let start = std::time::Instant::now();
        for view in [PersonalView::Recent, PersonalView::Resume] {
            let rows = db.personal_items(a, view, 50).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].entry.item.id, legacy_id);
            assert_eq!(
                rows[0].entry.item.title,
                "Provider series · Selected episode"
            );
            assert!(db.personal_items(b, view, 50).unwrap().is_empty());
        }
        assert!(db
            .personal_items(a, PersonalView::ContinueSeries, 50)
            .unwrap()
            .is_empty());
        db.add_watch_next(a, "s").unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::ContinueSeries, 50)
                .unwrap()[0]
                .entry
                .item
                .id,
            "alias"
        );
        assert!(db
            .personal_items(b, PersonalView::ContinueSeries, 50)
            .unwrap()
            .is_empty());
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "history queries exceeded five seconds: {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn local_and_portal_favorites_collections_preferences_and_deletion_are_isolated() {
        let (mut db, a, b) = fixture();
        db.favorite(a, "movie", "m", true).unwrap();
        db.replace_portal_favorites("portal", false, &["l".into()])
            .unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Favorites, 20)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .personal_items(b, PersonalView::Favorites, 20)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.personal_items(b, PersonalView::PortalFavorites, 20)
                .unwrap()
                .len(),
            1
        );
        let c = db.collection(a, "My list").unwrap();
        db.set_collection_member(a, c, "movie", "m", true).unwrap();
        db.set_collection_member(a, c, "live", "l", true).unwrap();
        assert!(db.set_collection_member(b, c, "series", "s", true).is_err());
        db.move_collection_item(a, c, "live", "l", true).unwrap();
        assert_eq!(
            db.personal_items(a, PersonalView::Collection(c), 20)
                .unwrap()[0]
                .entry
                .item
                .id,
            "l"
        );
        assert!(db
            .personal_items(b, PersonalView::Collection(c), 20)
            .unwrap()
            .is_empty());
        db.rename_collection(a, c, "Renamed").unwrap();
        assert_eq!(db.collections(a).unwrap()[0].name, "Renamed");
        db.set_preference(a, "catalog_sort", "4").unwrap();
        assert_eq!(
            db.preference(a, "catalog_sort").unwrap().as_deref(),
            Some("4")
        );
        assert!(db.preference(b, "catalog_sort").unwrap().is_none());
        db.rename_profile("portal", b, "Other").unwrap();
        assert!(db.delete_profile("portal", a, a).is_err());
        db.delete_profile("portal", b, a).unwrap();
        assert_eq!(db.profiles("portal").unwrap().len(), 1);
        db.delete_collection(a, c).unwrap();
        assert!(db.collections(a).unwrap().is_empty());
        assert_eq!(
            db.personal_items(a, PersonalView::Favorites, 20)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.personal_items(a, PersonalView::PortalFavorites, 20)
                .unwrap()
                .len(),
            1
        );
    }
}

#[cfg(test)]
mod collection_crud_tests {
    use super::*;
    #[test]
    fn collection_creation_is_profile_scoped_and_rejects_empty_names() {
        let db = Library::memory().unwrap();
        let first = db.profile("portal", "First").unwrap();
        let second = db.profile("portal", "Second").unwrap();
        assert!(db.create_collection(first, "  ").is_err());
        let id = db.create_collection(first, "  Favourites  ").unwrap();
        assert_eq!(db.collections(first).unwrap()[0].name, "Favourites");
        assert!(db.collections(second).unwrap().is_empty());
        assert_ne!(id, db.create_collection(second, "Favourites").unwrap());
    }
}

#[cfg(test)]
mod profile_restore_tests {
    use super::*;

    #[test]
    fn name_configured_connection_can_rename_base_without_losing_identity() {
        let mut db = Library::memory().unwrap();
        let base = db
            .resolve_connection_profile("portal", "client", "Original")
            .unwrap();
        let child = db
            .create_connection_profile("portal", "client", base.id, "Child")
            .unwrap()
            .unwrap();
        assert!(db
            .rename_connection_profile("portal", "client", base.id, base.id, "Renamed")
            .unwrap());
        let restored = db
            .resolve_connection_profile("portal", "client", "Original")
            .unwrap();
        assert_eq!(restored.id, base.id);
        assert_eq!(restored.name, "Renamed");
        assert_eq!(
            db.connection_profiles("portal", "client", base.id)
                .unwrap()
                .len(),
            2
        );
        assert!(!db
            .rename_connection_profile("portal", "other", base.id, child.id, "Forbidden")
            .unwrap());
        assert!(!db
            .rename_connection_profile("portal", "client", base.id, base.id, "Child")
            .unwrap());
    }

    #[test]
    fn profile_restore_uses_stable_identity_after_rename_but_never_across_accounts() {
        let db = Library::memory().unwrap();
        let first = db.profile("first", "Original").unwrap();
        db.rename_profile("first", first, "Renamed").unwrap();
        let restored = db
            .resolve_profile("first", Some(first), "Original")
            .unwrap();
        assert_eq!(restored.id, first);
        assert_eq!(restored.name, "Renamed");
        assert_eq!(db.profiles("first").unwrap().len(), 1);
        let other = db
            .resolve_profile("second", Some(first), "Original")
            .unwrap();
        assert_ne!(other.id, first);
        assert_eq!(db.profile_account(other.id).unwrap(), "second");
        assert_eq!(
            db.resolve_profile("second", None, " ").unwrap().name,
            "Default"
        );
    }
}

#[cfg(test)]
mod retention_tests {
    use super::*;
    #[test]
    fn pruning_keeps_recency_progress_and_active_sessions() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("account", "Default").unwrap();
        db.category("account", "live", "general", "General")
            .unwrap();
        db.merge_category(
            "account",
            "live",
            "general",
            &[Item {
                id: "channel".into(),
                kind: "live".into(),
                title: "Channel".into(),
                parent: None,
                raw: "{}".into(),
                added: None,
            }],
            true,
        )
        .unwrap();
        let old = db.begin_session(p, "movie", "one", "One").unwrap();
        db.checkpoint_session(old, 45, 100, 45, false, true)
            .unwrap();
        let live = db.begin_session(p, "live", "channel", "Channel").unwrap();
        db.checkpoint_session(live, 0, 0, 40, false, true).unwrap();
        let active = db.begin_session(p, "movie", "two", "Two").unwrap();
        db.db
            .execute(
                "UPDATE watch_sessions SET ended=unixepoch()-2678400 WHERE id IN (?1,?2)",
                params![old, live],
            )
            .unwrap();
        assert_eq!(db.prune_watch_sessions().unwrap(), 2);
        assert_eq!(
            db.watch_state(p, "movie", "one").unwrap(),
            Some((45, false))
        );
        assert_eq!(
            db.db
                .query_row(
                    "SELECT COUNT(*) FROM watch_recency WHERE profile=?1 AND last IS NOT NULL",
                    [p],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            2
        );
        assert_eq!(
            db.db
                .query_row(
                    "SELECT COUNT(*) FROM watch_sessions WHERE id=?1",
                    [active],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        db.clear_live_history(p, "channel").unwrap();
        assert_eq!(
            db.db
                .query_row(
                    "SELECT COUNT(*) FROM watch_recency WHERE profile=?1 AND kind='live'",
                    [p],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert!(db.begin_session(p, "movie", "one", "One").unwrap() > active);
    }

    #[test]
    fn history_pages_filter_before_limiting_and_preserve_profile_scope() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("account", "Default").unwrap();
        let other = db.profile("account", "Other").unwrap();
        db.category("account", "movie", "general", "General")
            .unwrap();
        let movies: Vec<Item> = (0..120)
            .map(|n| Item {
                id: format!("{n:03}"),
                kind: "movie".into(),
                title: format!("Movie {n}"),
                parent: None,
                raw: "{}".into(),
                added: None,
            })
            .collect();
        db.merge_category("account", "movie", "general", &movies, true)
            .unwrap();
        for movie in &movies {
            let id = db
                .begin_session(p, "movie", &movie.id, &movie.title)
                .unwrap();
            db.checkpoint_session(id, 40, 100, 40, false, true).unwrap();
        }
        let mut ids = std::collections::HashSet::new();
        for (offset, count) in [(0, 50), (50, 50), (100, 20)] {
            let rows = db
                .personal_items_page(p, PersonalView::Recent, 50, offset, Some("movie"))
                .unwrap();
            assert_eq!(rows.len(), count);
            for row in rows {
                assert!(ids.insert(row.entry.item.id));
            }
        }
        assert_eq!(ids.len(), 120);
        assert!(db
            .personal_items_page(other, PersonalView::Recent, 50, 0, Some("movie"))
            .unwrap()
            .is_empty());
        assert!(db
            .personal_items_page(p, PersonalView::Recent, 50, 0, Some("episode"))
            .unwrap()
            .is_empty());
        db.exclude(p, "movie", "general", true).unwrap();
        assert!(db
            .personal_items_page(p, PersonalView::Recent, 50, 0, Some("movie"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn episode_history_and_resume_carry_parent_series_raw() {
        let mut db = Library::memory().unwrap();
        let p = db.profile("account", "Default").unwrap();
        db.category("account", "series", "5", "Series").unwrap();
        let direct_raw =
            serde_json::json!({"id":"direct","screenshot_uri":"/direct.png"}).to_string();
        let aliased_raw = serde_json::json!({"id":"catalog-aliased","movie_id":"aliased","screenshot_uri":"/aliased.png"}).to_string();
        db.merge_category(
            "account",
            "series",
            "5",
            &[
                Item {
                    id: "direct".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Direct".into(),
                    raw: direct_raw.clone(),
                    added: None,
                },
                Item {
                    id: "catalog-aliased".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Aliased".into(),
                    raw: aliased_raw.clone(),
                    added: None,
                },
            ],
            true,
        )
        .unwrap();
        for (series, watch_id) in [
            ("direct", r#"["direct","1","1"]"#),
            ("aliased", r#"["aliased","1","1"]"#),
        ] {
            db.merge_series(
                "account",
                series,
                &[EpisodeRecord {
                    season: "1".into(),
                    id: "1".into(),
                    watch_id: watch_id.into(),
                    title: "Ep 1".into(),
                    season_order: 0,
                    episode_order: 0,
                }],
                true,
            )
            .unwrap();
            let session = db.begin_session(p, "episode", watch_id, "Ep 1").unwrap();
            db.checkpoint_session(session, 45, 100, 45, false, true)
                .unwrap();
        }
        for view in [PersonalView::Resume, PersonalView::Recent] {
            let rows = db.personal_items_page(p, view, 50, 0, None).unwrap();
            assert_eq!(rows.len(), 2);
            let raw_by_series: std::collections::HashMap<_, _> = rows
                .into_iter()
                .map(|row| (row.episode.unwrap().0, row.entry.item.raw))
                .collect();
            assert_eq!(
                raw_by_series.get("direct").map(String::as_str),
                Some(direct_raw.as_str())
            );
            assert_eq!(
                raw_by_series.get("aliased").map(String::as_str),
                Some(aliased_raw.as_str())
            );
        }
    }
}
