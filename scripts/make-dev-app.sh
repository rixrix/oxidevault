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
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0-dev</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
</dict>
</plist>
EOF

echo "Built $APP"
