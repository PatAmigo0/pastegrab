use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use pastegrab_app::board::{Activity, Board, Change, Row};
use pastegrab_app::network::SharedNetwork;
use pastegrab_app::ports::ViewUpdate;
use pastegrab_app::queue::{Input, Paste, Preferences};
use pastegrab_app::runtime::Handle;
use pastegrab_app::tutorial::{self as guide, Target};
use pastegrab_domain::job::{FailureKind, JobId, JobState};
use pastegrab_domain::link::analyze;
use pastegrab_domain::network::DownloadRoute;
use pastegrab_domain::plan::format_timecode;
use pastegrab_domain::profile::ProfileKind;
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_BTNFACE, COLOR_BTNSHADOW, COLOR_HIGHLIGHT, COLOR_WINDOWTEXT,
    CreateFontIndirectW, CreateSolidBrush, DeleteObject, EndPaint, FW_SEMIBOLD, FillRect,
    FrameRect, GetSysColor, GetSysColorBrush, HBRUSH, HDC, HFONT, InvalidateRect, PAINTSTRUCT,
    SetBkColor, SetBkMode, SetTextColor, TRANSPARENT, UpdateWindow,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{
    SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX, SS_NOTIFY, SS_PATHELLIPSIS, SS_RIGHT,
};
use windows::Win32::UI::Controls::{
    EM_SETCUEBANNER, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES, ICC_TAB_CLASSES,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS, LVCF_TEXT, LVCF_WIDTH,
    LVCOLUMNW, LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_ENSUREVISIBLE, LVM_GETNEXTITEM,
    LVM_INSERTCOLUMNW, LVM_REDRAWITEMS, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE,
    LVM_SETITEMCOUNT, LVM_SETITEMSTATE, LVN_GETDISPINFOW, LVN_ITEMACTIVATE, LVN_KEYDOWN,
    LVNI_SELECTED, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_NOSORTHEADER, LVS_OWNERDATA,
    LVS_REPORT, LVS_SHAREIMAGELISTS, LVS_SHOWSELALWAYS, LVS_SINGLESEL, LVSICF_NOSCROLL, NM_CLICK,
    NM_CUSTOMDRAW, NMHDR, NMITEMACTIVATE, NMLVCUSTOMDRAW, NMLVDISPINFOW, NMLVKEYDOWN, WC_LISTVIEWW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, SetFocus, VK_CONTROL, VK_DELETE, VK_INSERT, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BM_SETSTYLE, BN_CLICKED, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, CreatePopupMenu, CreateWindowExW, DC_HASDEFID, DM_GETDEFID,
    DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, EN_CHANGE, ES_AUTOHSCROLL,
    GWLP_USERDATA, GetClientRect, GetCursorPos, GetDlgCtrlID, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HMENU, HMENU as MENU,
    HTTRANSPARENT, HWND_BOTTOM, IDC_ARROW, IDCANCEL, IsDialogMessageW, LoadCursorW, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, MoveWindow, NONCLIENTMETRICSW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SM_CXVSCROLL, SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA,
    STN_CLICKED, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, TranslateMessage, UIS_SET, UISF_HIDEACCEL, UISF_HIDEFOCUS, WA_INACTIVE,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU,
    WM_COPYDATA, WM_CREATE, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_ENDSESSION,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCCREATE, WM_NCDESTROY,
    WM_NCHITTEST, WM_NOTIFY, WM_PAINT, WM_PASTE, WM_QUERYENDSESSION, WM_SETFONT, WM_SETTINGCHANGE,
    WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED, WM_TIMER, WM_UPDATEUISTATE, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::bridge::{WM_CORE, WinView};
use super::dpi;
use super::extension;
use super::fade::{self, Fade};
use super::failure;
use super::instance::FORWARD;
use super::rows::{self, PaintContext, ProgressTheme, RowFades, RowHeight};
use super::settings;
use super::shell;
use super::taskbar::Taskbar;
use super::tray::{Tray, TrayAction, WM_TRAY};
use super::tutorial::{self, Guide};
use crate::cell::{ButtonWidths, RowAction, scale};
use crate::text;
use crate::update::UpdateControl;

/// The window class, which a second start looks for.
pub(super) const CLASS: PCWSTR = w!("pastegrab");
const BANNER_BG_CLASS: PCWSTR = w!("pastegrab_banner_bg");
static BANNER_CLASS_REGISTERED: OnceLock<()> = OnceLock::new();

/// Paste shortcut outside text boxes: read the clipboard as a new link.
const WM_PASTE_ANYWHERE: u32 = WM_APP + 2;

const MENU_OPEN: i32 = 1;
const MENU_FOLDER: i32 = 2;
const MENU_RETRY: i32 = 3;
const MENU_DETAILS: i32 = 4;
const MENU_CANCEL: i32 = 5;

const ID_LINK: i32 = 101;
const ID_ANALYZE: i32 = 102;
const ID_TITLE: i32 = 103;
const ID_DETAIL: i32 = 104;
const ID_PROFILE: i32 = 105;
const ID_DOWNLOAD: i32 = 106;
const ID_LIST: i32 = 107;
const ID_FOLDER: i32 = 108;
const ID_CHANGE: i32 = 109;
const ID_CLEAR: i32 = 110;
const ID_HELP: i32 = 111;
const ID_MENU: i32 = 112;
/// Items of the menu under `ID_MENU`.
const MENU_SETTINGS: i32 = 1;
const MENU_EXTENSION: i32 = 2;
const ID_BANNER_TEXT: i32 = 113;
const ID_BANNER_ACTION: i32 = 114;
const ID_BANNER_DISMISS: i32 = 115;
const ID_FRAG_LABEL: i32 = 116;
const ID_FRAG_FROM_LABEL: i32 = 117;
const ID_FRAG_FROM: i32 = 118;
const ID_FRAG_TO_LABEL: i32 = 119;
const ID_FRAG_TO: i32 = 126;
const ID_FRAG_STATUS: i32 = 127;
const ID_VERSION_BADGE: i32 = 128;

/// Soft slate-blue surface (RGB 235, 244, 255) for update notifications.
const BANNER_BG: u32 = 0x00FF_F4EB;
/// Left accent bar (RGB 37, 99, 235).
const BANNER_ACCENT: u32 = 0x00EB_6325;
/// Banner outline (RGB 189, 213, 240).
const BANNER_BORDER: u32 = 0x00F0_D5BD;
/// Error text color (RGB 160, 40, 40).
const ERROR_RED: u32 = 0x0028_28A0;
/// Outdated version badge highlight (RGB 179, 89, 0).
const OUTDATED_AMBER: u32 = 0x0000_59B3;
/// Muted hint color (RGB 96, 96, 96).
const MUTED_TEXT: u32 = 0x0060_6060;

/// What the window starts with.
pub struct Startup {
    /// Where files go.
    pub dest: PathBuf,
    /// Links from the command line, analyzed as soon as the window shows.
    pub text: String,
    /// The highest tutorial version the person already saw.
    pub tutorial_seen: u32,
    /// User-editable preferences loaded at start.
    pub preferences: Preferences,
    /// Shared live network configuration and OS probes.
    pub network: SharedNetwork,
    /// Update status and manual check port.
    pub updater: Arc<dyn UpdateControl>,
    /// Running version string (for banners and diagnostic reports).
    pub version: String,
    /// True once when this run started on a newer version than last seen.
    pub just_updated: bool,
    /// Version already staged on disk at startup, if any.
    pub staged_update: Option<String>,
    /// Reads the recent scrubbed log tail for diagnostic reports.
    pub recent_log: Arc<dyn Fn(usize) -> String + Send + Sync>,
}

/// Shows the window, calls `shown` once it is on screen, and runs its message loop until the
/// person closes it. Returns `Ok(true)` when the person chose to restart into a staged update.
///
/// # Errors
///
/// The system's reason when the window can't be created.
pub fn run(
    core: Handle,
    view: Arc<WinView>,
    startup: Startup,
    shown: impl FnOnce(),
    on_shutdown: impl Fn() + 'static,
) -> Result<bool, String> {
    let common = INITCOMMONCONTROLSEX {
        dwSize: size_u32::<INITCOMMONCONTROLSEX>(),
        dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES | ICC_TAB_CLASSES,
    };
    // SAFETY: once per thread before any window or COM call; failures only cost the folder
    // picker or the visual style, and the structure outlives the call.
    let instance = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = InitCommonControlsEx(&raw const common);
        GetModuleHandleW(None).map_err(|e| e.to_string())?
    };
    let instance = HINSTANCE(instance.0);
    let class = CLASS;
    let wc = WNDCLASSEXW {
        cbSize: size_u32::<WNDCLASSEXW>(),
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        // SAFETY: system cursor and brush handles need no release.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        // SAFETY: as above.
        hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
        hIcon: shell::icon(),
        hIconSm: shell::small_icon(),
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `wc` and the class name outlive the call.
    if unsafe { RegisterClassExW(&raw const wc) } == 0 {
        return Err("RegisterClassExW failed".into());
    }
    dpi::enable();
    let dpi = dpi::for_primary();
    let restart = Rc::new(Cell::new(false));
    let ui = Box::into_raw(Box::new(Ui::new(
        core,
        view,
        startup,
        dpi,
        Rc::clone(&restart),
        Box::new(on_shutdown),
    )));
    let title = HSTRING::from(RU.window_title);
    let (win_x, win_y, win_w, win_h) = initial_window_bounds(dpi);
    // SAFETY: `ui` stays alive until WM_NCDESTROY takes it back; the strings outlive the call.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            win_x,
            win_y,
            win_w,
            win_h,
            None,
            None,
            Some(instance),
            Some(ui.cast_const().cast::<c_void>()),
        )
    }
    .map_err(|e| e.to_string())?;
    // SAFETY: the window belongs to this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = UpdateWindow(hwnd);
    }
    shown();
    // SAFETY: as above, and `msg` is ours.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            let ctrl = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
            let shift = GetKeyState(i32::from(VK_SHIFT.0)) < 0;
            let alt = GetKeyState(i32::from(VK_MENU.0)) < 0;
            let paste = msg.message == WM_KEYDOWN
                && !alt
                && ((msg.wParam.0 == usize::from(b'V') && ctrl)
                    || (msg.wParam.0 == usize::from(VK_INSERT.0) && shift && !ctrl));
            let ctrl_id = GetDlgCtrlID(msg.hwnd);
            if paste && ctrl_id != ID_LINK && ctrl_id != ID_FRAG_FROM && ctrl_id != ID_FRAG_TO {
                let _ = PostMessageW(Some(hwnd), WM_PASTE_ANYWHERE, WPARAM(0), LPARAM(0));
                continue;
            }
            if !IsDialogMessageW(hwnd, &raw const msg).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    }
    Ok(restart.get())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Windows passes this window's own messages; the pointer in GWLP_USERDATA is the
    // `Ui` from `run`, set at WM_NCCREATE and taken back at WM_NCDESTROY.
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let ui = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui;
        if ui.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ui));
            return LRESULT(0);
        }
        match (*ui).message(hwnd, msg, wparam, lparam) {
            Some(result) => result,
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Controls {
    link: HWND,
    analyze: HWND,
    menu: HWND,
    help: HWND,
    banner_bg: HWND,
    banner_text: HWND,
    banner_action: HWND,
    banner_dismiss: HWND,
    title: HWND,
    detail: HWND,
    profile: HWND,
    download: HWND,
    frag_label: HWND,
    frag_from_label: HWND,
    frag_from: HWND,
    frag_to_label: HWND,
    frag_to: HWND,
    frag_status: HWND,
    list: HWND,
    folder: HWND,
    change: HWND,
    clear: HWND,
    version_badge: HWND,
}

impl Controls {
    /// Every child control of the window; `layout` places them.
    #[expect(clippy::too_many_lines, reason = "flat Win32 control creation table")]
    fn new(hwnd: HWND) -> Self {
        register_banner_class();
        let tab = WS_TABSTOP.0;
        let label = SS_NOPREFIX.0 | SS_ENDELLIPSIS.0;
        let vlabel = label | SS_CENTERIMAGE.0;
        Self {
            link: child(
                hwnd,
                w!("EDIT"),
                "",
                tab | ES_AUTOHSCROLL as u32,
                true,
                ID_LINK,
            ),
            analyze: child(
                hwnd,
                w!("BUTTON"),
                RU.analyze,
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_ANALYZE,
            ),
            menu: child(
                hwnd,
                w!("BUTTON"),
                RU.main_menu.button,
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_MENU,
            ),
            help: child(
                hwnd,
                w!("BUTTON"),
                RU.help,
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_HELP,
            ),
            banner_bg: custom_child(hwnd, BANNER_BG_CLASS),
            banner_text: child(hwnd, w!("STATIC"), "", vlabel, false, ID_BANNER_TEXT),
            banner_action: child(
                hwnd,
                w!("BUTTON"),
                "",
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_BANNER_ACTION,
            ),
            banner_dismiss: child(
                hwnd,
                w!("BUTTON"),
                "",
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_BANNER_DISMISS,
            ),
            title: child(hwnd, w!("STATIC"), "", label, false, ID_TITLE),
            detail: child(hwnd, w!("STATIC"), "", label, false, ID_DETAIL),
            profile: child(
                hwnd,
                w!("COMBOBOX"),
                "",
                tab | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
                false,
                ID_PROFILE,
            ),
            download: child(
                hwnd,
                w!("BUTTON"),
                RU.download,
                tab | BS_DEFPUSHBUTTON as u32,
                false,
                ID_DOWNLOAD,
            ),
            frag_label: child(
                hwnd,
                w!("STATIC"),
                RU.fragment.label,
                SS_NOPREFIX.0 | SS_CENTERIMAGE.0,
                false,
                ID_FRAG_LABEL,
            ),
            frag_from_label: child(
                hwnd,
                w!("STATIC"),
                RU.fragment.from,
                SS_NOPREFIX.0 | SS_CENTERIMAGE.0,
                false,
                ID_FRAG_FROM_LABEL,
            ),
            frag_from: child(
                hwnd,
                w!("EDIT"),
                "",
                tab | ES_AUTOHSCROLL as u32,
                true,
                ID_FRAG_FROM,
            ),
            frag_to_label: child(
                hwnd,
                w!("STATIC"),
                RU.fragment.to,
                SS_NOPREFIX.0 | SS_CENTERIMAGE.0,
                false,
                ID_FRAG_TO_LABEL,
            ),
            frag_to: child(
                hwnd,
                w!("EDIT"),
                "",
                tab | ES_AUTOHSCROLL as u32,
                true,
                ID_FRAG_TO,
            ),
            frag_status: child(
                hwnd,
                w!("STATIC"),
                RU.fragment.whole,
                vlabel,
                false,
                ID_FRAG_STATUS,
            ),
            list: child(
                hwnd,
                WC_LISTVIEWW,
                "",
                tab | LVS_REPORT
                    | LVS_OWNERDATA
                    | LVS_SINGLESEL
                    | LVS_SHOWSELALWAYS
                    | LVS_NOSORTHEADER
                    | LVS_SHAREIMAGELISTS,
                true,
                ID_LIST,
            ),
            folder: child(
                hwnd,
                w!("STATIC"),
                "",
                SS_NOPREFIX.0 | SS_PATHELLIPSIS.0 | SS_CENTERIMAGE.0,
                false,
                ID_FOLDER,
            ),
            change: child(
                hwnd,
                w!("BUTTON"),
                RU.change_folder,
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_CHANGE,
            ),
            clear: child(
                hwnd,
                w!("BUTTON"),
                RU.clear,
                tab | BS_PUSHBUTTON as u32,
                false,
                ID_CLEAR,
            ),
            version_badge: child(
                hwnd,
                w!("STATIC"),
                "",
                SS_NOPREFIX.0 | SS_CENTERIMAGE.0 | SS_RIGHT.0 | SS_NOTIFY.0,
                false,
                ID_VERSION_BADGE,
            ),
        }
    }
}

struct Fonts {
    normal: HFONT,
    bold: HFONT,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        // SAFETY: the window that used the fonts is gone when its `Ui` drops.
        unsafe {
            let _ = DeleteObject(self.normal.into());
            let _ = DeleteObject(self.bold.into());
        }
    }
}

