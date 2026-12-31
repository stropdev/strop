//! The commit browser and a file's history (`Space g l`, `Space g h`,
//! the line-range history): one streamed job per surface. Rows arrive
//! in pages and are only ever appended, in git's order, so no row above
//! the cursor moves (0101 §2.2). The first page replaces `loading log…`.
//! A page whose graph or sha is wider than any before re-pads the rows
//! above it so the columns stay aligned (0100 §4.3); their lines and the
//! cursor's row stay put.

use std::time::Duration;

use strop_core::id::DocumentId;
use strop_core::worker::{CancelReason, Completion, FailureKind, Outcome, Ticket};
use strop_git::log::LogRow;
use strop_git::{GitExec, HistoryEnd, HistoryRead};

use super::log_text::{self, LogColumns};
use super::{jobs, Surface};
use crate::editor::Editor;
use crate::reducers::git::types::{GitJob, LogDone, LogKey, LogRequest};
use crate::world::trace;

/// The most commits a history surface lists.
const HISTORY_ROWS: usize = 200;
/// The first page goes out once this many rows are in…
const FIRST_PAGE_ROWS: usize = 50;
/// …or this much time has passed; later pages at this interval.
const PAGE_INTERVAL: Duration = Duration::from_millis(30);

/// Collects rows on the worker and posts them onto the event loop in
/// pages; what is left when git exits goes in the final completion.
struct Pager {
    tx: super::GitTx,
    ticket: Ticket<LogKey>,
    started: strop_core::clock::Stopwatch,
    last: Option<strop_core::clock::Stopwatch>,
    rows: Vec<LogRow>,
}

impl Pager {
    fn take(&mut self, mut rows: Vec<LogRow>) {
        self.rows.append(&mut rows);
        let due = match &self.last {
            None => self.rows.len() >= FIRST_PAGE_ROWS || self.started.elapsed() >= PAGE_INTERVAL,
            Some(last) => last.elapsed() >= PAGE_INTERVAL,
        };
        if due && !self.rows.is_empty() {
            let page = std::mem::take(&mut self.rows);
            self.tx.deliver(GitJob::LogPage(self.ticket.clone(), page));
            self.last = Some(self.started.restarted());
        }
    }
}

/// Open a history surface and start its read.
pub(super) fn open(
    editor: &mut Editor,
    file_scoped: bool,
    focus: Option<String>,
    range: Option<(usize, usize)>,
) {
    let Some(context) = editor.git_context().cloned() else {
        editor.world.message = "not a git repo".into();
        return;
    };
    // `git log -L` speaks file line numbers: a partial remote
    // window's lines are window-relative, and pretending they are
    // file coordinates would show the history of the WRONG lines
    // (0036: partial windows never masquerade as full-file Git
    // inputs).
    let repo = context.repo.clone();
    let file = if file_scoped {
        editor.current_buffer_rel(&repo)
    } else {
        None
    };
    // a file's history is named for its file (0100 §4.3)
    let name = match (&file, range) {
        (Some(file), Some((start, end))) => {
            format!("git log · {}:{start}-{end}", file.display())
        }
        (Some(file), None) => format!("git log · {}", file.display()),
        (None, _) => "git log".to_owned(),
    };
    editor.push_surface(
        Some(&name),
        ropey::Rope::from_str("loading log…"),
        Surface::CommitLog {
            rows: vec![],
            columns: LogColumns::default(),
            focus,
            return_to: None,
        },
    );
    // the new surface document owns its request; registration
    // happens before launch (replay contract)
    let doc = editor.current();
    let revision = editor.buf().revision();
    let key = LogKey {
        document: doc,
        revision,
        repo: repo.clone(),
    };
    let Some(ticket) = editor.git_ticket(key) else {
        return;
    };
    editor.git.log_requests.insert(
        doc,
        LogRequest {
            ticket: ticket.clone(),
            expected: revision,
            published: false,
        },
    );
    editor.trace_record(strop_core::trace::EventKind::JobStarted, || {
        serde_json::json!({
            "service":"git","request":"log",
            "target":if repo.is_remote() { "remote" } else { "local" },
            "document":{"slot":doc.index(),"generation":doc.generation()},
            "revision":revision.get(),
            "path":file.as_ref().map(|p|p.to_string_lossy()),
        })
    });
    let args = (ticket.clone(), file.clone().map(trace::NativePath), range);
    let client = editor.remote_client();
    let tx = editor.git.tx.clone();
    let clock = editor.git.work.clock.clone();
    let git = editor.git_service();
    let pager_ticket = ticket.clone();
    editor.launch_git_job(
        "git-log",
        "git.log",
        ticket,
        &args,
        GitJob::Log,
        move |cancel| {
            if cancel.is_cancelled() {
                return Outcome::Cancelled(CancelReason::Superseded);
            }
            let host = jobs::repo_host(&client, &repo, &cancel);
            let exec = match host.and_then(|host| {
                GitExec::for_target(&repo, host.as_ref()).map_err(|error| error.to_string())
            }) {
                Ok(exec) => exec,
                Err(error) => return Outcome::failed(FailureKind::Unavailable, error.to_string()),
            };
            let started = clock.stopwatch();
            let mut pager = Pager {
                tx,
                ticket: pager_ticket,
                started,
                last: None,
                rows: Vec::new(),
            };
            let read = HistoryRead {
                exec: &exec,
                cancel: &cancel,
                max: HISTORY_ROWS,
                file: file.as_deref(),
                range,
            };
            match git.read_history(&read, &mut |rows| pager.take(rows)) {
                Ok(end) => Outcome::Success(LogDone {
                    rows: pager.rows,
                    cut_short: end == HistoryEnd::CutShort,
                }),
                Err(error) => Outcome::failed(FailureKind::Exit, error.to_string()),
            }
        },
    );
}

