//! «Сеть и вход» tab of the Settings dialog: proxy routing, OS-detected browser cookies and
//! downloads through a browser's extension.

use pastegrab_app::queue::Preferences;
use pastegrab_domain::network::{BridgeMode, BrowserChoice, ProxyMode, ProxyUrl};
use pastegrab_i18n::RU;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{HFONT, InvalidateRect};
use windows::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_PUSHBUTTON, CBS_DROPDOWNLIST, ES_AUTOHSCROLL, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::w;

use super::{
    combo_add, combo_select, combo_selected, create_child, cue_banner, enable, set_font, set_text,
    window_text,
};
use crate::cell::scale;
use crate::update;

pub(super) const ID_PROXY_MODE: i32 = 212;
pub(super) const ID_PROXY_ADDR: i32 = 213;
const ID_PROXY_HINT: i32 = 214;
const ID_BROWSER: i32 = 215;
const ID_BROWSER_NOTE: i32 = 216;
const ID_BRIDGE_MODE: i32 = 217;
const ID_BRIDGE_NOTE: i32 = 218;
const ID_BRIDGE_STATUS: i32 = 219;
pub(super) const ID_BRIDGE_EXTENSION: i32 = 220;

pub(super) struct NetworkPage {
    pub(super) page: HWND,
    pub(super) proxy_mode: HWND,
    pub(super) proxy_addr: HWND,
    pub(super) proxy_hint: HWND,
    browser: HWND,
    pub(super) browser_note: HWND,
    bridge_mode: HWND,
    pub(super) bridge_note: HWND,
    bridge_status: HWND,
    bridge_extension: HWND,
}

impl NetworkPage {
    #[expect(clippy::too_many_lines, reason = "flat Win32 tab page layout")]
    pub(super) fn create(
        page: HWND,
        width: i32,
        dpi: i32,
        normal: HFONT,
        initial: &Preferences,
        browser_choices: &[(String, BrowserChoice)],
        browser_selected: usize,
    ) -> Self {
        let px = |v: i32| scale(v, dpi);
        let pad = px(16);
        let inner = (width - 2 * pad).max(px(200));
        let label_w = px(146);
        let field_x = pad + label_w + px(8);
        let field_w = (inner - label_w - px(8)).max(px(160));
        let row_h = px(28);
        let label_style = SS_NOPREFIX.0 | SS_CENTERIMAGE.0;

        let mut y = px(16);
        let proxy_mode_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.proxy_mode,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let proxy_mode = create_child(
            page,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            false,
            ID_PROXY_MODE,
            field_x,
            y,
            field_w,
            row_h + px(140),
        );
        for item in RU.settings.proxy_modes {
            combo_add(proxy_mode, item);
        }
        combo_select(proxy_mode, update::proxy_mode_index(&initial.proxy));

        y += row_h + px(12);
        let proxy_addr_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.proxy_address,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let initial_addr = match &initial.proxy {
            ProxyMode::Manual(url) => url.as_str(),
            ProxyMode::System | ProxyMode::Direct => "",
        };
        let proxy_addr = create_child(
            page,
            w!("EDIT"),
            initial_addr,
            WS_TABSTOP.0 | ES_AUTOHSCROLL as u32,
            true,
            ID_PROXY_ADDR,
            field_x,
            y,
            field_w,
            row_h,
        );
        cue_banner(proxy_addr, RU.settings.proxy_hint);

        y += row_h + px(8);
        let proxy_hint = create_child(
            page,
            w!("STATIC"),
            "",
            SS_NOPREFIX.0,
            false,
            ID_PROXY_HINT,
            pad,
            y,
            inner,
            px(38),
        );

        y += px(46);
        let browser_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.browser,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let browser = create_child(
            page,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            false,
            ID_BROWSER,
            field_x,
            y,
            field_w,
            row_h + px(200),
        );
        for (label, _) in browser_choices {
            combo_add(browser, label);
        }
        combo_select(browser, browser_selected);

        y += row_h + px(8);
        let browser_note = create_child(
            page,
            w!("STATIC"),
            RU.settings.browser_note,
            SS_NOPREFIX.0,
            false,
            ID_BROWSER_NOTE,
            pad,
            y,
            inner,
            px(38),
        );

        y += px(46);
        let bridge_label = create_child(
            page,
            w!("STATIC"),
            RU.settings.bridge_mode,
            label_style,
            false,
            0,
            pad,
            y,
            label_w,
            row_h,
        );
        let bridge_mode = create_child(
            page,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            false,
            ID_BRIDGE_MODE,
            field_x,
            y,
            field_w,
            row_h + px(100),
        );
        for item in RU.settings.bridge_modes {
            combo_add(bridge_mode, item);
        }
        combo_select(bridge_mode, update::bridge_mode_index(initial.bridge));

        y += row_h + px(6);
        let bridge_note = create_child(
            page,
            w!("STATIC"),
            RU.settings.bridge_note,
            SS_NOPREFIX.0,
            false,
            ID_BRIDGE_NOTE,
            pad,
            y,
            inner,
            px(20),
        );
        y += px(24);
        let bridge_status = create_child(
            page,
            w!("STATIC"),
            "",
            SS_NOPREFIX.0 | SS_ENDELLIPSIS.0,
            false,
            ID_BRIDGE_STATUS,
            pad,
            y,
            inner,
            px(20),
        );
        y += px(28);
        let bridge_extension = create_child(
            page,
            w!("BUTTON"),
            RU.settings.bridge_extension,
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            false,
            ID_BRIDGE_EXTENSION,
            pad,
            y,
            px(300),
            px(30),
        );

        for ctrl in [
            proxy_mode_label,
            proxy_mode,
            proxy_addr_label,
            proxy_addr,
            proxy_hint,
            browser_label,
            browser,
            browser_note,
            bridge_label,
            bridge_mode,
            bridge_note,
            bridge_status,
            bridge_extension,
        ] {
            set_font(ctrl, normal);
        }

        Self {
            page,
            proxy_mode,
            proxy_addr,
            proxy_hint,
            browser,
            browser_note,
            bridge_mode,
            bridge_note,
            bridge_status,
            bridge_extension,
        }
    }

