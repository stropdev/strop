#!/usr/bin/env python3
"""Ratchets for the engine while it is being cut (#476).

tauten's layers stop at the crate boundary, so these numbers are invisible to
it. Each is a constant below that may only go down:

  module cycle   the largest strongly connected component of the module `use`
                 graph of strop-engine (non-test code): module count, lines,
                 and which modules are in it
  long functions functions over 100 lines, non-test code, whole workspace
  panic sites    production `unwrap()` / `expect(` / `panic!` sites, and
                 `unreachable!` sites, whole workspace
  facade tests   `crates/*/tests/behaviour` is an integration target: it sees only `pub`
                 items. A `#[path]` module or a `pub(crate) use` re-export there would
                 reach around the facade, so either one fails (#488)
  Editor shape   fields of `pub struct Editor` and inherent `impl Editor` blocks
                 (moved here from `ratchet_tests.rs`: tests don't test source text)

A number that grows fails. A number that shrank prints a note: the lead
lowers the constant on main (as with the tauten baseline), so parallel pull
requests that each remove a site don't fail against each other. The cycle's line count is advisory:
it is printed and warned on when it grows, but never fails, because every edit
inside the cycle moves it. Nothing here reduces a
number: that is the work of milestone "Foundation 4: one path".

Graph model. Nodes are the crate's top-level modules, except `editor`, which is
split one level down (`editor`, `editor::picker`, ...), so `editor`'s own
`mod.rs` is a node of its own. Files named `tests.rs` or `*_tests.rs`, anything
under a `tests` directory, and items under `#[cfg(test)]` are test code. An
edge A -> B exists when non-test code in A names a path into B: a `use`
(braces expanded), or an inline `crate::...` / `super::...` path. Paths that
name an item rather than a module resolve to the deepest module they name.

usage: engine-ratchets.py [--root DIR] [--report] [--self-test]
"""
import argparse
import re
import sys
from pathlib import Path

