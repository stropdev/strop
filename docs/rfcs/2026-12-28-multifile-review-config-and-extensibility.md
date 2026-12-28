---
rfc: 2026-12-28-multifile-review-config-and-extensibility
title: Unified multi-file refactoring buffers, declarative [keys], external formatters, and static-musl Wasm grammars
status: accepted
implementation: not-started
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1169
milestone: 'Carbon 5: Multi-file review, extensibility & core algebra proofs'
supersedes: [2026-12-27-external-formatter]
superseded_by: []
blocked_on: []
---

# RFC: Unified multi-file refactoring buffers, declarative `[keys]`, external formatters, and static-musl Wasm grammars

## Problem and observable outcome

Tracking issue: [#1169](https://github.com/stropdev/strop/issues/1169). Delivery tickets: [#1180](https://github.com/stropdev/strop/issues/1180) (settling [#74](https://github.com/stropdev/strop/issues/74), [#85](https://github.com/stropdev/strop/issues/85), and `#967`), [#80](https://github.com/stropdev/strop/issues/80), [#1106](https://github.com/stropdev/strop/issues/1106) (with [#1109](https://github.com/stropdev/strop/issues/1109)), and [#1182](https://github.com/stropdev/strop/issues/1182) (alongside [#1105](https://github.com/stropdev/strop/issues/1105)). Supersedes and promotes the draft [Format with an external command named in languages.toml](2026-12-27-external-formatter.md) ([#1106](https://github.com/stropdev/strop/issues/1106)) and amends legacy 0005 (`2026-09-01-configuration.md`), 0044 (`2026-09-10-editable-collections.md`), and 0094 (`2026-11-10-change.md`).

**Four product and extensibility seams limit `strop` today:**

1. **Fragmented multi-file editing surfaces.** Project search collections (`Space /` → `Ctrl-Q`), project search-and-replace review (`Space R`), LSP multi-file `workspace/applyEdit` / rename previews ([#74](https://github.com/stropdev/strop/issues/74)), and external compiler/linter streams (`strop ctl collect`, [#1179](https://github.com/stropdev/strop/issues/1179)) currently follow separate code paths with subtle disagreements (e.g., Replace showing edits that Review refuses in `#967`, or replace-review retention interacting awkwardly with undo in [#85](https://github.com/stropdev/strop/issues/85)).
2. **No leaf-key remapping (`#80`).** Users on non-QWERTY layouts (Colemak, Dvorak, Bépo, AZERTY) or with personal chord preferences (`jk` → `<Esc>`, `;` → `:`) have zero escape hatch in `config.toml`.
3. **LSP-only formatting (`#1106`, `#1109`).** Languages formatted by standalone tools (`ruff`, `black`, `shfmt`, `prettier`, `stylua`, `taplo`, `gofumpt`) cannot format on `:format` or `:w`, and a hung LSP formatting call holds `:w` indefinitely without a deadline ([#1109](https://github.com/stropdev/strop/issues/1109)).
4. **Hard ceiling on long-tail languages in a static musl binary.** `strop` compiles ~20 tree-sitter C grammars statically into the binary (plus `Dockerfile` and `Makefile` in [#1105](https://github.com/stropdev/strop/issues/1105)). Because the shipped binary is static `x86_64-unknown-linux-musl` (`Doctrine 5`), `dlopen` of `.so` dynamic libraries is impossible — locking out Nix, HCL/Terraform, Zig, Typst, WGSL, Gleam, Prisma, Protobuf, SQL, C#, Svelte, and domain DSLs unless an architecture-neutral sandboxed escape hatch exists.

**Observable outcome.**

- **One Unified Multi-File Excerpt Buffer (`DocumentSource::ExcerptSet`):** search collections, project replace review, LSP `workspace/applyEdit` / rename review, and `strop ctl collect` all project into and commit through one editable multi-file excerpt buffer with revision-checked atomic `:w` and single-step cross-file undo.
- **Declarative, recursion-free `[keys]` tables in `config.toml`:** `[keys.normal]`, `[keys.visual]`, and `[keys.insert]` bind key chords to canonical typed commands or `noremap` key sequences, reflected live in pending-key cards and `?` help (`0003 §5.7`).
- **External formatters in `languages.toml` (`#1106` + `#1109`):** `formatter = { command = "...", args = ["..."] }` runs via `strop-host::process` behind the workspace `:trust` gate and a shared `FORMAT_DEADLINE = 3s`, never blocking `:w` on failure.
- **Static-musl pure-Rust Wasm grammar escape hatch (`#1182`):** `strop-syntax` embeds a pure-Rust, zero-ambient-authority Wasm interpreter/runtime (zero `dlopen`, zero C++, zero OpenSSL, 16 MiB memory cap + per-parse fuel bound) so users can drop `<lang>.wasm` + `highlights.scm` / `textobjects.scm` into `~/.config/strop/grammars/` without giving up the zero-config single static musl binary.

**Non-goals.** A Turing-complete plugin/scripting runtime (no Lua, Python, or arbitrary Wasm host syscalls/WASI); recursive `remap` chains; built-in auto-downloading of untrusted binaries or grammars from the network.

## Proof and test obligations

Excerpt line-to-file span algebra uses `strop_kernel::excerpt` and `strop_kernel::intervals`. Every host interaction (external formatters, multi-file cohort saves) runs through `strop-host` tickets recorded on the semantic tape.

| ID | Invariant | Held by |
|---|---|---|
| `EXCERPT-1` | In a unified `ExcerptSet` buffer, header/seam rows are structurally protected against accidental deletion while excerpt body lines accept full Vim edits and multi-cursor commands; `:w` computes one revision-checked `ChangePlan` per target file and aborts the entire cohort without partial disk writes if any file's current revision or disk observation differs from `base_revision` | `lean`: `strop_kernel::excerpt` span mapping; `test`: `crates/strop-engine/tests/multifile_excerpt.rs` ([#1180](https://github.com/stropdev/strop/issues/1180)) |
| `EXCERPT-2` | Undoing a committed `ExcerptSet` cohort restores every open and closed target file in the cohort to its exact pre-commit bytes and revision in one action | `test`: `multifile_excerpt.rs::cross_file_cohort_undo_and_redo_roundtrip` |
| `KEYS-1` | User `[keys.*]` bindings never trigger other user `[keys.*]` bindings (`noremap` by construction); an unknown command name or unparseable chord in `config.toml` refuses that entry with a clear startup notice while keeping the default keymap working; every active binding renders in pending-key cards and `?` help | `test`: `crates/strop-grammar/tests/user_keys.rs` ([#80](https://github.com/stropdev/strop/issues/80)) |
| `FMT-1` | A project `.strop/languages.toml` `formatter` never spawns a process when the project is not `:trust`ed (and does not silently fall back to an LSP formatter); an edit made while formatting is in flight drops the stale formatter output; a formatter or LSP timeout (`3s`) or error under `auto_format` writes the unformatted buffer with a warning | `test`: `crates/strop-engine/tests/external_formatter.rs` ([#1106](https://github.com/stropdev/strop/issues/1106), [#1109](https://github.com/stropdev/strop/issues/1109)) |
| `WASM-1` | The release `strop` binary remains 100% static musl (`readelf -d` shows zero `NEEDED`); a Wasm grammar runs with zero WASI/host I/O imports, at most `16 MiB` linear memory, and a deterministic fuel cap per parse, degrading cleanly to plain text on trap/fuel exhaustion | `gate`: `Dockerfile` `release` ELF check; `test`: `crates/strop-syntax/tests/wasm_grammar.rs` ([#1182](https://github.com/stropdev/strop/issues/1182)) |

## Decision and alternatives

### D1. Unified Multi-File Refactoring & Review Buffer (`ExcerptSet`)

All four multi-file workflows compile into a single `ExcerptSet` representation in `reducers::collect`:

```rust
pub struct ExcerptSet {
    pub origin: ExcerptOrigin,              // SearchCollection | ReplacePreview | LspWorkspaceEdit | CtlStream
    pub files: Vec<FileExcerpts>,
}
pub struct FileExcerpts {
    pub location: ResourceLocation,
    pub base_revision: BufferRevision,
    pub disk_witness: FsObservation,
    pub included: bool,                     // toggled via `x` / `:exclude` on file seam header
    pub hunks: Vec<ExcerptHunk>,
}
pub struct ExcerptHunk {
    pub source_lines: Range<usize>,         // 0-based inclusive..exclusive line span in base_revision
    pub buffer_lines: Range<usize>,         // live line span inside the ExcerptSet buffer
    pub included: bool,
}
```

- **Everything is a real buffer (`Doctrine 4`):** `Space /` → `Ctrl-Q` (collect hits), `Space R` (project replace), LSP rename / code-action preview (`workspace/applyEdit`), and `strop ctl collect` all open an `ExcerptSet` buffer.
- **No lie between preview and commit (`#967`):** `Space R` populates the `ExcerptSet` buffer by applying the exact replacement spans to the excerpt ropes up front; `:w` commits the diff between each included `ExcerptHunk`'s current buffer text and its `base_revision` source lines. There is no second regex pass at `:w` time that can diverge from what the user reviewed!
- **Atomic revision-checked commit & cohort undo (`#85`):** `:w` verifies every target buffer's `BufferRevision == base_revision` (and clean disk witness for unopened files), writes unopened files atomically via `strop-host::fs::store`, applies open-buffer transactions under one shared `CohortId`, and keeps the `ExcerptSet` buffer re-anchored at the new revisions so further edits or `u` work naturally.

### D2. Declarative `[keys]` remapping (`config.toml`)

```toml
[keys.normal]
";" = ":"
"C-s" = ":w<CR>"
"Space w" = ":w<CR>"

[keys.insert]
"j k" = "<Esc>"
```

- **Resolution rules:** `strop-grammar::Keymap` compiles defaults first, then overlays `[keys.normal]`, `[keys.visual]`, and `[keys.insert]`.
- **Right-hand side targets:** either a named internal command (`"save"`, `"normal_mode"`, `"goto_line_end"`) or a canonical key macro string (`":w<CR>"`, `"<Esc>"`) evaluated strictly against the **built-in** key table (`noremap`), making infinite remap loops impossible.
- **2-key insert chord (`"j k"`):** resolved with a bounded `150 ms` chord timeout (`Tick`-driven, deterministic under replay); any non-`k` key or timeout flushes literal `j` immediately.
- **Introspection (`0003 §5.7`):** overriding a prefix/leaf updates pending-key cards (`Space`, `g`, `[`, `]`, `Ctrl-W`) and `?` help automatically because both read the compiled `Keymap` trie, never hardcoded static help strings. Setting a key to `"none"` unbinds it.

### D3. External formatters in `languages.toml` (`#1106`, `#1109`)

Adopts and promotes the design of `2026-12-27-external-formatter.md`:

```toml
[language.python]
formatter = { command = "ruff", args = ["format", "--stdin-filename", "{file}", "-"] }
```

- Placed in `~/.config/strop/languages.toml` or `<project>/.strop/languages.toml` (Helix-compatible `{ command, args }` shape).
- `{file}` is the sole placeholder (refused cleanly on unnamed scratch buffers if `{file}` is referenced).
- **Precedence & trust:** if `formatter` is configured for the buffer's language, it supersedes LSP formatting. If `formatter` comes from an untrusted `<project>/.strop/languages.toml`, no process is started, a notice points to `:trust`, and LSP formatting is *not* run as an unintended style fallback.
- **Execution & deadline:** runs directly via `strop-host::process` (no shell) under `FORMAT_DEADLINE = Duration::from_secs(3)` — the exact same 3-second deadline enforced on LSP `textDocument/formatting` requests ([#1109](https://github.com/stropdev/strop/issues/1109)).
- **Minimal diff application:** exit `0` + valid UTF-8 applies the minimal changed line span in one `World::transact` step (no transaction or undo entry when output equals input; dropped if `BufferRevision` advanced while running; non-blocking warning on `:w` when `auto_format = true` and the formatter fails or times out).

### D4. Static-musl pure-Rust Wasm tree-sitter grammar escape hatch (`#1182`)

To support the 200+ long-tail languages without breaking the single static `x86_64-unknown-linux-musl` binary or bloated binary sizes:

1. **Core ~22 compiled-in C grammars stay native** (including `Dockerfile` and `Makefile` from [#1105](https://github.com/stropdev/strop/issues/1105)) for zero-setup speed on mainstream languages.
2. **Pure-Rust sandboxed Wasm grammar host in `strop-syntax`:**
   - User places `~/.config/strop/grammars/<lang>.wasm` and `~/.config/strop/queries/<lang>/{highlights,textobjects,indents}.scm` (or declares `[language.<lang>] grammar = "path.wasm"` in user `languages.toml`; project `.strop/` Wasm paths require `:trust` though the sandbox itself grants zero host authority).
   - Executed by a pure-Rust, `no_std`-capable deterministic Wasm interpreter (`wasmi`, `< 400 KiB` binary size impact, zero JIT `PROT_EXEC` pages, zero C++/OpenSSL, 100% static musl compatible).
   - **Zero ambient authority:** the Wasm instance gets **zero WASI imports** — only the pure tree-sitter lexer/scanner memory callbacks reading slices of the frozen buffer bytes, capped at `16 MiB` linear memory and bounded instruction fuel per incremental parse.

### Alternatives considered

- **`dlopen` shared-object grammars (`.so`) like Helix/Neovim.** Impossible in a static `x86_64-unknown-linux-musl` binary (`libc::dlopen` is a stub returning error by musl specification).
- **`wasmtime` Cranelift JIT for Wasm grammars.** Overkill for a text editor's `< 2 MiB` incremental parses: adds ~8–12 MB to the static binary, uses `mmap(PROT_EXEC)` JIT pages (problematic under strict seccomp/PaX/hardened containers), whereas `wasmi` adds `< 400 KiB` in 100% safe Rust.
- **Lua or embedded scripting language for keymaps and formatters.** Rejected: violates zero-config boring simplicity and makes static keymap introspection (`?` and pending-key cards) undecidable.

## Compatibility and delivery

All four features are strictly additive or unify existing surfaces without breaking default configurations:

1. **`#1109` and `#1105`** (3s LSP format deadline; `Dockerfile` & `Makefile` compiled-in grammars): land in `0.84.0` or Carbon 1.
2. **Carbon 5, step 1 ([#1180](https://github.com/stropdev/strop/issues/1180), [#74](https://github.com/stropdev/strop/issues/74), [#85](https://github.com/stropdev/strop/issues/85)):** unify search collections, replace review, LSP `workspace/applyEdit`, and `strop ctl collect` onto `ExcerptSet`.
3. **Carbon 5, step 2 ([#1106](https://github.com/stropdev/strop/issues/1106)):** ship external `formatter` in `languages.toml` over `strop-host::process`.
4. **Carbon 5, step 3 ([#80](https://github.com/stropdev/strop/issues/80)):** ship `[keys.{normal,visual,insert}]` in `config.toml` with key-card and `?` introspection.
5. **Carbon 5, step 4 ([#1182](https://github.com/stropdev/strop/issues/1182)):** ship the pure-Rust Wasm grammar host in `strop-syntax`.

## Decision log and as-built notes

- 2026-12-28: accepted by the maintainer for Carbon 5. Promotes and supersedes draft `2026-12-27-external-formatter.md` (#1106) and settles `#74`, `#80`, and `#85`.
