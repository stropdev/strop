# The Windows window

`strop-gui` is a native Windows program that runs strop inside WSL, next to
your files, and paints its screen in a window of its own. There is no download
yet ([#382](https://github.com/stropdev/strop/issues/382)): build it on
Windows with `cargo build --release` in `crates/strop-gui`, install strop
inside WSL with `install.sh`, and run `target\release\strop-gui.exe`. A file
operand is turned into a WSL path with `wslpath` by this rule:

- `strop-gui.exe C:\src\main.rs` (a drive or `\\server` prefix) is converted.
- Any other operand that exists relative to the Windows directory the program
  was started from (`.\notes.txt`, `..\src\main.rs`, `notes.txt`) is made
  absolute there and converted. Windows wins when both places have the name.
- Otherwise the operand goes to strop as it is and is resolved against the WSL
  `cwd` of `gui.toml` (`strop-gui.exe Cargo.toml` with `cwd` set to a WSL
  project).
- An operand containing a backslash that exists in neither place is refused
  with a message naming both directories, rather than opening a buffer with a
  backslash in its name.

The window talks to the editor over a protocol with a version number. When
the editor in WSL is older or newer than the window, the window says so and
asks you to run `install.sh` inside WSL.

Because the window paints its own screen, the terminal requirements in
[your-terminal.md](your-terminal.md) do not apply to it. It is keyboard
only for now: the mouse, the Windows clipboard for `"+` and `"*`, and
Narrator are not in it yet, and dropping a file only says so.

## Input methods

You can type through an input method (Japanese, Chinese or Korean IMEs, the
emoji panel on Win+.) wherever strop takes text: Insert mode, the command
line and picker fields. The text you are still composing is drawn at the
cursor and strop does not change until you commit it, which arrives as one
text input. Cancelling leaves nothing. In Normal and Visual mode the input
method is off, so keys stay commands. Clicking another pane, or anything that
moves the cursor, while composing drops the composition: nothing is inserted,
here or in the other pane.

## Keys Windows keeps

Alt+F4 and Alt+Space belong to Windows, not to strop: the window does not
send them to the editor. Alt+F4 closes the window the same way the close
button does (strop is asked to quit, so an unsaved buffer prompts as usual),
and Alt+Space opens the window menu. Every other Alt chord, such as
Alt+letter, still goes to strop. The list lives in one table in
`crates/strop-gui/src/keys.rs`.

## Sessions that outlive the window

With `session = "work"` in `gui.toml`, closing the window no longer stops strop. The window starts
`strop session attach work` in WSL (instead of `strop --ui-stdio`), which starts the session when none
runs and attaches to it when one does. Its buffers, undo history, registers, language servers, terminals and
open pickers are all still there when the next window attaches. The close button and Alt+F4 only detach;
`:qa` (or `strop session stop`) is what ends the session, and the window then closes as usual.

One window is attached at a time. Opening a second window with the same session takes it over, and the
first one stays open, empty, with "This session was opened in another window" in its strip. Close it, or
reopen strop there to take the session back. Without `session` nothing changes: each window starts its own
editor and the close button asks it to quit.

`session` is a name of up to 64 letters, digits, `.`, `_` and `-`, not starting with a dot. The window
checks WSL as usual before it starts; if the strop in WSL is too old to have `session` it says so and
suggests `strop update`. A file named on the command line is opened when the session is first started; an
existing session keeps what it has.

In a WSL shell the same commands are available:

```text
strop session serve work notes.md    # an editor with no window; it keeps running
strop session attach work            # a client over stdin and stdout (the bridge protocol)
strop session list                   # names, process ids, start times, attached or not
strop session stop work              # quit as :qa would; --force quits anyway
```

Sockets live in `$XDG_RUNTIME_DIR/strop/sessions` (or `/tmp/strop-$UID/sessions`), in a directory only
you can enter. If WSL shuts down the session is gone; the usual draft recovery offers what was
unsaved.

## When the window crashes

A panic in the window (it would otherwise just vanish) is written to
`%LOCALAPPDATA%\strop\crash.log`: the message, location, backtrace, window
version, protocol version and GPUI revision. The log keeps the last five
crashes. The next start says where the log is, once, in the strip at the
bottom of the window. Nothing is sent anywhere; attach the file to a bug
report if you want to share it. Setting `STROP_GUI_TEST_PANIC` to any value
makes the window panic at startup, to check all of this.

## When the editor does not start

Before it launches the editor the window runs one short probe in WSL, and
turns each failure into a sentence with the raw WSL text after it under
"Details": strop not found (it names what it tried and the `install.sh`
command), a `cwd` that does not exist in the distribution, a `user` WSL does
not know, and a strop older than 0.81 (which has no `--ui-stdio`, or, with `session` set, no `session`; run
`strop update` or `install.sh` inside WSL). Until the first frame arrives the
window says "Starting strop in WSL…", and "Still waiting for WSL…" after 3
seconds. The message strip at the bottom has **Copy** and **Dismiss**.

## Settings: `%APPDATA%\strop\gui.toml`

The file is optional. A missing file means the defaults; an unknown key, an
empty value or a `font_size` outside 6 to 96 is an error the window shows.

| Key | Default | Meaning |
| --- | --- | --- |
| `distro` | the default WSL distribution | the distribution to start (`wsl.exe -d`) |
| `user` | the distribution's default user | the user to run as (`wsl.exe -u`) |
| `cwd` | `~` | the directory strop starts in inside WSL |
| `strop` | `strop` | the command that starts the editor in WSL. `wsl.exe --exec` reads no profile, so `~/.local/bin` is not on its `PATH`: while this is the default `strop`, the window also tries `~/.local/bin/strop` (where `install.sh` puts it). Set a full path for any other place |
| `session` | none | the name of a session to attach to (see *Sessions that outlive the window*); unset starts a fresh editor per window |
| `font` | `Consolas` | the font, which should be monospaced |
| `font_size` | `15` | the size in points |

```toml
distro = "Ubuntu-24.04"
cwd = "~/src"
font = "Cascadia Mono"
font_size = 14
```
