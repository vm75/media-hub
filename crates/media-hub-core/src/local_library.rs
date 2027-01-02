//! Filename, NFO and artwork discovery for read-only Jellyfin-style libraries.
//!
//! All filesystem access uses directory-relative, no-follow opens where supported
//! so symlinks and path traversal are rejected at every component. Error messages
//! deliberately omit filesystem paths so callers can safely log or surface them.
use media_hub_library::Item;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

pub const MAX_NFO_BYTES: u64 = 1024 * 1024;
pub const MAX_NFO_DEPTH: usize = 32;
pub const MAX_ARTWORK_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_IGNORE_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub modified: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootIdentity {
    pub dev: u64,
    pub ino: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalIds {
    pub imdb: Option<String>,
    pub tmdb: Option<String>,
    pub tvdb: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NfoMetadata {
    pub title: Option<String>,
    pub year: Option<u32>,
    pub plot: Option<String>,
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
    pub ids: ExternalIds,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtSet {
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub thumb: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DiscoveredVersion {
    pub relative: String,
    pub label: String,
    pub mime: &'static str,
    pub identity: FileIdentity,
}

#[derive(Clone, Debug)]
pub struct DiscoveredMovie {
    pub folder: String,
    pub title: String,
    pub year: Option<u32>,
    pub plot: Option<String>,
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
    pub ids: ExternalIds,
    pub art: ArtSet,
    pub sidecar_stamp: String,
    pub versions: Vec<DiscoveredVersion>,
}

#[derive(Clone, Debug)]
pub struct DiscoveredEpisode {
    pub season: u32,
    pub episode_start: u32,
    pub episode_end: u32,
    pub is_special: bool,
    pub title: String,
    pub plot: Option<String>,
    pub runtime: Option<u32>,
    pub ids: ExternalIds,
    pub art: ArtSet,
    pub sidecar_stamp: String,
    pub versions: Vec<DiscoveredVersion>,
}

#[derive(Clone, Debug)]
pub struct DiscoveredSeason {
    pub season: u32,
    pub folder: String,
    pub title: String,
    pub plot: Option<String>,
    pub art: ArtSet,
    pub episodes: Vec<DiscoveredEpisode>,
}

#[derive(Clone, Debug)]
pub struct DiscoveredShow {
    pub folder: String,
    pub title: String,
    pub year: Option<u32>,
    pub plot: Option<String>,
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
    pub ids: ExternalIds,
    pub art: ArtSet,
    pub sidecar_stamp: String,
    pub seasons: Vec<DiscoveredSeason>,
}

#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub root_identity: Option<RootIdentity>,
    pub movies: Vec<DiscoveredMovie>,
    pub shows: Vec<DiscoveredShow>,
    pub examined: usize,
    pub skipped: usize,
}

#[derive(Clone, Debug)]
pub struct DiscoveredFile {
    pub item: Item,
    pub relative: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub items: Vec<DiscoveredFile>,
    pub skipped: usize,
}

/// Inspects the root directory identity without following symlinks.
pub fn root_identity(root: &Path) -> Result<RootIdentity, String> {
    if !root.is_absolute() {
        return Err("Invalid library root".into());
    }
    let meta = fs::symlink_metadata(root).map_err(|_| "Library root unavailable")?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("Library root unavailable".into());
    }
    let file = open_dir_nofollow(root)?;
    let opened = file.metadata().map_err(|_| "Library root unavailable")?;
    if !opened.is_dir() {
        return Err("Library root unavailable".into());
    }
    Ok(extract_root_identity(&opened))
}

#[cfg(unix)]
fn extract_root_identity(meta: &fs::Metadata) -> RootIdentity {
    use std::os::unix::fs::MetadataExt;
    RootIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
    }
}

#[cfg(not(unix))]
fn extract_root_identity(_meta: &fs::Metadata) -> RootIdentity {
    RootIdentity { dev: 0, ino: 0 }
}

#[cfg(unix)]
fn extract_file_identity(meta: &fs::Metadata) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    FileIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
        size: meta.len(),
        modified,
    }
}

#[cfg(not(unix))]
fn extract_file_identity(meta: &fs::Metadata) -> FileIdentity {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    FileIdentity {
        dev: 0,
        ino: 0,
        size: meta.len(),
        modified,
    }
}

#[cfg(target_os = "linux")]
fn open_dir_nofollow(path: &Path) -> Result<File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::fd::AsRawFd;
    if !path.is_absolute(){return Err("Invalid library root".into())}
    let mut current=File::open("/").map_err(|_|"Library root unavailable")?;
    for component in path.components(){
        match component{
            Component::RootDir=>continue,
            Component::Normal(name)=>{
                let base=PathBuf::from(format!("/proc/self/fd/{}",current.as_raw_fd()));
                current=fs::OpenOptions::new().read(true)
                    .custom_flags(libc::O_DIRECTORY|libc::O_NOFOLLOW|libc::O_CLOEXEC|libc::O_PATH)
                    .open(base.join(name)).map_err(|_|"Library root unavailable")?;
            }
            _=>return Err("Invalid library root".into())
        }
    }
    Ok(current)
}

#[cfg(not(target_os = "linux"))]
fn open_dir_nofollow(path: &Path) -> Result<File, String> {
    let meta = fs::symlink_metadata(path).map_err(|_| "Library root unavailable")?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("Library root unavailable".into());
    }
    File::open(path).map_err(|_| "Library root unavailable".into())
}

/// Validates that a relative path contains only normal components (no `.`, `..`, root or prefix).
pub fn valid_relative(relative: &Path) -> bool {
    !relative.as_os_str().is_empty()
        && !relative.is_absolute()
        && relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// Opens a file relative to `root` without following symlinks at any component.
/// Returns the open regular file handle and its verified identity.
pub fn open_relative_with_identity(
    root: &Path,
    relative: &Path,
) -> Result<(File, FileIdentity), String> {
    if !root.is_absolute() || !valid_relative(relative) {
        return Err("Invalid media path".into());
    }
    let parts: Vec<_> = relative.components().collect();
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::io::{FromRawFd, IntoRawFd};

        let mut dir_fd = open_dir_nofollow(root)?.into_raw_fd();
        for (index, part) in parts.iter().enumerate() {
            let name = match CString::new(part.as_os_str().as_bytes()) {
                Ok(n) => n,
                Err(_) => {
                    unsafe { libc::close(dir_fd) };
                    return Err("Invalid media path".into());
                }
            };
            let is_last = index + 1 == parts.len();
            let flags = if is_last {
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK
            } else {
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC
            };
            let next_fd = unsafe { libc::openat(dir_fd, name.as_ptr(), flags) };
            unsafe { libc::close(dir_fd) };
            if next_fd < 0 {
                return Err("Media unavailable".into());
            }
            if is_last {
                let file = unsafe { File::from_raw_fd(next_fd) };
                let meta = file.metadata().map_err(|_| "Media unavailable")?;
                if !meta.is_file() {
                    return Err("Media unavailable".into());
                }
                return Ok((file, extract_file_identity(&meta)));
            }
            dir_fd = next_fd;
        }
        unsafe { libc::close(dir_fd) };
        Err("Invalid media path".into())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut current = root.to_path_buf();
        for (index, part) in parts.iter().enumerate() {
            current.push(part.as_os_str());
            let meta = fs::symlink_metadata(&current).map_err(|_| "Media unavailable")?;
            if meta.file_type().is_symlink()
                || (index + 1 < parts.len() && !meta.is_dir())
                || (index + 1 == parts.len() && !meta.is_file())
            {
                return Err("Media unavailable".into());
            }
        }
        let file = File::open(current).map_err(|_| "Media unavailable")?;
        let meta = file.metadata().map_err(|_| "Media unavailable")?;
        if !meta.is_file() {
            return Err("Media unavailable".into());
        }
        Ok((file, extract_file_identity(&meta)))
    }
}

