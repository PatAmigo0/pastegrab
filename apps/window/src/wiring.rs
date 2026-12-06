use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use pastegrab_app::network::SharedNetwork;
use pastegrab_app::ports::{Phase, ProcessRunner, Progress, SettingsStore, View, ViewUpdate};
use pastegrab_app::queue::{Input, Preferences, Queue, Settings, UpdatePrefs};
use pastegrab_app::runtime::{self, Handle};
use pastegrab_app::steps::Ports;
use pastegrab_deploy::{cleanup, launch, machine};
use pastegrab_domain::job::{JobId, Permits};
use pastegrab_domain::network::NetworkConfig;
use pastegrab_domain::plan::Machine;
use pastegrab_domain::profile::{HeightCap, ProfileKind};
use pastegrab_ffmpeg::{Ffmpeg, Tools};
use pastegrab_http::Direct;
use pastegrab_os::{FileLog, LocalFiles, LocalRunner};
use pastegrab_store::JsonSettings;
use pastegrab_update::Version;
use pastegrab_win32::{Startup, UpdateControl, WinView};
use pastegrab_ytdlp::{Engine, YtDlp};

use crate::bridge::Bridge;

pub fn run() -> ExitCode {
    let _ = pastegrab_os::harden_dll_search();
    if crate::bridge::started_by_browser() {
        return crate::bridge::host();
    }
    pastegrab_win32::enable_dpi();
    if env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--uninstall")
    {
        return crate::uninstall::run();
    }
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            pastegrab_win32::alert(&problem);
            ExitCode::FAILURE
        }
    }
}

