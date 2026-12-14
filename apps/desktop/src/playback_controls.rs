use crate::{Catalog, Command, Player, PortalSender, Store};
use gtk::{gdk, glib, prelude::*};
use media_hub_core::playback::{skip_target, Aspect, PlaybackEngine, PlaybackPhase, TrackKind};
use media_hub_library::Guide;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use tokio::sync::oneshot;

fn button(row: &gtk::Box, label: &str, action: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    row.append(&button);
    button.connect_clicked(move |_| action());
    button
}

pub fn install(
    window: &gtk::ApplicationWindow,
    right: &gtk::Box,
    fullscreen_hidden: [&gtk::Widget; 5],
    catalog: &Rc<Catalog>,
    player: Rc<Player>,
    store: Store,
    portal: PortalSender,
) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 4);
    right.append(&panel);
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let feedback = gtk::Label::builder().xalign(0.0).wrap(true).build();
    panel.append(&status);
    panel.append(&feedback);

    let seek = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    seek.set_draw_value(false);
    seek.set_tooltip_text(Some("Playback position"));
    seek.set_sensitive(false);
    panel.append(&seek);
    let (p, message) = (player.clone(), feedback.clone());
    seek.connect_change_value(move |_, _, value| {
        show_result(&message, p.seek(value.max(0.0) as u64));
        glib::Propagation::Stop
    });

    let transport = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    panel.append(&transport);
    let pause = button(&transport, "Pause", {
        let p = player.clone();
        move || p.toggle_pause()
    });
    let stop = button(&transport, "Stop", {
        let p: Rc<dyn PlaybackEngine> = player.clone();
        move || p.stop()
    });
    let skip = [("−10 s", -10), ("+30 s", 30)].map(|(label, delta)| {
        let (p, message) = (player.clone(), feedback.clone());
        button(&transport, label, move || {
            let s = p.status();
            if let Some(position) = s.position {
                show_result(&message, p.seek(skip_target(position, s.duration, delta)));
            }
        })
    });
    let navigation = [("Previous", -1), ("Next", 1)].map(|(label, direction)| {
        let p = player.clone();
        button(&transport, label, move || p.navigate(direction))
    });
    let retry = button(&transport, "Retry", {
        let p = player.clone();
        move || p.retry()
    });

    let updating = Rc::new(Cell::new(false));
    let speed = gtk::ComboBoxText::new();
    speed.set_tooltip_text(Some("Playback speed"));
    for rate in ["0.5", "0.75", "1", "1.25", "1.5", "2"] {
        speed.append(Some(rate), &format!("{rate}×"));
    }
    transport.append(&speed);
    let (p, message, guard) = (player.clone(), feedback.clone(), updating.clone());
    speed.connect_changed(move |combo| {
        if !guard.get() {
            if let Some(rate) = combo.active_id().and_then(|v| v.parse().ok()) {
                show_result(&message, p.rate(rate));
            }
        }
    });

    let preferences = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    preferences.set_sensitive(false);
    panel.append(&preferences);
    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    volume.set_hexpand(true);
    volume.set_tooltip_text(Some("Volume"));
    preferences.append(&volume);
    let mute = gtk::CheckButton::with_label("Mute");
    preferences.append(&mute);
    let autoplay = gtk::CheckButton::with_label("Auto next episode");
    preferences.append(&autoplay);
    let aspect = gtk::ComboBoxText::new();
    aspect.set_tooltip_text(Some("Video aspect"));
    for label in ["Fit", "Stretch", "Fill"] {
        aspect.append_text(label);
    }
    preferences.append(&aspect);
    let (p, guard) = (player.clone(), updating.clone());
    volume.connect_value_changed(move |scale| {
        if !guard.get() {
            let _ = p.volume(scale.value() / 100.0);
        }
    });
    let (p, guard) = (player.clone(), updating.clone());
    mute.connect_toggled(move |check| {
        if !guard.get() {
            let _ = p.mute(check.is_active());
        }
    });
    let (p, guard) = (player.clone(), updating.clone());
    autoplay.connect_toggled(move |check| {
        if !guard.get() {
            p.set_autoplay(check.is_active());
        }
    });
    let (p, guard) = (player.clone(), updating.clone());
    aspect.connect_changed(move |combo| {
        if !guard.get() {
            let _ = p.aspect(match combo.active() {
                Some(1) => Aspect::Stretch,
                Some(2) => Aspect::Fill,
                _ => Aspect::Fit,
            });
        }
    });
    let languages = button(&preferences, "Languages", {
        let (p, parent, catalog) = (player.clone(), window.downgrade(), Rc::downgrade(catalog));
        move || {
            if let (Some(window), Some(catalog)) = (parent.upgrade(), catalog.upgrade()) {
                if let Some(profile) = catalog
                    .profile()
                    .filter(|profile| p.has_preferences(*profile))
                {
                    show_languages(&window, &p, Rc::downgrade(&catalog), profile);
                }
            }
        }
    });
    languages.set_tooltip_text(Some("Preferred audio and subtitle languages"));

    let options = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    panel.append(&options);
    let tracks = [
        ("Audio", TrackKind::Audio),
        ("Subtitles", TrackKind::Subtitle),
    ]
    .map(|(label, kind)| {
        let (p, parent) = (player.clone(), window.downgrade());
        button(&options, label, move || {
            if let Some(window) = parent.upgrade() {
                show_tracks(&window, p.clone(), label, kind);
            }
        })
    });
    let guide = button(&options, "Program guide", {
        let (p, catalog, parent) = (player.clone(), Rc::downgrade(catalog), window.downgrade());
        move || {
            let (Some(window), Some(catalog)) = (parent.upgrade(), catalog.upgrade()) else {
                return;
            };
            let channel = p
                .current()
                .filter(|(_, selection)| selection.is_live())
                .map(|(_, selection)| selection.entry)
                .or_else(|| catalog.selected_entry().filter(|e| e.item.kind == "live"));
            if let (Some(account), Some(channel)) = (catalog.account(), channel) {
                show_guide(
                    &window,
                    &portal,
                    account,
                    &channel.item.id,
                    &channel.item.title,
                );
            }
        }
    });
    install_fullscreen(window, &options, fullscreen_hidden);

    for control in [
        &pause,
        &stop,
        &retry,
        &skip[0],
        &skip[1],
        &navigation[0],
        &navigation[1],
        &tracks[0],
        &tracks[1],
        &guide,
    ] {
        control.set_sensitive(false);
    }
    speed.set_sensitive(false);
    let (weak_panel, catalog, player) = (
        panel.downgrade(),
        Rc::downgrade(catalog),
        Rc::downgrade(&player),
    );
    let loading = Rc::new(Cell::new(None));
    let last_phase = Cell::new(PlaybackPhase::Idle);
    glib::timeout_add_local(Duration::from_millis(500), move || {
        let (Some(_), Some(p), Some(catalog)) =
            (weak_panel.upgrade(), player.upgrade(), catalog.upgrade())
        else {
            return glib::ControlFlow::Break;
        };
        let profile = catalog.profile();
        let ready = profile.is_some_and(|id| p.has_preferences(id));
        preferences.set_sensitive(ready);
        if let Some(id) = profile.filter(|id| !ready && loading.get() != Some(*id)) {
            loading.set(Some(id));
            let (p, catalog, store, loading) =
                (p.clone(), catalog.clone(), store.clone(), loading.clone());
            glib::MainContext::default().spawn_local(async move {
                if let Ok(pref) = media_hub_core::playback::preferences(&store, id).await {
                    if catalog.profile() == Some(id) && !p.has_preferences(id) {
                        p.apply_preferences(id, pref);
                    }
                }
                if loading.get() == Some(id) {
                    loading.set(None);
                }
            });
        }

        let phase = p.phase();
        if last_phase.replace(phase.clone()) != phase {
            feedback.set_text("");
        }
        let s = p.status();
        let current = p.current();
        let can_seek = s.seekable && s.position.is_some();
        seek.set_sensitive(can_seek && s.duration.is_some());
        seek.set_range(0.0, s.duration.unwrap_or(1).max(1) as f64);
        seek.set_value(s.position.unwrap_or(0) as f64);
        for button in &skip {
            button.set_sensitive(can_seek);
        }
        let live = current
            .as_ref()
            .is_some_and(|(_, selection)| selection.is_live());
        for button in &navigation {
            button.set_sensitive(p.can_navigate());
        }
        guide.set_sensitive(
            live || catalog
                .selected_entry()
                .is_some_and(|e| e.item.kind == "live"),
        );
        speed.set_sensitive(can_seek && !live);
        pause.set_sensitive(current.is_some());
        pause.set_label(if p.is_paused() { "Resume" } else { "Pause" });
        stop.set_sensitive(phase != PlaybackPhase::Idle);
        retry.set_sensitive(phase == PlaybackPhase::Failed);
        for button in &tracks {
            button.set_sensitive(current.is_some());
        }

        let pref = p.preferences_snapshot();
        updating.set(true);
        volume.set_value(s.volume * 100.0);
        mute.set_active(s.muted);
        autoplay.set_active(pref.autoplay);
        aspect.set_active(Some(match pref.aspect {
            Aspect::Fit => 0,
            Aspect::Stretch => 1,
            Aspect::Fill => 2,
        }));
        speed.set_active_id(Some(&s.rate.to_string()));
        updating.set(false);

        let mut parts = vec![format!("{phase:?}")];
        if let Some(position) = s.position {
            parts.push(match s.duration {
                Some(duration) => format!("{position} / {duration} s"),
                None => format!("{position} s"),
            });
        }
        if s.rate != 1.0 {
            parts.push(format!("{}×", s.rate));
        }
        if let Some((w, h)) = s.resolution {
            parts.push(format!("{w}×{h}"));
        }
        parts.extend([s.video_codec, s.audio_codec].into_iter().flatten());
        status.set_text(&parts.join(" · "));
        glib::ControlFlow::Continue
    });
}

