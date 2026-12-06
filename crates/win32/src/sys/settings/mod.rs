//! Native Win32 modular Settings dialog with three tabs: General, Network & Login, and Updates.

mod general;
mod network;
mod updates;

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread;

use pastegrab_app::network::SharedNetwork;
use pastegrab_app::queue::Preferences;
use pastegrab_domain::network::{BrowserChoice, ProxyUrl};
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_WINDOW, COLOR_WINDOWTEXT, FillRect, GetMonitorInfoW, GetSysColor,
    GetSysColorBrush, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, SetBkColor, SetTextColor, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    EM_SETCUEBANNER, NMHDR, TCIF_TEXT, TCITEMW, TCM_ADJUSTRECT, TCM_GETCURSEL, TCM_INSERTITEMW,
    TCM_SETCURSEL, TCN_SELCHANGE, WC_TABCONTROLW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, BM_GETCHECK, BM_SETCHECK, BM_SETSTYLE, BN_CLICKED, BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CREATESTRUCTW,
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DC_HASDEFID, DM_GETDEFID, DefWindowProcW,
    DestroyWindow, DispatchMessageW, EN_CHANGE, GWLP_USERDATA, GetClientRect, GetMessageW,
    GetParent, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HMENU,
    HWND_TOP, IDC_ARROW, IDCANCEL, IsDialogMessageW, KillTimer, LoadCursorW, MSG, PostMessageW,
    RegisterClassExW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_NCCREATE, WM_NCDESTROY, WM_NOTIFY, WM_SETFONT,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::{rows, shell};
use crate::cell::scale;
use crate::update::{self, UpdateControl, UpdateInfo};

const CLASS: PCWSTR = w!("pastegrab_settings");
const PAGE_CLASS: PCWSTR = w!("pastegrab_settings_page");
const WM_UPDATE_DONE: u32 = WM_APP + 10;
pub(super) const BST_CHECKED: usize = 1;
pub(super) const ERROR_RED: COLORREF = COLORREF(0x0028_28A0);
pub(super) const OUTDATED_AMBER: COLORREF = COLORREF(0x0000_59B3);
pub(super) const MUTED_GRAY: COLORREF = COLORREF(0x0060_6060);

const ID_TABS: i32 = 200;
const ID_SAVE: i32 = 211;
/// Re-reads the connected browsers while the dialog is open.
const BRIDGE_TIMER: usize = 2;
const BRIDGE_REFRESH_MS: u32 = 2000;

static REGISTER: Once = Once::new();

/// Settings tab selected when opening the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    General = 0,
    Network = 1,
    Updates = 2,
}

impl Tab {
    const fn index(self) -> usize {
        self as usize
    }

    const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Network,
            2 => Self::Updates,
            _ => Self::General,
        }
    }
}

/// Result of the modal Settings dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Outcome {
    Cancelled,
    Saved(Preferences),
    Restart(Preferences),
}

/// Opens the modal tabbed Settings dialog centered over `owner` and returns the person's action.
#[expect(clippy::too_many_arguments, reason = "modal dialog dependencies")]
pub(super) fn open(
    owner: HWND,
    dpi: i32,
    normal: HFONT,
    bold: HFONT,
    current: Preferences,
    busy: bool,
    updater: Arc<dyn UpdateControl>,
    network: &SharedNetwork,
    initial_tab: Tab,
) -> Outcome {
    let Some(instance) = module_instance() else {
        return Outcome::Cancelled;
    };
    register_classes(instance);

    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_DLGMODALFRAME;
    let (x, y, width, height) = window_frame(owner, dpi, style, ex_style);

    let detected_browsers = network.detected_browsers();
    let (browser_choices, browser_selected) =
        update::browser_options(&detected_browsers, &current.browser, &RU.settings);
    let system_proxy = network.system_proxy();

    let done = Rc::new(Cell::new(false));
    let outcome = Rc::new(RefCell::new(Outcome::Cancelled));
    let state = Box::new(DialogState {
        dpi,
        normal,
        bold,
        initial: current,
        initial_tab,
        active_tab: Cell::new(initial_tab),
        busy,
        updater,
        system_proxy,
        has_browsers: !detected_browsers.is_empty(),
        browser_choices,
        browser_selected,
        network: network.clone(),
        extension_dir: network.extension_dir().map(PathBuf::from),
        proxy_error: Cell::new(false),
        version_outdated: Cell::new(false),
        high_contrast: rows::high_contrast(),
        controls: OnceCell::new(),
        checking: Cell::new(false),
        pending: Arc::new(Mutex::new(None)),
        alive: Arc::new(AtomicBool::new(true)),
        done: Rc::clone(&done),
        outcome: Rc::clone(&outcome),
    });
    let state_ptr = Box::into_raw(state);
    let title = HSTRING::from(RU.settings.title);

    // SAFETY: `state_ptr` is owned by the dialog until WM_NCDESTROY (or reclaimed on error below).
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
        return Outcome::Cancelled;
    };

    // SAFETY: `owner` and `dialog` belong to this thread; owner is re-enabled before return.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dialog, SW_SHOW);
        let _ = UpdateWindow(dialog);
        let mut msg = MSG::default();
        while !done.get() && GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(dialog, &raw const msg).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
    }

    outcome.borrow().clone()
}

