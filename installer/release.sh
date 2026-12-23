#!/bin/sh
# Signs dist/Instalar-Checalisto-<version>.exe and publishes it as a GitHub release. Public: run it on purpose.
# Needs CHECALISTO_SIGNING_KEY in the environment, and the version's tag already pushed.
# usage: installer/release.sh <notes.md>
set -eu
cd "$(dirname "$0")/.."
NOTES=${1:?usage: installer/release.sh <notes.md>}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
EXE="dist/Instalar-Checalisto-$VERSION.exe"
[ -z "$(git status --porcelain)" ] || { echo "commit or stash your changes first" >&2; exit 1; }
[ "$(git rev-parse HEAD)" = "$(git rev-parse "v$VERSION^{commit}")" ] || { echo "HEAD is not tag v$VERSION" >&2; exit 1; }
cargo run -q -p checalisto-update --bin release-sign sign "$VERSION" "$EXE" > "$EXE.sig"
case $VERSION in *-*) PRE=--prerelease ;; *) PRE= ;; esac
gh release create "v$VERSION" --repo psyrax/checalisto --verify-tag $PRE --title "Checalisto $VERSION" \
  --notes-file "$NOTES" "$EXE" "$EXE.sig" dist/Instrucciones-Checalisto.pdf
