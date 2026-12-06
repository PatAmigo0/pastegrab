//! Layout and hit-testing for the two-line job list cells, shared by painting and click handling.

use pastegrab_app::board::Row;
use pastegrab_domain::job::JobState;

/// A rectangle in list-view client coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl Rect {
    pub(crate) const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// Scales a 96-DPI pixel measurement to `dpi`.
pub(crate) const fn scale(value: i32, dpi: i32) -> i32 {
    value * dpi / 96
}

/// Measured pixel widths of inline row button labels at the active DPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ButtonWidths {
    pub(crate) open: i32,
    pub(crate) folder: i32,
    pub(crate) retry: i32,
    pub(crate) why: i32,
}

impl Default for ButtonWidths {
    fn default() -> Self {
        Self {
            open: 64,
            folder: 48,
            retry: 74,
            why: 62,
        }
    }
}

/// An inline action clicked inside a row's state cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowAction {
    Cancel,
    Open,
    Folder,
    Retry,
    Why,
}

/// Parts of a cancellable row's state cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CancelLayout {
    pub(crate) line1: Rect,
    pub(crate) line2: Rect,
    pub(crate) bar: Option<Rect>,
    pub(crate) cancel: Rect,
}

/// Parts of a row's state cell with two inline buttons on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TwoButtonLayout {
    pub(crate) line1: Rect,
    pub(crate) line2: Rect,
    pub(crate) buttons: Option<(Rect, Rect)>,
}

/// Parts of a row's state cell with one inline button on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OneButtonLayout {
    pub(crate) line1: Rect,
    pub(crate) line2: Rect,
    pub(crate) button: Option<Rect>,
}

/// Splits a two-line cell vertically into top and bottom text rectangles.
pub(crate) const fn two_lines(area: Rect, dpi: i32) -> (Rect, Rect) {
    let pad_y = scale(5, dpi);
    let inner_top = area.top + pad_y;
    let inner_bottom = area.bottom - pad_y;
    let mid = inner_top + (inner_bottom - inner_top) / 2;
    (
        Rect {
            left: area.left,
            top: inner_top,
            right: area.right,
            bottom: mid,
        },
        Rect {
            left: area.left,
            top: mid,
            right: area.right,
            bottom: inner_bottom,
        },
    )
}

/// Places the two-line status / progress bar and the right-aligned cancel glyph inside `cell`.
pub(crate) fn cancel_layout(cell: Rect, dpi: i32, has_bar: bool) -> CancelLayout {
    let pad = scale(8, dpi);
    let cancel_size = scale(26, dpi);
    let center_y = cell.top + (cell.bottom - cell.top) / 2;
    let cancel = Rect {
        left: (cell.right - pad - cancel_size).max(cell.left),
        top: center_y - cancel_size / 2,
        right: (cell.right - pad).max(cell.left),
        bottom: center_y + cancel_size / 2,
    };
    let text_area = Rect {
        left: cell.left + pad,
        top: cell.top,
        right: (cancel.left - pad).max(cell.left + pad),
        bottom: cell.bottom,
    };
    let (line1, line2) = two_lines(text_area, dpi);
    let bar = has_bar.then(|| {
        let bar_h = scale(12, dpi).max(6);
        let bar_top = line2.top + ((line2.bottom - line2.top - bar_h) / 2).max(0);
        Rect {
            left: line2.left,
            top: bar_top,
            right: line2.right,
            bottom: (bar_top + bar_h).min(line2.bottom),
        }
    });
    CancelLayout {
        line1,
        line2,
        bar,
        cancel,
    }
}

