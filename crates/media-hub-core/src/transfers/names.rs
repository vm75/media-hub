use media_hub_library::{Library, Transfer, TransferTarget};
use std::{fs, path::Path};

pub(super) fn reserve(
    db: &Library,
    root: &Path,
    account: &str,
    job: &Transfer,
) -> Result<String, String> {
    let (title, suffix) = match &job.target {
        TransferTarget::Movie(_) => (job.title.clone(), String::new()),
        TransferTarget::Catchup {
            channel_title,
            date,
            ..
        } => (
            format!("{channel_title} - {}", job.title),
            format!("-{date}"),
        ),
        TransferTarget::Live(_) => (
            job.title.clone(),
            format!(
                "-{}",
                db.recording_timestamp()
                    .map_err(|error| error.to_string())?
            ),
        ),
        TransferTarget::Episode {
            movie,
            season,
            episode,
            number,
        } => {
            let title = db
                .transfer_series_title(account, movie)
                .map_err(|error| error.to_string())?
                .or_else(|| {
                    job.title
                        .split_once(" · ")
                        .map(|(series, _)| series.to_owned())
                })
                .unwrap_or_else(|| "Series".into());
            let season_number = node_number(db, account, movie, None, season, None, "season")?;
            let episode_number = node_number(
                db,
                account,
                movie,
                Some(season),
                episode,
                number.as_deref(),
                "episode",
            )?;
            (title, format!("-S{season_number:02}E{episode_number:02}"))
        }
    };

    let stem = safe_stem(&title);
    for copy in 1..=10_000 {
        let filename = if copy == 1 {
            format!("{stem}{suffix}.mkv")
        } else {
            format!("{stem} ({copy}){suffix}.mkv")
        };
        match fs::symlink_metadata(root.join(&filename)) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Could not check the destination filename.".into()),
        }
        if db
            .reserve_transfer_filename(job.id, &filename)
            .map_err(|error| error.to_string())?
        {
            return Ok(filename);
        }
    }
    Err("Could not reserve a filename for the transfer.".into())
}

fn node_number(
    db: &Library,
    account: &str,
    series: &str,
    season: Option<&str>,
    id: &str,
    explicit: Option<&str>,
    label: &str,
) -> Result<u32, String> {
    if let Some(number) = explicit.and_then(parse_number) {
        return Ok(number);
    }
    let nodes = db
        .cached_series_nodes(account, series, season)
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    if let Some((index, node)) = nodes.iter().enumerate().find(|(_, node)| node.id == id) {
        return Ok(node
            .number
            .as_deref()
            .and_then(parse_number)
            .or_else(|| number_from_title(&node.title, label))
            .unwrap_or(index as u32 + 1));
    }
    Err(format!(
        "Refresh the series to determine the {label} number."
    ))
}

fn parse_number(value: &str) -> Option<u32> {
    value.trim().parse().ok()
}

fn number_from_title(title: &str, label: &str) -> Option<u32> {
    let title = title.trim_start().to_ascii_lowercase();
    let number = title
        .strip_prefix(label)
        .or_else(|| title.strip_prefix(&label[..1]))?
        .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '-' || c == '#');
    let end = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    parse_number(&number[..end])
}

fn safe_stem(title: &str) -> String {
    let mut stem = String::new();
    for c in title.chars() {
        if stem.len() + c.len_utf8() > 160 {
            break;
        }
        stem.push(
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            },
        );
    }
    let stem = stem.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() {
        "Untitled".into()
    } else {
        stem.into()
    }
}
