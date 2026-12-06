//! Two-line job list custom painting, inline actions and row fades. The list still hands Narrator
//! plain text via `LVN_GETDISPINFOW`.

use std::cell::{Cell, RefCell};

use pastegrab_app::board::Row;
use pastegrab_domain::job::{JobId, JobState};
use pastegrab_i18n::RU;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNSHADOW, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT,
    COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, DC_BRUSH, DRAW_TEXT_FORMAT, DT_CALCRECT,
    DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DrawTextW,
    FillRect, FrameRect, GetDC, GetStockObject, GetSysColor, GetSysColorBrush, HBRUSH, HDC, HFONT,
    ReleaseDC, SYS_COLOR_INDEX, SelectObject, SetBkMode, SetDCBrushColor, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::{
    CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDDS_SUBITEM, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW,
    CDRF_NOTIFYSUBITEMDRAW, CDRF_SKIPDEFAULT, CloseThemeData, DrawThemeBackground,
    GetThemeBackgroundContentRect, HIMAGELIST, HTHEME, ILC_COLOR32, ImageList_Create,
    ImageList_Destroy, LVIR_BOUNDS, LVIS_SELECTED, LVM_GETITEMSTATE, LVM_GETSUBITEMRECT,
    LVM_REDRAWITEMS, LVM_SETIMAGELIST, LVSIL_SMALL, NMLVCUSTOMDRAW, OpenThemeData, PBFS_NORMAL,
    PP_BAR, PP_FILL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetTimer,
    SystemParametersInfoW,
};
use windows::core::w;

use super::fade::animations_on;
use crate::cell::{self, ButtonWidths, Rect, RowAction, scale};
use crate::{motion, text};

const STATE_COLUMN: i32 = 1;
/// Red 160, green and blue 40: muted, and 7:1 against white.
const FAILURE_RED: u32 = 0x0028_28A0;
/// Muted forest green (RGB 22, 118, 56): 5.5:1 against white.
const SUCCESS_GREEN: u32 = 0x0038_7616;
/// Secondary metadata text (RGB 96, 96, 96): 6.3:1 against white.
const MUTED_TEXT: u32 = 0x0060_6060;
/// Subtle row bottom divider (RGB 230, 230, 230).
const ROW_DIVIDER: u32 = 0x00E6_E6E6;
/// The row-fade timer on the owner window.
pub(super) const TIMER: usize = 2;
const STEP_MS: u32 = 15;
const CANCEL_UNIT: u16 = '×' as u16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FadeKind {
    Row,
    Buttons,
}

#[derive(Debug, Clone, Copy)]
struct RowFade {
    id: JobId,
    kind: FadeKind,
    started: u64,
}

/// Active fades for newly added rows and newly revealed finished-job buttons.
#[derive(Default)]
pub(super) struct RowFades {
    active: Cell<bool>,
    entries: RefCell<Vec<RowFade>>,
    scratch: RefCell<Vec<usize>>,
}

impl RowFades {
    pub(super) fn add(&self, owner: HWND, id: JobId) {
        self.start(owner, id, FadeKind::Row);
    }

    pub(super) fn finish(&self, owner: HWND, id: JobId) {
        self.start(owner, id, FadeKind::Buttons);
    }

    fn start(&self, owner: HWND, id: JobId, kind: FadeKind) {
        if !animations_on() {
            return;
        }
        // SAFETY: a plain query.
        let now = unsafe { GetTickCount64() };
        let mut entries = self.entries.borrow_mut();
        entries.retain(|entry| !(entry.id == id && entry.kind == kind));
        entries.push(RowFade {
            id,
            kind,
            started: now,
        });
        self.active.set(true);
        drop(entries);
        // SAFETY: the timer belongs to `owner`, a window of this thread.
        unsafe { SetTimer(Some(owner), TIMER, STEP_MS, None) };
    }

