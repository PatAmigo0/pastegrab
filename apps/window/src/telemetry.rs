//! Light, anonymized per-version hardware snapshot sent once in the background when enabled
//! and when either `[telemetry]` or `[telegram]` secrets were compiled into the release.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use pastegrab_app::network::SharedNetwork;
use pastegrab_deploy::machine;
use pastegrab_deploy::telemetry::{TelemetryReport, already_sent, install_id, mark_sent};
use pastegrab_domain::network::ProxyMode;
use pastegrab_http::Downloads;
use pastegrab_os::FileLog;

/// Generous timeout for webhook endpoints such as Render Free Tier that spin down when idle.
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(75);
const TELEGRAM_TIMEOUT: Duration = Duration::from_secs(20);

/// Inputs for the optional once-per-version hardware snapshot.
pub struct Config {
    pub data: PathBuf,
    pub dest: PathBuf,
    pub version: String,
    pub dpi: i32,
    pub proxy: ProxyMode,
    pub network: SharedNetwork,
    pub log: FileLog,
    pub enabled: bool,
}

/// Sends one anonymized hardware snapshot for `cfg.version` on a background thread unless
/// disabled, already sent for this version, or built without compiled secrets.
pub fn start(cfg: Config) {
    if !cfg.enabled || already_sent(&cfg.data, &cfg.version) {
        return;
    }
    let webhook = pastegrab_secrets::telemetry();
    let telegram = pastegrab_secrets::telegram();
    if webhook.is_none() && telegram.is_none() {
        return;
    }
    let proxy_mode = match cfg.proxy {
        ProxyMode::System => "system",
        ProxyMode::Direct => "direct",
        ProxyMode::Manual(_) => "manual",
    };
    let _ = thread::Builder::new()
        .name("telemetry".into())
        .spawn(move || {
            let hw = machine::read(&cfg.data)
                .map_or_else(|| pastegrab_deploy::probe(&cfg.dest), |d| d.machine);
            let gpus = pastegrab_os::gpu_names();
            let browsers: Vec<String> = cfg
                .network
                .detected_browsers()
                .into_iter()
                .map(|b| b.id)
                .collect();
            let id = install_id(&cfg.data);
            let report = TelemetryReport::from_machine(
                id,
                cfg.version.clone(),
                Some(&hw),
                gpus,
                cfg.dpi,
                browsers,
                proxy_mode,
            );
            let http = Downloads::with_network(cfg.network);
            let sent = if let Some(ep) = webhook {
                http.post_json(
                    ep.endpoint(),
                    ep.token(),
                    &report.to_json(),
                    WEBHOOK_TIMEOUT,
                )
            } else if let Some(tg) = telegram {
                let url = format!("https://api.telegram.org/bot{}/sendMessage", tg.token());
                http.post_json(
                    &url,
                    None,
                    &report.to_telegram_payload(tg.chat_id()),
                    TELEGRAM_TIMEOUT,
                )
            } else {
                return;
            };
            match sent {
                Ok(()) => {
                    mark_sent(&cfg.data, &cfg.version);
                    cfg.log
                        .write(&format!("telemetry sent for {}", cfg.version));
                }
                Err(e) => {
                    cfg.log.write(&format!("telemetry skipped: {e}"));
                }
            }
        });
}
