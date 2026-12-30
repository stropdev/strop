//! Cell geometry and coordinate arithmetic for view preparation (AR01):
//! pane splits, list layout, gutter insets and preview windows —
//! pure functions over terminal cells, owned by this model crate so the
//! engine's preparation and every frontend's paint share one source. No toolkit types cross
//! this boundary; frontends convert [`CellRect`] at their edge.

use strop_picker::{Kind, Picker};

use crate::view::{CellRect, ViewGeometry};

mod under_line;
pub use under_line::under_line;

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

/// Display lines after filtering, not item count. The head counts title and
/// fields; the two rules are separate. A dock uses a single titled prompt.
#[derive(Debug, Clone, Copy)]
pub struct ListSpec {
    pub rows: usize,
    pub head_rows: u16,
    pub has_rule: bool,
    pub mode: ListMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMode {
    Docked,
    ListOnly,
    Adaptive,
    /// Diagnostics keep the full row for the message, even on wide screens.
    BelowOrDock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Below,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListLayout {
    pub docked: bool,
    pub head: CellRect,
    pub rule: Option<CellRect>,
    pub list: CellRect,
    pub preview: Option<(CellRect, Side)>,
    pub preview_rule: Option<CellRect>,
}

impl ListLayout {
    /// Pane paint can be skipped only when the list covers the whole layer.
    pub fn cleared(self, area: CellRect) -> Option<CellRect> {
        (!self.docked).then(|| above_keys(area))
    }

    /// The stacked preview has a separate titled rule. At right the title
    /// and vertical divider come out of the preview itself.
    pub fn preview_body(self) -> Option<CellRect> {
        let (area, side) = self.preview?;
        match side {
            Side::Below => Some(area),
            Side::Right => Some(CellRect {
                x: area.x.saturating_add(1),
                y: area.y.saturating_add(1),
                width: area.width.saturating_sub(1),
                height: area.height.saturating_sub(1),
            }),
        }
    }
}

/// Take up to `rows` from the top, leaving the remainder in `area`.
fn take_top(area: &mut CellRect, rows: u16) -> CellRect {
    let height = rows.min(area.height);
    let top = CellRect { height, ..*area };
    area.y = area.y.saturating_add(height);
    area.height = area.height.saturating_sub(height);
    top
}

fn docked_layout(mut area: CellRect, rows: u16) -> ListLayout {
    let height = rows.min(area.height.div_euclid(2)).saturating_add(1);
    let above = area.height.saturating_sub(height);
    take_top(&mut area, above);
    ListLayout {
        docked: true,
        head: take_top(&mut area, 1),
        rule: None,
        list: area,
        preview: None,
        preview_rule: None,
    }
}

/// A2: `area` already excludes the bottom key row.
pub fn list_layout(spec: ListSpec, frame: CellRect) -> ListLayout {
    let rows = u16::try_from(spec.rows).unwrap_or(u16::MAX);
    if spec.mode == ListMode::Docked {
        return docked_layout(frame, rows);
    }
    let mut area = frame;
    let head = take_top(&mut area, spec.head_rows);
    let rule = (spec.has_rule && area.height > 0).then(|| take_top(&mut area, 1));
    let mut layout = ListLayout {
        docked: false,
        head,
        rule,
        list: area,
        preview: None,
        preview_rule: None,
    };
    if spec.mode == ListMode::ListOnly {
        return layout;
    }
    if spec.mode == ListMode::Adaptive && area.width >= 130 {
        if area.height <= 1 {
            return layout;
        }
        let width = u32::from(area.width)
            .saturating_mul(55)
            .saturating_add(50)
            .div_euclid(100);
        let width = u16::try_from(width).unwrap_or(area.width);
        layout.list.width = width;
        area.x = area.x.saturating_add(width);
        area.width = area.width.saturating_sub(width);
        layout.preview = Some((area, Side::Right));
        return layout;
    }
    let available = area.height.saturating_sub(1);
    let cap = if spec.head_rows == 3 {
        available.div_euclid(2)
    } else {
        u16::try_from(u32::from(available).saturating_mul(45).div_euclid(100)).unwrap_or(available)
    };
    let wanted = rows.saturating_add(1);
    let height = wanted.min(cap);
    if area.width == 0 || available.saturating_sub(height) < 4 {
        if spec.mode == ListMode::BelowOrDock {
            return docked_layout(frame, rows);
        }
        if area.width > 0 {
            layout.list.height = wanted.min(area.height);
        }
    } else {
        layout.list = take_top(&mut area, height);
        layout.preview_rule = Some(take_top(&mut area, 1));
        layout.preview = Some((area, Side::Below));
    }
    layout
}

/// Picker geometry committed by view preparation. Theme detail is part of
/// the dock's content budget but never part of its reveal or hit area.
#[derive(Debug, Clone, Copy)]
pub struct PreparedPicker {
    pub layout: ListLayout,
    pub theme_detail: Option<CellRect>,
}

fn list_mode(picker: &Picker) -> ListMode {
    match picker.kind {
        Kind::Diagnostics if picker.current().is_some() => ListMode::BelowOrDock,
        Kind::RemoteHosts => ListMode::BelowOrDock,
        Kind::Files
        | Kind::Buffers
        | Kind::Search
        | Kind::Symbols
        | Kind::WorkspaceSymbols
        | Kind::Jumps
        | Kind::Locations => {
            if picker.rows.is_empty() {
                ListMode::ListOnly
            } else {
                ListMode::Adaptive
            }
        }
        Kind::Diagnostics
        | Kind::RemoteAddress
        | Kind::Actions
        | Kind::TabSize
        | Kind::Theme
        | Kind::Branches => ListMode::Docked,
    }
}

fn above_keys(area: CellRect) -> CellRect {
    CellRect {
        height: area.height.saturating_sub(1),
        ..area
    }
}

pub fn prepare_picker(picker: &Picker, geometry: ViewGeometry) -> PreparedPicker {
    let area = above_keys(geometry.into());
    let mode = list_mode(picker);
    let head_rows = if picker.inputs.replacement_visible {
        3
    } else {
        2
    };
    // V2-02 / V2-03 (#1190, #1191): Files, Buffers, and Search use a tonal
    // header (title/scope bar on surface + raised prompt well) without a wasted
    // hairline row unless a query error needs a diagnostic caret line.
    let has_rule = !(matches!(picker.kind, Kind::Files | Kind::Buffers | Kind::Search)
        && picker.error.is_none());
    let rows = if picker.kind == Kind::RemoteAddress {
        3
    } else if picker.rows.is_empty() {
        // A filtered-out list also explains how to recover.
        if picker.inputs.search.text().is_empty() {
            1
        } else {
            2
        }
    } else {
        crate::view::results::display_height(picker, usize::from(area.height))
    };
    let detail = picker.kind == Kind::Theme
        && area.width >= 32
        && area.height.div_euclid(2) >= 6
        && picker
            .current()
            .is_some_and(|item| matches!(item.payload, strop_picker::Payload::ThemeChoice(_)));
    let mut layout = list_layout(
        ListSpec {
            rows: if detail { rows.saturating_add(3) } else { rows },
            head_rows,
            has_rule,
            mode,
        },
        area,
    );
    let theme_detail = detail.then(|| {
        let mut area = layout.list;
        let height = area.height.saturating_sub(3);
        layout.list = take_top(&mut area, height);
        area
    });
    PreparedPicker {
        layout,
        theme_detail,
    }
}

/// A2 list-with-preview geometry for the undo browser (`Space u`): one
/// heading row, one rule, the revision list, and a diff preview below (or
/// beside on wide screens).
pub fn prepare_undo(rows: usize, geometry: ViewGeometry) -> ListLayout {
    let area = above_keys(geometry.into());
    list_layout(
        ListSpec {
            rows,
            head_rows: 1,
            has_rule: true,
            mode: ListMode::Adaptive,
        },
        area,
    )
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
    /// Replacement review: the list margin with per-line rails, but not
    /// actionable list entries (double-click still selects a word).
    Review,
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

#[cfg(test)]
mod tests {
    use super::*;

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

    fn workspace(rows: usize, head_rows: u16) -> ListSpec {
        ListSpec {
            rows,
            head_rows,
            has_rule: true,
            mode: ListMode::Adaptive,
        }
    }

    #[test]
    fn mock_list_heights() {
        for (name, width, height, rows, head, list, preview) in [
            ("find-1", 100, 30, 2178, 2, 11, 14),
            ("open-1", 100, 30, 7, 2, 8, 17),
            ("open-7", 80, 24, 7, 2, 8, 11),
            ("jumps-1", 100, 30, 11, 2, 11, 14),
            ("replace-1", 100, 30, 12, 3, 12, 12),
            ("replace-2", 100, 30, 12, 3, 12, 12),
            ("undo-1", 100, 30, 4, 1, 5, 21),
        ] {
            let layout = list_layout(workspace(rows, head), area(width, height - 1));
            assert_eq!(layout.head, area(width, head), "{name}");
            assert_eq!(
                layout.list,
                CellRect::new(0, head + 1, width, list),
                "{name}"
            );
            assert_eq!(
                layout.preview_rule,
                Some(CellRect::new(0, head + 1 + list, width, 1)),
                "{name}"
            );
            assert_eq!(
                layout.preview,
                Some((
                    CellRect::new(0, height - 1 - preview, width, preview),
                    Side::Below
                )),
                "{name}"
            );
        }
        let remote = list_layout(
            ListSpec {
                rows: 2,
                head_rows: 2,
                has_rule: true,
                mode: ListMode::BelowOrDock,
            },
            area(100, 29),
        );
        let ruleless = list_layout(
            ListSpec {
                rows: 2178,
                head_rows: 2,
                has_rule: false,
                mode: ListMode::Adaptive,
            },
            area(100, 29),
        );
        assert_eq!(ruleless.head, CellRect::new(0, 0, 100, 2));
        assert_eq!(ruleless.rule, None);
        assert_eq!(ruleless.list, CellRect::new(0, 2, 100, 11));
        assert_eq!(ruleless.preview_rule, Some(CellRect::new(0, 13, 100, 1)));
        assert_eq!(
            ruleless.preview,
            Some((CellRect::new(0, 14, 100, 15), Side::Below))
        );
        assert_eq!(remote.head, CellRect::new(0, 0, 100, 2));
        assert_eq!(remote.rule, Some(CellRect::new(0, 2, 100, 1)));
        assert_eq!(remote.list, CellRect::new(0, 3, 100, 3));
        assert_eq!(remote.preview_rule, Some(CellRect::new(0, 6, 100, 1)));
        assert_eq!(
            remote.preview,
            Some((CellRect::new(0, 7, 100, 22), Side::Below))
        );
    }

    #[test]
    fn preview_changes_side_at_130() {
        let spec = workspace(usize::MAX, 2);
        let stacked = list_layout(spec, area(129, 29));
        assert_eq!(
            stacked.preview,
            Some((CellRect::new(0, 15, 129, 14), Side::Below))
        );
        let wide = list_layout(spec, area(130, 29));
        assert_eq!(wide.list, CellRect::new(0, 3, 72, 26));
        assert_eq!(
            wide.preview,
            Some((CellRect::new(72, 3, 58, 26), Side::Right))
        );
        assert_eq!(wide.preview_body(), Some(CellRect::new(73, 4, 57, 25)));
        assert_eq!(wide.preview_rule, None);
    }

    #[test]
    fn reclaim_the_rule_when_four_preview_rows_would_not_fit() {
        let spec = workspace(100, 2);
        let short = list_layout(spec, area(80, 9));
        assert_eq!(short.list.height, 6);
        assert_eq!((short.preview, short.preview_rule), (None, None));
        let taller = list_layout(spec, area(80, 10));
        assert_eq!(taller.list.height, 2);
        assert_eq!(taller.preview_body().unwrap().height, 4);
        assert_eq!(list_layout(workspace(1, 2), area(80, 8)).list.height, 2);
    }

    #[test]
    fn list_parts_are_disjoint_and_contained() {
        for width in [0, 1, 48, 80, 129, 130, 140, u16::MAX - 2] {
            for height in (0..=48).chain([u16::MAX - 3]) {
                let area = CellRect::new(2, 3, width, height);
                for rows in [0, 1, 7, 12, 100, usize::MAX] {
                    for mode in [
                        ListMode::Adaptive,
                        ListMode::Docked,
                        ListMode::ListOnly,
                        ListMode::BelowOrDock,
                    ] {
                        for head_rows in [1, 2, 3] {
                            for has_rule in [false, true] {
                                let layout = list_layout(
                                    ListSpec {
                                        rows,
                                        head_rows,
                                        has_rule,
                                        mode,
                                    },
                                    area,
                                );
                                let parts = [
                                    Some(layout.head),
                                    layout.rule,
                                    Some(layout.list),
                                    layout.preview_rule,
                                    layout.preview.map(|p| p.0),
                                ];
                                for (i, part) in parts.iter().enumerate() {
                                    let Some(a) = part else { continue };
                                    assert!(a.x >= area.x && a.y >= area.y);
                                    assert!(
                                        a.x + a.width <= area.x + width
                                            && a.y + a.height <= area.y + height
                                    );
                                    for b in parts[..i].iter().flatten() {
                                        assert!(
                                            a.x + a.width <= b.x
                                                || b.x + b.width <= a.x
                                                || a.y + a.height <= b.y
                                                || b.y + b.height <= a.y,
                                            "{layout:?}"
                                        );
                                    }
                                }
                                let docked = mode == ListMode::Docked
                                    || (mode == ListMode::BelowOrDock && layout.preview.is_none());
                                assert_eq!(layout.docked, docked);
                                if docked {
                                    assert_eq!(
                                        layout.list.height,
                                        u16::try_from(rows).unwrap_or(u16::MAX).min(height / 2)
                                    );
                                    assert_eq!(layout.head.height, height.min(1));
                                    assert_eq!(layout.list.y + layout.list.height, area.y + height);
                                    assert_eq!(layout.preview, None);
                                }
                            }
                        }
                    }
                }
            }
        }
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
