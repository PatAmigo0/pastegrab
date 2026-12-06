//! Native Win32 modal «Почему не скачалось» dialog: plain explanation, available countries,
//! credential-scrubbed details, clipboard report copy, retry and Settings shortcut.

use std::cell::{Cell, OnceCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Once;

use pastegrab_app::board::Row;
use pastegrab_domain::job::FailureKind;
use pastegrab_domain::network::extract_geo_countries;
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, GetMonitorInfoW, GetSysColorBrush, HFONT, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, BN_CLICKED, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, CreateWindowExW, DC_HASDEFID, DM_GETDEFID, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, HMENU, IDC_ARROW, IDCANCEL, IsDialogMessageW, LoadCursorW,
    MSG, PostQuitMessage, RegisterClassExW, SW_SHOW, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_CREATE, WM_NCCREATE, WM_NCDESTROY, WM_SETFONT, WNDCLASSEXW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::{rows, shell};
use crate::cell::scale;
use crate::text;

const CLASS: PCWSTR = w!("pastegrab_failure");
const ID_COPY: i32 = 301;
const ID_SETTINGS: i32 = 302;
const ID_RETRY: i32 = 303;
const ID_COPIED: i32 = 304;
const ID_VIA_BROWSER: i32 = 305;

static REGISTER: Once = Once::new();

/// Action chosen in the failure details dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Close,
    Retry,
    RetryViaBrowser,
    OpenSettings,
}

/// Opens the modal failure explanation dialog for `row`. With `browser_ready`, a failure a
/// browser can get past offers «Скачать через браузер».
#[expect(clippy::too_many_arguments, reason = "modal dialog dependencies")]
pub(super) fn open(
    owner: HWND,
    dpi: i32,
    normal: HFONT,
    bold: HFONT,
    version: &str,
    row: &Row,
    kind: FailureKind,
    recent_log: &str,
    browser_ready: bool,
) -> Outcome {
    let Some(instance) = module_instance() else {
        return Outcome::Close;
    };
    register_class(instance);

    let countries = row
        .failure
        .as_ref()
        .and_then(|f| extract_geo_countries(&f.detail))
        .map(|c| (RU.failure_dialog.available_in)(&c));
    let report = text::failure_report(version, row, recent_log);
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_DLGMODALFRAME;
    let (x, y, width, height) = window_frame(owner, dpi, style, ex_style);

    let done = Rc::new(Cell::new(false));
    let outcome = Rc::new(Cell::new(Outcome::Close));
    let state = Box::new(DialogState {
        dpi,
        normal,
        bold,
        kind,
        offer_browser: browser_ready && text::failure_offers_browser(kind),
        countries,
        report,
        copied_label: OnceCell::new(),
        done: Rc::clone(&done),
        outcome: Rc::clone(&outcome),
    });
    let state_ptr = Box::into_raw(state);
    let title = HSTRING::from(RU.failure_dialog.title);

    // SAFETY: `state_ptr` is owned by the dialog until WM_NCDESTROY (or freed on failure below).
    let dialog = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS,
            &title,
            style,
            x,
            y,
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            Some(state_ptr.cast_const().cast::<c_void>()),
        )
    };
    let Ok(dialog) = dialog else {
        // SAFETY: creation failed before WM_NCCREATE attached `state_ptr`.
        unsafe { drop(Box::from_raw(state_ptr)) };
        return Outcome::Close;
    };

    // SAFETY: `owner` and `dialog` belong to this thread.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dialog, SW_SHOW);
        let _ = UpdateWindow(dialog);
        let _ = SetFocus(Some(dialog));
    }

    let mut msg = MSG::default();
    let mut quit_code = None;
    while !done.get() {
        // SAFETY: thread-owned message struct.
        let ret = unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0;
        if ret <= 0 {
            if ret == 0 {
                quit_code = Some(msg.wParam.0);
            }
            break;
        }
        // SAFETY: dispatches messages for this modal loop.
        unsafe {
            if !IsDialogMessageW(dialog, &raw const msg).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    }

    // SAFETY: `owner` and `dialog` belong to this thread.
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        let _ = DestroyWindow(dialog);
    }
    if let Some(code) = quit_code {
        // SAFETY: forwards WM_QUIT received while the modal loop was open.
        unsafe { PostQuitMessage(i32::try_from(code).unwrap_or(0)) };
    }
    outcome.get()
}

fn module_instance() -> Option<HINSTANCE> {
    // SAFETY: queries the current executable handle.
    unsafe { GetModuleHandleW(None) }
        .ok()
        .map(|h| HINSTANCE(h.0))
}

