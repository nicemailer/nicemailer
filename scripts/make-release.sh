#!/bin/bash
# Builds the files of a release of NiceMailer, signed and notarized
# (`make release`, docs/app-bundle.md, "Releases"; plan in
# specifications/plan-release.md).
#
# A release ships two apps, Apple Silicon (arm64) and Intel (x86_64), each
# with the code of its own architecture only (docs/app-bundle.md,
# "Architectures"; names in scripts/architectures.sh). Each comes as two
# files, for two different downloads:
# - the **disk image** (NiceMailer-<version>-<AppleSilicon|Intel>.dmg),
#   which a user downloads to install NiceMailer the first time, and which
#   the Homebrew cask installs: the usual "drag to Applications" window;
# - the **update archive** (NiceMailer-<version>-<AppleSilicon|Intel>.zip),
#   which Sparkle downloads to update an installed app (docs/updates.md):
#   the app alone, zipped the way Sparkle's documentation advises, with no
#   image to mount. Its appcast (appcast.xml, appcast-intel.xml) points to it.
#
# For each architecture:
# 1. scripts/make-bundle.sh --release --arch <arch>: the app, signed with
#    the Developer ID Application identity, hardened runtime, secure
#    timestamps, checked by scripts/check-signature.sh.
# 2. Notarization of the app: Apple scans it for malware and checks its
#    signatures; without it Gatekeeper refuses a downloaded app.
#    `notarytool` takes a zip, not an app: the app is zipped for it, sent,
#    and `--wait` waits for the verdict (minutes). The ticket is then
#    stapled to the app itself, so that the app of the update archive, and
#    the one copied out of the disk image, are accepted even offline.
# 3. The update archive, zipped from the stapled app.
# 4. The disk image, made from the stapled app and a link to /Applications,
#    signed, notarized in turn and stapled: Gatekeeper checks the image
#    itself when the user opens it.
# 5. Gatekeeper's own verdict (`spctl`), as on a user's Mac: on the image,
#    on the app in it, and on the app of the update archive, unzipped.
# 6. The appcast of the architecture: the update archive signed with the
#    EdDSA key of the updates (Sparkle's `sign_update`, which reads the
#    private key from the keychain), and the appcast written next to it
#    (scripts/make-appcast.py), to publish as an asset of the release.
#
# Before the build of a release (not with --no-notarize, which only checks
# the signature, between two releases too), checks that would otherwise
# fail after it:
# - the tag v<version> must not exist yet: an existing one means the
#   version of Cargo.toml was not raised since the last release;
# - CHANGELOG.md must give the notes of the version (scripts/release-notes.py),
#   written to notes.md for `gh release create --notes-file` and the
#   appcasts (docs/app-bundle.md, "Release notes");
# - the Sparkle key of the keychain and the notarytool profile.
# And always: the Rust standard library of each architecture
# (scripts/architectures.sh), before anything is built.
#
# Nothing is published: tagging, pushing, the GitHub release and the
# refresh of the Homebrew cask are left to the person who runs it (the
# commands are printed at the end).
#
# Why the cask is refreshed by hand: the tap nicemailer/homebrew-tap updates
# Casks/nicemailer.rb itself (its workflow update-cask.yml reads the latest
# release, downloads the two disk images and writes the version and their
# SHA-256), but on a schedule that GitHub delays by hours and stops after 60
# days without activity in the tap. Starting that workflow right after the
# release makes `brew install --cask` serve the new version at once; the
# printed check compares the cask's sha256 values with the images built
# here (docs/app-bundle.md, "Homebrew cask").
#
# Usage: scripts/make-release.sh [--no-notarize]
# --no-notarize: step 1, the update archive and the signed disk image only,
# to check the signatures offline.
# ARCHS: the architectures to build, "arm64 x86_64" by default (both: a
# release published without one leaves the apps of that architecture with
# no appcast at releases/latest, so no update, until the next one).
# NOTARY_PROFILE: the notarytool profile of the keychain, made once by
# `xcrun notarytool store-credentials` (default: nicemailer).
# SIGN_IDENTITY: the Developer ID identity, when several are in the keychain.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/architectures.sh
. "$ROOT/scripts/architectures.sh"
NOTARIZE=1
if [ "${1:-}" = "--no-notarize" ]; then NOTARIZE=0; shift; fi
PROFILE="${NOTARY_PROFILE:-nicemailer}"
ARCHS="${ARCHS:-$ARCHITECTURES}"
if [ -z "${ARCHS// /}" ]; then echo "ARCHS is empty: give arm64, x86_64 or both." >&2; exit 1; fi
for A in $ARCHS; do arch_check "$A"; done
# Checked first: building an architecture whose Rust standard library is
# missing would fail after the long build of the other one.
for A in $ARCHS; do arch_check_rust "$A"; done

VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -1)"
# A new directory for each run: a release never reuses the files of an
# earlier attempt (nor deletes anything).
OUT="$ROOT/dist/$VERSION-$(date +%Y%m%d-%H%M%S)"
NOTES="$OUT/notes.md"

