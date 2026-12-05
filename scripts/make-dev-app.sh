#!/usr/bin/env bash
# Build a temporary, unsigned OxideVault.app for local use and put it on the Desktop.
# Re-run after code changes. Not a distributable package.
#
# Usage: scripts/make-dev-app.sh [destination-dir]   (default: ~/Desktop)
# The app opens $OV_VAULT if set, else the vault path recorded at build time (if that file
# exists), else starts on the unlock screen with an empty path.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:-$HOME/Desktop}"
mkdir -p "$DEST"
BUILD_WORK="$(mktemp -d "$DEST/.oxidevault-build.XXXXXX")"
trap 'rm -rf "$BUILD_WORK"' EXIT
APP="$BUILD_WORK/OxideVault.app"
DEFAULT_VAULT="$ROOT/tmp-vaults/studio-demo.kdbx"

BUILD_ID="$(date -u +%Y%m%d.%H%M%S)"
OV_BUILD_ID="$BUILD_ID" cargo build --release --manifest-path "$ROOT/Cargo.toml" -p oxidevault-app

if [ ! -f "$DEFAULT_VAULT" ]; then
  mkdir -p "$ROOT/tmp-vaults"
  cp "$ROOT/fixtures/kdbx/studio.kdbx" "$DEFAULT_VAULT"
fi

mkdir -p "$APP/Contents/MacOS"
cp "$ROOT/target/release/oxidevault" "$APP/Contents/MacOS/oxidevault-bin"

# Render the supplied copper shield and package all native icon sizes.
mkdir -p "$APP/Contents/Resources"
ICON_WORK="$BUILD_WORK"
ICONSET="$ICON_WORK/AppIcon.iconset"
mkdir -p "$ICONSET"
swift "$ROOT/scripts/render-icon.swift" "$ROOT/docs/assets/oxidevault-icon.svg" "$ICON_WORK/base.png"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ICON_WORK/base.png" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$ICON_WORK/base.png" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/MacOS/OxideVault" <<EOF
#!/bin/sh
DIR="\$(cd "\$(dirname "\$0")" && pwd)"
VAULT="\${OV_VAULT:-$DEFAULT_VAULT}"
if [ -f "\$VAULT" ]; then exec "\$DIR/oxidevault-bin" "\$VAULT"; fi
exec "\$DIR/oxidevault-bin"
EOF
chmod +x "$APP/Contents/MacOS/OxideVault"

VERSION="$(cargo metadata --manifest-path "$ROOT/Cargo.toml" --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "oxidevault-app"))')"
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>OxideVault</string>
  <key>CFBundleDisplayName</key><string>OxideVault</string>
  <key>CFBundleIdentifier</key><string>dev.oxidevault.app.local</string>
  <key>CFBundleExecutable</key><string>OxideVault</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUILD_ID</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
</dict>
</plist>
EOF

plutil -lint "$APP/Contents/Info.plist" >/dev/null
if [ -e "$DEST/OxideVault.app" ]; then
  mv "$DEST/OxideVault.app" "$BUILD_WORK/previous.app"
fi
if ! mv "$APP" "$DEST/OxideVault.app"; then
  if [ -e "$BUILD_WORK/previous.app" ]; then mv "$BUILD_WORK/previous.app" "$DEST/OxideVault.app"; fi
  exit 1
fi
echo "Built $DEST/OxideVault.app"