    fn alphas(&self, id: JobId) -> (u8, u8) {
        if !self.active.get() {
            return (u8::MAX, u8::MAX);
        }
        // SAFETY: a plain query.
        let now = unsafe { GetTickCount64() };
        let entries = self.entries.borrow();
        let mut row = u8::MAX;
        let mut buttons = u8::MAX;
        for entry in entries.iter().filter(|entry| entry.id == id) {
            let alpha = motion::opacity(now.saturating_sub(entry.started));
            match entry.kind {
                FadeKind::Row => row = alpha,
                FadeKind::Buttons => buttons = alpha,
            }
        }
        (row, buttons)
    }

    pub(super) fn tick(&self, owner: HWND, list: HWND, rows: &[Row]) {
        // SAFETY: a plain query.
        let now = unsafe { GetTickCount64() };
        let mut scratch = self.scratch.borrow_mut();
        scratch.clear();
        let empty = {
            let mut entries = self.entries.borrow_mut();
            for entry in entries.iter() {
                if let Some(index) = rows.iter().position(|row| row.id == entry.id) {
                    scratch.push(index);
                }
            }
            scratch.sort_unstable();
            scratch.dedup();
            entries.retain(|entry| {
                now.saturating_sub(entry.started) < motion::FADE_MS
                    && rows.iter().any(|row| row.id == entry.id)
            });
            entries.is_empty()
        };
        if empty {
            self.active.set(false);
            // SAFETY: the timer belongs to `owner`, a window of this thread.
            let _ = unsafe { KillTimer(Some(owner), TIMER) };
        }
        // Move the indices out so no RefCell stays borrowed across SendMessageW.
        let indices = std::mem::take(&mut *scratch);
        drop(scratch);
        for &index in &indices {
            redraw_item(list, index);
        }
        *self.scratch.borrow_mut() = indices;
    }
}

/// Cached theme handle for the list view's progress bars.
pub(super) struct ProgressTheme(HTHEME);

impl ProgressTheme {
    pub(super) fn open(list: HWND) -> Option<Self> {
        // SAFETY: `list` belongs to this thread; `Drop` closes the handle once.
        let theme = unsafe { OpenThemeData(Some(list), w!("PROGRESS")) };
        (!theme.is_invalid()).then_some(Self(theme))
    }

    const fn handle(&self) -> HTHEME {
        self.0
    }
}

impl Drop for ProgressTheme {
    fn drop(&mut self) {
        // SAFETY: this wrapper is the sole owner of the theme handle.
        let _ = unsafe { CloseThemeData(self.0) };
    }
}

/// An empty 1-px image list that sets the two-line row height at the current DPI.
pub(super) struct RowHeight(HIMAGELIST);

impl RowHeight {
    pub(super) fn apply(list: HWND, dpi: i32) -> Option<Self> {
        let height = scale(54, dpi).max(1);
        // SAFETY: `LVS_SHAREIMAGELISTS` keeps the list view from destroying this handle, so
        // `Drop` owns it alone.
        let handle = unsafe { ImageList_Create(1, height, ILC_COLOR32, 1, 0) };
        if handle.is_invalid() {
            return None;
        }
        // SAFETY: assigns our image list to a list view of this thread.
        unsafe {
            SendMessageW(
                list,
                LVM_SETIMAGELIST,
                Some(WPARAM(usize::try_from(LVSIL_SMALL).unwrap_or(0))),
                Some(LPARAM(handle.0)),
            );
        }
        Some(Self(handle))
    }
}

impl Drop for RowHeight {
    fn drop(&mut self) {
        // SAFETY: this wrapper is the sole owner of the image list handle.
        let _ = unsafe { ImageList_Destroy(Some(self.0)) };
    }
}

/// Pixel widths of all inline row button labels in `font`.
pub(super) fn measure_buttons(list: HWND, font: HFONT) -> ButtonWidths {
    // SAFETY: the DC is restored and released before returning.
    unsafe {
        let dc = GetDC(Some(list));
        if dc.is_invalid() {
            return ButtonWidths::default();
        }
        let prev = SelectObject(dc, font.into());
        let widths = ButtonWidths {
            open: text_width(dc, RU.row_actions.open),
            folder: text_width(dc, RU.row_actions.folder),
            retry: text_width(dc, RU.row_actions.retry),
            why: text_width(dc, RU.row_actions.why),
        };
        SelectObject(dc, prev);
        ReleaseDC(Some(list), dc);
        widths
    }
}

