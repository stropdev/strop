# Windows run — 2026-12-08

Windows 11 Pro 26300, 3840×2160, one active display at 150% (Windows reports Radeon PRO W7700 on that output). Native `x86_64-pc-windows-msvc`, Rust 1.100.1, VS 2026, Windows SDK 10.0.26100. No network or editor process in the paint benchmark.

| GPUI scale | How selected | Full visible grid: draw through Present, p50 / p95 | Canvas alone, p50 / p95 |
|---|---|---:|---:|
| 100% | HWND message | 2.77 / 3.22 ms | 1.98 / 2.40 ms |
| 125% | HWND message | 2.17 / 2.67 ms | 1.56 / 2.03 ms |
| 150% | actual monitor | 1.87 / 2.25 ms | 1.31 / 1.46 ms |
| 175% | HWND message | 1.64 / 2.03 ms | 1.09 / 1.30 ms |
| 200% | HWND message | 1.42 / 1.66 ms | 0.94 / 1.07 ms |

[Samples](frames.csv): 61 per scale, discard the first; p95 is nearest-rank over 60. All samples were 3840×2160 and reported the requested `Window::scale_factor()`. The same Rust fixture fills the viewport; higher DPI fits fewer cells. Each sample invalidated the view and checked that it re-entered the grid paint callback. **Not** time to photons, key latency, a bridge benchmark, a worst-case screen full of nonblank glyphs, or a physical cross-monitor test.

**Time to first frame:** **92.9 ms** in the native-150% run. From entry to `main` (before fixture decode) to GPUI's first `PresentTiming.present_end`; excludes executable loading and does not require the fullscreen transition to have finished. The five launches, *all starting on the same native display before DPI injection*, took 105.566, 91.277, 92.931, 96.985 and 98.838 ms. Clean release build in a new target dir with cached downloads: **80.904 s**. EXE **12,840,960 bytes**. After repainting stopped: **109.375 ms process CPU / 8.007 s wall** (~1.37% of one logical core), one sample, not a budget. [PE direct imports](imports.txt) include D3D11, DirectWrite, UIAutomationCore and VCRUNTIME140; not a standalone-DLL deployment test. [Cargo-reported licences](licenses.txt): 265 distinct native target/build dependency package versions, not a redistribution audit.

### Native pixels (view at 1:1)

| 125% | 150% | 175% |
|---|---|---|
| [crop](crop-120.png) · [full](dpi-120.png) | [crop](crop-144.png) · [full](dpi-144.png) | [crop](crop-168.png) · [full](dpi-168.png) |

The ASCII baselines and cursor stay aligned; the thin 125% italic strokes are lighter, but do not look like a scaled bitmap. `星図` are distinct glyphs, the coloured crab is present, and neither displaces the following punctuation. The darker trailing half of the wide glyphs on the highlighted line is **in the strop fixture**: the following blank cell has a different background. Paint backgrounds before foreground glyphs; don't “correct” source cell colours in the Windows client. Scene switching and native resize (1650×1200 → 978×644 client pixels) also ran. Only the fixed fixtures clip; #380 should send new geometry to the server.

### S1/S2

- **Keys vs text:** [controlled Win32 message trace](scripted-input.txt), real GPUI dispatch, not a physical keyboard. Shift alone → `ModifiersChanged`, no Shift keystroke. `A` key down, held repeat and up are distinct; each printable down produced exactly one `commit "a"`. On UK HKL `08090809`, right-Alt state is exposed as Ctrl+Alt; `4` had `key_char="€"`, `prefer_character_input=true`, then exactly one `commit "€"`. Same chord on the US mapping with UK language did **not** commit a euro. Don't insert from both paths and don't capture AltGr as an accelerator.
- **IME:** a targeted, zero-`lParam` `WM_IME_COMPOSITION` reached the input handler as `commit ""`. This was **not** an active composition. Windows TSF reported the Microsoft Japanese and Korean profiles registered but **not enabled** for this user. No profile was enabled in the user's settings. A real IME preedit/update/commit/cancel, candidate placement, dead keys and physical AltGr remain hands-on checks. The spike logs those callbacks; S1 is **not yet an end-to-end input-parity pass**.
- **WSL child:** non-UTF-8 bytes including NUL round-tripped exactly through `wsl.exe -- cat` on a worker while input events were delivered. This is not a throughput measurement.
- **Accessibility:** **yes** for the bridge. Microsoft Accessibility Insights for Windows **1.1.2924.1**, Live Inspect, showed `region 'GPUI taste - strop'` → `edit 'Strop taste grid'` and `Name: Strop taste grid`. An independent UIA descendant lookup returned name `Strop taste grid`, type `edit`, framework `AccessKit`, keyboard-focusable `true`. This does **not** demonstrate accessible document text/selection, announcements or Narrator usability.
- **Scope:** no clipboard or physical touchpad test is claimed; interactive probes are provided. No Linux/WSLg renderer measurement in this native run. WSLg display sockets are present, but the host has no pkg-config entries for wayland-client, xkbcommon, fontconfig or Vulkan. That is not a Vulkan renderer failure.

**Implication for #380:** retain the native GPUI grid and off-thread pipes. Snap cell edges from absolute coordinates, invalidate geometry and glyph caches on DPI change, and route committed text separately from key commands. Don't promise lossless sided modifiers from the public key event. Require real IME and accessible text/selection journeys before declaring parity, not a new Windows UIA bridge or a toolkit switch. No product code or #380 work is on this branch.
