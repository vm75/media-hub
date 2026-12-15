//! Stalker short EPG normalization. Prefer unambiguous epoch timestamps.
use media_hub_library::Program;
use serde_json::Value;
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
fn epoch(v: &Value) -> Option<i64> {
    let n = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
    let n = if n >= 1_000_000_000_000 { n / 1000 } else { n };
    (n >= 0 && n < 253402300800).then_some(n)
}
fn timestamp(v: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| v.get(k).and_then(epoch))
}
fn text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        v.get(k)?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}
pub fn normalize(raw: &Value) -> Result<Vec<Program>, String> {
    let rows = raw
        .as_array()
        .or_else(|| raw.get("data")?.as_array())
        .ok_or("Unsupported EPG response")?;
    if rows.len() > 10000 {
        return Err("EPG response exceeds limit".into());
    }
    // A broken slot should not discard the rest of the channel's schedule.
    let mut programs = Vec::new();
    let mut failure = None;
    for row in rows {
        match program(row) {
            Ok(slot) => programs.push(slot),
            Err(reason) => failure = Some(reason),
        }
    }
    if programs.is_empty() {
        if let Some(reason) = failure {
            return Err(reason.into());
        }
    }
    programs.sort_by(|a, b| {
        (a.start, a.end, &a.title, &a.description).cmp(&(b.start, b.end, &b.title, &b.description))
    });
    programs.dedup();
    Ok(programs)
}

fn program(row: &Value) -> Result<Program, &'static str> {
    let start = timestamp(
        row,
        &[
            "start_timestamp",
            "start_ts",
            "time_timestamp",
            "start",
            "time",
        ],
    )
    .ok_or("EPG start timestamp unavailable")?;
    let end = timestamp(
        row,
        &[
            "stop_timestamp",
            "end_timestamp",
            "end_ts",
            "time_to_timestamp",
            "stop",
            "end",
            "time_to",
        ],
    )
    .or_else(|| timestamp(row, &["duration"]).and_then(|d| start.checked_add(d)))
    .ok_or("EPG end timestamp unavailable")?;
    let title = text(row, &["name", "title"]).ok_or("EPG title unavailable")?;
    if end <= start {
        return Err("Invalid EPG interval");
    }
    Ok(Program {
        start,
        end,
        title,
        description: text(row, &["descr", "description"]).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_slots_do_not_hide_valid_programmes() {
        let valid = serde_json::json!({"name":"News","start_timestamp":1700000000,"stop_timestamp":1700001800});
        let broken = serde_json::json!({"name":"Bad slot","start_timestamp":1700000000,"stop_timestamp":1700000000});
        let guide = normalize(&serde_json::json!([broken, valid, null])).unwrap();
        assert_eq!(guide.len(), 1);
        assert_eq!(guide[0].title, "News");
        assert!(normalize(&serde_json::json!([broken, null])).is_err());
    }
    #[test]
    fn normalization() {
        let news = serde_json::json!({
            "name": "News", "start_timestamp": "1700000000", "stop_timestamp": 1700001800000_i64
        });
        let sport = serde_json::json!({
            "title": "Sport", "start": 1700000000, "duration": 1800
        });
        let g = normalize(&serde_json::json!({"data": [news, sport, news]})).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].end, 1700001800);
        assert!(normalize(&serde_json::json!([{"title":"No time"}])).is_err());
        assert!(normalize(&serde_json::json!([])).unwrap().is_empty());
    }
}
