//! Why a request was not admitted, and the restart one asks for when the
//! server that covered the document has failed.
use crate::editor::Editor;
use strop_core::workspace::{Filesystem, ResourceLocation};
use strop_lsp::{RequestKind, RequestRefusal};

/// No server serves `doc`: restart the failed one if there is one,
/// otherwise say what is missing. Every decline names the verb it refused
/// (0088 U17).
pub(super) fn decline(
    editor: &mut Editor,
    kind: RequestKind,
    doc: &ResourceLocation,
    language: &str,
) {
    // A terminal server failure removes the placement, but it does not make
    // an installed server disappear. Retry the exact language/target
    // workspace containing this document — or, for a library file outside
    // the pinned project, the project's own failed server (0092 §2.3).
    // Other failed roots stay isolated.
    match failed_server(editor, doc, language) {
        Some((name, root)) => restart_failed(editor, kind, doc, language, &name, &root),
        None => editor.world.message = unattached_message(editor, kind, doc, language),
    }
}

/// Name and root of the deepest failed server covering `doc`.
fn failed_server(
    editor: &Editor,
    doc: &ResourceLocation,
    language: &str,
) -> Option<(String, std::path::PathBuf)> {
    let cwd = &editor.world.cwd;
    let outside = doc.filesystem == Filesystem::Local && !doc.path.starts_with(cwd);
    editor
        .lsp_state
        .failures
        .iter()
        .filter(|failure| {
            failure.language == language
                && failure.target == doc.filesystem
                && (doc.path.starts_with(&failure.root)
                    || (outside
                        && (failure.root.starts_with(cwd) || cwd.starts_with(&failure.root))))
        })
        .max_by_key(|failure| failure.root.as_os_str().len())
        .map(|failure| (failure.name.clone(), failure.root.clone()))
}

fn restart_failed(
    editor: &mut Editor,
    kind: RequestKind,
    doc: &ResourceLocation,
    language: &str,
    name: &str,
    root: &std::path::Path,
) {
    // Discovery must find the failed workspace again, so a document inside
    // it leads; this one opens on the replacement when it is placed.
    let inside = if doc.path.starts_with(root) {
        Some(editor.current())
    } else {
        editor.world.docs.iter().map(|(id, _)| id).find(|id| {
            editor.lsp_document_location(*id).is_some_and(|other| {
                other.filesystem == doc.filesystem
                    && other.path.starts_with(root)
                    && super::lsp_language(&other.path) == Some(language)
            })
        })
    };
    editor.world.message = match inside {
        Some(_) if editor.lsp_state.attach.enabled => format!(
            "lsp: {name} failed — reattaching; repeat {} after ready — :explain for details",
            kind.label()
        ),
        Some(_) => format!("lsp: {name} failed — :explain for details"),
        None => {
            format!("lsp: {name} failed — open a project file to restart it — :explain for details")
        }
    };
    if let Some(representative) = inside.filter(|_| editor.lsp_state.attach.enabled) {
        // The ordinary pending/refusal/transport admission path bounds this
        // to one discovery attempt per explicit request. The request itself
        // is not replayed at Ready.
        editor.lsp_refill_restarts(language, &doc.filesystem);
        editor.lsp_attach_document(representative);
    }
}

fn unattached_message(
    editor: &Editor,
    kind: RequestKind,
    doc: &ResourceLocation,
    language: &str,
) -> String {
    let label = kind.label();
    if let Filesystem::Remote(endpoint) = &doc.filesystem {
        return format!(
            "{label}: no language server on {endpoint} — install it there or fix languages.toml"
        );
    }
    // 0049 §4.6: a server that simply doesn't cover this path is a
    // different story from one that isn't installed — name the way in,
    // honestly.
    let covered = editor
        .lsp_state
        .attach
        .attached
        .iter()
        .any(|a| a.language == language);
    if covered {
        format!("{label}: no language context for this file — reach it via gd from a served file, or add its root to languages.toml")
    } else {
        format!("{label}: no language server attached — install it or fix languages.toml")
    }
}

/// The server covers the document but would not prepare the request.
pub(super) fn refusal_message(refusal: RequestRefusal, kind: RequestKind) -> String {
    match refusal {
        RequestRefusal::NotOpen => "lsp: the document is not open on this server".into(),
        RequestRefusal::StaleRevision => format!(
            "lsp: buffer changed while syncing — repeat {}",
            kind.label()
        ),
        RequestRefusal::Unsupported => {
            format!("lsp: {} is not supported by this server", kind.label())
        }
        RequestRefusal::IdentityExhausted => "lsp: request identities exhausted".into(),
        RequestRefusal::NotReady => "lsp: the server is still initializing".into(),
        RequestRefusal::Overloaded => {
            "lsp: the server is not draining its queue — try again".into()
        }
        RequestRefusal::InvalidInput => "lsp: invalid request payload or position".into(),
        RequestRefusal::Oversized => "lsp: request exceeds its retained data bound".into(),
    }
}
