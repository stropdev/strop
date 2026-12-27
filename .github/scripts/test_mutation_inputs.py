#!/usr/bin/env python3
"""Run with python3 .github/scripts/test_mutation_inputs.py. No builds or downloads."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from mutation_inputs import digests


TOOLS = {"cargo-mutants": "27.1.0", "rust": "1.98.0", "settings": "1"}
SCANNERS = {"strop-bridge", "strop-fs-io"}
CONSUMERS = {"strop-engine", "strop-editor"}
ALL = CONSUMERS | SCANNERS | {"kernel"}


class MutationInputs(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "workspace"
        self.root.mkdir()
        env = patch.dict(os.environ, {
            "HOME": tmp.name, "CARGO_HOME": tmp.name + "/cargo",
            "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        })
        env.start()
        self.addCleanup(env.stop)
        self.git("init", "-q")
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n'
                   'exclude = ["crates/strop-gui"]\nresolver = "2"\n')
        self.write("Cargo.lock", "version = 3\n")
        self.crate("kernel", "kernel", "strict")
        self.crate("helper", "helper", None, '[build-dependencies]\nkernel = { path = "../kernel" }')
        self.crate("engine", "strop-engine", "ratchet",
                   '[dependencies]\nrenamed = { package = "helper", path = "../helper", optional = true }')
        self.crate("strop", "strop-editor", "ratchet",
                   '[dev-dependencies]\nstrop-engine = { path = "../engine" }')
        self.crate("bridge", "strop-bridge", "ratchet")
        self.crate("fs-io", "strop-fs-io", "ratchet")
        self.crate("strop-gui", "strop-gui", "ratchet", "[workspace]")
        self.git("add", ".")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True)

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def crate(self, folder, name, policy, dependencies=""):
        manifest = f'[package]\nname = "{name}"\nversion = "1.0.0"\nedition = "2021"\n{dependencies}\n'
        if policy:
            manifest += f'[package.metadata.tauten]\nmutants = "{policy}"\n'
        self.write(f"crates/{folder}/Cargo.toml", manifest)
        self.write(f"crates/{folder}/src/lib.rs", "")

    def check_change(self, path, expected, text="new input"):
        before = digests(self.root, TOOLS)
        self.write(path, text)
        self.git("add", path)
        after = digests(self.root, TOOLS)
        self.assertEqual({n for n in before if before[n] != after[n]}, expected, path)

    def test_only_opted_in_packages_and_stable_keys_across_checkouts(self):
        before = digests(self.root, TOOLS)
        self.assertEqual(set(before), ALL)
        for digest in before.values():
            self.assertRegex(digest, r"^[0-9a-f]{64}$")
        self.root = self.root.rename(self.root.with_name("another checkout"))
        self.assertEqual(digests(str(self.root), dict(reversed(TOOLS.items()))), before)
        changed = digests(self.root, dict(TOOLS, settings="2"))
        self.assertTrue(all(changed[n] != before[n] for n in ALL))

    def test_transitive_inputs_without_invalidating_unrelated_crates(self):
        self.check_change("crates/kernel/src/lib.rs", ALL)
        self.check_change("crates/kernel/tests/data.bin", CONSUMERS | {"kernel"})
        self.check_change("crates/helper/vendor/native.tar.gz", CONSUMERS)
        self.check_change("crates/helper/build.rs", CONSUMERS | SCANNERS)
        self.check_change("crates/strop/tests/a fixture.txt", {"strop-editor"})
        path = "crates/engine/Cargo.toml"
        self.check_change(path, CONSUMERS, (self.root / path).read_text() + 'mutant-test-args = ["--lib"]\n')

    def test_non_cargo_fixtures_and_sibling_source_scans(self):
        self.check_change("docs/vim-compat.md", CONSUMERS)
        self.check_change("crates/strop-gui/tests/keys.json", {"strop-editor"})
        self.check_change("crates/strop-gui/src/palette.rs", {"strop-editor"} | SCANNERS)

    def test_shared_inputs(self):
        self.check_change("Cargo.lock", ALL, "version = 3\n# changed\n")
        self.check_change("Cargo.toml", ALL, (self.root / "Cargo.toml").read_text() + "# changed\n")
        self.check_change(".cargo/config.toml", ALL, '[build]\nrustflags = ["--cfg", "test"]\n')
        self.check_change(".cargo/mutants.toml", ALL)
        self.check_change("fixtures/common", ALL)

    def test_list_judge_and_build_products_are_not_inputs(self):
        before = digests(self.root, TOOLS)
        for path in ("tauten-mutants.json", ".github/scripts/mutants.py", ".github/scripts/test_mutants.py",
                     "docs/specs/decisions.md", "crates/kernel/target/generated.rs",
                     "tests/release-candidate.sh"):
            self.write(path, "changed")
        self.git("add", ".")
        self.write("crates/kernel/src/untracked.rs", "not in the checkout")
        self.assertEqual(digests(self.root, TOOLS), before)

    def test_workspace_version_bump_does_not_invalidate_crates(self):
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n'
                   'exclude = ["crates/strop-gui"]\nresolver = "2"\n\n'
                   '[workspace.package]\nversion = "0.83.0"\nedition = "2021"\n')
        self.write("Cargo.lock", 'version = 3\n\n'
                   '[[package]]\nname = "kernel"\nversion = "0.83.0"\n\n'
                   '[[package]]\nname = "ext"\nversion = "1.0.0"\nsource = "registry+https://example"\n')
        self.git("add", "Cargo.toml", "Cargo.lock")
        before = digests(self.root, TOOLS)
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n'
                   'exclude = ["crates/strop-gui"]\nresolver = "2"\n\n'
                   '[workspace.package]\nversion = "0.84.0"\nedition = "2021"\n')
        self.write("Cargo.lock", 'version = 3\n\n'
                   '[[package]]\nname = "kernel"\nversion = "0.84.0"\n\n'
                   '[[package]]\nname = "ext"\nversion = "1.0.0"\nsource = "registry+https://example"\n')
        self.git("add", "Cargo.toml", "Cargo.lock")
        self.assertEqual(digests(self.root, TOOLS), before)
        # External dependency version changes still invalidate all crates.
        self.check_change("Cargo.lock", ALL, 'version = 3\n\n'
                          '[[package]]\nname = "kernel"\nversion = "0.84.0"\n\n'
                          '[[package]]\nname = "ext"\nversion = "1.0.1"\nsource = "registry+https://example"\n')

    def test_untracked_lockfile_refused(self):
        self.git("rm", "--cached", "-q", "Cargo.lock")
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            digests(self.root, TOOLS)

    def test_path_dependency_missing_from_metadata_refused(self):
        self.crate("kernel", "kernel", "strict", '[dependencies]\nstrop-gui = { path = "../strop-gui" }')
        self.git("add", ".")
        with self.assertRaisesRegex(ValueError, "kernel.*strop-gui"):
            digests(self.root, TOOLS)

    def test_invalid_policy_refused(self):
        self.crate("kernel", "kernel", "unknown")
        self.git("add", ".")
        with self.assertRaisesRegex(ValueError, "kernel"):
            digests(self.root, TOOLS)


if __name__ == "__main__":
    unittest.main()
