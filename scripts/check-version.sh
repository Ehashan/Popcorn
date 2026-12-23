#!/usr/bin/env bash
# Fails unless every file that states the version agrees, and a tag if given.
# Usage: scripts/check-version.sh [vX.Y.Z]
set -euo pipefail

cd "$(dirname "$0")/.."
app="$(sed -nE 's/^  "version": "([^"]+)".*/\1/p' src-tauri/tauri.conf.json)"
crate="$(sed -nE 's/^version = "([^"]+)".*/\1/p' src-tauri/Cargo.toml | head -n 1)"
lock="$(awk '/^name = "popcorn"$/ { getline; gsub(/version = |"/, ""); print }' src-tauri/Cargo.lock)"
if [[ -z "$app" || "$app" != "$crate" || "$app" != "$lock" ]]; then
  echo "error: versions differ: tauri.conf.json $app, Cargo.toml $crate, Cargo.lock $lock" >&2
  exit 1
fi
if [[ -n "${1:-}" && "$1" != "v$app" ]]; then
  echo "error: the tag is $1 but the app is $app" >&2
  exit 1
fi
echo "OK: version $app everywhere"
