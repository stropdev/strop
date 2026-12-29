# Pending key cards

[Round one, #1044](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1044-key-cards). When the walker waits for one of a known set of keys, show that set. A card explains a pending key; it owns neither input nor the bottom row.

- Each `Binding` carries a hand-written group and short card label alongside its full help description. A row with alternatives can supply a distinct label for each expansion. Use the row label for an intermediate prefix. Keep labels to four words and 18 display cells. Full help and dispatch still read the same binding, not a second keymap.
- Use the typed mode and the walker's actual reachable suffixes. Do not show contextual bindings, imaginary keys, or an arbitrary character as a menu. Show each distinct alias; collapse a consecutive digit range with identical meaning only in presentation. Register contents, marks, operators, objects and surround choices still come from their live stores or grammar tables.
- Order named groups by the keymap's group table. `Space` has Find, Code, Open (advertising `!` shell command and `=` format buffer); `g` has Go to, Move, Change, Select, More. A single group needs no heading. Keys use `fg.text` bold, live descriptions use `fg.secondary`, and planned/inactive entries stay muted. A rule names the prefix. The full-width card docks above the modeline and any echo; keep the caret line visible when possible.
- Layout is a pure function of the rows and available cells. Fit whole groups across the width without cutting labels, splitting a group only if needed to keep the card within half the frame. Use one column at 48 cells. When rows do not fit, count omitted choices, not headings. Clip live previews only at grapheme boundaries.

## Checks

- `KEY-CARD-1`: help and card entries come from the same mode-appropriate bindings; expansion, group and label coverage are checked against the keymap and walker.
- `KEY-CARD-2`: placement, order, non-overlap, clipping and omitted counts are checked by pure layout tests and the `Space` and `g` grids at 100 and 48 columns.