struct Brush(HBRUSH);

impl Brush {
    fn solid(color: u32) -> Self {
        // SAFETY: freed in `Drop`.
        Self(unsafe { CreateSolidBrush(COLORREF(color)) })
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        // SAFETY: owned solid brush created by `Brush::solid`.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Hidden,
    Notice,
    Shown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BannerState {
    Hidden,
    UpdateReady(String),
    JustUpdated(String),
}

/// The window's state. Each field is borrowed only between Win32 calls, because a message sent
/// to a control can come back into the window procedure before it returns.
struct Ui {
    core: Handle,
    view: Arc<WinView>,
    board: RefCell<Board>,
    dest: RefCell<PathBuf>,
    startup: RefCell<Option<String>>,
    controls: OnceCell<Controls>,
    fonts: RefCell<Option<Fonts>>,
    banner_brush: Brush,
    dpi: Cell<i32>,
    banner: RefCell<BannerState>,
    available_update: RefCell<Option<String>>,
    update_notified: Cell<bool>,
    version: String,
    version_unseen: Cell<bool>,
    card: Cell<Card>,
    card_has_fragment: Cell<bool>,
    frag_job: Cell<Option<JobId>>,
    frag_editing: Cell<bool>,
    frag_invalid: Cell<bool>,
    notice: Cell<&'static str>,
    link_len: Cell<usize>,
    clipboard: RefCell<String>,
    taskbar: Taskbar,
    tray: Tray,
    fade: Fade,
    row_fades: RowFades,
    button_widths: Cell<ButtonWidths>,
    row_height: RefCell<Option<RowHeight>>,
    progress_theme: RefCell<Option<ProgressTheme>>,
    high_contrast: Cell<bool>,
    clear_enabled: Cell<bool>,
    guide: Guide,
    prefs: RefCell<Preferences>,
    network: SharedNetwork,
    updater: Arc<dyn UpdateControl>,
    recent_log: Arc<dyn Fn(usize) -> String + Send + Sync>,
    restart: Rc<Cell<bool>>,
    force_close: Cell<bool>,
    on_shutdown: Box<dyn Fn()>,
}

impl Ui {
    fn new(
        core: Handle,
        view: Arc<WinView>,
        startup: Startup,
        dpi: i32,
        restart: Rc<Cell<bool>>,
        on_shutdown: Box<dyn Fn()>,
    ) -> Self {
        let notify_updates = startup.preferences.updates.notify;
        let initial_banner = if let Some(ver) = &startup.staged_update
            && notify_updates
        {
            BannerState::UpdateReady(ver.clone())
        } else if startup.just_updated {
            BannerState::JustUpdated(startup.version.clone())
        } else {
            BannerState::Hidden
        };
        Self {
            core,
            view,
            board: RefCell::default(),
            dest: RefCell::new(startup.dest),
            startup: RefCell::new(Some(startup.text).filter(|text| !text.trim().is_empty())),
            controls: OnceCell::new(),
            fonts: RefCell::new(None),
            banner_brush: Brush::solid(BANNER_BG),
            dpi: Cell::new(dpi),
            banner: RefCell::new(initial_banner),
            available_update: RefCell::new(startup.staged_update),
            update_notified: Cell::new(false),
            version: startup.version,
            version_unseen: Cell::new(startup.just_updated),
            card: Cell::new(Card::Hidden),
            card_has_fragment: Cell::new(false),
            frag_job: Cell::new(None),
            frag_editing: Cell::new(false),
            frag_invalid: Cell::new(false),
            notice: Cell::new(""),
            link_len: Cell::new(0),
            clipboard: RefCell::default(),
            taskbar: Taskbar::new(),
            tray: Tray::new(),
            fade: Fade::default(),
            row_fades: RowFades::default(),
            button_widths: Cell::new(ButtonWidths::default()),
            row_height: RefCell::new(None),
            progress_theme: RefCell::new(None),
            high_contrast: Cell::new(rows::high_contrast()),
            clear_enabled: Cell::new(false),
            guide: Guide::new(startup.tutorial_seen),
            prefs: RefCell::new(startup.preferences),
            network: startup.network,
            updater: startup.updater,
            recent_log: startup.recent_log,
            restart,
            force_close: Cell::new(false),
            on_shutdown,
        }
    }

    fn message(&self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_CREATE => self.create(hwnd),
            WM_SIZE => self.layout(hwnd),
            WM_DPICHANGED => self.dpi_changed(hwnd, wparam, lparam),
            WM_GETMINMAXINFO => {
                // SAFETY: WM_GETMINMAXINFO's lparam points to a MINMAXINFO for this call.
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let dpi = self.dpi.get();
                info.ptMinTrackSize.x = scale(640, dpi);
                info.ptMinTrackSize.y = scale(460, dpi);
            }
            WM_COMMAND => self.command(hwnd, low(wparam.0), high(wparam.0)),
            WM_NOTIFY => return self.notify(hwnd, lparam),
            WM_CTLCOLORSTATIC => return self.ctl_color_static(wparam, lparam),
            DM_GETDEFID => {
                let id = self.default_button();
                let packed = usize::try_from(id).unwrap_or(0) | (DC_HASDEFID as usize) << 16;
                return Some(LRESULT(packed.cast_signed()));
            }
            WM_CORE => self.drain(hwnd),
            created if created == self.taskbar.created() => self.taskbar.attach(hwnd),
            created if created == self.tray.created() => self.tray.reattach(hwnd),
            WM_TRAY => match self.tray.message(hwnd, lparam) {
                TrayAction::Exit => self.exit_from_tray(hwnd),
                TrayAction::OpenUpdates => self.open_settings(hwnd, settings::Tab::Updates),
                TrayAction::None => {}
            },
            WM_LBUTTONDOWN => {
                self.return_focus_to_link(hwnd);
                return None;
            }
            WM_TIMER if wparam.0 == fade::TIMER => {
                let ended = self.fade.tick(hwnd);
                if ended & fade::TUTORIAL != 0 && self.guide.finish_close() {
                    self.layout(hwnd);
                }
            }
            WM_TIMER if wparam.0 == rows::TIMER => {
                let board = self.board.borrow();
                self.row_fades
                    .tick(hwnd, self.controls().list, board.rows());
            }
            WM_THEMECHANGED => {
                let list = self.controls().list;
                let _ = self.progress_theme.replace(ProgressTheme::open(list));
                self.high_contrast.set(rows::high_contrast());
                self.layout(hwnd);
                return None;
            }
            WM_SYSCOLORCHANGE | WM_SETTINGCHANGE => {
                self.high_contrast.set(rows::high_contrast());
                self.layout(hwnd);
                return None;
            }
            WM_ACTIVATE => {
                if u32::try_from(low(wparam.0)).unwrap_or(0) != WA_INACTIVE {
                    self.tray.on_activate(hwnd);
                    if self.prefs.borrow().clipboard {
                        self.pick_up(hwnd, false);
                    }
                }
                return None;
            }
            WM_PASTE | WM_PASTE_ANYWHERE => self.pick_up(hwnd, true),
            WM_CONTEXTMENU if wparam.0 == self.controls().list.0.addr() => self.context_menu(hwnd),
            WM_COPYDATA => return Some(self.copy_data(hwnd, lparam)),
            WM_CLOSE => self.close(hwnd),
            WM_QUERYENDSESSION => return Some(LRESULT(1)),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    self.mark_version_seen();
                    self.tray.remove(hwnd);
                    (self.on_shutdown)();
                }
            }
            WM_DESTROY => {
                self.mark_version_seen();
                self.guide.clear();
                self.tray.remove(hwnd);
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn ctl_color_static(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let hdc = HDC(wparam.0 as *mut c_void);
        let control = HWND(lparam.0 as *mut c_void);
        let hc = self.high_contrast.get();
        if let Some(brush) = self.guide.ctl_color(hdc, control, hc) {
            return Some(LRESULT(brush.0 as isize));
        }
        let c = self.controls();
        if control == c.banner_text && !hc {
            // SAFETY: `hdc` belongs to WM_CTLCOLORSTATIC; `banner_brush` outlives the controls.
            unsafe {
                SetBkColor(hdc, COLORREF(BANNER_BG));
                SetTextColor(hdc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
            }
            return Some(LRESULT(self.banner_brush.0.0 as isize));
        }
        if control == c.frag_status && !hc {
            let color = if self.frag_invalid.get() {
                ERROR_RED
            } else {
                MUTED_TEXT
            };
            // SAFETY: `hdc` belongs to WM_CTLCOLORSTATIC; system brush needs no release.
            unsafe {
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(color));
                return Some(LRESULT(GetSysColorBrush(COLOR_BTNFACE).0 as isize));
            }
        }
        if control == c.version_badge && !hc {
            let color = if self.available_update.borrow().is_some() {
                OUTDATED_AMBER
            } else {
                MUTED_TEXT
            };
            // SAFETY: `hdc` belongs to WM_CTLCOLORSTATIC; system brush needs no release.
            unsafe {
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(color));
                return Some(LRESULT(GetSysColorBrush(COLOR_BTNFACE).0 as isize));
            }
        }
        None
    }

    fn mark_version_seen(&self) {
        if self.version_unseen.replace(false) {
            let _ = self.core.send(Input::VersionSeen(self.version.clone()));
        }
    }

    fn copy_data(&self, hwnd: HWND, lparam: LPARAM) -> LRESULT {
        // SAFETY: WM_COPYDATA's lparam points to a COPYDATASTRUCT valid for this call.
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if data.dwData == FORWARD {
            self.tray.unpark(hwnd);
            if !data.lpData.is_null() {
                let units = usize::try_from(data.cbData).unwrap_or(0) / 2;
                // SAFETY: the sender's buffer holds `cbData` bytes of UTF-16 for this call.
                let text = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u16>(), units) };
                let text = String::from_utf16_lossy(text);
                if !text.trim().is_empty() {
                    self.submit(text);
                }
            }
        }
        LRESULT(1)
    }

    fn is_busy(&self) -> bool {
        self.board.borrow().activity() != Activity::Idle
    }

    fn close(&self, hwnd: HWND) {
        if self.prefs.borrow().close_to_tray && !self.force_close.get() {
            self.tray.park(hwnd);
            return;
        }
        if !self.force_close.get()
            && self.is_busy()
            && !shell::ask_owned(hwnd, RU.window_title, RU.tray.close_busy)
        {
            return;
        }
        self.tray.remove(hwnd);
        // SAFETY: `hwnd` belongs to this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }

    fn exit_from_tray(&self, hwnd: HWND) {
        if self.is_busy() && !shell::ask(RU.window_title, RU.tray.close_busy) {
            return;
        }
        self.force_close.set(true);
        self.tray.remove(hwnd);
        // SAFETY: `hwnd` belongs to this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }

    fn restart_into_update(&self, hwnd: HWND) {
        if self.is_busy() && !shell::ask_owned(hwnd, RU.window_title, RU.settings.restart_busy) {
            return;
        }
        self.restart.set(true);
        self.force_close.set(true);
        self.tray.remove(hwnd);
        // SAFETY: `hwnd` belongs to this thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }

    /// Drops the menu under its button; the extension item needs a running bridge.
    fn open_menu(&self, hwnd: HWND) {
        let mut button = RECT::default();
        // SAFETY: `button` outlives the call.
        let _ = unsafe { GetWindowRect(self.controls().menu, &raw mut button) };
        let items = [
            (MENU_SETTINGS, RU.main_menu.settings, true),
            (
                MENU_EXTENSION,
                RU.main_menu.extension,
                self.network.bridge().is_some(),
            ),
        ];
        let below = POINT {
            x: button.left,
            y: button.bottom,
        };
        match popup_at(hwnd, &items, below) {
            Some(MENU_SETTINGS) => self.open_settings(hwnd, settings::Tab::General),
            Some(MENU_EXTENSION) => extension::save_to_downloads(hwnd, &self.network),
            _ => {}
        }
    }

    fn open_settings(&self, hwnd: HWND, initial_tab: settings::Tab) {
        let Some((normal, bold)) = self.fonts.borrow().as_ref().map(|f| (f.normal, f.bold)) else {
            return;
        };
        let current = self.prefs.borrow().clone();
        let outcome = settings::open(
            hwnd,
            self.dpi.get(),
            normal,
            bold,
            current,
            self.is_busy(),
            Arc::clone(&self.updater),
            &self.network,
            initial_tab,
        );
        match outcome {
            settings::Outcome::Cancelled => {}
            settings::Outcome::Saved(prefs) => {
                let notify_off = !prefs.updates.notify;
                self.prefs.borrow_mut().clone_from(&prefs);
                let _ = self.core.send(Input::Preferences(prefs));
                if notify_off && matches!(*self.banner.borrow(), BannerState::UpdateReady(_)) {
                    *self.banner.borrow_mut() = BannerState::Hidden;
                    self.refresh_banner();
                }
            }
            settings::Outcome::Restart(prefs) => {
                self.prefs.borrow_mut().clone_from(&prefs);
                let _ = self.core.send(Input::Preferences(prefs));
                self.restart.set(true);
                self.force_close.set(true);
                self.tray.remove(hwnd);
                // SAFETY: `hwnd` belongs to this thread.
                let _ = unsafe { DestroyWindow(hwnd) };
                return;
            }
        }
        // A manual check inside Settings may have staged an update; sync the footer badge.
        if let Some(staged) = self.updater.status().staged {
            let changed = self.available_update.borrow().as_deref() != Some(staged.as_str());
            if changed {
                *self.available_update.borrow_mut() = Some(staged.clone());
                if self.prefs.borrow().updates.notify {
                    *self.banner.borrow_mut() = BannerState::UpdateReady(staged);
                    self.refresh_banner();
                }
            }
        }
        self.refresh_version_badge();
        self.layout(hwnd);
        self.return_focus_to_link(hwnd);
    }

    fn open_failure(&self, hwnd: HWND, id: JobId) {
        let Some((normal, bold)) = self.fonts.borrow().as_ref().map(|f| (f.normal, f.bold)) else {
            return;
        };
        let found = {
            let board = self.board.borrow();
            board.rows().iter().find(|r| r.id == id).and_then(|row| {
                let JobState::Failed(kind) = row.state else {
                    return None;
                };
                Some((row.clone(), kind))
            })
        };
        let Some((row, kind)) = found else {
            return;
        };
        let recent = (self.recent_log)(80);
        let offer_browser = self.network.has_connected_browser()
            && text::failure_offers_browser(kind, self.network.config().bridge);
        match failure::open(
            hwnd,
            self.dpi.get(),
            normal,
            bold,
            &self.version,
            &row,
            kind,
            &recent,
            offer_browser,
        ) {
            failure::Outcome::Close => {}
            failure::Outcome::Retry => {
                let _ = self.core.send(Input::Retry(id));
            }
            failure::Outcome::RetryViaBrowser => {
                let _ = self.core.send(Input::RetryViaBrowser(id));
            }
            failure::Outcome::OpenSettings => {
                let tab = if kind == FailureKind::EngineOutdated {
                    settings::Tab::Updates
                } else {
                    settings::Tab::Network
                };
                self.open_settings(hwnd, tab);
            }
        }
    }

    /// Resets `BS_DEFPUSHBUTTON` on non-default buttons so mouse clicks never leave a stuck blue
    /// focus outline behind.
    fn sync_default_button(&self) {
        let c = self.controls();
        let def = self.default_button();
        for (id, button) in [
            (ID_ANALYZE, c.analyze),
            (ID_MENU, c.menu),
            (ID_HELP, c.help),
            (ID_BANNER_ACTION, c.banner_action),
            (ID_BANNER_DISMISS, c.banner_dismiss),
            (ID_DOWNLOAD, c.download),
            (ID_CHANGE, c.change),
            (ID_CLEAR, c.clear),
        ] {
            let style = if id == def {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
            set_button_style(button, style);
        }
    }

    /// Moves focus back to the link input after toolbar button clicks and hides mouse focus cues.
    fn return_focus_to_link(&self, hwnd: HWND) {
        let c = self.controls();
        // SAFETY: `c.link` and `hwnd` belong to this thread.
        unsafe {
            let _ = SetFocus(Some(c.link));
            let lo = UIS_SET & 0xFFFF;
            let hi = (UISF_HIDEFOCUS | UISF_HIDEACCEL) & 0xFFFF;
            let uis = usize::try_from(lo | (hi << 16)).unwrap_or(0);
            SendMessageW(hwnd, WM_UPDATEUISTATE, Some(WPARAM(uis)), Some(LPARAM(0)));
        }
        self.sync_default_button();
    }

    fn refresh_version_badge(&self) {
        let c = self.controls();
        let outdated = self.available_update.borrow().is_some();
        let label = if outdated {
            (RU.banner.version_badge_outdated)(&self.version)
        } else {
            (RU.banner.version_badge)(&self.version)
        };
        set_text(c.version_badge, &label);
        if let Some(fonts) = self.fonts.borrow().as_ref() {
            set_font(
                c.version_badge,
                if outdated { fonts.bold } else { fonts.normal },
            );
        }
        // SAFETY: invalidates badge so color flips cleanly between gray and outdated amber.
        let _ = unsafe { InvalidateRect(Some(c.version_badge), None, true) };
    }

    fn announce_available_update(&self, hwnd: HWND, version: &str) {
        if !self.prefs.borrow().updates.notify || self.update_notified.replace(true) {
            return;
        }
        self.tray.announce_update(
            hwnd,
            RU.notices.update_title,
            &(RU.notices.update_body)(version),
        );
    }

    fn controls(&self) -> Controls {
        self.controls.get().copied().unwrap_or_default()
    }

    fn create(&self, hwnd: HWND) {
        let dpi = dpi::for_window(hwnd);
        self.dpi.set(dpi);
        let controls = Controls::new(hwnd);
        let _ = self.controls.set(controls);
        let next_fonts = fonts(dpi);
        let (normal, bold) = (next_fonts.normal, next_fonts.bold);
        self.apply_fonts(normal, bold);
        self.button_widths
            .set(rows::measure_buttons(controls.list, normal));
        let _ = self.fonts.replace(Some(next_fonts));
        let _ = self
            .row_height
            .replace(RowHeight::apply(controls.list, dpi));
        let _ = self
            .progress_theme
            .replace(ProgressTheme::open(controls.list));
        enable(controls.clear, false);
        cue_banner(controls.link, RU.paste_hint);
        cue_banner(controls.frag_from, RU.fragment.hint);
        cue_banner(controls.frag_to, RU.fragment.hint);
        set_list_style(controls.list, LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER);
        insert_column(controls.list, 0, RU.columns.title, scale(420, dpi));
        insert_column(controls.list, 1, RU.columns.state, scale(380, dpi));
        for name in RU.profiles {
            combo_add(controls.profile, name);
        }
        self.show_folder();
        self.refresh_banner();
        self.refresh_version_badge();
        self.refresh_card(hwnd);
        self.guide.open_if_needed(hwnd, normal, bold, &self.fade);
        self.view.attach(hwnd);
        self.return_focus_to_link(hwnd);
        if let Some(ver) = self.available_update.borrow().clone() {
            self.announce_available_update(hwnd, &ver);
        }
        let startup = self.startup.borrow_mut().take();
        if let Some(text) = startup {
            self.submit(text);
        }
    }

    fn apply_fonts(&self, normal: HFONT, bold: HFONT) {
        let c = self.controls();
        for control in [
            c.link,
            c.analyze,
            c.menu,
            c.help,
            c.banner_action,
            c.banner_dismiss,
            c.detail,
            c.profile,
            c.download,
            c.frag_label,
            c.frag_from_label,
            c.frag_from,
            c.frag_to_label,
            c.frag_to,
            c.frag_status,
            c.list,
            c.folder,
            c.change,
            c.clear,
        ] {
            set_font(control, normal);
        }
        set_font(c.title, bold);
        set_font(c.banner_text, bold);
        set_font(
            c.version_badge,
            if self.available_update.borrow().is_some() {
                bold
            } else {
                normal
            },
        );
        self.guide.apply_fonts(normal, bold);
    }

    fn dpi_changed(&self, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
        let next = i32::try_from(high(wparam.0)).unwrap_or(0);
        if next <= 0 {
            return;
        }
        self.dpi.set(next);
        let next_fonts = fonts(next);
        self.apply_fonts(next_fonts.normal, next_fonts.bold);
        let list = self.controls().list;
        self.button_widths
            .set(rows::measure_buttons(list, next_fonts.normal));
        let _old = self.fonts.replace(Some(next_fonts));
        let _old_height = self.row_height.replace(RowHeight::apply(list, next));
        // SAFETY: WM_DPICHANGED's lparam points to Windows' suggested RECT for this call.
        let rect = unsafe { &*(lparam.0 as *const RECT) };
        // SAFETY: `hwnd` belongs to this thread.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.layout(hwnd);
    }

    fn refresh_banner(&self) {
        let c = self.controls();
        let state = self.banner.borrow().clone();
        match state {
            BannerState::Hidden => {
                for ctrl in [
                    c.banner_bg,
                    c.banner_text,
                    c.banner_action,
                    c.banner_dismiss,
                ] {
                    show(ctrl, false);
                }
            }
            BannerState::UpdateReady(ver) => {
                set_text(c.banner_text, &(RU.banner.update_ready)(&ver));
                set_text(c.banner_action, RU.banner.update_now);
                set_text(c.banner_dismiss, RU.banner.later);
                for ctrl in [
                    c.banner_bg,
                    c.banner_text,
                    c.banner_action,
                    c.banner_dismiss,
                ] {
                    show(ctrl, true);
                }
            }
            BannerState::JustUpdated(ver) => {
                set_text(c.banner_text, &(RU.banner.just_updated)(&ver));
                set_text(c.banner_action, RU.banner.whats_new);
                set_text(c.banner_dismiss, RU.banner.dismiss);
                for ctrl in [
                    c.banner_bg,
                    c.banner_text,
                    c.banner_action,
                    c.banner_dismiss,
                ] {
                    show(ctrl, true);
                }
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "single-pass Win32 window geometry")]
    fn layout(&self, hwnd: HWND) {
        let c = self.controls();
        let dpi = self.dpi.get();
        let hc = self.high_contrast.get();
        let px = |v: i32| scale(v, dpi);
        let mut client = RECT::default();
        // SAFETY: `client` outlives the call.
        let _ = unsafe { GetClientRect(hwnd, &raw mut client) };
        let (width, height) = (client.right, client.bottom);
        let (margin, gap, tall, button, wide) = (px(16), px(8), px(32), px(104), px(150));
        let help_x = width - margin - tall;
        let menu_w = px(96);
        let menu_x = help_x - gap - menu_w;
        let analyze_x = menu_x - gap - button;
        let link_w = analyze_x - gap - margin;
        place(c.link, margin, margin, link_w, tall);
        place(c.analyze, analyze_x, margin, button, tall);
        place(c.menu, menu_x, margin, menu_w, tall);
        place(c.help, help_x, margin, tall, tall);
        let link_rect = RECT {
            left: margin,
            top: margin,
            right: margin + link_w,
            bottom: margin + tall,
        };
        let mut top = margin + tall + px(10);

        let banner_state = self.banner.borrow().clone();
        if banner_state != BannerState::Hidden {
            let bh = px(38);
            let inner_w = width - 2 * margin;
            let packed = pack_banner_state(dpi, hc);
            // SAFETY: `banner_bg` belongs to this thread and stays behind sibling buttons/label.
            unsafe {
                SetWindowLongPtrW(c.banner_bg, GWLP_USERDATA, packed);
                let _ = SetWindowPos(
                    c.banner_bg,
                    Some(HWND_BOTTOM),
                    margin,
                    top,
                    inner_w.max(0),
                    bh,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(c.banner_bg), None, true);
            }
            let btn_h = px(26);
            let btn_y = top + (bh - btn_h) / 2;
            let dismiss_w = px(78);
            let action_w = match banner_state {
                BannerState::UpdateReady(_) => px(142),
                BannerState::JustUpdated(_) => px(112),
                BannerState::Hidden => 0,
            };
            let dismiss_x = width - margin - px(8) - dismiss_w;
            let action_x = dismiss_x - gap - action_w;
            let text_x = margin + px(14);
            place(
                c.banner_text,
                text_x,
                top + px(2),
                (action_x - gap - text_x).max(0),
                bh - px(4),
            );
            place(c.banner_action, action_x, btn_y, action_w, btn_h);
            place(c.banner_dismiss, dismiss_x, btn_y, dismiss_w, btn_h);
            top += bh + px(10);
        }

        let mut card_rect = None;
        match self.card.get() {
            Card::Hidden => {}
            Card::Notice => {
                place(c.title, margin, top, width - 2 * margin, px(26));
                top += px(26) + px(12);
            }
            Card::Shown => {
                place(c.title, margin, top, width - 2 * margin, px(26));
                place(c.detail, margin, top + px(28), width - 2 * margin, px(22));
                let row = top + px(54);
                place(c.profile, margin, row, px(340), tall + px(220));
                place(c.download, width - margin - wide, row, wide, tall);
                if self.card_has_fragment.get() {
                    let frow = row + tall + px(8);
                    let fh = px(26);
                    let mut x = margin;
                    let label_w = px(78);
                    place(c.frag_label, x, frow, label_w, fh);
                    x += label_w + px(4);
                    let from_l = px(14);
                    place(c.frag_from_label, x, frow, from_l, fh);
                    x += from_l + px(4);
                    let edit_w = px(68);
                    place(c.frag_from, x, frow, edit_w, fh);
                    x += edit_w + px(8);
                    let to_l = px(20);
                    place(c.frag_to_label, x, frow, to_l, fh);
                    x += to_l + px(4);
                    place(c.frag_to, x, frow, edit_w, fh);
                    x += edit_w + px(12);
                    place(c.frag_status, x, frow, (width - margin - x).max(0), fh);
                    card_rect = Some(RECT {
                        left: margin,
                        top: row,
                        right: width - margin,
                        bottom: frow + fh,
                    });
                    top = frow + fh + px(12);
                } else {
                    card_rect = Some(RECT {
                        left: margin,
                        top: row,
                        right: width - margin,
                        bottom: row + tall,
                    });
                    top = row + tall + px(12);
                }
            }
        }
        let guide_h = self.guide.height(dpi);
        let guide_gap = if guide_h > 0 { gap } else { 0 };
        let bottom = height - margin - guide_h - guide_gap - tall;
        let list_width = width - 2 * margin;
        let list_height = (bottom - gap - top).max(px(90));
        place(c.list, margin, top, list_width, list_height);
        let list_rect = RECT {
            left: margin,
            top,
            right: margin + list_width,
            bottom: top + list_height,
        };
        // SAFETY: a plain query without pointers.
        let scrollbar = unsafe { GetSystemMetrics(SM_CXVSCROLL) };
        let state_width = px(430).max((list_width * 53) / 100);
        set_column_width(c.list, 0, list_width - state_width - scrollbar - px(4));
        set_column_width(c.list, 1, state_width);
        place(c.clear, margin, bottom, wide, tall);
        let badge_w = if self.available_update.borrow().is_some() {
            px(144)
        } else {
            px(52)
        };
        let badge_x = width - margin - badge_w;
        let change_x = badge_x - gap - button;
        let folder_x = margin + wide + px(12);
        place(
            c.folder,
            folder_x,
            bottom,
            (change_x - gap - folder_x).max(0),
            tall,
        );
        place(c.change, change_x, bottom, button, tall);
        place(c.version_badge, badge_x, bottom, badge_w, tall);
        let folder_rect = RECT {
            left: folder_x,
            top: bottom,
            right: change_x + button,
            bottom: bottom + tall,
        };
        let target = match self.guide.target() {
            Target::None => None,
            Target::Link => Some(link_rect),
            Target::Card => card_rect,
            Target::List => Some(list_rect),
            Target::Folder => Some(folder_rect),
        };
        self.guide
            .layout(width, bottom + tall + gap, dpi, target, hc);
    }

    #[expect(clippy::too_many_lines, reason = "flat WM_COMMAND dispatch table")]
    fn command(&self, hwnd: HWND, id: i32, code: u32) {
        let c = self.controls();
        match (id, code) {
            (ID_LINK, EN_CHANGE) => {
                let text = window_text(c.link);
                let len = text.chars().count();
                let pasted = len > self.link_len.get() + 1;
                self.link_len.set(len);
                if pasted && !analyze(&text).is_empty() {
                    self.submit(text);
                }
            }
            (ID_FRAG_FROM | ID_FRAG_TO, EN_CHANGE) => {
                if !self.frag_editing.get() {
                    self.on_fragment_edited();
                }
            }
            (ID_ANALYZE, BN_CLICKED) => {
                let text = window_text(c.link);
                if !text.trim().is_empty() {
                    self.submit(text);
                }
                self.return_focus_to_link(hwnd);
            }
            (ID_DOWNLOAD, BN_CLICKED) => {
                if self.card_has_fragment.get() && self.frag_invalid.get() {
                    return;
                }
                let ids: Vec<_> = {
                    let board = self.board.borrow();
                    board
                        .waiting()
                        .filter(|row| row.plan.is_some())
                        .map(|row| row.id)
                        .collect()
                };
                for id in ids {
                    let _ = self.core.send(Input::Start(id));
                }
                self.return_focus_to_link(hwnd);
            }
            (ID_PROFILE, CBN_SELCHANGE) => {
                let Some(&profile) = ProfileKind::ALL.get(combo_selected(c.profile)) else {
                    return;
                };
                let ids: Vec<_> = self.board.borrow().waiting().map(|row| row.id).collect();
                for id in ids {
                    let _ = self.core.send(Input::Profile(id, profile));
                }
                let _ = self.core.send(Input::DefaultProfile(profile));
            }
            (ID_BANNER_ACTION, BN_CLICKED) => {
                let state = self.banner.borrow().clone();
                match state {
                    BannerState::UpdateReady(_) => self.restart_into_update(hwnd),
                    BannerState::JustUpdated(ver) => {
                        self.mark_version_seen();
                        *self.banner.borrow_mut() = BannerState::Hidden;
                        self.refresh_banner();
                        self.layout(hwnd);
                        self.return_focus_to_link(hwnd);
                        shell::inform_owned(
                            hwnd,
                            &(RU.banner.whats_new_title)(&ver),
                            RU.banner.whats_new_body,
                        );
                    }
                    BannerState::Hidden => {}
                }
            }
            (ID_BANNER_DISMISS, BN_CLICKED) => {
                let was_just_updated = matches!(*self.banner.borrow(), BannerState::JustUpdated(_));
                if was_just_updated {
                    self.mark_version_seen();
                }
                *self.banner.borrow_mut() = BannerState::Hidden;
                self.refresh_banner();
                self.layout(hwnd);
                self.return_focus_to_link(hwnd);
            }
            (ID_CLEAR, BN_CLICKED) => {
                self.clear_ended();
                self.return_focus_to_link(hwnd);
            }
            (ID_MENU, BN_CLICKED) => self.open_menu(hwnd),
            (ID_VERSION_BADGE, STN_CLICKED) => self.open_settings(hwnd, settings::Tab::Updates),
            (ID_HELP, BN_CLICKED) => {
                if let Some((normal, bold)) =
                    self.fonts.borrow().as_ref().map(|f| (f.normal, f.bold))
                {
                    self.guide.replay(hwnd, normal, bold, &self.fade);
                    self.layout(hwnd);
                    self.sync_default_button();
                }
            }
            (tutorial::ID_BACK, BN_CLICKED) => {
                if self.guide.prev() {
                    self.layout(hwnd);
                    self.sync_default_button();
                }
            }
            (tutorial::ID_NEXT, BN_CLICKED) => {
                if self.guide.next(hwnd, &self.fade) {
                    let _ = self.core.send(Input::TutorialSeen(guide::VERSION));
                    self.return_focus_to_link(hwnd);
                } else {
                    self.sync_default_button();
                }
                self.layout(hwnd);
            }
            (id, BN_CLICKED) if id == tutorial::ID_SKIP || id == IDCANCEL.0 => {
                if self.guide.skip(hwnd, &self.fade) {
                    let _ = self.core.send(Input::TutorialSeen(guide::VERSION));
                    self.layout(hwnd);
                    self.return_focus_to_link(hwnd);
                }
            }
            (ID_CHANGE, BN_CLICKED) => {
                let start = self.dest.borrow().clone();
                if let Some(folder) = shell::pick_folder(hwnd, &start) {
                    self.dest.borrow_mut().clone_from(&folder);
                    let _ = self.core.send(Input::Dest(folder));
                    self.show_folder();
                }
                self.return_focus_to_link(hwnd);
            }
            _ => {}
        }
    }

    fn on_fragment_edited(&self) {
        let c = self.controls();
        let waiting = {
            let board = self.board.borrow();
            let list: Vec<&Row> = board.waiting().collect();
            (list.len() == 1).then(|| (list[0].id, list[0].duration, list[0].plan.is_some()))
        };
        let Some((id, duration, has_plan)) = waiting else {
            return;
        };
        let from = window_text(c.frag_from);
        let to = window_text(c.frag_to);
        if let Ok(section) = text::parse_fragment(&from, &to, duration) {
            self.frag_invalid.set(false);
            let label = match section {
                None => RU.fragment.whole.to_owned(),
                Some(sec) => {
                    let secs = u32::try_from(sec.length().as_secs()).unwrap_or(u32::MAX);
                    (RU.fragment.range_len)(&(RU.duration)(secs))
                }
            };
            set_text(c.frag_status, &label);
            enable(c.download, has_plan);
            let _ = self.core.send(Input::Section(id, section));
        } else {
            self.frag_invalid.set(true);
            set_text(c.frag_status, RU.fragment.invalid);
            enable(c.download, false);
        }
        // SAFETY: triggers WM_CTLCOLORSTATIC to switch hint color immediately.
        let _ = unsafe { InvalidateRect(Some(c.frag_status), None, true) };
    }

    fn notify(&self, hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
        // SAFETY: WM_NOTIFY's lparam points to an NMHDR, the head of the notification.
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.idFrom != usize::try_from(ID_LIST).unwrap_or(0) {
            return None;
        }
        match header.code {
            LVN_GETDISPINFOW => {
                // SAFETY: LVN_GETDISPINFOW comes with an NMLVDISPINFOW the list owns.
                let info = unsafe { &mut *(lparam.0 as *mut NMLVDISPINFOW) };
                if info.item.mask.0 & LVIF_TEXT.0 != 0 {
                    let board = self.board.borrow();
                    let row = usize::try_from(info.item.iItem)
                        .ok()
                        .and_then(|i| board.rows().get(i));
                    let text = match (row, info.item.iSubItem) {
                        (Some(row), 0) => text::row_title(row),
                        (Some(row), _) => text::state(row, &RU),
                        (None, _) => String::new(),
                    };
                    fill(info.item.pszText, info.item.cchTextMax, &text);
                }
            }
            NM_CUSTOMDRAW => {
                // SAFETY: a report list view's NM_CUSTOMDRAW comes with an NMLVCUSTOMDRAW.
                let draw = unsafe { &mut *(lparam.0 as *mut NMLVCUSTOMDRAW) };
                let (normal, bold) = self.fonts.borrow().as_ref().map(|f| (f.normal, f.bold))?;
                let board = self.board.borrow();
                let theme = self.progress_theme.borrow();
                let ctx = PaintContext {
                    rows: board.rows(),
                    fades: &self.row_fades,
                    theme: theme.as_ref(),
                    high_contrast: self.high_contrast.get(),
                    dpi: self.dpi.get(),
                    normal,
                    bold,
                    button_widths: self.button_widths.get(),
                };
                return Some(rows::paint(header.hwndFrom, draw, &ctx));
            }
            NM_CLICK => {
                // SAFETY: NM_CLICK on a list view comes with an NMITEMACTIVATE.
                let item = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                self.row_click(hwnd, header.hwndFrom, item);
            }
            LVN_ITEMACTIVATE => {
                // SAFETY: LVN_ITEMACTIVATE comes with an NMITEMACTIVATE.
                let item = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                let action = {
                    let board = self.board.borrow();
                    let index = usize::try_from(item.iItem).ok();
                    let row = index.and_then(|i| board.rows().get(i));
                    let on_button = index.zip(row).is_some_and(|(i, row)| {
                        rows::hit(
                            header.hwndFrom,
                            row,
                            i,
                            item.ptAction,
                            self.dpi.get(),
                            self.button_widths.get(),
                        )
                        .is_some()
                    });
                    if on_button {
                        None
                    } else if let Some(row) = row {
                        if let Some(file) = row.file.clone() {
                            Some(RowActivate::Open(file))
                        } else if matches!(row.state, JobState::Failed(_)) {
                            Some(RowActivate::Failure(row.id))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                match action {
                    Some(RowActivate::Open(file)) => shell::open(&file),
                    Some(RowActivate::Failure(id)) => self.open_failure(hwnd, id),
                    None => {}
                }
            }
            LVN_KEYDOWN => {
                // SAFETY: LVN_KEYDOWN comes with an NMLVKEYDOWN.
                let key = unsafe { &*(lparam.0 as *const NMLVKEYDOWN) };
                // SAFETY: a plain query without pointers.
                let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
                let row = self.selected_row();
                match (key.wVKey, row) {
                    (k, Some((id, ..))) if k == VK_DELETE.0 => {
                        let _ = self.core.send(Input::Cancel(id));
                    }
                    (k, Some((_, Some(file), _))) if ctrl && k == u16::from(b'O') => {
                        shell::show_in_folder(&file);
                    }
                    _ => {}
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn row_click(&self, hwnd: HWND, list: HWND, item: &NMITEMACTIVATE) {
        let Ok(index) = usize::try_from(item.iItem) else {
            return;
        };
        let picked = {
            let board = self.board.borrow();
            let Some(row) = board.rows().get(index) else {
                return;
            };
            let action = rows::hit(
                list,
                row,
                index,
                item.ptAction,
                self.dpi.get(),
                self.button_widths.get(),
            );
            action.map(|action| (action, row.id, row.file.clone()))
        };
        match picked {
            Some((RowAction::Cancel, id, _)) => {
                let _ = self.core.send(Input::Cancel(id));
            }
            Some((RowAction::Open, _, Some(file))) if file.exists() => shell::open(&file),
            Some((RowAction::Folder, _, Some(file))) if file.exists() => {
                shell::show_in_folder(&file);
            }
            Some((RowAction::Retry, id, _)) => {
                let _ = self.core.send(Input::Retry(id));
            }
            Some((RowAction::Why, id, _)) => {
                self.open_failure(hwnd, id);
            }
            _ => {}
        }
    }

    fn default_button(&self) -> i32 {
        let c = self.controls();
        if !window_text(c.link).trim().is_empty() {
            ID_ANALYZE
        } else if self.card.get() == Card::Shown {
            ID_DOWNLOAD
        } else if self.guide.is_open() {
            tutorial::ID_NEXT
        } else {
            0
        }
    }

    fn submit(&self, text: String) {
        self.submit_routed(text, DownloadRoute::Direct);
    }

    fn submit_routed(&self, text: String, route: DownloadRoute) {
        self.notice.set("");
        let paste = Paste {
            text,
            profile: None,
            section: None,
            hold: true,
            route,
        };
        let _ = self.core.send(Input::Paste(paste));
        let link = self.controls().link;
        self.link_len.set(0);
        set_text(link, "");
    }

    #[expect(
        clippy::too_many_lines,
        reason = "drains core view updates in one pass"
    )]
    fn drain(&self, hwnd: HWND) {
        let (updates, progress, staged_update) = self.view.drain();
        for (url, peer) in self.view.take_links() {
            self.tray.unpark(hwnd);
            self.submit_routed(url, DownloadRoute::Browser(peer));
        }
        let mut banner_changed = false;
        if let Some(version) = staged_update {
            *self.available_update.borrow_mut() = Some(version.clone());
            self.refresh_version_badge();
            if self.prefs.borrow().updates.notify {
                *self.banner.borrow_mut() = BannerState::UpdateReady(version.clone());
                self.refresh_banner();
                self.announce_available_update(hwnd, &version);
            }
            banner_changed = true;
        }
        let mut added = false;
        let mut added_ids = Vec::new();
        let mut finished_ids = Vec::new();
        let mut card = false;
        let mut rows = Vec::new();
        let mut ended = None;
        let (count, notice, activity, has_ended) = {
            let mut board = self.board.borrow_mut();
            for update in updates {
                let added_id = match update {
                    ViewUpdate::Added { id, .. } => Some(id),
                    _ => None,
                };
                let finished_id = match update {
                    ViewUpdate::Finished { id, .. } => Some(id),
                    _ => None,
                };
                let ends = matches!(
                    update,
                    ViewUpdate::Finished { .. } | ViewUpdate::Failed { .. }
                );
                match board.apply(update) {
                    Change::Added => {
                        added = true;
                        if let Some(id) = added_id {
                            added_ids.push(id);
                        }
                    }
                    Change::Row(index) => {
                        rows.push(index);
                        card = true;
                        ended = ends.then_some(index).or(ended);
                        if let Some(id) = finished_id {
                            finished_ids.push(id);
                        }
                    }
                    Change::NoLinks => {
                        self.notice.set(RU.no_links);
                        card = true;
                    }
                    Change::Nothing => {}
                }
            }
            for (id, phase, numbers) in progress {
                if let Change::Row(index) = board.progress(id, phase, numbers) {
                    rows.push(index);
                }
            }
            let notice = ended
                .and_then(|index| board.rows().get(index))
                .and_then(|row| text::notice(row, &RU));
            (
                board.rows().len(),
                notice,
                board.activity(),
                board.has_ended(),
            )
        };
        for id in added_ids {
            self.row_fades.add(hwnd, id);
        }
        for id in finished_ids {
            self.row_fades.finish(hwnd, id);
        }
        if let Some(notice) = notice {
            self.tray.announce(hwnd, &notice);
        }
        let list = self.controls().list;
        if added {
            set_item_count(list, count);
            ensure_visible(list, count.saturating_sub(1));
        }
        if rows.len() > 1 {
            rows.sort_unstable();
            rows.dedup();
        }
        for index in rows {
            redraw_item(list, index);
        }
        if card || added {
            self.refresh_card(hwnd);
            self.layout(hwnd);
        } else if banner_changed {
            self.layout(hwnd);
        }
        self.taskbar.show(hwnd, activity);
        if self.clear_enabled.replace(has_ended) != has_ended {
            enable(self.controls().clear, has_ended);
        }
    }

    /// Drops the rows that ended; rows that run or wait stay.
    fn clear_ended(&self) {
        let c = self.controls();
        let count = {
            let mut board = self.board.borrow_mut();
            board.clear_ended();
            board.rows().len()
        };
        let _ = self.core.send(Input::ClearEnded);
        deselect_all(c.list);
        set_item_count(c.list, count);
        self.clear_enabled.set(false);
        enable(c.clear, false);
    }

    fn refresh_card(&self, hwnd: HWND) {
        let c = self.controls();
        let (state, title, detail, profile, can_download, single_job) = {
            let board = self.board.borrow();
            let waiting: Vec<&Row> = board.waiting().collect();
            match waiting.first() {
                Some(newest) => {
                    let single = (waiting.len() == 1)
                        .then(|| (newest.id, newest.plan.as_ref().and_then(|p| p.section)));
                    (
                        Card::Shown,
                        text::card_title(&waiting, &RU),
                        text::card_detail(newest, &RU),
                        ProfileKind::ALL
                            .iter()
                            .position(|&kind| kind == newest.profile)
                            .unwrap_or(0),
                        waiting.iter().any(|row| row.plan.is_some()),
                        single,
                    )
                }
                None if !self.notice.get().is_empty() => (
                    Card::Notice,
                    self.notice.get().to_owned(),
                    String::new(),
                    0,
                    false,
                    None,
                ),
                None => (Card::Hidden, String::new(), String::new(), 0, false, None),
            }
        };
        let has_fragment = state == Card::Shown && single_job.is_some();
        self.card_has_fragment.set(has_fragment);
        let next_job = single_job.map(|(id, _)| id);
        if self.frag_job.get() != next_job {
            self.frag_job.set(next_job);
            self.frag_editing.set(true);
            self.frag_invalid.set(false);
            if let Some(sec) = single_job.and_then(|(_, sec)| sec) {
                set_text(c.frag_from, &format_timecode(sec.start()));
                set_text(c.frag_to, &format_timecode(sec.end()));
                let secs = u32::try_from(sec.length().as_secs()).unwrap_or(u32::MAX);
                set_text(
                    c.frag_status,
                    &(RU.fragment.range_len)(&(RU.duration)(secs)),
                );
            } else {
                set_text(c.frag_from, "");
                set_text(c.frag_to, "");
                set_text(c.frag_status, RU.fragment.whole);
            }
            self.frag_editing.set(false);
        }

        let before = self.card.replace(state);
        set_text(c.title, &title);
        set_text(c.detail, &detail);
        combo_select(c.profile, profile);
        enable(
            c.download,
            can_download && !(has_fragment && self.frag_invalid.get()),
        );
        if before == Card::Hidden {
            match state {
                Card::Shown => self.fade.show(
                    hwnd,
                    fade::CARD,
                    &[c.title, c.detail, c.profile, c.download],
                ),
                Card::Notice => self.fade.show(hwnd, fade::CARD, &[c.title]),
                Card::Hidden => {}
            }
        }
        show(c.title, state != Card::Hidden);
        for control in [c.detail, c.profile, c.download] {
            show(control, state == Card::Shown);
        }
        for control in [
            c.frag_label,
            c.frag_from_label,
            c.frag_from,
            c.frag_to_label,
            c.frag_to,
            c.frag_status,
        ] {
            show(control, has_fragment);
        }
        self.sync_default_button();
    }

    /// Reads the clipboard: on Ctrl+V always, on activation only when its text changed since the
    /// last look, so returning to the window doesn't add the same link again.
    fn pick_up(&self, hwnd: HWND, asked: bool) {
        let Some(text) = shell::clipboard_text(hwnd) else {
            return;
        };
        let seen = *self.clipboard.borrow() == text;
        self.clipboard.borrow_mut().clone_from(&text);
        if (asked || !seen) && !analyze(&text).is_empty() {
            self.submit(text);
        }
    }

    fn selected_row(&self) -> Option<(JobId, Option<PathBuf>, JobState)> {
        let index = selected(self.controls().list)?;
        let board = self.board.borrow();
        let row = board.rows().get(index)?;
        Some((row.id, row.file.clone(), row.state))
    }

    fn context_menu(&self, hwnd: HWND) {
        let Some((id, file, state)) = self.selected_row() else {
            return;
        };
        let file = file.filter(|file| file.exists());
        let is_failed = matches!(state, JobState::Failed(_));
        let retryable = is_failed || state == JobState::Cancelled;
        let menu = &RU.menu;
        let items = [
            (MENU_OPEN, menu.open, file.is_some()),
            (MENU_FOLDER, menu.show_in_folder, file.is_some()),
            (0, "", false),
            (MENU_RETRY, menu.retry, retryable),
            (MENU_DETAILS, menu.details, is_failed),
            (MENU_CANCEL, menu.cancel, !state.is_over()),
        ];
        let Some(chosen) = popup(hwnd, &items) else {
            return;
        };
        match (chosen, file) {
            (MENU_OPEN, Some(file)) => shell::open(&file),
            (MENU_FOLDER, Some(file)) => shell::show_in_folder(&file),
            (MENU_RETRY, _) => {
                let _ = self.core.send(Input::Retry(id));
            }
            (MENU_DETAILS, _) => self.open_failure(hwnd, id),
            (MENU_CANCEL, _) => {
                let _ = self.core.send(Input::Cancel(id));
            }
            _ => {}
        }
    }

    fn show_folder(&self) {
        let text = format!("{} {}", RU.save_to, self.dest.borrow().display());
        set_text(self.controls().folder, &text);
    }
}

enum RowActivate {
    Open(PathBuf),
    Failure(JobId),
}

fn pack_banner_state(dpi: i32, high_contrast: bool) -> isize {
    let hc = isize::from(high_contrast);
    let dpi = isize::try_from(dpi.clamp(72, 960)).unwrap_or(96);
    hc | (dpi << 4)
}

fn register_banner_class() {
    BANNER_CLASS_REGISTERED.get_or_init(|| {
        // SAFETY: registers the banner backdrop child class once per process.
        unsafe {
            let Ok(instance) = GetModuleHandleW(None) else {
                return;
            };
            let wc = WNDCLASSEXW {
                cbSize: size_u32::<WNDCLASSEXW>(),
                lpfnWndProc: Some(banner_bg_proc),
                hInstance: HINSTANCE(instance.0),
                lpszClassName: BANNER_BG_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&raw const wc);
        }
    });
}

unsafe extern "system" fn banner_bg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: paints the banner background, accent bar and 1-px frame inside BeginPaint.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &raw mut rect);
                let packed = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                let hc = (packed & 1) != 0;
                let dpi = i32::try_from((packed >> 4) & 0x3FF).unwrap_or(96).max(72);
                let bar_w = scale(4, dpi).max(3);
                if hc {
                    FillRect(hdc, &raw const rect, GetSysColorBrush(COLOR_BTNFACE));
                    let bar = RECT {
                        right: rect.left + bar_w,
                        ..rect
                    };
                    FillRect(hdc, &raw const bar, GetSysColorBrush(COLOR_HIGHLIGHT));
                    FrameRect(hdc, &raw const rect, GetSysColorBrush(COLOR_BTNSHADOW));
                } else {
                    let bg = CreateSolidBrush(COLORREF(BANNER_BG));
                    FillRect(hdc, &raw const rect, bg);
                    let _ = DeleteObject(bg.into());

                    let border = CreateSolidBrush(COLORREF(BANNER_BORDER));
                    FrameRect(hdc, &raw const rect, border);
                    let _ = DeleteObject(border.into());

                    let bar = RECT {
                        right: rect.left + bar_w,
                        ..rect
                    };
                    let accent = CreateSolidBrush(COLORREF(BANNER_ACCENT));
                    FillRect(hdc, &raw const bar, accent);
                    let _ = DeleteObject(accent.into());
                }
                let _ = EndPaint(hwnd, &raw const ps);
            }
            LRESULT(0)
        }
        // SAFETY: forwards every other message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn custom_child(parent: HWND, class: PCWSTR) -> HWND {
    // SAFETY: `parent` belongs to this thread and `class` is a static string.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            None,
            None,
        )
    }
    .unwrap_or_default()
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, edge: bool, id: i32) -> HWND {
    let text = HSTRING::from(text);
    let ex = if edge {
        WS_EX_CLIENTEDGE
    } else {
        WINDOW_EX_STYLE(0)
    };
    let menu = HMENU(std::ptr::without_provenance_mut(
        usize::try_from(id).unwrap_or(0),
    ));
    // SAFETY: the parent is this thread's window, and the strings outlive the call.
    unsafe {
        CreateWindowExW(
            ex,
            class,
            &text,
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_CLIPSIBLINGS.0 | style),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(menu),
            None,
            None,
        )
    }
    .unwrap_or_default()
}

fn initial_window_bounds(dpi: i32) -> (i32, i32, i32, i32) {
    let mut work = RECT::default();
    // SAFETY: `work` is writable and outlives the query.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    let desired_w = scale(900, dpi);
    let desired_h = scale(570, dpi);
    if !ok || work.right <= work.left || work.bottom <= work.top {
        return (CW_USEDEFAULT, CW_USEDEFAULT, desired_w, desired_h);
    }
    let work_w = work.right - work.left;
    let work_h = work.bottom - work.top;
    let w = desired_w.min((work_w - scale(24, dpi)).max(scale(640, dpi)));
    let h = desired_h.min((work_h - scale(24, dpi)).max(scale(460, dpi)));
    let x = work.left + (work_w - w) / 2;
    let y = work.top + (work_h - h) / 2;
    (x, y, w, h)
}

fn fonts(dpi: i32) -> Fonts {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_u32::<NONCLIENTMETRICSW>(),
        ..Default::default()
    };
    // SAFETY: `metrics` is writable, its size is set, and it outlives the call.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some((&raw mut metrics).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let mut face = metrics.lfMessageFont;
    // 11 points instead of the default 9: small grey text is what an older reader loses first.
    face.lfHeight = -(11 * dpi + 36) / 72;
    let mut heavy = face;
    heavy.lfWeight = FW_SEMIBOLD.0.cast_signed();
    // SAFETY: both descriptions outlive the calls; `Fonts` deletes the handles.
    unsafe {
        Fonts {
            normal: CreateFontIndirectW(&raw const face),
            bold: CreateFontIndirectW(&raw const heavy),
        }
    }
}

fn size_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

fn low(value: usize) -> i32 {
    u16::try_from(value & 0xFFFF).map_or(0, i32::from)
}

fn high(value: usize) -> u32 {
    u16::try_from((value >> 16) & 0xFFFF).map_or(0, u32::from)
}

fn place(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: a plain call on this thread's control.
    let _ = unsafe { MoveWindow(control, x, y, width.max(0), height.max(0), true) };
}

fn show(control: HWND, visible: bool) {
    // SAFETY: a plain call on this thread's control.
    let _ = unsafe { ShowWindow(control, if visible { SW_SHOW } else { SW_HIDE }) };
}

fn enable(control: HWND, enabled: bool) {
    // SAFETY: a plain call on this thread's control.
    let _ = unsafe { EnableWindow(control, enabled) };
}

fn set_button_style(button: HWND, style: i32) {
    let style = usize::try_from(style).unwrap_or(0);
    // SAFETY: value-only message; `LPARAM(1)` redraws the button border immediately.
    unsafe { SendMessageW(button, BM_SETSTYLE, Some(WPARAM(style)), Some(LPARAM(1))) };
}

fn set_text(control: HWND, text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: the string outlives the call.
    let _ = unsafe { SetWindowTextW(control, &text) };
}

fn window_text(control: HWND) -> String {
    // SAFETY: the buffer is as long as the length asked for, terminator included.
    unsafe {
        let len = usize::try_from(GetWindowTextLengthW(control)).unwrap_or(0);
        let mut buf = vec![0; len + 1];
        let copied = usize::try_from(GetWindowTextW(control, &mut buf)).unwrap_or(0);
        String::from_utf16_lossy(&buf[..copied.min(len)])
    }
}

/// Copies `text` into a buffer a control lends for one notification.
fn fill(buffer: PWSTR, capacity: i32, text: &str) {
    let Ok(capacity) = usize::try_from(capacity) else {
        return;
    };
    if capacity == 0 || buffer.is_null() {
        return;
    }
    // SAFETY: the control lends `capacity` units at `buffer` for the length of the call.
    let slots = unsafe { std::slice::from_raw_parts_mut(buffer.0, capacity) };
    let mut written = 0;
    for (slot, unit) in slots.iter_mut().zip(text.encode_utf16().take(capacity - 1)) {
        *slot = unit;
        written += 1;
    }
    slots[written] = 0;
}

fn set_font(control: HWND, font: HFONT) {
    // SAFETY: WM_SETFONT takes the font handle by value; the fonts outlive the controls.
    unsafe {
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0.addr())),
            Some(LPARAM(1)),
        )
    };
}

