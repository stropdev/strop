#!/usr/bin/env python3
"""Fill the expected column of an oracle table from Neovim, once, locally.

    gen.py CORPUS.json OUT.rs LO HI TABLE_NAME

CORPUS.json is the differential's corpus, from
`DUMP_CORPUS=CORPUS.json cargo test -p strop-editor --test differential dump_corpus`
(rows are {name, text, keys, vim, known}); LO and HI select the rows by index.
Each selected row is run through `nvim --headless -u NONE -i NONE -n` exactly as
crates/strop/tests/differential does, and its final text, cursor, mode and unnamed
register are written as a Rust table row. CI never runs nvim: the table is the
oracle, and the differential keeps checking the table's source against nvim.
"""
import json, os, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

CONTROL = {f"c-{chr(97+i)}": bytes([i + 1]) for i in range(26)}
TOKENS = {"cr": b"\r", "enter": b"\r", "esc": b"\x1b", "bs": b"\x08", "tab": b"\t",
          "space": b" ", "lt": b"<", "gt": b">", "left": b"\x80kl", "right": b"\x80kr",
          "up": b"\x80ku", "down": b"\x80kd", "home": b"\x80kh", "end": b"\x80@7",
          "delete": b"\x80kD", "s-tab": b"\x80kB", "mark": b"m", "match": b"%", **CONTROL}

def keys_to_bytes(keys):
    out = b""; i = 0
    while i < len(keys):
        if keys[i] == "<":
            j = keys.find(">", i)
            if j > 0 and keys[i + 1:j] in TOKENS:
                out += TOKENS[keys[i + 1:j]]; i = j + 1; continue
        out += keys[i].encode(); i += 1
    return out

DUMP = ("call writefile(getline(1,'$') + ['MODE:'.mode(), 'POS:'.line('.').':'.col('.'), "
        "'REG:'.json_encode(getreg('\"'))], 'dump.txt')")

def nvim(row):
    with tempfile.TemporaryDirectory() as d:
        open(f"{d}/fixture.txt", "w", newline="").write(row["text"])
        open(f"{d}/keys.bin", "wb").write(keys_to_bytes(row["keys"]))
        driver = "call feedkeys(join(readfile('keys.bin', 'b'), \"\\n\"), 'xt')"
        env = dict(os.environ, HOME=d, XDG_CONFIG_HOME=d + "/c", XDG_STATE_HOME=d + "/s",
                   XDG_CACHE_HOME=d + "/k", XDG_DATA_HOME=d + "/d")
        subprocess.run(["timeout", "10", "nvim", "--headless", "-u", "NONE", "-i", "NONE", "-n",
                        "+set noswapfile", "+set splitbelow splitright",
                        "+set shiftwidth=4 tabstop=4 expandtab", "+" + driver, "+" + DUMP,
                        "+qa!", "fixture.txt"], cwd=d, env=env, capture_output=True)
        try:
            lines = open(f"{d}/dump.txt").read().split("\n")[:-1]
        except OSError:
            return None
        reg = json.loads(lines.pop().removeprefix("REG:"))
        line, col = lines.pop().removeprefix("POS:").split(":")
        mode = {"n": "NORMAL", "v": "VISUAL", "V": "V-LINE", "\x16": "V-BLOCK", "i": "INSERT",
                "c": "COMMAND"}.get(lines.pop().removeprefix("MODE:"))
        return {"text": "\n".join(lines), "line": int(line), "col": int(col), "mode": mode, "reg": reg}

def rs(s):
    out = '"'
    for ch in s:
        out += {"\n": "\\n", "\t": "\\t", "\r": "\\r", '"': '\\"', "\\": "\\\\"}.get(ch) or (
            ch if ch.isprintable() and ord(ch) < 0x300 else "\\u{%x}" % ord(ch))
    return out + '"'

def main(corpus, out, lo, hi, name):
    rows = json.load(open(corpus))[int(lo):int(hi)]
    rows = [r for r in rows if not r["known"] and r["vim"]]
    with ThreadPoolExecutor(4) as pool:
        got = list(pool.map(nvim, rows))
    lines = []
    for r, g in zip(rows, got):
        if g is None or g["mode"] is None:
            print("no oracle:", r["name"], file=sys.stderr); continue
        lines.append(f'    ({rs(r["name"])}, {rs(r["text"])}, {rs(r["keys"])}, {rs(g["text"])}, '
                     f'({g["line"]}, {g["col"]}), "{g["mode"]}", {rs(g["reg"])}),')
    open(out, "w").write(f"use super::Row;\n\n#[rustfmt::skip]\npub const {name}: &[Row] = &[\n" + "\n".join(lines) + "\n];\n")
    print(len(lines), "rows")

if __name__ == "__main__":
    main(*sys.argv[1:6])
