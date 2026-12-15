use crate::{Command, PortalSender, Store};
use gst::prelude::*;
use gtk::glib;
use media_hub_core::playback::{
    validate_rate, Aspect, FailureKind, PlaybackEngine, PlaybackFailure, PlaybackPhase,
    PlaybackPreferences, PlaybackStatus, Track, TrackKind,
};
use media_hub_core::PlaybackSession;
use media_hub_providers::stalker::MEDIA_USER_AGENT;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

pub use media_hub_core::{Episode, Selection};
type Started = Box<dyn Fn(i64, &Selection)>;

#[derive(Clone)]
struct Request {
    profile: i64,
    selection: Selection,
    local: Option<PathBuf>,
}

enum Source {
    Portal(PlaybackSession),
    Local(url::Url),
}

impl Source {
    fn uri(&self) -> &str {
        match self {
            Self::Portal(link) => link.playback().url.as_str(),
            Self::Local(uri) => uri.as_str(),
        }
    }
}

struct Session {
    profile: i64,
    selection: Selection,
    source: Source,
    history_id: std::sync::Arc<std::sync::atomic::AtomicI64>,
    played: Duration,
    playing_since: Option<Instant>,
    retried: bool,
    resume: Option<gst::ClockTime>,
    restoring_position: bool,
    audio_preference_pending: bool,
    subtitle_preference_pending: bool,
}

pub struct Player {
    pipeline: RefCell<Option<gst::Element>>,
    picture: gtk::Picture,
    info: gtk::Label,
    portal: PortalSender,
    store: Store,
    active: RefCell<Option<Session>>,
    pending: RefCell<Option<glib::JoinHandle<()>>>,
    paused: Cell<bool>,
    volume: Cell<f64>,
    muted: Cell<bool>,
    rate: Cell<f64>,
    autoplay: Cell<bool>,
    generation: Cell<u64>,
    phase: RefCell<PlaybackPhase>,
    failure: RefCell<Option<PlaybackFailure>>,
    last: RefCell<Option<Request>>,
    preferences: RefCell<PlaybackPreferences>,
    preference_profile: Cell<Option<i64>>,
    last_activity: Cell<Instant>,
    buffering: Cell<bool>,
    bus: RefCell<Option<gst::bus::BusWatchGuard>>,
    timer: RefCell<Option<glib::SourceId>>,
    on_started: RefCell<Option<Started>>,
}

impl Player {
    pub fn new(
        picture: &gtk::Picture,
        info: &gtk::Label,
        portal: PortalSender,
        store: Store,
    ) -> Option<Rc<Self>> {
        let factory = playback_factory();
        if gst::ElementFactory::find(factory).is_none() {
            info.set_text("GStreamer playback plugin is missing.");
            return None;
        }
        if gst::ElementFactory::find("gtk4paintablesink").is_none() {
            info.set_text("Install the GStreamer gtk4paintablesink plugin.");
            return None;
        }

        let player = Rc::new(Self {
            pipeline: RefCell::default(),
            picture: picture.clone(),
            info: info.clone(),
            portal,
            store,
            active: RefCell::default(),
            pending: RefCell::default(),
            paused: Cell::default(),
            volume: Cell::new(1.0),
            muted: Cell::new(false),
            rate: Cell::new(1.0),
            autoplay: Cell::new(false),
            generation: Cell::new(0),
            phase: RefCell::new(PlaybackPhase::Idle),
            failure: RefCell::default(),
            last: RefCell::default(),
            preferences: RefCell::default(),
            preference_profile: Cell::new(None),
            last_activity: Cell::new(Instant::now()),
            buffering: Cell::default(),
            bus: RefCell::default(),
            timer: RefCell::default(),
            on_started: RefCell::default(),
        });
        let weak = Rc::downgrade(&player);
        player.timer.replace(Some(glib::timeout_add_local(
            Duration::from_secs(10),
            move || {
                if let Some(player) = weak.upgrade() {
                    player.checkpoint(false, false);
                    if !player.paused.get()
                        && matches!(
                            player.phase(),
                            PlaybackPhase::Opening | PlaybackPhase::Buffering
                        )
                        && player.last_activity.get().elapsed() > Duration::from_secs(40)
                    {
                        if let Some(task) = player.pending.take() {
                            task.abort();
                            player.report_failure(
                                FailureKind::Source,
                                "The stream request timed out.",
                            );
                        } else {
                            player.failed(
                                FailureKind::Network,
                                "Playback startup or buffering timed out.",
                            );
                        }
                    }
                }
                glib::ControlFlow::Continue
            },
        )));
        Some(player)
    }

