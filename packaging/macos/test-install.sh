#!/usr/bin/env bash
# Opens the DMG, copies the app out as a user would, and checks that its
# signature holds, that libmpv loads and that the app stays open. Uses a
# temporary home folder, so your own library is not touched.
#
# Usage: packaging/macos/test-install.sh <path/to/Popcorn.dmg>
set -euo pipefail

DMG="${1:?usage: test-install.sh <path/to/Popcorn.dmg>}"
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/popcorn-test.XXXXXX")"
MOUNT="$WORK/mount"
PID=
cleanup() {
  [[ -n "$PID" ]] && kill "$PID" 2>/dev/null || true
  hdiutil detach "$MOUNT" -quiet 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir -p "$MOUNT" "$WORK/home"
hdiutil attach "$DMG" -mountpoint "$MOUNT" -nobrowse -readonly -quiet
[[ -L "$MOUNT/Applications" ]] || die "the DMG has no Applications link"
ditto "$MOUNT/Popcorn.app" "$WORK/Popcorn.app"
APP="$WORK/Popcorn.app"

codesign --verify --deep --strict "$APP" || die "the signature is broken"
[[ -f "$APP/Contents/Resources/licenses/THIRD_PARTY.md" ]] || die "the license texts are missing"
/usr/bin/python3 -c 'import ctypes, sys; ctypes.CDLL(sys.argv[1]).mpv_client_api_version' \
  "$APP/Contents/Frameworks/libmpv.2.dylib" || die "libmpv does not load"
echo "libmpv loads"

HOME="$WORK/home" "$APP/Contents/MacOS/popcorn" >"$WORK/log" 2>&1 &
PID=$!
sleep 8
kill -0 "$PID" 2>/dev/null || { cat "$WORK/log" >&2; die "Popcorn closed by itself"; }
[[ -f "$WORK/home/Library/Application Support/Popcorn/popcorn.db" ]] ||
  die "Popcorn did not create its library"
echo "Popcorn starts and stays open"
