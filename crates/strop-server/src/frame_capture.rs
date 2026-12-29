//! The server's frame step (SESS "A frame", TAPE-11, #1173): record
//! `Action::Viewport` before `prepare_view` (which emits a semantic
//! witness check with zero painted cells), then paint with `strop-view`.
//! One function does it for the terminal, `--ui-stdio` and headless, so
//! presentation code never sits between viewport preparation and painting.
use crate::editor::Editor;
use ratatui::backend::Backend;
use ratatui::CompletedFrame;
use ratatui::{Frame, Terminal};
use serde_json::json;
use std::hash::{Hash, Hasher};
use std::io;
use std::time::Instant;
use strop_bridge::{cell, CellSpan, Run, StyleEntry};
use strop_host::trace::{enabled, record, EventKind};

/// Paint one frame onto `terminal` with `draw` and hand back the cells and
/// whatever `draw` returned. An error of the frame step is an error of
/// the call.
pub fn paint<B: Backend, T>(
    terminal: &mut Terminal<B>,
    draw: impl FnOnce(&mut Frame) -> io::Result<T>,
) -> io::Result<(CompletedFrame<'_>, T)> {
    let mut outcome = None;
    let completed = terminal.draw(|frame| outcome = Some(draw(frame)))?;
    match outcome {
        Some(Ok(value)) => Ok((completed, value)),
        Some(Err(error)) => Err(error),
        None => Err(io::Error::other("the terminal did not run the frame step")),
    }
}

/// Build Protocol 3 styled-span rows directly from a painted `ratatui::buffer::Buffer`.
///
/// Adjacent spaces with identical style collapse into a blank RLE span (`text.is_empty()`),
/// except short interior runs (`<= 12` spaces) sandwiched inside an active text span of the
/// same style. Wide glyphs occupy `w >= 2` columns directly in `cell_width` so covered
/// trailing cells inherit the glyph's `StyleEntry` without synthetic continuation cells
/// (`BRIDGE-14`). Multi-scalar grapheme clusters stay in their own span so
/// `Frame::cap_symbols` can cap clusters without splitting merged text runs.
pub(crate) fn frame_spans(
    grid: &ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
) -> Vec<Vec<CellSpan>> {
    (area.y..area.bottom())
        .map(|y| encode_row_spans(grid, area, y))
        .collect()
}

fn cell_style(cell: &ratatui::buffer::Cell) -> StyleEntry {
    StyleEntry {
        fg: wire_color(cell.fg).encode(),
        bg: wire_color(cell.bg).encode(),
        underline: wire_color(cell.underline_color).encode(),
        modifiers: wire_style(cell.modifier).encode(),
    }
}

