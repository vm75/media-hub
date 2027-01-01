//! Opt-in sanitized performance diagnostics. Never pass user/provider data.
use std::{
    fmt,
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("MEDIA_HUB_TRACE").is_ok_and(|v| v == "1"))
}

pub fn id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if enabled() {
        NEXT.fetch_add(1, Ordering::Relaxed)
    } else {
        0
    }
}

pub fn log(message: fmt::Arguments<'_>) {
    if enabled() {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        eprintln!("trace ts_ms={ms} {message}");
    }
}

/// Drop emits the elapsed time even for early returns or cancellation.
pub struct Span {
    stage: &'static str,
    id: u64,
    start: Instant,
}
impl Span {
    pub fn new(stage: &'static str) -> Self {
        let id = id();
        log(format_args!("stage start id={id} stage={stage}"));
        Self {
            stage,
            id,
            start: Instant::now(),
        }
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        log(format_args!(
            "stage end id={} stage={} elapsed_ms={}",
            self.id,
            self.stage,
            self.start.elapsed().as_millis()
        ));
    }
}
