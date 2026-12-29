//! The frame boundary for callers without a frame step of their own: the
//! admitted preparation for the frame's geometry, the engine's `View`, and
//! the presentation's readonly paint of it.

use ratatui::Frame;
use strop_engine::editor::Editor;
use strop_view::Painter;

/// Prepare, build the view and paint it. Returns where the caret goes.
pub fn draw(editor: &mut Editor, painter: &mut Painter, frame: &mut Frame) -> Option<(u16, u16)> {
    let area = frame.area();
    editor.prepare_view(strop_engine::view::ViewGeometry {
        columns: area.width,
        rows: area.height,
    });
    let view = strop_engine::editor::paint_view::view(editor);
    strop_view::paint(&view, painter, frame)
}

/// The frame as text, one line per row: what a script or a benchmark reads.
pub fn frame_string(editor: &mut Editor, cols: u16, rows: u16) -> std::io::Result<String> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows))?;
    let mut painter = Painter::new();
    terminal.draw(|frame| {
        draw(editor, &mut painter, frame);
    })?;
    Ok(strop_view::grid_text(terminal.backend().buffer(), rows))
}
