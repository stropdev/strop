//! The queue holds the actual input. One coalescible wake is enough to
//! run its next item, regardless of the amount of typeahead behind it.
use super::Editor;
use crate::editor::events::Completion;
use crate::effect::{Class, Effect, End, EngineJob, Job, Scope, TicketId};
use std::sync::Arc;
use strop_core::frontend_input::Key;
use strop_core::worker::{CancelReason, Failure, FailureKind, Outcome};

pub(super) enum Resume {
    Idle,
    Scheduled(TicketId),
    Failed(String),
}

fn runnable(editor: &Editor) -> bool {
    editor.view_is_live()
        && !editor.analysis.resolution.blocked()
        && !editor.completion.blocks_deferred_input()
}

pub(in crate::editor) fn schedule(editor: &mut Editor) {
    let state = &editor.analysis.resolution;
    if state.queue.is_empty()
        || state.in_action
        || !matches!(state.resume, Resume::Idle)
        || !runnable(editor)
    {
        return;
    }
    let ticket = match editor.scheduler.issue(Scope::Session, Class::Read) {
        Ok(ticket) => ticket,
        Err(error) => return fail(editor, error),
    };
    editor.analysis.resolution.resume = Resume::Scheduled(ticket.id);
    // Only the gated start posts. Replay keeps the same slot for its recorded
    // event; fixtures without a lane drive the same handler by hand.
    let lane = editor.lane.clone();
    let failed = Arc::new(parking_lot::Mutex::new(None));
    let report = failed.clone();
    let job = EngineJob::new("grammar.resume", &(), move |failure| {
        if let Some(failure) = failure {
            *report.lock() = Some(failure);
        } else if lane.is_some_and(|lane| !lane.post(Completion::ResumeInput)) {
            *report.lock() = Some(Failure::new(
                FailureKind::Disconnected,
                "deferred input channel closed",
            ));
        }
    });
    editor.scheduler.launch(
        Effect::Launch {
            ticket,
            job: Job::Engine(job),
        },
        &editor.world.tape,
    );
    let failure = failed.lock().take();
    if let Some(failure) = failure {
        settle(
            editor,
            Outcome::Failed {
                failure: failure.clone(),
                partial: None,
            },
        );
        fail(editor, failure);
    }
}

fn fail(editor: &mut Editor, failure: Failure) {
    editor.world.message = failure.message.clone();
    editor.analysis.resolution.resume = Resume::Failed(failure.message);
}

pub(super) enum Delivery {
    Resolution,
    Hint,
}

/// A resolution can take the first key inline. A hint needs an open slot:
/// cancellation or an inline drain can leave a stale hint in the lane.
pub(super) fn advance(editor: &mut Editor, delivery: Delivery) {
    let due = match editor.analysis.resolution.resume {
        Resume::Idle => matches!(delivery, Delivery::Resolution),
        Resume::Scheduled(_) => settle(editor, Outcome::Success(())) == Some(End::Finished),
        Resume::Failed(_) => false,
    };
    if due && runnable(editor) {
        if let Some(input) = editor.analysis.resolution.queue.pop_front() {
            editor.run_input_action(|editor| input.apply(editor));
        }
    }
}

fn settle(editor: &mut Editor, outcome: Outcome<()>) -> Option<End> {
    let Resume::Scheduled(id) = editor.analysis.resolution.resume else {
        return None;
    };
    editor.analysis.resolution.resume = Resume::Idle;
    let end = editor.scheduler.settle(id, &outcome, |_| true);
    debug_assert!(end.is_some());
    end
}

pub(super) fn discard(editor: &mut Editor, reason: CancelReason) {
    settle(editor, Outcome::Cancelled(reason));
    editor.analysis.resolution.queue.clear();
    editor.analysis.resolution.staged.clear();
}

/// Stage generated keys ahead of typeahead only when the outer action finishes.
pub(super) fn action(editor: &mut Editor, action: impl FnOnce(&mut Editor)) {
    let nested = editor.analysis.resolution.in_action;
    editor.analysis.resolution.in_action = true;
    action(editor);
    editor.analysis.resolution.in_action = nested;
    if !nested {
        while let Some(input) = editor.analysis.resolution.staged.pop_back() {
            editor.analysis.resolution.queue.push_front(input);
        }
        editor.completion_after_action();
    }
}

pub enum DeferredInput {
    Key(Key),
    GeneratedKey {
        key: Key,
        depth: usize,
    },
    InsertStep {
        step: crate::editor::insert::replay::InsertStep,
        depth: usize,
    },
    Paste(String),
    Mouse(strop_core::frontend_input::MouseEvent),
    Leaf {
        handler: fn(&mut Editor, char),
        key: char,
        remaining: usize,
        depth: usize,
    },
    Macro {
        keys: Arc<[Key]>,
        position: usize,
        repetitions: usize,
        depth: usize,
    },
}

impl DeferredInput {
    fn apply(self, editor: &mut Editor) {
        match self {
            DeferredInput::Key(key) => editor.feed_inner(key),
            DeferredInput::GeneratedKey { key, depth } => {
                let saved = editor.editing.repeat.macro_depth;
                editor.editing.repeat.macro_depth = depth;
                editor.feed_inner(key);
                editor.editing.repeat.macro_depth = saved;
            }
            DeferredInput::InsertStep { step, depth } => {
                let saved = editor.editing.repeat.macro_depth;
                editor.editing.repeat.macro_depth = depth;
                editor.apply_insert_step(step);
                editor.editing.repeat.macro_depth = saved;
            }
            DeferredInput::Paste(text) => editor.paste_bracketed(&text),
            DeferredInput::Mouse(event) => crate::editor::mouse::apply(editor, event),
            DeferredInput::Leaf {
                handler,
                key,
                remaining,
                depth,
            } => {
                let saved = editor.editing.repeat.macro_depth;
                editor.editing.repeat.macro_depth = depth;
                editor.run_counted_leaf(handler, key, remaining);
                editor.editing.repeat.macro_depth = saved;
            }
            DeferredInput::Macro {
                keys,
                position,
                repetitions,
                depth,
            } => {
                run_macro_step(editor, keys, position, repetitions, depth);
            }
        }
        editor.prepare_resolution_preview();
    }
}

fn run_macro_step(
    editor: &mut Editor,
    keys: Arc<[Key]>,
    position: usize,
    repetitions: usize,
    depth: usize,
) {
    let Some(&key) = keys.get(position) else {
        editor.world.message = "invalid macro position".into();
        return;
    };
    let next = position.saturating_add(1);
    if next < keys.len() {
        editor
            .analysis
            .resolution
            .queue
            .push_front(DeferredInput::Macro {
                keys,
                position: next,
                repetitions,
                depth,
            });
    } else if repetitions > 1 {
        editor
            .analysis
            .resolution
            .queue
            .push_front(DeferredInput::Macro {
                keys,
                position: 0,
                repetitions: repetitions.saturating_sub(1),
                depth,
            });
    }
    let saved = editor.editing.repeat.macro_depth;
    editor.editing.repeat.macro_depth = depth;
    editor.feed_inner(key);
    editor.editing.repeat.macro_depth = saved;
}
