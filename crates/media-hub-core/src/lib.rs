//! Shared application services independent of the GUI.
pub mod artwork;
pub mod diagnostics;
pub mod epg;
mod favorites;
pub mod local_library;
pub mod playback;
pub mod portal_settings;
mod series;
mod store;
pub use favorites::FavoriteWork;
pub use series::SeriesSync;
pub mod transfers;
use media_hub_library::{Entry, Item};
use media_hub_providers::stalker::{
    catalog_id, field, video_id, ArchiveProgram, CatalogPages, Config, Kind, Playback, SeriesEntry,
    SeriesPages, Stalker,
};
use serde_json::Value;
use std::future::Future;
pub use store::Store;
use tokio::sync::{mpsc, oneshot};

#[derive(Clone)]
pub struct Episode {
    pub movie: String,
    pub season: String,
    pub id: String,
    pub number: Option<String>,
}

#[derive(Clone)]
pub struct Selection {
    pub entry: Entry,
    pub episode: Option<Episode>,
}

pub struct PlaybackSession {
    playback: Playback,
    portal: Stalker,
}

impl PlaybackSession {
    pub fn playback(&self) -> &Playback {
        &self.playback
    }
}

impl Selection {
    pub fn is_live(&self) -> bool {
        self.entry.item.kind == "live"
    }
}

pub type PortalSender = mpsc::UnboundedSender<Command>;
pub type Reply<T> = oneshot::Sender<Result<T, String>>;

pub enum Command {
    Connect {
        config: Config,
        account: String,
        profile: i64,
    },
    Categories(String, Kind, Reply<Vec<(String, String)>>),
    CategoryStep {
        account: String,
        kind: Kind,
        id: String,
        refresh_live: bool,
        pages: Box<CatalogPages>,
        reply: Reply<Result<Vec<Item>, (Box<CatalogPages>, Vec<Item>)>>,
    },
    CategoryItems {
        account: String,
        kind: Kind,
        id: String,
        refresh_live: bool,
        reply: Reply<Vec<Item>>,
    },
    SeriesEntries(i64, String, Option<String>, Reply<Vec<SeriesEntry>>),
    SeriesListPage {
        profile: i64,
        movie: String,
        season: Option<String>,
        pages: Box<SeriesPages>,
        tail_probe: bool,
        reply: Reply<(Result<usize, Box<SeriesPages>>, bool)>,
    },
    Play(
        i64,
        Selection,
        Option<ArchiveProgram>,
        Reply<(PlaybackSession, oneshot::Sender<()>)>,
    ),
    ArchivePage {
        profile: i64,
        channel: String,
        date: String,
        pages: media_hub_providers::stalker::ArchivePages,
        reply: Reply<media_hub_providers::stalker::ArchivePages>,
    },
    ArchiveProbe {
        profile: i64,
        channel: String,
        date: String,
        page: usize,
        reply: Reply<Option<bool>>,
    },
    Capture {
        account: String,
        selection: Selection,
        reply: Reply<transfers::CaptureLink>,
    },
    Details(i64, Entry),
    DetailsReply(i64, Entry, Reply<String>),
    SyncSeries(i64, String, Reply<usize>),
    SeriesStep(
        i64,
        String,
        Box<SeriesSync>,
        Reply<Result<usize, Box<SeriesSync>>>,
    ),
    SeriesDownload {
        account: String,
        movie: String,
        title: String,
        season: Option<(String, String)>,
        reply: Reply<usize>,
    },
    ReconcileFavorites {
        account: String,
        default_profile: Option<i64>,
        kind: Kind,
        work: Box<FavoriteWork>,
        reply: Reply<Result<(usize, bool), Box<FavoriteWork>>>,
    },
    PortalFavorites {
        account: String,
        kind: Kind,
        toggle: Option<String>,
        reply: Reply<usize>,
    },
    Finish(PlaybackSession, Option<u64>),
    Epg {
        account: String,
        channel: String,
        force: bool,
        reply: Reply<media_hub_library::Guide>,
    },
    Disconnect,
    Shutdown(oneshot::Sender<()>),
}

pub enum Event {
    Connected {
        account: String,
        profile: i64,
        endpoint: String,
    },
    ConnectFailed(String),
    Details(String),
    Error(String),
}

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Live => "live",
        Kind::Movie => "movie",
        Kind::Series => "series",
    }
}

pub fn worker(commands: mpsc::UnboundedReceiver<Command>, events: mpsc::UnboundedSender<Event>) {
    worker_with_store(None, commands, events);
}

