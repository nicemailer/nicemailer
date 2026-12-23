#!/usr/bin/env bash
# Times the keys of the mail list in the app (`make ui-bench`): an optimised
# build plays UITests/bench/bench-keys.uiscript and prints its measures
# (docs/testing.md). Alone on the machine: nothing else is played meanwhile.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
XCODE=${XCODE:-/Applications/Xcode.app/Contents/Developer}
APP="$ROOT/apps/NiceMailer"

cargo build --release --features nm-signing/dev-unverified --quiet --manifest-path "$ROOT/Cargo.toml"
# DEBUG keeps the scripts in an optimised build; its own directory, so that
# it does not replace the one of `make release`.
(cd "$APP" && DEVELOPER_DIR="$XCODE" swift build --quiet -c release -Xswiftc -DDEBUG --scratch-path .build/bench)

NICEMAILER_UI_BIN="$APP/.build/bench/release/NiceMailer" python3 "$ROOT/scripts/ui_test.py" -j 1 "$APP/UITests/bench/bench-keys.uiscript"
grep '^bench ' "$APP/.build/ui-test/bench-keys/result.txt"