    /// Shows which browsers are connected now; the folder button works only with a bridge.
    pub(super) fn refresh_bridge(&self, status: &str, has_bridge: bool) {
        if window_text(self.bridge_status) != status {
            set_text(self.bridge_status, status);
        }
        enable(self.bridge_extension, has_bridge);
    }

    pub(super) fn bridge_mode(&self) -> BridgeMode {
        update::bridge_mode_at(combo_selected(self.bridge_mode))
    }

    /// Updates proxy address enabled state and status/error hint. Returns `true` when invalid.
    pub(super) fn refresh_hint(&self, system_proxy: Option<&ProxyUrl>, has_browsers: bool) -> bool {
        let mode = combo_selected(self.proxy_mode);
        let is_manual = mode == 2;
        enable(self.proxy_addr, is_manual);
        let (text, invalid) = match mode {
            0 => match system_proxy {
                Some(url) => ((RU.settings.proxy_system_active)(&url.to_string()), false),
                None => (RU.settings.proxy_system_none.to_owned(), false),
            },
            1 => (RU.settings.proxy_direct_note.to_owned(), false),
            _ => {
                let raw = window_text(self.proxy_addr);
                if raw.trim().is_empty() {
                    (RU.settings.proxy_http_note.to_owned(), false)
                } else {
                    match ProxyUrl::parse(&raw) {
                        Ok(url) if url.is_socks() => {
                            (RU.settings.proxy_socks_note.to_owned(), false)
                        }
                        Ok(_) => (RU.settings.proxy_http_note.to_owned(), false),
                        Err(_) => (RU.settings.proxy_invalid.to_owned(), true),
                    }
                }
            }
        };
        set_text(self.proxy_hint, &text);
        let note = if has_browsers {
            RU.settings.browser_note
        } else {
            RU.settings.browser_none_found
        };
        set_text(self.browser_note, note);
        // SAFETY: invalidates hint so WM_CTLCOLORSTATIC redraws red vs gray immediately.
        let _ = unsafe { InvalidateRect(Some(self.proxy_hint), None, true) };
        invalid
    }

    pub(super) fn read(
        &self,
        browser_choices: &[(String, BrowserChoice)],
    ) -> Result<(ProxyMode, BrowserChoice), ()> {
        let proxy = match combo_selected(self.proxy_mode) {
            1 => ProxyMode::Direct,
            2 => {
                let raw = window_text(self.proxy_addr);
                ProxyMode::Manual(ProxyUrl::parse(&raw).map_err(|_| ())?)
            }
            _ => ProxyMode::System,
        };
        let browser = browser_choices
            .get(combo_selected(self.browser))
            .map_or(BrowserChoice::None, |(_, choice)| choice.clone());
        Ok((proxy, browser))
    }
}
