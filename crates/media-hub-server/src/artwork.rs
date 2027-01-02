//! Authenticated artwork relay for visible catalog items.
use crate::{
    api::{self, Error, Result},
    browser_media::{allowed, media_client, public_artwork_url, PublicMediaDns},
    media,
    state::Shared,
};
use axum::{
    body::Body,
    extract::{Query, State},
    http::{header, HeaderMap},
    response::Response,
};
use media_hub_core::artwork::ArtworkCache;
use reqwest::Url;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ArtworkRelay {
    portal: ArtworkCache,
    public: ArtworkCache,
    local_dir: PathBuf,
}

impl ArtworkRelay {
    pub fn new(database: &Path) -> std::result::Result<Self, String> {
        let root = database.parent().unwrap_or_else(|| Path::new("."));
        let trusted = media_client()
            .build()
            .map_err(|_| "Portal artwork client unavailable")?;
        let public = media_client()
            .user_agent(concat!(
                "StalkerTV/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/vm75/media-hub)"
            ))
            .dns_resolver(Arc::new(PublicMediaDns))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() <= 4 && public_artwork_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|_| "Public artwork client unavailable")?;
        Ok(Self {
            portal: ArtworkCache::with_client(
                root.join("browser-artwork"),
                128 * 1024 * 1024,
                trusted,
            ),
            public: ArtworkCache::with_client(
                root.join("public-artwork"),
                128 * 1024 * 1024,
                public,
            ),
            local_dir: root.join("local-artwork"),
        })
    }

    pub(crate) fn save_local(&self, bytes: &[u8], mime: &str) -> std::io::Result<String> {
        let ext = match mime {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("{nanos:x}-{seq:x}.{ext}");
        std::fs::create_dir_all(&self.local_dir)?;
        std::fs::write(self.local_dir.join(&name), bytes)?;
        Ok(name)
    }

    pub(crate) fn read_local(&self, name: &str) -> Option<(Vec<u8>, &'static str)> {
        if name.contains(['/', '\\']) || name.starts_with('.') {
            return None;
        }
        let bytes = std::fs::read(self.local_dir.join(name)).ok()?;
        let mime = media_hub_core::local_library::artwork_mime(&bytes)?;
        Some((bytes, mime))
    }

    pub(crate) fn remove_local(&self, name: &str) {
        if !name.is_empty() && !name.contains(['/', '\\']) && !name.starts_with('.') {
            let _ = std::fs::remove_file(self.local_dir.join(name));
        }
    }

    async fn load(&self, url: &Url, origins: &[Url]) -> Result<Response> {
        let cache = if allowed(url, origins) {
            &self.portal
        } else if public_artwork_url(url) {
            &self.public
        } else {
            return Err(Error::forbidden());
        };
        let path = cache.get(url.as_str()).await.map_err(|error| {
            media_hub_core::diagnostics::log(format_args!("artwork cache lookup failed: {error}"));
            Error::missing()
        })?;
        let bytes = tokio::fs::read(path).await.map_err(|_| Error::missing())?;
        let mime = image_type(&bytes).ok_or_else(Error::missing)?;
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, max-age=300")
            .header(header::VARY, "Authorization, X-Profile-ID")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            )
            .body(Body::from(bytes))
            .expect("static artwork headers"))
    }
}

fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if matches!(bytes.get(4..12), Some(b"ftypavif" | b"ftypavis")) {
        Some("image/avif")
    } else {
        let text = std::str::from_utf8(bytes)
            .ok()?
            .trim_start_matches('\u{feff}')
            .trim_start();
        (text.starts_with('<') && text.contains("<svg")).then_some("image/svg+xml")
    }
}