    pub fn play(self: &Rc<Self>, profile: i64, selection: Selection) {
        self.stop();
        self.resolve(
            Request {
                profile,
                selection,
                local: None,
            },
            false,
        );
    }

    pub fn play_local(self: &Rc<Self>, profile: i64, selection: Selection, path: PathBuf) {
        self.stop();
        self.resolve(
            Request {
                profile,
                selection,
                local: Some(path),
            },
            false,
        );
    }

    pub fn connect_started(&self, callback: impl Fn(i64, &Selection) + 'static) {
        self.on_started.replace(Some(Box::new(callback)));
    }

    fn resolve(self: &Rc<Self>, request: Request, retried: bool) {
        self.last.replace(Some(request.clone()));
        let Request {
            profile,
            mut selection,
            local,
        } = request;
        self.phase.replace(PlaybackPhase::Opening);
        self.failure.take();
        self.last_activity.set(Instant::now());
        let title = &selection.entry.item.title;
        if retried {
            self.info.set_text(&format!("Reconnecting to {title}…"));
        } else {
            self.info.set_text(&format!("Opening {title}…"));
        }
        let weak = Rc::downgrade(self);
        let store = self.store.clone();
        let portal = self.portal.clone();
        let task = glib::MainContext::default().spawn_local(async move {
            let preferences = media_hub_core::playback::preferences(&store, profile)
                .await
                .unwrap_or_default();
            if !selection.is_live() {
                let id = selection.entry.item.id.clone();
                let kind = selection.entry.item.kind.clone();
                if let Ok(Some((position, watched))) = store
                    .run(move |db| db.watch_state(profile, &kind, &id))
                    .await
                {
                    selection.entry.position = position;
                    selection.entry.watched = watched;
                }
            }

            let result = if let Some(path) = local {
                url::Url::from_file_path(path)
                    .map(Source::Local)
                    .map_err(|_| "Could not open the saved media file.")
            } else {
                let (reply, response) = oneshot::channel();
                if portal.send(Command::Play(profile, selection.clone(), None, reply)).is_ok() {
                    match response.await {
                        Ok(Ok((link, accept))) => accept
                            .send(())
                            .map(|()| Source::Portal(link))
                            .map_err(|_| "The portal worker is unavailable."),
                        _ => Err("Could not resolve the stream."),
                    }
                } else {
                    Err("The portal worker is unavailable.")
                }
            };
            let Some(player) = weak.upgrade() else {
                if let Ok(Source::Portal(link)) = result {
                    let _ = portal.send(Command::Finish(link, None));
                }
                return;
            };
            player.pending.take();
            if !player.has_preferences(profile) {
                player.apply_preferences(profile, preferences);
            }
            match result {
                Ok(source) => player.start(profile, selection, source, retried),
                Err(error) => player.report_failure(FailureKind::Source, error),
            }
        });
        self.pending.replace(Some(task));
    }

    fn create_pipeline(self: &Rc<Self>, user_agent: String) -> Result<gst::Element, String> {
        let pipeline = gst::ElementFactory::make(playback_factory())
            .build()
            .map_err(|_| "Could not create GStreamer player.")?;
        let sink = gst::ElementFactory::make("gtk4paintablesink")
            .build()
            .map_err(|_| "Could not create video sink.")?;
        pipeline.set_property("video-sink", &sink);
        if let Some(audio) = wslg_audio_fallback() {
            pipeline.set_property("audio-sink", &audio);
        }
        pipeline
            .downcast_ref::<gst::Bin>()
            .ok_or("Invalid playback element")?
            .connect_deep_element_added(move |_, _, element| configure_http(element, &user_agent));
        let weak = Rc::downgrade(self);
        let guard = pipeline
            .bus()
            .ok_or("Missing playback bus")?
            .add_watch_local(move |_, message| {
                if let Some(player) = weak.upgrade() {
                    player.on_message(message);
                }
                glib::ControlFlow::Continue
            })
            .map_err(|_| "Could not watch playback bus")?;
        self.bus.replace(Some(guard));
        self.picture
            .set_paintable(Some(&sink.property::<gtk::gdk::Paintable>("paintable")));
        Ok(pipeline)
    }

