#!/usr/bin/env python3
"""Structural health checks and ratchets for the workspace (#476, D-147).

High-signal checks that complement compiler-checked tauten rules:

  panic sites    production `unwrap()` / `expect(` / `panic!` sites, and
                 `unreachable!` sites, whole workspace (ratcheted down)
  Editor shape   fields of `pub struct Editor` (ratcheted down: put new state
                 in `World` or an owned feature sub-state)
  prod file SLOC per-file non-blank, non-comment, non-`#[cfg(test)]` production
                 SLOC across `crates/*/src/**/*.rs` (ceiling `MAX_PROD_FILE_SLOC`;
                 inline `#[cfg(test)]` modules, doc comments, and blank lines
                 are excluded so tests and docs never penalize file structure)
  facade tests   `crates/*/tests` is an integration target: it sees only `pub`
                 items. A `#[path]` module or a `pub(crate) use` re-export there
                 would reach around the facade, so either one fails (#488)

Noisy regex checks that caused friction without preventing complexity
(`CYCLE_MODULES` / `LONG_FUNCTIONS` / `EDITOR_IMPL_BLOCKS`) were retired in
D-147 in favor of tauten's MIR module graph (`TAU-M001`) and compiler-native
structural/complexity checks tracked in `tauten-dev/tauten#239` and `#240`.

usage: engine-ratchets.py [--root DIR] [--report] [--self-test]
"""
import argparse
import re
import sys
from pathlib import Path

# --- the ratchets: lower them, never raise them --------------------------------
PANIC_SITES = 16  # unwrap() / expect( / panic!
UNREACHABLE_SITES = 12
EDITOR_FIELDS = 16
MAX_PROD_FILE_SLOC = 750
# ---------------------------------------------------------------------------------

ENGINE = "crates/strop-engine/src"


def blank(text: str) -> str:
    """Comments, string and char literals replaced by spaces, newlines kept."""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        two = text[i : i + 2]
        if two == "//":
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if text[j : j + 2] == "/*":
                    depth, j = depth + 1, j + 2
                elif text[j : j + 2] == "*/":
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif (
            c == "r"
            and re.match(r'r#*"', text[i : i + 40])
            and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"))
        ):
            hashes = len(re.match(r"r(#*)", text[i:]).group(1))
            end = text.find('"' + "#" * hashes, i + 2 + hashes)
            j = n if end < 0 else end + 1 + hashes
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            j = min(j + 1, n)
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif c == "'":
            m = re.match(
                r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'",
                text[i : i + 14],
            )
            if m:
                out.append(" " * m.end())
                i += m.end()
            else:  # a lifetime
                out.append(c)
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def match_brace(text: str, open_at: int) -> int:
    depth = 0
    for j in range(open_at, len(text)):
        if text[j] == "{":
            depth += 1
        elif text[j] == "}":
            depth -= 1
            if depth == 0:
                return j
    return len(text) - 1


def drop_cfg_test(clean: str) -> str:
    """Remove each item under `#[cfg(test)]`, keeping newlines."""
    while True:
        m = re.search(
            r"#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*|any\s*\(\s*)?test\b[^\]]*\]",
            clean,
        )
        if not m:
            return clean
        i = m.end()
        # further attributes of the same item
        while True:
            a = re.match(r"\s*#\s*\[", clean[i:])
            if not a:
                break
            depth, j = 0, i + a.end() - 1
            while j < len(clean):
                depth += clean[j] == "["
                depth -= clean[j] == "]"
                j += 1
                if depth == 0:
                    break
            i = j
        semi = clean.find(";", i)
        brace = clean.find("{", i)
        if brace < 0 or (0 <= semi < brace):
            end = (len(clean) if semi < 0 else semi) + 1
        else:
            end = match_brace(clean, brace) + 1
        clean = (
            clean[: m.start()]
            + re.sub(r"[^\n]", " ", clean[m.start() : end])
            + clean[end:]
        )


def is_test_file(rel: str) -> bool:
    parts = rel.split("/")
    name = parts[-1]
    return name == "tests.rs" or name.endswith("_tests.rs") or "tests" in parts[:-1]


TEST_MOD_RE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*|any\s*\(\s*)?test\b[^\]]*\]\s*(?:#\s*\[[^\]]*\]\s*)*"
    r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+(\w+)\s*;"
)