fn cue_banner(edit: HWND, hint: &str) {
    let hint = HSTRING::from(hint);
    // SAFETY: the edit copies the string during the call.
    unsafe {
        SendMessageW(
            edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(hint.as_ptr() as isize)),
        )
    };
}

fn combo_add(combo: HWND, item: &str) {
    let item = HSTRING::from(item);
    // SAFETY: the combo box copies the string during the call.
    unsafe {
        SendMessageW(
            combo,
            CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(item.as_ptr() as isize)),
        )
    };
}

fn combo_select(combo: HWND, index: usize) {
    // SAFETY: a message with value arguments.
    unsafe { SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0))) };
}

fn combo_selected(combo: HWND) -> usize {
    // SAFETY: a message with value arguments.
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
    usize::try_from(index.0).unwrap_or(usize::MAX)
}

fn set_list_style(list: HWND, style: u32) {
    // SAFETY: a message with value arguments.
    unsafe {
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            Some(WPARAM(style as usize)),
            Some(LPARAM(isize::try_from(style).unwrap_or(0))),
        )
    };
}

fn insert_column(list: HWND, index: usize, title: &str, width: i32) {
    let title = HSTRING::from(title);
    let column = LVCOLUMNW {
        mask: LVCF_TEXT | LVCF_WIDTH,
        cx: width,
        pszText: PWSTR(title.as_ptr().cast_mut()),
        ..Default::default()
    };
    // SAFETY: the list copies the column and its title during the call.
    unsafe {
        SendMessageW(
            list,
            LVM_INSERTCOLUMNW,
            Some(WPARAM(index)),
            Some(LPARAM(std::ptr::from_ref(&column) as isize)),
        )
    };
}