pub fn worker_with_store(
    store: Option<Store>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<Event>,
) {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    rt.block_on(async move {
        let mut portal: Option<Stalker> = None;
        let mut active_account: Option<String> = None;
        let mut captures = tokio::task::JoinSet::new();
        let mut watchdog = tokio::time::interval_at(
            tokio::time::Instant::now() + std::time::Duration::from_secs(60),
            std::time::Duration::from_secs(60),
        );
        watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let command = tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => command,
                    None => break,
                },
                _ = captures.join_next(), if !captures.is_empty() => continue,
                _ = watchdog.tick() => {
                    if let Some(portal) = portal.as_mut() {
                        let _trace = diagnostics::Span::new("worker.watchdog");
                        let _ = portal.poll_events().await;
                    }
                    continue;
                }
            };
            let _trace = diagnostics::Span::new(match &command {
                Command::Connect { .. } => "worker.connect",
                Command::Categories(..) => "worker.categories",
                Command::CategoryStep { .. } | Command::CategoryItems { .. } => "worker.catalog",
                Command::SeriesEntries(..) | Command::SeriesListPage { .. } => {
                    "worker.series_entries"
                }
                Command::Play(..) => "worker.play",
                Command::Capture { .. } => "worker.capture",
                Command::Details(..) | Command::DetailsReply(..) => "worker.details",
                Command::SeriesStep(..) | Command::SyncSeries(..) => "worker.series_sync",
                Command::SeriesDownload { .. } => "worker.series_download",
                Command::ReconcileFavorites { .. } => "worker.reconcile_favorites",
                Command::PortalFavorites { .. } => "worker.portal_favorites",
                Command::Finish(..) => "worker.finish",
                Command::Epg { .. } => "worker.epg",
                Command::ArchivePage { .. } => "worker.archive_guide",
                Command::ArchiveProbe { .. } => "worker.archive_probe",
                Command::Disconnect => "worker.disconnect",
                Command::Shutdown(..) => "worker.shutdown",
            });
            let event = match command {
                Command::Connect {
                    config,
                    account,
                    profile,
                } => {
                    let connection: Result<_, media_hub_providers::stalker::Error> = async {
                        let mut pending = Stalker::new(config)?;
                        tokio::time::timeout(UNIT_TIMEOUT, pending.authenticate())
                            .await
                            .map_err(|_| media_hub_providers::stalker::Error::Timeout)??;
                        Ok(pending)
                    }
                    .await;
                    match connection {
                        Ok(connected) => {
                            let endpoint = connected.endpoint().to_string();
                            portal = Some(connected);
                            active_account = Some(account.clone());
                            Event::Connected {
                                account,
                                profile,
                                endpoint,
                            }
                        }
                        Err(error) => {
                            portal = None;
                            active_account = None;
                            Event::ConnectFailed(error.to_string())
                        }
                    }
                }
                Command::Categories(account, kind, reply) => {
                    respond_unit(reply, async {
                        if active_account.as_deref() != Some(&account) {
                            return Err("Connect first".into());
                        }
                        let portal = portal.as_mut().ok_or("Connect first")?;
                        let categories = portal
                            .categories(kind)
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(categories
                            .iter()
                            .filter_map(|category| {
                                let id = field(category, &["id", "category_id"])?;
                                // The portal wildcard loads the entire section on the server.
                                if id == "*" {
                                    return None;
                                }
                                let name = field(category, &["title", "name", "category_name"])
                                    .unwrap_or_else(|| id.clone());
                                Some((id, name))
                            })
                            .collect())
                    })
                    .await;
                    continue;
                }
                Command::CategoryStep {
                    account,
                    kind,
                    id,
                    refresh_live,
                    mut pages,
                    reply,
                } => {
                    respond_unit(reply, async {
                        let portal = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                            .ok_or("Connect to this catalog's portal first")?;
                        if refresh_live {
                            portal.refresh_live_catalog().await;
                        }
                        Ok(
                            match portal
                                .catalog_step(kind, &id, &mut pages)
                                .await
                                .map_err(|e| e.to_string())?
                            {
                                Some(rows) => Ok(rows
                                    .into_iter()
                                    .filter_map(|row| catalog_item(row, kind))
                                    .collect()),
                                None => {
                                    let rows = pages
                                        .last_catalog_rows(kind)
                                        .into_iter()
                                        .filter_map(|row| catalog_item(row, kind))
                                        .collect();
                                    Err((pages, rows))
                                }
                            },
                        )
                    })
                    .await;
                    continue;
                }
                Command::CategoryItems {
                    account,
                    kind,
                    id,
                    refresh_live,
                    reply,
                } => {
                    respond(reply, async {
                        if active_account.as_deref() != Some(&account) {
                            return Err("Connect to this catalog's portal first".into());
                        }
                        let portal = portal.as_mut().ok_or("Connect first")?;
                        if refresh_live {
                            portal.refresh_live_catalog().await;
                        }
                        category_items(portal, kind, &id).await
                    })
                    .await;
                    continue;
                }
                Command::SeriesListPage {
                    profile,
                    movie,
                    season,
                    mut pages,
                    tail_probe,
                    reply,
                } => {
                    respond_unit(reply, async {
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let account = store.run(move |db| db.profile_account(profile)).await?;
                        let portal = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                            .ok_or("Connect to this series' portal first")?;
                        let Some(entries) = pages
                            .advance(portal, &movie, season.as_deref())
                            .await
                            .map_err(|error| error.to_string())?
                        else {
                            let mut changed = false;
                            if let Some((offset, entries)) = pages.observed_page() {
                                let to_nodes = |entries: &[SeriesEntry]| {
                                    entries
                                        .iter()
                                        .map(|e| media_hub_library::SeriesNode {
                                            id: e.id.clone(),
                                            title: e.title.clone(),
                                            number: e.number.clone(),
                                        })
                                        .collect::<Vec<_>>()
                                };
                                let nodes = to_nodes(entries);
                                let head = if tail_probe {
                                    pages.probe_head().map(to_nodes)
                                } else {
                                    None
                                };
                                let (matched, inserted) = store
                                    .run(move |db| {
                                        if let (Some(season), Some(head)) =
                                            (season.as_deref(), head.as_ref())
                                        {
                                            if db
                                                .series_page_matches(
                                                    &account, &movie, season, 0, head,
                                                )
                                                .map_err(|e| e.to_string())?
                                                && db
                                                    .series_page_matches(
                                                        &account, &movie, season, offset, &nodes,
                                                    )
                                                    .map_err(|e| e.to_string())?
                                            {
                                                db.record_watch_probe(&account, &movie, season)
                                                    .map_err(|e| e.to_string())?;
                                                return Ok::<_, String>((true, 0));
                                            }
                                        }
                                        let inserted = db
                                            .merge_series_page(
                                                &account,
                                                &movie,
                                                season.as_deref(),
                                                offset,
                                                &nodes,
                                            )
                                            .map_err(|e| e.to_string())?;
                                        Ok((false, inserted))
                                    })
                                    .await?;
                                if matched {
                                    return Ok((Ok(0), false));
                                }
                                changed = inserted > 0;
                            }
                            return Ok((Err(pages), changed));
                        };
                        let count = entries.len();
                        series::cache_list(store, account, movie, season, &entries).await?;
                        Ok((Ok(count), true))
                    })
                    .await;
                    continue;
                }
                Command::SeriesEntries(profile, movie, season, reply) => {
                    respond(reply, async {
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let account = store.run(move |db| db.profile_account(profile)).await?;
                        let error = if let Some(portal) = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                        {
                            match portal.series_entries(&movie, season.as_deref()).await {
                                Ok(entries) => {
                                    series::cache_list(store, account, movie, season, &entries)
                                        .await?;
                                    return Ok(entries);
                                }
                                Err(error) => error.to_string(),
                            }
                        } else {
                            "Connect first".into()
                        };
                        if let Some(nodes) = store
                            .run(move |db| {
                                db.cached_series_nodes(&account, &movie, season.as_deref())
                            })
                            .await?
                        {
                            return Ok(nodes
                                .into_iter()
                                .map(|n| SeriesEntry {
                                    id: n.id,
                                    title: n.title,
                                    number: n.number,
                                })
                                .collect());
                        }
                        Err(error)
                    })
                    .await;
                    continue;
                }
                Command::SyncSeries(profile, movie, reply) => {
                    respond(reply, async {
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let account = store.run(move |db| db.profile_account(profile)).await?;
                        let portal = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                            .ok_or("Connect to this series' portal first")?;
                        let mut sync = SeriesSync::default();
                        loop {
                            if let Some(count) = sync
                                .advance(store, portal, account.clone(), movie.clone())
                                .await?
                            {
                                return Ok(count);
                            }
                        }
                    })
                    .await;
                    continue;
                }
                Command::SeriesStep(profile, movie, mut sync, reply) => {
                    respond_unit(reply, async {
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let account = store.run(move |db| db.profile_account(profile)).await?;
                        let portal = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                            .ok_or("Connect to this series' portal first")?;
                        Ok(match sync.advance(store, portal, account, movie).await? {
                            Some(count) => Ok(count),
                            None => Err(sync),
                        })
                    })
                    .await;
                    continue;
                }
                Command::SeriesDownload {
                    account,
                    movie,
                    title,
                    season,
                    reply,
                } => {
                    respond(reply, async {
                        if active_account.as_deref() != Some(&account) {
                            return Err("Connect to this series' portal first".into());
                        }
                        let portal = portal.as_mut().ok_or("Connect first")?;
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let seasons = match season {
                            Some(season) => vec![season],
                            None => portal
                                .series_entries(&movie, None)
                                .await
                                .map_err(|error| error.to_string())?
                                .into_iter()
                                .map(|season| (season.id, season.title))
                                .collect(),
                        };
                        let mut episodes = Vec::new();
                        for (season, season_title) in seasons {
                            let entries = portal
                                .series_entries(&movie, Some(&season))
                                .await
                                .map_err(|error| error.to_string())?;
                            for entry in entries {
                                episodes.push((
                                    media_hub_library::TransferTarget::Episode {
                                        movie: movie.clone(),
                                        season: season.clone(),
                                        episode: entry.id,
                                        number: entry.number,
                                    },
                                    format!("{title} · {season_title} · {}", entry.title),
                                ));
                            }
                        }
                        if episodes.is_empty() {
                            return Err("The portal returned no episodes to download.".into());
                        }
                        store
                            .run(move |db| db.enqueue_episode_batch(&account, &episodes))
                            .await
                    })
                    .await;
                    continue;
                }
                Command::ReconcileFavorites {
                    account,
                    default_profile,
                    kind,
                    mut work,
                    reply,
                } => {
                    respond_unit(reply, async {
                        let portal = portal
                            .as_mut()
                            .filter(|_| active_account.as_deref() == Some(&account))
                            .ok_or("Connect to this catalog's portal first")?;
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        Ok(
                            match work
                                .advance(portal, store, account, kind, default_profile)
                                .await?
                            {
                                Some(done) => Ok(done),
                                None => Err(work),
                            },
                        )
                    })
                    .await;
                    continue;
                }
                Command::PortalFavorites {
                    account,
                    kind,
                    toggle,
                    reply,
                } => {
                    if !reply.is_closed() {
                        let result = async {
                            if active_account.as_deref() != Some(&account) {
                                return Err("Connect to this catalog's portal first".into());
                            }
                            let portal = portal.as_mut().ok_or("Connect first")?;
                            let store = store.as_ref().ok_or("Library unavailable")?;
                            let (ids, entries) = if let Some(id) = toggle {
                                let ids = portal
                                    .toggle_favorite(kind, &id)
                                    .await
                                    .map_err(|error| error.to_string())?;
                                (ids, Vec::new())
                            } else {
                                let (ids, rows) = portal
                                    .favorite_catalog(kind)
                                    .await
                                    .map_err(|error| error.to_string())?;
                                let entries = rows
                                    .into_iter()
                                    .filter_map(|(kind, row)| {
                                        let key = if kind == Kind::Live {
                                            "tv_genre_id"
                                        } else {
                                            "category_id"
                                        };
                                        let categories = field(&row, &[key]).unwrap_or_default();
                                        let categories = categories
                                            .split(',')
                                            .map(str::trim)
                                            .filter(|id| !matches!(*id, "" | "*" | "0"))
                                            .map(str::to_owned)
                                            .collect();
                                        Some((catalog_item(row, kind)?, categories))
                                    })
                                    .collect();
                                (ids, entries)
                            };
                            let ids: Vec<_> = ids.into_iter().collect();
                            let count = ids.len();
                            store
                                .run(move |db| {
                                    db.cache_portal_favorites(
                                        &account,
                                        kind != Kind::Live,
                                        &ids,
                                        &entries,
                                    )
                                })
                                .await?;
                            Ok(count)
                        }
                        .await;
                        let _ = reply.send(result);
                    }
                    continue;
                }
                Command::Epg {
                    account,
                    channel,
                    force,
                    reply,
                } => {
                    respond_unit(reply, async {
                        let store = store.as_ref().ok_or("Library unavailable")?;
                        let (a, c) = (account.clone(), channel.clone());
                        let cached = store.run(move |db| db.guide(&a, &c)).await?;
                        let now = epg::unix_now();
                        if !force && cached.as_ref().is_some_and(|g| g.is_fresh(now)) {
                            return Ok(cached.unwrap());
                        }
                        if active_account.as_deref() != Some(&account) {
                            return cached
                                .map(|mut guide| {
                                    guide.refresh_error =
                                        Some("Connect to this channel's portal first".into());
                                    guide
                                })
                                .ok_or_else(|| "Connect to this channel's portal first".into());
                        }
                        let result = async {
                            let portal = portal.as_mut().ok_or("Connect first")?;
                            let raw = portal
                                .short_epg(&channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            let programs = epg::normalize(&raw)
                                .map_err(|_| "unexpected portal response: invalid guide")?;
                            let (a, c) = (account.clone(), channel.clone());
                            store
                                .run(move |db| db.replace_guide(&a, &c, now, &programs))
                                .await?;
                            store
                                .run(move |db| db.guide(&account, &channel))
                                .await?
                                .ok_or_else(|| "EPG cache unavailable".to_owned())
                        }
                        .await;
                        match result {
                            Ok(g) => Ok(g),
                            Err(e) => cached
                                .map(|mut g| {
                                    g.refresh_error = Some(e.clone());
                                    g
                                })
                                .ok_or(e),
                        }
                    })
                    .await;
                    continue;
                }
                Command::Play(profile, selection, archive, reply) => {
                    if reply.is_closed() {
                        continue;
                    }
                    let account = if let Some(store) = &store {
                        store.run(move |db| db.profile_account(profile)).await.ok()
                    } else {
                        active_account.clone()
                    };
                    let Some(owner) = portal
                        .as_mut()
                        .filter(|_| account.is_some() && account == active_account)
                    else {
                        let _ = reply.send(Err("Connect to this title's portal first".into()));
                        continue;
                    };
                    match resolve_playback(owner, &selection, archive.as_ref()).await {
                        Ok(link) => {
                            // Keep cleanup with the resolving portal if the caller stops
                            // after receiving the reply but before taking ownership.
                            let (accept, accepted) = oneshot::channel();
                            let session = PlaybackSession {
                                playback: link.clone(),
                                portal: owner.clone(),
                            };
                            if reply.send(Ok((session, accept))).is_err() || accepted.await.is_err()
                            {
                                finish_playback(Some(owner), &link, None).await;
                            } else if selection.entry.item.kind == "live" {
                                owner.remember_channel(&selection.entry.item.id).await;
                            }
                        }
                        Err(error) => {
                            let _ = reply.send(Err(error));
                        }
                    }
                    continue;
                }
                Command::ArchiveProbe {
                    profile,
                    channel,
                    date,
                    page,
                    reply,
                } => {
                    let account = if let Some(store) = &store {
                        store.run(move |db| db.profile_account(profile)).await.ok()
                    } else {
                        active_account.clone()
                    };
                    let result = match portal
                        .as_mut()
                        .filter(|_| account.is_some() && account == active_account)
                    {
                        Some(owner) => tokio::time::timeout(
                            UNIT_TIMEOUT,
                            owner.archive_probe(&channel, &date, page),
                        )
                        .await
                        .unwrap_or(Err(media_hub_providers::stalker::Error::Timeout))
                        .map_err(|e| e.to_string()),
                        None => Err("Connect to this channel's portal first".into()),
                    };
                    let _ = reply.send(result);
                    continue;
                }
                Command::ArchivePage {
                    profile,
                    channel,
                    date,
                    pages,
                    reply,
                } => {
                    let account = if let Some(store) = &store {
                        store.run(move |db| db.profile_account(profile)).await.ok()
                    } else {
                        active_account.clone()
                    };
                    let result = match portal
                        .as_mut()
                        .filter(|_| account.is_some() && account == active_account)
                    {
                        Some(owner) => tokio::time::timeout(
                            UNIT_TIMEOUT,
                            owner.archive_page(&channel, &date, pages),
                        )
                        .await
                        .unwrap_or(Err(media_hub_providers::stalker::Error::Timeout))
                        .map_err(|e| e.to_string()),
                        None => Err("Connect to this channel's portal first".into()),
                    };
                    let _ = reply.send(result);
                    continue;
                }
                Command::Capture {
                    account,
                    selection,
                    reply,
                } => {
                    match portal
                        .as_ref()
                        .filter(|_| active_account.as_ref() == Some(&account))
                    {
                        Some(portal) => {
                            captures.spawn(transfers::resolve_capture(
                                portal.clone(),
                                selection,
                                reply,
                            ));
                        }
                        None => {
                            let _ = reply.send(Err("Connect to this item's portal first.".into()));
                        }
                    }
                    continue;
                }
                Command::Finish(mut session, position) => {
                    finish_playback(Some(&mut session.portal), &session.playback, position).await;
                    continue;
                }
                Command::Disconnect => {
                    portal = None;
                    active_account = None;
                    continue;
                }
                Command::Shutdown(reply) => {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(4), async {
                        while captures.join_next().await.is_some() {}
                    })
                    .await;
                    let _ = reply.send(());
                    break;
                }
                Command::Details(profile, entry) => {
                    let account = if let Some(store) = &store {
                        store.run(move |db| db.profile_account(profile)).await.ok()
                    } else {
                        active_account.clone()
                    };
                    let owner = portal
                        .as_mut()
                        .filter(|_| account.is_some() && account == active_account);
                    details(owner, store.as_ref(), account.as_deref(), entry)
                        .await
                        .map_or_else(Event::Error, Event::Details)
                }
                Command::DetailsReply(profile, entry, reply) => {
                    respond_unit(reply, async {
                        let account = if let Some(store) = &store {
                            store.run(move |db| db.profile_account(profile)).await.ok()
                        } else {
                            active_account.clone()
                        };
                        let owner = portal
                            .as_mut()
                            .filter(|_| account.is_some() && account == active_account);
                        details(owner, store.as_ref(), account.as_deref(), entry).await
                    })
                    .await;
                    continue;
                }
            };
            if events.send(event).is_err() {
                break;
            }
        }
    });
}

