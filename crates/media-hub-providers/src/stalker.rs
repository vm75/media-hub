//! Stalker portal protocol and playback resolution.
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use reqwest::{header::HeaderValue, Client, Response, StatusCode, Url};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid portal configuration")]
    Configuration,
    #[error("portal URL must be an HTTP or HTTPS URL without embedded credentials, a query, or a fragment")]
    PortalUrl,
    #[error("portal transport failed")]
    Transport,
    #[error("portal request timed out")]
    Timeout,
    #[error("portal authorization failed")]
    Unauthorized,
    #[error("portal returned HTTP {0}")]
    Http(StatusCode),
    #[error("portal rate limited; retry after {0} seconds")]
    RateLimited(u64),
    #[error("unexpected portal response: {0}")]
    Response(&'static str),
}
type Result<T> = std::result::Result<T, Error>;
mod favorites;
pub use favorites::{FavoritePages, FavoriteSync};

type Params = Vec<(&'static str, String)>;

pub const API_USER_AGENT: &str = "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3";
pub const MEDIA_USER_AGENT: &str = "Lavf53.32.100";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7";
const COOKIE_ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
const GENERIC_COOKIE_ESCAPE: &AsciiSet = &COOKIE_ESCAPE.remove(b'/');
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct ClientOptions {
    pub hw_version: Option<String>,
    pub image_version: Option<String>,
    pub portal_version: Option<String>,
    pub media_user_agent: Option<String>,
}

#[derive(Clone)]
pub enum Device {
    Generic,
    Mag520 {
        signature: String,
        prehash: String,
        hw_version_2: String,
        adid: String,
    },
}
#[derive(Clone)]
pub struct Config {
    /// Portal base URL, client page, or explicit load.php endpoint.
    pub endpoint: Url,
    pub mac: String,
    pub serial: String,
    pub device_id: String,
    pub device_id2: String,
    pub timezone: String,
    pub user_agent: String,
    pub device: Device,
    pub options: ClientOptions,
}
struct PortalUrls {
    endpoint: Url,
    referer: Url,
    entry: Url,
}

impl Config {
    /// Canonical API URL before any same-origin discovery during authentication.
    pub fn portal_endpoint(&self) -> Result<Url> {
        Ok(self.portal_urls()?.endpoint)
    }

    fn validate(&self) -> Result<()> {
        let mac = self.mac.as_bytes();
        if mac.len() != 17
            || !mac.iter().enumerate().all(|(i, value)| {
                if i % 3 == 2 {
                    *value == b':'
                } else {
                    value.is_ascii_hexdigit()
                }
            })
        {
            return Err(Error::Configuration);
        }
        if let Device::Mag520 {
            signature,
            prehash,
            hw_version_2,
            ..
        } = &self.device
        {
            if self.serial.len() != 13
                || !self.serial.bytes().all(|c| c.is_ascii_alphanumeric())
                || self.device_id.len() != 64
                || !self.device_id.bytes().all(|c| c.is_ascii_hexdigit())
                || prehash.len() != 40
                || !prehash.bytes().all(|c| c.is_ascii_hexdigit())
                || [signature, hw_version_2, &self.device_id2]
                    .iter()
                    .any(|s| s.trim().is_empty())
            {
                return Err(Error::Configuration);
            }
        }
        if HeaderValue::from_str(&self.user_agent).is_err()
            || self
                .options
                .media_user_agent
                .as_deref()
                .is_some_and(|ua| HeaderValue::from_str(ua).is_err())
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }

    fn portal_urls(&self) -> Result<PortalUrls> {
        let url = &self.endpoint;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::PortalUrl);
        }

        let path = url.path().trim_end_matches('/');
        let (root, entry_path) = if let Some(root) = path.strip_suffix("/server/load.php") {
            (root.to_owned(), format!("{root}/c/index.html"))
        } else if let Some(root) = path.strip_suffix("/c") {
            (root.to_owned(), format!("{root}/c/"))
        } else if let Some((root, _)) = path.rsplit_once("/c/") {
            (root.to_owned(), url.path().to_owned())
        } else if path.is_empty() {
            ("/stalker_portal".into(), "/".into())
        } else {
            let root =
                if matches!(self.device, Device::Generic) && !path.ends_with("/stalker_portal") {
                    format!("{path}/stalker_portal")
                } else {
                    path.to_owned()
                };
            let entry_path = format!("{root}/c/");
            (root, entry_path)
        };

        let mut endpoint = url.clone();
        endpoint.set_path(&format!("{root}/server/load.php"));
        let mut referer = url.clone();
        referer.set_path(&format!("{root}/c/index.html"));
        let mut entry = url.clone();
        entry.set_path(&entry_path);
        Ok(PortalUrls {
            endpoint,
            referer,
            entry,
        })
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Live,
    Movie,
    Series,
}
pub struct Page {
    pub rows: Vec<Value>,
    pub total_items: usize,
    pub page_size: usize,
    reported_total: Option<usize>,
}
#[derive(Default)]
struct OrderedPages {
    page: usize,
    pages: usize,
    count: usize,
    total: Option<usize>,
    previous: Vec<Value>,
}

impl OrderedPages {
    fn next(&self) -> usize {
        self.page + 1
    }

    fn accept(&mut self, data: Page, visit: impl FnOnce(&[Value]) -> Result<()>) -> Result<bool> {
        let complete = self.validate_page(&data)?;
        if complete && self.total.is_some_and(|n| n != self.count) {
            return Err(Error::Response("incomplete ordered list"));
        }
        visit(&data.rows)?;
        self.previous = data.rows;
        Ok(complete)
    }

    fn validate_page(&mut self, data: &Page) -> Result<bool> {
        self.page += 1;
        if self.page == 1 {
            self.total = data.reported_total;
            self.pages = data.total_pages();
        }
        self.count += data.rows.len();
        let complete = self.page >= self.pages;
        if self.pages > 10_000
            || (data.rows.is_empty() && (self.page > 1 || self.total.is_some_and(|n| n > 0)))
            || (self.page > 1 && data.rows == self.previous)
            || data
                .reported_total
                .zip(self.total)
                .is_some_and(|(current, first)| current != first)
        {
            return Err(Error::Response("incomplete ordered list"));
        }
        Ok(complete)
    }
}

#[derive(Default)]
pub struct CatalogPages {
    pages: OrderedPages,
    rows: Vec<Value>,
    validate_boundary: bool,
    seen: HashMap<String, [u8; 32]>,
    staged: bool,
    staged_bytes: usize,
}

// Explicit resource limits for one validated VOD/series scan. Live bulk
// snapshots use the existing provider response-size and page limits.
const MAX_STAGED_CATALOG_ROWS: usize = 250_000;
const MAX_STAGED_CATALOG_BYTES: usize = 256 * 1024 * 1024;
impl CatalogPages {
    /// The server persists each validated page; retain only boundary data and
    /// identity digests, not every raw provider record in the worker.
    pub fn staged() -> Self {
        Self {
            staged: true,
            ..Default::default()
        }
    }
    pub fn restore_staged(
        checkpoint: &str,
        seen: HashMap<String, [u8; 32]>,
        bytes: usize,
    ) -> Option<Self> {
        let v: Value = serde_json::from_str(checkpoint).ok()?;
        if v["version"].as_u64() != Some(1) {
            return None;
        }
        let page = number(&v["page"])?;
        let pages = number(&v["pages"])?;
        let count = number(&v["count"])?;
        let total = number(&v["total"])?;
        let previous = v["previous"].as_array()?.clone();
        if page == 0
            || page >= pages
            || pages > 10_000
            || previous.is_empty()
            || count < previous.len()
            || count >= total
            || seen.len() > count
            || total > MAX_STAGED_CATALOG_ROWS
            || bytes > MAX_STAGED_CATALOG_BYTES
            || seen.keys().any(|id| id.len() > 512)
        {
            return None;
        }
        Some(Self {
            pages: OrderedPages {
                page,
                pages,
                count,
                total: Some(total),
                previous,
            },
            rows: Vec::new(),
            validate_boundary: true,
            seen,
            staged: true,
            staged_bytes: bytes,
        })
    }
    // Only an accepted, nonterminal page can create a durable checkpoint.
    pub fn checkpoint(&self) -> Option<String> {
        let p = &self.pages;
        if p.page == 0 || p.page >= p.pages || p.total.is_none() {
            return None;
        }
        Some(
            json!({"version":1,"page":p.page,"pages":p.pages,"count":p.count,
            "total":p.total,"previous":p.previous})
            .to_string(),
        )
    }
    pub fn last_catalog_rows(&self, kind: Kind) -> Vec<Value> {
        let mut seen = HashSet::new();
        self.pages
            .previous
            .iter()
            .filter(|row| {
                catalog_kind(row, kind)
                    && field(row, &["name", "title"]).is_some()
                    && catalog_id(row, kind).is_some_and(|id| seen.insert(id))
            })
            .cloned()
            .collect()
    }
    pub fn restore(checkpoint: &str, raw_rows: Vec<String>, kind: Kind) -> Option<Self> {
        let v: Value = serde_json::from_str(checkpoint).ok()?;
        if v["version"].as_u64() != Some(1) {
            return None;
        }
        let page = number(&v["page"])?;
        let pages = number(&v["pages"])?;
        let count = number(&v["count"])?;
        let total = number(&v["total"])?;
        let previous = v["previous"].as_array()?.clone();
        if page == 0
            || page >= pages
            || pages > 10_000
            || previous.is_empty()
            || count < previous.len()
            || count >= total
            || raw_rows.len() > count
        {
            return None;
        }
        let rows = raw_rows
            .into_iter()
            .map(|raw| serde_json::from_str(&raw))
            .collect::<std::result::Result<Vec<Value>, _>>()
            .ok()?;
        let mut seen = HashMap::new();
        for row in &rows {
            if !catalog_kind(row, kind) || field(row, &["name", "title"]).is_none() {
                return None;
            }
            let digest: [u8; 32] = Sha256::digest(row.to_string().as_bytes()).into();
            if seen.insert(catalog_id(row, kind)?, digest).is_some() {
                return None;
            }
        }
        Some(Self {
            pages: OrderedPages {
                page,
                pages,
                count,
                total: Some(total),
                previous,
            },
            rows,
            validate_boundary: true,
            seen,
            staged: false,
            staged_bytes: 0,
        })
    }
}

