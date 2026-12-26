//! Cell geometry and coordinate arithmetic for view preparation (AR01):
//! pane splits, picker card layout, gutter insets and preview windows —
//! pure functions over terminal cells, owned by this model crate so the
//! engine's preparation and every frontend's paint share one source. No toolkit types cross
//! this boundary; frontends convert [`CellRect`] at their edge.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{CellRect, ViewGeometry};

/// The blame column's reserved width (0011 §4): preparation's left inset
/// and the margin paint agree on exactly this.
pub const BLAME_GUTTER_WIDTH: usize = 22;

/// The pane's text budget: the scrollbar's reserved column excluded.
pub fn text_budget(rect: CellRect) -> CellRect {
    CellRect {
        width: rect.width.saturating_sub(1),
        ..rect
    }
}

/// Picker geometry committed by view preparation. Paint, reveal clamping and
/// preview analysis all consume this snapshot rather than solving their own
/// columns from live result state.
#[derive(Debug, Clone, Copy)]
pub struct PreparedPicker {
    /// `None` when the fields own the whole card.
    pub results: Option<CellRect>,
    pub preview: Option<CellRect>,
    measurement: PickerMeasurement,
}

/// The bounded catalog observation behind one allocation. Selection changes
/// and resizes reuse it; only admitted result-set changes remeasure labels.
#[derive(Debug, Clone, Copy)]
struct PickerMeasurement {
    picker: strop_core::worker::WorkerId,
    kind: strop_picker::Kind,
    revision: u64,
    cells: u16,
}

impl PickerMeasurement {
    fn matches(self, id: strop_core::worker::WorkerId, picker: &strop_picker::Picker) -> bool {
        self.picker == id && self.kind == picker.kind && self.revision == picker.items.revision()
    }
}

/// Commit the picker's layout at the admitted view boundary. The bounded
/// measurement is cached across selection-only updates and every resize;
/// streaming appends and replacement/pinned-result changes rekey it.
/// `previous` is the layout the last preparation committed, if any.
pub fn prepare_picker(
    id: strop_core::worker::WorkerId,
    picker: &strop_picker::Picker,
    previous: Option<&PreparedPicker>,
    geometry: ViewGeometry,
) -> PreparedPicker {
    let measurement = previous
        .map(|prepared| prepared.measurement)
        .filter(|measurement| measurement.matches(id, picker))
        .unwrap_or_else(|| PickerMeasurement {
            picker: id,
            kind: picker.kind,
            revision: picker.items.revision(),
            cells: if automatic_preview_kind(picker.kind) {
                measure_picker(picker)
            } else {
                0
            },
        });
    let measured = automatic_preview_kind(picker.kind).then_some(measurement.cells);
    let split = picker_split_inner(
        CellRect::from(geometry),
        picker.kind,
        picker.replacement_visible,
        measured,
    );
    PreparedPicker {
        results: split.map(|(results, _)| results),
        preview: split.and_then(|(_, preview)| preview),
        measurement,
    }
}

// --- picker card geometry (moved from the renderer; plain cell
// arithmetic pinned against the toolkit solver by the strop-editor
// picker geometry tests) ---

/// The floating/workspace card rect for the open kind (0050 §8). The
/// workspace card is `columns − 4` wide at 100 columns and up, full-bleed
/// below (0088 §2 rule 9).
/// Search, files and symbols own the frame above the statusline; the
/// other pickers float as a card over a dimmed backdrop.
pub fn picker_owns_frame(kind: strop_picker::Kind) -> bool {
    matches!(
        kind,
        strop_picker::Kind::Search
            | strop_picker::Kind::Files
            | strop_picker::Kind::Symbols
            | strop_picker::Kind::WorkspaceSymbols
    )
}

/// What a picker that owns the frame clears before its card: every row
/// above the statusline. A floating picker clears nothing.
pub fn picker_cleared(area: CellRect, kind: strop_picker::Kind) -> Option<CellRect> {
    picker_owns_frame(kind).then_some(CellRect {
        height: area.height.saturating_sub(1),
        ..area
    })
}

pub fn picker_card(area: CellRect, kind: strop_picker::Kind) -> CellRect {
    if picker_owns_frame(kind) {
        let margin = if area.width >= 100 { 2 } else { 0 };
        CellRect {
            x: area.x.saturating_add(margin),
            y: area.y,
            width: area.width.saturating_sub(margin.saturating_mul(2)),
            height: area.height.saturating_sub(1),
        }
    } else {
        let width = percent_of(area.width, 84)
            .max(50)
            .min(area.width.saturating_sub(2));
        let height = if kind == strop_picker::Kind::RemoteAddress {
            8
        } else {
            percent_of(area.height, 70).max(12)
        }
        .min(area.height.saturating_sub(2));
        CellRect {
            x: area.width.saturating_sub(width).div_euclid(2),
            y: area.height.saturating_sub(height).div_euclid(2),
            width,
            height,
        }
    }
}

