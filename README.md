<div align="center">
  <img src="logo.svg" width="360" alt="strop">
  <h3>Vim's keys. Nothing to configure.</h3>
  <p>A modal text editor for the terminal, in one static binary.<br>
  File finder, project search and replace, git and language servers are built in.</p>
  <p>
    <a href="https://github.com/stropdev/strop/releases/latest"><img alt="latest release" src="https://img.shields.io/github/v/release/stropdev/strop?label=release&color=e8a848&labelColor=15171c"></a>
    <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-a8adb8?labelColor=15171c"></a>
  </p>
  <p>
    <a href="https://strop.dev">strop.dev</a> ·
    <a href="https://strop.dev/start.html">first ten minutes</a> ·
    <a href="https://strop.dev/neovim.html">coming from Neovim</a> ·
    <a href="https://github.com/stropdev/strop/releases">what's new</a>
  </p>
</div>

**strop** is a modal text editor written in Rust. Its keys are Vim's, checked
against Neovim key for key by a test suite of thousands of key
sequences; [docs/vim-compat.md](docs/vim-compat.md) lists what is there and,
at the end, what is still missing. There are no plugins to install: finding files, searching
and replacing across a project, git blame and history, and language servers
come with the binary.

## What it does

| | Key | |
| --- | --- | --- |
| **Find a file** | `Space f` | Type part of the name. The files you use most in the project come first. |
| **Search the project** | `Space /` | Live results grouped by file, smart case; `Alt-C` `Alt-W` `Alt-R` for case, whole word, regex. |
| **Replace** | `Space R` | Every hit as a `-`/`+` pair while you type. `Enter` shows the review, `Enter` applies and writes, `u` puts the files back. |
| **Edit the hits** | `Ctrl-O` | Collect search hits, references or diagnostics into one buffer and edit them there; `:w` writes every file. `:cdo` and `]q` `[q` work too. |
| **Git** | `Space g g` | Stage by file, hunk or section, commit with the message in a buffer, switch branches; blame, log and history. |
| **Language servers** | `gd` `grr` `grn` | Definitions, references, rename, code actions, diagnostics, completion — from the servers you already have. |
| **Shell & IPC** | `Ctrl-Z`, `:!`, `strop ctl` | Suspend to your real shell (`Ctrl-Z`), capture command output into real `[Shell Output]` buffers (`:!`, `Space !`), or drive a live editor via `strop ctl`. |
| **SSH** | `strop --on-host ssh://host/path` | Edit on remote Linux x86_64 hosts over Protocol 3 binary span frames with full remote search, replace, Git, and LSP. |

## Install

```sh
curl -fsSL https://strop.dev/install.sh | sh     # Linux and WSL, x86_64
```

Already installed? `strop update` updates it in place. It downloads with your system `curl` and
`tar`, as the installer does, and checks the new version's sha256 itself.

strop runs on Linux and WSL, x86_64. The older crates.io, Homebrew, Linux
aarch64 and macOS releases can still be downloaded but get no new versions.
On Windows, run strop in a terminal inside WSL.

Building from source is pure Rust (`cargo build --release -p strop-editor` or
`docker compose run --build --rm test`). No Zig or C terminal emulator is
required.

## The keys on one card

```
h j k l w b e 0 ^ _ $ gg G %  motions          i a A o O            insert
d y c > < + motion/object     operators        dd yy cc D C Y s x   shortcuts
iw i" i' i( i[ i{             text objects     f t / ? n N          find & search
v V                           visual           u ctrl-r .           undo, redo, repeat
"a … "+                       registers        :w :q :e :help        command line
gb gB                        occurrences      Space m              selections

Space  f files · o remote · b buffers · / Search · R replace · ? help
Space w  1-9 focus a window by number
Ctrl-W   h j k l w W p move · s v n split · c q o close · = equal · T tab page
gt gT    next / previous tab page · :tab split zooms a pane, :q returns
Space g  g status · c commit · b branches · l log · h history · B blame · s/u/X/p hunk
```

`Space ?` lists every key in the editor. Its top line names the
sections (Move, Edit, Visual, Leader, Windows, Git, Lists, Commands,
More); `]]` and `[[` move between them, `Enter` on a name opens it, and
`:help TOPIC` jumps to a section, a part or a command.

## The docs

- **The command line**: `strop file.rs`, `strop ssh://user@host:2222/path`,
  the other commands and the options → **[docs/cli.md](docs/cli.md)**
