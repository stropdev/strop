#!/usr/bin/env python3
"""Contracts for mock-compare, independent of the editor build."""

import io
import json
import runpy
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

M = runpy.run_path(str(Path(__file__).with_name("mock-compare.py")))
Cell, Grid = M["Cell"], M["Grid"]


def row(*cells):
    return Grid(len(cells), 1, "#ffffff", "#000000", [list(cells)], [])


class MockCompare(unittest.TestCase):
    def test_survey_and_manifest(self):
        M["survey"]()
        targets = {
            p.stem for folder in M["FLOWS"] for p in folder.glob("*.svg") if "today" not in p.stem
        } - {"completion-4", "open-alt"}
        self.assertEqual(set(M["FRAMES"]), targets)
        for name, spec in M["FRAMES"].items():
            grid = M["checked"](M["ROOT"] / spec["mock"])
            width, height = spec["size"]
            if "strips" in spec:
                height = 2 * len(spec["strips"]) - 1
            self.assertEqual((grid.cols, grid.rows), (width, height), name)
            if spec["matched"]:
                self.assertTrue("strips" in spec or "script" in spec, name)
        code = M["checked"](M["ROOT"] / M["FRAMES"]["code"]["mock"])
        self.assertIn("out.push_str", code.text()[11])
        self.assertEqual(code.cells[0][99].char, "▐")

    def test_completion_captures_offer_plain_rust_members(self):
        # Drive the configured command, including the same full sync a real editor sends.
        uri = "file:///ledger.rs"
        wire = bytearray()

        def send(method, params, **fields):
            body = json.dumps({"jsonrpc": "2.0", "method": method, "params": params, **fields}).encode()
            wire.extend(b"Content-Length: %d\r\n\r\n" % len(body) + body)

        send("initialize", {}, id=1)
        send("initialized", {})
        send("textDocument/didOpen", {"textDocument": {
            "uri": uri, "languageId": "rust", "version": 1, "text": "self.",
        }})
        send("textDocument/completion", {"textDocument": {"uri": uri},
                                         "position": {"line": 0, "character": 5}}, id=2)
        send("textDocument/didChange", {"textDocument": {"uri": uri, "version": 2},
                                        "contentChanges": [{"text": "self.pu"}]})
        send("textDocument/completion", {"textDocument": {"uri": uri},
                                         "position": {"line": 0, "character": 7}}, id=3)
        send("shutdown", None, id=4)
        send("exit", None)
        with tempfile.TemporaryDirectory() as root:
            commands = []
            for name in ("completion-1", "completion-2", "completion-3"):
                config = Path(root) / name
                M["write_config"](config, M["FRAMES"][name])
                layers = tomllib.loads((config / "languages.toml").read_text())
                server = layers["language-server"]["rust-analyzer"]
                commands.append([server["command"], *server["args"]])
            self.assertEqual(commands, [commands[0]] * 3)
            replies = io.BytesIO(subprocess.check_output(
                commands[0], input=bytes(wire), cwd=root, env={"HOME": root, "PATH": "/usr/bin:/bin"}, timeout=10
            ))

        def result(ident):
            length = int(replies.readline().removeprefix(b"Content-Length: "))
            self.assertEqual(replies.readline(), b"\r\n")
            reply = json.loads(replies.read(length))
            self.assertEqual(reply["id"], ident)
            return reply["result"]

        provider = result(1)["capabilities"]["completionProvider"]
        self.assertEqual(provider["triggerCharacters"], ["."])
        self.assertFalse(provider["resolveProvider"])
        dot, pu = result(2), result(3)
        self.assertEqual([item["label"] for item in dot],
                         ["push", "pop", "partition_point", "ptr_range", "push_within_capacity"])
        self.assertEqual(pu, [dot[0], dot[-1]])
        for item in pu:
            self.assertEqual(item["insertText"], item["label"])
            self.assertNotIn("textEdit", item)
            self.assertIn(f'```rust\n{item["detail"]}\n```\nAppends', item["documentation"]["value"])
        self.assertIsNone(result(4))

    def test_numeric_bold_definitions_and_plain_call(self):
        grid = M["checked"](M["ROOT"] / M["FRAMES"]["function-names-343"]["mock"])
        for row, name, bold in [(3, "render", True), (11, "money", False),
                                (17, "money", True), (24, "share", True)]:
            column = grid.text()[row].index(name)
            cells = grid.cells[row][column:column + len(name)]
            self.assertEqual([cell.bold for cell in cells], [bold] * len(name), name)

    def test_bridge_cell_codes(self):
        # Also pinned by strop-bridge's cell tests, through the production encoder.
        fixture = M["ROOT"] / "crates/strop-bridge/tests/cell-codes.json"
        runs = json.loads(fixture.read_text())
        frame = {"columns": 3, "rows": 1, "cells": [runs]}
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / "trace"
            log.write_text(json.dumps({"fields": {"kind": "check", "value": frame}}))
            capture = M["last_frame"](log, "#ffffff", "#000000")
        self.assertEqual(capture.cells[0], [
            Cell("b", "#010203", "#000000", bold=True),
            Cell("i", "#ffffff", "#010203", italic=True),
            Cell("u", "#ffffff", "#000000", underline=True),
        ])

    def test_private_terminal_does_not_return_an_old_command_frame(self):
        frame = {"columns": 1, "rows": 1, "cells": [[[1, ":", 0, 0, 0, 0, False]]]}
        records = [{"kind": "check", "value": frame}, {"kind": "opaque", "scope": "terminal"}]
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / "trace"
            log.write_text("".join(json.dumps({"fields": f}) + "\n" for f in records))
            with self.assertRaisesRegex(ValueError, "terminal.*stale"):
                M["last_frame"](log, "#ffffff", "#000000")

    def test_last_check_expands_runs_and_compares_roles(self):
        record = {
            "fields": {
                "kind": "check",
                "value": {
                    "columns": 2,
                    "rows": 1,
                    "cursor": None,
                    "cells": [[[2, "a", 0x1010203, 0, 0, 5, False]]],
                },
            }
        }
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / "trace"
            log.write_text(json.dumps(record) + "\n{}\n")
            cap = M["last_frame"](log, "#ffffff", "#000000")
        self.assertEqual(cap.text(), ["aa"])
        cell = Cell("a", "#eeeeee", "#000000", bold=True, italic=True)
        mock = row(cell, cell)
        roles = ({"text": "#eeeeee"}, {"text": "#010203"})
        self.assertFalse(M["compare"](mock, cap, {}, *roles))
        cap.cells[0][0].bold = False
        cap.cells[0][1].char = "b"
        self.assertEqual([d[0] for d in M["compare"](mock, cap, {}, *roles)], ["style", "text"])

    def test_blank_block_cursor_and_size(self):
        cap = row(Cell("█", "#000000"), Cell("x"))
        cap.cursor = (1, 0)
        mock = row(Cell(" ", "#abcdef", "#000000", bold=True), Cell("▏"))
        self.assertFalse(M["compare"](mock, cap, {}, {}, {}))
        mock.cells[0][1] = Cell("x", bg="#000000")
        self.assertEqual(M["compare"](mock, cap, {}, {}, {})[0][0], "cursor")
        self.assertEqual(M["compare"](mock, row(Cell()), {}, {}, {})[0][0], "size")

    def test_layout_allows_content_but_not_moved_columns_or_changed_chrome(self):
        spec = {"kind": "layout", "exact_rows": []}

        def cells(text):
            return row(*(Cell(c, "#ffffff", "#000000") for c in text))

        mock = cells("ab  cd ")
        self.assertFalse(M["compare"](mock, cells("xy  zw "), spec, {}, {}))
        self.assertTrue(M["compare"](mock, cells("x  zw  "), spec, {}, {}))
        spec["exact_rows"] = [0]
        self.assertTrue(M["compare"](mock, cells("xy  zw "), spec, {}, {}))

    def test_unmarked_cursor_requires_position_and_underlying_cell(self):
        mock = row(Cell("x"), Cell("y"))
        cap = row(Cell("x"), Cell("y"))
        spec = {"cursor": [1, 0]}
        cap.cursor = (0, 0)
        self.assertEqual(M["compare"](mock, cap, spec, {}, {})[0][0], "cursor")
        cap.cursor = (1, 0)
        self.assertFalse(M["compare"](mock, cap, spec, {}, {}))
        cap.cells[0][1].char = "z"
        self.assertEqual(M["compare"](mock, cap, spec, {}, {})[0][0], "text")

    def test_contrast_is_measured_on_the_capture(self):
        self.assertAlmostEqual(M["contrast"]("#ffffff", "#000000"), 21)
        cap = row(Cell("a", "#333333", "#222222"))
        self.assertEqual(M["compare"](cap, cap, {}, {}, {}, check_contrast=True)[0][0], "contrast")


if __name__ == "__main__":
    unittest.main()
