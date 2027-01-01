use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub description: String,
}
#[derive(Clone, Debug)]
pub struct Guide {
    pub fetched: i64,
    pub programs: Vec<Program>,
    pub refresh_error: Option<String>,
}
impl Guide {
    pub fn is_fresh(&self, now: i64) -> bool {
        now >= self.fetched && now - self.fetched < 300
    }
    pub fn now_next(&self, now: i64) -> (Option<&Program>, Option<&Program>) {
        (
            self.programs
                .iter()
                .filter(|p| p.start <= now && now < p.end)
                .max_by_key(|p| p.start),
            self.programs
                .iter()
                .filter(|p| p.start > now)
                .min_by_key(|p| p.start),
        )
    }
}
impl Library {
    pub fn replace_guide(
        &mut self,
        account: &str,
        channel: &str,
        fetched: i64,
        programs: &[Program],
    ) -> Result<()> {
        if programs
            .iter()
            .any(|p| p.start >= p.end || p.title.trim().is_empty())
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM epg_programs WHERE account=?1 AND channel=?2",
            params![account, channel],
        )?;
        for p in programs {
            tx.execute(
                "INSERT OR IGNORE INTO epg_programs VALUES(?1,?2,?3,?4,?5,?6)",
                params![account, channel, p.start, p.end, p.title, p.description],
            )?;
        }
        tx.execute("INSERT INTO epg_refresh VALUES(?1,?2,?3) ON CONFLICT(account,channel) DO UPDATE SET fetched=excluded.fetched",params![account,channel,fetched])?;
        tx.commit()
    }
    pub fn guide(&self, account: &str, channel: &str) -> Result<Option<Guide>> {
        let Some(fetched) = self
            .db
            .query_row(
                "SELECT fetched FROM epg_refresh WHERE account=?1 AND channel=?2",
                params![account, channel],
                |r| r.get(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut s=self.db.prepare("SELECT start,end,title,description FROM epg_programs WHERE account=?1 AND channel=?2 ORDER BY start,end,title")?;
        let programs = s
            .query_map(params![account, channel], |r| {
                Ok(Program {
                    start: r.get(0)?,
                    end: r.get(1)?,
                    title: r.get(2)?,
                    description: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(Guide {
            fetched,
            programs,
            refresh_error: None,
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_scope_and_boundaries() {
        let mut db = Library::memory().unwrap();
        let p = |start, end, title: &str| Program {
            start,
            end,
            title: title.into(),
            description: String::new(),
        };
        db.replace_guide("a", "1", 100, &[p(90, 110, "Now"), p(110, 130, "Next")])
            .unwrap();
        let g = db.guide("a", "1").unwrap().unwrap();
        assert!(g.is_fresh(399));
        assert!(!g.is_fresh(400));
        assert_eq!(g.now_next(100).0.unwrap().title, "Now");
        assert_eq!(g.now_next(110).0.unwrap().title, "Next");
        assert!(db.guide("b", "1").unwrap().is_none());
        assert!(db.replace_guide("a", "1", 200, &[p(5, 4, "Bad")]).is_err());
        assert_eq!(db.guide("a", "1").unwrap().unwrap().fetched, 100);
    }
}
