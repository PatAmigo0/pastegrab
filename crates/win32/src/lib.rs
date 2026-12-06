//! pastegrab's window over Win32. `text` turns the board into the person's words and builds
//! everywhere; the window itself exists only on Windows.

#[cfg_attr(not(windows), allow(dead_code, reason = "the window uses it"))]
mod cell;
#[cfg_attr(not(windows), allow(dead_code, reason = "the window uses it"))]
mod motion;
#[cfg_attr(not(windows), allow(dead_code, reason = "the window uses it"))]
mod text;
pub mod update;

#[cfg(windows)]
mod sys;

pub use update::{UnavailableUpdater, UpdateControl, UpdateInfo, UpdateState};

#[cfg(windows)]
pub use sys::{
    Instance, Startup, WinView, alert, ask, claim, downloads_folder, enable_dpi, inform,
    primary_dpi, run, screen_height, videos_folder, window_open,
};