    fn start(self: &Rc<Self>, profile: i64, selection: Selection, source: Source, retried: bool) {
        self.buffering.set(false);
        self.paused.set(false);
        let user_agent = match &source {
            Source::Portal(link) => link.playback().media_user_agent.clone(),
            Source::Local(_) => MEDIA_USER_AGENT.into(),
        };
        let pipeline = match self.create_pipeline(user_agent) {
            Ok(pipeline) => pipeline,
            Err(error) => {
                self.report_failure(FailureKind::Engine, &error);
                if let Source::Portal(link) = source {
                    let _ = self.portal.send(Command::Finish(link, None));
                }
                return;
            }
        };
        pipeline.set_property("uri", source.uri());
        let remote = matches!(source, Source::Portal(_));
        pipeline.set_property("volume", self.volume.get());
        pipeline.set_property("mute", self.muted.get());
        self.rate.set(1.0);
        self.pipeline.replace(Some(pipeline.clone()));
        let entry = &selection.entry;
        let resume = if !selection.is_live() && entry.position > 0 && !entry.watched {
            gst::ClockTime::try_from(Duration::from_secs(entry.position as u64)).ok()
        } else {
            None
        };
        self.info.set_text(&entry.item.title);
        let history_id = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
        // Allocate a session lazily on the GTK thread via the serialized DB worker.
        let history = history_id.clone();
        let store = self.store.clone();
        let (kind, id, title) = (
            entry.item.kind.clone(),
            entry.item.id.clone(),
            entry.item.title.clone(),
        );
        let _ = store.post(move |db| {
            if let Ok(id) = db.begin_session(profile, &kind, &id, &title) {
                history.store(id, std::sync::atomic::Ordering::Relaxed);
            }
        });
        self.last_activity.set(Instant::now());
        self.active.replace(Some(Session {
            profile,
            selection,
            source,
            history_id,
            played: Duration::ZERO,
            playing_since: None,
            retried,
            resume,
            restoring_position: false,
            audio_preference_pending: true,
            subtitle_preference_pending: true,
        }));
        self.apply_pending_languages();
        if pipeline.set_state(gst::State::Playing).is_err() {
            self.failed(FailureKind::Engine, "GStreamer could not start the stream.");
        } else if remote {
            if let (Some(callback), Some((profile, selection))) =
                (self.on_started.borrow().as_ref(), self.current())
            {
                callback(profile, &selection);
            }
        }
    }

