"""The parallel player of the Rust tests (scripts/cargo_test.py)."""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import cargo_test


def artifact(name, executable, test=True):
    return json.dumps({"reason": "compiler-artifact", "manifest_path": "/w/crates/nm-store/Cargo.toml",
                       "target": {"name": name}, "profile": {"test": test}, "executable": executable})


class CargoTestTests(unittest.TestCase):
    def test_only_the_test_programs_are_run_in_their_crate(self):
        messages = "\n".join([
            "   Compiling nm-store", artifact("files", "/t/files-1"), artifact("nm_store", None),
            artifact("nicemailer", "/t/nicemailer", test=False), json.dumps({"reason": "build-finished", "success": True})])
        self.assertEqual(cargo_test.programs(messages), [("nm-store/files", "/t/files-1", Path("/w/crates/nm-store"))])

    def test_the_longest_and_the_unknown_start_first(self):
        found = [("a", "", None), ("b", "", None), ("new", "", None)]
        self.assertEqual([p[0] for p in cargo_test.longest_first(found, {"a": 1, "b": 9})], ["new", "b", "a"])

    def test_the_results_of_an_output_add_up(self):
        output = ("test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured\n"
                  "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured\n")
        self.assertEqual(cargo_test.counts(output), [5, 1, 1])
        self.assertEqual(cargo_test.counts("error: could not start"), [0, 0, 0])


if __name__ == "__main__":
    unittest.main()
