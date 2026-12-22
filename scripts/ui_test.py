#!/usr/bin/env python3
"""Plays the scripted UI tests of the app, several at a time.

Called by scripts/ui-test.sh (`make ui-test`), which builds the binaries
first. See apps/NiceMailer/UITests/README.md for the scenarios.

Each scenario has its own data directory, keychain, core, app and
preferences: nothing is shared, so scenarios can run side by side. The app
never comes to the front and never takes the keyboard.

Making a data directory from nothing is the slow part of the setup (the
generated mail). So it is made once per mailbox size, as a *template*, and
each scenario gets a copy. On APFS the copy is a clone (`clonefile`): the
blocks are shared until one side writes, so it takes about a millisecond
whatever the size. The templates live for one run only: the generated dates
count back from now, and a new core may write another schema, so a template
kept from an earlier run could be wrong without anyone noticing.
"""

import argparse
import concurrent.futures
import ctypes
import json
import os
import queue
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "apps" / "NiceMailer"
SCENARIOS = APP / "UITests"
FIXTURES = SCENARIOS / "fixtures"
OUT = APP / ".build" / "ui-test"
# How long each scenario took last time, beside OUT, which each run empties.
TIMES = APP / ".build" / "ui-test-times.json"

DEFAULT_THREADS = 300
# The app gets this long at most, in seconds.
APP_TIMEOUT = 120
CORE_START_TIMEOUT = 20

# Without settings of its own, a scenario has text sizes of 12 pt: the size
# the layout is written for, so that the widths, heights and line breaks the
# scenarios check do not move with the default sizes (16 and 18 pt), which
# textsize.uiscript checks on its own. And a mail leaves 2 s after ⌘↩, not
# 5: long enough for `z` to take it back, less to wait for "Sent".
DEFAULT_CONFIG = """[ui]
text_size = 12
status_bar_text_size = 12

[compose]
undo_send_seconds = 2
"""


