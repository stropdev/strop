# The Windows window

`strop-gui` is a native Windows program that runs strop inside WSL, next to
your files, and paints its screen in a window of its own. **0.83.0 ships the
terminal editor only.** Run `strop` inside WSL or build the preview from
source on Windows with `cargo build --release --locked` in `crates/strop-gui`.
The window never installs or replaces anything in WSL.

You need Windows 11 (or 10) on x86_64 with WSL 2 and a distribution, such as
Ubuntu. strop has to be installed inside it.

## Download, verify, install (future packaged releases)

1. Install strop inside WSL, from a WSL shell:

   ```sh
   curl -fsSL https://strop.dev/install.sh | sh
   ```

2. When a [release](https://github.com/stropdev/strop/releases) includes the window,
   download `strop-gui-<version>-x86_64-pc-windows-msvc.zip` and its
   `.sha256` file.
3. Check the download. In PowerShell, in the folder you saved both files in:

   ```powershell
   (Get-FileHash .\strop-gui-<version>-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash.ToLower()
   Get-Content .\strop-gui-<version>-x86_64-pc-windows-msvc.zip.sha256
   ```

   The first line must equal the start of the second. If it does not, delete
   the download and fetch it again.
4. Unzip it anywhere you like (it needs no installer and writes nothing
   outside `%APPDATA%\strop` and `%LOCALAPPDATA%\strop`) and run
   `strop-gui.exe`. The zip also holds `THIRD-PARTY-LICENSES.txt` (the
   licences of GPUI and the libraries inside the program), `LICENSE` and a
   short README that points here.

**SmartScreen.** The program is not code-signed, so the first run may show
"Windows protected your PC". The checksum above is how you know the file is
the one that was published. If you accept it, choose **More info**, then
**Run anyway**. Windows also marks a downloaded zip: right-click the zip,
Properties, **Unblock**, before unzipping, to avoid the warning for every file
in it. Signing may come later; nothing else about the program depends on it.

**Updating.** Download the new zip, check it, and replace `strop-gui.exe`
with the new one (close the window first). To update strop itself, run
`strop update` (or the `install.sh` line above) inside WSL. Updating one side
never needs the other; see "When the two sides disagree" below.

**Removing it.** Delete the folder you unzipped it into. That is all of the
program. Your work is not in it: files live in WSL and are untouched, and an
unsaved buffer is handled by strop in WSL, not by the window. The two small
folders `%APPDATA%\strop` (`gui.toml`) and `%LOCALAPPDATA%\strop` (`crash.log`)
are yours to keep or delete.

**Inside WSL.** `install.sh` puts `strop` in `~/.local/bin`. A program started
by `wsl.exe --exec` reads no profile, so that directory is not on its `PATH`;
the window therefore also tries `~/.local/bin/strop` itself, and no change to
your shell setup is needed. If you installed strop somewhere else, set `strop`
in `gui.toml` to its full path.

## Running it

`strop-gui.exe` starts the editor in your default WSL distribution, in your WSL
home directory (change that in `gui.toml`, below). A file operand is turned into a WSL path with `wslpath` by this rule:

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

## Keys, mouse and clipboard

The window sends keys to strop as you type them, with these exceptions that
Windows keeps (the list lives in one table in `crates/strop-gui/src/keys.rs`):

- Alt+F4 closes the window the same way the close button does. Without a
  `session` strop is asked to quit, as `:qa` would: with an unsaved buffer (or
  a running terminal, or unconfirmed file changes) strop refuses, shows its
  usual message on the screen and the window stays open. With a `session` the
  window detaches instead (see below).
- Alt+Space opens the window menu.

Every other Alt chord, such as Alt+letter, goes to strop.

**Mouse.** Clicks, drags, double and triple clicks (the same count as Windows
gives, counted per cell), the wheel and a right or middle button are sent to
strop, which owns selection, scrolling and panes. `:set mouse=` turns the mouse
off in the editor, and the window then sends nothing.

**Clipboard.** Anything strop yanks into `"+` or `"*` goes to the Windows
clipboard, and `"+p`, `"*p` read from it. Ctrl+Shift+V and Shift+Insert paste
the Windows clipboard as text into the focused field or buffer; no other chord
is taken from the editor. Line endings are converted (CRLF to LF) on the way
in. A clipboard that holds no text is refused with a notice, and so is a text
over 64 MiB. A text over 1 MiB crosses in pieces, both when you paste with `"+p`
and when you copy; only the paste shortcut is limited to one message (8 MiB),
and a larger text is refused with a notice there: use `"+p` for it. If the program holding the clipboard does not answer,
that one paste is dropped after a second or two; nothing else stops.

**Dropping a file** from Explorer on the window opens it in the editor you are already in, as `:e FILE` would: no new window and no new session. A buffer with unsaved changes refuses the drop with `:e`'s own message and nothing changes; save and drop again. A directory opens as a listing. The drop is never typed, so it does not reach a terminal pane, whichever pane has focus. Of several files the first opens and the strip says how many were left. If the path cannot be converted (`wslpath` failed, WSL is not running) the strip says why, and an older strop in WSL that does not know the request says to run `strop update`. The rule is in [the bridge spec](specs/bridge.md#opening-a-file).

## Input methods

You can type through an input method (Japanese, Chinese or Korean IMEs, the
emoji panel on Win+.) wherever strop takes text: Insert mode, the command
line and picker fields. The text you are still composing is drawn at the
cursor and strop does not change until you commit it, which arrives as one
text input. Cancelling leaves nothing. In Normal and Visual mode the input
method is off, so keys stay commands. Clicking another pane, or anything that
moves the cursor, while composing drops the composition: nothing is inserted,
here or in the other pane.

## Themes and scaling

The window paints the editor's own theme: its margin, cursor and notice strip
follow `:theme`, light or dark, as soon as the editor sends it. Until then (or
with an older editor that does not send it) it uses a built-in dark palette.

The font and size come from `gui.toml`. The window follows the Windows display
scale: it snaps a cell to whole device pixels, so a fractional scale leaves no
seams, and it re-lays out when you move the window to a monitor with another
scale. A character from a font the configured one lacks (CJK, emoji, symbols)
is drawn smaller to fit its cells rather than shifting the grid.

## Sessions that outlive the window

With `session = "work"` in `gui.toml`, closing the window no longer stops strop. The window starts
`strop session attach work` in WSL (instead of `strop --ui-stdio`), which starts the session when none
runs and attaches to it when one does. Its buffers, undo history, registers, language servers, terminals and
open pickers are all still there when the next window attaches. The close button and Alt+F4 only detach, so they
never ask about unsaved buffers;
`:qa` (or `strop session stop`) is what ends the session, and the window then closes as usual.

One window is attached at a time. Opening a second window with the same session takes it over, and the
first one stays open, empty, with "This session was opened in another window" in its strip. Close it, or
reopen strop there to take the session back. Without `session` nothing changes: each window starts its own
editor, and the close button asks it to quit as `:qa` would: with an unsaved buffer strop refuses, shows its
message on the screen, and the window stays open until you save or quit with `:qa!`.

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

## When the two sides disagree

The window and the editor in WSL speak a protocol with a version number, and
each says which versions it can talk. In user terms:

- A release that raises the protocol still accepts the previous one for at
  least one release cycle, so updating one side first keeps working.
- Features that can be left out (a theme, mouse reports, later detach) are
  agreed separately; a missing one is just missing, not an error.
- When the two cannot talk, the window shows a message that names both
  versions, says which side is older, and says how to update it: **strop in
  WSL** is updated with `strop update` (or `install.sh`); **the window** is
  updated by downloading the new zip from the release page. It never says to
  update the wrong side.

Nothing is lost when this happens: the editor in WSL has not opened your files
yet. The rules are in [bridge.md](specs/bridge.md) ("Compatibility") and
decisions F10, D-033 and D-034.

## Detach and reattach

With a `session` in `gui.toml` (see "Sessions that outlive the window") closing the window detaches and
strop keeps running in WSL; the next window reattaches. Without one, closing the window follows the
`:qa` rules described under "Keys, mouse and clipboard". The protocol is in
[the bridge spec](specs/bridge.md#detach-and-reattach).

## Accessibility

There is no screen-reader support: the window paints a grid and does not expose it to assistive
technology ([#402](https://github.com/stropdev/strop/issues/402), dropped by the maintainer on 2026-12-09).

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
