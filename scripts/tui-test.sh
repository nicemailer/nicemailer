#!/usr/bin/env bash
# Runs the scripted scenarios of the TUI (crates/nm-tui/tests/scenarios/*.tuiscript,
# `make tui-test`).
#
# For each scenario: a fresh data directory with fake mail (seed), a core, then
# `nicemailer-tui --script` against that core, drawn into a TestBackend. No real
# terminal is opened and no key is sent to a window the user may be using, so
# the tests can run while someone works.
#
# Usage: scripts/tui-test.sh [scenario.tuiscript...]   (default: all)
# Results and snapshots: target/tui-test/<run>/<scenario>/, the last run also
# at target/tui-test/latest.
#
# Nothing is deleted (specifications/tui.md, section 11: never a deletion
# from a variable): each run writes into a directory of its own, and the
# temporary data directories are fresh ones made by mktemp in /tmp, which
# macOS empties by itself.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/target/tui-test"
OUT=$(mktemp -d "$ROOT/target/tui-test/run-$(date +%Y%m%d-%H%M%S).XXXX")
ln -sfn "$OUT" "$ROOT/target/tui-test/latest"

# Unsigned development binaries: the signature checks are relaxed at compile
# time (crates/nm-signing, feature dev-unverified).
cargo build --release --features nm-signing/dev-unverified --quiet \
    --bin nicemailer --bin nicemailer-core --bin nicemailer-tui --manifest-path "$ROOT/Cargo.toml"

CLI="$ROOT/target/release/nicemailer"
CORE="$ROOT/target/release/nicemailer-core"
TUI="$ROOT/target/release/nicemailer-tui"


scripts=("$@")
if [ ${#scripts[@]} -eq 0 ]; then scripts=("$ROOT"/crates/nm-tui/tests/scenarios/*.tuiscript); fi

failed=0
for script in "${scripts[@]}"; do
    name=$(basename "$script" .tuiscript)
    if [ ! -f "$script" ] && [ -f "$ROOT/crates/nm-tui/tests/scenarios/$script" ]; then
        script="$ROOT/crates/nm-tui/tests/scenarios/$script"
    fi
    if [ ! -f "$script" ]; then
        echo "FAIL $name: no scenario at $script"
        failed=1
        continue
    fi
    script=$(cd "$(dirname "$script")" && pwd)/$(basename "$script")
    # A fresh temporary directory, made by mktemp, never emptied nor removed.
    dir=$(mktemp -d /tmp/nmtui.XXXXXX)
    mkdir -p "$OUT/$name"
    # A fake editor for the scenarios that reply: it appends a known line to
    # the draft file, once (so a restored draft is not overwritten).
    cat > "$dir/fake-editor.sh" <<'EOS'
#!/bin/sh
grep -q EDITED-BY-FAKE-EDITOR "$1" 2>/dev/null || printf 'EDITED-BY-FAKE-EDITOR\n' >> "$1"
EOS
    chmod +x "$dir/fake-editor.sh"
    # Files a scenario needs in its data directory before the core starts
    # (an orphan draft file, …): scenarios/<name>.files/ is copied into it.
    prep="$ROOT/crates/nm-tui/tests/scenarios/$name.files"
    if [ -d "$prep" ]; then
        cp -R "$prep/." "$dir/"
    fi
    # Settings of their own, in a directory of their own: a test never reads
    # the settings of the machine, whose accounts the core would synchronize.
    NICEMAILER_DATA_DIR="$dir" "$CLI" seed --threads "${NM_TUI_THREADS:-300}" --seed 1 >/dev/null
    NICEMAILER_DATA_DIR="$dir" NICEMAILER_CONFIG="$dir/config.toml" NICEMAILER_FAKE_NETWORK=1 \
        "$CORE" 2>"$dir/core.log" &
    core_pid=$!
    stop_core() {
        kill -INT "$core_pid" 2>/dev/null || true
        wait "$core_pid" 2>/dev/null || true
    }
    trap stop_core EXIT INT TERM
    # Wait for the socket (a first start may migrate an older database),
    # bailing out early if the core exited.
    for _ in $(seq 1 300); do
        [ -S "$dir/core.sock" ] && break
        kill -0 "$core_pid" 2>/dev/null || break
        sleep 0.2
    done
    if [ ! -S "$dir/core.sock" ]; then
        echo "FAIL $name: the core did not start: $(cat "$dir/core.log")"
        failed=1
        stop_core
        trap - EXIT INT TERM
        continue
    fi
    # The fake editor, and no other: `VISUAL` comes before `EDITOR`, and the
    # user's own (`code --wait`…) must never open on their screen. Guard each
    # scenario with an outer 120 s timeout so a wedged run cannot hang CI.
    if perl -e 'alarm shift; exec @ARGV' 120 env -u VISUAL NM_TUI_SNAPSHOT_DIR="$OUT/$name" EDITOR="$dir/fake-editor.sh" "$TUI" --script "$script" --data-dir "$dir"; then
        echo "PASS $name"
    else
        echo "FAIL $name"
        failed=1
    fi
    stop_core
    trap - EXIT INT TERM
done
exit "$failed"