/// Pixel height of `text` wrapped at `width` in `font`, as a word-wrapping static draws it.
pub(super) fn wrapped_height(window: HWND, font: HFONT, text: &str, width: i32) -> Option<i32> {
    // SAFETY: the DC is restored and released before returning.
    unsafe {
        let dc = GetDC(Some(window));
        if dc.is_invalid() {
            return None;
        }
        let prev = SelectObject(dc, font.into());
        let mut rect = RECT {
            right: width,
            ..RECT::default()
        };
        draw_text(
            dc,
            text,
            &mut rect,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, prev);
        ReleaseDC(Some(window), dc);
        Some(rect.bottom - rect.top)
    }
}

fn text_width(dc: HDC, text: &str) -> i32 {
    let mut rect = RECT::default();
    draw_text(
        dc,
        text,
        &mut rect,
        DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
    );
    rect.right - rect.left
}

/// Which inline action lies under `point` on row `index`, if any.
pub(super) fn hit(
    list: HWND,
    row: &Row,
    index: usize,
    point: POINT,
    dpi: i32,
    widths: ButtonWidths,
) -> Option<RowAction> {
    let rect = cell(list, index, STATE_COLUMN)?;
    cell::hit(row, from_win(rect), point.x, point.y, dpi, widths)
}

/// Fills `rect` with `color` through the stock `DC_BRUSH`, allocating zero GDI handles.
///
/// # Safety
///
/// `hdc` must be a valid device context for the current thread.
pub(super) unsafe fn fill_solid(hdc: HDC, rect: &RECT, color: u32) {
    // SAFETY: `GetStockObject(DC_BRUSH)` returns a shared stock brush that needs no deletion.
    unsafe {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let prev = SetDCBrushColor(hdc, COLORREF(color));
        FillRect(hdc, &raw const *rect, brush);
        SetDCBrushColor(hdc, prev);
    }
}

/// Frames `rect` with a 1-px `color` border through the stock `DC_BRUSH`, allocating zero GDI handles.
///
/// # Safety
///
/// `hdc` must be a valid device context for the current thread.
pub(super) unsafe fn frame_solid(hdc: HDC, rect: &RECT, color: u32) {
    // SAFETY: `GetStockObject(DC_BRUSH)` returns a shared stock brush that needs no deletion.
    unsafe {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let prev = SetDCBrushColor(hdc, COLORREF(color));
        FrameRect(hdc, &raw const *rect, brush);
        SetDCBrushColor(hdc, prev);
    }
}

/// Cached visual state passed into every row repaint.
pub(super) struct PaintContext<'a> {
    pub(super) rows: &'a [Row],
    pub(super) fades: &'a RowFades,
    pub(super) scratch: &'a RefCell<String>,
    pub(super) theme: Option<&'a ProgressTheme>,
    pub(super) high_contrast: bool,
    pub(super) dpi: i32,
    pub(super) normal: HFONT,
    pub(super) bold: HFONT,
    pub(super) button_widths: ButtonWidths,
}

/// Answers the list's custom draw notification.
pub(super) fn paint(list: HWND, draw: &mut NMLVCUSTOMDRAW, ctx: &PaintContext<'_>) -> LRESULT {
    let stage = draw.nmcd.dwDrawStage;
    let answer = if stage == CDDS_PREPAINT {
        CDRF_NOTIFYITEMDRAW
    } else if stage == CDDS_ITEMPREPAINT {
        CDRF_NOTIFYSUBITEMDRAW
    } else if stage.0 == CDDS_ITEMPREPAINT.0 | CDDS_SUBITEM.0 {
        subitem(list, draw, ctx)
    } else {
        CDRF_DODEFAULT
    };
    LRESULT(isize::try_from(answer).unwrap_or(0))
}

