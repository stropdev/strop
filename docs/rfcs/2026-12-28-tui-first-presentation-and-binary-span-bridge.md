---
rfc: 2026-12-28-tui-first-presentation-and-binary-span-bridge
title: Commit to TUI-first Rust presentation, retire strop-gui, and upgrade strop-bridge to binary styled-span protocol 3
status: accepted
implementation: not-started
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1167
milestone: 'Carbon 3: TUI-first binary styled-span bridge, remote TUI & strop ctl'
supersedes: [2026-12-08-native-painted-window]
superseded_by: []
blocked_on: []
---

# RFC: Commit to TUI-first Rust presentation, retire `strop-gui`, and upgrade `strop-bridge` to binary styled-span protocol 3

## Problem and observable outcome

Tracking issue: [#1167](https://github.com/stropdev/strop/issues/1167). Delivery tickets: [#1171](https://github.com/stropdev/strop/issues/1171) (Carbon 1 retirement of `strop-gui`) and [#1178](https://github.com/stropdev/strop/issues/1178), [#1097](https://github.com/stropdev/strop/issues/1097), [#1098](https://github.com/stropdev/strop/issues/1098), [#1099](https://github.com/stropdev/strop/issues/1099), [#1148](https://github.com/stropdev/strop/issues/1148), [#1095](https://github.com/stropdev/strop/issues/1095), [#1100](https://github.com/stropdev/strop/issues/1100), [#999](https://github.com/stropdev/strop/issues/999), [#1101](https://github.com/stropdev/strop/issues/1101) (Carbon 3). Supersedes [Paint the WSL editor in a native Windows window](2026-12-08-native-painted-window.md) ([#380](https://github.com/stropdev/strop/issues/380)) and amends [Drive one editor with a painted-grid stdio bridge](2026-12-08-painted-grid-bridge.md) ([#403](https://github.com/stropdev/strop/issues/403)).

**What exists today.**

1. **`strop-gui` is a cell-grid wrapper duplicating what modern terminal emulators already do better.** `crates/strop-gui` (7,395 lines in a separate Windows-only Cargo workspace pinned to a second Rust toolchain `1.100.1` and an unpublished GPUI commit) renders a monospace character grid over `wsl.exe strop --ui-stdio`. It gives up proportional typography, smooth pixel scrolling, and native accessibility while requiring Windows-only hosted CI (`windows-gui`), a second release workflow (`gui-release.yml`), and a manual Windows 11 release gate (`AGENTS.md` Gate 2) — even though running `strop` natively in Windows Terminal, WezTerm, Ghostty, Kitty, or Alacritty paints the exact same grid with mature GPU font shaping, IME, ligatures, and zero maintenance tax.
2. **The bridge wire format (`PROTOCOL = 2`) is verbose `serde_json` over cell runs.** Every frame serializes `Vec<(u16, Vec<Run>)>` as JSON arrays of 7-element tuples (`[cells, "symbol", fg, bg, underline, modifiers, skip]`), inflating full-screen frames to 45–95 KiB and allocating thousands of `String`s per frame. And because `strop-gui` was never published (`#382` remained unshipped), **zero deployed clients exist that require Protocol 2 compatibility**.
3. **The pure-Rust TUI cannot yet attach to `strop-bridge`.** `strop FILE` drives `strop_server::Session` in-process, while `strop session attach` in a terminal dumps raw bridge bytes ([#1095](https://github.com/stropdev/strop/issues/1095)), leaving detached sessions (`strop session serve`) and host-side `ssh://` ([#1101](https://github.com/stropdev/strop/issues/1101)) unreachable from the terminal.

**Observable outcome.**

- **100% pure-Rust, TUI-first presentation.** `crates/strop-gui`, `windows-gui` CI, `gui-release.yml`, and `release-local.sh gui` are retired in Carbon 1 ([#1171](https://github.com/stropdev/strop/issues/1171)). The single static `x86_64-unknown-linux-musl` binary built locally via BuildKit is the entire product.
- **The `engine -> server -> presentation` split is preserved intact with zero shims.** One pure-Rust TUI presenter in `crates/strop` renders `StyledFrame`s from two clean drivers:
  - **Local direct driver (`strop [FILE]`):** calls `strop_server::Session` directly in-process (zero IPC serialization on local keystrokes).
  - **Bridge TUI client (`strop session attach` and `strop ssh://`):** connects the exact same TUI terminal input decoder and ANSI/crossterm diff presenter to `strop-bridge` over a Unix domain socket or `ssh host strop --ui-stdio`.
- **`strop-bridge` Protocol 3 (Compact Binary Styled-Span Wire Protocol):** replaces JSON `Run` arrays with a pure-Rust, zero-`unsafe`, length-prefixed little-endian binary codec using a per-frame deduplicated `StyleEntry` table and row-diffed UTF-8 `StyledSpan`s + blank-RLE runs (~10× smaller frames, zero per-cell `String` allocations), paired with byte-budgeted windowed flow control (`FRAME_CAP = 8`, `BYTE_BUDGET = 32 KiB`).
- **`strop-remote` coexistence:** `strop-remote` stays intact behind `RemotePort` ([RFC: Workspace consolidation](2026-12-28-workspace-consolidation-and-reducer-architecture.md)). When `strop ssh://host/path` connects to a host with a compatible `strop` binary, it runs over `strop-bridge` Protocol 3; when `strop` is absent on the remote host (e.g., ARM64, macOS/BSD, restricted servers), it falls back cleanly to `strop-remote` (agentless SSH + SFTP) instead of failing.

**Non-goals.** Multi-client simultaneous cursor/view sharing ([#1103](https://github.com/stropdev/strop/issues/1103)); client-side speculative key echo ([#379](https://github.com/stropdev/strop/issues/379)); Windows or macOS release artifacts; backward-compatibility shims for unshipped Protocol 2 JSON frames.

## Proof and test obligations

`strop-bridge`'s handshake symmetry, windowed frame/ack state machine (`Frames` and `Mirror`), and binary decoder bounds are verified across Lean, TLA+, Kani, mutation testing, and frontend conformance:

| ID | Invariant | Held by |
|---|---|---|
| `TUI-1` | `crates/strop` depends only on `strop-server` and `strop-bridge` among workspace crates; local `strop FILE` and remote/attached `strop session attach` paint identical terminal cells, cursor styles, titles, and OSC-52/host clipboards for every conformance scenario | `gate`: `gate-levels.py`; `test`: 4-driver `crates/strop/tests/conformance/` (`headless`, `ui-stdio`, `local-pty`, `attached-pty`, [#1100](https://github.com/stropdev/strop/issues/1100)) |
| `BRIDGE3-1` | Every Protocol 3 binary frame prefix `len > MAX_PAYLOAD` (8 MiB) or truncated buffer or out-of-bounds `style_idx` / UTF-8 span or cell-width mismatch (`sum(cell_width) != cols`) is rejected with a typed `CodecError` without panicking or reading past slice bounds | `test`: `strop-bridge` property + mutation gate (`ratchet`, [#1175](https://github.com/stropdev/strop/issues/1175)) + Kani harness ([#1029](https://github.com/stropdev/strop/issues/1029)) |
| `BRIDGE3-2` | `negotiate(a, b) == negotiate(b, a)` selects `min(a.protocol, b.protocol)` iff within `[max(a.lowest, b.lowest), ..]` and intersects capabilities | `lean`: `negotiate` symmetry ([#514](https://github.com/stropdev/strop/issues/514)); `tla`: `Bridge.tla:NegotiationAgrees` |
| `BRIDGE3-3` | A frame is sent only when `in_flight == 0` or (`in_flight < FRAME_CAP` and `in_flight_bytes < BYTE_BUDGET`); each sent frame is diffed against the grid of the *last frame sent*, so after applying frame `k` in stream order, `Mirror.grid == server_sent_grid[k]` | `lean`: `Frames` + `Mirror` inductive invariant ([#514](https://github.com/stropdev/strop/issues/514)); `tla`: `Bridge.tla:ClientGridMatches` + trace validation ([#1099](https://github.com/stropdev/strop/issues/1099)) |
| `BRIDGE3-4` | Both client and server read on dedicated reader threads that never block on an outbound write; `--bridge-log=FILE` logs message metadata lines (never user text) validated against `models/Bridge.tla` and `models/Detach.tla` | `tla` + `test`: `models/trace-check.sh` and [#999](https://github.com/stropdev/strop/issues/999) |
| `REMOTE-1` | `strop ssh://host/path` uses `ssh host strop --ui-stdio` when Protocol-3-compatible `strop` is available on `host`, and falls back to `strop-remote` (or obeys `--remote-mode=bridge|sftp`) without data loss when `strop` is absent | `test`: `ssh-pythonfree` real-`sshd` journey with and without remote `strop` on `$PATH` ([#1101](https://github.com/stropdev/strop/issues/1101)) |

## Decision and alternatives

### D1. Unified pure-Rust TUI architecture (local in-process + remote/attached bridge client)

```
  Local (`strop file.rs`)                 Attached / SSH (`strop session attach` | `strop ssh://`)
 ┌──────────────────────────────┐        ┌──────────────────────────┐      pipe / sock / ssh
 │  crates/strop (TUI)          │        │  crates/strop (TUI)      │     ═══════════════════►
 │  ├─ terminal::decode (kitty) │        │  ├─ terminal::decode     │      strop-bridge v3
 │  ├─ tui::present(&StyledGrid)│        │  ├─ Mirror -> StyledGrid │     ◄═══════════════════
 │  └─ LocalDriver(Session)     │        │  └─ tui::present(...)    │      strop-server
 │       └─ strop-server        │        └──────────────────────────┘       ├─ strop-view
 │            ├─ strop-view     │                                           ├─ strop-engine
 │            ├─ strop-engine   │                                           └─ strop-host
 │            └─ strop-host     │
 └──────────────────────────────┘
```

1. **`strop-view` outputs `StyledGrid` (rows of contiguous `StyledSpan`s), not `ratatui::Buffer` cell-by-cell strings.** Every row in `StyledGrid` is already segmented into contiguous UTF-8 text spans sharing one `(fg, bg, underline_color, modifiers)` style plus blank runs.
2. **One TUI terminal presenter (`crates/strop/src/tui/present.rs`):** diffs the previous `StyledGrid` against the next `StyledGrid`, adapts colors according to the terminal's detected color depth (`TrueColor`, `Ansi256`, `Ansi16`), emits minimal synchronized-update (`CSI ? 2026 h ... CSI ? 2026 l`) cursor moves, SGR transitions, cursor-shape escapes, OSC-0/2 title updates, mouse-capture toggles, and OSC-52 clipboard writes.
3. **Zero shims:** `LocalDriver` gets `&StyledGrid` directly from `Session::frame()`, while `BridgeTuiDriver` reconstructs `&StyledGrid` from `strop_bridge::frames::Mirror` over Protocol 3 binary frames. Both feed the exact same `tui::present` function and read keys through the exact same `terminal::decode` state machine.

### D2. `strop-bridge` Protocol 3: Binary Styled-Span Wire Schema

`strop-bridge` (`PROTOCOL = 3`, `LOWEST = 3`) removes `serde_json` from data-plane frame encoding. All integers are little-endian; variable-length byte slices are prefixed by `u16` or `u32` byte lengths; booleans and enums use explicit `u8` discriminants; `#![forbid(unsafe_code)]` holds throughout `strop-bridge`.

**1. Outer Message Envelope (5-byte header):**

```
┌────────────────────────┬──────────────┬─────────────────────────────┐
│ payload_len: u32_le    │ msg_tag: u8  │ payload: [u8; payload_len]  │
└────────────────────────┴──────────────┴─────────────────────────────┘
  checked <= 8_388_608 (8 MiB) before allocation; payload_len includes msg_tag
```

| `msg_tag` | Direction | Variant & Payload Layout |
|---|---|---|
| `0x01` | Both | `Hello { protocol: u32, lowest: u32, cap_bits: u64, color_depth: u8, version_str: str16 }` |
| `0x02` | Both | `Bye { kind: u8 /* 1=Quit, 2=Detached, 3=Mismatch, 4=Failed */, detail: str16 }` |
| `0x10` | Client → Server | `Input` (tagged binary `KeyEvent`, `MouseEvent`, or `Paste(bytes32)`) |
| `0x11` | Client → Server | `Resize { cols: u16, rows: u16 }` (`1 <= cols * rows <= 131_072`) |
| `0x12` | Client → Server | `Focus(u8 /* 0 or 1 */)` |
| `0x13` | Client → Server | `FrameAck { seq: u64 }` (cumulative up to `seq`) |
| `0x14` | Client → Server | `Detach` (valid iff `CAP_DETACH` negotiated) |
| `0x15` | Client → Server | `Close` (requests `:qa`; session stays attached if refused) |
| `0x16` | Client → Server | `Open { placement: u8, line: u32, col: u32, path: str16 }` (iff `CAP_OPEN`) |
| `0x17`..`0x1A` | Client → Server | `ClipboardReply`, `ClipboardReplyBegin`, `ClipboardReplyChunk`, `SetClipboardCancel` |
| `0x20` | Server → Client | `Frame` (row-diffed binary styled-span frame; schema below) |
| `0x21`..`0x25` | Server → Client | `SetClipboard`, `ClipboardRead`, `SetClipboardBegin`, `SetClipboardChunk`, `ClipboardReadCancel` |

**Capability bitmask (`cap_bits: u64` in `Hello`, intersected via `local.cap_bits & peer.cap_bits`):**
- `1 << 0` `CAP_TITLE` — window/terminal title + dirty bit in `Facts`
- `1 << 1` `CAP_THEME` — base/text/accent/cursor 24-bit theme colours in `Facts`
- `1 << 2` `CAP_MOUSE_CAPTURE` — dynamic mouse-capture toggle in `Facts`
- `1 << 3` `CAP_DETACH` — `Detach` message and `:detach` ex command (`session serve` only)
- `1 << 4` `CAP_OPEN` — `Open` file/line/col request
- `1 << 5` `CAP_CLIPBOARD_CHUNKS` — 1 MiB chunked transfers up to 64 MiB
- `1 << 6` `CAP_OSC52_CLIPBOARD` — TUI client supports clipboard writes (OSC-52 or local clipboard provider) and optional clipboard read replies ([#1148](https://github.com/stropdev/strop/issues/1148))

**2. `Server::Frame` (`0x20`) Binary Styled-Span Payload:**

```
FrameHeader (36 bytes fixed):
  seq: u64_le                 // monotonic 1, 2, 3, ...
  cols: u16_le
  rows: u16_le
  flags: u16_le               // bit0=FULL_FRAME, bit1=CURSOR_VISIBLE, bit2=TEXT_INPUT, bit3=HAS_FACTS
  cursor_col: u16_le
  cursor_row: u16_le
  cursor_style: u8            // 0=Block, 1=Bar, 2=Underline, ...
  _pad: u8                    // must be 0
  pane_id: u32_le             // Focus.pane
  doc_id: u64_le              // Focus.document (generation << 32 | index)
  revision: u64_le            // Focus.revision

StyleTable:
  style_count: u16_le         // deduplicated styles referenced by dirty rows in this frame
  entries: [StyleEntry; style_count]
    StyleEntry (14 bytes):
      fg: u32_le              // strop_bridge::cell::Color code (0=Default, 1..16=ANSI, 256..511=Idx, 0x01RRGGBB=RGB)
      bg: u32_le
      underline: u32_le
      modifiers: u16_le       // bold=1, dim=2, italic=4, underline=8, reverse=64, crossed=256, undercurl=512

DirtyRows:
  dirty_row_count: u16_le     // strictly ascending row_idx < rows; equals `rows` when FULL_FRAME
  for each dirty row:
    row_idx: u16_le
    span_count: u16_le        // sum of span.cell_width across row MUST equal `cols`
    for each span:
      style_idx: u16_le       // < style_count
      cell_width: u16_le      // >= 1 display columns covered by this span
      utf8_len: u16_le        // 0 => blank RLE run of `cell_width` spaces in `style_idx`!
      utf8_bytes: [u8; utf8_len] // valid UTF-8 text covering `cell_width` cells (wide glyphs included naturally; no dummy empty-string continuation cells needed!)

Optional Facts (present iff flags & HAS_FACTS != 0):
  fact_mask: u8               // bit0=title, bit1=theme, bit2=mouse_capture (subset of agreed cap_bits)
  [Title { dirty: u8, name: str16 }]
  [Theme { base: u32, text: u32, accent: u32, cursor: u32 }]
  [mouse_capture: u8]
```

**Why Styled Spans + Blank RLE + Style Dictionary beat cell `Run` JSON:**
- A syntax token (`pub fn apply(&mut self)`), a picker row label, or a 90-column blank right margin is encoded once as raw UTF-8 bytes (or 0 bytes for blank RLE!) plus a 6-byte span header (`style_idx`, `cell_width`, `utf8_len`).
- Wide characters (CJK, emoji) are ordinary UTF-8 inside the span whose `cell_width` equals its terminal column width — eliminating synthetic empty-symbol continuation cells on the wire while `Mirror` still tracks exact column boundaries for partial-overwrite safety.
- A typical 1-line typing echo frame (active line + statusline) takes **~180–320 bytes** (down from 3–8 KiB JSON). A full 160×50 syntax-highlighted screen takes **~4–8 KiB** (down from 45–90 KiB JSON), allowing `BYTE_BUDGET = 32 KiB` to cover multiple full-screen scrolls or dozens of typing echoes over high-RTT SSH without adding TCP send-buffer latency.

### D3. Remote SSH (`ssh://`) Coexistence with `strop-remote`

When the user runs `strop ssh://[user@]host[:port]/path` (or `:e ssh://...`):
1. If `config.toml` leaves `remote_mode = "auto"` (default), `strop` probes/invokes `ssh -o BatchMode=yes ... host strop --ui-stdio /path` on the multiplexed SSH channel.
2. If the remote host has a Protocol-3-compatible `strop` binary, the local process runs `BridgeTuiDriver` directly over the SSH stdio stream — giving 100% native local-speed remote LSP, tree-sitter, Git, `rg`, formatters, and `:!cmd` on the remote host!
3. If `strop` is missing on the remote host (exit `127`) or mismatches protocol range, `strop` seamlessly falls back to `strop-remote` (agentless OpenSSH + SFTP mode via `RemotePort`) and displays a non-intrusive status hint (`connected via agentless SSH; install strop on host for full remote engine`).

### Alternatives considered

- **Keep `crates/strop-gui` alongside the TUI.** Rejected by maintainer directive: a grid-only GPUI wrapper duplicates terminal emulators while fragmenting CI, Rust toolchains, and release gates.
- **Build the TUI in another language (e.g., Go / Bubble Tea) over `strop-bridge`.** Rejected (clarified by maintainer): keeping presentation 100% in Rust preserves the single static zero-config musl binary (`Doctrine 5`), shares `strop-bridge` types directly at compile time, and allows local `strop FILE` to run `Session` in-process with zero serialization hop.
- **Add zstd/lz4 compression on top of JSON Protocol 2.** Rejected: binary styled-span + blank-RLE + style-table encoding already achieves ~10× size reduction *and* eliminates JSON parse/format CPU overhead with zero compression dependency; optional transport compression stays unnecessary unless `#1098` measures a concrete bottleneck over `< 1 Mbps` links.

## Compatibility and delivery

1. **Carbon 1 ([#1171](https://github.com/stropdev/strop/issues/1171)):** delete `crates/strop-gui`, `windows-gui` CI, `gui-release.yml`, and `release-local.sh gui`.
2. **Carbon 3, step 1 ([#1097](https://github.com/stropdev/strop/issues/1097), [#1178](https://github.com/stropdev/strop/issues/1178)):** move `Mirror` into `strop-bridge` and upgrade `strop-bridge` to Protocol 3 binary styled-span codec (`docs/specs/bridge.md` updated first).
3. **Carbon 3, step 2 ([#1098](https://github.com/stropdev/strop/issues/1098), [#1099](https://github.com/stropdev/strop/issues/1099), [#1148](https://github.com/stropdev/strop/issues/1148)):** measure over `netem` delayed/bandwidth-capped link, land byte-budgeted windowed frames (`FRAME_CAP = 8`, `BYTE_BUDGET = 32 KiB`), and negotiate TUI capabilities (`color_depth`, `osc52_clipboard`).
4. **Carbon 3, step 3 ([#1095](https://github.com/stropdev/strop/issues/1095), [#1100](https://github.com/stropdev/strop/issues/1100), [#999](https://github.com/stropdev/strop/issues/999)):** ship `BridgeTuiDriver` for `strop session attach` and `:detach`, trace-validated against `models/Detach.tla` and added as the 4th conformance driver.
5. **Carbon 3, step 4 ([#1101](https://github.com/stropdev/strop/issues/1101)):** wire `strop ssh://` through `BridgeTuiDriver` with automatic `strop-remote` fallback.

## Decision log and as-built notes

- 2026-12-28: accepted by the maintainer. Supersedes `2026-12-08-native-painted-window.md` (#380) and amends `2026-12-08-painted-grid-bridge.md` (#403). Closes `strop-gui` issues `#371`, `#382`, `#396`, `#397`, `#400`, `#420`, `#421`, `#449`, `#1018`, `#1107`, and `#1147`, as well as premature SFTP removal `#423`.
