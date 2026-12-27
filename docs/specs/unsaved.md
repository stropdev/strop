# Leaving with unsaved work

[Round one, #1045](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1045-leaving-with-unsaved-work). A refusal must leave the user a way to keep the work. A switch is not a reload.

- Before a dirty document would be released, `:q` names it and gives a single [warning](notices.md): `src/ledger.rs has unsaved changes.` with `:wq save and quit` before `:q! discard`. `:qa` and a window close check the whole session including hidden changes. Name up to three affected buffers then count the rest. Offer `:wqa` and `:qa!` for all. Do not advertise an unwritable save as the solution for an unnamed draft, readonly file or folder edit. Never force a save. Fit hints as whole units, saving before discarding. Pane and tab closes that keep their documents, live terminals, unconfirmed changes, pending writes and explicit force keep their own rules.
- `:e file` is navigation, including `+N`. Keep the changed document and its history open. The normal open path checks ownership and identity, including an already-open target. An alias of the same file must not install disk text over dirty text. A bare `:e` means reload and refuses unsaved changes. Bare `:e!` explicitly discards by reloading. A named open is not permission to destroy a hidden document. Host drop/open retains the [bridge refusal](bridge.md).
- The recovery offer names the draft and shows its age and line additions/removals relative to the opened source. `e` and `esc` share one edit-anyway choice. Keep the changed-source warning and all four answers. `:recover` and `:explain` identify a checkpoint by age and draft count, not raw milliseconds. Time comes from stored capture milliseconds and the action's recorded tick; no clock read in the reducer or painter.
- Compare immutable file and draft snapshots off the input path. Do not delay the choice, send draft content to the view, or present a stale result after an answer, revision change or replacement. An unavailable comparison must not look like zero edits. Publication, consent, recovery and save guards do not depend on the comparison.

## Checks

- `LEAVE-1`: engine close and Ex tests, narrow and wide warning grids and frontend scenarios exercise refusals, save/discard commands and text preservation.
- `LEAVE-2`: named open, alias, return, undo, failed open and forced reload tests distinguish the original document, destination and disk.
- `LEAVE-3`: comparison, recovery offer, checkpoint listing and replay tests check line counts, age and ownership. Recovery acceptance scripts and grids show the actual choices.