/// Opens a previously indexed relative media path only when every component is
/// still a real directory/file.
pub fn open_media(root: &Path, relative: &Path) -> Result<File, String> {
    open_relative_with_identity(root, relative).map(|(f, _)| f)
}

/// Returns the direct-play MIME type for a supported container extension.
pub fn media_mime(path: &str) -> Option<&'static str> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "mp4" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        _ => None,
    }
}

/// Detects MIME type of verified JPEG, PNG or WebP artwork bytes.
pub fn artwork_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Reads and verifies an artwork file up to 2 MiB using no-follow relative open.
pub fn read_artwork(root: &Path, relative: &str) -> Result<(Vec<u8>, &'static str), String> {
    let (file, meta) = open_relative_with_identity(root, Path::new(relative))?;
    if meta.size > MAX_ARTWORK_BYTES {
        return Err("Artwork exceeds size limit".into());
    }
    let mut bytes = Vec::with_capacity(meta.size.min(MAX_ARTWORK_BYTES) as usize);
    file.take(MAX_ARTWORK_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Artwork read failed")?;
    if bytes.len() as u64 > MAX_ARTWORK_BYTES {
        return Err("Artwork exceeds size limit".into());
    }
    let mime = artwork_mime(&bytes).ok_or_else(|| "Unsupported artwork format".to_owned())?;
    Ok((bytes, mime))
}

fn read_small_text(root: &Path, relative: &str, max: u64) -> Result<(String, FileIdentity), String> {
    let (file, meta) = open_relative_with_identity(root, Path::new(relative))?;
    if meta.size > max {
        return Err("Metadata file exceeds size limit".into());
    }
    let mut bytes = Vec::with_capacity(meta.size.min(max) as usize);
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Metadata read failed")?;
    if bytes.len() as u64 > max {
        return Err("Metadata file exceeds size limit".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 metadata".to_owned())?;
    Ok((text, meta))
}

/// Parses Jellyfin-style NFO XML while rejecting DTDs, external refs and deep nesting.
/// Watch state elements (watched, playcount, lastplayed, resume) are intentionally ignored.
pub fn parse_nfo(xml: &str) -> Result<NfoMetadata, String> {
    if xml.len() as u64 > MAX_NFO_BYTES {
        return Err("NFO exceeds size limit".into());
    }
    let upper = xml.to_ascii_uppercase();
    if upper.contains("<!DOCTYPE") || upper.contains("<!ENTITY") {
        return Err("DTD and entity declarations are rejected".into());
    }
    let mut meta = NfoMetadata::default();
    let mut stack: Vec<(String, Option<String>)> = Vec::new();
    let mut pos = 0;
    let bytes = xml.as_bytes();
    while pos < bytes.len() {
        let Some(lt_rel) = xml[pos..].find('<') else {
            break;
        };
        let text = &xml[pos..pos + lt_rel];
        if let Some((tag, attr_type)) = stack.last() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let decoded = decode_xml_entities(trimmed);
                apply_nfo_field(&mut meta, tag, attr_type.as_deref(), &decoded);
            }
        }
        let lt = pos + lt_rel;
        if xml[lt..].starts_with("<!--") {
            let Some(end) = xml[lt + 4..].find("-->") else {
                return Err("Malformed XML comment".into());
            };
            pos = lt + 4 + end + 3;
            continue;
        }
        if xml[lt..].starts_with("<?") {
            let Some(end) = xml[lt + 2..].find("?>") else {
                return Err("Malformed XML declaration".into());
            };
            pos = lt + 2 + end + 2;
            continue;
        }
        if xml[lt..].starts_with("<![CDATA[") {
            let Some(end) = xml[lt + 9..].find("]]>") else {
                return Err("Malformed CDATA".into());
            };
            if let Some((tag, attr_type)) = stack.last() {
                let data = xml[lt + 9..lt + 9 + end].trim();
                if !data.is_empty() {
                    apply_nfo_field(&mut meta, tag, attr_type.as_deref(), data);
                }
            }
            pos = lt + 9 + end + 3;
            continue;
        }
        if xml[lt..].starts_with("<!") {
            return Err("Disallowed XML construct".into());
        }
        let Some(gt_rel) = xml[lt + 1..].find('>') else {
            return Err("Malformed XML tag".into());
        };
        let raw_tag = xml[lt + 1..lt + 1 + gt_rel].trim();
        pos = lt + 1 + gt_rel + 1;
        if raw_tag.is_empty() {
            return Err("Empty XML tag".into());
        }
        if let Some(closing) = raw_tag.strip_prefix('/') {
            let name = closing.trim().to_ascii_lowercase();
            if let Some((top, _)) = stack.last() {
                if top == &name {
                    stack.pop();
                } else {
                    return Err("Mismatched XML tag".into());
                }
            } else {
                return Err("Unexpected closing XML tag".into());
            }
            continue;
        }
        let self_closing = raw_tag.ends_with('/');
        let inner = raw_tag.trim_end_matches('/').trim();
        let (name_part, attrs) = match inner.find(char::is_whitespace) {
            Some(idx) => (&inner[..idx], &inner[idx..]),
            None => (inner, ""),
        };
        let name = name_part.to_ascii_lowercase();
        let attr_type = extract_attr(attrs, "type").map(|s| s.to_ascii_lowercase());
        if !self_closing {
            if stack.len() + 1 > MAX_NFO_DEPTH {
                return Err("NFO XML nesting exceeds limit".into());
            }
            stack.push((name, attr_type));
        }
    }
    Ok(meta)
}

fn extract_attr(attrs: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let lower = attrs.to_ascii_lowercase();
    let idx = lower.find(&needle)?;
    let rest = attrs[idx + needle.len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_owned())
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn apply_nfo_field(meta: &mut NfoMetadata, tag: &str, attr_type: Option<&str>, value: &str) {
    match tag {
        "title" if meta.title.is_none() => meta.title = Some(value.to_owned()),
        "year" if meta.year.is_none() => {
            if let Ok(y) = value.parse::<u32>() {
                if (1880..=2100).contains(&y) {
                    meta.year = Some(y);
                }
            }
        }
        "plot" if meta.plot.is_none() => meta.plot = Some(value.to_owned()),
        "runtime" if meta.runtime.is_none() => {
            let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(r) = digits.parse::<u32>() {
                if r > 0 {
                    meta.runtime = Some(r);
                }
            }
        }
        "genre" => {
            let g = value.trim();
            if !g.is_empty() && !meta.genres.iter().any(|x| x.eq_ignore_ascii_case(g)) {
                meta.genres.push(g.to_owned());
            }
        }
        "imdbid" | "imdb" if meta.ids.imdb.is_none() => meta.ids.imdb = Some(value.to_owned()),
        "tmdbid" | "tmdb" if meta.ids.tmdb.is_none() => meta.ids.tmdb = Some(value.to_owned()),
        "tvdbid" | "tvdb" if meta.ids.tvdb.is_none() => meta.ids.tvdb = Some(value.to_owned()),
        "uniqueid" => match attr_type {
            Some("imdb") if meta.ids.imdb.is_none() => meta.ids.imdb = Some(value.to_owned()),
            Some("tmdb") if meta.ids.tmdb.is_none() => meta.ids.tmdb = Some(value.to_owned()),
            Some("tvdb") if meta.ids.tvdb.is_none() => meta.ids.tvdb = Some(value.to_owned()),
            _ => {}
        },
        _ => {}
    }
}

/// Simple relative Git-style ignore matcher scoped to a directory.
#[derive(Clone, Debug, Default)]
struct IgnoreRules {
    base: String,
    patterns: Vec<(bool, bool, bool, String)>, // (negated, dir_only, anchored, pattern)
}

impl IgnoreRules {
    fn parse(base: String, text: &str) -> Result<Self, String> {
        let mut patterns = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim_end_matches('\r');
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (negated, rest) = if let Some(r) = trimmed.strip_prefix('!') {
                (true, r)
            } else {
                (false, trimmed)
            };
            let (dir_only, rest) = if let Some(r) = rest.strip_suffix('/') {
                (true, r)
            } else {
                (false, rest)
            };
            let (anchored, pat) = if let Some(r) = rest.strip_prefix('/') {
                (true, r)
            } else {
                (rest.contains('/'), rest)
            };
            if pat.is_empty() || pat.contains("..") {
                return Err("Invalid ignore pattern".into());
            }
            patterns.push((negated, dir_only, anchored, pat.to_owned()));
        }
        Ok(Self { base, patterns })
    }

    fn matches(&self, rel_path: &str, is_dir: bool) -> Option<bool> {
        let local = if self.base.is_empty() {
            rel_path
        } else {
            rel_path
                .strip_prefix(&self.base)
                .and_then(|s| s.strip_prefix('/'))?
        };
        let basename = local.rsplit('/').next().unwrap_or(local);
        let mut decision = None;
        for (negated, dir_only, anchored, pat) in &self.patterns {
            if *dir_only && !is_dir {
                continue;
            }
            let target = if *anchored { local } else { basename };
            if glob_match(pat, target) {
                decision = Some(!negated);
            }
        }
        decision
    }
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_match_inner(&p, &t)
}

fn glob_match_inner(p: &[char], t: &[char]) -> bool {
    if p.is_empty() {
        return t.is_empty();
    }
    if p.len() >= 2 && p[0] == '*' && p[1] == '*' {
        let rest = if p.get(2) == Some(&'/') {
            &p[3..]
        } else {
            &p[2..]
        };
        for i in 0..=t.len() {
            if glob_match_inner(rest, &t[i..]) {
                return true;
            }
        }
        return false;
    }
    if p[0] == '*' {
        for i in 0..=t.len() {
            if i > 0 && t[i - 1] == '/' {
                break;
            }
            if glob_match_inner(&p[1..], &t[i..]) {
                return true;
            }
        }
        return false;
    }
    if let Some((&tc, t_rest)) = t.split_first() {
        if (p[0] == '?' && tc != '/') || p[0] == tc {
            return glob_match_inner(&p[1..], t_rest);
        }
    }
    false
}

fn is_ignored(rules: &[IgnoreRules], rel: &str, is_dir: bool) -> bool {
    let mut ignored = false;
    for rule in rules {
        if let Some(val) = rule.matches(rel, is_dir) {
            ignored = val;
        }
    }
    ignored
}

fn is_excluded_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "extras"
            | "trailers"
            | "trailer"
            | "samples"
            | "sample"
            | "behind the scenes"
            | "deleted scenes"
            | "featurettes"
            | "interviews"
            | "scenes"
            | "shorts"
            | "other"
            | "video_ts"
            | "bdmv"
            | "certificate"
    )
}

