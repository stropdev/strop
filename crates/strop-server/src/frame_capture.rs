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
use strop_trace::{enabled, record, EventKind};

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
    let cursor = strop_view::draw(editor, painter, frame);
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
                "duration_us":started.elapsed().as_micros(),"columns":area.width,"rows":area.height,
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
