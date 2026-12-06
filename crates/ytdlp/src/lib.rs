//! A `Resolver` and a `Fetcher` over yt-dlp. The probe saves yt-dlp's info JSON and the fetch
//! loads it back, so each video costs one site extraction.

mod args;
mod failure;
mod plain;
mod progress;
mod summary;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pastegrab_app::network::{BridgeEndpoint, EffectiveNetwork, SharedNetwork};
use pastegrab_app::ports::{
    Exit, FetchRequest, Fetcher, Phase, ProbeRequest, ProcSpec, ProcessRunner, Progress,
    ProgressSink, Resolved, Resolver, Source,
};
use pastegrab_app::{Cancel, Failure};
use pastegrab_domain::job::{FailureKind, Step};
use pastegrab_domain::link::{Link, LinkKind};
use pastegrab_domain::network::{DownloadRoute, redact_secrets};

use progress::{Event, Tally};

const TAIL_LINES: usize = 20;

/// Where yt-dlp and the tools it calls live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    /// The bundled `python.exe`, or a `yt-dlp` executable.
    pub program: PathBuf,
    /// Arguments before yt-dlp's own, such as `-I` and the yt-dlp folder.
    pub program_args: Vec<OsString>,
    /// `--js-runtimes`, such as `quickjs:<path>`; `None` keeps yt-dlp's default.
    pub js_runtime: Option<OsString>,
    /// The folder with ffmpeg and ffprobe; `None` searches `PATH`.
    pub ffmpeg_dir: Option<PathBuf>,
    /// The CA bundle ffmpeg checks certificates against.
    pub ca_file: Option<PathBuf>,
    /// yt-dlp's cache.
    pub cache_dir: PathBuf,
    /// The temporary folder for yt-dlp and what it starts.
    pub temp_dir: Option<PathBuf>,
}

impl Engine {
    /// `program` with no extra arguments or tools, caching in `cache_dir`.
    #[must_use]
    pub const fn new(program: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            program,
            program_args: Vec::new(),
            js_runtime: None,
            ffmpeg_dir: None,
            ca_file: None,
            cache_dir,
            temp_dir: None,
        }
    }

    fn env(&self) -> Vec<(OsString, OsString)> {
        let Some(dir) = &self.temp_dir else {
            return Vec::new();
        };
        ["TEMP", "TMP", "TMPDIR"]
            .into_iter()
            .map(|name| (name.into(), dir.as_os_str().to_owned()))
            .collect()
    }
}

/// How one run reaches the sites.
enum Connection<'a> {
    /// yt-dlp's own clients, through the configured proxy.
    Direct(EffectiveNetwork),
    /// A browser's extension, through the bridge.
    Bridge {
        endpoint: &'a BridgeEndpoint,
        peer: Option<&'a str>,
    },
}

impl Connection<'_> {
    const fn is_direct(&self) -> bool {
        matches!(self, Self::Direct(_))
    }
}

/// yt-dlp as a resolver and a fetcher; clones share one configuration.
#[derive(Clone)]
pub struct YtDlp(Arc<Inner>);

struct Inner {
    runner: Arc<dyn ProcessRunner>,
    engine: Engine,
    fixed: Vec<OsString>,
    direct: Option<Arc<dyn Fetcher>>,
    network: SharedNetwork,
}

impl YtDlp {
    /// Runs `engine` through `runner`.
    #[must_use]
    pub fn new(runner: Arc<dyn ProcessRunner>, engine: Engine) -> Self {
        Self::build(runner, engine, None, SharedNetwork::default())
    }

    /// As `new`, and hands a plan of one plain https file to `direct`, which can fetch it over
    /// several connections; yt-dlp takes over when that fails.
    #[must_use]
    pub fn with_direct(
        runner: Arc<dyn ProcessRunner>,
        engine: Engine,
        direct: Arc<dyn Fetcher>,
    ) -> Self {
        Self::build(runner, engine, Some(direct), SharedNetwork::default())
    }

    /// As `with_direct`, reading live proxy and browser cookie settings from `network`.
    #[must_use]
    pub fn with_network(
        runner: Arc<dyn ProcessRunner>,
        engine: Engine,
        direct: Option<Arc<dyn Fetcher>>,
        network: SharedNetwork,
    ) -> Self {
        Self::build(runner, engine, direct, network)
    }

    fn build(
        runner: Arc<dyn ProcessRunner>,
        engine: Engine,
        direct: Option<Arc<dyn Fetcher>>,
        network: SharedNetwork,
    ) -> Self {
        let fixed = args::fixed(&engine);
        Self(Arc::new(Inner {
            runner,
            engine,
            fixed,
            direct,
            network,
        }))
    }

