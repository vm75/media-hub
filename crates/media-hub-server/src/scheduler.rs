//! One connection per portal. Only the current owner can touch provider state.
use media_hub_core::diagnostics::{log, Span};
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Playback,
    Interactive,
    Read,
    WatchNext,
    Catalog,
    Background,
}

struct State<T> {
    available: Option<T>,
    waiting: Vec<(u64, Priority)>,
    next: u64,
    grants: u64,
}

pub struct Scheduler<T> {
    state: Mutex<State<T>>,
    changed: Notify,
}

pub struct Guard<T> {
    queue: Arc<Scheduler<T>>,
    value: Option<T>,
}

impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().unwrap()
    }
}
impl<T> DerefMut for Guard<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().unwrap()
    }
}
impl<T> Drop for Guard<T> {
    fn drop(&mut self) {
        self.queue.state.lock().unwrap().available = self.value.take();
        self.queue.changed.notify_waiters();
    }
}

struct Ticket<'a, T>(&'a Scheduler<T>, u64);
impl<T> Drop for Ticket<'_, T> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        if let Some(index) = state.waiting.iter().position(|w| w.0 == self.1) {
            state.waiting.remove(index);
            log(format_args!(
                "portal queued request canceled depth={}",
                state.waiting.len()
            ));
            drop(state);
            self.0.changed.notify_waiters();
        }
    }
}

impl<T> Scheduler<T> {
    pub fn new(value: T) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                available: Some(value),
                waiting: vec![],
                next: 0,
                grants: 0,
            }),
            changed: Notify::new(),
        })
    }

    pub fn try_lock(self: &Arc<Self>) -> Option<Guard<T>> {
        let mut state = self.state.lock().unwrap();
        if !state.waiting.is_empty() {
            return None;
        }
        Some(Guard {
            queue: self.clone(),
            value: Some(state.available.take()?),
        })
    }

    pub async fn acquire(self: &Arc<Self>, priority: Priority) -> Option<Guard<T>> {
        let _trace = Span::new("portal.lock_wait");
        let ticket = {
            let mut state = self.state.lock().unwrap();
            // Reserve queue capacity for playback and interactive requests.
            let limit = match priority {
                Priority::Playback => 32,
                Priority::Interactive => 28,
                Priority::Read => 22,
                Priority::WatchNext => 18,
                Priority::Catalog => 16,
                Priority::Background => 12,
            };
            if state.waiting.len() >= limit {
                return None;
            }
            let id = state.next;
            state.next += 1;
            state.waiting.push((id, priority));
            log(format_args!(
                "portal queued priority={priority:?} depth={}",
                state.waiting.len()
            ));
            Ticket(self, id)
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let changed = self.changed.notified();
                {
                    let mut state = self.state.lock().unwrap();
                    // Fairness among maintenance lanes must never delay playback
                    // or a user waiting for episodes, details or selected content.
                    let urgent = state
                        .waiting
                        .iter()
                        .any(|w| w.1 <= Priority::Interactive || w.1 == Priority::WatchNext);
                    let index = if state.grants % 8 == 7 && !urgent {
                        0
                    } else {
                        state
                            .waiting
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, w)| w.1)
                            .unwrap()
                            .0
                    };
                    if state.waiting[index].0 == ticket.1 && state.available.is_some() {
                        state.waiting.remove(index);
                        state.grants += 1;
                        return Guard {
                            queue: self.clone(),
                            value: state.available.take(),
                        };
                    }
                }
                changed.await;
            }
        })
        .await
        .ok()
    }
}

