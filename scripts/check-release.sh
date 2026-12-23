#!/usr/bin/env bash
# Fails unless the version in the files can be released: it is the same
# everywhere, has its own part in the changelog, and has no tag yet.
# Usage: scripts/check-release.sh [file to write the release notes to]
set -euo pipefail

cd "$(dirname "$0")/.."
scripts/check-version.sh
version="$(sed -nE 's/^  "version": "([^"]+)".*/\1/p' src-tauri/tauri.conf.json)"

# GitHub shows every line break in release notes, so wrapped lines are joined.
notes="$(VERSION="$version" perl -0777 -ne '
  /^## \[\Q$ENV{VERSION}\E\] - \S+\n(.*?)(?=^## \[|^\[)/ms or exit;
  my $t = $1; $t =~ s/\n {2,}(?!- )(?=\S)/ /g; $t =~ s/^\s+|\s+$//g; print $t;
' CHANGELOG.md)"
if [[ -z "$notes" ]]; then
  echo "error: CHANGELOG.md has no part for $version. Run the Prepare release workflow first." >&2
  exit 1
fi

tag="$(git ls-remote --tags origin "refs/tags/v$version")"
if [[ -n "$tag" ]]; then
  echo "error: v$version is already released. Run the Prepare release workflow for a new number." >&2
  exit 1
fi
[[ -z "${1:-}" ]] || printf '%s\n' "$notes" >"$1"
echo "OK: v$version can be released"
