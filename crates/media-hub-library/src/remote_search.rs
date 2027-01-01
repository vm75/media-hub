//! Cache-only title retrieval and canonical episode selection. No provider
//! metadata, stream URL or command string is returned to remote callers.
use super::*;
use std::collections::BTreeSet;

const CANDIDATE_LIMIT: usize = 512;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTitle {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    pub score: u16,
    pub reason: &'static str,
}
#[derive(Debug)]
pub struct RemoteTitles {
    pub items: Vec<RemoteTitle>,
    pub ambiguous: bool,
    pub candidate_limit_reached: bool,
}
#[derive(Debug)]
pub enum RemoteNext {
    Inaccessible,
    Incomplete,
    CaughtUp,
    Episode(EpisodeState),
}

fn normalize(value: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in value.chars().flat_map(char::to_lowercase) {
        if matches!(c, '\u{0300}'..='\u{036f}') {
            continue;
        }
        let c = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        };
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ')
            }
            space = false;
            out.push(c);
        } else {
            space = true
        }
    }
    out
}
fn compact(value: &str) -> String {
    value.chars().filter(|c| *c != ' ').collect()
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut next = vec![0; b.len() + 1];
    for (i, x) in a.chars().enumerate() {
        next[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            next[j + 1] = (prev[j + 1] + 1)
                .min(next[j] + 1)
                .min(prev[j] + usize::from(x != *y));
        }
        std::mem::swap(&mut prev, &mut next);
    }
    prev[b.len()]
}

// Small English phonetic fallback; avoid applying a Latin-only code to
// non-Latin names. Typo and exact matching still preserve those scripts.
fn phonetic(value: &str) -> Option<String> {
    if !value.chars().all(|c| c.is_ascii_lowercase() || c == ' ') {
        return None;
    }
    let mut code = String::new();
    for word in value.split_whitespace() {
        let mut last = '\0';
        for (i, c) in word.chars().enumerate() {
            let x = match c {
                'b' | 'p' | 'f' | 'v' => '1',
                'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => '2',
                'd' | 't' => '3',
                'l' => '4',
                'm' | 'n' => '5',
                'r' => '6',
                'a' | 'e' | 'i' | 'o' | 'u' | 'y' if i == 0 => '0',
                _ => continue,
            };
            if x != last {
                code.push(x);
                last = x
            }
        }
    }
    (code.len() >= 4).then_some(code)
}

fn rank(query: &str, title: &str) -> Option<(u16, &'static str)> {
    if query == title {
        return Some((1000, "normalized_exact"));
    }
    if title.starts_with(query) || title.split_whitespace().any(|w| w == query) {
        return Some((900, "prefix_or_token"));
    }
    let q = compact(query);
    let t = compact(title);
    if q == t {
        return Some((950, "normalized_exact"));
    }
    if q.chars().count() < 4 {
        return None;
    }
    let len = q.chars().count().max(t.chars().count());
    let d = distance(&q, &t);
    if d <= 3 && d * 4 <= len {
        return Some((850 - (d * 200 / len) as u16, "typo"));
    }
    if let (Some(q), Some(t)) = (phonetic(query), phonetic(title)) {
        if q == t {
            return Some((650, "phonetic"));
        }
    }
    None
}

fn grams(query: &str) -> String {
    let chars: Vec<_> = query.chars().collect();
    let mut grams = BTreeSet::new();
    for w in chars.windows(3) {
        if w.iter().all(|c| c.is_alphanumeric()) {
            grams.insert(format!("\"{}\"", w.iter().collect::<String>()));
        }
    }
    grams.into_iter().collect::<Vec<_>>().join(" OR ")
}