fn encode_row_spans(
    grid: &ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
    y: u16,
) -> Vec<CellSpan> {
    let mut spans: Vec<CellSpan> = Vec::new();
    let mut prev_mergeable = false;
    let mut x = area.x;
    while x < area.right() {
        let cell = &grid[(x, y)];
        let style = cell_style(cell);
        let sym = cell.symbol();
        if sym == " " || sym.is_empty() {
            let mut end = x + 1;
            while end < area.right() {
                let next = &grid[(end, y)];
                let next_sym = next.symbol();
                if (next_sym == " " || next_sym.is_empty()) && cell_style(next) == style {
                    end += 1;
                } else {
                    break;
                }
            }
            let count = end - x;
            let sandwiched_same_style = end < area.right() && {
                let after = &grid[(end, y)];
                let after_sym = after.symbol();
                cell_style(after) == style && after_sym.chars().count() == 1 && after_sym != " "
            };
            if prev_mergeable && count <= 12 && sandwiched_same_style {
                if let Some(prev) = spans.last_mut() {
                    if prev.style == style
                        && prev.text.len().saturating_add(usize::from(count))
                            <= usize::from(u16::MAX)
                    {
                        for _ in 0..count {
                            prev.text.push(' ');
                        }
                        prev.cell_width = prev.cell_width.saturating_add(count);
                        x = end;
                        continue;
                    }
                }
            }
            spans.push(CellSpan {
                style,
                cell_width: count,
                text: String::new(),
            });
            prev_mergeable = false;
            x = end;
            continue;
        }
        let max_w = usize::from(area.right() - x);
        let w = ratatui::text::Span::raw(sym).width().clamp(1, max_w) as u16;
        let single_scalar = sym.chars().count() == 1;
        if single_scalar && prev_mergeable {
            if let Some(prev) = spans.last_mut() {
                if prev.style == style
                    && prev.text.len().saturating_add(sym.len()) <= usize::from(u16::MAX)
                {
                    prev.text.push_str(sym);
                    prev.cell_width = prev.cell_width.saturating_add(w);
                    x += w;
                    continue;
                }
            }
        }
        let mut text = sym.to_owned();
        if text.len() > usize::from(u16::MAX) {
            let mut end = usize::from(u16::MAX);
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        spans.push(CellSpan {
            style,
            cell_width: w,
            text,
        });
        prev_mergeable = single_scalar;
        x += w;
    }
    spans
}

/// Row runs retain every cell property without repeating the blank viewport.
pub(crate) fn frame_observation(
    grid: &ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
) -> Vec<Vec<Run>> {
    (area.y..area.bottom())
        .map(|y| {
            let mut runs = Vec::new();
            let mut x = area.x;
            while x < area.right() {
                let cell = &grid[(x, y)];
                let mut end = x + 1;
                while end < area.right() && grid[(end, y)] == *cell {
                    end += 1;
                }
                runs.push(Run(
                    end - x,
                    cell.symbol().to_owned(),
                    wire_color(cell.fg).encode(),
                    wire_color(cell.bg).encode(),
                    wire_color(cell.underline_color).encode(),
                    wire_style(cell.modifier).encode(),
                    cell.skip,
                ));
                x = end;
            }
            runs
        })
        .collect()
}

/// A cell a wide glyph covers, as a window needs it (#437). The terminal's buffer holds the
/// covered cell with the pane's base style, and a terminal never paints it; a window paints
/// every cell, so the glyph's right half would show the base background instead of the
/// selection or the cursor line. The bridge's cells give each covered cell its glyph's colours
/// and attributes. The symbol stays a blank (protocol 2 marks it, D-036), and the tape's
/// observation (`frame_observation`) is not touched.
pub fn extend_covered_cells(rows: &mut [Vec<Run>]) {
    let wide = |symbol: &str| ratatui::text::Span::raw(symbol).width() >= 2;
    for row in rows {
        if !row.iter().any(|run| wide(&run.1)) {
            continue;
        }
        let mut out: Vec<Run> = Vec::with_capacity(row.len() + 2);
        // The cells still covered, and the glyph's colours and attributes.
        let mut covered = 0usize;
        let mut lead = (0, 0, 0, 0);
        for Run(count, symbol, fg, bg, underline, modifiers, skip) in std::mem::take(row) {
            let mut count = usize::from(count);
            if covered > 0 {
                let take = covered.min(count);
                covered -= take;
                count -= take;
                out.push(Run(
                    take as u16,
                    symbol.clone(),
                    lead.0,
                    lead.1,
                    lead.2,
                    lead.3,
                    skip,
                ));
            }
            if count == 0 {
                continue;
            }
            if count == 1 && wide(&symbol) {
                covered = ratatui::text::Span::raw(&symbol).width() - 1;
                lead = (fg, bg, underline, modifiers);
            }
            out.push(Run(
                count as u16,
                symbol,
                fg,
                bg,
                underline,
                modifiers,
                skip,
            ));
        }
        out.dedup_by(|b, a| {
            let same =
                a.1 == b.1 && a.2 == b.2 && a.3 == b.3 && a.4 == b.4 && a.5 == b.5 && a.6 == b.6;
            if same {
                a.0 += b.0;
            }
            same
        });
        *row = out;
    }
}

fn wire_color(color: ratatui::style::Color) -> cell::Color {
    use ratatui::style::Color;
    match color {
        Color::Reset => cell::Color::Default,
        Color::Black => cell::Color::Named(1),
        Color::Red => cell::Color::Named(2),
        Color::Green => cell::Color::Named(3),
        Color::Yellow => cell::Color::Named(4),
        Color::Blue => cell::Color::Named(5),
        Color::Magenta => cell::Color::Named(6),
        Color::Cyan => cell::Color::Named(7),
        Color::Gray => cell::Color::Named(8),
        Color::DarkGray => cell::Color::Named(9),
        Color::LightRed => cell::Color::Named(10),
        Color::LightGreen => cell::Color::Named(11),
        Color::LightYellow => cell::Color::Named(12),
        Color::LightBlue => cell::Color::Named(13),
        Color::LightMagenta => cell::Color::Named(14),
        Color::LightCyan => cell::Color::Named(15),
        Color::White => cell::Color::Named(16),
        Color::Indexed(index) => cell::Color::Indexed(index),
        Color::Rgb(r, g, b) => cell::Color::Rgb(r, g, b),
    }
}

fn wire_style(modifiers: ratatui::style::Modifier) -> cell::Style {
    use ratatui::style::Modifier;
    cell::Style {
        bold: modifiers.contains(Modifier::BOLD),
        dim: modifiers.contains(Modifier::DIM),
        italic: modifiers.contains(Modifier::ITALIC),
        underline: if modifiers.contains(Modifier::UNDERLINED) {
            cell::Underline::Single
        } else {
            cell::Underline::None
        },
        slow_blink: modifiers.contains(Modifier::SLOW_BLINK),
        rapid_blink: modifiers.contains(Modifier::RAPID_BLINK),
        reverse: modifiers.contains(Modifier::REVERSED),
        hidden: modifiers.contains(Modifier::HIDDEN),
        crossed_out: modifiers.contains(Modifier::CROSSED_OUT),
    }
}

/// The frame step (AR01, #1173): when `live` asks and the tape is live,
/// record `Action::Viewport` and run `prepare_view` + semantic check before
/// painting through the readonly query. Painted cells are never recorded in
/// the tape. Returns where the caret goes; a tape failure is an error.
#[cfg(test)]
pub(crate) fn observe_frame(
    editor: &mut Editor,
    painter: &mut strop_view::Painter,
    frame: &mut Frame,
    live: bool,
) -> io::Result<Option<(u16, u16)>> {
    observe_frame_facts(editor, painter, frame, live, &mut FrameFacts::default())
}

/// What a window needs of the frame beyond its cells, read from the one
/// `View` the frame was painted from (#502, #533).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FrameFacts {
    /// The window should route keys to a text field.
    pub text_input: bool,
    /// The driven pane's document and revision.
    pub active: Option<strop_engine::view::ActivePane>,
}

