//! «Обновления» tab of the Settings dialog: toggles, version status and manual check.

use pastegrab_app::queue::UpdatePrefs;
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::{BS_AUTOCHECKBOX, BS_PUSHBUTTON, WS_TABSTOP};
use windows::core::w;

use super::{create_child, enable, is_checked, set_checked, set_font, set_text};
use crate::cell::scale;
use crate::update::{UpdateInfo, UpdateState};

const ID_AUTO_UPDATE: i32 = 217;
const ID_UPDATE_NOTIFY: i32 = 218;
const ID_VERSION: i32 = 205;
const ID_CHECKED: i32 = 206;
const ID_DOWNLOADED: i32 = 207;
const ID_STATUS: i32 = 208;
pub(super) const ID_CHECK: i32 = 209;
pub(super) const ID_RESTART: i32 = 210;

pub(super) struct UpdatesPage {
    pub(super) page: HWND,
    pub(super) auto_check: HWND,
    notify: HWND,
    pub(super) version: HWND,
    checked: HWND,
    downloaded: HWND,
    status: HWND,
    pub(super) check: HWND,
    pub(super) restart: HWND,
}

impl UpdatesPage {
    #[expect(clippy::too_many_lines, reason = "flat Win32 tab page layout")]
    pub(super) fn create(
        page: HWND,
        width: i32,
        dpi: i32,
        normal: HFONT,
        bold: HFONT,
        initial: &UpdatePrefs,
    ) -> Self {
        let px = |v: i32| scale(v, dpi);
        let pad = px(16);
        let inner = (width - 2 * pad).max(px(200));
        let check_h = px(24);
        let line_h = px(22);
        let btn_h = px(30);
        let label_style = SS_NOPREFIX.0 | SS_ENDELLIPSIS.0;

        let mut y = px(14);
        let auto_check = create_child(
            page,
            w!("BUTTON"),
            RU.settings.auto_update,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            false,
            ID_AUTO_UPDATE,
            pad,
            y,
            inner,
            check_h,
        );
        set_checked(auto_check, initial.auto_check);

        y += check_h + px(8);
        let notify = create_child(
            page,
            w!("BUTTON"),
            RU.settings.update_notifications,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            false,
            ID_UPDATE_NOTIFY,
            pad,
            y,
            inner,
            check_h,
        );
        set_checked(notify, initial.notify);

        y += check_h + px(14);
        let version = create_child(
            page,
            w!("STATIC"),
            "",
            label_style,
            false,
            ID_VERSION,
            pad,
            y,
            inner,
            line_h,
        );

        y += line_h + px(4);
        let checked = create_child(
            page,
            w!("STATIC"),
            "",
            label_style,
            false,
            ID_CHECKED,
            pad,
            y,
            inner,
            line_h,
        );

        y += line_h + px(4);
        let downloaded = create_child(
            page,
            w!("STATIC"),
            "",
            label_style,
            false,
            ID_DOWNLOADED,
            pad,
            y,
            inner,
            line_h,
        );

        y += line_h + px(8);
        let status = create_child(
            page,
            w!("STATIC"),
            "",
            label_style,
            false,
            ID_STATUS,
            pad,
            y,
            inner,
            line_h,
        );

        y += line_h + px(12);
        let check_w = px(180);
        let check = create_child(
            page,
            w!("BUTTON"),
            RU.settings.check_now,
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            false,
            ID_CHECK,
            pad,
            y,
            check_w,
            btn_h,
        );
        let restart_x = pad + check_w + px(8);
        let restart = create_child(
            page,
            w!("BUTTON"),
            RU.settings.restart_update,
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            false,
            ID_RESTART,
            restart_x,
            y,
            (width - pad - restart_x).max(px(176)),
            btn_h,
        );

        for ctrl in [
            auto_check, notify, checked, downloaded, status, check, restart,
        ] {
            set_font(ctrl, normal);
        }
        set_font(version, bold);

        Self {
            page,
            auto_check,
            notify,
            version,
            checked,
            downloaded,
            status,
            check,
            restart,
        }
    }

    pub(super) fn set_checking(&self) {
        enable(self.check, false);
        set_text(self.status, RU.settings.checking);
    }

    pub(super) fn apply(&self, info: &UpdateInfo, checking: bool) {
        let version_text = if info.staged.is_some() {
            (RU.settings.version_outdated)(&info.current)
        } else {
            (RU.settings.version)(&info.current)
        };
        set_text(self.version, &version_text);
        let checked = info
            .last_checked
            .and_then(format_local_timestamp)
            .unwrap_or_else(|| RU.settings.never.to_owned());
        set_text(self.checked, &(RU.settings.last_checked)(&checked));
        let downloaded = info
            .last_downloaded
            .and_then(format_local_timestamp)
            .unwrap_or_else(|| RU.settings.unknown.to_owned());
        set_text(self.downloaded, &(RU.settings.last_downloaded)(&downloaded));
        let status = match info.state {
            UpdateState::UpToDate => RU.settings.up_to_date.to_owned(),
            UpdateState::Ready => info
                .staged
                .as_deref()
                .map_or_else(|| RU.settings.up_to_date.to_owned(), RU.settings.ready),
            UpdateState::Failed => RU.settings.failed.to_owned(),
            UpdateState::NotInstalled => RU.settings.not_installed.to_owned(),
        };
        set_text(self.status, &status);
        enable(
            self.check,
            !checking && info.state != UpdateState::NotInstalled,
        );
        enable(self.restart, info.staged.is_some());
    }

    pub(super) fn read(&self) -> UpdatePrefs {
        UpdatePrefs {
            auto_check: is_checked(self.auto_check),
            notify: is_checked(self.notify),
        }
    }
}

/// Formats UNIX seconds as `dd.mm.yyyy HH:MM` in the PC's local time zone.
fn format_local_timestamp(unix_secs: u64) -> Option<String> {
    const WINDOWS_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
    let ticks = unix_secs
        .checked_add(WINDOWS_EPOCH_OFFSET_SECS)?
        .checked_mul(10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).ok()?,
        dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: both SYSTEMTIME structs are writable and outlive the calls.
    unsafe {
        FileTimeToSystemTime(&raw const ft, &raw mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &raw const utc, &raw mut local).ok()?;
    }
    Some(format!(
        "{:02}.{:02}.{:04} {:02}:{:02}",
        local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute
    ))
}
