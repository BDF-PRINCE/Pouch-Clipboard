#!/usr/bin/env bash
# Build Pouch-<version>-x86_64.AppImage into dist/.
# Needs appimagetool on PATH (or APPIMAGETOOL=/path/to/appimagetool).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
TOOL=${APPIMAGETOOL:-appimagetool}
APPDIR=target/Pouch.AppDir

# Build inside Debian 11 when Docker is available, so the AppImage runs on
# any distro with glibc 2.31+ (Ubuntu 20.04, Debian 11, ...). NATIVE=1 skips it.
if [ "${NATIVE:-0}" != 1 ] && command -v docker >/dev/null; then
    mkdir -p target/docker-cargo
    docker run --rm -u "$(id -u):$(id -g)" \
        -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/src/target/portable \
        -v "$PWD/target/docker-cargo:/cargo" -v "$PWD:/src" -w /src \
        rust:1-bullseye cargo build --release
    BIN=target/portable/release/pouch
else
    cargo build --release
    BIN=target/release/pouch
fi

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/256x256/apps"
cp "$BIN" "$APPDIR/usr/bin/pouch"

"$BIN" write-icon "$APPDIR/pouch.png"
cp "$APPDIR/pouch.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/pouch.png"
ln -sf pouch.png "$APPDIR/.DirIcon"

cat > "$APPDIR/pouch.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Pouch Clipboard
GenericName=Clipboard Manager
Comment=Windows 11 style clipboard history with an encrypted secret vault and emoji picker
Exec=pouch
Icon=pouch
Categories=Utility;
Keywords=clipboard;history;emoji;paste;
StartupNotify=false
X-AppImage-Version=$VERSION
DESKTOP
cp "$APPDIR/pouch.desktop" "$APPDIR/usr/share/applications/pouch.desktop"

cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/pouch" "$@"
APPRUN
chmod +x "$APPDIR/AppRun"

mkdir -p dist
# Write beside and rename, so a running copy of the old AppImage is no obstacle.
ARCH=x86_64 "$TOOL" --no-appstream "$APPDIR" "dist/.Pouch-$VERSION-x86_64.AppImage.new"
mv -f "dist/.Pouch-$VERSION-x86_64.AppImage.new" "dist/Pouch-$VERSION-x86_64.AppImage"
echo "Built dist/Pouch-$VERSION-x86_64.AppImage"