    pub fn toggle_pause(&self) {
        if self.active.borrow().is_none() {
            return;
        }
        if let Err(error) = self.pause(!self.paused.get()) {
            self.info.set_text(&error);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.get()
    }

    fn update_state(&self) -> Result<(), String> {
        let state = if self.paused.get() || self.buffering.get() {
            gst::State::Paused
        } else {
            gst::State::Playing
        };
        let pipeline = self.pipeline.borrow().clone().ok_or("No active playback")?;
        pipeline
            .set_state(state)
            .map_err(|_| "Could not change playback state")?;
        Ok(())
    }

    fn on_message(self: &Rc<Self>, message: &gst::Message) {
        let Some(is_live) = self
            .active
            .borrow()
            .as_ref()
            .map(|session| session.selection.is_live())
        else {
            return;
        };
        let Some(pipeline) = self.pipeline.borrow().clone() else {
            return;
        };
        match message.view() {
            gst::MessageView::StateChanged(change)
                if message.src() == Some(pipeline.upcast_ref()) =>
            {
                if change.current() == gst::State::Playing {
                    self.phase.replace(PlaybackPhase::Playing);
                    self.last_activity.set(Instant::now());
                    self.apply_pending_languages();
                } else if self.paused.get() {
                    self.phase.replace(PlaybackPhase::Paused);
                }
                if let Some(session) = self.active.borrow_mut().as_mut() {
                    let now = Instant::now();
                    if let Some(start) = session.playing_since.take() {
                        session.played += now.duration_since(start);
                    }
                    if change.current() == gst::State::Playing {
                        session.playing_since = Some(now);
                    }
                }
            }
            gst::MessageView::Buffering(buffering) => {
                if buffering.buffering_stats().0 == gst::BufferingMode::Live {
                    return;
                }
                let buffering = buffering.percent() < 100;
                if self.buffering.replace(buffering) != buffering {
                    self.last_activity.set(Instant::now());
                    self.phase.replace(if self.paused.get() {
                        PlaybackPhase::Paused
                    } else {
                        PlaybackPhase::Buffering
                    });
                    if self.update_state().is_err() {
                        self.failed(FailureKind::Engine, "Could not change the buffering state.");
                    }
                }
            }
            gst::MessageView::AsyncDone(_) if message.src() == Some(pipeline.upcast_ref()) => {
                let resume = self.active.borrow_mut().as_mut().and_then(|session| {
                    session.restoring_position = false;
                    session.resume.take()
                });
                self.apply_pending_languages();
                if let Some(position) = resume {
                    if pipeline
                        .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, position)
                        .is_ok()
                    {
                        if let Some(session) = self.active.borrow_mut().as_mut() {
                            session.restoring_position = true;
                        }
                    } else {
                        self.info.set_text(
                            "Could not resume this stream. Playback started from the beginning.",
                        );
                    }
                }
            }
            gst::MessageView::Tag(_) => self.apply_pending_languages(),
            gst::MessageView::Eos(_) if is_live => {
                self.failed(FailureKind::Network, "The live stream ended.");
            }
            gst::MessageView::Eos(_) => {
                let next = self
                    .active
                    .borrow()
                    .as_ref()
                    .filter(|s| {
                        self.autoplay.get()
                            && s.selection.episode.is_some()
                            && matches!(s.source, Source::Portal(_))
                    })
                    .map(|s| (s.profile, s.selection.clone()));
                self.end(true);
                self.phase.replace(PlaybackPhase::Ended);
                self.info.set_text("Playback finished.");
                if let Some((profile, selection)) = next {
                    self.navigate_from(profile, selection, 1);
                }
            }
            gst::MessageView::Error(error) => {
                // GStreamer error strings can include the signed media URL.
                let error = error.error();
                let (kind, reason) = if let Some(kind) = error.kind::<gst::ResourceError>() {
                    let failure = match kind {
                        gst::ResourceError::OpenRead
                        | gst::ResourceError::Read
                        | gst::ResourceError::NotFound
                        | gst::ResourceError::NotAuthorized => FailureKind::Network,
                        _ => FailureKind::Engine,
                    };
                    (failure, format!("Stream resource error ({kind:?})."))
                } else if let Some(kind) = error.kind::<gst::StreamError>() {
                    (FailureKind::Decode, format!("Stream error ({kind:?})."))
                } else if let Some(kind) = error.kind::<gst::CoreError>() {
                    (FailureKind::Engine, format!("Player error ({kind:?})."))
                } else {
                    (
                        FailureKind::Engine,
                        "GStreamer could not play the stream.".into(),
                    )
                };
                self.failed(kind, &reason);
            }
            _ => {}
        }
    }

    fn failed(self: &Rc<Self>, kind: FailureKind, reason: &str) {
        self.generation.set(self.generation.get().wrapping_add(1));
        let retry = self.active.borrow().as_ref().is_some_and(|session| {
            kind == FailureKind::Network
                && !session.retried
                && matches!(session.source, Source::Portal(_))
        });
        self.end(false);
        let request = self.last.borrow().clone();
        if let Some(request) = request.filter(|_| retry) {
            self.resolve(request, true);
        } else {
            self.report_failure(kind, reason);
        }
    }

