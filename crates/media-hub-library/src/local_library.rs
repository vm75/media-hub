//! Persistent local library index backed by the existing catalog tables.
//!
//! Each logical account owns an isolated namespace (`catalog-v1/<hash>/local`)
//! so local IDs and watch progress never collide with or reset across portal changes.
use super::*;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct LocalCategory {
    pub id:String, pub label:String, pub kind:String, pub path:std::path::PathBuf, pub revision:i64,
}

fn apply_local_edit(db:&Connection, ns:&str, kind:&str, id:&str) -> Result<()> {
    db.execute("UPDATE media AS m SET title=coalesce(json_extract(e.patch,'$.title'),e.title),
        raw=json_patch(e.raw,json_remove(e.patch,'$.title')) FROM local_edits e
        WHERE m.account=?1 AND m.kind=?2 AND m.id=?3
        AND e.account=m.account AND e.kind=m.kind AND e.id=m.id",params![ns,kind,id])?;
    db.execute("UPDATE metadata SET payload=(SELECT raw FROM media WHERE account=?1 AND kind=?2 AND id=?3),
        updated=unixepoch() WHERE account=?1 AND kind=?2 AND id=?3",params![ns,kind,id])?;
    Ok(())
}

impl Library {
    pub fn season_number(&self, profile:i64, series:&str, season:&str)->Result<Option<String>> {
        self.db.query_row("SELECT number FROM series_nodes WHERE account=(SELECT account FROM profiles WHERE id=?1)
            AND series=?2 AND season='' AND id=?3",params![profile,series,season],|r|r.get(0)).optional().map(Option::flatten)
    }

    pub fn local_edit_art_files(&self, ns: &str, kind: &str, root: &str) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare(
            "SELECT e.poster, e.backdrop FROM local_edits e
             JOIN membership m USING(account, kind, id)
             WHERE e.account=?1 AND e.kind=?2 AND m.category=?3",
        )?;
        let rows = stmt.query_map(params![ns, kind, root], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        let mut files = Vec::new();
        for row in rows {
            let (poster, backdrop) = row?;
            if let Some(p) = poster {
                files.push(p);
            }
            if let Some(b) = backdrop {
                files.push(b);
            }
        }
        Ok(files)
    }

    pub fn local_edit(&self, ns:&str, kind:&str, id:&str, changes:Option<Value>)->Result<(Option<Value>, Vec<String>)> {
        let tx=self.db.unchecked_transaction()?;
        let Some((title,raw,patch,old_poster,old_backdrop))=tx.query_row(
            "SELECT coalesce(e.title,m.title),coalesce(e.raw,m.raw),coalesce(e.patch,'{}'),e.poster,e.backdrop
             FROM media m LEFT JOIN local_edits e USING(account,kind,id)
             WHERE m.account=?1 AND m.kind=?2 AND m.id=?3",params![ns,kind,id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,Option<String>>(4)?))).optional()? else{return Ok((None, Vec::new()))};
        let mut edits:Value=serde_json::from_str(&patch).map_err(|_|rusqlite::Error::InvalidQuery)?;
        edits["poster"]=json!(old_poster.is_some());
        edits["backdrop"]=json!(old_backdrop.is_some());
        if let Some(mut changes)=changes {
            let fields=changes.as_object_mut().ok_or(rusqlite::Error::InvalidQuery)?;
            let mut removed = Vec::new();
            let resolve_art = |val: Option<Value>, old: Option<String>, removed: &mut Vec<String>| -> Option<String> {
                match val {
                    Some(Value::Bool(true)) => old,
                    Some(Value::String(s)) => {
                        if let Some(prev) = old {
                            if prev != s {
                                removed.push(prev);
                            }
                        }
                        Some(s)
                    }
                    _ => {
                        if let Some(prev) = old {
                            removed.push(prev);
                        }
                        None
                    }
                }
            };
            let new_poster = resolve_art(fields.remove("poster"), old_poster, &mut removed);
            let new_backdrop = resolve_art(fields.remove("backdrop"), old_backdrop, &mut removed);
            if changes.as_object().is_some_and(|o| o.is_empty()) && new_poster.is_none() && new_backdrop.is_none() {
                tx.execute("DELETE FROM local_edits WHERE account=?1 AND kind=?2 AND id=?3", params![ns, kind, id])?;
                tx.execute("UPDATE media SET title=?4, raw=?5 WHERE account=?1 AND kind=?2 AND id=?3", params![ns, kind, id, title, raw])?;
                tx.execute("UPDATE metadata SET payload=?4, updated=unixepoch() WHERE account=?1 AND kind=?2 AND id=?3", params![ns, kind, id, raw])?;
            } else {
                tx.execute("INSERT OR REPLACE INTO local_edits VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![ns,kind,id,title,raw,changes.to_string(),new_poster,new_backdrop])?;
                apply_local_edit(&tx,ns,kind,id)?;
            }
            tx.commit()?;
            return Ok((Some(json!({})), removed));
        }
        let mut base:Value=serde_json::from_str(&raw).map_err(|_|rusqlite::Error::InvalidQuery)?;
        base["title"]=json!(title);
        Ok((Some(json!({"base":base,"edits":edits})), Vec::new()))
    }

    pub fn edited_art(&self,ns:&str,kind:&str,id:&str,role:&str)->Result<Option<(String,String)>> {
        self.db.query_row("SELECT category,CASE ?4 WHEN 'poster' THEN poster WHEN 'backdrop' THEN backdrop END AS image
            FROM local_edits JOIN membership USING(account,kind,id)
            WHERE account=?1 AND kind=?2 AND id=?3 AND image IS NOT NULL",params![ns,kind,id,role],
            |r|Ok((r.get(0)?,r.get(1)?))).optional()
    }
}

impl Library {
    // Before v33 local playback wrote to the active portal profile. Move only
    // keys present in the old local index and absent from that portal.
    pub fn migrate_local_playback(&mut self,account:&str,logical_account:&str)->Result<()>{
        if self.local_imported(account)?{return Ok(())}
        let ns=local_library_namespace(account);
        let rows={
            let mut stmt=self.db.prepare("SELECT COALESCE(pm.logical_profile,p.id),p.id,w.kind,w.id
                FROM profiles p LEFT JOIN catalog_profile_map pm ON pm.profile=p.id
                JOIN profiles logical ON logical.id=COALESCE(pm.logical_profile,p.id)
                JOIN watch w ON w.profile=p.id
                WHERE logical.account=?1 AND p.account!=?2 AND (
                    (w.kind='movie' AND EXISTS(SELECT 1 FROM media WHERE account=?2 AND kind='movie' AND id=w.id)
                        AND NOT EXISTS(SELECT 1 FROM media WHERE account=p.account AND kind='movie' AND id=w.id))
                    OR (w.kind='episode' AND EXISTS(SELECT 1 FROM episode_identity WHERE account=?2 AND watch_id=w.id)
                        AND NOT EXISTS(SELECT 1 FROM episode_identity WHERE account=p.account AND watch_id=w.id)))
                ORDER BY w.last_played DESC")?;
            let rows=stmt.query_map(params![logical_account,ns],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
            rows.collect::<Result<Vec<_>>>()?
        };
        for (logical,old,kind,id) in rows {
            let profile=self.catalog_profile(logical_account,&ns,logical)?;
            let tx=self.db.transaction()?;
            for (table,col) in [("watch","id"),("watch_recency","media_id"),("watch_sessions","media_id"),("watch_delivery","id")]{
                tx.execute(&format!("UPDATE OR IGNORE {table} SET profile=?1 WHERE profile=?2 AND kind=?3 AND {col}=?4"),params![profile,old,kind,id])?;
            }
            tx.commit()?;
        }
        Ok(())
    }
    pub fn local_imported(&self, account:&str)->Result<bool>{
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM local_imports WHERE account=?1)",[account],|r|r.get(0))
    }
    pub fn import_local_categories(&self,account:&str,roots:&[LocalCategory],access:&[(&str,u8)])->Result<()> {
        let tx=self.db.unchecked_transaction()?;
        if tx.execute("INSERT OR IGNORE INTO local_imports VALUES(?1)",[account])?==0{return Ok(())}
        for root in roots {
            tx.execute("INSERT INTO local_categories(account,id,label,kind,path) VALUES(?1,?2,?3,?4,?5)",params![account,root.id,root.label,root.kind,root.path.to_str().ok_or(rusqlite::Error::InvalidQuery)?])?;
        }
        for (client,level) in access {
            tx.execute("INSERT OR IGNORE INTO local_access VALUES(?1,?2,?3)",params![account,client,level])?;
        }
        tx.commit()
    }
    pub fn local_categories(&self,account:&str)->Result<Vec<LocalCategory>> {
        let mut stmt=self.db.prepare("SELECT id,label,kind,path,revision FROM local_categories WHERE account=?1 ORDER BY rowid")?;
        let rows=stmt.query_map([account],|r|Ok(LocalCategory{id:r.get(0)?,label:r.get(1)?,kind:r.get(2)?,path:r.get::<_,String>(3)?.into(),revision:r.get(4)?}))?;
        rows.collect()
    }
    pub fn edit_category(&self,account:&str,root:&LocalCategory,remove:bool)->Result<bool>{
        let path=root.path.to_str().ok_or(rusqlite::Error::InvalidQuery)?;
        let changed=if remove {
            self.db.execute("DELETE FROM local_categories WHERE account=?1 AND id=?2 AND revision=?3",params![account,root.id,root.revision])?
        }else if root.revision==0{
            self.db.execute("INSERT INTO local_categories(account,id,label,kind,path) VALUES(?1,?2,?3,?4,?5)",params![account,root.id,root.label,root.kind,path])?
        }else{
            self.db.execute("UPDATE local_categories SET label=?3,kind=?4,path=?5,revision=revision+1 WHERE account=?1 AND id=?2 AND revision=?6",params![account,root.id,root.label,root.kind,path,root.revision])?
        };
        Ok(changed==1)
    }
    pub fn local_access(&self,account:&str,client:&str)->Result<u8>{
        self.db.query_row("SELECT COALESCE((SELECT level FROM local_access WHERE account=?1 AND client=?2),0)",params![account,client],|r|r.get(0))
    }
    pub fn set_local_access(&self,account:&str,client:&str,level:u8)->Result<()> {
        self.db.execute("INSERT INTO local_access VALUES(?1,?2,?3) ON CONFLICT(account,client) DO UPDATE SET level=excluded.level",params![account,client,level])?;
        Ok(())
    }
}

pub fn local_library_namespace(account: &str) -> String {
    format!("{}local", catalog_namespace_prefix(account))
}

#[derive(Clone, Debug, Default)]
pub struct LocalRootState {
    pub account: String,
    pub root: String,
    pub kind: String,
    pub dev: u64,
    pub ino: u64,
    pub available: bool,
    pub generation: u64,
    pub count: u64,
    pub examined: u64,
    pub skipped: u64,
    pub last_success: Option<i64>,
    pub code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LocalMediaFile {
    pub root: String,
    pub path: String,
    pub kind: String,
    pub role: String,
    pub item_id: String,
    pub parent_id: String,
    pub season_id: String,
    pub version_id: String,
    pub label: String,
    pub mime: String,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub modified: i64,
    pub sidecar: String,
}

#[derive(Clone, Debug)]
pub struct LocalCatalogItem {
    pub id: String,
    pub title: String,
    pub metadata: String,
}

#[derive(Clone, Debug)]
pub struct LocalSeasonRow {
    pub show_id: String,
    pub season_id: String,
    pub title: String,
    pub number: String,
    pub rank: i64,
    pub metadata: String,
}

#[derive(Clone, Debug)]
pub struct LocalEpisodeRow {
    pub show_id: String,
    pub season_id: String,
    pub episode_id: String,
    pub title: String,
    pub season_order: i64,
    pub episode_order: i64,
    pub ep_start: u32,
    pub ep_end: u32,
    pub is_special: bool,
    pub metadata: String,
}

#[derive(Clone, Debug, Default)]
pub struct LocalRootBatch {
    pub items: Vec<LocalCatalogItem>,
    pub seasons: Vec<LocalSeasonRow>,
    pub episodes: Vec<LocalEpisodeRow>,
    pub files: Vec<LocalMediaFile>,
}

#[derive(Clone, Debug)]
pub struct LocalPlaybackFile {
    pub root: String,
    pub path: String,
    pub item_id: String,
    pub parent_id: String,
    pub season_id: String,
    pub version_id: String,
    pub label: String,
    pub mime: String,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub modified: i64,
    pub title: String,
    pub available: bool,
}

#[derive(Clone, Debug)]
pub enum LocalPlaybackResolution {
    Found(LocalPlaybackFile),
    VersionRequired(Vec<(String, String, String)>),
    Unavailable,
    Missing,
}

fn content_fingerprint(root: &str, label: &str, kind: &str, batch: &LocalRootBatch) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(root.as_bytes());
    h.update(label.as_bytes());
    h.update(kind.as_bytes());
    for item in &batch.items {
        h.update(b"I");
        h.update(item.id.as_bytes());
        h.update(item.title.as_bytes());
        h.update(item.metadata.as_bytes());
    }
    for s in &batch.seasons {
        h.update(b"S");
        h.update(s.show_id.as_bytes());
        h.update(s.season_id.as_bytes());
        h.update(s.title.as_bytes());
        h.update(s.metadata.as_bytes());
    }
    for e in &batch.episodes {
        h.update(b"E");
        h.update(e.show_id.as_bytes());
        h.update(e.season_id.as_bytes());
        h.update(e.episode_id.as_bytes());
        h.update(e.title.as_bytes());
        h.update(e.metadata.as_bytes());
    }
    for f in &batch.files {
        h.update(b"F");
        h.update(f.path.as_bytes());
        h.update(f.role.as_bytes());
        h.update(f.item_id.as_bytes());
        h.update(f.version_id.as_bytes());
        h.update(f.size.to_le_bytes());
        h.update(f.modified.to_le_bytes());
        h.update(f.sidecar.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Library {
    pub fn local_root_state(&self, ns: &str, root: &str) -> Result<Option<LocalRootState>> {
        self.db
            .query_row(
                "SELECT account,root,kind,dev,ino,available,generation,count,examined,skipped,last_success,code
                 FROM local_library_roots WHERE account=?1 AND root=?2",
                params![ns, root],
                |r| {
                    Ok(LocalRootState {
                        account: r.get(0)?,
                        root: r.get(1)?,
                        kind: r.get(2)?,
                        dev: r.get::<_, i64>(3)? as u64,
                        ino: r.get::<_, i64>(4)? as u64,
                        available: r.get::<_, i64>(5)? != 0,
                        generation: r.get::<_, i64>(6)? as u64,
                        count: r.get::<_, i64>(7)? as u64,
                        examined: r.get::<_, i64>(8)? as u64,
                        skipped: r.get::<_, i64>(9)? as u64,
                        last_success: r.get(10)?,
                        code: r.get(11)?,
                    })
                },
            )
            .optional()
    }

    pub fn local_root_states(&self, ns: &str) -> Result<Vec<LocalRootState>> {
        let mut stmt = self.db.prepare(
            "SELECT account,root,kind,dev,ino,available,generation,count,examined,skipped,last_success,code
             FROM local_library_roots WHERE account=?1 ORDER BY root",
        )?;
        let rows = stmt.query_map(params![ns], |r| {
            Ok(LocalRootState {
                account: r.get(0)?,
                root: r.get(1)?,
                kind: r.get(2)?,
                dev: r.get::<_, i64>(3)? as u64,
                ino: r.get::<_, i64>(4)? as u64,
                available: r.get::<_, i64>(5)? != 0,
                generation: r.get::<_, i64>(6)? as u64,
                count: r.get::<_, i64>(7)? as u64,
                examined: r.get::<_, i64>(8)? as u64,
                skipped: r.get::<_, i64>(9)? as u64,
                last_success: r.get(10)?,
                code: r.get(11)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_local_root_availability(
        &self,
        ns: &str,
        root: &str,
        kind: &str,
        available: bool,
        code: Option<&str>,
    ) -> Result<bool> {
        let prev = self.local_root_state(ns, root)?;
        let changed = prev
            .as_ref()
            .is_none_or(|p| p.available != available || p.code.as_deref() != code);
        self.db.execute(
            "INSERT INTO local_library_roots(account,root,kind,available,code)
             VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(account,root) DO UPDATE SET available=excluded.available,code=excluded.code",
            params![ns, root, kind, available as i64, code],
        )?;
        Ok(changed)
    }

    pub fn local_files_for_root(&self, ns: &str, root: &str) -> Result<Vec<LocalMediaFile>> {
        let mut stmt = self.db.prepare(
            "SELECT root,path,kind,role,item_id,parent_id,season_id,version_id,label,mime,dev,ino,size,modified,sidecar
             FROM local_library_files WHERE account=?1 AND root=?2",
        )?;
        let rows = stmt.query_map(params![ns, root], |r| {
            Ok(LocalMediaFile {
                root: r.get(0)?,
                path: r.get(1)?,
                kind: r.get(2)?,
                role: r.get(3)?,
                item_id: r.get(4)?,
                parent_id: r.get(5)?,
                season_id: r.get(6)?,
                version_id: r.get(7)?,
                label: r.get(8)?,
                mime: r.get(9)?,
                dev: r.get::<_, i64>(10)? as u64,
                ino: r.get::<_, i64>(11)? as u64,
                size: r.get::<_, i64>(12)? as u64,
                modified: r.get(13)?,
                sidecar: r.get(14)?,
            })
        })?;
        rows.collect()
    }

    /// Publishes a complete scanned root atomically into the shared catalog tables.
    /// Returns `(generation, changed)`. Only advances `generation` when inventory or
    /// metadata content actually changes.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_local_root(
        &self,
        ns: &str,
        root: &str,
        label: &str,
        kind: &str,
        dev: u64,
        ino: u64,
        examined: usize,
        skipped: usize,
        batch: &LocalRootBatch,
    ) -> Result<(u64, bool)> {
        self.publish_category(ns,root,label,kind,dev,ino,examined,skipped,batch,None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn publish_category(
        &self,
        ns: &str,
        root: &str,
        label: &str,
        kind: &str,
        dev: u64,
        ino: u64,
        examined: usize,
        skipped: usize,
        batch: &LocalRootBatch,
        replacement:Option<(&str,&LocalCategory)>,
    ) -> Result<(u64, bool)> {
        let tx = self.db.unchecked_transaction()?;
        if let Some((account,def))=replacement {
            if !self.edit_category(account,def,false)?{return Err(rusqlite::Error::InvalidQuery)}
            if let Some(previous)=self.local_root_state(ns,root)? {
                if previous.kind!=kind {
                    Self::drop_local_index(&tx,ns,&previous)?;
                }
            }
        }
        let prev_gen: i64 = tx
            .query_row(
                "SELECT generation FROM local_library_roots WHERE account=?1 AND root=?2",
                params![ns, root],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let prev_fp: Option<String> = tx
            .query_row(
                "SELECT payload FROM metadata WHERE account=?1 AND kind='local_root_fp' AND id=?2",
                params![ns, root],
                |r| r.get(0),
            )
            .optional()?;
        let next_fp = content_fingerprint(root, label, kind, batch);
        let changed = prev_fp.as_deref() != Some(next_fp.as_str());
        let generation = if changed { prev_gen + 1 } else { prev_gen };

        // Ensure category entry for this root exists with current label.
        tx.execute(
            "INSERT INTO categories(account,kind,id,name) VALUES(?1,?2,?3,?4)
             ON CONFLICT(account,kind,id) DO UPDATE SET name=excluded.name",
            params![ns, kind, root, label],
        )?;

        if changed {
            // Collect previous top-level IDs in this root so we can retire removed entries.
            let old_ids: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
                )?;
                let rows = stmt.query_map(params![ns, kind, root], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>>>()?
            };

            tx.execute(
                "DELETE FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
                params![ns, kind, root],
            )?;
            tx.execute(
                "DELETE FROM local_library_files WHERE account=?1 AND root=?2",
                params![ns, root],
            )?;

            let mut active_ids = HashSet::with_capacity(batch.items.len());
            for item in &batch.items {
                active_ids.insert(item.id.as_str());
                tx.execute(
                    "INSERT INTO media(account,kind,id,title,raw) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(account,kind,id) DO UPDATE SET title=excluded.title,raw=excluded.raw",
                    params![ns, kind, item.id, item.title, item.metadata],
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO membership(account,kind,id,category) VALUES(?1,?2,?3,?4)",
                    params![ns, kind, item.id, root],
                )?;
                tx.execute(
                    "INSERT INTO metadata(account,kind,id,payload,updated) VALUES(?1,?2,?3,?4,unixepoch())
                     ON CONFLICT(account,kind,id) DO UPDATE SET payload=excluded.payload,updated=excluded.updated",
                    params![ns, kind, item.id, item.metadata],
                )?;
                if tx.execute("UPDATE local_edits SET title=?4,raw=?5 WHERE account=?1 AND kind=?2 AND id=?3",
                    params![ns,kind,item.id,item.title,item.metadata])? > 0 {
                    apply_local_edit(&tx,ns,kind,&item.id)?;
                }
            }

            if kind == "series" {
                for show_id in active_ids.iter() {
                    tx.execute(
                        "DELETE FROM series_nodes WHERE account=?1 AND series=?2",
                        params![ns, show_id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_episodes WHERE account=?1 AND series=?2",
                        params![ns, show_id],
                    )?;
                    tx.execute(
                        "DELETE FROM episode_identity WHERE account=?1 AND series=?2",
                        params![ns, show_id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_coverage WHERE account=?1 AND series=?2",
                        params![ns, show_id],
                    )?;
                }
                for s in &batch.seasons {
                    tx.execute(
                        "INSERT INTO series_nodes(account,series,season,id,title,number,rank)
                         VALUES(?1,?2,'',?3,?4,?5,?6)",
                        params![ns, s.show_id, s.season_id, s.title, s.number, s.rank],
                    )?;
                    tx.execute(
                        "INSERT INTO metadata(account,kind,id,payload,updated) VALUES(?1,'season',?2,?3,unixepoch())
                         ON CONFLICT(account,kind,id) DO UPDATE SET payload=excluded.payload,updated=excluded.updated",
                        params![ns, s.season_id, s.metadata],
                    )?;
                }
                for e in &batch.episodes {
                    let watch_id = json!([e.show_id, e.season_id, e.episode_id]).to_string();
                    tx.execute(
                        "INSERT INTO series_nodes(account,series,season,id,title,number,rank)
                         VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![
                            ns,
                            e.show_id,
                            e.season_id,
                            e.episode_id,
                            e.title,
                            format!("{}", e.ep_start),
                            e.episode_order
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO series_episodes(account,series,season,id,title,season_order,episode_order)
                         VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![
                            ns,
                            e.show_id,
                            e.season_id,
                            e.episode_id,
                            e.title,
                            e.season_order,
                            e.episode_order
                        ],
                    )?;
                    tx.execute(
                        "INSERT OR REPLACE INTO episode_identity(account,series,season,id,watch_id)
                         VALUES(?1,?2,?3,?4,?5)",
                        params![ns, e.show_id, e.season_id, e.episode_id, watch_id],
                    )?;
                    tx.execute(
                        "INSERT INTO metadata(account,kind,id,payload,updated) VALUES(?1,'episode',?2,?3,unixepoch())
                         ON CONFLICT(account,kind,id) DO UPDATE SET payload=excluded.payload,updated=excluded.updated",
                        params![ns, e.episode_id, e.metadata],
                    )?;
                }
                for show_id in active_ids.iter() {
                    tx.execute(
                        "INSERT OR REPLACE INTO series_coverage(account,series,complete) VALUES(?1,?2,1)",
                        params![ns, show_id],
                    )?;
                }
            }

            // Retire removed items from catalog tables (preserving personal watch/favorite history).
            for old_id in old_ids {
                if active_ids.contains(old_id.as_str()) {
                    continue;
                }
                tx.execute(
                    "DELETE FROM media WHERE account=?1 AND kind=?2 AND id=?3",
                    params![ns, kind, old_id],
                )?;
                tx.execute(
                    "DELETE FROM metadata WHERE account=?1 AND kind=?2 AND id=?3",
                    params![ns, kind, old_id],
                )?;
                if kind == "series" {
                    tx.execute(
                        "DELETE FROM series_nodes WHERE account=?1 AND series=?2",
                        params![ns, old_id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_episodes WHERE account=?1 AND series=?2",
                        params![ns, old_id],
                    )?;
                    tx.execute(
                        "DELETE FROM episode_identity WHERE account=?1 AND series=?2",
                        params![ns, old_id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_coverage WHERE account=?1 AND series=?2",
                        params![ns, old_id],
                    )?;
                }
            }

            for f in &batch.files {
                tx.execute(
                    "INSERT INTO local_library_files(
                        account,root,path,kind,role,item_id,parent_id,season_id,
                        version_id,label,mime,dev,ino,size,modified,sidecar
                     ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
                    params![
                        ns,
                        f.root,
                        f.path,
                        f.kind,
                        f.role,
                        f.item_id,
                        f.parent_id,
                        f.season_id,
                        f.version_id,
                        f.label,
                        f.mime,
                        f.dev as i64,
                        f.ino as i64,
                        f.size as i64,
                        f.modified,
                        f.sidecar
                    ],
                )?;
            }

            tx.execute(
                "INSERT INTO metadata(account,kind,id,payload,updated) VALUES(?1,'local_root_fp',?2,?3,unixepoch())
                 ON CONFLICT(account,kind,id) DO UPDATE SET payload=excluded.payload,updated=excluded.updated",
                params![ns, root, next_fp],
            )?;
        }

        tx.execute(
            "INSERT INTO local_library_roots(
                account,root,kind,dev,ino,available,generation,count,examined,skipped,last_success,code
             ) VALUES(?1,?2,?3,?4,?5,1,?6,?7,?8,?9,unixepoch(),NULL)
             ON CONFLICT(account,root) DO UPDATE SET
                kind=excluded.kind,dev=excluded.dev,ino=excluded.ino,available=1,
                generation=excluded.generation,count=excluded.count,
                examined=excluded.examined,skipped=excluded.skipped,
                last_success=excluded.last_success,code=NULL",
            params![
                ns,
                root,
                kind,
                dev as i64,
                ino as i64,
                generation,
                batch.items.len() as i64,
                examined as i64,
                skipped as i64
            ],
        )?;
        tx.commit()?;
        Ok((generation as u64, changed))
    }

    pub fn save_category(&self,account:&str,root:&LocalCategory,remove:bool)->Result<bool>{
        let tx=self.db.unchecked_transaction()?;
        if !self.edit_category(account,root,remove)? {return Ok(false)}
        let ns=local_library_namespace(account);
        if remove {
            if let Some(state)=self.local_root_state(&ns,&root.id)?{Self::drop_local_index(&tx,&ns,&state)?;}
        }else{
            tx.execute("UPDATE categories SET name=?3 WHERE account=?1 AND id=?2",params![ns,root.id,root.label])?;
        }
        tx.commit()?;
        Ok(true)
    }

    fn drop_local_index(tx:&Connection,ns:&str,state:&LocalRootState)->Result<()>{
            let ids: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
                )?;
                let rows = stmt.query_map(params![ns, state.kind, state.root], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>>>()?
            };
            // Delete membership before media to satisfy foreign key constraints.
            tx.execute(
                "DELETE FROM membership WHERE account=?1 AND kind=?2 AND category=?3",
                params![ns, state.kind, state.root],
            )?;
            for id in ids {
                tx.execute(
                    "DELETE FROM media WHERE account=?1 AND kind=?2 AND id=?3",
                    params![ns, state.kind, id],
                )?;
                tx.execute(
                    "DELETE FROM metadata WHERE account=?1 AND kind=?2 AND id=?3",
                    params![ns, state.kind, id],
                )?;
                if state.kind == "series" {
                    tx.execute(
                        "DELETE FROM series_nodes WHERE account=?1 AND series=?2",
                        params![ns, id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_episodes WHERE account=?1 AND series=?2",
                        params![ns, id],
                    )?;
                    tx.execute(
                        "DELETE FROM episode_identity WHERE account=?1 AND series=?2",
                        params![ns, id],
                    )?;
                    tx.execute(
                        "DELETE FROM series_coverage WHERE account=?1 AND series=?2",
                        params![ns, id],
                    )?;
                }
            }
            tx.execute(
                "DELETE FROM categories WHERE account=?1 AND kind=?2 AND id=?3",
                params![ns, state.kind, state.root],
            )?;
            tx.execute(
                "DELETE FROM local_library_files WHERE account=?1 AND root=?2",
                params![ns, state.root],
            )?;
            tx.execute(
                "DELETE FROM local_library_roots WHERE account=?1 AND root=?2",
                params![ns, state.root],
            )?;
            tx.execute(
                "DELETE FROM metadata WHERE account=?1 AND kind='local_root_fp' AND id=?2",
                params![ns, state.root],
            )?;
        Ok(())
    }

    /// Removes index entries for roots that were removed from server configuration.
    pub fn prune_removed_local_roots(&self, ns: &str, active_roots: &[String]) -> Result<usize> {
        let existing = self.local_root_states(ns)?;
        let tx = self.db.unchecked_transaction()?;
        let mut removed = 0;
        for state in existing {
            if active_roots.iter().any(|r| r == &state.root) {
                continue;
            }
            Self::drop_local_index(&tx,ns,&state)?;
            removed += 1;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Lists playable versions `(version_id, label, mime)` for a movie or episode.
    pub fn local_versions(
        &self,
        ns: &str,
        kind: &str,
        item_id: &str,
    ) -> Result<Vec<(String, String, String)>> {
        let mut stmt = self.db.prepare(
            "SELECT version_id,label,mime FROM local_library_files
             WHERE account=?1 AND kind=?2 AND item_id=?3 AND role='video'
             ORDER BY (label!=''), lower(label), version_id",
        )?;
        let rows = stmt.query_map(params![ns, kind, item_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect()
    }

    /// Looks up the relative artwork file path for a local item and role.
    pub fn local_artwork_file(
        &self,
        ns: &str,
        kind: &str,
        id: &str,
        role: &str,
    ) -> Result<Option<(String, String)>> {
        let roles: &[&str] = match role {
            "backdrop" | "fanart" => &["backdrop", "poster"],
            "thumb" => &["thumb", "poster"],
            _ => &["poster", "thumb", "backdrop"],
        };
        for r in roles {
            if let Some(pair) = self
                .db
                .query_row(
                    "SELECT root,path FROM local_library_files
                     WHERE account=?1 AND kind=?2 AND item_id=?3 AND role=?4 LIMIT 1",
                    params![ns, kind, id, r],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
            {
                return Ok(Some(pair));
            }
        }
        Ok(None)
    }

    /// Resolves a local movie or episode playback target with optional version selection.
    pub fn resolve_local_playback(
        &self,
        ns: &str,
        kind: &str,
        id: &str,
        season: Option<&str>,
        episode: Option<&str>,
        version: Option<&str>,
    ) -> Result<LocalPlaybackResolution> {
        let (file_kind, item_id, title) = if kind == "movie" {
            let title: Option<String> = self
                .db
                .query_row(
                    "SELECT title FROM media WHERE account=?1 AND kind='movie' AND id=?2",
                    params![ns, id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(title) = title else {
                return Ok(LocalPlaybackResolution::Missing);
            };
            ("movie", id, title)
        } else if kind == "series" {
            let (Some(season_id), Some(ep_id)) = (season, episode) else {
                return Ok(LocalPlaybackResolution::Missing);
            };
            let title: Option<String> = self
                .db
                .query_row(
                    "SELECT title FROM series_nodes WHERE account=?1 AND series=?2 AND season=?3 AND id=?4",
                    params![ns, id, season_id, ep_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(title) = title else {
                return Ok(LocalPlaybackResolution::Missing);
            };
            ("episode", ep_id, title)
        } else {
            return Ok(LocalPlaybackResolution::Missing);
        };

        let mut stmt = self.db.prepare(
            "SELECT f.root,f.path,f.item_id,f.parent_id,f.season_id,f.version_id,f.label,f.mime,
                    f.dev,f.ino,f.size,f.modified,COALESCE(r.available,0)
             FROM local_library_files f
             LEFT JOIN local_library_roots r ON r.account=f.account AND r.root=f.root
             WHERE f.account=?1 AND f.kind=?2 AND f.item_id=?3 AND f.role='video'
               AND (?4='' OR f.parent_id=?4) AND (?5='' OR f.season_id=?5)
             ORDER BY (f.label!=''), lower(f.label), f.version_id",
        )?;
        let parent_filter = if kind == "series" { id } else { "" };
        let season_filter = if kind == "series" {
            season.unwrap_or("")
        } else {
            ""
        };
        let files: Vec<LocalPlaybackFile> = stmt
            .query_map(
                params![ns, file_kind, item_id, parent_filter, season_filter],
                |r| {
                    Ok(LocalPlaybackFile {
                        root: r.get(0)?,
                        path: r.get(1)?,
                        item_id: r.get(2)?,
                        parent_id: r.get(3)?,
                        season_id: r.get(4)?,
                        version_id: r.get(5)?,
                        label: r.get(6)?,
                        mime: r.get(7)?,
                        dev: r.get::<_, i64>(8)? as u64,
                        ino: r.get::<_, i64>(9)? as u64,
                        size: r.get::<_, i64>(10)? as u64,
                        modified: r.get(11)?,
                        title: title.clone(),
                        available: r.get::<_, i64>(12)? != 0,
                    })
                },
            )?
            .collect::<Result<Vec<_>>>()?;

        if files.is_empty() {
            return Ok(LocalPlaybackResolution::Missing);
        }
        if let Some(wanted) = version {
            let Some(chosen) = files.into_iter().find(|f| f.version_id == wanted) else {
                return Ok(LocalPlaybackResolution::Missing);
            };
            if !chosen.available {
                return Ok(LocalPlaybackResolution::Unavailable);
            }
            return Ok(LocalPlaybackResolution::Found(chosen));
        }
        if files.len() > 1 {
            let choices = files
                .into_iter()
                .map(|f| (f.version_id, f.label, f.mime))
                .collect();
            return Ok(LocalPlaybackResolution::VersionRequired(choices));
        }
        let chosen = files.into_iter().next().unwrap();
        if !chosen.available {
            return Ok(LocalPlaybackResolution::Unavailable);
        }
        Ok(LocalPlaybackResolution::Found(chosen))
    }

    /// Reads the persisted local catalog items for a kind and optional root category,
    /// ordered by title. Returns `(rows, total)`.
    pub fn local_catalog_rows(
        &self,
        ns: &str,
        kind: &str,
        category: Option<&str>,
        q: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<Value>, usize)> {
        let pattern = format!("%{}%", q.trim().to_lowercase());
        let mut stmt = self.db.prepare(
            "SELECT m.id,m.title,c.id,c.name,COALESCE(r.available,0),COALESCE(md.payload,'{}')
             FROM membership ms
             JOIN media m ON m.account=ms.account AND m.kind=ms.kind AND m.id=ms.id
             JOIN categories c ON c.account=ms.account AND c.kind=ms.kind AND c.id=ms.category
             LEFT JOIN local_library_roots r ON r.account=ms.account AND r.root=ms.category
             LEFT JOIN metadata md ON md.account=ms.account AND md.kind=ms.kind AND md.id=ms.id
             WHERE ms.account=?1 AND ms.kind=?2
               AND (?3 IS NULL OR ms.category=?3)
               AND (?4='%%' OR lower(m.title) LIKE ?4)
             ORDER BY lower(m.title), m.id",
        )?;
        let all: Vec<Value> = stmt
            .query_map(params![ns, kind, category, pattern], |r| {
                let id: String = r.get(0)?;
                let title: String = r.get(1)?;
                let cat_id: String = r.get(2)?;
                let cat_name: String = r.get(3)?;
                let available = r.get::<_, i64>(4)? != 0;
                let meta_raw: String = r.get(5)?;
                let meta: Value = serde_json::from_str(&meta_raw).unwrap_or_else(|_| json!({}));
                Ok(json!({
                    "id": id,
                    "kind": kind,
                    "title": title,
                    "category": cat_id,
                    "category_name": cat_name,
                    "source": "local",
                    "available": available,
                    "year": meta.get("year").cloned().unwrap_or(Value::Null),
                    "plot": meta.get("plot").cloned().unwrap_or(Value::Null),
                    "runtime": meta.get("runtime").cloned().unwrap_or(Value::Null),
                    "genres": meta.get("genres").cloned().unwrap_or_else(|| json!([])),
                    "versions": meta.get("versions").cloned().unwrap_or_else(|| json!([])),
                    "favorite": false,
                    "watched": false,
                    "position": 0,
                }))
            })?
            .collect::<Result<Vec<_>>>()?;
        let total = all.len();
        let page = all.into_iter().skip(offset).take(limit).collect();
        Ok((page, total))
    }

    /// Reads the persisted local series hierarchy (seasons & episodes with versions).
    pub fn local_series_details(&self, ns: &str, show_id: &str) -> Result<Option<Value>> {
        let row: Option<(String, String, String, String, bool)> = self
            .db
            .query_row(
                "SELECT m.title,COALESCE(md.payload,'{}'),ms.category,c.name,COALESCE(r.available,0)
                 FROM media m
                 JOIN membership ms ON ms.account=m.account AND ms.kind='series' AND ms.id=m.id
                 JOIN categories c ON c.account=ms.account AND c.kind='series' AND c.id=ms.category
                 LEFT JOIN local_library_roots r ON r.account=ms.account AND r.root=ms.category
                 LEFT JOIN metadata md ON md.account=m.account AND md.kind='series' AND md.id=m.id
                 WHERE m.account=?1 AND m.kind='series' AND m.id=?2",
                params![ns, show_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0)),
            )
            .optional()?;
        let Some((title, meta_raw, cat_id, cat_name, available)) = row else {
            return Ok(None);
        };
        let meta: Value = serde_json::from_str(&meta_raw).unwrap_or_else(|_| json!({}));
        let mut s_stmt = self.db.prepare(
            "SELECT n.id,n.title,n.number,n.rank,COALESCE(md.payload,'{}')
             FROM series_nodes n
             LEFT JOIN metadata md ON md.account=n.account AND md.kind='season' AND md.id=n.id
             WHERE n.account=?1 AND n.series=?2 AND n.season=''
             ORDER BY n.rank, n.id",
        )?;
        let season_rows: Vec<(String, String, Option<String>, i64, String)> = s_stmt
            .query_map(params![ns, show_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>>>()?;

        let mut seasons = Vec::new();
        for (season_id, s_title, s_num, s_rank, s_meta_raw) in season_rows {
            let s_meta: Value = serde_json::from_str(&s_meta_raw).unwrap_or_else(|_| json!({}));
            let mut e_stmt = self.db.prepare(
                "SELECT n.id,n.title,n.number,n.rank,COALESCE(md.payload,'{}')
                 FROM series_nodes n
                 LEFT JOIN metadata md ON md.account=n.account AND md.kind='episode' AND md.id=n.id
                 WHERE n.account=?1 AND n.series=?2 AND n.season=?3
                 ORDER BY n.rank, n.id",
            )?;
            let episodes: Vec<Value> = e_stmt
                .query_map(params![ns, show_id, season_id], |r| {
                    let ep_id: String = r.get(0)?;
                    let ep_title: String = r.get(1)?;
                    let ep_num: Option<String> = r.get(2)?;
                    let ep_rank: i64 = r.get(3)?;
                    let ep_meta_raw: String = r.get(4)?;
                    let ep_meta: Value =
                        serde_json::from_str(&ep_meta_raw).unwrap_or_else(|_| json!({}));
                    Ok(json!({
                        "id": ep_id,
                        "title": ep_title,
                        "number": ep_num,
                        "rank": ep_rank,
                        "source": "local",
                        "available": available,
                        "season": season_id,
                        "series": show_id,
                        "episode_start": ep_meta.get("episode_start").cloned().unwrap_or(Value::Null),
                        "episode_end": ep_meta.get("episode_end").cloned().unwrap_or(Value::Null),
                        "is_special": ep_meta.get("is_special").cloned().unwrap_or_else(|| json!(false)),
                        "plot": ep_meta.get("plot").cloned().unwrap_or(Value::Null),
                        "runtime": ep_meta.get("runtime").cloned().unwrap_or(Value::Null),
                        "versions": ep_meta.get("versions").cloned().unwrap_or_else(|| json!([])),
                    }))
                })?
                .collect::<Result<Vec<_>>>()?;
            seasons.push(json!({
                "id": season_id,
                "title": s_title,
                "number": s_num,
                "rank": s_rank,
                "is_special": s_meta.get("is_special").cloned().unwrap_or_else(|| json!(false)),
                "plot": s_meta.get("plot").cloned().unwrap_or(Value::Null),
                "episodes": episodes,
            }));
        }

        Ok(Some(json!({
            "id": show_id,
            "kind": "series",
            "title": title,
            "category": cat_id,
            "category_name": cat_name,
            "source": "local",
            "available": available,
            "year": meta.get("year").cloned().unwrap_or(Value::Null),
            "plot": meta.get("plot").cloned().unwrap_or(Value::Null),
            "runtime": meta.get("runtime").cloned().unwrap_or(Value::Null),
            "genres": meta.get("genres").cloned().unwrap_or_else(|| json!([])),
            "ids": meta.get("ids").cloned().unwrap_or_else(|| json!({})),
            "seasons": seasons,
        })))
    }

    /// Finds the next regular episode in numeric progression (skipping Season 00 specials).
    /// Multi-episode ranges (e.g. E01-E02) advance to the first episode starting after E02 (e.g. E03).
    pub fn local_next_episode(
        &self,
        ns: &str,
        show_id: &str,
        season_id: &str,
        episode_id: &str,
    ) -> Result<Option<(String, String)>> {
        let current_meta: Option<String> = self
            .db
            .query_row(
                "SELECT payload FROM metadata WHERE account=?1 AND kind='episode' AND id=?2",
                params![ns, episode_id],
                |r| r.get(0),
            )
            .optional()?;
        let cur: Value = current_meta
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| json!({}));
        if cur.get("is_special").and_then(Value::as_bool) == Some(true) {
            return Ok(None);
        }
        let cur_season_order: i64 = self
            .db
            .query_row(
                "SELECT season_order FROM series_episodes WHERE account=?1 AND series=?2 AND season=?3 AND id=?4",
                params![ns, show_id, season_id, episode_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let cur_end = cur
            .get("episode_end")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let mut stmt = self.db.prepare(
            "SELECT e.season,e.id,e.season_order,e.episode_order,COALESCE(md.payload,'{}')
             FROM series_episodes e
             LEFT JOIN metadata md ON md.account=e.account AND md.kind='episode' AND md.id=e.id
             WHERE e.account=?1 AND e.series=?2 AND e.season_order > 0
             ORDER BY e.season_order, e.episode_order, e.id",
        )?;
        let rows: Vec<(String, String, i64, i64, String)> = stmt
            .query_map(params![ns, show_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>>>()?;
        for (s_id, ep_id, s_order, _e_order, raw) in rows {
            if s_order < cur_season_order {
                continue;
            }
            let val: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
            if val.get("is_special").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let start = val.get("episode_start").and_then(Value::as_u64).unwrap_or(0);
            if s_order == cur_season_order && start <= cur_end {
                continue;
            }
            return Ok(Some((s_id, ep_id)));
        }
        Ok(None)
    }

    /// Reads local movie metadata and details payload for a single movie ID.
    pub fn local_movie_details(&self, ns: &str, movie_id: &str) -> Result<Option<Value>> {
        let row: Option<(String, String, String, String, bool)> = self
            .db
            .query_row(
                "SELECT m.title,COALESCE(md.payload,'{}'),ms.category,c.name,COALESCE(r.available,0)
                 FROM media m
                 JOIN membership ms ON ms.account=m.account AND ms.kind='movie' AND ms.id=m.id
                 JOIN categories c ON c.account=ms.account AND c.kind='movie' AND c.id=ms.category
                 LEFT JOIN local_library_roots r ON r.account=ms.account AND r.root=ms.category
                 LEFT JOIN metadata md ON md.account=ms.account AND md.kind='movie' AND md.id=m.id
                 WHERE m.account=?1 AND m.kind='movie' AND m.id=?2",
                params![ns, movie_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0)),
            )
            .optional()?;
        let Some((title, meta_raw, cat_id, cat_name, available)) = row else {
            return Ok(None);
        };
        let meta: Value = serde_json::from_str(&meta_raw).unwrap_or_else(|_| json!({}));
        Ok(Some(json!({
            "id": movie_id,
            "kind": "movie",
            "title": title,
            "category": cat_id,
            "category_name": cat_name,
            "source": "local",
            "available": available,
            "year": meta.get("year").cloned().unwrap_or(Value::Null),
            "plot": meta.get("plot").cloned().unwrap_or(Value::Null),
            "runtime": meta.get("runtime").cloned().unwrap_or(Value::Null),
            "genres": meta.get("genres").cloned().unwrap_or_else(|| json!([])),
            "ids": meta.get("ids").cloned().unwrap_or_else(|| json!({})),
            "versions": meta.get("versions").cloned().unwrap_or_else(|| json!([])),
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_library_migration_and_index_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mh-lib-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");
        let lib = Library::open(&db_path).unwrap();
        let ver: i64 = lib
            .db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 34);
        let mut root=LocalCategory{id:"films".into(),label:"Family".into(),kind:"movie".into(),path:"/library".into(),revision:1};
        lib.import_local_categories("home",std::slice::from_ref(&root),&[("tv",2)]).unwrap();
        root.label="Renamed".into();
        assert!(lib.edit_category("home",&root,false).unwrap());
        assert!(!lib.edit_category("home",&root,true).unwrap());
        lib.import_local_categories("home",&[],&[("tv",0)]).unwrap();
        assert_eq!(lib.local_categories("home").unwrap()[0].label,"Renamed");
        assert_eq!(lib.local_access("home","tv").unwrap(),2);
        root.revision=2;
        assert!(lib.edit_category("home",&root,true).unwrap());
        lib.import_local_categories("home",&[root],&[]).unwrap();
        assert!(lib.local_categories("home").unwrap().is_empty());

        let ns = local_library_namespace("home");
        let batch = LocalRootBatch {
            items: vec![LocalCatalogItem {
                id: "m_1".into(),
                title: "North Pier".into(),
                metadata: json!({"year":2024,"versions":[{"id":"v_1","label":""}]}).to_string(),
            }],
            seasons: Vec::new(),
            episodes: Vec::new(),
            files: vec![LocalMediaFile {
                root: "films".into(),
                path: "North Pier (2024)/North Pier (2024).mp4".into(),
                kind: "movie".into(),
                role: "video".into(),
                item_id: "m_1".into(),
                parent_id: String::new(),
                season_id: String::new(),
                version_id: "v_1".into(),
                label: String::new(),
                mime: "video/mp4".into(),
                dev: 1,
                ino: 42,
                size: 1024,
                modified: 1700000000,
                sidecar: String::new(),
            }],
        };
        let (gen1, changed1) = lib
            .publish_local_root(&ns, "films", "Family films", "movie", 1, 2, 1, 0, &batch)
            .unwrap();
        assert_eq!(gen1, 1);
        assert!(changed1);

        let (_, rm1) = lib.local_edit(&ns,"movie","m_1",Some(json!({"title":"Edited","year":2000,"poster":"art-1.jpg"}))).unwrap();
        assert!(rm1.is_empty());
        assert_eq!(lib.local_movie_details(&ns,"m_1").unwrap().unwrap()["title"],"Edited");
        assert_eq!(lib.edited_art(&ns,"movie","m_1","poster").unwrap().unwrap().1,"art-1.jpg");
        assert_eq!(lib.local_edit_art_files(&ns,"movie","films").unwrap(), vec!["art-1.jpg"]);
        assert!(lib.local_edit("other","movie","m_1",None).unwrap().0.is_none());
        // Search uses overridden title.
        let (_, found_edited) = lib.local_catalog_rows(&ns, "movie", Some("films"), "Edited", 50, 0).unwrap();
        assert_eq!(found_edited, 1);
        // Rescan with updated base title preserves override, and reset reveals the latest scanned title.
        let mut updated_batch = batch.clone();
        updated_batch.items[0].title = "North Pier Updated".into();
        lib.publish_local_root(&ns, "films", "Family films", "movie", 2, 2, 1, 0, &updated_batch).unwrap();
        assert_eq!(lib.local_movie_details(&ns,"m_1").unwrap().unwrap()["title"],"Edited");
        let (_, rm2) = lib.local_edit(&ns,"movie","m_1",Some(json!({"title":"Still Edited","poster":true}))).unwrap();
        assert!(rm2.is_empty());
        assert_eq!(lib.edited_art(&ns,"movie","m_1","poster").unwrap().unwrap().1,"art-1.jpg");
        let (_, rm3) = lib.local_edit(&ns,"movie","m_1",Some(json!({}))).unwrap();
        assert_eq!(rm3, vec!["art-1.jpg"]);
        assert_eq!(lib.local_movie_details(&ns,"m_1").unwrap().unwrap()["title"],"North Pier Updated");
        assert!(lib.edited_art(&ns,"movie","m_1","poster").unwrap().is_none());
        // Restore original batch so the unchanged-republish assertion below holds.
        let (gen2, changed2) = lib
            .publish_local_root(&ns, "films", "Family films", "movie", 1, 2, 1, 0, &batch)
            .unwrap();
        assert_eq!(gen2, 3);
        assert!(changed2);

        let (rows, total) = lib.local_catalog_rows(&ns, "movie", Some("films"), "", 50, 0).unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0]["id"], "m_1");
        assert_eq!(rows[0]["source"], "local");

        match lib
            .resolve_local_playback(&ns, "movie", "m_1", None, None, None)
            .unwrap()
        {
            LocalPlaybackResolution::Found(f) => {
                assert_eq!(f.version_id, "v_1");
                assert_eq!(f.mime, "video/mp4");
            }
            _ => panic!("expected found"),
        }

        // Removing root clears index entries.
        let pruned = lib.prune_removed_local_roots(&ns, &[]).unwrap();
        assert_eq!(pruned, 1);
        let (_, total_after) = lib.local_catalog_rows(&ns, "movie", Some("films"), "", 50, 0).unwrap();
        assert_eq!(total_after, 0);

        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub struct CombinedQuery {
    pub portal:Option<i64>,
    pub local:i64,
    pub kind:Option<String>,
    pub category:Option<String>,
    pub text:String,
    pub order:BrowseOrder,
    pub pin:bool,
    pub favorites:bool,
    pub search:bool,
    pub offset:u32,
    pub limit:u32,
}

pub struct CombinedPage {
    pub rows:Vec<(Entry,bool,i64,bool)>,
    pub revision:String,
    pub total:usize,
}

impl Library {
    /// Order authorized identities together, then hydrate only the requested page.
    pub fn combined_page(&self,q:CombinedQuery)->Result<CombinedPage>{
        use sha2::{Digest,Sha256};
        let tx=self.db.unchecked_transaction()?;
        let adult=self.adult_item_visible_sql();
        let visible=if q.favorites {visible_favorite("p.id")}else{
            format!("EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id AND (?4 IS NULL OR c.category=?4) AND {})",visible_membership("p.id"))
        };
        let sort=q.order.fallback.order("m.",BROWSE_UPDATED,CHANNEL_NUMBER,"0");
        let recent=if q.order.recent {
            "(SELECT MAX(wr.last_session) FROM episode_identity i JOIN watch_recency wr ON wr.profile=p.id AND wr.kind='episode' AND wr.media_id=i.watch_id WHERE i.account=m.account AND i.series=m.id) DESC,"
        }else{""};
        let priority=if q.pin {"(f.id IS NOT NULL) DESC,"}else{""};
        let relevance=if q.search {"CASE WHEN lower(m.title)=lower(?5) THEN 0 WHEN instr(lower(m.title),lower(?5))=1 THEN 1 ELSE 2 END,"}else{""};
        let sql=format!("SELECT p.id,m.kind,m.id,m.title,{BROWSE_UPDATED},f.id IS NOT NULL
            FROM profiles p JOIN media m ON m.account=p.account
            LEFT JOIN favorites f ON f.profile=p.id AND f.kind=m.kind AND f.id=m.id
            WHERE p.id IN (?1,?2) AND m.kind IN ('live','movie','series')
            AND (?3 IS NULL OR m.kind=?3) AND (?6=0 OR f.id IS NOT NULL)
            AND {adult} AND {visible}
            AND (?5='' OR instr(lower(m.title),lower(?5))>0 OR (?7 AND EXISTS(
              SELECT 1 FROM metadata d WHERE d.account=m.account AND d.kind=m.kind AND d.id=m.id AND instr(lower(d.payload),lower(?5))>0)))
            ORDER BY {priority}{recent}{relevance}{sort},m.kind,p.id");
        let mut digest=Sha256::new();
        let mut total=0;
        let mut page=vec![];
        {
            let mut stmt=tx.prepare(&sql)?;
            let mut rows=stmt.query(params![q.portal,q.local,q.kind,q.category,q.text,q.favorites,q.search])?;
            while let Some(r)=rows.next()?{
                let profile:i64=r.get(0)?;
                let kind:String=r.get(1)?;
                let id:String=r.get(2)?;
                let title:String=r.get(3)?;
                let updated=r.get::<_,Option<i64>>(4)?.unwrap_or_default();
                digest.update(json!([profile,kind,id,title,updated,r.get::<_,bool>(5)?]).to_string());
                if total>=q.offset as usize && page.len()<q.limit as usize{page.push((profile,kind,id,updated));}
                total+=1;
            }
        }
        let mut rows=Vec::new();
        let ns=self.profile_account(q.local)?;
        let states=self.local_root_states(&ns)?;
        for state in &states{digest.update(json!([state.root,state.generation,state.available]).to_string());}
        for (profile,kind,id,updated) in page{
            if let Some(entry)=self.entry(profile,&kind,&id)?{
                let local=profile==q.local;
                let available=!local||tx.query_row("SELECT EXISTS(SELECT 1 FROM membership m JOIN local_library_roots r ON r.account=m.account AND r.root=m.category WHERE m.account=?1 AND m.kind=?2 AND m.id=?3 AND r.available=1)",params![ns,kind,id],|r|r.get::<_,bool>(0))?;
                rows.push((entry,local,updated,available));
            }
        }
        tx.commit()?;
        Ok(CombinedPage{rows,total,revision:format!("{:x}",digest.finalize())})
    }
}
