#!/bin/bash
# Builds the disk image of a release of NiceMailer, signed and notarized
# (`make release`, docs/app-bundle.md, "Releases"; plan in
# specifications/plan-release.md).
#
# 1. scripts/make-bundle.sh --release: the app, signed with the Developer ID
#    Application identity, hardened runtime, secure timestamps, checked by
#    scripts/check-signature.sh.
# 2. A disk image (DMG) holding the app and a link to /Applications, the
#    usual "drag to install" window, signed too.
# 3. Notarization: Apple scans the image and the app in it for malware and
#    checks their signatures; without it Gatekeeper refuses a downloaded
#    app. `notarytool --wait` sends it and waits for the verdict (minutes).
# 4. Stapling: the ticket of the notarization is attached to the image, so
#    that Gatekeeper accepts it even offline on the first launch.
# 5. Gatekeeper's own verdict on the result (`spctl`), as on a user's Mac.
# 6. The appcast of the release (docs/updates.md): the image signed with
#    the EdDSA key of the updates (Sparkle's `sign_update`, which reads the
#    private key from the keychain), and appcast.xml written next to it
#    (scripts/make-appcast.py), to publish as an asset of the release.
#
# Before the build of a release (not with --no-notarize, which only checks
# the signature, between two releases too), two checks that would
# otherwise fail after it:
# - the tag v<version> must not exist yet: an existing one means the
#   version of Cargo.toml was not raised since the last release;
# - CHANGELOG.md must give the notes of the version (scripts/release-notes.py),
#   written to notes.md next to the image for `gh release create --notes-file`
#   (docs/app-bundle.md, "Release notes").
#
# Nothing is published: tagging, pushing, the GitHub release and the
# refresh of the Homebrew cask are left to the person who runs it (the
# commands are printed at the end).
#
# Why the cask is refreshed by hand: the tap nicemailer/homebrew-tap updates
# Casks/nicemailer.rb itself (its workflow update-cask.yml reads the latest
# release, downloads the image and writes its version and SHA-256), but on a
# schedule that GitHub delays by hours and stops after 60 days without
# activity in the tap. Starting that workflow right after the release makes
# `brew install --cask` serve the new version at once; the printed check
# compares the cask's sha256 with the image built here (docs/app-bundle.md,
# "Homebrew cask").
#
# Usage: scripts/make-release.sh [--no-notarize]
# --no-notarize: steps 1 and 2 only, to check the signature offline.
# NOTARY_PROFILE: the notarytool profile of the keychain, made once by
# `xcrun notarytool store-credentials` (default: nicemailer).
# SIGN_IDENTITY: the Developer ID identity, when several are in the keychain.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NOTARIZE=1
if [ "${1:-}" = "--no-notarize" ]; then NOTARIZE=0; shift; fi
PROFILE="${NOTARY_PROFILE:-nicemailer}"

VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -1)"
# A new directory for each run: a release never reuses the files of an
# earlier attempt (nor deletes anything).
OUT="$ROOT/dist/$VERSION-$(date +%Y%m%d-%H%M%S)"
DMG="$OUT/NiceMailer-$VERSION.dmg"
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
mkdir -p "$OUT"

# Checked before the long build: notarization would fail at the very end.
if [ "$NOTARIZE" = 1 ] && ! xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1; then
  echo "No notarytool profile \"$PROFILE\" in the keychain. Make it once with:" >&2
  echo "  xcrun notarytool store-credentials $PROFILE --apple-id <Apple ID> --team-id <team>" >&2
  exit 1
fi

"$ROOT/scripts/make-bundle.sh" --release "$OUT/app"
APP="$OUT/app/NiceMailer.app"
# The identity that signed the app signs the image (its first Authority).
IDENTITY="$(codesign -dvv "$APP" 2>&1 | sed -n 's/^Authority=//p' | head -1)"

