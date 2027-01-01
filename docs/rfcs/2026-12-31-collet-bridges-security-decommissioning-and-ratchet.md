---
rfc: 2026-12-31-collet-bridges-security-decommissioning-and-ratchet
title: Collet B2 Bridges, Trojan Source Cf Security, Decommissioning (~55k–75k LOC) & Editor Ratchet Burn-Down
status: accepted
implementation: not-started
authors: [Carbon, Tarek Nawara]
created: 2026-12-31
updated: 2027-01-01
issue: https://github.com/stropdev/strop/issues/1214
milestone: '0.86-M3: Decommissioning Bloat & Workstation Boundaries'
supersedes: [2026-11-10-one-editor, 2026-11-17-one-filter-language]
superseded_by: []
blocked_on: []
---

# RFC: Collet $\mathcal{B}_2$ Bridges, Trojan Source `Cf` Security, Decommissioning & `Editor` Ratchet Burn-Down

> **Amended 2027-01-01.** The `#1225` and `#1226` decisions below are superseded by [First-party loops and the contract with Collet](2027-01-01-first-party-loops-and-collet-contract.md), D1: the folder buffers, the log graph and the branch manager are **extracted and kept**, not deleted, and nothing is delegated to `yazi` or `lazygit`. This covers every sentence here that depends on those two rows. The other decisions stand.

## Problem and observable outcome

