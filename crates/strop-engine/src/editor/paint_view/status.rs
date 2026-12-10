//! The modeline's data: everything the bottom row can show, derived from
//! the `Editor` so that `strop-view` only lays it out and styles it.

use strop_core::layout::printable_text;

use super::super::{Editor, LspPhase, Mode, Surface};

/// Everything the status row can show. Text is already sanitized to
/// printable cells; which part gives way under pressure is the painter's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    /// Which surface owns the keys, as the chip names it.
    pub mode_chip: Chip,
    /// `REC` while a terminal captures, `REC @a` while a macro records.
    pub rec: String,
    /// Branch or historical commit identity.
    pub git_context: String,
    /// Unstaged or untracked changes (`*`).
    pub worktree_dirty: bool,
    /// Staged changes (`+`).
    pub staged_mark: bool,
    /// Source identity, not optional Git context.
    pub namespace: String,
    /// Secondary context, trailing separator kept.
    pub dir: String,
    /// The part that must survive truncation.
    pub name: String,
    pub dirty: bool,
    pub readonly: bool,
    /// `3×`, without its leading pad.
    pub multicursor: Option<String>,
    /// The breadcrumb's names, outermost first, and its slot's cells; `None`
    /// where the buffer has no symbol list.
    pub scope: Option<(Vec<String>, usize)>,
    /// The grammar footer (pending operator, live preview spec, walker state).
    pub spec: String,
    /// Terminal keycap hints, whole chords only.
    pub hints: Vec<(String, &'static str)>,
    /// Terminal attention badges (`exited`, `failed`).
    pub attention: Vec<&'static str>,
    pub services: Option<ServiceBadge>,
    pub errors: usize,
    pub warnings: usize,
    pub line: usize,
    pub col: usize,
    /// The last line's number: the line field's width.
    pub lines: usize,
    pub percent: Option<usize>,
    /// Current and total matches.
    pub search: Option<(usize, usize)>,
    /// `Spaces:2`, only when it differs from the configured default.
    pub indent: String,
}

/// The mode chip: its label and which colour family it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    pub label: &'static str,
    pub tone: ChipTone,
}

/// The colour family of a chip; the painter maps it to a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipTone {
    Accent,
    Insert,
    Terminal,
    Pending,
    Mode(Mode),
}

/// The language-service badge: a failed or refused service, with its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceBadge {
    pub text: String,
    pub phase: LspPhase,
}

/// The status row of `editor`; `None` when there is no pane or the command
/// line has the row.
pub fn status_line(editor: &Editor) -> Option<StatusLine> {
    if editor.panes().is_empty() || (!editor.picker_open() && editor.cmdline_sigil().is_some()) {
        return None;
    }
    let buf = editor.buf();
    let (dir, name) = file_display(editor);
    let terminal_input = editor.terminal_input_active();
    let terminal = editor.terminal_document(editor.current()).is_some();
    let (line, col) = if terminal_input {
        editor
            .terminal_frame(editor.current())
            .map_or((1, 1), |frame| {
                (
                    usize::from(frame.cursor.row).saturating_add(1),
                    usize::from(frame.cursor.column).saturating_add(1),
                )
            })
    } else {
        (
            buf.line_of(editor.head()).saturating_add(1),
            buf.col_of(editor.head()).saturating_add(1),
        )
    };
    // The percentage's denominator is content lines: a trailing newline's
    // phantom row is not somewhere you can be 75% down of — the last
    // content row reports 100 (0032).
    let content = buf.last_content_line().saturating_add(1);
    let percent = if content <= 1 {
        100
    } else {
        line.saturating_mul(100)
            .checked_div(content)
            .unwrap_or(100)
            .min(100)
    };
    let (errors, warnings) = editor.diag_counts(editor.current());
    let cursors = editor.sels().count();
    let commit = historical_commit(editor);
    // A terminal's `term://` name already carries its directory or endpoint:
    // no separate namespace chip.
    let namespace = if terminal {
        String::new()
    } else {
        editor
            .remote_endpoint()
            .map(|endpoint| format!("ssh:{}", endpoint.host()))
            .unwrap_or_default()
    };
    let git_context = match commit {
        Some(sha) => format!("@{}", sha.get(..8).unwrap_or(sha)),
        None if namespace.is_empty() => editor
            .git()
            .and_then(|git| git.head_branch.clone())
            .unwrap_or_default(),
        None => String::new(),
    };
    let (hints, attention) = if terminal {
        terminal_hints(editor)
    } else {
        (Vec::new(), Vec::new())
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
        Some(register) => format!("REC @{register}"),
        None if terminal && editor.terminal_capture_enabled() => "REC".to_owned(),
        None => String::new(),
    };
    Some(StatusLine {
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
        readonly: buf.readonly && !terminal_input && !terminal,
        multicursor: (cursors > 1).then(|| format!("{cursors}×")),
        scope: help_section(editor).or_else(|| {
            editor.scope_path().map(|path| {
                let names = path.names().map(|name| printable(name.to_owned()));
                (names.collect(), path.slot)
            })
        }),
        spec: printable(spec(editor)),
        hints,
        attention,
        services: service_badge(editor),
        errors,
        warnings,
        line,
        col,
        lines: if terminal_input { line } else { content },
        percent: (!terminal).then_some(percent),
        search: (!terminal).then(|| editor.search_position()).flatten(),
        indent,
    })
}

