#!/bin/bash
# Builds NiceMailer.app and installs it (`make bundle`, docs/app-bundle.md).
#
# The app carries its core, the CLI and the MCP server for AI agents
# (Contents/Helpers, docs/mcp.md), and the launch
# agent that declares the core (Contents/Library/LaunchAgents): at its
# launch the app registers the agent, and launchd starts the core, keeps it
# running when the app quits, and starts it at each session. The Info.plist
# declares `nicemailer://`, so that a link nicemailer://m/<id> clicked in a
# note opens the mail (docs/deep-links.md).
#
# Usage: scripts/make-bundle.sh [--open] [--arch <arm64|x86_64>] [install dir]   (default: /Applications)
#        scripts/make-bundle.sh --release [--arch <arm64|x86_64>] <output dir>
# --open (`make open`): once built, quits the installed app if it runs,
# installs the new one and launches it.
# --arch (`make bundle ARCH=x86_64`; docs/app-bundle.md, "Architectures"):
# the architecture of the app, arm64 (Apple Silicon) or x86_64 (Intel); by
# default the one of this Mac. Every program of the bundle (the app, the
# core, the CLI, the MCP server and Sparkle's) carries that architecture
# only: two apps, not a universal one. Building the other architecture than
# this Mac's cross-compiles: Swift by its target triple, Rust by its target,
# whose standard library rustup installs (rust-toolchain.toml). An Intel app
# installed on Apple Silicon runs under Rosetta 2. The architecture also
# chooses the feed of the updates (scripts/architectures.sh).
# --release (`make release`, through scripts/make-release.sh): builds the
# app to distribute (docs/app-bundle.md, "Signature"): signed with the
# Developer ID Application identity and a secure timestamp, from a clean
# working tree, and written to <output dir> without installing anything,
# quitting the running app or touching its core.
# NICEMAILER_DATA_DIR, if set, becomes the mailbox chosen (the file
# `data-dir` of ~/Library/Application Support/NiceMailer), as "Change
# Mailbox…" in the app would.
# NICEMAILER_FAKE_NETWORK, if set, is given to the core of the agent:
# sending is pretended (docs/sending.md).
# NICEMAILER_MICROSOFT_CLIENT_ID, required by --release: the Entra
# application id ("client ID") of NiceMailer, embedded in the core at
# compile time (crates/nm-engine/build.rs checks its form), so the
# distributed app signs Microsoft accounts in with no configuration at
# the first install (docs/accounts.md, "OAuth2 sign-in"). The id is
# public, not a secret: no client secret is compiled in.
# Updates (docs/updates.md): Sparkle.framework is carried in
# Contents/Frameworks, and Info.plist names the feed (SPARKLE_FEED_URL, by
# default the appcast.xml of the latest GitHub release) and the public key
# that signs it (apps/NiceMailer/sparkle-public-key). A development build
# without that file has no updates; a release refuses to be built without it.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/architectures.sh
. "$ROOT/scripts/architectures.sh"
OPEN=0
RELEASE=0
ARCH="$(arch_host)"
while [ $# -gt 0 ]; do
  case "$1" in
    --open) OPEN=1; shift ;;
    --release) RELEASE=1; shift ;;
    --arch)
      if [ $# -lt 2 ]; then echo "--arch needs a value: arm64 or x86_64." >&2; exit 1; fi
      ARCH="$2"; shift 2 ;;
    -*) echo "Unknown option $1." >&2; exit 1 ;;
    *) break ;;
  esac
done
arch_check "$ARCH"
DEST="${1:-/Applications}"
if [ "$RELEASE" = 1 ]; then
  if [ -z "${1:-}" ]; then echo "usage: make-bundle.sh --release [--arch <arm64|x86_64>] <output dir>" >&2; exit 1; fi
  if [ -e "$DEST/NiceMailer.app" ]; then
    echo "$DEST/NiceMailer.app already exists: give a new output directory." >&2; exit 1
  fi
  # What is shipped must be what is committed: a release built from
  # uncommitted changes could never be rebuilt nor traced to a commit.
  if [ -n "$(git -C "$ROOT" status --porcelain)" ]; then
    echo "The working tree has uncommitted changes: commit them before a release." >&2; exit 1
  fi
  # A development switch must never reach users: their core would only
  # pretend to send (docs/sending.md, "Pretending to send").
  if [ -n "${NICEMAILER_FAKE_NETWORK:-}" ]; then
    echo "NICEMAILER_FAKE_NETWORK is set: unset it before a release." >&2; exit 1
  fi
  # A release embeds the Entra application id in the core at compile time:
  # without it the distributed app could not sign any Microsoft account in,
  # and the first install would need a manual configuration.
  if [ -z "${NICEMAILER_MICROSOFT_CLIENT_ID:-}" ]; then
    echo "NICEMAILER_MICROSOFT_CLIENT_ID is not set: a release embeds the Entra application id of NiceMailer in the core at compile time. Set it before make release (docs/app-bundle.md, \"Releases\")." >&2; exit 1
  fi
