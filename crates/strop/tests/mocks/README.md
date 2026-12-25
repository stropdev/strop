# Flow comparisons

Run from the repository root with Python 3.11+ and Git:

```sh
cargo build --locked -p strop-editor --bin strop --bin strop-dev
python3 .github/scripts/test_mock_compare.py
python3 .github/scripts/mock-compare.py survey
python3 .github/scripts/mock-compare.py read docs/rfcs/2026-12-24-flow-by-flow/code.svg --styles
python3 .github/scripts/mock-compare.py capture code >target/code.json
python3 .github/scripts/mock-compare.py compare code
python3 .github/scripts/mock-compare.py sheet code search -o target/mock-review
```

`STROP_BIN` and `STROP_DEV` select a different build. Use the same revision for both. The comparison reads real headless frame checks, not stdout screenshots. Each capture gets a temporary home, config and working tree; `tally/project` and `tally/changes` are the site's fixture and its working edits. `tally-merge` creates a conflicting `voided` branch there. `roles-mock.json` comes from the three starting palettes in `docs/rfcs/2026-12-24-flow-by-flow/palettes.md`. The other side is the running `strop-dev theme-roles NAME`.

`compare` and `sheet` return nonzero for differences. Sheets mark differences in red and the capture cursor in cyan. The accompanying text gives zero-based column and row. Use `--theme carbide` (or another alternate theme) to compare the same script against Copper and measure text contrast. For a dedicated palette frame, omit `--theme` to compare directly to its SVG. A numbered difference is a reference to the design, **not** a waiver. Never change a mock or widen a mask to make a frame pass.

The manifest covers the 45 named targets in the two tables, excluding `completion-4` and `open-alt`. The first eight targets have scripts. The code frames actually show `src/report.rs` at 12:9; search highlights `entries` at 18:14 (2/7). Their images show the position but no separate block, so `cursor` pins the screen coordinates and the cell itself is still compared. The modeline strips run each state separately and take its last row. Recording is local, not an SSH connection; diagnostics, server failure and indentation need further fixture setup with #1038. Do not mark these strips matched on the basis of partial states.

Add other scripts with their issue. Set `matched = true` only after reviewing the report and pictures per [mocks.md](../../../../docs/rfcs/2026-12-25-next-release-design/mocks.md). `gate` runs these comparisons in the hosted unit-differential lane. No target is accepted by default.
