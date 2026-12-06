//! Every string the person sees, one `Strings` per language. A language that misses a field
//! doesn't compile, and messages with numbers are functions.

#![forbid(unsafe_code)]

mod ru;

pub use ru::RU;

/// The text of one language.
#[derive(Debug)]
pub struct Strings {
    /// The hint inside the empty link field.
    pub paste_hint: &'static str,
    /// The button beside the link field.
    pub analyze: &'static str,
    /// The card's main button.
    pub download: &'static str,
    /// Before the destination folder.
    pub save_to: &'static str,
    /// The button that picks another folder.
    pub change_folder: &'static str,
    /// The button that drops finished, failed and cancelled jobs from the list.
    pub clear: &'static str,
    /// The button that replays the first-run guide.
    pub help: &'static str,
    /// The button beside «?» and the menu it opens.
    pub main_menu: MainMenu,
    /// Saving the browser extension where a browser can load it from.
    pub extension: Extension,
    /// The job list's columns.
    pub columns: Columns,
    /// The job list's right-click menu.
    pub menu: Menu,
    /// Inline buttons on rows.
    pub row_actions: RowActions,
    /// A paste without a link.
    pub no_links: &'static str,
    /// Profile names, in the format list's order.
    pub profiles: [&'static str; 6],
    /// The detail line under each profile, in the same order.
    pub profile_details: [&'static str; 6],
    /// A job's state.
    pub states: States,
    /// Hint on the second line of a row waiting for the download button.
    pub ready_hint: &'static str,
    /// Short failure titles, one line each.
    pub failures: Failures,
    /// Short actionable hints on the second line of failed rows.
    pub failure_hints: Failures,
    /// The failure details («Почему?») dialog.
    pub failure_dialog: FailureDialog,
    /// Fragment inputs on the preview card.
    pub fragment: Fragment,
    /// Update-ready and just-updated banners.
    pub banner: Banner,
    /// Why the chosen profile finds nothing in this source.
    pub no_plan: NoPlan,
    /// "about 1.8 GB" from estimated bytes.
    pub size: fn(u64) -> String,
    /// "1.8 GB" from exact bytes on disk.
    pub exact_size: fn(u64) -> String,
    /// "2.1 MB/s" from bytes per second.
    pub speed: fn(u64) -> String,
    /// "2:41:04" from seconds.
    pub duration: fn(u32) -> String,
    /// After the first title when several videos wait: "and 2 more".
    pub more: fn(usize) -> String,
    /// The window's title.
    pub window_title: &'static str,
    /// When the launcher finds no version to start, above the technical reason.
    pub cannot_start: &'static str,
    /// The tray notification for a job that ended while the window was in the background.
    pub notices: Notices,
    /// The installer.
    pub setup: Setup,
    /// `pastegrab.exe --uninstall`, from Programs and Features.
    pub uninstall: Uninstall,
    /// The five-step first-run guide.
    pub tutorial: Tutorial,
    /// The tray menu and close confirmation.
    pub tray: Tray,
    /// The Settings dialog and its update controls.
    pub settings: SettingsDialog,
}

/// The main window's menu button and its items.
#[derive(Debug)]
pub struct MainMenu {
    /// The button that opens the menu.
    pub button: &'static str,
    /// Opens the Settings dialog.
    pub settings: &'static str,
    /// Saves the browser extension into Downloads.
    pub extension: &'static str,
}

/// Saving the browser extension into Downloads, and how to add it to a browser.
#[derive(Debug)]
pub struct Extension {
    /// The folder written into Downloads.
    pub folder: &'static str,
    /// The title of the message after saving.
    pub title: &'static str,
    /// Where the folder went and how to load it into a browser.
    pub steps: &'static str,
    /// Why saving failed.
    pub failed: fn(&str) -> String,
}

/// Text for the system tray menu.
#[derive(Debug)]
pub struct Tray {
    /// Brings the parked window back.
    pub open: &'static str,
    /// Closes pastegrab for good.
    pub exit: &'static str,
    /// Confirmation before closing while downloads are running.
    pub close_busy: &'static str,
}

/// Text for the Settings dialog.
#[derive(Debug)]
pub struct SettingsDialog {
    /// The dialog window title.
    pub title: &'static str,
    /// Tab titles in order: general, network, updates.
    pub tabs: [&'static str; 3],
    /// Checkbox for automatic clipboard link pickup on window focus.
    pub clipboard: &'static str,
    /// Checkbox for hiding the window to the tray instead of exiting.
    pub close_to_tray: &'static str,
    /// Checkbox for anonymized hardware telemetry (OS, CPU, GPU).
    pub telemetry: &'static str,
    /// Label before the default video height cap dropdown.
    pub quality: &'static str,
    /// Choices in the quality dropdown: auto, 480p, 720p, 1080p, unlimited.
    pub qualities: [&'static str; 5],
    /// Label before the parallel downloads dropdown.
    pub downloads: &'static str,
    /// Group heading for network, proxy and browser login.
    pub network_heading: &'static str,
    /// Label before the proxy mode dropdown.
    pub proxy_mode: &'static str,
    /// Choices in the proxy mode dropdown: system, direct, manual.
    pub proxy_modes: [&'static str; 3],
    /// Label before the manual proxy address input.
    pub proxy_address: &'static str,
    /// Cue banner inside the proxy address input.
    pub proxy_hint: &'static str,
    /// Status line when Windows system proxy is active.
    pub proxy_system_active: fn(&str) -> String,
    /// Status line when no Windows system proxy is set.
    pub proxy_system_none: &'static str,
    /// Status line when direct mode is selected.
    pub proxy_direct_note: &'static str,
    /// Hint shown when a SOCKS proxy is entered.
    pub proxy_socks_note: &'static str,
    /// Hint shown when an HTTP/HTTPS proxy is entered.
    pub proxy_http_note: &'static str,
    /// Validation error when manual proxy text cannot be parsed.
    pub proxy_invalid: &'static str,
    /// Label before the browser cookies dropdown.
    pub browser: &'static str,
    /// Option that disables reading browser cookies.
    pub browser_none: &'static str,
    /// Option that automatically picks the default detected browser.
    pub browser_auto: &'static str,
    /// Auto option when a default browser name was detected.
    pub browser_auto_named: fn(&str) -> String,
    /// Suffix marking the OS default browser in the dropdown.
    pub browser_default_tag: fn(&str) -> String,
    /// Note shown when no supported browser profiles were found on the PC.
    pub browser_none_found: &'static str,
    /// Short explanation under the browser dropdown.
    pub browser_note: &'static str,
    /// Label before the dropdown for downloading through a browser's extension.
    pub bridge_mode: &'static str,
    /// Choices in that dropdown: when a site refuses, always, never.
    pub bridge_modes: [&'static str; 3],
    /// Which browsers' extensions are connected now.
    pub bridge_connected: fn(&str) -> String,
    /// Shown while no browser's extension is connected.
    pub bridge_disconnected: &'static str,
    /// What going through the browser gives, and what it needs.
    pub bridge_note: &'static str,
    /// Button that saves the browser extension into Downloads.
    pub bridge_extension: &'static str,
    /// Group heading for updates.
    pub updates_heading: &'static str,
    /// Checkbox for daily automatic update checks.
    pub auto_update: &'static str,
    /// Checkbox for update sound, Windows notification and banner.
    pub update_notifications: &'static str,
    /// Current version line from the version string.
    pub version: fn(&str) -> String,
    /// Current version line marked outdated when a newer version is available.
    pub version_outdated: fn(&str) -> String,
    /// Last update check line from a formatted timestamp or fallback.
    pub last_checked: fn(&str) -> String,
    /// Last downloaded/installed update line from a formatted timestamp or fallback.
    pub last_downloaded: fn(&str) -> String,
    /// Fallback when updates have not been checked yet.
    pub never: &'static str,
    /// Fallback when a timestamp is unavailable.
    pub unknown: &'static str,
    /// Status while checking or downloading an update.
    pub checking: &'static str,
    /// Status when no newer version exists.
    pub up_to_date: &'static str,
    /// Status when a newer version is downloaded and staged.
    pub ready: fn(&str) -> String,
    /// Status when checking or staging failed.
    pub failed: &'static str,
    /// Status when running outside an installed layout.
    pub not_installed: &'static str,
    /// Button that checks GitHub immediately.
    pub check_now: &'static str,
    /// Button that restarts into the staged update.
    pub restart_update: &'static str,
    /// Confirmation before restarting into an update while downloads run.
    pub restart_busy: &'static str,
    /// Saves settings and closes the dialog.
    pub save: &'static str,
    /// Discards changes and closes the dialog.
    pub cancel: &'static str,
}

/// Text for the five-step first-run guide.
#[derive(Debug)]
pub struct Tutorial {
    /// "Шаг 1 из 5" from the 1-based step and total count.
    pub step: fn(usize, usize) -> String,
    /// The five steps, in order.
    pub steps: [&'static str; 5],
    /// Moves to the previous step.
    pub back: &'static str,
    /// Moves to the next step.
    pub next: &'static str,
    /// Closes the guide from the last step.
    pub done: &'static str,
    /// Closes the guide from any step.
    pub skip: &'static str,
}

/// Text for the «Почему не скачалось» details dialog.
#[derive(Debug)]
pub struct FailureDialog {
    /// Window title.
    pub title: &'static str,
    /// Detailed plain-language advice for each failure kind.
    pub advice: Failures,
    /// Allowed countries line when yt-dlp reports geo-restriction targets.
    pub available_in: fn(&str) -> String,
    /// Label above the scrubbed technical log box.
    pub details_heading: &'static str,
    /// Retries the failed job.
    pub retry: &'static str,
    /// Opens Settings to adjust proxy or browser cookies.
    pub settings: &'static str,
    /// Retries the job through a browser whose extension is connected.
    pub via_browser: &'static str,
    /// Copies the scrubbed diagnostic report to the clipboard.
    pub copy_report: &'static str,
    /// Confirmation shown after copying the report.
    pub copied: &'static str,
    /// Closes the dialog.
    pub close: &'static str,
}

/// Text for the preview card's fragment timecode inputs.
#[derive(Debug)]
pub struct Fragment {
    /// Label before the inputs.
    pub label: &'static str,
    /// Label before the start input.
    pub from: &'static str,
    /// Label before the end input.
    pub to: &'static str,
    /// Placeholder timecode.
    pub hint: &'static str,
    /// Note when both inputs are empty.
    pub whole: &'static str,
    /// Note showing the selected fragment length.
    pub range_len: fn(&str) -> String,
    /// Note when the entered range is invalid.
    pub invalid: &'static str,
}

/// Text for in-window update banners and the "What's new" notice.
#[derive(Debug)]
pub struct Banner {
    /// Shown when a newer version is staged and ready to restart into.
    pub update_ready: fn(&str) -> String,
    /// Button that restarts into the staged update.
    pub update_now: &'static str,
    /// Dismisses the update-ready banner until next start.
    pub later: &'static str,
    /// Shown once after the app starts on a newly updated version.
    pub just_updated: fn(&str) -> String,
    /// Opens the release highlights dialog.
    pub whats_new: &'static str,
    /// Dismisses the just-updated banner.
    pub dismiss: &'static str,
    /// Title of the release highlights dialog.
    pub whats_new_title: fn(&str) -> String,
    /// Plain-language bullet list of changes in this version.
    pub whats_new_body: &'static str,
    /// Compact version label in the main window footer.
    pub version_badge: fn(&str) -> String,
    /// Compact version label marked outdated in the main window footer.
    pub version_badge_outdated: fn(&str) -> String,
}

/// The uninstaller's text.
#[derive(Debug)]
pub struct Uninstall {
    /// The title of its message boxes.
    pub title: &'static str,
    /// The question, with what goes and what stays.
    pub ask: &'static str,
    /// While the window is open.
    pub close_first: &'static str,
    /// When everything is gone.
    pub done: &'static str,
    /// Before the error when something stayed.
    pub failed: &'static str,
}

/// Tray notification headings; the video's title goes under them.
#[derive(Debug)]
pub struct Notices {
    /// The file is in place.
    pub done: &'static str,
    /// The job stopped with a failure, whose line follows the title.
    pub failed: &'static str,
    /// Small Windows notification title when a newer version is available.
    pub update_title: &'static str,
    /// Small Windows notification body from the new version string.
    pub update_body: fn(&str) -> String,
}

/// The installer's text.
#[derive(Debug)]
pub struct Setup {
    /// The window title.
    pub title: &'static str,
    /// The question on the first page.
    pub ask: &'static str,
    /// The size and folder under the question, from "about 248 MB" and the folder.
    pub where_to: fn(&str, &str) -> String,
    /// The button that starts the install.
    pub install: &'static str,
    /// The heading while files unpack.
    pub installing: &'static str,
    /// The line under it.
    pub unpacking: &'static str,
    /// The heading when it worked.
    pub done: &'static str,
    /// Where the shortcuts and the folder are, under it.
    pub done_where: fn(&str) -> String,
    /// The button that starts the installed program.
    pub open: &'static str,
    /// The shortcut's tooltip.
    pub shortcut: &'static str,
    /// The heading when it failed.
    pub failed: &'static str,
    /// The advice under the error.
    pub failed_advice: &'static str,
    /// A 32-bit Windows.
    pub needs_64_bit: &'static str,
    /// Windows 7 or older.
    pub needs_windows_8: &'static str,
    /// A build of the installer without the program's files.
    pub empty: &'static str,
    /// The line under the heading while the VC++ redistributable runs.
    pub runtime: &'static str,
    /// The line under the heading while the self-test runs.
    pub checking: &'static str,
    /// The heading when the install worked but a tool failed its self-test.
    pub done_broken: &'static str,
    /// The button that shows the report.
    pub details: &'static str,
    /// The report under that button.
    pub report: Report,
}

/// Setup's report about the PC and its self-test.
#[derive(Debug)]
pub struct Report {
    /// The Windows line from the version's name and the build.
    pub windows: fn(&str, &str) -> String,
    /// The CPU line from its name, threads and features.
    pub cpu: fn(&str, u32, &str) -> String,
    /// Installed memory from MiB.
    pub memory: fn(u64) -> String,
    /// Free space in MiB and whether the system disk spins.
    pub disk: fn(u64, Option<bool>) -> String,
    /// The screen in pixels.
    pub screen: fn(u32, u32) -> String,
    /// A tool that answered, from its name with version and tenths of a second.
    pub works: fn(&str, u64) -> String,
    /// The test encode, from tenths of a second.
    pub encode: fn(u64) -> String,
    /// A tool that failed, from its name and the reason.
    pub broken: fn(&str, &str) -> String,
    /// The defaults, from downloads at once and the x264 preset.
    pub tuning: fn(u8, &str) -> String,
    /// Windows lacks the runtime the Python under yt-dlp needs.
    pub no_ucrt: &'static str,
}

/// The job list's columns.
#[derive(Debug)]
pub struct Columns {
    /// The title.
    pub title: &'static str,
    /// The state and progress.
    pub state: &'static str,
}

/// The job list's right-click menu.
#[derive(Debug)]
pub struct Menu {
    /// Opens the finished file.
    pub open: &'static str,
    /// Shows the file in its folder.
    pub show_in_folder: &'static str,
    /// Starts a failed or cancelled job again.
    pub retry: &'static str,
    /// Opens the failure details dialog.
    pub details: &'static str,
    /// Stops a job.
    pub cancel: &'static str,
}

/// Inline buttons on rows.
#[derive(Debug)]
pub struct RowActions {
    /// Opens the finished file.
    pub open: &'static str,
    /// Opens the folder with the file selected.
    pub folder: &'static str,
    /// Retries a failed or cancelled job.
    pub retry: &'static str,
    /// Opens the failure explanation dialog.
    pub why: &'static str,
}

/// A job's state as one word or two.
#[derive(Debug)]
pub struct States {
    /// Waiting for its turn.
    pub queued: &'static str,
    /// The site is being asked about the link.
    pub probing: &'static str,
    /// Probed, waiting for the download button.
    pub ready: &'static str,
    /// Bytes coming in.
    pub downloading: &'static str,
    /// Video and sound joined into one file.
    pub merging: &'static str,
    /// ffmpeg at work.
    pub converting: &'static str,
    /// The file is in place.
    pub done: &'static str,
    /// Held by the person.
    pub paused: &'static str,
    /// Stopped by the person.
    pub cancelled: &'static str,
}

/// One line per failure kind.
#[derive(Debug)]
#[expect(
    missing_docs,
    reason = "each field is the failure kind of the same name"
)]
pub struct Failures {
    pub engine_outdated: &'static str,
    pub bot_wall: &'static str,
    pub bot_check: &'static str,
    pub needs_login: &'static str,
    pub unavailable: &'static str,
    pub geo_blocked: &'static str,
    pub drm_protected: &'static str,
    pub proxy_error: &'static str,
    pub bridge_unavailable: &'static str,
    pub not_started: &'static str,
    pub unsupported: &'static str,
    pub expired: &'static str,
    pub network: &'static str,
    pub disk_full: &'static str,
    pub tool_broken: &'static str,
    pub no_format: &'static str,
    pub internal: &'static str,
}

/// Why a profile can't be met.
#[derive(Debug)]
#[expect(missing_docs, reason = "each field is the plan error of the same name")]
pub struct NoPlan {
    pub no_usable_format: &'static str,
    pub no_video: &'static str,
    pub no_audio: &'static str,
}
