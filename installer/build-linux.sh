#!/bin/sh
# Builds dist/Checalisto-<version>-linux-amd64.deb. Runs inside a container on an x86-64 machine:
#   docker run --rm -v "$PWD:/src" -w /src rust:1-bullseye installer/build-linux.sh
# Bullseye on purpose: its older glibc (2.31) keeps the package working on Ubuntu 20.04 and later.
set -eu
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export CARGO_TARGET_DIR=target/linux
P=target/linux/deb
cargo build --release --locked -p checalisto
rm -rf $P; mkdir -p $P/DEBIAN dist
install -Dm755 target/linux/release/Checalisto $P/usr/bin/checalisto
install -Dm644 crates/app/assets/icon.png $P/usr/share/icons/hicolor/256x256/apps/checalisto.png
mkdir -p $P/usr/share/doc/checalisto $P/usr/share/applications
python3 installer/licenses.py x86_64-unknown-linux-gnu > $P/usr/share/doc/checalisto/copyright
cat > $P/usr/share/applications/checalisto.desktop <<D
[Desktop Entry]
Type=Application
Name=Checalisto
Comment=Entradas y salidas del personal
Exec=checalisto
Icon=checalisto
Categories=Office;
StartupWMClass=checalisto
D
# In Debian versions "~" sorts before the final release, which is what "-beta" means here.
cat > $P/DEBIAN/control <<C
Package: checalisto
Version: $(echo "$VERSION" | sed 's/-/~/')
Architecture: amd64
Maintainer: psyrax <psyrax@users.noreply.github.com>
Homepage: https://github.com/psyrax/checalisto
Section: misc
Priority: optional
Installed-Size: $(du -sk $P/usr | cut -f1)
Depends: libc6 (>= 2.31), libgcc-s1, libfontconfig1, libfreetype6, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, xdg-desktop-portal, xdg-desktop-portal-gtk | xdg-desktop-portal-backend
Recommends: policykit-1 | pkexec, tzdata
Description: Checador de entrada y salida del personal
 Entradas y salidas con PIN, correcciones con motivo y reportes en Excel.
 Los datos se guardan solo en esta computadora. Sin garantía y sin soporte.
C
dpkg-deb --root-owner-group --build $P "dist/Checalisto-$VERSION-linux-amd64.deb"
sha256sum "dist/Checalisto-$VERSION-linux-amd64.deb"
