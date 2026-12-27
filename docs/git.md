# Git

Everything git is under `Space g`. Each git view is an ordinary read-only
buffer: motions, `/`, yank and counts work, `q` closes it.

| key | does |
|---|---|
| `Space g g` | status: the changed files |
| `Space g c` | commit |
| `Space g b` | branches: switch or create |
| `Space g l` | log |
| `Space g h` | history of this file (in visual mode: of the selected lines) |
| `Space g B` | blame: who last changed each line, in the gutter; again to hide it |
| `Space g s` `Space g u` `Space g X` | stage, unstage, discard the hunk under the cursor |
| `Space g p` | preview the hunk under the cursor |
| `]c` `[c` | next / previous hunk |

The same letters mean the same thing everywhere: `s` stages, `u` unstages,
`X` discards.

## Status — `Space g g`

```text
  Head: main
  Upstream: origin/main, ahead 1

─ Staged ──────────────────────────────────────────────────────────────────── 1
  A docs/notes.md                                                          +12 -0

─ Unstaged ────────────────────────────────────────────────────────────────── 2
▌ M src/lib.rs                                                              +1 -0
│ @@ -1,3 +1,4 @@
│  fn a() {}
│ +fn b() {}
│  fn c() {}
  M src/main.rs                                                             +3 -1

─ Untracked ───────────────────────────────────────────────────────────────── 1
  ? scratch.txt
```

Each section starts with a rule that names it and counts its files; each
file row ends in its own `+N -M` (or `binary`). Press `=` to expand a file.
The file stays highlighted while you move through its patch. The gutter
shows old and new line numbers beside the changes, leaving the code on
plain paper. In a narrow pane the numbers disappear but the signs stay.
The buffer holds the words — a
section's row holds `Staged`, a diff row its `+` or `-` and the line — so a
yank of a hunk is still a patch.

The keys act on the row under the cursor. On a file row that is the file; on
a diff row it is that hunk; on a section heading it is every file in the
section.
Tabs and newlines in filenames appear as `\t` and `\n`, and a literal
backslash appears as `\\`. These spellings are for display only: opening
the file or staging a hunk always uses the original name.

| key | does |
|---|---|
| `enter` | open the file — at the line, from a diff row |
| `s` | stage (in Visual mode, stage the selected file rows) |
| `S` | stage all files |
| `u` | unstage |
| `-` | toggle: stage what is unstaged, unstage what is staged |
| `=` | show or hide the file's diff under its row |
| `]c` `[c` | next / previous hunk (next / previous file while no diff is shown) |
| `X` | discard, after `y` confirms; any other key cancels |
| `cc` | commit |
| `ca` | amend the last commit |
| `q` | close |

- **Discard** restores an unstaged file from the index, deletes an untracked
  file or directory, or reverts one unstaged hunk in the working file. It
  refuses on a staged or conflicted row — unstage first — so one key never
  throws away two layers of work. A buffer open on a discarded file reloads.
- **Conflicts** get their own section at the top. During a merge, rebase,
  cherry-pick or revert, the status head names the in-progress operation and
  how many conflicted files remain. Opening an unmerged file tints the two
  sides, labels the opening and closing markers (`ours`, `theirs` and any
  diff3 `base`), and includes each conflict's opening marker in the `]c` /
  `[c` walk alongside hunks. On any line of a complete block, `Space a`
  offers **Keep ours**, **Keep theirs** and **Keep both** (under
  `conflict N of M`): applying one removes the markers in a single edit
  that `u` reverses without writing or staging the file. Save your
  resolution, then press `s` on the file row to stage it. If the file still
  has a complete conflict block, status shows the count and `s` tells you
  the first line instead of staging. To stage the markers deliberately,
  press `s` again immediately on that same file row. Any other key cancels
  the override.
- When you stage a section, a Visual selection (`V`, motions, `s`) or all
  files (`S`), status skips marked files and names the first one. Neither
  a batch nor `-` can override the warning. Only files Git lists as unmerged
  are checked; binary files and deletions have no markers to check. `cc`
  and `Space g c` refuse until you stage every resolution and **Conflicts**
  is empty.
- The list keeps itself up to date: it refreshes after every stage,
  unstage, discard and commit, when files change on disk, when the terminal
  window regains focus, and when you press `Space g g` again. The cursor stays on
  the same file or hunk.
