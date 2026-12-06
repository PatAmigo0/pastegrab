//! Saving the browser extension into Downloads and telling the person how to load it.

use pastegrab_app::network::SharedNetwork;
use pastegrab_i18n::RU;
use windows::Win32::Foundation::HWND;

use super::shell;

/// Saves the extension, explains the browser's steps, then shows the folder in Explorer.
pub(super) fn save_to_downloads(owner: HWND, network: &SharedNetwork) {
    match network.export_extension() {
        Some(Ok(folder)) => {
            shell::inform_owned(owner, RU.extension.title, RU.extension.steps);
            shell::show_in_folder(&folder);
        }
        Some(Err(e)) => shell::inform_owned(
            owner,
            RU.extension.title,
            &(RU.extension.failed)(&e.to_string()),
        ),
        None => {}
    }
}