fn is_disc_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "video_ts" | "bdmv")
}

fn is_excluded_file_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    [
        "-trailer",
        "-sample",
        "-extra",
        "-extras",
        ".trailer",
        ".sample",
        "_sample",
        "_trailer",
    ]
    .iter()
    .any(|suf| lower.ends_with(suf))
}

fn is_split_part(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    for sep in ["-cd", "-part", "-pt", "-disc", ".cd", ".part", ".pt", ".disc", " part ", " cd ", " disc "] {
        if let Some(idx) = lower.rfind(sep) {
            let tail = &lower[idx + sep.len()..];
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_unsupported_video_ext(ext: &str) -> bool {
    matches!(
        ext,
        "avi" | "wmv" | "mov" | "flv" | "m4v" | "ts" | "m2ts" | "mpg" | "mpeg" | "vob" | "ogv" | "iso" | "img"
    )
}

/// Parses optional `(YYYY)` and Jellyfin provider ID tags `[imdbid-...]`, `[tmdbid-...]`, `[tvdbid-...]`
/// from a folder or file name.
pub fn parse_title_and_ids(raw: &str) -> (String, Option<u32>, ExternalIds) {
    let mut ids = ExternalIds::default();
    let mut cleaned = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(open) = rest.find('[') {
        cleaned.push_str(&rest[..open]);
        if let Some(close_rel) = rest[open + 1..].find(']') {
            let tag = rest[open + 1..open + 1 + close_rel].trim();
            let lower = tag.to_ascii_lowercase();
            let mut matched = false;
            for (p1, p2, slot) in [
                ("imdbid-", "imdbid=", &mut ids.imdb),
                ("tmdbid-", "tmdbid=", &mut ids.tmdb),
                ("tvdbid-", "tvdbid=", &mut ids.tvdb),
            ] {
                let matched_prefix = if lower.starts_with(p1) {
                    Some(p1)
                } else if lower.starts_with(p2) {
                    Some(p2)
                } else {
                    None
                };
                if let Some(prefix) = matched_prefix {
                    let val = &lower[prefix.len()..];
                    let orig_val = tag[prefix.len()..].trim();
                    if !val.is_empty() && slot.is_none() {
                        *slot = Some(orig_val.to_owned());
                    }
                    matched = true;
                    break;
                }
            }
            if !matched {
                cleaned.push('[');
                cleaned.push_str(&rest[open + 1..open + 1 + close_rel]);
                cleaned.push(']');
            }
            rest = &rest[open + 1 + close_rel + 1..];
        } else {
            cleaned.push_str(&rest[open..]);
            rest = "";
        }
    }
    cleaned.push_str(rest);
    let mut year = None;
    let trimmed = cleaned.trim();
    let mut title = trimmed.to_owned();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') {
            let candidate = &trimmed[open + 1..trimmed.len() - 1];
            if candidate.len() == 4 && candidate.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(y) = candidate.parse::<u32>() {
                    if (1880..=2100).contains(&y) {
                        year = Some(y);
                        title = trimmed[..open].trim().to_owned();
                    }
                }
            }
        }
    }
    if title.is_empty() {
        title = raw.trim().to_owned();
    }
    (title, year, ids)
}

fn parse_season_dir(name: &str) -> Option<u32> {
    let lower = name.trim().to_ascii_lowercase();
    let num = lower.strip_prefix("season ")?.trim();
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    num.parse().ok()
}