def default_jobs(cpus):
    """Scenarios played at a time: six at most, and never more than 60 % of
    the processors, so that the Mac stays usable meanwhile."""
    return max(1, min(6, (cpus or 1) * 6 // 10))


def with_export_directory(config, directory):
    """`config` (the text of a config.toml) with `ui.export_directory` set,
    in its `[ui]` table when it has one."""
    setting = 'export_directory = "%s"' % directory
    out, placed = [], False
    for line in config.splitlines():
        out.append(line)
        if line.strip() == "[ui]" and not placed:
            out.append(setting)
            placed = True
    if not placed:
        out += ["", "[ui]", setting]
    return "\n".join(out) + "\n"


def longest_first(names, times, sizes):
    """The order to play `names` in: the longest first, so that no long
    scenario starts last and runs alone at the end. A scenario never timed
    is estimated from the size of its script."""
    return sorted(names, key=lambda n: (-times.get(n, sizes.get(n, 0) / 1000), n))


def find_scenario(arg):
    """The path of a scenario named on the command line: a path, or a bare
    name looked up in UITests/. None if there is none: the app would play
    nothing and pass."""
    for path in (Path(arg), SCENARIOS / arg):
        if path.is_file():
            return path.resolve()
    return None


def clone(source, target):
    """Copies the directory `source` to `target`, which must not exist."""
    libc = ctypes.CDLL(None, use_errno=True)
    # int clonefile(const char *src, const char *dst, int flags): copies a
    # whole tree in one call. It fails on a file system without clones.
    if hasattr(libc, "clonefile") and libc.clonefile(os.fsencode(source), os.fsencode(target), 0) == 0:
        return
    shutil.copytree(source, target)


class SetupError(Exception):
    """The environment of a scenario could not be made."""


class Once:
    """A value made by the first thread that asks for it; the others wait."""

    def __init__(self, make):
        self.make = make
        self.lock = threading.Lock()
        self.values = {}

    def get(self, key):
        with self.lock:
            future = self.values.get(key)
            mine = future is None
            if mine:
                future = self.values[key] = concurrent.futures.Future()
        if mine:
            try:
                future.set_result(self.make(key))
            except BaseException as e:  # Given to every waiter.
                future.set_exception(e)
        return future.result()


class Runner:
    def __init__(self, work, binary):
        # Short paths: the socket of a core must stay under 104 characters.
        self.work = work
        self.binary = binary
        release = ROOT / "target" / "release"
        self.cli = release / "nicemailer"
        self.core = release / "nicemailer-core"
        self.mcp = release / "nicemailer-mcp"
        self.templates = Once(self.make_template)
        self.processes = set()
        self.lock = threading.Lock()
        self.stopping = False

    # -- Processes ---------------------------------------------------------

    def start(self, args, **options):
        """Starts a process that `stop_all` ends if the run is interrupted."""
        with self.lock:
            if self.stopping:
                raise SetupError("interrupted")
            process = subprocess.Popen([str(a) for a in args], stdin=subprocess.DEVNULL, **options)
            self.processes.add(process)
        return process

    def end(self, process):
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        with self.lock:
            self.processes.discard(process)

    def stop_all(self):
        with self.lock:
            self.stopping = True
            processes = list(self.processes)
        for process in processes:
            if process.poll() is None:
                process.terminate()

    def run(self, args, env, what):
        """Runs a step of the setup to its end; its failure is an error."""
        process = self.start(args, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        try:
            output, _ = process.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            raise SetupError("%s: no answer after 60 s" % what)
        finally:
            self.end(process)
        if process.returncode != 0:
            raise SetupError("%s: %s" % (what, output.decode(errors="replace").strip()[-500:]))

    # -- Data directories --------------------------------------------------

    def make_template(self, threads):
        """A data directory before anything of a scenario's own: `threads`
        generated conversations, or none (`None`, a first launch)."""
        directory = self.work / ("t%s" % ("0" if threads is None else threads))
        directory.mkdir()
        if threads is not None:
            env = dict(os.environ, NICEMAILER_DATA_DIR=str(directory))
            self.run([self.cli, "seed", "--threads", threads, "--seed", 1], env, "seed")
        (directory / "exports").mkdir()
        # Mailboxes for "Change Mailbox…" (mailbox.uiscript): one of an
        # earlier data format, an early development one, one of a newer
        # version, an empty folder. The app checks and upgrades them.
        early = "CREATE TABLE account (id INTEGER PRIMARY KEY); PRAGMA user_version = 1;"
        old = (ROOT / "crates/nm-store/tests/fixtures/schema_v1.sql").read_text()
        for name, sql in (("old", old), ("early", early), ("newer", "PRAGMA user_version = 99;"), ("empty", None)):
            mailbox = directory / "mailboxes" / name
            mailbox.mkdir(parents=True)
            if sql is not None:
                self.sql(mailbox / "nicemailer.db", sql)
        return directory

    @staticmethod
    def sql(database, script):
        connection = sqlite3.connect(str(database))
        try:
            connection.executescript(script)
            connection.commit()
        finally:
            connection.close()

    def prepare(self, name, directory):
        """Makes the data directory of the scenario `name`, with its own
        files (`fixtures/<name>.<what>`, listed in UITests/README.md)."""

        def own(what):
            path = FIXTURES / ("%s.%s" % (name, what))
            return path if path.exists() else None

        threads = None
        if not own("empty"):
            threads = int(own("seed").read_text()) if own("seed") else DEFAULT_THREADS
        clone(self.templates.get(threads), directory)
        if own("sql") and threads is not None:
            self.sql(directory / "nicemailer.db", own("sql").read_text())
        config = own("config.toml").read_text() if own("config.toml") else DEFAULT_CONFIG
        # The exports go to a directory of the scenario's own, never to
        # ~/Downloads.
        (directory / "config.toml").write_text(with_export_directory(config, directory / "exports"))
        for file in ("accounts.toml", "keymap.toml"):
            if own(file):
                shutil.copyfile(own(file), directory / file)
        if own("themes"):
            (directory / "themes").mkdir(exist_ok=True)
            for theme in own("themes").glob("*.toml"):
                shutil.copyfile(theme, directory / "themes" / theme.name)

    def environment(self, name, directory):
        """What every process of the scenario (core, CLI, app) is given."""
        env = dict(os.environ)
        env.update(
            NICEMAILER_DATA_DIR=str(directory),
            NICEMAILER_CONFIG=str(directory / "config.toml"),
            # Never the login keychain of the Mac: a password or an API key
            # saved there must neither change what a scenario sees nor be
            # used by it.
            NICEMAILER_KEYCHAIN=str(directory / "test.keychain-db"),
            # No request leaves the machine (one-click unsubscribe).
            NICEMAILER_FAKE_NETWORK="1",
            # A theme deleted goes to a Trash of the scenario's own.
            NICEMAILER_TRASH_DIR=str(directory / "Trash"),
        )
        # The AI prompts are answered from a table, or not at all: no
        # provider is ever called.
        env.pop("NICEMAILER_FAKE_AI", None)
        answers = FIXTURES / ("%s.ai.json" % name)
        if answers.exists():
            env["NICEMAILER_FAKE_AI"] = str(answers)
        return env

    def make_keychain(self, env):
        """A keychain unlocked, with no timeout. `create-keychain` does not
        add it to the user's search list."""
        keychain = env["NICEMAILER_KEYCHAIN"]
        for args in (["create-keychain", "-p", "test"], ["unlock-keychain", "-p", "test"], ["set-keychain-settings"]):
            self.run(["/usr/bin/security", *args, keychain], env, args[0])

    def start_core(self, directory, env):
        with open(directory / "core.log", "wb") as log:
            core = self.start([self.core], env=env, stdout=subprocess.DEVNULL, stderr=log)
        deadline = time.monotonic() + CORE_START_TIMEOUT
        while not (directory / "core.sock").exists():
            if core.poll() is not None or time.monotonic() > deadline:
                self.end(core)
                raise SetupError("the core did not start: " + (directory / "core.log").read_text(errors="replace")[-500:])
            time.sleep(0.005)
        return core

    def import_mail(self, name, env):
        """The mail of the account `fixture`, and of a second one, `old`."""
        if any((FIXTURES / ("%s.%s" % (name, w))).exists() for w in ("single-account", "empty")):
            return
        for file, account, address in (
            ("sample.mbox", "fixture", "me@example.com"),
            ("%s.mbox" % name, "fixture", "me@example.com"),
            ("%s.old.mbox" % name, "old", "me@old.example"),
        ):
            if (FIXTURES / file).exists():
                self.run([self.cli, "import-mbox", FIXTURES / file, "--account", account, "--address", address],
                         env, "import of " + file)

    # -- Scenarios ---------------------------------------------------------

    def play(self, script, directory, slot):
        """Plays one scenario; returns what went wrong, or None. `slot`: a
        number no other scenario has at the same time. It places the windows
        of the app: under another one, a window does not see the pointer."""
        name = script.stem
        core = None
        try:
            self.prepare(name, directory)
            env = dict(self.environment(name, directory), NICEMAILER_UI_SLOT=str(slot))
            self.make_keychain(env)
            core = self.start_core(directory, env)
            self.import_mail(name, env)
            return self.play_app(script, env)
        except (SetupError, OSError, ValueError, sqlite3.Error) as e:
            return "setup: %s" % e
        finally:
            if core:
                self.end(core)
            shutil.rmtree(directory, ignore_errors=True)

    def play_app(self, script, env):
        name = script.stem

        def setting(what, default):
            path = FIXTURES / ("%s.%s" % (name, what))
            return path.read_text().strip() if path.exists() else default

        # English and French formats unless the scenario says otherwise, so
        # that expected texts do not depend on the Mac's own settings.
        args = [self.binary, "-AppleLanguages", "(%s)" % setting("language", "en"),
                "-AppleLocale", setting("locale", "fr_FR")]
        env = dict(env, NICEMAILER_CLI=str(self.cli), NICEMAILER_MCP=str(self.mcp),
                   NICEMAILER_UI_SCRIPT=str(script), NICEMAILER_UI_OUT=str(OUT / name))
        log_path = OUT / (name + ".log")
        with open(log_path, "wb") as log:
            app = self.start(args, env=env, stdout=subprocess.DEVNULL, stderr=log)
            try:
                code = app.wait(APP_TIMEOUT)
            except subprocess.TimeoutExpired:
                return "stopped after %d s" % APP_TIMEOUT
            finally:
                self.end(app)
        if code == 0:
            return None
        result = OUT / name / "result.txt"
        lines = result.read_text(errors="replace").splitlines() if result.exists() else []
        failed = [line for line in lines if line.startswith("FAIL ")]
        return "\n".join(failed or log_path.read_text(errors="replace").splitlines()[-5:] or ["exit code %s" % code])


def main():
    parser = argparse.ArgumentParser(description="Plays the scripted UI tests of the app.")
    parser.add_argument("scenarios", nargs="*", help="scenario files or names (default: all)")
    parser.add_argument("-j", "--jobs", type=int, help="scenarios at a time (or UI_TEST_JOBS)",
                        default=int(os.environ.get("UI_TEST_JOBS") or default_jobs(os.cpu_count())))
    options = parser.parse_args()
    if options.jobs < 1:
        parser.error("--jobs: at least 1")
    # NICEMAILER_UI_BIN plays the scenarios with another build of the app,
    # such as the executable of NiceMailer.app (`make bundle`).
    binary = Path(os.environ.get("NICEMAILER_UI_BIN") or APP / ".build/debug/NiceMailer").resolve()

    failures = {}
    scripts = {}
    for arg in options.scenarios or sorted(str(p) for p in SCENARIOS.glob("*.uiscript")):
        path = find_scenario(arg)
        if path:
            scripts[path.stem] = path
        else:
            failures[arg] = "no such scenario"
            print("FAIL %s: no such scenario" % arg)

    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir(parents=True)
    try:
        times = json.loads(TIMES.read_text())
    except (OSError, ValueError):
        times = {}
    order = longest_first(scripts, times, {n: p.stat().st_size for n, p in scripts.items()})

    began = time.monotonic()
    # /tmp, not the long temporary directory of macOS: see `Runner.work`.
    with tempfile.TemporaryDirectory(prefix="nmuit.", dir="/tmp") as work:
        runner = Runner(Path(work), binary)

        slots = queue.SimpleQueue()
        for slot in range(options.jobs):
            slots.put(slot)

        def play(item):
            index, name = item
            slot = slots.get()
            start = time.monotonic()
            try:
                why = runner.play(scripts[name], runner.work / str(index), slot)
            finally:
                slots.put(slot)
            return name, why, time.monotonic() - start

        # An interruption (Ctrl-C, or `kill`) must not leave cores behind.
        signal.signal(signal.SIGTERM, signal.default_int_handler)
        pool = concurrent.futures.ThreadPoolExecutor(options.jobs)
        try:
            for done in concurrent.futures.as_completed([pool.submit(play, i) for i in enumerate(order)]):
                name, why, seconds = done.result()
                print("%s %s (%.1f s)" % ("FAIL" if why else "PASS", name, seconds), flush=True)
                if why:
                    print(why, flush=True)
                    failures[name] = why
                else:
                    times[name] = round(seconds, 2)
        except KeyboardInterrupt:
            print("interrupted", file=sys.stderr)
            return 130
        finally:
            # Nothing is left to stop unless the run was interrupted: the
            # scenarios still waiting then end at once (`Runner.start`).
            runner.stop_all()
            pool.shutdown(wait=True)

    TIMES.write_text(json.dumps(times, indent=1, sort_keys=True) + "\n")
    print("%d scenarios, %d failed, %.0f s, %d at a time"
          % (len(scripts), len(failures), time.monotonic() - began, options.jobs))
    if failures:
        print("Failed: " + " ".join(sorted(failures)))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
