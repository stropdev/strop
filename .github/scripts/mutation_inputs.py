"""Per-crate inputs for reusing Linux mutation outcomes (#1112)."""

import hashlib
import json
import os
import re
import subprocess
from fnmatch import fnmatchcase
from pathlib import Path


SHARED = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain*", ".cargo/*", ".config/*",
    "mutants.toml", ".mutants.toml", ".gitignore", ".gitattributes", ".ignore",
    "fixtures/*", "assets/*",
)

VERSION_LINE = re.compile(r'^(\s*version\s*=\s*)"[^"]*"(\s*(?:#.*)?)$')


def normalize_workspace_toml(text: str) -> str:
    """Normalize [workspace.package] version so a release bump does not bust crate digests (#1139)."""
    in_pkg = False
    out = []
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("[") and not stripped.startswith("[["):
            in_pkg = stripped == "[workspace.package]"
        elif in_pkg:
            line = VERSION_LINE.sub(r'\1"<workspace>"\2', line)
        out.append(line)
    return "".join(out)


def normalize_cargo_lock(text: str, members: set[str]) -> str:
    """Normalize workspace-member version lines in Cargo.lock; external packages stay exact (#1139)."""
    blocks = re.split(r"(\n\n+)", text)
    out = []
    for block in blocks:
        if not block.lstrip().startswith("[[package]]"):
            out.append(block)
            continue
        name = None
        has_source = False
        for line in block.splitlines():
            m = re.match(r'^name\s*=\s*"([^"]+)"', line.strip())
            if m:
                name = m.group(1)
            elif line.strip().startswith("source"):
                has_source = True
        if name in members and not has_source:
            lines = [VERSION_LINE.sub(r'\1"<workspace>"\2', line) for line in block.splitlines(keepends=True)]
            out.append("".join(lines))
        else:
            out.append(block)
    return "".join(out)


def indexed_text(root: Path, path: str) -> str:
    return subprocess.check_output(["git", "show", f":{path}"], cwd=root).decode("utf-8")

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

    members = set(packages)
    mode_toml = files["Cargo.toml"].split(" ", 1)[0]
    norm_toml = normalize_workspace_toml(indexed_text(root, "Cargo.toml")).encode("utf-8")
    files["Cargo.toml"] = f"{mode_toml} sha256:{hashlib.sha256(norm_toml).hexdigest()}"
    mode_lock = files["Cargo.lock"].split(" ", 1)[0]
    norm_lock = normalize_cargo_lock(indexed_text(root, "Cargo.lock"), members).encode("utf-8")
    files["Cargo.lock"] = f"{mode_lock} sha256:{hashlib.sha256(norm_lock).hexdigest()}"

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
