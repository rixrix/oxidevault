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
APP="$DEST/OxideVault.app"
DEFAULT_VAULT="$ROOT/tmp-vaults/smoke.kdbx"

cargo build --release --manifest-path "$ROOT/Cargo.toml" -p oxidevault-app

if [ ! -f "$DEFAULT_VAULT" ]; then
  mkdir -p "$ROOT/tmp-vaults"
  cp "$ROOT/fixtures/kdbx/interop-sample.kdbx" "$DEFAULT_VAULT"
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$ROOT/target/release/oxidevault" "$APP/Contents/MacOS/oxidevault-bin"

# App icon: drawn from the script in the repo (brand primary tile), scaled with sips and packed
# with iconutil. Built in a temporary folder that is removed afterwards.
mkdir -p "$APP/Contents/Resources"
ICON_WORK="$(mktemp -d)"
trap 'rm -rf "$ICON_WORK"' EXIT
ICONSET="$ICON_WORK/AppIcon.iconset"
mkdir -p "$ICONSET"
python3 "$ROOT/crates/oxidevault-app/assets/icon/make_icon.py" "$ICON_WORK/base.png"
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

cat > "$APP/Contents/Info.plist" <<'EOF'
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
  <key>CFBundleShortVersionString</key><string>0.1.0-dev</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
</dict>
</plist>
EOF

echo "Built $APP"
