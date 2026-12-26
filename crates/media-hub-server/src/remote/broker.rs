//! Bounded, in-memory command ledger. All methods are synchronous; the
//! transport must reauthorize before admission, dispatch and execution.
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

const LEDGER_LIMIT: usize = 4096;
const DEVICE_LIMIT: usize = 128;
const QUEUE_LIMIT: usize = 16;
const RETENTION: Duration = Duration::from_secs(900);
const ACK_WINDOW: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Selection {
    Movie {
        id: String,
        beginning: bool,
    },
    Episode {
        id: String,
        season: String,
        episode: String,
        beginning: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Play {
        selection: Selection,
        next_series: Option<String>,
    },
    Pause {
        generation: u64,
    },
    Resume {
        generation: u64,
    },
    Stop {
        generation: u64,
    },
    Mute {
        generation: u64,
    },
    Unmute {
        generation: u64,
    },
    Seek {
        generation: u64,
        position_ms: u64,
    },
}

impl Action {
    fn lifetime(&self) -> Duration {
        Duration::from_secs(if matches!(self, Self::Play { .. }) {
            45
        } else {
            5
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Accepted,
    Dispatched,
    Executing,
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
    Unknown,
}
impl Phase {
    fn terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::TimedOut | Self::Unknown
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Receipt {
    pub request_id: String,
    pub state: Phase,
    pub remaining_ms: u64,
    pub reason: Option<&'static str>,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub device: String,
    pub scope: String,
    pub profile: i64,
}

struct Record {
    agent: String,
    intent: String,
    target: Target,
    action: Action,
    phase: Phase,
    reason: Option<&'static str>,
    deadline: Instant,
    ack_deadline: Option<Instant>,
    terminal_at: Option<Instant>,
}

impl Record {
    fn receipt(&self, id: &str, now: Instant) -> Receipt {
        Receipt {
            request_id: id.into(),
            state: self.phase,
            reason: self.reason,
            action: self.action.clone(),
            remaining_ms: if self.phase.terminal() {
                0
            } else {
                self.deadline.saturating_duration_since(now).as_millis() as u64
            },
        }
    }
    fn finish(&mut self, phase: Phase, reason: Option<&'static str>, now: Instant) {
        if !self.phase.terminal() {
            self.phase = phase;
            self.reason = reason;
            self.terminal_at = Some(now);
        }
    }
}

struct Device {
    scope: String,
    queue: VecDeque<String>,
    active: Option<String>,
    ready: bool,
}

#[derive(Default)]
pub(crate) struct Broker {
    devices: HashMap<String, Device>,
    records: HashMap<String, Record>,
    keys: HashMap<(String, String), String>,
}

impl Broker {
    /// Replacement invalidates every old request. A new socket cannot execute
    /// or report work from an earlier registration.
    pub fn register(&mut self, target: Target, now: Instant) -> Result<(), &'static str> {
        if !self.devices.contains_key(&target.device) && self.devices.len() >= DEVICE_LIMIT {
            return Err("device_busy");
        }
        if let Some(old) = self.devices.get(&target.device) {
            if old.scope == target.scope {
                return Err("stale_selection");
            }
            let scope = old.scope.clone();
            self.disconnect(
                &Target {
                    device: target.device.clone(),
                    scope,
                    profile: target.profile,
                },
                now,
            );
        }
        self.devices.insert(
            target.device,
            Device {
                scope: target.scope,
                queue: VecDeque::new(),
                active: None,
                ready: false,
            },
        );
        Ok(())
    }

    /// Only a validated fresh snapshot and cleanup may clear this gate.
    pub fn ready(&mut self, target: &Target) -> bool {
        let Some(d) = self.devices.get_mut(&target.device) else {
            return false;
        };
        if d.scope != target.scope || d.active.is_some() {
            return false;
        }
        d.ready = true;
        true
    }

    pub fn disconnect(&mut self, target: &Target, now: Instant) {
        if !self
            .devices
            .get(&target.device)
            .is_some_and(|d| d.scope == target.scope)
        {
            return;
        }
        if let Some(d) = self.devices.remove(&target.device) {
            for id in d.queue.into_iter().chain(d.active) {
                if let Some(r) = self.records.get_mut(&id) {
                    let (phase, reason) = if r.phase == Phase::Executing {
                        (Phase::Unknown, "outcome_unknown")
                    } else {
                        (Phase::Cancelled, "device_offline")
                    };
                    r.finish(phase, Some(reason), now);
                }
            }
        }
    }

    /// Retry lookup must precede next-episode resolution. A different intent
    /// using the same key is a conflict, even after completion.
    pub fn retry(
        &mut self,
        agent: &str,
        key: &str,
        intent: &str,
        now: Instant,
    ) -> Result<Option<Receipt>, &'static str> {
        self.reap(now);
        let Some(id) = self.keys.get(&(agent.into(), key.into())) else {
            return Ok(None);
        };
        let r = self.records.get(id).ok_or("outcome_unknown")?;
        if r.intent != intent {
            return Err("idempotency_conflict");
        }
        Ok(Some(r.receipt(id, now)))
    }

    /// Called under a single broker lock after resolution. Transport must
    /// reserve the intent before any asynchronous resolution; a duplicate
    /// must not resolve or enqueue a second command.
    pub fn admit(
        &mut self,
        agent: &str,
        key: &str,
        intent: &str,
        id: String,
        target: Target,
        action: Action,
        now: Instant,
    ) -> Result<Receipt, &'static str> {
        self.reap(now);
        if let Some(r) = self.retry(agent, key, intent, now)? {
            return Ok(r);
        }
        if key.is_empty()
            || key.len() > 128
            || intent.len() > 4096
            || id.is_empty()
            || id.len() > 128
        {
            return Err("invalid_request");
        }
        if self.records.len() >= LEDGER_LIMIT || self.records.contains_key(&id) {
            return Err("device_busy");
        }
        let d = self
            .devices
            .get_mut(&target.device)
            .ok_or("device_offline")?;
        if d.scope != target.scope {
            return Err("profile_changed");
        }
        if !d.ready || d.queue.len() + usize::from(d.active.is_some()) >= QUEUE_LIMIT {
            return Err("device_busy");
        }
        let deadline = now + action.lifetime();
        let r = Record {
            agent: agent.into(),
            intent: intent.into(),
            target,
            action,
            phase: Phase::Accepted,
            reason: None,
            deadline,
            ack_deadline: None,
            terminal_at: None,
        };
        let receipt = r.receipt(&id, now);
        d.queue.push_back(id.clone());
        self.keys.insert((agent.into(), key.into()), id.clone());
        self.records.insert(id, r);
        Ok(receipt)
    }

    /// Read the next target for an external authorization check. Never
    /// dispatch the result without checking the current agent and scope.
    pub fn next(&mut self, target: &Target, now: Instant) -> Option<(String, String, Action)> {
        self.reap(now);
        let d = self.devices.get(&target.device)?;
        if d.scope != target.scope || !d.ready || d.active.is_some() {
            return None;
        }
        let id = d.queue.front()?;
        let r = self.records.get(id)?;
        Some((id.clone(), r.agent.clone(), r.action.clone()))
    }

    pub fn dispatch(
        &mut self,
        target: &Target,
        id: &str,
        authorized: bool,
        now: Instant,
    ) -> Option<Receipt> {
        self.reap(now);
        let d = self.devices.get_mut(&target.device)?;
        if d.scope != target.scope
            || !d.ready
            || d.active.is_some()
            || d.queue.front().map(String::as_str) != Some(id)
        {
            return None;
        }
        let r = self.records.get_mut(id)?;
        d.queue.pop_front();
        if !authorized {
            r.finish(Phase::Cancelled, Some("forbidden"), now);
            return None;
        }
        r.phase = Phase::Dispatched;
        r.ack_deadline = Some((now + ACK_WINDOW).min(r.deadline));
        d.active = Some(id.into());
        Some(r.receipt(id, now))
    }

    /// A successful ACK returns the only execution approval. A duplicate,
    /// expired, negative or unauthorized ACK never authorizes execution.
    pub fn ack(
        &mut self,
        target: &Target,
        id: &str,
        accepted: bool,
        authorized: bool,
        now: Instant,
    ) -> Option<u64> {
        self.reap(now);
        let d = self.devices.get_mut(&target.device)?;
        if d.scope != target.scope || d.active.as_deref() != Some(id) {
            return None;
        }
        let r = self.records.get_mut(id)?;
        if r.phase != Phase::Dispatched {
            return None;
        }
        if !accepted || !authorized {
            r.finish(
                Phase::Cancelled,
                Some(if authorized {
                    "device_rejected"
                } else {
                    "forbidden"
                }),
                now,
            );
            d.active = None;
            return None;
        }
        r.phase = Phase::Executing;
        Some(r.deadline.saturating_duration_since(now).as_millis() as u64)
    }

    pub fn finish_result(
        &mut self,
        target: &Target,
        id: &str,
        phase: Phase,
        reason: Option<&'static str>,
        now: Instant,
    ) -> bool {
        self.reap(now);
        let Some(d) = self.devices.get_mut(&target.device) else {
            return false;
        };
        if d.scope != target.scope || d.active.as_deref() != Some(id) {
            return false;
        }
        let Some(r) = self.records.get_mut(id) else {
            return false;
        };
        if r.phase != Phase::Executing {
            return false;
        }
        if !matches!(
            phase,
            Phase::Succeeded | Phase::Failed | Phase::Cancelled | Phase::Unknown
        ) {
            return false;
        }
        r.finish(phase, reason, now);
        d.active = None;
        if phase == Phase::Unknown {
            d.ready = false;
        }
        true
    }

    pub fn active_record(
        &mut self,
        target: &Target,
        id: &str,
        phase: Phase,
        now: Instant,
    ) -> Option<(String, Action)> {
        self.reap(now);
        let d = self.devices.get(&target.device)?;
        if d.scope != target.scope || d.active.as_deref() != Some(id) {
            return None;
        }
        let r = self.records.get(id)?;
        (r.phase == phase).then(|| (r.agent.clone(), r.action.clone()))
    }

    pub fn executing(&mut self, id: &str, now: Instant) -> Option<(String, Target, Action)> {
        self.reap(now);
        let r = self.records.get(id)?;
        (r.phase == Phase::Executing).then(|| (r.agent.clone(), r.target.clone(), r.action.clone()))
    }

    pub fn record_target(&mut self, agent: &str, id: &str, now: Instant) -> Option<Target> {
        self.reap(now);
        let r = self.records.get(id)?;
        (r.agent == agent).then(|| r.target.clone())
    }

    pub fn status(&mut self, agent: &str, id: &str, now: Instant) -> Option<Receipt> {
        self.reap(now);
        let r = self.records.get(id)?;
        (r.agent == agent).then(|| r.receipt(id, now))
    }

    fn clean_devices(&mut self) {
        for d in self.devices.values_mut() {
            d.queue
                .retain(|id| self.records.get(id).is_some_and(|r| !r.phase.terminal()));
            if let Some(id) = d.active.as_ref() {
                if let Some(r) = self.records.get(id) {
                    if r.phase.terminal() {
                        if r.phase == Phase::Unknown {
                            d.ready = false;
                        }
                        d.active = None;
                    }
                } else {
                    d.active = None;
                    d.ready = false;
                }
            }
        }
    }

    pub fn reap(&mut self, now: Instant) {
        for r in self.records.values_mut() {
            if r.phase.terminal() {
                continue;
            }
            if r.phase == Phase::Dispatched && r.ack_deadline.is_some_and(|d| now >= d) {
                r.finish(Phase::TimedOut, Some("ack_timeout"), now);
            } else if now >= r.deadline {
                if r.phase == Phase::Executing {
                    r.finish(Phase::Unknown, Some("outcome_unknown"), now)
                } else {
                    r.finish(Phase::TimedOut, Some("command_timeout"), now)
                }
            }
        }
        self.clean_devices();
        self.records.retain(|_, r| {
            r.terminal_at
                .is_none_or(|t| now.saturating_duration_since(t) < RETENTION)
        });
        self.keys.retain(|_, id| self.records.contains_key(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(scope: &str) -> Target {
        Target {
            device: "tv".into(),
            scope: scope.into(),
            profile: 1,
        }
    }
    fn action() -> Action {
        Action::Pause { generation: 1 }
    }
    fn setup(now: Instant) -> (Broker, Target) {
        let mut b = Broker::default();
        let t = target("scope");
        b.register(t.clone(), now).unwrap();
        assert!(b.ready(&t));
        (b, t)
    }
    fn add(b: &mut Broker, t: &Target, id: &str, now: Instant) -> Receipt {
        b.admit("agent", id, id, id.into(), t.clone(), action(), now)
            .unwrap()
    }
    #[test]
    fn ack_is_single_use_and_result_is_owned() {
        let n = Instant::now();
        let (mut b, t) = setup(n);
        add(&mut b, &t, "one", n);
        assert!(!b.finish_result(&t, "one", Phase::Succeeded, None, n));
        assert_eq!(b.next(&t, n).unwrap().0, "one");
        assert!(b.dispatch(&t, "one", true, n).is_some());
        assert_eq!(b.ack(&t, "one", true, true, n), Some(5000));
        assert_eq!(b.ack(&t, "one", true, true, n), None);
        assert!(b.finish_result(&t, "one", Phase::Succeeded, None, n));
        assert!(!b.finish_result(&t, "one", Phase::Failed, Some("playback_error"), n));
        assert!(b.status("other", "one", n).is_none());
        assert_eq!(b.status("agent", "one", n).unwrap().state, Phase::Succeeded);
        assert_eq!(
            b.retry("agent", "one", "one", n).unwrap().unwrap().state,
            Phase::Succeeded
        );
        assert_eq!(
            b.retry("agent", "one", "changed", n).unwrap_err(),
            "idempotency_conflict"
        );
    }
    #[test]
    fn lost_ack_never_executes_and_unknown_blocks_queue() {
        let n = Instant::now();
        let (mut b, t) = setup(n);
        add(&mut b, &t, "one", n);
        add(&mut b, &t, "two", n);
        add(&mut b, &t, "three", n);
        b.dispatch(&t, "one", true, n).unwrap();
        let later = n + Duration::from_secs(2);
        assert_eq!(b.ack(&t, "one", true, true, later), None);
        assert_eq!(
            b.status("agent", "one", later).unwrap().reason,
            Some("ack_timeout")
        );
        b.dispatch(&t, "two", true, later).unwrap();
        assert!(b.ack(&t, "two", true, true, later).is_some());
        let expired = n + Duration::from_secs(5);
        assert!(!b.finish_result(&t, "two", Phase::Succeeded, None, expired));
        assert_eq!(
            b.status("agent", "two", expired).unwrap().state,
            Phase::Unknown
        );
        assert!(b.next(&t, expired).is_none());
        assert!(b.ready(&t));
    }
    #[test]
    fn replacement_revocation_and_backpressure() {
        let n = Instant::now();
        let (mut b, t) = setup(n);
        for i in 0..QUEUE_LIMIT {
            add(&mut b, &t, &i.to_string(), n);
        }
        assert_eq!(
            b.admit(
                "agent",
                "extra",
                "extra",
                "extra".into(),
                t.clone(),
                action(),
                n
            )
            .unwrap_err(),
            "device_busy"
        );
        b.dispatch(&t, "0", true, n).unwrap();
        b.ack(&t, "0", true, true, n).unwrap();
        let replacement = target("new");
        b.register(replacement.clone(), n).unwrap();
        assert_eq!(b.status("agent", "0", n).unwrap().state, Phase::Unknown);
        assert_eq!(b.status("agent", "1", n).unwrap().state, Phase::Cancelled);
        b.disconnect(&t, n);
        assert!(b.ready(&replacement));
        add(&mut b, &replacement, "new", n);
        // Operator revocation updates the database in a separate process.
        // The transport supplies current authorization at dispatch and ACK.
        assert!(b.dispatch(&replacement, "new", false, n).is_none());
        assert!(b.next(&replacement, n).is_none());
        assert_eq!(b.status("agent", "new", n).unwrap().state, Phase::Cancelled);
        add(&mut b, &replacement, "revoked-before-ack", n);
        assert!(b
            .dispatch(&replacement, "revoked-before-ack", true, n)
            .is_some());
        assert_eq!(
            b.ack(&replacement, "revoked-before-ack", true, false, n),
            None
        );
        assert_eq!(
            b.status("agent", "revoked-before-ack", n).unwrap().state,
            Phase::Cancelled
        );
    }
}