/// The request a log result names, when it is still the one the
/// surface waits for and the surface is still at the revision the
/// request expects.
fn live_request(editor: &Editor, ticket: &Ticket<LogKey>) -> Option<LogRequest> {
    let doc = ticket.key.document;
    let request = editor
        .git
        .log_requests
        .get(&doc)
        .filter(|request| request.ticket == *ticket)?;
    // only the still-live CommitLog surface at the request's
    // revision accepts rows — a closed/recycled slot cannot
    editor
        .world
        .docs
        .get(doc)
        .is_some_and(|d| {
            d.buf().revision() == request.expected
                && matches!(d.surface_payload(), Some(Surface::CommitLog { .. }))
        })
        .then(|| request.clone())
}

pub(super) fn handle_page(editor: &mut Editor, ticket: Ticket<LogKey>, rows: Vec<LogRow>) {
    let Some(request) = live_request(editor, &ticket) else {
        trace::rejected(
            &*editor.scheduler.trace_sink,
            "git",
            "log page for a superseded request or surface",
        );
        return;
    };
    let doc = ticket.key.document;
    if !publish_rows(editor, doc, rows, request.published) {
        return;
    }
    let expected = editor.doc(doc).buf().revision();
    if let Some(request) = editor.git.log_requests.get_mut(&doc) {
        request.expected = expected;
        request.published = true;
    }
}

