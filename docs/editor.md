# Editing: indentation, themes, completion, registers, windows

How strop indents, what the screen shows, how to change the theme, and how
completion, registers, windows and sessions behave. The keys are listed in
[vim-compat.md](vim-compat.md) and under `Space ?`. Searching is in
[search.md](search.md).

## Indentation

Enter between `{}`, `[]` or `()` opens an indented line in between and
leaves the closing bracket lined up with the opening line. Typing a closing
bracket on a line that holds only indentation lines it up with its opening
bracket, even when the line was indented wrongly. With several cursors,
each new line is indented for the place it is in. `.` and a count work out
the indentation again at the new place; they do not copy the spaces from
the first one.

In C and C++, typing `:` after a label moves the line where Vim would put
it. `private:`, `protected:`, `public:`, `case` and `default:` go one level
inside their enclosing brace; a named label goes to column zero. `.c` and
`.h` files get the same rules as C++. Typing `std::` does not leave the
line pulled out as a label: the second colon puts the indentation back. In
other languages, and after anything that is not a label, the colon is just
typed.

A colon at the end of a line indents the next line one level deeper, in the
languages where it opens a block:

- **Python**: a block colon (`if ready:`) indents the next line; a colon
  inside brackets (a slice or an annotation) does not.
- **C, C++, Java, Go, JavaScript/TypeScript**: a label colon
  indents what follows it: access specifiers (`private:`, `public:`),
  `case` and `default:`, and named labels. In a C++ class, Enter after
  `private:` puts the members one level inside the section.
- **Rust, JSON, CSS and prose**: a colon at the end of a line never indents.

Bracket indentation works in Rust, Python, JavaScript, TypeScript, Go, C,
C++, JSON, Java and CSS. Brackets inside strings and comments do not
count. In prose and in languages not listed here, a new line copies the
indentation of the line above. A new buffer with no name still indents
after an opening brace. strop does not reformat code, does not indent HTML
tags, and does not line up `end` or `else` with their opening keyword. In a
large file the indentation is worked out in the background, so typing never
waits for it.

### Indent width and tabs or spaces

strop detects each file's indentation when it opens it, then falls back to
the language's usual style and to your `tab_size` and `indent_style`. To change it for the current
file:

- `:tab-size 3` sets the width (1 to 16); `:tab-size auto` goes back to
  the detected or configured width.
- `:indent-style tabs`, `:indent-style spaces`, `:indent-style auto`.
- `:tab-size` or `:indent-style` alone opens a short menu of the same
  choices, with the current one marked.

Changing these settings does not change text already in the file. The
status line shows `Spaces:N` or `Tabs:N` when a file's indent differs from
your default; `:explain` says whether it was detected, configured or set by
hand.

With the cursor on a bracket, that bracket and its partner are highlighted
(the same pair `%` jumps between). The view does not scroll to show a
partner that is off screen.

## What is on screen

Lean 4 files (`.lean`) have built-in syntax highlighting for declarations,
proofs, literals and nested comments. It works without Lean or a language
server. The colours describe the source text, not whether a proof checks.

The accent colour marks where you are: the current line number, the
bracket tracing your block in the indentation, the caret in an input
field, the `▌` at the left of the selected row, the active tab and the
position on the status line. In the active file the line number is filled;
the position is bold accent text. Normal has no fill. Other modes keep
their colours.

In a buffer, search matches have the same background as matching brackets.
The match under the cursor stands out with a stronger fill and bold text.
In a list, matched letters are bold. Pickers and cards have no enclosing
border. `●` marks the theme in use and buffers with unsaved changes.

The right-hand column of a pane is a scrollbar and a map of your changes
in one. The half-width bar `▐` is the scrollbar: its length is the part of the file
you can see and its place is where you are. A coloured `▎` is a changed
span of the file against Git (the sign colours of the gutter: added, changed,
deleted), placed by its position in the whole file. Where the two meet,
the Git colour fills the left half of the cell and the bar continues down
the right half. A terminal pane shows the bar only.

Things appear only when they have something to say. The scrollbar is
hidden when the whole file fits. Pane titles appear when there are two or
more panes. `LSP!` appears only when a language server failed. `Spaces:N` appears when a buffer's indent
differs from your default. A line under a search field appears when a
toggle is on, or when the search is not in the project directory.