def test_only_files(blanked: dict[str, str]) -> set[str]:
    """Files declared as `#[cfg(test)] mod x;` (and their submodules)."""
    prefixes, exact = [], set()
    for rel, text in blanked.items():
        directory, _, name = rel.rpartition("/")
        stem = name.removesuffix(".rs")
        base = directory if stem in ("mod", "lib", "main") else directory + "/" + stem
        for m in TEST_MOD_RE.finditer(text):
            child = base + "/" + m.group(1)
            exact.add(child + ".rs")
            prefixes.append(child + "/")
    return {
        rel
        for rel in blanked
        if rel in exact or any(rel.startswith(p) for p in prefixes)
    }


def production(files: dict[str, str]) -> dict[str, str]:
    """Path -> comment-blanked non-test source, for every non-test .rs file."""
    blanked = {rel: blank(text) for rel, text in files.items() if rel.endswith(".rs")}
    skip = test_only_files(blanked)
    return {
        rel: drop_cfg_test(text)
        for rel, text in blanked.items()
        if rel not in skip and not is_test_file(rel)
    }


# --- panics, Editor shape, production SLOC -------------------------------------

PANIC_RE = re.compile(r"\.unwrap\(\)|\.expect\(|\bpanic!")
UNREACHABLE_RE = re.compile(r"\bunreachable!")


def panic_sites(clean: dict[str, str]) -> tuple[int, int]:
    panics = unreachable = 0
    for text in clean.values():
        panics += len(PANIC_RE.findall(text))
        unreachable += len(UNREACHABLE_RE.findall(text))
    return panics, unreachable


def struct_fields(source: str, header: str) -> int:
    source = "\n".join(ln.split("//")[0] for ln in source.split("\n"))
    start = source.find(header)
    if start < 0:
        raise SystemExit(f"engine-ratchets: `{header}` not found")
    body = source[start + len(header) :]
    depth, fields = 1, 0
    for at, ch in enumerate(body):
        prev = body[at - 1] if at else ""
        nxt = body[at + 1] if at + 1 < len(body) else ""
        if ch in "{([<":
            depth += 1
        elif ch == ">" and prev == "-":
            pass
        elif ch in "})]>":
            depth -= 1
            if depth == 0:
                return fields
        elif ch == ":" and depth == 1 and prev != ":" and nxt != ":":
            fields += 1
    raise SystemExit("engine-ratchets: unterminated Editor struct")


def prod_file_sloc(clean: dict[str, str]) -> list[tuple[int, str]]:
    """Return `(sloc, rel_path)` sorted descending by non-blank production SLOC."""
    counts = []
    for rel, text in clean.items():
        sloc = sum(1 for ln in text.split("\n") if ln.strip())
        counts.append((sloc, rel))
    counts.sort(reverse=True)
    return counts


# --- measuring and checking ----------------------------------------------------


def measure(raw: dict[str, str]) -> dict:
    clean = production(raw)
    panics, unreachable = panic_sites(clean)
    sloc = prod_file_sloc(clean)
    over_sloc = [(count, rel) for count, rel in sloc if count > MAX_PROD_FILE_SLOC]
    return {
        "panics": panics,
        "unreachable": unreachable,
        "fields": struct_fields(raw[ENGINE + "/editor/mod.rs"], "pub struct Editor {"),
        "max_sloc": sloc[0] if sloc else (0, ""),
        "sloc_top": sloc[:10],
        "over_sloc": over_sloc,
    }


def check(m: dict) -> list[str]:
    errors = []
    notes = []

    def ratchet(name, now, limit, hint):
        if now > limit:
            errors.append(f"{name} grew to {now} (ratchet {limit}): {hint}")
        elif now < limit:
            notes.append(
                f"{name} shrank to {now}: lower its constant from {limit} to {now} on main"
            )

    ratchet(
        "production unwrap/expect/panic! sites",
        m["panics"],
        PANIC_SITES,
        "return an error instead",
    )
    ratchet(
        "production unreachable! sites",
        m["unreachable"],
        UNREACHABLE_SITES,
        "make the case unrepresentable or return an error",
    )
    ratchet(
        "Editor fields",
        m["fields"],
        EDITOR_FIELDS,
        "put the new state in World or an owned component (0087 A4)",
    )
    for count, rel in m["over_sloc"]:
        errors.append(
            f"{rel} has {count} production SLOC (ceiling {MAX_PROD_FILE_SLOC}): "
            "split by responsibility"
        )
    for note in notes:
        print(f"note: {note}", file=sys.stderr)
    return errors


