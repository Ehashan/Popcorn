#!/usr/bin/env bash
# Writes the next version into every file that states it, and turns the
# changelog's "Unreleased" part into that version. Prints the new version.
# Usage: scripts/prepare-release.sh small|big|major|same
#   small  0.3.0 -> 0.3.1    big   0.3.0 -> 0.4.0    major  0.3.0 -> 1.0.0
#   same   keeps the number, for a version that was never released
set -euo pipefail

cd "$(dirname "$0")/.."
scripts/check-version.sh >&2
current="$(sed -nE 's/^  "version": "([^"]+)".*/\1/p' src-tauri/tauri.conf.json)"
IFS=. read -r major minor patch <<<"$current"
case "${1:-}" in
  small) next="$major.$minor.$((patch + 1))" ;;
  big) next="$major.$((minor + 1)).0" ;;
  major) next="$((major + 1)).0.0" ;;
  same) next="$current" ;;
  *) sed -n '2,7s/^# //p' "$0" >&2; exit 2 ;;
esac

NEXT="$next" TODAY="$(date +%Y-%m-%d)" perl -0777 -i -pe '
  my $v = $ENV{NEXT};
  die "error: CHANGELOG.md already has $v\n" if /^## \[\Q$v\E\]/m;
  /^## \[Unreleased\]\n(.*?)(?=^## \[)/ms or die "error: CHANGELOG.md has no Unreleased part\n";
  die "error: nothing is written under Unreleased in CHANGELOG.md\n" unless $1 =~ /^- /m;
  s/^## \[Unreleased\]\n/## [Unreleased]\n\n## [$v] - $ENV{TODAY}\n/m;
  s{^\[Unreleased\]: (\S+/compare/)(v[\d.]+)\.\.\.HEAD$}{[Unreleased]: $1v$v...HEAD\n[$v]: $1$2...v$v}m
    or die "error: CHANGELOG.md has no Unreleased link\n";
' CHANGELOG.md
# perl -i leaves the file alone when it dies, and set -e stops here.
export NEXT="$next"
perl -i -pe 's/^(  "version": ")[^"]+/$1$ENV{NEXT}/' src-tauri/tauri.conf.json
perl -0777 -i -pe 's/^(version = ")[^"]+/$1$ENV{NEXT}/m' src-tauri/Cargo.toml
perl -0777 -i -pe 's/(^name = "popcorn"\nversion = ")[^"]+/$1$ENV{NEXT}/m' src-tauri/Cargo.lock
scripts/check-version.sh "v$next" >&2
echo "$next"
