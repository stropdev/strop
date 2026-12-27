# Continuing a project search, references or diagnostics (#1040, #1066)

## Interface

`picker::walk` takes a snapshot of the delivered Search, references (`grr`) or diagnostics (`Space d`) ranking at acceptance. The catalog and row order are shared with the picker; no collection or eager open of other files is required. The foreground navigation request owns the proposed landing. Its tape key needs the selected witness or coordinates, not a copy of the ranking. `]q` and `[q` step in ranked order. Collection Ex commands still address a collection.

## Rules

- Commit the walk position, notice and (on Search acceptance only) last search **after** a verified landing. The initial target must be valid, including for a split ([list actions](list-actions.md)). Cancellation, failed loads and invalid initial targets leave the earlier walk and register alone.
- Search writes the sole positive content term to the register, using the same polarity decision as replacement. The matcher retains the project expression, word boundaries and effective case, never reparsing its source as Vim. Its source alone is the text of the `/` register. No unique term: leave the last search alone and say `n needs one search term; ]q walks the hits`.
- Empty Ex addresses, global searches and substitutions reuse the matcher, including captures. A project substitution refuses a conflicting `i`/`I` override or a match that would split a CRLF ending before applying any edit. A newly typed Vim pattern remains Vim. Project matches see physical lines, excluding LF but retaining CR; a trailing LF alone does not add a result.
- Without a walk or collection the bracket keys suggest opening a search result, reference or diagnostic. A successful visit says `hit i of N` with the `]q next` [notice](notices.md) hint. Stepping does not reset a later buffer search. Reopening or abandoning a picker does not take the walk away. A new successful acceptance in one of these lists or a collection replaces it. Never wrap at the ends.
- Search checks the captured namespace and root on every visit and the exact witness on acceptance. For a later step on a changed line, prefer the nearest positive match by byte column (earlier on ties), else line start. A missing file or line is not a new empty target. Never relax replacement or collection witnesses.
- References and diagnostics keep the displayed order and original numbering even when diagnostics are replaced. Use each absolute location in its own filesystem, never the new project's root or a local twin of a remote file. A remote route needs a live endpoint seed. Reference acceptance requires the fresh reply context. Later steps retain its encoding and outside-workspace protection without requiring focus on the requesting document. Diagnostic columns are bytes.
- Check coordinates against live text or an asynchronous open before moving focus. Do not clamp a vanished line or invalid column into another place. On later reference and diagnostic steps skip unavailable targets in the requested direction, without publishing an intermediate position. At exhaustion keep the last successful position. A cancelled or superseded read never continues the walk.

## Checks

`editor/picker/walk/tests.rs` checks publication, bounds, stale targets, changed lines, arm/disarm and matcher identity. `editor/lsp/tests/` checks frozen ordering, coordinate domains, skipped targets, split and cancellation ownership, and remote routing. Bridge and terminal scenarios cover repeating, crossing files, filtered and ambiguous queries, references and diagnostics.
