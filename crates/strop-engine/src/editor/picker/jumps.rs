//! Keep jump actions, query evidence and display coordinates separate.
use super::{Editor, Item, Payload};
use crate::editor::{Document, JumpRecord};
use crate::files::FileTarget;
use strop_core::workspace::{Filesystem, RemoteFile};
use strop_picker::{ItemFacts, JumpRow};

struct Label {
    name: String,
    folder: String,
    path: Option<std::sync::Arc<str>>,
}

fn file_label(editor: &Editor, path: &std::path::Path, remote: Option<&RemoteFile>) -> Label {
    let (filesystem, evidence) = match remote {
        None => (
            Filesystem::Local,
            strop_picker::display_path(path.strip_prefix(&editor.world.cwd).unwrap_or(path))
                .into_owned(),
        ),
        Some(file) => (
            Filesystem::Remote(file.endpoint().clone()),
            file.to_string(),
        ),
    };
    let root = editor
        .workspace_root_path(&filesystem, path)
        .or_else(|| remote.is_none().then_some(editor.world.cwd.as_path()));
    let relative = root
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    let display = strop_picker::display_path(relative);
    let (folder, name) = display.rfind('/').map_or(("", display.as_ref()), |slash| {
        display.split_at(slash.saturating_add(1))
    });
    let name = match remote {
        Some(file) => format!("ssh:{} {name}", file.endpoint().host()),
        None => name.to_owned(),
    };
    Label {
        name,
        folder: folder.to_owned(),
        path: Some(evidence.into()),
    }
}

fn jump_label(editor: &Editor, doc: &Document) -> Label {
    if let Some(remote) = doc.remote_metadata() {
        return file_label(editor, remote.file.path(), Some(&remote.file));
    }
    if let Some(path) = &doc.buf().path {
        return file_label(editor, path, None);
    }
    Label {
        name: doc.label(&editor.world.cwd).into_owned(),
        folder: String::new(),
        path: None,
    }
}

pub(in crate::editor) fn jump_name(editor: &Editor, doc: &Document) -> String {
    jump_label(editor, doc).name
}

pub(in crate::editor) fn jump_item(
    editor: &Editor,
    record: &JumpRecord,
    lead: String,
) -> Option<(Item, JumpRow)> {
    let (label, line, excerpt) = if let Some(doc) = editor.world.docs.get(record.document) {
        let buf = doc.buf();
        let line = buf.line_of(record.offset);
        let excerpt: String = buf
            .text()
            .byte_slice(buf.line_start(line)..buf.line_end(line))
            .chars()
            .skip_while(|c| c.is_whitespace())
            .take(160)
            .collect();
        (jump_label(editor, doc), line, excerpt)
    } else {
        let closed = editor
            .view()
            .jumps
            .closed_jump(record.document, record.offset)?;
        let label = match &closed.target {
            FileTarget::Local(path) => file_label(editor, path, None),
            FileTarget::Remote(remote) => {
                let file = remote.absolute_file()?;
                file_label(editor, file.path(), Some(file))
            }
        };
        (label, closed.line, String::new())
    };
    let Label { name, folder, path } = label;
    let line = line.saturating_add(1);
    let text = format!("{folder}{name}:{line}  {excerpt}");
    let subject = u32::try_from(text.len().saturating_sub(excerpt.len())).ok()?
        ..u32::try_from(text.len()).ok()?;
    let item = Item {
        badge: None,
        text,
        payload: Payload::Jump {
            document: record.document,
            offset: record.offset,
        },
        facts: ItemFacts {
            path,
            subject: Some(subject),
            ..ItemFacts::default()
        },
    };
    Some((
        item,
        JumpRow {
            lead,
            name,
            folder,
            line,
            excerpt,
        },
    ))
}