// Keep the guard with the in-flight command until its reply. The caller owns
// the loop and the next admission ticket, so disconnects stop pagination.
pub async fn run_page<T: Send + 'static>(
    page: impl std::future::Future<Output = crate::api::Result<T>> + Send + 'static,
) -> crate::api::Result<T> {
    tokio::spawn(page)
        .await
        .map_err(|_| crate::api::Error::internal())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn canceled_pagination_finishes_only_the_active_command() {
        let queue = Scheduler::new(0);
        let worker = queue.clone();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, reply) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(async move {
            let mut guard = worker.acquire(Priority::Read).await.unwrap();
            run_page(async move {
                started.send(()).unwrap();
                reply.await.unwrap();
                *guard += 1;
                Ok(())
            })
            .await
            .ok()
            .unwrap();
            *worker.acquire(Priority::Read).await.unwrap() += 1;
        });
        ready.await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(queue.try_lock().is_none());
        finish.send(()).unwrap();
        let guard = queue.acquire(Priority::Playback).await.unwrap();
        assert_eq!(*guard, 1);
        assert!(queue.state.lock().unwrap().waiting.is_empty());
    }

    #[tokio::test]
    async fn interactive_overtakes_catalog_even_at_fairness_boundary() {
        let queue = Scheduler::new(0);
        let held = queue.try_lock().unwrap();
        queue.state.lock().unwrap().grants = 7;
        let enqueue = |priority| {
            let queue = queue.clone();
            tokio::spawn(async move { queue.acquire(priority).await.unwrap() })
        };
        let background = enqueue(Priority::Background);
        tokio::task::yield_now().await;
        let catalog = enqueue(Priority::Catalog);
        tokio::task::yield_now().await;
        let watch_next = enqueue(Priority::WatchNext);
        tokio::task::yield_now().await;
        let interactive = enqueue(Priority::Interactive);
        tokio::task::yield_now().await;
        let playback = enqueue(Priority::Playback);
        tokio::task::yield_now().await;
        drop(held);
        drop(playback.await.unwrap());
        drop(interactive.await.unwrap());
        drop(watch_next.await.unwrap());
        drop(catalog.await.unwrap());
        drop(background.await.unwrap());
    }

    #[tokio::test]
    async fn priority_fifo_cancellation_and_capacity() {
        let queue = Scheduler::new(0);
        let held = queue.try_lock().unwrap();
        let enqueue = |priority| {
            let queue = queue.clone();
            tokio::spawn(async move { queue.acquire(priority).await.unwrap() })
        };
        let canceled = enqueue(Priority::Read);
        tokio::task::yield_now().await;
        canceled.abort();
        assert!(canceled.await.err().unwrap().is_cancelled());
        assert!(queue.state.lock().unwrap().waiting.is_empty());
        let background = enqueue(Priority::Background);
        let mut reads = vec![];
        for _ in 0..21 {
            reads.push(enqueue(Priority::Read));
            tokio::task::yield_now().await;
        }
        assert!(queue.acquire(Priority::Read).await.is_none());
        let playback = enqueue(Priority::Playback);
        tokio::task::yield_now().await;
        drop(held);
        drop(playback.await.unwrap());
        for (i, read) in reads.drain(..6).enumerate() {
            let mut guard = read.await.unwrap();
            assert_eq!(*guard, i);
            *guard += 1;
        }
        assert_eq!(*background.await.unwrap(), 6);
        for read in reads {
            drop(read.await.unwrap());
        }
    }
}

/// Share only overlapping work. Weak entries cannot retain a completed response.
type Flight<T> = tokio::sync::OnceCell<crate::api::Result<T>>;
pub struct Flights<K, T>(Mutex<std::collections::HashMap<K, std::sync::Weak<Flight<T>>>>);
impl<K: Eq + std::hash::Hash, T: Clone> Default for Flights<K, T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: Eq + std::hash::Hash, T: Clone> Flights<K, T> {
    pub fn new() -> Self {
        Self(Mutex::new(std::collections::HashMap::new()))
    }

    pub async fn run(
        &self,
        key: K,
        work: impl std::future::Future<Output = crate::api::Result<T>>,
    ) -> crate::api::Result<T> {
        let cell = {
            let mut entries = self.0.lock().unwrap();
            entries.retain(|_, entry| entry.strong_count() > 0);
            if let Some(existing) = entries.get(&key).and_then(std::sync::Weak::upgrade) {
                log(format_args!("portal request deduplicated"));
                existing
            } else {
                if entries.len() >= 32 {
                    return Err(crate::api::Error::busy());
                }
                let cell = Arc::new(Flight::new());
                entries.insert(key, Arc::downgrade(&cell));
                cell
            }
        };
        cell.get_or_init(|| work).await.clone()
    }
}
