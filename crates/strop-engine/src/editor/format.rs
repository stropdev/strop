//! External per-language formatters configured in `languages.toml` (`#1106`,
//! `docs/specs/external-formatter.md`).
//!
//! Runs directly via `ProcessPort` (no shell) under `FORMAT_DEADLINE`, behind
//! `:trust` for project `.strop/languages.toml` layers. Pure helpers compute
//! `{file}` argument expansion and the minimal changed line span so cursors
//! and marks outside changed lines stay put and `u` undoes the whole format
//! in one step (`FMT-1`, `FMT-2`, `FMT-3`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::process::{ProcessPort, ProcessSpec};
use strop_core::worker::{CancelToken, FailureKind, Outcome, WorkerId};
use strop_core::{Range, Replacement};
use strop_lsp::port::LspHostPort;

use super::Editor;

/// Maximum bytes read from a formatter's stdout or stderr.
const FORMAT_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

/// A `:w` save waiting on an external formatter under `auto_format = true`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SaveAfterFormat {
    pub document: DocumentId,
    pub force: bool,
    pub close: bool,
}

/// Live external format job metadata owned by `IoState`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingExternalFormat {
    pub ticket: WorkerId,
    pub save: Option<SaveAfterFormat>,
}

/// Persisted completion payload for one external formatter run (`#1106`).
#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatResult {
    pub ticket: WorkerId,
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub outcome: FormatOutcome,
}

#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormatOutcome {
    /// No `formatter` configured for this language: caller may use LSP formatting.
    NoExternalFormatter,
    /// Command exited 0 with valid UTF-8 stdout.
    Formatted(String),
    /// Project `.strop/languages.toml` named a formatter in an untrusted project.
    Untrusted { project_root: String },
    /// Refused, timed out, missing binary, non-UTF-8, or non-zero exit.
    Failed(String),
}

/// Expand `{file}` in `args` (the sole placeholder). Refuses unnamed buffers
/// when `{file}` is referenced (`docs/specs/external-formatter.md`).
pub(crate) fn expand_formatter_args(
    args: &[String],
    file_path: Option<&Path>,
) -> Result<Vec<OsString>, String> {
    let mut out = Vec::with_capacity(args.len());
    for arg in args {
        if arg.contains("{file}") {
            let Some(path) = file_path else {
                return Err("formatter uses {file} but buffer has no file name".into());
            };
            let path_str = path.to_string_lossy();
            out.push(OsString::from(arg.replace("{file}", &path_str)));
        } else {
            out.push(OsString::from(arg));
        }
    }
    Ok(out)
}

/// Compute the smallest byte range of changed lines `(start, end, replacement)`
/// between `old` and `new`, or `None` when the texts are identical (`FMT-2`).
pub(crate) fn minimal_changed_lines(old: &str, new: &str) -> Option<(usize, usize, String)> {
    if old == new {
        return None;
    }
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();

    let mut prefix = 0usize;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix + prefix < old_lines.len()
        && suffix + prefix < new_lines.len()
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let start_byte: usize = old_lines[..prefix].iter().map(|s| s.len()).sum();
    let end_byte: usize = old.len()
        - old_lines[old_lines.len() - suffix..]
            .iter()
            .map(|s| s.len())
            .sum::<usize>();
    let replacement: String = new_lines[prefix..new_lines.len() - suffix].concat();
    Some((start_byte, end_byte, replacement))
}