// Bound work inside the worker so a caller timeout cannot leave an HTTP
// request occupying the sole provider session past the admission deadline.
const UNIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

async fn respond_unit<T>(reply: Reply<T>, request: impl Future<Output = Result<T, String>>) {
    respond(reply, async {
        tokio::time::timeout(UNIT_TIMEOUT, request)
            .await
            .map_err(|_| media_hub_providers::stalker::Error::Timeout.to_string())?
    })
    .await;
}

async fn respond<T>(mut reply: Reply<T>, request: impl Future<Output = Result<T, String>>) {
    let result = tokio::select! {
        biased;
        _ = reply.closed() => return,
        result = request => result,
    };
    let _ = reply.send(result);
}

async fn category_items(
    portal: &mut Stalker,
    kind: Kind,
    category: &str,
) -> Result<Vec<Item>, String> {
    let rows = portal
        .catalog_rows(kind, category)
        .await
        .map_err(|error| error.to_string())?;
    Ok(rows
        .into_iter()
        .filter_map(|row| catalog_item(row, kind))
        .collect())
}

pub fn catalog_item(row: Value, kind: Kind) -> Option<Item> {
    Some(Item {
        id: catalog_id(&row, kind)?,
        kind: kind_name(kind).into(),
        parent: None,
        title: field(&row, &["name", "title"])?,
        raw: row.to_string(),
        added: field(&row, &["added", "added_at"]).and_then(|value| value.parse().ok()),
    })
}

