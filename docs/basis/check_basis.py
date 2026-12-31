#!/usr/bin/env python3
"""Executable Completeness Basis checker for Strop (T01-T28).

Validates `docs/basis/tools.toml` and `docs/basis/tasks.toml` for:
  1. Schema validity & unique IDs across tools and tasks (T01-T28).
  2. Exact carrier type-checking and bounded stage budget (sum(stages) <= max_k).
  3. Closure anti-cheat discipline (no task chain may use a degenerate or
     retype/prose-scraping/column-dropping/dirty-clobbering tool).
  4. Honest v0.85.4 baseline consistency (17 PASS / 4 PARTIAL / 7 FAIL) vs
     28/28 target pass rate.
  5. Non-vacuity self-test (proves the checker rejects degenerate workarounds
     and broken carrier chains).
  6. Deletion-irredundancy check (every non-degenerate Strop tool in the basis
     is uniquely load-bearing: removing any one drops target pass below 28/28).

Usage:
  python3 docs/basis/check_basis.py
  python3 docs/basis/check_basis.py --assert-all-shipped
"""

from __future__ import annotations

import argparse
import sys
import tomllib
from pathlib import Path

DISALLOWED_FLAGS = (
    "requires_retype",
    "scrapes_structured_prose",
    "drops_column",
    "silently_clobbers_dirty",
)
VALID_STATUSES = {"shipped", "planned_m1", "planned_m2", "planned_m3", "planned_m4", "degenerate"}
VALID_PLANES = {"H", "M"}
VALID_EFFECTS = {"read", "write", "exec"}
VALID_SCORES = {"pass", "partial", "fail"}
EXPECTED_BASELINE = {"pass": 17, "partial": 4, "fail": 7}


def validate_chain(task: dict, tools: dict[str, dict]) -> list[str]:
    errors: list[str] = []
    tid = task["id"]
    chain = task.get("chain", [])
    if not chain:
        return [f"{tid}: empty chain"]

    stages = 0
    prev_out = task["start_carrier"]
    for idx, tool_id in enumerate(chain):
        tool = tools.get(tool_id)
        if tool is None:
            errors.append(f"{tid}: unknown tool `{tool_id}` at chain[{idx}]")
            return errors
        if tool["status"] == "degenerate":
            errors.append(f"{tid}: chain uses degenerate tool `{tool_id}`")
        for flag in DISALLOWED_FLAGS:
            if tool.get(flag, False):
                errors.append(f"{tid}: chain uses disallowed flag `{flag}` via `{tool_id}`")
        if tool["input"] != prev_out:
            errors.append(
                f"{tid}: carrier mismatch at chain[{idx}] (`{tool_id}`): "
                f"expected input `{prev_out}`, got `{tool['input']}`"
            )
        prev_out = tool["output"]
        stages += int(tool.get("stages", 1))

    if prev_out != task["goal_carrier"]:
        errors.append(
            f"{tid}: chain ended at `{prev_out}`, expected goal `{task['goal_carrier']}`"
        )
    if stages > int(task["max_k"]):
        errors.append(f"{tid}: stage count {stages} exceeds max_k={task['max_k']}")
    return errors


def check_non_vacuity(tools: dict[str, dict], tasks: list[dict]) -> list[str]:
    errors: list[str] = []
    degen_tools = [t for t in tools.values() if t["status"] == "degenerate"]
    if len(degen_tools) < 3:
        errors.append(f"non-vacuity: expected >= 3 degenerate fixture tools, found {len(degen_tools)}")
        return errors

    # Verify the validator rejects a degenerate substitute for T01
    t01 = next((t for t in tasks if t["id"] == "T01"), None)
    if t01 is None:
        return ["non-vacuity: T01 missing"]
    mutated = dict(t01)
    mutated["chain"] = ["collet.seam_loc", "degenerate.cold_open_drop_col"]
    if not validate_chain(mutated, tools):
        errors.append("non-vacuity FAILED: validator accepted degenerate.cold_open_drop_col for T01")

    # Verify the validator rejects a broken carrier chain
    broken = dict(t01)
    broken["chain"] = ["strop.export_loc"]
    if not validate_chain(broken, tools):
        errors.append("non-vacuity FAILED: validator accepted carrier-mismatched chain for T01")

    return errors


