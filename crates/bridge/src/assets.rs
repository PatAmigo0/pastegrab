//! Materializes the bundled yt-dlp networking plugin, Native Messaging host manifests,
//! and ready-to-load Chromium/Firefox extension folders under `<data>/bridge/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID, HOST_NAME};

const BRIDGE_PLUGIN_PY: &str = include_str!("pastegrab_bridge.py");
const EXT_API_JS: &str = include_str!("../../../extension/core/api.js");
const EXT_FETCHER_JS: &str = include_str!("../../../extension/core/fetcher.js");
const EXT_BRIDGE_JS: &str = include_str!("../../../extension/core/bridge.js");
const EXT_ADAPTER_CHROMIUM_JS: &str = include_str!("../../../extension/adapters/chromium.js");
const EXT_ADAPTER_FIREFOX_JS: &str = include_str!("../../../extension/adapters/firefox.js");
const EXT_MANIFEST_CHROMIUM: &str = include_str!("../../../extension/manifests/chromium-mv3.json");
const EXT_MANIFEST_FIREFOX: &str = include_str!("../../../extension/manifests/firefox.json");
const EXT_ICON_16: &[u8] = include_bytes!("../../../extension/icons/icon16.png");
const EXT_ICON_48: &[u8] = include_bytes!("../../../extension/icons/icon48.png");
const EXT_ICON_128: &[u8] = include_bytes!("../../../extension/icons/icon128.png");

/// Paths created under `<data>/bridge/` on startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Materialized {
    /// Root `<data>/bridge/` directory.
    pub root: PathBuf,
    /// Directory passed to yt-dlp's `--plugin-dirs`.
    pub plugin_dir: PathBuf,
    /// Directory containing unpacked `chromium/` and `firefox/` extension folders.
    pub extension_dir: PathBuf,
    /// Native Messaging host manifest for Chromium-family browsers.
    pub chromium_host_manifest: PathBuf,
    /// Native Messaging host manifest for Firefox.
    pub firefox_host_manifest: PathBuf,
}

/// The bridge's folder inside pastegrab's data folder.
#[must_use]
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("bridge")
}

/// Writes the bundled plugin, extension bundles, and Native Messaging manifests if missing or stale.
///
/// # Errors
///
/// File system errors while creating directories or writing files.
pub fn materialize(data_dir: &Path, host_exe: &Path) -> io::Result<Materialized> {
    let root = folder(data_dir);
    // yt-dlp searches each package folder inside a plugin dir, and loads only extractor and
    // postprocessor modules; importing this one registers the request handler.
    let plugin_dir = root.join("plugins");
    let plugin_file = plugin_dir
        .join("pastegrab")
        .join("yt_dlp_plugins")
        .join("extractor")
        .join("pastegrab_bridge.py");
    write_if_changed(&plugin_file, BRIDGE_PLUGIN_PY.as_bytes())?;

    let extension_dir = root.join("extension");
    write_chromium_extension(&extension_dir.join("chromium"))?;
    write_extension_bundle(
        &extension_dir.join("firefox"),
        EXT_MANIFEST_FIREFOX,
        EXT_ADAPTER_FIREFOX_JS,
    )?;

    let chromium_host_manifest = root.join("chromium-host.json");
    let chromium_json = json!({
        "name": HOST_NAME,
        "description": "pastegrab browser bridge",
        "path": host_exe,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")],
    });
    write_if_changed(
        &chromium_host_manifest,
        serde_json::to_vec_pretty(&chromium_json)
            .map_err(io::Error::other)?
            .as_slice(),
    )?;

    let firefox_host_manifest = root.join("firefox-host.json");
    let firefox_json = json!({
        "name": HOST_NAME,
        "description": "pastegrab browser bridge",
        "path": host_exe,
        "type": "stdio",
        "allowed_extensions": [FIREFOX_EXTENSION_ID],
    });
    write_if_changed(
        &firefox_host_manifest,
        serde_json::to_vec_pretty(&firefox_json)
            .map_err(io::Error::other)?
            .as_slice(),
    )?;

    Ok(Materialized {
        root,
        plugin_dir,
        extension_dir,
        chromium_host_manifest,
        firefox_host_manifest,
    })
}

/// Writes the Chromium extension into `dir`, the folder a browser loads unpacked.
///
/// # Errors
///
/// File system errors while creating `dir` or writing its files.
pub fn write_chromium_extension(dir: &Path) -> io::Result<()> {
    write_extension_bundle(dir, EXT_MANIFEST_CHROMIUM, EXT_ADAPTER_CHROMIUM_JS)
}

fn write_extension_bundle(dir: &Path, manifest: &str, adapter_js: &str) -> io::Result<()> {
    write_if_changed(&dir.join("manifest.json"), manifest.as_bytes())?;
    let mut bg = String::with_capacity(
        EXT_API_JS.len() + adapter_js.len() + EXT_FETCHER_JS.len() + EXT_BRIDGE_JS.len() + 4,
    );
    bg.push_str(EXT_API_JS);
    bg.push('\n');
    bg.push_str(adapter_js);
    bg.push('\n');
    bg.push_str(EXT_FETCHER_JS);
    bg.push('\n');
    bg.push_str(EXT_BRIDGE_JS);
    write_if_changed(&dir.join("background.js"), bg.as_bytes())?;
    let icons = dir.join("icons");
    write_if_changed(&icons.join("icon16.png"), EXT_ICON_16)?;
    write_if_changed(&icons.join("icon48.png"), EXT_ICON_48)?;
    write_if_changed(&icons.join("icon128.png"), EXT_ICON_128)?;
    Ok(())
}

fn write_if_changed(path: &Path, content: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|existing| existing == content) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::write_chromium_extension;

    #[test]
    fn the_chromium_extension_lands_whole_in_a_folder_of_any_name() {
        let root = std::env::temp_dir().join(format!("pastegrab-export-{}", std::process::id()));
        let dir = root.join("Расширение pastegrab");
        write_chromium_extension(&dir).unwrap();
        write_chromium_extension(&dir).unwrap();

        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["manifest_version"], 3);
        assert!(manifest["key"].is_string(), "{manifest}");
        assert!(
            fs::read_to_string(dir.join("background.js"))
                .unwrap()
                .contains("connectNative")
        );
        for icon in ["icon16.png", "icon48.png", "icon128.png"] {
            assert!(dir.join("icons").join(icon).is_file(), "{icon}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