#[derive(Default)]
pub struct SeriesPages {
    pages: OrderedPages,
    newest_first: bool,
    page_size: usize,
    batches: std::collections::BTreeMap<usize, Vec<SeriesEntry>>,
    observed_page: Option<usize>,
}

impl SeriesPages {
    pub fn with_order(newest_first: bool) -> Self {
        Self {
            newest_first,
            ..Self::default()
        }
    }

    // Probe page one for bounds. For the reverse walk, visit the tail
    // immediately, then each preceding page exactly once.
    fn next(&self) -> usize {
        if self.pages.page == 0 || !self.newest_first {
            self.pages.next()
        } else {
            self.pages.pages - self.pages.page + 1
        }
    }

    /// Canonical provider rank of the latest validated batch, independent of
    /// traversal order. Do not publish the oldest probe before the newest page.
    /// Only use a full, parseable first page as the immutable head anchor
    /// for an append-oriented tail check. A partial/ambiguous page forces a scan.
    pub fn probe_head(&self) -> Option<&[SeriesEntry]> {
        let head = self.batches.get(&1)?;
        let page = self.observed_page?;
        let batch = self.batches.get(&page)?;
        let total = self.pages.total?;
        let expected = total
            .checked_sub((page - 1) * self.page_size)?
            .min(self.page_size);
        if self.newest_first
            && page > 1
            && head.len() == self.page_size
            && expected > 0
            && batch.len() == expected
        {
            Some(head)
        } else {
            None
        }
    }

    pub fn observed_page(&self) -> Option<(usize, &[SeriesEntry])> {
        let page = self.observed_page?;
        Some((
            (page - 1) * self.page_size,
            self.batches.get(&page)?.as_slice(),
        ))
    }

    fn accept_page(&mut self, data: Page, episode: bool) -> Result<Option<Vec<SeriesEntry>>> {
        let page = self.next();
        if self.pages.page == 0 {
            self.page_size = data.page_size;
        } else if data.page_size != self.page_size
            && !(page == self.pages.pages
                && data.rows.len() == data.page_size
                && data.page_size < self.page_size)
        {
            return Err(Error::Response("series page size changed"));
        }
        let complete = self.pages.validate_page(&data)?;
        let batch = data
            .rows
            .iter()
            .filter_map(|row| series_entry(row, episode))
            .collect();
        self.pages.previous = data.rows;
        self.batches.insert(page, batch);
        self.observed_page = (!(self.newest_first && page == 1 && !complete)).then_some(page);
        if !complete {
            return Ok(None);
        }
        let mut seen = HashSet::new();
        // Commit in canonical provider order, never in network fetch order.
        let batches = std::mem::take(&mut self.batches);
        let entries: Vec<_> = batches
            .into_values()
            .flatten()
            .filter(|entry| seen.insert(entry.id.clone()))
            .collect();
        if let Some(total) = self.pages.total.filter(|&n| n != self.pages.count) {
            // Some portals report the highest episode number as total_items
            // even when episodes are unavailable. Require a complete numbered
            // span and reject unparseable, duplicate or truncated responses.
            let mut previous = 0;
            let numbered = episode
                && entries.len() == self.pages.count
                && entries.len() < total
                && entries.iter().enumerate().all(|(i, e)| {
                    let Some(n) = e.number.as_deref().and_then(|v| v.parse::<usize>().ok()) else {
                        return false;
                    };
                    if n <= previous || (i == 0 && n != 1) {
                        return false;
                    }
                    previous = n;
                    true
                });
            if !numbered || previous != total {
                return Err(Error::Response("incomplete ordered list"));
            }
        }
        let newest_first = self.newest_first;
        *self = Self::with_order(newest_first);
        Ok(Some(entries))
    }

    pub async fn advance(
        &mut self,
        portal: &mut Stalker,
        movie: &str,
        season: Option<&str>,
    ) -> Result<Option<Vec<SeriesEntry>>> {
        if season == Some("") {
            return Err(Error::Configuration);
        }
        let data = portal.series_page(movie, season, self.next()).await?;
        self.accept_page(data, season.is_some())
    }
}

#[cfg(test)]
mod series_order_tests {
    use super::*;

    fn fixture_page(p: usize) -> Page {
        Page {
            rows: (0..2).map(|i| {
                let id = (p - 1) * 2 + i + 1;
                serde_json::json!({"id":id,"episode_id":id,"name":format!("Episode {id}"),"is_episode":true})
            }).collect(),
            total_items: 8, page_size: 2, reported_total: Some(8),
        }
    }

    #[test]
    fn sparse_episodes_must_reach_the_advertised_last_number() {
        for (numbers, valid) in [
            ([1, 3, 4], true),
            ([1, 2, 3], false),
            ([1, 1, 4], false),
            ([2, 3, 4], false),
        ] {
            let mut pages = SeriesPages::default();
            for (index, batch) in numbers.chunks(2).enumerate() {
                let rows = batch
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        serde_json::json!({
                            "episode_id":index*2+i+1,"series_number":n.to_string()
                        })
                    })
                    .collect();
                let result = pages.accept_page(
                    Page {
                        rows,
                        total_items: 4,
                        page_size: 2,
                        reported_total: Some(4),
                    },
                    true,
                );
                if index == 0 {
                    assert!(result.unwrap().is_none());
                } else {
                    assert_eq!(matches!(result, Ok(Some(_))), valid);
                }
            }
        }
    }

    #[test]
    fn newest_first_fetches_tail_and_preserves_canonical_order() {
        for (newest, expected) in [(true, vec![1, 4, 3, 2]), (false, vec![1, 2, 3, 4])] {
            let mut pages = SeriesPages::with_order(newest);
            for (i, page) in expected.into_iter().enumerate() {
                assert_eq!(pages.next(), page);
                let result = pages.accept_page(fixture_page(page), true).unwrap();
                if i == 3 {
                    let entries = result.unwrap();
                    assert_eq!(
                        entries.into_iter().map(|e| e.id).collect::<Vec<_>>(),
                        (1..=8).map(|i| i.to_string()).collect::<Vec<_>>()
                    );
                    assert_eq!(pages.next(), 1);
                } else {
                    assert!(result.is_none());
                    if newest && i == 0 {
                        assert!(pages.observed_page().is_none());
                    } else {
                        assert_eq!(pages.observed_page().unwrap().0, (page - 1) * 2);
                    }
                }
            }
        }
    }
}

impl Page {
    pub fn total_pages(&self) -> usize {
        self.total_items.div_ceil(self.page_size.max(1)).max(1)
    }
}
#[derive(Clone)]
pub struct Playback {
    pub url: Url,
    pub command: String,
    pub video_id: Option<String>,
    pub file_id: Option<String>,
    pub series: String,
    pub media_user_agent: String,
}
#[derive(Clone, Debug)]
pub struct ArchiveProgram {
    pub id: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
}

#[derive(Default)]
pub struct ArchivePages {
    page: usize,
    complete: bool,
    seen: HashSet<String>,
    programs: Vec<ArchiveProgram>,
}

