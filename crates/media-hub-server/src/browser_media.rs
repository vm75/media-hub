//! Same-origin relay for streams resolved by the configured provider.
use crate::{
    api::{Error, Result},
    sessions,
    state::Shared,
};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{net::IpAddr, sync::Arc, time::Duration};

pub struct BrowserMedia {
    trusted: reqwest::Client,
    public: reqwest::Client,
}

pub(crate) fn media_client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
}

impl BrowserMedia {
    pub fn new() -> std::result::Result<Self, String> {
        let trusted = media_client()
            .build()
            .map_err(|_| "Browser media client unavailable")?;
        let public = media_client()
            .dns_resolver(Arc::new(PublicMediaDns))
            .build()
            .map_err(|_| "Browser media client unavailable")?;
        Ok(Self { trusted, public })
    }

    async fn fetch_stream(
        &self,
        mut url: Url,
        root: &Url,
        origins: &[Url],
        user_agent: &str,
        range: Option<&str>,
        mut public_only: bool,
        allow_ts_range: bool,
    ) -> Result<(reqwest::Response, bool)> {
        for _ in 0..=4 {
            let client = if !public_only && allowed(&url, origins) {
                &self.trusted
            } else if public_target(&url, root) {
                public_only = true;
                &self.public
            } else {
                return Err(Error::media_origin());
            };
            let mut request = client
                .get(url.clone())
                .header(header::USER_AGENT, user_agent);
            // Playlist byte offsets change when its URLs are rewritten, and
            // root MPEG-TS streams are remuxed sequentially into fMP4.
            if let Some(range) = range.filter(|_| {
                let path = url.path().to_ascii_lowercase();
                !path.ends_with(".m3u8") && (allow_ts_range || !path.ends_with(".ts"))
            }) {
                request = request.header(header::RANGE, range);
            }
            let response = request.send().await.map_err(|_| Error::portal())?;
            if !response.status().is_redirection() {
                return Ok((response, public_only));
            }
            let target = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(Error::portal)?;
            let next = url.join(target).map_err(|_| Error::portal())?;
            if url.scheme() == "https"
                && next.scheme() != "https"
                && (public_only || !allowed(&next, origins))
            {
                return Err(Error::media_origin());
            }
            url = next;
        }
        Err(Error::portal())
    }

