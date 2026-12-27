#!/usr/bin/env python3
"""Hermetic shard, infrastructure and policy fixtures. No mutation runs."""
import argparse
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import mutation_evidence as evidence
import mutants


PACKAGES = {"core": ("ratchet", [])}
INPUTS = {"core": "digest"}


def outcome(line, summary="CaughtMutant"):
    case = {"name": f"src/lib.rs:{line}:1: delete ! in f", "file": "src/lib.rs",
            "package": "core", "function": {"function_name": "f"}}
    return {"scenario": {"Mutant": case}, "summary": summary}


def shards():
    rows = [outcome(i) for i in range(1, evidence.SHARDS)]
    digest = evidence.selection(r["scenario"]["Mutant"]["name"] for r in rows)
    return [{"part": i, "tools": evidence.TOOLS, "commit": "abc", "crates": {"core": {
        "selection": digest, "outcomes": rows[i:i+1], "seconds": 1}}} for i in range(evidence.SHARDS)]


def combine(parts):
    return evidence.combine(parts, PACKAGES, INPUTS, "abc")["crates"]


class WholeCrates(unittest.TestCase):
    def test_plan_covers_every_crate_once_per_part_and_limits_dispatches(self):
        packages = dict.fromkeys([*PACKAGES, *evidence.HEAVY, "fs"])
        jobs = evidence.plan(packages, [])
        for part in range(evidence.SHARDS):
            names = [name for j in jobs if j["part"] == part for name in j["packages"].split()]
            self.assertCountEqual(names, packages)
        for job in evidence.plan(packages, ["fs"]):
            self.assertEqual(job["packages"], "fs")
        with self.assertRaisesRegex(ValueError, "unknown"):
            evidence.plan(packages, ["unknown"])

    def test_reordered_shards_including_genuinely_empty_one(self):
        record = combine(reversed(shards()))["core"]
        self.assertEqual(record["inputs"], INPUTS["core"])
        self.assertEqual(len(record["outcomes"]), evidence.SHARDS - 1)

    def test_missing_or_duplicate_shard_and_cross_run_mix_rejected(self):
        parts = shards()
        for bad in (parts[:-1], parts + parts[:1], parts[:-1] + [dict(parts[-1], commit="xyz")],
                    parts[:-1] + [dict(parts[-1], tools={})]):
            with self.assertRaises(ValueError):
                combine(bad)

    def test_substituting_a_duplicate_outcome_preserves_count_but_fails_selection(self):
        parts = shards()
        parts[1]["crates"]["core"]["outcomes"] = [outcome(1)]
        with self.assertRaisesRegex(ValueError, "core"):
            combine(parts)

    def test_missing_work_unknown_status_and_wrong_package_rejected(self):
        for rows in ([], [outcome(1, "Success")], [outcome(1)]):
            parts = shards()
            if rows and rows[0]["summary"] == "CaughtMutant":
                rows[0]["scenario"]["Mutant"]["package"] = "other"
            parts[0]["crates"]["core"]["outcomes"] = rows
            with self.assertRaisesRegex(ValueError, "core"):
                combine(parts)

    def test_only_union_can_judge_same_key_across_shards_and_staleness(self):
        records = combine(shards())
        rows = records["core"]["outcomes"]
        key = mutants.key_of(rows[0]["scenario"])
        listed = {key: {"count": 1, "kind": "debt"}}
        with contextlib.redirect_stdout(io.StringIO()) as log:
            self.assertEqual(evidence.verdict(records, PACKAGES, listed), ["core"])
            self.assertIn("stale list entry", log.getvalue())
            rows[0]["summary"] = "MissedMutant"
            self.assertEqual(evidence.verdict(records, PACKAGES, listed), [])
            self.assertEqual(evidence.verdict(records, {"core": ("strict", [])}, listed), ["core"])
            rows[1]["summary"] = "MissedMutant"
            self.assertEqual(evidence.verdict(records, PACKAGES, listed), ["core"])
            self.assertIn("beyond its listed count", log.getvalue())

    def test_scratch_failures_are_not_compiler_rejections(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "build.log"
            error = "error[E0308]: mismatched types\n"
            path.write_text("- self.signal_group(libc::SIGKILL)?;\n" + error)
            self.assertTrue(evidence.compiler_rejection(path))
            corrupt = "error[E0786]: found invalid metadata files for crate `foo`"
            for failure in ("error: could not compile `core`", "error: No space left on device",
                            corrupt, error + corrupt, error + "error: unknown compiler failure",
                            error + "failed to write output", error + "signal: 9, SIGKILL"):
                path.write_text(failure)
                self.assertFalse(evidence.compiler_rejection(path))

    def test_failed_baseline_and_missing_retry_cannot_create_artifacts(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(evidence, "tool_versions"), \
                patch.object(mutants, "load_list", return_value={}), \
                patch.object(mutants, "list_selection", return_value=["m"]), \
                patch.object(mutants, "run_crate") as run, patch.object(mutants, "settle_timeouts") as settle:
            args = argparse.Namespace(out=Path(tmp), output=Path(tmp) / "part.json", part=0, packages=["core"])
            row = outcome(1, "Timeout")
            run.return_value = ([row], 1)
            with self.assertRaisesRegex(ValueError, "baseline"):
                evidence.run_part(args, PACKAGES)
            rows = [{"scenario": "Baseline", "summary": "Success"}, row]
            run.return_value = settle.return_value = (rows, 1)
            with self.assertRaisesRegex(ValueError, "retry"):
                evidence.run_part(args, PACKAGES)
            self.assertFalse(args.output.exists())
            settle.return_value = ([rows[0], outcome(1)], 1)
            with patch.object(evidence, "head", return_value="abc"):
                evidence.run_part(args, PACKAGES)
            result = json.loads(args.output.read_text())["crates"]["core"]
            self.assertEqual(result["outcomes"], [outcome(1)])


if __name__ == "__main__":
    unittest.main()
