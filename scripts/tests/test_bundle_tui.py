"""Tests that the bundle carries the terminal interface, signed as its own
client (run by `make test`, `python3 -m unittest discover -s scripts/tests`).

The TUI is a client of the core like the app and the CLI: it has its own
signing identifier (`eu.nicemailer.tui`), which the core maps to
`Source::Tui` (`crates/nm-daemon/src/signing.rs`) and accepts in the
verification requirement of its socket (docs/app-bundle.md, "Client
verification"). These tests pin the three places that must agree:
`scripts/make-bundle.sh` (build, copy, sign), `scripts/check-signature.sh`
(check), and the core's mapping.
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
MAKE_BUNDLE = (ROOT / "scripts" / "make-bundle.sh").read_text(encoding="utf-8")
CHECK_SIGNATURE = (ROOT / "scripts" / "check-signature.sh").read_text(encoding="utf-8")
SIGNING_RS = (ROOT / "crates" / "nm-daemon" / "src" / "signing.rs").read_text(encoding="utf-8")
NM_SIGNING_RS = (ROOT / "crates" / "nm-signing" / "src" / "lib.rs").read_text(encoding="utf-8")
RIGHTS_RS = (ROOT / "crates" / "nm-daemon" / "src" / "rights.rs").read_text(encoding="utf-8")
APP_BUNDLE_MD = (ROOT / "docs" / "app-bundle.md").read_text(encoding="utf-8")

IDENT = "eu.nicemailer.tui"


class BundleTuiTest(unittest.TestCase):
    def test_make_bundle_builds_copies_and_signs_the_tui(self):
        self.assertIn("--bin nicemailer-tui", MAKE_BUNDLE, "make-bundle.sh must build nicemailer-tui")
        self.assertRegex(MAKE_BUNDLE, r'cp .*nicemailer-tui.*Contents/Helpers/', "the TUI is copied into Helpers")
        self.assertRegex(
            MAKE_BUNDLE,
            r'--identifier ' + re.escape(IDENT) + r'\s+\\\n\s+--options runtime.*nicemailer-tui',
            "the TUI is signed with its identifier, hardened runtime",
        )

    def test_check_signature_checks_the_tui(self):
        self.assertIn(f"Contents/Helpers/nicemailer-tui {IDENT}", CHECK_SIGNATURE)

    def test_the_core_maps_the_tui_identifier_to_its_source(self):
        self.assertIn(f'pub const TUI_IDENTIFIER: &str = "{IDENT}"', NM_SIGNING_RS)
        self.assertIn("TUI_IDENTIFIER => Source::Tui", SIGNING_RS)
        # The TUI is one of the identifiers the core's socket accepts, and
        # has the rights of a user client (rights.rs).
        self.assertRegex(NM_SIGNING_RS, r"CLIENT_IDENTIFIERS.*TUI_IDENTIFIER")
        self.assertIn("Source::Tui", RIGHTS_RS)

    def test_the_verification_requirement_accepts_the_tui(self):
        self.assertIn(f'identifier "{IDENT}"', APP_BUNDLE_MD)

    def test_the_docs_name_the_tui_in_the_bundle(self):
        self.assertIn("Helpers/nicemailer-tui", APP_BUNDLE_MD)
        self.assertIn(f"| `Contents/Helpers/nicemailer-tui` | `{IDENT}` |", APP_BUNDLE_MD)


if __name__ == "__main__":
    unittest.main()
