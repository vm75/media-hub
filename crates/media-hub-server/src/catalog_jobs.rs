//! Bounded caller handles for deduplicated, serial catalog refresh work.
use crate::api::{Error, Result};
use crate::state::Grant;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub type Key = (String, u64, &'static str, Option<String>);

#[derive(Clone)]
enum Phase {
    Queued,
    Running,
    Completed,
    Failed(String, &'static str, bool, Option<u64>),
    Canceled,
}
impl Phase {
    fn active(&self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
    fn value(&self) -> Value {
        match self {
            Self::Queued => json!({"state":"queued"}),
            Self::Running => json!({"state":"running"}),
            Self::Completed => json!({"state":"completed"}),
            Self::Failed(message, code, retryable, retry_after) => {
                json!({"state":"failed","error":message,"code":code,"retryable":retryable,"retry_after":retry_after})
            }
            Self::Canceled => json!({"state":"canceled"}),
        }
    }
}

pub struct Job {
    pub key: Key,
    phase: Mutex<Phase>,
}
impl Job {
    pub fn start(&self) -> bool {
        let mut phase = self.phase.lock().unwrap();
        if !matches!(*phase, Phase::Queued) {
            return false;
        }
        *phase = Phase::Running;
        true
    }
    pub fn finish(&self, result: Result<usize>) {
        let mut phase = self.phase.lock().unwrap();
        if matches!(*phase, Phase::Canceled) {
            return;
        }
        *phase = match result {
            Ok(_) => Phase::Completed,
            Err(error) => Phase::Failed(
                error.message().to_owned(),
                error.code(),
                error.retryable(),
                error.retry_after(),
            ),
        };
    }
    fn active(&self) -> bool {
        self.phase.lock().unwrap().active()
    }
    pub fn status(&self) -> Value {
        self.phase.lock().unwrap().value()
    }
}
struct Handle {
    client: String,
    profile: i64,
    job: Arc<Job>,
}
#[derive(Default)]
struct Registry {
    jobs: HashMap<Key, Arc<Job>>,
    handles: HashMap<String, Handle>,
    order: VecDeque<String>,
    required: HashMap<Key, usize>,
    cooldowns: HashMap<Key, (u32, Instant)>,
    provider_cooldown: Option<((String, u64), Instant)>,
    last_results: HashMap<Key, (Instant, Phase)>,
}
#[derive(Default)]
pub struct Jobs(Mutex<Registry>, tokio::sync::Notify);
pub struct Demand<'a> {
    jobs: &'a Jobs,
    key: Key,
}
impl Drop for Demand<'_> {
    fn drop(&mut self) {
        let mut state = self.jobs.0.lock().unwrap();
        if let Some(count) = state.required.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                state.required.remove(&self.key);
            }
        }
        drop(state);
        self.jobs.1.notify_waiters();
    }
}
impl Jobs {
    /// A maintenance or legacy caller must not be canceled by UI withdrawal.
    pub fn require(&self, key: Key) -> Demand<'_> {
        *self
            .0
            .lock()
            .unwrap()
            .required
            .entry(key.clone())
            .or_default() += 1;
        self.1.notify_waiters();
        Demand { jobs: self, key }
    }
    pub fn changed(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.1.notified()
    }
    pub fn status(&self, key: &Key) -> Value {
        let state = self.0.lock().unwrap();
        if let Some(job) = state.jobs.get(key).filter(|j| j.active()) {
            return job.status();
        }
        if state.required.contains_key(key) {
            return Phase::Running.value();
        }
        state
            .last_results
            .get(key)
            .map_or_else(|| json!({"state":"idle"}), |(_, phase)| phase.value())
    }
    pub fn demanded(&self, key: &Key) -> bool {
        let state = self.0.lock().unwrap();
        state.required.contains_key(key)
            || state
                .handles
                .values()
                .any(|h| h.job.key == *key && h.job.active())
    }
    pub fn cooling_down(&self, key: &Key) -> bool {
        self.0
            .lock()
            .unwrap()
            .cooldowns
            .get(key)
            .is_some_and(|(_, until)| *until > Instant::now())
    }
    pub fn provider_cooldown(&self, key: &Key) -> Option<u64> {
        let state = self.0.lock().unwrap();
        let (scope, until) = state.provider_cooldown.as_ref()?;
        if scope.0 != key.0 || scope.1 != key.1 {
            return None;
        }
        until
            .checked_duration_since(Instant::now())
            .map(|d| d.as_secs().saturating_add(1))
    }
    pub fn record(&self, key: &Key, result: &Result<usize>) {
        let mut state = self.0.lock().unwrap();
        let phase = match result {
            Ok(_) => Phase::Completed,
            Err(error) if error.code() == "catalog_canceled" => Phase::Canceled,
            Err(error) => Phase::Failed(
                error.message().to_owned(),
                error.code(),
                error.retryable(),
                error.retry_after(),
            ),
        };
        if state.last_results.len() >= 256 && !state.last_results.contains_key(key) {
            if let Some(old) = state
                .last_results
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            {
                state.last_results.remove(&old);
            }
        }
        state
            .last_results
            .insert(key.clone(), (Instant::now(), phase));
        if result.is_ok() {
            state.cooldowns.remove(key);
            return;
        }
        let Some(error) = result.as_ref().err() else {
            return;
        };
        if let Some(seconds) = error.retry_after() {
            state.provider_cooldown = Some((
                (key.0.clone(), key.1),
                Instant::now() + Duration::from_secs(seconds),
            ));
            return;
        }
        if !error.catalog_retryable() && error.code() != "portal_authentication" {
            return;
        }
        if state.cooldowns.len() >= 256 && !state.cooldowns.contains_key(key) {
            if let Some(old) = state
                .cooldowns
                .iter()
                .min_by_key(|(_, (_, until))| *until)
                .map(|(k, _)| k.clone())
            {
                state.cooldowns.remove(&old);
            }
        }
        let count = state.cooldowns.get(key).map_or(1, |(n, _)| (*n + 1).min(7));
        let mut jitter = [0u8; 1];
        let _ = getrandom::fill(&mut jitter);
        let seconds = if error.code() == "portal_authentication" {
            300
        } else {
            ((5u64 << count) + u64::from(jitter[0] % 5)).min(300)
        };
        state.cooldowns.insert(
            key.clone(),
            (count, Instant::now() + Duration::from_secs(seconds)),
        );
    }

    pub fn admit(
        &self,
        grant: &Grant,
        key: Key,
        _intent: &str,
    ) -> Result<(String, Arc<Job>, bool)> {
        let mut state = self.0.lock().unwrap();
        state.jobs.retain(|k, job| {
            if k.0 != key.0 || k.1 != key.1 {
                *job.phase.lock().unwrap() = Phase::Canceled;
                false
            } else {
                job.active()
            }
        });
        // Each caller receives a distinct handle so one tab cannot withdraw another tab's demand.
        while state.handles.len() >= 128 {
            let Some(pos) = state
                .order
                .iter()
                .position(|id| state.handles.get(id).is_none_or(|h| !h.job.active()))
            else {
                return Err(Error::busy());
            };
            if let Some(id) = state.order.remove(pos) {
                state.handles.remove(&id);
            }
        }
        let (job, created) = if let Some(job) = state.jobs.get(&key) {
            (job.clone(), false)
        } else {
            if state.jobs.len() >= 16 {
                return Err(Error::busy());
            }
            let job = Arc::new(Job {
                key: key.clone(),
                phase: Mutex::new(Phase::Queued),
            });
            state.jobs.insert(key, job.clone());
            (job, true)
        };
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| Error::internal())?;
        let id: String = random.iter().map(|b| format!("{b:02x}")).collect();
        state.order.push_back(id.clone());
        state.handles.insert(
            id.clone(),
            Handle {
                client: grant.client.clone(),
                profile: grant.profile,
                job: job.clone(),
            },
        );
        drop(state);
        self.1.notify_waiters();
        Ok((id, job, created))
    }
    pub fn get(&self, grant: &Grant, id: &str) -> Option<Arc<Job>> {
        self.0
            .lock()
            .unwrap()
            .handles
            .get(id)
            .filter(|h| h.client == grant.client && h.profile == grant.profile)
            .map(|h| h.job.clone())
    }
    pub fn withdraw(&self, grant: &Grant, id: &str) -> bool {
        let mut state = self.0.lock().unwrap();
        if !state
            .handles
            .get(id)
            .is_some_and(|h| h.client == grant.client && h.profile == grant.profile)
        {
            return false;
        }
        let handle = state.handles.remove(id).unwrap();
        state.order.retain(|other| other != id);
        if !state
            .handles
            .values()
            .any(|h| Arc::ptr_eq(&h.job, &handle.job))
        {
            let mut phase = handle.job.phase.lock().unwrap();
            // The active command owns its guard until its reply. Its scan
            // checks demand before admitting another page.
            if phase.active() {
                *phase = Phase::Canceled;
            }
        }
        drop(state);
        self.1.notify_waiters();
        true
    }
    pub fn interested(&self, key: &Key) -> bool {
        self.0
            .lock()
            .unwrap()
            .handles
            .values()
            .any(|h| h.job.key == *key && h.job.active())
    }
}