impl Library {
    pub fn remote_titles(
        &mut self,
        profile: i64,
        query: &str,
        kind: Option<&str>,
        year: Option<i64>,
        limit: usize,
    ) -> Result<RemoteTitles> {
        if query.chars().count() > 128
            || !(1..=20).contains(&limit)
            || kind.is_some_and(|k| !matches!(k, "movie" | "series"))
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let normalized = normalize(query);
        if normalized.is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.with_parental_lock(true, |db| {
            db.remote_titles_locked(profile, query, &normalized, kind, year, limit)
        })
    }
    fn remote_titles_locked(
        &self,
        profile: i64,
        query: &str,
        normalized: &str,
        kind: Option<&str>,
        year: Option<i64>,
        limit: usize,
    ) -> Result<RemoteTitles> {
        let match_query = grams(normalized);
        let adult = self.adult_item_visible_sql();
        let visible=format!("m.account=p.account AND m.kind IN ('movie','series') AND (?2 IS NULL OR m.kind=?2)
            AND {adult} AND EXISTS(SELECT 1 FROM membership c WHERE c.account=m.account AND c.kind=m.kind AND c.id=m.id
            AND c.category!='*' AND NOT EXISTS(SELECT 1 FROM exclusions x WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.category))");
        let year_expr =
            "CASE WHEN json_valid(m.raw) THEN CAST(json_extract(m.raw,'$.year') AS INTEGER) END";
        // Prefix and literal matches use the existing catalog name index.
        // The FTS branch admits typo candidates without reading provider metadata.
        let sql=format!("SELECT m.id,m.kind,m.title,{year_expr} FROM profiles p JOIN media m ON m.account=p.account
            WHERE p.id=?1 AND {visible} AND (?3 IS NULL OR {year_expr}=?3)
            AND m.title LIKE ?4 ESCAPE '\\' COLLATE NOCASE
            ORDER BY m.title COLLATE NOCASE,m.kind,m.id LIMIT ?5");
        let literal = query
            .trim()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("{literal}%");
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        let mut exceeded = false;
        {
            let mut stmt = self.db.prepare(&sql)?;
            let rows = stmt.query_map(
                params![profile, kind, year, pattern, CANDIDATE_LIMIT + 1],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                },
            )?;
            for (i, row) in rows.enumerate() {
                if i >= CANDIDATE_LIMIT {
                    exceeded = true;
                    break;
                }
                let (id, kind, title, year) = row?;
                seen.insert((kind.clone(), id.clone()));
                if let Some((score, reason)) = rank(normalized, &normalize(&title)) {
                    items.push(RemoteTitle {
                        id,
                        kind,
                        title,
                        year,
                        score,
                        reason,
                    });
                }
            }
        }
        if !match_query.is_empty() {
            let sql = format!(
                "SELECT m.id,m.kind,m.title,{year_expr} FROM remote_title_index
                JOIN media m ON m.rowid=remote_title_index.rowid JOIN profiles p ON p.id=?1
                WHERE remote_title_index MATCH ?4 AND {visible} AND (?3 IS NULL OR {year_expr}=?3)
                ORDER BY remote_title_index.rank,m.kind,m.id LIMIT ?5"
            );
            let mut stmt = self.db.prepare(&sql)?;
            let rows = stmt.query_map(
                params![profile, kind, year, match_query, CANDIDATE_LIMIT + 1],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                },
            )?;
            for (i, row) in rows.enumerate() {
                if i >= CANDIDATE_LIMIT {
                    exceeded = true;
                    break;
                }
                let (id, kind, title, year) = row?;
                if !seen.insert((kind.clone(), id.clone())) {
                    continue;
                }
                if let Some((score, reason)) = rank(normalized, &normalize(&title)) {
                    items.push(RemoteTitle {
                        id,
                        kind,
                        title,
                        year,
                        score,
                        reason,
                    });
                }
            }
        }
        items.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.kind.cmp(&b.kind))
                .then(a.id.cmp(&b.id))
        });
        // Assess ambiguity before truncating the visible result set.
        let ambiguous = exceeded
            || items.first().is_some_and(|first| {
                first.score < 800
                    || items
                        .get(1)
                        .is_some_and(|second| first.score.saturating_sub(second.score) < 50)
            });
        items.truncate(limit);
        Ok(RemoteTitles {
            items,
            ambiguous,
            candidate_limit_reached: exceeded,
        })
    }

    /// Freshness is conservative: all enabled real categories must have a
    /// complete cached snapshot. Return no timestamp when nothing was cached.
    pub fn remote_freshness(
        &mut self,
        profile: i64,
        kind: Option<&str>,
    ) -> Result<(Option<i64>, bool)> {
        self.with_parental_lock(true, |db| {
            let adult = db.adult_category_visible_sql("c");
            db.db.query_row(
                &format!(
                    "SELECT MIN(s.updated),COUNT(*)>0 AND
                COALESCE(MIN(CASE WHEN s.complete=1 THEN 1 ELSE 0 END),0)=1
                FROM profiles p JOIN categories c ON c.account=p.account
                LEFT JOIN sync_state s ON s.account=c.account AND s.kind=c.kind AND s.category=c.id
                WHERE p.id=?1 AND c.kind IN ('movie','series') AND (?2 IS NULL OR c.kind=?2)
                AND c.id!='*' AND {adult} AND NOT EXISTS(SELECT 1 FROM exclusions x
                WHERE x.profile=p.id AND x.kind=c.kind AND x.category=c.id)"
                ),
                params![profile, kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub fn remote_next_episode(
        &mut self,
        profile: i64,
        canonical_series: &str,
    ) -> Result<RemoteNext> {
        self.with_parental_lock(true, |db| {
            if db.series_catalog_id(profile, canonical_series)?.is_none() {
                return Ok(RemoteNext::Inaccessible);
            }
            let status = db.series_status(profile, canonical_series)?;
            if !status.complete {
                return Ok(RemoteNext::Incomplete);
            }
            if let Some(e) = status
                .episodes
                .iter()
                .rfind(|e| !e.watched && e.position > 0)
            {
                return Ok(RemoteNext::Episode(e.clone()));
            }
            let start = status
                .episodes
                .iter()
                .rposition(|e| e.watched)
                .map_or(0, |i| i + 1);
            Ok(status
                .episodes
                .into_iter()
                .skip(start)
                .find(|e| !e.watched)
                .map_or(RemoteNext::CaughtUp, RemoteNext::Episode))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_and_typo_examples() {
        for (q, t) in [
            ("Intersteller", "Interstellar"),
            ("Oppen hymer", "Oppenheimer"),
            ("Game of thrown", "Game of Thrones"),
            ("Breaking bed", "Breaking Bad"),
            ("Amelie", "Amélie"),
        ] {
            assert!(rank(&normalize(q), &normalize(t)).is_some(), "{q} -> {t}");
        }
        assert_eq!(
            rank(&normalize("Interstellar"), &normalize("Interstellar"))
                .unwrap()
                .1,
            "normalized_exact"
        );
        assert_eq!(
            rank(&normalize("Intersteller"), &normalize("Interstellar"))
                .unwrap()
                .1,
            "typo"
        );
        assert_eq!(
            rank(&normalize("Robert"), &normalize("Rupert")),
            Some((650, "phonetic"))
        );
        assert!(rank("interstellar", "breaking bad").is_none());
        assert_eq!(normalize("  東京！"), "東京");
    }
    #[test]
    fn title_index_updates_and_filters_before_limiting() {
        let mut db = Library::memory().unwrap();
        let profile = db.profile("a", "Default").unwrap();
        db.db.execute_batch("INSERT INTO categories VALUES('a','movie','open','Open'),('a','movie','hidden','Hidden');
            INSERT INTO media(account,kind,id,title,raw) VALUES
                ('a','movie','1','Interstellar','{\"year\":2014}'),
                ('a','movie','2','Interstellar','{\"year\":2020}'),
                ('a','movie','3','Interstellar','{}'),
                ('b','movie','4','Interstellar','{}');
            INSERT INTO membership VALUES('a','movie','1','open'),('a','movie','2','open'),('a','movie','3','hidden');").unwrap();
        db.category("a", "live", "adult", "18+ Adult").unwrap();
        db.merge_category(
            "a",
            "live",
            "adult",
            &[Item {
                id: "5".into(),
                kind: "live".into(),
                parent: None,
                title: "Interstellar Adult Channel".into(),
                raw: "{}".into(),
                added: None,
            }],
            true,
        )
        .unwrap();
        db.exclude(profile, "movie", "hidden", true).unwrap();
        let visible = db
            .remote_titles(profile, "Interstellar", None, None, 10)
            .unwrap();
        assert_eq!(
            visible
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["1", "2"]
        );
        assert!(!visible
            .items
            .iter()
            .any(|item| item.id == "3" || item.id == "4" || item.kind == "live"));
        let r = db
            .remote_titles(profile, "Intersteller", Some("movie"), None, 1)
            .unwrap();
        assert_eq!(r.items.len(), 1);
        assert!(r.ambiguous);
        let r = db
            .remote_titles(profile, "Interstellar", Some("movie"), Some(2014), 10)
            .unwrap();
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].id, "1");
        db.db
            .execute(
                "UPDATE media SET title='New title' WHERE account='a' AND id='1'",
                [],
            )
            .unwrap();
        assert_eq!(
            db.remote_titles(profile, "New title", None, None, 10)
                .unwrap()
                .items[0]
                .id,
            "1"
        );
        db.db
            .execute("DELETE FROM membership WHERE account='a' AND id='1'", [])
            .unwrap();
        db.db
            .execute("DELETE FROM media WHERE account='a' AND id='1'", [])
            .unwrap();
        assert!(db
            .remote_titles(profile, "New title", None, None, 10)
            .unwrap()
            .items
            .is_empty());
    }

    #[test]
    fn remote_next_episode_handles_resume_completion_and_partial_catalog() {
        let mut db = Library::memory().unwrap();
        let profile = db.profile("a", "Default").unwrap();
        db.category("a", "series", "open", "Open").unwrap();
        db.merge_category(
            "a",
            "series",
            "open",
            &[Item {
                id: "show".into(),
                kind: "series".into(),
                parent: None,
                title: "Show".into(),
                raw: "{}".into(),
                added: None,
            }],
            true,
        )
        .unwrap();
        let episodes = [
            EpisodeRecord {
                season: "1".into(),
                id: "1".into(),
                watch_id: r#"["show","1","1"]"#.into(),
                title: "Season 1 Episode 1".into(),
                season_order: 1,
                episode_order: 1,
            },
            EpisodeRecord {
                season: "2".into(),
                id: "1".into(),
                watch_id: r#"["show","2","1"]"#.into(),
                title: "Season 2 Episode 1".into(),
                season_order: 2,
                episode_order: 1,
            },
            EpisodeRecord {
                season: "2".into(),
                id: "2".into(),
                watch_id: r#"["show","2","2"]"#.into(),
                title: "Season 2 Episode 2".into(),
                season_order: 2,
                episode_order: 2,
            },
        ];
        db.merge_series("a", "show", &episodes, true).unwrap();
        let selected = |next: RemoteNext| match next {
            RemoteNext::Episode(e) => Some((e.episode.season, e.episode.id)),
            RemoteNext::Inaccessible | RemoteNext::Incomplete | RemoteNext::CaughtUp => None,
        };
        assert_eq!(
            selected(db.remote_next_episode(profile, "show").unwrap()),
            Some(("1".into(), "1".into()))
        );
        assert!(matches!(
            db.remote_next_episode(profile, "missing").unwrap(),
            RemoteNext::Inaccessible
        ));

        db.mark_series(profile, "show", Some("1"), None, true)
            .unwrap();
        assert_eq!(
            selected(db.remote_next_episode(profile, "show").unwrap()),
            Some(("2".into(), "1".into()))
        );

        let id = episodes[2].watch_id.as_str();
        let (session, _) = db
            .begin_playback(profile, "episode", id, &episodes[2].title, None)
            .unwrap();
        db.save_playback(session, profile, None, (40_000, 100_000, 40, false), false)
            .unwrap();
        assert_eq!(
            selected(db.remote_next_episode(profile, "show").unwrap()),
            Some(("2".into(), "2".into()))
        );

        db.mark_series(profile, "show", None, None, true).unwrap();
        assert!(matches!(
            db.remote_next_episode(profile, "show").unwrap(),
            RemoteNext::CaughtUp
        ));
        let mut expanded = episodes.to_vec();
        expanded.push(EpisodeRecord {
            season: "2".into(),
            id: "3".into(),
            watch_id: r#"["show","2","3"]"#.into(),
            title: "Season 2 Episode 3".into(),
            season_order: 2,
            episode_order: 3,
        });
        db.merge_series("a", "show", &expanded, false).unwrap();
        assert!(matches!(
            db.remote_next_episode(profile, "show").unwrap(),
            RemoteNext::Incomplete
        ));
    }
}