    async fn fetch_range_bytes(
        &self,
        url: &Url,
        origins: &[Url],
        user_agent: &str,
        start: u64,
        end: u64,
    ) -> Option<(Vec<u8>, Option<u64>)> {
        let range = format!("bytes={start}-{end}");
        let (mut response, _) = self
            .fetch_stream(url.clone(), url, origins, user_agent, Some(&range), false, true)
            .await
            .ok()?;
        if response.status() != StatusCode::PARTIAL_CONTENT {
            return None;
        }
        let total = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.rsplit_once('/').and_then(|(_, total)| total.parse::<u64>().ok()));
        let limit = end.saturating_sub(start).saturating_add(1).min(512 * 1024) as usize;
        let mut bytes = Vec::with_capacity(limit.min(262_144));
        while let Ok(Some(chunk)) = response.chunk().await {
            if bytes.len() + chunk.len() > limit {
                bytes.extend_from_slice(&chunk[..limit - bytes.len()]);
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        Some((bytes, total))
    }

    pub async fn probe_mpegts(
        &self,
        url: &Url,
        origins: &[Url],
        user_agent: &str,
    ) -> Option<MpegtsIndex> {
        tokio::time::timeout(Duration::from_secs(6), async {
            const WINDOW: u64 = 262_144;
            let (head, total) = self
                .fetch_range_bytes(url, origins, user_agent, 0, WINDOW - 1)
                .await?;
            let total_bytes = total.filter(|&size| size > WINDOW * 2)?;
            let (first_pts, _) = parse_video_pts_range(&head)?;
            let (tail, _) = self
                .fetch_range_bytes(
                    url,
                    origins,
                    user_agent,
                    total_bytes - WINDOW,
                    total_bytes - 1,
                )
                .await?;
            let (_, last_pts) = parse_video_pts_range(&tail)?;
            let duration_secs = pts_delta(first_pts, last_pts) as f64 / 90_000.0;
            (1.0..=48.0 * 3600.0)
                .contains(&duration_secs)
                .then_some(MpegtsIndex {
                    total_bytes,
                    first_pts,
                    duration_secs,
                })
        })
        .await
        .ok()
        .flatten()
    }

    async fn seek_mpegts_offset(
        &self,
        index: MpegtsIndex,
        target_secs: f64,
        url: &Url,
        origins: &[Url],
        user_agent: &str,
    ) -> u64 {
        let target = target_secs.clamp(0.0, index.duration_secs);
        if target < 1.0 || index.total_bytes <= 188 {
            return 0;
        }
        let max_off = align_ts(index.total_bytes.saturating_sub(188));
        let (mut lo_b, mut hi_b) = (0u64, max_off);
        let (mut lo_t, mut hi_t) = (0.0f64, index.duration_secs);
        let mut best_off = align_ts((index.total_bytes as f64 * (target / index.duration_secs)) as u64).min(max_off);
        let mut best_err = f64::INFINITY;
        let mut guess = best_off;
        for _ in 0..3 {
            let end = guess.saturating_add(131_071).min(index.total_bytes - 1);
            let Some((buf, _)) = tokio::time::timeout(
                Duration::from_secs(3),
                self.fetch_range_bytes(url, origins, user_agent, guess, end),
            )
            .await
            .ok()
            .flatten() else {
                break;
            };
            let Some((pts, _)) = parse_video_pts_range(&buf) else {
                break;
            };
            let actual = pts_delta(index.first_pts, pts) as f64 / 90_000.0;
            if actual > index.duration_secs + 60.0 {
                break;
            }
            let err = (actual - target).abs();
            if err < best_err {
                best_err = err;
                best_off = guess;
            }
            if err <= 5.0 {
                return guess;
            }
            if actual < target {
                lo_b = guess;
                lo_t = actual;
            } else {
                hi_b = guess;
                hi_t = actual;
            }
            let span_t = hi_t - lo_t;
            if span_t <= 0.5 || hi_b <= lo_b + 188 {
                break;
            }
            let next = align_ts(lo_b + ((hi_b - lo_b) as f64 * ((target - lo_t) / span_t)) as u64)
                .clamp(lo_b, hi_b);
            if next == guess {
                break;
            }
            guess = next;
        }
        best_off
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MpegtsIndex {
    pub total_bytes: u64,
    pub first_pts: u64,
    pub duration_secs: f64,
}

fn align_ts(offset: u64) -> u64 {
    offset - (offset % 188)
}

fn pts_delta(start: u64, end: u64) -> u64 {
    const MASK: u64 = (1u64 << 33) - 1;
    end.wrapping_sub(start) & MASK
}

fn parse_video_pts_range(buf: &[u8]) -> Option<(u64, u64)> {
    let mut off = 0;
    if buf.len() < 188 {
        return None;
    }
    let scan_limit = buf.len().saturating_sub(188 * 2).min(188);
    for i in 0..scan_limit {
        if buf[i] == 0x47
            && buf.get(i + 188) == Some(&0x47)
            && buf.get(i + 376) == Some(&0x47)
        {
            off = i;
            break;
        }
    }
    let mut first = None;
    let mut last = None;
    while off + 188 <= buf.len() {
        let pkt = &buf[off..off + 188];
        off += 188;
        if pkt[0] != 0x47 || (pkt[1] & 0x40) == 0 {
            continue;
        }
        let afc = (pkt[3] >> 4) & 3;
        let mut idx = 4usize;
        if afc == 2 {
            continue;
        }
        if afc == 3 {
            idx += 1 + pkt[4] as usize;
        }
        if idx + 14 > 188 || pkt[idx] != 0 || pkt[idx + 1] != 0 || pkt[idx + 2] != 1 {
            continue;
        }
        if (pkt[idx + 3] & 0xF0) != 0xE0 || (pkt[idx + 7] & 0x80) == 0 {
            continue;
        }
        let b = &pkt[idx + 9..idx + 14];
        let pts = (((b[0] & 0x0E) as u64) << 29)
            | ((b[1] as u64) << 22)
            | (((b[2] & 0xFE) as u64) << 14)
            | ((b[3] as u64) << 7)
            | ((b[4] as u64) >> 1);
        first.get_or_insert(pts);
        last = Some(pts);
    }
    Some((first?, last?))
}

// The HTTP client connects to the addresses returned by this resolver. A
// separate DNS preflight would leave the real connection free to re-resolve.
pub(crate) struct PublicMediaDns;

impl reqwest::dns::Resolve for PublicMediaDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|address| public_address(address.ip()))
                .collect();
            if addresses.is_empty() {
                return Err(std::io::Error::other(
                    "Provider media did not resolve to a public address",
                )
                .into());
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            matches!(a, 0x2000..=0x3fff)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

pub fn public_target(url: &Url, root: &Url) -> bool {
    let playlist_origin = root.port().is_some_and(|port| port >= 1024)
        && root.path().to_ascii_lowercase().ends_with(".m3u8")
        && root.origin() == url.origin();
    safe_url(url)
        && (url.port().is_none() || playlist_origin)
        && url.host_str().is_some_and(|host| {
            match host.trim_matches(['[', ']']).parse::<IpAddr>() {
                Ok(ip) => public_address(ip),
                Err(_) => {
                    let host = host.trim_end_matches('.');
                    host.contains('.') && !host.ends_with(".localhost")
                }
            }
        })
}

pub fn public_artwork_url(url: &Url) -> bool {
    url.scheme() == "https" && url.port().is_none() && public_target(url, url)
}

pub fn origins(portal: &Url, configured: &[String]) -> std::result::Result<Vec<Url>, String> {
    let mut allowed = vec![portal.clone()];
    for value in configured {
        let url = Url::parse(value).map_err(|_| "Invalid browser media origin")?;
        if !safe_url(&url) || url.path() != "/" || url.query().is_some() || url.fragment().is_some()
        {
            return Err(
                "Browser media origins must be HTTP(S) origins without paths or credentials".into(),
            );
        }
        allowed.push(url);
    }
    Ok(allowed)
}

fn safe_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
}

pub fn allowed(url: &Url, origins: &[Url]) -> bool {
    safe_url(url) && origins.iter().any(|origin| url.origin() == origin.origin())
}

// Only resources advertised by a provider playlist receive a lease-local ID.
pub type Resources = Arc<std::sync::Mutex<hashlink::LinkedHashMap<String, (Url, bool)>>>;

#[derive(Deserialize)]
pub struct StreamQuery {
    part: Option<String>,
    start: Option<f64>,
}

fn rewrite_playlist(
    input: &str,
    base: &Url,
    root: &Url,
    public_only: bool,
    origins: &[Url],
    path: &str,
    resources: &Resources,
) -> Result<String> {
    if input.lines().next() != Some("#EXTM3U") {
        return Err(Error::media_format());
    }
    let mut table = resources.lock().map_err(|_| Error::internal())?;
    let mut references = 0;
    let mut local = |value: &str| -> Result<String> {
        let target = base.join(value).map_err(|_| Error::media_format())?;
        let trusted = !public_only && allowed(&target, origins);
        if !trusted
            && (!public_target(&target, root)
                || (base.scheme() == "https" && target.scheme() != "https"))
        {
            return Err(Error::media_origin());
        }
        if value.contains("{$") || value.len() > 4096 {
            return Err(Error::media_format());
        }
        references += 1;
        if references > 16384 {
            return Err(Error::media_format());
        }
        let mut hash = Sha256::new();
        hash.update([u8::from(trusted)]);
        hash.update(target.as_str());
        let id = format!("{:x}", hash.finalize());
        table.insert(id.clone(), (target, !trusted));
        if table.len() > 16384 {
            table.pop_front();
        }
        Ok(format!("{path}?part={id}"))
    };
    let mut output = String::new();
    for line in input.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            let mut rest = line;
            while let Some((prefix, value)) = rest.split_once("URI=\"") {
                let (value, suffix) = value.split_once('"').ok_or_else(Error::media_format)?;
                output.push_str(prefix);
                output.push_str("URI=\"");
                output.push_str(&local(value)?);
                output.push('"');
                rest = suffix;
            }
            output.push_str(rest);
        } else if !line.is_empty() {
            output.push_str(&local(line)?);
        }
        output.push('\n');
    }
    Ok(output)
}

