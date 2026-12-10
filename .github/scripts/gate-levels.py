#!/usr/bin/env python3
"""Gate levels (#521): which crates have reached `clean`, as data CI reads.

`[workspace.metadata.strop.gate]` in the root Cargo.toml holds:
  order        the join order: crates become clean in this order
  clean        crates with no baseline entry in a blocking rule family
  presentation crates that may depend on no workspace crate except `edge_deps`
  edge_deps    the workspace crates a presentation crate may use

It fails when
  - a clean crate has an entry in tauten-baseline.json for a blocking family
    (so regenerating the baseline with --allow-increase can't hide a new site),
  - `clean` is not in join order, or names a crate missing from `order`,
  - a crate that is clean on the base commit is no longer listed (--base),
  - a presentation crate depends on a workspace crate outside `edge_deps`,
  - a workspace crate is missing from `tiers`, or depends (per `cargo
    metadata`, normal and build dependencies) on a crate of the same or a
    higher tier,
  - a crate in `closed` depends on a workspace crate outside its list.
"""
import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

# Decision 12 of the foundation RFC: structure, authority, concurrency,
# globals, output, unsafe, stubs, exceptions, errors, panics, wildcards.
# Arithmetic and indexing (N001, N002, P003) and docs (D001) are ratcheted
# by the baseline but don't block a crate from being clean.
BLOCKING = re.compile(r"^TAU-(?:[TACGOUSXE]\d{3}|P001|P002|M001)$")


def gate_table(manifest_text: str) -> dict:
    data = tomllib.loads(manifest_text)
    return data.get("workspace", {}).get("metadata", {}).get("strop", {}).get("gate", {})


def workspace_deps(root: Path, crate_dir: Path) -> set[str]:
    manifest = tomllib.loads((crate_dir / "Cargo.toml").read_text())
    names = set()
    for table in ("dependencies", "build-dependencies"):
        for name, spec in manifest.get(table, {}).items():
            if isinstance(spec, dict) and "path" in spec:
                names.add(spec.get("package", name))
    return names


def tier_errors(root: Path, gate: dict) -> list[str]:
    tiers, closed = gate.get("tiers", {}), gate.get("closed", {})
    if not tiers:
        return []
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"],
        cwd=root, check=True, capture_output=True, text=True,
    ).stdout)
    names = {package["name"] for package in meta["packages"]}
    errors = []
    for package in meta["packages"]:
        name = package["name"]
        deps = sorted({d["name"] for d in package["dependencies"]
                       if d["name"] in names and d["kind"] in (None, "build")})
        if name not in tiers:
            errors.append(f"{name} has no tier in [workspace.metadata.strop.gate] tiers")
            continue
        for dep in deps:
            if dep not in tiers:
                errors.append(f"{dep} (a dependency of {name}) has no tier")
            elif tiers[dep] >= tiers[name]:
                errors.append(
                    f"upward dependency: {name} (tier {tiers[name]}) -> {dep} (tier {tiers[dep]})")
        if name in closed:
            extra = sorted(set(deps) - set(closed[name]))
            if extra:
                errors.append(f"{name} may depend only on {sorted(closed[name])}, not {extra}")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument("--base", help="git revision whose clean list may not shrink")
    args = parser.parse_args()
    root = args.root
    gate = gate_table((root / "Cargo.toml").read_text())
    order, clean = gate.get("order", []), gate.get("clean", [])
    errors = []

    unknown = [c for c in clean if c not in order]
    if unknown:
        errors.append(f"clean names crates missing from order: {unknown}")
    ranked = [c for c in clean if c in order]
    if ranked != sorted(ranked, key=order.index):
        errors.append(f"clean is not in join order: {clean}")

    baseline = json.loads((root / "tauten-baseline.json").read_text())["entries"]
    for entry in baseline:
        if entry["crate"] in clean and BLOCKING.match(entry["id"]):
            errors.append(
                f"{entry['crate']} is clean but the baseline holds {entry['id']} "
                f"x{entry.get('count', 1)} in {entry['file']}: {entry['message']}"
            )

    if args.base:
        try:
            base_text = subprocess.run(
                ["git", "-C", str(root), "show", f"{args.base}:Cargo.toml"],
                check=True, capture_output=True, text=True,
            ).stdout
            dropped = sorted(set(gate_table(base_text).get("clean", [])) - set(clean))
            if dropped:
                errors.append(f"crates left the clean list (a level can't fall back): {dropped}")
        except subprocess.CalledProcessError:
            print(f"note: no Cargo.toml at {args.base}; clean-list comparison skipped", file=sys.stderr)

    members = {}
    for member in tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["members"]:
        name = tomllib.loads((root / member / "Cargo.toml").read_text())["package"]["name"]
        members[name] = root / member
    members.setdefault("strop-gui", root / "crates/strop-gui")
    allowed = set(gate.get("edge_deps", []))
    for crate in gate.get("presentation", []):
        extra = sorted(workspace_deps(root, members[crate]) - allowed)
        if extra:
            errors.append(f"presentation crate {crate} depends on {extra}; allowed: {sorted(allowed)}")

    errors += tier_errors(root, gate)

    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if not errors:
        print(f"gate levels ok: clean = {clean}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
