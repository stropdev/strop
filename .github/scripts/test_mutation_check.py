#!/usr/bin/env python3
"""Release evidence fixtures. GitHub, git ancestry and clocks are not required."""
import contextlib
import hashlib
import io
import json
import unittest
from unittest.mock import patch
import zipfile

import check_mutations as gate
import mutants
from mutation_evidence import TOOLS, selection


def bundle(name="core", summary="CaughtMutant", digest="inputs"):
    case = {"name": "a.rs:1:1: delete ! in f", "file": "a.rs", "package": name,
            "function": {"function_name": "f"}}
    record = {"selection": selection([case["name"]]), "seconds": 2, "inputs": digest,
              "outcomes": [{"scenario": {"Mutant": case}, "summary": summary}]}
    return {"version": 1, "tools": TOOLS, "crates": {name: record}, "commit": "abc"}


def zipped(data):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("mutations.json", json.dumps(data))
    raw = buf.getvalue()
    return raw, "sha256:" + hashlib.sha256(raw).hexdigest()


class ReleaseCheck(unittest.TestCase):
    def check(self, observations, expected, listed=None, names=("core",)):
        packages = {n: ("ratchet", []) for n in names}
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(mutants, "packages", return_value=packages), \
                patch.object(gate, "digests", return_value=dict.fromkeys(names, "inputs")), \
                patch.object(mutants, "load_list", return_value=listed or {}), \
                patch.object(gate, "hosted", return_value=observations), \
                patch.object(mutants, "run_crate", side_effect=AssertionError("local mutation run")), \
                contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            self.assertEqual(gate.main(), int(bool(expected)))
        if expected:
            self.assertIn(f"-f packages='{expected}'", stderr.getvalue())
        else:
            self.assertIn("whole crates passed", stdout.getvalue())
        return stdout.getvalue() + stderr.getvalue()

    def test_no_evidence_or_missing_crate_names_only_what_is_needed(self):
        self.check([], "core fs", names=("core", "fs"))
        self.check([bundle()], "fs", names=("core", "fs"))
        self.check([bundle(), bundle("fs")], "", names=("core", "fs"))

    def test_input_change_tool_change_and_truncation_are_not_passes(self):
        self.check([bundle(digest="old")], "core")
        self.check([dict(bundle(), tools={})], "core")
        damaged = bundle()
        damaged["crates"]["core"]["outcomes"].clear()
        self.check([damaged, bundle()], "core")

    def test_newest_matching_failure_cannot_fall_back_to_an_older_pass(self):
        bad = bundle(summary="MissedMutant")
        self.assertIn("unlisted", self.check([bad, bundle()], "core"))
        self.check([bundle(), bad], "")
        self.check([bundle(digest="unrelated"), bad], "core")

    def test_same_observations_can_be_rejudged_after_list_only_fix(self):
        observations = [bundle()]
        row = observations[0]["crates"]["core"]["outcomes"][0]
        listed = {mutants.key_of(row["scenario"]): {"kind": "debt", "count": 1}}
        self.assertIn("stale list entry", self.check(observations, "core", listed))
        self.check(observations, "")

    def test_only_live_ancestor_artifacts_from_main_workflow_are_eligible(self):
        raw, digest = zipped(bundle())
        run = {"id": 1, "event": "schedule", "head_branch": "main", "status": "completed",
               "conclusion": "failure", "head_sha": "abc", "head_repository": {"full_name": gate.REPO}}
        artifact = {"id": 2, "name": gate.ARTIFACT, "digest": digest, "expired": False,
                    "workflow_run": {"id": 1, "head_sha": "abc"}}

        def fetch(r=run, a=artifact, ancestor=True):
            replies = [{"workflow_runs": [r]}, {"artifacts": [a]}, raw]
            with patch.object(gate, "api", side_effect=replies), patch.object(gate.subprocess, "run") as git:
                git.return_value.returncode = 0 if ancestor else 1
                return list(gate.hosted(0))

        self.assertEqual(fetch(), [bundle()])  # A policy failure is rejudged.
        self.assertEqual(fetch(dict(run, event="workflow_dispatch", conclusion="success")), [bundle()])
        for changes in ({"event": "pull_request"}, {"head_branch": "other"}, {"head_sha": "other"},
                        {"head_repository": {"full_name": "fork/strop"}}, {"status": "in_progress"},
                        {"conclusion": "cancelled"}, {"id": 5}):
            self.assertEqual(fetch(r=dict(run, **changes)), [])
        self.assertEqual(fetch(a=dict(artifact, expired=True)), [])
        self.assertEqual(fetch(ancestor=False), [])
        with self.assertRaisesRegex(ValueError, "checksum"):
            fetch(a=dict(artifact, digest="wrong"))
        with self.assertRaisesRegex(ValueError, "commit"):
            gate.unpack(raw, digest, "other")


if __name__ == "__main__":
    unittest.main()