/// Parses `SxxEyy`, `SxxEyy-Ezz`, `SxxEyyEzz`, `SxxEyy-zz` (case-insensitive).
/// Returns `Ok(Some((season, ep_start, ep_end, title_and_version)))`, `Ok(None)` if not matched,
/// or `Err(())` for a conflicting range (e.g. `S01E03-E01` or `S01E01-S02E02`).
fn natural_filename(left: &str, right: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (left.as_bytes(), right.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            fn trim_zeros(s: &[u8]) -> &[u8] {
                let i = s.iter().position(|&c| c != b'0').unwrap_or(s.len());
                &s[i..]
            }
            let (n, m) = (digits(a), digits(b));
            let (da, db) = (trim_zeros(&a[..n]), trim_zeros(&b[..m]));
            let order = da.len().cmp(&db.len()).then_with(|| da.cmp(db));
            if !order.is_eq() {
                return order;
            }
            a = &a[n..];
            b = &b[m..];
        } else {
            if x != y {
                return x.cmp(y);
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len()).then_with(|| left.cmp(right))
}

fn parse_episode_stem(stem: &str) -> Result<Option<(u32, u32, u32, String)>, ()> {
    let bytes = stem.as_bytes();
    for i in 0..bytes.len() {
        if !bytes[i].eq_ignore_ascii_case(&b's') {
            continue;
        }
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        let mut p = i + 1;
        let s_start = p;
        while p < bytes.len() && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p == s_start || p >= bytes.len() || !bytes[p].eq_ignore_ascii_case(&b'e') {
            continue;
        }
        let season: u32 = match std::str::from_utf8(&bytes[s_start..p])
            .ok()
            .and_then(|s| s.parse().ok())
        {
            Some(v) => v,
            None => continue,
        };
        p += 1;
        let e1_start = p;
        while p < bytes.len() && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p == e1_start {
            continue;
        }
        let ep_start: u32 = match std::str::from_utf8(&bytes[e1_start..p])
            .ok()
            .and_then(|s| s.parse().ok())
        {
            Some(v) => v,
            None => continue,
        };
        let mut ep_end = ep_start;
        // Optional range suffix: -E02, E02, -02, -S02E02
        if p < bytes.len() && (bytes[p] == b'-' || bytes[p].eq_ignore_ascii_case(&b'e')) {
            let mut q = p;
            if bytes[q] == b'-' {
                q += 1;
                if q < bytes.len() && bytes[q].eq_ignore_ascii_case(&b's') {
                    // Cross-season range like S01E01-S02E02 is conflicting
                    return Err(());
                }
            }
            if q < bytes.len() && bytes[q].eq_ignore_ascii_case(&b'e') {
                q += 1;
            }
            let e2_start = q;
            while q < bytes.len() && bytes[q].is_ascii_digit() {
                q += 1;
            }
            if q > e2_start && (bytes[p] == b'-' || bytes[p].eq_ignore_ascii_case(&b'e')) {
                // Only treat `-NN` as episode range when not followed by digits/letters forming a word
                let valid_end = q == bytes.len() || !bytes[q].is_ascii_alphanumeric();
                if valid_end {
                    if let Ok(end_num) = std::str::from_utf8(&bytes[e2_start..q])
                        .unwrap_or("")
                        .parse::<u32>()
                    {
                        if end_num < ep_start {
                            return Err(());
                        }
                        ep_end = end_num;
                        p = q;
                    }
                }
            }
        }
        let rest = stem[p..]
            .trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '.' || c == '_')
            .trim();
        return Ok(Some((season, ep_start, ep_end, rest.to_owned())));
    }
    Ok(None)
}

fn load_dir_ignore(
    root: &Path,
    rel_dir: &str,
    entries: &[fs::DirEntry],
) -> Result<Option<(bool, IgnoreRules)>, String> {
    let has_ignore = entries
        .iter()
        .any(|e| e.file_name().to_string_lossy() == ".ignore");
    if !has_ignore {
        return Ok(None);
    }
    let rel = if rel_dir.is_empty() {
        ".ignore".to_owned()
    } else {
        format!("{rel_dir}/.ignore")
    };
    let (text, _) = read_small_text(root, &rel, MAX_IGNORE_BYTES)?;
    if text.trim().is_empty() {
        return Ok(Some((true, IgnoreRules::default())));
    }
    let rules = IgnoreRules::parse(rel_dir.to_owned(), &text)?;
    Ok(Some((false, rules)))
}

fn pick_art(
    files: &[(String, String, FileIdentity)], // (lower_name, rel_path, meta)
    names: &[&str],
) -> Option<(String, FileIdentity)> {
    for target in names {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let wanted = format!("{target}.{ext}");
            if let Some((_, rel, meta)) = files.iter().find(|(n, _, _)| n == &wanted) {
                return Some((rel.clone(), *meta));
            }
        }
    }
    None
}

