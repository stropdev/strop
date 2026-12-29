# List actions

## Purpose

Open a place here, to the right or below without losing the source pane. Give every picker the same immediate exit ([#1039](https://github.com/stropdev/strop/issues/1039)).

## Code and interface

`strop-engine::editor::picker` owns the keys, deferred acceptance and captured targets. `io::OpenDestination` travels with `Deferred::Open` and with the request's `OpenKey`; `io::admission` and `lsp::navigation` check the target before landing. `paint_view::keyrow` uses the same split eligibility as dispatch ([bottom row](bottom-row.md)).

## Rules

- Ctrl-C and single Esc close the picker in one step (Esc dismisses an open suggestion popup first). Both revoke outstanding work and restore the live Search origin, retaining the investigation but no queued action. `Alt-N` enters modal field normal mode (`esc close`) for real-Vim query editing without intercepting single-Esc dismissal.
- In Files and Buffers, `Tab` (and `Shift-Tab`) toggles scope between `files` and `open` while preserving query text. Ctrl-X closes only a known open document in the current ranking, with the ordinary non-forced deletion safeguards. Enter on an empty Buffers result transfers a valid nonempty query to Files, not straight to a file. See [file-rows.md](file-rows.md).
- `:ju[mps]` opens the same [jump list](jump-trail.md) as Space j. `:j` still joins lines. A list opened by either route selects one step back if available.
- Enter opens here. Alt-V opens to the right, Alt-S below, in Files, Buffers, Jumps, Search's Find field, Symbols, Workspace Symbols, Diagnostics and Locations. Other pickers, suggestions, With and project-status actions neither advertise nor act on split chords. The terminal's Escape-prefixed and enhanced encodings mean the same thing. Ctrl-V is not a split key.
- A key ahead of ranking or the first streamed match waits as Enter does. A later edit, movement or cancellation withdraws it. Recheck the selected row and inventory on delivery.
- Open a new focused pane only at a successful landing, including for the current document. Preserve the source view, even an empty scratch. The destination gets its own jump history with the source as origin. Use the captured namespace, coordinate units, freshness checks, target placement and language-service context of an ordinary open.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| LIST-KEY-1 | Ctrl-C and single Esc cancel in one step; Alt-N enters modal field normal mode; Tab toggles Files/Buffers scope. | `test`: `strop/tests/conformance/scenarios/list-exit.strop`, `editor/picker/tests/open_total.rs`, `editor/picker/tests/field.rs` |
| LIST-KEY-2 | Both terminal encodings select the same split direction and leave the source in place. | `test`: `strop/tests/terminal_editor/picker_split.rs` |
| LIST-KEY-3 | Only a live, validated place opens a split, in the direction requested before or after ranking. | `test`: `editor/picker/tests/split.rs`, `editor/lsp/tests/remote.rs`, `editor/paint_view/keyrow.rs` |

## Errors

An invalid query, unsupported row or empty settled list cannot split. A stale witness, superseded request, failed read or vanished file on a picker split creates no pane. Ordinary explicit file creation (`:split path`) is unchanged.
