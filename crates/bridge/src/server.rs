//! Loopback HTTP/1.1 bridge server linking browser extensions with yt-dlp and the GUI.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{self, BufReader, BufWriter, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use pastegrab_domain::network::{ConnectedBrowser, validate_bridge_url};
use serde::{Deserialize, Serialize};

use crate::http::{
    Request, is_authorized, read_body, read_head, write_chunk, write_chunk_end, write_chunked_head,
    write_response,
};
use crate::pool::{BridgePool, FetchJob, Poll, ResponseHead, StreamEvent};

const ENDPOINT_FILE: &str = "endpoint.json";
/// A toolbar click may have just started pastegrab, so a fetch gives the extension this long to
/// register.
const WAIT_FOR_PEER: Duration = Duration::from_secs(4);
const STREAM_RECV_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_POLL_SECS: u64 = 30;
const IO_TIMEOUT: Duration = Duration::from_secs(35);
const READER_BUF: usize = 64 * 1024;
const MAX_CONNS: usize = 64;
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// Discovery file read by the Native Messaging host to reach the running GUI instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointInfo {
    /// Loopback TCP port (`127.0.0.1:<port>`).
    pub port: u16,
    /// Per-session 256-bit hex token.
    pub token: String,
    /// Process ID of the running pastegrab instance.
    pub pid: u32,
}

/// Link sent from a browser toolbar click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnqueueRequest {
    /// Target page URL from the active browser tab.
    pub url: String,
    /// Optional tab title.
    #[serde(default)]
    pub title: String,
    /// Originating browser extension session identifier.
    #[serde(default)]
    pub peer_id: Option<String>,
}

type EnqueueHook = Arc<dyn Fn(EnqueueRequest) + Send + Sync>;
type PreferredBrowserHook = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Running loopback HTTP bridge server; dropping stops accepting connections and removes
/// `endpoint.json`.
pub struct BridgeServer {
    port: u16,
    token: String,
    pool: BridgePool,
    endpoint_file: Option<PathBuf>,
    stopped: Arc<AtomicBool>,
    callbacks: Arc<Callbacks>,
    conns: Arc<ConnPool>,
}

struct ConnPool {
    state: Mutex<ConnPoolState>,
    ready: Condvar,
    token: String,
    pool: BridgePool,
    callbacks: Arc<Callbacks>,
}

#[derive(Default)]
struct ConnPoolState {
    queue: VecDeque<TcpStream>,
    workers: usize,
    idle: usize,
    closed: bool,
}

impl ConnPool {
    fn new(token: String, pool: BridgePool, callbacks: Arc<Callbacks>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ConnPoolState::default()),
            ready: Condvar::new(),
            token,
            pool,
            callbacks,
        })
    }

    fn dispatch(self: &Arc<Self>, stream: TcpStream) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return;
        }
        if state.idle > 0 {
            state.queue.push_back(stream);
            self.ready.notify_one();
            return;
        }
        if state.workers < MAX_CONNS {
            state.workers += 1;
            drop(state);
            let me = Arc::clone(self);
            if thread::Builder::new()
                .name("bridge-conn".into())
                .spawn(move || me.worker(stream))
                .is_err()
            {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.workers = state.workers.saturating_sub(1);
            }
            return;
        }
        if state.queue.len() < MAX_CONNS {
            state.queue.push_back(stream);
            self.ready.notify_one();
        }
    }

    fn worker(self: Arc<Self>, first: TcpStream) {
        struct Guard(Arc<ConnPool>);
        impl Drop for Guard {
            fn drop(&mut self) {
                let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.workers = state.workers.saturating_sub(1);
            }
        }
        let _guard = Guard(Arc::clone(&self));
        let mut current = Some(first);
        while let Some(stream) = current.take() {
            handle_connection(&stream, &self.token, &self.pool, &self.callbacks);
            drop(stream);
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(next) = state.queue.pop_front() {
                current = Some(next);
                continue;
            }
            if state.closed {
                return;
            }
            state.idle += 1;
            let deadline = Instant::now() + WORKER_IDLE_TIMEOUT;
            loop {
                let wait = deadline.saturating_duration_since(Instant::now());
                if wait.is_zero() || state.closed || !state.queue.is_empty() {
                    break;
                }
                let (guard, timeout) = self
                    .ready
                    .wait_timeout(state, wait)
                    .unwrap_or_else(PoisonError::into_inner);
                state = guard;
                if timeout.timed_out() {
                    break;
                }
            }
            state.idle = state.idle.saturating_sub(1);
            current = state.queue.pop_front();
        }
    }

    fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.closed = true;
        state.queue.clear();
        self.ready.notify_all();
    }
}

