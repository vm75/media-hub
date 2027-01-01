use super::*;
use rusqlite::Row;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferTarget {
    Movie(String),
    Episode {
        movie: String,
        season: String,
        episode: String,
        number: Option<String>,
    },
    Live(String),
    Catchup {
        channel: String,
        date: String,
        program: String,
        channel_title: String,
        start: i64,
    },
}

impl TransferTarget {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Movie(_) => "movie",
            Self::Episode { .. } => "episode",
            Self::Live(_) => "live",
            Self::Catchup { .. } => "catchup",
        }
    }

    pub fn media_id(&self) -> String {
        match self {
            Self::Movie(id) | Self::Live(id) => id.clone(),
            Self::Catchup {
                channel,
                date,
                program,
                ..
            } => serde_json::json!([channel, date, program]).to_string(),
            Self::Episode {
                movie,
                season,
                episode,
                ..
            } => serde_json::json!([movie, season, episode]).to_string(),
        }
    }

    pub fn channel_id(&self) -> Option<&str> {
        match self {
            Self::Live(channel) | Self::Catchup { channel, .. } => Some(channel),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    Queued,
    Running,
    Stopping,
    Complete,
    Failed,
    Canceled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub id: i64,
    pub title: String,
    pub target: TransferTarget,
    pub state: TransferState,
    pub bytes: i64,
    pub error: Option<String>,
    pub filename: Option<String>,
}

const FIELDS: &str = "id,title,kind,media_id,episode_number,state,bytes,error,filename,archive_channel_title,archive_start";

fn insert_transfer(
    db: &Connection,
    account: &str,
    target: &TransferTarget,
    title: &str,
) -> Result<usize> {
    let number = match target {
        TransferTarget::Episode { number, .. } => number.as_deref(),
        _ => None,
    };
    let (channel_title, start) = match target {
        TransferTarget::Catchup {
            channel_title,
            start,
            ..
        } => (Some(channel_title), Some(start)),
        _ => (None, None),
    };
    db.execute(
        "INSERT OR IGNORE INTO transfers(account,kind,media_id,episode_number,title,archive_channel_title,archive_start)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![account, target.kind(), target.media_id(), number, title, channel_title, start],
    )
}

fn row(r: &Row<'_>) -> Result<Transfer> {
    let kind: String = r.get(2)?;
    let media_id: String = r.get(3)?;
    let identity = || {
        serde_json::from_str(&media_id).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })
    };
    let target = match kind.as_str() {
        "movie" => TransferTarget::Movie(media_id),
        "live" => TransferTarget::Live(media_id),
        "catchup" => {
            let [channel, date, program] = identity()?;
            TransferTarget::Catchup {
                channel,
                date,
                program,
                channel_title: r.get(9)?,
                start: r.get(10)?,
            }
        }
        "episode" => {
            let [movie, season, episode] = identity()?;
            TransferTarget::Episode {
                movie,
                season,
                episode,
                number: r.get(4)?,
            }
        }
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let state = match r.get::<_, String>(5)?.as_str() {
        "queued" => TransferState::Queued,
        "running" => TransferState::Running,
        "stopping" => TransferState::Stopping,
        "complete" => TransferState::Complete,
        "failed" => TransferState::Failed,
        "canceled" => TransferState::Canceled,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Transfer {
        id: r.get(0)?,
        title: r.get(1)?,
        target,
        state,
        bytes: r.get(6)?,
        error: r.get(7)?,
        filename: r.get(8)?,
    })
}

impl Library {
    pub fn enqueue_transfer(
        &mut self,
        account: &str,
        target: &TransferTarget,
        title: &str,
    ) -> Result<Option<i64>> {
        let tx = self.db.transaction()?;
        insert_transfer(&tx, account, target, title)?;
        let id = tx
            .query_row(
                "SELECT id FROM transfers WHERE account=?1 AND kind=?2
             AND media_id=?3 AND (kind!='live' OR state IN ('queued','running','stopping'))",
                params![account, target.kind(), target.media_id()],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        Ok(id)
    }

    pub fn enqueue_episode_batch(
        &mut self,
        account: &str,
        episodes: &[(TransferTarget, String)],
    ) -> Result<usize> {
        let tx = self.db.transaction()?;
        let mut added = 0;
        for (target, title) in episodes {
            if !matches!(target, TransferTarget::Episode { .. }) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            added += insert_transfer(&tx, account, target, title)?;
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn transfers(&self, account: &str) -> Result<Vec<Transfer>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {FIELDS} FROM transfers WHERE account=?1 ORDER BY id DESC"
        ))?;
        let rows = stmt.query_map([account], row)?;
        rows.collect()
    }