fn subitem(list: HWND, draw: &mut NMLVCUSTOMDRAW, ctx: &PaintContext<'_>) -> u32 {
    let index = draw.nmcd.dwItemSpec;
    let Some(row) = ctx.rows.get(index) else {
        return CDRF_DODEFAULT;
    };
    let (row_alpha, buttons_alpha) = ctx.fades.alphas(row.id);
    let selected = is_selected(list, index);
    let Some(mut rect) = cell(list, index, draw.iSubItem) else {
        return CDRF_DODEFAULT;
    };
    // Column 0's bounds span the whole row, so the title stops where the state column starts.
    if draw.iSubItem == 0
        && let Some(state) = cell(list, index, STATE_COLUMN)
    {
        rect.right = rect.right.min(state.left);
    }
    let canvas = Canvas {
        hdc: draw.nmcd.hdc,
        cell: rect,
        theme: ctx.theme.map(ProgressTheme::handle),
        high_contrast: ctx.high_contrast,
        dpi: ctx.dpi,
        normal: ctx.normal,
        bold: ctx.bold,
    };
    if draw.iSubItem == 0 {
        canvas.title_cell(list, row, selected, row_alpha, ctx.scratch);
        return CDRF_SKIPDEFAULT;
    }
    if draw.iSubItem != STATE_COLUMN {
        return CDRF_DODEFAULT;
    }
    if !row.state.is_over() {
        let state_text = text::state(row, &RU);
        let sub = text::state_subline(row, &RU);
        canvas.cancellable(
            list,
            &state_text,
            sub.as_deref(),
            row.permille(),
            selected,
            row_alpha,
        );
        return CDRF_SKIPDEFAULT;
    }
    if row.state == JobState::Done && row.file.is_some() {
        let mut label = ctx.scratch.borrow_mut();
        label.clear();
        label.push_str("✓ ");
        label.push_str(&text::state(row, &RU));
        let sub = text::state_subline(row, &RU);
        canvas.done(
            list,
            &label,
            sub.as_deref(),
            selected,
            row_alpha,
            buttons_alpha.min(row_alpha),
            ctx.button_widths,
        );
        return CDRF_SKIPDEFAULT;
    }
    if matches!(row.state, JobState::Failed(_)) {
        let state_text = text::state(row, &RU);
        let sub = text::state_subline(row, &RU);
        canvas.failed(
            list,
            &state_text,
            sub.as_deref(),
            selected,
            row_alpha,
            ctx.button_widths,
        );
        return CDRF_SKIPDEFAULT;
    }
    if row.state == JobState::Cancelled {
        let state_text = text::state(row, &RU);
        canvas.cancelled(list, &state_text, selected, row_alpha, ctx.button_widths);
        return CDRF_SKIPDEFAULT;
    }
    CDRF_DODEFAULT
}

/// One cell of the job list and the context to draw it in.
struct Canvas {
    hdc: HDC,
    cell: RECT,
    theme: Option<HTHEME>,
    high_contrast: bool,
    dpi: i32,
    normal: HFONT,
    bold: HFONT,
}

impl Canvas {
    fn fill_cell(&self, back: SYS_COLOR_INDEX, selected: bool) {
        // SAFETY: `self.hdc` is valid for this notification and rects outlive the calls.
        unsafe {
            FillRect(self.hdc, &raw const self.cell, GetSysColorBrush(back));
            if !selected && !self.high_contrast && self.cell.bottom > self.cell.top {
                let line = RECT {
                    left: self.cell.left,
                    top: self.cell.bottom - 1,
                    right: self.cell.right,
                    bottom: self.cell.bottom,
                };
                fill_solid(self.hdc, &line, ROW_DIVIDER);
            }
        }
    }

    fn muted_color(&self, fore: u32, selected: bool) -> u32 {
        if selected || self.high_contrast {
            fore
        } else {
            MUTED_TEXT
        }
    }

