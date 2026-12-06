//! Multi-browser peer pool and bounded streaming channels for active fetch jobs.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use pastegrab_domain::network::ConnectedBrowser;
use serde::{Deserialize, Serialize};

/// A peer that hasn't polled for this long is gone; the extension polls every 25 seconds.
const PEER_TTL: Duration = Duration::from_secs(45);
const STREAM_BUFFER_CHUNKS: usize = 8;

/// Fetch request handed to a browser extension over `/peer/next`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FetchJob {
    pub job_id: String,
    pub url: String,
    pub method: String,
    pub headers: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_b64: Option<String>,
}

/// Response head sent by the browser extension before the body chunks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ResponseHead {
    pub status: u16,
    /// Final URL after redirects.
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// Events streamed from the browser extension to the waiting yt-dlp request.
#[derive(Debug)]
pub(crate) enum StreamEvent {
    Head(ResponseHead),
    Chunk(Vec<u8>),
    End,
    Error(String),
}

/// What a long poll for work returns.
#[derive(Debug)]
pub(crate) enum Poll {
    Job(FetchJob),
    Idle,
    UnknownPeer,
}

struct PeerEntry {
    info: ConnectedBrowser,
    last_seen: Instant,
    queue: VecDeque<FetchJob>,
}

impl PeerEntry {
    fn alive(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_seen) < PEER_TTL
    }
}

struct State {
    peers: HashMap<String, PeerEntry>,
    inflight: HashMap<String, mpsc::SyncSender<StreamEvent>>,
    closed: bool,
}

type StatusHook = Arc<dyn Fn(bool) + Send + Sync>;

#[derive(Default)]
struct Status {
    hook: Option<StatusHook>,
    published: Option<bool>,
}

/// Thread-safe registry of connected browser extensions and inflight fetch streams; clones share
/// one registry.
#[derive(Clone)]
pub struct BridgePool {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<State>,
    changed: Condvar,
    next_job: AtomicU64,
    status: Mutex<Status>,
}

