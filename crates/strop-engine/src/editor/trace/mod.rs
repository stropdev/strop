//! Editor-specific producers and the forensic replay driver. Storage and
//! ordering belong to strop-trace.
pub mod drive;
#[cfg(test)]
pub(crate) mod model;
pub mod seed;
pub mod services;
mod snapshot;

#[cfg(test)]
mod generated;
#[cfg(test)]
pub(crate) mod tests;

use super::Editor;
use serde::Serialize;
use std::cell::Cell;
use strop_core::frontend_input::Key;
use strop_trace_io::{enabled, record, EventKind};
thread_local! { static INPUT_DEPTH: Cell<usize> = const { Cell::new(0) }; }

pub(crate) struct InputScope;
impl InputScope {
    pub(crate) fn enter(editor: &Editor, key: Key) -> Option<Self> {
        if !enabled()
            || editor.tape.content_omitted()
            || editor.private_terminal_prompt()
            || editor
                .panes
                .get(editor.active_pane)
                .is_some_and(|pane| editor.private_terminal_document(pane.doc))
        {
            return None;
        }
        let depth = INPUT_DEPTH.with(|value| {
            let depth = value.get();
            value.set(depth + 1);
            depth
        });
        #[derive(Serialize)]
        struct Input {
            action: &'static str,
            source: InputSource,
            key: Key,
            replay: String,
        }
        let source = if editor.repeat.macro_depth > 0 {
            InputSource::Macro
        } else if depth > 0 {
            InputSource::Synthetic
        } else {
            InputSource::External
        };
        record(
            EventKind::Input,
            &Input {
                action: "key",
                source,
                key,
                replay: replay_token(key),
            },
        );
        Some(Self)
    }
}
/// A mouse report from the frontend, on the tape like a key (mouse RFC §1).
pub(crate) fn record_mouse(editor: &Editor, event: strop_core::frontend_input::MouseEvent) {
    if !enabled() || editor.tape.content_omitted() {
        return;
    }
    #[derive(Serialize)]
    struct Mouse {
        action: &'static str,
        source: InputSource,
        mouse: strop_core::frontend_input::MouseEvent,
    }
    record(
        EventKind::Input,
        &Mouse {
            action: "mouse",
            source: InputSource::External,
            mouse: event,
        },
    );
}

impl Drop for InputScope {
    fn drop(&mut self) {
        INPUT_DEPTH.with(|value| value.set(value.get().saturating_sub(1)));
    }
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum InputSource {
    External,
    Synthetic,
    Macro,
}

pub(crate) fn replay_token(key: Key) -> String {
    match key {
        Key::Char('<') => "<lt>".into(),
        Key::Char('>') => "<gt>".into(),
        Key::Char(c) => c.to_string(),
        Key::Esc => "<esc>".into(),
        Key::CtrlSpace => "<c-space>".into(),
        Key::CtrlN => "<c-n>".into(),
        Key::CtrlP => "<c-p>".into(),
        Key::CtrlY => "<c-y>".into(),
        Key::CtrlE => "<c-e>".into(),
        Key::Enter => "<cr>".into(),
        Key::Backspace => "<bs>".into(),
        Key::Up => "<up>".into(),
        Key::Down => "<down>".into(),
        Key::Left => "<left>".into(),
        Key::Right => "<right>".into(),
        Key::Home => "<home>".into(),
        Key::End => "<end>".into(),
        Key::Delete => "<delete>".into(),
        Key::Tab => "<tab>".into(),
        Key::Backtab => "<s-tab>".into(),
        Key::CtrlC => "<c-c>".into(),
        Key::CtrlD => "<c-d>".into(),
        Key::CtrlR => "<c-r>".into(),
        Key::CtrlT => "<c-t>".into(),
        Key::CtrlO => "<c-o>".into(),
        Key::CtrlW => "<c-w>".into(),
        Key::CtrlX => "<c-x>".into(),
        Key::CtrlA => "<c-a>".into(),
        Key::CtrlU => "<c-u>".into(),
        Key::CtrlF => "<c-f>".into(),
        Key::PageUp => "<pageup>".into(),
        Key::PageDown => "<pagedown>".into(),
        Key::CtrlB => "<c-b>".into(),
        Key::CtrlCaret => "<c-^>".into(),
        Key::CtrlV => "<c-v>".into(),
        Key::CtrlL => "<c-l>".into(),
        Key::CtrlQ => "<c-q>".into(),
        Key::CtrlS => "<c-s>".into(),
        Key::Alt(letter) => format!("<m-{letter}>"),
    }
}
