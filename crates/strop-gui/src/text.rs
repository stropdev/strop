//! The window's input handler. There is no shadow editable document in the
//! client: a commit is one `Input::Text`, and the preedit lives in `ime`.
use super::{EditorWindow, ime::Commit, paint};
use gpui::*;
use std::ops::Range;
impl EntityInputHandler for EditorWindow {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(0)
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.ime.enabled()
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.ime.marked_range()
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    /// A commit, or (empty text) a cancel. Windows never passes a range.
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = match self.ime.commit(text) {
            Commit::Text(text) => Some(strop_bridge::input::Input::Text(text)),
            Commit::Plain(text) => self.keys.commit(&text),
            Commit::Nothing => None,
        };
        if let Some(input) = input {
            self.send(strop_bridge::Client::Input(input), cx);
        }
        // The preedit is gone, committed or cancelled.
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime.preedit(text);
        cx.notify();
    }
    /// The IME places its candidate window at this rectangle: the cursor cell.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        w: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let ((x, y), _) = self.grid.borrow().cursor?;
        let g = paint::geometry(&self.settings, w).ok()?;
        let cell = |n: u16, step: u32| px((u32::from(n) * step) as f32 / g.scale);
        Some(Bounds::new(
            b.origin + point(cell(x, g.width), cell(y, g.height)),
            size(cell(1, g.width), cell(1, g.height)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