#[derive(Default)]
struct Callbacks {
    on_enqueue: Mutex<Option<EnqueueHook>>,
    preferred_browser: Mutex<Option<PreferredBrowserHook>>,
}

impl Callbacks {
    fn enqueue(&self) -> Option<EnqueueHook> {
        self.on_enqueue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn preferred_browser(&self) -> Option<String> {
        let hook = self
            .preferred_browser
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        hook.and_then(|hook| hook())
    }
}

impl BridgeServer {
    /// Binds to `127.0.0.1:0` with a fresh 256-bit session token, writes `endpoint.json` into
    /// `bridge_dir` when given, and starts accepting loopback connections.
    ///
    /// # Errors
    ///
    /// Socket bind, entropy, thread or discovery file errors.
    pub fn start(bridge_dir: Option<&Path>) -> io::Result<Self> {
        let token = random_token()?;
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        let pool = BridgePool::new();
        let stopped = Arc::new(AtomicBool::new(false));
        let callbacks = Arc::new(Callbacks::default());

        let watch_pool = pool.clone();
        thread::Builder::new()
            .name("bridge-watch".into())
            .spawn(move || watch_pool.watch())?;

        let conns = ConnPool::new(token.clone(), pool.clone(), Arc::clone(&callbacks));
        let accept_conns = Arc::clone(&conns);
        let accept_stopped = Arc::clone(&stopped);
        thread::Builder::new()
            .name("bridge-accept".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if accept_stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        continue;
                    };
                    accept_conns.dispatch(stream);
                }
            })
            .inspect_err(|_| {
                conns.close();
                pool.close();
            })?;

        let server = Self {
            port,
            token,
            pool,
            endpoint_file: None,
            stopped,
            callbacks,
            conns,
        };
        match bridge_dir {
            // Dropping `server` on an error closes the threads again.
            Some(dir) => server.with_endpoint_file(dir),
            None => Ok(server),
        }
    }

    fn with_endpoint_file(mut self, dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(ENDPOINT_FILE);
        let info = EndpointInfo {
            port: self.port,
            token: self.token.clone(),
            pid: std::process::id(),
        };
        let bytes = serde_json::to_vec(&info).map_err(io::Error::other)?;
        write_atomic(&path, &bytes)?;
        self.endpoint_file = Some(path);
        Ok(self)
    }

    /// Loopback TCP port.
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// Base loopback URL (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Session authentication token for `X-Pastegrab-Token`.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Currently connected browser extensions, most recently active first.
    #[must_use]
    pub fn connected_browsers(&self) -> Vec<ConnectedBrowser> {
        self.pool.connected_browsers()
    }

    /// A handle that keeps reading the connected browsers from any thread.
    #[must_use]
    pub fn pool(&self) -> BridgePool {
        self.pool.clone()
    }

    /// Registers the handler invoked when a browser toolbar button sends a link.
    pub fn set_enqueue_hook(&self, hook: EnqueueHook) {
        *self
            .callbacks
            .on_enqueue
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(hook);
    }

    /// Registers a hook returning the browser id fetches should prefer, if any.
    pub fn set_preferred_browser_hook(&self, hook: PreferredBrowserHook) {
        *self
            .callbacks
            .preferred_browser
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(hook);
    }

    /// Calls `hook` now with whether any browser is connected, then whenever that flips. It
    /// runs on the bridge's threads and must not block.
    pub fn set_status_hook(&self, hook: Arc<dyn Fn(bool) + Send + Sync>) {
        self.pool.set_status_hook(hook);
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.conns.close();
        self.pool.close();
        if let Some(path) = &self.endpoint_file {
            let _ = fs::remove_file(path);
        }
        // Wakes the blocking accept loop so it sees `stopped`.
        let _ = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)));
    }
}