def check_deletion_irredundancy(tools: dict[str, dict], tasks: list[dict]) -> list[str]:
    errors: list[str] = []
    strop_tools = [
        tid
        for tid, t in tools.items()
        if t.get("owner") == "strop" and t["status"] != "degenerate"
    ]
    for tid in strop_tools:
        reduced = {k: v for k, v in tools.items() if k != tid}
        passing = sum(1 for task in tasks if not validate_chain(task, reduced))
        if passing == len(tasks):
            errors.append(
                f"irredundancy FAILED: deleting Strop tool `{tid}` still leaves {passing}/{len(tasks)} passing"
            )
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description="Validate Strop Completeness Basis (T01-T28)")
    parser.add_argument(
        "--basis-dir",
        type=Path,
        default=Path(__file__).resolve().parent,
        help="Directory containing tools.toml and tasks.toml",
    )
    parser.add_argument(
        "--assert-all-shipped",
        action="store_true",
        help="Fail unless all 28 tasks pass using only `shipped` tools (M4 release gate)",
    )
    args = parser.parse_args()

    tools_doc = tomllib.loads((args.basis_dir / "tools.toml").read_text(encoding="utf-8"))
    tasks_doc = tomllib.loads((args.basis_dir / "tasks.toml").read_text(encoding="utf-8"))

    errors: list[str] = []
    tools: dict[str, dict] = {}
    for entry in tools_doc.get("tool", []):
        tid = entry["id"]
        if tid in tools:
            errors.append(f"duplicate tool id `{tid}`")
        if entry["status"] not in VALID_STATUSES:
            errors.append(f"tool `{tid}` has invalid status `{entry['status']}`")
        if entry["plane"] not in VALID_PLANES:
            errors.append(f"tool `{tid}` has invalid plane `{entry['plane']}`")
        if entry["effect"] not in VALID_EFFECTS:
            errors.append(f"tool `{tid}` has invalid effect `{entry['effect']}`")
        if entry["status"] == "shipped" and not entry.get("evidence"):
            errors.append(f"shipped tool `{tid}` must cite `evidence`")
        if entry["status"].startswith("planned_") and not entry.get("issue"):
            errors.append(f"planned tool `{tid}` must cite `issue`")
        tools[tid] = entry

    tasks = tasks_doc.get("task", [])
    expected_ids = [f"T{i:02d}" for i in range(1, 29)]
    actual_ids = [t["id"] for t in tasks]
    if actual_ids != expected_ids:
        errors.append(f"expected tasks T01..T28 in order, got {actual_ids}")

    baseline_counts = {"pass": 0, "partial": 0, "fail": 0}
    shipped_pass = 0
    target_pass = 0

    for task in tasks:
        score = task["v085_score"]
        if score not in VALID_SCORES:
            errors.append(f"{task['id']}: invalid v085_score `{score}`")
        else:
            baseline_counts[score] += 1

        chain_errs = validate_chain(task, tools)
        errors.extend(chain_errs)
        if not chain_errs:
            target_pass += 1
            all_shipped = all(tools[tid]["status"] == "shipped" for tid in task["chain"])
            if all_shipped:
                shipped_pass += 1
            # Honest framing check: v0.85.4 baseline must agree with tool statuses
            if score == "pass" and not all_shipped and not args.assert_all_shipped:
                errors.append(
                    f"{task['id']}: marked v085_score='pass' but chain contains unshipped tool(s)"
                )
            if score != "pass" and all_shipped and not args.assert_all_shipped:
                # If a planned task has already shipped, remind to keep v085_score frozen as historical baseline
                pass

    if baseline_counts != EXPECTED_BASELINE:
        errors.append(
            f"v0.85.4 baseline counts {baseline_counts} != expected {EXPECTED_BASELINE}"
        )

    errors.extend(check_non_vacuity(tools, tasks))
    errors.extend(check_deletion_irredundancy(tools, tasks))

    if args.assert_all_shipped and shipped_pass != len(tasks):
        errors.append(
            f"--assert-all-shipped failed: only {shipped_pass}/{len(tasks)} tasks currently use all-shipped tools"
        )

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    strop_count = sum(
        1 for t in tools.values() if t.get("owner") == "strop" and t["status"] != "degenerate"
    )
    borrowed_count = sum(
        1 for t in tools.values() if t.get("owner") not in ("strop", "human", "degenerate")
    )
    degen_count = sum(1 for t in tools.values() if t["status"] == "degenerate")
    print(
        f"Strop Completeness Basis OK: {len(tasks)} tasks (T01-T28), "
        f"{strop_count} irredundant Strop morphisms, {borrowed_count} borrowed/reference tools, "
        f"{degen_count} non-vacuity degenerate fixtures."
    )
    print(
        f"  v0.85.4 baseline : {baseline_counts['pass']} PASS / "
        f"{baseline_counts['partial']} PARTIAL / {baseline_counts['fail']} FAIL"
    )
    print(f"  HEAD shipped now : {shipped_pass}/{len(tasks)} PASS")
    print(f"  0.86 target      : {target_pass}/{len(tasks)} PASS (100% typed, <= 3 stages, 0 degenerate)")
    print("  non-vacuity      : PASS (degenerate & broken-carrier chains rejected)")
    print(f"  irredundancy     : PASS (all {strop_count} Strop morphisms uniquely load-bearing)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
