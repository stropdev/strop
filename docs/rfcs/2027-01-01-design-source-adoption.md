---
rfc: 2027-01-01-design-source-adoption
title: "Design source adoption: take palettes, roles, glyphs, keys and locations from Collet's design data, and conform by audit"
status: accepted
implementation: not-started
authors: [Claude, Tarek Nawara]
created: 2027-01-01
updated: 2027-01-01
issue: https://github.com/stropdev/strop/issues/1234
milestone: '0.87-M4: Design Source Adoption & Conformance'
supersedes: []
superseded_by: []
blocked_on: ["collet-dev/collet docs/rfcs/0016-design-source-and-first-party-conformance.md (extraction of the design data)"]
---

# RFC: Design source adoption

## Problem and observable outcome

Tracking issue: [#1234](https://github.com/stropdev/strop/issues/1234). Companion RFC: [First-party loops and the contract with Collet](2027-01-01-first-party-loops-and-collet-contract.md). The Collet side is `docs/rfcs/0016-design-source-and-first-party-conformance.md` in `collet-dev/collet`; the charter is `docs/rfcs/0015-loop-cut-ownership-charter.md` in the same repository.

strop and Collet are meant to look and behave as one system. They are kept alike by hand today:

- **The accent is written twice.** `#E8985F` is a constant in `crates/strop-core/src/theme/copper.rs` and another in Collet's `crates/collet-term/src/palettes.rs`.
- **So are whole palettes.** strop's `copper`, `alder` and `copper-light` have counterparts in Collet with the same base and accent, under other names (`strop-copper`, `alder-olive`, `alder-light`). strop's `carbide` has none.
- **Syntax roles differ.** strop has sixteen and Collet's token set has seven, so one file can look different in the editor and in the pager.
- **Two fuzzy scorers rank the same names.** strop uses `nucleo-matcher`; `stride pick` uses the scorer in `collet-index`.
- **strop is not in the key canon's matrix** (Collet RFC-0009, section 7.4), so nobody can see where its keys differ.

**Observable outcome.** A change to a colour, role or mark is made once and reaches strop through a version bump. `stride doctor` can tell that strop is behind. The same diff hunk, file list and location look the same in strop and in `seam`.

**Non-goals.** Moving strop to Collet's render kit. Adopting `collet-cli`'s parser. One syntax engine for both. Changing Vim's keys to match the canon.

## Proof and test obligations

- **No local copy.** A check fails when a palette value or a shared mark is written in strop's source.
- **`E6`** holds in every palette and under `NO_COLOR`. The contrast proof in `proofs/Draw/Palette.lean` covers whatever palettes strop ships, wherever their values come from.
- **Purity.** The design data is pure data and pure functions. It adds no input, output or render dependency to a crate whose effect budget is empty. The closed `external_deps` lists in `tauten.toml` name it where it is used.
- **`E7`.** Writing a location and reading it back is lossless between strop and `seam`.
- **The accent rules** of [accent.md](../specs/accent.md) keep holding. They say where the accent may appear, which is strop's to decide.

## Decision and alternatives

### D1. What strop consumes

strop is the first consumer of the design data outside Collet's repository. It takes the data as a versioned dependency pinned by tag, the way it takes `tauten`.

| From the design data | Replaces in strop | Ticket |
|---|---|---|
| Palettes and the accent | the constants in `strop-core/src/theme/` | [#1267](https://github.com/stropdev/strop/issues/1267) |
| Semantic roles | the role structs in `strop-core::theme`, through one mapping table | [#1268](https://github.com/stropdev/strop/issues/1268) |
| Syntax roles | the `Syntax` colours in each palette | [#1269](https://github.com/stropdev/strop/issues/1269) |
| Glyph set | marks written as literals in `strop-view` | [#1268](https://github.com/stropdev/strop/issues/1268) |
| Key-intent table | nothing; strop's audit reads it (D3) | [#1270](https://github.com/stropdev/strop/issues/1270) |
| Location grammar | strop's own parser and printer, once [#1215](https://github.com/stropdev/strop/issues/1215) has made them one | [#1271](https://github.com/stropdev/strop/issues/1271) |

**Timing.** Collet extracts the data when strop is ready to consume it, not before. The parity fixtures ([#1237](https://github.com/stropdev/strop/issues/1237)) come first. If strop and `seam` already look alike, this work drops in priority.

### D2. What strop keeps

- **Its view layer.** `strop-view` stays on ratatui. Collet's cell grid, widgets and terminal driver stay in Collet.
- **Its keys.** Vim's grammar is the product ([AGENTS.md](../../AGENTS.md), Doctrine 1).
- **Its command line parser.** Conformance to the command line rules (exit codes, help layout, flag conventions) is checked, not inherited.
- **Its syntax engine.** See D5.

### D3. Conformance is an audit

strop conforms by being checked, not by being rewritten. The audit has three parts.

1. **Same roles.** strop and `seam` render the same three fixtures: one diff hunk, one file list, one location. Each part must have the same role in both ([#1237](https://github.com/stropdev/strop/issues/1237)).
2. **Same intents.** strop gets a column in the key canon conformance matrix ([#1270](https://github.com/stropdev/strop/issues/1270)). Where Vim's grammar differs, the matrix says so. `Space` is strop's leader, for example, and the canon's mark.
3. **Same version.** strop reports its design-source version (D6).

### D4. One fuzzy scorer

strop's pickers and `stride pick` share one scorer. The default candidate is Collet's, because it is under the proof bar. The choice is settled by comparing ranking and latency on strop's picker corpora ([#1273](https://github.com/stropdev/strop/issues/1273)).

### D5. Two syntax engines, one table

`seam`'s lexer and strop's tree-sitter both stay. One shared table maps a syntax role to its colour ([#1269](https://github.com/stropdev/strop/issues/1269)).

### D6. A version a program can read

strop reports its design-source version through a machine-readable flag, and `stride doctor` compares the versions of the first-party binaries ([#1272](https://github.com/stropdev/strop/issues/1272)).

### Alternatives considered

- **Keep copying values by hand.** Rejected: nothing notices when one copy changes.
- **Move strop to Collet's render kit.** Rejected: it rewrites a working view layer to gain what an audit gives.

## Compatibility and delivery

Theme names in `:theme`, `--theme` and saved configuration keep working. Any cell that changes in a golden is listed in the pull request that changes it.

Order: [#1237](https://github.com/stropdev/strop/issues/1237); then [#1270](https://github.com/stropdev/strop/issues/1270) and [#1273](https://github.com/stropdev/strop/issues/1273), which need nothing from Collet's extraction; then [#1267](https://github.com/stropdev/strop/issues/1267), and after it [#1268](https://github.com/stropdev/strop/issues/1268), [#1269](https://github.com/stropdev/strop/issues/1269) and [#1272](https://github.com/stropdev/strop/issues/1272); [#1271](https://github.com/stropdev/strop/issues/1271) after #1215.

## Decision log and as-built notes

- **2027-01-01:** Accepted by the maintainer. Implementation not started. The extraction on the Collet side has not started either.