/// `percent` percent of `value`, rounded down.
fn percent_of(value: u16, percent: u32) -> u16 {
    u16::try_from(u32::from(value).saturating_mul(percent).div_euclid(100)).unwrap_or(u16::MAX)
}

/// The card's content area: title, footer and two cells of padding at each side.
pub fn picker_inner(card: CellRect) -> CellRect {
    CellRect {
        x: card.x.saturating_add(2),
        y: card.y.saturating_add(1),
        width: card.width.saturating_sub(4),
        height: card.height.saturating_sub(2),
    }
}

/// Input field rows for the open kind: replace mode adds a second field.
pub fn picker_input_height(kind: strop_picker::Kind, replace_visible: bool) -> u16 {
    if kind == strop_picker::Kind::Search && replace_visible {
        3
    } else {
        2
    }
}

/// The input/content vertical split: input fields on top, content below.
/// Exact arithmetic matching the historical `[Length(input), Min(1)]`
/// solver split: the content keeps its one-row minimum, so an inner area
/// shorter than the fields shrinks the fields first.
pub fn picker_field_split(inner: CellRect, input_h: u16) -> (CellRect, CellRect) {
    let field_h = input_h.min(inner.height.saturating_sub(1));
    let fields = CellRect {
        height: field_h,
        ..inner
    };
    let content = CellRect {
        y: inner.y.saturating_add(field_h),
        height: inner.height.saturating_sub(field_h),
        ..inner
    };
    (fields, content)
}

/// Two-column percentage split: the first segment rounds half-up (the
/// toolkit solver's behavior, pinned by test), the second takes the rest.
fn percentage_pair(width: u16, first_pct: u16) -> (u16, u16) {
    let first = u16::try_from(
        u32::from(width)
            .saturating_mul(u32::from(first_pct))
            .saturating_add(50)
            .div_euclid(100),
    )
    .unwrap_or(u16::MAX);
    (first, width.saturating_sub(first))
}

/// The results list and preview panes without admitted result metadata.
/// Transient pickers retain their fixed split; workspace preparation uses
/// `prepare_picker` to supply its bounded catalog measurement.
/// `None` when the card is too short to show results at all — the active
/// field owns the card and the results viewport must not move.
pub fn picker_split(
    area: CellRect,
    kind: strop_picker::Kind,
    replace_visible: bool,
) -> Option<(CellRect, Option<CellRect>)> {
    picker_split_inner(area, kind, replace_visible, None)
}

/// Labels are already-admitted picker metadata. Both bounds keep layout work
/// independent of project size and pathological individual records.
const PICKER_MEASURE_ITEMS: usize = 256;
const PICKER_MEASURE_GRAPHEMES: usize = 512;
const PICKER_MIN_LIST_WIDTH: u16 = 28;
const PICKER_MIN_PREVIEW_WIDTH: u16 = 24;
const PICKER_WIDTH_QUANTUM: u16 = 4;
/// Added before the division so that it rounds up.
const PICKER_WIDTH_QUANTUM_ROUND: u16 = 3;
/// The narrowest content that fits a useful list and a useful preview.
const PICKER_MIN_TOTAL_WIDTH: u16 = 52;

fn automatic_preview_kind(kind: strop_picker::Kind) -> bool {
    matches!(
        kind,
        strop_picker::Kind::Files
            | strop_picker::Kind::Search
            | strop_picker::Kind::Symbols
            | strop_picker::Kind::WorkspaceSymbols
    )
}

fn printable_width(text: &str) -> usize {
    text.graphemes(true)
        .take(PICKER_MEASURE_GRAPHEMES)
        .map(|grapheme| UnicodeWidthStr::width(strop_core::layout::printable_grapheme(grapheme)))
        .sum()
}

fn measure_picker(picker: &strop_picker::Picker) -> u16 {
    // Marker + scrollbar + one breathing cell. Symbols additionally reserve
    // the existing nine-cell kind chip; pinned status rows use that same row
    // composer, so they need no special layout path.
    let decoration = if matches!(
        picker.kind,
        strop_picker::Kind::Symbols | strop_picker::Kind::WorkspaceSymbols
    ) {
        12
    } else {
        3
    };
    picker
        .items
        .iter()
        .take(PICKER_MEASURE_ITEMS)
        .map(|item| {
            u16::try_from(
                printable_width(&item.text)
                    .saturating_add(decoration)
                    .min(usize::from(u16::MAX)),
            )
            .unwrap_or(u16::MAX)
        })
        .max()
        .unwrap_or(0)
}

