---
rfc: 2026-12-24-flow-by-flow
title: Refine strop flow by flow, with copper only for where you are
status: accepted
implementation: partial
authors: [tknawara]
created: 2026-12-24
updated: 2026-12-26
issue: https://github.com/stropdev/strop/issues/1034
milestone: 'Next release (0.83.0): the look, the flows and Caps Lock'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Refine strop flow by flow, with copper only for where you are

## Problem and observable outcome

Tracking issue: [#1034](https://github.com/stropdev/strop/issues/1034). A review drove the main flows in a real build and found three causes of an unrefined feel:

1. **Everything speaks at one volume.** The accent is used at about 40 places in `strop-view`, against [the look](2026-11-09-the-look.md)'s "one accent, one job". The code view shows about nine hues, while Wada's book is about combinations of two to four.
2. **Boxes are sized by rule, not by content.** Paths lose the folders that tell files apart, and hover covers the line it explains.
3. **Internals leak and flows end in silence.** Hover shows Markdown source; `n` after a project search says there is no previous search.

The outcome: neutral everywhere and copper only for where you are; every surface as big as its content; the bottom row always says what the keys do now.

Not goals: a new layout for the help page, Git status (the best flow in the review), tabs, or native Windows widgets. The window paints the same cells and gets all of this.

## Decision and alternatives

| Part | Decision | Issue |
|---|---|---|
| Palettes | Copper from plate 263, Copper Light from 343, a green theme from 268, and Carbide. Six themes go. Strings are green. | [#1035](https://github.com/stropdev/strop/issues/1035) |
| Accent | Only for "you are here". The Normal chip has no fill; the position is copper text. | [#1036](https://github.com/stropdev/strop/issues/1036) |
| Function names | Bold where defined, plain where called | [#1037](https://github.com/stropdev/strop/issues/1037) |
| Modeline | File first. The row shows keys while a list is open. | [#1038](https://github.com/stropdev/strop/issues/1038) |
| Lists | Whole paths, content-sized boxes, `Alt-V` and `Alt-S`, `Ctrl-C` closes | [#1039](https://github.com/stropdev/strop/issues/1039) |
| Project search | Enter on a hit sets the last search and the `]q` list | [#1040](https://github.com/stropdev/strop/issues/1040) |
| Replace | One row per match, a Git-status review, and back to your file | [#1041](https://github.com/stropdev/strop/issues/1041) |
| Completion | Stays open, no repeats, documentation shown; Enter unchanged | [#1042](https://github.com/stropdev/strop/issues/1042) |
| Hover, diagnostics | Rendered, under the line, full-strength ink | [#1043](https://github.com/stropdev/strop/issues/1043) |
| Key cards | Named groups, short labels, bottom of the screen | [#1044](https://github.com/stropdev/strop/issues/1044) |
| Leaving | One warning that offers `:wq` first; `:e` keeps changes | [#1045](https://github.com/stropdev/strop/issues/1045) |
| First launch | Names `:q`; Enter returns to the last place | [#451](https://github.com/stropdev/strop/issues/451) |

Alternatives refused:
- **Cinnamon strings**, from plate 263 itself. They sit close to the accent, so copper would not be the only warm ink. The cost of green is that it is nearer to the turquoise of types.
- **Colouring every function name.** It paints most of a Rust line in the accent's hue.
- **`Ctrl-V` to open in a split.** Terminals such as Windows Terminal paste with it.
- **Enter accepting the first completion.** A new line must stay a new line until something is chosen.

## The mocks

"Today" is a capture of 0.83.0's behaviour in the prototype's plate 263 colours. The others are drawn. Language-server content comes from a stand-in, not rust-analyzer.

### Code
**Copper**

![Copper](2026-12-24-flow-by-flow/code.svg)

**Search matches**

![Search matches](2026-12-24-flow-by-flow/search.svg)

**Plate 343, before its strings turn green**

![Plate 343, before its strings turn green](2026-12-24-flow-by-flow/palette-343.svg)

**Plate 268**

![Plate 268](2026-12-24-flow-by-flow/palette-268.svg)

Starting values: [palettes](2026-12-24-flow-by-flow/palettes.md).

### Modeline
**Today**

![Today](2026-12-24-flow-by-flow/modeline-today-100.svg)

**New**

![New](2026-12-24-flow-by-flow/modeline-new-100.svg)

**New, 80 columns**

![New, 80 columns](2026-12-24-flow-by-flow/modeline-new-80.svg)

**New, 48 columns**

![New, 48 columns](2026-12-24-flow-by-flow/modeline-new-48.svg)

### Find a file
**Today**

![Today](2026-12-24-flow-by-flow/find-today.svg)

**Space f**

![Space f](2026-12-24-flow-by-flow/find-1.svg)

**Typing**

![Typing](2026-12-24-flow-by-flow/find-2.svg)

**Moving**

![Moving](2026-12-24-flow-by-flow/find-3.svg)

**Alt-V**

![Alt-V](2026-12-24-flow-by-flow/find-4.svg)

### Find and replace
**Today**

![Today](2026-12-24-flow-by-flow/replace-today-1.svg)

**Today, the review**

![Today, the review](2026-12-24-flow-by-flow/replace-today-2.svg)

**With is still empty**

![With is still empty](2026-12-24-flow-by-flow/replace-1.svg)

**One match left out**

![One match left out](2026-12-24-flow-by-flow/replace-2.svg)

**The review**

![The review](2026-12-24-flow-by-flow/replace-3.svg)

**Written**

![Written](2026-12-24-flow-by-flow/replace-4.svg)

### Completion
**Today**

![Today](2026-12-24-flow-by-flow/completion-today-1.svg)

**On the dot**

![On the dot](2026-12-24-flow-by-flow/completion-1.svg)

**Typing**

![Typing](2026-12-24-flow-by-flow/completion-2.svg)

**Chosen**

![Chosen](2026-12-24-flow-by-flow/completion-3.svg)

**Later: parameters**

![Later: parameters](2026-12-24-flow-by-flow/completion-4.svg)

### Hover, key cards, first launch, leaving
**Hover today**

![Hover today](2026-12-24-flow-by-flow/hover-today.svg)

**Hover**

![Hover](2026-12-24-flow-by-flow/hover-new.svg)

**Space**

![Space](2026-12-24-flow-by-flow/keys-space-new.svg)

**g**

![g](2026-12-24-flow-by-flow/keys-g-new.svg)

**First launch**

![First launch](2026-12-24-flow-by-flow/welcome-new.svg)

**Leaving with unsaved work**

![Leaving with unsaved work](2026-12-24-flow-by-flow/quit-new.svg)

## Proof and test obligations

Nothing here changes the kernel or its theorems. Each issue names its own checks: contrast tests over every plane, cell-grid tests at 140, 100, 80 and 48 columns, conformance journeys for changed behaviour, and PTY tests for the new keys. A change to what recorded input does needs a review of the tape semantics version.

## Compatibility and delivery

- **Keys:** `Alt-V`, `Alt-S` and `Ctrl-C` in lists are new, and so is Enter on the welcome screen. `Ctrl-Y` in completion takes the marked row where it used to refuse. No key is removed.
- **Commands:** `:e other` with unsaved changes no longer refuses. This departs from classic Vim and goes into `docs/vim-compat.md`.
- **Themes:** a config that names a removed theme starts with the default of the same lightness and says so once.

The order is in the milestone. Palettes and the modeline come first, because they change nearly every golden.

Not looked at yet: the Windows window running, a real language server, SSH, merge conflicts and terminals without true colour.

## Decision log and as-built notes

- 2026-12-24: the maintainer accepted the plates, the four themes, bold definitions, the flows, green strings, plain position text and `:e` keeping changes, and put this first in the next release.
- 2026-12-26: the [revised cut](2026-12-25-next-release-design.md) includes the themes, definitions, accent and Caps Lock changes. The remaining flows are scheduled for [0.84.0](https://github.com/stropdev/strop/milestone/101).