Tracking epic: [#1214](https://github.com/stropdev/strop/issues/1214). Delivery tickets:
- **`0.86-M1`:** [#1215](https://github.com/stropdev/strop/issues/1215) (`path:line:col` + `Space y l`/`:loc`), [#1216](https://github.com/stropdev/strop/issues/1216) (Trojan Source `Cf` sanitization), [#1218](https://github.com/stropdev/strop/issues/1218) (M3 doc alignment).
- **`0.86-M3`:** [#1224](https://github.com/stropdev/strop/issues/1224) (cut Track-A SFTP, `#423`), [#1225](https://github.com/stropdev/strop/issues/1225) (~~cut Oil folder buffers $\to$ `yazi`~~, superseded), [#1226](https://github.com/stropdev/strop/issues/1226) (~~split Git $\to$ `seam`/`lazygit`~~, superseded), [#1227](https://github.com/stropdev/strop/issues/1227) (simplify Boolean query compiler), [#1228](https://github.com/stropdev/strop/issues/1228) (cut `strop update` & `strop export`).
- **`0.86-M4`:** [#1195](https://github.com/stropdev/strop/issues/1195) (`Editor` 1,122-method ratchet burn-down), [#1229](https://github.com/stropdev/strop/issues/1229) (zero-leftover decommissioning audit, `28/28` basis sign-off, `strop.dev` refresh).

Auditing `v0.85.4` `HEAD` against `E6`, `E7`, and the workstation Ownership Ladder (**4. Own $\to$ 3. Present $\to$ 2. Bridge $\to$ 1. Borrow**) reveals **three immediate correctness/security bugs** and **five peripheral subsystems** totaling an advisory scale band of **~55k–75k LOC** that duplicate dedicated workstation giants (`yazi`, Collet `seam`, `lazygit`, `gripsack`, `rg`/`jq`) and keep `strop_engine::editor::Editor` stuck at **`1,122` inherent methods** in `tauten-structure-ratchet.toml`:

1. **Broken Cold-Start `strop path:line:col` & Missing `Loc` Export (`E7`, `T01`, `T04`, `#1215`):** `crates/strop-server/src/startup/location.rs` has no `col` field and parses `src/lib.rs:42:7` as file `"src/lib.rs:42"` at line `7`, forcing Collet's `__collet_edit_loc` to drop columns. Meanwhile `"%` copies only the path with no line/col.
2. **Trojan Source Unicode `Cf` Security Hole (`E6`, `Adv3`, `T26`, `#1216`):** `crates/strop-core/src/layout.rs:32` (`printable_grapheme`) checks only `char::is_control()` (`Cc`), letting Unicode `Cf` bidi overrides (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`) and Unicode Tags (`U+E0000..=U+E007F`) pass raw to the terminal.
3. **Dual-Track Remote SSH Split-Brain (`T28`, `#1224`):** Default `strop ssh://` still routes to Track A (agentless SFTP + remote login-shell proxies with 1s `mtime` races and broken Replace/Git status) instead of Track B (`--on-host` Protocol 3 binary span bridge).
4. **Overlapping Secondary Tools (`#1225`–`#1228`):** Oil-style editable directory buffers (`editor/filesystem`, `world/draft`, `.strop-lock-*`, Trash), Git commit graph (`Space g l`) and branch manager (`Space g b`), the 2.1k-LOC Boolean `AND`/`OR`/`NOT` picker query compiler (`strop-grammar/src/query`), `strop update` (`update.rs`), and `strop export` duplicate `yazi`, `seam`, `lazygit`, `rg`/`jq`, and `gripsack`.
5. **Documentation Drift (`M3`, `#1218`) & `Editor` Ratchet (`#1195`):** `docs/*.md` still carry stale references to retired surfaces, and `Editor` retains `1,122` inherent methods.

**Observable outcome.**

- Cold-start `strop path:line:col` lands on exact `(line, col)`, `Space y l` / `:loc` exports `path:line:col`, and Unicode `Cf` bidi/tag codepoints render badged/sanitized.
- `strop ssh://host/path` uses Protocol 3 `--on-host` exclusively (full-fidelity remote Replace, Git, LSP, and atomic saves).
- Peripheral subsystems are cleanly decommissioned with zero shims (~~`Space e` $\to$ `yazi --chooser-file`, Git graph/branches $\to$ `seam`/`lazygit`~~ superseded, picker filters $\to$ flat `key:val` / `-key:val`, binary updates $\to$ `gripsack`), enabling `Editor`'s method ratchet in `tauten-structure-ratchet.toml` to burn down cleanly (`#1195`).

**Non-goals.** Hard total-repo/crate SLOC CI walls — the ~55k–75k LOC reduction is an advisory architectural scale band while Tauten's per-function complexity/nesting rules and `tauten-structure-ratchet.toml` enforce modularity.

## Proof and test obligations

- **Bidi-Safe Rendering (`E6`, `Adv3`, `#1216`):** Unit tests in `strop-core` + `FrameAuditor` Look-Plate regression verifying zero raw `Cc` or `Cf` bidi/tag codepoints reach rendered terminal cells while raw rope bytes remain untouched.
- **Lossless `Loc` Round-Trip (`E7`, `#1215`):** CLI & headless tests verifying `strop path:line:col`, literal colon filenames on disk, `--stdin-loc-nul`, and `Space y l` / `:loc` output.
- **Remote Protocol 3 Fidelity (`T28`, `#1224`):** Existing real-`sshd` `ssh-pythonfree` gate stays green over Protocol 3 with Track A completely deleted.
- **Zero-Leftover & Ratchet Verification (`#1195`, `#1229`):** `tauten-structure-ratchet.toml` updated downward via `cargo-tauten structure --write-ratchet` (never widened), `docker compose` gates (`tauten`, `test`, `ssh-pythonfree`, `model`, `proofs`) green, and `python3 docs/basis/check_basis.py --assert-all-shipped` exits `0` (`28/28 PASS`).

## Decision and alternatives

### D1. Unify Cold-Start `strop path:line:col` & Add `Space y l` / `:loc` (`#1215`)

- Extract one shared `Loc` parser used by both `crates/strop-server/src/startup/location.rs` and `crates/strop/src/ctl_command.rs`: if the literal path exists on disk, open it directly; otherwise parse trailing `:line` or `:line:col` into 1-based `(path, line, col)`.
- Support `--stdin-loc-nul` / `collet.loc.v1` ingress so Collet's `__collet_edit_loc` can invoke `strop "${path}:${line}:${col}"` without losing columns.
- Add `Space y l` (yank `path:line:col` to system/unnamed register) and `:loc` (echo/emit canonical `path:line:col` or `collet.loc.v1`).

### D2. Sanitize Unicode `Cf` Bidi Overrides & Tags (`#1216`)

- Update `printable_grapheme` (`crates/strop-core/src/layout.rs`) to replace/badge Unicode `Cf` bidi controls (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`) and Tag characters (`U+E0000..=U+E007F`) alongside `Cc` control characters before both cell-width calculation and terminal painting.

### D3. Decommission Map (Ownership Ladder: Zero-Leftover Cuts)

| Subsystem | Action | Replaced By / Retained Boundary | Ticket |
| :--- | :---: | :--- | :---: |
| **Track-A Agentless SFTP & Remote Shell Proxies** | **DELETE** | `strop ssh://` routes solely to `--on-host` Protocol 3 (full local Replace, Git, LSP, atomic saves). Non-Linux hosts: `ssh host cat f \| strop -`. | `#1224` (`#423`) |
| **Oil-Style Editable Folder Buffers** (`editor/filesystem`, `world/draft`, `.strop-lock-*`, Trash) | ~~DELETE~~ **Superseded: extract and keep**, per [D1](2027-01-01-first-party-loops-and-collet-contract.md#d1-extract-and-keep-instead-of-delete-and-delegate) | `Space e` invokes `LendTty` `yazi --chooser-file <tmp>` (opening selected files back in Strop; tiny read-only listing fallback if `yazi` absent). | `#1225` |
| **Git Commit Graph (`Space g l`) & Branch Manager (`Space g b`)** | ~~DELETE~~ **Superseded: extract and keep**, per [D1](2027-01-01-first-party-loops-and-collet-contract.md#d1-extract-and-keep-instead-of-delete-and-delegate) | **Keep** buffer-coupled Git (gutter bars, scrollbar map, `]c`/`[c`, `Space g p/s/u/X`, conflict markers + `Space a` Keep, `Space g B` blame, `Space g g`/`Space g c`). Delegate log/branches/rebase to **Collet `seam`** and **`lazygit`**. | `#1226` |
| **Boolean `AND`/`OR`/`NOT` Query Compiler** (`strop-grammar/src/query`, ~2.1k LOC) | **SIMPLIFY** | Flat whitespace-delimited `key:val` / `-key:val` prefix filters (`lang:`, `path:`, `fpath:`, `glob:`, `kind:`, `repo:`, ~250 LOC) across all 11 pickers. | `#1227` |
| **`strop update` & `strop export`** | **DELETE** | Upgrades via **`gripsack`** / `release-local.sh install`. Keep `strop headless`, `--log`, and `strop replay`. | `#1228` |

### D4. `Editor` 1,122-Method Ratchet Burn-Down (`#1195`) & Zero-Leftover Audit (`#1229`)

- Executing `#1224`–`#1228` in `0.86-M3` removes hundreds of methods and entire draft/remote/git-graph state trees directly from `strop-engine` before `0.86-M4` migrates the remaining feature families off `impl Editor` onto pure `(&mut World, &mut StepOut)` reducers (`#1195`).
- `0.86-M4` closes with a zero-leftover audit (`#1229`), updated `tauten-structure-ratchet.toml`, `28/28` Completeness Basis sign-off, and regenerated `strop.dev` screenshots.

### Alternatives considered

- **Keep Track-A SFTP alongside `--on-host` for non-Linux SSH targets.** Rejected: carrying 12k+ LOC of SFTP/login-shell quoting and 1s `mtime` races violates Strop's Linux/WSL x86\_64 scope and degrades default `strop ssh://` for every user.
- **Burn down `Editor`'s 1,122 methods before decommissioning M3 bloat.** Rejected: refactoring 8k–20k LOC of folder-draft and Track-A SFTP code only to delete it one milestone later wastes effort.

## Compatibility and delivery

- **`0.86-M1` (Milestone #108):** `#1215`, `#1216`, `#1218` (immediate correctness, security, and M3 doc fixes).
- **`0.86-M3` (Milestone #110):** `#1224`, `#1225`, `#1226`, `#1227`, `#1228` (zero-leftover decommissioning; delete old code and tests in the same PR with zero shims).
- **`0.86-M4` (Milestone #111):** `#1195`, `#1229` (`Editor` ratchet burn-down, audit, `28/28` basis sign-off, `strop.dev`).

## Decision log and as-built notes

- **2026-12-31:** Accepted under Epic [#1214](https://github.com/stropdev/strop/issues/1214). Supersedes Track-A SFTP (`2026-11-10-one-editor.md`), Oil editable folder buffers (`2026-11-13-folder-view.md`), and the Boolean query compiler (`2026-11-17-one-filter-language.md`). Implementation not yet started.
- **2027-01-01:** The `#1225` and `#1226` rows of D3 are superseded by [First-party loops and the contract with Collet](2027-01-01-first-party-loops-and-collet-contract.md) (tracked in [#1231](https://github.com/stropdev/strop/issues/1231), replacement tickets [#1235](https://github.com/stropdev/strop/issues/1235) and [#1236](https://github.com/stropdev/strop/issues/1236)). `2026-11-13-folder-view` is therefore no longer superseded and leaves the `supersedes` list. The burn-down in D4 is met by extraction for those two. `#1224`, `#1227` and `#1228` are unchanged.
