#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
docker run --rm --platform linux/amd64 -v "$PWD":/src -v komtrz-cargo-linux:/root/.cargo -w /src \
  -e CARGO_TARGET_DIR=/src/target/docker-ubuntu ubuntu:22.04 bash -ec '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq && apt-get install -y -qq curl ca-certificates build-essential pkg-config >/dev/null
    [ -x /root/.cargo/bin/cargo ] || curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null
    . /root/.cargo/env && rustup update stable >/dev/null 2>&1 || true
    cargo build --release'
PKG=dist/ubuntu/komtrz_${VERSION}_amd64
rm -rf "$PKG" && mkdir -p "$PKG/DEBIAN" "$PKG/usr/bin" "$PKG/usr/share/applications" "$PKG/usr/share/icons/hicolor/256x256/apps"
cp target/docker-ubuntu/release/komtrz "$PKG/usr/bin/komtrz"
sips -z 256 256 assets/icon.png --out "$PKG/usr/share/icons/hicolor/256x256/apps/komtrz.png" >/dev/null
cat > "$PKG/usr/share/applications/komtrz.desktop" <<DESK
[Desktop Entry]
Name=KomtrZ
Comment=System monitor
Exec=komtrz
Icon=komtrz
Terminal=false
Type=Application
Categories=System;Monitor;
StartupWMClass=dev.lit.komtrz
DESK
cat > "$PKG/DEBIAN/control" <<CTRL
Package: komtrz
Version: $VERSION
Architecture: amd64
Maintainer: KomtrZ
Depends: libgl1, libx11-6, libxcursor1, libxrandr2, libxi6, libxkbcommon-x11-0
Description: KomtrZ system monitor
CTRL
docker run --rm --platform linux/amd64 -v "$PWD/dist/ubuntu":/out ubuntu:22.04 bash -ec "dpkg-deb --root-owner-group --build /out/komtrz_${VERSION}_amd64 /out/komtrz_${VERSION}_amd64.deb >/dev/null"
rm -rf "$PKG"
tar -C target/docker-ubuntu/release -czf "dist/ubuntu/komtrz-$VERSION-linux-x64.tar.gz" komtrz
ls dist/ubuntu