fn register_class(instance: HINSTANCE) {
    REGISTER.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dlgproc),
            hInstance: instance,
            // SAFETY: system cursor and brush handles need no release.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            // SAFETY: as above.
            hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
            hIcon: shell::icon(),
            hIconSm: shell::small_icon(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: `wc` and `CLASS` outlive the call.
        let _ = unsafe { RegisterClassExW(&raw const wc) };
    });
}

fn window_frame(
    owner: HWND,
    dpi: i32,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
) -> (i32, i32, i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(540, dpi),
        bottom: scale(410, dpi),
    };
    // SAFETY: `rect` is ours.
    let _ = unsafe { AdjustWindowRectEx(&raw mut rect, style, false, ex_style) };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let mut owner_rect = RECT::default();
    // SAFETY: `owner_rect` is ours.
    let _ = unsafe { GetWindowRect(owner, &raw mut owner_rect) };
    let mut x = owner_rect.left + (owner_rect.right - owner_rect.left - width) / 2;
    let mut y = owner_rect.top + (owner_rect.bottom - owner_rect.top - height) / 2;

    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `info` is ours and `MonitorFromWindow` accepts any valid HWND.
    let ok = unsafe {
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &raw mut info).as_bool()
    };
    if ok {
        let work = info.rcWork;
        x = x.clamp(work.left, (work.right - width).max(work.left));
        y = y.clamp(work.top, (work.bottom - height).max(work.top));
    }
    (x, y, width, height)
}

struct DialogState {
    dpi: i32,
    normal: HFONT,
    bold: HFONT,
    kind: FailureKind,
    offer_browser: bool,
    countries: Option<String>,
    report: String,
    copied_label: OnceCell<HWND>,
    done: Rc<Cell<bool>>,
    outcome: Rc<Cell<Outcome>>,
}

impl DialogState {
    fn can_retry(&self) -> bool {
        !matches!(self.kind, FailureKind::DrmProtected)
    }

    /// The button Enter presses: the browser when it is offered, else a retry, else close.
    fn default_id(&self) -> i32 {
        if self.offer_browser {
            ID_VIA_BROWSER
        } else if self.can_retry() {
            ID_RETRY
        } else {
            IDCANCEL.0
        }
    }

    fn style_for(&self, id: i32) -> u32 {
        let style = if self.default_id() == id {
            BS_DEFPUSHBUTTON
        } else {
            BS_PUSHBUTTON
        };
        WS_TABSTOP.0 | style.cast_unsigned()
    }

