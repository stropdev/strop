"""Per-crate inputs for reusing Linux mutation outcomes (#1112)."""

import hashlib
import json
import os
import subprocess
from fnmatch import fnmatchcase
from pathlib import Path


SHARED = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain*", ".cargo/*", ".config/*",
    "mutants.toml", ".mutants.toml", ".gitignore", ".gitattributes", ".ignore",
    "fixtures/*", "tests/*", "assets/*",
)

# Inputs outside the Cargo graph. protocol.rs and read_sites.rs walk sibling
# sources (fnmatch's * spans directories); the GUI is a separate workspace.
EXTRA = {
    "strop-bridge": ("crates/*.rs",),
    "strop-fs-io": ("crates/*.rs",),
    "strop-picker": ("docs/search.md",),
    "strop-engine": ("docs/vim-compat.md",),
    "strop-terminal-io": (".github/scripts/install-zig.sh",),
    "strop-view": ("crates/strop-engine/fixtures/*",),
    "strop-editor": ("crates/strop-gui/tests/keys.json", "crates/strop-gui/src/palette.rs",
                     "crates/strop-engine/fixtures/*", "docs/vim-compat.md"),
}


def tracked(root):
    # On a clean checkout, the index gives us content IDs and executable bits
    # without reading vendored archives or picking up local build products.
    records = subprocess.check_output(["git", "ls-files", "--stage", "-z"], cwd=root)
    files = {}
    for record in records.split(b"\0"):
        if record:
            entry, path = record.split(b"\t", 1)
            if b"target" in path.split(b"/") or path == b"tauten-mutants.json":
                continue
            if path.startswith(b".github/scripts/") and path != b".github/scripts/install-zig.sh":
                continue
            files[os.fsdecode(path)] = entry.decode("ascii")
    return files


def closure(name, packages):
    """Follow all local dependencies, including dev, build and optional edges."""
    seen = set()
    pending = [name]
    while pending:
        current = pending.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in packages[current]["dependencies"]:
            if dep.get("path"):
                member = packages.get(dep["name"])
                if not member or Path(member["manifest_path"]).parent != Path(dep["path"]):
                    raise ValueError(f"{current}: non-workspace dependency {dep['path']}")
                pending.append(dep["name"])
    return seen


def digests(root: Path | str, tools: dict[str, str]) -> dict[str, str]:
    """Hash a clean checkout and pinned tools/settings, not the list or judge."""
    root = Path(root).resolve()
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--offline", "--format-version", "1"],
        cwd=root,
    ))
    packages = {p["name"]: p for p in meta["packages"]}
    files = tracked(root)
    manifests = {n: Path(p["manifest_path"]).relative_to(root) for n, p in packages.items()}
    for path in ["Cargo.toml", "Cargo.lock", *manifests.values()]:
        if str(path) not in files:
            raise ValueError(f"not tracked: {path}")

    result = {}
    for name, pkg in packages.items():
        policy = (pkg["metadata"] or {}).get("tauten", {}).get("mutants")
        if policy is None:
            continue
        if policy not in ("strict", "ratchet"):
            raise ValueError(f"{name}: unknown mutants policy {policy!r}")
        crates = closure(name, packages)
        prefixes = tuple(str(manifests[n]).removesuffix("Cargo.toml") for n in crates)
        patterns = SHARED + tuple(p for n in crates for p in EXTRA.get(n, ()))
        inputs = {path: entry for path, entry in files.items()
                  if path.startswith(prefixes) or any(fnmatchcase(path, p) for p in patterns)}
        data = json.dumps([name, tools, inputs], sort_keys=True).encode()
        result[name] = hashlib.sha256(data).hexdigest()
    return result