NOTES_TEXT=""
if [ "$NOTARIZE" = 1 ]; then
  if git -C "$ROOT" rev-parse -q --verify "refs/tags/v$VERSION" >/dev/null; then
    echo "The tag v$VERSION already exists: raise \`version\` in Cargo.toml (and its section in CHANGELOG.md)." >&2
    exit 1
  fi
  # Read into a variable first: the directory is only made once the notes
  # are known to be there, so that a refusal leaves nothing in dist/.
  # (Under `set -e`, a failing command substitution stops the script.)
  NOTES_TEXT="$(python3 -I "$ROOT/scripts/release-notes.py" "$VERSION" "$ROOT/CHANGELOG.md")"
fi

# The key of the updates, checked before the long build: the private key in
# the keychain must be the one whose public half the apps carry
# (apps/NiceMailer/sparkle-public-key). Signed with another, the update
# would be refused by every user (docs/updates.md, "Keys").
if [ "$NOTARIZE" = 1 ]; then
  XCODE="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
  (cd "$ROOT/apps/NiceMailer" && DEVELOPER_DIR="$XCODE" swift package resolve >/dev/null)
  # `-p` prints the public key of the keychain's private key, and creates
  # nothing.
  KEYCHAIN_KEY="$("$ROOT/apps/NiceMailer/.build/artifacts/sparkle/Sparkle/bin/generate_keys" -p 2>/dev/null || true)"
  APP_KEY="$(tr -d '[:space:]' < "$ROOT/apps/NiceMailer/sparkle-public-key" 2>/dev/null || true)"
  if [ -z "$KEYCHAIN_KEY" ] || [ "$KEYCHAIN_KEY" != "$APP_KEY" ]; then
    echo "The Sparkle key of the keychain does not match apps/NiceMailer/sparkle-public-key (docs/updates.md, \"Keys\")." >&2
    exit 1
  fi
fi

# Checked before the long build: notarization would fail at the very end.
if [ "$NOTARIZE" = 1 ] && ! xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1; then
  echo "No notarytool profile \"$PROFILE\" in the keychain. Make it once with:" >&2
  echo "  xcrun notarytool store-credentials $PROFILE --apple-id <Apple ID> --team-id <team>" >&2
  exit 1
fi
mkdir -p "$OUT"
if [ "$NOTARIZE" = 1 ]; then printf '%s\n' "$NOTES_TEXT" > "$NOTES"; fi

# Sends a file (a zip or a disk image) to Apple's notary service and waits
# for the verdict. Read from the JSON output rather than the exit code: a
# file refused ("Invalid") is a normal end of the command, after which
# Apple's log names each problem.
notarize() {
  local file="$1" result status id
  echo "Notarizing $(basename "$file") (a few minutes)…"
  result="$(xcrun notarytool submit "$file" --keychain-profile "$PROFILE" --wait --output-format json)"
  status="$(printf '%s' "$result" | python3 -c 'import json, sys; print(json.load(sys.stdin).get("status", ""))')"
  id="$(printf '%s' "$result" | python3 -c 'import json, sys; print(json.load(sys.stdin).get("id", ""))')"
  if [ "$status" != "Accepted" ]; then
    echo "Notarization of $(basename "$file"): $status. Apple's log, which names each problem:" >&2
    xcrun notarytool log "$id" --keychain-profile "$PROFILE" >&2 || true
    exit 1
  fi
}

# Sparkle's tools come with its package (apps/NiceMailer/Package.swift),
# downloaded by the build of the app.
SIGN_UPDATE="$ROOT/apps/NiceMailer/.build/artifacts/sparkle/Sparkle/bin/sign_update"
# The files to publish, in the order of the command printed at the end.
ASSETS=()

