//! Child processes and file moves behind the ports. `unsafe` lives only in `sys`.

mod files;
mod log;
mod process;
mod sys;

pub use files::LocalFiles;
pub use log::FileLog;
pub use process::LocalRunner;

/// Active OS proxy (Windows `WinINET` registry on Windows, proxy env vars elsewhere).
#[must_use]
pub fn system_proxy() -> Option<pastegrab_domain::network::ProxyUrl> {
    sys::system_proxy()
}

/// Browsers installed on this PC, with the OS default browser first.
#[must_use]
pub fn detected_browsers() -> Vec<pastegrab_domain::network::DetectedBrowser> {
    sys::detected_browsers()
}

/// Active GPU adapter names reported by the OS (empty when unavailable).
#[must_use]
pub fn gpu_names() -> Vec<String> {
    sys::gpu_names()
}

/// The 8.3 form of an existing path on Windows, for children that open paths through the ANSI
/// code page. Elsewhere, and on volumes without short names, the path itself.
#[must_use]
pub fn short_path(path: &std::path::Path) -> std::path::PathBuf {
    sys::short_path(path)
}

/// Loads DLLs from System32 only, so one planted next to a download never loads.
///
/// # Errors
///
/// Windows refusing the setting.
pub fn harden_dll_search() -> std::io::Result<()> {
    sys::harden_dll_search()
}