fn workspace_column_pair(width: u16, kind: strop_picker::Kind, measured: u16) -> (u16, u16) {
    let list_pct = if kind == strop_picker::Kind::Search {
        60
    } else {
        55
    };
    // Never take width away from the historical long-path budget. The
    // content-aware part only returns unused list cells to the preview.
    let (default_list, _) = percentage_pair(width, list_pct);
    let max_list = default_list.min(width.saturating_sub(PICKER_MIN_PREVIEW_WIDTH));
    let min_list = PICKER_MIN_LIST_WIDTH.min(max_list);
    let desired = measured.clamp(min_list, max_list);
    let rounded = desired
        .saturating_add(PICKER_WIDTH_QUANTUM_ROUND)
        .div_euclid(PICKER_WIDTH_QUANTUM)
        .saturating_mul(PICKER_WIDTH_QUANTUM);
    let list = rounded.clamp(min_list, max_list);
    (list, width.saturating_sub(list))
}

fn picker_split_inner(
    area: CellRect,
    kind: strop_picker::Kind,
    replace_visible: bool,
    measured: Option<u16>,
) -> Option<(CellRect, Option<CellRect>)> {
    let card = picker_card(area, kind);
    let inner = picker_inner(card);
    let input_h = picker_input_height(kind, replace_visible);
    if inner.height < input_h.saturating_add(1) {
        return None;
    }
    let (_, content) = picker_field_split(inner, input_h);
    let remote_picker = matches!(
        kind,
        strop_picker::Kind::RemoteHosts | strop_picker::Kind::RemoteAddress
    );
    if remote_picker {
        return Some((content, None));
    }
    if card.width < 64 && content.height >= 12 {
        // Narrow terminals stack a short preview below the list: the
        // historical `[Min(8), Length(8)]` solver split — the list keeps
        // at least 8 rows, the preview takes the bottom 8 when they fit.
        let preview_h = content.height.saturating_sub(8).min(8);
        let list_h = content.height.saturating_sub(preview_h);
        let list = CellRect {
            height: list_h,
            ..content
        };
        let preview = CellRect {
            y: content.y.saturating_add(list_h),
            height: content.height.saturating_sub(list_h),
            ..content
        };
        return Some((list, Some(preview)));
    }
    if card.width < 64 {
        return Some((content, None));
    }
    if measured.is_some() && content.width < PICKER_MIN_TOTAL_WIDTH {
        // A source pane narrower than a useful code window is deliberately
        // omitted rather than painted as a few broken columns.
        return Some((content, None));
    }
    let (list_w, preview_w) = match measured {
        Some(measured) => workspace_column_pair(content.width, kind, measured),
        None => {
            let list_pct = if kind == strop_picker::Kind::Search {
                60
            } else {
                55
            };
            percentage_pair(content.width, list_pct)
        }
    };
    let list = CellRect {
        width: list_w,
        ..content
    };
    let preview = CellRect {
        x: content.x.saturating_add(list_w),
        width: preview_w,
        ..content
    };
    Some((list, Some(preview)))
}

/// Rows per logical result row for the open kind.
pub fn picker_rows_per_result(kind: strop_picker::Kind, replace_visible: bool) -> usize {
    if kind == strop_picker::Kind::Search {
        if replace_visible {
            3
        } else {
            2
        }
    } else {
        1
    }
}

// --- gutter geometry (moved from the renderer; one composition for
// preparation clamps and paint, 0011 §3/§4) ---

/// What a buffer's left gutter is (0100 §3.5). Chosen per surface, as
/// data, in this one place: the caret's inset and the paint both read it,
/// so they cannot disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gutter {
    /// File buffers: sign + the buffer's line numbers + the number gap.
    Lines,
    /// A collection: sign + the *source file's* line numbers + the gap.
    Source,
    /// A diff: sign + old number + 1 + new number + the number gap.
    Pair,
    /// Status, log, file history, commit files: sign + 1, no numbers —
    /// the rows are entries, not lines.
    List,
}

/// The list gutter's cells: the sign column and one space.
pub const LIST_GUTTER: usize = 2;

/// Blank cells between the last number column and the text (0105): two
/// cells read as a column gap where one reads as a word space.
pub const NUMBER_GAP: usize = 2;