fi

# The Rust standard library of the target, checked before the long build
# (an Intel build on Apple Silicon needs rustup, scripts/architectures.sh).
arch_check_rust "$ARCH"

# The feed of the updates and the public half of the EdDSA key that signs
# them (docs/updates.md, "Keys"). The key is public: it is committed. Each
# architecture has its own feed, so that an Intel app is never offered the
# Apple Silicon update, nor the reverse.
FEED_URL="${SPARKLE_FEED_URL:-https://github.com/nicemailer/nicemailer/releases/latest/download/$(arch_appcast "$ARCH")}"
KEY_FILE="$ROOT/apps/NiceMailer/sparkle-public-key"
SPARKLE_KEY="$(tr -d '[:space:]' < "$KEY_FILE" 2>/dev/null || true)"
if [ -z "$SPARKLE_KEY" ]; then
  if [ "$RELEASE" = 1 ]; then
    echo "No Sparkle public key in $KEY_FILE: a release could never be updated. Make the keys once (docs/updates.md, \"Keys\")." >&2
    exit 1
  fi
  echo "Note: no $KEY_FILE, this build has no updates (docs/updates.md)." >&2
fi

# The identity that signs the core, the CLI and the app (docs/app-bundle.md,
# "Signature"). Always the SHA-1 hash rather than the name: two
# certificates may share a name after a renewal.
if [ "$RELEASE" = 1 ]; then
  # Developer ID Application: the one certificate Gatekeeper accepts for an
  # app distributed outside the App Store, and the one notarization takes.
  # scripts/signing-identity.sh fails, with the reason, when there is none.
  IDENTITY="${SIGN_IDENTITY:-$("$ROOT/scripts/signing-identity.sh" --release)}"
  # Notarization requires a secure timestamp from Apple's server on each
  # signature (online; a development build does without).
  TIMESTAMP=--timestamp
else
  # Apple Development, of the team of the Developer ID when there is one,
  # so that a release installed over this build, or the reverse, keeps its
  # core startable and its passwords (scripts/signing-identity.sh says why).
  IDENTITY="${SIGN_IDENTITY:-$("$ROOT/scripts/signing-identity.sh")}"
  TIMESTAMP=--timestamp=none
fi
XCODE="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
PKG="$ROOT/apps/NiceMailer"

# The architecture of this Mac builds as it always did, in the directories
# that `make app` and `make core` share (.build, target/release). The other
# one is cross-compiled, in directories of its own, so that neither build
# overwrites the other.
# Swift: the target triple, with the minimum macOS of Package.swift, in a
# build directory of its own (`--scratch-path`): SwiftPM writes the
# products of every triple to the same .build/out/Products/Release, so that
# building one architecture after the other would rebuild everything each
# time. (Its Sparkle package is resolved again there, once.)
# Rust: `--target`, whose programs land in target/<triple>/release.
SWIFT_CROSS=()
CARGO_TARGET=()
RUST_OUT="$ROOT/target/release"
if [ "$ARCH" != "$(arch_host)" ]; then
  SWIFT_CROSS=(--triple "$ARCH-apple-macosx14.0" --scratch-path "$PKG/.build/cross-$ARCH")
  CARGO_TARGET=(--target "$(arch_rust_target "$ARCH")")
  RUST_OUT="$ROOT/target/$(arch_rust_target "$ARCH")/release"
fi

echo "Building the app (release, $ARCH)…"
(cd "$PKG" && DEVELOPER_DIR="$XCODE" swift build -c release --product NiceMailer ${SWIFT_CROSS[@]+"${SWIFT_CROSS[@]}"})
BIN_DIR="$(cd "$PKG" && DEVELOPER_DIR="$XCODE" swift build -c release --show-bin-path ${SWIFT_CROSS[@]+"${SWIFT_CROSS[@]}"})"