    pub fn current(&self) -> Option<(i64, Selection)> {
        self.active
            .borrow()
            .as_ref()
            .map(|s| (s.profile, s.selection.clone()))
    }
    pub fn preferences_snapshot(&self) -> PlaybackPreferences {
        self.preferences.borrow().clone()
    }
    pub fn has_preferences(&self, profile: i64) -> bool {
        self.preference_profile.get() == Some(profile)
    }
    pub fn set_autoplay(&self, value: bool) {
        self.autoplay.set(value);
        self.preferences.borrow_mut().autoplay = value;
        self.save_pref("autoplay", value.to_string());
    }
    fn report_failure(&self, kind: FailureKind, message: &str) {
        self.phase.replace(PlaybackPhase::Failed);
        self.failure.replace(Some(PlaybackFailure {
            kind,
            message: message.into(),
        }));
        self.info.set_text(message);
    }
    pub fn apply_preferences(&self, profile: i64, p: PlaybackPreferences) {
        self.preference_profile.set(Some(profile));
        self.volume.set(p.volume);
        self.muted.set(p.muted);
        self.autoplay.set(p.autoplay);
        self.update_aspect(p.aspect);
        if let Some(e) = self.pipeline.borrow().as_ref() {
            e.set_property("volume", p.volume);
            e.set_property("mute", p.muted);
        }
        self.preferences.replace(p);
    }
    fn update_aspect(&self, aspect: Aspect) {
        self.picture.set_content_fit(match aspect {
            Aspect::Fit => gtk::ContentFit::Contain,
            Aspect::Stretch => gtk::ContentFit::Fill,
            Aspect::Fill => gtk::ContentFit::Cover,
        });
    }
    fn save_pref(&self, key: &'static str, value: String) {
        if let Some(profile) = self.preference_profile.get() {
            let _ = self.store.post(move |db| {
                let _ = db.set_preference(profile, key, &value);
            });
        }
    }
    pub fn set_languages(&self, audio: String, subtitle: String) {
        self.preferences.borrow_mut().audio_language = audio.clone();
        self.preferences.borrow_mut().subtitle_language = subtitle.clone();
        self.save_pref("audio_language", audio);
        self.save_pref("subtitle_language", subtitle);
        if let Some(session) = self.active.borrow_mut().as_mut() {
            session.audio_preference_pending = true;
            session.subtitle_preference_pending = true;
        }
        self.apply_pending_languages();
    }
    fn apply_pending_languages(&self) {
        let Some((audio, subtitle)) = self.active.borrow().as_ref().map(|session| {
            (
                session.audio_preference_pending,
                session.subtitle_preference_pending,
            )
        }) else {
            return;
        };
        let prefs = self.preferences.borrow();
        for (kind, language, pending) in [
            (TrackKind::Audio, prefs.audio_language.trim(), audio),
            (
                TrackKind::Subtitle,
                prefs.subtitle_language.trim(),
                subtitle,
            ),
        ] {
            if !pending || language.is_empty() {
                continue;
            }
            if kind == TrackKind::Subtitle && language.eq_ignore_ascii_case("off") {
                let _ = self.select_track(kind, None);
            } else if let Some(track) = self
                .tracks(kind)
                .into_iter()
                .find(|t| t.label.eq_ignore_ascii_case(language))
            {
                let _ = self.select_track(kind, Some(track.index));
            }
        }
    }
    pub fn navigate(self: &Rc<Self>, direction: i32) {
        if let Some((profile, selection)) = self.navigation_selection() {
            self.navigate_from(profile, selection, direction);
        }
    }

    pub fn can_navigate(&self) -> bool {
        self.navigation_selection()
            .is_some_and(|(_, selection)| selection.is_live() || selection.episode.is_some())
    }

