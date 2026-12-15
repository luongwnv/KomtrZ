#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
OUT=dist/macos
APP="$OUT/KomtrZ.app"
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
if [ "${UNIVERSAL:-0}" = 1 ]; then
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  lipo -create target/aarch64-apple-darwin/release/komtrz target/x86_64-apple-darwin/release/komtrz -output "$APP/Contents/MacOS/KomtrZ"
else
  cargo build --release
  cp target/release/komtrz "$APP/Contents/MacOS/KomtrZ"
fi
ICONSET=$(mktemp -d)/KomtrZ.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/KomtrZ.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>KomtrZ</string>
  <key>CFBundleDisplayName</key><string>KomtrZ</string>
  <key>CFBundleIdentifier</key><string>dev.lit.komtrz</string>
  <key>CFBundleExecutable</key><string>KomtrZ</string>
  <key>CFBundleIconFile</key><string>KomtrZ</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --deep --sign - "$APP"
if [ "${UNIVERSAL:-0}" = 1 ]; then
  rm -f "$OUT/KomtrZ-$VERSION-macos-universal.zip"
  ditto -c -k --keepParent "$APP" "$OUT/KomtrZ-$VERSION-macos-universal.zip"
fi
echo "$APP"
