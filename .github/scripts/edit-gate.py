#!/usr/bin/env python3
"""EDIT-1 (docs/specs/edit.md): one path changes a document's text.

Outside `Editor::transact` nothing writes into a buffer's rope. The write
entry points of `strop-core::Buffer` (`replace_all`, `replace_rope`,
`edit().insert/delete/replace`) are named here with the files that may still
call them. The list only shrinks: a file leaves it when its last call is
converted to `transact`; none joins it.

The picker's single-line input owns a private buffer that no document, pane
or position holder refers to; it is the one caller outside the engine.
"""
import re
import sys
from pathlib import Path

WRITES = re.compile(
    r"\.replace_all\(|\.replace_rope\(|\.apply_generated\("
    r"|\.edit\(\)\s*\.\s*(insert|delete|replace)\b"
    r"|\.system_edit\(|\bbuf_mut\(\)\s*\.\s*(insert|delete|replace)\b"
    r"|\.text_mut\(\)"
)
ALLOWED = {
    # the lease `Editor::transact` and `Editor::apply` take
    "crates/strop-engine/src/editor/transact/capability.rs",
    "crates/strop-engine/src/editor/transact.rs",
    # the picker's own line editor (no document)
    "crates/strop-picker/src/line_edit.rs",
}
CORE = "crates/strop-core/"
# `strop-rope-edit` holds the only calls of `Rope::insert` and `Rope::remove`
# for document ropes; `strop-terminal/src/projection.rs` builds a side rope for
# terminal projection. Its two callers: the rewrite of a document's rope and
# the replay onto a scratch rope.
ROPE_EDIT = re.compile(r"\bstrop_rope_edit\b")
ROPE_EDIT_CALLERS = {
    "crates/strop-core/src/buffer/mutation.rs",
    "crates/strop-core/src/history/validate.rs",
}
DIRECT_ROPE_MUT = re.compile(r"\bRope::(?:insert|remove)\b")
ROPE_MUT_ALLOWED = {
    "crates/strop-rope-edit/src/lib.rs",
    "crates/strop-terminal/src/projection.rs",
}


def is_test(path: Path) -> bool:
    name = path.stem
    return (
        "tests" in path.parts
        or any(part.endswith("_tests") for part in path.parts)
        or name.endswith("_tests")
        or name in {"tests", "test_support", "contract_probes", "fixtures"}
    )


def main() -> int:
    root = Path(__file__).resolve().parents[2]
    found = []
    for path in sorted((root / "crates").glob("**/*.rs")):
        rel = str(path.relative_to(root))
        if (
            "target" not in path.parts
            and not rel.startswith("crates/strop-rope-edit/")
            and rel not in ROPE_EDIT_CALLERS
        ):
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if ROPE_EDIT.search(line):
                    found.append(f"{rel}:{number}: {line.strip()}")
        if (
            "target" not in path.parts
            and not is_test(path)
            and rel not in ROPE_MUT_ALLOWED
        ):
            in_tests = False
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if "#[cfg(test)]" in line:
                    in_tests = True
                if in_tests or line.lstrip().startswith("//"):
                    continue
                if DIRECT_ROPE_MUT.search(line):
                    found.append(f"{rel}:{number}: {line.strip()}")
        if rel.startswith(CORE) or "target" in path.parts or is_test(path):
            continue
        if rel in ALLOWED:
            continue
        in_tests = False
        for number, line in enumerate(path.read_text().splitlines(), 1):
            if "#[cfg(test)]" in line:
                in_tests = True  # the rest of a file is its test module
            if in_tests or line.lstrip().startswith("//"):
                continue
            if WRITES.search(line):
                found.append(f"{rel}:{number}: {line.strip()}")
    if found:
        print("EDIT-1: text changes go through Editor::transact:", file=sys.stderr)
        print("\n".join(found), file=sys.stderr)
        return 1
    print("EDIT-1 ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
