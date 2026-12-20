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
only for now: the mouse, the Windows clipboard for `"+` and `"*`, IME
composition and Narrator are not in it yet, and dropping a file only says
so.

## When the window crashes

A panic in the window (it would otherwise just vanish) is written to
`%LOCALAPPDATA%\strop\crash.log`: the message, location, backtrace, window
version, protocol version and GPUI revision. The log keeps the last five
crashes. The next start says where the log is, once, in the strip at the
bottom of the window. Nothing is sent anywhere; attach the file to a bug
report if you want to share it. Setting `STROP_GUI_TEST_PANIC` to any value
makes the window panic at startup, to check all of this.

## Settings: `%APPDATA%\strop\gui.toml`

The file is optional. A missing file means the defaults; an unknown key, an
empty value or a `font_size` outside 6 to 96 is an error the window shows.

| Key | Default | Meaning |
| --- | --- | --- |
| `distro` | the default WSL distribution | the distribution to start (`wsl.exe -d`) |
| `user` | the distribution's default user | the user to run as (`wsl.exe -u`) |
| `cwd` | `~` | the directory strop starts in inside WSL |
| `strop` | `strop` | the command that starts the editor in WSL; set a full path if it is not on the `PATH` |
| `font` | `Consolas` | the font, which should be monospaced |
| `font_size` | `15` | the size in points |

```toml
distro = "Ubuntu-24.04"
cwd = "~/src"
font = "Cascadia Mono"
font_size = 14
```
