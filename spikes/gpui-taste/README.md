# GPUI taste — #395, Windows only, never merge

A standalone Cargo root. No strop crate, bridge or live editor. `capture.py` generated the five embedded JSON cell grids with **strop 0.80.0 headless**. F1–F4 are 120×40 (Rust, files picker, vertical split, command line); F5 is the 432×120 stress fixture. Resize clips the fixed fixture to the current viewport. A real client would request a fresh grid for the new rows/columns. GPUI and `gpui_platform` are pinned to Zed `278361180c07efbbe137a99321888c3c5a014aa4`.

### Run in Windows PowerShell (not WSL Cargo)

On the measurement machine the source is already at `$HOME\src\gpui-taste`. On a fresh machine, copy `spikes/gpui-taste` from branch `spike/gpui-taste` to that directory. One way, with Git for Windows:

```powershell
git clone --depth 1 --single-branch -b spike/gpui-taste https://github.com/stropdev/strop "$HOME\src\strop-taste-branch"
Copy-Item -Recurse "$HOME\src\strop-taste-branch\spikes\gpui-taste" "$HOME\src\gpui-taste" # new destination
```

With x64 MSVC, the Windows SDK (including `fxc.exe`) and native Rust installed:

```powershell
Set-Location "$HOME\src\gpui-taste"
$env:Path = "$HOME\.cargo\bin;$env:Path"
cargo build --locked --release
.\target\release\gpui-taste.exe
```

- **F1–F5** switch fixtures, **F11** toggles fullscreen, **F6** samples full redraws. The canvas positions each glyph from rounded absolute cell coordinates; it does not advance the grid by the shaped glyph's width.
- Type **test text only**: the console logs key down/repeat/up, modifier state, committed and marked text, mouse and scroll. Try Shift alone, AltGr+4 on a UK layout and a dead key. With Microsoft Japanese or Korean IME active, compose, update, commit, then compose again and cancel; compare `marked`, `commit`, `unmark` with the on-screen candidate window. The fixture itself is intentionally read-only.
- **F7** runs a binary `wsl.exe -- cat` round trip on a worker. **F8 replaces the Windows clipboard** with a test string and reads it back. In Accessibility Insights **Live Inspect**, hover the grid: look for the **edit** named **Strop taste grid**. This does not expose the fixture's text as an accessible editor.

### Repeat the measurements

```powershell
# 4K fullscreen, actual current display scale; 61 complete repaints.
.\target\release\gpui-taste.exe --bench
# UK-layout message probe; selects/restores the stock UK layout on the spike thread.
.\target\release\gpui-taste.exe --probe-input --uk
# One 150% monitor: real current scale plus HWND-local DPI-change tests.
powershell -NoProfile -ExecutionPolicy Bypass -File .\matrix.ps1 -MonitorDpi 144
```

`matrix.ps1` writes window-only PNGs and timings to `captures/`. Non-monitor DPIs send `WM_DPICHANGED` and `WM_SIZE` to this window; they do **not** change desktop settings. For a physical monitor transition, use the interactive window, drag it between displays, toggle fullscreen and press F6 on each. `draw_present_us` uses GPUI's profiler clock from the start of drawing to the return of platform presentation; it does not measure scan-out. [Measured results, limits and raw samples](results/README.md).
