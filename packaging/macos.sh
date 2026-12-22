#!/bin/sh
# Makes dist/Khana-<version>-macos-<arch>.dmg for people and .zip for the updates from inside Khana.
# Usage: packaging/macos.sh [rust target]. Needs dmgbuild: pipx install dmgbuild==2.0.0
set -eu
cd "$(dirname "$0")/.."
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Khana.app

# The oldest macOS that Rust and gpui support together.
export MACOSX_DEPLOYMENT_TARGET=12.0
cargo build --release --locked --target "$target"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/$target/release/khana" "$app/Contents/MacOS/khana"
cp assets/logo/macos/icon.icns "$app/Contents/Resources/icon.icns"
cp LICENSE assets/fonts/*-OFL.txt "$app/Contents/Resources/"
sed "s/VERSION/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# Only a local signature: Apple silicon starts nothing without one. It names no developer.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

name="dist/Khana-$version-macos-${target%%-*}"
rm -f "$name.zip" "$name.dmg"
ditto -c -k --keepParent "$app" "$name.zip"
dmgbuild -s packaging/disk.py -D app="$app" Khana "$name.dmg"
hdiutil verify -quiet "$name.dmg"
ls -l "$name".*
