//! The pane's indexed history as seen by both the keys and the list.
use super::{other_lines, Editor, JumpRecord, JUMP_LIST_CAP};
use crate::editor::{feedback::Notice, io::OpenDestination};
use strop_paint::{EchoKind, KeyHint};

struct Slot<'a> {
    record: &'a JumpRecord,
    // Distance from the end of the stored list *after* any initial snapshot.
    // Dead records still occupy storage but don't count as steps.
    depth: usize,
}

struct Trail<'a> {
    slots: Vec<Slot<'a>>,
    here: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Step {
    depth: usize,
    newer: usize,
    older: usize,
    forward: bool,
    count: usize,
    past_newest: bool,
}

impl<'a> Trail<'a> {
    fn new(editor: &'a Editor, live: &'a JumpRecord) -> Self {
        let jumps = &editor.view().jumps;
        let snapshot = jumps.position.is_none();
        let keep = other_lines(editor.buf(), live);
        let mut slots = Vec::with_capacity(jumps.entries.len().saturating_add(1));
        let mut here = 0;
        let mut depth: usize = 0;
        if snapshot {
            slots.push(Slot {
                record: live,
                depth,
            });
            depth = 1;
        }
        for (index, record) in jumps.entries.iter().enumerate().rev() {
            if depth == JUMP_LIST_CAP {
                break;
            }
            if snapshot && !keep(record) {
                continue;
            }
            if jumps.position == Some(index) {
                // Even after a small motion the index, not a second row,
                // separates the next Ctrl-I from the next Ctrl-O.
                here = slots.len();
                slots.push(Slot {
                    record: live,
                    depth,
                });
            } else if editor.docs.get(record.document).is_some()
                || jumps.closed_jump(record.document, record.offset).is_some()
            {
                slots.push(Slot { record, depth });
            }
            depth = depth.saturating_add(1);
        }
        debug_assert!(here < slots.len());
        Self { slots, here }
    }

    fn target(&self, forward: bool, count: usize) -> Option<(&'a JumpRecord, Step)> {
        let last = self.slots.len().saturating_sub(1);
        let newer = if forward {
            self.here.saturating_sub(count)
        } else {
            self.here.saturating_add(count).min(last)
        };
        let slot = self.slots.get(newer)?;
        Some((
            slot.record,
            Step {
                depth: slot.depth,
                newer,
                older: last.saturating_sub(newer),
                forward,
                count,
                past_newest: forward && count > self.here,
            },
        ))
    }
}

impl Step {
    pub(super) fn matches(
        self,
        editor: &Editor,
        document: strop_core::id::DocumentId,
        offset: usize,
    ) -> bool {
        let live = editor.jump_record();
        Trail::new(editor, &live)
            .target(self.forward, self.count)
            .is_some_and(|(record, step)| {
                step == self && (record.document, record.offset) == (document, offset)
            })
    }

    pub(super) fn land(self, editor: &mut Editor) {
        if editor.view().jumps.position.is_none() {
            editor.push_jump_record(editor.jump_record());
        }
        let jumps = &mut editor.view_mut().jumps;
        let Some(index) = jumps
            .entries
            .len()
            .checked_sub(self.depth.saturating_add(1))
        else {
            debug_assert!(false, "a checked step must be in the history");
            return;
        };
        let Some(record) = jumps.entries.get(index).cloned() else {
            debug_assert!(false, "a checked step must be in the history");
            return;
        };
        jumps.position = (!self.past_newest).then_some(index);
        editor.jump_to(record);
        self.notice(editor);
    }

    fn notice(self, editor: &mut Editor) {
        let (distance, direction, remaining, more, end, keys, label) = if self.forward {
            (
                self.older, "ahead", self.newer, "newer", "newest", "ctrl-o", "back",
            )
        } else {
            (
                self.newer, "back", self.older, "older", "oldest", "ctrl-i", "forward",
            )
        };
        let text = if distance == 0 {
            if remaining == 0 {
                "no jumps".into()
            } else {
                end.into()
            }
        } else {
            let tail = if remaining == 0 {
                end.into()
            } else {
                format!("{remaining} {more}")
            };
            let name = crate::editor::picker::jumps::jump_name(editor, editor.cur());
            let line = editor.buf().line_of(editor.head()).saturating_add(1);
            format!("{distance} {direction} · {name}:{line} · {tail}")
        };
        editor.say(Notice {
            kind: EchoKind::Trail,
            text,
            hints: vec![
                KeyHint {
                    keys,
                    label: label.into(),
                    short: None,
                    rank: 0,
                },
                KeyHint {
                    keys: "space j",
                    label: "list".into(),
                    short: None,
                    rank: 1,
                },
            ],
            right: None,
            second: None,
        });
    }
}

pub(super) fn walk(editor: &mut Editor, forward: bool, count: usize) {
    let live = editor.jump_record();
    let trail = Trail::new(editor, &live);
    let Some((record, step)) = trail.target(forward, count) else {
        return;
    };
    if step.newer == trail.here {
        if step.past_newest {
            editor.view_mut().jumps.position = None;
        } else if !forward
            && editor.view().jumps.position.is_none()
            && !editor.view().jumps.entries.is_empty()
        {
            // Even an initial snapshot with no older entry consumes the
            // below-newest boundary. Later small motions are not jumps.
            editor.push_jump_record(live);
            let jumps = &mut editor.view_mut().jumps;
            jumps.position = jumps.entries.len().checked_sub(1);
        }
        step.notice(editor);
    } else if editor.docs.get(record.document).is_some() {
        step.land(editor);
    } else {
        editor.reopen_jump(
            record.document,
            record.offset,
            Some(step),
            OpenDestination::Current,
        );
    }
}

/// Rank by the full label and the line subject, never the distance.
pub(super) fn picker(editor: &Editor) -> strop_picker::Picker {
    let live = editor.jump_record();
    let trail = Trail::new(editor, &live);
    let mut seen = std::collections::HashSet::from([(live.document, live.offset)]);
    let mut here = 0;
    let mut back = None;
    let mut rows = Vec::with_capacity(trail.slots.len());
    for (index, slot) in trail.slots.into_iter().enumerate() {
        let record = slot.record;
        if index != trail.here && !seen.insert((record.document, record.offset)) {
            continue;
        }
        let count = index.abs_diff(trail.here);
        let lead = match index.cmp(&trail.here) {
            std::cmp::Ordering::Less => format!("{count} ahead"),
            std::cmp::Ordering::Equal => {
                here = rows.len();
                "here".into()
            }
            std::cmp::Ordering::Greater => {
                if count == 1 {
                    back = Some(rows.len());
                }
                format!("{count} back")
            }
        };
        rows.extend(crate::editor::picker::jumps::jump_item(
            editor, record, lead,
        ));
    }
    let mut picker = strop_picker::Picker::jumps(rows);
    picker.resting_row = back.unwrap_or(here);
    picker
}
