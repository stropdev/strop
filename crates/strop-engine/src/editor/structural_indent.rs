//! Editor adapters for source-aware indentation (`#501`): pure planning lives
//! in `crate::world::structural_indent`.

use super::{Document, Editor};
use crate::world::structural_indent::{
    electric_label, Batch, Edit, Mapping, Request, Source, Trigger,
};
use strop_core::id::ByteOffset;

fn request(document: &Document, trigger: Trigger) -> Request {
    let path = document.syntax_path();
    let rope = document.buf().text();
    let first: Option<String> = (rope.get_byte(0) == Some(b'#') && rope.get_byte(1) == Some(b'!'))
        .then(|| {
            rope.chars()
                .take(256)
                .take_while(|&ch| ch != '\n')
                .collect()
        });
    let detected =
        strop_syntax::languages::detect(path.unwrap_or(std::path::Path::new("")), first.as_deref());
    use strop_syntax::languages::LanguageId;
    let supported = detected.as_ref().is_some_and(|spec| {
        matches!(
            spec.id,
            LanguageId::Rust
                | LanguageId::Python
                | LanguageId::JavaScript
                | LanguageId::TypeScript
                | LanguageId::Go
                | LanguageId::C
                | LanguageId::Cpp
                | LanguageId::Json
                | LanguageId::Java
                | LanguageId::Css
        )
    });
    let language = if supported {
        detected.as_ref().map(|spec| spec.id)
    } else if path.is_none() && detected.is_none() && document.directory_metadata_ref().is_none() {
        // A scratch indents like code; a folder's names never do.
        Some(LanguageId::Rust)
    } else {
        None
    };
    let end = document.buf().line_end(0);
    let newline = if document.buf().byte_at(end) == Some(b'\r')
        && document.buf().byte_at(end + 1) == Some(b'\n')
    {
        "\r\n"
    } else {
        "\n"
    };
    Request {
        trigger,
        language,
        colons: detected
            .as_ref()
            .map_or(strop_syntax::ColonPolicy::None, |spec| {
                spec.id.colon_policy()
            }),
        electric_labels: detected
            .is_some_and(|spec| matches!(spec.id, LanguageId::C | LanguageId::Cpp)),
        unit: document.indent.units(1),
        newline: newline.into(),
    }
}

impl Editor {
    pub(crate) fn closer_needs_alignment(&self) -> bool {
        self.all_cursors().into_iter().any(|at| {
            let start = self.buf().line_start(self.buf().line_of(at));
            self.buf()
                .text()
                .byte_slice(start..at)
                .bytes()
                .take(4096)
                .all(|byte| matches!(byte, b' ' | b'\t'))
        })
    }

    /// Cheap input-path gate for C-family electric labels. plan() still
    /// decides per cursor with the registry's language gate, so other
    /// buffers ride the machinery once and insert a plain colon.
    pub(crate) fn label_needs_alignment(&self) -> bool {
        self.all_cursors().into_iter().any(|at| {
            let start = self.buf().line_start(self.buf().line_of(at));
            electric_label(self.buf(), start, at).is_some()
        })
    }

    pub(crate) fn apply_indentation(&mut self, edits: &[Edit]) {
        let replacements: Vec<strop_core::Replacement> = edits
            .iter()
            .map(|edit| {
                strop_core::Replacement::new(
                    strop_core::Range::charwise(edit.start, edit.end),
                    edit.text.as_str(),
                )
            })
            .collect();
        // The command places its own cursors, from where they stood.
        let before = self.sels().clone();
        let applied = self.apply_here(replacements);
        *self.sels_mut() = before;
        if !applied {
            return;
        }
        let mut journal = Vec::with_capacity(edits.len() * 2);
        for edit in edits.iter().rev() {
            let (start, end) = (edit.start.get(), edit.end.get());
            if start != end {
                journal.push((start, end, start));
            }
            if !edit.text.is_empty() {
                journal.push((start, start, start + edit.text.len()));
            }
        }
        let landed = vec![true; edits.len()];
        let through = |at: usize| {
            journal
                .iter()
                .fold((at, at), |(left, right), &(s, e, new_end)| {
                    strop_kernel::editmap::map_span(left, right, s, e, new_end, true)
                })
        };
        let map = |old: usize| match edits.iter().position(|edit| edit.cursor.get() == old) {
            // a cursor lands where its edit says, inside the new text
            Some(index) if landed[index] => {
                through(edits[index].start.get()).0 + edits[index].landing
            }
            _ => through(old).1,
        };
        self.sels_mut().map_positions(map);
        if self.editing.insert_session.snippet.is_some() {
            self.snippet_map(map);
        }
    }

    pub(crate) fn indentation_request(&self, trigger: Trigger) -> Option<Batch> {
        if self.buf().readonly {
            return None;
        }
        let mut sources: Vec<Source> = Vec::new();
        for view in self.all_cursors() {
            let source = self.current();
            let at = view;
            let document = self.world.docs.get(source)?;
            if document.buf().readonly {
                return None;
            }
            let mapping = Mapping {
                source: ByteOffset::new(at),
                view: ByteOffset::new(view),
                first: ByteOffset::new(0),
                last: ByteOffset::new(document.buf().len_bytes()),
            };
            if let Some(target) = sources.iter_mut().find(|target| target.document == source) {
                target.mappings.push(mapping);
            } else {
                sources.push(Source {
                    document: source,
                    revision: document.buf().revision(),
                    request: request(document, trigger),
                    mappings: vec![mapping],
                });
            }
        }
        Some(Batch { trigger, sources })
    }
}
