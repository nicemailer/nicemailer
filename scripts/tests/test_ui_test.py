"""Tests of scripts/ui_test.py, the player of the UI scenarios (run by
`make test`): what decides on its own, without an app nor a core.

Run alone: python3 -m unittest scripts.tests.test_ui_test (from the root),
or python3 -m unittest discover -s scripts/tests
"""

import importlib.util
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
spec = importlib.util.spec_from_file_location("ui_test", ROOT / "scripts" / "ui_test.py")
ui_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui_test)


class Jobs(unittest.TestCase):
    def test_leaves_the_mac_usable(self):
        self.assertEqual(ui_test.default_jobs(10), 6)
        self.assertEqual(ui_test.default_jobs(8), 4)
        # At most six, however large the Mac; at least one.
        self.assertEqual(ui_test.default_jobs(24), 6)
        self.assertEqual(ui_test.default_jobs(1), 1)
        self.assertEqual(ui_test.default_jobs(None), 1)


class Config(unittest.TestCase):
    def test_export_directory_goes_in_the_ui_table(self):
        text = ui_test.with_export_directory("[ui]\ntext_size = 12\n\n[ai]\nmodel = 'x'\n", "/d/exports")
        self.assertEqual(text, '[ui]\nexport_directory = "/d/exports"\ntext_size = 12\n\n[ai]\nmodel = \'x\'\n')

    def test_a_ui_table_is_added_when_there_is_none(self):
        text = ui_test.with_export_directory("[ai]\nmodel = 'x'\n", "/d/exports")
        self.assertTrue(text.endswith('\n[ui]\nexport_directory = "/d/exports"\n'), text)


class Order(unittest.TestCase):
    def test_longest_first_then_by_size_then_by_name(self):
        # `new` was never timed: 4,000 bytes count for 4 seconds.
        order = ui_test.longest_first(["b", "new", "a", "long"], {"long": 50, "a": 1, "b": 1}, {"new": 4000})
        self.assertEqual(order, ["long", "new", "a", "b"])


class Scenarios(unittest.TestCase):
    def test_a_bare_name_is_looked_up_and_a_missing_one_refused(self):
        self.assertEqual(ui_test.find_scenario("thread.uiscript").name, "thread.uiscript")
        self.assertIsNone(ui_test.find_scenario("no-such-scenario.uiscript"))


class Clone(unittest.TestCase):
    def test_a_copy_is_whole_and_changes_alone(self):
        with tempfile.TemporaryDirectory() as root:
            source, copy = Path(root) / "source", Path(root) / "copy"
            (source / "sub").mkdir(parents=True)
            (source / "sub" / "file").write_text("one")
            ui_test.clone(source, copy)
            (copy / "sub" / "file").write_text("two")
            self.assertEqual((source / "sub" / "file").read_text(), "one")
            self.assertEqual((copy / "sub" / "file").read_text(), "two")


class Templates(unittest.TestCase):
    def test_made_once_for_every_thread_that_asks(self):
        made, ready = [], threading.Barrier(4)

        def make(key):
            made.append(key)
            return key * 2

        once = ui_test.Once(make)
        got = []

        def ask():
            ready.wait()
            got.append(once.get(21))

        threads = [threading.Thread(target=ask) for _ in range(4)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertEqual((made, got), ([21], [42] * 4))

    def test_a_failure_reaches_every_waiter(self):
        def make(_):
            raise ui_test.SetupError("no core")

        once = ui_test.Once(make)
        for _ in range(2):
            with self.assertRaises(ui_test.SetupError):
                once.get(1)


if __name__ == "__main__":
    unittest.main()
