# What your terminal needs

strop draws on the terminal you start it in. This page lists what that
terminal has to do, what is optional and what you lose without it. For
strop's own built-in terminal (`Space t`), see [terminal.md](terminal.md).
On Windows, strop runs inside WSL; the native window is described in
[gui.md](gui.md).

## Required

- **True colour (24-bit).** strop always paints with 24-bit SGR colours
  (`38;2;R;G;B` and `48;2;R;G;B`). It does not read `TERM` or `COLORTERM` and
  has no 256-colour or 16-colour mode, so a terminal without true colour shows
  wrong colours. Windows Terminal, iTerm2, kitty, WezTerm, Alacritty, foot,
  GNOME Terminal and tmux (with true colour passed through) all have it.
- **The alternate screen and raw input.** strop switches to the alternate
  screen and restores your shell screen when it quits, crashes or panics.
- **Bracketed paste.** strop turns it on, so pasted text arrives as one paste
  and is never typed as commands. In Windows Terminal paste with
  Ctrl-Shift-V or Ctrl-V.

## Used when present

These are requested at startup. A terminal that ignores one still works; the
feature is simply absent.

- **The kitty keyboard protocol.** strop asks for disambiguated escape
  codes, key release and repeat events, alternate keys and every key as an
  escape code. With it strop tells apart keys that older terminals send as the
  same byte (Tab and Ctrl-I, Enter and Ctrl-M, Esc and Ctrl-[) and receives
  Ctrl and Shift chords on punctuation correctly. Caps Lock is reported
  as a state beside the letter, and strop types the capital itself. Without it you get the
  traditional terminal encoding, and those pairs are the same key. Everything
  in the Vim grammar still works.
- **Mouse reports** (SGR, modes 1002 and 1006): clicks, drags and the wheel.
  `:set mouse=` turns them off, and then your terminal's own selection works.
- **Focus reports**, **synchronised updates** (mode 2026, so a frame lands in
  one piece) and **cursor shapes** (the block, bar and underline for the modes).
- **OSC 52** for the clipboard: a yank is written to your system clipboard
  through the terminal, so it also works over SSH. A terminal that does not
  accept OSC 52 leaves the yank in strop's registers only.

## Escape

A lone Esc byte is the Escape key when no more bytes are waiting behind it in
the same read. strop has no timer. On a fast local terminal this is exact. On
a slow link, an escape sequence (an arrow key, or Alt with a key) can arrive
split in two: the first part is then read as Esc and the rest as typing. The
kitty keyboard protocol removes the guess, because Esc is then reported as its
own code.

Two Escapes in a row are two keys, never Alt-Esc, as in Vim.
