//! The person's choices in `settings.json`. A save writes a temporary file, flushes it and
//! renames it over the old one, so a crash leaves the old file or the new one.

#![forbid(unsafe_code)]

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use pastegrab_app::ports::{Choices, SettingsStore};
use pastegrab_domain::network::{BridgeMode, BrowserChoice, ProxyMode, ProxyUrl};
use pastegrab_domain::profile::{HeightCap, ProfileKind};
use serde::{Deserialize, Serialize};

/// `settings.json` in pastegrab's data folder.
#[derive(Debug, Clone)]
pub struct JsonSettings {
    path: PathBuf,
}

impl JsonSettings {
    /// Settings kept at `path`.
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dest: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tutorial: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clipboard: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_to_tray: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_height: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    downloads: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bridge_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_update: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update_notifications: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    telemetry: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_version: Option<String>,
}

impl SettingsStore for JsonSettings {
    fn load(&self) -> Option<Choices> {
        let text = fs::read(&self.path).ok()?;
        // Notepad on Windows 8 saves UTF-8 with a byte order mark.
        let json = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text);
        let saved: Saved = serde_json::from_slice(json).ok()?;
        Some(Choices {
            dest: saved.dest,
            profile: saved.profile.as_deref().and_then(profile),
            tutorial: saved.tutorial,
            clipboard: saved.clipboard,
            close_to_tray: saved.close_to_tray,
            max_height: saved.max_height.as_deref().and_then(parse_height_cap),
            downloads: saved.downloads.filter(|n| (1..=4).contains(n)),
            proxy: parse_proxy(saved.proxy_mode.as_deref(), saved.proxy_url.as_deref()),
            browser: saved.browser.as_deref().and_then(BrowserChoice::parse),
            bridge: saved.bridge_mode.as_deref().and_then(BridgeMode::parse),
            auto_update: saved.auto_update,
            update_notifications: saved.update_notifications,
            telemetry: saved.telemetry,
            last_version: saved.last_version.filter(|v| !v.trim().is_empty()),
        })
    }

    fn save(&self, choices: &Choices) -> io::Result<()> {
        let (proxy_mode, proxy_url) = format_proxy(choices.proxy.as_ref());
        let saved = Saved {
            dest: choices.dest.clone(),
            profile: choices.profile.map(|kind| name(kind).to_owned()),
            tutorial: choices.tutorial,
            clipboard: choices.clipboard,
            close_to_tray: choices.close_to_tray,
            max_height: choices.max_height.map(format_height_cap),
            downloads: choices.downloads.filter(|n| (1..=4).contains(n)),
            proxy_mode,
            proxy_url,
            browser: choices.browser.as_ref().map(|b| b.as_str().to_owned()),
            bridge_mode: choices.bridge.map(|mode| mode.as_str().to_owned()),
            auto_update: choices.auto_update,
            update_notifications: choices.update_notifications,
            telemetry: choices.telemetry,
            last_version: choices.last_version.clone(),
        };
        let json = serde_json::to_vec_pretty(&saved).map_err(io::Error::other)?;
        write_whole(&self.path, &json)
    }
}

fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("tmp");
    let mut file = File::create(&temp)?;
    file.write_all(bytes)?;
    // Flushed before the rename, so a crash leaves the old file or the whole new one.
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}

const NAMES: [(ProfileKind, &str); 6] = [
    (ProfileKind::Video, "video"),
    (ProfileKind::BestQuality, "best"),
    (ProfileKind::Small, "small"),
    (ProfileKind::Audio, "audio"),
    (ProfileKind::AudioMp3, "mp3"),
    (ProfileKind::Analysis, "analysis"),
];

fn name(kind: ProfileKind) -> &'static str {
    NAMES
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("video", |(_, name)| name)
}

fn profile(name: &str) -> Option<ProfileKind> {
    NAMES
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(kind, _)| *kind)
}

