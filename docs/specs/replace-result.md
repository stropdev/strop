# The result of a project replacement (#1041)

## Interface

`ReviewState` distinguishes the current proposal from the most recent successful Search replacement. The latter is a receipt for one set of history positions, not a second copy of the source files. `Space a` exposes Undo and Show diff bound to that receipt. The diff remains a real, read-only buffer; closing it does not erase the receipt. A later proposal does not erase it either.

## Rules

- The first Enter prepares a review. Nothing is written before acceptance. `q` on an unapplied review restores Search including its two fields. `]c` and `[c` visit hunks. All applications and reversions use the [edit transaction](edit.md) and ordinary owned saves.
- Publish `Replaced N in F files, all written.` with the `space a undo or show the diff` [notice](notices.md) only after all F writes succeed, with no refused file. Count actual applied replacements. Return to the mapped origin only if the review still owns focus. Never steal focus after a delayed completion. A failure names the refused or failed files and which writes succeeded.
- The receipt survives a new message, moving around, and a new proposal. Only the latest successful replacement is offered. Actions must name that same result at selection time. `u` in its diff uses the same guard as Undo in Actions.
- Check every affected document before the first undo: identity and binding, writable, no pending save or known external change, same revision and committed history position. A scheduled `replace.check` read compares each saved path, stamp, permissions and text on disk, then the reducer repeats the document checks before changing any file. Replay consumes the recorded outcome, not the filesystem. A change to one file refuses the entire undo and names the file. After undo, remove the offer. Save failures remain visible; no claim of atomic multi-file disk writes.
- Preserve non-Search reviews and their established keys and behavior.

## Checks

Engine tests exercise successful return, stale actions, closed diff, changed sources, refusal and partial writes. Bridge and terminal scenarios exercise the Search-to-review flow and undo from Actions.
