#!/bin/sh
# Signs the packages in dist/ and publishes them as a GitHub release. Public: run it on purpose.
# Needs CHECALISTO_SIGNING_KEY in the environment, and the version's tag already pushed.
# usage: installer/release.sh <notes.md>
set -eu
cd "$(dirname "$0")/.."
NOTES=${1:?usage: installer/release.sh <notes.md>}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -z "$(git status --porcelain)" ] || { echo "commit or stash your changes first" >&2; exit 1; }
[ "$(git rev-parse HEAD)" = "$(git rev-parse "v$VERSION^{commit}")" ] || { echo "HEAD is not tag v$VERSION" >&2; exit 1; }
# These names are the ones each app looks for: see installer_name() in crates/update/src/lib.rs.
set -- "dist/Instalar-Checalisto-$VERSION.exe" "dist/Checalisto-$VERSION-mac.dmg" "dist/Checalisto-$VERSION-linux-amd64.deb"
for f; do
  [ -f "$f" ] || { echo "missing $f: build it first" >&2; exit 1; }
done
for f; do
  cargo run -q -p checalisto-update --bin release-sign sign "$VERSION" "$f" > "$f.sig"
done
case $VERSION in *-*) PRE=--prerelease ;; *) PRE= ;; esac
gh release create "v$VERSION" --repo psyrax/checalisto --verify-tag $PRE --title "Checalisto $VERSION" \
  --notes-file "$NOTES" "$@" "$1.sig" "$2.sig" "$3.sig" dist/Instrucciones-Checalisto.pdf