On an empty scratch buffer at launch, a borderless welcome screen replaces
the blank pane (with no tildes) and lists the starting keys — `space f`,
`space /`, `space e`, `space g g` (with a working-tree summary when known),
`space ?`, `:w` save and `:q` quit. When a previous place is available, a
`Last here` row shows it and `Enter` opens it; with none, `Enter` does
nothing. In idle Normal mode, `Ctrl-C` and `Ctrl-Q` remain unbound and show
a hint pointing to `:q` (`:q quits`), and `Ctrl-S` shows a hint pointing to
`:w` (`:w saves`). `Ctrl-C` while a key, count or operator is pending still
cancels silently.

Messages appear on a row above the status line, and only while there is
one to show: first the answer to your last key, then any message still
waiting for you (`✗` failure, `▲` warning, `●` info) with the key that
deals with it, `Space a` or `:explain`. The status line itself shows the
mode, the host if remote, the path with the **file name** in bold and a `●`
for unsaved changes, then the class and method the cursor is in
(`impl Modeline › fit`, from the same list as `Space s`). On the right are
pending keys, the number of lines selected in Visual mode, the search
count, diagnostics (`●1 ▲2`), `LSP!`, the indent, a recording (`rec @q`),
the branch and `line:column`. Only facts that apply appear.

When a picker, review, undo tree, folder, substitute question, terminal
or Insert completion menu takes the keys, its hints take the bottom row.
For example, in a picker `esc keys` switches to Normal mode in the field;
then `esc close` leaves the picker. `Ctrl-C` closes it in one step, even
when suggestions are open. On narrow screens `^x` means `Ctrl-X`.
A card under a line keeps its own hints.

A failed save, a failed connection or a terminal that needs a decision
leaves a message that stays until you deal with it. Moving, searching or a
later success message does not clear it. `Space a` lists what you can do
about it (retry, or dismiss the message) and `:explain` shows the full
detail. When there is room, the message shows the key for its actions or
explanation on the right. Dismissing the message only hides it. It does not cancel anything
and does not mark a save as done. `:messages` lists the last 50 messages.

## Themes

`:theme` opens a list of the themes; Enter applies the selected one and
Escape leaves the current theme as it is (once goes to the picker's Normal
mode; twice closes it). `:theme alder` switches directly. Each row shows
the theme's label, six swatches (background, panel, text, secondary text, keyword,
string) and `●` on the theme in use. Below the list you see the selected
theme's name, as you would type it, and its description. In a small
terminal the swatches and the description go first; the names and the
search field stay.

Strop starts in `copper`. The first three palettes use plates 263, 343 and
268 from Sanzo Wada’s *A Dictionary of Color Combinations*. In all three,
strings, numbers, constants and inline code are leaf green.

| Name | Character |
| --- | --- |
| `copper` | Warm charcoal, ivory and copper; the default |
| `copper-light` | Warm paper, green-black ink and copper |
| `alder` | Deep green with pale blue and raw sienna |
| `carbide` | High-contrast dark for projectors and bright rooms |

On the page and card, main text has at least 10:1 contrast and secondary
text 7:1. The minimum for muted text, comments, search hits and syntax
colours is 4.5:1 on the page, card, cursor line, selection, matching pair
and preview. If an ink would fall below that floor, the editor uses the
main text colour on that background only.

Choose one at launch with `strop --theme alder file.rs`, or keep the
choice in `$XDG_CONFIG_HOME/strop/config.toml` (normally
`~/.config/strop/config.toml`):

```toml
theme = "copper-light"
```

Old configurations still start. Strop reports the replacement once:
`vellum` and `paper` become `copper-light`; `hone`, `kiln`, `slate` and
`paper-dark` become `copper`. The file is not changed.

`--theme` wins over the config file, and the config file over the built-in
default. `:theme` changes the running editor only; it does not rewrite the
config. `:theme` with a name strop does not have keeps the current theme
and lists the theme names. A config file that names an unknown theme keeps
the default theme and shows a warning with the theme names; every other
setting in the file still applies. The same goes for any key strop does
not know or any value it cannot use: that one key is skipped and named.

