# SSH and remote editing

Edit files on another machine over SSH. strop uses the `ssh` already on
your machine. Nothing is installed on the host.

```sh
strop ssh://devbox/etc/
strop +120 ssh://user@devbox/var/log/app.log
strop "ssh://user@devbox:2222/~/project/src/lib.rs"
```

Remote locations are described in [cli.md](cli.md). `-R` opens
read-only, as for a local file.

## Connecting

Press **Space o** or run **`:remote`** to pick a host: the directories you
opened before, the hosts you are connected to, and the literal hosts in your
SSH config and `known_hosts` (pattern entries such as `Host *`, wildcards,
negations and `Match` blocks are skipped; rejected entries are listed in
`:explain`). Type a `host`, `user@host:port` or complete `ssh://` address
directly into the list to connect to it on Enter, or select **Add a host…**.
Opening the list does not log in; Enter connects. A new host starts at `/`.
strop remembers, on this machine only, the directory you last opened on each
host (in `remote-destinations.json` under `$XDG_STATE_HOME/strop`, normally
`~/.local/state/strop`).

```vim
:e ssh://devbox/
:filter app
:remote connect ssh://devbox
:remote list
:remote disconnect ssh://devbox
:remote clear
```

- `:e ssh://HOST/DIR/` opens a folder; `:filter TEXT` narrows it.
- `:remote home` lists your home directory on the current host;
  `:remote root` goes to `/`.
- `:remote connect` logs in and keeps the connection; `:remote disconnect`
  closes it (the current host when no address is given); `:remote clear`
  closes every connection. The remembered directories stay.
- `:remote list` shows the open connections.

**Once connected, you can edit.** There is no second confirmation before
you save files, search, use Git or open a terminal on the host.

Host aliases, keys, the agent and `ProxyJump` come from your
`~/.ssh/config`. strop cannot ask you for a password or a passphrase, and
cannot ask you to accept a new host key. Log in once with plain `ssh host`
to accept the key, and use a key or an agent. If login fails, strop shows
ssh's own error and a hint.

strop logs in once per host and reuses that connection for every read,
save, search and terminal, so you are not asked to log in again. The
connection closes when strop exits. After a crash it closes by itself after
ten idle minutes. (It is an OpenSSH `ControlMaster`; its socket is in a
private directory under `$XDG_RUNTIME_DIR`.)

A folder on a host is the same buffer of names as one on your machine (see
[filesystem.md](filesystem.md)): size and age beside each name, blank for
something the host did not report. Hidden files are shown, and
`.gitignore` is not applied. Enter opens an entry; `-` goes up and puts
the cursor back on the folder you came from. Tab
completes host names and paths without logging in; paths on a host complete
only once you are connected or have listed that directory before. In an
`ssh://` address write a space as `%20`, `#` as `%23`, `?` as `%3F` and `%`
as `%25`. A file is read whole and can be up to 256 MiB of UTF-8 text.

## Saving

**`:w`** uploads the buffer to a temporary name beside the file, gives it
the file's permissions and renames it over the original, so nobody ever
reads a half-written file. A symlink is saved through to the file it points
at.

- If the file on the host changed since it was read (its size or
  modification time is different), `:w` is refused and your edits stay:
  **`:e!`** reloads the host's version, **`:w!`** replaces it anyway.
- **`:w PATH`** or **`:w ssh://…`** writes a copy (a relative path is
  beside the file) and never replaces an existing file; `:w! PATH` does.
- You can keep typing while a save is on its way. If you edit during the
  save, the buffer stays marked as modified.

What strop cannot protect against: if another program writes the file in
the instant between strop's last check and its save, the later write wins,
as in Vim. SFTP reports modification times in whole seconds, so a rewrite
of the same size within the same second as your read goes unnoticed. When
you replace a file that belongs to another user, the new file belongs to
you.

## File management

Edit a folder's names and `:w` on the host as on your machine: the list of
changes first, then `y` to make them. See
[filesystem.md](filesystem.md#ssh-hosts). On a host there is no Trash (a
delete is for good), an existing file is never overwritten, a folder is
not copied, and if a later change fails the earlier ones stay made.

## Search, Git, language servers, terminal

They run **on the host**:

- **`Space /`** searches the project on the host, using the host's `rg`.
  Replace across files does not work on a host yet.
- **Git**: the change marks in the gutter, the log (`Space g l`), blame and
  diffs use the host's `git`. Status, commit and the branch picker work
  only on your own machine for now ([git.md](git.md)).
- A language server starts on the host when it is installed there. Its
  settings come from your local `languages.toml` and from the project's
  `.strop/languages.toml` on the host.
- **`:terminal`** and **Space t** in a remote file or directory open your
  login shell on the host. Ctrl-C and the window size work, and keys typed
  before the shell answers are kept. `:terminal-local` opens a shell on
  your own machine instead. To work inside a container, open a terminal
  and run `docker exec -it <container> sh`.

`rg`, `git` and the language server must be installed on the host. Each
command runs through your login shell there, so a slow shell startup file
slows every search and Git query. csh-family login shells are not
supported for commands with special characters.

## Host-side mode (`--on-host`)

Pass **`--on-host`** to run `strop` itself on the remote host over your
system `ssh` and paint its binary styled-span frames locally:

```sh
strop --on-host ssh://devbox/~/project/src/lib.rs
strop --on-host +42 ssh://user@devbox:2222/srv/app/
```

The editor, file picker, project search, Git status and language servers
all run directly where the code lives; only keystrokes and compact binary
frames cross the SSH channel.

- **Missing `strop` on the host.** Before touching your terminal state,
  strop checks the host platform (`uname -sm`). Hosts other than `Linux
  x86_64` are refused immediately (use `strop ssh://…` without `--on-host`
  for agentless SFTP mode). On `Linux x86_64`, strop prints the exact
  version-pinned `install.sh` command for `~/.local/bin` and asks
  `Install strop VERSION on HOST? [y/N]`, installing only on `y`.
- **Version mismatch or SSH error.** A bridge protocol mismatch prints both
  version ranges, which side is older, and `strop update`. Authentication
  and host-key failures print `ssh`'s own message without entering raw mode.
- **Connection drop.** Dropping the SSH connection ends the remote editor
  just like closing `--ui-stdio`: accepted saves finish and unsaved buffers
  are recovered by draft recovery on the next start.
