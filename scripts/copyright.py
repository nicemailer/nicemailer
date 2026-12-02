#!/usr/bin/env python3
"""Prints the copyright of NiceMailer, read from the README.

`scripts/make-bundle.sh` writes it in Info.plist (`NSHumanReadableCopyright`),
which AppKit's About panel shows under the credits (`docs/app-bundle.md`,
"About"). The README's licence section is the only place that holds the
owner's name (CLAUDE.md, "Personal data"), so the bundle reads it there
rather than repeating it.

The line looks like `Copyright (C) 2026 Jane Doe.`; this prints
`Copyright © 2026 Jane Doe`, the form macOS apps show. Without such a line
it exits with an error: a bundle without its copyright must not be built.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The year (or a range of years), then the holder up to the final full stop.
PATTERN = re.compile(r"Copyright \((?:C|c)\) (\d{4}(?:[-–]\d{4})?) ([^.\n]+?)\.?\s*$", re.MULTILINE)


def copyright_line(readme: str) -> str | None:
    """The copyright of a README's text, as the About panel shows it."""
    match = PATTERN.search(readme)
    if match is None:
        return None
    return f"Copyright © {match.group(1)} {match.group(2).strip()}"


def main() -> int:
    line = copyright_line((ROOT / "README.md").read_text(encoding="utf-8"))
    if line is None:
        print("copyright.py: no 'Copyright (C) YEAR NAME.' line in README.md", file=sys.stderr)
        return 1
    print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