    #[expect(clippy::too_many_lines, reason = "flat Win32 dialog control creation")]
    fn create(&self, hwnd: HWND) {
        let px = |v: i32| scale(v, self.dpi);
        let tab = WS_TABSTOP.0;
        let inner = px(508);
        let mut y = px(16);

        let _ = add_control(
            hwnd,
            w!("STATIC"),
            text::failure(self.kind, &RU),
            SS_NOPREFIX.0 | SS_ENDELLIPSIS.0,
            [px(16), y, inner, px(24)],
            0,
            self.bold,
        );
        y += px(28);

        let advice = text::failure_advice(self.kind, &RU);
        let advice_h = rows::wrapped_height(hwnd, self.normal, advice, inner).unwrap_or(px(80));
        let _ = add_control(
            hwnd,
            w!("STATIC"),
            advice,
            SS_NOPREFIX.0,
            [px(16), y, inner, advice_h],
            0,
            self.normal,
        );
        y += advice_h + px(4);

        if self.offer_browser {
            let _ = add_control(
                hwnd,
                w!("BUTTON"),
                RU.failure_dialog.via_browser,
                self.style_for(ID_VIA_BROWSER),
                [px(16), y, px(220), px(32)],
                ID_VIA_BROWSER,
                self.normal,
            );
            y += px(40);
        }

        if let Some(countries) = &self.countries {
            let _ = add_control(
                hwnd,
                w!("STATIC"),
                countries,
                SS_NOPREFIX.0,
                [px(16), y, inner, px(36)],
                0,
                self.bold,
            );
            y += px(40);
        }

        let _ = add_control(
            hwnd,
            w!("STATIC"),
            RU.failure_dialog.details_heading,
            SS_NOPREFIX.0,
            [px(16), y, inner, px(20)],
            0,
            self.normal,
        );
        y += px(24);

        let box_h = (px(336) - y).max(px(90));
        let details = self.report.replace('\n', "\r\n");
        let _ = add_control(
            hwnd,
            w!("EDIT"),
            &details,
            tab | WS_BORDER.0
                | WS_VSCROLL.0
                | ES_MULTILINE as u32
                | ES_READONLY as u32
                | ES_AUTOVSCROLL as u32,
            [px(16), y, inner, box_h],
            0,
            self.normal,
        );

        let copied = add_control(
            hwnd,
            w!("STATIC"),
            "",
            SS_NOPREFIX.0,
            [px(16), px(340), inner, px(20)],
            ID_COPIED,
            self.normal,
        );
        let _ = self.copied_label.set(copied);

        let btn_y = px(364);
        let btn_h = px(32);
        let _ = add_control(
            hwnd,
            w!("BUTTON"),
            RU.failure_dialog.copy_report,
            tab | BS_PUSHBUTTON as u32,
            [px(16), btn_y, px(158), btn_h],
            ID_COPY,
            self.normal,
        );

        let mut right = px(524);
        let close_w = px(90);
        right -= close_w;
        let _ = add_control(
            hwnd,
            w!("BUTTON"),
            RU.failure_dialog.close,
            self.style_for(IDCANCEL.0),
            [right, btn_y, close_w, btn_h],
            IDCANCEL.0,
            self.normal,
        );

        if self.can_retry() {
            let retry_w = px(106);
            right -= px(8) + retry_w;
            let _ = add_control(
                hwnd,
                w!("BUTTON"),
                RU.failure_dialog.retry,
                self.style_for(ID_RETRY),
                [right, btn_y, retry_w, btn_h],
                ID_RETRY,
                self.normal,
            );
        }

        if text::failure_suggests_settings(self.kind) {
            let settings_w = px(102);
            right -= px(8) + settings_w;
            let _ = add_control(
                hwnd,
                w!("BUTTON"),
                RU.failure_dialog.settings,
                tab | BS_PUSHBUTTON as u32,
                [right, btn_y, settings_w, btn_h],
                ID_SETTINGS,
                self.normal,
            );
        }
    }

    fn message(&self, hwnd: HWND, msg: u32, wparam: WPARAM) -> Option<LRESULT> {
        match msg {
            WM_CREATE => self.create(hwnd),
            WM_CLOSE => self.done.set(true),
            DM_GETDEFID => {
                let id = self.default_id();
                let packed = usize::try_from(id).unwrap_or(0) | (DC_HASDEFID as usize) << 16;
                return Some(LRESULT(packed.cast_signed()));
            }
            WM_COMMAND => {
                let id = i32::try_from(wparam.0 & 0xFFFF).unwrap_or(0);
                let code = u32::try_from((wparam.0 >> 16) & 0xFFFF).unwrap_or(0);
                if code == BN_CLICKED {
                    match id {
                        ID_COPY => {
                            if shell::set_clipboard_text(hwnd, &self.report)
                                && let Some(&label) = self.copied_label.get()
                            {
                                let msg = HSTRING::from(RU.failure_dialog.copied);
                                // SAFETY: `label` belongs to this thread and `msg` outlives the call.
                                let _ = unsafe { SetWindowTextW(label, &msg) };
                            }
                        }
                        ID_RETRY => {
                            self.outcome.set(Outcome::Retry);
                            self.done.set(true);
                        }
                        ID_VIA_BROWSER => {
                            self.outcome.set(Outcome::RetryViaBrowser);
                            self.done.set(true);
                        }
                        ID_SETTINGS => {
                            self.outcome.set(Outcome::OpenSettings);
                            self.done.set(true);
                        }
                        id if id == IDCANCEL.0 => self.done.set(true),
                        _ => {}
                    }
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn dlgproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `DialogState` is placed in GWLP_USERDATA at WM_NCCREATE and freed at WM_NCDESTROY.
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState;
        if state.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(state));
            return LRESULT(0);
        }
        match (*state).message(hwnd, msg, wparam) {
            Some(result) => result,
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn add_control(
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: u32,
    [x, y, w, h]: [i32; 4],
    id: i32,
    font: HFONT,
) -> HWND {
    let text = HSTRING::from(text);
    // SAFETY: `parent` belongs to this thread; strings outlive the call.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &text,
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(HMENU(std::ptr::without_provenance_mut(
                usize::try_from(id).unwrap_or(0),
            ))),
            None,
            None,
        )
    }
    .unwrap_or_default();
    // SAFETY: `font` lives on the owner window for the duration of this modal dialog.
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0.addr())),
            Some(LPARAM(1)),
        )
    };
    hwnd
}
