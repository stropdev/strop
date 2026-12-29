# Static-Musl Sandboxed Wasm Grammar Host

Contract for user-supplied WebAssembly syntax grammars (`#1182`, RFC
`2026-12-28-multifile-review-config-and-extensibility.md` D4, invariant
`WASM-1`).

## Interface

- `strop_syntax::wasm::{WasmGrammarHost, WasmGrammarRegistry, WasmGrammarSpec, WasmGrammarPaths, WasmGrammarError, WASM_MEMORY_LIMIT_BYTES, WASM_PARSE_FUEL_LIMIT, MAX_WASM_SPANS}`
- `strop_lsp::languages::{LanguageDef::grammar, ResolvedGrammar, Languages::grammar}`
- User discovery convention (`WasmGrammarHost::expected_paths`):
  - Grammar module: `~/.config/strop/grammars/<lang>.wasm` (or `[language.<lang>] grammar = "..."` in `languages.toml`, `:trust`-gated for project `.strop/languages.toml`).
  - Queries: `~/.config/strop/queries/<lang>/{highlights,textobjects,indents}.scm`.

## Rules

- **Zero dynamic linking (`WASM-1`):** `strop-syntax` embeds pure-Rust `wasmi` (no C++, no OpenSSL, no Cranelift JIT `PROT_EXEC` pages, no `dlopen`). The release `strop` binary remains 100% static `x86_64-unknown-linux-musl` (`readelf -d` shows zero `NEEDED`).
- **Zero ambient authority:** the Wasm linker exposes zero WASI imports and zero filesystem/network/clock/process host functions. The ONLY permitted imports are the pure read-only buffer-slice and span-emission functions under module `"strop"`:
  - `strop::source_len() -> u32`
  - `strop::read_source(src_offset: u32, dst_ptr: u32, len: u32) -> u32`
  - `strop::emit_span(start: u32, end: u32, class_id: u32)`
  Any module importing WASI (`wasi_snapshot_preview1`, `wasi_unstable`) or any other host symbol is refused at compile time with `WasmGrammarError::ForbiddenImport`.
- **Bounded memory & deterministic fuel:**
  - Linear memory is capped at `WASM_MEMORY_LIMIT_BYTES = 16 MiB` (`256` Wasm pages). Modules declaring > 256 initial pages are refused statically (`WasmGrammarError::MemoryLimitExceeded`), and runtime `memory.grow` past 16 MiB is denied by `StoreLimits`.
  - Every highlight pass runs with a deterministic instruction fuel budget (`WASM_PARSE_FUEL_LIMIT = 2_000_000`). Infinite loops trap cleanly with `WasmGrammarError::OutOfFuel`.
- **Graceful plain-text degradation:** `WasmGrammarHost::highlight_or_plain` never panics or hangs; on trap, fuel exhaustion, or invalid output it returns an empty span vector so the buffer renders cleanly in plain text.
- **Pure `strop-syntax` crate (`effects = []`):** `strop-syntax` performs zero filesystem I/O; callers supply `.wasm` bytes and `.scm` query text.

## Invariants

| ID | Rule | Check |
|---|---|---|
| `WASM-1` | Release binary has zero `NEEDED` shared libraries; Wasm grammars run with zero WASI/host I/O imports, at most `16 MiB` linear memory, and a deterministic fuel cap per parse, degrading cleanly to plain text on trap/fuel exhaustion | `gate`: `Dockerfile` `release` ELF check; `test`: `crates/strop-syntax/tests/wasm_grammar.rs` |