fn show_result(label: &gtk::Label, result: Result<(), String>) {
    label.set_text(result.as_ref().err().map_or("", String::as_str));
}

fn dialog(window: &gtk::ApplicationWindow, title: &str) -> gtk::Dialog {
    gtk::Dialog::builder()
        .title(title)
        .transient_for(window)
        .modal(true)
        .build()
}

fn show_tracks(
    window: &gtk::ApplicationWindow,
    player: Rc<dyn PlaybackEngine>,
    label: &str,
    kind: TrackKind,
) {
    let dialog = dialog(window, label);
    dialog.add_button("Close", gtk::ResponseType::Close);
    let area = dialog.content_area();
    let selected = player.selected_track(kind);
    let tracks = player.tracks(kind);
    if tracks.is_empty() {
        area.append(&gtk::Label::new(Some("No tracks available.")));
    }
    let feedback = gtk::Label::new(None);
    let off = (kind == TrackKind::Subtitle).then_some((None, "Off".to_owned()));
    for (index, title) in off.into_iter().chain(
        tracks
            .into_iter()
            .map(|track| (Some(track.index), track.label)),
    ) {
        let title = if index == selected {
            format!("{title} (selected)")
        } else {
            title
        };
        let (player, feedback, weak) = (player.clone(), feedback.clone(), dialog.downgrade());
        button(&area, &title, move || {
            match player.select_track(kind, index) {
                Ok(()) => {
                    if let Some(dialog) = weak.upgrade() {
                        dialog.close();
                    }
                }
                Err(error) => feedback.set_text(&error),
            }
        });
    }
    area.append(&feedback);
    dialog.connect_response(|d, _| d.close());
    dialog.present();
}

