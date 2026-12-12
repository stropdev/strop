//! The server's frame step (SESS "A frame", TAPE-11): record the `Frame`
//! action, paint with `strop-view`, check the canonical cells against the
//! tape. One function does it for the terminal, `--ui-stdio`, headless and
//! replay, so presentation code never sits between the record and the check.
use crate::editor::Editor;
use ratatui::backend::Backend;
use ratatui::CompletedFrame;
use ratatui::{Frame, Terminal};
use serde_json::json;
use std::hash::{Hash, Hasher};
use std::io;
use std::time::Instant;
use strop_bridge::Run;
use strop_trace_io::{enabled, record, EventKind};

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
                    color_code(cell.fg),
                    color_code(cell.bg),
                    color_code(cell.underline_color),
                    cell.modifier.bits(),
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

fn color_code(color: ratatui::style::Color) -> u32 {
    use ratatui::style::Color;
    match color {
        Color::Reset => 0,
        Color::Black => 1,
        Color::Red => 2,
        Color::Green => 3,
        Color::Yellow => 4,
        Color::Blue => 5,
        Color::Magenta => 6,
        Color::Cyan => 7,
        Color::Gray => 8,
        Color::DarkGray => 9,
        Color::LightRed => 10,
        Color::LightGreen => 11,
        Color::LightYellow => 12,
        Color::LightBlue => 13,
        Color::LightMagenta => 14,
        Color::LightCyan => 15,
        Color::White => 16,
        Color::Indexed(index) => 256 + u32::from(index),
        Color::Rgb(red, green, blue) => {
            (1 << 24) | (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue)
        }
    }
}

/// The frame step (AR01): record the frame action when `live` asks and the
/// tape is live, paint through the readonly query, and check the cells
/// against the tape. Recording order is load-bearing for native-free
/// replay: the Frame action precedes the work requests preparation admits,
/// matching replay's consumption order. Returns where the caret goes; a
/// tape failure is an error of the step.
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
    pub active: Option<strop_paint::ActivePane>,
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
        // Preparation can admit hunk/preview work: its action comes first.
        let action = crate::editor::trace::drive::Action::Frame {
            columns: area.width,
            rows: area.height,
        };
        editor.tape().action(editor.tape().sample_tick(), &action)?;
    }
    // The frame's one `View`: prepared for this geometry, built once, painted.
    editor.prepare_view(strop_paint::ViewGeometry {
        columns: area.width,
        rows: area.height,
    });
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
        let cell_hash =
            (!editor.tape().content_omitted() && !editor.private_terminal_view()).then(|| {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                for cell in &grid.content {
                    cell.symbol().hash(&mut hash);
                    cell.fg.hash(&mut hash);
                    cell.bg.hash(&mut hash);
                    cell.modifier.bits().hash(&mut hash);
                    cell.skip.hash(&mut hash);
                }
                format!("{:016x}", hash.finish())
            });
        record(
            EventKind::Render,
            &json!({
                "duration_us":strop_trace_io::elapsed_micros(started),"columns":area.width,"rows":area.height,
                "cursor":cursor.map(|(column,row)|json!({"column":column,"row":row})),
                "cell_hash":cell_hash,"active_pane":editor.active_pane(),
            }),
        );
    }
    if editor.tape().observes() {
        let cells = frame_observation(grid, area);
        editor.tape().check(&json!({
            "columns":area.width,"rows":area.height,"cursor":cursor,"cells":cells,
        }))?;
    }
    Ok(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::test_support::remote::io_editor;
    use crate::editor::trace::seed::Seed;
    use ratatui::backend::TestBackend;
    use strop_trace::replay::Node;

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

    /// TAPE-11: the frame step is the only way to paint for a recording, and
    /// it puts the action before the paint and the cells after it.
    #[test]
    fn a_painted_frame_is_recorded_before_and_checked_after() {
        let nodes = recorded_frame();
        let action = nodes
            .iter()
            .position(
                |node| matches!(node, Node::Action { value, .. } if value.get("Frame").is_some()),
            )
            .expect("the frame action is recorded");
        let check = nodes
            .iter()
            .position(|node| matches!(node, Node::Check { value } if value.get("cells").is_some()))
            .expect("the cells are checked");
        assert!(action < check, "action {action}, check {check}");
    }

    #[test]
    fn a_recorded_frame_replays_and_changed_cells_do_not() {
        let nodes = recorded_frame();
        crate::replay::replay_nodes(nodes.clone()).unwrap();
        let mut changed = nodes;
        for node in &mut changed {
            if let Node::Check { value } = node {
                if let Some(cells) = value.get_mut("cells") {
                    *cells = serde_json::json!([]);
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
