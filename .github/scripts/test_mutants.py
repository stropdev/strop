#!/usr/bin/env python3
"""Tests for mutants.py's empty-shard handling (#951). Run:
python3 .github/scripts/test_mutants.py. cargo-mutants is stubbed."""
import argparse
import importlib.util
import json
import os
import subprocess
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("mutants", os.path.join(HERE, "mutants.py"))
mutants = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mutants)

OUTCOMES = {"outcomes": [{"scenario": "Baseline", "summary": "Success", "phase_results": []}]}


def fake_cargo(run_status, listings, writes_outcomes=False):
    """A subprocess.run stand-in: `listings` maps shard (None = whole) to the
    listed names, or to None for a failed listing."""
    calls = []

    def run(cmd, cwd=None, env=None, capture_output=False, text=False):
        calls.append(cmd)
        if "--list" in cmd:
            shard = cmd[cmd.index("--shard") + 1] if "--shard" in cmd else None
            names = listings[shard]
            if names is None:
                return subprocess.CompletedProcess(cmd, 1, "", "boom")
            return subprocess.CompletedProcess(cmd, 0, "".join(n + "\n" for n in names), "")
        if writes_outcomes:
            out = os.path.join(cmd[cmd.index("--output") + 1], "mutants.out")
            os.makedirs(out, exist_ok=True)
            json.dump(OUTCOMES, open(os.path.join(out, "outcomes.json"), "w"))
        return subprocess.CompletedProcess(cmd, run_status)
    run.calls = calls
    return run


class EmptyShard(unittest.TestCase):
    def run_it(self, run_status, listings, shard="3/4", writes_outcomes=False, in_diff=None):
        args = argparse.Namespace(jobs=1, shard=shard, in_diff=in_diff, dir=HERE, timeout=None)
        stub = fake_cargo(run_status, listings, writes_outcomes)
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.dict(os.environ, {"TMPDIR": tmp}), \
                mock.patch.object(mutants.subprocess, "run", stub), \
                mock.patch.object(mutants, "TEST_MEMORY_GIB", {"c": 0}):
            return mutants.run_crate("c", [], args, tmp), stub

    def test_genuinely_empty_shard_is_accepted(self):
        (outcomes, _), stub = self.run_it(0, {None: ["a", "b", "c"], "3/4": []})
        self.assertEqual(outcomes, [])
        self.assertEqual(sum("--list" in c for c in stub.calls), 2)

    def test_missing_output_for_nonempty_shard_fails(self):
        with self.assertRaises(SystemExit) as e:
            self.run_it(0, {None: ["a", "b", "c"], "3/4": ["c"]})
        self.assertEqual(e.exception.code, 2)

    def test_empty_whole_crate_is_not_tested(self):
        with self.assertRaises(SystemExit):
            self.run_it(0, {None: [], "3/4": []})

    def test_failed_listing_is_not_believed(self):
        with self.assertRaises(SystemExit):
            self.run_it(0, {None: ["a"], "3/4": None})

    def test_unsharded_missing_output_fails(self):
        with self.assertRaises(SystemExit):
            self.run_it(0, {None: []}, shard=None)

    def test_shard_with_outcomes_is_not_listed(self):
        (outcomes, _), stub = self.run_it(0, {}, writes_outcomes=True)
        self.assertEqual(len(outcomes), 1)
        self.assertFalse(any("--list" in c for c in stub.calls))


if __name__ == "__main__":
    unittest.main()
