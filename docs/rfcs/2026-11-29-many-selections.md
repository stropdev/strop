---
rfc: "2026-11-29-many-selections"
title: "Make every command act on every selection, and add the selection commands worth borrowing from Helix"
status: "accepted"
implementation: "partial"
authors: ["Fable"]
created: "2026-11-29"
updated: "2026-11-30"
issue: "https://github.com/stropdev/strop/issues/340"
milestone: "v0.81.0"
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Make every command act on every selection, and add the selection commands worth borrowing from Helix

## Problem and observable outcome

Tracking issue: [#340](https://github.com/stropdev/strop/issues/340). Companion: [pending-key cards and surround](2026-11-29-pending-key-cards-and-surround.md) ([#339](https://github.com/stropdev/strop/issues/339)). This amends [multicursor editing](2026-09-03-multicursor.md) (legacy 0013), whose v2 list it finishes.

The owner's report (2026-11-29): explore Helix's multicursor, see where it shines and borrow it with keys that fit strop; divergence from Vim is allowed where the result is better.

Strop has several cursors (`Q`, `Space c`), occurrence selection (`gb`, `gB`) and one cascade for operators and motions. Everything outside that cascade uses the first cursor and says nothing. Every row was run on v0.79.0 (`2e8793d`) with `strop headless`.

| Typed | What happens today | Where |
|---|---|---|
| `Space c`, then `~`, `rZ`, `J` or `Ctrl-A` | only the first cursor's text changes | each is its own leaf in [`normal/`](../../crates/strop-engine/src/editor/normal/); none asks for the other cursors |
| `Space c`, `A;` on `aa` / `cccc` | `aa;` and `;cccc`: the second cursor types where it stood | the move to the line end is the primary's alone |
| `Space c`, then `v` or `V` | the other cursors vanish; `Vd` deletes one line | Visual keeps one range |
| `gB`, then `I` or `A` | the insert happens at the first occurrence; the rest are dropped | [`visual/verbs.rs`](../../crates/strop-engine/src/editor/visual/verbs.rs) |
| `Space c`, `yiw` on `aa` / `cc`, then `P` | the register holds `aa⏎cc` and both cursors paste both words | one register text for all cursors |
| `gB cx Esc u` on three `foo` lines | text restored; cursors at bytes 0, 2, 4 (they were at 0, 4, 8) | undo does not restore the selections |
| `Space c dd` on two lines | both cursors at byte 0; the statusline still says `2×` | [`selection.rs:107`](../../crates/strop-core/src/selection.rs) `normalize` sorts and drops equal extras, and never merges with the primary |
| `Q`, then any motion | the planted cursor moves with the primary. There is no way to put two cursors at two chosen places | [`multicursor_tests.rs:16`](../../crates/strop-engine/src/editor/multicursor_tests.rs) pins it |
| `gb gb` with the next occurrence 60 lines down | it is selected off screen; the view stays on the first | the first occurrence stays primary |
| `gb gb :select-skip` | "no range allowed" (the session is Visual, so `:` opens with `'<,'>`). Skip also passes over a match the user has not seen yet | [`occurrence.rs:124`](../../crates/strop-engine/src/editor/occurrence.rs) |
| `gB` on 20,000 occurrences, then `c`, one character, `Esc` | about half a second for those three keys | [`cursor.rs:160`](../../crates/strop-engine/src/editor/cursor.rs) maps every end through every edit: N² |

Missing outright: a cursor on the line above, selecting matches inside a selection, splitting a selection into lines, keeping or dropping selections by pattern, stepping through selections, aligning them, growing a selection by syntax.

**Where Helix shines.** (1) One rule: every command maps over every selection through one transaction, so nothing is ever "primary only". (2) Select, narrow, then edit: `%` or a paragraph, `s` pattern, `K` keep, then any command. (3) The selections are on screen before the edit. (4) A yank keeps one piece per selection and a paste gives one back to each. (5) `(` `)` step through selections that are off screen. (6) `Alt-o` grows the selection to the enclosing syntax node.

**What does not translate.** Selection-first verbs (`wd`), `x` to select lines, extend mode and `;` are Helix's grammar; Vim has `v`, `V`, `o` and Esc for the same jobs. `C` and `,` are Vim keys with other meanings. Strop keeps verb then object.

The outcome: with several cursors or selections, every command either acts on all of them or refuses and says so; the selection set is honest after every command; and the selection commands below exist behind one card.

Non-goals: selection-first editing; changing Visual block (`Ctrl-V` keeps Vim's rules and its own register shape); a multi-cursor Neovim differential (the corpora stay single-cursor, and the one-cursor path must stay bit-identical).

## Proof and test obligations

Stated before the design.

**Kernel**, `crates/strop-kernel/src/selections.rs` (the companion RFC states `offsets` and `innermost` in the same module):

```rust
/// Merge `sorted` ranges (ascending by start, each start <= end) into
/// `out`: a range joins the one before it when it starts inside it or at
/// its start. Returns how many ranges `out` holds and which of them holds
/// `sorted[primary]`. Ranges that only touch stay apart.
pub fn merge(sorted: &[(usize, usize)], primary: usize, out: &mut [(usize, usize)]) -> (usize, usize);
```

| Claim | Statement over the extracted Rust |
|---|---|
| `merge_sorted` | the output starts strictly ascend and each range ends at or before the next starts |
| `merge_covers` | every input range lies inside one output range, and every output byte is in some input range: nothing is lost and nothing invented |
| `merge_apart` | two inputs that neither overlap nor share a start are in different output ranges |
| `merge_primary` | the returned index names the output range holding `sorted[primary]` |
| `merge_fixed` | merging a merged list changes nothing |
| `merge_batch` | the non-empty output ranges are a batch `validate_batch` accepts: a merged selection set can always be edited as one batch |

Mutants: `merge-drops-reach` (the end becomes the last range's end, not the furthest) breaks `merge_covers`; `merge-touching-joined` (`<` to `<=`) breaks `merge_apart`; `merge-primary-stale` (the index is not moved) breaks `merge_primary`. `merge` replaces `SelectionSet::normalize` (moved, not copied); it is item K6 of [the 0.53 review](2026-11-09-independent-critique-0.53.md). `offsets` (companion RFC) replaces the per-cursor fold in `mirror_insert`, with the claim that the one pass equals the fold: the speed-up lands with its proof.

**Engine property** (seeded, ring 1): for a command and N cursors whose targets are apart, the result equals the command run at each cursor alone, last cursor first. One generator covers every row the table marks "each" (below).

**Neovim differential**: unchanged corpora. With one cursor every path here must produce the bytes and cursor it does today.

**Preview and execute**: the preview paints the targets of every cursor from the same plan execute applies (it does today for operators). For "select matches inside", the matches highlighted while the pattern is typed and the selections made on Enter come from one function.

## Decision and alternatives

### 1. One rule: each, or refused

Every row in the key table that edits declares how it meets several cursors: **each** (resolved and applied per cursor as one batch and one undo step) or **one** with a stated reason (`:s` and other line-range Ex commands, Visual block). A table test fails for an editing row that declares neither, the way the help coverage test does for an unlisted key. `~`, `r`, `J`, `gJ`, `Ctrl-A`, `Ctrl-X`, `A`, `I`, `o`, `O`, `p`, surround and every Visual verb are **each**. A command marked **one** that is typed with several cursors acts on the primary and says "1 of N cursors" in the message row.

Alternative: Helix's transaction over a selection-first core. That replaces the grammar; rejected by [0013](2026-09-03-multicursor.md) and still wrong for strop.

### 2. The set stays honest

After every command the selections are merged (`merge`): cursors that meet become one and the `N×` count is true. An undo step stores the selections it started from; `u` and `Ctrl-R` restore them.

### 3. Visual with several selections

`v` and `V` with N cursors stretch each cursor; motions extend each; every Visual verb acts on each; `I` and `A` insert at each start or end; Esc returns to N cursors, a second Esc to one. An occurrence session is this same state with a pattern attached. Visual block is unchanged.

### 4. Registers: one piece per cursor

A yank from N cursors stores N pieces. Read as one text (`:reg`, a paste with a different number of cursors, the clipboard) it is the pieces joined by newlines, as today. A put with exactly N cursors gives each cursor its own piece. This is VS Code's rule and half of Helix's; it never changes what one cursor sees.

### 5. Keys

Only the last row changes what a Vim key does.

| Key | Does | Vim today |
|---|---|---|
| `Space c` / `Space C` | add a cursor on the line below / above (a count adds that many) | — (`Space c` exists) |
| `gb` / `gB` | add the next occurrence / all. The newest becomes primary and the view follows it | — (exist) |
| `Q` | plant a cursor that stays. While planting, motions move only the primary; the first Esc or the first edit ends planting and all cursors move and edit together | already reassigned |
| `Space m` | the **selections** card, in Normal with several cursors and in Visual: | free |
| `Space m x` | drop the primary selection (in an occurrence session: skip this one) | |
| `Space m n` / `p` | make the next / previous selection primary and show it | |
| `Space m l` | split each selection into its lines | |
| `Space m k` / `K` | keep / drop the selections that match a pattern | |
| `Space m a` | align the selections in a column by padding with spaces | |
| Visual `an` / `in` | grow to the enclosing syntax node / shrink back | Neovim's own keys where the pinned Neovim has them; checked in the differential before use |
| Visual `s` | select every match of a pattern inside the selections (Helix `s`); approved by the owner | repeats `c` |

`:select-skip` and `:select-pop` are deleted: `Space m x` replaces both, and neither works from the session it was written for.

### 6. Visual `s` and doctrine 1

Approved by the owner (2026-11-29): Visual `s` selects every match of a pattern inside the selections. Nothing is lost: `c` does what `s` did, and [the design contract §2.2](2026-08-31-vision-and-design.md) named Visual `s` for this job in August.

It is one of the two keys that follow Helix. The wording for doctrine 1, covering this key and the `m` prefix together, is in [the companion RFC §4](2026-11-29-pending-key-cards-and-surround.md); `strop compat` lists Visual `s` under Reassigned, and the differential's Visual `s` cases move to the known-divergence entry for that list.

### 7. Considered and left out

- **Multi-line `f` `t`** (Helix): changes a core Vim motion that the differential covers; strop already labels the candidates. No.
- **A jump to any visible word by typed labels** (Helix `gw`, leap): additive and worth having, but a separate decision about a key; tracked in [#352](https://github.com/stropdev/strop/issues/352).
- **Syntax objects** `if` `af` `ic` `ac` `ia` `aa` (promised by the design contract §2.4): tracked with `an` `in` in [#351](https://github.com/stropdev/strop/issues/351), since both need per-language queries.
- **Ctrl-D for the next occurrence** (VS Code, Zed): it is Vim's half-page scroll. `gb` stays.

## Compatibility and delivery

`Space c`, `gb`, `gB`, `Q` and Esc keep their keys. `Q` changes from "toggle a cursor that follows" to "plant a cursor that stays". The two Ex commands go. `strop compat` gains the new rows and Visual `s` under Reassigned. Sessions and traces store selections as today.

Order:

1. [#343](https://github.com/stropdev/strop/issues/343) kernel `selections` (shared with the companion RFC).
2. [#348](https://github.com/stropdev/strop/issues/348) each or refused: the Normal commands, merge after every command, undo restores selections.
3. [#349](https://github.com/stropdev/strop/issues/349) Visual with several selections; registers per cursor.
4. [#350](https://github.com/stropdev/strop/issues/350) the occurrence loop: newest primary, view follows, `Space m x`, `Space C`.
5. [#353](https://github.com/stropdev/strop/issues/353) the selections card and Visual `s` (v0.82.0).
6. [#354](https://github.com/stropdev/strop/issues/354) `Q` plants a cursor that stays (v0.82.0).
7. [#351](https://github.com/stropdev/strop/issues/351) syntax nodes and objects; [#352](https://github.com/stropdev/strop/issues/352) label jump (Later).

Finish line: every row of the problem table has a test that fails on `2e8793d`; the 20,000-occurrence change is linear in the cursor count.

## Decision log and as-built notes

- 2026-11-29, drafted from the owner's report with one question: Visual `s`.
- 2026-11-29, **accepted by the owner**, Visual `s` approved: it selects every pattern match inside the selection. The decision reached this record through the coordinating session. Surround is spelled with the `m` forms of the companion RFC.
- 2026-11-30, **as built** (#343):
  - `merge_apart` as stated ("two inputs that neither overlap nor share a start are in different output ranges") is false: inputs `(0,10) (1,2) (5,6)` put `(1,2)` and `(5,6)` in one range through `(0,10)`. The smallest true statement is proved instead: an input that starts after every input before it starts, and no earlier than each of them ends, starts a merged range of its own. With `merge_sorted` that is the separation the mutant `merge-touching-joined` breaks. `merge_batch` is proved for every merged range, not only the non-empty ones.
  - `SelectionSet::normalize` became `SelectionSet::merge` and runs after every change of the set. A merged range keeps the anchor and head of a selection that spans it exactly (the primary's first), else it runs forward. A caret moved by a cascade stays a caret (`Selection::with_head`), so a moved cursor never leaves a stale anchor that a merge would read as a range.
  - Consequence for `Q`, whose redesign is #354 (v0.82.0): a cursor planted on the primary merges with it at once, so `Q` plants nothing until #354 lands.
  - The mirrored insert places every endpoint with `offsets` and a binary search over the applied inserts, N log N instead of N².
- 2026-11-30, **as built** (#348, #349, #350, #354):
  - Every row of the editing and Visual sections declares how it meets several cursors in `keymap/cursors.rs`, and `every_editing_row_declares_each_or_one` refuses a row with no answer. A third answer, *no edit*, covers the rows of those sections that move, select, read or act on the buffer as a whole (`u`, `q`, `gb`, `v`), so no row escapes the table. The rows marked one are `R`, `gi`, `&`, `g&`, the `!` operator, Visual `!` and `Space |`, `Ctrl-V` and Visual `Space y`; typed with several cursors they drop the others first and say "1 of N cursors". `!` moved out of the operators row into a row of its own, since the rest of that row is each.
  - A command marked each runs at every cursor, last first, inside one held undo step (`selecting::each_cursor`). Each cursor's *target* (the bytes its run may edit) is merged with the kernel `merge` first, so cursors whose targets meet act once: two cursors on one number add once, two on one line join once, and cursors on two adjacent lines join only the first pair, since the two joins share a line. Every cursor lands its own distance past its run's new start, which `offsets` gives; the new claim `offsets_landing` proves that a point any distance past an edit's start moves exactly as that start does. It is broken by `offsets-forgets-removed-paired` through `satOffset_eq`, which its proof rests on. `gc` is each too.
  - An undo step keeps the selections it began from and those it left when either side had several (`History::keep_selections`), in memory only: a history restored from disk has none. `u` restores the first set and `Ctrl-R` the second, each as cursors at their starts; a step with one cursor keeps Vim's landing, so the differential sees no change. Undo groups now nest (`History::hold` counts), so a held `:g` and a command run at each cursor inside it make one step.
  - Visual with several selections: charwise `d`, `c` and `y` keep the occurrence cascade (a yank there keeps Visual, as it did for occurrences); the other verbs act per selection (`visual/many.rs`), and line ranges of selections that share lines are one range. With several charwise selections `I` and `A` insert before each selection's first character and after its last; one selection keeps Vim's `I` in column 1.
  - A register yanked from N cursors keeps N pieces (`Register::pieces`); a put picks each cursor's piece with the kernel `piece` (claims `piece_own`, `piece_whole`; mutants `piece-more-pieces-split`, `piece-always-first`). Appending to a register (`"Ay`) drops its pieces, and linewise pieces are put as whole lines.
  - `gb` makes the match it adds primary; `gB` keeps the seed primary, since it adds every match at once and none is newest, and the view stays where the user is. `Space m x` drops the primary: in an occurrence session the one added before it becomes primary and the dropped match is skipped for the rest of the session; otherwise the one before it in the document does, wrapping to the last. Dropping the only selection of a session ends it.
  - `Q` (#354), the simplest design the RFC and the issue allow: `Q` marks the primary's place, and the mark becomes a cursor when the primary moves off it (a cursor on the primary's byte would merge into it). While planting, the grammar's motions and the motion rows `n`, `N`, `*`, `#`, the scrolls, the visible jumps, `z` placement and Enter move only the primary; `Q` on the marked place takes the mark back, and moving the primary onto a planted cursor merges it away. Esc ends planting and keeps the cursors; anything else, or leaving Normal mode, ends planting and then acts at every cursor. The statusline shows `planting` in place of the `N×` count.
  - The mouse (#366) with several selections: a click leaves one cursor, at the pointer, and ends an occurrence session; while planting, a click moves only the primary, so `Q` and clicks plant cursors where the pointer puts them. A drag selects one range: it ends planting and drops the other cursors. Alt-click, which the mouse RFC gives to planting a cursor, is #360 and not built yet; until then it is a plain click.
  - Still to build: the selections card and Visual `s` (#353), `Space m n` `p` `l` `k` `K` `a`; syntax nodes (#351); the label jump (#352).