struct Controls {
    tabs: HWND,
    general: general::GeneralPage,
    network: network::NetworkPage,
    updates: updates::UpdatesPage,
    save: HWND,
    cancel: HWND,
}

struct DialogState {
    dpi: i32,
    normal: HFONT,
    bold: HFONT,
    initial: Preferences,
    initial_tab: Tab,
    active_tab: Cell<Tab>,
    busy: bool,
    updater: Arc<dyn UpdateControl>,
    system_proxy: Option<ProxyUrl>,
    has_browsers: bool,
    browser_choices: Vec<(String, BrowserChoice)>,
    browser_selected: usize,
    network: SharedNetwork,
    extension_dir: Option<PathBuf>,
    proxy_error: Cell<bool>,
    version_outdated: Cell<bool>,
    high_contrast: bool,
    controls: OnceCell<Controls>,
    checking: Cell<bool>,
    pending: Arc<Mutex<Option<UpdateInfo>>>,
    alive: Arc<AtomicBool>,
    done: Rc<Cell<bool>>,
    outcome: Rc<RefCell<Outcome>>,
}

impl DialogState {
    fn message(&self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_CREATE => self.create(hwnd),
            WM_COMMAND => self.command(hwnd, low(wparam.0), high(wparam.0)),
            WM_NOTIFY => self.notify(lparam),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return self.ctl_color(wparam, lparam),
            DM_GETDEFID => {
                let packed = usize::try_from(ID_SAVE).unwrap_or(0) | (DC_HASDEFID as usize) << 16;
                return Some(LRESULT(packed.cast_signed()));
            }
            WM_UPDATE_DONE => self.finish_check(),
            WM_TIMER if wparam.0 == BRIDGE_TIMER => self.refresh_bridge(),
            WM_CLOSE => self.close(hwnd, Outcome::Cancelled),
            WM_DESTROY => {
                // SAFETY: `hwnd` owns the timer; a missing timer only returns an error.
                let _ = unsafe { KillTimer(Some(hwnd), BRIDGE_TIMER) };
                self.alive.store(false, Ordering::Release);
                self.done.set(true);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    #[expect(clippy::too_many_lines, reason = "flat Win32 tabbed dialog layout")]
    fn create(&self, hwnd: HWND) {
        let px = |v: i32| scale(v, self.dpi);
        let mut client = RECT::default();
        // SAFETY: `client` outlives the call.
        let _ = unsafe { GetClientRect(hwnd, &raw mut client) };
        let cw = client.right;
        let ch = client.bottom;
        let margin = px(14);
        let btn_h = px(30);
        let tab_h = ch - px(12) - margin - btn_h - px(12);

        let tabs = create_child(
            hwnd,
            WC_TABCONTROLW,
            "",
            WS_TABSTOP.0 | WS_CLIPSIBLINGS.0,
            false,
            ID_TABS,
            margin,
            px(12),
            cw - 2 * margin,
            tab_h,
        );
        set_font(tabs, self.normal);
        for (idx, title) in RU.settings.tabs.iter().enumerate() {
            tab_insert(tabs, idx, title);
        }

        let mut page_rect = RECT {
            left: margin,
            top: px(12),
            right: cw - margin,
            bottom: px(12) + tab_h,
        };
        // SAFETY: TCM_ADJUSTRECT writes the inner display area into `page_rect`.
        unsafe {
            SendMessageW(
                tabs,
                TCM_ADJUSTRECT,
                Some(WPARAM(0)),
                Some(LPARAM(std::ptr::from_mut(&mut page_rect) as isize)),
            );
        }
        let pw = (page_rect.right - page_rect.left).max(0);
        let ph = (page_rect.bottom - page_rect.top).max(0);

        let gen_host = create_page(
            hwnd,
            page_rect.left,
            page_rect.top,
            pw,
            ph,
            self.high_contrast,
        );
        let net_host = create_page(
            hwnd,
            page_rect.left,
            page_rect.top,
            pw,
            ph,
            self.high_contrast,
        );
        let upd_host = create_page(
            hwnd,
            page_rect.left,
            page_rect.top,
            pw,
            ph,
            self.high_contrast,
        );

        let general =
            general::GeneralPage::create(gen_host, pw, self.dpi, self.normal, &self.initial);
        let network = network::NetworkPage::create(
            net_host,
            pw,
            self.dpi,
            self.normal,
            &self.initial,
            &self.browser_choices,
            self.browser_selected,
        );
        let updates = updates::UpdatesPage::create(
            upd_host,
            pw,
            self.dpi,
            self.normal,
            self.bold,
            &self.initial.updates,
        );

        let bottom_y = ch - margin - btn_h;
        let cancel_w = px(96);
        let save_w = px(114);
        let cancel = create_child(
            hwnd,
            w!("BUTTON"),
            RU.settings.cancel,
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            false,
            IDCANCEL.0,
            cw - margin - cancel_w,
            bottom_y,
            cancel_w,
            btn_h,
        );
        let save = create_child(
            hwnd,
            w!("BUTTON"),
            RU.settings.save,
            WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            false,
            ID_SAVE,
            cw - margin - cancel_w - px(8) - save_w,
            bottom_y,
            save_w,
            btn_h,
        );
        set_font(save, self.normal);
        set_font(cancel, self.normal);

        let _ = self.controls.set(Controls {
            tabs,
            general,
            network,
            updates,
            save,
            cancel,
        });
        self.refresh_network_hint();
        self.refresh_bridge();
        // SAFETY: `hwnd` owns the timer, which ends with the window at the latest.
        unsafe { SetTimer(Some(hwnd), BRIDGE_TIMER, BRIDGE_REFRESH_MS, None) };
        self.apply_update_info(&self.updater.status());
        self.select_tab(self.initial_tab);
    }

    fn refresh_bridge(&self) {
        if let Some(c) = self.controls.get() {
            let status = update::bridge_status(&self.network.connected_browsers(), &RU.settings);
            c.network
                .refresh_bridge(&status, self.extension_dir.is_some());
        }
    }

    fn select_tab(&self, tab: Tab) {
        let Some(c) = self.controls.get() else {
            return;
        };
        self.active_tab.set(tab);
        tab_select(c.tabs, tab.index());
        show(c.general.page, tab == Tab::General);
        show(c.network.page, tab == Tab::Network);
        show(c.updates.page, tab == Tab::Updates);
        self.sync_default_button();
        let focus_target = match tab {
            Tab::General => c.general.clipboard,
            Tab::Network => c.network.proxy_mode,
            Tab::Updates => c.updates.auto_check,
        };
        // SAFETY: `focus_target` belongs to this thread.
        let _ = unsafe { SetFocus(Some(focus_target)) };
    }

    fn sync_default_button(&self) {
        let Some(c) = self.controls.get() else {
            return;
        };
        for btn in [c.cancel, c.updates.check, c.updates.restart] {
            set_button_style(btn, BS_PUSHBUTTON);
        }
        set_button_style(c.save, BS_DEFPUSHBUTTON);
    }

    fn notify(&self, lparam: LPARAM) {
        // SAFETY: WM_NOTIFY's lparam points to an NMHDR.
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.idFrom != usize::try_from(ID_TABS).unwrap_or(0) {
            return;
        }
        if header.code == TCN_SELCHANGE
            && let Some(c) = self.controls.get()
        {
            let selected = Tab::from_index(tab_selected(c.tabs));
            if selected != self.active_tab.get() {
                self.select_tab(selected);
            }
        }
    }

    fn ctl_color(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let c = self.controls.get()?;
        let hdc = HDC(wparam.0 as *mut c_void);
        let control = HWND(lparam.0 as *mut c_void);
        let bg_idx = if self.high_contrast {
            COLOR_BTNFACE
        } else {
            COLOR_WINDOW
        };
        // SAFETY: `hdc` belongs to this notification; system colors and brushes need no release.
        unsafe {
            SetBkColor(hdc, COLORREF(GetSysColor(bg_idx)));
            if self.high_contrast {
                return Some(LRESULT(GetSysColorBrush(bg_idx).0 as isize));
            }
            if control == c.network.proxy_hint {
                let fg = if self.proxy_error.get() {
                    ERROR_RED
                } else {
                    MUTED_GRAY
                };
                SetTextColor(hdc, fg);
            } else if control == c.network.browser_note || control == c.network.bridge_note {
                SetTextColor(hdc, MUTED_GRAY);
            } else if control == c.updates.version && self.version_outdated.get() {
                SetTextColor(hdc, OUTDATED_AMBER);
            } else {
                SetTextColor(hdc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
            }
            Some(LRESULT(GetSysColorBrush(bg_idx).0 as isize))
        }
    }

    fn command(&self, hwnd: HWND, id: i32, code: u32) {
        match (id, code) {
            (ID_SAVE, BN_CLICKED) => {
                if let Some(prefs) = self.read_preferences_or_focus() {
                    self.close(hwnd, Outcome::Saved(prefs));
                }
            }
            (id, BN_CLICKED) if id == IDCANCEL.0 => self.close(hwnd, Outcome::Cancelled),
            (network::ID_PROXY_MODE, CBN_SELCHANGE) | (network::ID_PROXY_ADDR, EN_CHANGE) => {
                self.refresh_network_hint();
            }
            (network::ID_BRIDGE_FOLDER, BN_CLICKED) => {
                if let Some(dir) = &self.extension_dir {
                    shell::open(dir);
                }
            }
            (updates::ID_CHECK, BN_CLICKED) => {
                self.start_check(hwnd);
                self.sync_default_button();
            }
            (updates::ID_RESTART, BN_CLICKED) => {
                self.sync_default_button();
                if self.busy && !shell::ask_owned(hwnd, RU.window_title, RU.settings.restart_busy) {
                    return;
                }
                if let Some(prefs) = self.read_preferences_or_focus() {
                    self.close(hwnd, Outcome::Restart(prefs));
                }
            }
            _ => {}
        }
    }

    fn refresh_network_hint(&self) {
        let Some(c) = self.controls.get() else {
            return;
        };
        let invalid = c
            .network
            .refresh_hint(self.system_proxy.as_ref(), self.has_browsers);
        self.proxy_error.set(invalid);
    }

    fn read_preferences_or_focus(&self) -> Option<Preferences> {
        let c = self.controls.get()?;
        let (clipboard, close_to_tray, height_cap, downloads, telemetry) =
            c.general.read(&self.initial);
        let Ok((proxy, browser)) = c.network.read(&self.browser_choices) else {
            self.select_tab(Tab::Network);
            self.refresh_network_hint();
            // SAFETY: `proxy_addr` belongs to this thread.
            let _ = unsafe { SetFocus(Some(c.network.proxy_addr)) };
            return None;
        };
        let updates = c.updates.read();
        Some(Preferences {
            clipboard,
            close_to_tray,
            height_cap,
            downloads,
            proxy,
            browser,
            bridge: c.network.bridge_mode(),
            updates,
            telemetry,
        })
    }

    fn start_check(&self, hwnd: HWND) {
        if self.checking.replace(true) {
            return;
        }
        if let Some(c) = self.controls.get() {
            c.updates.set_checking();
        }
        let updater = Arc::clone(&self.updater);
        let pending = Arc::clone(&self.pending);
        let alive = Arc::clone(&self.alive);
        let target = hwnd.0.addr();
        let _ = thread::Builder::new()
            .name("settings-update".into())
            .spawn(move || {
                let info = updater.check();
                if let Ok(mut slot) = pending.lock() {
                    *slot = Some(info);
                }
                if alive.load(Ordering::Acquire) {
                    let target = HWND(std::ptr::without_provenance_mut(target));
                    // SAFETY: posts to this dialog if it is still alive; fails cleanly if gone.
                    let _ =
                        unsafe { PostMessageW(Some(target), WM_UPDATE_DONE, WPARAM(0), LPARAM(0)) };
                }
            });
    }

    fn finish_check(&self) {
        self.checking.set(false);
        let info = self.pending.lock().ok().and_then(|mut slot| slot.take());
        if let Some(info) = info {
            self.apply_update_info(&info);
        }
    }

    fn apply_update_info(&self, info: &UpdateInfo) {
        self.version_outdated.set(info.staged.is_some());
        if let Some(c) = self.controls.get() {
            c.updates.apply(info, self.checking.get());
            // SAFETY: redraws version label to pick up outdated highlight immediately.
            let _ = unsafe { InvalidateRect(Some(c.updates.version), None, true) };
        }
    }

    fn close(&self, hwnd: HWND, outcome: Outcome) {
        *self.outcome.borrow_mut() = outcome;
        self.alive.store(false, Ordering::Release);
        self.done.set(true);
        // SAFETY: `hwnd` belongs to this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: pointer in GWLP_USERDATA is the `DialogState` set at WM_NCCREATE and freed at WM_NCDESTROY.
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
        match (*state).message(hwnd, msg, wparam, lparam) {
            Some(result) => result,
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn page_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            // SAFETY: fills page interior with tab surface color (`COLOR_WINDOW` or HC `COLOR_BTNFACE`).
            unsafe {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &raw mut rect);
                let hc = GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0;
                let brush = GetSysColorBrush(if hc { COLOR_BTNFACE } else { COLOR_WINDOW });
                FillRect(hdc, &raw const rect, brush);
            }
            LRESULT(1)
        }
        WM_COMMAND | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            // SAFETY: forwards control notifications and static/button brush queries to the dialog.
            unsafe {
                if let Ok(parent) = GetParent(hwnd) {
                    return SendMessageW(parent, msg, Some(wparam), Some(lparam));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        // SAFETY: forwards every other message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn module_instance() -> Option<HINSTANCE> {
    // SAFETY: querying the current process's module handle requires no cleanup.
    unsafe { GetModuleHandleW(None) }
        .ok()
        .map(|m| HINSTANCE(m.0))
}

fn register_classes(instance: HINSTANCE) {
    REGISTER.call_once(|| {
        // SAFETY: system cursor/brush handles need no cleanup; structs outlive the calls.
        unsafe {
            let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let dialog_wc = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(u32::MAX),
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hCursor: cursor,
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                hIcon: shell::icon(),
                hIconSm: shell::small_icon(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&raw const dialog_wc);

            let page_wc = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(u32::MAX),
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(page_proc),
                hInstance: instance,
                hCursor: cursor,
                lpszClassName: PAGE_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&raw const page_wc);
        }
    });
}

fn create_page(parent: HWND, x: i32, y: i32, w: i32, h: i32, high_contrast: bool) -> HWND {
    // SAFETY: creates a child page container owned by the dialog and places it above the tab bar.
    let page = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            PAGE_CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPSIBLINGS,
            x,
            y,
            w,
            h,
            Some(parent),
            None,
            None,
            None,
        )
    }
    .unwrap_or_default();
    // SAFETY: `page` belongs to this thread.
    unsafe {
        SetWindowLongPtrW(page, GWLP_USERDATA, isize::from(high_contrast));
        let _ = SetWindowPos(page, Some(HWND_TOP), x, y, w, h, SWP_NOACTIVATE);
    }
    page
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
        right: scale(484, dpi),
        bottom: scale(452, dpi),
    };
    // SAFETY: `rect` is writable and outlives the call.
    let _ = unsafe { AdjustWindowRectEx(&raw mut rect, style, false, ex_style) };
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let mut owner_rect = RECT::default();
    // SAFETY: `owner_rect` outlives the call.
    let _ = unsafe { GetWindowRect(owner, &raw mut owner_rect) };
    let mut x = owner_rect.left + ((owner_rect.right - owner_rect.left) - width) / 2;
    let mut y = owner_rect.top + ((owner_rect.bottom - owner_rect.top) - height) / 2;

    // SAFETY: clamps into the owner monitor's work area so the dialog never lands off-screen.
    unsafe {
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(u32::MAX),
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &raw mut info).as_bool() {
            let work = info.rcWork;
            x = x.clamp(work.left, (work.right - width).max(work.left));
            y = y.clamp(work.top, (work.bottom - height).max(work.top));
        }
    }
    (x, y, width, height)
}

