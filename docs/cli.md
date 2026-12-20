# The strop command line

`strop FILE` opens a file. This page lists the other commands and the
options. `strop --help` prints the same list (in colour on a terminal,
plain when piped).

```text
Usage: strop [OPTIONS] [FILE[:LINE] | DIR | ssh://URL | -]
```

With no command, strop opens the file or directory, or an empty buffer.
`strop` alone in a project brings back the files you had open there (see
[Sessions](editor.md#sessions)). `strop -` reads standard input
([Reading stdin](editor.md#reading-stdin)).

Use `--` to open a file whose name would otherwise be a command or option:
`strop -- compat` edits the file `compat`. Commands such as `strop compat`
and `strop config` do not take an editor file or stdin operand.

strop needs a true-colour terminal; see [your-terminal.md](your-terminal.md).

## Commands

| Command | What it does |
| --- | --- |
| `strop headless SCRIPT [FILE]` | run a script of keys against a file, with no screen |
| `strop replay LOG` | show a recorded session again (`--script` prints its keys as a script) |
| `strop export LOG` | strip a recording down to event types, safe to share |
| `strop config` | show the six config settings and their current values |
| `strop session serve NAME [FILE]` | run an editor in the background that outlives its windows, behind a Unix socket (`$XDG_RUNTIME_DIR/strop/sessions/NAME.sock`) |
| `strop session attach [NAME] [FILE]` | connect stdin and stdout to that session (the bridge protocol), starting it when none runs; the name defaults to `default` |
| `strop session list` | the sessions, their process ids and start times, and whether a client is attached |
| `strop session stop NAME [--force]` | quit the session as `:qa` would; refused while a buffer is modified unless `--force` |
| `strop update` | update strop itself (`--check` only checks); needs the `.strop-install.json` that `install.sh` writes beside the binary |
| `strop compat` | print the list of Vim keys strop supports |

Scripts, recordings and replay are described in
[scripting.md](scripting.md).

## Options

| Option | Meaning |
| --- | --- |
| `-R`, `--readonly` | open the initial file read-only, including in `headless` and at remote locations |
| `+LINE` | initial line for FILE (or use `FILE:LINE`) |
| `--theme NAME` | colour theme for this run (see [Themes](editor.md#themes)) |
| `--log[=PATH]` | record this session to a file, for a bug report (`STROP_LOG=PATH` works too; without PATH the file is `strop-log.jsonl`) |
| `--log-content` | include file text in the recording (sensitive) |
| `--log-terminal-content` | also what you type and see in terminals |
| `-h`, `--help` / `-V`, `--version` | help and version |

`--log=PATH` uses the exact filename, including non-UTF-8 bytes.

`strop update` reads `.strop-install.json`, the receipt `install.sh` writes
next to the binary. Without it (a build from source, a copy of the binary, an
install older than receipts) the command says so and changes nothing; install
again with `install.sh` to get one.

## Remote locations

```text
ssh://[user@]host[:port]/absolute/path[:LINE]
```

`strop ssh://user@devbox:2222/etc/app.conf:120` opens that file
at line 120. Once connected you can edit and save; `-R` opens read-only. To
read a growing log, pipe it in: `ssh devbox tail -f /var/log/app.log | strop -`.
Details are in [remote.md](remote.md).

## Exit codes

`0` on success. Otherwise nonzero, with a one-line `strop: …` explanation
on stderr.
