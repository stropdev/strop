//! Rows for a location list — references, implementations, type
//! definitions (0093 §5): `path:line  source text`, the shape of a grep
//! row, so a list of places reads as places and filters by what is on
//! the line.

use strop_core::workspace::Filesystem;
use strop_lsp::ServerLocation;
use strop_picker::{Item, Payload};

use crate::editor::Editor;

/// Source text shown per row. The row is one screen line; the preview
/// pane has the rest.
const SOURCE_CHARS: usize = 200;

fn shown(line: &str) -> String {
    line.trim().chars().take(SOURCE_CHARS).collect()
}

/// The line an open document holds at a server position. Unsaved text is
/// what the user is looking at, so it wins over what the disk says.
fn open_line(editor: &Editor, location: &ServerLocation) -> Option<String> {
    if location.doc.filesystem != Filesystem::Local {
        return None;
    }
    let (_, document) = editor.world.docs.iter().find(|(_, document)| {
        document.remote_metadata().is_none()
            && document.buf().path.as_deref() == Some(location.doc.path.as_path())
    })?;
    let line = location.position.line.get();
    (line < document.buf().len_lines()).then(|| shown(&document.buf().line_text(line)))
}

/// One row per location. `sources` carries the line each location points
/// at as the language client read it from disk (empty when it could not);
/// `sources` shorter than `items` — an older recording — reads as unread.
pub(crate) fn rows(editor: &Editor, items: Vec<ServerLocation>, sources: Vec<String>) -> Vec<Item> {
    let mut sources = sources.into_iter();
    items
        .into_iter()
        .map(|location| {
            let disk = sources.next().unwrap_or_default();
            let source = open_line(editor, &location).unwrap_or_else(|| shown(&disk));
            let line = location.position.line.get() + 1;
            let col = location.position.column.get() + 1;
            let remote_label = location.doc.label();
            match location.doc.filesystem {
                Filesystem::Local => {
                    let path = &location.doc.path;
                    let relative = path.strip_prefix(&editor.world.cwd).unwrap_or(path);
                    let label = strop_picker::display_path(relative);
                    let text = format!("{label}:{line}  {source}");
                    // content filters match the source line (0109)
                    let subject = (text.len() - source.len()) as u32..text.len() as u32;
                    Item {
                        badge: None,
                        facts: strop_picker::ItemFacts {
                            path: relative.to_str().map(Into::into),
                            subject: Some(subject),
                            ..Default::default()
                        },
                        text,
                        payload: Payload::Grep {
                            location: strop_core::workspace::ResourceLocation::local(path.clone()),
                            line,
                            col,
                            match_len: 1,
                            line_text: source.into(),
                        },
                    }
                }
                Filesystem::Remote(endpoint) => Item {
                    badge: None,
                    text: format!("{remote_label}:{line}"),
                    facts: strop_picker::ItemFacts {
                        path: location.doc.path.to_str().map(Into::into),
                        ..Default::default()
                    },
                    payload: Payload::Remote {
                        endpoint,
                        path: location.doc.path,
                        line,
                        col,
                    },
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use strop_core::workspace::{RemoteEndpoint, ResourceLocation};
    use strop_lsp::{ServerColumn, ServerPosition};

    fn at(doc: ResourceLocation) -> ServerLocation {
        ServerLocation {
            doc,
            position: ServerPosition {
                line: strop_core::id::LineIndex::new(2),
                column: ServerColumn::new(0),
            },
        }
    }

    #[test]
    fn a_local_row_filters_on_its_source_line_and_names_its_relative_path() {
        let mut editor = Editor::new(strop_core::Buffer::from_text("x\n"));
        editor.world.cwd = PathBuf::from("/work");
        let rows = rows(
            &editor,
            vec![at(ResourceLocation::local(PathBuf::from("/work/src/a.rs")))],
            vec!["  let x = 1;  ".into()],
        );
        let row = &rows[0];
        assert_eq!(row.text, "src/a.rs:3  let x = 1;");
        assert_eq!(row.facts.path.as_deref(), Some("src/a.rs"));
        // only the source line is what content filters match
        assert_eq!(row.facts.subject, Some(12..22));
    }

    #[test]
    fn a_remote_row_names_its_path_for_filters() {
        let editor = Editor::new(strop_core::Buffer::from_text("x\n"));
        let endpoint = RemoteEndpoint::parse("ssh://example.com").unwrap();
        let rows = rows(
            &editor,
            vec![at(ResourceLocation::remote(
                endpoint,
                PathBuf::from("/srv/a.rs"),
            ))],
            vec![],
        );
        assert_eq!(rows[0].facts.path.as_deref(), Some("/srv/a.rs"));
    }
}
