#!/usr/bin/env python3
"""`cargo test` on the whole workspace, several test programs at a time.

Cargo builds one program per tests/*.rs file and per crate, a hundred here,
and runs them one after the other: only the tests of a same program run
side by side. They share nothing (each makes its own directory, core and
keychain), so this script has cargo build them all, then runs several at
once, the longest first. The tests of the documentation, which cargo alone
knows how to build, run meanwhile.

Same tests, same result as `cargo test`; for one test or one crate, use
cargo itself.

Usage: scripts/cargo_test.py [-j JOBS]     (default: a third of the cores,
4 at most; CARGO_TEST_JOBS)
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# How long each program took last time, to start with the longest.
TIMES = ROOT / "target" / "cargo-test-times.json"
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", re.M)


def default_jobs():
    return int(os.environ.get("CARGO_TEST_JOBS") or max(1, min(4, (os.cpu_count() or 1) // 3)))


def programs(messages):
    """The test programs in cargo's JSON messages (one a line): name, path,
    directory of the crate, where cargo runs them."""
    found = []
    for line in messages.splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") != "compiler-artifact" or not message.get("executable"):
            continue
        if not message["profile"]["test"]:
            continue  # A program the tests start (the core, the CLI).
        crate = Path(message["manifest_path"]).parent
        found.append(("%s/%s" % (crate.name, message["target"]["name"]), message["executable"], crate))
    return found


def longest_first(found, times):
    """A program never timed starts first: it may be long."""
    return sorted(found, key=lambda p: -times.get(p[0], float("inf")))


def run(name, command, cwd):
    # What cargo itself gives to the programs it runs.
    env = dict(os.environ, CARGO_MANIFEST_DIR=str(cwd), CARGO=os.environ.get("CARGO", "cargo"))
    began = time.time()
    done = subprocess.run(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, errors="replace")
    return name, done.returncode, done.stdout, time.time() - began


def counts(output):
    """Passed, failed and ignored, over every result line of the output."""
    return [sum(int(n) for n in column) for column in zip(*RESULT.findall(output))] or [0, 0, 0]


def main():
    parser = argparse.ArgumentParser(description="cargo test, several test programs at a time")
    parser.add_argument("-j", "--jobs", type=int, default=default_jobs())
    options = parser.parse_args()

    # The errors of the compiler go to the terminal as usual.
    build = subprocess.run(["cargo", "test", "--no-run", "--message-format=json-render-diagnostics"],
                           cwd=ROOT, stdout=subprocess.PIPE, text=True)
    if build.returncode:
        return build.returncode
    try:
        times = json.loads(TIMES.read_text())
    except (OSError, ValueError):
        times = {}

    began = time.time()
    total, failed = [0, 0, 0], []
    found = longest_first(programs(build.stdout), times)
    if not found:
        print("no test program: cargo's messages were not understood")
        return 1
    with ThreadPoolExecutor(max_workers=max(1, options.jobs)) as pool:
        waiting = [pool.submit(run, "documentation", ["cargo", "test", "--doc", "--quiet"], ROOT)]
        waiting += [pool.submit(run, name, [path], crate) for name, path, crate in found]
        for future in as_completed(waiting):
            name, code, output, seconds = future.result()
            times[name] = round(seconds, 2)
            passed = counts(output)
            total = [a + b for a, b in zip(total, passed)]
            if code:
                failed.append(name)
                print("FAIL %s (%.1f s)\n%s" % (name, seconds, output), flush=True)
            elif seconds > 5:
                print("ok   %s: %d tests (%.1f s)" % (name, passed[0], seconds), flush=True)
    TIMES.write_text(json.dumps(times, indent=1, sort_keys=True))
    print("%d Rust tests passed, %d failed, %d ignored, in %d programs, %.0f s, %d at a time"
          % (*total, len(found), time.time() - began, options.jobs))
    if failed:
        print("failed: " + ", ".join(sorted(failed)))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
