//! The terminal's test seam: what a test that drives a real session from outside the
//! engine (`strop-server/tests/terminal_pty.rs`, #532) needs from the private state.
use super::*;
use crate::editor::test_support::PATIENCE;

/// Drive the real service loop until `condition` holds. It waits for the
/// session channel itself, so there is no polling interval and no deadline to
/// miss on a loaded machine; what it cannot wait out is a condition no live
/// session can still make true, which fails with the editor state attached
/// (a hung child is the test runner's to stop).
pub(in crate::editor) fn wait_terminal_until(
    editor: &mut Editor,
    condition: impl Fn(&Editor) -> bool,
    what: &str,
) {
    loop {
        while let Some(delivery) = editor.recv_terminal(std::time::Duration::ZERO) {
            editor.handle_delivery(delivery);
        }
        if condition(editor) {
            return;
        }
        assert!(
            editor
                .terminals
                .entries
                .values()
                .any(|entry| entry.phase.live()),
            "terminal never reached {what}, and no session is left to get there: {}",
            editor.message
        );
        let delivery = editor
            .recv_terminal(PATIENCE)
            .expect("the session channel stays open while the editor lives");
        editor.handle_delivery(delivery);
    }
}

/// After `finish_background_work`: serve terminal deliveries until nothing is
/// pending, or `timeout` passes.
pub(in crate::editor) fn settle_terminals(
    editor: &mut Editor,
    timeout: std::time::Duration,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + timeout;
    while editor.async_pending() {
        let Some(delivery) =
            editor.recv_terminal(deadline.saturating_duration_since(std::time::Instant::now()))
        else {
            let entries: Vec<_> = editor
                .terminals
                .entries
                .values()
                .map(|entry| (entry.phase.clone(), entry.service.is_some()))
                .collect();
            return Err(format!("terminal never settled: {entries:?}"));
        };
        editor.handle_delivery(delivery);
    }
    Ok(())
}

/// Whether the session's service has attached: `None` for an unknown session.
pub(in crate::editor) fn terminal_attached(
    editor: &Editor,
    session: strop_terminal::model::SessionId,
) -> Option<bool> {
    Some(editor.terminals.entries.get(&session)?.service.is_some())
}

/// Whether the session is known and no longer live.
pub(in crate::editor) fn terminal_ended(
    editor: &Editor,
    session: strop_terminal::model::SessionId,
) -> bool {
    editor
        .terminals
        .entries
        .get(&session)
        .is_some_and(|entry| !entry.phase.live())
}

pub(in crate::editor) fn terminal_count(editor: &Editor) -> usize {
    editor.terminals.entries.len()
}

/// No ticket is held by a running job.
pub(in crate::editor) fn scheduler_idle(editor: &Editor) -> bool {
    editor.scheduler.handles.is_empty()
}

/// Burn one ticket identifier, so a test can show a session's number is its own.
pub(in crate::editor) fn allocate_ticket_id(editor: &mut Editor) {
    editor.scheduler.ids.allocate().unwrap();
}

/// The text area's height, as a frontend's first resize sets it.
pub(in crate::editor) fn seam_set_view_rows(editor: &mut Editor, rows: usize) {
    editor.view_rows = rows;
}

/// Leave the focused pane's keys to the editor, not the session.
pub(in crate::editor) fn seam_release_terminal_input(editor: &mut Editor) {
    editor.view_mut().terminal_input = false;
}

/// `:bd` on the current buffer, without going through the command line.
pub(in crate::editor) fn seam_close_buffer(editor: &mut Editor, force: bool) -> bool {
    editor.close_buffer(force)
}

/// The label the buffer list shows for `document`.
pub(in crate::editor) fn seam_document_label(
    editor: &Editor,
    document: DocumentId,
    directory: &std::path::Path,
) -> String {
    editor.doc(document).label(directory).into_owned()
}

/// The panes: their count, the focused one, the layout outline and the first pane's document.
pub(in crate::editor) fn seam_panes(editor: &Editor) -> (usize, usize, String, DocumentId) {
    (
        editor.panes.len(),
        editor.active_pane,
        editor.layout().outline().to_string(),
        editor.panes[0].doc,
    )
}