/// Reads the live bridge discovery file under `bridge_dir`.
#[must_use]
pub fn read_endpoint(bridge_dir: &Path) -> Option<EndpointInfo> {
    let bytes = fs::read(bridge_dir.join(ENDPOINT_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn handle_connection(stream: &TcpStream, token: &str, pool: &BridgePool, callbacks: &Callbacks) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut reader = BufReader::with_capacity(READER_BUF, stream);
    // One write per reply head; a client reading its status line in one go sees it whole.
    let mut out = BufWriter::new(stream);
    let mut line_buf = Vec::with_capacity(256);
    loop {
        let Ok(Some(mut req)) = read_head(&mut reader, &mut line_buf) else {
            return;
        };
        let keep_alive = !req.wants_close();
        if !is_authorized(&req, token) {
            reply(&mut out, 401, "unauthorized", false);
            return;
        }
        if read_body(&mut reader, &mut req).is_err() {
            reply(&mut out, 400, "unreadable body", false);
            return;
        }
        let keep_open = match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/health") => reply(&mut out, 200, "ok", keep_alive),
            ("POST", "/peer/register") => handle_register(&mut out, &req, pool, keep_alive),
            ("GET", "/peer/next") => handle_poll_next(&mut out, &req, pool, keep_alive),
            ("POST", "/peer/head") => handle_peer_head(&mut out, &req, pool, keep_alive),
            ("POST", "/peer/chunk") => handle_peer_chunk(&mut out, req, pool, keep_alive),
            ("POST", "/peer/end") => handle_peer_end(&mut out, &req, pool, keep_alive),
            ("POST", "/peer/error") => handle_peer_error(&mut out, &req, pool, keep_alive),
            ("POST", "/enqueue") => handle_enqueue(&mut out, &req, callbacks, keep_alive),
            ("POST", "/fetch") => handle_fetch(&mut out, &req, pool, callbacks, keep_alive),
            _ => reply(&mut out, 404, "not found", keep_alive),
        };
        if !keep_alive || !keep_open {
            return;
        }
    }
}

fn reply(out: &mut impl Write, status: u16, body: &str, keep_alive: bool) -> bool {
    write_response(
        out,
        status,
        reason(status),
        &[],
        body.as_bytes(),
        keep_alive,
    )
    .is_ok()
}

/// A refusal yt-dlp's plugin tells apart by its `X-Pastegrab-Bridge-Error` kind.
fn refuse(out: &mut impl Write, status: u16, kind: &str, body: &str, keep_alive: bool) -> bool {
    let headers = [("X-Pastegrab-Bridge-Error", kind)];
    write_response(
        out,
        status,
        reason(status),
        &headers,
        body.as_bytes(),
        keep_alive,
    )
    .is_ok()
}

const fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        410 => "Gone",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

#[derive(Deserialize)]
struct RegisterPayload {
    peer_id: String,
    browser_id: String,
    browser_name: String,
    #[serde(default)]
    version: String,
}

fn handle_register(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Ok(payload) = serde_json::from_slice::<RegisterPayload>(&req.body) else {
        return reply(out, 400, "invalid json", keep_alive);
    };
    if payload.peer_id.trim().is_empty() || payload.browser_id.trim().is_empty() {
        return reply(out, 400, "missing peer fields", keep_alive);
    }
    pool.register_peer(ConnectedBrowser {
        peer_id: payload.peer_id,
        browser_id: payload.browser_id.to_ascii_lowercase(),
        browser_name: payload.browser_name,
        version: payload.version,
    });
    reply(out, 200, "ok", keep_alive)
}

fn handle_poll_next(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Some(peer_id) = req.query("peer_id") else {
        return reply(out, 400, "missing peer_id", keep_alive);
    };
    let secs = req
        .query("timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(25)
        .clamp(1, MAX_POLL_SECS);
    match pool.poll_next(peer_id, Duration::from_secs(secs)) {
        Poll::Job(job) => {
            let body = serde_json::to_vec(&job).unwrap_or_default();
            let headers = [("Content-Type", "application/json")];
            write_response(out, 200, "OK", &headers, &body, keep_alive).is_ok()
        }
        Poll::Idle => reply(out, 204, "", keep_alive),
        // The extension registers again on this answer.
        Poll::UnknownPeer => reply(out, 404, "unknown peer", keep_alive),
    }
}

fn handle_peer_head(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Some(job_id) = req.query("job_id") else {
        return reply(out, 400, "missing job_id", keep_alive);
    };
    let Ok(head) = serde_json::from_slice::<ResponseHead>(&req.body) else {
        return reply(out, 400, "invalid head json", keep_alive);
    };
    delivered(
        out,
        pool.push_event(job_id, StreamEvent::Head(head)),
        keep_alive,
    )
}

fn handle_peer_chunk(
    out: &mut impl Write,
    req: Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Some(job_id) = req.query("job_id").map(str::to_owned) else {
        return reply(out, 400, "missing job_id", keep_alive);
    };
    delivered(
        out,
        pool.push_event(&job_id, StreamEvent::Chunk(req.body)),
        keep_alive,
    )
}

fn handle_peer_end(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Some(job_id) = req.query("job_id") else {
        return reply(out, 400, "missing job_id", keep_alive);
    };
    let _ = pool.push_event(job_id, StreamEvent::End);
    reply(out, 200, "ok", keep_alive)
}

#[derive(Deserialize)]
struct ErrorPayload {
    error: String,
}

fn handle_peer_error(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    keep_alive: bool,
) -> bool {
    let Some(job_id) = req.query("job_id") else {
        return reply(out, 400, "missing job_id", keep_alive);
    };
    let message = serde_json::from_slice::<ErrorPayload>(&req.body)
        .map_or_else(|_| "browser fetch failed".to_owned(), |p| p.error);
    let _ = pool.push_event(job_id, StreamEvent::Error(message));
    reply(out, 200, "ok", keep_alive)
}

/// `410 Gone` tells the extension to abort a fetch nobody waits for any more.
fn delivered(out: &mut impl Write, taken: bool, keep_alive: bool) -> bool {
    if taken {
        reply(out, 200, "ok", keep_alive)
    } else {
        reply(out, 410, "cancelled", keep_alive)
    }
}

fn handle_enqueue(
    out: &mut impl Write,
    req: &Request,
    callbacks: &Callbacks,
    keep_alive: bool,
) -> bool {
    let Ok(payload) = serde_json::from_slice::<EnqueueRequest>(&req.body) else {
        return reply(out, 400, "invalid enqueue json", keep_alive);
    };
    if validate_bridge_url(&payload.url).is_err() {
        return reply(out, 400, "invalid url", keep_alive);
    }
    if let Some(hook) = callbacks.enqueue() {
        hook(payload);
    }
    reply(out, 200, "ok", keep_alive)
}

#[derive(Deserialize)]
struct FetchMeta {
    url: String,
    #[serde(default = "default_method")]
    method: String,
    #[serde(default)]
    headers: HashMap<String, String>,
}

fn default_method() -> String {
    "GET".to_owned()
}

struct MetaError {
    status: u16,
    kind: &'static str,
    message: String,
}

impl MetaError {
    fn bad(message: &str) -> Self {
        Self {
            status: 400,
            kind: "bad_request",
            message: message.to_owned(),
        }
    }
}

fn parse_fetch_meta(req: &Request) -> Result<FetchMeta, MetaError> {
    let raw = req
        .header("x-pastegrab-meta")
        .ok_or_else(|| MetaError::bad("missing metadata"))?;
    let decoded = BASE64
        .decode(raw)
        .map_err(|_| MetaError::bad("invalid base64 metadata"))?;
    let meta = serde_json::from_slice::<FetchMeta>(&decoded)
        .map_err(|_| MetaError::bad("invalid json metadata"))?;
    validate_bridge_url(&meta.url).map_err(|err| MetaError {
        status: 403,
        kind: "disallowed_url",
        message: err.to_string(),
    })?;
    Ok(meta)
}

fn handle_fetch(
    out: &mut impl Write,
    req: &Request,
    pool: &BridgePool,
    callbacks: &Callbacks,
    keep_alive: bool,
) -> bool {
    let meta = match parse_fetch_meta(req) {
        Ok(meta) => meta,
        Err(e) => return refuse(out, e.status, e.kind, &e.message, keep_alive),
    };
    let job = FetchJob {
        job_id: String::new(),
        url: meta.url,
        method: meta.method,
        headers: meta.headers,
        body_b64: (!req.body.is_empty()).then(|| BASE64.encode(&req.body)),
    };
    let explicit_peer = req.header("x-pastegrab-peer").filter(|s| !s.is_empty());
    let preferred = callbacks.preferred_browser();
    let Some((job_id, rx)) =
        pool.submit_fetch(job, explicit_peer, preferred.as_deref(), WAIT_FOR_PEER)
    else {
        return refuse(
            out,
            503,
            "unavailable",
            "no browser extension connected",
            keep_alive,
        );
    };
    let _cleanup = JobCleanup {
        pool,
        job_id: &job_id,
    };
    relay_stream(out, &rx, keep_alive)
}

fn relay_stream(out: &mut impl Write, rx: &Receiver<StreamEvent>, keep_alive: bool) -> bool {
    let head = match rx.recv_timeout(STREAM_RECV_TIMEOUT) {
        Ok(StreamEvent::Head(head)) => head,
        Ok(StreamEvent::Error(msg)) => return refuse(out, 502, "fetch", &msg, keep_alive),
        Ok(StreamEvent::Chunk(_) | StreamEvent::End) => {
            return refuse(out, 502, "protocol", "missing response head", keep_alive);
        }
        Err(RecvTimeoutError::Timeout) => {
            return refuse(
                out,
                504,
                "timeout",
                "browser extension timed out",
                keep_alive,
            );
        }
        Err(RecvTimeoutError::Disconnected) => {
            return refuse(
                out,
                503,
                "unavailable",
                "browser extension went away",
                keep_alive,
            );
        }
    };
    let head_b64 = BASE64.encode(serde_json::to_vec(&head).unwrap_or_default());
    if write_chunked_head(
        out,
        &[("X-Pastegrab-Response", head_b64.as_str())],
        keep_alive,
    )
    .is_err()
    {
        return false;
    }
    loop {
        match rx.recv_timeout(STREAM_RECV_TIMEOUT) {
            Ok(StreamEvent::Chunk(bytes)) => {
                if write_chunk(out, &bytes).is_err() {
                    return false;
                }
            }
            Ok(StreamEvent::End) => {
                return write_chunk_end(out).is_ok();
            }
            Ok(StreamEvent::Head(_)) => {}
            // The body stays unterminated and the socket closes so the client sees a short read.
            Ok(StreamEvent::Error(_)) | Err(_) => return false,
        }
    }
}

struct JobCleanup<'a> {
    pool: &'a BridgePool,
    job_id: &'a str,
}

impl Drop for JobCleanup<'_> {
    fn drop(&mut self) {
        self.pool.finish_job(self.job_id);
    }
}