async fn resolve_playback(
    portal: &mut Stalker,
    selection: &Selection,
    archive: Option<&ArchiveProgram>,
) -> Result<Playback, String> {
    if let Some(episode) = &selection.episode {
        return portal
            .resolve_video(
                &episode.movie,
                Some(&episode.season),
                Some(&episode.id),
                episode.number.as_deref(),
            )
            .await
            .map_err(|error| error.to_string());
    }

    let item = &selection.entry.item;
    let raw: Value = serde_json::from_str(&item.raw).map_err(|_| "Invalid item")?;
    let cmd = raw["cmd"].as_str().filter(|cmd| !cmd.trim().is_empty());
    match item.kind.as_str() {
        "catchup" => {
            let date = raw["date"].as_str().ok_or("Missing archive date")?;
            let program = raw["program"].as_str().ok_or("Missing archive program")?;
            match archive {
                Some(listed) if listed.id == program => portal.resolve_listed_archive(listed).await,
                Some(_) => return Err("Archive programme does not match the selection".into()),
                None => portal.resolve_archive(&item.id, date, program).await,
            }
        }
        "live" => {
            portal
                .create_link(Kind::Live, cmd.ok_or("Missing channel command")?, "")
                .await
        }
        "movie" => {
            let movie = video_id(&raw);
            portal
                .resolve_video_with_command(
                    movie.as_deref().unwrap_or(&item.id),
                    None,
                    None,
                    None,
                    cmd,
                )
                .await
        }
        _ => return Err("Select a channel, movie, or episode.".into()),
    }
    .map_err(|error| error.to_string())
}