fn first_stderr_line(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

struct WorkerInput {
    ticket: WorkerId,
    document: DocumentId,
    revision: BufferRevision,
    language: String,
    file_path: Option<PathBuf>,
    directory: PathBuf,
    cwd: PathBuf,
    xdg: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    text: String,
    deadline: Duration,
    lsp_host: Arc<dyn LspHostPort>,
    process_port: Arc<dyn ProcessPort>,
    local_fs: super::namespace::LocalFs,
}

fn run_external_format(input: WorkerInput, token: &CancelToken) -> FormatResult {
    let make = |outcome| FormatResult {
        ticket: input.ticket,
        document: input.document,
        revision: input.revision,
        outcome,
    };

    let languages = input
        .lsp_host
        .load_local_languages(input.xdg.as_deref(), &input.directory);
    let Some(resolved) = languages.formatter(&input.language) else {
        return make(FormatOutcome::NoExternalFormatter);
    };

    if resolved.from_project {
        let root = resolved
            .project_root
            .as_deref()
            .unwrap_or(input.directory.as_path());
        match crate::session::is_trusted(input.local_fs.as_port(), input.state_dir.as_deref(), root)
        {
            Ok(true) => {}
            Ok(false) => {
                return make(FormatOutcome::Untrusted {
                    project_root: root.display().to_string(),
                });
            }
            Err(err) => {
                return make(FormatOutcome::Failed(format!(
                    "trust check failed for {}: {err}",
                    root.display()
                )));
            }
        }
    }

    let args = match expand_formatter_args(&resolved.args, input.file_path.as_deref()) {
        Ok(args) => args,
        Err(reason) => return make(FormatOutcome::Failed(reason)),
    };

    let cwd = resolved
        .project_root
        .or_else(|| {
            input
                .file_path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
        })
        .unwrap_or(input.cwd);

    let spec = ProcessSpec {
        program: OsString::from(&resolved.command),
        args,
        cwd: Some(cwd),
        env: Vec::new(),
        input: Some(input.text.into_bytes()),
        timeout: Some(input.deadline),
    };

    match input
        .process_port
        .run_bounded(spec, FORMAT_OUTPUT_LIMIT, token)
    {
        Outcome::Success(output) => match String::from_utf8(output.stdout) {
            Ok(formatted) => make(FormatOutcome::Formatted(formatted)),
            Err(_) => make(FormatOutcome::Failed(format!(
                "formatter `{}` output is not valid UTF-8",
                resolved.command
            ))),
        },
        Outcome::Failed { failure, partial } => {
            let detail = partial
                .as_ref()
                .and_then(|out| first_stderr_line(&out.stderr))
                .unwrap_or_else(|| match failure.kind {
                    FailureKind::Wait => format!(
                        "formatter `{}` timed out after {}s",
                        resolved.command,
                        input.deadline.as_secs().max(1)
                    ),
                    FailureKind::Spawn => {
                        format!("formatter `{}`: {}", resolved.command, failure.message)
                    }
                    _ => format!("formatter `{}`: {}", resolved.command, failure.message),
                });
            make(FormatOutcome::Failed(detail))
        }
        Outcome::Cancelled(_) => make(FormatOutcome::Failed("format cancelled".into())),
    }
}

fn document_language(editor: &Editor, document: DocumentId) -> Option<String> {
    let doc = editor.world.docs.get(document)?;
    let path = doc.buf().path.as_deref()?;
    let spec = strop_syntax::languages::detect(path, None)?;
    Some(spec.name.to_owned())
}

/// Launch an external formatter check/run for the current document if a host
/// `LspHostPort` is installed and the document has a known language. Returns
/// `true` when an async external format ticket was launched.
pub(crate) fn request_format(editor: &mut Editor, save: Option<SaveAfterFormat>) -> bool {
    let document = editor.current();
    let Some(doc) = editor.world.docs.get(document) else {
        return false;
    };
    if !matches!(doc.source, super::document::DocumentSource::File) {
        return false;
    }
    if !editor.scheduler.lsp_host.is_available() {
        return false;
    }
    let Some(language) = document_language(editor, document) else {
        return false;
    };
    let file_path = doc.buf().path.as_ref().map(|p| editor.world.cwd.join(p));
    let directory = file_path
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| editor.world.cwd.clone());
    let revision = doc.buf().revision();
    let text = doc.buf().text().to_string();

    if let Some(prev) = editor.files.io.external_format.take() {
        editor.end_engine_ticket(
            prev.ticket,
            &Outcome::<()>::Cancelled(strop_core::worker::CancelReason::Superseded),
        );
    }

    let id = match editor.scheduler.issue(
        crate::effect::Scope::Document(document),
        crate::effect::Class::Read,
    ) {
        Ok(issued) => issued.id,
        Err(err) => {
            editor.world.message = err.message;
            return false;
        }
    };

    let xdg = editor.scheduler.lsp_host.xdg_path();
    let state_dir = editor.world.state_dir.clone();
    let input = WorkerInput {
        ticket: id,
        document,
        revision,
        language,
        file_path,
        directory,
        cwd: editor.world.cwd.clone(),
        xdg,
        state_dir,
        text,
        deadline: editor.files.io.format_deadline,
        lsp_host: editor.scheduler.lsp_host.clone(),
        process_port: editor.process_port(),
        local_fs: editor.files.filesystem.local().clone(),
    };
    editor.files.io.external_format = Some(PendingExternalFormat { ticket: id, save });
    let tx = editor.files.io.tx.clone();
    let cancelled = FormatResult {
        ticket: id,
        document,
        revision,
        outcome: FormatOutcome::Failed("format cancelled".into()),
    };
    let job = crate::effect::EngineJob::worker(
        "format.external",
        &(document, revision),
        "strop-format-external",
        move |outcome| {
            let result = match outcome {
                Outcome::Success(result) => result,
                Outcome::Cancelled(_) => cancelled,
                Outcome::Failed { failure, .. } => FormatResult {
                    outcome: FormatOutcome::Failed(failure.message),
                    ..cancelled
                },
            };
            tx.deliver_format(result);
        },
        move |tok| Outcome::Success(run_external_format(input, &tok)),
    )
    .key_only();
    editor.launch_engine_job(id, job);
    true
}

