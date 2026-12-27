# Completion focus (#1042)

`completion::Session` owns the candidates. Presentation borrows them and the engine projects the visible rows, documentation and [keys](bottom-row.md). The card does not choose, resolve or edit anything.

- The first row is suggested, not chosen. It may own a generation for documentation and resolve, never for editing. Its dim bar and the name in `ctrl-y accept NAME` refer to the same row. With no candidate or an unsupported candidate, do not advertise acceptance. A pending provider is not a candidate.
- `Ctrl-Y` explicitly chooses and accepts the first suggestion if nothing else was chosen. `Enter` and commit characters require a deliberate choice: otherwise they are ordinary input. `Tab` chooses the first row, then cycles; `Shift-Tab` starts at the last. Movement keys choose without preview. A chosen identity cannot silently move to another edit.
- Keep existing guarded, reversible Tab preview. Only view-targeted word plans preview. Language-server items are source edits: Tab chooses and prepares documentation without inserting them. A server binding synchronized to a live preview cannot revoke the inverse. Re-synchronize after the revert and check ownership before any subsequent edit. `Ctrl-E` restores the typed prefix and dismisses the menu. A preview's caret position is not the start of its popup: measure the displayed prefix separately from the typed text.
- The active language item owns its documentation. Prepare it off the input path even before the first Tab. A reply for a dismissed session or earlier focus cannot restore the menu or replace the current documentation. A language item's signature can be in its label, label details or detail; avoid repeating the name. Keep provider identity in the model rather than in a painted column.

## Checks

The completion engine tests distinguish the suggested row, explicit selection, newline and commit characters. The scripted server and PTY tests exercise the displayed menu and key row, including dismissal and late replies. The [card](under-line.md) owns its size, not the editing rules.