#[expect(clippy::too_many_arguments, reason = "Win32 child window parameters")]
pub(super) fn create_child(
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: u32,
    edge: bool,
    id: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> HWND {
    let text = HSTRING::from(text);
    let ex = if edge {
        WS_EX_CLIENTEDGE
    } else {
        WINDOW_EX_STYLE(0)
    };
    let menu = HMENU(std::ptr::without_provenance_mut(
        usize::try_from(id).unwrap_or(0),
    ));
    // SAFETY: `parent` belongs to this thread and strings outlive the call.
    unsafe {
        CreateWindowExW(
            ex,
            class,
            &text,
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(menu),
            None,
            None,
        )
    }
    .unwrap_or_default()
}

pub(super) fn set_font(control: HWND, font: HFONT) {
    // SAFETY: `font` outlives the dialog.
    unsafe {
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0.addr())),
            Some(LPARAM(1)),
        )
    };
}

pub(super) fn set_text(control: HWND, text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: `text` outlives the call.
    let _ = unsafe { SetWindowTextW(control, &text) };
}

pub(super) fn window_text(control: HWND) -> String {
    // SAFETY: allocates the exact UTF-16 buffer length requested.
    unsafe {
        let len = usize::try_from(GetWindowTextLengthW(control)).unwrap_or(0);
        let mut buf = vec![0; len + 1];
        let copied = usize::try_from(GetWindowTextW(control, &mut buf)).unwrap_or(0);
        String::from_utf16_lossy(&buf[..copied.min(len)])
    }
}

