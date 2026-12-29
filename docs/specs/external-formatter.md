# External Formatters

Contract for per-language external formatters configured in `languages.toml`
and the shared formatting deadline (`#1106`, `#1109`, RFC
`2026-12-28-multifile-review-config-and-extensibility.md`).

## Interface

- `languages.toml`: `[language.<lang>] formatter = { command = "...", args = ["..."] }`
  (project `.strop/languages.toml` overrides XDG `~/.config/strop/languages.toml`).
- `{file}` in `args` is replaced by the document's path; no other placeholder is expanded.
- `:format` and `:w` under `auto_format = true` consult the external formatter first and
  fall back to LSP formatting only when no external formatter is configured for the language.
- Shared deadline: `strop_lsp::FORMAT_DEADLINE` (3 seconds) applies to both external
  formatter processes and LSP `textDocument/formatting` requests.

## Rules

- No shell is invoked; the command runs directly through `ProcessPort` in the project root
  (or the file's directory when no project root exists), with the buffer text on stdin and
  formatted UTF-8 text on stdout.
- A `formatter` defined in `<project>/.strop/languages.toml` runs only when the project is
  `:trust`ed. When untrusted, no process is spawned, a notice points to `:trust`, and LSP
  formatting is **not** run as a fallback.
- Exit 0 with valid UTF-8 applies only the minimal changed line span in one `Editor::step`
  undo transaction (no transaction and no undo entry when output equals input).
- Any failure (non-zero exit, non-UTF-8 stdout, missing program, unnamed buffer with `{file}`,
  output over limit, or timeout) applies nothing and reports stderr's first line or the reason.
  Under `auto_format = true`, `:w` still writes the unformatted buffer with that warning.
- If the buffer's `BufferRevision` moved while formatting ran, the stale output is dropped;
  a chained `:w` refuses and asks the user to repeat `:w`.

## Invariants

| ID | Rule | Check |
|---|---|---|
| `FMT-1` | Untrusted project `formatter` starts zero processes and never falls back to LSP; stale edits drop formatter output; timeout/error under `auto_format` writes unformatted text with warning | `test`: `crates/strop-engine/tests/external_formatter.rs` |
| `FMT-2` | Exit 0 + valid UTF-8 applies minimal changed lines as one undo step and leaves equal output as a no-op with unchanged revision/undo history | `test`: `crates/strop-engine/tests/external_formatter.rs`, `strop-engine::editor::format::tests` |
| `FMT-3` | Both external formatters and LSP `textDocument/formatting` enforce `FORMAT_DEADLINE` (`3s`) and kill timed-out process groups cleanly | `test`: `strop-host::process::run::tests`, `crates/strop-engine/tests/external_formatter.rs` |