    fn navigation_selection(&self) -> Option<(i64, Selection)> {
        let last = self.last.borrow();
        let request = last.as_ref().filter(|request| request.local.is_none())?;
        self.current().or_else(|| {
            (self.phase() == PlaybackPhase::Ended)
                .then(|| (request.profile, request.selection.clone()))
        })
    }
    fn navigate_from(self: &Rc<Self>, profile: i64, selection: Selection, direction: i32) {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let weak = Rc::downgrade(self);
        let store = self.store.clone();
        glib::MainContext::default().spawn_local(async move {
            let result = store
                .run(move |db| {
                    db.adjacent_media(
                        profile,
                        &selection.entry.item.kind,
                        &selection.entry.item.id,
                        selection.episode.as_ref().map(|e| e.movie.as_str()),
                        direction,
                    )
                })
                .await;
            let Some(player) = weak.upgrade() else {
                return;
            };
            if player.generation.get() != generation {
                return;
            }
            match result {
                Ok(Some(next)) => player.play(profile, next.into()),
                Ok(None) => player
                    .info
                    .set_text("No adjacent visible channel or episode."),
                Err(e) => player.info.set_text(&e),
            }
        });
    }
    pub fn retry(self: &Rc<Self>) {
        let request = self.last.borrow().clone();
        if let Some(request) = request {
            self.stop();
            self.resolve(request, false);
        }
    }
    fn checkpoint(&self, finished: bool, end: bool) -> Option<u64> {
        let active = self.active.borrow();
        let session = active.as_ref()?;
        let pipeline = self.pipeline.borrow().clone()?;
        let position = if session.resume.is_some() || session.restoring_position {
            Some(session.selection.entry.position.max(0) as u64)
        } else {
            pipeline
                .query_position::<gst::ClockTime>()
                .map(|t| t.seconds())
        };
        let duration = pipeline
            .query_duration::<gst::ClockTime>()
            .map_or(0, |t| t.seconds());
        let played = session.played
            + session
                .playing_since
                .map_or(Duration::ZERO, |t| t.elapsed());
        {
            let history = session.history_id.clone();
            // Preserve a saved position if a resumed stream fails before seeking.
            let position = position.unwrap_or(session.selection.entry.position.max(0) as u64);
            let _ = self.store.post(move |db| {
                let history_id = history.load(std::sync::atomic::Ordering::Relaxed);
                if history_id == 0 {
                    return;
                }
                if let Err(error) = db.checkpoint_session(
                    history_id,
                    position as i64,
                    duration as i64,
                    played.as_secs() as i64,
                    finished,
                    end,
                ) {
                    eprintln!("Could not save playback history: {error}");
                }
            });
        }
        position
    }

    fn end(&self, finished: bool) {
        let position = self.checkpoint(finished, true);
        // Retire the bus before teardown: no old buffering/EOS messages may
        // change the state of a subsequent playback pipeline.
        self.bus.take();
        if let Some(pipeline) = self.pipeline.take() {
            if let Some(bus) = pipeline.bus() {
                bus.set_flushing(true);
            }
            let _ = pipeline.set_state(gst::State::Null);
        }
        self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        self.buffering.set(false);
        if let Some(Session {
            source: Source::Portal(link),
            ..
        }) = self.active.take()
        {
            let position = if finished { None } else { position };
            let _ = self.portal.send(Command::Finish(link, position));
        }
    }

    pub fn stop(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        let pending = self.pending.take();
        if self.phase() != PlaybackPhase::Idle {
            self.info.set_text("Playback stopped.");
        }
        if let Some(task) = pending {
            task.abort();
        }
        self.paused.set(false);
        self.end(false);
        self.last.take();
        self.failure.take();
        self.phase.replace(PlaybackPhase::Idle);
    }
}

