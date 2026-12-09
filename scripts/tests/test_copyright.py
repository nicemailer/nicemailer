"""Tests of scripts/copyright.py (run by `make test`): the copyright that
Info.plist gives the About panel, read from the README.

Run alone: python3 -m unittest discover -s scripts/tests
"""

import importlib.util
import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "copyright.py"
spec = importlib.util.spec_from_file_location("copyright_script", SCRIPT)
copyright_script = importlib.util.module_from_spec(spec)
spec.loader.exec_module(copyright_script)


class CopyrightLineTests(unittest.TestCase):
    def test_the_licence_sentence_gives_the_holder(self):
        readme = "## License\n\nNiceMailer is free software. Copyright (C) 2026 Jane Doe.\n"
        self.assertEqual(copyright_script.copyright_line(readme), "Copyright © 2026 Jane Doe")

    def test_a_range_of_years_and_accents_are_kept(self):
        readme = "Copyright (C) 2026-2027 Zoé Exemple\n"
        self.assertEqual(copyright_script.copyright_line(readme), "Copyright © 2026-2027 Zoé Exemple")

    def test_without_the_line_there_is_none(self):
        self.assertIsNone(copyright_script.copyright_line("# NiceMailer\n\nNo licence here.\n"))
        # A bare "Copyright" without a year is not taken.
        self.assertIsNone(copyright_script.copyright_line("Copyright (C) Jane Doe.\n"))

    def test_the_repository_readme_has_one(self):
        # make-bundle.sh stops without it: checked here before a release.
        out = subprocess.run([sys.executable, str(SCRIPT)], capture_output=True, text=True, check=True)
        self.assertRegex(out.stdout.strip(), r"^Copyright © \d{4} \S")


if __name__ == "__main__":
    unittest.main()
