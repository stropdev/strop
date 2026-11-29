---
rfc: "2026-11-29-pending-key-cards-and-surround"
title: "Show what can follow every pending key, and finish surround"
status: "draft"
implementation: "not-started"
authors: ["Fable"]
created: "2026-11-29"
updated: "2026-11-29"
issue: "https://github.com/stropdev/strop/issues/339"
milestone: "v0.81.0"
supersedes: []
superseded_by: []
blocked_on: ["Owner: surround keeps `ds` `cs` `ys` and Visual `S` (recommended), or moves to a new prefix?"]
---

# RFC: Show what can follow every pending key, and finish surround

## Problem and observable outcome

Tracking issue: [#339](https://github.com/stropdev/strop/issues/339). Companion: [many selections](2026-11-29-many-selections.md) ([#340](https://github.com/stropdev/strop/issues/340)), which shares the kernel module.

The owner's report (2026-11-29): Helix's surround is excellent, `m` then `s`, with the menu at the bottom showing the actions; strop probably has surround but not as nice.

Strop has surround (`ds` `cs` `ys`, Visual `S`) and a card for pending keys. Both are half finished. Every row below was run on v0.79.0 (`2e8793d`) with `strop headless`.

| Typed | What happens today | Where |
|---|---|---|
| `ysiw{` on `make it sharp` | `make {it{ sharp`. `ysiwB` gives `BitB`, `cs"{` gives `{hi{` | [`normal/execute.rs:35`](../../crates/strop-engine/src/editor/normal/execute.rs): a third copy of the pair table, missing the brace row that [`visual/mod.rs:294`](../../crates/strop-engine/src/editor/visual/mod.rs) and [`resolve/objects.rs:317`](../../crates/strop-grammar/src/resolve/objects.rs) have |
| `yss)`, `ysiwt`, `ysiw*` | stays `PENDING` until Esc; nothing says why | [`parse.rs:196`](../../crates/strop-grammar/src/parse.rs) answers "incomplete" for a pair it will never accept |
| `dst` on `<b>hi</b>` | "not an editor command: dst" | tags are not a pair |
| `Space c`, then `ysiw"`, `ds"` or `cs"(` | only the first cursor's pair changes; the statusline still says `2×` | `execute.rs:24` takes the first resolution |
| `gb gb S"` | only the first occurrence is wrapped | `visual/mod.rs:290` reads the primary range |
| `V S{` on one line | `{wrap me up`, then `}line2`: the closing brace starts the next line | same function, byte ends of a linewise range |
| `ds`, `cs`, `ys`, `d`, `di`, `z`, `ctrl-w`, `"`, `q`, `@` pending | no card | [`which_key.rs:22`](../../crates/strop/src/render/which_key.rs): a fixed list of nine prefixes |
| `"` pending | the statusline shows `"�` | [`input.rs:399`](../../crates/strop-engine/src/editor/input.rs) stores a NUL placeholder, `display` prints it |
| `g` pending, 100×30 | one column, "+15 more"; six rows all read "last non-blank; line start, first non-blank, en…" | a row with six keys has one description; two columns need 2×48 cells |

What Helix does, and why it reads so well:

1. **Every pending key opens a box.** `m` shows "Match": `m` matching bracket, `s` surround add, `r` surround replace, `d` surround delete, `a` around, `i` inside. After `mi` a second box lists the objects.
2. **One short label per key.** Nothing is cut and nothing is shared between keys.
3. **Surround acts on every selection**, and the affected pair is visible before the last key.
4. **`m` as the pair means the nearest pair of any kind** (`mdm`, `mim`).

None of this needs Helix's keys. The outcome here: every pending key in strop shows what can follow, in labels that fit; `ds` `cs` `ys` and Visual `S` work at every cursor, show the pair they will touch, and accept every pair the card lists.

Non-goals: a setting to turn cards off or delay them; remapping; tags and function calls as pairs in the first cut (they need a name prompt and are a later issue); the selection commands (the companion RFC).

## Proof and test obligations

Stated before the design.

**Kernel** (new module `crates/strop-kernel/src/selections.rs`, shared with the companion RFC, which states `merge`): plain safe Rust, explicit loops over slices, no `Vec` growth, so every function is total.

```rust
/// Among `ranges`, the shortest one that holds `start..end` and, when
/// `strict`, is longer than it. The first of equals.
pub fn innermost(ranges: &[(usize, usize)], start: usize, end: usize, strict: bool) -> Option<usize>;

/// Where each edit of a batch starts once the whole batch is applied.
/// `edits` are `(start, end, new_len)`, ascending and apart (a batch
/// `validate_batch` accepted); `out[k]` receives edit `k`'s new start.
pub fn offsets(edits: &[(usize, usize, usize)], out: &mut [usize]);
```

| Claim | Statement over the extracted Rust |
|---|---|
| `innermost_holds` | a returned range holds `start..end`; with `strict` it is longer |
| `innermost_least` | no other range that qualifies is shorter, and none before it is as short |
| `innermost_none` | `None` exactly when no range qualifies |
| `offsets_spec` | `out[k]` is `start_k` plus the bytes edits before `k` added, minus the bytes they removed |
| `offsets_agrees` | `out[k]` equals `map_through_edits(start_k, …)` over the edits before `k` applied back to front: the one pass equals the fold [`mirror_insert`](../../crates/strop-engine/src/editor/cursor.rs) runs per cursor today |

Mutants (`proofs/mutants.py`): `innermost-first-not-shortest` (return the first holder) breaks `innermost_least`; `innermost-not-strict` (accept an equal range) breaks `innermost_holds`; `offsets-forgets-removed` (add `new_len` only) breaks `offsets_spec` and `offsets_agrees`. `innermost` chooses the nearest pair for `m`; `offsets` places every cursor after a batch. The batch itself is admitted by the existing `keep_disjoint` and `validate_batch` claims: a surround at N cursors is the 2N delimiter spans, sorted, filtered and validated, with no new admission code.

**Resolver** (`strop-grammar`, property tests and the Neovim differential): finding a pair stays in the grammar, because it reads the rope. `%`, `i(` and `a"` already share `bracket_pair` and `quote_pair` and diff clean against Neovim; surround calls the same two functions. Surround has no Neovim counterpart, so it is covered by state tests, and by one seeded property: a surround at N cursors equals the same surround applied at each cursor alone, last cursor first.

**Preview and execute.** `Resolved` gains the pair as data (`pair: Option<(Range, Range)>`, the opening and closing delimiter). The preview paints those two ranges; execute edits those two ranges. A test asserts the painted cells are the edited bytes for every pair in the table.

**Cards.** Cell-grid goldens per prefix. Two table tests, in the style of the existing coverage contract ([0003 §5.7](2026-09-01-modes-leader-and-house-style.md)): every key a card lists is accepted by the walker or the grammar, and every key they accept after that prefix is on the card.

## Decision and alternatives

### 1. The keys stay: `ds` `cs` `ys`, Visual `S`

`m` is Vim's mark key and `ma` is the most used mark; [the design contract §2.2](2026-08-31-vision-and-design.md) already rejected it for this role. `ds` `cs` `ys` are free in Vim (`s` is not a motion), already listed under Reassigned in `strop compat`, repeat with `.`, and are what vim-surround and nvim-surround taught most Vim users. A second spelling (`gm s`, `Space m s`) would be the "old way / new way" pair the working rules forbid, and it is one key longer. What made Helix feel good was the box, not the letter.

### 2. A card for every pending state, built from the tables that dispatch

The fixed prefix list goes. The rule: **when the walker is pending and the next key is one of a known set, a card lists the set.**

| Pending | Card | Rows come from |
|---|---|---|
| a trie prefix (`g` `z` `[` `]` `ctrl-w` `space …`) | its children | `BINDINGS`, as today |
| an operator (`d` `c` `y` `>` `gU` …) | "delete": `d` line · `i` inside… · `a` around… · `s` surrounding pair… (`d` `c` `y` only) · one row naming the motions | the operator row and the grammar tables |
| an object prefix (`di`, `va`) | the objects: `w` `W` `p` `t` `"` `'` `` ` `` `(` `[` `{` `<` `m` | the grammar's object table |
| `ds`, `cs`, `cs(`, `ysiw`, Visual `S` | the pairs: `( ) b` · `[ ] r` · `{ } B` · `< > a` · `" ' `` ` `` · `m` nearest · any other punctuation | the grammar's pair table |
| `"` | registers with their first line of content | the register store |
| `q` `@` | macro registers that hold something | the register store |
| `m` `'` `` ` `` | marks (as today) | the mark store |

No card for `r`, `f` `t` `F` `T`: any character follows.

Three changes make this one source:

- **The grammar owns its tables as data.** `parse.rs` matches object and pair characters in code today, and the pair table exists three times. Objects and pairs become two `const` tables in `strop-grammar` (characters, meaning, short label); `parse`, `resolve`, the engine and the card read them. The brace bug in the table above cannot recur with one table.
- **A label per key.** `Binding` gains `labels: &'static [&'static str]`, one per key the row expands to, at most 28 cells; an empty slice means the description is the label. `g_ g0 g^ g$ gj gk` then read "last non-blank", "line start", and so on. Help keeps the long description. A test pins the count.
- **Columns by width.** As many columns as fit, in section order. A test asserts no prefix card is cut at 100×30.

Cards open at once, as they do today for `g` and `Space`: no timer, nothing off the event loop, deterministic frames. The card is drawn at the bottom and never takes input.

Alternative considered: a pause before the card, as which-key.nvim does. It needs a clock in the input path and tests that wait. Rejected unless the operator card proves distracting in use; that would be a new decision.

### 3. Surround, finished

- **One pair table** (above). A character outside it is refused at once with a message; no more silent `PENDING`.
- **`m` is the nearest pair.** `dsm`, `csm"`, and the objects `im` `am` take the innermost of the pairs around the cursor (`innermost`). `im` `am` are not Vim objects, so nothing changes meaning.
- **Any other punctuation wraps with itself**: `ysiw*` gives `*word*`, as Visual `S*` already does.
- **`yss`** wraps the line's text, without its indent.
- **Every cursor and every selection.** Each cursor resolves its own pair; the delimiter spans form one validated batch and one undo step. Two cursors inside the same pair change it once.
- **The pair is shown before the last key.** After `ds(` the two delimiters are painted from the same `Resolved` execute will use.
- **Visual line mode**: `V S{` puts each brace on its own line and indents the body one level.
- **A count picks the pair**: `2ds(` deletes the second pair out.
- Later, with a name prompt: `t` for tags (`dst`, `cst`, `ysiwt`) and `f` for a call (`ysiwf`).

## Compatibility and delivery

No key changes meaning. New: `m` as a pair and as an object, `yss`, punctuation pairs, more cards. `strop compat` gains `im am` in the binding table; Reassigned is unchanged.

Order (issues carry the detail):

1. [#342](https://github.com/stropdev/strop/issues/342) the brace bug, alone, in v0.80.0: one table row and a test.
2. [#343](https://github.com/stropdev/strop/issues/343) kernel `selections`: `merge`, `offsets`, `innermost`, claims and mutants.
3. [#344](https://github.com/stropdev/strop/issues/344) cards for every trie prefix and absorber, labels per key, columns.
4. [#345](https://github.com/stropdev/strop/issues/345) grammar tables as data; operator, object and pair cards.
5. [#346](https://github.com/stropdev/strop/issues/346) surround at every cursor, shown before it happens; `m`, `yss`, punctuation, counts, Visual line.
6. [#347](https://github.com/stropdev/strop/issues/347) tags and calls (v0.82.0).

Finish line: every row of the problem table has a test that fails on `2e8793d`.

## Decision log and as-built notes

- 2026-11-29, drafted from the owner's report. Awaiting the maintainer's decision; the one question is in `blocked_on`.
