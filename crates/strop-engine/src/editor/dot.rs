//! `.`: the last change, held by one owner. Every change records itself
//! here as one typed value; `repeat` is a `match` on it, so no
//! branch order decides what repeats.

pub(crate) use crate::reducers::editing::repeat::{Change, Dot};

use super::{Editor, Mode};
use strop_core::frontend_input::Key;

/// `.`: the last change again. A count replaces the count a Normal
/// change was made with, and sticks for later repeats; a Visual repeat
/// keeps its own count and extent, and a numbered put takes the next
/// register, as Vim's do.
pub(crate) fn repeat(editor: &mut Editor, count: Option<usize>) {
    let insert = editor.editing.repeat.dot.insert.clone();
    let change = editor.editing.repeat.dot.change.clone();
    if change.is_none() && insert.is_none() {
        return;
    }
    let replay = editor.editing.insert_session.last_insert_replay.clone();
    match &change {
        Some(Change::Command(command)) => {
            let mut command = command.clone();
            if let Some(count) = count {
                command.count = Some(count);
                editor.editing.repeat.dot.change = Some(Change::Command(command.clone()));
            }
            if editor.defer_resolution(
                &command,
                editor.all_cursors(),
                super::resolution::ResolutionPurpose::DotRepeat,
            ) {
                return;
            }
            // the same change, resolved fresh from here (0014 §input)
            editor.execute(&command);
        }
        Some(Change::Keys(keys)) => {
            // Replay the requested count without recording it first. A
            // refused direct command must leave the previous repeat intact.
            let keys = match count {
                Some(count) => {
                    let keys = keys.trim_start_matches(|c: char| c.is_ascii_digit());
                    format!("{count}{keys}")
                }
                None => keys.clone(),
            };
            editor.feed_text(&keys);
        }
        Some(Change::Visual(repeat)) => super::visual::repeat::replay(editor, repeat),
        Some(Change::Put(put)) => put.again(count).run(editor),
        None => {}
    }
    if change.as_ref().is_some_and(Change::opens_insert) && editor.world.mode != Mode::Insert {
        // the change found no target here
        return;
    }
    if let Some(text) = insert {
        let was_insert = editor.world.mode == Mode::Insert;
        if !was_insert && !editor.analysis.resolution.blocked() {
            editor.enter_insert_from("i", None);
        }
        if replay.is_empty() {
            for character in text.chars() {
                editor.replay_insert_key(Key::Char(character));
            }
        } else {
            for step in replay {
                editor.replay_insert_step(step);
            }
        }
        editor.replay_insert_key(Key::Esc);
        editor.world.message = "repeated".into();
    }
}
