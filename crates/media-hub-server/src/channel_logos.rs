//! Local index of iptv-org channel metadata and active logo URLs.
use crate::state::Shared;
use reqwest::{Client, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::RwLock,
    time::{Duration, SystemTime},
};

const API: &str = "https://iptv-org.github.io/api/";
const REFRESH: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(15 * 60);
const MAX_FEED: usize = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct Channel {
    id: String,
    name: String,
    alt_names: Vec<String>,
    country: String,
}

#[derive(Deserialize)]
struct Logo {
    channel: String,
    feed: Option<String>,
    in_use: bool,
    url: String,
    width: u32,
    tags: Vec<String>,
}

#[derive(Default, Deserialize, PartialEq, Serialize)]
struct Index {
    names: HashMap<String, Vec<(String, String)>>,
    urls: HashMap<String, String>,
}

impl Index {
    fn build(channels: Vec<Channel>, logos: Vec<Logo>) -> Self {
        let mut choices = HashMap::new();
        for logo in logos {
            if !logo.in_use {
                continue;
            }
            let Ok(url) = Url::parse(&logo.url) else {
                continue;
            };
            if !crate::browser_media::public_artwork_url(&url) {
                continue;
            }
            let key = match logo.feed {
                Some(feed) => format!("{}@{feed}", logo.channel),
                None => logo.channel,
            };
            let rank = (
                logo.tags.iter().any(|tag| tag == "horizontal"),
                logo.width.min(512),
            );
            let url = url.to_string();
            let best = choices.entry(key).or_insert_with(|| (rank, url.clone()));
            if rank > best.0 || (rank == best.0 && url < best.1) {
                *best = (rank, url);
            }
        }
        let mut index = Self {
            names: HashMap::new(),
            urls: choices
                .into_iter()
                .map(|(id, (_, url))| (id, url))
                .collect(),
        };
        for channel in channels {
            for name in std::iter::once(channel.name).chain(channel.alt_names) {
                let key = normalized(&name);
                if key.is_empty() {
                    continue;
                }
                let candidates = index.names.entry(key).or_default();
                let candidate = (channel.id.clone(), channel.country.clone());
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
        index
    }

    fn find(&self, title: &str, raw: &Value) -> Option<&str> {
        for field in ["tvg_id", "xmltv_id", "epg_id"] {
            if let Some(id) = raw[field].as_str().map(str::trim) {
                if let Some(url) = self.urls.get(id) {
                    return Some(url);
                }
                if let Some((channel, _)) = id.split_once('@') {
                    if let Some(url) = self.urls.get(channel) {
                        return Some(url);
                    }
                }
            }
        }
        let key = normalized(title);
        let candidates = self.names.get(&key).or_else(|| {
            let (name, quality) = key.rsplit_once(' ')?;
            matches!(quality, "sd" | "hd" | "fhd" | "uhd" | "4k")
                .then(|| self.names.get(name))
                .flatten()
        })?;
        let country = raw["country"].as_str().map(str::trim).filter(|value| {
            value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_alphabetic())
        });
        let mut matches = candidates
            .iter()
            .filter(|(_, code)| country.is_none_or(|country| code.eq_ignore_ascii_case(country)));
        let (id, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        self.urls.get(id).map(String::as_str)
    }
}

fn normalized(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| {
            if c.is_alphanumeric() || c == '+' {
                c
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
pub struct ChannelLogos(RwLock<Index>);

impl ChannelLogos {
    pub fn find(&self, title: &str, raw: &Value) -> Option<String> {
        self.0.read().ok()?.find(title, raw).map(str::to_owned)
    }

    pub fn has_logo(&self, title: &str, raw: &Value) -> bool {
        self.0
            .read()
            .ok()
            .is_some_and(|index| index.find(title, raw).is_some())
    }

    fn replace(&self, index: Index) -> bool {
        let mut current = self.0.write().expect("channel logo index lock");
        if *current == index {
            return false;
        }
        *current = index;
        true
    }
}

async fn feed<T: DeserializeOwned>(client: &Client, file: &str) -> Option<T> {
    let mut response = client
        .get(format!("{API}{file}"))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_FEED {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).ok()
}

pub async fn maintain(app: Shared, cache: PathBuf) {
    let mut shutdown = app.shutdown.subscribe();
    let Ok(client) = Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return;
    };
    let mut delay = Duration::ZERO;
    if let Ok(bytes) = tokio::fs::read(&cache).await {
        if let Ok(index) = serde_json::from_slice::<Index>(&bytes) {
            publish(&app, index);
            delay = tokio::fs::metadata(&cache)
                .await
                .and_then(|m| m.modified())
                .ok()
                .and_then(|time| SystemTime::now().duration_since(time).ok())
                .map_or(Duration::ZERO, |age| REFRESH.saturating_sub(age));
        }
    }
    while !*shutdown.borrow() {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(delay) => {}
        }
        let (channels, logos) = tokio::select! {
            _ = shutdown.changed() => return,
            result = async { tokio::join!(feed(&client, "channels.json"), feed(&client, "logos.json")) } => result,
        };
        if let (Some(channels), Some(logos)) = (channels, logos) {
            let index = Index::build(channels, logos);
            if !index.names.is_empty() && !index.urls.is_empty() {
                if let Ok(bytes) = serde_json::to_vec(&index) {
                    let tmp = cache.with_extension(format!("{}.tmp", std::process::id()));
                    if tokio::fs::write(&tmp, bytes).await.is_ok() {
                        let _ = tokio::fs::rename(&tmp, &cache).await;
                    }
                    let _ = tokio::fs::remove_file(tmp).await;
                }
                publish(&app, index);
                delay = REFRESH;
                continue;
            }
        }
        delay = RETRY;
    }
}

fn publish(app: &Shared, index: Index) {
    if app.channel_logos.replace(index) {
        for grant in app.default_grants() {
            app.events.publish(grant.account, None, "catalog");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_ids_and_aliases_without_guessing_between_countries() {
        let channels = serde_json::from_value(serde_json::json!([
            {"id":"News.us","name":"News","alt_names":["US News"],"country":"US"},
            {"id":"News.ca","name":"News","alt_names":[],"country":"CA"}
        ]))
        .unwrap();
        let logos = serde_json::from_value(serde_json::json!([
            {"channel":"News.us","in_use":true,"url":"https://images.example.org/us.png","width":100,"tags":[]},
            {"channel":"News.us","feed":"East","in_use":true,"url":"https://images.example.org/east.svg","width":100,"tags":[]},
            {"channel":"News.us","in_use":false,"url":"https://images.example.org/old.png","width":600,"tags":["horizontal"]},
            {"channel":"News.ca","in_use":true,"url":"https://images.example.org/ca.png","width":300,"tags":[]},
            {"channel":"News.ca","in_use":true,"url":"https://127.0.0.1/private.png","width":300,"tags":["horizontal"]}
        ])).unwrap();
        let index = Index::build(channels, logos);
        assert_eq!(index.find("News", &Value::Null), None);
        assert_eq!(
            index.find("US NEWS HD", &Value::Null),
            Some("https://images.example.org/us.png")
        );
        assert_eq!(
            index.find("News", &serde_json::json!({"country":"ca"})),
            Some("https://images.example.org/ca.png")
        );
        assert_eq!(
            index.find("anything", &serde_json::json!({"tvg_id":"News.us@East"})),
            Some("https://images.example.org/east.svg")
        );
    }
}
