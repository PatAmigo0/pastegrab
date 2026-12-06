//! Light, anonymized per-version hardware snapshot (OS, CPU, GPU, RAM, disk, screen/DPI,
//! detected browser IDs, proxy mode name). Contains zero usernames, paths, URLs or credentials.

use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::files::write_whole;
use crate::machine::Machine;

const SENT_FILE: &str = "telemetry-sent";
const ID_FILE: &str = "telemetry-id";

/// Anonymized hardware and environment snapshot sent at most once per version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryReport {
    /// Random 8-hex per-install ID (not derived from username or machine name).
    pub install_id: String,
    /// Running pastegrab version.
    pub version: String,
    /// Windows version and build, e.g. `6.3.9600`.
    pub windows: String,
    /// Whether UCRT was present during setup (`None` when `deploy.json` is absent).
    pub ucrt: Option<bool>,
    /// CPU brand string.
    pub cpu: String,
    /// Logical processor count.
    pub cores: u32,
    /// CPU instruction extensions (`sse4.2`, `avx`, `avx2`).
    pub features: Vec<String>,
    /// Active non-mirroring GPU adapter names.
    pub gpus: Vec<String>,
    /// Installed physical memory in MiB.
    pub ram_mib: u64,
    /// Free space on install drive in MiB.
    pub free_mib: u64,
    /// Whether the system disk spins (`Some(true)` = HDD, `Some(false)` = SSD, `None` = unknown).
    pub hdd: Option<bool>,
    /// Primary screen resolution `(width, height)`.
    pub screen: (u32, u32),
    /// Primary monitor DPI (96, 120, 144, ...).
    pub dpi: i32,
    /// Anonymized detected browser IDs (e.g. `["yandex", "chrome"]`); never paths.
    pub browsers: Vec<String>,
    /// Proxy routing mode (`"system"`, `"direct"`, or `"manual"`); never the proxy address.
    pub proxy_mode: String,
}

impl TelemetryReport {
    /// Builds a snapshot from `machine` (from `deploy.json` or live probe) plus runtime facts.
    #[must_use]
    pub fn from_machine(
        install_id: String,
        version: String,
        machine: Option<&Machine>,
        gpus: Vec<String>,
        dpi: i32,
        browsers: Vec<String>,
        proxy_mode: &str,
    ) -> Self {
        Self {
            install_id,
            version,
            windows: machine.map_or_else(|| "unknown".to_owned(), |m| m.windows.clone()),
            ucrt: machine.map(|m| m.ucrt),
            cpu: machine.map_or_default(|m| m.cpu.clone()),
            cores: machine.map_or(0, |m| m.cores),
            features: machine.map_or_default(|m| m.features.clone()),
            gpus,
            ram_mib: machine.map_or(0, |m| m.ram_mib),
            free_mib: machine.map_or(0, |m| m.free_mib),
            hdd: machine.and_then(|m| m.hdd),
            screen: machine.map_or((0, 0), |m| m.screen),
            dpi,
            browsers,
            proxy_mode: proxy_mode.to_owned(),
        }
    }

