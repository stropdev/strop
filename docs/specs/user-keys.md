# User Key Remapping (`[keys]`)

Contract for declarative, recursion-free `[keys.{normal,visual,insert}]`
remapping in `config.toml` (`#80`, RFC
`2026-12-28-multifile-review-config-and-extensibility.md`).

## Interface

- `config.toml`:
  ```toml
  [keys.normal]
  ";" = ":"
  "C-s" = ":w<CR>"
  "Space w" = ":w<CR>"

  [keys.visual]
  ";" = ":"

  [keys.insert]
  "j k" = "<Esc>"
  ```
- Left-hand side: 1–4 whitespace-separated key tokens (`Space`, `C-x`/`ctrl-x`,
  `M-x`/`Alt-x`, `<Esc>`, `<CR>`, `<Tab>`, `<BS>`, `<Up>`/`<Down>`/`<Left>`/`<Right>`,
  or printable characters).
- Right-hand side: `"none"` (unbind), a canonical built-in command name (`"save"`,
  `"normal_mode"`, `"goto_line_end"`, or any built-in `Binding::id`), or a
  canonical key macro string (`":w<CR>"`, `"<Esc>"`, `":"`).

## Rules

- **Strictly `noremap`:** the right-hand side of a user binding always evaluates
  against the built-in keymap (`in_remap = true`), never triggering another user
  binding. Infinite remap loops are impossible by construction.
- **Insert chords:** a 2-key `[keys.insert]` chord (such as `"j k" = "<Esc>"`)
  waits up to `150 ms` (measured via the tape clock, deterministic under replay).
  Any non-matching key or timeout flushes the first key literally before handling
  the next key.
- **Modal safety:** user bindings apply only when `InputOwner::Document` owns
  input and no operator, register, or character-absorber (`f`/`t`/`r`/`m`) is
  pending — pickers, command lines, and `f;`/`r;` keep working predictably.
- **Validation:** an unparseable chord or unknown command name refuses that
  single entry with a startup notice while keeping every other valid binding and
  the default keymap intact.
- **Introspection (`0003 §5.7`):** active overrides, additions, and unbinds
  reflect live in pending-key cards and `:help` (`?`).

## Invariants

| ID | Rule | Check |
|---|---|---|
| `KEYS-1` | User `[keys.*]` bindings never trigger other user bindings (`noremap`); invalid entries refuse individually with a startup notice while keeping defaults working; active bindings render in pending-key cards and `?` help | `test`: `crates/strop-grammar/tests/user_keys.rs`, `crates/strop-engine/tests/user_keys.rs` |