impl PlaybackEngine for Player {
    fn phase(&self) -> PlaybackPhase {
        self.phase.borrow().clone()
    }
    fn failure(&self) -> Option<PlaybackFailure> {
        self.failure.borrow().clone()
    }
    fn aspect(&self, aspect: Aspect) -> Result<(), String> {
        self.update_aspect(aspect);
        self.preferences.borrow_mut().aspect = aspect;
        self.save_pref(
            "aspect",
            match aspect {
                Aspect::Fit => "fit",
                Aspect::Stretch => "stretch",
                Aspect::Fill => "fill",
            }
            .into(),
        );
        Ok(())
    }
    fn status(&self) -> PlaybackStatus {
        let mut status = PlaybackStatus {
            volume: self.volume.get(),
            muted: self.muted.get(),
            rate: self.rate.get(),
            buffering: self.buffering.get(),
            ..Default::default()
        };
        let Some(p) = self.pipeline.borrow().clone() else {
            return status;
        };
        status.position = p.query_position::<gst::ClockTime>().map(|v| v.seconds());
        status.duration = p.query_duration::<gst::ClockTime>().map(|v| v.seconds());
        let mut query = gst::query::Seeking::new(gst::Format::Time);
        if p.query(&mut query) {
            status.seekable = query.result().0;
        }
        status.playing = p.current_state() == gst::State::Playing;
        if let Some(bin) = p.downcast_ref::<gst::Bin>() {
            for element in bin.iterate_recurse().into_iter().filter_map(Result::ok) {
                if let Some(factory) = element.factory() {
                    let klass = factory.metadata("klass").unwrap_or("");
                    if klass.contains("Decoder") && klass.contains("Video") {
                        status.video_codec = Some(factory.name().to_string());
                    }
                    if klass.contains("Decoder") && klass.contains("Audio") {
                        status.audio_codec = Some(factory.name().to_string());
                    }
                }
                for pad in element.src_pads() {
                    if let Some(caps) = pad.current_caps() {
                        if let Some(st) = caps.structure(0) {
                            if st.name() == "video/x-raw" {
                                if let (Ok(w), Ok(h)) =
                                    (st.get::<i32>("width"), st.get::<i32>("height"))
                                {
                                    status.resolution = Some((w, h));
                                }
                            }
                        }
                    }
                }
            }
        }
        status
    }
    fn pause(&self, paused: bool) -> Result<(), String> {
        if self.active.borrow().is_none() {
            return Err("No active playback".into());
        }
        let previous = self.paused.replace(paused);
        if let Err(error) = self.update_state() {
            self.paused.set(previous);
            return Err(error);
        }
        if self.buffering.get() {
            self.phase.replace(if paused {
                PlaybackPhase::Paused
            } else {
                PlaybackPhase::Buffering
            });
        }
        Ok(())
    }
    fn seek(&self, seconds: u64) -> Result<(), String> {
        let status = self.status();
        if !status.seekable {
            return Err("Stream is not seekable".into());
        }
        let p = self.pipeline.borrow().clone().ok_or("No active playback")?;
        let target = status.duration.map_or(seconds, |d| seconds.min(d));
        let target = gst::ClockTime::try_from(Duration::from_secs(target))
            .map_err(|_| "Seek position is out of range")?;
        p.seek(
            self.rate.get(),
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            target,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )
        .map_err(|_| "Seek rejected".into())
    }
    fn rate(&self, rate: f64) -> Result<(), String> {
        let rate = validate_rate(rate)?;
        if self.current().is_some_and(|(_, s)| s.is_live()) {
            return Err("Speed adjustment is disabled for live TV".into());
        }
        let old = self.rate.replace(rate);
        let result = self.seek(self.status().position.unwrap_or(0));
        if result.is_err() {
            self.rate.set(old);
        }
        result
    }
    fn volume(&self, volume: f64) -> Result<(), String> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err("Volume must be 0–100%".into());
        }
        self.volume.set(volume);
        self.preferences.borrow_mut().volume = volume;
        self.save_pref("volume", volume.to_string());
        if let Some(p) = self.pipeline.borrow().as_ref() {
            p.set_property("volume", volume);
        }
        Ok(())
    }
    fn mute(&self, muted: bool) -> Result<(), String> {
        self.muted.set(muted);
        self.preferences.borrow_mut().muted = muted;
        self.save_pref("muted", muted.to_string());
        if let Some(p) = self.pipeline.borrow().as_ref() {
            p.set_property("mute", muted);
        }
        Ok(())
    }
    fn tracks(&self, kind: TrackKind) -> Vec<Track> {
        let Some(p) = self.pipeline.borrow().clone() else {
            return vec![];
        };
        let (count, signal) = match kind {
            TrackKind::Audio => ("n-audio", "get-audio-tags"),
            TrackKind::Subtitle => ("n-text", "get-text-tags"),
        };
        if p.find_property(count).is_none() {
            return vec![];
        }
        (0..p.property::<i32>(count))
            .map(|index| {
                let tags = p.emit_by_name::<Option<gst::TagList>>(signal, &[&index]);
                let label = tags
                    .as_ref()
                    .and_then(|t| t.get::<gst::tags::LanguageCode>())
                    .map(|v| v.get().to_owned())
                    .unwrap_or_else(|| format!("Track {}", index + 1));
                Track { index, label }
            })
            .collect()
    }
    fn selected_track(&self, kind: TrackKind) -> Option<i32> {
        let p = self.pipeline.borrow().clone()?;
        if kind == TrackKind::Subtitle {
            let flags = p.property_value("flags");
            let class = glib::FlagsClass::with_type(flags.type_())?;
            if !class.is_set_by_nick(&flags, "text") {
                return None;
            }
        }
        let property = track_property(kind);
        p.find_property(property)?;
        let index = p.property::<i32>(property);
        (index >= 0).then_some(index)
    }

    fn select_track(&self, kind: TrackKind, index: Option<i32>) -> Result<(), String> {
        let p = self.pipeline.borrow().clone().ok_or("No active playback")?;
        let property = track_property(kind);
        if p.find_property(property).is_none() {
            return Err("Track selection is unavailable for this engine".into());
        }
        if let Some(index) = index {
            if !self.tracks(kind).iter().any(|track| track.index == index) {
                return Err("Track unavailable".into());
            }
            p.set_property(property, index);
        } else if kind == TrackKind::Audio {
            return Err("Select an audio track".into());
        }
        if kind == TrackKind::Subtitle {
            let flags = p.property_value("flags");
            let class =
                glib::FlagsClass::with_type(flags.type_()).ok_or("Missing playback flags")?;
            let value = if index.is_some() {
                class.set_by_nick(flags, "text")
            } else {
                class.unset_by_nick(flags, "text")
            }
            .map_err(|_| "Could not change subtitle visibility")?;
            p.set_property_from_value("flags", &value);
        }
        if let Some(session) = self.active.borrow_mut().as_mut() {
            match kind {
                TrackKind::Audio => session.audio_preference_pending = false,
                TrackKind::Subtitle => session.subtitle_preference_pending = false,
            }
        }
        Ok(())
    }
    fn stop(&self) {
        Player::stop(self);
    }
}

