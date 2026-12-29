---
rfc: "2026-11-03-local-linux-release"
title: "Local Linux and WSL release procedure"
status: "accepted"
implementation: "complete"
authors: ["tknawara"]
created: "2026-11-03"
updated: "2026-12-29"
issue: "https://github.com/stropdev/strop/issues/174"
milestone: "v0.47.2"
supersedes: ["2026-09-13-distribution-and-wsl-onboarding"]
superseded_by: []
blocked_on: []
legacy_id: "0079"
---

# RFC: Local Linux and WSL release procedure

v0.47.2 switched publication to the locally qualified x86_64-unknown-linux-musl tarball, checksum and GitHub catalog; hosted release builds, macOS/arm64 artifacts and new Cargo/Homebrew packages stopped. The procedure is still implemented by .github/scripts/release-local.sh; 0086 retired its completion freeze and 0108 made packaging run qualification itself. The release script attaches the tarball, checksum and catalog; it sends the notes as the release body. There is no completion-report asset or separate hosted release workflow.

[Tracking issue #174](https://github.com/stropdev/strop/issues/174) · [Published v0.47.2](https://github.com/stropdev/strop/releases/tag/v0.47.2) · [Original record](https://github.com/stropdev/strop/blob/eec2a0e7fe62bb75461d6d779c9dea514a80a4f9/plans/0079-local-linux-release.md).

Supersedes: [0062](2026-09-13-distribution-and-wsl-onboarding.md).

---

**Historical design.** The original text follows; its status lines and future work are not the current disposition.

Status: owner-approved release-model cutover for 0.47.2. This supersedes the
hosted publication parts of 0002 §5 and the multi-platform release promises in
later historical plans. Those plans remain implementation history, not current
publication instructions.

## Scope

The supported prebuilt target is `x86_64-unknown-linux-musl`, covering Linux and
WSL2 on x86_64. Linux aarch64, macOS and native Windows binaries are not produced
or verified by the release process. Existing releases remain available; a new
catalog advertises only artifacts actually built for that release.

Distribution is a checksummed GitHub release tarball plus `catalog.json`. The
catalog remains the contract for `install.sh`, `strop update`, remote worker
selection and strop.dev. crates.io and Homebrew are historical installation
channels and receive no new versions under this model.

The one exception is the Windows window (#382, amendment 2026-12-20): a separate,
optional `strop-gui-<x.y.z>-x86_64-pc-windows-msvc.zip` with a `.sha256`, unsigned,
attached to the same GitHub release. It is built from the tag by the dispatch-only
`gui-release` workflow on a Windows runner (the maintainer's machine cannot build
Windows binaries, D-051), not locally. It is outside `catalog.json`, `install.sh`,
`strop update` and the bundle id.

## Local qualification

Releases are built and qualified on the maintainer's Linux/WSL workstation with
Docker BuildKit. GitHub Actions does not rebuild or publish the release. The
routine local gate is:

1. The changed feature's real UI/CLI smoke.
2. `.github/scripts/release-local.sh package <x.y.z>`. It first runs
   `qualify` on the same checkout: an exact clean committed tree whose
   workspace version matches, a green GitHub `ci` run for HEAD, a passing
   check of recorded Linux mutation outcomes (below), `sh tests/release-catalog.sh`, `sh tests/release-candidate.sh`,
   `sh tests/install.sh` and the Compose `test` and `proofs` gates.
   Only then does it build through Compose into a fresh candidate directory
   under `dist/v<x.y.z>/<full-commit>/` and run checksum, static-link, version, headless-parse
   and the find/search/symbols/history budgets (0093 §7, 0099 §7, 0101 §5.1)
   against the extracted shipping binary. `qualify` alone runs the gates
   without packaging.

*2026-11-17 (plan 0108 D3):* `package` used to trust that `qualify` had been
run; it now runs it itself, so no artifact is built from an unqualified
commit and no receipt file is needed. The TLC `model` lane is deleted.
BuildKit caches are performance state, never qualification evidence.

*2026-12-27 ([#1112](https://github.com/stropdev/strop/issues/1112)):*
Before Compose, `qualify` runs `python3 -B .github/scripts/check_mutations.py`.
Neither qualification nor packaging starts `cargo-mutants`. The hosted `mutants.yml`
workflow records whole Linux crates for 14 days. It checks every shard against the
union's full selection, then publishes outcomes even if the survivor list needs a
correction. File-filtered and pull-request runs never count. The release reads only
checksum-verified artifacts from scheduled or dispatched `main` runs at HEAD or
an ancestor. For each opted-in crate it takes the newest matching inputs (including
tests, fixtures, workspace dependencies, lockfile, toolchain and runner settings),
then applies the **current** strict or ratchet policy including stale counts. A
failing match cannot be replaced by an older pass. A list or judge change alone
needs no new run. Missing, expired, incomplete, changed or failing results block
release and name the crates to dispatch on `main`. This does not replace the local
Lean gate or any of its mutant calibrations.

*2026-11-21 ([#252](https://github.com/stropdev/strop/issues/252)):*
The same version can have multiple candidate commits. `package` never adopts
an existing tarball, even one with a matching sidecar. After the shipping
binary passes, the script atomically renames `.building` to a bundle ID derived
from the commit and the checksums of the archive, sidecar, catalog and notes.
It prints the resulting directory. Old version-only outputs and other commits'
bundles are untouched. To retry the **same** candidate, first move its entire
`dist/v<x.y.z>/<full-commit>/` directory aside, including any partial build.
Keep the path and contents together if archiving a qualified bundle.

*2026-11-29 (owner decision):* timing on the release workstation is shared
with other work and cannot give precise numbers, so the benchmark budgets no
longer stop `package`. Every scenario still runs against the extracted
shipping binary and prints its percentiles; a scenario past its budget is
listed at the end. The releaser runs the previous release's binary on the
same scenarios, interleaved, and ships when the new one is better overall at
about p90. Correctness gates (checksum, static link, version, headless parse,
`qualify`) still block.

*2026-12-09 ([#462](https://github.com/stropdev/strop/issues/462)):*
`package` records two measurements next to the tarball, in the qualified
directory: `size-by-crate.txt` (the bytes of the unstripped binary by owning
crate from `nm`, with the tree-sitter runtime and grammar tables as their own
row, then the sections from `size -A`) and `native-build-times.txt` (the cold
build, with no cache mounts, of `libgit2-sys`, `strop-terminal` and
`strop-syntax`: compile and run of the build script and compile of the crate,
from `cargo --timings`, then the slowest build scripts). The unstripped
`strop.unstripped` they were read from is kept there too. Cold times come from
a separate cold build, not from the shipped one. They are advisory: neither
file is in the bundle id, nothing publishes them, and no size or time gate
fails a release. `.github/scripts/binary-report.py` makes both;
`tests/binary-report.sh` checks the attribution on fixtures.

## Publication

`.github/scripts/release-local.sh` implements `qualify`, `package`, `draft`,
`publish` and `verify`. Publication uses the exact local bytes:

1. Push the qualified commit and immutable `v<x.y.z>` tag.
2. `draft` checks the clean HEAD against the remote tag, resolves its qualified
   bundle and checks the bytes against the bundle ID. It uploads the tarball,
   sidecar and catalog, and uses the notes as the release body.
3. Review the draft assets and notes. `publish` repeats the source and bundle
   checks, then downloads the draft's assets and compares their names and
   contents and the release body to the local bundle before marking the draft
   public and latest. Neither promotion step rebuilds or replaces assets.
   After `draft`, `release-local.sh gui` finds the successful `gui-release` run for
   the tagged commit (`gh workflow run gui-release.yml --ref v<x.y.z> -f ref=v<x.y.z>`
   starts one), downloads its artifact, checks the checksum and attaches the zip
   and `.sha256` to the draft. `publish` then also compares those two assets with
   the downloaded copies. A clean Windows 11 run of the checklist in #382 gates
   announcing it.
4. `verify` compares the public catalog to the local artifact facts and installs
   the public tarball into a fresh directory. Both catalogs must name product
   `strop` and the schema number the verifier knows; every other field must
   match except `published_at` — same version, tag and artifacts, no extra
   keys. Publication time is not an artifact fact
   ([#257](https://github.com/stropdev/strop/issues/257)).
5. Vendor `CHANGELOG.md` and `install.sh` into `stropdev/stropdev.github.io`,
   rebuild its changelog, push, and dispatch `rebuild` when needed. Fetch
   strop.dev and confirm the new version, changelog and installer.

`.github/workflows/release.yml` is dispatch-only policy guidance with read-only
permissions. A green documentation workflow is not release evidence. A release
is complete only when the public GitHub assets, catalog-driven installation and
website all prove the new version.

*2026-12-29 ([#1196](https://github.com/stropdev/strop/issues/1196), [2026-12-29-local-first-buildkit-flow](2026-12-29-local-first-buildkit-flow.md)):*
Local BuildKit/Compose is the sole authoritative qualification gate; `qualify`
no longer waits on GitHub Actions `ci.yml` and instead runs `tauten-gate.sh`,
Compose `test` (`lint unit-differential loom` plus static/ratchet/mock gates),
Compose `ssh-pythonfree`, Compose `model`, Compose `proofs`, and the release
fixtures directly. `tests/packaged-binary.sh` runs inside Compose without
touching host `target/`. Advisory `strop-dev bench` scenarios live under
`release-local.sh bench <x.y.z>`, and `release-local.sh publish <x.y.z>`
publishes the qualified bundle directly and verifies live public installation.
