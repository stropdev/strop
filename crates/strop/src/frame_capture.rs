//! The tape's side of the frame boundary: record the draw, paint it with
//! `strop-view`, and compare canonical cells during replay. Moves into the
//! server's frame step with #480.
use crate::editor::Editor;
use ratatui::Frame;
use serde_json::json;
use std::hash::{Hash, Hasher};
use std::time::Instant;
use strop_bridge::Run;
use strop_trace::{enabled, record, EventKind};

thread_local! {
    static CURSOR: std::cell::Cell<Option<(u16, u16)>> = const { std::cell::Cell::new(None) };
}

pub fn cursor_position() -> Option<(u16, u16)> {
    CURSOR.with(std::cell::Cell::get)
}

/// Row runs retain every cell property without repeating the blank viewport.
pub fn frame_observation(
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

/// The binary's frame boundary (AR01): record the frame action, run the
/// admitted engine preparation for this frame's exact geometry, then
/// paint through the readonly query. Recording order is load-bearing for
/// native-free replay: the Frame action precedes the work requests
/// preparation admits, matching replay's consumption order.
pub fn draw(
    editor: &mut Editor,
    painter: &mut strop_view::Painter,
    frame: &mut Frame,
    record_action: bool,
) {
    let started = enabled().then(Instant::now);
    let area = frame.area();
    if record_action && !editor.tape().is_replay() {
        // Preparation can admit hunk/preview work: its action comes first.
        let action = crate::editor::trace::drive::Action::Frame {
            columns: area.width,
            rows: area.height,
        };
        if let Err(error) = editor.tape().action(editor.tape().sample_tick(), &action) {
            editor.note_tape_divergence(error);
        }
    }
    let cursor = strop_view::draw(editor, painter, frame);
    CURSOR.with(|slot| slot.set(cursor));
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
        if let Err(error) = editor.tape().check(&json!({
            "columns":area.width,"rows":area.height,"cursor":cursor,"cells":cells,
        })) {
            editor.note_tape_divergence(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