#[expect(clippy::too_many_lines, reason = "application composition root")]
fn start() -> Result<(), String> {
    let text = env::args().skip(1).collect::<Vec<_>>().join("\n");
    let Some(instance) = pastegrab_win32::claim(&text) else {
        return Ok(());
    };
    let data = pastegrab_deploy::data_folder().ok_or("LOCALAPPDATA is unset")?;
    let log = FileLog::in_dir(&data.join("logs"));
    let version = env!("CARGO_PKG_VERSION").to_owned();
    let temp = data.join("tmp");
    fs::create_dir_all(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
    let temp = pastegrab_os::short_path(&temp);
    // What setup tuned for this PC; a copy without an install takes the defaults.
    let tuning = machine::read(&data).map_or_default(|deployment| deployment.tuning);
    let settings = JsonSettings::new(data.join("settings.json"));
    let choices = settings.load().unwrap_or_default();
    let proxy = choices.proxy.clone().unwrap_or_default();
    let browser = choices.browser.clone().unwrap_or_default();
    let bridge_mode = choices.bridge.unwrap_or_default();
    let bridge = Bridge::start(&data, &log);
    let network = SharedNetwork::new(
        NetworkConfig {
            proxy: proxy.clone(),
            browser: browser.clone(),
            bridge: bridge_mode,
        },
        Arc::new(pastegrab_os::system_proxy),
        Arc::new(pastegrab_os::detected_browsers),
    );
    let network = match &bridge {
        Some(running) => running.attach(network),
        None => network,
    };
    let bridge_port = bridge
        .as_ref()
        .map_or_else(|| "off".to_owned(), |running| running.port().to_string());
    log.write(&format!(
        "start pastegrab {version}, proxy={proxy:?}, system_proxy={:?}, detected_browsers={}, \
         bridge={bridge_mode:?}, port {bridge_port}",
        network.system_proxy(),
        network.detected_browsers().len(),
    ));
    let ports = build_ports(&data, temp, tuning.preset.name(), settings, network.clone())?;
    let dest = resolve_and_sweep_dest(choices.dest.as_deref(), &data)?;
    let tutorial_seen = choices.tutorial.unwrap_or(0);
    let preferences = build_preferences(&choices, tuning.downloads, proxy, browser);
    let just_updated = is_just_updated(&choices, &version);
    let record_initial_version = choices.last_version.is_none() && !just_updated;

    let app_updater = Arc::new(crate::update::AppUpdater::new(
        data.clone(),
        network.clone(),
    ));
    let staged_update = app_updater.staged_version();
    let updater: Arc<dyn UpdateControl> = app_updater;
    let data_for_update = data.clone();
    let queue = build_queue(&choices, &preferences, dest.clone(), data, tutorial_seen);
    let view = Arc::new(WinView::default());
    let logged_view: Arc<dyn View> = Arc::new(LoggingView {
        inner: Arc::clone(&view),
        log: log.clone(),
    });
    let (core, runtime_thread) = runtime::start(queue, Arc::new(ports), logged_view, false);
    if let Some(running) = &bridge {
        running.connect(&core, &view, &network);
    }
    if record_initial_version {
        let _ = core.send(Input::VersionSeen(version.clone()));
    }
    let stopper = Stopper::new(core.clone(), runtime_thread);
    let shutdown_hook = {
        let stopper = stopper.clone();
        move || stopper.stop()
    };
    let telemetry_cfg = crate::telemetry::Config {
        data: data_for_update.clone(),
        dest: dest.clone(),
        version: version.clone(),
        dpi: pastegrab_win32::primary_dpi(),
        proxy: preferences.proxy.clone(),
        network: network.clone(),
        log: log.clone(),
        enabled: preferences.telemetry,
    };
    let view_for_update = Arc::clone(&view);
    let network_for_update = network.clone();
    let log_for_update = log.clone();
    let auto_check_updates = preferences.updates.auto_check;
    let shown = move || {
        confirm_version();
        if auto_check_updates {
            crate::update::start(data_for_update, network_for_update, move |staged_ver| {
                log_for_update.write(&format!("staged update {staged_ver}"));
                view_for_update.notify_update_ready(staged_ver);
            });
        }
        crate::telemetry::start(telemetry_cfg);
    };
    let recent_log = Arc::new(move |lines| log.recent(lines));
    let restart = pastegrab_win32::run(
        core,
        view,
        Startup {
            dest,
            text,
            tutorial_seen,
            preferences,
            network,
            updater,
            version,
            just_updated,
            staged_update,
            recent_log,
        },
        shown,
        shutdown_hook,
    )?;
    stopper.stop();
    // A relaunched pastegrab writes its own discovery file, which this drop must not remove.
    drop(bridge);
    drop(instance);
    if restart {
        crate::update::relaunch()?;
    }
    Ok(())
}

fn build_ports(
    data: &Path,
    temp: PathBuf,
    x264_preset: &'static str,
    settings: JsonSettings,
    network: SharedNetwork,
) -> Result<Ports, String> {
    let tools_dir = tools_folder()?;
    repair_curl_cffi_metadata(&tools_dir);
    let sidecars = pastegrab_deploy::bundled(&tools_dir)?;
    let engine = Engine {
        program_args: sidecars.ytdlp_args,
        js_runtime: sidecars.js_runtime,
        ffmpeg_dir: Some(sidecars.ffmpeg_dir),
        ca_file: sidecars.ca_file,
        temp_dir: Some(temp),
        ..Engine::new(sidecars.ytdlp, data.join("cache").join("yt-dlp"))
    };
    let tools = Tools {
        ffmpeg: sidecars.ffmpeg,
        ffprobe: sidecars.ffprobe,
        x264_preset,
    };
    let runner: Arc<dyn ProcessRunner> = Arc::new(LocalRunner::new());
    let direct = Direct::with_network(network.clone());
    let ytdlp = YtDlp::with_network(
        Arc::clone(&runner),
        engine,
        Some(Arc::new(direct.clone())),
        network.clone(),
    );
    let ffmpeg = Ffmpeg::new(runner, tools);
    Ok(Ports {
        resolvers: vec![Box::new(direct.clone()), Box::new(ytdlp.clone())],
        fetchers: vec![Box::new(direct), Box::new(ytdlp)],
        probe: Box::new(ffmpeg.clone()),
        transcoder: Box::new(ffmpeg),
        files: Box::new(LocalFiles),
        settings: Some(Box::new(settings)),
        network,
    })
}

fn build_queue(
    choices: &pastegrab_app::ports::Choices,
    preferences: &Preferences,
    dest: PathBuf,
    data: PathBuf,
    tutorial: u32,
) -> Queue {
    Queue::new(Settings {
        profile: choices.profile.unwrap_or(ProfileKind::Video),
        machine: Machine {
            screen_height: pastegrab_win32::screen_height(),
        },
        dest,
        data,
        permits: Permits {
            fetches: usize::from(preferences.downloads),
            ..Permits::DEFAULT
        },
        tutorial,
        clipboard: preferences.clipboard,
        close_to_tray: preferences.close_to_tray,
        height_cap: preferences.height_cap,
        downloads_override: choices.downloads,
        proxy: preferences.proxy.clone(),
        browser: preferences.browser.clone(),
        bridge: preferences.bridge,
        updates: preferences.updates,
        telemetry: preferences.telemetry,
        last_version: choices.last_version.clone(),
    })
}

fn build_preferences(
    choices: &pastegrab_app::ports::Choices,
    tuned_downloads: u8,
    proxy: pastegrab_domain::network::ProxyMode,
    browser: pastegrab_domain::network::BrowserChoice,
) -> Preferences {
    Preferences {
        clipboard: choices.clipboard.unwrap_or(true),
        close_to_tray: choices.close_to_tray.unwrap_or(false),
        height_cap: choices.max_height.unwrap_or(HeightCap::Screen),
        downloads: choices.downloads.map_or(tuned_downloads, |n| n.clamp(1, 4)),
        proxy,
        browser,
        bridge: choices.bridge.unwrap_or_default(),
        updates: UpdatePrefs {
            auto_check: choices.auto_update.unwrap_or(true),
            notify: choices.update_notifications.unwrap_or(true),
        },
        telemetry: choices.telemetry.unwrap_or(true),
    }
}

fn is_just_updated(choices: &pastegrab_app::ports::Choices, version: &str) -> bool {
    let current_ver = version.parse::<Version>().ok();
    let upgraded_legacy = choices.last_version.is_none()
        && (choices.tutorial.is_some() || choices.dest.is_some() || choices.profile.is_some());
    let upgraded_semver = choices
        .last_version
        .as_deref()
        .and_then(|prev| prev.parse::<Version>().ok())
        .zip(current_ver)
        .is_some_and(|(prev, cur)| cur > prev);
    upgraded_legacy || upgraded_semver
}

struct LoggingView {
    inner: Arc<WinView>,
    log: FileLog,
}

impl View for LoggingView {
    fn apply(&self, update: ViewUpdate) {
        match &update {
            ViewUpdate::Failed { id, failure } => {
                self.log.write(&format!(
                    "job {} failed ({:?}): {}",
                    id.0, failure.kind, failure.detail
                ));
            }
            ViewUpdate::Finished { id, file, size } => {
                self.log.write(&format!(
                    "job {} finished: {} ({:?} bytes)",
                    id.0,
                    file.display(),
                    size
                ));
            }
            _ => {}
        }
        self.inner.apply(update);
    }

    fn progress(&self, id: JobId, phase: Phase, progress: Progress) {
        self.inner.progress(id, phase, progress);
    }
}

/// Resolves the destination folder (falling back to Videos) and sweeps leftover temp folders.
fn resolve_and_sweep_dest(saved: Option<&Path>, data: &Path) -> Result<PathBuf, String> {
    let videos = pastegrab_win32::videos_folder()
        .or_else(|| env::home_dir().map(|home| home.join("Videos")));
    let dest = saved
        .filter(|dir| dir.is_dir())
        .map(Path::to_path_buf)
        .or_else(|| videos.clone())
        .ok_or("no Videos folder")?;
    let install_root = env::current_exe()
        .ok()
        .and_then(|exe| launch::root_of(&exe).map(Path::to_path_buf));
    let mut sweep_dests = vec![dest.as_path()];
    if let Some(videos) = videos.as_deref() {
        sweep_dests.push(videos);
    }
    cleanup::sweep_startup(&sweep_dests, data, install_root.as_deref());
    Ok(dest)
}

struct Running<T> {
    core: Handle,
    thread: thread::JoinHandle<T>,
}

#[derive(Clone)]
struct Stopper<T: Send + 'static> {
    inner: Arc<Mutex<Option<Running<T>>>>,
}

