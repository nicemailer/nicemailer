"""Tests of scripts/architectures.sh (run by `make test`).

The script names each architecture of NiceMailer where it appears: the
Rust target, the files of a release and the appcast (docs/app-bundle.md,
"Architectures"). Its functions are called here from bash, as
scripts/make-bundle.sh and scripts/make-release.sh call them.

Why: the appcast of Apple Silicon must keep the name appcast.xml. The apps
already installed read it at the URL compiled into them (SUFeedURL); under
another name, they would never see an update again. And an Intel app must
never read it: it would be offered the Apple Silicon app, which does not
run on its Mac.

Run alone: python3 -m unittest scripts.tests.test_architectures (from the
root), or python3 -m unittest discover -s scripts/tests
"""

import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
ARCHITECTURES = ROOT / "scripts" / "architectures.sh"


def call(function, *args):
    """Runs `function args…` after sourcing the script, under the options
    the build scripts use; returns (exit code, stdout, stderr)."""
    script = 'set -euo pipefail; . "$1"; shift; "$@"'
    result = subprocess.run(
        ["/bin/bash", "-c", script, "bash", str(ARCHITECTURES), function, *args],
        capture_output=True, text=True)
    return result.returncode, result.stdout.strip(), result.stderr.strip()


def architectures():
    """The value of $ARCHITECTURES: every architecture a release builds."""
    result = subprocess.run(
        ["/bin/bash", "-c", '. "$1"; echo "$ARCHITECTURES"', "bash", str(ARCHITECTURES)],
        capture_output=True, text=True, check=True)
    return result.stdout.split()


class Names(unittest.TestCase):
    def test_a_release_builds_both_architectures(self):
        self.assertEqual(architectures(), ["arm64", "x86_64"])

    def test_apple_silicon_keeps_the_appcast_of_the_installed_apps(self):
        self.assertEqual(call("arch_appcast", "arm64"), (0, "appcast.xml", ""))

    def test_intel_has_its_own_appcast(self):
        self.assertEqual(call("arch_appcast", "x86_64"), (0, "appcast-intel.xml", ""))

    def test_labels_are_the_names_users_know(self):
        self.assertEqual(call("arch_label", "arm64")[1], "AppleSilicon")
        self.assertEqual(call("arch_label", "x86_64")[1], "Intel")

    def test_rust_targets(self):
        self.assertEqual(call("arch_rust_target", "arm64")[1], "aarch64-apple-darwin")
        self.assertEqual(call("arch_rust_target", "x86_64")[1], "x86_64-apple-darwin")

    def test_an_unknown_architecture_is_refused_by_every_function(self):
        for function in ("arch_check", "arch_label", "arch_appcast", "arch_rust_target"):
            for arch in ("", "aarch64", "universal", "x86_64 arm64"):
                with self.subTest(function=function, arch=arch):
                    code, out, err = call(function, arch)
                    self.assertNotEqual(code, 0)
                    self.assertEqual(out, "")
                    self.assertIn("Unknown architecture", err)

    def test_the_rust_targets_are_the_ones_of_the_toolchain_file(self):
        # rustup installs the targets of rust-toolchain.toml: a target named
        # here and missing there would fail every Intel build on a new Mac.
        toolchain = (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
        for arch in architectures():
            with self.subTest(arch=arch):
                self.assertIn(f'"{call("arch_rust_target", arch)[1]}"', toolchain)


class HostRust(unittest.TestCase):
    def test_the_native_target_is_always_there(self):
        # The Mac that builds always has the standard library of its own
        # architecture, whatever installed Rust.
        host = subprocess.run(["uname", "-m"], capture_output=True, text=True).stdout.strip()
        code, _, err = call("arch_check_rust", host)
        self.assertEqual(code, 0, err)


if __name__ == "__main__":
    unittest.main()