impl ArchivePages {
    pub fn finish(mut self) -> std::result::Result<Vec<ArchiveProgram>, Self> {
        if !self.complete {
            return Err(self);
        }
        self.programs.sort_by_key(|program| program.start);
        Ok(self.programs)
    }
}

pub fn archive_enabled(row: &Value) -> bool {
    ["archive", "enable_tv_archive", "tv_archive", "has_archive"]
        .iter()
        .any(|key| enabled(&row[*key]))
        || field(row, &["tv_archive_duration"])
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|n| n > 0)
}

fn archive_program(row: &Value, channel: &str, now: i64) -> Option<ArchiveProgram> {
    if !enabled(&row["mark_archive"])
        || field(row, &["ch_id", "channel_id"]).is_some_and(|id| id != channel)
    {
        return None;
    }
    let id = field(row, &["id"])?;
    if !numeric_id(&id) || id.len() > 32 {
        return None;
    }
    let start = field(row, &["start_timestamp", "start_ts"])?
        .parse::<i64>()
        .ok()?;
    let end = field(row, &["stop_timestamp", "end_timestamp"])?
        .parse::<i64>()
        .ok()?;
    if start < 0 || end <= start || end > now {
        return None;
    }
    Some(ArchiveProgram {
        id,
        title: field(row, &["name", "title"])?,
        start,
        end,
    })
}

fn valid_archive_date(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
        && date[5..7]
            .parse::<u8>()
            .is_ok_and(|n| (1..=12).contains(&n))
        && date[8..10]
            .parse::<u8>()
            .is_ok_and(|n| (1..=31).contains(&n))
}

pub struct SeriesEntry {
    pub id: String,
    pub title: String,
    pub number: Option<String>,
}
#[derive(Clone)]
pub struct Stalker {
    config: Config,
    client: Client,
    referer: Url,
    entry: Url,
    token: Option<String>,
    authenticated: Option<Instant>,
    bootstrapped: bool,
    initialized: bool,
    account_loaded: bool,
    channels: Option<Arc<Vec<Value>>>,
    rate_limit_until: Arc<Mutex<Option<Instant>>>,
}
pub fn field(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        let x = &v[*k];
        x.as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| x.as_u64().map(|n| n.to_string()))
    })
}
fn numeric_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}
fn favorite_ids(v: Value) -> Result<BTreeSet<String>> {
    v.as_array()
        .ok_or(Error::Response("favorite IDs"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
                .filter(|id| numeric_id(id))
                .ok_or(Error::Response("favorite ID"))
        })
        .collect()
}
fn retry_after_seconds(value: &str) -> Option<u64> {
    let value = value.trim();
    value.parse::<u64>().ok().or_else(|| {
        httpdate::parse_http_date(value).ok().map(|date| {
            date.duration_since(SystemTime::now())
                .unwrap_or_default()
                .as_secs()
                .saturating_add(1)
        })
    })
}
fn encode(s: &str) -> String {
    utf8_percent_encode(s, COOKIE_ESCAPE).to_string()
}
fn authorization_failed(text: &str) -> bool {
    text.trim()
        .trim_end_matches('.')
        .eq_ignore_ascii_case("authorization failed")
}

async fn read_body(mut response: Response) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            Error::Timeout
        } else {
            Error::Transport
        }
    })? {
        if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
            return Err(Error::Response("response too large"));
        }
        body.extend(&chunk);
    }
    Ok(body)
}

fn generated_chars<const N: usize>(alphabet: &[u8]) -> Result<String> {
    let mut random = [0; N];
    getrandom::fill(&mut random).map_err(|_| Error::Configuration)?;
    Ok(random
        .iter()
        .map(|byte| char::from(alphabet[usize::from(*byte) % alphabet.len()]))
        .collect())
}
fn number(v: &Value) -> Option<usize> {
    v.as_u64()
        .and_then(|x| usize::try_from(x).ok())
        .or_else(|| v.as_str()?.parse().ok())
}
fn page(v: Value) -> Result<Page> {
    let rows = v["data"]
        .as_array()
        .ok_or(Error::Response("catalog data"))?
        .clone();
    let reported_total = number(&v["total_items"]);
    let total_items = reported_total.unwrap_or(rows.len());
    let page_size = number(&v["max_page_items"])
        .filter(|x| *x > 0)
        .unwrap_or(rows.len().max(1));
    Ok(Page {
        rows,
        total_items,
        page_size,
        reported_total,
    })
}
fn media_file_id(command: &str) -> Option<&str> {
    command
        .strip_prefix("/media/file_")?
        .strip_suffix(".mpg")
        .filter(|id| !id.is_empty() && !id.contains('/'))
}

pub fn enabled(value: &Value) -> bool {
    value == true
        || value == 1
        || value
            .as_str()
            .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
}

pub fn catalog_id(row: &Value, kind: Kind) -> Option<String> {
    let keys: &[&str] = match kind {
        Kind::Live => &["id", "channel_id"],
        Kind::Movie | Kind::Series => &["id", "movie_id", "video_id"],
    };
    keys.iter()
        .find_map(|key| field(row, &[*key]).filter(|id| id != "0"))
}

pub fn video_id(row: &Value) -> Option<String> {
    ["movie_id", "video_id", "id"]
        .iter()
        .find_map(|key| field(row, &[*key]).filter(|id| id != "0"))
}

fn script_sources(html: &str) -> impl Iterator<Item = &str> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<!--.*?-->|<script\b((?:"[^"]*"|'[^']*'|[^'">])*)>.*?</script\s*>"#)
            .expect("valid script expression")
    });
    static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"([^\s=/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?"#)
            .expect("valid attribute expression")
    });
    TAG.captures_iter(html).filter_map(|tag| {
        ATTRIBUTE
            .captures_iter(tag.get(1)?.as_str())
            .find_map(|attribute| {
                if !attribute[1].eq_ignore_ascii_case("src") {
                    return None;
                }
                (2..=4).find_map(|index| attribute.get(index).map(|value| value.as_str()))
            })
    })
}

fn catalog_kind(row: &Value, kind: Kind) -> bool {
    kind == Kind::Live
        || (!enabled(&row["is_file"])
            && !enabled(&row["is_season"])
            && !enabled(&row["is_episode"])
            && enabled(&row["is_series"]) == (kind == Kind::Series))
}

fn series_entry(row: &Value, episode: bool) -> Option<SeriesEntry> {
    if enabled(&row["is_file"]) || (episode && enabled(&row["is_season"])) {
        return None;
    }
    let (id_key, title_key, number_keys, label) = if episode {
        (
            "episode_id",
            "series_name",
            &["series_number", "episode_number"][..],
            "Episode",
        )
    } else {
        if enabled(&row["is_episode"])
            || (!enabled(&row["is_season"])
                && field(row, &["season_id", "season_number", "season_name"]).is_none())
        {
            return None;
        }
        ("season_id", "season_name", &["season_number"][..], "Season")
    };
    let id = [id_key, "id"]
        .into_iter()
        .find_map(|key| field(row, &[key]).filter(|id| id != "0"))?;
    let number = field(row, number_keys).filter(|n| n != "0");
    let title = field(row, &["name", "title", title_key])
        .unwrap_or_else(|| format!("{label} {}", number.as_deref().unwrap_or(&id)));
    Some(SeriesEntry { id, title, number })
}

