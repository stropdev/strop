//! IME composition, as the client sees it. The preedit lives here and is drawn
//! at the cursor; it never reaches strop, which does not change while the user
//! composes. A commit is exactly one `Input::Text`.
//!
//! GPUI's Windows IME path (`gpui_windows/src/events.rs`) calls the input handler like this:
//! - `WM_IME_COMPOSITION` with `GCS_COMPSTR`: `replace_and_mark_text_in_range(None, preedit, caret)`
//!   for the first preedit and for every update; an empty preedit means the user cancelled.
//! - `GCS_RESULTSTR`: `replace_text_in_range(None, result)`, a commit. A Japanese IME may follow it
//!   with a new preedit in the same message.
//! - `lparam == 0` (some IMEs, on cancel): `replace_text_in_range(None, "")`.
//! - The emoji panel (Win+.) and a plain character: `replace_text_in_range` with no preceding preedit.
//!
//! A composition is tied to the frame it started in. When a later frame has another `focus`
//! (pane, document or revision), another cursor cell, or no `text_input`, the composition is
//! dropped. The IME still holds its own composition, so what it sends next (a commit, or a
//! cancel) is refused rather than inserted somewhere else.
#[cfg(test)]
mod tests;
use strop_bridge::Focus;

/// The part of a frame a composition depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Context {
    focus: Focus,
    cursor: Option<(u16, u16)>,
}
#[derive(Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Composing {
        context: Context,
        preedit: String,
    },
    /// The composition was dropped but the IME has not finished with it: its
    /// commit is refused, and its cancel (or the next preedit) ends this state.
    Dropped,
}
/// What to do with committed text.
#[derive(Debug, PartialEq, Eq)]
pub enum Commit {
    /// Send exactly this text as one `Input::Text`.
    Text(String),
    /// No composition was running: an ordinary character or the emoji panel,
    /// which takes the key path (`Keys::commit`).
    Plain(String),
    /// Nothing to send.
    Nothing,
}
#[derive(Default)]
pub struct Ime {
    /// The latest frame: its context, and whether it takes text input.
    frame: Option<(Context, bool)>,
    state: State,
}
impl Ime {
    /// A frame arrived. Returns true when it dropped a running composition.
    pub fn frame(&mut self, focus: Focus, cursor: Option<(u16, u16)>, text_input: bool) -> bool {
        let context = Context { focus, cursor };
        self.frame = Some((context, text_input));
        match &self.state {
            State::Composing { context: c, .. } if *c != context || !text_input => {
                self.state = State::Dropped;
                true
            }
            _ => false,
        }
    }
    /// The IME marks `text` as the preedit: the first one starts a composition.
    /// An empty preedit is a cancel.
    pub fn preedit(&mut self, text: &str) {
        if text.is_empty() {
            self.state = State::Idle;
            return;
        }
        if let State::Composing { preedit, .. } = &mut self.state {
            *preedit = text.to_owned();
            return;
        }
        self.state = match self.frame {
            Some((context, true)) => State::Composing {
                context,
                preedit: text.to_owned(),
            },
            // No frame, or a frame that takes no text: nothing may be composed.
            _ => State::Dropped,
        };
    }
    /// The IME commits `text`, or cancels with an empty one.
    pub fn commit(&mut self, text: &str) -> Commit {
        match std::mem::take(&mut self.state) {
            State::Idle if text.is_empty() => Commit::Nothing,
            State::Idle => Commit::Plain(text.to_owned()),
            State::Composing { .. } if !text.is_empty() => Commit::Text(text.to_owned()),
            State::Composing { .. } | State::Dropped => Commit::Nothing,
        }
    }
    /// Input other than the IME's reached strop (a key, a paste): the
    /// composition no longer belongs to what strop shows.
    pub fn interrupt(&mut self) {
        if matches!(self.state, State::Composing { .. }) {
            self.state = State::Dropped;
        }
    }
    /// A key-down reached the window. A live composition takes its keys itself
    /// (they arrive as `VK_PROCESSKEY`, not as key-downs), so a key-down means a
    /// running composition no longer owns the input, and that a dropped one is gone.
    pub fn key_down(&mut self) {
        if self.state == State::Dropped {
            self.state = State::Idle;
        } else {
            self.interrupt();
        }
    }
    /// The preedit to draw, if one is running.
    pub fn preedit_text(&self) -> Option<&str> {
        match &self.state {
            State::Composing { preedit, .. } => Some(preedit),
            _ => None,
        }
    }
    /// The marked range in UTF-16 units, as the IME expects it.
    pub fn marked_range(&self) -> Option<std::ops::Range<usize>> {
        self.preedit_text().map(|p| 0..p.encode_utf16().count())
    }
    /// Whether the IME may be enabled: the latest frame takes text input.
    pub fn enabled(&self) -> bool {
        self.frame.is_some_and(|(_, text_input)| text_input)
    }
}