/// Places two-line text on the left and two vertically centered buttons on the right.
pub(crate) fn two_button_layout(
    cell: Rect,
    dpi: i32,
    first_w: i32,
    second_w: i32,
) -> TwoButtonLayout {
    let pad = scale(8, dpi);
    let btn_pad = scale(10, dpi);
    let btn_gap = scale(6, dpi);
    let btn_h = scale(28, dpi);
    let center_y = cell.top + (cell.bottom - cell.top) / 2;
    let btn_top = (center_y - btn_h / 2).max(cell.top + scale(2, dpi));
    let btn_bottom = (btn_top + btn_h).min(cell.bottom - scale(2, dpi));
    let second_right = cell.right - pad;
    let second_left = second_right - (second_w + 2 * btn_pad);
    let first_right = second_left - btn_gap;
    let first_left = first_right - (first_w + 2 * btn_pad);
    let min_label = scale(72, dpi);
    if first_left - pad - (cell.left + pad) >= min_label {
        let first = Rect {
            left: first_left,
            top: btn_top,
            right: first_right,
            bottom: btn_bottom,
        };
        let second = Rect {
            left: second_left,
            top: btn_top,
            right: second_right,
            bottom: btn_bottom,
        };
        let (line1, line2) = two_lines(
            Rect {
                left: cell.left + pad,
                top: cell.top,
                right: first_left - pad,
                bottom: cell.bottom,
            },
            dpi,
        );
        TwoButtonLayout {
            line1,
            line2,
            buttons: Some((first, second)),
        }
    } else {
        let (line1, line2) = two_lines(
            Rect {
                left: cell.left + pad,
                top: cell.top,
                right: (cell.right - pad).max(cell.left + pad),
                bottom: cell.bottom,
            },
            dpi,
        );
        TwoButtonLayout {
            line1,
            line2,
            buttons: None,
        }
    }
}

/// Places two-line text on the left and one vertically centered button on the right.
pub(crate) fn one_button_layout(cell: Rect, dpi: i32, button_w: i32) -> OneButtonLayout {
    let pad = scale(8, dpi);
    let btn_pad = scale(10, dpi);
    let btn_h = scale(28, dpi);
    let center_y = cell.top + (cell.bottom - cell.top) / 2;
    let btn_top = (center_y - btn_h / 2).max(cell.top + scale(2, dpi));
    let btn_bottom = (btn_top + btn_h).min(cell.bottom - scale(2, dpi));
    let btn_right = cell.right - pad;
    let btn_left = btn_right - (button_w + 2 * btn_pad);
    let min_label = scale(64, dpi);
    if btn_left - pad - (cell.left + pad) >= min_label {
        let button = Rect {
            left: btn_left,
            top: btn_top,
            right: btn_right,
            bottom: btn_bottom,
        };
        let (line1, line2) = two_lines(
            Rect {
                left: cell.left + pad,
                top: cell.top,
                right: btn_left - pad,
                bottom: cell.bottom,
            },
            dpi,
        );
        OneButtonLayout {
            line1,
            line2,
            button: Some(button),
        }
    } else {
        let (line1, line2) = two_lines(
            Rect {
                left: cell.left + pad,
                top: cell.top,
                right: (cell.right - pad).max(cell.left + pad),
                bottom: cell.bottom,
            },
            dpi,
        );
        OneButtonLayout {
            line1,
            line2,
            button: None,
        }
    }
}

