//! Everything that calls Win32, and the only place in this crate where `unsafe` is allowed.

#![allow(unsafe_code)]

mod bridge;
mod dpi;
mod extension;
mod fade;
mod failure;
mod instance;
mod rows;
mod settings;
mod shell;
mod taskbar;
mod tray;
mod tutorial;
mod window;

pub use bridge::WinView;
pub use dpi::{enable as enable_dpi, for_primary as primary_dpi};
pub use instance::{Instance, claim, window_open};
pub use shell::{alert, ask, downloads_folder, inform, screen_height, videos_folder};
pub use window::{Startup, run};