    /// How a step on `route` reaches the sites. A browser route fails at once when no browser
    /// can take it, except a toolbar click's own browser, which the bridge waits for.
    fn connection<'a>(&'a self, route: &'a DownloadRoute) -> Result<Connection<'a>, Failure> {
        if !route.is_browser() {
            return Ok(Connection::Direct(self.0.network.effective()));
        }
        let unavailable = |why: &str| Failure::new(FailureKind::BridgeUnavailable, why);
        let endpoint = self
            .0
            .network
            .bridge()
            .ok_or_else(|| unavailable("this run has no browser bridge"))?;
        let peer = route.peer_id();
        if peer.is_none() && !self.0.network.has_connected_browser() {
            return Err(unavailable("no browser extension connected"));
        }
        Ok(Connection::Bridge { endpoint, peer })
    }

    /// The plan's one plain file through the direct fetcher; `None` lets yt-dlp fetch.
    fn fetch_direct(
        &self,
        request: &FetchRequest<'_>,
        info_json: &Path,
        impersonate: bool,
        progress: &dyn ProgressSink,
        cancel: &Cancel,
    ) -> Option<Result<PathBuf, Failure>> {
        if self.0.network.effective().proxy.is_socks() {
            return None;
        }
        let direct = self.0.direct.as_ref()?;
        let url = plain::plain_url(request.plan, info_json, impersonate)?;
        let source = Source::Direct { url };
        let attempt = FetchRequest {
            plan: request.plan,
            source: &source,
            work_dir: request.work_dir,
            route: request.route,
        };
        match direct.fetch(attempt, progress, cancel) {
            Ok(file) => Some(Ok(file)),
            Err(failure) if cancel.is_cancelled() => Some(Err(failure)),
            Err(_) => None,
        }
    }

    fn run(
        &self,
        step_args: Vec<OsString>,
        connection: &Connection<'_>,
        cwd: &Path,
        cancel: &Cancel,
        mut on_progress: impl FnMut(Event),
    ) -> Result<Run, Failure> {
        let Inner { engine, fixed, .. } = &*self.0;
        let net_args = match connection {
            Connection::Direct(effective) => args::network(effective),
            Connection::Bridge { endpoint, .. } => args::bridge(endpoint),
        };
        let mut args = Vec::with_capacity(
            engine.program_args.len() + fixed.len() + net_args.len() + step_args.len(),
        );
        args.extend(engine.program_args.iter().cloned());
        args.extend(fixed.iter().cloned());
        args.extend(net_args);
        args.extend(step_args);
        let spec = ProcSpec {
            program: engine.program.clone(),
            args,
            cwd: Some(cwd.to_owned()),
            env: child_env(engine, connection),
            low_priority: false,
        };
        let mut lines = self.0.runner.spawn(&spec, cancel)?;
        let mut buf = Vec::with_capacity(256);
        let mut tail = VecDeque::with_capacity(TAIL_LINES);
        while lines.next_line(&mut buf).map_err(pipe_failure)? {
            match progress::parse(&buf) {
                Some(event) => on_progress(event),
                None if buf.is_empty() => {}
                None => {
                    if tail.len() == TAIL_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(String::from_utf8_lossy(&buf).into_owned());
                }
            }
        }
        let exit = lines.wait().map_err(pipe_failure)?;
        Ok(Run {
            exit,
            tail: tail.into(),
        })
    }
}

struct Run {
    exit: Exit,
    tail: Vec<String>,
}

impl Run {
    fn check(self, step: Step, cancel: &Cancel) -> Result<(), Failure> {
        if self.exit.success() {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(Failure::internal("cancelled"));
        }
        let kind = failure::classify(&self.tail, self.exit.code, step);
        let detail = if self.tail.is_empty() {
            format!("yt-dlp exited with {:?}", self.exit.code)
        } else {
            redact_secrets(&self.tail.join("\n"))
        };
        Err(Failure::new(kind, detail))
    }
}

fn child_env(engine: &Engine, connection: &Connection<'_>) -> Vec<(OsString, OsString)> {
    let mut env = engine.env();
    let net = match connection {
        Connection::Direct(net) => net,
        Connection::Bridge { endpoint, peer } => {
            env.push(("PASTEGRAB_BRIDGE_URL".into(), endpoint.url.clone().into()));
            env.push((
                "PASTEGRAB_BRIDGE_TOKEN".into(),
                endpoint.token.clone().into(),
            ));
            if let Some(peer) = peer {
                env.push(("PASTEGRAB_BRIDGE_PEER".into(), (*peer).into()));
            }
            // ffmpeg reads these: sent to the bridge, which refuses to proxy, it fails rather
            // than reach a site directly.
            for name in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
                env.push((name.into(), endpoint.url.clone().into()));
            }
            return env;
        }
    };
    if net.proxy.is_direct() {
        for name in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "http_proxy",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            env.push((name.into(), OsString::new()));
        }
    } else if let Some(url) = net.proxy.url().filter(|u| u.is_http()) {
        // ffmpeg reads `http_proxy` for HLS and section downloads, ignoring Windows registry settings.
        for name in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
            env.push((name.into(), url.as_str().into()));
        }
    }
    env
}