for A in $ARCHS; do
  LABEL="$(arch_label "$A")"
  # The working files of this architecture (the app, the content of the
  # image, the zip sent to Apple); the files to publish are next to it.
  WORK="$OUT/$LABEL"
  DMG="$OUT/NiceMailer-$VERSION-$LABEL.dmg"
  ZIP="$OUT/NiceMailer-$VERSION-$LABEL.zip"
  echo "== $LABEL ($A) =="

  "$ROOT/scripts/make-bundle.sh" --release --arch "$A" "$WORK"
  APP="$WORK/NiceMailer.app"
  # The identity that signed the app signs the image (its first Authority).
  IDENTITY="$(codesign -dvv "$APP" 2>&1 | sed -n 's/^Authority=//p' | head -1)"

  if [ "$NOTARIZE" = 1 ]; then
    # `--keepParent` puts NiceMailer.app itself at the root of the zip.
    ditto -c -k --keepParent "$APP" "$WORK/notarization.zip"
    notarize "$WORK/notarization.zip"
    # The ticket, fetched from Apple, written into the app
    # (Contents/CodeResources): what Gatekeeper reads offline.
    xcrun stapler staple -q "$APP"
    xcrun stapler validate -q "$APP"
  fi

  echo "Making the update archive…"
  # As Sparkle's documentation advises: the app at the root of the zip,
  # with its extended attributes and resource forks kept apart
  # (`--sequesterRsrc`), as macOS's own archiver does.
  ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"

  echo "Making the disk image…"
  IMAGE_SRC="$WORK/image"
  mkdir -p "$IMAGE_SRC"
  ditto "$APP" "$IMAGE_SRC/NiceMailer.app"
  ln -s /Applications "$IMAGE_SRC/Applications"
  hdiutil create -quiet -volname "NiceMailer $VERSION" -srcfolder "$IMAGE_SRC" -fs HFS+ -format UDZO -ov "$DMG"
  codesign --force --sign "$IDENTITY" --timestamp "$DMG"

  if [ "$NOTARIZE" = 0 ]; then
    ASSETS+=("$DMG" "$ZIP")
    continue
  fi

  notarize "$DMG"
  xcrun stapler staple -q "$DMG"
  xcrun stapler validate -q "$DMG"
  # Gatekeeper's verdict on the image, then on the app in it, as a Mac that
  # downloaded them would give it.
  spctl --assess --type open --context context:primary-signature -v "$DMG"
  MOUNT="$(mktemp -d)"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$MOUNT" "$DMG"
  spctl --assess --type execute -v "$MOUNT/NiceMailer.app" || { hdiutil detach -quiet "$MOUNT"; exit 1; }
  hdiutil detach -quiet "$MOUNT"
  # The same on the app of the update archive, as Sparkle unpacks it: its
  # stapled ticket must have survived the zip.
  UNZIPPED="$WORK/update-check"
  mkdir -p "$UNZIPPED"
  ditto -x -k "$ZIP" "$UNZIPPED"
  xcrun stapler validate -q "$UNZIPPED/NiceMailer.app"
  codesign --verify --strict --deep "$UNZIPPED/NiceMailer.app"
  spctl --assess --type execute -v "$UNZIPPED/NiceMailer.app"

  echo "Signing the update for Sparkle…"
  # `-p` prints the signature alone; the private key is the one
  # `generate_keys` put in the keychain (docs/updates.md, "Keys").
  ED_SIGNATURE="$("$SIGN_UPDATE" -p "$ZIP")"
  BUILD="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP/Contents/Info.plist")"
  APPCAST="$OUT/$(arch_appcast "$A")"
  python3 -I "$ROOT/scripts/make-appcast.py" --version "$VERSION" --build "$BUILD" \
    --url "https://github.com/nicemailer/nicemailer/releases/download/v$VERSION/$(basename "$ZIP")" \
    --signature "$ED_SIGNATURE" --length "$(stat -f %z "$ZIP")" --notes "$NOTES" > "$APPCAST"
  ASSETS+=("$DMG" "$ZIP" "$APPCAST")
done

echo
if [ "$NOTARIZE" = 0 ]; then
  echo "Not notarized (--no-notarize):"
else
  echo "Release ready:"
fi
for F in "${ASSETS[@]}"; do
  case "$F" in
    *.xml) echo "  $F" ;;
    *) echo "  $F  ($(du -h "$F" | cut -f1 | tr -d ' '), SHA-256 $(shasum -a 256 "$F" | cut -d' ' -f1))" ;;
  esac
done
if [ "$NOTARIZE" = 0 ]; then exit 0; fi

if [ "$ARCHS" != "$ARCHITECTURES" ]; then
  echo
  echo "Warning: only $ARCHS built. Published as the latest release, it leaves the apps of the other architecture without an appcast, so without updates, until the next release." >&2
fi
# The paths of the assets, quoted, for the command below.
PUBLISH=""
for F in "${ASSETS[@]}"; do PUBLISH="$PUBLISH \"$F\""; done
# The SHA-256 of each disk image, as `grep -e` patterns, for the check of
# the cask below. Each one sits on its own line of the cask (`sha256 arm:`
# and `intel:`), so the cask is up to date when grep counts as many
# matching lines as there are images.
CASK_SHAS=""
CASK_COUNT=0
for F in "${ASSETS[@]}"; do
  case "$F" in
    *.dmg)
      CASK_SHAS="$CASK_SHAS -e '\"$(shasum -a 256 "$F" | cut -d' ' -f1)\"'"
      CASK_COUNT=$((CASK_COUNT + 1))
      ;;
  esac
done
cat <<DONE

Test them on another Mac or user account, Intel included (specifications/plan-release.md,
section 5), then publish. Not as a pre-release: the apps find their appcast
at releases/latest, which skips pre-releases (docs/updates.md).
  git tag v$VERSION && git push origin v$VERSION
  gh release create v$VERSION$PUBLISH --title "NiceMailer $VERSION" --notes-file "$NOTES"

Then refresh the Homebrew cask instead of waiting for the tap's schedule,
and a minute later check that it serves these images:
  gh workflow run update-cask.yml -R nicemailer/homebrew-tap
  gh api repos/nicemailer/homebrew-tap/contents/Casks/nicemailer.rb -H 'Accept: application/vnd.github.raw' | grep -c -F$CASK_SHAS | grep -qx $CASK_COUNT && echo "Cask up to date: $VERSION" || echo "Cask not updated yet: gh run list -R nicemailer/homebrew-tap -L 1"
DONE
