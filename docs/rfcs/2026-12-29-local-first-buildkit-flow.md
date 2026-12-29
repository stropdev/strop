---
rfc: "2026-12-29-local-first-buildkit-flow"
title: "Local-first BuildKit verification, parallel model/test lanes, and single-step release publication"
status: "accepted"
implementation: "complete"
authors: ["tknawara", "Carbon"]
created: "2026-12-29"
updated: "2026-12-29"
issue: "https://github.com/stropdev/strop/issues/1196"
milestone: null
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Local-first BuildKit verification, parallel model/test lanes, and single-step release publication

Tracking issue: [#1196](https://github.com/stropdev/strop/issues/1196). Amends [Local Linux and WSL release procedure](2026-11-03-local-linux-release.md) (legacy 0079) and [Right-sized verification and local Linux BuildKit](2026-12-28-right-sized-verification-and-local-buildkit.md) ([#1170](https://github.com/stropdev/strop/issues/1170)).

## Decision

Strop is developed and released by a single maintainer on a 32-core / 47 GiB Linux/WSL workstation with warm Docker BuildKit caches and locally resident verification images (`tauten-cli:v2.0.3`, `tauten-lean:v2.0.3`, `strop-tlc`). Waiting 20–47 minutes per commit on 4-vCPU GitHub Actions runners adds latency without adding coverage.

Effective immediately:

1. **Local BuildKit / Docker Compose is the sole authoritative verification and release gate.**
   - `.github/scripts/release-local.sh qualify` no longer queries GitHub Actions (`gh run list`). Instead, it runs every blocking gate locally on the exact clean committed checkout: release fixtures (`tests/release-*.sh`, `tests/install.sh`), `tauten-gate.sh`, Compose `test` (lint + static/ratchet/mock gates + unit + conformance + 9,328-case Neovim differential + 19 Loom campaigns), Compose `ssh-pythonfree`, Compose `model` (all TLC protocol & mutant configs), and Compose `proofs` (`cargo-tauten proofs` offline).
   - `.github/workflows/ci.yml` becomes `workflow_dispatch`-only so pushes and release commits to `main` never queue behind slow hosted runners. Scheduled `nightly.yml` and `fuzz.yml` remain unattended background monitors.
2. **Eliminate single-core and duplicate-compile waste while preserving 100% of test coverage.**
   - `strop-syntax` unit/property tests share one immutable compiled `Queries` cache via `OnceLock` instead of recompiling all `.scm` grammars ~12,000+ times per run while keeping a fresh `Highlighter`/`Parser`/`Tree` for every incremental-vs-fresh check (~397s → ~3s).
   - Local Compose `test` defaults to `LANES="lint unit-differential loom"`, overlapping the Neovim differential with workspace unit tests, and includes `gate-levels.py`, `engine-ratchets.py`, `test_mock_compare.py`, and `mock-compare.py gate` so local Compose has zero gate drift.
   - `differential` and `acceptance` lift their worker cap from 8 to 24 (overridable via `STROP_DIFF_WORKERS`), and `strop-server`'s Neovim oracle table loop runs concurrently across up to 16 threads.
   - `ssh-pythonfree` copies already-compiled musl `strop`, `remote_ssh`, and `ssh_exec` binaries from `test` into the Python-free OpenSSH image instead of compiling the workspace a second time.
3. **Parallelize TLC model checking and wire-log validation.**
   - `models/check.sh` runs configs concurrently via `TLC_JOBS` (default 4 on ≥8 cores, `TLC_WORKERS=8`), exposed as the cached Compose `model` service.
   - `models/validate_trace.py` and `models/validate_detach_trace.py` validate logs concurrently via `ThreadPoolExecutor` (`--jobs`) and run inside a single `strop-tlc` container (`python3` in `models/Dockerfile`) rather than spawning ~112 serial Docker/JVM containers.
4. **Containerize packaged-binary verification and streamline release publication.**
   - `tests/packaged-binary.sh` runs the prebuilt test binaries from `test` inside Compose against the extracted static musl tarball binary (zero host `target/` creation, zero host `cargo`/`nvim` requirement).
   - Advisory `strop-dev bench` runs move from blocking `package` to on-demand `release-local.sh bench <x.y.z>` (matching `measure`).
   - `release-local.sh publish <x.y.z>` verifies the clean checkout, remote tag, and qualified bundle ID, publishes the GitHub release directly from the qualified bundle (eliminating the redundant `draft` → download → `cmp` → `edit` round-trip while keeping `draft` available on demand), and runs `verify` against the live public catalog and `install.sh`.
