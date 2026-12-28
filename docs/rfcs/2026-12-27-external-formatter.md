---
rfc: 2026-12-27-external-formatter
title: Format with an external command named in languages.toml
status: superseded
implementation: not-started
authors: [Fable]
created: 2026-12-27
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1106
milestone: null
supersedes: []
superseded_by: [2026-12-28-multifile-review-config-and-extensibility]
blocked_on: ['maintainer: acceptance of this text', '"Foundation 4": the engine starts no process of its own (#500)']
---

# RFC: Format with an external command named in languages.toml

## Problem and observable outcome

Tracking issue: [#1106](https://github.com/stropdev/strop/issues/1106). On 2026-12-27 the maintainer agreed to the feature, after "Foundation 4", by an RFC. **This text is that RFC as a draft; the maintainer has not read it.**

Today `:format`, and `:w` with `auto_format = true`, format through the language server and nothing else (`docs/editor.md`, "auto_format"). A language whose server does not format, or formats differently from the project's tool, cannot be formatted from strop: Python with `ruff` or `black`, shell with `shfmt`, SQL, Markdown and JSON with `prettier`. The user leaves the editor, runs the tool and reloads.

After this change a user names a command per language in `languages.toml`, the file that already names language servers:

```toml
[language.python]
formatter = { command = "ruff", args = ["format", "--stdin-filename", "{file}", "-"] }
```

`:format` and the formatting before `:w` then send the buffer's text to that command's standard input and take the result from its standard output.

Non-goals:

- No formatter is built in and none is configured by default. With no `formatter` key, everything is as today.
- No shell, no pipeline of several commands, no formatting of a range, no per-language switch for `auto_format`.
- No way to run a command from a key. That is host authority and a separate decision (#80).

## Proof and test obligations

Nothing here belongs to the kernel. The formatter's result reaches the editor as text; applying it is an ordinary edit through the existing transaction path.

- The reducer starts no process and reads no clock. It asks for a format and receives a result event, as it does for a language server. The result is recorded on the tape, so a replay runs no command.
- Tests, with a fake command (a script in the test's temporary directory): output applied as one undo step; the same text back makes no edit and no undo entry; a non-zero exit, output that is not UTF-8, a missing program and a timeout each change nothing and show a message; with `auto_format`, each of those still writes the unformatted text with a warning; an edit made while the command runs is never overwritten.
- Trust: a `formatter` from a project file in a project that is not trusted starts no process. The test asserts on the process runner, not on the message.
- One conformance scenario through all frontends: `:w` with a formatter that rewrites the file.

## Decision and alternatives

**Where it is configured.** `formatter` is a key of `[language.LANG]`, beside `language-servers`, in `~/.config/strop/languages.toml` or `<project>/.strop/languages.toml` (`crates/strop-lsp/src/languages.rs:38-46`). Its shape is Helix's, `{ command = "…", args = […] }`, because that file follows Helix's shape on purpose so that a table can be pasted (`languages.rs:14-16`), and because a server is already written as `command` and `args`. A project's value replaces the user's, by the merge the file already has.

**The one placeholder.** In `args`, `{file}` is replaced by the document's path. Formatters choose their rules by file name (`--stdin-filename`, `--stdin-filepath`). There is no other expansion. A buffer with no file name is not formatted by a command that uses the placeholder; it says so.

**Which formatter runs.** If the language has a `formatter`, it runs and the language server is not asked. Otherwise the language server formats, as today.

**How it runs.** The server starts the program directly with its arguments, with no shell, in the project's root (the file's directory when there is no project). It writes the buffer's text to standard input and reads standard output. It uses the one process runner (`strop_core_io::process`), which already has a deadline and kills a process that passes it. The engine asks through the port that "Foundation 4" gives every process start (#500); it starts nothing itself.

**Trust.** A `formatter` that comes from a project file is a command chosen by the repository. It runs only in a trusted project, by the gate that already holds a project's language server commands (`:trust`; `crates/strop-engine/src/session/trust.rs:36-41`). In a project that is not trusted, nothing is started, the message names `:trust`, and the text is **not** formatted another way: falling back to the language server could reformat the file in a style the project does not use.

**The result.**

- Exit status 0 and valid UTF-8: the output becomes the buffer's text, as the smallest run of changed lines, in one transaction and one undo step. Cursors and marks outside the changed lines stay.
- Output equal to the input: no transaction, so the revision and the undo history do not move.
- Anything else (non-zero exit, a signal, a missing program, output that is not UTF-8, output over the runner's limit, the deadline): nothing is applied. The message is the first line of standard error, or the reason.
- The buffer changed while the command ran: the result is dropped. For `:w` the existing rule holds: the write does not start and the message asks for `:w` again (`crates/strop-engine/src/editor/lsp.rs:133-169`).
- With `auto_format`, a failure never blocks the write: the unformatted text is written with the warning, as for a language server today.

**The deadline** is one constant for both paths, `FORMAT_DEADLINE`, 3 s. A language server's formatting request has none today ([#1109](https://github.com/stropdev/strop/issues/1109) adds it first). The figure is not measured. It is longer than the 2 s Gemini proposed because a formatter that starts a runtime takes about a second before it reads its input; it is short because a `:w` is waiting.

**Alternatives.**

- *Doing nothing.* The user keeps formatting outside the editor, or picks a language server for its formatter alone.
- *A plugin or a script hook.* Ruled out by the product: no plugin runtime.
- *A flat list*, `formatter = ["ruff", "format", "-"]` (Gemini's proposal): shorter, but it is not the shape of the file it sits in, and a pasted Helix table would be refused.
- *`formatter = []` to switch formatting off for one language* (Gemini): a second meaning for the key. `auto_format` is the switch, and it is global on purpose (#467).
- *Built-in defaults per language* (`ruff` for Python, and so on): it would run a program the user did not name, and choose between tools that projects disagree about.
- *Fall back to the language server when the project's formatter is not trusted* (Gemini): refused under **Trust** above.

## Compatibility and delivery

- `languages.toml` gains one optional key. A file without it behaves as today. No key in `config.toml` changes.
- Depends on: "Foundation 4" (#500, so the process start has its port), and #1109 (the deadline constant and the language server's side). The remote job family is gone by then (#423), so there is no remote case: on an SSH host strop runs on the host and the formatter is the host's.
- One pull request: the key and its merge, the request and its result event, the runner call, the tests above, `docs/editor.md`, and `docs/specs/lsp.md` or a new short spec with the invariants (trust, no overwrite of a newer edit, failure never blocks a write).
- The tape's semantic version rises once (a new recorded event).
- Finish line: with `ruff` or `shfmt` installed, `:w` on a file of that language formats it; with the program missing, `:w` still writes and says why it did not format.

## Decision log and as-built notes

- 2026-12-27: the maintainer agreed to the feature, to its place after "Foundation 4", and to deciding the design by an RFC. The answer was relayed by the coordinating agent.
- 2026-12-27: drafted. The design starts from Gemini's follow-up answer to the critique of 0.83.0 ([record](2026-12-26-independent-critique-0.83.md)); what was changed and why is under *Alternatives*. Awaiting the maintainer's acceptance.