fn stamp_of(items: &[Option<FileIdentity>]) -> String {
    let mut hasher = Sha256::new();
    for item in items.iter().flatten() {
        hasher.update(item.dev.to_le_bytes());
        hasher.update(item.ino.to_le_bytes());
        hasher.update(item.size.to_le_bytes());
        hasher.update(item.modified.to_le_bytes());
    }
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Enumerate the opened directory, including when an ancestor is renamed.
pub fn directory_entries(dir:&Path)->std::io::Result<fs::ReadDir>{
    #[cfg(target_os="linux")]
    {
        use std::os::fd::AsRawFd;
        let file=open_dir_nofollow(dir).map_err(std::io::Error::other)?;
        fs::read_dir(format!("/proc/self/fd/{}",file.as_raw_fd()))
    }
    #[cfg(not(target_os="linux"))]
    {fs::read_dir(dir)}
}

fn list_real_entries(dir: &Path) -> Result<Vec<(String, String, fs::Metadata)>, String> {
    let mut out = Vec::new();
    let rd = directory_entries(dir).map_err(|_| "Library read failed")?;
    for entry in rd {
        let entry = entry.map_err(|_| "Library read failed")?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().map_err(|_| "Library read failed")?;
        out.push((name, dir.join(entry.file_name()).to_string_lossy().into_owned(), meta));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn merge_nfo(base: &mut NfoMetadata, nfo: NfoMetadata) {
    if nfo.title.is_some() {
        base.title = nfo.title;
    }
    if nfo.year.is_some() {
        base.year = nfo.year;
    }
    if nfo.plot.is_some() {
        base.plot = nfo.plot;
    }
    if nfo.runtime.is_some() {
        base.runtime = nfo.runtime;
    }
    if !nfo.genres.is_empty() {
        base.genres = nfo.genres;
    }
    if nfo.ids.imdb.is_some() {
        base.ids.imdb = nfo.ids.imdb;
    }
    if nfo.ids.tmdb.is_some() {
        base.ids.tmdb = nfo.ids.tmdb;
    }
    if nfo.ids.tvdb.is_some() {
        base.ids.tvdb = nfo.ids.tvdb;
    }
}

/// Full Jellyfin-convention discovery for a read-only local root.
pub fn discover(
    root: &Path,
    kind: &str,
    cancel: Option<&AtomicBool>,
    max_entries: usize,
) -> Result<Discovery, String> {
    if !root.is_absolute() || !matches!(kind, "movie" | "series") {
        return Err("Invalid library root".into());
    }
    let id = root_identity(root)?;
    let mut out = Discovery {
        root_identity: Some(id),
        ..Default::default()
    };
    let mut rules = Vec::new();
    let root_entries_raw = directory_entries(root)
        .map_err(|_| "Library read failed")?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Library read failed")?;
    if let Some((skip_all, rule)) = load_dir_ignore(root, "", &root_entries_raw)? {
        if skip_all {
            return Ok(out);
        }
        rules.push(rule);
    }

    let mut pending = vec![(String::new(), rules)];
    let mut visited = 0;
    while let Some((base,rules)) = pending.pop() {
    let top = list_real_entries(&root.join(&base))?;
    for (name, _, meta) in top {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan canceled".into());
        }
        if name.starts_with('.') {
            continue;
        }
        if meta.file_type().is_symlink() {
            out.skipped += 1;
            continue;
        }
        let name = if base.is_empty(){name}else{format!("{base}/{name}")};
        if is_ignored(&rules, &name, meta.is_dir()) {
            continue;
        }
        if !meta.is_dir() {
            let ext = Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if media_mime(&name).is_some() || is_unsupported_video_ext(&ext) {
                out.skipped += 1;
            }
            continue;
        }
        let leaf = name.rsplit('/').next().unwrap_or(&name);
        if is_disc_dir_name(leaf) {
            out.skipped += 1;
            continue;
        }
        if is_excluded_dir_name(leaf) {
            continue;
        }
        visited += 1;
        if visited > max_entries || name.matches('/').count() >= 16 {
            return Err("Library exceeds directory limit".into());
        }
        let entries = directory_entries(&root.join(&name)).and_then(|dir| dir.collect::<Result<Vec<_>,_>>()).map_err(|_| "Library read failed")?;
        let title = entries.iter().any(|e|{
            let file = e.file_name();
            let file = file.to_string_lossy();
            if kind=="movie" {media_mime(&file).is_some() || file.eq_ignore_ascii_case("movie.nfo")}
            else {parse_season_dir(&file).is_some() || file.eq_ignore_ascii_case("tvshow.nfo")}
        });
        if !title {
            let mut nested=rules.clone();
            if let Some((skip,rule))=load_dir_ignore(root,&name,&entries)?{
                if skip {continue;}
                nested.push(rule);
            }
            pending.push((name,nested));
        } else if kind == "movie" {
            discover_movie_folder(root, &name, &rules, cancel, max_entries, &mut out)?;
        } else {
            discover_show_folder(root, &name, &rules, cancel, max_entries, &mut out)?;
        }
    }
    }
    // Prefer the existing shallow path when a grouped episode is hard linked.
    out.shows.sort_by_key(|s| s.folder.matches('/').count());
    let mut seen = std::collections::HashSet::new();
    for show in &mut out.shows {
        for season in &mut show.seasons {
            for ep in &mut season.episodes {
                ep.versions.retain(|v| v.identity.ino==0 || seen.insert((v.identity,ep.season,ep.episode_start,ep.episode_end)));
            }
            season.episodes.retain(|ep| !ep.versions.is_empty());
        }
        show.seasons.retain(|s| !s.episodes.is_empty());
    }
    out.shows.retain(|s| !s.seasons.is_empty());
    out.movies.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    out.shows.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(out)
}

fn discover_movie_folder(
    root: &Path,
    folder: &str,
    parent_rules: &[IgnoreRules],
    cancel: Option<&AtomicBool>,
    max_entries: usize,
    out: &mut Discovery,
) -> Result<(), String> {
    let dir = root.join(folder);
    let raw_entries = directory_entries(&dir)
        .map_err(|_| "Library read failed")?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Library read failed")?;
    let mut rules = parent_rules.to_vec();
    if let Some((skip_all, rule)) = load_dir_ignore(root, folder, &raw_entries)? {
        if skip_all {
            return Ok(());
        }
        rules.push(rule);
    }

    let entries = list_real_entries(&dir)?;
    let folder_stem = folder.rsplit('/').next().unwrap_or(folder);
    let folder_lower = folder_stem.to_ascii_lowercase();
    let mut versions = Vec::new();
    let mut art_files = Vec::new();
    let mut movie_nfo: Option<(String, FileIdentity)> = None;
    let mut stem_nfo: Option<(String, FileIdentity)> = None;

    for (name, _, meta) in entries {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan canceled".into());
        }
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{folder}/{name}");
        if meta.file_type().is_symlink() {
            out.skipped += 1;
            continue;
        }
        if is_ignored(&rules, &rel, meta.is_dir()) {
            continue;
        }
        if meta.is_dir() {
            if is_disc_dir_name(&name) {
                out.skipped += 1;
            }
            continue;
        }
        if !meta.is_file() {
            out.skipped += 1;
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if lower == "movie.nfo" {
            let ident = extract_file_identity(&meta);
            movie_nfo = Some((rel, ident));
            continue;
        }
        if ext == "nfo" && stem.eq_ignore_ascii_case(folder_stem) {
            let ident = extract_file_identity(&meta);
            stem_nfo = Some((rel, ident));
            continue;
        }
        if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            let ident = extract_file_identity(&meta);
            art_files.push((lower, rel, ident));
            continue;
        }
        if is_unsupported_video_ext(&ext) {
            out.skipped += 1;
            continue;
        }
        let Some(mime) = media_mime(&name) else {
            continue;
        };
        out.examined += 1;
        if out.examined > max_entries {
            return Err("Library exceeds entry limit".into());
        }
        if is_excluded_file_stem(stem) {
            continue;
        }
        if is_split_part(stem) {
            out.skipped += 1;
            continue;
        }
        let stem_lower = stem.to_ascii_lowercase();
        let label = if stem_lower == folder_lower {
            String::new()
        } else if let Some(tail) = stem_lower.strip_prefix(&folder_lower) {
            let first = tail.chars().next();
            if first.is_some_and(|c| matches!(c, '-' | '.' | '_' | ' ' | '[' | '(')) {
                let raw_tail = &stem[folder_stem.len()..];
                raw_tail
                    .trim_start_matches(|c: char| matches!(c, '-' | '.' | '_' | ' '))
                    .trim_matches(|c: char| c == '[' || c == ']')
                    .trim()
                    .to_owned()
            } else {
                out.skipped += 1;
                continue;
            }
        } else {
            out.skipped += 1;
            continue;
        };
        let (_, identity) = open_relative_with_identity(root, Path::new(&rel))?;
        versions.push(DiscoveredVersion {
            relative: rel,
            label,
            mime,
            identity,
        });
    }

    if versions.is_empty() {
        return Ok(());
    }
    versions.sort_by(|a, b| {
        (!a.label.is_empty())
            .cmp(&(!b.label.is_empty()))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.relative.cmp(&b.relative))
    });

    let (parsed_title, parsed_year, parsed_ids) = parse_title_and_ids(folder.rsplit('/').next().unwrap_or(folder));
    let mut nfo_meta = NfoMetadata {
        title: Some(parsed_title),
        year: parsed_year,
        ids: parsed_ids,
        ..Default::default()
    };
    let chosen_nfo = movie_nfo.or(stem_nfo);
    let mut sidecars = Vec::new();
    if let Some((nfo_rel, nfo_id)) = chosen_nfo {
        sidecars.push(Some(nfo_id));
        if let Ok((text, _)) = read_small_text(root, &nfo_rel, MAX_NFO_BYTES) {
            if let Ok(parsed) = parse_nfo(&text) {
                merge_nfo(&mut nfo_meta, parsed);
            }
        }
    }
    let poster = pick_art(&art_files, &["poster", "folder", "cover"]);
    let backdrop = pick_art(&art_files, &["backdrop", "fanart"]);
    sidecars.push(poster.as_ref().map(|x| x.1));
    sidecars.push(backdrop.as_ref().map(|x| x.1));

    let art = ArtSet {
        poster: poster.map(|x| x.0),
        backdrop: backdrop.map(|x| x.0),
        thumb: None,
    };

    out.movies.push(DiscoveredMovie {
        folder: folder.to_owned(),
        title: nfo_meta.title.unwrap_or_else(|| folder.to_owned()),
        year: nfo_meta.year,
        plot: nfo_meta.plot,
        runtime: nfo_meta.runtime,
        genres: nfo_meta.genres,
        ids: nfo_meta.ids,
        art,
        sidecar_stamp: stamp_of(&sidecars),
        versions,
    });
    Ok(())
}