- Renames show as a deleted file and an added file.
- The [lock files](filesystem.md#saves-in-progress-and-unconfirmed-changes)
  strop keeps beside a file while it writes it are never listed.

## Commit — `Space g c`, or `cc` in the status buffer

The message is edited in `.git/COMMIT_EDITMSG`, an ordinary file buffer. It
opens with an empty first line for the message and `#` lines that list what
the commit will hold; `#` lines are left out of the message, and are drawn
as comments. The first line, the subject, is bold; past column 72 it turns
the warning colour, and so does a second line that is not empty — the two
mistakes `git log` shows worst.

- `:wq` commits. So does `:w` followed by `:q`.
- `:q!` without writing aborts.
- `ca` (or amending from the status buffer) starts from the last commit's
  message and needs nothing staged.

The commit is made by `git commit` itself, so your hooks, signing and
`user.*` configuration all apply. A hook that fails stops the commit and its
output is shown; an empty message is refused by git. A signing setup that
needs to ask for a passphrase in the terminal can not do so here — use an
agent, or commit from a shell (`Space t`).

Everything else strop asks git — blame, log, a commit's files, status —
is a read, and a repository's own config cannot make it run a program:
strop turns off its hooks, `core.fsmonitor`, diff `textconv` drivers,
external diff programs, signature checks and the pager for those runs. A
commit and a branch switch keep your hooks.

With nothing staged, `Space g c` says so and opens nothing.

## Branches — `Space g b`

A picker of local branches (the current one first) and then remote branches.

- `enter` switches. A remote branch such as `origin/topic` switches to
  `topic`, creating it to track the remote if it does not exist.
- The last row, **new branch from the typed name**, creates a branch named by
  what you typed in the filter and switches to it.

Git decides whether the switch is allowed. If your changes would be
overwritten it refuses and its message is shown; nothing is changed. After a
switch, unmodified buffers show the new branch's files; buffers with unsaved
changes are kept and marked as changed on disk.

## Hunks in a file

The gutter marks the lines that differ from what is staged. `]c` / `[c` move between
hunks, `Space g p` opens a preview card under the cursor line (for the unstaged hunk
there, or the staged hunk when the line has only staged changes), `Space g s` stages
a hunk, `Space g u` unstages the staged hunk under the cursor, and `Space g X` discards
an unstaged hunk in the buffer (an ordinary edit: the notice `hunk discarded` reminds
you that `u` brings it back). In the preview card, `Esc` (or `q`, or moving the cursor)
closes it, `Enter` opens the full read-only `git hunk` buffer, and `Space g s`,
`Space g X` or `Space g u` acts on the exact hunk the card shows. Staging reads the
file on disk, so save first. Opening a local file through a directory symlink uses the
same index entry as opening it through its physical directory. Git still treats a
symlink in the final filename as its own entry.

## Log, history, blame

- `Space g l` is the commit graph: one row per commit, in columns — the
  graph, the sha in grey, the branch and tag names in parentheses (the
  branch you are on in the accent), the subject, and at the right edge
  the author and the age (`2d`, `5m`, `6mo`). The shas and subjects line
  up; under 60 columns the author leaves, and a subject that does not fit
  ends in `…`. The buffer holds `graph sha  (refs) subject`, so a yanked
  row is the commit's sha and subject; the author and age are drawn.

  ```text
  ▌ *   0d21f9e  (HEAD -> main) notes: revision 5        Ada Example   2d
    *   0d964a0  Merge branch 'feature/surfaces'         Ada Example   3d
    |\
    | * e8c1034  (feature/surfaces) layout: one token    Ada Example   4d
    * | c756836  notes: main moved on                    Ada Example   3d
    |/
  ```
- `enter` on a commit opens it: a rule naming the commit with its author
  and age, the subject in bold and the rest of the message, then the
  files under a rule that counts them and their lines. Each file row has
  git's status letter, `R old → new` for a rename, and `+N -M` — or
  `binary` — beside its name. The view opens on the first file; `enter`
  on a file shows its diff; `q` goes back to the list.

  ```text
  ─ commit 19b4e9aec5 ──────────────────── Ada Example · 3 days ago
    rename the doc, change the logo

  ─ Files ────────────────────────────────────── 3 files  +2 -0
  ▌ R docs/old-name.md → docs/new-name.md                +0 -0
    M logo.bin                                          binary
    M src/lib.rs                                         +2 -0
  ```
- A diff starts with a rule naming the file and its `+N -M`; each `@@`
  row is a band, with `⋮` where the line numbers jump. A binary file says
  `binary` on its rule; any other file with no line changes (a mode
  change, a pure rename) says `no line changes`.
- `Space g h` is the log of the current file, named for it
  (`git log · src/lib.rs`); from a visual selection, the history of those
  lines.
- `Space g B` shows who last changed each line, in the gutter; press it
  again to hide it. `enter` on a committed line opens the log at its commit.
  On a line changed on disk but not yet committed, `enter` stays in the file
  and reports `uncommitted line`. This applies to both the gutter and the
  blame card. Blame reads the file on disk, so save unsaved changes first.
  Editing hides an existing gutter; `enter` will not show a card for its
  stale line. In a read-only buffer
  (a file opened with `-R`, a git view) there is no
  gutter; a card shows the blame for the current line instead.

### Large repositories

On a very large repository (150,000 commits) git's `log --graph` reads every
commit before it shows the first row. strop does not keep a cache of its
own for this; run `git commit-graph write --reachable --changed-paths` in
the repository, or `git gc`, and git speeds up the log and a file's
history by itself.

## SSH projects

On an SSH host ([remote.md](remote.md)) the gutter marks, log, blame,
history and diffs work. Status, commit and the branch picker do not work
there yet; they say so and do nothing. Staging and discarding hunks do not
work there either.