async fn finish_playback(portal: Option<&mut Stalker>, link: &Playback, position: Option<u64>) {
    if let Some(portal) = portal {
        if let Err(error) = portal.finish_playback(link, position).await {
            let _ = error; // Avoid logging signed stream URLs.
        }
    }
}

/// Returns `Some(true)` when catalog metadata should be cached as the fallback,
/// `Some(false)` when catalog metadata should be returned without caching, or
/// `None` when the upstream failure should be surfaced.
fn details_fallback(error: &media_hub_providers::stalker::Error) -> Option<bool> {
    use media_hub_providers::stalker::Error;
    match error {
        Error::Response("movie details unavailable") => Some(true),
        Error::Http(status) if status.is_client_error() || status.as_u16() == 501 => Some(true),
        Error::Response(_) => Some(false),
        _ => None,
    }
}

async fn details(
    portal: Option<&mut Stalker>,
    store: Option<&Store>,
    account: Option<&str>,
    entry: Entry,
) -> Result<String, String> {
    let raw: Value = serde_json::from_str(&entry.item.raw).map_err(|_| "Invalid item")?;
    let cached = if let (Some(store), Some(account)) = (store, account) {
        let (a, k, id) = (
            account.to_owned(),
            entry.item.kind.clone(),
            entry.item.id.clone(),
        );
        store
            .run(move |db| db.cached_metadata(&a, &k, &id))
            .await?
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|value| value.as_object().is_some_and(|fields| !fields.is_empty()))
    } else {
        None
    };
    let mut cache_result = true;
    let data = if entry.item.kind == "movie" || entry.item.kind == "series" {
        let id = video_id(&raw).unwrap_or_else(|| entry.item.id.clone());
        match portal {
            Some(portal) => match portal.movie_details(&id).await {
                Ok(value) => value,
                Err(error) => match (cached, details_fallback(&error)) {
                    (Some(value), _) => return Ok(format_details(&value)),
                    (None, Some(should_cache)) => {
                        cache_result = should_cache;
                        raw
                    }
                    (None, None) => return Err(error.to_string()),
                },
            },
            None => cached.unwrap_or(raw),
        }
    } else {
        raw
    };
    if cache_result {
        if let (Some(store), Some(account)) = (store, account) {
            let (a, k, id, payload) = (
                account.to_owned(),
                entry.item.kind.clone(),
                entry.item.id.clone(),
                data.to_string(),
            );
            store
                .run(move |db| db.cache_metadata(&a, &k, &id, &payload))
                .await?;
        }
    }
    Ok(format_details(&data))
}

