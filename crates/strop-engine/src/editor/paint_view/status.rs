//! The modeline's data: everything the bottom row can show, derived from
//! the `Editor` so that `strop-view` only lays it out and styles it.

use strop_core::layout::printable_text;

use strop_paint::{Chip, ChipTone, StatusLine};

use super::super::{Editor, LspPhase, Mode, Surface};

pub(super) fn status_line(editor: &Editor) -> StatusLine {
    let buf = editor.buf();
    let terminal_label = terminal_label(editor);
    let terminal = terminal_label.is_some();
    let (dir, name, terminal_folder) = match terminal_label {
        Some((program, folder)) => (String::new(), program, Some(folder)),
        None => {
            let (dir, name) = file_display(editor);
            (dir, name, None)
        }
    };
    let visual_lines = matches!(
        editor.mode(),
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock
    )
    .then(|| {
        let (first, last) = super::super::visual::verbs::selected_lines(editor);
        last.saturating_sub(first).saturating_add(1)
    });
    let (errors, warnings) = editor.diag_counts(editor.current());
    let cursors = editor.sels().count();
    let commit = historical_commit(editor);
    let namespace = editor
        .terminal_launch_location(editor.current())
        .and_then(|l| l.filesystem.endpoint())
        .or_else(|| editor.remote_endpoint())
        .map(|endpoint| format!("ssh:{}", endpoint.host()))
        .unwrap_or_default();
    let git_context = match commit {
        Some(sha) => format!("@{}", sha.get(..8).unwrap_or(sha)),
        None if namespace.is_empty() => editor
            .git()
            .and_then(|git| git.head_branch.clone())
            .unwrap_or_default(),
        None => String::new(),
    };
    let indent = editor.indentation_at(editor.current(), editor.head());
    let config = editor.config();
    // A folder has no indentation; its slot carries the listing's own
    // readout (`27 items`, `3 of 9 · filter rs`).
    let indent = if let Some(summary) = editor.directory_summary() {
        summary
    } else if terminal || (indent.width == config.tab_size && indent.style == config.indent_style) {
        String::new()
    } else {
        indent.label()
    };
    let rec = match editor.recording() {
        Some(register) => format!("rec @{register}"),
        None if terminal && editor.terminal_capture_enabled() => "REC".to_owned(),
        None => String::new(),
    };
    StatusLine {
        mode_chip: chip(editor),
        rec: printable(rec),
        git_context: printable(git_context),
        namespace: printable(namespace),
        worktree_dirty: !terminal
            && commit.is_none()
            && (!editor.hunks().is_empty() || editor.hunks_untracked()),
        staged_mark: !terminal && commit.is_none() && !editor.staged_hunks().is_empty(),
        dir: printable(dir),
        name: printable(name),
        dirty: buf.is_dirty() || editor.collection_unsaved(editor.current()),
        readonly: buf.readonly && !terminal,
        multicursor: (cursors > 1).then(|| format!("{cursors}×")),
        scope: help_section(editor).or_else(|| {
            editor.scope_path().map(|path| {
                let names = path.names().map(|name| printable(name.to_owned()));
                (names.collect(), path.slot)
            })
        }),
        spec: printable(spec(editor)),
        visual_lines,
        terminal: terminal_folder.map(|folder| {
            Box::new(strop_paint::TerminalStatus {
                folder,
                phase: editor
                    .terminal_phase(editor.current())
                    .filter(|phase| !phase.live())
                    .map(phase_label),
            })
        }),
        // Refusals remain in feedback and `:explain`, not on every frame.
        failed_servers: editor
            .lsp_statuses()
            .filter(|s| s.phase == LspPhase::Failed)
            .count(),
        errors,
        warnings,
        line: buf.line_of(editor.head()).saturating_add(1),
        col: buf.col_of(editor.head()).saturating_add(1),
        lines: buf.last_content_line().saturating_add(1),
        search: (!terminal).then(|| editor.search_position()).flatten(),
        indent,
    }
}

fn printable(text: String) -> String {
    printable_text(text).into_owned()
}

/// The chip's label and colour family: which surface owns the keys.
pub fn chip(editor: &Editor) -> Chip {
    let typing = |normal: bool| {
        if normal {
            ChipTone::Normal
        } else {
            ChipTone::Insert
        }
    };
    let (label, tone) = if let Some(glue) = editor.picker() {
        (
            picker_label(glue.picker.kind),
            typing(glue.picker.input_normal()),
        )
    } else if let Some(sigil) = editor.cmdline_sigil() {
        let label = match sigil {
            ':' => "COMMAND",
            '|' => "PIPE",
            _ => "SEARCH",
        };
        (label, ChipTone::Insert)
    } else if editor.terminal_input_active() {
        // TERMINAL is its own mode (0090 §4); NORMAL on a terminal buffer is
        // plain NORMAL.
        ("TERMINAL", ChipTone::Terminal)
    } else if editor.cmdline().is_open()
        || !editor.walker().prefix_display().is_empty()
        || !editor.walker().state.empty()
    {
        ("PENDING", ChipTone::Pending)
    } else {
        (
            editor.mode().chip(),
            match editor.mode() {
                Mode::Normal => ChipTone::Normal,
                Mode::Insert => ChipTone::Insert,
                Mode::Visual | Mode::VisualLine | Mode::VisualBlock => ChipTone::Visual,
            },
        )
    };
    Chip { label, tone }
}