echo "Making the disk image…"
IMAGE_SRC="$OUT/image"
mkdir -p "$IMAGE_SRC"
ditto "$APP" "$IMAGE_SRC/NiceMailer.app"
ln -s /Applications "$IMAGE_SRC/Applications"
hdiutil create -quiet -volname "NiceMailer $VERSION" -srcfolder "$IMAGE_SRC" -fs HFS+ -format UDZO -ov "$DMG"
codesign --force --sign "$IDENTITY" --timestamp "$DMG"

if [ "$NOTARIZE" = 0 ]; then
  echo "Not notarized (--no-notarize): $DMG"
  exit 0
fi

echo "Notarizing (a few minutes)…"
# The verdict, read from the JSON output rather than the exit code: an
# image refused ("Invalid") is a normal end of the command.
RESULT="$(xcrun notarytool submit "$DMG" --keychain-profile "$PROFILE" --wait --output-format json)"
STATUS="$(printf '%s' "$RESULT" | python3 -c 'import json, sys; print(json.load(sys.stdin).get("status", ""))')"
ID="$(printf '%s' "$RESULT" | python3 -c 'import json, sys; print(json.load(sys.stdin).get("id", ""))')"
if [ "$STATUS" != "Accepted" ]; then
  echo "Notarization: $STATUS. Apple's log, which names each problem:" >&2
  xcrun notarytool log "$ID" --keychain-profile "$PROFILE" >&2 || true
  exit 1
fi

xcrun stapler staple -q "$DMG"
xcrun stapler validate -q "$DMG"
# Gatekeeper's verdict on the image, then on the app in it, as a Mac that
# downloaded them would give it.
spctl --assess --type open --context context:primary-signature -v "$DMG"
MOUNT="$(mktemp -d)"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$MOUNT" "$DMG"
spctl --assess --type execute -v "$MOUNT/NiceMailer.app" || { hdiutil detach -quiet "$MOUNT"; exit 1; }
hdiutil detach -quiet "$MOUNT"

printf '%s\n' "$NOTES_TEXT" > "$NOTES"

echo "Signing the update for Sparkle…"
# Sparkle's tools come with its package (apps/NiceMailer/Package.swift),
# downloaded by the build of the app.
SIGN_UPDATE="$ROOT/apps/NiceMailer/.build/artifacts/sparkle/Sparkle/bin/sign_update"
# `-p` prints the signature alone; the private key is the one
# `generate_keys` put in the keychain (docs/updates.md, "Keys").
ED_SIGNATURE="$("$SIGN_UPDATE" -p "$DMG")"
BUILD="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP/Contents/Info.plist")"
APPCAST="$OUT/appcast.xml"
python3 -I "$ROOT/scripts/make-appcast.py" --version "$VERSION" --build "$BUILD" \
  --url "https://github.com/nicemailer/nicemailer/releases/download/v$VERSION/$(basename "$DMG")" \
  --signature "$ED_SIGNATURE" --length "$(stat -f %z "$DMG")" --notes "$NOTES" > "$APPCAST"

SHA="$(shasum -a 256 "$DMG" | cut -d' ' -f1)"
cat <<DONE

Release ready: $DMG
SHA-256: $SHA

Appcast: $APPCAST

Test it on another Mac or user account (specifications/plan-release.md,
section 5), then publish. Not as a pre-release: the apps find the appcast
at releases/latest, which skips pre-releases (docs/updates.md).
  git tag v$VERSION && git push origin v$VERSION
  gh release create v$VERSION "$DMG" "$APPCAST" --title "NiceMailer $VERSION" --notes-file "$NOTES"

Then refresh the Homebrew cask instead of waiting for the tap's schedule,
and a minute later check that it serves this image:
  gh workflow run update-cask.yml -R nicemailer/homebrew-tap
  gh api repos/nicemailer/homebrew-tap/contents/Casks/nicemailer.rb -H 'Accept: application/vnd.github.raw' | grep -q 'sha256 "$SHA"' && echo "Cask up to date: $VERSION" || echo "Cask not updated yet: gh run list -R nicemailer/homebrew-tap -L 1"
DONE
