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
#   scripts/make-fixtures.sh --corpus            rebuild the compatibility corpus: kdbx4-argon2id.kdbx, kdbx4-aes.kdbx,
#                                                kdbx4-unicode.kdbx (needs cargo; the 8 MiB attachment vault is made at test time)
#   scripts/make-fixtures.sh --demo              rebuild Studio and Field Notes for screen reviews
#   scripts/make-fixtures.sh --imports           write fixtures/imports/onepassword-rich.1pux (Python zipfile only)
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

# Compatibility corpus (sprint 04, step 5.3). keepassxc-cli can only write AES-KDF vaults, so:
#   kdbx4-aes.kdbx      keepassxc-cli import of fixtures/xml/corpus-aes.xml (a group tag makes it KDBX 4; AES-KDF kept)
#   kdbx4-unicode.kdbx  keepassxc-cli import of fixtures/xml/corpus-unicode.xml (emoji, RTL, combining, multi-line; AES-KDF, KDBX 4 via a group tag;
#                       without a 4.x-only element KeePassXC would write KDBX 3.1)
#   kdbx4-argon2id.kdbx OxideVault creates it and switches the KDF to Argon2id (8 MiB, 2 iterations, 2 threads);
#                       keepassxc-cli then adds an entry, which rewrites the file in KeePassXC's own form
make_corpus() {
  local ov argon="$OUT/kdbx4-argon2id.kdbx"
  cargo build -q --manifest-path "$ROOT/Cargo.toml" -p oxidevault-core --example ov
  ov="$ROOT/target/debug/examples/ov"
  rm -f "$OUT/kdbx4-aes.kdbx" "$OUT/kdbx4-unicode.kdbx" "$argon"
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" "$ROOT/fixtures/xml/corpus-aes.xml" "$OUT/kdbx4-aes.kdbx" >/dev/null
  printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t "$KDF_MS" "$ROOT/fixtures/xml/corpus-unicode.xml" "$OUT/kdbx4-unicode.kdbx" >/dev/null
  printf '%s\n' "$PW" | "$ov" new "$argon" "OxideVault Corpus Argon2id" >/dev/null
  printf '%s\n' "$PW" | "$ov" set "$argon" --kdf argon2id:2:8192:2 >/dev/null
  printf '%s\n' "$PW" | "$ov" mkgroup "$argon" / "Work" >/dev/null
  printf '%s\ncorpus-argon2id-secret\n' "$PW" | "$ov" create "$argon" / "Argon2id Login" --username "harriet" >/dev/null
  printf '%s\n' "$PW" | "$ov" set-tags "$argon" "Argon2id Login" "corpus,argon2id" >/dev/null
  printf '%s\nargon2id-field-value\n' "$PW" | "$ov" set-field "$argon" "Argon2id Login" "Region" >/dev/null
  printf '%s\ncorpus-argon2id-work\n' "$PW" | "$ov" create "$argon" "Work" "Work Login" --username "ivan" >/dev/null
  printf '%s\n%s\n' "$PW" "kpxc-added-secret" | keepassxc-cli add -q -p -u "judy" --url "https://argon2id.example.test" "$argon" "KeePassXC Added" >/dev/null
  rm -f "$OUT/kdbx4-argon2id.old.kdbx"   # the save path's backup of the previous file
  echo "Corpus written to $OUT: kdbx4-aes.kdbx kdbx4-unicode.kdbx kdbx4-argon2id.kdbx"
}

