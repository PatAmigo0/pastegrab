//! The first-run guide panel, its accent outline and its pointing arrow. Every child window exists
//! only while the guide runs, then fades out and destroys itself.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use pastegrab_app::tutorial::{STEPS, Target, Tutorial};
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_BTNFACE, COLOR_BTNSHADOW, COLOR_HIGHLIGHT, COLOR_WINDOWTEXT, CreatePen,
    CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetSysColor, GetSysColorBrush, HBRUSH, HDC,
    HFONT, InvalidateRect, PAINTSTRUCT, PS_SOLID, Polygon, SelectObject, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_SETSTYLE, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GWLP_USERDATA, GetClientRect, GetWindowLongPtrW, HMENU, HTTRANSPARENT, HWND_BOTTOM, HWND_TOP,
    LWA_COLORKEY, MoveWindow, RegisterClassExW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SendMessageW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WM_SETFONT,
    WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_TABSTOP,
    WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::fade::{self, Fade};
use crate::cell::scale;
use crate::text;

/// Control ID of «Дальше» / «Готово».
pub(super) const ID_NEXT: i32 = 120;
/// Control ID of «Пропустить».
pub(super) const ID_SKIP: i32 = 121;
/// Control ID of «Назад».
pub(super) const ID_BACK: i32 = 125;
const ID_BODY: i32 = 123;
const ID_STEP: i32 = 124;

/// Warm amber accent (RGB 204, 102, 0): stands apart from Windows focus blue, error red and green titlebars.
const ACCENT: u32 = 0x0000_66CC;
/// Soft warm ivory panel surface (RGB 255, 250, 240).
const PANEL_BG: u32 = 0x00F0_FAFF;
/// Muted inactive step dot (RGB 216, 198, 174).
const DOT_INACTIVE: u32 = 0x00AE_C6D8;
/// Color key for the transparent floating arrow window (magenta, never drawn in the glyph).
const ARROW_KEY: COLORREF = COLORREF(0x00FF_00FF);

const OUTLINE_CLASS: PCWSTR = w!("pastegrab_outline");
const PANEL_BG_CLASS: PCWSTR = w!("pastegrab_guide_bg");
const ARROW_CLASS: PCWSTR = w!("pastegrab_arrow");
static CLASSES_REGISTERED: OnceLock<()> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(isize)]
enum ArrowDir {
    Up = 1,
    Down = 2,
}

struct Panel {
    backdrop: HWND,
    body: HWND,
    step: HWND,
    back: HWND,
    skip: HWND,
    next: HWND,
    outline: [HWND; 4],
    arrow: HWND,
    brush: HBRUSH,
}

impl Panel {
    fn create(parent: HWND, normal: HFONT, bold: HFONT) -> Self {
        register_classes();
        let tab = WS_TABSTOP.0;
        let backdrop = custom_child(parent, PANEL_BG_CLASS, WINDOW_EX_STYLE(0));
        let body = child(parent, w!("STATIC"), "", SS_NOPREFIX.0, ID_BODY, false);
        let step = child(
            parent,
            w!("STATIC"),
            "",
            SS_NOPREFIX.0 | SS_CENTERIMAGE.0,
            ID_STEP,
            false,
        );
        let back = child(
            parent,
            w!("BUTTON"),
            RU.tutorial.back,
            tab | BS_PUSHBUTTON as u32,
            ID_BACK,
            false,
        );
        let skip = child(
            parent,
            w!("BUTTON"),
            RU.tutorial.skip,
            tab | BS_PUSHBUTTON as u32,
            ID_SKIP,
            false,
        );
        let next = child(
            parent,
            w!("BUTTON"),
            RU.tutorial.next,
            tab | BS_DEFPUSHBUTTON as u32,
            ID_NEXT,
            false,
        );
        let outline = [
            custom_child(parent, OUTLINE_CLASS, WINDOW_EX_STYLE(0)),
            custom_child(parent, OUTLINE_CLASS, WINDOW_EX_STYLE(0)),
            custom_child(parent, OUTLINE_CLASS, WINDOW_EX_STYLE(0)),
            custom_child(parent, OUTLINE_CLASS, WINDOW_EX_STYLE(0)),
        ];
        let arrow = custom_child(parent, ARROW_CLASS, WS_EX_LAYERED | WS_EX_TRANSPARENT);
        // SAFETY: `arrow` has `WS_EX_LAYERED` and belongs to this thread.
        let _ = unsafe { SetLayeredWindowAttributes(arrow, ARROW_KEY, 0, LWA_COLORKEY) };
        // SAFETY: solid brush freed in `destroy`.
        let brush = unsafe { CreateSolidBrush(COLORREF(PANEL_BG)) };
        let panel = Self {
            backdrop,
            body,
            step,
            back,
            skip,
            next,
            outline,
            arrow,
            brush,
        };
        panel.apply_fonts(normal, bold);
        panel
    }

