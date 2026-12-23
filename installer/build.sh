#!/bin/sh
# Builds dist/Instalar-Checalisto-<version>.exe inside an Apple `container`; nothing is installed on the Mac.
# First time: container build -t checalisto-build -f installer/Containerfile installer
set -eu
cd "$(dirname "$0")/.."
VERSION=${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
mkdir -p dist target/container-cargo
python3 installer/licenses.py x86_64-pc-windows-gnu > target/Licencias.txt
container run --rm -c 6 -m 6g -v "$PWD:/src" -v "$PWD/target/container-cargo:/usr/local/cargo/registry" -w /src \
  -e "VERSION=$VERSION" checalisto-build sh -euc '
    CARGO_TARGET_DIR=/src/target/windows cargo build --release --locked --target x86_64-pc-windows-gnu -p checalisto
    makensis -V2 -INPUTCHARSET UTF8 "-DVERSION=$VERSION" "-DNUMERIC=${VERSION%%-*}" installer/installer.nsi'
ls -l dist
shasum -a 256 "dist/Instalar-Checalisto-$VERSION.exe"