fn printable(text: String) -> String {
    printable_text(text).into_owned()
}

/// The chip's label and colour family: which surface owns the keys.
pub fn chip(editor: &Editor) -> Chip {
    let typing = |normal: bool| {
        if normal {
            ChipTone::Accent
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
        (editor.mode().chip(), ChipTone::Mode(editor.mode()))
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
        Kind::TabSize | Kind::Actions => "PICKER",
    }
}

/// The grammar footer: what the pending keys will do (0001 §4). A live
/// preview (or its query error) beats the free pending line, which beats the
/// walker's structural state. Messages are not grammar state.
fn spec(editor: &Editor) -> String {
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

/// Terminal panes: the one escape chord while the child owns the keys (rule
/// 10: whole chords), and the phase once the session has ended. NORMAL on a
/// live terminal is plain NORMAL — no hints (0090 §4).
fn terminal_hints(editor: &Editor) -> (Vec<(String, &'static str)>, Vec<&'static str>) {
    let Some(phase) = editor.terminal_phase(editor.current()) else {
        return (Vec::new(), Vec::new());
    };
    let mut hints = Vec::new();
    let mut attention = Vec::new();
    if editor.terminal_prefix_hint().is_some() {
        // the escape chord pends: name its completion and the fallthrough
        hints.push(("ctrl-n".to_owned(), "NORMAL"));
        hints.push(("any other key".to_owned(), "sends to child"));
    } else if editor.terminal_input_active() {
        hints.push(("ctrl-\\ ctrl-n".to_owned(), "NORMAL"));
    } else if !phase.live() {
        attention.push(phase_label(phase));
    }
    (hints, attention)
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

/// A `LSP!` badge only when a service has failed, `LSP?` when one was
/// refused, a count when several did — and nothing while services start or
/// run (0088 §2 rule 4, U3).
fn service_badge(editor: &Editor) -> Option<ServiceBadge> {
    let mut failed = 0usize;
    let mut refused = 0usize;
    for status in editor.lsp_statuses() {
        match status.phase {
            LspPhase::Failed => failed = failed.saturating_add(1),
            LspPhase::Refused => refused = refused.saturating_add(1),
            LspPhase::Starting | LspPhase::Ready => {}
        }
    }
    let (mark, count, phase) = if failed > 0 {
        ("LSP!", failed, LspPhase::Failed)
    } else if refused > 0 {
        ("LSP?", refused, LspPhase::Refused)
    } else {
        return None;
    };
    Some(ServiceBadge {
        text: if count == 1 {
            mark.to_owned()
        } else {
            format!("{mark}{count}")
        },
        phase,
    })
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
    if editor.terminal_document(editor.current()).is_some() {
        // `term://{cwd}//{N}:{program}` — the buffer's own name is the whole
        // identity; the launch directory is inside it.
        return (
            String::new(),
            editor
                .doc(editor.current())
                .label(editor.cwd())
                .into_owned(),
        );
    }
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