fn discover_show_folder(
    root: &Path,
    folder: &str,
    parent_rules: &[IgnoreRules],
    cancel: Option<&AtomicBool>,
    max_entries: usize,
    out: &mut Discovery,
) -> Result<(), String> {
    let dir = root.join(folder);
    let raw_entries = directory_entries(&dir)
        .map_err(|_| "Library read failed")?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Library read failed")?;
    let mut rules = parent_rules.to_vec();
    if let Some((skip_all, rule)) = load_dir_ignore(root, folder, &raw_entries)? {
        if skip_all {
            return Ok(());
        }
        rules.push(rule);
    }

    let entries = list_real_entries(&dir)?;
    let mut art_files = Vec::new();
    let mut show_nfo: Option<(String, FileIdentity)> = None;
    let mut season_dirs = Vec::new();

    for (name, _, meta) in entries {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan canceled".into());
        }
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{folder}/{name}");
        if meta.file_type().is_symlink() {
            out.skipped += 1;
            continue;
        }
        if is_ignored(&rules, &rel, meta.is_dir()) {
            continue;
        }
        if meta.is_dir() {
            if is_disc_dir_name(&name) {
                out.skipped += 1;
                continue;
            }
            if is_excluded_dir_name(&name) {
                continue;
            }
            if let Some(num) = parse_season_dir(&name) {
                season_dirs.push((num, name));
            } else {
                out.skipped += 1;
            }
            continue;
        }
        if !meta.is_file() {
            out.skipped += 1;
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if lower == "tvshow.nfo" {
            show_nfo = Some((rel, extract_file_identity(&meta)));
        } else if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            art_files.push((lower, rel, extract_file_identity(&meta)));
        } else if media_mime(&name).is_some() || is_unsupported_video_ext(&ext) {
            out.skipped += 1;
        }
    }

    season_dirs.sort_by_key(|(num, _)| *num);

    let (parsed_title, parsed_year, parsed_ids) = parse_title_and_ids(folder.rsplit('/').next().unwrap_or(folder));
    let mut show_meta = NfoMetadata {
        title: Some(parsed_title),
        year: parsed_year,
        ids: parsed_ids,
        ..Default::default()
    };
    let mut show_sidecars = Vec::new();
    if let Some((nfo_rel, nfo_id)) = show_nfo {
        show_sidecars.push(Some(nfo_id));
        if let Ok((text, _)) = read_small_text(root, &nfo_rel, MAX_NFO_BYTES) {
            if let Ok(parsed) = parse_nfo(&text) {
                merge_nfo(&mut show_meta, parsed);
            }
        }
    }
    let show_poster = pick_art(&art_files, &["poster", "folder", "cover"]);
    let show_backdrop = pick_art(&art_files, &["backdrop", "fanart"]);
    show_sidecars.push(show_poster.as_ref().map(|x| x.1));
    show_sidecars.push(show_backdrop.as_ref().map(|x| x.1));
    let show_art = ArtSet {
        poster: show_poster.map(|x| x.0),
        backdrop: show_backdrop.map(|x| x.0),
        thumb: None,
    };

    let mut seasons = Vec::new();
    for (season_num, season_name) in season_dirs {
        if let Some(season) = discover_season_folder(
            root,
            folder,
            season_num,
            &season_name,
            &rules,
            &show_art,
            cancel,
            max_entries,
            out,
        )? {
            seasons.push(season);
        }
    }
    if seasons.is_empty() {
        return Ok(());
    }
    out.shows.push(DiscoveredShow {
        folder: folder.to_owned(),
        title: show_meta.title.unwrap_or_else(|| folder.to_owned()),
        year: show_meta.year,
        plot: show_meta.plot,
        runtime: show_meta.runtime,
        genres: show_meta.genres,
        ids: show_meta.ids,
        art: show_art,
        sidecar_stamp: stamp_of(&show_sidecars),
        seasons,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn discover_season_folder(
    root: &Path,
    show_folder: &str,
    season_num: u32,
    season_name: &str,
    parent_rules: &[IgnoreRules],
    show_art: &ArtSet,
    cancel: Option<&AtomicBool>,
    max_entries: usize,
    out: &mut Discovery,
) -> Result<Option<DiscoveredSeason>, String> {
    let rel_season = format!("{show_folder}/{season_name}");
    let dir = root.join(&rel_season);
    let raw_entries = directory_entries(&dir)
        .map_err(|_| "Library read failed")?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Library read failed")?;
    let mut rules = parent_rules.to_vec();
    if let Some((skip_all, rule)) = load_dir_ignore(root, &rel_season, &raw_entries)? {
        if skip_all {
            return Ok(None);
        }
        rules.push(rule);
    }

    let entries = list_real_entries(&dir)?;
    let mut season_nfo: Option<(String, FileIdentity)> = None;
    let mut ep_nfos: HashMap<String, (String, FileIdentity)> = HashMap::new();
    let mut art_files = Vec::new();
    let mut thumbs: HashMap<String, (String, FileIdentity)> = HashMap::new();
    let mut video_files = Vec::new();

    for (name, _, meta) in entries {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("Scan canceled".into());
        }
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{rel_season}/{name}");
        if meta.file_type().is_symlink() {
            out.skipped += 1;
            continue;
        }
        if is_ignored(&rules, &rel, meta.is_dir()) {
            continue;
        }
        if meta.is_dir() {
            if is_disc_dir_name(&name) {
                out.skipped += 1;
            }
            continue;
        }
        if !meta.is_file() {
            out.skipped += 1;
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let stem_lower = stem.to_ascii_lowercase();
        if lower == "season.nfo" {
            season_nfo = Some((rel, extract_file_identity(&meta)));
        } else if ext == "nfo" {
            ep_nfos.insert(stem_lower, (rel, extract_file_identity(&meta)));
        } else if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            if let Some(base) = stem_lower.strip_suffix("-thumb") {
                thumbs.insert(base.to_owned(), (rel, extract_file_identity(&meta)));
            } else {
                art_files.push((lower, rel, extract_file_identity(&meta)));
            }
        } else if is_unsupported_video_ext(&ext) {
            out.skipped += 1;
        } else if let Some(mime) = media_mime(&name) {
            let stem_owned = stem.to_owned();
            video_files.push((name, stem_owned, rel, mime));
        }
    }

    let mut season_meta = NfoMetadata::default();
    if let Some((nfo_rel, _)) = season_nfo {
        if let Ok((text, _)) = read_small_text(root, &nfo_rel, MAX_NFO_BYTES) {
            if let Ok(parsed) = parse_nfo(&text) {
                merge_nfo(&mut season_meta, parsed);
            }
        }
    }
    let season_poster = pick_art(&art_files, &["poster", "folder", "cover"])
        .map(|x| x.0)
        .or_else(|| show_art.poster.clone());
    let season_backdrop = pick_art(&art_files, &["backdrop", "fanart"])
        .map(|x| x.0)
        .or_else(|| show_art.backdrop.clone());
    let season_art = ArtSet {
        poster: season_poster,
        backdrop: season_backdrop,
        thumb: None,
    };

    let is_special = season_num == 0;
    let mut grouped: BTreeMap<(u32, u32), DiscoveredEpisode> = BTreeMap::new();
    let mut synthetic_special = 10_000u32;

    let parse = |stem: &str| {
        if stem.starts_with(['E','e']) && stem.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
            parse_episode_stem(&format!("S{season_num}{stem}"))
        } else { parse_episode_stem(stem) }
    };
    let mut files = Vec::new();
    for (name, stem, rel, mime) in video_files {
        out.examined += 1;
        if out.examined > max_entries {
            return Err("Library exceeds entry limit".into());
        }
        if is_excluded_file_stem(&stem) {
            continue;
        }
        if is_split_part(&stem) {
            out.skipped += 1;
            continue;
        }
        let parsed = parse(&stem);
        files.push((name, stem, rel, mime, parsed));
    }
    // Process numbered ranges first so inferred episodes never split a range.
    files.sort_by(|a,b| a.4.as_ref().is_ok_and(Option::is_none).cmp(&b.4.as_ref().is_ok_and(Option::is_none))
        .then_with(|| natural_filename(&a.0,&b.0)));
    let mut inferred = 1;
    for (_, stem, rel, mime, parsed) in files {
        let (ep_start, ep_end, raw_title) = match parsed {
            Ok(Some((s_file, start, end, rest))) => {
                if s_file != season_num {
                    out.skipped += 1;
                    continue;
                }
                (start, end, rest)
            }
            Ok(None) if is_special => {
                let num = synthetic_special;
                synthetic_special += 1;
                (num, num, stem.clone())
            }
            Ok(None) => {
                while let Some((&(start,end),_)) = grouped.range((inferred,0)..).next() {
                    if start != inferred { break; }
                    inferred = end.checked_add(1).ok_or("Episode number overflow")?;
                }
                let n = inferred;
                inferred = inferred.checked_add(1).ok_or("Episode number overflow")?;
                (n,n,stem.clone())
            }
            Err(()) => {
                out.skipped += 1;
                continue;
            }
        };
        let (_, identity) = open_relative_with_identity(root, Path::new(&rel))?;
        let stem_lower = stem.to_ascii_lowercase();
        let label = extract_version_label(&raw_title);
        let title_clean = strip_version_label(&raw_title);
        let default_title = if !title_clean.is_empty() {
            title_clean
        } else if ep_start == ep_end {
            format!("Episode {ep_start}")
        } else {
            format!("Episodes {ep_start}-{ep_end}")
        };
        let nfo = ep_nfos.get(&stem_lower).cloned();
        let thumb = thumbs.get(&stem_lower).cloned();

        let entry = grouped
            .entry((ep_start, ep_end))
            .or_insert_with(|| {
                let mut ep_meta = NfoMetadata {
                    title: Some(default_title.clone()),
                    ..Default::default()
                };
                let mut sidecars = Vec::new();
                if let Some((nfo_rel, nfo_id)) = nfo {
                    sidecars.push(Some(nfo_id));
                    if let Ok((text, _)) = read_small_text(root, &nfo_rel, MAX_NFO_BYTES) {
                        if let Ok(parsed) = parse_nfo(&text) {
                            merge_nfo(&mut ep_meta, parsed);
                        }
                    }
                }
                sidecars.push(thumb.as_ref().map(|x| x.1));
                let art = ArtSet {
                    poster: season_art.poster.clone(),
                    backdrop: season_art.backdrop.clone(),
                    thumb: thumb.map(|x| x.0).or_else(|| season_art.poster.clone()),
                };
                DiscoveredEpisode {
                    season: season_num,
                    episode_start: ep_start,
                    episode_end: ep_end,
                    is_special,
                    title: ep_meta.title.unwrap_or(default_title),
                    plot: ep_meta.plot,
                    runtime: ep_meta.runtime,
                    ids: ep_meta.ids,
                    art,
                    sidecar_stamp: stamp_of(&sidecars),
                    versions: Vec::new(),
                }
            });
        entry.versions.push(DiscoveredVersion {
            relative: rel,
            label,
            mime,
            identity,
        });
    }

    if grouped.is_empty() {
        return Ok(None);
    }
    let mut episodes: Vec<_> = grouped.into_values().collect();
    for ep in &mut episodes {
        ep.versions.sort_by(|a, b| {
            (!a.label.is_empty())
                .cmp(&(!b.label.is_empty()))
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.relative.cmp(&b.relative))
        });
    }
    let title = season_meta.title.unwrap_or_else(|| {
        if is_special {
            "Specials".to_owned()
        } else {
            format!("Season {season_num:02}")
        }
    });
    Ok(Some(DiscoveredSeason {
        season: season_num,
        folder: season_name.to_owned(),
        title,
        plot: season_meta.plot,
        art: season_art,
        episodes,
    }))
}