/// [`observe_frame`], leaving the frame's facts in `facts`.
pub(crate) fn observe_frame_facts(
    editor: &mut Editor,
    painter: &mut strop_view::Painter,
    frame: &mut Frame,
    live: bool,
    facts: &mut FrameFacts,
) -> io::Result<Option<(u16, u16)>> {
    let started = enabled().then(Instant::now);
    let area = frame.area();
    if live && !editor.tape().is_replay() {
        // Preparation can admit hunk/preview work: Action::Viewport runs
        // prepare_view and records the semantic witness check (no cells).
        let action = crate::editor::trace::drive::Action::Viewport {
            columns: area.width,
            rows: area.height,
        };
        editor.recorded_action(action, editor.tape().sample_tick())?;
    } else {
        // The frame's one `View`: prepared for this geometry, built once, painted.
        editor.prepare_view(strop_engine::view::ViewGeometry {
            columns: area.width,
            rows: area.height,
        });
    }
    let cursor = {
        let view = strop_engine::editor::paint_view::view(editor);
        *facts = FrameFacts {
            text_input: view.focus.text_input,
            active: view.focus.active,
        };
        strop_view::paint(&view, painter, frame)
    };
    let grid = frame.buffer_mut();
    if let Some(started) = started {
        let cell_hash = {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            for cell in &grid.content {
                cell.symbol().hash(&mut hash);
                cell.fg.hash(&mut hash);
                cell.bg.hash(&mut hash);
                wire_style(cell.modifier).encode().hash(&mut hash);
                cell.skip.hash(&mut hash);
            }
            Some(format!("{:016x}", hash.finish()))
        };
        record(
            EventKind::Render,
            &json!({
                "duration_us":strop_host::trace::elapsed_micros(started),"columns":area.width,"rows":area.height,
                "cursor":cursor.map(|(column,row)|json!({"column":column,"row":row})),
                "cell_hash":cell_hash,"active_pane":editor.active_pane(),
            }),
        );
    }
    Ok(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::test_support::remote::io_editor;
    use crate::editor::trace::seed::Seed;
    use ratatui::backend::TestBackend;
    use strop_core::trace::replay::Node;

    fn recorded_frame() -> Vec<Node> {
        let mut editor = io_editor("hello\n");
        editor
            .tape()
            .seed(&Seed::capture(&editor).unwrap())
            .unwrap();
        let mut painter = strop_view::Painter::new();
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
        paint(&mut terminal, |frame| {
            observe_frame(&mut editor, &mut painter, frame, true)
        })
        .unwrap();
        editor.tape().finish().unwrap();
        editor.tape().fixture_nodes()
    }

    /// The facts the bridge sends come from the frame's own `View`: after a
    /// frame the editor's later state cannot change them, and they match the
    /// `View` built for that frame.
    #[test]
    fn the_bridge_facts_are_the_views_not_the_editors() {
        let mut editor = io_editor("hello\n");
        let mut painter = strop_view::Painter::new();
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
        let mut facts = FrameFacts::default();
        paint(&mut terminal, |frame| {
            observe_frame_facts(&mut editor, &mut painter, frame, false, &mut facts)
        })
        .unwrap();
        let view = strop_engine::editor::paint_view::view(&editor);
        assert_eq!(facts.text_input, view.focus.text_input);
        assert_eq!(facts.active, view.focus.active);
        assert!(!facts.text_input, "normal mode takes commands");
        assert!(facts.active.is_some());
        drop(view);
        // entering insert changes the editor, not the frame already drawn
        editor.feed_text("i");
        assert!(!facts.text_input);
        paint(&mut terminal, |frame| {
            observe_frame_facts(&mut editor, &mut painter, frame, false, &mut facts)
        })
        .unwrap();
        assert!(facts.text_input, "insert mode takes text");
    }

    /// TAPE-11 (#1173): the frame step records `Action::Viewport` before
    /// `prepare_view` and emits a semantic witness check with zero painted cells.
    #[test]
    fn a_painted_frame_is_recorded_before_and_checked_after() {
        let nodes = recorded_frame();
        let action = nodes
            .iter()
            .position(
                |node| matches!(node, Node::Action { value, .. } if value.get("Viewport").is_some()),
            )
            .expect("the viewport action is recorded");
        let check = nodes
            .iter()
            .position(
                |node| matches!(node, Node::Check { value } if value.get("documents").is_some()),
            )
            .expect("the semantic witness is checked");
        assert!(action < check, "action {action}, check {check}");
        assert!(
            nodes
                .iter()
                .all(|node| !matches!(node, Node::Check { value } if value.get("cells").is_some())),
            "painted cells must not enter the replay tape"
        );
    }

    #[test]
    fn a_recorded_frame_replays_and_diverged_semantic_check_does_not() {
        let nodes = recorded_frame();
        crate::replay::replay_nodes(nodes.clone()).unwrap();
        let mut changed = nodes;
        for node in &mut changed {
            if let Node::Check { value } = node {
                if let Some(mode) = value.get_mut("mode") {
                    *mode = serde_json::json!("TAMPERED");
                }
            }
        }
        assert!(crate::replay::replay_nodes(changed).is_err());
    }

    fn run(count: u16, symbol: &str, bg: u32) -> Run {
        Run(count, symbol.into(), 1, bg, 0, 0, false)
    }

    /// #437: the cell a wide glyph covers takes the glyph's colours; nothing else moves.
    #[test]
    fn a_covered_cell_takes_its_glyphs_colours() {
        let mut rows = vec![
            vec![
                run(1, "\u{4e16}", 7),
                run(1, " ", 0),
                run(2, "a", 0),
                run(1, "\u{1F600}", 7),
                run(3, " ", 0),
            ],
            vec![run(4, "ab", 0)],
        ];
        extend_covered_cells(&mut rows);
        assert_eq!(
            rows[0],
            [
                run(1, "\u{4e16}", 7),
                run(1, " ", 7),
                run(2, "a", 0),
                run(1, "\u{1F600}", 7),
                run(1, " ", 7),
                run(2, " ", 0)
            ]
        );
        assert_eq!(
            rows[1],
            [run(4, "ab", 0)],
            "a row without a wide glyph is untouched"
        );
    }

    /// A glyph at the end of a row has nothing to cover; a covered cell that already has the
    /// glyph's colours joins the run it is already part of.
    #[test]
    fn covered_cells_at_the_edges_and_runs_that_already_match() {
        let mut rows = vec![
            vec![run(3, " ", 7), run(1, "\u{4e16}", 7)],
            vec![run(1, "\u{4e16}", 7), run(1, " ", 7)],
        ];
        extend_covered_cells(&mut rows);
        assert_eq!(rows[0], [run(3, " ", 7), run(1, "\u{4e16}", 7)]);
        assert_eq!(rows[1], [run(1, "\u{4e16}", 7), run(1, " ", 7)]);
    }

    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::{Color, Modifier, Style};

    #[test]
    fn all_host_attributes_and_ansi_names_map_to_their_wire_meaning() {
        let mut known = Modifier::empty();
        for (modifier, code) in [
            (Modifier::BOLD, 1),
            (Modifier::DIM, 2),
            (Modifier::ITALIC, 4),
            (Modifier::UNDERLINED, 8),
            (Modifier::SLOW_BLINK, 16),
            (Modifier::RAPID_BLINK, 32),
            (Modifier::REVERSED, 64),
            (Modifier::HIDDEN, 128),
            (Modifier::CROSSED_OUT, 256),
        ] {
            assert_eq!(wire_style(modifier).encode(), code);
            known |= modifier;
        }
        assert_eq!(known, Modifier::all(), "map any new modifier explicitly");
        assert_eq!(wire_style(known).encode(), 511);
        let names = [
            Color::Black,
            Color::Red,
            Color::Green,
            Color::Yellow,
            Color::Blue,
            Color::Magenta,
            Color::Cyan,
            Color::Gray,
            Color::DarkGray,
            Color::LightRed,
            Color::LightGreen,
            Color::LightYellow,
            Color::LightBlue,
            Color::LightMagenta,
            Color::LightCyan,
            Color::White,
        ];
        for (code, name) in (1..=16).zip(names) {
            assert_eq!(wire_color(name).encode(), code);
        }
    }

    /// TAPE-6: the observation of a fixed grid is these bytes. A change here is a change to
    /// every recorded frame check, so it comes with a semantic version bump and new goldens
    /// (docs/specs/tape.md, "The version rule").
    #[test]
    fn the_observation_of_a_fixed_grid_is_pinned_byte_for_byte() {
        let area = Rect::new(0, 0, 8, 3);
        let mut grid = Buffer::empty(area);
        grid.set_string(
            0,
            0,
            "ab",
            Style::default().fg(Color::Red).bg(Color::Indexed(7)),
        );
        grid.set_string(
            2,
            0,
            "cd",
            Style::default()
                .fg(Color::Rgb(1, 2, 3))
                .underline_color(Color::LightCyan)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        );
        grid.set_string(
            0,
            1,
            "界e\u{301}",
            Style::default().add_modifier(Modifier::ITALIC),
        );
        grid[(7, 1)].set_skip(true);
        let observed = serde_json::to_string(&frame_observation(&grid, area)).unwrap();
        assert_eq!(
            observed,
            "[[[1,\"a\",2,263,0,0,false],[1,\"b\",2,263,0,0,false],[1,\"c\",16843267,0,15,9,false],[1,\"d\",16843267,0,15,9,false],[4,\" \",0,0,0,0,false]],[[1,\"界\",0,0,0,4,false],[1,\" \",0,0,0,0,false],[1,\"e\u{301}\",0,0,0,4,false],[4,\" \",0,0,0,0,false],[1,\" \",0,0,0,0,true]],[[8,\" \",0,0,0,0,false]]]"
        );
    }
}