- **Search and filters**: the file finder, project search and replace,
  and the filters (`language:cpp path:tests`, `AND`/`OR`/`NOT`) that work
  in every search field → **[docs/search.md](docs/search.md)**
- **Editing**: Vim's keys, the `:` line, registers, windows, indentation,
  themes, completion, language servers, sessions →
  **[docs/editor.md](docs/editor.md)**
- **Git**: status with staging by file, hunk or section, commit with the
  message in a buffer, branch switching, log, history and blame →
  **[docs/git.md](docs/git.md)**
- **SSH and remote editing**: uses your own `ssh`, nothing installed on
  the host. Once connected you can edit and save; a save is refused if the
  file changed on the host; search, Git, language servers and terminals run
  there → **[docs/remote.md](docs/remote.md)**
- **Folders**: a folder is a buffer of names. Rename, create, delete and
  copy files by editing the names, then `:w` shows the changes and `y`
  makes them, on your machine and over SSH →
  **[docs/filesystem.md](docs/filesystem.md)**
- **Shell & IPC**: `Ctrl-Z` suspends to your shell with automatic external-edit detection on `fg`; `:!` and `Space !` capture command output into a real `[Shell Output]` buffer, and `strop ctl` opens files or streams compiler/search locations into a running editor → **[docs/cli.md](docs/cli.md)**
- **Your terminal**: true colour is required and the kitty keyboard
  protocol is optional → **[docs/your-terminal.md](docs/your-terminal.md)**
- **Scripts and bug reports**: run strop from a script of keys with no
  screen, and record a session to attach to a bug report →
  **[docs/scripting.md](docs/scripting.md)**
- **Vim compatibility**: every key strop has, and the Neovim keys it does
  not → **[docs/vim-compat.md](docs/vim-compat.md)**

## What you can rely on

- **Typing never waits.** Search, git and language servers work in the
  background; a slow one never holds up a key.
- **Everything is a buffer.** Shell output, git views, project replacements,
  LSP workspace edits and search results all take the usual motions, search
  and yank. A multi-file `ExcerptSet` collection is one you edit: `:w` writes
  every target atomically and `u` undoes the whole cohort.
- **One binary, nothing to set up.** No plugins, no downloads when it
  runs; 19+ tree-sitter languages, AST text objects (`if`/`af`, `ic`/`ac`,
  `ia`/`aa`), soft line-wrap (`:set wrap`, `gj`/`gk`), `gq` reflow, declarative
  `[keys]` remapping, and themes are built in.
- **Vim's keys, checked.** A test suite runs strop and Neovim side by side.
  The deliberate differences and remaining gaps are listed in
  [docs/vim-compat.md](docs/vim-compat.md); any other difference is a bug.

The [RFC registry](docs/rfcs/README.md) distinguishes design decisions from what landed.
See [open issues](https://github.com/stropdev/strop/issues) for what is missing and
[release milestones](https://github.com/stropdev/strop/milestones) for what to pick up next.

## Reporting a bug

```sh
strop --log=issue.jsonl path/to/file.rs
strop replay --script issue.jsonl > replay.keys   # the keys, as a script you can read
strop --log=issue-full.jsonl --log-content path/to/file.rs
strop replay issue-full.jsonl                     # show the whole session again
```

What a log contains and how to replay it:
[docs/scripting.md](docs/scripting.md).
**Read a log before you share it.** It contains your keys, commands and
paths.

## How it is checked

The keys are checked against Neovim itself: the same key sequences run in
both editors and the results are compared. The code that moves cursors,
marks and selections through an edit is a small separate crate
(`crates/strop-kernel`) that is translated to Lean 4 and proved correct
there. The rest is covered by tests that drive the real binary, including
over a real SSH server. The details are in
the [verified foundation RFC](docs/rfcs/2026-11-09-verified-foundation.md), and
`docker compose run --build --rm proofs` prints the list of what is proved.

## Security

Report vulnerabilities privately; the policy and privacy statement live in
[SECURITY.md](SECURITY.md).

## Links

- [strop.dev](https://strop.dev) — install, first ten minutes, coming from Neovim
- [docs/](docs/) — the documentation
- [Contributing](CONTRIBUTING.md) · [governance](GOVERNANCE.md) · [RFCs](docs/rfcs/README.md)

MIT license · © 2026 [Tarek Nawara](https://github.com/tknawara)
