---
rfc: 2026-12-31-editing-grammar-completion-and-pruning
title: Editing Grammar Completion & Pruning (Marks on m, Prefix-Free Surround, 6 Multi-Selection Constructors, Subwords, AST Swap, Byte-Exact Pipe & Ex Freeze)
status: accepted
implementation: not-started
authors: [Carbon, Tarek Nawara]
created: 2026-12-31
updated: 2026-12-31
issue: https://github.com/stropdev/strop/issues/1214
milestone: '0.86-M2: Editing Grammar Completion & Pruning'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Editing Grammar Completion & Pruning

## Problem and observable outcome

Tracking epic: [#1214](https://github.com/stropdev/strop/issues/1214). Delivery tickets (`0.86-M2`): [#1102](https://github.com/stropdev/strop/issues/1102), [#347](https://github.com/stropdev/strop/issues/347), [#353](https://github.com/stropdev/strop/issues/353), [#1219](https://github.com/stropdev/strop/issues/1219), [#1220](https://github.com/stropdev/strop/issues/1220), [#1221](https://github.com/stropdev/strop/issues/1221), [#1222](https://github.com/stropdev/strop/issues/1222), [#1223](https://github.com/stropdev/strop/issues/1223). Amends [`2026-08-31-vision-and-design.md`](2026-08-31-vision-and-design.md) (Doctrine 1), [`2026-11-29-pending-key-cards-and-surround.md`](2026-11-29-pending-key-cards-and-surround.md), [`2026-11-29-many-selections.md`](2026-11-29-many-selections.md), and finishes the unshipped D1 slice of [`2026-12-28-synchronous-syntax-wrap-and-core-editing.md`](2026-12-28-synchronous-syntax-wrap-and-core-editing.md) (`#1168`).

Strop's editing grammar factors cleanly as:

$$\mathcal{G}_{\text{edit}} \;=\; \mathcal{C}_{\text{comp}} \;\circ\; \Big(\mathcal{T}_{\text{op}} \;\times\; \big(\mathcal{N}_{\text{motion}} \;\uplus\; \mathcal{O}_{\text{object}}\big)\Big)$$

Combining `Op × Target` with Doctrine 2 (`Preview == Execute` over synchronous `< 2 MiB` tree-sitter) gives Strop both Helix's visual transparency and Vim's symbolic `.` dot-repeat. However, an audit of `v0.85.4` `HEAD` exposes **seven concrete algebraic gaps and split-brains** plus **four pieces of dead grammar clutter**:

1. **Marks/Surround Split-Brain (`#1102`, `#347`, `T11`):** RFC `#1168` D1 was marked `complete`, yet `HEAD` still binds `m` to `ms`/`mr`/`md`, relegates marks to 3-key `gm{a-z}`, omits cross-file `m{A-Z}`, and lacks `f` (function call) / `t` (HTML/XML tag) surround.
2. **Multi-Selection Starvation (`#353`, `T12`):** Strop proved a complete Ring-0 `SelectionSet` kernel (`merge`, `offsets`, `piece`, `each_merged` across 49 verbs), yet `HEAD` only constructs multi-selections via literal `gb`/`gB` — Visual `s` is still bound to `Change`, `Q` and `Space c`/`C` are absent, and `Space m` has only one child (`Space m x`).
3. **No Subword Grammar (`#1219`, `T07`):** Compound identifiers (`parse_open_target`, `LspWorkspaceEdit`) have no `camelCase`/`snake_case` motion or text object, breaking `.`-repeat on identifier segments.
4. **No AST Parameter Navigation or Sibling Swap (`#1220`, `T10`):** `@parameter.{inner,outer}` already ships for `ia`/`aa`, but `]a`/`[a` and `>a`/`<a` are absent.
5. **Linewise-Only, Single-Cursor Pipe (`#1221`, `T17`, `E7`):** `Op::Filter` forces `on_lines() == true` and `Cursors::One`, making inline sub-span piping (`via`, `vi{` through `jq`/`kerf`/`sd`) impossible without corrupting surrounding tokens.
6. **Restricted `gf`/`gF` & Broken Changelist (`#1222`, `T05`, `T14`):** `gf`/`gF` works only in `[Shell Output]` and `ExcerptSet`, changelist entries (`g;`/`g,`) are not remapped through `holders::remap`, and `` `. `` jumps to the oldest change instead of the newest (`docs/specs/positions.md:140`).
7. **Unwired `=` Stub & Dead Grammar (`#1223`):** `Op::Reindent` (`=`) is parsed only to refuse despite `strop-core::indent` existing, while `g?` (Rot13), dead stubs `gw`/`zf`/`zo`/`zc`, the `q:`/`q/`/`q?` command-line split window, and Ex sprawl bloat key-space and `editor/ex` (9,810 LOC across 45 files).

**Observable outcome.**

- Marks live on `m{a-zA-Z}`; surround lives on prefix-free `ys`/`yss`/`cs`/`ds`/Visual `S` (including `f` call and `t` tag); `gm` and `ms`/`mr`/`md` are deleted.
- All 6 multi-selection constructors (`Visual s`, `Visual Alt-s`/`Space m l`, `Space m k`/`K`, `Space m n`/`p`, `Space c`/`C`, `Q`) work seamlessly with Ring-0 `SelectionSet`.
- Subwords (`Alt-w`/`Alt-b`/`Alt-e`, `i_`/`a_`), AST parameter jump/swap (`]a`/`[a`, `>a`/`<a`), byte-exact Visual `|` / `Space |` over `SelectionSet`, universal `gf`/`gF`, remapped `g;`/`g,`/`` `. ``, and `=` (`Op::Reindent`) all ship through the pure `strop-grammar::resolve` path.
- `g?`, `gw`, `zf`/`zo`/`zc`, and the `q:`/`q/`/`q?` split window are deleted, and the Ex command surface is permanently frozen.

**Non-goals.** Stateful code folding (`zf`/`zo`/`zc`); Vimscript (`:map`, `:autocmd`, `:abbreviate`, `:digraphs`, `:tabs`, `:tabdo`, `:tcd`, `:mksession`).

## Proof and test obligations

- **Prefix-freeness (`E5`):** Moving surround to `ys`/`cs`/`ds`/Visual `S` preserves zero internal-node/leaf collisions in the Normal/Operator-Pending/Visual key tries (not checked by a model: `models/relational/StropKeys.als` assumes that the built-in table is prefix-free), because `s` is never a motion in Operator-Pending mode. (Compile-time merged user-vs-builtin `[keys.*]` prefix-collision rejection is tracked in [#1230](https://github.com/stropdev/strop/issues/1230).)
- **Exhaustive holder remapping (`E4`, `POS-1`):** Changelist entries are added to the `..`-free `holders::remap` struct destructuring so future edits cannot leave stale changelist offsets (`#1222`).
- **Simultaneous multi-selection splicing (`E4`):** Visual `|` / `Space |` over `SelectionSet` and all 6 selection constructors route through Ring-0 `selections::merge` + `apply_batch_eq_simultaneous` (`#353`, `#1221`).
- **Preview == Execute (`E5`, Doctrine 2):** Subword objects (`i_`/`a_`), AST swap (`>a`/`<a`), surround (`ys`/`cs`/`ds`), and Visual `s` all compute live preview highlights through `strop-grammar::resolve`.
- **Differential & conformance checks:** Every new/fixed command gets headless/unit tests, Neovim differential coverage where Vim defines semantics (`m`, `'`/`` ` ``, `g;`/`g,`/`` `. ``, `=`, `gf`), and updated `docs/basis/tools.toml` statuses closing `T05`, `T07`, `T10`, `T11`, `T12`, `T14`, and `T17`.

## Decision and alternatives

### D1. Marks on `m{a-zA-Z}`, Prefix-Free Surround on `ys`/`yss`/`cs`/`ds`/Visual `S` (`#1102`, `#347`)

- Normal `m{a-z}` sets buffer-local marks; `m{A-Z}` sets global cross-file marks (opening the target file on `'A` / `` `A `` via the jump trail). `gm` is deleted with no alias.
- Surround occupies the unused Operator-Pending `s` slot: `ys{motion/obj}{pair}`, `yss{pair}`, `cs{old}{new}`, `ds{pair}`, and Visual `S{pair}` (`R` remains linewise visual change). `{pair}` supports brackets, quotes, `f` (function call with live callee preview), and `t` (HTML/XML `<tag>`/`</tag>`).
- Keep `im`/`am` ("nearest surrounding pair") so `dim`/`cim`/`dsm` remain ergonomic. Delete `ms`/`mr`/`md` cleanly with zero shims.

### D2. Complete the Six Multi-Selection Constructors (`#353`)

Unlock Strop's already-proved Ring-0 `SelectionSet` kernel with six orthogonal constructors:
1. **Visual `s`**: select all regex matches inside current selection(s) with live preview (Visual `c` remains change).
2. **Visual `Alt-s` / `Space m l`**: split selection(s) onto one selection per line.
3. **`Space m k` / `Space m K`**: keep / drop selections matching regex.
4. **`Space m n` / `Space m p`**: rotate primary cursor forward / backward across `SelectionSet`.
5. **`Space c` / `Space C`**: add cursor on line below / above (preserving target column).
6. **`Q`**: plant a stationary cursor at the current position without losing existing cursors.

### D3. Subword Motions & Text Objects (`#1219`)

- `Alt-w`, `Alt-b`, `Alt-e` navigate subword boundaries across `snake_case`, `SCREAMING_SNAKE`, `camelCase`, `PascalCase`, and numeric runs.
- `i_` selects the inner subword segment; `a_` selects the segment plus its adjacent `_` separator (so `da_` leaves clean identifier syntax and `.` repeats cleanly across different-length segments).

### D4. AST Parameter Navigation & Sibling Swap (`#1220`)

- `]a` / `[a` jump to next / previous `@parameter.inner` using the already-shipped synchronous `< 2 MiB` `StructuralOracle`.
- `>a` / `<a` swap the current `@parameter.inner` span with its right / left sibling inside the enclosing parameter/argument list as one atomic `World::transact` step (repeatable with `.`).

### D5. Byte-Span Exact Visual `|` / `Space |` (`#1221`)

- Keep `!{motion}cmd` linewise for POSIX `vi` / Neovim parity.
- Make **Visual `|` and `Space |`** characterwise/byte-span exact across every selection in `SelectionSet`: each `[start, end)` byte range is piped independently to the external filter (`jq`, `kerf`, `sd`), validated against `BufferRevision` (`E3`), and spliced back in one simultaneous batch transaction (`E4`).

### D6. Universal `gf`/`gF` & Remapped Changelist (`#1222`)

- Lift `gf`/`gF` (`path[:line[:col]]`) out of `[Shell Output]`/`ExcerptSet` special cases into general buffer navigation, resolving relative to the current buffer's directory and project root.
- Route changelist entries through `holders::remap` (`POS-1`) and fix `` `. `` to jump to the newest edit location, removing the `today:` bug from `docs/specs/positions.md`.

### D7. Wire `=` (`Op::Reindent`), Prune Dead Grammar & Freeze Ex (`#1223`)

- Connect existing `Op::Reindent` (`={motion}`, `==`, Visual `=`) to `strop-core::indent` (~40 LOC).
- Delete `Op::Rot13` (`g?`), dead stubs `Op::FormatKeep` (`gw`) and `Op::Fold` (`zf`/`zo`/`zc`), and the `q:`/`q/`/`q?` command-line split window (documenting deliberate exclusions in `strop compat`).
- **Ex Command Freeze:** Keep `:w`, `:q`, `:e`, `:b`, `:bd`, `:sp`, `:vs`, `:s`, `:g`/`:v`, `:norm`, `:cdo`/`:cfdo`, `:sort`, `:!`, `:r !`, `:set {ro,mouse,wrap,linebreak,breakindent,textwidth}`, `:trust`, `:explain`, `:recover`, `:theme`, `:detach`, and `:loc` (`#1215`). Permanently reject Vimscript/Ex sprawl (`:tabs`, `:tabdo`, `:tcd`, `:mksession`, `:digraphs`, `:map`, `:abbreviate`, `:autocmd`).

### Alternatives considered

- **Keep `ms`/`mr`/`md` and leave marks on `gm`.** Rejected: violates accepted RFC `#1168` D1, costs an extra keystroke on every mark, loses `mA..mZ`, and is unnecessary because `ys`/`cs`/`ds` are already 100% prefix-free.
- **Make `!` characterwise instead of keeping `!` linewise and making `|` / `Space |` byte-exact.** Rejected: breaks Neovim differential parity on `!` while `|` / `Space |` gives clean, discoverable inline piping.

## Compatibility and delivery

All eight tickets execute cleanly inside `0.86-M2` (Milestone #109) with zero shims or dual paths:
1. `#1102` + `#347` (marks on `m{a-zA-Z}`, surround on `ys`/`yss`/`cs`/`ds`/Visual `S` with `f`/`t`, delete `gm`/`ms`/`mr`/`md`).
2. `#353` (6 multi-selection constructors: Visual `s`, Visual `Alt-s`/`Space m l`, `Space m k`/`K`, `Space m n`/`p`, `Space c`/`C`, `Q`).
3. `#1219` (subword `Alt-w`/`b`/`e`, `i_`/`a_`).
4. `#1220` (AST `]a`/`[a`, `>a`/`<a`).
5. `#1221` (byte-exact Visual `|` / `Space |` over `SelectionSet`).
6. `#1222` (universal `gf`/`gF`, remapped `g;`/`g,`/`` `. ``).
7. `#1223` (wire `=` reindent, delete `g?`/`gw`/`zf`/`q:`, freeze Ex).

## Decision log and as-built notes

- **2026-12-31:** Accepted for `0.86-M2` under Epic [#1214](https://github.com/stropdev/strop/issues/1214). Implementation not yet started (`v0.85.4` still ships `ms`/`mr`/`md` + `gm` and single-item `Space m`).