Syntax, pickers, previews, diffs, diagnostics, help and the status line all
follow the theme. Open terminals switch to the new theme's default colours;
colours a program inside the terminal chose for itself are left alone. The
themes are built into the binary: nothing to download or install.

## The config file

strop has six settings, in `$XDG_CONFIG_HOME/strop/config.toml` (normally
`~/.config/strop/config.toml`). `strop config` shows them with their
current values.

```toml
theme = "copper"        # see Themes
mouse = true            # false leaves the mouse to the terminal
auto_format = true      # format through a languages.toml formatter or LSP before :w
tab_size = 4            # indent width when the file and its language show none
indent_style = "spaces" # or "tabs"; the same fallback

[completion]
auto_popup = true       # see Code completion
```

A key that is not in this list, including every key an older version had,
is named in the message line once and ignored; the other settings apply. A
file that is not valid TOML is ignored whole.

## Help

Press `Space` to see what can follow it, grouped under Find, Code and
Open. Press `g` instead to see motions, changes and other commands.
The **bold** keys continue the command. For example, `d` under Go to on
the `g` card means `gd`, go to definition. `Esc` cancels. Narrow windows
show fewer columns and a count of the choices that did not fit; the keys
still work.

`Space ?` (or `:help`) opens every key, command and filter as one
readonly buffer you can search with `/`, walk with motions and yank from;
`q` closes it. The top line names its nine sections: Move, Edit, Visual,
Leader, Windows, Git, Lists, Commands and More. `]]` goes to the next
section and `[[` to the start of this one, then the previous one (a count
repeats); `Enter` on a name in the top line opens that section, and
`Ctrl-O` comes back. `:help TOPIC` lands on a section, a part such as
`:help query language`, or a command by any of its names (`:help :w`).
The status line names the section the cursor is in.

Keys are styled by what they are: plain keys in bold text, `space` and
the other named keys in one colour, `ctrl-` and `alt-` chords in another,
placeholders such as `<c>` and `{reg}` in a third, and the `/` between
alternatives muted. Descriptions wrap at 76 columns, so nothing is cut
off on an 80-column terminal.

## Pane titles and previews

With two or more panes, each pane starts at a title line: the pane's
number and the file's path inside the project, set into a thin rule that
is brighter on the focused pane. Side-by-side panes are divided by one
vertical line that meets the titles; stacked panes are divided by the
lower pane's title line alone. Two files with the same name are told apart by their directories. A file
outside the project shows its full path, and a file on an SSH host shows
the host (`ssh:devbox /etc/app.conf`). `●` marks unsaved changes and `[RO]`
a read-only buffer. In a narrow pane the directories are shortened first;
the number, the file name and the markers stay.

In Files, Search and the symbol pickers, the preview appears below the
list so paths have the whole width. At 130 columns or more it appears on
the right. A very short window leaves it out. Lists without a preview,
such as Themes, sit just above the bottom row.

`Space f` finds open files, scratch buffers and terminals as well as project
files. `open · last` marks the previous file. `Space b` limits the list to
open buffers and starts on the previous buffer, even a terminal. `:95` means
you will land on line 95, `●` means unsaved changes, and `here` marks the
current buffer. `Ctrl-X` closes the selected buffer without leaving the list.
It won't discard unsaved changes or stop a running program.

In lists that open a location,
`Enter` opens it here, `Alt-V` in a split on the right, and `Alt-S` below.

## Language servers

With the cursor on a symbol, press `Space k` to see its documentation
below the line, or above it near the bottom of the pane. The card shows
formatted text and code without moving the buffer. `Enter` opens the full
original text as a searchable page; `Ctrl-O` returns. Any other key closes
the card. If there is no documentation, no card opens.

Use `]d` and `[d` to jump between diagnostics. Read the message after the
code on the current line, or in the message area if there is no room.
`Space d` lists the messages with their file and line at the right. Move
through the list to preview each location below it when there is room;
`Enter` opens the selected location.