#[derive(Deserialize)]
pub struct ArtworkQuery {
    kind: String,
    id: String,
    #[serde(default)]
    detail: bool,
    #[serde(default)]
    logo_only: bool,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

pub async fn get(
    State(app): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ArtworkQuery>,
) -> Result<Response> {
    let grant = api::auth(&app, &headers).await?;
    if q.source.as_deref() == Some("local") {
        if grant.local_library == crate::config::LocalLibraryAccess::None {
            return Err(Error::forbidden());
        }
        let kind = match q.kind.as_str() {
            "movie" | "series" | "season" | "episode" => q.kind.clone(),
            _ => return Err(Error::invalid()),
        };
        let role = q.role.clone().unwrap_or_else(|| "poster".to_owned());
        let ns = media_hub_library::local_library_namespace(&grant.account);
        let id = q.id.clone();
        let profile=crate::local_library::profile(&app,&grant).await?;
        let found = app
            .reads
            .run(move |db| {
                let parent_kind=if kind=="movie"{"movie"}else{"series"};
                if let Some((root,image))=db.edited_art(&ns,&kind,&id,&role)? {
                    if !db.cached_categories(profile,parent_kind)?.iter().any(|r|r.id==root&&!r.hidden){return Ok(None)}
                    return Ok(Some((root,String::new(),Some(image))));
                }
                let Some(pair)=db.local_artwork_file(&ns,&kind,&id,&role)? else{return Ok::<_,rusqlite::Error>(None)};
                if !db.cached_categories(profile,parent_kind)?.iter().any(|r|r.id==pair.0&&!r.hidden){return Ok(None)}
                Ok(Some((pair.0,pair.1,None)))
            })
            .await
            .map_err(|_| Error::internal())?
            .ok_or_else(Error::missing)?;
        let (bytes,mime) = if let Some(image)=found.2 {
            app.artwork.read_local(&image).ok_or_else(Error::missing)?
        } else {
        let root_path = app
            .local_libraries.read().unwrap()
            .get(&grant.account)
            .and_then(|roots| roots.iter().find(|r| r.id == found.0))
            .map(|r| r.path.clone())
            .ok_or_else(Error::missing)?;
        let rel = found.1;
        tokio::task::spawn_blocking(move || {
            media_hub_core::local_library::read_artwork(&root_path, &rel)
        })
        .await
        .map_err(|_| Error::internal())?
        .map_err(|_| Error::missing())?
        };
        return Ok(Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, no-cache")
            .header(header::VARY, "Authorization, X-Profile-ID")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Body::from(bytes))
            .expect("static local artwork headers"));
    }
    let kind = media_hub_core::kind_name(api::kind(&q.kind)?);
    let row = media::visible(&app, &grant, kind, &q.id).await?;
    let portal = app.portal(&grant);

    let mut provider_error = Error::missing();
    if !q.logo_only {
        let detail = if q.detail {
            let (account, kind, id) = (
                grant.catalog_account().to_owned(),
                row.item.kind.clone(),
                row.item.id.clone(),
            );
            app.reads
                .run(move |db| db.cached_metadata(&account, &kind, &id))
                .await
                .map_err(|_| Error::internal())?
        } else {
            None
        };
        let artwork_base = portal.artwork_base();
        let origins = portal.browser_media_origins();
        let source = detail
            .and_then(|raw| api::entry_artwork(&raw, &artwork_base))
            .or_else(|| api::entry_artwork(&row.item.raw, &artwork_base));
        if let Some(url) = source.and_then(|source| Url::parse(&source).ok()) {
            match app.artwork.load(&url, &origins).await {
                Ok(response) => {
                    return if app.catalog_current(&grant) {
                        Ok(response)
                    } else {
                        Err(Error::missing())
                    }
                }
                Err(error) => provider_error = error,
            }
        }
    }

    if kind == "live" {
        let raw = serde_json::from_str(&row.item.raw).unwrap_or(serde_json::Value::Null);
        if let Some(url) = app
            .channel_logos
            .find(&row.item.title, &raw)
            .and_then(|url| Url::parse(&url).ok())
            .filter(public_artwork_url)
        {
            let response = app.artwork.load(&url, &[]).await?;
            return if app.catalog_current(&grant) {
                Ok(response)
            } else {
                Err(Error::missing())
            };
        }
    }
    Err(provider_error)
}
