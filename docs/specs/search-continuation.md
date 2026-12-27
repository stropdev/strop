# Continuing a project search (#1040)

## Interface

`picker::walk` takes a snapshot of the delivered Search ranking at acceptance. The catalog and row order are shared with the picker; no collection or eager open of other files is required. The foreground navigation request owns the proposed landing. Its tape key needs the selected witness, not a copy of the ranking. `]q` and `[q` visit adjacent ranked hits. Collection Ex commands still address a collection.

## Rules

- Commit the walk position, notice and (on acceptance only) last search **after** a verified landing. The initial witness must be exact, including for a split ([list actions](list-actions.md)). Cancellation, failed loads and changed initial targets leave the earlier walk and register alone.
- The register gets the sole positive content term, using the same polarity decision as replacement. The matcher retains the project expression, word boundaries and effective case, never reparsing its source as Vim. Its source alone is the text of the `/` register. No unique term: leave the last search alone and say `n needs one search term; ]q walks the hits`.
- Empty Ex addresses, global searches and substitutions reuse the matcher, including captures. A project substitution refuses a conflicting `i`/`I` override or a match that would split a CRLF ending before applying any edit. A newly typed Vim pattern remains Vim. Project matches see physical lines, excluding LF but retaining CR; a trailing LF alone does not add a result.
- A successful visit says `hit i of N` with the `]q next` [notice](notices.md) hint. Stepping does not reset a later buffer search. Reopening or abandoning Search does not take the walk away. A new successful Search or collection replaces it. Never wrap at the ends.
- Every visit checks the captured namespace and root. For a later step on a changed line, prefer the nearest positive match by byte column (earlier on ties), else line start. A missing file or line is not a new empty target. Never relax replacement or collection witnesses.

## Checks

`editor/picker/walk/tests.rs` checks publication, bounds, stale targets, changed lines, arm/disarm and matcher identity. Bridge and terminal scenarios cover repeating, crossing files, a filtered query and an ambiguous query.
