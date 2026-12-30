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
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use strop_core::frontend_input::Key;
use strop_core::trace::{record, EventKind};

pub(crate) struct InputScope(Arc<AtomicUsize>);
impl InputScope {
    pub(crate) fn enter(editor: &Editor, key: Key) -> Option<Self> {
        if !editor.scheduler.trace_sink.enabled() {
            return None;
        }
        let counter = editor.scheduler.input_depth.clone();
        let depth = counter.fetch_add(1, Ordering::Relaxed);
        #[tauten::persisted]
        #[derive(Serialize)]
        struct Input {
            action: &'static str,
            source: InputSource,
            key: Key,
            replay: String,
        }
        let source = if editor.editing.repeat.macro_depth > 0 {
            InputSource::Macro
        } else if depth > 0 {
            InputSource::Synthetic
        } else {
            InputSource::External
        };
        record(
            &*editor.scheduler.trace_sink,
            EventKind::Input,
            &Input {
                action: "key",
                source,
                key,
                replay: replay_token(key),
            },
        );
        Some(Self(counter))
    }
}
/// A mouse report from the frontend, on the tape like a key (mouse RFC §1).
pub(crate) fn record_mouse(editor: &Editor, event: strop_core::frontend_input::MouseEvent) {
    if !editor.scheduler.trace_sink.enabled() {
        return;
    }
    #[tauten::persisted]
    #[derive(Serialize)]
    struct Mouse {
        action: &'static str,
        source: InputSource,
        mouse: strop_core::frontend_input::MouseEvent,
    }
    record(
        &*editor.scheduler.trace_sink,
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
        self.0.fetch_sub(1, Ordering::Relaxed);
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
        Key::CtrlZ => "<c-z>".into(),
        Key::Alt(letter) => format!("<m-{letter}>"),
    }
}
