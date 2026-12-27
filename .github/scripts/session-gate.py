#!/usr/bin/env python3
"""SESS-1 (docs/specs/session.md): one function runs a turn for every driver.

Outside `strop-server` (and the engine's own code) nothing connects an event
channel, records an action, applies an event, takes shutdown steps by hand or
builds an event channel. A driver gets all of it from `Session`.
"""
import re
import sys
from pathlib import Path

BANNED = re.compile(
    r"\b(connect_events|recorded_action|handle_app_event|take_frontend_effects"
    r"|begin_shutdown|async_pending)\b|events::channel\(\)"
)
OWNERS = {"strop-engine", "strop-server"}
# Tests build an editor and drive its reducer directly, as the engine's own
# tests do; the rule is about drivers.


def is_test(path: Path) -> bool:
    return (
        "tests" in path.parts
        or any(part.endswith("_tests") for part in path.parts)
        or "test" in path.stem
    )



def main() -> int:
    root = Path(__file__).resolve().parents[2] / "crates"
    found = []
    for path in sorted(root.glob("*/**/*.rs")):
        crate = path.relative_to(root).parts[0]
        if crate in OWNERS or "target" in path.parts or is_test(path):
            continue
        for number, line in enumerate(path.read_text().splitlines(), 1):
            if BANNED.search(line) and not line.lstrip().startswith("//"):
                found.append(f"{path.relative_to(root.parent)}:{number}: {line.strip()}")
    if found:
        print("SESS-1: only strop-server may drive the editor's event path:", file=sys.stderr)
        print("\n".join(found), file=sys.stderr)
        return 1
    print("SESS-1 ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