fn finish_save_after_format(editor: &mut Editor, save: SaveAfterFormat, warning: Option<String>) {
    let admitted = editor.request_save_document(save.document, None, save.force, save.close);
    if let Some(warning) = warning {
        if admitted {
            editor
                .files
                .io
                .format_warnings
                .insert(save.document, warning);
        } else {
            editor
                .world
                .message
                .push_str(&format!(" — format warning: {warning}"));
        }
    }
}

/// Apply or drop the completed external formatter result on the main thread.
pub(crate) fn handle_format_result(editor: &mut Editor, result: FormatResult) {
    let outcome_status: Outcome<()> = Outcome::Success(());
    if !editor.end_engine_ticket(result.ticket, &outcome_status) {
        return;
    }
    let pending = editor
        .files
        .io
        .external_format
        .take_if(|p| p.ticket == result.ticket);
    let Some(pending) = pending else {
        return;
    };

    let current_rev = editor
        .world
        .docs
        .get(result.document)
        .map(|d| d.buf().revision());
    if current_rev != Some(result.revision) {
        if pending.save.is_some() {
            editor.world.message =
                "write not started: source changed while formatting — repeat :w to save newer edits"
                    .into();
        }
        return;
    }

    match result.outcome {
        FormatOutcome::NoExternalFormatter => match pending.save {
            Some(save) => {
                if editor.current() == save.document && editor.lsp_format_available() {
                    let before = editor.lsp_state.navigation;
                    editor.lsp_format();
                    if let Some(request) = editor
                        .lsp_state
                        .navigation
                        .filter(|req| Some(*req) != before)
                    {
                        editor.lsp_state.after_format =
                            Some(super::lsp::state::AfterFormat::Save {
                                document: save.document,
                                close: save.close,
                                force: save.force,
                                request,
                            });
                        return;
                    }
                }
                editor.request_save_document(save.document, None, save.force, save.close);
            }
            None => editor.lsp_format(),
        },
        FormatOutcome::Formatted(new_text) => {
            let old_text = editor
                .world
                .docs
                .get(result.document)
                .map(|d| d.buf().text().to_string())
                .unwrap_or_default();
            if let Some((start, end, replacement)) = minimal_changed_lines(&old_text, &new_text) {
                let target = result.document;
                let base = result.revision;
                editor.step(target, |ed, _step| {
                    let _ = ed.apply(
                        target,
                        base,
                        vec![Replacement::new(Range::charwise(start, end), replacement)],
                        false,
                    );
                });
                if pending.save.is_none() {
                    editor.world.message = "formatted".into();
                }
            } else if pending.save.is_none() {
                editor.world.message = "formatted (no changes)".into();
            }
            if let Some(save) = pending.save {
                finish_save_after_format(editor, save, None);
            }
        }
        FormatOutcome::Untrusted { project_root } => {
            let msg = format!(
                "formatter in {project_root}/.strop/languages.toml not run — :trust to allow project commands"
            );
            if let Some(save) = pending.save {
                finish_save_after_format(editor, save, Some(msg));
            } else {
                editor.world.message = msg;
            }
        }
        FormatOutcome::Failed(reason) => {
            if let Some(save) = pending.save {
                finish_save_after_format(editor, save, Some(reason));
            } else {
                editor.world.message = reason;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_changed_lines_returns_none_for_equal_text() {
        assert_eq!(minimal_changed_lines("a\nb\n", "a\nb\n"), None);
    }

    #[test]
    fn minimal_changed_lines_isolates_middle_change() {
        let old = "first\nold line\nlast\n";
        let new = "first\nnew line\nlast\n";
        let (start, end, rep) = minimal_changed_lines(old, new).expect("diff");
        assert_eq!(&old[start..end], "old line\n");
        assert_eq!(rep, "new line\n");
    }

    #[test]
    fn expand_formatter_args_substitutes_file_and_refuses_unnamed() {
        let args = vec![
            "format".into(),
            "--stdin-filename".into(),
            "{file}".into(),
            "-".into(),
        ];
        assert!(expand_formatter_args(&args, None).is_err());
        let expanded =
            expand_formatter_args(&args, Some(Path::new("/proj/app.py"))).expect("expanded");
        assert_eq!(
            expanded,
            vec![
                OsString::from("format"),
                OsString::from("--stdin-filename"),
                OsString::from("/proj/app.py"),
                OsString::from("-"),
            ]
        );
    }
}
