# The two architectures NiceMailer is distributed for, and what each one
# is called where (docs/app-bundle.md, "Architectures"). Sourced by
# scripts/make-bundle.sh and scripts/make-release.sh, so that a name is
# written once:
#
#   architecture   Rust target            files of a release       appcast
#   arm64          aarch64-apple-darwin   NiceMailer-<v>-AppleSilicon.*   appcast.xml
#   x86_64         x86_64-apple-darwin    NiceMailer-<v>-Intel.*          appcast-intel.xml
#
# Two separate apps, not a universal one: each carries the code of its own
# architecture only, so that the Apple Silicon app, the most used, is not
# made heavier by Intel code (specifications/analyse-noyau-multiplateforme.md,
# section 6.1).
#
# The appcast of Apple Silicon keeps the name it always had: the apps
# already installed read appcast.xml at the URL compiled into them
# (SUFeedURL), and would never see an update published under another name.
#
# Usage: . "$ROOT/scripts/architectures.sh"   (bash, `set -euo pipefail`)

# The architectures, in the order a release builds them.
ARCHITECTURES="arm64 x86_64"

# Fails, with the list of valid names, on an unknown architecture.
arch_check() {
  case "${1:-}" in
    arm64|x86_64) ;;
    *) echo "Unknown architecture \"${1:-}\": expected one of $ARCHITECTURES." >&2; return 1 ;;
  esac
}

# The Rust target triple of an architecture.
arch_rust_target() {
  arch_check "$1" || return 1
  case "$1" in
    arm64) echo aarch64-apple-darwin ;;
    x86_64) echo x86_64-apple-darwin ;;
  esac
}

# The name users see in the files of a release: they know their Mac as
# "Apple Silicon" or "Intel", not by its instruction set.
arch_label() {
  arch_check "$1" || return 1
  case "$1" in
    arm64) echo AppleSilicon ;;
    x86_64) echo Intel ;;
  esac
}

# The file name of the appcast (Sparkle's feed) of an architecture.
arch_appcast() {
  arch_check "$1" || return 1
  case "$1" in
    arm64) echo appcast.xml ;;
    x86_64) echo appcast-intel.xml ;;
  esac
}

# The architecture of this Mac (`uname -m`: arm64 or x86_64). A shell run
# under Rosetta says x86_64, which is then what it builds by default.
arch_host() {
  uname -m
}

# Fails, saying how to fix it, when the Rust standard library of the
# target of an architecture is not installed. The Rust of Homebrew only has
# the one of its own Mac: building for the other architecture needs rustup,
# which installs both targets from rust-toolchain.toml.
arch_check_rust() {
  local target libdir
  target="$(arch_rust_target "$1")" || return 1
  # The directory of the target's libraries, printed even when it does not
  # exist; `libstd-*.rlib` in it is the standard library.
  libdir="$(rustc --print target-libdir --target "$target" 2>/dev/null || true)"
  if [ -z "$libdir" ] || ! compgen -G "$libdir/libstd-*.rlib" >/dev/null; then
    echo "The Rust standard library of $target is not installed: $1 cannot be built." >&2
    if command -v rustup >/dev/null 2>&1; then
      echo "Install it with: rustup target add $target" >&2
    else
      echo "Replace the Rust of Homebrew, which has the native target only, by rustup (docs/app-bundle.md, \"Architectures\"):" >&2
      echo "  brew uninstall rust, then install rustup from https://rustup.rs" >&2
      echo "then run cargo once in the repository: rustup reads rust-toolchain.toml and installs both targets." >&2
    fi
    return 1
  fi
}