/// Sign + `digits` + the number gap, with at least three digits.
pub fn number_gutter(largest: usize) -> usize {
    let digits = usize::try_from(largest.max(1).ilog10())
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    digits.max(3).saturating_add(1).saturating_add(NUMBER_GAP)
}

/// Like an editor buffer, a trailing newline terminates the last source
/// line; it is not an extra numbered line in a read-only preview.
pub fn preview_source_lines(rope: &ropey::Rope) -> usize {
    rope.len_lines()
        .saturating_sub(usize::from(
            rope.len_bytes() > 0
                && rope
                    .get_byte(rope.len_bytes().saturating_sub(1))
                    .is_some_and(|byte| byte == b'\n'),
        ))
        .max(1)
}

/// The visible source window of a picker preview: focus line biased a
/// third down, clamped to the source.
pub fn preview_window(
    rope: &ropey::Rope,
    focus: Option<usize>,
    visible: usize,
) -> std::ops::Range<usize> {
    let first = focus
        .map_or(0, |line| {
            line.saturating_sub(1).saturating_sub(visible.div_euclid(3))
        })
        .min(preview_source_lines(rope).saturating_sub(1));
    first
        ..first
            .saturating_add(visible)
            .min(preview_source_lines(rope))
}

/// The visible source window of a picker preview the user scrolled `shift`
/// lines (negative up) from where [`preview_window`] puts it; it stays on
/// the source.
pub fn preview_window_shifted(
    rope: &ropey::Rope,
    focus: Option<usize>,
    visible: usize,
    shift: isize,
) -> std::ops::Range<usize> {
    let lines = preview_source_lines(rope);
    let first = preview_window(rope, focus, visible)
        .start
        .saturating_add_signed(shift)
        .min(lines.saturating_sub(1));
    first..first.saturating_add(visible).min(lines)
}

/// Rows the theme picker's detail card takes from the list's bottom, when
/// the list is tall and wide enough to give them up.
pub const THEME_DETAIL_ROWS: u16 = 3;

/// Whether a theme picker's results area of `width` by `height` cells gives
/// rows to the detail card.
pub fn has_theme_detail(width: u16, height: u16) -> bool {
    height >= 6 && width >= 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_picker::Kind;

    fn area(width: u16, height: u16) -> CellRect {
        CellRect::new(0, 0, width, height)
    }

    #[test]
    fn a_scrolled_preview_window_moves_by_the_shift_and_stays_on_the_source() {
        let rope = ropey::Rope::from_str(&"line\n".repeat(30));
        let home = preview_window(&rope, Some(10), 8);
        assert_eq!(preview_window_shifted(&rope, Some(10), 8, 0), home);
        let down = preview_window_shifted(&rope, Some(10), 8, 3);
        assert_eq!((down.start, down.end), (home.start + 3, home.end + 3));
        let up = preview_window_shifted(&rope, Some(10), 8, -100);
        assert_eq!(up.start, 0);
        let past = preview_window_shifted(&rope, Some(10), 8, 100);
        assert_eq!((past.start, past.end), (29, 30));
    }

    #[test]
    fn workspace_card_has_margin_from_one_hundred_columns() {
        assert_eq!(
            picker_card(area(100, 30), Kind::Files),
            CellRect::new(2, 0, 96, 29)
        );
        assert_eq!(
            picker_card(area(99, 30), Kind::Files),
            CellRect::new(0, 0, 99, 29)
        );
    }

    #[test]
    fn floating_card_is_centred() {
        let card = picker_card(area(100, 40), Kind::RemoteHosts);
        assert_eq!((card.width, card.height), (84, 28));
        assert_eq!((card.x, card.y), (8, 6));
    }

    #[test]
    fn split_gives_the_preview_the_rest_of_the_card() {
        let (list, preview) = picker_split(area(120, 40), Kind::Search, false).unwrap();
        let preview = preview.unwrap();
        assert_eq!(
            list.width.saturating_add(preview.width),
            list.width + preview.width
        );
        assert_eq!(preview.x, list.x + list.width);
    }

    #[test]
    fn number_gutter_grows_past_three_digits() {
        assert_eq!(number_gutter(1), 1 + 3 + NUMBER_GAP);
        assert_eq!(number_gutter(1000), 1 + 4 + NUMBER_GAP);
    }

    #[test]
    fn preview_window_ignores_the_trailing_newline() {
        let rope = ropey::Rope::from_str("a\nb\nc\n");
        assert_eq!(preview_source_lines(&rope), 3);
        assert_eq!(preview_window(&rope, Some(3), 10), 0..3);
    }
}
