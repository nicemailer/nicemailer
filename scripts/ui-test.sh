#!/usr/bin/env bash
# Runs the scripted UI tests of the app (apps/NiceMailer/UITests/*.uiscript):
# builds the binaries, then scripts/ui_test.py plays the scenarios, several
# at a time. The app never comes to the front and never takes the keyboard:
# it can run while you work.
#
# Usage: scripts/ui-test.sh [-j JOBS] [scenario.uiscript...]   (default: all)
# Results and snapshots: apps/NiceMailer/.build/ui-test/<scenario>/
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
XCODE=${XCODE:-/Applications/Xcode.app/Contents/Developer}

# Unsigned development binaries: the signature checks are relaxed at
# compile time (crates/nm-signing, feature dev-unverified).
cargo build --release --features nm-signing/dev-unverified --quiet --manifest-path "$ROOT/Cargo.toml"
(cd "$ROOT/apps/NiceMailer" && DEVELOPER_DIR="$XCODE" swift build --quiet)

exec python3 "$ROOT/scripts/ui_test.py" "$@"