fn set_column_width(list: HWND, index: usize, width: i32) {
    // SAFETY: a message with value arguments.
    unsafe {
        SendMessageW(
            list,
            LVM_SETCOLUMNWIDTH,
            Some(WPARAM(index)),
            Some(LPARAM(width.max(0) as isize)),
        )
    };
}

/// Clears the selection, whose indices would point at other rows once some are gone.
fn deselect_all(list: HWND) {
    let item = LVITEMW {
        stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
        ..Default::default()
    };
    // SAFETY: `item` outlives the synchronous message; -1 means every item.
    unsafe {
        SendMessageW(
            list,
            LVM_SETITEMSTATE,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(std::ptr::from_ref(&item) as isize)),
        )
    };
}

fn set_item_count(list: HWND, count: usize) {
    // SAFETY: a message with value arguments.
    unsafe {
        SendMessageW(
            list,
            LVM_SETITEMCOUNT,
            Some(WPARAM(count)),
            Some(LPARAM(isize::try_from(LVSICF_NOSCROLL).unwrap_or(0))),
        )
    };
}

fn ensure_visible(list: HWND, index: usize) {
    // SAFETY: a message with value arguments.
    unsafe {
        SendMessageW(
            list,
            LVM_ENSUREVISIBLE,
            Some(WPARAM(index)),
            Some(LPARAM(0)),
        )
    };
}

