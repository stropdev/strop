strop-gui @VERSION@: the Windows window for strop

strop-gui.exe is a native Windows program that runs strop inside WSL and
paints its screen in a window of its own. It is unsigned: Windows SmartScreen
will warn the first time you run it, and the checksum next to the download
tells you the file is the one that was published.

To use it:

  1. Install strop inside WSL (once), from a WSL shell:
       curl -fsSL https://raw.githubusercontent.com/stropdev/strop/main/install.sh | sh
  2. Unzip this archive anywhere and run strop-gui.exe.

To update, replace strop-gui.exe with the new one. To remove it, delete the
folder; your files stay where they are (they live in WSL, not here).

Everything else (settings in %APPDATA%\strop\gui.toml, keys, the clipboard,
crash logs, version messages) is in docs/gui.md:
  https://github.com/stropdev/strop/blob/v@VERSION@/docs/gui.md

THIRD-PARTY-LICENSES.txt lists the licences of GPUI and every other library
inside strop-gui.exe. strop itself is MIT: see LICENSE.