fn track_property(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Audio => "current-audio",
        TrackKind::Subtitle => "current-text",
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

// Legacy playbin avoids the playbin3 stream-selection path implicated by
// native playsink reconfiguration crashes. Keep an opt-in for comparison.
fn playback_factory() -> &'static str {
    if std::env::var("MEDIA_HUB_PLAYBIN").as_deref() == Ok("playbin3") {
        "playbin3"
    } else {
        "playbin"
    }
}

fn configure_http(element: &gst::Element, user_agent: &str) {
    if !element
        .factory()
        .is_some_and(|factory| factory.name() == "souphttpsrc")
    {
        return;
    }
    element.set_property("user-agent", user_agent);
    // Typefinding and VOD seeks need byte offsets in the uncompressed stream.
    let headers = gst::Structure::builder("headers")
        .field("Accept-Encoding", "identity")
        .build();
    element.set_property("extra-headers", headers);
}

fn wslg_audio_fallback() -> Option<gst::Element> {
    const SOCKET: &str = "/mnt/wslg/PulseServer";
    if !std::path::Path::new(SOCKET).exists() {
        return None;
    }

    let sink = gst::ElementFactory::make("pulsesink").build().ok()?;
    // WSLg can provide a local audio socket even when PULSE_SERVER points to
    // an unavailable TCP endpoint. Keep normal sink selection if it works.
    let available = sink.set_state(gst::State::Ready).is_ok();
    let _ = sink.set_state(gst::State::Null);
    if available {
        return None;
    }

    sink.set_property("server", format!("unix:{SOCKET}"));
    let available = sink.set_state(gst::State::Ready).is_ok();
    let _ = sink.set_state(gst::State::Null);
    available.then_some(sink)
}