    fn title_cell(
        &self,
        list: HWND,
        row: &Row,
        selected: bool,
        alpha: u8,
        scratch: &RefCell<String>,
    ) {
        let (back, fore) = colors(list, selected);
        let (bg, fg) = (sys_color(back), sys_color(fore));
        let sub_fg = self.muted_color(fg, selected);
        self.fill_cell(back, selected);
        let pad = scale(10, self.dpi);
        let area = Rect {
            left: self.cell.left + pad,
            top: self.cell.top,
            right: (self.cell.right - pad).max(self.cell.left + pad),
            bottom: self.cell.bottom,
        };
        let (r1, r2) = cell::two_lines(area, self.dpi);
        let (mut line1, mut line2) = (to_win(r1), to_win(r2));
        let title = text::row_title(row);
        let mut subtitle = scratch.borrow_mut();
        text::write_row_subtitle(&mut subtitle, row, &RU);
        // SAFETY: `self.hdc` and both fonts outlive this paint notification.
        unsafe {
            SetBkMode(self.hdc, TRANSPARENT);
            let prev = SelectObject(self.hdc, self.bold.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, fg, alpha)));
            draw_text(
                self.hdc,
                &title,
                &mut line1,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.hdc, self.normal.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, sub_fg, alpha)));
            draw_text(
                self.hdc,
                &subtitle,
                &mut line2,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.hdc, prev);
        }
    }

    fn cancellable(
        &self,
        list: HWND,
        state: &str,
        subline: Option<&str>,
        share: Option<u16>,
        selected: bool,
        alpha: u8,
    ) {
        let (back, fore) = colors(list, selected);
        let (bg, fg) = (sys_color(back), sys_color(fore));
        let sub_fg = self.muted_color(fg, selected);
        self.fill_cell(back, selected);
        let layout = cell::cancel_layout(from_win(self.cell), self.dpi, share.is_some());
        let mut line1 = to_win(layout.line1);
        let mut line2 = to_win(layout.line2);
        let mut cancel = to_win(layout.cancel);
        let mut cross = [CANCEL_UNIT];
        let cross_target = if selected || self.high_contrast {
            fg
        } else {
            sys_color(COLOR_GRAYTEXT)
        };
        // SAFETY: `self.hdc` and fonts outlive this notification; rectangles outlive the calls.
        unsafe {
            SetBkMode(self.hdc, TRANSPARENT);
            let prev = SelectObject(self.hdc, self.normal.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, fg, alpha)));
            draw_text(
                self.hdc,
                state,
                &mut line1,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if let (Some(bar), Some(share)) = (layout.bar, share) {
                self.bar(to_win(bar), share);
            } else if let Some(sub) = subline {
                SetTextColor(self.hdc, COLORREF(motion::blend(bg, sub_fg, alpha)));
                draw_text(
                    self.hdc,
                    sub,
                    &mut line2,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, cross_target, alpha)));
            DrawTextW(
                self.hdc,
                &mut cross,
                &raw mut cancel,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
            SelectObject(self.hdc, prev);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "cell paint inputs")]
    fn done(
        &self,
        list: HWND,
        state: &str,
        subline: Option<&str>,
        selected: bool,
        row_alpha: u8,
        buttons_alpha: u8,
        widths: ButtonWidths,
    ) {
        let (back, fore) = colors(list, selected);
        let (bg, fg) = (sys_color(back), sys_color(fore));
        let ok_fg = if selected || self.high_contrast {
            fg
        } else {
            SUCCESS_GREEN
        };
        let sub_fg = self.muted_color(fg, selected);
        self.fill_cell(back, selected);
        let layout =
            cell::two_button_layout(from_win(self.cell), self.dpi, widths.open, widths.folder);
        let (mut line1, mut line2) = (to_win(layout.line1), to_win(layout.line2));
        // SAFETY: `self.hdc` and fonts outlive this notification.
        unsafe {
            SetBkMode(self.hdc, TRANSPARENT);
            let prev = SelectObject(self.hdc, self.bold.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, ok_fg, row_alpha)));
            draw_text(
                self.hdc,
                state,
                &mut line1,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.hdc, self.normal.into());
            if let Some(sub) = subline {
                SetTextColor(self.hdc, COLORREF(motion::blend(bg, sub_fg, row_alpha)));
                draw_text(
                    self.hdc,
                    sub,
                    &mut line2,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            if let Some((open, folder)) = layout.buttons {
                self.button(to_win(open), RU.row_actions.open, bg, buttons_alpha, true);
                self.button(
                    to_win(folder),
                    RU.row_actions.folder,
                    bg,
                    buttons_alpha,
                    false,
                );
            }
            SelectObject(self.hdc, prev);
        }
    }

    fn failed(
        &self,
        list: HWND,
        state: &str,
        hint: Option<&str>,
        selected: bool,
        alpha: u8,
        widths: ButtonWidths,
    ) {
        let (back, fore) = colors(list, selected);
        let (bg, fg) = (sys_color(back), sys_color(fore));
        let err_fg = if selected || self.high_contrast {
            fg
        } else {
            FAILURE_RED
        };
        let sub_fg = self.muted_color(fg, selected);
        self.fill_cell(back, selected);
        let layout =
            cell::two_button_layout(from_win(self.cell), self.dpi, widths.retry, widths.why);
        let (mut line1, mut line2) = (to_win(layout.line1), to_win(layout.line2));
        // SAFETY: `self.hdc` and fonts outlive this notification.
        unsafe {
            SetBkMode(self.hdc, TRANSPARENT);
            let prev = SelectObject(self.hdc, self.bold.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, err_fg, alpha)));
            draw_text(
                self.hdc,
                state,
                &mut line1,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.hdc, self.normal.into());
            if let Some(sub) = hint {
                SetTextColor(self.hdc, COLORREF(motion::blend(bg, sub_fg, alpha)));
                draw_text(
                    self.hdc,
                    sub,
                    &mut line2,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            if let Some((retry, why)) = layout.buttons {
                self.button(to_win(retry), RU.row_actions.retry, bg, alpha, true);
                self.button(to_win(why), RU.row_actions.why, bg, alpha, false);
            }
            SelectObject(self.hdc, prev);
        }
    }

    fn cancelled(&self, list: HWND, state: &str, selected: bool, alpha: u8, widths: ButtonWidths) {
        let (back, fore) = colors(list, selected);
        let (bg, fg) = (sys_color(back), sys_color(fore));
        let muted = self.muted_color(fg, selected);
        self.fill_cell(back, selected);
        let layout = cell::one_button_layout(from_win(self.cell), self.dpi, widths.retry);
        let mut line = RECT {
            left: layout.line1.left,
            top: self.cell.top,
            right: layout.line1.right,
            bottom: self.cell.bottom,
        };
        // SAFETY: `self.hdc` and font outlive this notification.
        unsafe {
            SetBkMode(self.hdc, TRANSPARENT);
            let prev = SelectObject(self.hdc, self.normal.into());
            SetTextColor(self.hdc, COLORREF(motion::blend(bg, muted, alpha)));
            draw_text(
                self.hdc,
                state,
                &mut line,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if let Some(retry) = layout.button {
                self.button(to_win(retry), RU.row_actions.retry, bg, alpha, false);
            }
            SelectObject(self.hdc, prev);
        }
    }

    fn button(&self, mut rect: RECT, label: &str, bg: u32, alpha: u8, primary: bool) {
        if alpha == 0 {
            return;
        }
        let border_index = if primary && !self.high_contrast {
            COLOR_HIGHLIGHT
        } else {
            COLOR_BTNSHADOW
        };
        let text_color = COLORREF(motion::blend(bg, sys_color(COLOR_BTNTEXT), alpha));
        // SAFETY: system brushes and stock DC_BRUSH need no release.
        unsafe {
            if alpha == u8::MAX {
                FillRect(self.hdc, &raw const rect, GetSysColorBrush(COLOR_BTNFACE));
                FrameRect(self.hdc, &raw const rect, GetSysColorBrush(border_index));
            } else {
                fill_solid(
                    self.hdc,
                    &rect,
                    motion::blend(bg, sys_color(COLOR_BTNFACE), alpha),
                );
                frame_solid(
                    self.hdc,
                    &rect,
                    motion::blend(bg, sys_color(border_index), alpha),
                );
            }
            SetBkMode(self.hdc, TRANSPARENT);
            SetTextColor(self.hdc, text_color);
            draw_text(
                self.hdc,
                label,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
        }
    }

    /// The visual style's progress bar, or a framed fill in system colors without one.
    fn bar(&self, bar: RECT, share: u16) {
        let filled = |inner: RECT| RECT {
            right: inner.left + (inner.right - inner.left) * i32::from(share) / 1000,
            ..inner
        };
        // SAFETY: `self.hdc` and any cached `HTHEME` outlive this notification.
        unsafe {
            let Some(theme) = self.theme else {
                FrameRect(self.hdc, &raw const bar, GetSysColorBrush(COLOR_BTNSHADOW));
                let inner = RECT {
                    left: bar.left + 1,
                    top: bar.top + 1,
                    right: bar.right - 1,
                    bottom: bar.bottom - 1,
                };
                let part = filled(inner);
                FillRect(self.hdc, &raw const part, GetSysColorBrush(COLOR_HIGHLIGHT));
                return;
            };
            let _ = DrawThemeBackground(theme, self.hdc, PP_BAR.0, 0, &raw const bar, None);
            let inner =
                GetThemeBackgroundContentRect(theme, Some(self.hdc), PP_BAR.0, 0, &raw const bar)
                    .unwrap_or(bar);
            let part = filled(inner);
            let _ = DrawThemeBackground(
                theme,
                self.hdc,
                PP_FILL.0,
                PBFS_NORMAL.0,
                &raw const part,
                None,
            );
        }
    }
}

/// Encodes `text` onto the stack for short labels so painting allocates nothing on the common path.
fn draw_text(hdc: HDC, text: &str, rect: &mut RECT, flags: DRAW_TEXT_FORMAT) {
    let mut stack = [0_u16; 128];
    let mut len = 0;
    for unit in text.encode_utf16() {
        if len == stack.len() {
            let mut heap: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: `hdc` is valid and `heap` and `rect` outlive the call.
            unsafe { DrawTextW(hdc, &mut heap, rect, flags) };
            return;
        }
        stack[len] = unit;
        len += 1;
    }
    // SAFETY: `hdc` is valid and `stack[..len]` and `rect` outlive the call.
    unsafe { DrawTextW(hdc, &mut stack[..len], rect, flags) };
}

fn sys_color(index: SYS_COLOR_INDEX) -> u32 {
    // SAFETY: a plain query.
    unsafe { GetSysColor(index) }
}

const fn from_win(rect: RECT) -> Rect {
    Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

const fn to_win(rect: Rect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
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

/// The selection's colors as the list paints them: strong with focus, faint without.
fn colors(list: HWND, selected: bool) -> (SYS_COLOR_INDEX, SYS_COLOR_INDEX) {
    if !selected {
        return (COLOR_WINDOW, COLOR_WINDOWTEXT);
    }
    // SAFETY: a plain query.
    if unsafe { GetFocus() } == list {
        (COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT)
    } else {
        (COLOR_BTNFACE, COLOR_WINDOWTEXT)
    }
}

fn cell(list: HWND, index: usize, column: i32) -> Option<RECT> {
    let mut rect = RECT {
        top: column,
        left: i32::try_from(LVIR_BOUNDS).ok()?,
        ..RECT::default()
    };
    // SAFETY: `rect` is writable and outlives the synchronous message.
    let found = unsafe {
        SendMessageW(
            list,
            LVM_GETSUBITEMRECT,
            Some(WPARAM(index)),
            Some(LPARAM(std::ptr::from_mut(&mut rect) as isize)),
        )
    };
    (found.0 != 0).then_some(rect)
}

fn is_selected(list: HWND, index: usize) -> bool {
    let mask = usize::try_from(LVIS_SELECTED.0).unwrap_or(0);
    // SAFETY: a plain message with value arguments.
    let state = unsafe {
        SendMessageW(
            list,
            LVM_GETITEMSTATE,
            Some(WPARAM(index)),
            Some(LPARAM(mask.cast_signed())),
        )
    };
    state.0.cast_unsigned() & mask != 0
}

/// Whether Windows High Contrast mode is on.
pub(super) fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: u32::try_from(size_of::<HIGHCONTRASTW>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `contrast` is writable, its size is set, and it outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && contrast.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0
}