impl BridgePool {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    peers: HashMap::new(),
                    inflight: HashMap::new(),
                    closed: false,
                }),
                changed: Condvar::new(),
                next_job: AtomicU64::new(1),
                status: Mutex::default(),
            }),
        }
    }

    /// Live connected browsers, most recently active first.
    #[must_use]
    pub fn connected_browsers(&self) -> Vec<ConnectedBrowser> {
        let now = Instant::now();
        let guard = self.state();
        let mut live: Vec<&PeerEntry> = guard.peers.values().filter(|p| p.alive(now)).collect();
        live.sort_by_key(|entry| std::cmp::Reverse(entry.last_seen));
        live.into_iter().map(|e| e.info.clone()).collect()
    }

    /// Calls `hook` now with whether any browser is connected, then whenever that flips. It runs
    /// on the bridge's threads and must not block.
    pub(crate) fn set_status_hook(&self, hook: StatusHook) {
        *lock(&self.inner.status) = Status {
            hook: Some(hook),
            published: None,
        };
        self.publish();
    }

    /// Shuts the pool down and wakes every waiting poll and fetch.
    pub(crate) fn close(&self) {
        let mut guard = self.state();
        guard.closed = true;
        guard.peers.clear();
        guard.inflight.clear();
        self.inner.changed.notify_all();
        drop(guard);
        self.publish();
    }

    /// Registers or refreshes a browser extension peer.
    pub(crate) fn register_peer(&self, peer: ConnectedBrowser) {
        let mut guard = self.state();
        if guard.closed {
            return;
        }
        let now = Instant::now();
        if let Some(entry) = guard.peers.get_mut(&peer.peer_id) {
            entry.info = peer;
            entry.last_seen = now;
        } else {
            guard.peers.insert(
                peer.peer_id.clone(),
                PeerEntry {
                    info: peer,
                    last_seen: now,
                    queue: VecDeque::new(),
                },
            );
        }
        self.inner.changed.notify_all();
        drop(guard);
        self.publish();
    }

    /// Prunes peers as they go quiet, so a closed browser reaches the status hook without anyone
    /// asking; returns once the pool closes.
    pub(crate) fn watch(&self) {
        let mut guard = self.state();
        loop {
            if guard.closed {
                return;
            }
            let now = Instant::now();
            if prune_stale(&mut guard, now) {
                drop(guard);
                self.publish();
                guard = self.state();
                continue;
            }
            let next_expiry = guard
                .peers
                .values()
                .filter_map(|p| p.last_seen.checked_add(PEER_TTL))
                .min();
            guard = match next_expiry {
                Some(at) => {
                    let wait = at.saturating_duration_since(now);
                    self.inner
                        .changed
                        .wait_timeout(guard, wait)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .inner
                    .changed
                    .wait(guard)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Long-polls for the next fetch job queued for `peer_id`.
    pub(crate) fn poll_next(&self, peer_id: &str, timeout: Duration) -> Poll {
        let deadline = Instant::now() + timeout;
        let mut guard = self.state();
        loop {
            if guard.closed {
                return Poll::UnknownPeer;
            }
            let now = Instant::now();
            let Some(entry) = guard.peers.get_mut(peer_id).filter(|e| e.alive(now)) else {
                return Poll::UnknownPeer;
            };
            entry.last_seen = now;
            if let Some(job) = entry.queue.pop_front() {
                return Poll::Job(job);
            }
            let Some(remaining) = deadline.checked_duration_since(now) else {
                return Poll::Idle;
            };
            guard = self
                .inner
                .changed
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Queues `job` for the explicit peer, else the newest peer of the preferred browser, else
    /// the newest peer, waiting up to `wait_for_peer` for one to register.
    pub(crate) fn submit_fetch(
        &self,
        mut job: FetchJob,
        explicit_peer: Option<&str>,
        preferred_browser_id: Option<&str>,
        wait_for_peer: Duration,
    ) -> Option<(String, mpsc::Receiver<StreamEvent>)> {
        let deadline = Instant::now() + wait_for_peer;
        let mut guard = self.state();
        let peer_key = loop {
            if guard.closed {
                return None;
            }
            let now = Instant::now();
            if let Some(key) = pick_peer(&guard.peers, now, explicit_peer, preferred_browser_id) {
                break key;
            }
            let remaining = deadline.checked_duration_since(now)?;
            guard = self
                .inner
                .changed
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };

        let seq = self.inner.next_job.fetch_add(1, Ordering::Relaxed);
        let job_id = format!("j{seq}");
        job.job_id.clone_from(&job_id);
        let (tx, rx) = mpsc::sync_channel(STREAM_BUFFER_CHUNKS);
        guard.inflight.insert(job_id.clone(), tx);
        if let Some(entry) = guard.peers.get_mut(&peer_key) {
            entry.queue.push_back(job);
        }
        self.inner.changed.notify_all();
        Some((job_id, rx))
    }

    /// Hands an event from the extension to the waiting fetch; `false` once that fetch is gone,
    /// which the extension reads as a cancel.
    pub(crate) fn push_event(&self, job_id: &str, event: StreamEvent) -> bool {
        let terminal = matches!(event, StreamEvent::End | StreamEvent::Error(_));
        let tx = {
            let mut guard = self.state();
            if terminal {
                guard.inflight.remove(job_id)
            } else {
                guard.inflight.get(job_id).cloned()
            }
        };
        let Some(tx) = tx else {
            return false;
        };
        // Blocks while the buffer is full, which slows the extension to yt-dlp's pace.
        if tx.send(event).is_err() {
            self.finish_job(job_id);
            return false;
        }
        true
    }

    /// Forgets an inflight job once its fetch ends or drops.
    pub(crate) fn finish_job(&self, job_id: &str) {
        self.state().inflight.remove(job_id);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.inner.state)
    }

    fn is_connected(&self) -> bool {
        let now = Instant::now();
        let guard = self.state();
        !guard.closed && guard.peers.values().any(|p| p.alive(now))
    }

    /// Reports the current presence if it differs from the last report. The status lock stays
    /// held across the hook, so reports from racing threads arrive in order.
    fn publish(&self) {
        let mut status = lock(&self.inner.status);
        let connected = self.is_connected();
        if status.published == Some(connected) {
            return;
        }
        status.published = Some(connected);
        if let Some(hook) = status.hook.clone() {
            hook(connected);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Drops quiet peers and the jobs still queued for them; `true` when any went.
fn prune_stale(state: &mut State, now: Instant) -> bool {
    let gone: Vec<String> = state
        .peers
        .iter()
        .filter(|(_, peer)| !peer.alive(now))
        .map(|(key, _)| key.clone())
        .collect();
    for key in &gone {
        if let Some(peer) = state.peers.remove(key) {
            for job in peer.queue {
                // Dropping the sender ends the waiting fetch at once.
                state.inflight.remove(&job.job_id);
            }
        }
    }
    !gone.is_empty()
}

fn pick_peer(
    peers: &HashMap<String, PeerEntry>,
    now: Instant,
    explicit_peer: Option<&str>,
    preferred_browser_id: Option<&str>,
) -> Option<String> {
    let live = || peers.iter().filter(|(_, entry)| entry.alive(now));
    if let Some(peer) = explicit_peer.filter(|p| !p.is_empty())
        && peers.get(peer).is_some_and(|entry| entry.alive(now))
    {
        return Some(peer.to_owned());
    }
    if let Some(browser_id) = preferred_browser_id.filter(|b| !b.is_empty())
        && let Some((key, _)) = live()
            .filter(|(_, entry)| entry.info.browser_id == browser_id)
            .max_by_key(|(_, entry)| entry.last_seen)
    {
        return Some(key.clone());
    }
    live()
        .max_by_key(|(_, entry)| entry.last_seen)
        .map(|(key, _)| key.clone())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use pastegrab_domain::network::ConnectedBrowser;

    use super::{BridgePool, FetchJob, PEER_TTL, Poll, StreamEvent};

    fn peer(id: &str, browser: &str) -> ConnectedBrowser {
        ConnectedBrowser {
            peer_id: id.into(),
            browser_id: browser.into(),
            browser_name: browser.into(),
            version: "0.5.0".into(),
        }
    }

    fn job() -> FetchJob {
        FetchJob {
            job_id: String::new(),
            url: "https://olympics.com/".into(),
            method: "GET".into(),
            headers: std::collections::HashMap::new(),
            body_b64: None,
        }
    }

    fn age(pool: &BridgePool, peer_id: &str, by: Duration) {
        let mut guard = pool.state();
        let entry = guard.peers.get_mut(peer_id).expect("a peer");
        entry.last_seen = Instant::now().checked_sub(by).expect("an earlier instant");
    }

    #[test]
    fn the_hook_hears_the_current_state_then_each_flip_once() {
        let pool = BridgePool::new();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&heard);
        pool.set_status_hook(Arc::new(move |up| sink.lock().expect("lock").push(up)));
        pool.register_peer(peer("a", "chrome"));
        pool.register_peer(peer("b", "edge"));
        pool.register_peer(peer("a", "chrome"));
        pool.close();
        assert_eq!(*heard.lock().expect("lock"), [false, true, false]);
    }

    #[test]
    fn the_explicit_peer_wins_then_the_preferred_browser_then_the_newest() {
        let pool = BridgePool::new();
        pool.register_peer(peer("ff", "firefox"));
        pool.register_peer(peer("ch", "chrome"));
        pool.register_peer(peer("ed", "edge"));
        let wait = Duration::ZERO;
        let target = |explicit: Option<&str>, preferred: Option<&str>| {
            let (id, _rx) = pool
                .submit_fetch(job(), explicit, preferred, wait)
                .expect("a peer");
            ["ff", "ch", "ed"]
                .into_iter()
                .find(|p| {
                    let mut guard = pool.state();
                    let queue = &mut guard.peers.get_mut(*p).expect("a peer").queue;
                    let found = queue.iter().any(|j| j.job_id == id);
                    queue.retain(|j| j.job_id != id);
                    found
                })
                .expect("queued somewhere")
        };
        assert_eq!(target(Some("ff"), Some("chrome")), "ff");
        assert_eq!(target(Some("gone"), Some("chrome")), "ch");
        assert_eq!(target(None, None), "ed");
    }

    #[test]
    fn a_quiet_peer_leaves_and_its_queued_fetch_ends_at_once() {
        let pool = BridgePool::new();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&heard);
        pool.set_status_hook(Arc::new(move |up| sink.lock().expect("lock").push(up)));
        pool.register_peer(peer("a", "chrome"));
        let (_, rx) = pool
            .submit_fetch(job(), None, None, Duration::ZERO)
            .expect("a peer");
        age(&pool, "a", PEER_TTL);
        assert_eq!(pool.connected_browsers(), []);
        assert!(matches!(
            pool.poll_next("a", Duration::ZERO),
            Poll::UnknownPeer
        ));

        let watcher = {
            let pool = pool.clone();
            std::thread::spawn(move || pool.watch())
        };
        assert!(
            rx.recv_timeout(Duration::from_secs(5)).is_err(),
            "the sender went with the peer"
        );
        pool.close();
        watcher.join().expect("the watcher ends");
        assert_eq!(*heard.lock().expect("lock"), [false, true, false]);
    }

    #[test]
    fn a_full_buffer_holds_the_extension_and_a_gone_fetch_cancels_it() {
        let pool = BridgePool::new();
        pool.register_peer(peer("a", "chrome"));
        let (id, rx) = pool
            .submit_fetch(job(), None, None, Duration::ZERO)
            .expect("a peer");
        assert!(pool.push_event(&id, StreamEvent::Chunk(vec![1])));
        drop(rx);
        assert!(!pool.push_event(&id, StreamEvent::Chunk(vec![2])));
        assert!(!pool.push_event(&id, StreamEvent::End));
    }
}