fn random_token() -> io::Result<String> {
    use std::fmt::Write as _;
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::{ResponseHead, StreamEvent, relay_stream};

    fn relayed(events: Vec<StreamEvent>) -> (String, bool) {
        let (tx, rx) = mpsc::sync_channel(16);
        for event in events {
            tx.send(event).expect("queued");
        }
        drop(tx);
        let mut out = Vec::new();
        let keep_open = relay_stream(&mut out, &rx, true);
        (String::from_utf8(out).expect("ascii"), keep_open)
    }

    fn head() -> StreamEvent {
        StreamEvent::Head(ResponseHead {
            status: 200,
            url: "https://example.org/a.mp4".into(),
            headers: Vec::new(),
        })
    }

    #[test]
    fn only_a_finished_body_gets_the_closing_chunk() {
        let (whole, ok) = relayed(vec![
            head(),
            StreamEvent::Chunk(b"abc".to_vec()),
            StreamEvent::End,
        ]);
        assert!(ok);
        assert!(whole.ends_with("3\r\nabc\r\n0\r\n\r\n"), "{whole}");

        let (broken, ok) = relayed(vec![
            head(),
            StreamEvent::Chunk(b"abc".to_vec()),
            StreamEvent::Error("net::ERR_CONNECTION_RESET".into()),
        ]);
        assert!(!ok);
        assert!(broken.ends_with("3\r\nabc\r\n"), "{broken}");

        let (lost, ok) = relayed(vec![head(), StreamEvent::Chunk(b"abc".to_vec())]);
        assert!(!ok);
        assert!(lost.ends_with("3\r\nabc\r\n"), "{lost}");
    }

    #[test]
    fn a_peer_lost_before_the_head_reads_as_unavailable() {
        let (reply, ok) = relayed(Vec::new());
        assert!(ok);
        assert!(reply.starts_with("HTTP/1.1 503"), "{reply}");
        assert!(
            reply.contains("X-Pastegrab-Bridge-Error: unavailable"),
            "{reply}"
        );
    }
}