# The core verifies the code signature of every client that connects to its
# socket, and the CLI and the MCP server verify the core (architecture.md,
# section 9; crates/nm-signing). Each reads the team from its own signature
# at run time, so one release build serves both a release (Developer ID,
# which then demands Developer ID peers) and a development bundle (Apple
# Development, its own team). Only an ad-hoc bundle (no identity) has no
# team: a strict core would refuse every client, so it is built with the
# checks relaxed at compile time (feature nm-signing/dev-unverified), never
# a release.
FEATURES=
if [ -z "$IDENTITY" ]; then
  if [ "$RELEASE" = 1 ]; then
    echo "A release needs a signing identity: none found." >&2
    exit 1
  fi
  echo "warning: no signing identity, ad-hoc bundle: its core checks no client signature" >&2
  FEATURES="--features nm-signing/dev-unverified"
fi

echo "Building the core, the CLI and the MCP server (release, $ARCH)…"
# shellcheck disable=SC2086 # $FEATURES is empty or two words.
cargo build --release $FEATURES ${CARGO_TARGET[@]+"${CARGO_TARGET[@]}"} --quiet --manifest-path "$ROOT/Cargo.toml" \
  --bin nicemailer-core --bin nicemailer --bin nicemailer-mcp

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/NiceMailer.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Helpers" "$APP/Contents/Library/LaunchAgents" "$APP/Contents/Frameworks"
cp "$BIN_DIR/NiceMailer" "$APP/Contents/MacOS/NiceMailer"
# Sparkle (docs/updates.md), where the app looks for it (Package.swift,
# rpath @executable_path/../Frameworks). ditto keeps the symbolic links of
# the framework, which its signature covers. Sparkle ships universal
# programs (arm64 and x86_64): `--arch` keeps the slice of this app only.
# Each slice carries its own signature, which the signing below replaces.
ditto --arch "$ARCH" "$BIN_DIR/Sparkle.framework" "$APP/Contents/Frameworks/Sparkle.framework"
cp "$RUST_OUT/nicemailer-core" "$RUST_OUT/nicemailer" "$RUST_OUT/nicemailer-mcp" "$APP/Contents/Helpers/"

# The agent of the core (architecture.md, section 6): started at once when
# the app registers it, at each session, and again after a crash; a stop
# with code 0 (`nicemailer core stop`, `make core-stop`) is not restarted.
# ProcessType is Standard, not Background: the app waits for the core at
# each action, and macOS limits the CPU and the disk of a Background job
# most when the Mac is busy (after a restart, during a backup).
AGENT_ENV="<key>NICEMAILER_LOG_IN_DATA_DIR</key><string>1</string>"
# (In a release, NICEMAILER_FAKE_NETWORK was refused above.)
if [ -n "${NICEMAILER_FAKE_NETWORK:-}" ]; then
  AGENT_ENV="$AGENT_ENV<key>NICEMAILER_FAKE_NETWORK</key><string>1</string>"
fi
cat > "$APP/Contents/Library/LaunchAgents/eu.nicemailer.core.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>eu.nicemailer.core</string>
  <key>BundleProgram</key><string>Contents/Helpers/nicemailer-core</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>AssociatedBundleIdentifiers</key><array><string>eu.nicemailer.NiceMailer</string></array>
  <key>EnvironmentVariables</key><dict>${AGENT_ENV}</dict>
  <key>ProcessType</key><string>Standard</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Library/LaunchAgents/eu.nicemailer.core.plist" >/dev/null
# Fonts and translations (AppResources.bundle looks here first).
cp -R "$BIN_DIR/NiceMailer_NiceMailer.bundle" "$APP/Contents/Resources/"
# The AGPL asks that whoever receives the program also receives its licence.
cp "$ROOT/LICENSE" "$APP/Contents/Resources/LICENSE"
# The icon (design/icon/README.md; scripts/make-icon.sh makes it).
cp "$ROOT/design/icon/app/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

# Versions (docs/app-bundle.md, "Versions"):
# - CFBundleShortVersionString, the version users see, is the one of the
#   Rust workspace (`[workspace.package]` of Cargo.toml), so that the app,
#   the core and `nicemailer --version` always say the same;
# - CFBundleVersion, which macOS and Sparkle compare to know which
#   build is newer, must be a number that only grows: the count of commits
#   of the history, which grows with every commit of master;
# - NMGitDescribe, our own key, names the exact commit (and "-dirty" for a
#   development build with uncommitted changes), to trace a build.
SHORT_VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -1)"
BUILD_NUMBER="$(git -C "$ROOT" rev-list --count HEAD 2>/dev/null || echo 0)"
GIT_DESCRIBE="$(git -C "$ROOT" describe --tags --always --dirty 2>/dev/null || echo unknown)"
# The copyright the About panel shows under its credits (AboutPanel.swift,
# docs/app-bundle.md, "About"), read from the licence section of the README,
# the only place that names the holder; the build stops without it. Escaped
# for the XML of the plist (an "&" in a name would break it).
COPYRIGHT="$(python3 "$ROOT/scripts/copyright.py")"
COPYRIGHT="$(printf '%s' "$COPYRIGHT" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g')"