/// Which inline action lies under `(x, y)` in `cell`, if any.
pub(crate) fn hit(
    row: &Row,
    cell: Rect,
    x: i32,
    y: i32,
    dpi: i32,
    widths: ButtonWidths,
) -> Option<RowAction> {
    if !row.state.is_over() {
        let parts = cancel_layout(cell, dpi, row.permille().is_some());
        return parts.cancel.contains(x, y).then_some(RowAction::Cancel);
    }
    if row.state == JobState::Done && row.file.is_some() {
        let (open, folder) = two_button_layout(cell, dpi, widths.open, widths.folder).buttons?;
        if open.contains(x, y) {
            return Some(RowAction::Open);
        }
        if folder.contains(x, y) {
            return Some(RowAction::Folder);
        }
        return None;
    }
    if matches!(row.state, JobState::Failed(_)) {
        let (retry, why) = two_button_layout(cell, dpi, widths.retry, widths.why).buttons?;
        if retry.contains(x, y) {
            return Some(RowAction::Retry);
        }
        if why.contains(x, y) {
            return Some(RowAction::Why);
        }
        return None;
    }
    if row.state == JobState::Cancelled {
        let retry = one_button_layout(cell, dpi, widths.retry).button?;
        if retry.contains(x, y) {
            return Some(RowAction::Retry);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pastegrab_app::board::Row;
    use pastegrab_app::ports::{Phase, Progress};
    use pastegrab_domain::job::{FailureKind, JobId, JobState};
    use pastegrab_domain::profile::ProfileKind;

    use super::{ButtonWidths, Rect, RowAction, cancel_layout, hit, two_button_layout};

    fn row(state: JobState) -> Row {
        Row {
            id: JobId(1),
            url: "https://youtu.be/AbC123xyz_0".into(),
            profile: ProfileKind::Video,
            title: Some("Забег".into()),
            duration: Some(30),
            state,
            plan: None,
            no_plan: None,
            progress: None,
            file: None,
            file_size: None,
            failure: None,
        }
    }

    #[test]
    fn running_row_stacks_label_above_bar_and_hits_cancel() {
        let cell = Rect {
            left: 360,
            top: 54,
            right: 780,
            bottom: 108,
        };
        let mut active = row(JobState::Fetching);
        active.progress = Some((
            Phase::Download,
            Progress {
                done: 50,
                total: Some(100),
                speed: Some(1_000_000),
                eta: None,
            },
        ));
        let layout = cancel_layout(cell, 96, true);
        let bar = layout.bar.expect("progress bar");
        assert!(layout.line1.bottom <= bar.top);
        assert!(bar.right < layout.cancel.left);
        let cx = i32::midpoint(layout.cancel.left, layout.cancel.right);
        let cy = i32::midpoint(layout.cancel.top, layout.cancel.bottom);
        let w = ButtonWidths::default();
        assert_eq!(hit(&active, cell, cx, cy, 96, w), Some(RowAction::Cancel));
        assert_eq!(hit(&active, cell, bar.left + 2, cy, 96, w), None);
    }

    #[test]
    fn done_failed_and_cancelled_rows_hit_their_inline_buttons() {
        let cell = Rect {
            left: 360,
            top: 0,
            right: 800,
            bottom: 54,
        };
        let w = ButtonWidths::default();
        let mid_y = 27;

        let mut done = row(JobState::Done);
        done.file = Some(PathBuf::from("C:\\Videos\\a.mp4"));
        let layout = two_button_layout(cell, 96, w.open, w.folder);
        let (open, folder) = layout.buttons.expect("done buttons");
        assert_eq!(
            hit(
                &done,
                cell,
                i32::midpoint(open.left, open.right),
                mid_y,
                96,
                w
            ),
            Some(RowAction::Open)
        );
        assert_eq!(
            hit(
                &done,
                cell,
                i32::midpoint(folder.left, folder.right),
                mid_y,
                96,
                w
            ),
            Some(RowAction::Folder)
        );

        let failed = row(JobState::Failed(FailureKind::GeoBlocked));
        let flayout = two_button_layout(cell, 96, w.retry, w.why);
        let (retry, why) = flayout.buttons.expect("failed buttons");
        assert_eq!(
            hit(
                &failed,
                cell,
                i32::midpoint(retry.left, retry.right),
                mid_y,
                96,
                w
            ),
            Some(RowAction::Retry)
        );
        assert_eq!(
            hit(
                &failed,
                cell,
                i32::midpoint(why.left, why.right),
                mid_y,
                96,
                w
            ),
            Some(RowAction::Why)
        );

        let cancelled = row(JobState::Cancelled);
        assert_eq!(
            hit(&cancelled, cell, cell.right - 20, mid_y, 96, w),
            Some(RowAction::Retry)
        );

        let narrow = Rect {
            left: 0,
            top: 0,
            right: 120,
            bottom: 54,
        };
        assert_eq!(two_button_layout(narrow, 96, w.retry, w.why).buttons, None);
    }
}