pub(super) fn cue_banner(edit: HWND, hint: &str) {
    let hint = HSTRING::from(hint);
    // SAFETY: the edit copies the hint during the call.
    unsafe {
        SendMessageW(
            edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(hint.as_ptr() as isize)),
        )
    };
}

pub(super) fn enable(control: HWND, enabled: bool) {
    // SAFETY: `control` belongs to this thread.
    let _ = unsafe { EnableWindow(control, enabled) };
}

pub(super) fn show(control: HWND, visible: bool) {
    // SAFETY: `control` belongs to this thread.
    let _ = unsafe { ShowWindow(control, if visible { SW_SHOW } else { SW_HIDE }) };
}

pub(super) fn set_checked(control: HWND, checked: bool) {
    let value = usize::from(checked);
    // SAFETY: value-only message.
    unsafe { SendMessageW(control, BM_SETCHECK, Some(WPARAM(value)), Some(LPARAM(0))) };
}

pub(super) fn is_checked(control: HWND) -> bool {
    // SAFETY: value-only message.
    unsafe { SendMessageW(control, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))) }.0
        == isize::try_from(BST_CHECKED).unwrap_or(1)
}

pub(super) fn combo_add(combo: HWND, item: &str) {
    let item = HSTRING::from(item);
    // SAFETY: the combo copies the string during the call.
    unsafe {
        SendMessageW(
            combo,
            CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(item.as_ptr() as isize)),
        )
    };
}