# The languages of the app: those of the String Catalog
# (scripts/bundle-languages.py), so that a language added there is offered
# by macOS without editing this script.
LANGUAGES=$(python3 "$ROOT/scripts/bundle-languages.py")
LOCALIZATIONS=$(for lang in $LANGUAGES; do printf '<string>%s</string>' "$lang"; done)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>eu.nicemailer.NiceMailer</string>
  <key>CFBundleName</key><string>NiceMailer</string>
  <key>CFBundleDisplayName</key><string>NiceMailer</string>
  <key>CFBundleExecutable</key><string>NiceMailer</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${SHORT_VERSION}</string>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
  <key>NMGitDescribe</key><string>${GIT_DESCRIBE}</string>
  <key>NSHumanReadableCopyright</key><string>${COPYRIGHT}</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key><array>${LOCALIZATIONS}</array>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSContactsUsageDescription</key><string>NiceMailer shows the phone numbers and the card of the senders of a conversation among the links of the mail (l). Nothing is copied or sent.</string>
  <key>SUFeedURL</key><string>${FEED_URL}</string>
  ${SPARKLE_KEY:+<key>SUPublicEDKey</key><string>${SPARKLE_KEY}</string>}
  <key>SUEnableAutomaticChecks</key><true/>
  <key>SUAutomaticallyUpdate</key><true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>eu.nicemailer.message</string>
      <key>CFBundleURLSchemes</key><array><string>nicemailer</string></array>
    </dict>
    <dict>
      <key>CFBundleURLName</key><string>eu.nicemailer.mailto</string>
      <key>CFBundleURLSchemes</key><array><string>mailto</string></array>
    </dict>
  </array>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
# The texts of Info.plist in the other languages (the reason macOS shows
# when it asks for Contacts): apps/NiceMailer/Bundle/<language>.lproj, one
# per language of the String Catalog (the English is in Info.plist above).
for lang in $LANGUAGES; do
  [ "$lang" = en ] && continue
  mkdir -p "$APP/Contents/Resources/$lang.lproj"
  cp "$ROOT/apps/NiceMailer/Bundle/$lang.lproj/InfoPlist.strings" "$APP/Contents/Resources/$lang.lproj/"
  plutil -lint "$APP/Contents/Resources/$lang.lproj/InfoPlist.strings" >/dev/null
done

# Signed from the inside out, as Apple requires: the helpers first, then
# the app, whose seal records every file it contains and, for each helper,
# the requirement its signature must meet (identifier and team). All with
# the hardened runtime,
# which notarization requires; the app with its entitlements.
# In development, the Apple Development identity, as `make core` signs its
# core (scripts/sign-core.sh): the Keychain sees the core of the app and the
# one of `make core` as the same program, and the passwords saved by either
# are readable by both. Without that identity, an ad-hoc signature: it runs
# on this Mac, but the core cannot read the passwords saved by another
# build, and check-signature.sh below says so.
SIGN_IDENTITY="$IDENTITY" CODESIGN_TIMESTAMP="$TIMESTAMP" "$ROOT/scripts/sign-core.sh" "$APP/Contents/Helpers/nicemailer-core"
codesign --force --sign "${IDENTITY:--}" --identifier eu.nicemailer.cli \
  --options runtime "$TIMESTAMP" "$APP/Contents/Helpers/nicemailer" >/dev/null
codesign --force --sign "${IDENTITY:--}" --identifier eu.nicemailer.mcp \
  --options runtime "$TIMESTAMP" "$APP/Contents/Helpers/nicemailer-mcp" >/dev/null
# Sparkle's programs, from the inside out as its documentation says
# ("Sandboxing and code signing"): its two XPC services (the downloader
# keeps its entitlements), the installer (Autoupdate), the window of the
# progress (Updater.app), then the framework. Re-signed by our identity:
# notarization and the hardened runtime need one team for the whole app.
SPARKLE="$APP/Contents/Frameworks/Sparkle.framework/Versions/B"
codesign --force --sign "${IDENTITY:--}" --options runtime "$TIMESTAMP" "$SPARKLE/XPCServices/Installer.xpc" >/dev/null
codesign --force --sign "${IDENTITY:--}" --options runtime "$TIMESTAMP" --preserve-metadata=entitlements \
  "$SPARKLE/XPCServices/Downloader.xpc" >/dev/null
