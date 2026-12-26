//! Renderer-independent playback controls and status.
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Subtitle,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub index: i32,
    pub label: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aspect {
    Fit,
    Stretch,
    Fill,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackPhase {
    Idle,
    Opening,
    Playing,
    Paused,
    Buffering,
    Ended,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailureKind {
    Network,
    Decode,
    Engine,
    Source,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackFailure {
    pub kind: FailureKind,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct PlaybackPreferences {
    pub volume: f64,
    pub muted: bool,
    pub autoplay: bool,
    pub aspect: Aspect,
    pub audio_language: String,
    pub subtitle_language: String,
}
impl Default for PlaybackPreferences {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            autoplay: false,
            aspect: Aspect::Fit,
            audio_language: String::new(),
            subtitle_language: String::new(),
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct PlaybackStatus {
    pub position: Option<u64>,
    pub duration: Option<u64>,
    pub seekable: bool,
    pub playing: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
    pub rate: f64,
    pub resolution: Option<(i32, i32)>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}
pub trait PlaybackEngine {
    fn status(&self) -> PlaybackStatus;
    fn phase(&self) -> PlaybackPhase;
    fn failure(&self) -> Option<PlaybackFailure>;
    fn aspect(&self, aspect: Aspect) -> Result<(), String>;
    fn pause(&self, paused: bool) -> Result<(), String>;
    fn seek(&self, seconds: u64) -> Result<(), String>;
    fn rate(&self, rate: f64) -> Result<(), String>;
    fn volume(&self, volume: f64) -> Result<(), String>;
    fn mute(&self, muted: bool) -> Result<(), String>;
    fn tracks(&self, kind: TrackKind) -> Vec<Track>;
    fn selected_track(&self, kind: TrackKind) -> Option<i32>;
    fn select_track(&self, kind: TrackKind, index: Option<i32>) -> Result<(), String>;
    fn stop(&self);
}
pub fn skip_target(position: u64, duration: Option<u64>, delta: i64) -> u64 {
    let target = if delta < 0 {
        position.saturating_sub(delta.unsigned_abs())
    } else {
        position.saturating_add(delta as u64)
    };
    duration.map_or(target, |d| target.min(d))
}
pub fn validate_rate(rate: f64) -> Result<f64, String> {
    if rate.is_finite() && (0.5..=2.0).contains(&rate) {
        Ok(rate)
    } else {
        Err("Playback speed must be between 0.5 and 2.0".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_clamps() {
        assert_eq!(skip_target(5, Some(100), -10), 0);
        assert_eq!(skip_target(95, Some(100), 30), 100);
        assert_eq!(skip_target(5, None, 30), 35);
    }
    #[test]
    fn rate_bounds() {
        assert!(validate_rate(f64::NAN).is_err());
        assert!(validate_rate(0.25).is_err());
        assert_eq!(validate_rate(1.5).unwrap(), 1.5);
    }
}

pub async fn preferences(
    store: &crate::Store,
    profile: i64,
) -> Result<PlaybackPreferences, String> {
    store
        .run(move |db| {
            let mut p = PlaybackPreferences::default();
            p.volume = db
                .preference(profile, "volume")
                .map_err(|e| e.to_string())?
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                .unwrap_or(1.0);
            p.muted = db
                .preference(profile, "muted")
                .map_err(|e| e.to_string())?
                .as_deref()
                == Some("true");
            p.autoplay = db
                .preference(profile, "autoplay")
                .map_err(|e| e.to_string())?
                .as_deref()
                == Some("true");
            p.aspect = match db
                .preference(profile, "aspect")
                .map_err(|e| e.to_string())?
                .as_deref()
            {
                Some("stretch") => Aspect::Stretch,
                Some("fill") => Aspect::Fill,
                _ => Aspect::Fit,
            };
            p.audio_language = db
                .preference(profile, "audio_language")
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            p.subtitle_language = db
                .preference(profile, "subtitle_language")
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            Ok::<_, String>(p)
        })
        .await
}
/// Shared by players and capture workers for a configured portal account.
pub struct StreamLimit {
    state: Mutex<StreamLimitState>,
}

struct StreamLimitState {
    allow_multiple: bool,
    active: usize,
}

pub struct StreamPermit(Arc<StreamLimit>);

impl StreamLimit {
    pub fn new(allow_multiple: bool) -> Self {
        Self {
            state: Mutex::new(StreamLimitState {
                allow_multiple,
                active: 0,
            }),
        }
    }

    pub fn set_allow_multiple(&self, allow_multiple: bool) {
        self.state.lock().unwrap().allow_multiple = allow_multiple;
    }

    pub fn try_acquire(self: &Arc<Self>) -> Option<StreamPermit> {
        let mut state = self.state.lock().unwrap();
        if !state.allow_multiple && state.active > 0 {
            return None;
        }
        state.active += 1;
        Some(StreamPermit(self.clone()))
    }
}

impl Drop for StreamPermit {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().active -= 1;
    }
}