pub async fn stream(
    State(app): State<Shared>,
    Path((client, ticket)): Path<(String, String)>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    let browser = app.browser_media.as_ref().ok_or_else(Error::missing)?;
    let (root, user_agent, portal, mut closed, permit, resources, mpegts_index) =
        sessions::browser_stream(&app, &client, &ticket).await?;
    let (url, public_only) = match &query.part {
        None => (root.clone(), false),
        Some(id) => resources
            .lock()
            .map_err(|_| Error::internal())?
            .to_back(id)
            .map(|value| value.clone())
            .ok_or_else(Error::missing)?,
    };
    let origins = portal.browser_media_origins();
    let seek_start = query
        .start
        .filter(|&s| query.part.is_none() && s > 0.0 && s.is_finite());
    let seek_range = match (seek_start, mpegts_index) {
        (Some(start_sec), Some(index)) => {
            let offset = tokio::select! {
                offset = browser.seek_mpegts_offset(index, start_sec, &root, &origins, &user_agent) => offset,
                _ = closed.changed() => return Err(Error::missing()),
            };
            (offset > 0).then(|| format!("bytes={offset}-"))
        }
        _ => None,
    };
    let range = if seek_range.is_some() {
        seek_range.as_deref()
    } else if let Some(range) = headers.get(header::RANGE) {
        let range = range.to_str().map_err(|_| Error::invalid())?;
        let valid = range
            .strip_prefix("bytes=")
            .and_then(|value| value.split_once('-'))
            .is_some_and(
                |(start, end)| match (start.parse::<u64>(), end.parse::<u64>()) {
                    (Ok(start), Ok(end)) => start <= end,
                    (Ok(_), Err(_)) => end.is_empty(),
                    (Err(_), Ok(end)) => start.is_empty() && end > 0,
                    _ => false,
                },
            );
        if !valid {
            return Err(Error::invalid());
        }
        Some(range)
    } else {
        None
    };
    let allow_ts_range = query.part.is_some() || seek_range.is_some();
    let (mut upstream, public_only) = tokio::select! {
        response = browser.fetch_stream(url, &root, &origins, &user_agent, range, public_only, allow_ts_range) => response?,
        _ = closed.changed() => return Err(Error::missing()),
    };
    let status = upstream.status();
    if !matches!(
        status,
        StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE
    ) {
        return Err(Error::portal());
    }
    let mime = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .unwrap_or("application/octet-stream");
    let path_lower = upstream.url().path().to_ascii_lowercase();
    let playlist = path_lower.ends_with(".m3u8") || mime.to_ascii_lowercase().contains("mpegurl");
    if playlist && status == StatusCode::OK {
        let mut bytes = Vec::new();
        while let Some(chunk) = tokio::select! {
            result = upstream.chunk() => result.map_err(|_| Error::portal())?,
            _ = closed.changed() => return Err(Error::missing()),
        } {
            if bytes.len() + chunk.len() > 1024 * 1024 {
                return Err(Error::media_format());
            }
            bytes.extend_from_slice(&chunk);
        }
        let input = std::str::from_utf8(&bytes).map_err(|_| Error::media_format())?;
        let path = format!("/api/v1/browser/stream/{client}/{ticket}");
        let playlist = rewrite_playlist(
            input,
            upstream.url(),
            &root,
            public_only,
            &origins,
            &path,
            &resources,
        )?;
        return Ok(Response::builder()
            .header(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            )
            .body(Body::from(playlist))
            .expect("static playlist headers"));
    }
    let mpegts = query.part.is_none()
        && (mime.eq_ignore_ascii_case("video/mp2t") || path_lower.ends_with(".ts"));
    if mpegts {
        // Explicit server-side seeks already start at a chosen byte offset.
        // Extensionless MPEG-TS URLs may honor a browser Range header before we know the type.
        let full_upstream = if status == StatusCode::PARTIAL_CONTENT && seek_range.is_some() {
            upstream
        } else if status == StatusCode::PARTIAL_CONTENT {
            let content_range = upstream
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok());
            let from_start = content_range.is_some_and(|value| {
                value
                    .strip_prefix("bytes 0-")
                    .and_then(|rest| rest.split_once('/'))
                    .and_then(|(end, total)| {
                        Some((end.parse::<u64>().ok()?, total.parse::<u64>().ok()?))
                    })
                    .is_some_and(|(end, total)| total > 0 && end.checked_add(1) == Some(total))
            });
            if from_start {
                upstream
            } else {
                drop(upstream);
                let (refetched, _) = tokio::select! {
                    response = browser.fetch_stream(root.clone(), &root, &origins, &user_agent, None, false, false) => response?,
                    _ = closed.changed() => return Err(Error::missing()),
                };
                if refetched.status() != StatusCode::OK {
                    return Err(Error::portal());
                }
                refetched
            }
        } else if status == StatusCode::OK {
            upstream
        } else {
            return Err(Error::portal());
        };
        return remux_mpegts(full_upstream, closed, permit).await;
    }
    if status != StatusCode::RANGE_NOT_SATISFIABLE
        && !mime.starts_with("video/")
        && !mime.starts_with("audio/")
        && !(query.part.is_some() && matches!(mime, "text/vtt" | "application/mp4"))
        && mime != "application/octet-stream"
    {
        return Err(Error::media_format());
    }
    let mut response = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
        .header("cross-origin-resource-policy", "same-origin");
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(value) = upstream.headers().get(&name) {
            response = response.header(name, value);
        }
    }
    let body = futures_util::stream::unfold(
        (upstream, closed, permit),
        |(mut upstream, mut closed, permit)| async move {
            let chunk = tokio::select! {
                result = upstream.chunk() => result.transpose().map(|result| result.map_err(|_| std::io::Error::other("Provider stream interrupted"))),
                _ = closed.changed() => None,
            };
            chunk.map(|chunk| (chunk, (upstream, closed, permit)))
        },
    );
    Ok(response
        .body(Body::from_stream(body))
        .map_err(|_| Error::portal())?)
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// Browsers cannot play raw MPEG-TS in <video>. Remux (stream-copy without
// re-encoding) into fragmented MP4 over pipes so ffmpeg never opens URLs or files.
async fn remux_mpegts(
    mut upstream: reqwest::Response,
    mut closed: tokio::sync::watch::Receiver<()>,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<Response> {
    use std::process::Stdio;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut child = tokio::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "pipe",
            "-fflags",
            "+genpts",
            "-f",
            "mpegts",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c",
            "copy",
            "-bsf:a",
            "aac_adtstoasc",
            "-f",
            "mp4",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::media_format())?;

    let mut stdin = child.stdin.take().ok_or_else(Error::internal)?;
    let mut stdout = child.stdout.take().ok_or_else(Error::internal)?;
    let mut feed_closed = closed.clone();
    let feeder = AbortOnDrop(tokio::spawn(async move {
        loop {
            let chunk = tokio::select! {
                result = upstream.chunk() => match result {
                    Ok(Some(chunk)) => chunk,
                    _ => break,
                },
                _ = feed_closed.changed() => break,
            };
            if stdin.write_all(&chunk).await.is_err() {
                break;
            }
        }
        let _ = stdin.shutdown().await;
    }));

    let mut first = vec![0u8; 64 * 1024];
    let n = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(20), stdout.read(&mut first)) => {
            result.map_err(|_| Error::portal())?.map_err(|_| Error::media_format())?
        }
        _ = closed.changed() => return Err(Error::missing()),
    };
    if n == 0 {
        return Err(Error::media_format());
    }
    first.truncate(n);

    let body = futures_util::stream::unfold(
        (Some(first), stdout, child, feeder, closed, permit),
        |(first, mut stdout, child, feeder, mut closed, permit)| async move {
            if let Some(chunk) = first {
                return Some((Ok::<_, std::io::Error>(chunk), (None, stdout, child, feeder, closed, permit)));
            }
            let mut buf = vec![0u8; 64 * 1024];
            let read = tokio::select! {
                result = stdout.read(&mut buf) => result,
                _ = closed.changed() => return None,
            };
            match read {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(buf), (None, stdout, child, feeder, closed, permit)))
                }
                Err(_) => Some((
                    Err(std::io::Error::other("Provider stream interrupted")),
                    (None, stdout, child, feeder, closed, permit),
                )),
            }
        },
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
        .header("cross-origin-resource-policy", "same-origin")
        .body(Body::from_stream(body))
        .map_err(|_| Error::portal())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_children_keep_origin_policy_and_stable_references() {
        let base = Url::parse("http://portal.example:8080/show/index.m3u8").unwrap();
        let origins = vec![base.clone()];
        let resources = Resources::default();
        let input = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key?id=secret\"\nsegment.ts\n";
        let rewrite = || {
            rewrite_playlist(input, &base, &base, false, &origins, "/relay", &resources)
                .ok()
                .expect("valid playlist")
        };
        let result = rewrite();
        assert!(result.contains("URI=\"/relay?part="));
        assert!(!result.contains("secret"));
        assert_eq!(result, rewrite());
        assert_eq!(resources.lock().unwrap().len(), 2);
        let public = Url::parse("http://cdn.example/index.m3u8").unwrap();
        let child = format!("#EXTM3U\n{base}\n");
        assert!(
            rewrite_playlist(&child, &public, &public, true, &origins, "/relay", &resources)
                .is_err()
        );
    }

    #[test]
    fn configured_origins_match_exactly() {
        let portal = Url::parse("http://portal.example.test:8080/stalker").unwrap();
        let origins = origins(&portal, &["https://media.example.test".into()]).unwrap();
        for url in [
            "http://portal.example.test:8080/catalog",
            "https://media.example.test/movie.mp4",
        ] {
            assert!(allowed(&Url::parse(url).unwrap(), &origins));
        }
        for url in [
            "http://portal.example.test/movie.mp4",
            "https://other.example.test/movie.mp4",
            "http://user@portal.example.test:8080/movie.mp4",
            "file:///var/media/movie.mp4",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap(), &origins));
        }
    }
    #[test]
    fn discovered_media_rejects_private_and_special_addresses() {
        let root = Url::parse("http://cdn.example.test:6061/live.m3u8").unwrap();
        for value in [
            "http://cdn.example.test:6061/segment.ts",
            "http://8.8.8.8/movie.mp4",
            "https://cdn.example.test/movie.mp4",
            "http://[2606:4700::1]/movie.mp4",
        ] {
            assert!(public_target(&Url::parse(value).unwrap(), &root), "{value}");
        }
        for value in [
            "http://127.0.0.1/movie.mp4",
            "http://169.254.169.254/media",
            "http://100.64.1.1/movie.mp4",
            "http://[::ffff:192.168.1.1]/media",
            "http://[2002:c0a8:101::]/media",
            "http://cdn.example.test:8080/media",
            "http://example.localhost./media",
            "http://user@cdn.example.test/media",
        ] {
            assert!(
                !public_target(&Url::parse(value).unwrap(), &root),
                "{value}"
            );
        }
    }

    async fn serve_bytes(bytes: Vec<u8>, content_type: &'static str) -> String {
        use axum::{routing::get, Router};
        let app = Router::new().route(
            "/movie.ts",
            get(move || {
                let bytes = bytes.clone();
                async move { ([(header::CONTENT_TYPE, content_type)], bytes) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/movie.ts")
    }

    #[tokio::test]
    async fn remuxes_mpegts_stream_to_fragmented_mp4_and_rejects_invalid_bytes() {
        let generated = std::process::Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x120:rate=10:duration=1",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-muxrate",
                "800k",
                "-f",
                "mpegts",
                "pipe:1",
            ])
            .output()
            .expect("ffmpeg available");
        assert!(generated.status.success());

        let url = serve_bytes(generated.stdout, "video/mp2t").await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let upstream = client.get(&url).send().await.unwrap();
        assert_eq!(upstream.status(), StatusCode::OK);
        let (_tx, rx) = tokio::sync::watch::channel(());
        let sem = Arc::new(tokio::sync::Semaphore::new(1));
        let permit = sem.clone().try_acquire_owned().unwrap();
        let response = remux_mpegts(upstream, rx, permit).await.ok().unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "video/mp4"
        );
        let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        assert!(body.len() > 16);
        assert_eq!(&body[4..8], b"ftyp");

        let bad_url = serve_bytes(b"not an mpegts stream".to_vec(), "video/mp2t").await;
        let bad_upstream = client.get(&bad_url).send().await.unwrap();
        let (_tx, rx) = tokio::sync::watch::channel(());
        let permit = sem.clone().try_acquire_owned().unwrap();
        let err = remux_mpegts(bad_upstream, rx, permit).await.err().unwrap();
        assert_eq!(err.code(), "browser_media_format");
    }

    #[test]
    fn parses_video_pts_and_handles_33bit_wraparound() {
        let mut buf = Vec::new();
        for pts in [10_000u64, 90_000 + 10_000, 180_000 + 10_000] {
            let mut pkt = [0u8; 188];
            pkt[0] = 0x47;
            pkt[1] = 0x41; // PUSI=1, PID=0x100
            pkt[3] = 0x10; // payload only
            pkt[4] = 0x00;
            pkt[5] = 0x00;
            pkt[6] = 0x01;
            pkt[7] = 0xE0; // video PES
            pkt[11] = 0x80; // PTS flag
            pkt[12] = 0x05;
            pkt[13] = 0x21 | (((pts >> 30) as u8 & 0x07) << 1);
            pkt[14] = (pts >> 22) as u8;
            pkt[15] = 0x01 | (((pts >> 15) as u8 & 0x7F) << 1);
            pkt[16] = (pts >> 7) as u8;
            pkt[17] = 0x01 | (((pts & 0x7F) as u8) << 1);
            buf.extend_from_slice(&pkt);
        }
        assert_eq!(parse_video_pts_range(&buf), Some((10_000, 190_000)));
        assert_eq!(align_ts(188 * 5 + 42), 188 * 5);
        assert_eq!(pts_delta((1u64 << 33) - 90_000, 90_000), 180_000);
    }

    #[tokio::test]
    async fn probes_mpegts_duration_and_seeks_by_range() {
        use axum::{http::HeaderMap, routing::get, Router};
        let generated = std::process::Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x120:rate=10:duration=12",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=12",
                "-c:v",
                "libx264",
                "-b:v",
                "600k",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-muxrate",
                "800k",
                "-f",
                "mpegts",
                "pipe:1",
            ])
            .output()
            .expect("ffmpeg available");
        assert!(generated.status.success());
        let data = Arc::new(generated.stdout);
        assert!(data.len() > 512 * 1024);

        let data_for_route = data.clone();
        let app = Router::new().route(
            "/vod.ts",
            get(move |headers: HeaderMap| {
                let data = data_for_route.clone();
                async move {
                    let total = data.len();
                    if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
                        let (s, e) = range
                            .strip_prefix("bytes=")
                            .and_then(|v| v.split_once('-'))
                            .unwrap();
                        let start: usize = s.parse().unwrap();
                        let end: usize = if e.is_empty() {
                            total - 1
                        } else {
                            e.parse::<usize>().unwrap().min(total - 1)
                        };
                        return Response::builder()
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CONTENT_TYPE, "video/mp2t")
                            .header(
                                header::CONTENT_RANGE,
                                format!("bytes {start}-{end}/{total}"),
                            )
                            .body(Body::from(data[start..=end].to_vec()))
                            .unwrap();
                    }
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "video/mp2t")
                        .body(Body::from(data.as_ref().clone()))
                        .unwrap()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let url = Url::parse(&format!("http://{addr}/vod.ts")).unwrap();
        let origins = vec![url.clone()];
        let media = BrowserMedia::new().unwrap();
        let index = media.probe_mpegts(&url, &origins, "test-agent").await.unwrap();
        assert_eq!(index.total_bytes, data.len() as u64);
        assert!((index.duration_secs - 12.0).abs() < 1.5, "got {}", index.duration_secs);

        let off = media
            .seek_mpegts_offset(index, 6.0, &url, &origins, "test-agent")
            .await;
        assert_eq!(off % 188, 0);
        assert!(off > 0 && off < index.total_bytes);
    }
}