/// Land rows in the surface buffer: the first rows replace the
/// loading text, later ones are appended — unless they widen the
/// columns, when every row is spelled again at the new widths and the
/// cursor keeps its row. An empty successful log is a completed empty
/// list. Returns false when the buffer refused.
pub(crate) fn publish_rows(
    editor: &mut Editor,
    doc: DocumentId,
    rows: Vec<LogRow>,
    append: bool,
) -> bool {
    let shown = match editor.world.docs.get(doc).and_then(|d| d.surface_payload()) {
        Some(Surface::CommitLog { rows, columns, .. }) if append => Some((*columns, rows)),
        _ => None,
    };
    let before = shown.map_or_else(LogColumns::default, |(columns, _)| columns);
    let mut columns = before;
    columns.fit(&rows);
    let above = match shown {
        Some((_, above)) if columns.respells(before) => Some(log_text::text(above, columns)),
        _ => None,
    };
    let landed = if let Some(mut text) = above {
        text.push_str(&log_text::text(&rows, columns));
        let cursor_row = (editor.current() == doc).then(|| editor.buf().line_of(editor.head()));
        let landed = editor.replace_system(doc, &text);
        if let (Ok(()), Some(row)) = (&landed, cursor_row) {
            let at = editor.buf().line_start(row);
            editor.set_head(at);
        }
        landed
    } else if append {
        let text = log_text::text(&rows, columns);
        let end = editor.doc(doc).buf().len_bytes();
        editor.generate(doc, strop_core::Range::charwise(end, end), &text)
    } else {
        let mut text = log_text::text(&rows, columns);
        if text.is_empty() {
            text.push('\n');
        }
        editor.replace_system(doc, &text)
    };
    if let Err(error) = landed {
        trace::rejected(&*editor.scheduler.trace_sink, "git", "log publish failed");
        editor.world.message = format!("git log publish failed: {error}");
        return false;
    }
    let mut focus_row = None;
    if let Some(Some(Surface::CommitLog {
        rows: slot,
        columns: widths,
        focus,
        ..
    })) = editor
        .world
        .docs
        .get_mut(doc)
        .map(|d| d.surface_payload_mut())
    {
        *widths = columns;
        if !append {
            slot.clear(); // the first rows replace whatever the surface held
        }
        let before = slot.len();
        if let Some(found) = focus.as_deref().and_then(|sha| {
            rows.iter()
                .position(|row| row.sha() == Some(sha))
                .map(|row| before + row)
        }) {
            focus_row = Some(found);
            *focus = None;
        }
        slot.extend(rows);
    }
    if let Some(row) = focus_row {
        // the blame dive asked for this commit: land on it (only
        // when the browser is still what's being driven)
        if editor.current() == doc {
            let at = editor.doc(doc).buf().line_start(row);
            editor.set_head(at);
            editor.view_mut().view_top = row;
        }
    }
    true
}

/// Replace a log surface's loading text with a terminal status;
/// rows published by earlier pages go with the text they were. The
/// surface never shows "loading" forever.
fn publish_status(editor: &mut Editor, doc: DocumentId, status: &str) {
    if let Err(error) = editor.replace_system(doc, status) {
        trace::rejected(
            &*editor.scheduler.trace_sink,
            "git",
            "log status publish failed",
        );
        editor.world.message = format!("git log publish failed: {error}");
        return;
    }
    if let Some(Some(Surface::CommitLog { rows, columns, .. })) = editor
        .world
        .docs
        .get_mut(doc)
        .map(|d| d.surface_payload_mut())
    {
        rows.clear();
        *columns = LogColumns::default();
    }
}

pub(super) fn handle_completion(editor: &mut Editor, completion: Completion<LogKey, LogDone>) {
    let doc = completion.ticket.key.document;
    let live = live_request(editor, &completion.ticket);
    if editor
        .git
        .log_requests
        .get(&doc)
        .is_some_and(|request| request.ticket == completion.ticket)
    {
        editor.git.log_requests.remove(&doc);
        editor.scheduler.handles.remove(&completion.ticket.request);
    }
    let Some(request) = live else {
        trace::rejected(
            &*editor.scheduler.trace_sink,
            "git",
            "log request superseded, surface changed or closed",
        );
        return;
    };
    match completion.outcome {
        Outcome::Success(done) => {
            if !request.published || !done.rows.is_empty() {
                publish_rows(editor, doc, done.rows, request.published);
            }
            if done.cut_short && editor.current() == doc {
                editor.world.message = "git log stopped early: older commits may be missing".into();
            }
        }
        Outcome::Failed { failure, .. } => {
            publish_status(
                editor,
                doc,
                &format!("git log failed: {}\n", failure.message),
            );
            if !editor.world.docs.is_empty() && editor.current() == doc {
                editor.world.message = failure.message;
            }
        }
        Outcome::Cancelled(_) => publish_status(editor, doc, "git log cancelled\n"),
    }
}