    /// Serializes the report as compact JSON for a webhook (e.g. Render or Cloudflare Worker).
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Formats a short readable hardware summary for Telegram.
    #[must_use]
    pub fn to_telegram_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "pastegrab {} (#{})", self.version, self.install_id);
        let ucrt = match self.ucrt {
            Some(true) => "yes",
            Some(false) => "no",
            None => "?",
        };
        let _ = writeln!(out, "OS: Windows {} (UCRT: {ucrt})", self.windows);
        let feats = if self.features.is_empty() {
            "-".to_owned()
        } else {
            self.features.join(", ")
        };
        let cpu = if self.cpu.is_empty() {
            "unknown"
        } else {
            &self.cpu
        };
        let _ = writeln!(out, "CPU: {cpu} ({} cores, {feats})", self.cores);
        let gpus = if self.gpus.is_empty() {
            "unknown".to_owned()
        } else {
            self.gpus.join(", ")
        };
        let _ = writeln!(out, "GPU: {gpus}");
        let disk = match self.hdd {
            Some(true) => "HDD",
            Some(false) => "SSD",
            None => "disk ?",
        };
        let _ = writeln!(
            out,
            "RAM: {} MiB | {disk} ({} MiB free)",
            self.ram_mib, self.free_mib
        );
        let _ = writeln!(
            out,
            "Screen: {}x{} @ {} DPI",
            self.screen.0, self.screen.1, self.dpi
        );
        let browsers = if self.browsers.is_empty() {
            "none".to_owned()
        } else {
            self.browsers.join(", ")
        };
        let _ = write!(out, "Browsers: {browsers} | Proxy: {}", self.proxy_mode);
        out
    }

    /// Serializes a Telegram Bot API `sendMessage` JSON payload for `chat_id`.
    #[must_use]
    pub fn to_telegram_payload(&self, chat_id: i64) -> Vec<u8> {
        #[derive(Serialize)]
        struct Body {
            chat_id: i64,
            text: String,
        }
        serde_json::to_vec(&Body {
            chat_id,
            text: self.to_telegram_text(),
        })
        .unwrap_or_default()
    }
}

/// Returns `true` when telemetry was already sent for `version`.
#[must_use]
pub fn already_sent(data: &Path, version: &str) -> bool {
    fs::read_to_string(data.join(SENT_FILE)).is_ok_and(|saved| saved.trim() == version)
}

/// Records that telemetry succeeded for `version`.
pub fn mark_sent(data: &Path, version: &str) {
    let _ = write_whole(&data.join(SENT_FILE), version.as_bytes());
}

/// Loads or generates a random 8-hex anonymous install ID under `data`.
#[must_use]
pub fn install_id(data: &Path) -> String {
    let path = data.join(ID_FILE);
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() == 8 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return trimmed.to_owned();
        }
    }
    let mut hasher = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    let id = format!("{:08x}", hasher.finish() & 0xFFFF_FFFF);
    let _ = write_whole(&path, id.as_bytes());
    id
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{TelemetryReport, already_sent, install_id, mark_sent};
    use crate::machine::Machine;

    #[test]
    fn report_formats_clean_json_and_telegram_text_without_pii() {
        let machine = Machine {
            windows: "6.3.9600".into(),
            cpu: "Intel(R) Core(TM) i3-3220".into(),
            cores: 4,
            features: vec!["sse4.2".into(), "avx".into()],
            ram_mib: 4096,
            free_mib: 50_000,
            hdd: Some(true),
            screen: (1366, 768),
            ucrt: true,
        };
        let report = TelemetryReport::from_machine(
            "a1b2c3d4".into(),
            "0.4.0".into(),
            Some(&machine),
            vec!["Intel(R) HD Graphics 2500".into()],
            96,
            vec!["yandex".into(), "chrome".into()],
            "system",
        );
        let text = report.to_telegram_text();
        assert!(text.contains("pastegrab 0.4.0 (#a1b2c3d4)"));
        assert!(text.contains("OS: Windows 6.3.9600 (UCRT: yes)"));
        assert!(text.contains("GPU: Intel(R) HD Graphics 2500"));
        assert!(text.contains("Browsers: yandex, chrome | Proxy: system"));

        let parsed: TelemetryReport =
            serde_json::from_slice(&report.to_json()).expect("valid json");
        assert_eq!(parsed, report);
    }

    #[test]
    fn sent_stamp_and_install_id_persist() {
        let dir = std::env::temp_dir().join(format!("pastegrab-telemetry-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");

        assert!(!already_sent(&dir, "0.4.0"));
        mark_sent(&dir, "0.4.0");
        assert!(already_sent(&dir, "0.4.0"));
        assert!(!already_sent(&dir, "0.4.1"));

        let first = install_id(&dir);
        assert_eq!(first.len(), 8);
        assert_eq!(install_id(&dir), first);

        let _ = fs::remove_dir_all(&dir);
    }
}
