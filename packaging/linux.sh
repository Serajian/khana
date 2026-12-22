#!/bin/sh
# Makes dist/khana-<version>-linux-<arch>.tar.gz, and the AppImage if appimagetool is on the PATH.
set -eu
cd "$(dirname "$0")/.."
arch=$(uname -m)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=khana-$version-linux-$arch

cargo build --release --locked

tree=dist/$name
rm -rf "$tree"
mkdir -p "$tree/bin" "$tree/share/applications" "$tree/share/licenses/khana"
cp "${CARGO_TARGET_DIR:-target}/release/khana" "$tree/bin/khana"
cp packaging/khana.desktop "$tree/share/applications/khana.desktop"
cp LICENSE assets/fonts/*-OFL.txt "$tree/share/licenses/khana/"
for size in 16 24 32 48 64 128 256 512; do
    folder=$tree/share/icons/hicolor/${size}x$size/apps
    mkdir -p "$folder"
    cp "assets/logo/linux/icon-$size.png" "$folder/khana.png"
done
tar -C dist -czf "dist/$name.tar.gz" "$name"

if command -v appimagetool > /dev/null; then
    image=dist/Khana.AppDir
    rm -rf "$image"
    mkdir -p "$image"
    cp -R "$tree" "$image/usr"
    cp packaging/khana.desktop "$image/"
    cp assets/logo/linux/icon-256.png "$image/khana.png"
    ln -s usr/bin/khana "$image/AppRun"
    # The libraries stay those of the system: graphics and fonts have to match it.
    ARCH=$arch appimagetool --no-appstream "$image" "dist/Khana-$version-$arch.AppImage"
fi
ls -l dist