/// Format the same metadata for cached and provider-backed details.
pub fn format_details(data: &Value) -> String {
    [
        "name",
        "title",
        "description",
        "plot",
        "year",
        "director",
        "actors",
    ]
    .iter()
    .filter_map(|key| field(data, &[*key]).map(|value| format!("{key}: {value}")))
    .collect::<Vec<_>>()
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn disconnected_worker_rejects_catalog_requests() {
        let (tx, rx) = mpsc::unbounded_channel();
        let (events, _) = mpsc::unbounded_channel();
        let handle = std::thread::spawn(move || worker(rx, events));
        let (reply, result) = oneshot::channel();
        assert!(tx
            .send(Command::Categories("account".into(), Kind::Live, reply))
            .is_ok());
        assert_eq!(result.await.unwrap().unwrap_err(), "Connect first");
        drop(tx);
        handle.join().unwrap();
    }
    #[tokio::test]
    async fn disconnected_epg_returns_stale_cached_guide() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let fetched = epg::unix_now() - 600;
        store
            .run(move |db| {
                db.replace_guide(
                    "account",
                    "channel",
                    fetched,
                    &[media_hub_library::Program {
                        start: fetched,
                        end: fetched + 1_800,
                        title: "Cached program".into(),
                        description: "Offline schedule".into(),
                    }],
                )
            })
            .await
            .unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (events, _) = mpsc::unbounded_channel();
        let handle = std::thread::spawn(move || worker_with_store(Some(store), rx, events));
        let (reply, result) = oneshot::channel();
        tx.send(Command::Epg {
            account: "account".into(),
            channel: "channel".into(),
            force: false,
            reply,
        })
        .unwrap();
        let guide = result.await.unwrap().unwrap();
        assert!(guide.refresh_error.is_some());
        assert_eq!(guide.programs[0].title, "Cached program");
        drop(tx);
        handle.join().unwrap();
    }
    #[tokio::test]
    async fn store_serializes_jobs() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let p = store
            .run(|db| db.profile("account", "profile"))
            .await
            .unwrap();
        assert_eq!(
            p,
            store
                .run(|db| db.profile("account", "profile"))
                .await
                .unwrap()
        );
        store.flush();
    }

    #[tokio::test]
    async fn disconnected_series_reads_only_the_requested_profiles_cache() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let (first, second) = store
            .run(|db| {
                let first = db
                    .profile("first", "Default")
                    .map_err(|error| error.to_string())?;
                let second = db
                    .profile("second", "Default")
                    .map_err(|error| error.to_string())?;
                db.cache_series_nodes(
                    "first",
                    "show",
                    None,
                    &[media_hub_library::SeriesNode {
                        id: "season".into(),
                        title: "Season 1".into(),
                        number: Some("1".into()),
                    }],
                )
                .map_err(|error| error.to_string())?;
                Ok::<_, String>((first, second))
            })
            .await
            .unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (events, _) = mpsc::unbounded_channel();
        let handle = std::thread::spawn(move || worker_with_store(Some(store), rx, events));
        let (reply, result) = oneshot::channel();
        assert!(tx
            .send(Command::SeriesEntries(first, "show".into(), None, reply))
            .is_ok());
        assert_eq!(result.await.unwrap().unwrap()[0].id, "season");
        let (reply, result) = oneshot::channel();
        assert!(tx
            .send(Command::SeriesEntries(second, "show".into(), None, reply))
            .is_ok());
        assert_eq!(
            result.await.unwrap().err().as_deref(),
            Some("Connect first")
        );
        drop(tx);
        handle.join().unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SyncProgress {
    pub processed: usize,
    pub total: usize,
    pub failed: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct SyncReport {
    pub complete: u64,
    pub total: u64,
    pub failed: usize,
}

/// Dropping the future cancels outstanding requests; completed categories remain committed.
pub async fn sync_catalog(
    store: &Store,
    portal: &PortalSender,
    account: &str,
    profile: i64,
    kind: Kind,
    force: bool,
    progress: impl FnMut(SyncProgress),
) -> Result<SyncReport, String> {
    sync_catalog_while(
        store,
        portal,
        account,
        profile,
        kind,
        force,
        || true,
        progress,
    )
    .await
}

/// Refresh the same account's visible categories until the caller changes scope.
/// Already committed categories remain available. An in-flight provider request
/// may finish, but no additional requests are issued after cancellation is seen.
pub async fn sync_catalog_while(
    store: &Store,
    portal: &PortalSender,
    account: &str,
    profile: i64,
    kind: Kind,
    force: bool,
    mut keep_going: impl FnMut() -> bool,
    mut progress: impl FnMut(SyncProgress),
) -> Result<SyncReport, String> {
    if !keep_going() {
        return Err("Catalog synchronization cancelled".into());
    }
    let ids = store
        .run(move |db| db.visible_categories(profile, kind_name(kind)))
        .await?;
    let total = ids.len();
    let mut failed = 0;
    for (index, id) in ids.into_iter().enumerate() {
        if !keep_going() {
            return Err("Catalog synchronization cancelled".into());
        }
        let (a, c) = (account.to_owned(), id.clone());
        if force
            || !store
                .run(move |db| db.category_synced(&a, kind_name(kind), &c))
                .await?
        {
            if !keep_going() {
                return Err("Catalog synchronization cancelled".into());
            }
            let (reply, response) = oneshot::channel();
            portal
                .send(Command::CategoryItems {
                    account: account.into(),
                    kind,
                    id: id.clone(),
                    refresh_live: force && index == 0 && kind == Kind::Live,
                    reply,
                })
                .map_err(|_| "Portal worker unavailable")?;
            let result = response.await.map_err(|_| "Portal worker unavailable")?;
            if !keep_going() {
                return Err("Catalog synchronization cancelled".into());
            }
            match result {
                Ok(items) => {
                    let a = account.to_owned();
                    store
                        .run(move |db| db.merge_category(&a, kind_name(kind), &id, &items, true))
                        .await?;
                }
                Err(_) => failed += 1,
            }
        }
        progress(SyncProgress {
            processed: index + 1,
            total,
            failed,
        });
    }
    let (total, complete) = store
        .run(move |db| db.catalog_coverage(profile, kind_name(kind)))
        .await?;
    Ok(SyncReport {
        complete,
        total,
        failed,
    })
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[tokio::test]
    async fn cancelled_sync_does_not_request_the_next_category() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let profile = store
            .run(|db| {
                let profile = db
                    .profile("account", "profile")
                    .map_err(|e| e.to_string())?;
                db.category("account", "live", "first", "First")
                    .map_err(|e| e.to_string())?;
                db.category("account", "live", "second", "Second")
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(profile)
            })
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mock = tokio::spawn(async move {
            match rx.recv().await.unwrap() {
                Command::CategoryItems { account, reply, .. } => {
                    assert_eq!(account, "account");
                    assert!(reply.send(Ok(Vec::new())).is_ok());
                }
                _ => panic!("unexpected command"),
            }
            rx
        });
        let keep_going = std::cell::Cell::new(true);
        let result = sync_catalog_while(
            &store,
            &tx,
            "account",
            profile,
            Kind::Live,
            true,
            || keep_going.get(),
            |_| keep_going.set(false),
        )
        .await;
        assert!(matches!(result, Err(ref error) if error == "Catalog synchronization cancelled"));
        let mut rx = mock.await.unwrap();
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        let (total, complete) = store
            .run(move |db| db.catalog_coverage(profile, "live"))
            .await
            .unwrap();
        assert_eq!((total, complete), (2, 1));
    }
    #[tokio::test]
    async fn sync_skips_exclusions_and_preserves_failed_refresh() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let profile = store
            .run(|db| {
                let p = db.profile("a", "p").map_err(|e| e.to_string())?;
                for c in ["good", "bad", "hidden"] {
                    db.category("a", "live", c, c).map_err(|e| e.to_string())?;
                }
                db.exclude(p, "live", "hidden", true)
                    .map_err(|e| e.to_string())?;
                db.merge_category(
                    "a",
                    "live",
                    "bad",
                    &[Item {
                        id: "old".into(),
                        kind: "live".into(),
                        parent: None,
                        title: "Old".into(),
                        raw: "{}".into(),
                        added: None,
                    }],
                    true,
                )
                .map_err(|e| e.to_string())?;
                Ok::<_, String>(p)
            })
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mock = tokio::spawn(async move {
            for expected in ["bad", "good"] {
                match rx.recv().await.unwrap() {
                    Command::CategoryItems {
                        account,
                        id,
                        refresh_live,
                        reply,
                        ..
                    } => {
                        assert_eq!(account, "a");
                        assert_eq!(id, expected);
                        assert_eq!(refresh_live, expected == "bad");
                        let result = if id == "bad" {
                            Err("mock failure".into())
                        } else {
                            Ok(vec![Item {
                                id: "new".into(),
                                kind: "live".into(),
                                parent: None,
                                title: "New".into(),
                                raw: "{}".into(),
                                added: None,
                            }])
                        };
                        assert!(reply.send(result).is_ok());
                    }
                    _ => panic!("unexpected command"),
                }
            }
        });
        let report = sync_catalog(&store, &tx, "a", profile, Kind::Live, true, |_| {})
            .await
            .unwrap();
        mock.await.unwrap();
        assert_eq!((report.total, report.complete, report.failed), (2, 2, 1));
        let ids = store
            .run(move |db| {
                db.query(
                    profile,
                    "live",
                    None,
                    "",
                    media_hub_library::Sort::Name,
                    20,
                    0,
                )
            })
            .await
            .unwrap();
        assert_eq!(ids.len(), 2);
    }
    #[tokio::test]
    async fn cancel_drops_pending_portal_reply() {
        let store = Store::new(media_hub_library::Library::memory().unwrap());
        let profile = store
            .run(|db| {
                let p = db.profile("a", "p").map_err(|e| e.to_string())?;
                db.category("a", "live", "c", "c")
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(p)
            })
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut future = Box::pin(sync_catalog(
            &store,
            &tx,
            "a",
            profile,
            Kind::Live,
            false,
            |_| {},
        ));
        let command = tokio::select! {c=rx.recv()=>c.unwrap(),_= &mut future=>panic!("sync unexpectedly completed")};
        drop(future);
        match command {
            Command::CategoryItems { reply, .. } => assert!(reply.is_closed()),
            _ => panic!("unexpected command"),
        }
    }
}

impl From<media_hub_library::PersonalItem> for Selection {
    fn from(item: media_hub_library::PersonalItem) -> Self {
        Self {
            entry: item.entry,
            episode: item.episode.map(|(movie, season, id, number)| Episode {
                movie,
                season,
                id,
                number,
            }),
        }
    }
}
