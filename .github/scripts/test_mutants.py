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
            with open(os.path.join(out, "outcomes.json"), "w") as stream:
                json.dump(OUTCOMES, stream)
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


def timeout_outcome(function, mutation):
    return {"scenario": {"Mutant": {"package": "c", "file": "src/a.rs", "function": {"function_name": function},
                                    "name": f"src/a.rs:1:1: {mutation}"}},
            "summary": "Timeout", "phase_results": []}


class CappedTimeouts(unittest.TestCase):
    allocation = b"memory allocation of 1024 bytes failed\n"
    abort = (b"  process didn't exit successfully: `/tmp/c/capped-runner.sh /target/test` "
             b"(signal: 6, SIGABRT: process abort signal)\n")

    def account(self, log, kind="timeout"):
        outcome = dict(timeout_outcome("f", "replace += with *= in f"),
                       summary="CaughtMutant", log_path="case.log")
        key = mutants.key_of(outcome["scenario"])
        listed = {key: {"kind": kind, "count": 1, "reason": "no progress"}} if kind else {}
        with tempfile.TemporaryDirectory() as tmp:
            with open(os.path.join(tmp, "case.log"), "wb") as stream:
                stream.write(log)
            result = list(mutants.account_capped_timeouts([outcome], listed, tmp))
        self.assertEqual(outcome["summary"], "CaughtMutant")
        return result, listed

    def test_cap_exhaustion_keeps_the_timeout_but_still_enforces_its_count(self):
        result, listed = self.account(self.allocation + self.abort)
        self.assertEqual(mutants.judge("c", "strict", result, 1, listed, True)[1], [])
        self.assertEqual(list(mutants.survivors(result).values()), [("timeout", 1)])
        problems = mutants.judge("c", "strict", result * 2, 1, listed, True)[1]
        self.assertIn("beyond its listed count", problems[0])

    def test_only_a_confirmed_capped_allocation_abort_can_keep_the_entry(self):
        for log in (self.abort, self.allocation, b"test failed\n",
                    self.allocation + self.abort.replace(b"capped-runner.sh ", b"")):
            with self.subTest(log=log):
                result, listed = self.account(log)
                self.assertFalse(mutants.survivors(result))
                self.assertIn("stale list entry", mutants.judge("c", "strict", result, 1, listed, True)[1][0])

    def test_does_not_promote_other_caught_mutants_to_survivors(self):
        for kind in (None, "debt", "equivalent"):
            result, _ = self.account(self.allocation + self.abort, kind)
            self.assertFalse(mutants.survivors(result))


class SettleTimeouts(unittest.TestCase):
    """Unlisted timeouts are retried one at a time (#987): N parallel mutants
    that fill memory under the test cap took the hosted runner down."""

    def settle(self, listed, retry_outcomes):
        args = argparse.Namespace(jobs=4, shard=None, in_diff=None, dir=HERE, timeout=None)
        first = [timeout_outcome("f", "replace += with *= in f"), timeout_outcome("g", "replace += with *= in g")]
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.object(mutants, "run_crate", return_value=(retry_outcomes, 1.0)) as run_crate:
            out = mutants.settle_timeouts("c", [], args, tmp, first, listed)
        return out, run_crate, first

    def test_unlisted_timeouts_are_retried_serially_and_named(self):
        with mock.patch("sys.stdout") as stdout:
            (outcomes, _), run_crate, first = self.settle({}, [])
        self.assertEqual(run_crate.call_args.kwargs["jobs"], 1)
        self.assertEqual(len(run_crate.call_args.kwargs["only"]), 2)
        printed = "".join(c.args[0] for c in stdout.write.call_args_list)
        self.assertIn("src/a.rs:1:1: replace += with *= in f", printed)
        self.assertIn("src/a.rs:1:1: replace += with *= in g", printed)
        self.assertEqual(outcomes, first)

    def test_listed_timeouts_are_not_retried(self):
        listed = {("c", "src/a.rs", fn, f"replace += with *= in {fn}"): {"kind": "timeout"} for fn in "fg"}
        (outcomes, seconds), run_crate, _ = self.settle(listed, [])
        run_crate.assert_not_called()
        self.assertEqual(seconds, 0)

    def test_an_unlisted_timeout_that_stays_one_fails_the_crate_naming_it(self):
        _, problems = mutants.judge("c", "strict", [timeout_outcome("f", "replace += with *= in f")], 1.0, {}, False)
        self.assertEqual(len(problems), 1)
        self.assertIn("timeout mutant unlisted", problems[0])
        self.assertIn("replace += with *= in f", problems[0])


if __name__ == "__main__":
    unittest.main()
