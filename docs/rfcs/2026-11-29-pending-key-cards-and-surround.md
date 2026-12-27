---
rfc: "2026-11-29-pending-key-cards-and-surround"
title: "Show what can follow every pending key, and put surround behind a match prefix on `m`"
status: "accepted"
implementation: "partial"
authors: ["Fable"]
created: "2026-11-29"
updated: "2026-12-27"
issue: "https://github.com/stropdev/strop/issues/339"
milestone: "v0.81.0"
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Show what can follow every pending key, and put surround behind a match prefix on `m`

## Problem and observable outcome

Tracking issue: [#339](https://github.com/stropdev/strop/issues/339). Companion: [many selections](2026-11-29-many-selections.md) ([#340](https://github.com/stropdev/strop/issues/340)), which shares the kernel module. This amends §2.2 and §2.3 of [the design contract](2026-08-31-vision-and-design.md).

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

The outcome: every pending key in strop shows what can follow, in labels that fit; surround lives behind `m` as in Helix, works at every cursor, shows the pair it will touch, and accepts every pair the card lists.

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

**The differential keeps its mark cases.** Marks move from `m{a}` to `gm{a}` (below). The harness spells a corpus `m{x}` as `gm{x}` on strop's side, so `3Gma1Gd'a` and the generated mark targets still diff against Neovim and no reason is added to the known-divergence list. `mm` is an alias of `%` and is checked against the `%` cases. Visual `S` returns to Vim's meaning and joins the corpus.

**Preview and execute.** `Resolved` gains the pair as data (`pair: Option<(Range, Range)>`, the opening and closing delimiter). The preview paints those two ranges; execute edits those two ranges. A test asserts the painted cells are the edited bytes for every pair in the table.

**Cards.** Cell-grid goldens per prefix. Two table tests, in the style of the existing coverage contract ([0003 §5.7](2026-09-01-modes-leader-and-house-style.md)): every key a card lists is accepted by the walker or the grammar, and every key they accept after that prefix is on the card.

## Decision and alternatives

### 1. `m` is the match prefix; marks are set with `gm`

> **Superseded on 2026-12-27** by [section 5](#5-amendment-of-2026-12-27-marks-return-to-m-surround-is-ys-cs-ds): marks return to `m`, and surround is `ys` `cs` `ds` and Visual `S`. This section is kept as the record of the choice of 2026-11-29 and of its reasons.

Decided by the owner (2026-11-29), against this RFC's first recommendation to keep `ds` `cs` `ys`.

| Key | Does | Helix |
|---|---|---|
| `ms{motion}{pair}` | add a pair around the motion's text: `msiw(` | `miw` then `ms(` |
| `mss{pair}` | add a pair around the line's text, without its indent | |
| Visual `ms{pair}` | add a pair around each selection | `ms(` |
| `mr{pair}{pair}` | replace a pair: `mr("` | `mr("` |
| `md{pair}` | delete a pair: `md(` | `md(` |
| `mm` | jump to the matching bracket (an alias of `%`, which stays) | `mm` |
| `mi{object}` / `ma{object}` | select inside / around the object. In Normal it is `vi` / `va`; in Visual it is `i` / `a` | `mi(` / `ma(` |

`miwms(` therefore types the same in strop and in Helix. `ms` takes a motion in Normal because strop has a cursor there, not a selection; that keeps verb, then object.

**Where marks go: `gm{a-z}`.** `'a` and `` `a `` jump as before; only setting moves. The reasons for `gm`:

- It is unbound in strop today (`gm` is on the Missing list), so nothing a strop user types changes except `m` itself.
- What a Vim user loses is `gm`, "go to the middle of the screen line". Strop has no soft wrap, so that motion would only ever mean "half the window's width".
- It keeps the letter: `gma` reads as "mark a", one key longer than `ma`. The `g` card lists it, and the card with the live marks moves to `gm`.
- It works in Visual, where Vim's `m` also sets marks.

Rejected homes: `M` (Vim's middle-of-window motion, which strop binds and the differential covers); `Space m` (the leader is for strop's own commands, a mark is Vim's; and the selections card of the companion RFC lives there); keeping `m{letter}` for the letters Helix does not use (`ma`, the most used mark, is one Helix uses); a sub-key inside the match card (`mk{a}`: the same length as `gm{a}`, and it puts a second card level between the key and the marks).

When `'x` or `` `x `` finds no mark, the message names `gm`, so a Vim hand that typed `ma` learns the new key at the first jump.

**`ds` `cs` `ys` and Visual `S` go.** They are not kept as second spellings:

- They are the same length as `md` `mr` `ms`, so nothing is saved by keeping them.
- They are not free. `ds` and friends are a special case inside the operator parser ([`parse.rs:168`](../../crates/strop-grammar/src/parse.rs)); keeping them keeps two parse paths, two sets of tests, two sets of help rows and an `s` row on every operator card.
- Removing Visual `S` as surround gives it back to Vim (change the selected lines). The list of keys strop reassigns then loses two entries (`ds cs ys`, Visual `S`) as it gains `m` and `gm`.
- The working rules forbid "old way / new way" pairs, and strop is in alpha.

If the owner wants them back, they are a parser case and three help rows; the decision is recorded here so that is a deliberate act.

### 2. A card for every pending state, built from the tables that dispatch

The fixed prefix list goes. The rule: **when the walker is pending and the next key is one of a known set, a card lists the set.**

| Pending | Card | Rows come from |
|---|---|---|
| a trie prefix (`g` `z` `[` `]` `ctrl-w` `space …`) | its children | `BINDINGS`, as today |
| `m` | "match": `m` matching bracket · `s` surround… · `r` replace pair… · `d` delete pair… · `i` select inside… · `a` select around… | `BINDINGS` |
| an operator (`d` `c` `y` `>` `gU` `ms` …) | "delete": `d` line · `i` inside… · `a` around… · one row naming the motions | the operator row and the grammar tables |
| an object prefix (`di`, `va`, `mi`, `ma`) | the objects: `w` `W` `p` `t` `"` `'` `` ` `` `(` `[` `{` `<` `m` | the grammar's object table |
| `md`, `mr`, `mr(`, `msiw`, Visual `ms` | the pairs: `( ) b` · `[ ] r` · `{ } B` · `< > a` · `" ' `` ` `` · `m` nearest · any other punctuation | the grammar's pair table |
| `"` | registers with their first line of content | the register store |
| `q` `@` | macro registers that hold something | the register store |
| `gm` `'` `` ` `` | marks | the mark store |

No card for `r`, `f` `t` `F` `T`: any character follows.

Three changes make this one source:

- **The grammar owns its tables as data.** `parse.rs` matches object and pair characters in code today, and the pair table exists three times. Objects and pairs become two `const` tables in `strop-grammar` (characters, meaning, short label); `parse`, `resolve`, the engine and the card read them. The brace bug in the table above cannot recur with one table.
- **A label per key.** `Binding` gains `labels: &'static [&'static str]`, one per key the row expands to, at most 28 cells; an empty slice means the description is the label. `g_ g0 g^ g$ gj gk` then read "last non-blank", "line start", and so on. Help keeps the long description. A test pins the count.
- **Columns by width.** As many columns as fit, in section order. A test asserts no prefix card is cut at 100×30.

Cards open at once, as they do today for `g` and `Space`: no timer, nothing off the event loop, deterministic frames. The card is drawn at the bottom and never takes input. Each action appears on one card under one key: the match card shows the `m` forms and nothing else spells them.

Alternative considered: a pause before the card, as which-key.nvim does. It needs a clock in the input path and tests that wait. Rejected unless the operator card proves distracting in use; that would be a new decision.

### 3. Surround, finished

- **One pair table** (above). A character outside it is refused at once with a message; no more silent `PENDING`.
- **`m` is the nearest pair.** `mdm`, `mrm"`, and the objects `im` `am` (so `mim`, `dim`, `vam`) take the innermost of the pairs around the cursor (`innermost`). `im` `am` are not Vim objects, so nothing changes meaning.
- **Any other punctuation wraps with itself**: `msiw*` gives `*word*`.
- **Every cursor and every selection.** Each cursor resolves its own pair; the delimiter spans form one validated batch and one undo step. Two cursors inside the same pair change it once.
- **The pair is shown before the last key.** After `md(` the two delimiters are painted from the same `Resolved` execute will use.
- **Visual line mode**: `V ms{` puts each brace on its own line and indents the body one level.
- **A count picks the pair**: `2md(` deletes the second pair out.
- `ms`, `mr` and `md` repeat with `.`.
- Later, with a name prompt: `t` for tags (`mdt`, `mrt`, `msiwt`) and `f` for a call (`msiwf`).

### 4. Proposed text for doctrine 1

`AGENTS.md` doctrine 1 names one exception today (search patterns). The owner's two decisions of 2026-11-29 add a second. The wording, for the owner to apply to `AGENTS.md`:

> A second stated exception: two keys follow Helix. `m` is the match prefix (`ms` `mr` `md` add, replace and delete a surrounding pair, `mm` jumps to the matching bracket, `mi` `ma` select inside and around an object); a mark is set with `gm{a-z}` and `'` and `` ` `` jump to it as in Vim. Visual `s` selects every match of a pattern inside the selection; `c` changes it, as in Vim. Both are listed under Reassigned in `strop compat` with the Neovim meaning and where it went. A difference from Neovim outside the listed exceptions is still a bug.

`strop compat` Reassigned then reads, for these keys: `m` (Neovim: set a mark; strop: the match prefix, marks are `gm`), `gm` (Neovim: middle of the screen line; strop: set a mark), Visual `s` (Neovim: change the selection; strop: select matches inside, `c` changes). It loses `ds cs ys` and Visual `S`.

### 5. Amendment of 2026-12-27: marks return to `m`; surround is `ys` `cs` `ds`

Decided by the maintainer on 2026-12-27. The decision reached this record through the coordinating session. It supersedes the choice of 2026-11-29 in section 1, and the spellings in sections 3 and 4. Section 2 (the cards) and the behaviour in section 3 stand. Issue: [#1102](https://github.com/stropdev/strop/issues/1102).

| Key | Does |
|---|---|
| `m{a-z}`, Normal and Visual | set a mark, as in Vim. `'a` and `` `a `` jump as before |
| `ys{motion}{pair}` | add a pair around the motion's text: `ysiw(` |
| `yss{pair}` | add a pair around the line's text, without its indent |
| Visual `S{pair}` | add a pair around each selection |
| `cs{pair}{pair}` | replace a pair: `cs("` |
| `ds{pair}` | delete a pair: `ds(` |
| `gm` | nothing. It returns to the Missing list as Vim's "middle of the screen line" |
| Visual `R`, `C` | change the selected lines, as now. `S` leaves that row |

What does not change: the pair table; `m` as the nearest pair (`dsm`, `csm"`) and the objects `im` `am`; punctuation that wraps with itself; one batch at every cursor and selection; the pair painted before the last key; a count that picks the pair (`2ds(`); `.`; the Visual-line form (`V` then `S{`). The kernel module `selections` and its claims are untouched.

**Why the choice of 2026-11-29 is reversed.**

- Doctrine 1 promises Neovim's keys, and `ma` is the mark a Vim hand reaches for first. The outside critique of 0.83.0 named `m` as the key that breaks the promise ([record](2026-12-26-independent-critique-0.83.md), verdict 10).
- The reason for the `m` prefix was that strop and Helix would type the same (`miwms(`). 0.82.0 removed `mm`, `mi` and `ma`, so they no longer do. What was left of the prefix was three surround keys.
- `ys` `cs` `ds` and Visual `S` are the spellings of vim-surround, which is what a Vim user who surrounds already types. They were this RFC's first recommendation.
- The objection of 2026-11-29 to two parse paths does not apply: the `m` forms are removed, not kept beside the new ones. The other objection, an `s` row on every operator card, is now the way these keys are found.

**No second spelling.** `gm{a-z}` is removed, not kept as an alias, and `ms` `mr` `md` are removed. The working rules forbid old and new pairs, and strop is in alpha.

**No `Space` entry.** A mark is Vim's and surround is an operator form; neither is one of strop's own commands. Discovery is on the cards: after `y`, `c` and `d` the operator card gains a row for `s` (add, replace and delete a surrounding pair), and the card with the live marks moves from `gm` back to `m`.

**Visual `S`, not `gS`.** `S` is vim-surround's key. Its cost is that Vim's own Visual `S` (change the selected lines, the same as `R`) is taken; `R` and `C` still do that. `gS` collides with nothing in strop or Neovim, and nobody's hands know it: in vim-surround, Visual `gS` is a different command. The maintainer chose `S`.

**Doctrine 1.** The exception for `m` goes. The wording, applied to `AGENTS.md` by the pull request that moves the keys:

> A second stated exception: Visual `s` selects every match of a pattern inside the selection; `c` changes it, as in Vim. Surround uses vim-surround's keys: `ys` `cs` `ds` add, replace and delete a surrounding pair, and Visual `S` wraps the selection (`R` changes the selected lines). They are listed in `strop compat` with the Neovim meaning. A difference from Neovim outside the listed exceptions is still a bug.

`strop compat` then loses `m` (Normal and Visual) and `gm` from Reassigned, lists `gm` under Missing, and gains Visual `S` (Neovim: change the selected lines; strop: wrap the selection, `R` changes the lines) and `ds` `cs` `ys`, as before #363.

**Delivery.** One pull request moves the keys ([#1102](https://github.com/stropdev/strop/issues/1102)): the grammar, the bindings, the cards, the message of a mark that is not set, help, `strop compat`, the docs, doctrine 1, the differential's mark cases and the tape version. Tags and calls ([#347](https://github.com/stropdev/strop/issues/347), now `dst`, `cst`, `ysiwt`, `ysiwf`, `dsf`) follow directly, so these keys move once. Sessions keep their marks. A recorded macro or tape that contains `gm{a}` or an `m` surround form needs recording again.

## Compatibility and delivery

`m{a-z}` stops setting marks; `gm{a-z}` sets them. `ds` `cs` `ys` stop being surround and Visual `S` changes lines again. New: the `m` forms, `im` `am`, punctuation pairs, more cards. Sessions keep their marks; recorded macros that contain `m{a}` or the old surround keys need re-recording (alpha).

Order (issues carry the detail):

1. [#342](https://github.com/stropdev/strop/issues/342) the brace bug, alone, in v0.80.0: one table row and a test.
2. [#343](https://github.com/stropdev/strop/issues/343) kernel `selections`: `merge`, `offsets`, `innermost`, claims and mutants.
3. [#344](https://github.com/stropdev/strop/issues/344) cards for every trie prefix and absorber, labels per key, columns.
4. [#345](https://github.com/stropdev/strop/issues/345) grammar tables as data; operator, object and pair cards.
5. [#363](https://github.com/stropdev/strop/issues/363) the key move: the `m` forms, marks on `gm`, the old spellings removed, the differential's mark cases kept.
6. [#346](https://github.com/stropdev/strop/issues/346) surround at every cursor, shown before it happens; nearest pair, punctuation, counts, Visual line.
7. [#347](https://github.com/stropdev/strop/issues/347) tags and calls (v0.82.0).

Finish line: every row of the problem table has a test that fails on `2e8793d`, spelled with the `m` forms.

## Decision log and as-built notes

- 2026-11-29, drafted from the owner's report with the recommendation to keep `ds` `cs` `ys` and Visual `S`.
- 2026-11-29, **accepted by the owner with one change**: surround moves to a Helix-style `m` prefix (`ms` `mr` `md` `mm` `mi` `ma`), keeping the card, the nearest pair, the batch at every cursor and the fixes. The decision reached this record through the coordinating session. Consequences written here: marks are set with `gm`; `ds` `cs` `ys` and Visual `S` are removed, not kept as second spellings; §2.2 and §2.3 of the design contract are amended; the doctrine-1 wording is in §4 and is the owner's to apply to `AGENTS.md`.
- 2026-11-30, **as built** (#342, #343, #344, #345, #363, #346; #347 tags and calls stays for v0.82.0):
  - The kernel module `selections` ships `merge`, `offsets` and `innermost` with every claim of both RFCs in `proofs/Audit.lean`. `offsets` and `innermost` use saturating arithmetic and a guarded subtraction so that both are total (`offsets_total`, `innermost_spec`); `offsets_spec` and `offsets_agrees` carry the batch geometry and a no-overflow bound as hypotheses. Paired mutants calibrate the property claims: `innermost-not-strict` and `innermost-first-not-shortest` patch `Qualifies` and `Chosen` with the Rust, `offsets-forgets-removed-paired` patches `satOffset`; `offsets-forgets-removed` alone breaks `offsets_spec`.
  - `md` `mr` `ms` `mm` `mi` `ma` are grammar atoms behind the `m` row prefix: `parse` reads them (`ms` takes a motion then a pair, `mss` the line, `mi` / `ma` an object), and `Command.op` is `None` for them; the dispatcher sends surround targets to `normal/surround.rs` and `mi` / `ma` into Visual. A pair key that can never complete is `Invalid` at once. Any ASCII punctuation outside the table wraps with itself (`ms`, the second key of `mr`); finding a pair (`md`, the first key of `mr`) takes the table's keys and `m`.
  - Cards are `editor::cards::pending_card`, a free function (the ratchet on `impl Editor` blocks), and the renderer only lays rows out. Which key waits for a pair or an object is the grammar's answer (`expects_pair`, `expects_object`), not a list of spellings. A key that is a surface's own (help's `]]`, `Handler::Contextual`) is left off the cards, and the register card lists the registers a yank or macro writes (`:reg` keeps showing `.` `:` `%` `/`). The column rule shortens descriptions to `LABEL_CELLS` before giving up a column.
  - The differential spells marks and the matching bracket with tokens, `<mark>` (Neovim `m`, strop `gm`) and `<match>` (Neovim `%`, strop `mm`), rather than rewriting `m{x}` inside arbitrary key strings, where an `m` may be inserted text. Visual `S` and `mm` cases joined the corpus.
  - Visual `ms` wraps every selection; the Visual-line form puts the opening delimiter at the first line's indent and the body one indent unit in. `Resolved.pair` carries the two delimiters; for `ms` they are the empty places it inserts at, and the preview after `ms` and a motion paints the motion's range per cursor.

- 2026-12-27, **amended by the maintainer**: marks return to `m{a-z}`; surround is `ys` `yss` `cs` `ds` and Visual `S`; `gm` is removed with no alias; no `Space` entry; the cards after `y`, `c` and `d` gain a surround row. Section 5 has the keys and the reasons, and supersedes the choice of 2026-11-29 in section 1. The decision reached this record through the coordinating session. Not built yet: [#1102](https://github.com/stropdev/strop/issues/1102), then [#347](https://github.com/stropdev/strop/issues/347). The title of this RFC keeps its wording of 2026-11-29.
