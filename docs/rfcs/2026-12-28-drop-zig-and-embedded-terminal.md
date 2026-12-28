---
rfc: 2026-12-28-drop-zig-and-embedded-terminal
title: Drop Zig, libghostty-vt and the embedded terminal in favor of TUI-first Unix shell composition and strop ctl
status: accepted
implementation: not-started
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1166
milestone: 'Carbon 1: Clean-slate trims, fast BuildKit & semantic tapes'
supersedes: [2026-09-12-embedded-terminal-tui-and-gui]
superseded_by: []
blocked_on: []
---

# RFC: Drop Zig, `libghostty-vt` and the embedded terminal in favor of TUI-first Unix shell composition and `strop ctl`

## Problem and observable outcome

Tracking issue: [#1166](https://github.com/stropdev/strop/issues/1166). Delivery tickets: [#1172](https://github.com/stropdev/strop/issues/1172) (Carbon 1) and [#1179](https://github.com/stropdev/strop/issues/1179) (Carbon 3). Supersedes legacy 0055 (`2026-09-12-embedded-terminal-tui-and-gui.md`), amends the embedded-PTY section of 0090 (`2026-11-10-one-editor.md` §4), and supersedes debloat decision `#468` (the `terminal` Cargo feature).

**What exists today.** To render an embedded terminal pane inside the editor, `strop` carries:

1. **A second systems compiler toolchain in every build and gate.** `crates/strop-terminal-io/build.rs` requires **exact Zig 0.16.0**, unpacks 7.2 MB of vendored tarballs (`ghostty-vt-5252b193.tar.gz`, `uucode-2826a37a.tar.gz`, `arocc-f97cdfc3.tar.gz`, `translate-c-4e879eb8.tar.gz`), compiles `libghostty-vt` from Zig source, and links 603 lines of handwritten C11 FFI (`native/bridge.c`, `bridge.h`, `memory.h`). Every CI job (`ci.yml`, `mutants.yml`), `Dockerfile`, `docker-compose.yml`, and `.github/scripts/tauten-baseline.sh` must install and preserve Zig 0.16.0 (a bare `cargo tauten baseline` without Zig silently corrupts the baseline).
2. **10,591 lines of Rust across four crates** (`7,282` in `strop-terminal` + `strop-terminal-io`, `2,810` in `strop-engine/src/editor/terminal/`, `499` in `strop-view/src/terminal*`), plus special-case leaks across the architecture:
   - the second exception to `EDIT-1`'s workspace-wide ban on `ropey::Rope::insert` / `remove` (live terminal scrollback projection);
   - `LIVE_RETRIES = 8` in `editor/resolution/mod.rs` because live PTY output mutates buffer revisions underneath asynchronous grammar resolution;
   - `Node::Opaque` in `strop-trace`, which permanently poisons a `--log` recording against deterministic replay (`TAPE-10`) the instant a terminal opens;
   - `Mode::Terminal` and `Ctrl-\ Ctrl-N` modal escape friction (`#245`, `#246`, `#247`, `#361`).

**Why an embedded VT emulator is the wrong tool for a TUI-first editor.** With `strop` committing 100% to a TUI-first Rust presentation ([RFC: TUI-first presentation](2026-12-28-tui-first-presentation-and-binary-span-bridge.md)), the user is *already* running `strop` inside a dedicated, GPU-accelerated terminal emulator (Ghostty, Kitty, WezTerm, Alacritty, Foot, Windows Terminal) and/or terminal multiplexer (`tmux`, `zellij`). Emulating a terminal inside a TUI inside a terminal double-parses VT escape streams, loses native scrollback, hyperlinks, shell integration, and graphics protocols, and duplicates 11k lines of multiplexer machinery inside a text editor.

**Observable outcome.**

- Zig 0.16.0, `libghostty-vt`, `crates/strop-terminal`, `crates/strop-terminal-io`, `Mode::Terminal`, `:terminal`, and `Space t` are removed cleanly with zero feature-flag shims (`cargo build` works anywhere a standard Rust + C toolchain exists).
- In their place, `strop` integrates directly with the host Unix shell and terminal panes through three mechanisms that obey Doctrine 4 (*Everything is a real buffer*):
  1. **`Ctrl-Z` (`SIGTSTP` / `SIGCONT`)** suspends `strop` cleanly to the parent shell in Normal/Visual mode and restores terminal modes plus open-buffer disk checks on `fg`.
  2. **Real-buffer shell commands and Unix text filters**: `:!cmd` runs asynchronously into a navigable `[Shell Output]` buffer (`gf` jumps to `file:line:col`, `/`, `y`, `q`); `:r !cmd` reads command stdout into the buffer; `{visual}!cmd` and `!<motion>cmd` pipe buffer text through any Unix filter (`jq`, `sort`, `awk`, `column`, `fmt`) as a single undoable transaction.
  3. **`strop ctl` UNIX control socket CLI**: adjacent panes in Ghostty/Kitty/WezTerm/tmux/zellij and background watchers (`cargo watch`) drive the live editor session via `strop ctl open file.rs:42:5`, `cargo test 2>&1 | strop ctl collect`, `strop ctl reload`, and `strop ctl status`.

**Non-goals.** Re-implementing a PTY multiplexer or terminal emulator in `strop`; executing shell commands automatically without explicit user invocation or workspace `:trust`; shell-string interpolation of untrusted filenames in `strop ctl`.

## Proof and test obligations

Nothing here adds to `strop-kernel`. Removing `strop-terminal` eliminates the second `Rope::insert` exception in `tauten`, leaving `Buffer::replace_validated` as the sole production rope-mutation site in the workspace.

| ID | Invariant | Held by |
|---|---|---|
| `UNIX-1` | Building and testing `strop` requires zero Zig binary, zero vendored `.tar.gz` archives, and zero `unsafe` C terminal FFI | `gate`: `Dockerfile` and `ci.yml` have no `ZIG` env or `install-zig.sh`; `cargo tauten check` |
| `UNIX-2` | `Ctrl-Z` leaves alternate screen, disables kitty keyboard enhancement, mouse capture, and raw mode before raising `SIGTSTP`, and re-establishes all four plus a non-blocking open-file stat check on `SIGCONT` | `test`: PTY integration test `crates/strop/tests/suspend_resume.rs` |
| `UNIX-3` | `:!cmd`, `:r !cmd`, and `{visual}!cmd` / `!<motion>cmd` never block the input→render loop (`Doctrine 3`); processes run via `strop-host::process` tickets, can be cancelled with `Ctrl-C` / `:stop`, and record their outputs on the semantic tape so `strop replay` spawns no process | `test`: `crates/strop-engine/tests/shell_filters.rs` and tape replay test |
| `UNIX-4` | `{visual}!cmd` and `!<motion>cmd` apply stdout as one `World::transact` step on exit `0` and leave the buffer and undo tree untouched on non-zero exit, invalid UTF-8, or cancellation | `test`: `shell_filters.rs::failed_or_cancelled_filter_leaves_buffer_and_undo_unchanged` |
| `UNIX-5` | `strop ctl` creates its runtime directory `0700` and socket `0600`, refuses symlinks or foreign-UID sockets, never synthesizes raw keystrokes, and refuses `strop ctl open` replacement of a dirty pane buffer without `--split`/`--vsplit`/`--tab` | `test`: `crates/strop/tests/ctl_socket.rs` |

## Decision and alternatives

### Why dropping the embedded terminal beats `alacritty_terminal` (explicit evaluation)

Two clean ways exist to eliminate Zig and `libghostty-vt`:

| Dimension | Option A (Accepted): Drop embedded VT; ship `Ctrl-Z`, real-buffer `:!` / `!`, and `strop ctl` | Option B (Evaluated alternative): Replace `libghostty-vt` with pure-Rust `alacritty_terminal` |
|---|---|---|
| Toolchain & C/Zig FFI | Pure Rust; deletes Zig, `cc` terminal bridge, and 7.2 MB vendored tarballs | Pure Rust; deletes Zig, `cc` terminal bridge, and 7.2 MB vendored tarballs |
| Workspace code & crate count | **Deletes ~10,600 LOC and 2 entire crates** (`strop-terminal`, `strop-terminal-io`), plus `Mode::Terminal`, `Opaque` tape poison, and `LIVE_RETRIES` | Retains 2 crates (or 1 model + `strop-host::terminal`) and ~7,500 LOC of PTY supervisor, grid-to-rope projection, `Mode::Terminal`, mouse pass-through, and `Opaque` tape handling; adds `alacritty_terminal` + `vte` |
| Terminal fidelity | **100% native** (user's Ghostty/Kitty/WezTerm/tmux handles scrollback, URLs, shell integration, true throughput, Kitty graphics, sixel) | Re-encoded subset inside an inner sub-pane; loses graphics/hyperlinks, fights outer multiplexer prefixes and `Ctrl-\ Ctrl-N` |
| Doctrine 4 (*Everything is a real buffer*) | **Upheld**: `:!cargo test` lands in a real buffer where `gf`, `/`, `n`, `y`, multi-cursor, and `u` work immediately with zero mode switch | Violated while live: a running terminal pane is a special widget with frozen/live projection switches |
| Replayability (`--log`) | **100% replayable**: subprocess stdout/exit is a bounded `Completion::Shell` node | Non-replayable (`Opaque` node aborts tape replay whenever `:term` is used) |

**Recommendation & decision:** **Option A is adopted.** In a TUI-first Unix editor, cooperating with the user's real terminal and multiplexer via `Ctrl-Z`, real-buffer `!` filters, and `strop ctl` is strictly simpler, faster, more replayable, and higher-fidelity than embedding `alacritty_terminal`. (Should a future non-terminal frontend ever require an embedded PTY again, `alacritty_terminal` behind a `strop-host` port is the recorded pure-Rust choice, never Zig/C FFI.)

### D1. `Ctrl-Z` suspend and `SIGCONT` resume

In Normal and Visual modes, `Ctrl-Z` (and `:suspend` / `:stop`) requests `HostOutputs::suspend = true`. The TUI presentation loop:
1. Flushes the terminal writer: pops kitty keyboard flags, disables bracketed paste and mouse capture, restores cursor style, leaves the alternate screen, and exits raw mode.
2. Registers a `SIGCONT` flag via `signal-hook` and raises `SIGTSTP` (`libc::kill(0, libc::SIGTSTP)` or `rustix::process::kill_current_process_group(Signal::Stop)`).
3. Upon waking from `SIGCONT`: re-enters raw mode and alternate screen, re-pushes kitty keyboard flags, bracketed paste, and current mouse-capture state, queries current terminal `winsize`, posts `Request::Resize` + `Request::Resumed` to `Session`, and forces a full-frame paint.
4. On `Request::Resumed`, `FileReducer` schedules a non-blocking metadata check on open local file buffers so files edited by `git checkout`, `cargo fmt`, or external tools while suspended reload cleanly (if unmodified) or surface the standard external-change notice.

Over `strop session attach` or `strop ssh://` ([Carbon 3](2026-12-28-tui-first-presentation-and-binary-span-bridge.md)), `Ctrl-Z` suspends the *local TUI client process* while the server session stays alive in the background.

### D2. Real-buffer `:!cmd`, `:r !cmd`, and `!` Unix filters

All three commands execute asynchronously through `Effect::Shell(ShellJob)` in `strop-host::process` (`sh -c <cmd>` in `world.cwd`, with `STROP_SOCKET`, `STROP_FILE`, and `STROP_LINE` exported in the child environment, bounded output cap `16 MiB`, and explicit cancellation ticket):

- **`:!cmd`**: opens or updates a scratch `[Shell Output]` buffer (`DocumentSource::ShellOutput { command, exit_code }`) in a horizontal split (or reuses an existing `[Shell Output]` pane), streaming or committing UTF-8-lossy output with ANSI SGR sequences stripped cleanly into plain buffer text. Pressing `gf` or `Enter` on any `path/to/file.rs:42:10` token jumps to that file, line, and column; `q` closes the scratch pane; `R` re-runs the command.
- **`:r !cmd`** (`:[range]r !cmd`): inserts stdout below the target line (or at line 0 for `:0r !cmd`) as a single `World::transact` undo step.
- **`{visual}!cmd` and `!<motion>cmd`** (including `!!cmd` for the current line and `:[range]!cmd`): sends the selected line/byte range to the child's stdin and replaces that exact range at its `base_revision` with stdout in one `World::transact` step. If the buffer was edited before completion, or if the command exits non-zero, nothing is overwritten and a typed notice shows exit status + first stderr line.

### D3. `strop ctl` UNIX control socket CLI

Every interactive local `strop` session and `strop session serve` instance binds a control socket at `$XDG_RUNTIME_DIR/strop/ctl/<id>.sock` (falling back to `/tmp/strop-$UID/ctl/<id>.sock`, directory `0700`, socket `0600`) and exports `STROP_SOCKET` to child commands. When `STROP_SOCKET` is unset (e.g., an adjacent `tmux` or Ghostty split opened independently), `strop ctl` discovers the socket whose reported workspace root encloses `$PWD` (refusing cleanly if zero or multiple sessions match unless `--session <id>` is passed).

Protocol: newline-delimited JSON request/response (`MAX_CTL_LINE = 1 MiB`), translated by `strop-server` into typed `Request::Ctl(..)` reducer events — **never synthesized keystrokes**:

- `strop ctl open [--split | --vsplit | --tab] <path[:line[:col]]>` — opens `<path>` at optional 1-based `line` and `col` in the running session. If the target pane holds unsaved changes and no split/tab flag was given, returns exit code `1` with `unsaved changes in active pane; save first or pass --split/--vsplit/--tab`.
- `strop ctl collect [--title <name>]` — reads compiler, linter, or `rg --vimgrep` lines (`file:line[:col]: message`) from stdin (up to `4 MiB`) and opens/updates a navigable multi-file collection buffer in the live editor (`cargo check --message-format=short 2>&1 | strop ctl collect`).
- `strop ctl reload` — triggers non-blocking disk re-check / reload on clean open buffers (ideal after `git switch` or external codegen in another pane).
- `strop ctl status` — prints JSON or human-readable `{ pid, workspace, open_buffers, dirty_buffers }`.

## Compatibility and delivery

- **Removed commands and keys:** `:terminal` / `:term`, `Space t` (open terminal), `Mode::Terminal`, `Ctrl-\ Ctrl-N` terminal escape, `--log-terminal-content`, and the `terminal` Cargo feature flag. Typing `:term` answers with a helpful one-line pointer: `embedded terminal removed; use Ctrl-Z to suspend, :!cmd for output buffers, or strop ctl from another pane`.
- **Delivery split:**
  1. **Carbon 1 ([#1172](https://github.com/stropdev/strop/issues/1172)):** delete Zig, `libghostty-vt`, `strop-terminal`, `strop-terminal-io`, and `editor::terminal`; ship `Ctrl-Z` suspend/resume and real-buffer `:!cmd`, `:r !cmd`, and `{visual}!cmd` / `!<motion>cmd` filters.
  2. **Carbon 3 ([#1179](https://github.com/stropdev/strop/issues/1179)):** ship `strop ctl` (`open`, `collect`, `reload`, `status`) on `strop-server`'s unified socket listener alongside `strop session serve`.

## Decision log and as-built notes

- 2026-12-28: evaluated pure-Rust `alacritty_terminal` vs retiring the embedded terminal in favor of TUI-first Unix composition (`Ctrl-Z`, real-buffer `:!` / `!`, `strop ctl`). Adopted retiring the embedded terminal as the cleaner TUI-first design. Closes `#361`, `#245`, `#246`, and `#247`.
