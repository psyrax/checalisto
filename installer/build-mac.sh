#!/bin/sh
# Builds dist/Checalisto-<version>-mac.dmg for Apple Silicon and Intel. Runs on a Mac with Xcode's tools.
# First time: rustup target add aarch64-apple-darwin x86_64-apple-darwin
# The app is only signed ad hoc: without a paid Developer ID, macOS asks people to allow it by hand.
set -eu
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=11.0
OUT=target/mac APP=target/mac/dmg/Checalisto.app DMG="dist/Checalisto-$VERSION-mac.dmg"
rm -rf "$OUT/dmg"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" dist
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  CARGO_TARGET_DIR=$OUT cargo build -q --release --locked --target $t -p checalisto
done
lipo -create -output "$APP/Contents/MacOS/Checalisto" "$OUT/aarch64-apple-darwin/release/Checalisto" "$OUT/x86_64-apple-darwin/release/Checalisto"
python3 installer/licenses.py aarch64-apple-darwin > "$APP/Contents/Resources/Licencias.txt"
cp installer/art/icon.icns "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Checalisto</string>
<key>CFBundleIdentifier</key><string>io.github.psyrax.checalisto</string>
<key>CFBundleExecutable</key><string>Checalisto</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>${VERSION%%-*}</string>
<key>CFBundleDevelopmentRegion</key><string>es</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.business</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSHumanReadableCopyright</key><string>GPL-3.0. Sin garantía y sin soporte.</string>
</dict></plist>
P
plutil -lint "$APP/Contents/Info.plist"
codesign --force --sign - "$APP"
codesign --verify --strict "$APP"
ln -s /Applications "$OUT/dmg/Aplicaciones"
hdiutil create -quiet -ov -volname Checalisto -srcfolder "$OUT/dmg" -format UDZO "$DMG"
shasum -a 256 "$DMG"
