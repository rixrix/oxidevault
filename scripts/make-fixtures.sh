#!/usr/bin/env bash
# Regenerate the synthetic KDBX fixtures with KeePassXC's own writer (keepassxc-cli).
#
# Fixtures contain no real data. The password is public on purpose: see fixtures/README.md.
#
#   scripts/make-fixtures.sh                     write the new fixtures; existing ones are not touched
#   scripts/make-fixtures.sh --rebuild-original  also rebuild interop-sample.kdbx and kdbx31-minimal.kdbx
#                                                (their bytes change; tests depend on the committed files)
#   scripts/make-fixtures.sh --kdbx40            rebuild kdbx40-sample.kdbx (needs cargo)
#   scripts/make-fixtures.sh --large             write tmp-vaults/large.kdbx (5,000 entries, git-ignored)
#
# Needs keepassxc-cli on PATH.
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

# Synthetic large vault as KeePassXC-importable XML, to stdout. 20 groups x 250 entries.
# Entry UUIDs are base64 of readable 16-byte ASCII strings, like the other fixtures.
gen_large_xml() {
  python3 -I - <<'PY'
import base64, sys

def u(s):
    b = s.encode()
    assert len(b) == 16, s
    return base64.b64encode(b).decode()

T = "2026-01-02T03:04:05Z"
TIMES = ("<Times><CreationTime>%s</CreationTime><LastModificationTime>%s</LastModificationTime>"
         "<LastAccessTime>%s</LastAccessTime><ExpiryTime>%s</ExpiryTime><Expires>False</Expires>"
         "<UsageCount>0</UsageCount><LocationChanged>%s</LocationChanged></Times>") % ((T,) * 5)
w = sys.stdout.write
w('<?xml version="1.0" encoding="utf-8" standalone="yes"?>\n')
w('<KeePassFile><Meta><Generator>OxideVault fixture</Generator>'
  '<DatabaseName>OxideVault Large Synthetic</DatabaseName>'
  '<RecycleBinEnabled>False</RecycleBinEnabled>'
  '<RecycleBinUUID>AAAAAAAAAAAAAAAAAAAAAA==</RecycleBinUUID></Meta><Root>')
w('<Group><UUID>%s</UUID><Name>Root</Name>%s<IsExpanded>True</IsExpanded>' % (u("OvLgRoot00000000"), TIMES))
for g in range(1, 21):
    w('<Group><UUID>%s</UUID><Name>Group %02d</Name>%s<IsExpanded>False</IsExpanded>'
      % (u("OvLargeGroup%04d" % g), g, TIMES))
    for i in range(1, 251):
        n = (g - 1) * 250 + i
        w('<Entry><UUID>%s</UUID><IconID>0</IconID>%s' % (u("OvLargeEnt%06d" % n), TIMES))
        w('<String><Key>Title</Key><Value>Synthetic entry %05d</Value></String>' % n)
        w('<String><Key>UserName</Key><Value>user%05d</Value></String>' % n)
        w('<String><Key>Password</Key><Value ProtectInMemory="True">synthetic-pw-%05d</Value></String>' % n)
        w('<String><Key>URL</Key><Value>https://example.test/%05d</Value></String>' % n)
        w('</Entry>')
    w('</Group>')
w('</Group></Root></KeePassFile>\n')
PY
}

make_large() {
  local dest="$ROOT/tmp-vaults/large.kdbx"
  mkdir -p "$ROOT/tmp-vaults"
  rm -f "$dest"
  # The generated XML is vault content in plain text: it is passed through a pipe, never a file.
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" <(gen_large_xml) "$dest" >/dev/null
  echo "Large synthetic vault written (5,000 entries, git-ignored): $dest"
}

make_original() {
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
}

make_attachment() {
  # 5. kdbx31-attachment.kdbx: KDBX 3.1 (keepassxc-cli 2.8 default KDF), one entry with an attachment
  #    for the lifecycle round trip (upgrading must keep its bytes). ASCII only: keepassxc-cli's
  #    attachment-export --stdout is not byte-exact above 0x7f (see scripts/interop-roundtrip.sh).
  rm -f "$OUT/kdbx31-attachment.kdbx"
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli db-create -q -p -t "$KDF_MS" "$OUT/kdbx31-attachment.kdbx"
  printf '%s\n%s\n' "$PW" "attachment-secret" | keepassxc-cli add -q -p -u "gwen" --url "https://attachment.example.com" "$OUT/kdbx31-attachment.kdbx" "Attachment Login"
  python3 -I -c 'import sys; sys.stdout.buffer.write((bytes(range(32, 127)) + b"\n") * 8)' > "$WORK/attachment.txt"
  cli attachment-import "$OUT/kdbx31-attachment.kdbx" "Attachment Login" "notes.txt" "$WORK/attachment.txt"
}

make_new() {
  # 3. totp-sample.kdbx: one entry per TOTP storage format KeePassXC 2.8 reads
  #    (otp URL, legacy TOTP Seed + Settings "30;6", KeePass 2 TimeOtp-*, Steam "30;S").
  rm -f "$OUT/totp-sample.kdbx"
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" "$ROOT/fixtures/xml/totp-sample.xml" "$OUT/totp-sample.kdbx" >/dev/null
  # 4. recycle-bin-sample.kdbx: interop-sample's structure with the recycle bin enabled.
  rm -f "$OUT/recycle-bin-sample.kdbx"
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" "$ROOT/fixtures/xml/recycle-bin-sample.xml" "$OUT/recycle-bin-sample.kdbx" >/dev/null
  make_attachment
}

# kdbx40-sample.kdbx: KeePassXC writes KDBX 4.0 for an Argon2 vault without 4.1-only features.
# keepassxc-cli can't create an Argon2 vault itself, so OxideVault's driver creates it and
# keepassxc-cli then adds an entry, which rewrites the file in KeePassXC's own 4.0 form.
make_kdbx40() {
  local dest="$OUT/kdbx40-sample.kdbx"
  rm -f "$dest"
  printf '%s\n' "$PW" | cargo run -q --manifest-path "$ROOT/Cargo.toml" -p oxidevault-core --example ov -- new "$dest" "OxideVault KDBX 4.0 Sample" >/dev/null
  printf '%s\n%s\n' "$PW" "kdbx40-secret" | keepassxc-cli add -q -p -u "grace" --url "https://kdbx40.example.com" "$dest" "KDBX 4.0 Login" >/dev/null
}

if [ "${1:-}" = "--kdbx40" ]; then
  make_kdbx40
  exit 0
fi

if [ "${1:-}" = "--large" ]; then
  make_large
  exit 0
fi

if [ "${1:-}" = "--rebuild-original" ]; then
  make_original
fi
make_new

echo "Fixtures written to $OUT:"
for f in "$OUT"/*.kdbx; do
  printf '  %s  ' "$(basename "$f")"
  head -c 12 "$f" | xxd -p | sed -E 's/^.{16}(..)(..)(..)(..)$/format v\4\3.\2\1 (hex)/'
done
