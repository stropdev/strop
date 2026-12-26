#!/usr/bin/env python3
"""crates/strop-gui can't be compiled where tauten runs, so its edge-profile errors
are enforced by the lints in its Cargo.toml (the windows-gui job runs Clippy with them).
This keeps that list equal to tauten's: every `-D` flag of `cargo tauten profile edge`
is `deny` in `[lints]`, nothing else is, and clippy.toml is the profile's.
The window also delegates cell modifier decoding to strop-bridge (BRIDGE-20).

usage: gui-lints.py CARGO_TAUTEN
"""
import pathlib
import re
import subprocess
import sys
import tomllib

gui = pathlib.Path(__file__).resolve().parents[2] / "crates" / "strop-gui"
tauten = sys.argv[1]
out = subprocess.run([tauten, "tauten", "profile", "edge"], cwd=gui, check=True,
                     capture_output=True, text=True).stdout
flags, _, clippy_toml = out.partition("# clippy.toml for edge")
want = {"rust": set(), "clippy": set()}
tokens = flags.split()
for flag, lint in zip(tokens, tokens[1:]):
    if flag == "-D":
        group, _, name = lint.partition("::")
        if name:
            want[group].add(name)
        else:
            want["rust"].add(group)
manifest = tomllib.loads((gui / "Cargo.toml").read_text())
have = {g: {k for k, v in manifest.get("lints", {}).get(g, {}).items() if v == "deny"} for g in want}
errors = []
for group in want:
    for name in sorted(want[group] - have[group]):
        errors.append(f"[lints.{group}] is missing `{name} = \"deny\"`")
    for name in sorted(have[group] - want[group]):
        errors.append(f"[lints.{group}] has `{name}`, which the edge profile does not deny")
expected = [line for line in clippy_toml.splitlines() if "=" in line]
actual = [line for line in (gui / "clippy.toml").read_text().splitlines() if "=" in line]
if expected != actual:
    errors.append("crates/strop-gui/clippy.toml differs from `cargo tauten profile edge`")
# Include named flags and multi-line expressions, but not boolean `&&`.
mask = re.compile(r"\bmods\b\s*&(?!=|&)")
for path in sorted((gui / "src").rglob("*.rs")):
    source = path.read_text()
    for match in mask.finditer(source):
        line = 1 + source.count("\n", 0, match.start())
        errors.append(f"{path.relative_to(gui)}:{line}: decode mods with strop_bridge::cell::Style")
for error in errors:
    print(f"gui-lints: {error}", file=sys.stderr)
sys.exit(1 if errors else 0)