fn extract_version_label(tail: &str) -> String {
    if let Some(open) = tail.rfind('[') {
        if tail.ends_with(']') {
            let inner = tail[open + 1..tail.len() - 1].trim();
            if !inner.to_ascii_lowercase().starts_with("imdbid")
                && !inner.to_ascii_lowercase().starts_with("tmdbid")
                && !inner.to_ascii_lowercase().starts_with("tvdbid")
            {
                return inner.to_owned();
            }
        }
    }
    if let Some(idx) = tail.rfind(" - ") {
        let candidate = tail[idx + 3..].trim();
        if !candidate.is_empty() {
            return candidate.to_owned();
        }
    }
    String::new()
}

fn strip_version_label(tail: &str) -> String {
    let label = extract_version_label(tail);
    if label.is_empty() {
        return tail.trim().to_owned();
    }
    let without = if let Some(idx) = tail.rfind('[') {
        if tail.ends_with(']') {
            &tail[..idx]
        } else {
            tail
        }
    } else if let Some(idx) = tail.rfind(" - ") {
        &tail[..idx]
    } else {
        tail
    };
    without.trim().to_owned()
}

/// Compatibility helper returning flat items for quick discovery callers.
pub fn scan(root: &Path, kind: &str) -> Result<Scan, String> {
    let discovered = discover(root, kind, None, 100_000)?;
    let mut items = Vec::new();
    for movie in discovered.movies {
        if let Some(first) = movie.versions.first() {
            items.push(DiscoveredFile {
                item: Item {
                    id: opaque("m", &format!("{kind}:{}", movie.folder)),
                    kind: "movie".into(),
                    parent: None,
                    title: movie.title,
                    raw: serde_json::json!({"source":"local","file":first.relative}).to_string(),
                    added: None,
                },
                relative: PathBuf::from(&first.relative),
            });
        }
    }
    for show in discovered.shows {
        let show_id = opaque("s", &format!("{kind}:{}", show.folder));
        for season in show.seasons {
            for ep in season.episodes {
                if let Some(first) = ep.versions.first() {
                    items.push(DiscoveredFile {
                        item: Item {
                            id: opaque(
                                "e",
                                &format!(
                                    "{kind}:{}:{}:{}..{}",
                                    show.folder, season.season, ep.episode_start, ep.episode_end
                                ),
                            ),
                            kind: "episode".into(),
                            parent: Some(show_id.clone()),
                            title: format!("S{:02}E{:02} {}", ep.season, ep.episode_start, ep.title),
                            raw: serde_json::json!({"source":"local","file":first.relative,"season":ep.season,"episode":ep.episode_start}).to_string(),
                            added: None,
                        },
                        relative: PathBuf::from(&first.relative),
                    });
                }
            }
        }
    }
    Ok(Scan {
        items,
        skipped: discovered.skipped,
    })
}