    fn apply_fonts(&self, normal: HFONT, bold: HFONT) {
        for control in [self.body, self.back, self.skip, self.next] {
            set_font(control, normal);
        }
        set_font(self.step, bold);
    }

    const fn controls(&self) -> [HWND; 6] {
        [
            self.backdrop,
            self.body,
            self.step,
            self.back,
            self.skip,
            self.next,
        ]
    }

    const fn all(&self) -> [HWND; 11] {
        [
            self.backdrop,
            self.body,
            self.step,
            self.back,
            self.skip,
            self.next,
            self.outline[0],
            self.outline[1],
            self.outline[2],
            self.outline[3],
            self.arrow,
        ]
    }

    fn destroy(self) {
        for control in self.all() {
            // SAFETY: each child belongs to this thread and is destroyed once.
            let _ = unsafe { DestroyWindow(control) };
        }
        // SAFETY: `brush` was created in `Panel::create` and is freed once here.
        let _ = unsafe { DeleteObject(self.brush.into()) };
    }
}

/// Manages the tutorial presenter and its temporary child windows.
pub(super) struct Guide {
    presenter: RefCell<Tutorial>,
    panel: RefCell<Option<Panel>>,
    closing: Cell<bool>,
}

impl Guide {
    pub(super) const fn new(seen: u32) -> Self {
        Self {
            presenter: RefCell::new(Tutorial::for_seen(seen)),
            panel: RefCell::new(None),
            closing: Cell::new(false),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.presenter.borrow().is_open()
    }

    pub(super) fn height(&self, dpi: i32) -> i32 {
        if self.panel.borrow().is_some() {
            scale(108, dpi)
        } else {
            0
        }
    }

    pub(super) fn target(&self) -> Target {
        self.presenter
            .borrow()
            .current()
            .map_or(Target::None, |(step, _, _)| step.target)
    }

    /// Styles the guide's `STATIC` labels so they match the warm panel surface.
    pub(super) fn ctl_color(&self, hdc: HDC, control: HWND, high_contrast: bool) -> Option<HBRUSH> {
        let panel = self.panel.borrow();
        let panel = panel.as_ref()?;
        if control != panel.body && control != panel.step {
            return None;
        }
        if high_contrast {
            return None;
        }
        // SAFETY: `hdc` belongs to this WM_CTLCOLORSTATIC notification; brush outlives the panel.
        unsafe {
            SetBkColor(hdc, COLORREF(PANEL_BG));
            let fg = if control == panel.step {
                ACCENT
            } else {
                GetSysColor(COLOR_WINDOWTEXT)
            };
            SetTextColor(hdc, COLORREF(fg));
        }
        Some(panel.brush)
    }

    pub(super) fn open_if_needed(&self, hwnd: HWND, normal: HFONT, bold: HFONT, fade: &Fade) {
        if !self.is_open() {
            return;
        }
        self.ensure_panel(hwnd, normal, bold, fade);
    }

    pub(super) fn replay(&self, hwnd: HWND, normal: HFONT, bold: HFONT, fade: &Fade) {
        fade.cancel(hwnd, fade::TUTORIAL);
        self.closing.set(false);
        self.presenter.borrow_mut().replay();
        self.ensure_panel(hwnd, normal, bold, fade);
        if let Some(panel) = self.panel.borrow().as_ref() {
            // SAFETY: `next` belongs to this thread.
            let _ = unsafe { SetFocus(Some(panel.next)) };
        }
    }

    /// Moves one step backward.
    pub(super) fn prev(&self) -> bool {
        let moved = self.presenter.borrow_mut().prev();
        if moved {
            self.refresh_text();
        }
        moved
    }

    /// Advances one step. Returns `true` when that finishes the guide.
    pub(super) fn next(&self, hwnd: HWND, fade: &Fade) -> bool {
        let finished = self.presenter.borrow_mut().next();
        if finished {
            self.begin_close(hwnd, fade);
        } else {
            self.refresh_text();
        }
        finished
    }

    /// Skips the guide. Returns `true` when it was open.
    pub(super) fn skip(&self, hwnd: HWND, fade: &Fade) -> bool {
        let closed = self.presenter.borrow_mut().skip();
        if closed {
            self.begin_close(hwnd, fade);
        }
        closed
    }

    /// Destroys the faded-out panel after its timer finishes.
    pub(super) fn finish_close(&self) -> bool {
        if !self.closing.replace(false) {
            return false;
        }
        if let Some(panel) = self.panel.borrow_mut().take() {
            panel.destroy();
        }
        true
    }

    /// Releases panel handles when the main window is being destroyed.
    pub(super) fn clear(&self) {
        self.closing.set(false);
        if let Some(panel) = self.panel.borrow_mut().take() {
            // SAFETY: parent window is destroying children; only free our brush.
            let _ = unsafe { DeleteObject(panel.brush.into()) };
        }
    }

    pub(super) fn apply_fonts(&self, normal: HFONT, bold: HFONT) {
        if let Some(panel) = self.panel.borrow().as_ref() {
            panel.apply_fonts(normal, bold);
        }
    }

    pub(super) fn layout(
        &self,
        width: i32,
        top: i32,
        dpi: i32,
        target: Option<RECT>,
        high_contrast: bool,
    ) {
        let panel = self.panel.borrow();
        let Some(panel) = panel.as_ref() else {
            return;
        };
        let px = |v: i32| scale(v, dpi);
        let (margin, gap, tall) = (px(16), px(8), px(32));
        let panel_h = self.height(dpi);
        let inner = width - 2 * margin;

        let step_index = self
            .presenter
            .borrow()
            .current()
            .map_or(0, |(_, num, _)| num);
        let packed_bg = pack_bg_state(step_index, dpi, high_contrast);
        // SAFETY: `backdrop` belongs to this thread and stays behind siblings.
        unsafe {
            SetWindowLongPtrW(panel.backdrop, GWLP_USERDATA, packed_bg);
            let _ = SetWindowPos(
                panel.backdrop,
                Some(HWND_BOTTOM),
                0,
                top,
                width.max(0),
                panel_h.max(0),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(panel.backdrop), None, true);
        }

        place(panel.body, margin, top + px(14), inner, px(44));
        let row = top + px(64);
        let next_w = px(106);
        let back_w = px(92);
        let skip_w = px(118);
        place(panel.step, margin, row, px(110), tall);
        place(panel.next, width - margin - next_w, row, next_w, tall);
        place(
            panel.back,
            width - margin - next_w - gap - back_w,
            row,
            back_w,
            tall,
        );
        place(
            panel.skip,
            width - margin - next_w - gap - back_w - gap - skip_w,
            row,
            skip_w,
            tall,
        );
        if self.closing.get() {
            return;
        }
        if let Some(rect) = target {
            place_outline(panel.outline, rect, dpi, high_contrast);
            place_arrow(panel.arrow, rect, top, dpi, high_contrast);
        } else {
            for strip in panel.outline {
                show(strip, false);
            }
            show(panel.arrow, false);
        }
    }

    fn ensure_panel(&self, hwnd: HWND, normal: HFONT, bold: HFONT, fade: &Fade) {
        let created = {
            let mut slot = self.panel.borrow_mut();
            if slot.is_none() {
                *slot = Some(Panel::create(hwnd, normal, bold));
                true
            } else {
                false
            }
        };
        self.refresh_text();
        if let Some(panel) = self.panel.borrow().as_ref() {
            let controls = panel.controls();
            if created {
                fade.show(hwnd, fade::TUTORIAL, &controls);
            }
            for control in controls {
                show(control, true);
            }
        }
    }

    fn refresh_text(&self) {
        let Some((step, number, total)) = self.presenter.borrow().current() else {
            return;
        };
        let first = self.presenter.borrow().is_first();
        let last = self.presenter.borrow().is_last();
        let panel = self.panel.borrow();
        let Some(panel) = panel.as_ref() else {
            return;
        };
        set_text(panel.body, text::tutorial_prompt(step.prompt, &RU));
        set_text(panel.step, &(RU.tutorial.step)(number, total));
        let label = if last {
            RU.tutorial.done
        } else {
            RU.tutorial.next
        };
        set_text(panel.next, label);
        // SAFETY: controls belong to this thread; keep `next` as the sole default button.
        unsafe {
            let _ = EnableWindow(panel.back, !first);
            let push = usize::try_from(BS_PUSHBUTTON).unwrap_or(0);
            let def = usize::try_from(BS_DEFPUSHBUTTON).unwrap_or(1);
            SendMessageW(panel.back, BM_SETSTYLE, Some(WPARAM(push)), Some(LPARAM(1)));
            SendMessageW(panel.skip, BM_SETSTYLE, Some(WPARAM(push)), Some(LPARAM(1)));
            SendMessageW(panel.next, BM_SETSTYLE, Some(WPARAM(def)), Some(LPARAM(1)));
            let _ = SetFocus(Some(panel.next));
            let _ = InvalidateRect(Some(panel.backdrop), None, true);
        }
    }

    fn begin_close(&self, hwnd: HWND, fade: &Fade) {
        let handles = self.panel.borrow().as_ref().map(Panel::all);
        let Some(handles) = handles else {
            return;
        };
        show(handles[10], false);
        if fade.hide(hwnd, fade::TUTORIAL, &handles[..10]) {
            self.closing.set(true);
        } else if let Some(panel) = self.panel.borrow_mut().take() {
            panel.destroy();
        }
    }
}

fn pack_bg_state(step: usize, dpi: i32, high_contrast: bool) -> isize {
    let step_bits = isize::try_from(step & 0xF).unwrap_or(0);
    let hc_bit = isize::from(high_contrast) << 4;
    let dpi_bits = isize::try_from(dpi.clamp(72, 480)).unwrap_or(96) << 8;
    step_bits | hc_bit | dpi_bits
}

fn pack_arrow_state(dir: ArrowDir, high_contrast: bool) -> isize {
    (dir as isize) | (isize::from(high_contrast) << 4)
}

fn register_classes() {
    CLASSES_REGISTERED.get_or_init(|| {
        // SAFETY: registers static window classes once for the process.
        unsafe {
            let instance = GetModuleHandleW(None).map_or_default(|h| HINSTANCE(h.0));
            for (name, proc) in [
                (OUTLINE_CLASS, outline_proc as _),
                (PANEL_BG_CLASS, backdrop_proc as _),
                (ARROW_CLASS, arrow_proc as _),
            ] {
                let wc = WNDCLASSEXW {
                    cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    lpszClassName: name,
                    ..Default::default()
                };
                let _ = RegisterClassExW(&raw const wc);
            }
        }
    });
}

unsafe extern "system" fn outline_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: paints only within BeginPaint/EndPaint on this child window.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &raw mut rect);
                let high_contrast = GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0;
                if high_contrast {
                    FillRect(hdc, &raw const rect, GetSysColorBrush(COLOR_HIGHLIGHT));
                } else {
                    let brush = CreateSolidBrush(COLORREF(ACCENT));
                    FillRect(hdc, &raw const rect, brush);
                    let _ = DeleteObject(brush.into());
                }
                let _ = EndPaint(hwnd, &raw const ps);
            }
            LRESULT(0)
        }
        // SAFETY: forwards every other message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn backdrop_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: paints the guide banner surface, top accent stripe and step dots.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &raw mut rect);
                let packed = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                let active_step = usize::try_from(packed & 0xF).unwrap_or(0);
                let high_contrast = (packed & (1 << 4)) != 0;
                let dpi = i32::try_from((packed >> 8) & 0x3FF).unwrap_or(96).max(72);

                if high_contrast {
                    FillRect(hdc, &raw const rect, GetSysColorBrush(COLOR_BTNFACE));
                } else {
                    let bg = CreateSolidBrush(COLORREF(PANEL_BG));
                    FillRect(hdc, &raw const rect, bg);
                    let _ = DeleteObject(bg.into());
                }

                let stripe_h = scale(3, dpi).max(2);
                let stripe = RECT {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.top + stripe_h,
                };
                if high_contrast {
                    FillRect(hdc, &raw const stripe, GetSysColorBrush(COLOR_HIGHLIGHT));
                } else {
                    let accent = CreateSolidBrush(COLORREF(ACCENT));
                    FillRect(hdc, &raw const stripe, accent);
                    let _ = DeleteObject(accent.into());
                }

                // Step indicator pills next to «Шаг N из 5».
                let dot_w = scale(14, dpi);
                let dot_h = scale(6, dpi);
                let dot_gap = scale(6, dpi);
                let dot_y = scale(64, dpi) + (scale(32, dpi) - dot_h) / 2;
                let start_x = scale(130, dpi);
                let active_brush = if high_contrast {
                    GetSysColorBrush(COLOR_HIGHLIGHT)
                } else {
                    CreateSolidBrush(COLORREF(ACCENT))
                };
                let idle_brush = if high_contrast {
                    GetSysColorBrush(COLOR_BTNSHADOW)
                } else {
                    CreateSolidBrush(COLORREF(DOT_INACTIVE))
                };
                for idx in 1..=STEPS.len() {
                    let x = start_x + i32::try_from(idx - 1).unwrap_or(0) * (dot_w + dot_gap);
                    let pill = RECT {
                        left: x,
                        top: dot_y,
                        right: x + dot_w,
                        bottom: dot_y + dot_h,
                    };
                    let brush = if idx <= active_step {
                        active_brush
                    } else {
                        idle_brush
                    };
                    FillRect(hdc, &raw const pill, brush);
                }
                if !high_contrast {
                    let _ = DeleteObject(active_brush.into());
                    let _ = DeleteObject(idle_brush.into());
                }
                let _ = EndPaint(hwnd, &raw const ps);
            }
            LRESULT(0)
        }
        // SAFETY: forwards every other message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn arrow_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: paints a crisp color-keyed floating pointer arrow in GDI.
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &raw mut rect);
                let key_brush = CreateSolidBrush(ARROW_KEY);
                FillRect(hdc, &raw const rect, key_brush);
                let _ = DeleteObject(key_brush.into());

                let packed = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                let dir_down = (packed & 0xF) == (ArrowDir::Down as isize);
                let high_contrast = (packed & (1 << 4)) != 0;
                let fill_color = if high_contrast {
                    GetSysColor(COLOR_HIGHLIGHT)
                } else {
                    ACCENT
                };
                let brush = CreateSolidBrush(COLORREF(fill_color));
                let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF_FFFF));
                let old_brush = SelectObject(hdc, brush.into());
                let old_pen = SelectObject(hdc, pen.into());

                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                let cx = w / 2;
                let head_h = (h * 52) / 100;
                let stem_half = (w / 7).max(3);
                let pad = 2;

                let pts = if dir_down {
                    [
                        POINT {
                            x: cx - stem_half,
                            y: pad,
                        },
                        POINT {
                            x: cx + stem_half,
                            y: pad,
                        },
                        POINT {
                            x: cx + stem_half,
                            y: h - head_h,
                        },
                        POINT {
                            x: w - pad,
                            y: h - head_h,
                        },
                        POINT { x: cx, y: h - pad },
                        POINT {
                            x: pad,
                            y: h - head_h,
                        },
                        POINT {
                            x: cx - stem_half,
                            y: h - head_h,
                        },
                    ]
                } else {
                    [
                        POINT { x: cx, y: pad },
                        POINT {
                            x: w - pad,
                            y: head_h,
                        },
                        POINT {
                            x: cx + stem_half,
                            y: head_h,
                        },
                        POINT {
                            x: cx + stem_half,
                            y: h - pad,
                        },
                        POINT {
                            x: cx - stem_half,
                            y: h - pad,
                        },
                        POINT {
                            x: cx - stem_half,
                            y: head_h,
                        },
                        POINT { x: pad, y: head_h },
                    ]
                };
                let _ = Polygon(hdc, &pts);

                SelectObject(hdc, old_brush);
                SelectObject(hdc, old_pen);
                let _ = DeleteObject(brush.into());
                let _ = DeleteObject(pen.into());
                let _ = EndPaint(hwnd, &raw const ps);
            }
            LRESULT(0)
        }
        // SAFETY: forwards every other message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn custom_child(parent: HWND, class: PCWSTR, ex_style: WINDOW_EX_STYLE) -> HWND {
    // SAFETY: `parent` belongs to this thread and the class name is static.
    unsafe {
        CreateWindowExW(
            ex_style,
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

fn place_outline(strips: [HWND; 4], target: RECT, dpi: i32, high_contrast: bool) {
    let pad = scale(2, dpi);
    let thick = scale(3, dpi).max(2);
    let left = target.left - pad - thick;
    let top = target.top - pad - thick;
    let right = target.right + pad + thick;
    let bottom = target.bottom + pad + thick;
    let boxes = [
        (left, top, right - left, thick),
        (left, bottom - thick, right - left, thick),
        (left, top + thick, thick, bottom - top - 2 * thick),
        (right - thick, top + thick, thick, bottom - top - 2 * thick),
    ];
    for (strip, (x, y, w, h)) in strips.into_iter().zip(boxes) {
        // SAFETY: child window of this thread, lifted above siblings without taking focus.
        unsafe {
            SetWindowLongPtrW(strip, GWLP_USERDATA, isize::from(high_contrast));
            let _ = SetWindowPos(
                strip,
                Some(HWND_TOP),
                x,
                y,
                w.max(0),
                h.max(0),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(strip), None, true);
        }
    }
}

/// Positions the floating arrow right below `target` pointing up (or above pointing down if tight).
fn place_arrow(arrow: HWND, target: RECT, panel_top: i32, dpi: i32, high_contrast: bool) {
    let arrow_w = scale(30, dpi);
    let arrow_h = scale(34, dpi);
    let gap = scale(6, dpi);
    let cx = target.left + (target.right - target.left) / 2;
    let x = (cx - arrow_w / 2).max(scale(16, dpi));

    let below_y = target.bottom + gap;
    let tall_target = target.bottom - target.top > scale(120, dpi);
    let (y, dir) = if tall_target {
        (
            (target.bottom - arrow_h - scale(10, dpi)).max(target.top),
            ArrowDir::Up,
        )
    } else if below_y + arrow_h <= panel_top + scale(12, dpi) {
        (below_y, ArrowDir::Up)
    } else if target.top - gap - arrow_h >= scale(4, dpi) {
        (target.top - gap - arrow_h, ArrowDir::Down)
    } else {
        ((panel_top - arrow_h + scale(12, dpi)).max(0), ArrowDir::Up)
    };

    // SAFETY: child window of this thread, floated above siblings without taking focus.
    unsafe {
        SetWindowLongPtrW(arrow, GWLP_USERDATA, pack_arrow_state(dir, high_contrast));
        let _ = SetWindowPos(
            arrow,
            Some(HWND_TOP),
            x,
            y,
            arrow_w,
            arrow_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(arrow), None, true);
    }
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, id: i32, visible: bool) -> HWND {
    let text = HSTRING::from(text);
    let vis = if visible { WS_VISIBLE.0 } else { 0 };
    let menu = HMENU(std::ptr::without_provenance_mut(
        usize::try_from(id).unwrap_or(0),
    ));
    // SAFETY: `parent` belongs to this thread and the strings outlive the call.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &text,
            WINDOW_STYLE(WS_CHILD.0 | WS_CLIPSIBLINGS.0 | vis | style),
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

fn place(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: a plain call on this thread's control.
    let _ = unsafe { MoveWindow(control, x, y, width.max(0), height.max(0), true) };
}

fn show(control: HWND, visible: bool) {
    // SAFETY: a plain call on this thread's control.
    let _ = unsafe { ShowWindow(control, if visible { SW_SHOW } else { SW_HIDE }) };
}

fn set_text(control: HWND, text: &str) {
    let text = HSTRING::from(text);
    // SAFETY: the string outlives the call.
    let _ = unsafe { SetWindowTextW(control, &text) };
}

fn set_font(control: HWND, font: HFONT) {
    // SAFETY: `font` outlives every control.
    unsafe {
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0.addr())),
            Some(LPARAM(1)),
        )
    };
}
