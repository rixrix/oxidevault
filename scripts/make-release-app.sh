#!/usr/bin/env bash
# Build a portable, unsigned macOS app bundle from the current checkout.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:?Usage: scripts/make-release-app.sh destination-directory}"
mkdir -p "$DEST"
WORK="$(mktemp -d "$DEST/.oxidevault-release.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/OxideVault.app"
BUILD_ID="${OV_BUILD_ID:-$(date -u +%Y%m%d.%H%M%S)}"
OV_BUILD_ID="$BUILD_ID" cargo build --locked --release --manifest-path "$ROOT/Cargo.toml" -p oxidevault-app
VERSION="$(cargo metadata --locked --manifest-path "$ROOT/Cargo.toml" --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "oxidevault-app"))')"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$WORK/AppIcon.iconset"
cp "$ROOT/target/release/oxidevault" "$APP/Contents/MacOS/OxideVault"
cp "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.txt" "$APP/Contents/Resources/"
swift "$ROOT/scripts/render-icon.swift" "$ROOT/docs/assets/oxidevault-icon.svg" "$WORK/base.png"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$WORK/base.png" --out "$WORK/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$WORK/base.png" --out "$WORK/AppIcon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$WORK/AppIcon.iconset" -o "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>OxideVault</string>
<key>CFBundleDisplayName</key><string>OxideVault</string>
<key>CFBundleIdentifier</key><string>dev.oxidevault.app</string>
<key>CFBundleExecutable</key><string>OxideVault</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$BUILD_ID</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>13.0</string>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
if [ -e "$DEST/OxideVault.app" ]; then
  echo "Destination already contains OxideVault.app" >&2
  exit 1
fi
mv "$APP" "$DEST/OxideVault.app"
echo "Built $DEST/OxideVault.app"