fn format_height_cap(cap: HeightCap) -> String {
    match cap {
        HeightCap::Screen => "auto".to_owned(),
        HeightCap::AtMost(height) => height.to_string(),
        HeightCap::Unlimited => "max".to_owned(),
    }
}

fn parse_height_cap(raw: &str) -> Option<HeightCap> {
    match raw {
        "auto" => Some(HeightCap::Screen),
        "max" => Some(HeightCap::Unlimited),
        other => other
            .parse::<u32>()
            .ok()
            .filter(|&h| h > 0)
            .map(HeightCap::AtMost),
    }
}

fn format_proxy(proxy: Option<&ProxyMode>) -> (Option<String>, Option<String>) {
    match proxy {
        None | Some(ProxyMode::System) => (None, None),
        Some(ProxyMode::Direct) => (Some("direct".to_owned()), None),
        Some(ProxyMode::Manual(url)) => (Some("manual".to_owned()), Some(url.as_str().to_owned())),
    }
}

fn parse_proxy(mode: Option<&str>, url: Option<&str>) -> Option<ProxyMode> {
    match mode {
        Some("system") => Some(ProxyMode::System),
        Some("direct") => Some(ProxyMode::Direct),
        Some("manual") => url
            .and_then(|raw| ProxyUrl::parse(raw).ok())
            .map(ProxyMode::Manual),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pastegrab_app::ports::SettingsStore;
    use pastegrab_domain::network::BridgeMode;
    use pastegrab_domain::profile::{HeightCap, ProfileKind};
    use pastegrab_testkit::{TempDir, contract};

    use super::JsonSettings;

    #[test]
    fn json_settings_keep_the_settings_contract() {
        let dir = TempDir::new("store").expect("a temp folder");
        let path = dir.path().join("pastegrab").join("settings.json");
        contract::settings(&JsonSettings::new(path.clone()));
        assert!(!path.with_extension("tmp").exists());
    }

    #[test]
    fn a_broken_file_reads_as_no_choices() {
        let dir = TempDir::new("store-broken").expect("a temp folder");
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ half").expect("a write");
        assert_eq!(JsonSettings::new(path.clone()).load(), None);
        fs::write(
            &path,
            r#"{"profile": "8k", "max_height": "bad", "downloads": 9}"#,
        )
        .expect("a write");
        let unknown = JsonSettings::new(path.clone())
            .load()
            .expect("the rest still reads");
        assert_eq!(unknown.profile, None);
        assert_eq!(unknown.max_height, None);
        assert_eq!(unknown.downloads, None);
        fs::write(
            &path,
            "\u{feff}{\"profile\": \"mp3\", \"max_height\": \"720\", \"downloads\": 3, \"clipboard\": false, \"close_to_tray\": true}",
        )
        .expect("a write");
        let marked = JsonSettings::new(path)
            .load()
            .expect("a byte order mark is fine");
        assert_eq!(marked.profile, Some(ProfileKind::AudioMp3));
        assert_eq!(marked.max_height, Some(HeightCap::AtMost(720)));
        assert_eq!(marked.downloads, Some(3));
        assert_eq!(marked.clipboard, Some(false));
        assert_eq!(marked.close_to_tray, Some(true));
        assert_eq!(marked.bridge, None, "a file from before the bridge");
    }

    #[test]
    fn the_bridge_mode_reads_back_and_an_unknown_one_is_dropped() {
        let dir = TempDir::new("store-bridge").expect("a temp folder");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"bridge_mode": "off"}"#).expect("a write");
        let off = JsonSettings::new(path.clone()).load().expect("choices");
        assert_eq!(off.bridge, Some(BridgeMode::Off));
        fs::write(&path, r#"{"bridge_mode": "sometimes"}"#).expect("a write");
        let unknown = JsonSettings::new(path).load().expect("choices");
        assert_eq!(unknown.bridge, None);
    }
}
