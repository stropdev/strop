//! Which-key overlay (0003 §3, 0088 §2; pending-key cards RFC §2): a
//! card for every pending state whose next key is one of a known set —
//! a trie prefix, an operator, an object prefix, a pair, a register. The
//! rows come from `Editor::pending_card`, which reads the tables that
//! dispatch; this file only lays them out. Digit ranges collapse (`1-9`)
//! and the rows flow into as many columns as fit, in section order.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_paint::{Card as PendingCard, CardRow};

use super::card::{card_width, keycap, Card};
use super::style::Tokens;
use strop_paint::clip::{clip_end, width};

/// Ten rows or more take at least two columns.
const TWO_COLUMNS_AT: usize = 10;
const DESC_CAP: usize = 48;
/// A card too wide for its columns shortens descriptions to a label's
/// width (`keymap::LABEL_CELLS`) before it gives up a column.
const NARROW_CAP: usize = strop_paint::LABEL_CELLS;
/// Empty rows between the card and the echo row / statusline: both are
/// on the surface plane and would read as one block if they touched.
const MARGIN: u16 = 1;
/// Cells between two columns.
const COLUMN_GAP: usize = 3;

pub(crate) fn render_which_key(
    card: Option<&PendingCard>,
    echo: Option<&strop_paint::EchoView>,
    t: &Tokens,
    frame: &mut Frame,
) {
    let Some(card) = card else {
        return;
    };
    let rows = rows(&card.rows);
    let echo_rows = super::echo::rows(echo, t, frame.area().width);
    render_rows(frame, t, &card.title, &rows, echo_rows);
}

struct Row {
    key: String,
    live: bool,
    desc: String,
}

/// Rows with digit ranges collapsed: consecutive single digits with one
/// label become one `1-9` row.
fn rows(card: &[CardRow]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::with_capacity(card.len());
    let mut range: Option<(char, char, usize)> = None; // (first, last, row index)
    for row in card {
        let single = row
            .key
            .chars()
            .next()
            .filter(|ch| row.key.chars().count() == 1 && ch.is_ascii_digit());
        if let (Some(ch), Some((first, last, at))) = (single, range) {
            if u32::from(ch) == u32::from(last).saturating_add(1)
                && rows.get(at).is_some_and(|prior| prior.desc == row.label)
            {
                range = Some((first, ch, at));
                if let Some(prior) = rows.get_mut(at) {
                    prior.key = format!("{first}-{ch}");
                }
                continue;
            }
        }
        range = single.map(|ch| (ch, ch, rows.len()));
        rows.push(Row {
            key: row.key.clone(),
            live: row.live,
            desc: row.label.clone(),
        });
    }
    rows
}

/// A column's natural width: keycap(key + 2) + gap(1) + description.
fn column_width(rows: &[Row], cap: usize) -> (usize, usize) {
    let key_w = rows.iter().map(|row| width(&row.key)).max().unwrap_or(1);
    let desc_w = rows
        .iter()
        .map(|row| width(&row.desc).saturating_add(if row.live { 0 } else { 7 }))
        .max()
        .unwrap_or(1)
        .min(cap);
    (key_w, key_w.saturating_add(3).saturating_add(desc_w))
}

