#!/bin/sh
# Makes dist/khana-<version>-linux-<arch>.tar.gz, and the AppImage if appimagetool is on the PATH.
set -eu
cd "$(dirname "$0")/.."
arch=$(uname -m)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=khana-$version-linux-$arch

# The AppImage brings libraries in lib/khana. RPATH, not RUNPATH, also counts for what they need themselves.
cargo rustc --release --locked -- -C link-arg='-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib/khana'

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
    # Not every desktop has these. The others stay those of the system: graphics and fonts have to match it.
    mkdir "$image/usr/lib" "$image/usr/lib/khana"
    for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
        cp -L "$(ldd "$image/usr/bin/khana" | awk -v lib=$lib '$1 == lib { print $3 }')" "$image/usr/lib/khana/$lib"
    done
    for package in libxkbcommon0 libxcb-xkb1; do
        cp "/usr/share/doc/$package/copyright" "$image/usr/share/licenses/khana/$package.txt"
    done
    if ldd "$image/usr/bin/khana" | grep -vE '/lib/khana/|linux-vdso|ld-linux|lib(c|m|gcc_s|xcb|Xau|Xdmcp|bsd|md)\.so'; then
        echo "Not every desktop has the libraries above: put them into the AppImage too." >&2
        exit 1
    fi
    ARCH=$arch appimagetool --no-appstream "$image" "dist/Khana-$version-$arch.AppImage"
fi
ls -l dist
