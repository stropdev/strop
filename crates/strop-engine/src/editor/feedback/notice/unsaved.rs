//! A refused close names the documents that own the edits. Only offer
//! commands that still address those documents after the refusal.
use super::{EchoKind, KeyHint, Notice};
use crate::editor::{Document, DocumentSource, Editor};
use crate::world::panes::CloseIntent;
use strop_core::ReadonlyReason;

impl Notice {
    pub(in crate::editor) fn unsaved_buffer(editor: &Editor, intent: CloseIntent) -> Self {
        let doc = editor.cur();
        let (keep, discard) = match intent {
            CloseIntent::Quit => (keep_current(doc), Some(":q!")),
            CloseIntent::Release => (hint(":ls", "buffers"), None),
        };
        Self::unsaved(&doc.label(&editor.world.cwd), false, keep, discard)
    }

    pub(in crate::editor) fn unsaved_session(editor: &Editor) -> Option<Self> {
        let mut names = Vec::new();
        let mut others = 0usize;
        let mut writable = true;
        for (id, doc) in editor.world.docs.iter() {
            // As for :wa, count the edited sources, not their collection view.
            if !doc.buf().is_dirty() || editor.collect.collections.contains_key(&id) {
                continue;
            }
            if names.len() < 3 {
                names.push(doc.label(&editor.world.cwd));
            } else {
                others = others.saturating_add(1);
            }
            // :wqa only writes path-backed files, even though :wq can
            // also write a remote document by its URI.
            writable &= matches!(doc.source, DocumentSource::File | DocumentSource::Remote(_))
                && doc.buf().path.is_some()
                && !doc.buf().readonly;
        }
        if others > 0 {
            names.push(format!("{others} more").into());
        }
        let (last, first) = names.split_last()?;
        let plural = !first.is_empty();
        let subject = if plural {
            format!("{} and {last}", first.join(", "))
        } else {
            last.to_string()
        };
        let keep = if writable {
            save_and_quit(":wqa")
        } else {
            hint(":ls", "buffers")
        };
        Some(Self::unsaved(&subject, plural, keep, Some(":qa!")))
    }

    fn unsaved(subject: &str, plural: bool, keep: KeyHint, discard: Option<&'static str>) -> Self {
        let verb = if plural { "have" } else { "has" };
        let mut hints = vec![keep];
        if let Some(keys) = discard {
            hints.push(KeyHint {
                rank: 1,
                ..hint(keys, "discard")
            });
        }
        Self {
            text: format!("{subject} {verb} unsaved changes."),
            kind: EchoKind::Warning,
            hints,
            right: None,
            second: None,
        }
    }
}

fn keep_current(doc: &Document) -> KeyHint {
    let buf = doc.buf();
    if buf.readonly {
        return if buf.readonly_reason == Some(ReadonlyReason::Command) {
            hint(":set noro", "allow writing")
        } else {
            hint(":explain", "why readonly")
        };
    }
    match doc.source {
        DocumentSource::Directory(_) => hint(":w", "review changes"),
        DocumentSource::File | DocumentSource::Scratch if buf.path.is_none() => {
            hint(":w NAME", "save as")
        }
        DocumentSource::File | DocumentSource::Scratch | DocumentSource::Remote(_) => {
            save_and_quit(":wq")
        }
        DocumentSource::Surface(_)
        | DocumentSource::Output { .. }
        | DocumentSource::Help { .. } => hint(":ls!", "buffers"),
    }
}

fn save_and_quit(keys: &'static str) -> KeyHint {
    KeyHint {
        short: Some((keys, "save")),
        ..hint(keys, "save and quit")
    }
}

fn hint(keys: &'static str, label: &'static str) -> KeyHint {
    KeyHint {
        keys,
        label: label.into(),
        short: None,
        rank: 0,
    }
}