fn playback(v: Value, legacy_base: Option<&Url>) -> Result<Playback> {
    if v.get("error")
        .is_some_and(|e| !e.is_null() && e != false && e != "" && e != 0)
    {
        return Err(Error::Response("create_link rejected"));
    }
    let fields = if legacy_base.is_some() {
        ["url", "cmd"]
    } else {
        ["cmd", "url"]
    };
    for field in fields {
        if let Some(command) = v[field].as_str() {
            let s = command.trim();
            let s = s
                .split_once(char::is_whitespace)
                .filter(|(prefix, _)| {
                    prefix.eq_ignore_ascii_case("ffmpeg")
                        || prefix.eq_ignore_ascii_case("ffrt")
                        || prefix.eq_ignore_ascii_case("auto")
                })
                .map_or(s, |(_, url)| url.trim_start());
            let s = match s.get(..6) {
                Some(prefix)
                    if prefix.eq_ignore_ascii_case("ffmpeg")
                        && s.get(6..)
                            .is_some_and(|tail| tail.to_ascii_lowercase().starts_with("http")) =>
                {
                    &s[6..]
                }
                _ => s,
            };
            let url = Url::parse(s).ok().or_else(|| {
                let base = legacy_base?;
                if field != "cmd"
                    || s.is_empty()
                    || s.starts_with("//")
                    || s.contains(['\\', ':'])
                    || s.chars().any(char::is_whitespace)
                {
                    return None;
                }
                base.join(s.trim_start_matches('/')).ok().filter(|url| {
                    url.origin() == base.origin() && url.path().starts_with(base.path())
                })
            });
            if let Some(url) = url {
                if matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                {
                    return Ok(Playback {
                        url,
                        command: command.into(),
                        video_id: None,
                        file_id: None,
                        series: String::new(),
                        media_user_agent: MEDIA_USER_AGENT.into(),
                    });
                }
            }
        }
    }
    Err(Error::Response("playback URL"))
}
impl Stalker {
    pub fn new(mut config: Config) -> Result<Self> {
        let PortalUrls {
            endpoint,
            referer,
            entry,
        } = config.portal_urls()?;
        config.mac = config.mac.trim().into();
        if config.user_agent.is_empty() {
            config.user_agent = API_USER_AGENT.into();
        }
        config.validate()?;
        if matches!(config.device, Device::Generic) {
            // The legacy Python client derives defaults for a provisioned MAC.
            if config.serial.is_empty() {
                config.serial = format!("{:X}", md5::compute(config.mac.as_bytes()))[..13].into();
            }
            if config.device_id.is_empty() {
                config.device_id = format!("{:X}", Sha256::digest(config.mac.as_bytes()));
            }
            if config.device_id2.is_empty() {
                config.device_id2.clone_from(&config.device_id);
            }
        }
        config.endpoint = endpoint;
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Transport)?;
        Ok(Self {
            config,
            client,
            referer,
            entry,
            token: None,
            authenticated: None,
            bootstrapped: false,
            initialized: false,
            account_loaded: false,
            channels: None,
            rate_limit_until: Default::default(),
        })
    }

    pub fn endpoint(&self) -> &Url {
        &self.config.endpoint
    }
    async fn call(
        &self,
        module: &str,
        action: &str,
        params: Params,
        auth: bool,
        token_cookie: bool,
    ) -> Result<Value> {
        static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let trace = *TRACE.get_or_init(|| std::env::var("MEDIA_HUB_TRACE").is_ok_and(|v| v == "1"));
        if !trace {
            return self
                .call_inner(module, action, params, auth, token_cookie)
                .await;
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let started = std::time::Instant::now();
        let timestamp = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        };
        // Only fixed protocol operation names and numerical page numbers.
        let page = params
            .iter()
            .find(|(k, _)| *k == "p")
            .and_then(|(_, v)| v.parse::<u32>().ok());
        eprintln!(
            "trace ts_ms={} provider start id={id} module={module} action={action} page={page:?}",
            timestamp()
        );
        let result = self
            .call_inner(module, action, params, auth, token_cookie)
            .await;
        eprintln!("trace ts_ms={} provider end id={id} module={module} action={action} elapsed_ms={} ok={}",timestamp(),started.elapsed().as_millis(),result.is_ok());
        result
    }
    async fn call_inner(
        &self,
        module: &str,
        action: &str,
        mut params: Params,
        auth: bool,
        token_cookie: bool,
    ) -> Result<Value> {
        if let Some(until) = *self.rate_limit_until.lock().unwrap() {
            if let Some(remaining) = until.checked_duration_since(Instant::now()) {
                return Err(Error::RateLimited(remaining.as_secs().saturating_add(1)));
            }
        }
        // Keep the Python reference's query-key order for API operations.
        let mut query = Vec::new();
        let mag_vod = matches!(&self.config.device, Device::Mag520 { .. })
            && module == "vod"
            && action == "get_ordered_list";
        if mag_vod {
            for (key, value) in [
                ("movie_id", "0"),
                ("season_id", "0"),
                ("episode_id", "0"),
                ("category", "*"),
                ("fav", "0"),
                ("sortby", "added"),
                ("hd", "0"),
                ("not_ended", "0"),
                ("p", "1"),
            ] {
                let value = params
                    .iter()
                    .position(|(k, _)| *k == key)
                    .map(|index| params.remove(index).1)
                    .unwrap_or_else(|| value.into());
                query.push((key, value));
            }
        }
        query.extend([("type", module.into()), ("action", action.into())]);
        let js = ("JsHttpRequest", "1-xml".into());
        if matches!(action, "set_fav" | "del_fav") {
            query.push(js);
            query.extend(params);
        } else if !mag_vod && action == "get_ordered_list" {
            let page = params
                .iter()
                .position(|(key, _)| *key == "p")
                .unwrap_or(params.len());
            params.insert(page, js);
            query.extend(params);
        } else {
            query.extend(params);
            query.push(js);
        }
        let params = query;
        let c = &self.config;
        let timezone = match c.device {
            Device::Generic => utf8_percent_encode(&c.timezone, GENERIC_COOKIE_ESCAPE).to_string(),
            Device::Mag520 { .. } => encode(&c.timezone),
        };
        let mut cookie = format!("mac={}; stb_lang=en; timezone={timezone}", encode(&c.mac));
        let model = match &c.device {
            Device::Generic => {
                if token_cookie {
                    if let Some(t) = &self.token {
                        cookie.push_str(&format!("; token={}", encode(t)));
                    }
                }
                "MAG250"
            }
            Device::Mag520 { adid, .. } => {
                cookie.push_str(&format!("; adid={}", encode(adid)));
                "MAG520"
            }
        };
        let mut r = self
            .client
            .get(c.endpoint.clone())
            .query(&params)
            .header("User-Agent", &c.user_agent)
            .header("Referer", self.referer.as_str())
            .header("Accept", "*/*");
        let discovery = !auth && module == "stb" && action == "get_types_list";
        if !discovery {
            r = r
                .header("X-User-Agent", format!("Model: {model}; Link: WiFi"))
                .header("Cookie", cookie);
        }
        if model == "MAG520" {
            r = r
                .header("Referrer", self.referer.as_str())
                .header("Cache-Control", "no-cache")
                .header("Connection", "Keep-Alive")
                .header("Accept-Encoding", "gzip");
        } else {
            r = r
                .header("Accept-Language", "en-US,en;q=0.5")
                .header("Pragma", "no-cache")
                .header("Connection", "Close")
                .header("Accept-Encoding", "gzip, deflate");
        }
        if auth {
            r = r.bearer_auth(
                self.token
                    .as_ref()
                    .ok_or(Error::Response("missing token"))?,
            );
        }
        let response = r.send().await.map_err(|e| {
            if e.is_timeout() {
                Error::Timeout
            } else {
                Error::Transport
            }
        })?;
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Err(Error::Unauthorized);
        }
        let retry_after = response
            .headers()
            .get("Retry-After")
            .and_then(|h| h.to_str().ok())
            .and_then(retry_after_seconds);
        if response.status() == StatusCode::TOO_MANY_REQUESTS
            || (response.status() == StatusCode::SERVICE_UNAVAILABLE && retry_after.is_some())
        {
            let seconds = retry_after.unwrap_or(60).clamp(1, 86400);
            *self.rate_limit_until.lock().unwrap() =
                Some(Instant::now() + Duration::from_secs(seconds));
            return Err(Error::RateLimited(seconds));
        }
        if response.status() != StatusCode::OK {
            return Err(Error::Http(response.status()));
        }
        let body = read_body(response).await?;
        let text = String::from_utf8_lossy(&body);
        if authorization_failed(&text) {
            return Err(Error::Unauthorized);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| {
            if text.trim_start().starts_with('<') {
                Error::Response("HTML instead of JSON")
            } else {
                Error::Response("invalid JSON")
            }
        })?;
        let js = &v["js"];
        if [js.as_str(), js["error"].as_str(), js["message"].as_str()]
            .into_iter()
            .flatten()
            .any(authorization_failed)
        {
            return Err(Error::Unauthorized);
        }
        v.get("js").cloned().ok_or(Error::Response("missing js"))
    }
    pub async fn authenticate(&mut self) -> Result<()> {
        self.token = None;
        self.authenticated = None;
        if matches!(&self.config.device, Device::Mag520 { .. }) && !self.bootstrapped {
            self.bootstrap().await?;
            self.bootstrapped = true;
        }
        let mut params = vec![("token", String::new())];
        if let Device::Mag520 { prehash, .. } = &self.config.device {
            params.push(("prehash", prehash.clone()));
        }
        let h = match self.call("stb", "handshake", params, false, false).await {
            Err(Error::Http(StatusCode::NOT_FOUND))
                if matches!(self.config.device, Device::Generic) =>
            {
                let token = generated_chars::<32>(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")?;
                let prehash = format!("{:x}", sha1::Sha1::digest(token.as_bytes()));
                self.call(
                    "stb",
                    "handshake",
                    vec![("token", token), ("prehash", prehash)],
                    false,
                    false,
                )
                .await?
            }
            result => result?,
        };
        let token = h["token"]
            .as_str()
            .filter(|s| !s.is_empty() && HeaderValue::from_str(s).is_ok())
            .ok_or(Error::Response("handshake token"))?
            .to_owned();
        let c = &self.config;
        let challenge = h["random"].as_str().filter(|s| !s.is_empty());
        let (model, image, version, signature, prehash, hw, uid, random) = match &c.device {
            Device::Generic => {
                let random = match challenge {
                    Some(value) => value.to_ascii_lowercase(),
                    None => generated_chars::<40>(b"0123456789abcdef")?,
                };
                ("MAG250", "218", "ImageDescription: 0.2.18-r23-250; ImageDate: Thu Sep 13 11:31:16 EEST 2018; PORTAL version: 5.6.2; API Version: JS API version: 343; STB API version: 146; Player Engine version: 0x58c".into(), format!("{:X}", Sha256::digest(format!("{}{}{}{}", c.mac,c.serial,c.device_id,c.device_id2))), String::new(), format!("{:x}",sha1::Sha1::digest(c.mac.as_bytes())), "", random)
            }
            Device::Mag520 {
                signature,
                prehash,
                hw_version_2,
                ..
            } => {
                let portal_version = c.options.portal_version.as_deref().unwrap_or("5.6.10");
                let version = format!("ImageDescription: 2.20.02-pub-520; ImageDate: Thu Apr 29 15:17:55 EEST 2021; PORTAL version: {portal_version}; API Version: JS API version: 343; STB API version: 146; Player Engine version: 0x588");
                (
                    "MAG520",
                    c.options.image_version.as_deref().unwrap_or("220"),
                    version,
                    signature.clone(),
                    prehash.clone(),
                    hw_version_2.clone(),
                    c.device_id.as_str(),
                    challenge
                        .ok_or(Error::Response("handshake challenge"))?
                        .into(),
                )
            }
        };
        let metrics =
            json!({"mac":c.mac,"sn":c.serial,"model":model,"type":"STB","uid":uid,"random":random})
                .to_string();
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Configuration)?
            .as_secs()
            .to_string();
        let params = vec![
            ("hd", "1".into()),
            ("ver", version),
            ("num_banks", "2".into()),
            ("sn", c.serial.clone()),
            ("stb_type", model.into()),
            ("client_type", "STB".into()),
            ("image_version", image.into()),
            ("video_out", "hdmi".into()),
            ("device_id", c.device_id.clone()),
            ("device_id2", c.device_id2.clone()),
            ("signature", signature),
            ("auth_second_step", "1".into()),
            (
                "hw_version",
                c.options
                    .hw_version
                    .as_deref()
                    .unwrap_or("1.7-BD-00")
                    .into(),
            ),
            ("not_valid_token", "0".into()),
            ("metrics", metrics),
            ("hw_version_2", hw),
            ("timestamp", timestamp),
            ("api_signature", "262".into()),
            ("prehash", prehash),
        ];
        self.token = Some(token);
        let result = self.call("stb", "get_profile", params, true, false).await;
        match result {
            Ok(v)
                if v.as_object().is_some_and(|o| !o.is_empty())
                    && v["not_valid"] != 1
                    && v["not_valid"] != "1" =>
            {
                if let Some(t) = v["token"].as_str().filter(|s| !s.is_empty()) {
                    if HeaderValue::from_str(t).is_err() {
                        self.token = None;
                        return Err(Error::Response("profile token"));
                    }
                    self.token = Some(t.into());
                }
                self.authenticated = Some(Instant::now());
                Ok(())
            }
            Ok(_) => {
                self.token = None;
                Err(Error::Response("profile rejected"))
            }
            Err(e) => {
                self.token = None;
                Err(e)
            }
        }
    }
    async fn ensure(&mut self) -> Result<()> {
        if self
            .authenticated
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(3600))
        {
            self.authenticate().await?;
        }
        Ok(())
    }
    pub async fn request(&mut self, module: &str, action: &str, params: Params) -> Result<Value> {
        self.ensure().await?;
        let mut result = self.call(module, action, params.clone(), true, true).await;
        let read = action.starts_with("get_") && module != "watchdog";
        if read
            && matches!(
                result,
                Err(Error::Transport
                    | Error::Timeout
                    | Error::Http(
                        StatusCode::BAD_GATEWAY
                            | StatusCode::SERVICE_UNAVAILABLE
                            | StatusCode::GATEWAY_TIMEOUT
                    ))
            )
        {
            result = self.call(module, action, params.clone(), true, true).await;
        }
        if matches!(&result, Err(Error::Unauthorized)) {
            self.token = None;
            self.authenticated = None;
            if read || action == "create_link" {
                self.authenticate().await?;
                let retry = self.call(module, action, params, true, true).await;
                if matches!(&retry, Err(Error::Unauthorized)) {
                    self.token = None;
                    self.authenticated = None;
                }
                return retry;
            }
        }
        result
    }
    async fn bootstrap(&mut self) -> Result<()> {
        let origin = self.config.endpoint.origin();
        let mut url = self.entry.clone();
        for _ in 0..6 {
            if url.origin() != origin || !url.username().is_empty() || url.password().is_some() {
                return Err(Error::Response("portal page redirected outside the configured origin or to a URL with embedded credentials"));
            }
            let r = self
                .client
                .get(url.clone())
                .header("User-Agent", &self.config.user_agent)
                .header("Accept", HTML_ACCEPT)
                .header("Accept-Encoding", "gzip")
                .header("Cache-Control", "no-cache")
                .header("Referrer", self.referer.as_str())
                .header("Upgrade-Insecure-Requests", "1")
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        Error::Timeout
                    } else {
                        Error::Transport
                    }
                })?;
            if r.status().is_redirection() {
                url = url
                    .join(
                        r.headers()
                            .get("Location")
                            .and_then(|v| v.to_str().ok())
                            .ok_or(Error::Response("redirect"))?,
                    )
                    .map_err(|_| Error::Response("invalid portal page redirect URL"))?;
                continue;
            }
            if r.status().is_success() {
                if let Some((root, _)) = url.path().rsplit_once("/c/") {
                    let root = root.to_owned();
                    self.config
                        .endpoint
                        .set_path(&format!("{root}/server/load.php"));
                    self.referer.set_path(&format!("{root}/c/index.html"));
                }
                let mut script = self.config.endpoint.clone();
                let path = script
                    .path()
                    .replace("/server/load.php", "/server/api/load_js.php");
                script.set_path(&path);
                let html = read_body(r).await?;
                let html = String::from_utf8_lossy(&html);
                let assets = script_sources(&html).filter_map(|src| {
                    url.join(&src.replace("&amp;", "&")).ok().filter(|asset| {
                        asset.origin() == origin
                            && asset.username().is_empty()
                            && asset.password().is_none()
                            && (asset.path().ends_with(".js") || asset.path() == script.path())
                    })
                });
                let mut seen = HashSet::new();
                for mut asset in std::iter::once(script.clone()).chain(assets).take(128) {
                    asset.set_fragment(None);
                    if seen.insert(asset.clone()) {
                        let _ = self
                            .client
                            .get(asset)
                            .header("User-Agent", &self.config.user_agent)
                            .header("Referer", self.referer.as_str())
                            .header("Referrer", self.referer.as_str())
                            .header("Cache-Control", "no-cache")
                            .header("Accept-Encoding", "gzip")
                            .send()
                            .await;
                    }
                }
            } else if !matches!(
                r.status(),
                StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
            ) {
                return Err(Error::Http(r.status()));
            }
            let _ = self
                .call("stb", "get_types_list", vec![], false, false)
                .await;
            return Ok(());
        }
        Err(Error::Response("too many redirects"))
    }
    pub async fn initialize(&mut self) -> Result<()> {
        self.ensure().await?;
        if self.initialized || !matches!(self.config.device, Device::Mag520 { .. }) {
            return Ok(());
        }
        for (module, action, args) in [
            ("stb", "get_localization", vec![]),
            ("stb", "get_preload_images", vec![("gmode", "720".into())]),
            ("itv", "get_epg_info", vec![("period", "5".into())]),
            ("stb", "get_modules", vec![]),
        ] {
            let _ = self.request(module, action, args).await;
        }
        self.refresh_live_catalog().await;
        let _ = self.watchdog(true).await;
        for (module, action, args) in [
            (
                "itv",
                "get_fav_ids",
                vec![("force_ch_link_check", "".into())],
            ),
            ("remote_pvr", "get_active_recordings", vec![]),
            (
                "itv",
                "get_all_fav_channels",
                vec![("fav", "1".into()), ("force_ch_link_check", "".into())],
            ),
        ] {
            let _ = self.request(module, action, args).await;
        }
        self.initialized = true;
        Ok(())
    }
    pub async fn poll_events(&mut self) -> Result<Value> {
        if !self.initialized {
            return Ok(Value::Null);
        }
        self.watchdog(false).await
    }
    async fn watchdog(&mut self, initial: bool) -> Result<Value> {
        self.request(
            "watchdog",
            "get_events",
            vec![
                ("cur_play_type", "0".into()),
                ("event_active_id", "0".into()),
                ("init", usize::from(initial).to_string()),
            ],
        )
        .await
    }
    pub async fn account_info(&mut self) -> Result<Value> {
        self.request("account_info", "get_main_info", vec![]).await
    }
    pub async fn movie_details(&mut self, id: &str) -> Result<Value> {
        let details = self
            .request("vod", "get_movie_details", vec![("movie_id", id.into())])
            .await?;
        if details.as_object().is_some_and(|fields| !fields.is_empty()) {
            Ok(details)
        } else if let Some(first) = details
            .as_array()
            .filter(|rows| rows.len() == 1)
            .and_then(|rows| rows.first())
            .filter(|row| row.as_object().is_some_and(|fields| !fields.is_empty()))
        {
            Ok(first.clone())
        } else {
            Err(Error::Response("movie details unavailable"))
        }
    }
    pub async fn all_channels(&mut self) -> Result<Page> {
        page(
            self.request(
                "itv",
                "get_all_channels",
                vec![("force_ch_link_check", "".into())],
            )
            .await?,
        )
    }
    pub async fn refresh_live_catalog(&mut self) {
        if matches!(self.config.device, Device::Mag520 { .. }) {
            self.channels = self
                .all_channels()
                .await
                .ok()
                .filter(|page| page.rows.len() == page.total_items)
                .map(|page| Arc::new(page.rows));
        }
    }
    pub async fn categories(&mut self, kind: Kind) -> Result<Vec<Value>> {
        if kind == Kind::Live {
            self.initialize().await?;
        }
        let v = if kind == Kind::Live {
            self.request("itv", "get_genres", vec![]).await?
        } else {
            self.request("vod", "get_categories", vec![]).await?
        };
        // The reference MAG520 client performs the optional account reads
        // once after the first successful live category request.
        if kind == Kind::Live
            && matches!(self.config.device, Device::Mag520 { .. })
            && !self.account_loaded
        {
            for action in [
                "get_main_info",
                "get_payment_info",
                "get_agreement_info",
                "get_terms_info",
            ] {
                let _ = self.request("account_info", action, vec![]).await;
            }
            self.account_loaded = true;
        }
        let rows = if let Some(a) = v.as_array() {
            a.clone()
        } else if let Some(o) = v.as_object() {
            if o.contains_key("id") || o.contains_key("category_id") {
                vec![v.clone()]
            } else if o.values().all(Value::is_object) {
                o.values().cloned().collect()
            } else {
                return Err(Error::Response("categories"));
            }
        } else {
            return Err(Error::Response("categories"));
        };
        Ok(rows
            .into_iter()
            .filter(|r| {
                if kind == Kind::Live {
                    return true;
                }
                let name = ["title", "name", "category_name"]
                    .iter()
                    .find_map(|k| r[*k].as_str())
                    .unwrap_or("")
                    .to_lowercase();
                let series = ["tv", "series", "show"].iter().any(|k| name.contains(k));
                !name.is_empty() && (series == (kind == Kind::Series))
            })
            .collect())
    }
    pub async fn catalog_page(&mut self, kind: Kind, category: &str, p: usize) -> Result<Page> {
        if p == 0 {
            return Err(Error::Configuration);
        }
        let (module, key) = if kind == Kind::Live {
            ("itv", "genre")
        } else {
            ("vod", "category")
        };
        page(
            self.request(
                module,
                "get_ordered_list",
                vec![(key, category.into()), ("p", p.to_string())],
            )
            .await?,
        )
    }

    pub async fn catalog_rows(&mut self, kind: Kind, category: &str) -> Result<Vec<Value>> {
        let mut progress = CatalogPages::default();
        loop {
            if let Some(rows) = self.catalog_step(kind, category, &mut progress).await? {
                return Ok(rows);
            }
        }
    }

    pub async fn catalog_step(
        &mut self,
        kind: Kind,
        category: &str,
        progress: &mut CatalogPages,
    ) -> Result<Option<Vec<Value>>> {
        if kind == Kind::Live {
            self.initialize().await?;
        }
        if progress.validate_boundary {
            let boundary = self
                .catalog_page(kind, category, progress.pages.page)
                .await?;
            if boundary.rows != progress.pages.previous
                || boundary.reported_total != progress.pages.total
                || boundary.total_pages() != progress.pages.pages
            {
                return Err(Error::Response("catalog checkpoint changed"));
            }
            progress.validate_boundary = false;
            return Ok(None);
        }
        let cached = self.channels.as_ref().filter(|channels| {
            kind == Kind::Live
                && (category == "*"
                    || channels
                        .iter()
                        .any(|row| field(row, &["tv_genre_id"]).is_some()))
        });
        let rows = if let Some(channels) = cached {
            channels
                .iter()
                .filter(|row| {
                    category == "*"
                        || field(row, &["tv_genre_id"]).is_some_and(|genres| {
                            genres.split(',').any(|genre| genre.trim() == category)
                        })
                })
                .cloned()
                .collect()
        } else {
            let page = self
                .catalog_page(kind, category, progress.pages.next())
                .await?;
            // Without a reported total a VOD page is not a deletion-safe snapshot.
            if kind != Kind::Live && page.reported_total.is_none() {
                return Err(Error::Response("catalog total missing"));
            }
            if kind != Kind::Live {
                if progress.staged && page.total_items > MAX_STAGED_CATALOG_ROWS {
                    return Err(Error::Response("catalog row budget exceeded"));
                }
                for row in &page.rows {
                    if !catalog_kind(row, kind) {
                        continue;
                    }
                    let id = catalog_id(row, kind)
                        .ok_or(Error::Response("catalog item identity missing"))?;
                    if field(row, &["name", "title"]).is_none() {
                        return Err(Error::Response("catalog item title missing"));
                    }
                    // Identical overlapping rows are supported by existing portals.
                    // Conflicting identities or a repeated whole page remain unsafe.
                    let raw = row.to_string();
                    let digest: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
                    if progress.staged && id.len() > 512 {
                        return Err(Error::Response("catalog identity too long"));
                    }
                    match progress.seen.insert(id, digest) {
                        Some(old) if old != digest => {
                            return Err(Error::Response("catalog duplicate identity"))
                        }
                        None if progress.staged => {
                            progress.staged_bytes = progress.staged_bytes.saturating_add(raw.len());
                            if progress.seen.len() > MAX_STAGED_CATALOG_ROWS
                                || progress.staged_bytes > MAX_STAGED_CATALOG_BYTES
                            {
                                return Err(Error::Response("catalog staging budget exceeded"));
                            }
                        }
                        _ => {}
                    }
                }
            }
            let staged = progress.staged;
            if !progress.pages.accept(page, |rows| {
                if !staged {
                    progress.rows.extend_from_slice(rows);
                }
                Ok(())
            })? {
                return Ok(None);
            }
            if staged {
                progress.last_catalog_rows(kind)
            } else {
                std::mem::take(&mut progress.rows)
            }
        };
        let mut seen = HashSet::new();
        let mut valid = Vec::new();
        for row in rows {
            if !catalog_kind(&row, kind) {
                continue;
            }
            let Some(id) = catalog_id(&row, kind) else {
                if kind != Kind::Live {
                    return Err(Error::Response("catalog item identity missing"));
                }
                continue;
            };
            if field(&row, &["name", "title"]).is_none() {
                if kind != Kind::Live {
                    return Err(Error::Response("catalog item title missing"));
                }
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            valid.push(row);
        }
        Ok(Some(valid))
    }

    async fn ordered_rows(&mut self, module: &str, params: Params) -> Result<Vec<Value>> {
        let mut rows = Vec::new();
        self.visit_ordered_rows(module, params, |page| {
            rows.extend_from_slice(page);
            Ok(())
        })
        .await?;
        Ok(rows)
    }

    async fn visit_ordered_rows(
        &mut self,
        module: &str,
        params: Params,
        mut visit: impl FnMut(&[Value]) -> Result<()>,
    ) -> Result<()> {
        let mut pages = OrderedPages::default();
        loop {
            let mut query = params.clone();
            query.push(("p", pages.next().to_string()));
            let data = page(self.request(module, "get_ordered_list", query).await?)?;
            if pages.accept(data, &mut visit)? {
                return Ok(());
            }
        }
    }
    pub async fn series_page(
        &mut self,
        movie: &str,
        season: Option<&str>,
        p: usize,
    ) -> Result<Page> {
        if movie.is_empty() || p == 0 {
            return Err(Error::Configuration);
        }
        page(
            self.request(
                "vod",
                "get_ordered_list",
                vec![
                    ("movie_id", movie.into()),
                    ("season_id", season.unwrap_or("0").into()),
                    ("episode_id", "0".into()),
                    ("p", p.to_string()),
                ],
            )
            .await?,
        )
    }
    pub async fn series_entries(
        &mut self,
        movie: &str,
        season: Option<&str>,
    ) -> Result<Vec<SeriesEntry>> {
        let mut pages = SeriesPages::default();
        loop {
            if let Some(entries) = pages.advance(self, movie, season).await? {
                return Ok(entries);
            }
        }
    }
    pub async fn file_page(
        &mut self,
        movie: &str,
        season: Option<&str>,
        episode: Option<&str>,
    ) -> Result<Page> {
        let mut args = vec![("movie_id", movie.into()), ("p", "1".into())];
        if let Some(s) = season {
            args.push(("season_id", s.into()));
        }
        if let Some(e) = episode {
            args.push(("episode_id", e.into()));
        }
        page(self.request("vod", "get_ordered_list", args).await?)
    }
    pub async fn create_link(
        &mut self,
        kind: Kind,
        command: &str,
        series: &str,
    ) -> Result<Playback> {
        let (module, storage) = if kind == Kind::Live {
            ("itv", "0")
        } else {
            ("vod", "")
        };
        let legacy_base = matches!(self.config.device, Device::Generic)
            .then(|| self.config.endpoint.join("/vod4/").ok())
            .flatten();
        let mut link = playback(
            self.request(
                module,
                "create_link",
                vec![
                    ("cmd", command.into()),
                    ("series", series.into()),
                    ("forced_storage", storage.into()),
                    ("disable_ad", "0".into()),
                    ("download", "0".into()),
                    ("force_ch_link_check", "0".into()),
                ],
            )
            .await?,
            legacy_base.as_ref(),
        )?;
        if let Some(agent) = &self.config.options.media_user_agent {
            link.media_user_agent.clone_from(agent);
        }
        Ok(link)
    }
    /// Probe a single page; Some(true) proves availability, Some(false)
    /// means the final page was empty of recordings, None means continue.
    pub async fn archive_probe(
        &mut self,
        channel: &str,
        date: &str,
        p: usize,
    ) -> Result<Option<bool>> {
        if !numeric_id(channel) || !valid_archive_date(date) || !(1..=200).contains(&p) {
            return Err(Error::Response("archive selection"));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let data = page(
            self.request(
                "epg",
                "get_simple_data_table",
                vec![
                    ("ch_id", channel.into()),
                    ("date", date.into()),
                    ("p", p.to_string()),
                ],
            )
            .await?,
        )?;
        if data
            .rows
            .iter()
            .any(|row| archive_program(row, channel, now).is_some())
        {
            return Ok(Some(true));
        }
        if data.total_pages() > 200 {
            return Err(Error::Response("archive page limit"));
        }
        Ok((p >= data.total_pages()).then_some(false))
    }

    /// Read only provider-marked, completed archive entries for one channel/day.
    pub async fn archive_page(
        &mut self,
        channel: &str,
        date: &str,
        mut guide: ArchivePages,
    ) -> Result<ArchivePages> {
        if !numeric_id(channel) || !valid_archive_date(date) || guide.complete {
            return Err(Error::Response("archive selection"));
        }
        guide.page += 1;
        let data = page(
            self.request(
                "epg",
                "get_simple_data_table",
                vec![
                    ("ch_id", channel.into()),
                    ("date", date.into()),
                    ("p", guide.page.to_string()),
                ],
            )
            .await?,
        )?;
        if data.total_pages() > 200 {
            return Err(Error::Response("archive page limit"));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        for row in &data.rows {
            if let Some(program) = archive_program(row, channel, now) {
                if guide.seen.insert(program.id.clone()) {
                    guide.programs.push(program);
                }
            }
        }
        guide.complete = guide.page >= data.total_pages();
        Ok(guide)
    }

    pub async fn archive_programs(
        &mut self,
        channel: &str,
        date: &str,
    ) -> Result<Vec<ArchiveProgram>> {
        let mut guide = ArchivePages::default();
        loop {
            guide = self.archive_page(channel, date, guide).await?;
            guide = match guide.finish() {
                Ok(programs) => return Ok(programs),
                Err(next) => next,
            };
        }
    }

    pub async fn resolve_archive(
        &mut self,
        channel: &str,
        date: &str,
        program: &str,
    ) -> Result<Playback> {
        // Revalidate the provider's archive flag and channel membership; never accept a client URL.
        let program = self
            .archive_programs(channel, date)
            .await?
            .into_iter()
            .find(|row| row.id == program)
            .ok_or(Error::Response("archive program unavailable"))?;
        self.resolve_listed_archive(&program).await
    }

    /// Resolve a programme selected from a provider-validated archive guide.
    pub async fn resolve_listed_archive(&mut self, program: &ArchiveProgram) -> Result<Playback> {
        let program = &program.id;
        if !numeric_id(program) || program.len() > 32 {
            return Err(Error::Response("archive selection"));
        }
        let mut link = playback(
            self.request(
                "tv_archive",
                "create_link",
                vec![
                    ("cmd", format!("auto /media/{program}.mpg")),
                    ("series", String::new()),
                    ("forced_storage", "undefined".into()),
                    ("disable_ad", "0".into()),
                ],
            )
            .await?,
            None,
        )?;
        if let Some(agent) = &self.config.options.media_user_agent {
            link.media_user_agent.clone_from(agent);
        }
        Ok(link)
    }

    pub async fn resolve_channel(&mut self, id: &str, cmd: &str) -> Result<Playback> {
        let link = self.create_link(Kind::Live, cmd, "").await?;
        self.remember_channel(id).await;
        Ok(link)
    }

    pub async fn remember_channel(&mut self, id: &str) {
        if matches!(&self.config.device, Device::Mag520 { .. }) {
            let _ = self
                .request("itv", "set_last_id", vec![("id", id.into())])
                .await;
        }
    }
    pub async fn resolve_video(
        &mut self,
        movie: &str,
        season: Option<&str>,
        episode: Option<&str>,
        number: Option<&str>,
    ) -> Result<Playback> {
        self.resolve_video_with_command(movie, season, episode, number, None)
            .await
    }
    pub async fn resolve_video_with_command(
        &mut self,
        movie: &str,
        season: Option<&str>,
        episode: Option<&str>,
        number: Option<&str>,
        catalog_cmd: Option<&str>,
    ) -> Result<Playback> {
        let mut params = vec![("movie_id", movie.into())];
        if let Some(season) = season {
            params.push(("season_id", season.into()));
        }
        if let Some(episode) = episode {
            params.push(("episode_id", episode.into()));
        }
        let mut rows = self.ordered_rows("vod", params).await?;
        if rows.is_empty() {
            if let Some(cmd) = catalog_cmd.filter(|cmd| media_file_id(cmd).is_some()) {
                rows.push(json!({"cmd": cmd}));
            }
        }
        let series = if episode.is_some() {
            number.unwrap_or("1")
        } else {
            ""
        };
        let mut attempted = std::collections::HashSet::new();
        for row in rows {
            if enabled(&row["is_season"])
                || enabled(&row["is_episode"])
                || enabled(&row["is_series"])
            {
                continue;
            }
            let cmd = row["cmd"].as_str().filter(|s| !s.is_empty());
            let id = cmd
                .and_then(media_file_id)
                .map(str::to_owned)
                .or_else(|| field(&row, &["file_id", "id"]));
            let mut commands = Vec::new();
            if let Some(cmd) = cmd {
                commands.push(cmd.to_owned());
            }
            if let Some(id) = &id {
                commands.push(format!("/media/file_{id}.mpg"));
            }
            for cmd in commands {
                if !attempted.insert(cmd.clone()) {
                    continue;
                }
                match self.create_link(Kind::Movie, &cmd, series).await {
                    Ok(mut link) => {
                        link.video_id = Some(movie.into());
                        link.file_id = id.clone();
                        link.series = series.into();
                        return Ok(link);
                    }
                    Err(Error::Response(_)) => continue,
                    Err(e) => return Err(e),
                }
            }
        }
        Err(Error::Response("no playable file"))
    }
    pub async fn finish_playback(&mut self, link: &Playback, position: Option<u64>) -> Result<()> {
        if !matches!(&self.config.device, Device::Mag520 { .. }) || link.video_id.is_none() {
            return Ok(());
        }
        let mut release = Ok(());
        if let Some((base, query)) = link.command.split_once('?') {
            let mut expires = None;
            let keep: Vec<_> = query
                .split('&')
                .filter(|part| {
                    if let Some(value) = part.strip_prefix("e=") {
                        expires = Some(value);
                        false
                    } else {
                        true
                    }
                })
                .collect();
            if let Some(e) = expires.filter(|e| !e.is_empty()) {
                let item = if keep.is_empty() {
                    base.into()
                } else {
                    format!("{base}?{}", keep.join("&"))
                };
                release = self
                    .request("vod", "del_link", vec![("item", item), ("e", e.into())])
                    .await
                    .map(|_| ());
            }
        }
        if let (Some(video), Some(file), Some(pos)) = (&link.video_id, &link.file_id, position) {
            if pos > 0 && !link.series.is_empty() {
                let progress = self
                    .request(
                        "vod",
                        "set_not_ended",
                        vec![
                            ("video_id", video.clone()),
                            ("series", link.series.clone()),
                            ("end_time", pos.to_string()),
                            ("file_id", file.clone()),
                        ],
                    )
                    .await
                    .map(|_| ());
                return release.and(progress);
            }
        }
        release
    }
    pub async fn favorite_ids(&mut self, kind: Kind) -> Result<BTreeSet<String>> {
        let mut pages = FavoritePages::default();
        loop {
            if let Some((ids, _)) = pages.advance(self, kind, false).await? {
                return Ok(ids);
            }
        }
    }

    pub async fn favorite_catalog(
        &mut self,
        kind: Kind,
    ) -> Result<(BTreeSet<String>, Vec<(Kind, Value)>)> {
        let mut pages = FavoritePages::default();
        loop {
            if let Some(result) = pages.advance(self, kind, true).await? {
                return Ok(result);
            }
        }
    }

    pub async fn reconcile_favorites(
        &mut self,
        kind: Kind,
        desired: &BTreeSet<String>,
    ) -> Result<(BTreeSet<String>, bool)> {
        let mut sync = FavoriteSync::default();
        loop {
            if let Some(result) = sync.advance(self, kind, desired).await? {
                return Ok(result);
            }
        }
    }

    pub async fn toggle_favorite(&mut self, kind: Kind, id: &str) -> Result<BTreeSet<String>> {
        if !numeric_id(id) {
            return Err(Error::Configuration);
        }
        // The replacement list must preserve the provider's existing channel order.
        let (mut ids, mut live_order) = if kind == Kind::Live {
            let raw = self.live_favorite_ids().await?;
            let ids = favorite_ids(raw.clone())?;
            let order = raw
                .as_array()
                .ok_or(Error::Response("favorite IDs"))?
                .iter()
                .filter_map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| value.as_u64().map(|n| n.to_string()))
                })
                .collect::<Vec<_>>();
            (ids, order)
        } else {
            (self.favorite_ids(kind).await?, Vec::new())
        };
        let adding = !ids.remove(id);
        if adding {
            ids.insert(id.into());
        }
        let (module, action, params) = if kind == Kind::Live {
            if adding {
                live_order.push(id.into());
            } else {
                live_order.retain(|value| value != id);
            }
            ("itv", "set_fav", vec![("fav_ch", live_order.join(","))])
        } else {
            (
                "vod",
                if adding { "set_fav" } else { "del_fav" },
                vec![("video_id", id.into())],
            )
        };
        let write = self.request(module, action, params).await;
        if self
            .favorite_ids(kind)
            .await
            .is_ok_and(|verified| verified == ids)
        {
            return Ok(ids);
        }
        write?;
        Err(Error::Response("favorite write unconfirmed"))
    }
    pub async fn live_favorite_ids(&mut self) -> Result<Value> {
        self.request(
            "itv",
            "get_fav_ids",
            vec![("force_ch_link_check", "".into())],
        )
        .await
    }
    pub async fn short_epg(&mut self, id: &str) -> Result<Value> {
        self.request(
            "itv",
            "get_short_epg",
            vec![("ch_id", id.into()), ("size", "10".into())],
        )
        .await
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn config(url: &str, device: Device) -> Config {
        Config {
            endpoint: Url::parse(url).unwrap(),
            mac: "02:00:00:00:00:01".into(),
            serial: "FIXTURESERIAL".into(),
            device_id: "a".repeat(64),
            device_id2: "b".repeat(64),
            timezone: String::new(),
            user_agent: String::new(),
            device,
            options: Default::default(),
        }
    }

    #[test]
    fn accepts_python_portal_urls_and_explicit_api_urls() {
        let mag520 = Device::Mag520 {
            signature: "fixture-signature".into(),
            prehash: "c".repeat(40),
            hw_version_2: "d".repeat(40),
            adid: String::new(),
        };
        for (device, input, endpoint, entry) in [
            (Device::Generic, "/", "/stalker_portal/server/load.php", "/"),
            (
                Device::Generic,
                "/prefix/",
                "/prefix/stalker_portal/server/load.php",
                "/prefix/stalker_portal/c/",
            ),
            (
                Device::Generic,
                "/stalker_portal/",
                "/stalker_portal/server/load.php",
                "/stalker_portal/c/",
            ),
            (mag520.clone(), "/", "/stalker_portal/server/load.php", "/"),
            (
                mag520.clone(),
                "/custom/",
                "/custom/server/load.php",
                "/custom/c/",
            ),
            (
                mag520.clone(),
                "/custom/c/",
                "/custom/server/load.php",
                "/custom/c/",
            ),
            (
                mag520.clone(),
                "/c/index.html",
                "/server/load.php",
                "/c/index.html",
            ),
            (
                mag520.clone(),
                "/custom/c/shell.html",
                "/custom/server/load.php",
                "/custom/c/shell.html",
            ),
            (
                mag520,
                "/custom/server/load.php",
                "/custom/server/load.php",
                "/custom/c/index.html",
            ),
        ] {
            let config = config(&format!("https://example.test:8080{input}"), device);
            let canonical = config.portal_endpoint().unwrap();
            let portal = Stalker::new(config).unwrap();
            let root = endpoint.strip_suffix("/server/load.php").unwrap();
            assert_eq!(
                canonical.as_str(),
                format!("https://example.test:8080{endpoint}")
            );
            assert_eq!(portal.config.endpoint, canonical);
            assert_eq!(portal.referer.path(), format!("{root}/c/index.html"));
            assert_eq!(portal.entry.path(), entry);
        }
    }

    #[test]
    fn rejects_unsupported_portal_urls_before_connecting() {
        for url in [
            "ftp://example.test/stalker_portal",
            "https://user:pass@example.test/stalker_portal",
            "https://example.test/stalker_portal?token=value",
            "https://example.test/stalker_portal#fragment",
        ] {
            assert!(matches!(
                config(url, Device::Generic).portal_endpoint(),
                Err(Error::PortalUrl)
            ));
        }
    }

    #[test]
    fn page_counts() {
        let p = page(json!({"data":[{}],"total_items":"15","max_page_items":"7"})).unwrap();
        assert_eq!(p.total_pages(), 3);
        assert!(page(json!({"data":null})).is_err());
    }
    #[test]
    fn links() {
        assert_eq!(
            playback(json!({"cmd":"ffmpeg https://example.test/video"}), None)
                .unwrap()
                .url
                .host_str(),
            Some("example.test")
        );
        assert!(playback(json!({"cmd":"file:///etc/passwd"}), None).is_err());
        let link = playback(
            json!({"cmd": "FFRT\thttps://example.test/live.m3u8?token=one%2Ftwo"}),
            None,
        )
        .unwrap();
        assert_eq!(link.url.query(), Some("token=one%2Ftwo"));
        let base = Url::parse("https://example.test/vod4/").unwrap();
        let link = playback(
            json!({"cmd": "ffmpeg /show.mp4?token=one%2Ftwo"}),
            Some(&base),
        )
        .unwrap();
        assert_eq!(
            link.url.as_str(),
            "https://example.test/vod4/show.mp4?token=one%2Ftwo"
        );
        for cmd in [
            "//other.test/file",
            "../file",
            "/../file",
            "file:///etc/passwd",
            "https://user@example.test/file",
        ] {
            assert!(playback(json!({"cmd":cmd}), Some(&base)).is_err());
        }
    }

    #[test]
    fn series_rows_keep_portal_ids_separate_from_episode_numbers() {
        let season = series_entry(
            &json!({"id": "999", "season_id": 42, "season_number": 2}),
            false,
        )
        .unwrap();
        assert_eq!(season.id, "42");
        assert_eq!(season.title, "Season 2");
        let episode = series_entry(
            &json!({"id": "51", "episode_id": "0", "series_number": 3}),
            true,
        )
        .unwrap();
        assert_eq!(episode.id, "51");
        assert_eq!(episode.number.as_deref(), Some("3"));
        assert!(series_entry(&json!({"id": "90", "is_file": "1"}), true).is_none());
    }
}
