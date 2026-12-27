# Accent roles

## Purpose

The accent marks where you are, not what you can do. The same rule holds in every theme and on every frontend ([#1036](https://github.com/stropdev/strop/issues/1036), [A6](../rfcs/2026-12-25-next-release-design/shared.md#a6-accent-roles-that-a-test-can-list)).

## Code

`strop-core::theme` owns the palette. `strop-view::style` projects it into `Tokens` for the frame; the accent is private. A painter asks for a style, not a colour.

## Interface

```rust
enum AccentRole {
    CurrentLineNumber, BlockBracket, Caret, SelectedRowBar,
    ActiveTab, PositionText, ActivePaneBar,
}
impl AccentRole { const ALL: [Self; 7]; }
impl Tokens { fn here(&self, role: AccentRole) -> Style; }
```

## Rules

- Only the current line number may have an accent ground. In the active source pane it is filled; the bracket traces its block in the indentation. The field caret, selected row bar, active tab, active pane bar (`▌` on the active pane's title rule when more than one pane is open, not the title text) and position use accent ink. The position is bold text on the ordinary status line.
- Normal has no fill. Other modes keep their mode fills. Folders, branch names, headings, keys and hints use ordinary inks. Matched letters in menus and lists use weight, not the accent.
- Buffer search hits use text on the pair plane. The hit containing the cursor is bold on a warning fill, not underlined. A Visual selection keeps its own ground and marks hits in bold. Preview and flash still take precedence.
- Cards and pickers have no enclosing borders. Internal separators, titles and hints are content, not a frame. Scrollbar thumbs are `▐` in a quiet ink with at least 3:1 contrast against the track. Git changes use a thin `▎` on the track. Where a change meets the thumb, its sign colour fills the left half of the same cell and the thumb keeps the right half. A change must never shorten or split the thumb, even when the thumb is one cell tall.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `ACCENT-1` | The role list is closed; every painted accent cell has a permitted location. | `type`: `Tokens::here`; `test`: `strop-view/src/theme_tests.rs::accent_roles_are_closed`, `::only_here_is_accented` |
| `ACCENT-2` | The current hit is filled; other hits are on the pair plane, and hits remain legible over selections. | `test`: `theme_tests.rs::search_moves_the_fill_not_an_underline`, `::selected_search_hits_remain_legible_on_every_theme` |
| `ACCENT-3` | The scrollbar is a half cell and clears 3:1 against the track on every theme. Git marks leave its span intact. | `test`: `theme_tests.rs::the_scrollbar_thumb_is_visible_on_every_theme`, `buffer/scrollbar.rs::git_marks_share_the_thumb_without_changing_its_span`, `buffer/tests/viewport.rs::scrolling_past_a_git_mark_restores_the_thin_mark` |

## Out of scope

Terminal program output chooses its own colours. Hardware cursors and the bridge's colour facts follow the [bridge contract](bridge.md).