fn render_rows(frame: &mut Frame, t: &Tokens, title: &str, rows: &[Row], echo_rows: u16) {
    let area = frame.area();
    if area.width < 12 || area.height < 6 || rows.is_empty() {
        // nothing legible fits; a hard-clipped card would lie (0068 C1)
        return;
    }
    // title and footer (2) + the statusline + the empty row that parts the card
    // from it (0098 §3.4) + echo rows
    let reserved = 3u16.saturating_add(MARGIN).saturating_add(echo_rows);
    let body_budget = usize::from(area.height.saturating_sub(reserved)).max(1);
    let split = |columns: usize| -> Vec<&[Row]> {
        let per_column = rows.len().div_ceil(columns);
        (0..columns)
            .map(|column| {
                let start = column.saturating_mul(per_column).min(rows.len());
                let end = column
                    .saturating_add(1)
                    .saturating_mul(per_column)
                    .min(rows.len());
                rows.get(start..end).unwrap_or_default()
            })
            .collect()
    };
    let fits_at = |columns: usize, cap: usize| {
        let wanted = split(columns)
            .iter()
            .map(|slice| column_width(slice, cap).1)
            .sum::<usize>()
            .saturating_add(4)
            .saturating_add(columns.saturating_sub(1).saturating_mul(COLUMN_GAP));
        wanted <= usize::from(area.width)
    };
    let fits = |columns: usize| fits_at(columns, DESC_CAP) || fits_at(columns, NARROW_CAP);
    // as many columns as the rows need to fit the height, while they fit
    // the width; ten rows or more read better in two
    let mut columns = if rows.len() >= TWO_COLUMNS_AT && fits(2) {
        2
    } else {
        1
    };
    while rows.len().div_ceil(columns) > body_budget
        && columns < rows.len()
        && fits(columns.saturating_add(1))
    {
        columns = columns.saturating_add(1);
    }
    let per_column = rows.len().div_ceil(columns);
    let shown_per_column = if per_column > body_budget {
        body_budget.saturating_sub(1).max(1) // the footer takes a row
    } else {
        per_column
    };
    let overflow = rows
        .len()
        .saturating_sub(shown_per_column.saturating_mul(columns));
    let body_rows = shown_per_column.saturating_add(usize::from(overflow > 0));
    // each column is as wide as its own rows, not the widest overall
    let slices: Vec<&[Row]> = (0..columns)
        .map(|column| {
            let start = column.saturating_mul(shown_per_column).min(rows.len());
            let end = column
                .saturating_add(1)
                .saturating_mul(shown_per_column)
                .min(rows.len());
            rows.get(start..end).unwrap_or_default()
        })
        .collect();
    let cap = if fits_at(columns, DESC_CAP) {
        DESC_CAP
    } else {
        NARROW_CAP
    };
    let widths: Vec<(usize, usize)> = slices.iter().map(|rows| column_width(rows, cap)).collect();
    let wanted = widths
        .iter()
        .map(|(_, w)| w)
        .sum::<usize>()
        .saturating_add(4)
        .saturating_add(columns.saturating_sub(1).saturating_mul(COLUMN_GAP));
    let wanted_cells = u16::try_from(wanted).unwrap_or(u16::MAX);
    let card_w = card_width(wanted, area.width).max(wanted_cells.min(area.width.saturating_sub(2)));
    let height = u16::try_from(body_rows)
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let card = Rect {
        x: area
            .width
            .saturating_sub(card_w)
            .checked_div(2)
            .unwrap_or(0), // bottom-center
        y: area.height.saturating_sub(
            height
                .saturating_add(MARGIN)
                .saturating_add(1)
                .saturating_add(echo_rows),
        ),
        width: card_w,
        height,
    };
    let inner = Card::new(title).render(frame, card, t);
    let inner_w = usize::from(inner.width);
    let mut lines: Vec<Line> = Vec::with_capacity(body_rows);
    for index in 0..shown_per_column {
        let mut spans = Vec::new();
        let mut offset = 0usize;
        for (column, slice) in slices.iter().enumerate() {
            let Some(row) = slice.get(index) else {
                break;
            };
            let (key_w, column_w) = widths.get(column).copied().unwrap_or_default();
            if column > 0 {
                let before = column
                    .checked_sub(1)
                    .and_then(|column| widths.get(column))
                    .map_or(0, |width| width.1);
                offset = offset.saturating_add(before).saturating_add(COLUMN_GAP);
                let used: usize = spans.iter().map(|span: &Span| span.width()).sum();
                spans.push(Span::raw(" ".repeat(offset.saturating_sub(used))));
            }
            let desc_budget = column_w
                .min(inner_w.saturating_sub(offset))
                .saturating_sub(key_w.saturating_add(3));
            let padded = format!("{:>key_w$}", row.key);
            if row.live {
                spans.push(keycap(&padded, t));
            } else {
                spans.push(Span::styled(
                    format!(" {padded} "),
                    Style::default().fg(t.muted).bg(t.raised),
                ));
            }
            let desc = if row.live {
                row.desc.clone()
            } else {
                format!("{} (soon)", row.desc)
            };
            spans.push(Span::styled(
                format!(" {}", clip_end(&desc, desc_budget)),
                if row.live {
                    Style::default().fg(t.text)
                } else {
                    Style::default().fg(t.muted).add_modifier(Modifier::ITALIC)
                },
            ));
        }
        lines.push(Line::from(spans));
    }
    if overflow > 0 {
        lines.push(Line::from(Span::styled(
            // in the key column, under the keys it continues
            format!(" +{overflow} more"),
            Style::default().fg(t.muted),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use strop_core::Buffer;

    /// The card paints from a hand-built `Card`: no `Editor` is built.
    #[test]
    fn the_card_paints_from_a_value_without_an_editor() {
        use strop_paint::{Card, CardRow};
        let row = |key: &str, label: &str| CardRow {
            key: key.to_owned(),
            label: label.to_owned(),
            live: true,
        };
        let card = Card {
            title: "goto".to_owned(),
            rows: vec![row("g", "top of file"), row("e", "end of word")],
        };
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 14)).unwrap();
        terminal
            .draw(|frame| super::render_which_key(Some(&card), None, &crate::tokens(), frame))
            .unwrap();
        let text = crate::grid_text(terminal.backend().buffer(), 14);
        for part in ["goto", "top of file", "end of word"] {
            assert!(text.contains(part), "{part:?} in\n{text}");
        }
    }

    /// The `space g` card carries the git verbs from the table.
    #[test]
    fn git_card_lists_verbs() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" g");
        let frame = crate::frame_string(&mut e, 80, 24).unwrap();
        for verb in [
            "status: changed files",
            "commit (:wq commits",
            "branches: switch / create",
            "log",
            "file history",
            "blame gutter / card",
            "hunk: stage",
            "hunk: unstage",
            "hunk: discard",
            "hunk: preview",
        ] {
            assert!(frame.contains(verb), "git card missing {verb:?}");
        }
    }

    /// The `gm` card speaks plainly: `a-z` (never `<a>`), plus the live
    /// marks with their landing lines — for `'` the list is the menu.
    #[test]
    fn mark_card_lists_live_marks() {
        let mut e = Editor::new(Buffer::from_text(
            "fn main() {}\nlet x = 1;\nfn helper() {}\n",
        ));
        e.feed_text("jgma"); // mark a on line 2
        e.feed_text("jgmb"); // mark b on line 3
        e.feed_text("gggm"); // back to top, pend gm
        let frame = crate::frame_string(&mut e, 80, 24).unwrap();
        assert!(
            frame.contains("a-z"),
            "absorb label reads as a range: {frame}"
        );
        assert!(!frame.contains("<a>"), "no table token leaks: {frame}");
        assert!(frame.contains("set mark at cursor"), "{frame}");
        assert!(frame.contains(":2  let x = 1;"), "mark a row: {frame}");
        assert!(frame.contains(":3  fn helper() {}"), "mark b row: {frame}");
        e.feed(strop_core::frontend_input::Key::Esc);
        e.feed_text("'");
        let frame = crate::frame_string(&mut e, 80, 24).unwrap();
        assert!(frame.contains("jump to mark"), "{frame}");
        assert!(frame.contains(":2  let x = 1;"), "{frame}");
    }

    /// No marks: the card shows the range row alone.
    #[test]
    fn mark_card_without_marks_shows_the_range() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text("gm");
        let frame = crate::frame_string(&mut e, 80, 24).unwrap();
        assert!(frame.contains("a-z"), "{frame}");
        assert!(frame.contains("set mark at cursor"), "{frame}");
    }

    /// The Visual leader card lists Visual's own rows: the selections and
    /// git prefixes, never Normal's leader verbs.
    #[test]
    fn visual_space_card_lists_visual_rows() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text("v ");
        let frame = crate::frame_string(&mut e, 80, 24).unwrap();
        assert!(frame.contains("selections…"), "{frame}");
        assert!(frame.contains("git…"), "{frame}");
        assert!(!frame.contains("file finder"), "{frame}");
    }

    /// U9: `space w` collapses the nine pane-focus digits into one row.
    #[test]
    fn pane_card_collapses_the_digit_range() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" w");
        let frame = crate::frame_string(&mut e, 100, 24).unwrap();
        assert!(frame.contains("1-9"), "{frame}");
        for digit in 2..=9 {
            assert!(
                !frame.contains(&format!(" {digit}  pane")),
                "digit {digit} folded into the range: {frame}"
            );
        }
    }

    /// U9: the leader card at ten or more rows flows into two columns and
    /// orders its rows by keymap section — the leader verbs before git.
    #[test]
    fn leader_card_flows_into_two_columns_in_section_order() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" ");
        let frame = crate::frame_string(&mut e, 140, 40).unwrap();
        let hints = crate::keymap::children_of(" ", crate::editor::Mode::Normal).len();
        let body = frame
            .lines()
            .filter(|line| !line.trim_start_matches(['~', ' ']).is_empty())
            .count();
        assert!(
            body > 0 && body < hints,
            "two columns: {body} rows for {hints} hints\n{frame}"
        );
        let files = frame
            .lines()
            .position(|line| line.contains("file finder"))
            .unwrap();
        let git = frame
            .lines()
            .position(|line| line.contains("git…"))
            .unwrap();
        assert!(files <= git, "leader rows precede the git prefix: {frame}");
    }

    /// 0068 C1 (the user complaint): descriptions never cut mid-word
    /// against the border — full text at a comfortable width, an
    /// ellipsis at a narrow one.
    #[test]
    fn descriptions_never_clip_mid_word() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" g");
        let wide = crate::frame_string(&mut e, 100, 24).unwrap();
        assert!(
            wide.contains("commit (:wq commits, :q! aborts)"),
            "the full description fits: {wide}"
        );
        assert!(wide.contains("file history"), "{wide}");
        let narrow = crate::frame_string(&mut e, 36, 16).unwrap();
        assert!(narrow.contains('…'), "narrow card ellipsizes: {narrow}");
        // the core invariant: a description is either complete or
        // ellipsized — never a mid-word cut against the border
        for line in narrow.lines() {
            if line.contains("commit (:wq") {
                assert!(
                    line.contains(":q! aborts)") || line.contains('…'),
                    "no hard truncation: {line}"
                );
            }
        }
    }

    /// 0068 C1: more hints than rows read "+N more" — never a silent cut.
    #[test]
    fn overflow_reads_a_more_footer() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" ");
        let frame = crate::frame_string(&mut e, 60, 8).unwrap();
        assert!(frame.contains("more"), "overflow footer: {frame}");
    }

    // Measure the painted plane, not border glyphs. The last row of the
    // card is now blank and still needs a gap before the statusline.
    fn card_grid(e: &mut Editor, columns: u16, rows: u16) -> ratatui::buffer::Buffer {
        let mut term =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(columns, rows)).unwrap();
        term.draw(|frame| crate::paint_editor(e, frame)).unwrap();
        term.backend().buffer().clone()
    }

    #[test]
    fn the_card_hangs_one_row_above_the_statusline() {
        for (columns, rows) in [(80, 24), (140, 40), (60, 8), (44, 12)] {
            let mut e = Editor::new(Buffer::from_text("x\n"));
            e.feed_text(" ");
            let grid = card_grid(&mut e, columns, rows);
            let middle = columns / 2;
            let t = crate::tokens();
            assert_eq!(grid[(middle, rows - 1)].bg, t.surface);
            assert_ne!(grid[(middle, rows - 2)].bg, t.surface);
            assert_eq!(grid[(middle, rows - 3)].bg, t.surface);
            assert_eq!(grid[(middle, rows - 3)].symbol(), " ");
        }
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" ");
        e.set_message("a live message");
        let grid = card_grid(&mut e, 80, 24);
        assert!(crate::row_symbols(&grid, 22)
            .collect::<String>()
            .contains("a live message"));
        assert_ne!(grid[(40, 21)].bg, crate::tokens().surface);
        assert_eq!(grid[(40, 20)].bg, crate::tokens().surface);
    }

    /// 0098 §3.4: the overflow footer starts in the key column.
    #[test]
    fn the_overflow_footer_lines_up_with_the_keys() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" ");
        let frame = crate::frame_string(&mut e, 60, 10).unwrap();
        let lines: Vec<&str> = frame.lines().collect();
        let footer = lines.iter().position(|line| line.contains("more")).unwrap();
        let cells = |line: &str, at: usize| line[..at].chars().count();
        let plus = cells(lines[footer], lines[footer].find('+').unwrap());
        let key = lines[footer - 1]
            .char_indices()
            .find(|(_, ch)| !matches!(ch, ' ' | '~'))
            .map(|(at, _)| cells(lines[footer - 1], at))
            .unwrap();
        assert_eq!(plus, key, "{frame}");
    }

    /// 0068 C1: the card centers horizontally instead of hugging the
    /// right edge (which-key convention).
    #[test]
    fn the_card_centers_horizontally() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text(" g");
        let grid = card_grid(&mut e, 100, 24);
        let y = (0..23)
            .find(|&y| {
                crate::row_symbols(&grid, y)
                    .collect::<String>()
                    .contains("space g")
            })
            .expect("the card title row");
        let mut band = (0..100).filter(|&x| grid[(x, y)].bg == crate::tokens().surface);
        let left = usize::from(band.next().unwrap());
        let right = usize::from(band.next_back().unwrap());
        let right_margin = 100usize.saturating_sub(right + 1);
        assert!(
            left.abs_diff(right_margin) <= 2,
            "centered: left {left} vs right margin {right_margin}"
        );
    }
}