FACADE_TESTS = ("crates/strop-engine/tests", "crates/strop-server/tests")


def facade_test_errors(root: Path) -> list[str]:
    """`#[path]` and `pub(crate) use` in the integration targets that must stay behind the facade."""
    errors = []
    for directory in FACADE_TESTS:
        for path in sorted((root / directory).rglob("*.rs")):
            for number, line in enumerate(path.read_text().splitlines(), 1):
                code = line.split("//", 1)[0]
                if "#[path" in code or "pub(crate) use" in code:
                    errors.append(
                        f"{path.relative_to(root)}:{number}: `{code.strip()}` reaches around the public facade"
                    )
    return errors


def read_tree(root: Path) -> dict[str, str]:
    raw = {}
    for path in sorted((root / "crates").glob("*/src/**/*.rs")):
        raw[path.relative_to(root).as_posix()] = path.read_text(errors="replace")
    return raw


def self_test() -> None:
    def fake(extra=None):
        files = {
            ENGINE + "/lib.rs": "pub mod editor;\n",
            ENGINE + "/editor/mod.rs": "pub struct Editor {\n a: u8,\n}\n",
            ENGINE
            + "/editor/picker.rs": "fn f() { let _ = 1; }\n#[cfg(test)]\nmod t { fn g() { None::<u8>.unwrap(); } }\n",
            ENGINE + "/editor/free.rs": "fn h() {}\n",
        }
        files.update(extra or {})
        return files

    base = measure(fake())
    assert base["panics"] == 0 and base["unreachable"] == 0
    assert base["fields"] == 1 and not base["over_sloc"]
    assert measure(fake({ENGINE + "/editor/free.rs": "fn h() { Some(1).unwrap(); }\n"}))["panics"] == 1
    assert (
        measure(
            fake({ENGINE + "/editor/free.rs": 'fn h() { let _ = ".unwrap()"; } // .unwrap()\n'})
        )["panics"]
        == 0
    )
    # Inline #[cfg(test)] and comments do not count toward MAX_PROD_FILE_SLOC.
    big_tests = (
        "/// doc comment\n" * 400
        + "fn ok() {}\n"
        + "#[cfg(test)]\nmod tests {\n"
        + "    #[test] fn t() { let _ = 1; }\n" * 900
        + "}\n"
    )
    assert not measure(fake({ENGINE + "/editor/free.rs": big_tests}))["over_sloc"]
    # Over-ceiling production SLOC is caught.
    big_prod = "fn big() {\n" + "    let _x = 1;\n" * (MAX_PROD_FILE_SLOC + 5) + "}\n"
    over = measure(fake({ENGINE + "/editor/free.rs": big_prod}))["over_sloc"]
    assert len(over) == 1 and over[0][1] == ENGINE + "/editor/free.rs", over
    print("engine-ratchets self-test ok")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", default=str(Path(__file__).resolve().parents[2]))
    parser.add_argument(
        "--report", action="store_true", help="print the measured numbers and exit"
    )
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    m = measure(read_tree(Path(args.root)))
    if args.report:
        print(f"PANIC_SITES = {m['panics']}")
        print(f"UNREACHABLE_SITES = {m['unreachable']}")
        print(f"EDITOR_FIELDS = {m['fields']}")
        print(f"MAX_PROD_FILE_SLOC = {MAX_PROD_FILE_SLOC} (highest: {m['max_sloc'][0]} at {m['max_sloc'][1]})")
        for count, rel in m["sloc_top"][:5]:
            print(f"  top sloc: {count} at {rel}")
        return 0
    errors = check(m) + facade_test_errors(Path(args.root))
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if not errors:
        print(
            f"engine ratchets ok: {m['panics']} panic and {m['unreachable']} unreachable sites, "
            f"Editor {m['fields']} fields, max prod file {m['max_sloc'][0]}/{MAX_PROD_FILE_SLOC} SLOC ({m['max_sloc'][1]})"
        )
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