# --- the ratchets: lower them, never raise them --------------------------------
CYCLE_MODULES = 38
# Advisory: printed and warned on growth, never blocking (it moves with every
# unrelated edit inside the cycle). Refresh it with --report when convenient.
CYCLE_LINES = 51300
CYCLE_MEMBERS: list[str] = [
    "editor",
    "editor::actions",
    "editor::analysis",
    "editor::changes",
    "editor::cmdline",
    "editor::collections",
    "editor::completion",
    "editor::cursor",
    "editor::diagnostics",
    "editor::directory",
    "editor::dispatch",
    "editor::document",
    "editor::events",
    "editor::ex",
    "editor::feedback",
    "editor::filesystem",
    "editor::git_memory",
    "editor::git_work",
    "editor::input",
    "editor::insert",
    "editor::io",
    "editor::jumps",
    "editor::lsp",
    "editor::matching",
    "editor::observation",
    "editor::panes",
    "editor::picker",
    "editor::registers",
    "editor::remote",
    "editor::resolution",
    "editor::shell",
    "editor::snippet",
    "editor::structural_indent",
    "editor::symbols",
    "editor::tabs",
    "editor::trace",
    "editor::transact",
    "keymap",
]
LONG_FUNCTIONS = 119
LONG_FUNCTION_LINES = 100
PANIC_SITES = 16  # unwrap() / expect( / panic!
UNREACHABLE_SITES = 12
EDITOR_FIELDS = 67
EDITOR_IMPL_BLOCKS = 142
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
        elif c == "r" and re.match(r'r#*"', text[i : i + 40]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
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
            m = re.match(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'", text[i : i + 14])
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
        m = re.search(r"#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*|any\s*\(\s*)?test\b[^\]]*\]", clean)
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
        clean = clean[: m.start()] + re.sub(r"[^\n]", " ", clean[m.start() : end]) + clean[end:]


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
    return {rel for rel in blanked if rel in exact or any(rel.startswith(p) for p in prefixes)}


def production(files: dict[str, str]) -> dict[str, str]:
    """Path -> comment-blanked non-test source, for every non-test .rs file."""
    blanked = {rel: blank(text) for rel, text in files.items() if rel.endswith(".rs")}
    skip = test_only_files(blanked)
    return {
        rel: drop_cfg_test(text)
        for rel, text in blanked.items()
        if rel not in skip and not is_test_file(rel)
    }


# --- module graph --------------------------------------------------------------


def file_module(rel: str) -> list[str]:
    """Full module path of a file under the engine's src."""
    parts = rel[len(ENGINE) + 1 :].removesuffix(".rs").split("/")
    if parts[-1] in ("mod", "lib"):
        parts = parts[:-1]
    return parts


def node_of(path: list[str]) -> str:
    if not path:
        return "crate"
    if path[0] == "editor" and len(path) > 1:
        return "editor::" + path[1]
    return path[0]


def expand_use(tree: str) -> list[list[str]]:
    """`a::{b, c::d}` -> [[a,b],[a,c,d]]; `*`, `self`, `as` handled."""
    tree = tree.strip()
    depth, split_at = 0, None
    for i, ch in enumerate(tree):
        if ch == "{":
            if depth == 0 and split_at is None:
                split_at = i
            depth += 1
        elif ch == "}":
            depth -= 1
    if split_at is None:
        path = [p for p in re.split(r"\s*::\s*", re.sub(r"\s+as\s+\w+$", "", tree)) if p]
        return [path]
    prefix = [p for p in re.split(r"\s*::\s*", tree[:split_at].rstrip(": ")) if p]
    inner = tree[split_at + 1 : tree.rindex("}")]
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(inner):
        depth += ch == "{"
        depth -= ch == "}"
        if ch == "," and depth == 0:
            parts.append(inner[start:i])
            start = i + 1
    parts.append(inner[start:])
    out = []
    for part in parts:
        if part.strip():
            out.extend(prefix + p for p in expand_use(part))
    return out


def module_graph(sources: dict[str, str]):
    """Return (nodes -> lines, edges) for the engine's non-test code."""
    files = {r: s for r, s in sources.items() if r.startswith(ENGINE + "/")}
    mod_paths = {tuple(file_module(r)) for r in files}
    lines: dict[str, int] = {}
    edges: dict[str, set[str]] = {}
    for rel, clean in files.items():
        here = file_module(rel)
        node = node_of(here)
        lines[node] = lines.get(node, 0) + sum(1 for ln in clean.split("\n") if ln.strip())
        edges.setdefault(node, set())
        paths = []
        for m in re.finditer(r"\buse\s+([^;]+);", clean):
            paths.extend(expand_use(m.group(1)))
        for path in paths:
            head = path[0]
            if head == "crate":
                rest = path[1:]
            elif head in ("super", "self"):
                base = list(here)
                k = 0
                while k < len(path) and path[k] in ("super", "self"):
                    if path[k] == "super" and base:
                        base.pop()
                    k += 1
                rest = base + path[k:]
            elif tuple(here + [head]) in mod_paths:  # a child module, named relatively
                rest = here + path
            else:
                continue
            resolved: list[str] = []
            for seg in rest:
                if tuple(resolved + [seg]) in mod_paths:
                    resolved.append(seg)
                else:
                    break
            target = node_of(resolved)
            if target != node and target != "crate":
                edges[node].add(target)
    for node in list(edges):
        for t in edges[node]:
            lines.setdefault(t, 0)
            edges.setdefault(t, set())
    return lines, edges


def largest_scc(edges: dict[str, set[str]]) -> list[str]:
    index, low, on, stack, best, counter = {}, {}, set(), [], [], [0]

    def visit(v):  # iterative Tarjan
        work = [(v, iter(sorted(edges[v])))]
        index[v] = low[v] = counter[0]
        counter[0] += 1
        stack.append(v)
        on.add(v)
        while work:
            node, it = work[-1]
            for w in it:
                if w not in index:
                    index[w] = low[w] = counter[0]
                    counter[0] += 1
                    stack.append(w)
                    on.add(w)
                    work.append((w, iter(sorted(edges[w]))))
                    break
                if w in on:
                    low[node] = min(low[node], index[w])
            else:
                work.pop()
                if work:
                    parent = work[-1][0]
                    low[parent] = min(low[parent], low[node])
                if low[node] == index[node]:
                    comp = []
                    while True:
                        w = stack.pop()
                        on.discard(w)
                        comp.append(w)
                        if w == node:
                            break
                    if len(comp) > len(best):
                        best[:] = comp

    for v in sorted(edges):
        if v not in index:
            visit(v)
    return sorted(best)


# --- functions, panics, Editor shape -------------------------------------------


def long_functions(raw: dict[str, str], clean: dict[str, str]) -> list[tuple[str, int, int, str]]:
    found = []
    for rel, text in clean.items():
        for m in re.finditer(r"\bfn\s+(\w+)", text):
            depth, j, open_at = 0, m.end(), None
            while j < len(text):  # first `{` (body) or `;` (no body) at paren depth 0
                ch = text[j]
                if ch in "([":
                    depth += 1
                elif ch in ")]":
                    depth -= 1
                elif depth == 0 and ch == ";":
                    break
                elif depth == 0 and ch == "{":
                    open_at = j
                    break
                j += 1
            if open_at is None:
                continue
            end = match_brace(text, open_at)
            first = text.count("\n", 0, m.start())
            last = text.count("\n", 0, end)
            length = last - first + 1
            if length > LONG_FUNCTION_LINES:
                found.append((rel, first + 1, length, m.group(1)))
    return found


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


def editor_impl_blocks(raw: dict[str, str]) -> int:
    count = 0
    for rel, text in raw.items():
        if not rel.startswith(ENGINE + "/") or not rel.endswith(".rs"):
            continue
        for line in text.split("\n"):
            line = line.split("//")[0].lstrip()
            if not line.startswith("impl "):
                continue
            path = line[len("impl ") :].rstrip().rstrip("{").rstrip()
            if path.rsplit("::", 1)[-1] == "Editor" and " for " not in path:
                count += 1
    return count


# --- measuring and checking ----------------------------------------------------


def measure(raw: dict[str, str]) -> dict:
    clean = production(raw)
    lines, edges = module_graph(clean)
    scc = largest_scc(edges)
    panics, unreachable = panic_sites(clean)
    return {
        "scc": scc,
        "scc_lines": sum(lines.get(m, 0) for m in scc),
        "long": long_functions(raw, clean),
        "panics": panics,
        "unreachable": unreachable,
        "fields": struct_fields(raw[ENGINE + "/editor/mod.rs"], "pub struct Editor {"),
        "impls": editor_impl_blocks(raw),
    }


def check(m: dict) -> list[str]:
    errors = []
    notes = []

    def ratchet(name, now, limit, hint):
        if now > limit:
            errors.append(f"{name} grew to {now} (ratchet {limit}): {hint}")
        elif now < limit:
            notes.append(f"{name} shrank to {now}: lower its constant from {limit} to {now} on main")

    ratchet("module cycle", len(m["scc"]), CYCLE_MODULES, "break the new dependency instead of raising the constant")
    joined = sorted(set(m["scc"]) - set(CYCLE_MEMBERS))
    if joined:
        errors.append(f"modules joined the cycle: {joined}")
    left = sorted(set(CYCLE_MEMBERS) - set(m["scc"]))
    if left:
        notes.append(f"modules left the cycle: remove {left} from CYCLE_MEMBERS on main")
    ratchet("functions over %d lines" % LONG_FUNCTION_LINES, len(m["long"]), LONG_FUNCTIONS, "split the function instead of raising the constant")
    ratchet("production unwrap/expect/panic! sites", m["panics"], PANIC_SITES, "return an error instead")
    ratchet("production unreachable! sites", m["unreachable"], UNREACHABLE_SITES, "make the case unrepresentable or return an error")
    ratchet("Editor fields", m["fields"], EDITOR_FIELDS, "put the new state in an owned component (0087 A4)")
    ratchet("`impl Editor` blocks", m["impls"], EDITOR_IMPL_BLOCKS, "extend an owned component instead (0087 A4)")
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
            ENGINE + "/editor/mod.rs": "pub struct Editor {\n a: u8,\n}\nuse crate::editor::picker;\nuse crate::editor::{free, other};\nimpl Editor {\n}\n",
            ENGINE + "/editor/picker.rs": "use super::free;\nuse super::Editor;\nfn f() { let _ = 1; }\n#[cfg(test)]\nmod t { use crate::editor::free2; fn g() { None::<u8>.unwrap(); } }\n",
            ENGINE + "/editor/free.rs": "fn h() {}\n",
            ENGINE + "/editor/free2.rs": "fn h() {}\n",
            ENGINE + "/editor/other.rs": "use crate::editor::Editor;\n",
        }
        files.update(extra or {})
        return files

    base = measure(fake())
    assert base["scc"] == ["editor", "editor::other", "editor::picker"], base["scc"]
    assert base["panics"] == 0 and not base["long"] and base["fields"] == 1 and base["impls"] == 1
    joined = measure(fake({ENGINE + "/editor/free.rs": "use crate::editor::picker;\nuse super::Editor;\n"}))
    assert "editor::free" in joined["scc"]
    body = "fn big() {\n" + "    let _x = 1;\n" * 100 + "}\n"
    assert len(measure(fake({ENGINE + "/editor/free2.rs": body}))["long"]) == 1
    assert len(measure(fake({ENGINE + "/editor/free2.rs": "fn h() {\n" + "    let _x = 1;\n" * 98 + "}\n"}))["long"]) == 0
    assert measure(fake({ENGINE + "/editor/free2.rs": "fn h() { Some(1).unwrap(); }\n"}))["panics"] == 1
    assert measure(fake({ENGINE + "/editor/free2.rs": 'fn h() { let _ = ".unwrap()"; } // .unwrap()\n'}))["panics"] == 0
    print("engine-ratchets self-test ok")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", default=str(Path(__file__).resolve().parents[2]))
    parser.add_argument("--report", action="store_true", help="print the measured numbers and exit")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    m = measure(read_tree(Path(args.root)))
    if args.report:
        print(f"CYCLE_MODULES = {len(m['scc'])}")
        print(f"CYCLE_LINES = {m['scc_lines']}")
        print(f"CYCLE_MEMBERS = {m['scc']!r}")
        print(f"LONG_FUNCTIONS = {len(m['long'])}")
        print(f"PANIC_SITES = {m['panics']}")
        print(f"UNREACHABLE_SITES = {m['unreachable']}")
        print(f"EDITOR_FIELDS = {m['fields']}")
        print(f"EDITOR_IMPL_BLOCKS = {m['impls']}")
        for rel, line, length, name in sorted(m["long"], key=lambda x: -x[2])[:5]:
            print(f"  long: {name} {length} lines at {rel}:{line}")
        over_ceiling = sorted(
            (
                (len(path.read_text(errors="replace").splitlines()), path.relative_to(Path(args.root)).as_posix())
                for path in (Path(args.root) / "crates").rglob("*.rs")
                if len(path.read_text(errors="replace").splitlines()) > 800
            ),
            reverse=True,
        )
        if over_ceiling:
            print(f"OVER_CEILING_FILES (>800 lines) = {len(over_ceiling)}")
            for count, rel in over_ceiling:
                print(f"  file: {count} lines at {rel}")
        return 0
    errors = check(m) + facade_test_errors(Path(args.root))
    if m["scc_lines"] > CYCLE_LINES:
        print(
            f"warning: module cycle grew to {m['scc_lines']} lines (advisory {CYCLE_LINES}); "
            "not blocking, but the cycle should not get bigger",
            file=sys.stderr,
        )
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if not errors:
        print(
            f"engine ratchets ok: cycle {len(m['scc'])} modules / {m['scc_lines']} lines, "
            f"{len(m['long'])} long functions, {m['panics']} panic and {m['unreachable']} unreachable sites, "
            f"Editor {m['fields']} fields / {m['impls']} impl blocks"
        )
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