pub(super) fn combo_select(combo: HWND, index: usize) {
    // SAFETY: value-only message.
    unsafe { SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0))) };
}

pub(super) fn combo_selected(combo: HWND) -> usize {
    // SAFETY: value-only message.
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
    usize::try_from(index.0).unwrap_or(0)
}

fn tab_insert(tabs: HWND, index: usize, title: &str) {
    let title = HSTRING::from(title);
    let item = TCITEMW {
        mask: TCIF_TEXT,
        pszText: PWSTR(title.as_ptr().cast_mut()),
        ..Default::default()
    };
    // SAFETY: `tabs` copies the string during TCM_INSERTITEMW.
    unsafe {
        SendMessageW(
            tabs,
            TCM_INSERTITEMW,
            Some(WPARAM(index)),
            Some(LPARAM(std::ptr::from_ref(&item) as isize)),
        );
    }
}

fn tab_select(tabs: HWND, index: usize) {
    // SAFETY: value-only message.
    unsafe { SendMessageW(tabs, TCM_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0))) };
}

fn tab_selected(tabs: HWND) -> usize {
    // SAFETY: value-only message.
    let idx = unsafe { SendMessageW(tabs, TCM_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
    usize::try_from(idx.0).unwrap_or(0)
}

fn set_button_style(button: HWND, style: i32) {
    let style = usize::try_from(style).unwrap_or(0);
    // SAFETY: value-only message; `LPARAM(1)` redraws the button border immediately.
    unsafe { SendMessageW(button, BM_SETSTYLE, Some(WPARAM(style)), Some(LPARAM(1))) };
}

fn low(value: usize) -> i32 {
    u16::try_from(value & 0xFFFF).map_or(0, i32::from)
}

fn high(value: usize) -> u32 {
    u16::try_from((value >> 16) & 0xFFFF).map_or(0, u32::from)
}
