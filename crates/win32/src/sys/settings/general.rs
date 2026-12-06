//! «Основные» tab of the Settings dialog.

use pastegrab_app::queue::Preferences;
use pastegrab_domain::profile::HeightCap;
use pastegrab_i18n::RU;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, CBS_DROPDOWNLIST, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::w;

use super::{
    combo_add, combo_select, combo_selected, create_child, is_checked, set_checked, set_font,
};
use crate::cell::scale;
use crate::update;

const ID_CLIPBOARD: i32 = 201;
const ID_TRAY: i32 = 202;
const ID_QUALITY: i32 = 203;
const ID_DOWNLOADS: i32 = 204;
const ID_TELEMETRY: i32 = 219;

pub(super) struct GeneralPage {
    pub(super) page: HWND,
    pub(super) clipboard: HWND,
    close_to_tray: HWND,
    quality: HWND,
    downloads: HWND,
    telemetry: HWND,
}

impl GeneralPage {
    #[expect(clippy::too_many_lines, reason = "flat Win32 tab page layout")]
    pub(super) fn create(
        page: HWND,
        width: i32,
        dpi: i32,
        normal: HFONT,
        initial: &Preferences,
    ) -> Self {
        let px = |v: i32| scale(v, dpi);
        let pad = px(16);
        let inner = (width - 2 * pad).max(px(200));
        let label_w = px(188);
        let field_x = pad + label_w + px(8);
        let field_w = (inner - label_w - px(8)).max(px(140));
        let row_h = px(28);
        let check_h = px(24);
        let label_style = SS_NOPREFIX.0 | SS_CENTERIMAGE.0;

        let mut y = px(16);
        let clipboard = create_child(
            page,
            w!("BUTTON"),
            RU.settings.clipboard,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            false,
            ID_CLIPBOARD,
            pad,
            y,
            inner,
            check_h,
        );
        set_checked(clipboard, initial.clipboard);

        y += check_h + px(12);
        let close_to_tray = create_child(
            page,
            w!("BUTTON"),
            RU.settings.close_to_tray,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            false,
            ID_TRAY,
            pad,
            y,
            inner,
            check_h,
        );
        set_checked(close_to_tray, initial.close_to_tray);

        y += check_h + px(20);
        let quality_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.quality,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let quality = create_child(
            page,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            false,
            ID_QUALITY,
            field_x,
            y,
            field_w,
            row_h + px(180),
        );
        for item in RU.settings.qualities {
            combo_add(quality, item);
        }
        combo_select(quality, update::height_cap_index(initial.height_cap));

        y += row_h + px(14);
        let downloads_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.downloads,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let downloads = create_child(
            page,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            false,
            ID_DOWNLOADS,
            field_x,
            y,
            px(96),
            row_h + px(150),
        );
        for n in 1..=4 {
            combo_add(downloads, &n.to_string());
        }
        combo_select(
            downloads,
            usize::from(initial.downloads.clamp(1, 4)).saturating_sub(1),
        );

        y += row_h + px(20);
        let telemetry = create_child(
            page,
            w!("BUTTON"),
            RU.settings.telemetry,
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            false,
            ID_TELEMETRY,
            pad,
            y,
            inner,
            check_h,
        );
        set_checked(telemetry, initial.telemetry);

        for ctrl in [
            clipboard,
            close_to_tray,
            quality_label,
            quality,
            downloads_label,
            downloads,
            telemetry,
        ] {
            set_font(ctrl, normal);
        }

        Self {
            page,
            clipboard,
            close_to_tray,
            quality,
            downloads,
            telemetry,
        }
    }

    pub(super) fn read(&self, fallback: &Preferences) -> (bool, bool, HeightCap, u8, bool) {
        let clipboard = is_checked(self.clipboard);
        let close_to_tray = is_checked(self.close_to_tray);
        let height_cap = update::height_cap_at(combo_selected(self.quality));
        let downloads = u8::try_from(combo_selected(self.downloads) + 1)
            .unwrap_or(fallback.downloads)
            .clamp(1, 4);
        let telemetry = is_checked(self.telemetry);
        (clipboard, close_to_tray, height_cap, downloads, telemetry)
    }
}