fn redraw_item(list: HWND, index: usize) {
    let index = isize::try_from(index).unwrap_or(isize::MAX);
    // SAFETY: a message with value arguments.
    unsafe {
        SendMessageW(
            list,
            LVM_REDRAWITEMS,
            Some(WPARAM(index.cast_unsigned())),
            Some(LPARAM(index)),
        )
    };
}

fn selected(list: HWND) -> Option<usize> {
    // SAFETY: a message with value arguments.
    let index = unsafe {
        SendMessageW(
            list,
            LVM_GETNEXTITEM,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(isize::try_from(LVNI_SELECTED).unwrap_or(0))),
        )
    };
    usize::try_from(index.0).ok()
}

/// Shows a menu at the mouse and returns the chosen item; an id of 0 is a separator.
fn popup(owner: HWND, items: &[(i32, &str, bool)]) -> Option<i32> {
    let mut at = POINT::default();
    // SAFETY: `at` outlives the call.
    let _ = unsafe { GetCursorPos(&raw mut at) };
    popup_at(owner, items, at)
}

/// Shows a menu with its top-left corner at `at` and returns the chosen item.
fn popup_at(owner: HWND, items: &[(i32, &str, bool)], at: POINT) -> Option<i32> {
    // SAFETY: the menu is created and destroyed here; the item strings outlive each call.
    unsafe {
        let menu: MENU = CreatePopupMenu().ok()?;
        for &(id, text, enabled) in items {
            if id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                continue;
            }
            let flags = if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let text = HSTRING::from(text);
            let _ = AppendMenuW(menu, flags, usize::try_from(id).unwrap_or(0), &text);
        }
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            None,
            owner,
            None,
        );
        let _ = DestroyMenu(menu);
        Some(chosen.0).filter(|&id| id > 0)
    }
}
