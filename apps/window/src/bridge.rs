//! The browser bridge for this run: its files, the native messaging host registration, the
//! loopback server, and the hooks that tie it to the core and the window.

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use pastegrab_app::network::{BridgeEndpoint, SharedNetwork};
use pastegrab_app::queue::Input;
use pastegrab_app::runtime::Handle;
use pastegrab_bridge::{BridgeServer, HOST_NAME, Materialized};
use pastegrab_deploy::launch;
use pastegrab_i18n::RU;
use pastegrab_os::FileLog;
use pastegrab_win32::WinView;

/// The running bridge; dropping it stops the server and removes its discovery file.
pub struct Bridge {
    server: BridgeServer,
    files: Materialized,
}

impl Bridge {
    /// Writes the bridge's files, registers this exe as the browsers' native messaging host and
    /// starts the server. `None`, with the reason in the log, leaves this run without a bridge.
    pub fn start(data: &Path, log: &FileLog) -> Option<Self> {
        let started = (|| {
            let exe = env::current_exe().map_err(|e| format!("no exe path: {e}"))?;
            let files = pastegrab_bridge::materialize(data, &exe)
                .map_err(|e| format!("writing its files: {e}"))?;
            if let Err(e) = pastegrab_os::register_native_messaging(
                HOST_NAME,
                &files.chromium_host_manifest,
                &files.firefox_host_manifest,
            ) {
                log.write(&format!("bridge: registering the native host: {e}"));
            }
            // A browser loads the extension from the saved folder, so it follows each update.
            if let Some(saved) = saved_extension().filter(|dir| dir.join("manifest.json").is_file())
                && let Err(e) = pastegrab_bridge::write_chromium_extension(&saved)
            {
                log.write(&format!("bridge: refreshing the saved extension: {e}"));
            }
            let server = BridgeServer::start(Some(&files.root))
                .map_err(|e| format!("starting its server: {e}"))?;
            Ok::<_, String>(Self { server, files })
        })();
        started
            .inspect_err(|problem| log.write(&format!("bridge off, {problem}")))
            .ok()
    }

    /// The loopback port, for the log.
    pub const fn port(&self) -> u16 {
        self.server.port()
    }

    /// `network` with this bridge: where yt-dlp reaches it, who is connected, and where the
    /// extension gets saved.
    pub fn attach(&self, network: SharedNetwork) -> SharedNetwork {
        let endpoint = BridgeEndpoint {
            url: self.server.url(),
            token: self.server.token().to_owned(),
            plugin_dir: self.files.plugin_dir.clone(),
        };
        let pool = self.server.pool();
        network.with_bridge(
            endpoint,
            Arc::new(move || pool.connected_browsers()),
            Arc::new(save_extension),
        )
    }

    /// Tells the core when browsers come and go, prefers the browser chosen for login, and
    /// hands toolbar clicks to the window.
    pub fn connect(&self, core: &Handle, view: &Arc<WinView>, network: &SharedNetwork) {
        let core = core.clone();
        self.server.set_status_hook(Arc::new(move |connected| {
            let _ = core.send(Input::BridgeStatus(connected));
        }));
        let network = network.clone();
        self.server
            .set_preferred_browser_hook(Arc::new(move || network.preferred_browser_id()));
        let view = Arc::clone(view);
        self.server.set_enqueue_hook(Arc::new(move |request| {
            view.enqueue_from_bridge(request.url, request.peer_id);
        }));
    }
}

/// The folder «Расширение для браузера» saves the extension to, inside Downloads.
fn saved_extension() -> Option<PathBuf> {
    pastegrab_win32::downloads_folder().map(|downloads| downloads.join(RU.extension.folder))
}

fn save_extension() -> io::Result<PathBuf> {
    let folder = saved_extension().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    pastegrab_bridge::write_chromium_extension(&folder)?;
    Ok(folder)
}

/// Whether a browser started this exe as its extension's native messaging host.
pub fn started_by_browser() -> bool {
    let args: Vec<String> = env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    pastegrab_bridge::is_native_host_invocation(&args)
}

/// Relays the extension to the running window until the browser lets go, starting pastegrab
/// when a toolbar click finds it closed.
pub fn host() -> ExitCode {
    let Some(data) = pastegrab_deploy::data_folder() else {
        return ExitCode::FAILURE;
    };
    let folder = pastegrab_bridge::folder(&data);
    match pastegrab_bridge::run_host(&folder, launcher().as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// `pastegrab.exe` in an install, which starts the current version; this exe in a development
/// copy.
fn launcher() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let installed = launch::root_of(&exe)
        .map(|root| root.join("pastegrab.exe"))
        .filter(|path| path.is_file());
    Some(installed.unwrap_or(exe))
}