# onepassword-rich.1pux: a synthetic 1Password unencrypted export (a zip with export.attributes,
# export.data and one attached file), built with Python's zipfile. Fixed timestamps keep rebuilds stable.
make_imports() {
  local dest="$ROOT/fixtures/imports/onepassword-rich.1pux"
  python3 -I - "$dest" <<'PY'
import json, sys, zipfile

ATTACHMENT = b"Attachment for the rich 1PUX sample.\nLine two, plain ASCII.\n"
DOC = "DOC00000000000000000000R01"
STAMP = (2026, 1, 2, 3, 4, 6)

def login(uuid, cat, title, sub, url, urls, tags, user, pw, sections, notes=""):
    return {"uuid": uuid, "favIndex": 0, "createdAt": 1700000000, "updatedAt": 1700000100,
            "state": "active", "categoryUuid": cat,
            "details": {"loginFields": [
                {"value": user, "id": "", "name": "username", "fieldType": "T", "designation": "username"},
                {"value": pw, "id": "", "name": "password", "fieldType": "P", "designation": "password"}],
                "notesPlain": notes, "sections": sections, "passwordHistory": []},
            "overview": {"title": title, "subtitle": sub, "url": url, "urls": urls, "tags": tags}}

def note(uuid, title, text, tags=(), state="active"):
    return {"uuid": uuid, "favIndex": 0, "createdAt": 1700000000, "updatedAt": 1700000100,
            "state": state, "categoryUuid": "003",
            "details": {"notesPlain": text, "sections": []},
            "overview": {"title": title, "subtitle": "", "url": "", "urls": [], "tags": list(tags)}}

def urls(*pairs):
    return [{"label": l, "url": u} for l, u in pairs]

def totp_section(title, otp):
    return [{"title": "Security", "name": "Section_1", "fields": [
        {"title": "one-time password", "id": "TOTP_1", "value": {"totp": otp}}]}]

items_family_personal = [
    login("ITEM0000000000000000R00001", "001", "Example Site", "frank.rich", "https://site.example.com",
          urls(("website", "https://site.example.com"), ("mobile", "https://m.example.com")),
          ["shopping", "family"], "frank.rich", "op-rich-site-001",
          [{"title": "Security", "name": "Section_1", "fields": [
              {"title": "Recovery email", "id": "f1", "value": {"email": {"email_address": "frank.recovery@example.com", "provider": None}}},
              {"title": "PIN", "id": "f2", "value": {"concealed": "op-rich-pin-4417"}},
              {"title": "one-time password", "id": "TOTP_1", "value": {"totp": "otpauth://totp/Example%20Site:frank.rich?secret=KRSXG5CTMVRXEZLU&period=30&digits=6&issuer=Example%20Site"}},
              {"title": "Birthday", "id": "f3", "value": {"date": 946684800}}]}]),
    login("ITEM0000000000000000R00002", "001", "Example Mail", "frank.rich@example.com", "https://mail.example.com",
          urls(("website", "https://mail.example.com")), ["family"], "frank.rich@example.com", "op-rich-mail-002",
          totp_section("Example Mail", "otpauth://totp/Example%20Mail:frank?secret=MFRGGZDFMZTWQ2LK&period=30&digits=6&issuer=Example%20Mail"),
          notes="Zweite Zeile: Grüße, Ælfred, 東京."),
    {"uuid": "ITEM0000000000000000R00003", "favIndex": 0, "createdAt": 1700000000, "updatedAt": 1700000100,
     "state": "active", "categoryUuid": "006",
     "details": {"documentAttributes": {"fileName": "notes.txt", "documentId": DOC, "decryptedSize": len(ATTACHMENT)},
                 "sections": []},
     "overview": {"title": "Example Document", "subtitle": "notes.txt", "url": "", "urls": [], "tags": []}},
    {"uuid": "ITEM0000000000000000R00004", "favIndex": 0, "createdAt": 1700000000, "updatedAt": 1700000100,
     "state": "active", "categoryUuid": "002",
     "details": {"sections": [{"title": "", "name": "", "fields": [
         {"title": "cardholder", "id": "cardholder", "value": {"string": "Frank Rich-Example"}},
         {"title": "number", "id": "ccnum", "value": {"creditCardNumber": "9999 0000 1111 2222"}},
         {"title": "type", "id": "type", "value": {"creditCardType": "visa"}},
         {"title": "expiry date", "id": "expiry", "value": {"monthYear": 203104}}]}]},
     "overview": {"title": "Example Card", "subtitle": "", "url": "", "urls": [], "tags": []}},
    note("ITEM0000000000000000R00005", "Garden Club Note", "Renewal in spring. Mitglieder: Jörg, Renée, Ñoño.", ["hobby"]),
    {"uuid": "ITEM0000000000000000R00006", "favIndex": 0, "createdAt": 1700000000, "updatedAt": 1700000100,
     "state": "trashed", "categoryUuid": "001",
     "details": {"loginFields": [{"value": "retired", "id": "", "name": "username", "fieldType": "T", "designation": "username"}],
                 "sections": [], "passwordHistory": []},
     "overview": {"title": "Retired Login", "subtitle": "", "url": "", "urls": [], "tags": []}},
]
items_family_shared = [
    note("ITEM0000000000000000R00007", "Office Wi-Fi", "SSID: example-office\nRouter label: café-2."),
    login("ITEM0000000000000000R00008", "001", "Library Login", "frank.library", "https://library.example.com",
          urls(("website", "https://library.example.com"), ("catalogue", "https://catalogue.example.net"),
               ("help", "https://help.example.org")),
          ["reading"], "frank.library", "op-rich-library-008",
          totp_section("Library Login", "otpauth://totp/Library:frank?secret=ONSWG4TFOQ2TSMBR&period=30&digits=6&issuer=Library")),
    note("ITEM0000000000000000R00009", "Recipe Box", "Crème brûlée: six yolks, one vanilla pod, a pinch of salt.", ["food"]),
]
items_work_engineering = [
    login("ITEM0000000000000000R00010", "001", "Build Server", "ci-rich", "https://ci.example.com",
          urls(("website", "https://ci.example.com")), ["work", "ci"], "ci-rich", "op-rich-build-010",
          [{"title": "Deploy", "name": "Section_1", "fields": [
              {"title": "Region", "id": "region", "value": {"string": "eu-west"}},
              {"title": "one-time password", "id": "TOTP_1", "value": {"totp": "otpauth://totp/Build:ci?secret=GEZDGNBVGY3TQOJQ&period=30&digits=6&issuer=Build"}}]}]),
    login("ITEM0000000000000000R00011", "001", "Status Page", "ops-rich", "https://status.example.com",
          urls(("website", "https://status.example.com"), ("feed", "https://status.example.net/feed")),
          ["work"], "ops-rich", "op-rich-status-011", []),
    note("ITEM0000000000000000R00012", "Lab Notes", "Staging is a throw-away copy. Ticket numbers are fake.", ["work"], state="archived"),
]

data = {"accounts": [
    {"attrs": {"accountName": "Example Family", "name": "Example Family", "email": "frank.rich@example.com",
               "uuid": "ACCTRICH000000000000001"},
     "vaults": [
        {"attrs": {"uuid": "VAULTRICH0000000000001", "name": "Personal", "desc": "", "type": "P"},
         "items": items_family_personal},
        {"attrs": {"uuid": "VAULTRICH0000000000002", "name": "Shared", "desc": "", "type": "U"},
         "items": items_family_shared}]},
    {"attrs": {"accountName": "Example Work", "name": "Example Work", "email": "ops-rich@example.com",
               "uuid": "ACCTRICH000000000000002"},
     "vaults": [
        {"attrs": {"uuid": "VAULTRICH0000000000003", "name": "Engineering", "desc": "", "type": "U"},
         "items": items_work_engineering}]},
]}

attributes = {"version": 3, "description": "1Password Unencrypted Export", "createdAt": 1700000200}

def write(z, name, data_bytes):
    info = zipfile.ZipInfo(name, date_time=STAMP)
    info.compress_type = zipfile.ZIP_DEFLATED
    z.writestr(info, data_bytes)

with zipfile.ZipFile(sys.argv[1], "w") as z:
    write(z, "export.attributes", json.dumps(attributes).encode())
    write(z, "export.data", json.dumps(data, ensure_ascii=False).encode("utf-8"))
    write(z, "files/" + DOC + "__notes.txt", ATTACHMENT)
PY
  echo "Written: $dest"
}

if [ "${1:-}" = "--demo" ]; then
  for sample in studio field-notes; do
    printf '%s\n' '@dminpw' '@dminpw' | keepassxc-cli import -q -p -t "$KDF_MS" "$ROOT/fixtures/xml/$sample.xml" "$WORK/$sample.kdbx"
    mv "$WORK/$sample.kdbx" "$OUT/$sample.kdbx"
  done
  exit 0
fi

if [ "${1:-}" = "--kdbx40" ]; then
  make_kdbx40
  exit 0
fi

if [ "${1:-}" = "--large" ]; then
  make_large
  exit 0
fi

if [ "${1:-}" = "--corpus" ]; then
  make_corpus
  exit 0
fi

if [ "${1:-}" = "--imports" ]; then
  make_imports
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