impl<T: Send + 'static> Stopper<T> {
    fn new(core: Handle, thread: thread::JoinHandle<T>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(Running { core, thread }))),
        }
    }

    /// Cancels active work and waits briefly for workers to clean their working folders.
    fn stop(&self) {
        let Some(Running { core, thread }) = self
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        else {
            return;
        };
        core.shutdown();
        drop(core);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
        let _ = thread::Builder::new()
            .name("shutdown-wait".into())
            .spawn(move || {
                let _ = thread.join();
                let _ = done_tx.send(());
            });
        let _ = done_rx.recv_timeout(Duration::from_secs(2));
    }
}

/// Ensures `curl_cffi` has `.dist-info/METADATA` so `importlib.metadata.version("curl_cffi")`
/// succeeds when `yt-dlp --impersonate` runs on older setup bundles.
fn repair_curl_cffi_metadata(tools_dir: &Path) {
    let site = tools_dir.join("python").join("site-packages");
    if !site.join("curl_cffi").is_dir() {
        return;
    }
    let has_meta = fs::read_dir(&site).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("curl_cffi-") && n.ends_with(".dist-info"))
                && e.path().join("METADATA").is_file()
        })
    });
    if has_meta {
        return;
    }
    let meta_dir = site.join("curl_cffi-0.17.0.dist-info");
    if fs::create_dir_all(&meta_dir).is_ok() {
        let _ = fs::write(
            meta_dir.join("METADATA"),
            "Metadata-Version: 2.1\r\nName: curl_cffi\r\nVersion: 0.17.0\r\n",
        );
    }
}

/// `tools` beside the `app` folder in an install, or beside the exe in a development copy.
fn tools_folder() -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let root = launch::root_of(&exe)
        .or_else(|| exe.parent())
        .unwrap_or(Path::new("."));
    let tools = root.join("tools");
    tools
        .is_dir()
        .then_some(tools)
        .ok_or_else(|| format!("no tools folder near {}", exe.display()))
}

/// The window opened, which ends this version's trial in the launcher's `state.json`.
fn confirm_version() {
    let Ok(exe) = env::current_exe() else {
        return;
    };
    let (Some(root), Ok(own)) = (
        launch::root_of(&exe),
        env!("CARGO_PKG_VERSION").parse::<Version>(),
    ) else {
        return;
    };
    let Some(mut state) = launch::read_state(root) else {
        return;
    };
    let before = state.clone();
    if state.current() == own {
        state.confirm();
    }
    if state != before {
        let _ = launch::write_state(root, &state);
    }
}