impl Resolver for YtDlp {
    fn accepts(&self, link: &Link) -> bool {
        // Playlists wait for item selection.
        !matches!(link.kind, LinkKind::Playlist | LinkKind::Channel)
    }

    fn supports_route(&self, _: &DownloadRoute) -> bool {
        true
    }

    fn resolve(&self, request: ProbeRequest<'_>, cancel: &Cancel) -> Result<Resolved, Failure> {
        let work_dir = request.work_dir;
        let connection = self.connection(request.route)?;
        // A browser sends its own headers, so impersonation only means something directly.
        let impersonate = request.impersonate && connection.is_direct();
        fs::create_dir_all(work_dir).map_err(|e| io_failure(&e, "creating the probe folder"))?;
        let summary = work_dir.join(args::SUMMARY);
        remove_stale(&summary)?;
        let probe = args::probe(request.link, work_dir, impersonate);
        self.run(probe, &connection, work_dir, cancel, |_| {})?
            .check(Step::Probe, cancel)?;
        let text = fs::read(&summary).map_err(|e| io_failure(&e, "reading the summary"))?;
        let entries = text
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .count();
        if entries > 1 {
            let detail = format!("{entries} videos on one page");
            return Err(Failure::new(FailureKind::Unsupported, detail));
        }
        let info =
            summary::parse(&text).map_err(|e| Failure::internal(format!("the summary: {e}")))?;
        Ok(Resolved {
            info,
            source: Source::Engine {
                info_json: work_dir.join(args::INFO_JSON),
                impersonate,
            },
        })
    }
}

impl Fetcher for YtDlp {
    fn accepts(&self, source: &Source) -> bool {
        matches!(source, Source::Engine { .. })
    }

    fn supports_route(&self, _: &DownloadRoute) -> bool {
        true
    }

    fn fetch(
        &self,
        request: FetchRequest<'_>,
        progress: &dyn ProgressSink,
        cancel: &Cancel,
    ) -> Result<PathBuf, Failure> {
        let Source::Engine {
            info_json,
            impersonate,
        } = request.source
        else {
            return Err(Failure::internal("not a yt-dlp source"));
        };
        let work = request.work_dir;
        let connection = self.connection(request.route)?;
        let impersonate = *impersonate && connection.is_direct();
        fs::create_dir_all(work).map_err(|e| io_failure(&e, "creating the work folder"))?;
        if connection.is_direct()
            && let Some(fetched) =
                self.fetch_direct(&request, info_json, impersonate, progress, cancel)
        {
            // With browser login the info JSON carries cookies in every format's headers.
            let _ = fs::remove_file(info_json);
            return fetched;
        }
        let result = work.join(args::RESULT);
        remove_stale(&result)?;
        let expected = request.plan.expected_bytes;
        let mut tally = Tally::default();
        let fetch = args::fetch(request.plan, info_json, work, impersonate);
        self.run(fetch, &connection, work, cancel, |event| match event {
            Event::Download(sample) => {
                progress.report(Phase::Download, tally.add(sample, expected));
            }
            Event::Merge => progress.report(Phase::Merge, Progress::default()),
            Event::Other => {}
        })?
        .check(Step::Fetch, cancel)?;
        let named =
            fs::read_to_string(&result).map_err(|e| io_failure(&e, "reading the result"))?;
        let file = named
            .lines()
            .rfind(|line| !line.is_empty())
            .map(PathBuf::from)
            .filter(|file| file.is_file())
            .ok_or_else(|| Failure::internal(format!("yt-dlp named no file: {named:?}")))?;
        // With browser login the info JSON carries cookies in every format's headers.
        let _ = fs::remove_file(info_json);
        let _ = fs::remove_file(&result);
        Ok(file)
    }
}

fn remove_stale(path: &Path) -> Result<(), Failure> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_failure(&e, "clearing old output")),
        _ => Ok(()),
    }
}

fn io_failure(e: &io::Error, doing: &str) -> Failure {
    let kind = if e.kind() == io::ErrorKind::StorageFull {
        FailureKind::DiskFull
    } else {
        FailureKind::Internal
    };
    Failure::new(kind, format!("{doing}: {e}"))
}

#[expect(clippy::needless_pass_by_value, reason = "used with map_err")]
fn pipe_failure(e: io::Error) -> Failure {
    Failure::internal(format!("reading yt-dlp's output: {e}"))
}