fn show_languages(
    window: &gtk::ApplicationWindow,
    player: &Rc<Player>,
    catalog: std::rc::Weak<Catalog>,
    profile: i64,
) {
    let dialog = dialog(window, "Preferred languages");
    dialog.add_button("Save", gtk::ResponseType::Accept);
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    let audio = gtk::Entry::builder()
        .placeholder_text("Audio language code")
        .build();
    let subtitle = gtk::Entry::builder()
        .placeholder_text("Subtitle language code or off")
        .build();
    let prefs = player.preferences_snapshot();
    audio.set_text(&prefs.audio_language);
    subtitle.set_text(&prefs.subtitle_language);
    dialog.content_area().append(&audio);
    dialog.content_area().append(&subtitle);
    let player = Rc::downgrade(player);
    dialog.connect_response(move |d, response| {
        if response == gtk::ResponseType::Accept {
            if let (Some(player), Some(catalog)) = (player.upgrade(), catalog.upgrade()) {
                if catalog.profile() == Some(profile) && player.has_preferences(profile) {
                    player.set_languages(
                        audio.text().trim().to_owned(),
                        subtitle.text().trim().to_owned(),
                    );
                }
            }
        }
        d.close();
    });
    dialog.present();
}

fn install_fullscreen(window: &gtk::ApplicationWindow, row: &gtk::Box, hidden: [&gtk::Widget; 5]) {
    let weak = window.downgrade();
    let toggle = button(row, "Fullscreen", move || {
        if let Some(window) = weak.upgrade() {
            if window.is_fullscreen() {
                window.unfullscreen();
            } else {
                window.fullscreen();
            }
        }
    });
    let hidden = hidden.map(|widget| widget.downgrade());
    window.connect_fullscreened_notify(move |window| {
        let fullscreen = window.is_fullscreen();
        for widget in hidden.iter().filter_map(glib::WeakRef::upgrade) {
            widget.set_visible(!fullscreen);
        }
        toggle.set_label(if fullscreen {
            "Exit fullscreen"
        } else {
            "Fullscreen"
        });
    });
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            if let Some(window) = weak.upgrade().filter(|w| w.is_fullscreen()) {
                window.unfullscreen();
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}

fn show_guide(
    window: &gtk::ApplicationWindow,
    portal: &PortalSender,
    account: String,
    channel: &str,
    title: &str,
) {
    let dialog = dialog(window, &format!("Program guide — {title}"));
    dialog.set_default_size(600, 400);
    dialog.add_button("Close", gtk::ResponseType::Close);
    let refresh = dialog.add_button("Refresh", gtk::ResponseType::Apply);
    let text = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .yalign(0.0)
        .build();
    dialog.content_area().append(
        &gtk::ScrolledWindow::builder()
            .child(&text)
            .vexpand(true)
            .build(),
    );
    let (portal, channel) = (portal.clone(), channel.to_owned());
    let pending = Rc::new(RefCell::new(None::<glib::JoinHandle<()>>));
    dialog.connect_close_request({
        let pending = pending.clone();
        move |_| {
            if let Some(task) = pending.take() {
                task.abort();
            }
            glib::Propagation::Proceed
        }
    });
    let request = move |force| {
        let (reply, response) = oneshot::channel();
        if portal
            .send(Command::Epg {
                account: account.clone(),
                channel: channel.clone(),
                force,
                reply,
            })
            .is_err()
        {
            text.set_text("The portal worker is unavailable.");
            return;
        }
        refresh.set_sensitive(false);
        text.set_text("Loading guide…");
        let (text, refresh) = (text.downgrade(), refresh.downgrade());
        pending.replace(Some(glib::MainContext::default().spawn_local(async move {
            let result = response.await;
            if let (Some(text), Some(refresh)) = (text.upgrade(), refresh.upgrade()) {
                refresh.set_sensitive(true);
                match result {
                    Ok(Ok(guide)) => text.set_text(&format_guide(guide)),
                    Ok(Err(error)) => text.set_text(&error),
                    Err(_) => text.set_text("Guide request canceled."),
                }
            }
        })));
    };
    request(false);
    dialog.connect_response(move |d, response| {
        if response == gtk::ResponseType::Apply {
            request(true);
        } else {
            d.close();
        }
    });
    dialog.present();
}

fn format_guide(guide: Guide) -> String {
    let (now, next) = guide.now_next(media_hub_core::epg::unix_now());
    let mut lines = vec![
        format!("Now  {}", now.map_or("Unavailable", |p| p.title.as_str())),
        format!("Next  {}", next.map_or("Unavailable", |p| p.title.as_str())),
    ];
    if guide.refresh_error.is_some() {
        lines.push("Refresh failed. Showing the cached guide.".into());
    }
    for program in guide.programs {
        let time = glib::DateTime::from_unix_local(program.start)
            .and_then(|t| t.format("%a %H:%M"))
            .map(|t| t.to_string())
            .unwrap_or_default();
        let mut line = format!("{time}  {}", program.title);
        if !program.description.is_empty() {
            line.push('\n');
            line.push_str(&program.description);
        }
        lines.push(line);
    }
    lines.join("\n\n")
}
