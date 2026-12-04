#!/usr/bin/env bash
# Regenerate the synthetic KDBX fixtures with KeePassXC's own writer (keepassxc-cli).
#
# Fixtures contain no real data. The password is public on purpose: see fixtures/README.md.
# Usage: scripts/make-fixtures.sh   (needs keepassxc-cli on PATH)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/fixtures/kdbx"
XML="$ROOT/fixtures/xml/interop-sample.xml"
PW="ov-fixture-password"
# Low KDF time keeps tests fast. These vaults protect nothing.
KDF_MS=100

command -v keepassxc-cli >/dev/null || { echo "keepassxc-cli not found" >&2; exit 1; }
mkdir -p "$OUT"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cli() { printf '%s\n' "$PW" | keepassxc-cli "$@" -q; }

# 1. interop-sample.kdbx: imported from synthetic XML (custom fields, history, tags,
#    custom data, attachment, TOTP, passkey-shaped fields, deleted objects, KDBX 4.1 elements).
rm -f "$OUT/interop-sample.kdbx"
printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" "$XML" "$OUT/interop-sample.kdbx"
# A second attachment added through KeePassXC's own attachment code path.
printf 'Second synthetic attachment, added by keepassxc-cli.\n' > "$WORK/added-by-cli.txt"
cli attachment-import "$OUT/interop-sample.kdbx" "Untouched Entry" "added-by-cli.txt" "$WORK/added-by-cli.txt"
# An entry created through keepassxc-cli add (no import involved).
printf '%s\n%s\n' "$PW" "cli-added-secret" | keepassxc-cli add -q -p -u "erin" --url "https://cli.example.com" "$OUT/interop-sample.kdbx" "CLI Added Entry"

# 2. kdbx31-minimal.kdbx: created from scratch by keepassxc-cli db-create.
#    keepassxc-cli 2.8 defaults to AES-KDF, so KeePassXC writes this as KDBX 3.1. OxideVault
#    must open it read-only and refuse to save it (the keepass crate only writes KDBX 4).
rm -f "$OUT/minimal.kdbx" "$OUT/kdbx31-minimal.kdbx"
printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli db-create -q -p -t "$KDF_MS" "$OUT/kdbx31-minimal.kdbx"
printf '%s\n%s\n' "$PW" "minimal-secret" | keepassxc-cli add -q -p -u "frank" --url "https://minimal.example.com" "$OUT/kdbx31-minimal.kdbx" "Minimal Login"

echo "Fixtures written to $OUT:"
for f in "$OUT"/*.kdbx; do
  printf '  %s  ' "$(basename "$f")"
  head -c 12 "$f" | xxd -p | sed -E 's/^.{16}(..)(..)(..)(..)$/format v\4\3.\2\1 (hex)/'
done
