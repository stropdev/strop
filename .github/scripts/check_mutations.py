#!/usr/bin/env python3
"""Release gate: rejudge hosted observations without executing any mutants (#1112)."""
import hashlib
import io
import json
import subprocess
import sys
import time
import zipfile

import mutants
from mutation_evidence import ROOT, TOOLS, require, verdict
from mutation_inputs import digests

REPO = "stropdev/strop"
ARTIFACT = "linux-mutation-evidence"


def api(path, deadline, *, binary=False):
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("mutation evidence lookup timed out")
    data = subprocess.check_output(["gh", "api", f"repos/{REPO}/actions/{path}"],
                                   cwd=ROOT, timeout=remaining)
    return data if binary else json.loads(data)


def unpack(archive, digest, commit):
    require("sha256:" + hashlib.sha256(archive).hexdigest() == digest, "artifact checksum mismatch")
    with zipfile.ZipFile(io.BytesIO(archive)) as z:
        require(z.namelist() == ["mutations.json"], "unexpected artifact contents")
        bundle = json.loads(z.read("mutations.json"))
    require(bundle["version"] == 1 and bundle["commit"] == commit, "wrong evidence version or commit")
    return bundle


def hosted(deadline):
    """Only the main workflow can supply evidence, never a PR, fork or local file.

    A complete verdict job may have failed on a since-corrected policy. Its
    observations count, not the old conclusion. A newer failure must not be
    hidden by picking a green run from further back.
    """
    runs = api("workflows/mutants.yml/runs?branch=main&per_page=100", deadline)["workflow_runs"]
    trusted = {r["id"]: r["head_sha"] for r in runs
               if r["event"] in ("schedule", "workflow_dispatch") and r["head_branch"] == "main"
               and r["head_repository"]["full_name"] == REPO and r["status"] == "completed"
               and r["conclusion"] in ("success", "failure")}
    artifacts = api(f"artifacts?name={ARTIFACT}&per_page=100", deadline)["artifacts"]
    for artifact in sorted(artifacts, key=lambda a: a["id"], reverse=True):
        run = artifact["workflow_run"]
        commit = trusted.get(run["id"])
        if (artifact["name"] != ARTIFACT or artifact["expired"] or not commit
                or commit != run["head_sha"]):
            continue
        # Same branch name alone doesn't show that a run predates the release.
        if subprocess.run(["git", "merge-base", "--is-ancestor", commit, "HEAD"], cwd=ROOT).returncode:
            continue
        archive = api(f"artifacts/{artifact['id']}/zip", deadline, binary=True)
        yield unpack(archive, artifact["digest"], commit)


def check(packages, inputs, listed, bundles):
    missing = {name: "no unexpired hosted observations" for name in packages}
    failed = set()
    for bundle in bundles:
        for name in sorted(missing.keys() & bundle["crates"].keys()):
            record = bundle["crates"][name]
            if bundle["tools"] != TOOLS or record["inputs"] != inputs[name]:
                missing[name] = "inputs or tools changed"
                continue
            del missing[name]
            print(f"{name}: using observations from {bundle['commit']}")
            try:
                failed.update(verdict({name: record}, {name: packages[name]}, listed))
            except (KeyError, TypeError, ValueError) as error:
                print(f"{name}: invalid observations: {error}", file=sys.stderr)
                failed.add(name)
        if not missing:
            break
    for name, reason in missing.items():
        print(f"{name}: {reason}", file=sys.stderr)
    return failed | missing.keys()


def main():
    deadline = time.monotonic() + 50
    packages = mutants.packages(ROOT)
    if not packages:
        raise SystemExit("no opted-in mutation crates; refusing release")
    try:
        failed = check(packages, digests(ROOT, TOOLS), mutants.load_list(mutants.LIST), hosted(deadline))
    except (OSError, subprocess.SubprocessError, zipfile.BadZipFile, ValueError, KeyError, TypeError) as error:
        print(f"mutation evidence unavailable: {error}", file=sys.stderr)
        failed = set(packages)
    if failed:
        print("Mutation gate refused. Correct stale entries or refresh on main:\n"
              f"gh workflow run mutants.yml --repo {REPO} --ref main -f packages='{' '.join(sorted(failed))}'",
              file=sys.stderr)
        return 1
    print(f"Mutation gate: {len(packages)} whole crates passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
