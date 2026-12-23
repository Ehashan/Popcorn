#!/usr/bin/env bash
# Fails if code that depends on the operating system appears outside the
# platform layer: src-tauri/src/platform/ for Rust, ui/js/platform.js for the UI.
# A line that has to be an exception says "platform-ok".
set -euo pipefail

cd "$(dirname "$0")/.."
failed=0

rust='target_os|target_family|cfg(_attr)?\(.*\b(windows|unix)\b|std::os::(windows|unix|macos)|#\[link\('
if grep -rnE "$rust" src-tauri/src --include='*.rs' | grep -v '^src-tauri/src/platform/' | grep -v 'platform-ok'; then
  echo "error: move this into src-tauri/src/platform/" >&2
  failed=1
fi

ui='navigator\.(platform|userAgent)|⌘|⇧|Finder|File Explorer'
if grep -rnE "$ui" ui/js --include='*.js' | grep -v '^ui/js/platform\.js:' | grep -v 'platform-ok'; then
  echo "error: move this into ui/js/platform.js" >&2
  failed=1
fi

[[ "$failed" == 0 ]] || exit 1
echo "OK: code for one operating system is only in the platform layer"