strop starts the language server for a file's language when that server is
installed; `Space ?` lists which server each language uses. The status line
shows `LSP!` when a server failed. If a server could not start, look in
the message and `:explain`: it is not installed (the message names it and
says how to install it, e.g.
`lsp: rust-analyzer not found on PATH — rustup component add
rust-analyzer`), or the project has not been trusted yet. A long
error from the server never pushes the mode or the position off the line.
`:explain` opens the full story in a read-only buffer: which server, which
project, and why it failed. When a server recovers, its failure message
goes away. Messages about other projects or other problems stay.

`Space s` lists the current file's symbols. The list is fetched when the
file is opened and after each edit, so it opens with the key and without
asking the server again; it is never a list from before an edit. In Rust,
Python, C, C++, Lua, Go, Java, JavaScript and TypeScript
files that no server serves, the list comes from the syntax tree
(functions, methods, types, modules, constants, Rust `impl` blocks) and
the message line says so.

A server that crashes after it was ready restarts by itself, up to three
times per project: a message says `restarting (1/3)`, the `LSP!` badge
stays until the new server is ready, and every file the old server had
open, library files included, is opened on the new one. After the third
restart, or if the server never started, the next thing you ask of it (go
to definition, hover, and so on) shows the reason and tries once more to
start it. Repeat the command when the server is ready.

### `:trust`

A project can name its own language-server command in
`.strop/languages.toml`. strop does not run a command that comes from a
project until you allow that project: the message reads
`lsp: NAME needs :trust for this project`, and `:explain` shows the command.
`:trust` allows the current project, and the server starts. The answer is
remembered on this machine (under `$XDG_STATE_HOME/strop`, normally
`~/.local/state/strop`). Servers from strop's built-in list and from your
own config need no `:trust`.

## The project root