    pub fn transfer(&self, account: &str, id: i64) -> Result<Transfer> {
        self.db.query_row(
            &format!("SELECT {FIELDS} FROM transfers WHERE account=?1 AND id=?2"),
            params![account, id],
            row,
        )
    }

    pub fn has_queued_transfer(&self, account: &str, live: bool) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM transfers WHERE account=?1 AND (kind='live')=?2 AND state='queued')",
            params![account,live], |row| row.get(0))
    }

    pub fn claim_transfer(&self, account: &str, live: bool) -> Result<Option<Transfer>> {
        self.db.query_row(
            &format!("UPDATE transfers SET state='running', bytes=0, error=NULL WHERE id=(
                SELECT id FROM transfers WHERE account=?1 AND (kind='live')=?2 AND state='queued' ORDER BY id LIMIT 1
            ) RETURNING {FIELDS}"), params![account, live], row,
        ).optional()
    }

    pub fn stop_transfer(&self, account: &str, id: i64) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE transfers SET state=CASE state WHEN 'queued' THEN 'canceled' ELSE 'stopping' END
             WHERE account=?1 AND id=?2 AND state IN ('queued','running')",
            params![account, id],
        )? != 0)
    }

    pub fn cancel_catalog_recordings(&self, account: &str, prefix: &str) -> Result<()> {
        self.db.execute("UPDATE transfers SET state='canceled' WHERE kind='live' AND state='queued' AND (account=?1 OR substr(account,1,length(?2))=?2)",params![account,prefix])?;
        Ok(())
    }
    pub fn cancel_account_recordings(&self, account: &str) -> Result<()> {
        self.db.execute("UPDATE transfers SET state='canceled' WHERE account=?1 AND kind='live' AND state='queued'", [account])?;
        Ok(())
    }

    pub fn cancel_pending_recordings(&self, other_than: Option<&str>) -> Result<()> {
        self.db.execute(
            "UPDATE transfers SET state='canceled' WHERE kind='live' AND state='queued'
                         AND (?1 IS NULL OR account!=?1)",
            [other_than],
        )?;
        Ok(())
    }

    pub fn remove_transfer(
        &self,
        account: &str,
        id: i64,
        delete_file: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<bool> {
        let tx = self.db.unchecked_transaction()?;
        let removed = tx.execute(
            "DELETE FROM transfers WHERE account=?1 AND id=?2 AND state IN ('complete','failed','canceled')",
            params![account, id],
        )? != 0;
        if removed {
            delete_file()
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        }
        tx.commit()?;
        Ok(removed)
    }

    pub fn retry_transfer(&self, account: &str, id: i64) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE transfers SET state='queued',bytes=0,error=NULL
             WHERE account=?1 AND id=?2 AND kind!='live' AND state IN ('failed','canceled')",
            params![account, id],
        )? != 0)
    }

    pub fn transfer_progress(&self, account: &str, id: i64, bytes: i64) -> Result<TransferState> {
        self.db
            .query_row(
                "UPDATE transfers SET bytes=?3 WHERE account=?1 AND id=?2
             AND state IN ('running','stopping') RETURNING state='stopping'",
                params![account, id, bytes],
                |r| r.get::<_, bool>(0),
            )
            .map(|stopping| {
                if stopping {
                    TransferState::Stopping
                } else {
                    TransferState::Running
                }
            })
    }

    /// Commit the file publication and state transition while the store worker
    /// has exclusive access. Recovery checks for a file after an interrupted commit.
    pub fn finish_transfer(
        &self,
        account: &str,
        id: i64,
        bytes: i64,
        error: Option<&str>,
        resume: bool,
        publish: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let job = tx.query_row(
            &format!("SELECT {FIELDS} FROM transfers WHERE account=?1 AND id=?2"),
            params![account, id],
            row,
        )?;
        let live = job.target.kind() == "live";
        let (state, bytes, error) = match job.state {
            TransferState::Stopping if !live => ("canceled", 0, None),
            TransferState::Running if resume && !live => ("queued", 0, None),
            TransferState::Running | TransferState::Stopping => match error {
                Some(error) => ("failed", 0, Some(error)),
                None => match publish() {
                    Ok(()) => ("complete", bytes, None),
                    Err(_) => ("failed", 0, Some("Could not save the media file.")),
                },
            },
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        tx.execute(
            "UPDATE transfers SET state=?2, bytes=?3, error=?4 WHERE id=?1",
            params![id, state, bytes, error],
        )?;
        tx.commit()
    }

    pub fn interrupted_transfers(&self) -> Result<Vec<(String, Transfer)>> {
        let sql =
            format!("SELECT {FIELDS},account FROM transfers WHERE state IN ('running','stopping')");
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get("account")?, row(r)?)))?;
        rows.collect()
    }

    pub fn recover_published_transfer(&self, id: i64, bytes: i64) -> Result<()> {
        self.db.execute(
            "UPDATE transfers SET state='complete', bytes=?2, error=NULL
            WHERE id=?1 AND state IN ('running','stopping')",
            params![id, bytes],
        )?;
        Ok(())
    }

    pub fn reserve_transfer_filename(&self, id: i64, filename: &str) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE OR IGNORE transfers SET filename=?2 WHERE id=?1 AND state IN ('running','stopping')",
            params![id, filename],
        )? != 0)
    }

    pub fn recording_timestamp(&self) -> Result<String> {
        self.db.query_row(
            "SELECT strftime('%Y-%m-%d_%H-%M-%S','now','localtime')",
            [],
            |r| r.get(0),
        )
    }

    pub fn transfer_series_title(&self, account: &str, series: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                &format!(
                    "SELECT title FROM media m WHERE m.account=?1 AND {SERIES_ROW}
                      AND {SERIES_ID}=?2 ORDER BY (m.kind='series') DESC, m.id LIMIT 1"
                ),
                params![account, series],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn transfer_item(&self, account: &str, kind: &str, id: &str) -> Result<Item> {
        self.db.query_row(
            "SELECT parent,title,raw,added FROM media WHERE account=?1 AND kind=?2 AND id=?3",
            params![account, kind, id],
            |r| {
                Ok(Item {
                    id: id.into(),
                    kind: kind.into(),
                    parent: r.get(0)?,
                    title: r.get(1)?,
                    raw: r.get(2)?,
                    added: r.get(3)?,
                })
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_batch_is_atomic_and_deduplicates_without_requeuing_existing_jobs() {
        let mut library = Library::memory().unwrap();
        let target = |season: &str, episode: &str| TransferTarget::Episode {
            movie: "10".into(),
            season: season.into(),
            episode: episode.into(),
            number: Some("2".into()),
        };
        let first = (target("20", "30"), "First".into());
        let second = (target("21", "30"), "Second".into());
        let wrong_kind = (TransferTarget::Movie("40".into()), "Movie".into());
        assert!(library
            .enqueue_episode_batch("a", &[first.clone(), wrong_kind])
            .is_err());
        assert!(library.transfers("a").unwrap().is_empty());
        assert_eq!(
            library
                .enqueue_episode_batch("a", &[first.clone(), second.clone()])
                .unwrap(),
            2
        );
        let job = library.claim_transfer("a", false).unwrap().unwrap();
        assert_eq!(job.target, first.0);
        assert_eq!(
            library
                .enqueue_episode_batch("a", &[first, second.clone()])
                .unwrap(),
            0
        );
        assert_eq!(
            library.transfer("a", job.id).unwrap().state,
            TransferState::Running
        );
        assert_eq!(
            library.claim_transfer("a", false).unwrap().unwrap().target,
            second.0
        );
        assert!(library.transfers("b").unwrap().is_empty());
    }
}