codesign --force --sign "${IDENTITY:--}" --options runtime "$TIMESTAMP" "$SPARKLE/Autoupdate" >/dev/null
codesign --force --sign "${IDENTITY:--}" --options runtime "$TIMESTAMP" "$SPARKLE/Updater.app" >/dev/null
codesign --force --sign "${IDENTITY:--}" --options runtime "$TIMESTAMP" "$APP/Contents/Frameworks/Sparkle.framework" >/dev/null
codesign --force --sign "${IDENTITY:--}" --identifier eu.nicemailer.NiceMailer \
  --options runtime "$TIMESTAMP" --entitlements "$PKG/NiceMailer.entitlements" "$APP" >/dev/null

if [ "$RELEASE" = 1 ]; then
  "$ROOT/scripts/check-signature.sh" --release --arch "$ARCH" "$APP"
  mkdir -p "$DEST"
  # ditto rather than cp: it keeps every attribute and the signatures as
  # they are, as Apple advises for signed bundles.
  ditto "$APP" "$DEST/NiceMailer.app"
  echo "Built $DEST/NiceMailer.app, version $SHORT_VERSION (build $BUILD_NUMBER, $GIT_DESCRIBE), $ARCH."
  exit 0
fi
# A development build without a team (ad hoc) still installs, with a
# warning: it runs on this Mac, which is all it is for.
"$ROOT/scripts/check-signature.sh" --arch "$ARCH" "$APP" || echo "Warning: this build would not pass a release (see above)." >&2

# Built: only now is the running app quit, so that it stays usable during
# the build. SIGTERM rather than an Apple Event "quit", which would make
# macOS ask once for the right to control the app; the app keeps nothing
# unsaved (the core holds the data). Only the installed app is stopped,
# not one started by `make app`.
INSTALLED="$DEST/NiceMailer.app/Contents/MacOS/NiceMailer"
if [ "$OPEN" = 1 ] && pgrep -f -x "$INSTALLED" >/dev/null; then
  echo "Quitting the running NiceMailer.app…"
  pkill -TERM -f -x "$INSTALLED" || true
  for _ in $(seq 50); do
    pgrep -f -x "$INSTALLED" >/dev/null || break
    sleep 0.1
  done
  if pgrep -f -x "$INSTALLED" >/dev/null; then
    echo "NiceMailer.app does not quit: quit it (⌘Q) and run again." >&2
    exit 1
  fi
fi

mkdir -p "$DEST"
rm -rf "$DEST/NiceMailer.app"
cp -R "$APP" "$DEST/"
# An earlier build in ~/Applications (the default before the app carried
# its core): removed, so that a single NiceMailer.app answers links and
# runs the agent.
OLD="$HOME/Applications/NiceMailer.app"
if [ "$DEST" = "/Applications" ] && [ -d "$OLD" ]; then
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$OLD" 2>/dev/null || true
  rm -rf "$OLD"
  echo "Removed the earlier build $OLD."
fi
# The mailbox given at build time, chosen as "Change Mailbox…" would.
if [ -n "${NICEMAILER_DATA_DIR:-}" ]; then
  mkdir -p "$HOME/Library/Application Support/NiceMailer"
  printf '%s\n' "$NICEMAILER_DATA_DIR" > "$HOME/Library/Application Support/NiceMailer/data-dir"
fi
# The core of the agent, if it runs, is the previous build: started again
# from the new one (and on the mailbox chosen).
launchctl kickstart -k "gui/$(id -u)/eu.nicemailer.core" 2>/dev/null || true
# Tell Launch Services about the app now, so that nicemailer:// links
# open it without launching it by hand first.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST/NiceMailer.app"
echo "Installed $DEST/NiceMailer.app, $ARCH (nicemailer:// links open it)."
if [ "$ARCH" != "$(arch_host)" ]; then
  echo "Note: this $ARCH app runs under Rosetta 2 on this Mac, and its updates come from $(arch_appcast "$ARCH")."
fi
echo "Mailbox: $(cat "$HOME/Library/Application Support/NiceMailer/data-dir" 2>/dev/null || echo "$HOME/Library/Application Support/NiceMailer")"
echo "Core log: <mailbox>/core.log; stop the core: make core-stop (or nicemailer core stop)." 
if [ "$OPEN" = 1 ]; then
  open "$DEST/NiceMailer.app"
fi