fn picker_label(kind: strop_picker::Kind) -> &'static str {
    use strop_picker::Kind;
    match kind {
        Kind::Files => "FILES",
        Kind::Buffers => "BUFFERS",
        Kind::Search => "SEARCH",
        Kind::Symbols | Kind::WorkspaceSymbols => "SYMBOLS",
        Kind::Diagnostics => "DIAG",
        Kind::Jumps => "JUMPS",
        Kind::Theme => "THEME",
        Kind::Branches => "BRANCHES",
        Kind::Locations => "LOCS",
        Kind::RemoteHosts | Kind::RemoteAddress => "REMOTE",
        Kind::TabSize => "TAB SIZE",
        Kind::Actions => "ACTIONS",
    }
}

/// The grammar footer: what the pending keys will do (0001 §4). A live
/// preview (or its query error) beats the free pending line, which beats the
/// walker's structural state. Messages are not grammar state.
pub(super) fn spec(editor: &Editor) -> String {
    if editor.terminal_phase(editor.current()).is_some() {
        return if editor.cmdline().is_open() {
            editor.cmdline().text().to_owned()
        } else {
            String::new()
        };
    }
    let preview = match editor.preview() {
        Ok(Some((_, spec))) => Some(spec),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    preview
        .or_else(|| {
            editor
                .preview_is_resolving()
                .then(|| "preview resolving…".into())
        })
        .or_else(|| {
            (!editor.walker().prefix_display().is_empty() || !editor.walker().state.empty())
                .then(|| editor.walker().display())
        })
        .unwrap_or_default()
}

/// The address is still the buffer identity. The row names the launch,
/// never a title or working directory reported by an untrusted child.
pub(super) fn terminal_label(editor: &Editor) -> Option<(String, String)> {
    editor
        .terminal_document(editor.current())
        .map(terminal_parts)
}

pub(crate) fn terminal_parts(terminal: &crate::editor::TerminalDocument) -> (String, String) {
    let command = terminal.program.split_whitespace().next().unwrap_or("sh");
    let name = std::path::Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(command);
    let folder = terminal
        .launch
        .path
        .file_name()
        .unwrap_or_else(|| terminal.launch.path.as_os_str());
    (
        printable(name.to_owned()),
        printable(format!("in {}", folder.to_string_lossy())),
    )
}

fn phase_label(phase: &strop_terminal::model::Phase) -> &'static str {
    use strop_terminal::model::Phase;
    match phase {
        Phase::Starting => "starting",
        Phase::Running => "running",
        Phase::Closing => "closing",
        Phase::Exited { .. } => "exited",
        Phase::Failed(_) => "failed",
    }
}

/// In help the breadcrumb slot names the section the cursor is in (0112 §5,
/// the 0107 slot), sized to the longest name so the row holds still while
/// the cursor moves.
fn help_section(editor: &Editor) -> Option<(Vec<String>, usize)> {
    let page = editor.help_page(editor.current())?;
    let buf = editor.buf();
    let line = buf.line_of(editor.head());
    let column = editor.head().saturating_sub(buf.line_start(line));
    let tab = page.tabs.get(page.tab_at(line, column))?;
    let slot = page
        .tabs
        .iter()
        .map(|tab| super::super::scope_cells(tab.title))
        .max()?;
    Some((vec![tab.title.to_owned()], slot))
}

/// A historical view names its captured commit, not today's worktree branch.
fn historical_commit(editor: &Editor) -> Option<&str> {
    match editor.surface() {
        Some(Surface::ChangedFiles { files, .. }) => Some(files.sha()),
        Some(Surface::Diff {
            commit: Some(commit),
            ..
        }) => Some(&commit.sha),
        _ => None,
    }
}

/// The file group's text: the workspace-relative native path, split so the
/// filename — the part that must survive truncation — can be emphasized over
/// its directory. Paths are relativized against their selected project root;
/// anything outside keeps its absolute form. Virtual buffers keep their
/// display name; a pathless, nameless buffer is the scratch.
fn file_display(editor: &Editor) -> (String, String) {
    if let Some(directory) = editor.directory() {
        // `crates/strop-engine/` splits as `crates/` + `strop-engine/`.
        let label = editor.folder_label(&directory.location);
        let body = label.strip_suffix('/').unwrap_or(&label);
        let split = body.rfind('/').map_or(0, |slash| slash.saturating_add(1));
        return (
            label.get(..split).unwrap_or_default().to_owned(),
            label.get(split..).unwrap_or_default().to_owned(),
        );
    }
    if let Some(file) = editor.remote_file() {
        let directory = file.path().parent().map_or_else(String::new, |parent| {
            let mut directory = parent.display().to_string();
            if !directory.ends_with('/') {
                directory.push('/');
            }
            directory
        });
        let name = file
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return (directory, name);
    }
    let buf = editor.buf();
    let path = match editor.surface() {
        Some(Surface::Diff {
            commit: Some(commit),
            ..
        }) => Some(commit.current.as_path()),
        _ => buf.path.as_deref(),
    };
    let Some(path) = path else {
        return (
            String::new(),
            buf.name.as_deref().unwrap_or("[scratch]").to_owned(),
        );
    };
    let root = editor
        .workspace_root_path(&strop_workspace::Filesystem::Local, path)
        .unwrap_or(editor.cwd());
    let relative = path
        .strip_prefix(root)
        .ok()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(path);
    let Some(name) = relative.file_name() else {
        return (String::new(), relative.to_string_lossy().into_owned());
    };
    let mut directory = relative
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(String::new, |parent| parent.to_string_lossy().into_owned());
    if !directory.is_empty() {
        directory.push(std::path::MAIN_SEPARATOR);
    }
    (directory, name.to_string_lossy().into_owned())
}