The project is the directory strop was launched in, and it stays there
until you move it: `:pwd` shows it, `:cd DIR` changes it (`:cd -` goes
back, `:cd` alone goes home). After `:cd`, the saved session and the
recovery drafts are the new project's, open buffers keep pointing at the
same files, and changes on disk are noticed under the new directory. Files
(`Space f`), Search (`Space /`) and new terminals work in the project root
whichever file has focus. Following go-to-definition into the Rust standard
library, a cargo registry crate or a system header does not change the
project: that file opens read-only, and the project's language server keeps
serving it (no second server is started in the library's directory).
Opening a folder on purpose (`:e DIR`) makes Files and Search work in that
folder while it has focus.

When a file changes on disk, a buffer with no unsaved edits reloads and
says so. A buffer with unsaved edits keeps them and tells you the file
changed; `:w!` overwrites the file, `:e!` takes the version on disk.

## Vim's keys

Neovim with no configuration is the specification: where Neovim's default
differs from Vim's, strop follows Neovim (`Y` is `y$`, `gc` comments, Visual
`*` searches the selection, `&` keeps the substitute's flags). `Space ?` lists every key;
[vim-compat.md](vim-compat.md) is the same list, and ends with what Neovim
binds that strop does not (**Missing**) or uses differently (**Reassigned**).

- **Operators** take any motion or text object, a count and a register, and
  repeat with `.`: `d` `y` `c` `>` `<`, the case operators `gU` `gu` `g~`,
  `g?` (rot13), `gc` (toggle line comments), and `!`, which opens the `:` line with the lines as its range
  so the command you type filters them. Doubled, an operator takes whole
  lines (`dd`, `gUU`, `g??`). `v`, `V` or `Ctrl-V` between an operator and
  its motion forces characterwise, linewise or blockwise (`dvj`, `dVw`).
- **Motions**: `h j k l`, `w b e ge` and their WORD forms, `0 ^ $ g_ |`,
  `gg G`, `N%`, `- +`, `{ }`, `( )`, `%`, `[( [{ ]) ]}`, `f F t T ; ,`,
  `/ ? n N * # g* g#`, `H M L`, and marks: `gma` sets mark `a` (Vim's
  `ma`; `m` is the match prefix below), `'a` jumps to its line and `` `a ``
  to the exact place, including `'<` `'>` (the last selection), `''` (where
  the last jump left from), `'.` and `'^`. Marks move with the text; a mark
  on a deleted line is gone. `j` and `k` keep the column through shorter
  lines.
- **The match prefix `m`** (as in Helix): `ms` adds a pair around a motion
  (`msiw(`), around the line's text (`mss"`) or, in Visual, around the
  selection; `mr("` replaces a pair and `md(` deletes one (`%` jumps to the
  matching bracket, `vi(` selects inside one). Pairs are `( ) b`, `[ ] r`, `{ } B`, `< > a` and the
  three quotes; other punctuation wraps with itself (`msiw*`). The card at
  the bottom lists what each pending key takes.
- **Text objects**: `iw aw iW aW`, `ip ap`, `i( a(` (also `ib`), `i[ a[`,
  `i{ a{` (also `iB`), `i< a<`, the quotes, `it at` (an XML/HTML element),
  and `gn` (the next search match — `cgn` then `.` changes them one at a
  time). A count takes more of them (`d2aw`, `2i(`). In Visual an object
  extends the selection (`viwiw`, `vipip`, `vi(i(`).
- **Normal**: `x X D C Y s S`, `J` and `gJ` (a count joins that many lines),
  `~`, `r`, `R` (type over; Backspace gives the old text back), `Ctrl-A` and
  `Ctrl-X` (add to the number at or after the cursor: decimal, `0x`, `0b`),
  `p P gp gP ]p [p`, `&` and `g&` (the last `:s` again), `@:` (the last `:`
  line again), `q` and `@` macros, `Ctrl-E` / `Ctrl-Y` (scroll one line),
  `ZZ` `ZQ`. `[count]r<char>` replaces exactly that many characters starting
  at the cursor, landing on the last replacement. If the count runs past the
  line end, nothing changes and `.` still repeats the previous change.
- **Visual** (`v`, `V`, `Ctrl-V`; the same key leaves, another switches):
  every operator, `U u ~` for case, `J gJ`, `r`, `p` and `P` (see
  Registers), `I` and `A`, `o`, `*` and `#`, `D X Y C R` on whole lines,
  `Ctrl-A` / `Ctrl-X`, and `:` with the selection as its range.
- **Insert**: `Ctrl-W` (delete the word before the cursor), `Ctrl-U`
  (delete what was typed on the line), `Ctrl-T` / `Ctrl-D` (indent, dedent),
  `Ctrl-O` (one Normal command), `Ctrl-R {register}`, `Ctrl-H`.
- **Not yet**: folds, the `=`, `gq` and `gw` operators, `U`,
  search offsets (`/pat/e`). `=`, `gq`, `gw` and `zf` still take their
  motion, so typing `gqip` never runs `ip` as commands; they then say they
  are not supported.

## The command line

`:`, `/`, `?` and `|` open the command line on the bottom row, beside the
mode chip. `Esc` or `Ctrl-C` cancels it at once, and so does `Backspace` on
an empty line. It edits like Vim's: `Ctrl-W` deletes a word, `Ctrl-U`
everything before the cursor, `Ctrl-B` / `Home` and `Ctrl-E` / `End` go to
the start and end, `Ctrl-R {register}` inserts a register and
`Ctrl-R Ctrl-W` / `Ctrl-R Ctrl-A` the word or WORD under the cursor.

- **History**: `Up` / `Down` recall older and newer lines that start with
  what you typed; `Ctrl-P` / `Ctrl-N` recall any line. `:` and `/ ?` keep
  200 lines each, per project, with the session.
- **Completion**: a menu of commands opens as you type a name; its top row
  is the command `Enter` runs. `Tab` / `Shift-Tab` (or `Ctrl-N` / `Ctrl-P`
  while it shows) write the next row into the line, and after the last one
  put back what you typed; `Ctrl-Y` keeps a row, `Ctrl-E` puts back what you
  typed. After a name, `Tab` or `Ctrl-D` lists what the command takes:
  files (`:e`, `:w`, `:sp`, `:vs`, `:view`), directories (`:cd`), buffers
  (`:b`, `:bd`), themes, help sections and topics, or the command's own words (`:set`,
  `:remote`, `:recover`, `:tab-size`, `:indent-style`, `:sort`).
- The right end of the line says what the command takes (`:w[!] [file]`),
  how many matches a search has, the lines a range names, or what a `:s`
  will change — while it is typed, `:s` shows each changed line as it will
  read, in place.
- **The command-line window**: `q:` (or `q/`, `q?`, or `Ctrl-F` on an open
  line) opens the history in a split below as an ordinary buffer, the line
  being typed last. Edit with any key; `Enter` runs the line under the
  cursor, `Ctrl-C` or `:q` closes it.

`:` takes Vim's ranges and Vim's names. A range is line numbers, `.`, `$`,
`%`, marks (`'a`, and `'<,'>` — which `:` typed from Visual mode fills in),
`/pattern/` and `?pattern?`, each with `+N` / `-N` offsets, joined by `,` or
`;`. A reversed range or one past the last line is refused with a message.
Commands take their Vim abbreviations (`:s`, `:g`, `:norm`, `:d`, `:m`,
`:t`, `:bn`, `:wqa` …) and `!` where Vim does.

- **Lines**: `:d [x] [count]`, `:y [x] [count]`, `:m {address}`,
  `:t {address}` (`:co`), `:j[!]`, `:pu[!] [x]`, `:>` / `:<` (`:>>` twice),
  `:sort[!] [u][n][i]`, and `:{range}!cmd` to filter lines through a shell
  command.
- **Many lines at once**: `:g/pattern/cmd` runs a command on every matching
  line (`:g!` and `:v` on the others); `:[range]norm keys` types Normal-mode
  keys on each line. Each is one undo step.
- **Substitute**: see [search.md](search.md#substitute-s).
- **Buffers**: `:b N` or `:b name` (a fragment that matches one buffer),
  `:bn`, `:bp`, `:bd [N]`; `:ls`, `:reg [names]` and `:marks` open their
  listing as a read-only buffer. Switching back with `Ctrl-^`, `:b`, `:e`
  or a picker restores this pane's selection and scroll, or the last pane's
  place if this pane has none. A destination such as `:e +12 file` wins.
  `:e file` keeps unsaved changes in the previous buffer, just like `Space f`.
  Return with `Ctrl-^` to keep editing or undo. Without a path, `:e` reloads
  and refuses unsaved changes. `:e!` discards them and reloads from disk.
  If `:q` or `:qa` would lose changes, the warning names the affected
  buffers. `:wq` saves and quits the current file; `:wqa` saves all named
  files and quits only if no unsaved work remains.
  `:ls` shows the remembered line for hidden buffers, or 0 if never shown.
- **Files**: `:w`, `:up` (only if modified), `:wa` (every modified file; it
  says how many, and names the count of modified buffers that have no file
  name), `:wq`, `:x`, `:wqa` / `:xa`, `:e`, `:enew`, `:new`, `:vnew`,
  `:close`, `:only`.
- `:@:` repeats the last command line.

Not there: `|` between commands, `:g` without a command (print), the `c`
flag of `:s` inside `:g` or `:norm`, `:set` beyond `ro`, `:r file`, and
`:sort` by pattern or by hex / octal / float.

## Registers

The same registers work everywhere you type: buffers, the `:` and `/` lines,
and every picker field. `y` fills `"0`; a delete or change
of a line or more shifts `"1`–`"9`, a smaller one fills `"-`; `"a`–`"z` are
named (`"A` appends), `"_` discards, `". ": "/ "% "#` are the last insert, last
`:` line, last search, file name and alternate file name. `p`/`P` read them in
Normal mode, and
`Ctrl-R {register}` inserts one in Insert mode, on the `:` and `/` lines, and
in every picker field — Files, Search's Find and With, symbols, buffers.
`Ctrl-R "` is the last yank or delete. `y`, `d` and `c` in a field's Normal
mode write the registers as they do in a document.

In Visual mode `p` puts the register over the selection and the text it
replaced becomes the unnamed register, so the two are swapped; `P` does the
same put and leaves every register as it was, so it can be repeated on the
next selection.

A plain yank is also a copy: `y` (with no register) puts the text on the
system clipboard as well, so the terminal's own paste (Ctrl-Shift-V, or Ctrl-V
in Windows Terminal) and other applications get what you yanked. Deletes and
changes (`dd`, `x`, `cw`) and yanks into a named register do not touch the
clipboard, so they never overwrite something you copied elsewhere. `"+` (and
`"*`) is the clipboard by name: `"+y` copies to it, `"+p` /
`Ctrl-R +` read it. `p` on its own reads the unnamed register, not
the clipboard. A yank over 1 MB stays in strop and says so; `"+y` sends it
anyway.

## Windows

`Ctrl-W` is Vim's window prefix: `h j k l` move, `w` / `W` next and previous,
`p` the last used window, `s` / `v` split below and right, `n` a new empty
buffer, `c` close, `q` quit the window, `o` keep only this one, `=` equal
sizes. Holding Ctrl for the second key works too (`Ctrl-W Ctrl-V`). A key
`Ctrl-W` does not bind is reported — `ctrl-w x is not bound` — and does
nothing else. `Space w` remains, with `1`–`9` to focus a pane by number.

Splits nest, as in Vim. `:sp` or `Ctrl-W s` divides the pane you are in,
top and bottom; `:vs` or `Ctrl-W v` divides it left and right. The other
panes stay where they were. The new pane opens below or to the right and
takes the focus. Panes are numbered in reading order, top-left first, so a
split in the middle renumbers the panes after it. Closing a pane gives its
space to its neighbour, and the focus goes there. `h j k l` go to the pane
on that side, at the cursor's line or column, and stop at the edge. Sizes
are always shared equally by the number of panes across, so `=` has
nothing to do. Where the dividing lines meet the title lines they join
(`┬ ├ ┤ ┼ ┴`).

## Tab pages

A tab page is a second layout of panes over the same buffers, as in Vim.
It is not a list of open files: for those there is `Space b`, `:b` and
`:ls`. Buffers, registers, marks and the project are shared; each tab page
keeps its own panes, and each pane its cursor and jump list.

- `:tab split` (or `Ctrl-W T`, which moves the pane) shows one pane on its
  own. `:q` there closes the tab page and the split is back as it was.
- `:tabnew [file]` opens a new tab page after this one; `:tab new` is the
  same.
- `gt` and `gT` go to the next and previous tab page, `3gt` to tab page 3,
  `3gT` three back; `g Tab` returns to the one used before.
- `:tabclose [N]` closes a tab page (its buffers stay open), `:tabonly`
  every other one, `:tabmove [N]` moves this one after tab page N (`0`
  first, `+1` `-1` relative).

`:q`, `:close` and `Ctrl-W c` on a tab page's only pane close the tab page;
with one tab page they work as before. While there are two or more, the
top row is the tab line: each tab page's number, the name of the file its
current pane shows, `+2` for two more panes, and `●` if one of them shows
unsaved changes. Tab pages are not kept in the session.

## Code completion

In Insert mode strop suggests completions from the language server and
words from the current buffer. Words work without a language server. A word
already offered by the server appears only once. After a trigger such as `.`,
the menu follows the next letters without waiting for a second letter.
Each row shows the name, signature when available, and kind. Documentation
for the highlighted item appears below the list when there is room.

- `Ctrl-Space`: ask for both kinds; `Ctrl-X Ctrl-O`: the language server
  only.
- `Ctrl-Y` takes the suggested first item, or the one you chose. `Ctrl-N`
  and `Ctrl-P` move the choice without editing.
- `Tab` / `Shift-Tab` choose and cycle. Buffer words preview in the text.
  Language-server suggestions change the highlight and documentation, not
  the text. With the menu closed these keys indent and dedent.
- Enter accepts only after you have chosen a candidate; otherwise it starts
  a new line as usual.
- `Ctrl-E`: close the menu without changing the text. Escape closes it and
  leaves Insert mode.

When a candidate also adds an import, both edits are made together and one
`u` undoes both. If the text changed so that the server's edit no longer
fits, nothing is inserted. A candidate that needs a snippet format or a
server command strop does not support is marked as unsupported in the menu,
and accepting it inserts nothing. Completion does not open in a read-only
buffer, or in a `strop -` buffer that is still reading its input.

```toml
[completion]
auto_popup = true
```

With `auto_popup = false` the menu opens only when you ask (`Ctrl-Space`),
and then updates as you type.

## Syntax and display

Syntax highlighting covers 19 languages (including CMake, Markdown, TOML,
YAML, HTML and CSS), all built into the binary. Code blocks inside Markdown
are highlighted in their own language, for any of the 19. The same goes for
code examples in documentation comments: Rust doc comments, JS/TS/TSX,
C/C++ and Java doc blocks, Go block comments above a declaration, and
Python docstrings. A code block you forgot to close ends with its comment.
In Rust doc comments a block with no language is treated as Rust. HTML
highlights the JavaScript and CSS inside it.

Function and type definitions are bold. A call uses the same text colour
as its definition, without the bold. A type used in a signature keeps its
usual type colour.

Highlighting, indent guides and the search match count are worked out in
the background. They are never shown for an older version of the text.
Very long lines stay fast to scroll sideways and to type in. Tabs and wide
characters line up the same way for the cursor, block selection and
sideways scrolling. A file keeps its line endings (LF or CRLF) when you
edit it. At 48 columns the status line keeps the mode, the file name,
pending keys, `LSP!` and the position. The host and recording stay when
there is room. Messages still appear above it.

## Reading stdin

`strop -` edits standard input: `cmd | strop -` opens the output in a buffer
named `stdin`. The buffer streams — `tail -f app.log | strop -` keeps
appending while you read, the cursor on the last line follows new output,
and it stays read-only until the pipe closes. Then it is an ordinary scratch
buffer: edit it, `:w path` saves it. Keys come from the terminal, not stdin.

## Sessions

strop remembers each project. Start it again in the same directory with no
file argument (`strop`) and the files you had open are back, the current
one at its cursor and scroll position, with undo history and the jump
list. Undo history comes back only for a file that has not changed on disk
since. Splits, marks and registers are not kept. `strop FILE` opens just
that file. The session file is readable only by you, and file names that
are not valid UTF-8 survive.

`:qa` saves the session for the whole project before it closes anything.

Each pane has its own jump list of 100 entries; a split starts with a copy.
`Ctrl-O` and `Ctrl-I` go back and forward through it, and put the cursor,
the scroll position and any extra cursors back as they were. Jumping
somewhere new from the middle of the list does not throw away the newer
entries. The message above the modeline tells you where you landed and how
many places remain. `Space j` or `:jumps` opens the list, newest first.
`here` is your current place. `2 back` is where `2 Ctrl-O` would take you;
`2 ahead` means `2 Ctrl-I`. Enter opens the selected place. A closed file
is reopened if it is still available.

`Space u` opens the undo history as a readable tree: each row shows its
distance from the current state (`here`, `1 undo`, `2 undos`, `1 redo`,
`side branch`), how long ago the change was made when recorded, a short
summary of what changed (`+ "text"` / `- "text"`), and the line number.
Below the list (or beside it on wide windows) is a diff of what restoring
the selected row would change. `j` and `k` move through the history,
`Enter` restores that state of the text, and `q` closes.

Files on SSH hosts, terminals and buffers with no file are not reopened
from a saved session. Connect again and open them.

## Recovering unsaved work

While you edit, strop keeps a copy of the unsaved text of each modified
file (under `$XDG_STATE_HOME/strop`, normally `~/.local/state/strop`), so
a crash or a closed terminal does not lose it. Saving the file removes the
copy. Unsaved text over 16 MiB is not kept, and strop says so.

When you open a file that has such a copy, a card shows when it was saved.
It compares the draft with the file you just opened and shows how many
lines recovering it would add and remove. You can answer while it compares:

| Key | Does |
| --- | --- |
| `r` | put the unsaved text in the buffer; `:w` saves it, `u` returns to the file on disk |
| `o` | open the file read-only and keep the copy |
| `d` | delete the copy |
| `e` or `Esc` | edit the file as it is on disk and keep the copy |

`:recover` lists every copy strop holds, numbered, including those of
buffers that never had a file name. `:recover restore N` opens copy N in a
new buffer without touching the file; `:recover discard N` deletes it.
Unsaved text of files on SSH hosts is kept only after
`:recover consent remote`, for the current run; `:recover consent off`
stops it.