pub fn opaque(prefix: &str, seed: &str) -> String {
    let hash = Sha256::digest(seed.as_bytes());
    format!(
        "{prefix}_{}",
        hash[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("mh-local-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn local_library_infers_gaps() {
        let root = temp_dir("inferred");
        let dir = root.join("Show/Season 01");
        fs::create_dir_all(&dir).unwrap();
        for file in [
            "Part 10.mkv",
            "Part 2.mkv",
            "Part 002.mkv",
            "S01E02-E03 - 1080p.mkv",
            "S01E02-E03 - 720p.mkv",
            "E05 - Explicit.mkv",
            "S02E01 - Wrong Season.mkv",
            "S01E04-E02 - Bad Range.mkv",
            "Part 1-sample.mkv",
        ] {
            fs::write(dir.join(file), b"video").unwrap();
        }
        fs::write(
            dir.join("Part 2.nfo"),
            "<episodedetails><title>Custom Two</title></episodedetails>",
        )
        .unwrap();
        fs::write(dir.join("Part 2-thumb.jpg"), b"img").unwrap();

        let scan1 = discover(&root, "series", None, 100).unwrap();
        let scan2 = discover(&root, "series", None, 100).unwrap();
        let episodes = &scan1.shows[0].seasons[0].episodes;
        let eps2 = &scan2.shows[0].seasons[0].episodes;
        assert_eq!(
            episodes.iter().map(|e| e.episode_start).collect::<Vec<_>>(),
            vec![1, 2, 4, 5, 6]
        );
        assert_eq!(
            eps2.iter().map(|e| (e.episode_start, e.title.as_str())).collect::<Vec<_>>(),
            episodes.iter().map(|e| (e.episode_start, e.title.as_str())).collect::<Vec<_>>()
        );
        assert_eq!(episodes[0].title, "Part 002");
        assert_eq!(episodes[1].versions.len(), 2);
        assert_eq!(episodes[2].title, "Custom Two");
        assert!(episodes[2].art.thumb.is_some());
        assert_eq!(episodes[3].title, "Explicit");
        assert_eq!(episodes[4].title, "Part 10");
        assert!(scan1.skipped >= 2);
    }

    #[test]
    fn local_library_infers_unnumbered_season_natural_order() {
        let root = temp_dir("inferred_unnumbered");
        let dir = root.join("Anthology/Season 01");
        fs::create_dir_all(&dir).unwrap();
        for file in ["Part 10.mkv", "Part 2.mkv", "Part 1.mkv"] {
            fs::write(dir.join(file), b"video").unwrap();
        }
        let scan = discover(&root, "series", None, 100).unwrap();
        let episodes = &scan.shows[0].seasons[0].episodes;
        assert_eq!(
            episodes
                .iter()
                .map(|e| (e.episode_start, e.title.as_str()))
                .collect::<Vec<_>>(),
            vec![(1, "Part 1"), (2, "Part 2"), (3, "Part 10")]
        );
    }

    #[test]
    fn local_library_grouped_season_and_hard_link() {
        let root = temp_dir("grouped");
        let dir = root.join("Miscellaneous/Signal House (2022)/Season 01");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("E01 - Arrival.mkv");
        fs::write(&file, b"episode").unwrap();
        let scan = discover(&root,"series",None,100).unwrap();
        assert_eq!(scan.shows[0].title,"Signal House");
        assert_eq!(scan.shows[0].seasons[0].episodes[0].episode_start,1);
        let alias = root.join("Signal House (2022)/Season 01");
        fs::create_dir_all(&alias).unwrap();
        fs::hard_link(file,alias.join("S01E01 - Arrival.mkv")).unwrap();
        assert_eq!(discover(&root,"series",None,100).unwrap().shows.len(),1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_library_parses_jellyfin_fixture_tree() {
        let movies = temp_dir("movies");
        let shows = temp_dir("shows");
        let mdir = movies.join("North Pier (2024) [tmdbid-12345]");
        fs::create_dir_all(&mdir).unwrap();
        fs::write(mdir.join("North Pier (2024) [tmdbid-12345].mp4"), b"primary").unwrap();
        fs::write(mdir.join("North Pier (2024) [tmdbid-12345] - 1080p.mkv"), b"hd").unwrap();
        fs::write(
            mdir.join("movie.nfo"),
            r#"<movie><title>North Pier</title><year>2024</year><plot>Harbor story.</plot><runtime>95</runtime><genre>Drama</genre><genre>Mystery</genre><uniqueid type="tmdb">12345</uniqueid><playcount>9</playcount><watched>true</watched></movie>"#,
        )
        .unwrap();
        fs::write(mdir.join("poster.jpg"), b"\xff\xd8\xff\xe0fakejpeg").unwrap();
        fs::write(mdir.join("North Pier (2024) [tmdbid-12345]-trailer.mp4"), b"skip").unwrap();

        let md = discover(&movies, "movie", None, 100).unwrap();
        assert_eq!(md.movies.len(), 1);
        let movie = &md.movies[0];
        assert_eq!(movie.title, "North Pier");
        assert_eq!(movie.year, Some(2024));
        assert_eq!(movie.runtime, Some(95));
        assert_eq!(movie.genres, vec!["Drama", "Mystery"]);
        assert_eq!(movie.ids.tmdb.as_deref(), Some("12345"));
        assert_eq!(movie.versions.len(), 2);
        assert_eq!(movie.versions[0].label, "");
        assert_eq!(movie.versions[1].label, "1080p");
        assert!(movie.art.poster.is_some());

        let sdir = shows.join("Signal House (2022) [tvdbid-67890]");
        fs::create_dir_all(sdir.join("Season 00")).unwrap();
        fs::create_dir_all(sdir.join("Season 01")).unwrap();
        fs::write(
            sdir.join("tvshow.nfo"),
            "<tvshow><title>Signal House</title><year>2022</year><tvdbid>67890</tvdbid></tvshow>",
        )
        .unwrap();
        fs::write(sdir.join("Season 00/Signal House S00E01 - First Light.mkv"), b"s0").unwrap();
        fs::write(sdir.join("Season 01/season.nfo"), "<season><title>Season One</title></season>").unwrap();
        fs::write(sdir.join("Season 01/Signal House S01E01-E02 - Arrival.mkv"), b"e12").unwrap();
        fs::write(sdir.join("Season 01/Signal House S01E03 - Return.mp4"), b"e3").unwrap();
        fs::write(
            sdir.join("Season 01/Signal House S01E03 - Return.nfo"),
            "<episodedetails><title>Return</title><plot>The return.</plot></episodedetails>",
        )
        .unwrap();
        fs::write(
            sdir.join("Season 01/Signal House S01E03 - Return-thumb.jpg"),
            b"\xff\xd8\xff\xe0thumb",
        )
        .unwrap();

        let sd = discover(&shows, "series", None, 100).unwrap();
        assert_eq!(sd.shows.len(), 1);
        let show = &sd.shows[0];
        assert_eq!(show.seasons.len(), 2);
        let s0 = &show.seasons[0];
        let s1 = &show.seasons[1];
        assert_eq!(s0.episodes.len(), 1);
        assert!(s0.episodes[0].is_special);
        assert_eq!(s1.title, "Season One");
        assert_eq!(s1.episodes.len(), 2);
        assert_eq!(s1.episodes[0].episode_start, 1);
        assert_eq!(s1.episodes[0].episode_end, 2);
        assert_eq!(s1.episodes[1].episode_start, 3);
        assert!(s1.episodes[1].art.thumb.is_some());

        let _ = fs::remove_dir_all(movies);
        let _ = fs::remove_dir_all(shows);
    }

    #[test]
    fn local_library_rejects_malformed_nfo_and_respects_ignore() {
        assert!(parse_nfo("<!DOCTYPE foo><movie/>").is_err());
        assert!(parse_nfo("<movie><title>ok</title></movie>").is_ok());

        let root = temp_dir("ignore");
        let kept = root.join("Kept (2024)");
        let ignored = root.join("Ignored (2024)");
        fs::create_dir_all(&kept).unwrap();
        fs::create_dir_all(&ignored).unwrap();
        fs::write(kept.join("Kept (2024).mp4"), b"ok").unwrap();
        fs::write(ignored.join("Ignored (2024).mp4"), b"skip").unwrap();
        fs::write(ignored.join(".ignore"), b"").unwrap();
        let res = discover(&root, "movie", None, 100).unwrap();
        assert_eq!(res.movies.len(), 1);
        assert_eq!(res.movies[0].folder, "Kept (2024)");

        // Verify traversal rejection
        assert!(open_media(&root, Path::new("../etc/passwd")).is_err());
        assert!(open_media(&root, Path::new("/etc/passwd")).is_err());

        // Verify symlink rejection
        #[cfg(unix)]
        {
            let link = root.join("Linked (2024)");
            let _ = std::os::unix::fs::symlink(&kept, &link);
            let res2 = discover(&root, "movie", None, 100).unwrap();
            assert_eq!(res2.movies.len(), 1);
            assert!(res2.skipped >= 1);
            assert!(open_media(&root, Path::new("Linked (2024)/Kept (2024).mp4")).is_err());
        }

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_library_scans_movie_and_episode_without_following_symlinks() {
        let root = temp_dir("compat");
        fs::create_dir_all(root.join("North Pier (2024)")).unwrap();
        fs::write(
            root.join("North Pier (2024)/North Pier (2024).mp4"),
            b"movie",
        )
        .unwrap();
        fs::create_dir_all(root.join("Signal House (2022)/Season 01")).unwrap();
        fs::write(
            root.join("Signal House (2022)/Season 01/Signal House S01E03 - Return.mkv"),
            b"episode",
        )
        .unwrap();
        let movie = scan(&root, "movie").unwrap();
        assert_eq!(movie.items.len(), 1);
        let show = scan(&root, "series").unwrap();
        assert_eq!(show.items.len(), 1);
        let _ = fs::remove_dir_all(root);
    }
}
