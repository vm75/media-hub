//! Optional Android TV remote control. No route is mounted by default.
pub(crate) mod authorization;
pub(crate) mod broker;
pub(crate) mod identity;
pub(crate) mod lookup;
pub(crate) mod mcp;
pub(crate) mod operator;
pub(crate) mod transport;
use crate::{api::Error, state::Shared};
use axum::{
    http::{header, uri::Authority, HeaderMap},
    routing::{get, post},
    Router,
};
use std::sync::Mutex;

#[derive(Clone, Default)]
pub(crate) struct Settings {
    pub enabled: bool,
    pub mcp: bool,
    pub(crate) host: Option<String>,
}
impl Settings {
    pub fn load() -> Result<Self, String> {
        fn flag(name: &str) -> Result<bool, String> {
            match std::env::var(name) {
                Err(std::env::VarError::NotPresent) => Ok(false),
                Ok(v) if v == "true" || v == "1" => Ok(true),
                Ok(v) if v == "false" || v == "0" => Ok(false),
                _ => Err(format!("{name} must be true or false")),
            }
        }
        let enabled = flag("MEDIA_HUB_REMOTE_ENABLED")?;
        let mcp = flag("MEDIA_HUB_MCP_ENABLED")?;
        if mcp && !enabled {
            return Err("MCP requires remote control".into());
        }
        let host = std::env::var("MEDIA_HUB_REMOTE_HOST")
            .ok()
            .filter(|s| !s.is_empty());
        if enabled
            && !host.as_ref().is_some_and(|h| {
                h.len() <= 255 && !h.contains('@') && h.parse::<Authority>().is_ok()
            })
        {
            return Err(
                "Remote control requires MEDIA_HUB_REMOTE_HOST (public HTTPS authority)".into(),
            );
        }
        Ok(Self { enabled, mcp, host })
    }
    pub fn check(&self, headers: &HeaderMap) -> crate::api::Result<()> {
        if !self.enabled {
            return Err(Error::missing());
        }
        let all_hosts = headers.get_all(header::HOST);
        let mut hosts = all_hosts.iter();
        let matched = hosts
            .next()
            .and_then(|v| v.to_str().ok())
            .zip(self.host.as_deref())
            .is_some_and(|(got, want)| got.eq_ignore_ascii_case(want));
        // Native clients and configured bearer agents do not send Origin.
        // Reject browser-originated requests rather than enabling CORS.
        if !matched || hosts.next().is_some() || headers.contains_key(header::ORIGIN) {
            return Err(Error::forbidden());
        }
        Ok(())
    }
}

pub(crate) struct Runtime {
    pub settings: Settings,
    pub registry: Mutex<transport::Registry>,
    pub admission: tokio::sync::Mutex<()>,
    pub requests: tokio::sync::Semaphore,
    pub selection_key: [u8; 32],
    pub rate: Mutex<std::collections::HashMap<String, (std::time::Instant, u32)>>,
}
impl Runtime {
    pub fn new(settings: Settings) -> Result<Self, String> {
        let mut key = [0u8; 32];
        if settings.enabled {
            getrandom::fill(&mut key).map_err(|_| "Cannot initialize remote selection key")?;
        }
        Ok(Self {
            settings,
            registry: Mutex::new(transport::Registry::default()),
            admission: tokio::sync::Mutex::new(()),
            requests: tokio::sync::Semaphore::new(64),
            selection_key: key,
            rate: Mutex::new(Default::default()),
        })
    }
}

pub(crate) fn bearer(headers: &HeaderMap) -> crate::api::Result<&str> {
    let values = headers.get_all(header::AUTHORIZATION);
    let mut all = values.iter();
    let token = all
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| crate::config::valid_token(t))
        .ok_or_else(Error::unauthorized)?;
    if all.next().is_some() {
        return Err(Error::unauthorized());
    }
    Ok(token)
}

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/api/v1/remote/devices",
            post(transport::enroll)
                .put(transport::rotate)
                .delete(transport::revoke),
        )
        .route("/api/v1/remote/devices/name", post(transport::rename))
        .route("/api/v1/remote/ws", get(transport::upgrade))
}
