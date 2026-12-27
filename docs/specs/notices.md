# Messages with keys

The [A10](../rfcs/2026-12-25-next-release-design/shared.md#a10-typed-status-messages-with-key-hints) part of `E-status` (#501 group 3a). A message can carry its own hints, right-hand detail and second line. `Editor::say(Notice)` sets the ordinary message and remembers its presentation in the feedback store. The kind uses the same vocabulary as the paint value. This does not migrate unrelated message writers or change the lifetime of retained feedback.

- `echo_view` borrows the current message and only the notice whose text equals it. New key input clears both. A plain message takes precedence over retained feedback, then I/O. Terminal input suppresses the echo. A picker suppresses underlying feedback and shows only a notice issued by that exact picker, such as the result of closing a buffer. A staging instruction is still conditional on the live conflict and selected file.
- A jump [trail](jump-trail.md) notice uses `‹` and ordinary text ink. Its distance and remaining places come from the same walk as the list. Fit the reverse motion and list keys as whole hints.
- Retained feedback supplies `space a actions` when actions exist or `:explain why` otherwise. The painter never infers a command from a glyph. Failed commands retain error ink and `:messages` classification without inheriting recovery actions.
- External disk divergence on a dirty buffer emits a warning notice naming the file and both ways out (`:e! take the disk` at rank 0, `:w! keep yours` at rank 1) when the buffer is current. Deleted-on-disk buffers emit their own warning (`was deleted on disk; your buffer is kept`) with `:w! write it back` and `:bd! drop buffer`. The document keeps the divergence state across unrelated messages until a committed save or reload clears it, so a later refused `:w` repeats the same typed notice and `:explain` describes both ways out. Clean buffers reload silently (`reloaded — changed on disk`).
- Wrap text at full body width, reserving a row for a second line if present, at most three rows altogether. Only spare cells on the last visible row may carry right-aligned detail and hints. Use [bottom-row](bottom-row.md) fitting: whole hints, compact labels, drop highest ranks first. Clear each row before painting it. Keep the active caret visible.

| ID | Statement | Held by |
|---|---|---|
| STATUS-1 | A hint is never shown beside text it was not created with. | `strop-engine` feedback tests; `strop-view` echo tests |
| STATUS-2 | Existing `Editor::message()` text and failure classification survive projection. | `strop-engine` feedback and Ex tests |
| STATUS-3 | No hint cuts the message or inherits the underlying pane's style. | `strop-view` echo grid tests and `strop-paint` key-row tests |
| STATUS-4 | A dirty or deleted buffer that diverged on disk keeps its state across unrelated messages, repeats its typed notice on refused `:w`, and explains both ways out in `:explain`. | `strop-engine` notify/save/explain tests; conformance scenario `changed-on-disk` |
