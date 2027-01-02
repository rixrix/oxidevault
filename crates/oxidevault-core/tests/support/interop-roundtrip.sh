#!/usr/bin/env bash
# @see docs/specs/110-kdbx-storage/spec.md [FR-2]
# @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
# KeePassXC <-> OxideVault round trip on a disposable vault.
#
#   1. KeePassXC (keepassxc-cli) creates a fresh vault from the synthetic XML fixture.
#   2. OxideVault rejects a wrong password.
#   3. OxideVault edits one login and saves.
#   4. KeePassXC reopens it: the edit is there, the old version is in history, and every
#      untouched entry, custom field, attachment and TOTP is byte-for-byte the same.
#   5. A save into a read-only directory fails and leaves the vault untouched.
#   6. KeePassXC edits the vault again and OxideVault reopens it (other direction).
#   7-14. One section per write feature: create, group, move, rename and delete group, custom
#      fields (plain, protected), tags, attachment add and detach, duplicate, delete (bin disabled),
#      recycle bin delete and restore, TOTP codes for every storage format, and a key-file vault.
#      Each has a "KeePassXC sees it" check and an "everything else identical" check.
#   15-18. Vault lifecycle: create (password, key file only, both), upgrade KDBX 3.1 to 4 (with and
#      without an attachment), and re-key. Checked with KeePassXC 2.8 in both directions.
#   19-21. Rich synthetic exports (fixtures/imports/*-rich.*): each imports into a fresh vault and
#      KeePassXC lists the same groups and titles, one login, TOTP codes and (1PUX) the attachment match;
#      ov export-csv then imports into another fresh vault with the same titles; ov set --name shows
#      in keepassxc-cli db-info.
#
# Decrypted data is only ever piped between processes or hashed; nothing unencrypted is written
# to disk. The vault and password are synthetic. Usage: crates/oxidevault-core/tests/support/interop-roundtrip.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
PW="ov-fixture-password"
RUN="$ROOT/tmp-vaults/run-$(date -u +%Y%m%dT%H%M%SZ)"
VAULT="$RUN/interop.kdbx"
mkdir -p "$RUN"

pass=0; fail=0
ok()   { echo "  PASS  $*"; pass=$((pass + 1)); }
bad()  { echo "  FAIL  $*"; fail=$((fail + 1)); }
check(){ if [ "$1" = "$2" ]; then ok "$3"; else bad "$3 (expected '$2', got '$1')"; fi; }

kpxc() { printf '%s\n' "$PW" | keepassxc-cli "$@" -q 2>/dev/null; }
attr() { kpxc show -s -a "$2" "$VAULT" "$1"; }
entry_hash() { kpxc show -s --all --show-attachments "$VAULT" "$1" | shasum -a 256 | cut -c1-16; }
att_hash() { kpxc attachment-export --stdout "$VAULT" "$1" "$2" | shasum -a 256 | cut -c1-16; }
history_count() {
  kpxc export -f xml "$VAULT" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
title = sys.argv[1]
for e in ET.parse(sys.stdin).iter("Entry"):
    if any(s.findtext("Key") == "Title" and s.findtext("Value") == title for s in e.findall("String")):
        h = e.find("History"); print(0 if h is None else len(h.findall("Entry"))); break
' "$1"
}

# Passwords of an entry's stored history versions in file order, comma-separated.
history_passwords() {
  kpxc export -f xml "$VAULT" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
title = sys.argv[1]
for e in ET.parse(sys.stdin).iter("Entry"):
    if any(s.findtext("Key") == "Title" and s.findtext("Value") == title for s in e.findall("String")):
        h = e.find("History")
        print(",".join(next((s.findtext("Value") or "" for s in v.findall("String") if s.findtext("Key") == "Password"), "") for v in (h.findall("Entry") if h is not None else [])))
        break
' "$1"
}

# Hash KeePassXC's own full XML export of: every entry except the edited one (with history),
# the edited entry minus the fields we changed, the vault metadata, the group tree (names,
# settings, custom data) and the deleted-objects list. One line per part: "<part> <hash>".
xml_parts() {
  kpxc export -f xml "$VAULT" | python3 -I -c '
import sys, hashlib, copy, xml.etree.ElementTree as ET
edited_title, edited_uuid = sys.argv[1], sys.argv[2]
root = ET.parse(sys.stdin).getroot()
# KeePassXC stamps an internal "_LAST_MODIFIED" custom-data item with the current time when it
# loads custom data (keepassxc src/core/CustomData.cpp, CustomData::set / updateLastModified).
# It differs on every export, so it is not vault data. Drop it before comparing.
# KeePassXC also exports custom-data items in hash order, which varies between runs on the same
# file, so compare them sorted by key. Whitespace between elements is formatting only.
for cd in root.iter("CustomData"):
    items = [i for i in cd.findall("Item") if i.findtext("Key") != "_LAST_MODIFIED"]
    for i in list(cd): cd.remove(i)
    cd.extend(sorted(items, key=lambda i: i.findtext("Key")))
for el in root.iter():
    if el.text is not None and not el.text.strip(): el.text = None
    el.tail = None
h = lambda el: hashlib.sha256(ET.tostring(el)).hexdigest()[:16]
meta = root.find("Meta")
for tag in ("Generator", "SettingsChanged"):   # writer metadata
    for x in meta.findall(tag): meta.remove(x)
print("meta", h(meta))
print("deleted-objects", h(root.find("Root/DeletedObjects")))
for g in root.iter("Group"):
    gg = copy.deepcopy(g)
    for x in list(gg):
        if x.tag in ("Entry", "Group"): gg.remove(x)
    print("group:" + g.findtext("Name"), h(gg))
for e in root.iter("Entry"):
    if e.find("..") is not None: pass
for g in root.iter("Group"):
    for e in g.findall("Entry"):
        uuid = e.findtext("UUID")
        if uuid == edited_uuid:
            e = copy.deepcopy(e)
            for s in list(e.findall("String")):
                if s.findtext("Key") in ("Title", "UserName", "Password", "Notes"): e.remove(s)
            times = e.find("Times")
            for t in ("LastModificationTime", "LastAccessTime"):
                for x in times.findall(t): times.remove(x)
            for x in e.findall("History"): e.remove(x)
            print("edited-entry-rest:" + uuid, h(e))
        else:
            print("entry:" + uuid, h(e))
' "Example Login" "T3ZGaXh0dXJlRW50cnkwMQ=="
}

# ---- helpers for steps 7-14 ----

XML2="$ROOT/fixtures/keys/xml2.keyx"

# ov_do <label> <stdin text> <ov arguments...>: runs OxideVault. Passes if it exits 0 and prints
# "saved"; a failure is recorded, not an abort. The stdin text is printf %b (so \n is a newline).
ov_do() {
  local label="$1" input="$2" out rc=0
  shift 2
  out="$(printf '%b' "$input" | "$OV" "$@" 2>&1)" || rc=$?
  if [ "$rc" -eq 0 ] && [ "$(tail -n 1 <<< "$out")" = "saved" ]; then ok "$label"; else bad "$label (ov exited $rc: $out)"; fi
}

# Group path of an entry as keepassxc-cli ls -R shows it ("/" for the root), or "missing".
where_is() {  # <vault> <title>
  kpxc ls -R "$1" | awk -v t="$2" '
    /\/$/ { cur = substr($0, 1, length($0) - 1); next }
    /^  / { if (substr($0, 3) == t) { print cur; n++ }; next }
    $0 == t { print "/"; n++ }
    END { if (n == 0) print "missing" }'
}

# How many times a title appears in keepassxc-cli ls -R (any group, root included).
count_listed() {  # <vault> <title>
  kpxc ls -R "$1" | sed 's/^ *//' | grep -cxF -- "$2" || true
}

attr_in() { kpxc show -s -a "$3" "$1" "$2"; }   # <vault> <title> <attribute>

# Number of KeePassXC "deleted objects" records in a vault.
deleted_count() {
  kpxc export -f xml "$1" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
print(len(list(ET.parse(sys.stdin).getroot().iter("DeletedObject"))))'
}

# Hash of an entry (all attributes, attachment list) in any vault.
hash_in() { kpxc show -s --all --show-attachments "$1" "$2" | shasum -a 256 | cut -c1-16; }
att_hash_in() { kpxc attachment-export --stdout "$1" "$2" "$3" | shasum -a 256 | cut -c1-16; }   # <vault> <title> <name>

# The same hash for a key-file vault (password plus key file).
key_hash() {
  printf '%s\n' "$PW" | keepassxc-cli show -q -s --all --show-attachments -k "$XML2" "$1" "$2" | shasum -a 256 | cut -c1-16
}

# "protected", "plain" or "absent": how KeePassXC's XML export stores a custom field.
field_flag() {  # <vault> <title> <field name>
  kpxc export -f xml "$1" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
title, name = sys.argv[1], sys.argv[2]
for e in ET.parse(sys.stdin).iter("Entry"):
    strings = e.findall("String")
    if any(s.findtext("Key") == "Title" and s.findtext("Value") == title for s in strings):
        for s in strings:
            if s.findtext("Key") == name:
                print("protected" if s.find("Value").get("ProtectInMemory") == "True" else "plain")
                break
        else:
            print("absent")
        break
' "$2" "$3"
}

# Tags of an entry from KeePassXC's XML export, sorted and comma-separated.
tags_of() {  # <vault> <title>
  kpxc export -f xml "$1" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
title = sys.argv[1]
for e in ET.parse(sys.stdin).iter("Entry"):
    if any(s.findtext("Key") == "Title" and s.findtext("Value") == title for s in e.findall("String")):
        raw = e.findtext("Tags") or ""
        print(",".join(sorted(t.strip() for t in raw.replace(";", ",").split(",") if t.strip())))
        break
' "$2"
}

# Every untouched entry must still hash to its value from step 1.
untouched_same() {  # <when>
  local i=0
  for e in "${UNTOUCHED[@]}"; do
    check "$(entry_hash "$e")" "${BEFORE[$i]}" "untouched entry '$e' identical after $1"
    i=$((i + 1))
  done
}

echo "Building OxideVault headless driver..."
cargo build --locked -q --manifest-path "$ROOT/Cargo.toml" -p oxidevault-core --example ov
TARGET_DIR="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$ROOT/Cargo.toml" |
    python3 -I -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
OV="$TARGET_DIR/debug/examples/ov"

echo "Run directory: $RUN"
echo "KeePassXC: $(keepassxc-cli --version)"

echo "1. KeePassXC creates the vault"
printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli import -q -p -t 100 "$ROOT/fixtures/xml/interop-sample.xml" "$VAULT" >/dev/null
printf 'Second synthetic attachment, added by keepassxc-cli.\n' | kpxc attachment-import "$VAULT" "Untouched Entry" "added-by-cli.txt" /dev/stdin >/dev/null
check "$(head -c 12 "$VAULT" | xxd -p | cut -c17-24)" "01000400" "vault is KDBX 4.1"

UNTOUCHED=("Untouched Entry" "Email/Mail Account" "Email/Passkey Storage Sample")
declare -a BEFORE
for e in "${UNTOUCHED[@]}"; do BEFORE+=("$(entry_hash "$e")"); done
ATT1_BEFORE="$(att_hash "Untouched Entry" readme.txt)"
ATT2_BEFORE="$(att_hash "Untouched Entry" added-by-cli.txt)"
TOTP_BEFORE="$(kpxc show -t "$VAULT" "Untouched Entry" | tail -1 | wc -c | tr -d ' ')"
check "$(history_count "Example Login")" "1" "fixture entry starts with 1 history version"
XML_BEFORE="$(xml_parts)"

echo "2. OxideVault rejects a wrong password"
if printf 'wrong-password\n' | "$OV" list "$VAULT" 2>"$RUN/wrong.err" >/dev/null; then
  bad "wrong password was accepted"
else
  check "$(grep -c 'Wrong password' "$RUN/wrong.err")" "1" "wrong password reported"
fi
rm -f "$RUN/wrong.err"

echo "3. OxideVault edits 'Example Login' and saves"
SHA_BEFORE_EDIT="$(shasum -a 256 "$VAULT" | cut -c1-16)"
printf '%s\n%s\n' "$PW" "edited-by-oxidevault" | "$OV" edit "$VAULT" "Example Login" \
  --username "alice.ov@example.com" --append-notes "Edited by OxideVault." --new-password | sed 's/^/    ov: /'
if [ "$(shasum -a 256 "$VAULT" | cut -c1-16)" != "$SHA_BEFORE_EDIT" ]; then
  ok "file was rewritten"
else
  bad "file unchanged"
fi
check "$(find "$RUN" -name '*ov-save*' -print)" "" "no temp files left"

echo "4. KeePassXC reopens and checks"
check "$(attr "Example Login" Password)" "edited-by-oxidevault" "edited password"
check "$(attr "Example Login" UserName)" "alice.ov@example.com" "edited username"
check "$(attr "Example Login" Notes | tail -1)" "Edited by OxideVault." "edited notes"
check "$(attr "Example Login" "Account Number")" "ACCT-0001" "custom field on edited entry"
check "$(attr "Example Login" "Recovery Code")" "RECOVERY-FAKE-1234" "protected custom field on edited entry"
check "$(history_count "Example Login")" "2" "previous version added to history"
check "$(history_passwords "Example Login")" "fixture-password-v1,fixture-password-v2" "history stored oldest first (replaced version last)"
i=0
for e in "${UNTOUCHED[@]}"; do
  check "$(entry_hash "$e")" "${BEFORE[$i]}" "untouched entry '$e' identical (all attributes + attachment list)"
  i=$((i + 1))
done
check "$(att_hash "Untouched Entry" readme.txt)" "$ATT1_BEFORE" "attachment readme.txt bytes identical"
check "$(att_hash "Untouched Entry" added-by-cli.txt)" "$ATT2_BEFORE" "attachment added-by-cli.txt bytes identical"
check "$(kpxc show -t "$VAULT" "Untouched Entry" | tail -1 | wc -c | tr -d ' ')" "$TOTP_BEFORE" "TOTP still generates a code"
check "$(kpxc db-info "$VAULT" | grep -c 'OxideVault Interop Sample')" "1" "database name kept"
XML_AFTER="$(xml_parts)"
while read -r part hash; do
  after="$(echo "$XML_AFTER" | awk -v p="$part" '$1 == p { print $2 }')"
  check "${after:-missing}" "$hash" "full XML of $part unchanged"
done <<< "$XML_BEFORE"

echo "5. A failed save leaves the vault intact"
SHA_GOOD="$(shasum -a 256 "$VAULT" | cut -c1-16)"
chmod 555 "$RUN"
if printf '%s\n' "$PW" | "$OV" edit "$VAULT" "Example Login" --append-notes "should not be saved" >/dev/null 2>&1; then
  bad "save into read-only directory reported success"
else
  ok "save into read-only directory failed"
fi
chmod 755 "$RUN"
check "$(shasum -a 256 "$VAULT" | cut -c1-16)" "$SHA_GOOD" "vault bytes unchanged after failed save"
check "$(attr "Example Login" Password)" "edited-by-oxidevault" "KeePassXC still opens it"

echo "6. KeePassXC edits again, OxideVault reopens"
printf '%s\n' "$PW" | keepassxc-cli edit -q -u "alice.kpxc@example.com" "$VAULT" "Example Login" >/dev/null 2>&1
LISTED="$(printf '%s\n' "$PW" | "$OV" list "$VAULT")"
check "$(echo "$LISTED" | grep -c $'\tExample Login\talice.kpxc@example.com')" "1" "OxideVault sees KeePassXC's edit"
check "$(echo "$LISTED" | head -1 | cut -c1-8)" "writable" "vault re-saved by KeePassXC is still writable in OxideVault"

echo "7. OxideVault creates an entry, a group and moves the entry into it"
ov_do "OxideVault creates 'Ov Created Entry' in the root" "$PW\nov-created-password\n" \
  create "$VAULT" / "Ov Created Entry" --username "ov-created-user"
check "$(attr "Ov Created Entry" UserName)" "ov-created-user" "KeePassXC shows the created entry's username"
check "$(attr "Ov Created Entry" Password)" "ov-created-password" "KeePassXC shows the created entry's password"
ov_do "OxideVault creates group 'Ov Group'" "$PW\n" mkgroup "$VAULT" / "Ov Group"
ov_do "OxideVault moves the entry into 'Ov Group'" "$PW\n" move "$VAULT" "Ov Created Entry" "Ov Group"
check "$(where_is "$VAULT" "Ov Created Entry")" "Ov Group" "KeePassXC lists the moved entry under the new group"
check "$(count_listed "$VAULT" "Ov Created Entry")" "1" "the moved entry is listed once, not in its old place too"
ov_do "OxideVault renames 'Ov Group'" "$PW\n" rename-group "$VAULT" "Ov Group" "Ov Group Renamed"
check "$(kpxc ls -R "$VAULT" | grep -cxF "Ov Group Renamed/" || true)" "1" "KeePassXC shows the renamed group"
check "$(where_is "$VAULT" "Ov Created Entry")" "Ov Group Renamed" "the entry stays in the renamed group"
ov_do "OxideVault creates empty group 'Ov Empty'" "$PW\n" mkgroup "$VAULT" / "Ov Empty"
before_del="$(deleted_count "$VAULT")"
ov_do "OxideVault deletes 'Ov Empty'" "$PW\n" delete-group "$VAULT" "Ov Empty"
check "$(kpxc ls -R "$VAULT" | grep -cxF "Ov Empty/" || true)" "0" "KeePassXC no longer shows the deleted group"
check "$(deleted_count "$VAULT")" "$((before_del + 1))" "deleted group is recorded in KeePassXC's deleted objects"
untouched_same "group changes"

echo "8. OxideVault sets custom fields (plain and protected) and tags"
ov_do "OxideVault sets plain field 'Ov Plain'" "$PW\nov-plain-value\n" set-field "$VAULT" "Ov Created Entry" "Ov Plain"
ov_do "OxideVault sets protected field 'Ov Secret'" "$PW\nov-secret-value\n" set-field "$VAULT" "Ov Created Entry" "Ov Secret" --protected
ov_do "OxideVault sets tags" "$PW\n" set-tags "$VAULT" "Ov Created Entry" "beta, alpha"
check "$(attr "Ov Created Entry" "Ov Plain")" "ov-plain-value" "KeePassXC shows the plain field value"
check "$(attr "Ov Created Entry" "Ov Secret")" "ov-secret-value" "KeePassXC shows the protected field value"
check "$(field_flag "$VAULT" "Ov Created Entry" "Ov Plain")" "plain" "plain field is not protected in KeePassXC's XML"
check "$(field_flag "$VAULT" "Ov Created Entry" "Ov Secret")" "protected" "protected field is protected in KeePassXC's XML"
check "$(tags_of "$VAULT" "Ov Created Entry")" "alpha,beta" "KeePassXC's XML export has the tags"
ov_do "OxideVault removes field 'Ov Plain'" "$PW\n" remove-field "$VAULT" "Ov Created Entry" "Ov Plain"
check "$(field_flag "$VAULT" "Ov Created Entry" "Ov Plain")" "absent" "removed field is gone from KeePassXC's XML"
check "$(field_flag "$VAULT" "Ov Created Entry" "Ov Secret")" "protected" "the other field keeps its protection"
untouched_same "field and tag edits"

echo "9. OxideVault adds an attachment, KeePassXC exports it, OxideVault removes it"
printf 'Attached by OxideVault.\nSecond line, plain ASCII.\n' > "$RUN/ov-note.txt"
ov_do "OxideVault attaches 'ov-note.txt'" "$PW\n" attach "$VAULT" "Ov Created Entry" "ov-note.txt" "$RUN/ov-note.txt"
check "$(kpxc show -s --all --show-attachments "$VAULT" "Ov Created Entry" | grep -cF '  ov-note.txt')" "1" "KeePassXC lists the attachment"
# Piped, not written to disk: the export is decrypted vault content. ASCII only, see the attachment note.
if kpxc attachment-export --stdout "$VAULT" "Ov Created Entry" "ov-note.txt" | cmp -s - "$RUN/ov-note.txt"; then
  ok "attachment exported by KeePassXC is byte-identical to the source file"
else
  bad "attachment exported by KeePassXC is byte-identical to the source file"
fi
ov_do "OxideVault detaches 'ov-note.txt'" "$PW\n" detach "$VAULT" "Ov Created Entry" "ov-note.txt"
check "$(kpxc show -s --all --show-attachments "$VAULT" "Ov Created Entry" | grep -cF '  ov-note.txt' || true)" "0" "KeePassXC no longer lists the detached attachment"
untouched_same "attachment add and remove"

echo "10. OxideVault duplicates an entry"
ov_do "OxideVault duplicates 'Ov Created Entry'" "$PW\n" duplicate "$VAULT" "Ov Created Entry"
check "$(count_listed "$VAULT" "Ov Created Entry")" "1" "KeePassXC lists the original"
check "$(count_listed "$VAULT" "Ov Created Entry - Clone")" "1" "KeePassXC lists the duplicate"
check "$(attr "Ov Created Entry - Clone" Password)" "ov-created-password" "the duplicate has the same password"
untouched_same "duplicate"

echo "11. OxideVault deletes an entry with the recycle bin disabled"
before_del="$(deleted_count "$VAULT")"
ov_do "OxideVault deletes 'Ov Created Entry - Clone'" "$PW\n" delete "$VAULT" "Ov Created Entry - Clone"
check "$(count_listed "$VAULT" "Ov Created Entry - Clone")" "0" "KeePassXC no longer lists the deleted entry"
check "$(kpxc ls -R "$VAULT" | grep -cxF "Recycle Bin/" || true)" "0" "no recycle bin appeared while it is disabled"
check "$(deleted_count "$VAULT")" "$((before_del + 1))" "deletion is recorded in KeePassXC's deleted objects"
untouched_same "permanent delete"

echo "12. Recycle bin: delete moves to the bin, restore brings it back"
RECYC="$RUN/recycle-bin.kdbx"
cp "$ROOT/fixtures/kdbx/recycle-bin-sample.kdbx" "$RECYC"
MAIL_PW_BEFORE="$(attr_in "$RECYC" "Email/Mail Account" Password)"
R_UNTOUCHED="$(hash_in "$RECYC" "Untouched Entry")"
if printf '%s\n' "$PW" | keepassxc-cli ls -q -R "$RECYC" >/dev/null 2>&1; then
  ok "recycle-bin vault opens in KeePassXC"
else
  bad "recycle-bin vault opens in KeePassXC"
fi
check "$(kpxc db-info "$RECYC" | grep -c 'Recycle bin is enabled.')" "1" "KeePassXC reports the recycle bin enabled"
ov_do "OxideVault deletes 'Mail Account' (goes to the bin)" "$PW\n" delete "$RECYC" "Mail Account"
check "$(where_is "$RECYC" "Mail Account")" "Recycle Bin" "KeePassXC lists the deleted entry under Recycle Bin/"
check "$(hash_in "$RECYC" "Untouched Entry")" "$R_UNTOUCHED" "untouched entry identical after delete to the bin"
ov_do "OxideVault restores 'Mail Account'" "$PW\n" restore "$RECYC" "Mail Account"
check "$(where_is "$RECYC" "Mail Account")" "Email" "KeePassXC lists the restored entry back in Email/"
check "$(attr_in "$RECYC" "Email/Mail Account" Password)" "$MAIL_PW_BEFORE" "restored entry keeps its password"
check "$(hash_in "$RECYC" "Untouched Entry")" "$R_UNTOUCHED" "untouched entry identical after restore"

echo "13. TOTP codes from OxideVault match keepassxc-cli show -t (one per storage format)"
TOTP_VAULT="$RUN/totp.kdbx"
cp "$ROOT/fixtures/kdbx/totp-sample.kdbx" "$TOTP_VAULT"
# @see docs/specs/130-generation-and-totp/spec.md [FR-2]
# @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
totp_check() {  # <title>: retried once if the 30-second step changed between the two calls
  local label="TOTP '$1' code equals keepassxc-cli show -t" mine theirs now rc _attempt
  for _attempt in 1 2; do
    now="$(date +%s)"
    rc=0
    mine="$(printf '%s\n' "$PW" | "$OV" totp "$TOTP_VAULT" "$1" "$now" 2>&1)" || rc=$?
    if [ "$rc" -ne 0 ]; then
      bad "$label (ov exited $rc)"
      return
    fi
    theirs="$(kpxc show -t "$TOTP_VAULT" "$1" | tail -1)"
    if [ -n "$mine" ] && [ "$mine" = "$theirs" ]; then ok "$label"; return; fi
  done
  bad "$label"
}
for t in "TOTP otpauth URL" "TOTP legacy seed" "TOTP KeePass2 fields" "TOTP Steam"; do totp_check "$t"; done

echo "14. Key-file vault: OxideVault edits it with the key file, KeePassXC reads the change"
KEYV="$RUN/keyfile.kdbx"
cp "$ROOT/fixtures/kdbx/keyfile-xml2-password.kdbx" "$KEYV"
KEY_UNTOUCHED="$(key_hash "$KEYV" "Untouched Entry")"
ov_do "OxideVault edits 'Example Login' with the key file" "$PW\n" \
  edit "$KEYV" "Example Login" --key-file "$XML2" --username "ov-keyfile-user"
check "$(printf '%s\n' "$PW" | keepassxc-cli show -q -s -k "$XML2" -a UserName "$KEYV" "Example Login" 2>/dev/null)" \
  "ov-keyfile-user" "KeePassXC sees the key-file edit"
if printf '%s\n' "$PW" | keepassxc-cli show -q -s "$KEYV" "Example Login" >/dev/null 2>&1; then
  bad "KeePassXC opened the key-file vault without its key file"
else
  ok "KeePassXC refuses the key-file vault without its key file"
fi
check "$(key_hash "$KEYV" "Untouched Entry")" "$KEY_UNTOUCHED" "untouched entry identical after the key-file edit"

echo "15. OxideVault creates vaults with a password, a key file, and both; KeePassXC opens each"
PWV="$RUN/ov-created-password.kdbx"
KEYV_NEW="$RUN/ov-created-key.kdbx"
BOTHV="$RUN/ov-created-both.kdbx"
ov_do "OxideVault creates a password vault" "$PW\n" new "$PWV" "OV Created Password"
ov_do "OxideVault creates a key-file-only vault" "\n" new "$KEYV_NEW" "OV Created Key" --key-file "$XML2"
ov_do "OxideVault creates a password and key-file vault" "$PW\n" new "$BOTHV" "OV Created Both" --key-file "$XML2"
check "$(head -c 12 "$PWV" | xxd -p | cut -c17-24)" "01000400" "created vault is KDBX 4.1"
check "$(kpxc db-info "$PWV" | grep -c 'OV Created Password')" "1" "KeePassXC opens the password vault with its password"
check "$(printf '%s\n' "$PW" | keepassxc-cli db-info -q -k "$XML2" "$BOTHV" 2>/dev/null | grep -c 'OV Created Both')" "1" "KeePassXC opens the password and key-file vault with both"
check "$(keepassxc-cli db-info -q -k "$XML2" --no-password "$KEYV_NEW" 2>/dev/null | grep -c 'OV Created Key')" "1" "KeePassXC opens the key-file vault with the key file alone"
if printf '%s\n' "$PW" | keepassxc-cli db-info -q "$BOTHV" >/dev/null 2>&1; then bad "KeePassXC opened the key-file vault without its key file"; else ok "KeePassXC refuses the key-file vault without its key file"; fi
if printf '%s\n' "$PW" | keepassxc-cli db-info -q -k "$XML2" "$KEYV_NEW" >/dev/null 2>&1; then bad "KeePassXC accepted a password for the key-file-only vault"; else ok "KeePassXC refuses a password for the key-file-only vault"; fi
printf '%s\n%s\n' "$PW" "kpxc-added-secret" | keepassxc-cli add -q -p -u "gina" "$PWV" "KeePassXC Added" >/dev/null
printf '%s\n' "kpxc-key-secret" | keepassxc-cli add -q -k "$XML2" --no-password -u "gina" "$KEYV_NEW" "KeePassXC Added" >/dev/null
printf '%s\n%s\n' "$PW" "kpxc-both-secret" | keepassxc-cli add -q -p -k "$XML2" -u "gina" "$BOTHV" "KeePassXC Added" >/dev/null
check "$(printf '%s\n' "$PW" | "$OV" list "$PWV" | grep -c $'\tKeePassXC Added\tgina')" "1" "OxideVault lists the entry KeePassXC added (password vault)"
check "$(printf '%s\n' "$PW" | "$OV" list --key-file "$XML2" "$BOTHV" | grep -c $'\tKeePassXC Added\tgina')" "1" "OxideVault lists the entry KeePassXC added (password and key file)"
check "$(printf '\n' | "$OV" list --key-file "$XML2" "$KEYV_NEW" | grep -c $'\tKeePassXC Added\tgina')" "1" "OxideVault lists the entry KeePassXC added (key file only)"

echo "16. OxideVault upgrades a KDBX 3.1 copy to KDBX 4; KeePassXC shows the same entry"
UPG="$RUN/upgrade-minimal.kdbx"
cp "$ROOT/fixtures/kdbx/kdbx31-minimal.kdbx" "$UPG"
check "$(head -c 12 "$UPG" | xxd -p | cut -c17-24)" "01000300" "copy starts as KDBX 3.1"
check "$(printf '%s\n' "$PW" | "$OV" list "$UPG" | head -1)" "read-only:" "OxideVault opens the KDBX 3.1 copy read-only"
ov_do "OxideVault upgrades the copy and saves" "$PW\n" upgrade "$UPG"
check "$(head -c 12 "$UPG" | xxd -p | cut -c17-24)" "01000400" "upgraded copy is KDBX 4.1"
check "$(printf '%s\n' "$PW" | "$OV" list "$UPG" | head -1 | cut -c1-8)" "writable" "upgraded copy is writable in OxideVault"
check "$(printf '%s\n' "$PW" | "$OV" list "$UPG" | grep -c $'\tMinimal Login\tfrank')" "1" "OxideVault lists 'Minimal Login' as frank"
check "$(count_listed "$UPG" "Minimal Login")" "1" "KeePassXC lists 'Minimal Login' once"
check "$(attr_in "$UPG" "Minimal Login" UserName)" "frank" "KeePassXC shows the same username"
check "$(attr_in "$UPG" "Minimal Login" Password)" "minimal-secret" "KeePassXC shows the same password"

echo "17. OxideVault upgrades a KDBX 3.1 vault with an attachment; KeePassXC sees the same bytes"
ATTV="$RUN/upgrade-attachment.kdbx"
cp "$ROOT/fixtures/kdbx/kdbx31-attachment.kdbx" "$ATTV"
ATT_PINNED="d3fc4234240fe52f"   # SHA-256 (first 16 hex) of the fixture's attachment payload, computed at creation
check "$(head -c 12 "$ATTV" | xxd -p | cut -c17-24)" "01000300" "attachment copy starts as KDBX 3.1"
check "$(att_hash_in "$ATTV" "Attachment Login" notes.txt)" "$ATT_PINNED" "KeePassXC exports the attachment before the upgrade"
ov_do "OxideVault upgrades the attachment copy and saves" "$PW\n" upgrade "$ATTV"
check "$(head -c 12 "$ATTV" | xxd -p | cut -c17-24)" "01000400" "upgraded attachment copy is KDBX 4.1"
check "$(att_hash_in "$ATTV" "Attachment Login" notes.txt)" "$ATT_PINNED" "attachment bytes identical through KeePassXC after the upgrade"
check "$(attr_in "$ATTV" "Attachment Login" UserName)" "gwen" "KeePassXC shows the same username after the upgrade"

echo "18. OxideVault changes the master password; the new one opens the vault, the old one fails"
# A fresh vault that only OxideVault has written. OxideVault reports a vault that KeePassXC has
# re-saved as read-only (KDBX4.0 serialise refusal), so this step does not use one.
REKEYV="$RUN/ov-rekey.kdbx"
REKEY_PW="ov-rekeyed-password"
ov_do "OxideVault creates a vault for the re-key" "$PW\n" new "$REKEYV" "OV Rekey"
ov_do "OxideVault adds an entry before the re-key" "$PW\nov-rekey-entry-password\n" create "$REKEYV" / "Rekey Entry" --username "rekey-user"
ov_do "OxideVault re-keys the vault and saves" "$PW\n$REKEY_PW\n" rekey "$REKEYV"
if printf '%s\n' "$REKEY_PW" | keepassxc-cli db-info -q "$REKEYV" >/dev/null 2>&1; then ok "KeePassXC opens the re-keyed vault with the new password"; else bad "KeePassXC opens the re-keyed vault with the new password"; fi
if printf '%s\n' "$PW" | keepassxc-cli db-info -q "$REKEYV" >/dev/null 2>&1; then bad "KeePassXC still accepts the old password"; else ok "KeePassXC refuses the old password"; fi
check "$(printf '%s\n' "$REKEY_PW" | keepassxc-cli show -q -s -a UserName "$REKEYV" "Rekey Entry" 2>/dev/null)" "rekey-user" "KeePassXC shows the entry after the re-key (new password)"
check "$(printf '%s\n' "$REKEY_PW" | "$OV" list "$REKEYV" | grep -c $'\tRekey Entry\trekey-user')" "1" "OxideVault lists the entry after re-keying with the new password"
if printf '%s\n' "$PW" | "$OV" list "$REKEYV" >/dev/null 2>&1; then bad "OxideVault still accepts the old password"; else ok "OxideVault refuses the old password"; fi

echo "19. Rich import samples: each export imports into a fresh vault; KeePassXC sees the same groups and titles"
RICH="$ROOT/fixtures/imports"

# "group|title" for every entry in KeePassXC's own XML export, root as "/". Titles only, no secrets.
kpxc_entries() {
  kpxc export -f xml "$1" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
root = ET.parse(sys.stdin).getroot().find("Root")
def walk(g, path):
    for e in g.findall("Entry"):
        title = next((s.findtext("Value") or "" for s in e.findall("String") if s.findtext("Key") == "Title"), "")
        print("|".join(["/".join(path) or "/", title]))
    for c in g.findall("Group"):
        walk(c, path + [c.findtext("Name")])
walk(root.find("Group"), [])'
}

# The "group|title" lines each rich sample must produce, written out by hand from the fixtures.
rich_expect() {
  case "$1" in
    bitwarden) cat <<'EOF'
/|Example Card
/|Garden Club
/|Cafe Loyalty
Email|Example Mail
Shopping|Example Shop
Shopping|Shop Library Card
Work/Projects/Alpha|Alpha Wiki
Work/Projects/Alpha|Office Wi-Fi
Travel|Travel Portal
Finance|Bank Login
EOF
    ;;
    lastpass) cat <<'EOF'
/|unnamed.example.com
Shopping/Online|Example Shop
Finance/Banks|Example Bank
Travel|Travel Codes
Travel/Trains|Example Tickets
Work/Projects/Alpha|Alpha Wiki
Work/Projects/Alpha|Office Wi-Fi
Hobbies|Garden Club
Hobbies|Library Card
Reading|News Feed
EOF
    ;;
    keepassxc) cat <<'EOF'
/|Cafe Loyalty
Email|Example Mail
Shopping|Example Shop
Shopping|Shop Library Card
Work/Projects/Alpha|Alpha Wiki
Work/Projects/Alpha|Office Wi-Fi
Travel|Travel Portal
Finance|Example Card
Finance|Bank Login
Garden|Garden Club
EOF
    ;;
    onepux) cat <<'EOF'
Example Family/Personal|Example Site
Example Family/Personal|Example Mail
Example Family/Personal|Example Document
Example Family/Personal|Example Card
Example Family/Personal|Garden Club Note
Example Family/Shared|Office Wi-Fi
Example Family/Shared|Library Login
Example Family/Shared|Recipe Box
Example Work/Engineering|Build Server
Example Work/Engineering|Status Page
Example Work/Engineering|Lab Notes
EOF
    ;;
  esac
}

# rich_import <key> <export file> <count> <warnings>: a fresh vault at $RUN/rich-<key>.kdbx, then
# the generic checks. Returns 1 (and records a failure) if the vault could not be made or imported.
rich_import() {
  local key="$1" file="$2" want="$3" warns="$4" v="$RUN/rich-$1.kdbx" out rc=0
  if ! printf '%s\n' "$PW" | "$OV" new "$v" "Rich $key" >/dev/null 2>&1; then
    bad "[$key] OxideVault creates a fresh vault"
    return 1
  fi
  out="$(printf '%s\n' "$PW" | "$OV" import "$v" "$file" 2>&1)" || rc=$?
  if [ "$rc" -ne 0 ]; then
    bad "[$key] OxideVault imports the export (exited $rc)"
    return 1
  fi
  check "$(tail -n 1 <<< "$out")" "imported $want" "[$key] OxideVault reports $want imported"
  check "$(grep -c '^warning: ' <<< "$out" || true)" "$warns" "[$key] one warning line per skipped item"
  check "$(kpxc_entries "$v" | sort)" "$(rich_expect "$key" | sort)" "[$key] KeePassXC lists the expected groups and titles"
}

echo "  Bitwarden JSON"
rich_import bitwarden "$RICH/bitwarden-rich.json" 10 0 && {
  V="$RUN/rich-bitwarden.kdbx"
  check "$(attr_in "$V" "Example Mail" UserName)" "alice.rich@example.com" "[bitwarden] KeePassXC reads the username"
  check "$(attr_in "$V" "Example Mail" Password)" "bw-rich-mail-001" "[bitwarden] KeePassXC reads the password"
  check "$(attr_in "$V" "Example Mail" "Imported KP2A_URL_1")" "legacy-synthetic-label" "[bitwarden] KeePassXC reads the renamed custom field"
  check "$(field_flag "$V" "Example Mail" "Imported KP2A_URL_1")" "protected" "[bitwarden] colliding custom field keeps its protection"
  check "$(attr_in "$V" "Alpha Wiki" KP2A_URL_1)" "https://wiki.example.net/alpha" "[bitwarden] KeePassXC reads the first additional URL"
  check "$(attr_in "$V" "Alpha Wiki" KP2A_URL_2)" "https://alpha.example.org" "[bitwarden] KeePassXC reads the second additional URL"
  TOTP_VAULT="$V"
  totp_check "Example Mail"
  totp_check "Example Shop"
}

echo "  LastPass CSV"
rich_import lastpass "$RICH/lastpass-rich.csv" 10 0 && {
  V="$RUN/rich-lastpass.kdbx"
  check "$(attr_in "$V" "Example Bank" UserName)" "carol.bank" "[lastpass] KeePassXC reads the username"
  check "$(attr_in "$V" "Example Bank" Password)" "lp-rich-bank-002" "[lastpass] KeePassXC reads the password"
  TOTP_VAULT="$V"
  totp_check "Example Bank"
}

echo "  KeePassXC CSV"
rich_import keepassxc "$RICH/keepassxc-rich.csv" 10 0 && {
  V="$RUN/rich-keepassxc.kdbx"
  check "$(attr_in "$V" "Alpha Wiki" UserName)" "alice-wiki" "[keepassxc] KeePassXC reads the username"
  check "$(attr_in "$V" "Alpha Wiki" Password)" "kx-rich-wiki-004" "[keepassxc] KeePassXC reads the password"
  TOTP_VAULT="$V"
  totp_check "Alpha Wiki"
  totp_check "Example Mail"
}

echo "  1Password 1PUX"
ONEPUX="$RICH/onepassword-rich.1pux"
rich_import onepux "$ONEPUX" 11 1 && {
  V="$RUN/rich-onepux.kdbx"
  check "$(attr_in "$V" "Example Site" UserName)" "frank.rich" "[onepux] KeePassXC reads the username"
  check "$(attr_in "$V" "Example Site" Password)" "op-rich-site-001" "[onepux] KeePassXC reads the password"
  check "$(attr_in "$V" "Recipe Box" Notes | head -1)" "Crème brûlée: six yolks, one vanilla pod, a pinch of salt." "[onepux] unicode notes read back"
  check "$(tags_of "$V" "Lab Notes")" "Archived,work" "[onepux] KeePassXC retains the archive marker and original tag"
  check "$(attr_in "$V" "Library Login" KP2A_URL_1)" "https://catalogue.example.net" "[onepux] KeePassXC reads the first additional URL"
  check "$(attr_in "$V" "Library Login" KP2A_URL_2)" "https://help.example.org" "[onepux] KeePassXC reads the second additional URL"
  TOTP_VAULT="$V"
  totp_check "Example Site"
  totp_check "Example Mail"
  if kpxc attachment-export --stdout "$V" "Example Document" "notes.txt" \
      | cmp -s - <(python3 -I -c 'import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
sys.stdout.buffer.write(z.read(next(n for n in z.namelist() if n.startswith("files/"))))' "$ONEPUX"); then
    ok "[onepux] attachment notes.txt is byte-identical to the file in the 1PUX"
  else
    bad "[onepux] attachment notes.txt is byte-identical to the file in the 1PUX"
  fi
}

# A group-only export has no entry from which the importer could infer a path.
GROUP_VAULT="$RUN/group-only.kdbx"
GROUP_EXPORT="$ROOT/fixtures/imports/bitwarden-groups.json"
ov_do "[bitwarden] create a destination for the group-only import" "$PW\n" new "$GROUP_VAULT" "Group Test"
group_result="$(printf '%s\n' "$PW" | "$OV" import "$GROUP_VAULT" "$GROUP_EXPORT")" || group_result="import failed"
check "$group_result" "imported 0" "[bitwarden] import groups without adding entries"
if kpxc ls "$GROUP_VAULT" "Projects/Research" >/dev/null; then
  ok "[bitwarden] KeePassXC opens the imported empty nested group"
else
  bad "[bitwarden] KeePassXC opens the imported empty nested group"
fi

echo "20. Rich samples: ov export-csv, then the CSV imports into another fresh vault with the same titles"
for key in bitwarden lastpass keepassxc onepux; do
  V="$RUN/rich-$key.kdbx"
  V2="$RUN/rich-$key-csv.kdbx"
  CSV="$RUN/rich-$key-export.csv"
  if ! out="$(printf '%s\n' "$PW" | "$OV" export-csv "$V" "$CSV" 2>&1)" || [ ! -f "$CSV" ]; then
    bad "[$key] ov export-csv writes the CSV"
  elif ! printf '%s\n' "$PW" | "$OV" new "$V2" "Rich $key CSV" >/dev/null 2>&1; then
    bad "[$key] OxideVault creates a fresh vault for the CSV"
  else
    ok "[$key] ov export-csv writes the CSV ($(tail -n 1 <<< "$out"))"
    out="$(printf '%s\n' "$PW" | "$OV" import "$V2" "$CSV" 2>&1)" || out="import failed"
    check "$(tail -n 1 <<< "$out")" "imported $(kpxc_entries "$V" | wc -l | tr -d ' ')" "[$key] the exported CSV imports every entry"
    check "$(kpxc_entries "$V2" | cut -d'|' -f2 | sort)" "$(kpxc_entries "$V" | cut -d'|' -f2 | sort)" "[$key] CSV round trip keeps the same entry titles"
  fi
  rm -f "$CSV"
done

echo "21. OxideVault sets the vault name; KeePassXC db-info shows it"
for key in bitwarden lastpass keepassxc onepux; do
  V="$RUN/rich-$key.kdbx"
  ov_do "[$key] OxideVault sets the name" "$PW\n" set "$V" --name "Rich Sample Vault"
  check "$(kpxc db-info "$V" | grep -cxF "Name: Rich Sample Vault")" "1" "[$key] KeePassXC db-info shows the new name"
done

echo "CSV metadata: KeePassXC export → OxideVault save → both CSV exporters"
# These plaintext files contain synthetic fixture data and are removed immediately.
umask 077
KCSV="$RUN/keepassxc-generated.csv"
OCSV="$RUN/oxidevault-metadata.csv"
CV="$RUN/metadata-import.kdbx"
CSV_SOURCE="$RUN/metadata-source.kdbx"
cp "$ROOT/fixtures/kdbx/interop-sample.kdbx" "$CSV_SOURCE"
kpxc mkdir "$CSV_SOURCE" "Email/Nested"
kpxc mv "$CSV_SOURCE" "Untouched Entry" "Email/Nested"
trap 'rm -f "$KCSV" "$OCSV"' EXIT
kpxc export -f csv "$CSV_SOURCE" > "$KCSV"
ov_do "Create CSV metadata vault" "$PW\n" new "$CV" "CSV metadata"
if out="$(printf '%s\n' "$PW" | "$OV" import "$CV" "$KCSV" 2>&1)" && [[ "$(tail -n 1 <<< "$out")" == imported\ * ]]; then
  ok "Import a CSV generated by KeePassXC"
else
  bad "Import a CSV generated by KeePassXC"
fi
if out="$(printf '%s\n' "$PW" | "$OV" export-csv "$CV" "$OCSV" 2>&1)" && [[ "$out" == exported\ * ]]; then
  ok "Export imported CSV after re-opening the vault"
else
  bad "Export imported CSV after re-opening the vault"
fi

csv_hash() {
  python3 -I -c '
import csv, hashlib, json, sys
rows = list(csv.DictReader(sys.stdin))
assert any(
    row["Group"].count("/") >= 2 and int(row["Icon"]) != 0 and "\n" in row["Notes"]
    and row["TOTP"] and row["Created"] and row["Last Modified"]
    for row in rows
)
for row in rows:
    row["Group"] = row["Group"].split("/", 1)[-1] if "/" in row["Group"] else ""
    row["Notes"] = row["Notes"].replace("\r\n", "\n")
encoded = sorted(json.dumps(row, sort_keys=True) for row in rows)
print(hashlib.sha256(json.dumps(encoded).encode()).hexdigest())
'
}

want_csv="$(csv_hash < "$KCSV")"
check "$(csv_hash < "$OCSV")" "$want_csv" "OxideVault exports all supported CSV fields and metadata"
check "$(kpxc export -f csv "$CV" | csv_hash)" "$want_csv" "KeePassXC sees the same fields and metadata after the OxideVault save"
rm -f "$KCSV" "$OCSV"
trap - EXIT

# ---- steps 22-23: the wider compatibility corpus (fixtures/kdbx/kdbx4-*.kdbx) ----

# "<entry path> <hash>" for every entry of a vault, sorted (a root entry's path is its title).
all_hashes() {  # <vault>
  local g t path
  kpxc_entries "$1" | while IFS='|' read -r g t; do
    if [ "$g" = "/" ]; then path="$t"; else path="$g/$t"; fi
    printf '%s %s\n' "$path" "$(hash_in "$1" "$path")"
  done | sort
}

kdf_line() { kpxc db-info "$1" | grep -E '^(KDF|Cipher):' | tr '\n' ' '; }   # <vault>

echo "22. Corpus fixtures: KeePassXC reads each; OxideVault adds an entry; everything else stays identical; KeePassXC adds one back"
for name in kdbx4-argon2id kdbx4-aes kdbx4-unicode \
  kdbx4-keepassxc-chacha20 kdbx4-keepassxc-twofish kdbx4-keepassxc-argon2id; do
  C="$RUN/corpus-$name.kdbx"
  cp "$ROOT/fixtures/kdbx/$name.kdbx" "$C"
  check "$(head -c 12 "$C" | xxd -p | cut -c21-24)" "0400" "[$name] fixture is KDBX 4"
  before_kdf="$(kdf_line "$C")"
  before="$(all_hashes "$C")"
  check "$(wc -l <<< "$before" | tr -d ' ')" "$(printf '%s\n' "$PW" | "$OV" list "$C" | grep -c $'\t')" "[$name] KeePassXC and OxideVault list the same number of entries"
  ov_do "[$name] OxideVault adds an entry" "$PW\nadded-by-ov-secret\n" create "$C" / "Added By OxideVault" --username "ov.user"
  check "$(kdf_line "$C")" "$before_kdf" "[$name] KDF and cipher unchanged after the OxideVault save"
  check "$(attr_in "$C" "Added By OxideVault" Password)" "added-by-ov-secret" "[$name] KeePassXC reads the new entry"
  check "$(all_hashes "$C" | grep -vF 'Added By OxideVault')" "$before" "[$name] every existing entry identical after the OxideVault save"
  printf '%s\n%s\n' "$PW" "added-by-kpxc-secret" | keepassxc-cli add -q -p -u "kpxc.user" "$C" "Added By KeePassXC" >/dev/null 2>&1 || true
  check "$(printf '%s\n' "$PW" | "$OV" list "$C" | grep -c $'\tAdded By KeePassXC\tkpxc.user')" "1" "[$name] OxideVault lists the entry KeePassXC added"
  ov_do "[$name] OxideVault saves again after KeePassXC rewrote the file" "$PW\n" set "$C" --name "Corpus $name"
  check "$(kdf_line "$C")" "$before_kdf" "[$name] KDF and cipher still unchanged"
  check "$(attr_in "$C" "Added By KeePassXC" Password)" "added-by-kpxc-secret" "[$name] KeePassXC entry intact after OxideVault saved over it"
done

echo "23. OxideVault writes the corpus kinds; KeePassXC opens and compares them"
# 23a/23b: Argon2id and AES-KDF on KDBX 4.
for spec in "argon2id|argon2id:2:8192:2|Argon2id (2 rounds, 8192 KB)" "argon2d|argon2d:2:8192:2|Argon2d (2 rounds, 8192 KB)" "aes|aes:50000|AES (50000 rounds)"; do
  key="${spec%%|*}"; rest="${spec#*|}"; kdf="${rest%%|*}"; want="${rest#*|}"
  K="$RUN/kdf-$key.kdbx"
  printf '%s\n' "$PW" | "$OV" new "$K" "KDF $key" >/dev/null 2>&1 || bad "[$key] OxideVault creates the vault"
  ov_do "[$key] OxideVault sets the KDF" "$PW\n" set "$K" --kdf "$kdf"
  ov_do "[$key] OxideVault adds a login" "$PW\nkdf-$key-secret\n" create "$K" / "KDF Login" --username "kdf.user"
  check "$(head -c 12 "$K" | xxd -p | cut -c21-24)" "0400" "[$key] file is KDBX 4"
  check "$(kpxc db-info "$K" | grep '^KDF:')" "KDF: $want" "[$key] KeePassXC reports the KDF"
  check "$(attr_in "$K" "KDF Login" Password)" "kdf-$key-secret" "[$key] KeePassXC opens it and reads the password"
  printf '%s\n%s\n' "$PW" "kpxc-in-$key" | keepassxc-cli add -q -p -u "kpxc.user" "$K" "KeePassXC Login" >/dev/null 2>&1 || true
  check "$(kpxc db-info "$K" | grep '^KDF:')" "KDF: $want" "[$key] KeePassXC keeps the KDF when it saves the vault"
  check "$(printf '%s\n' "$PW" | "$OV" list "$K" | grep -c $'\tKeePassXC Login\tkpxc.user')" "1" "[$key] OxideVault reads the vault KeePassXC rewrote"
done

# 23c: emoji, right-to-left, combining marks and multi-line text written by OxideVault.
U="$RUN/corpus-unicode-ov.kdbx"
GROUP_AR="مجموعة عربية"
GROUP_HE="קבוצה עברית"
GROUP_EMOJI="Emoji 🔐 Group"
TITLE_EMOJI="🔐 Emoji Login 👨‍👩‍👧‍👦"
TITLE_AR="حساب البنك"
TITLE_HE="חשבון בנק"
TITLE_COMB="Cafe$(printf '\xcc\x81') decomposed"
TITLE_PRE="Café precomposed"
printf '%s\n' "$PW" | "$OV" new "$U" "Unicode written by OxideVault" >/dev/null 2>&1 || bad "[unicode] OxideVault creates the vault"
for g in "$GROUP_AR" "$GROUP_HE" "$GROUP_EMOJI"; do
  ov_do "[unicode] OxideVault creates group '$g'" "$PW\n" mkgroup "$U" / "$g"
done
ov_do "[unicode] emoji entry" "$PW\np$(printf '\xcc\x81')ass🔑word✓\n" create "$U" "$GROUP_EMOJI" "$TITLE_EMOJI" --username "user🙂@example.test"
ov_do "[unicode] Arabic entry" "$PW\nكلمةالسر١٢٣\n" create "$U" "$GROUP_AR" "$TITLE_AR" --username "مستخدم"
ov_do "[unicode] Hebrew entry" "$PW\nסיסמהשלום\n" create "$U" "$GROUP_HE" "$TITLE_HE" --username "משתמש"
ov_do "[unicode] decomposed entry" "$PW\npa$(printf '\xcc\x8a')ss\n" create "$U" / "$TITLE_COMB" --username "n$(printf '\xcc\x83')user"
ov_do "[unicode] precomposed entry" "$PW\npaass\n" create "$U" / "$TITLE_PRE" --username "nüser"
ov_do "[unicode] multi-line notes (first line)" "$PW\n" edit "$U" "$TITLE_EMOJI" --append-notes "Line one 🎉"
ov_do "[unicode] multi-line notes (more lines)" "$PW\n" edit "$U" "$TITLE_EMOJI" --append-notes "Zeile zwei, שלום, مرحبا" --append-notes "$(printf 'CRLF a\r\nCRLF b')"
ov_do "[unicode] Arabic protected custom field" "$PW\nمتعدد\n" set-field "$U" "$TITLE_AR" "ملاحظة" --protected
ov_do "[unicode] Hebrew custom field" "$PW\nערך\n" set-field "$U" "$TITLE_HE" "הערה"
ov_do "[unicode] tags" "$PW\n" set-tags "$U" "$TITLE_EMOJI" "🔐secure,עברית,عربي,cafe$(printf '\xcc\x81')"
check "$(kpxc_entries "$U" | sort)" "$(printf '%s\n' "/|$TITLE_COMB" "/|$TITLE_PRE" "$GROUP_AR|$TITLE_AR" "$GROUP_EMOJI|$TITLE_EMOJI" "$GROUP_HE|$TITLE_HE" | sort)" "[unicode] KeePassXC lists the same groups and titles, normalisation kept"
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" UserName)" "user🙂@example.test" "[unicode] emoji username"
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" Password)" "p$(printf '\xcc\x81')ass🔑word✓" "[unicode] emoji and combining password"
check "$(attr_in "$U" "$GROUP_AR/$TITLE_AR" UserName)" "مستخدم" "[unicode] Arabic username"
check "$(attr_in "$U" "$GROUP_AR/$TITLE_AR" Password)" "كلمةالسر١٢٣" "[unicode] Arabic password"
check "$(attr_in "$U" "$GROUP_HE/$TITLE_HE" Password)" "סיסמהשלום" "[unicode] Hebrew password"
check "$(attr_in "$U" "$GROUP_AR/$TITLE_AR" "ملاحظة")" "متعدد" "[unicode] Arabic custom field name and value"
check "$(attr_in "$U" "$GROUP_HE/$TITLE_HE" "הערה")" "ערך" "[unicode] Hebrew custom field name and value"
DECOMPOSED_USERNAME="n$(printf '\xcc\x83')user"
DECOMPOSED_PASSWORD="pa$(printf '\xcc\x8a')ss"
check "$(attr_in "$U" "$TITLE_COMB" UserName)" "$DECOMPOSED_USERNAME" "[unicode] decomposed username (no normalisation)"
check "$(attr_in "$U" "$TITLE_COMB" Password)" "$DECOMPOSED_PASSWORD" "[unicode] decomposed password"
check "$(attr_in "$U" "$TITLE_PRE" UserName)" "nüser" "[unicode] precomposed username"
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" Notes | head -2 | tail -1)" "Zeile zwei, שלום, مرحبا" "[unicode] multi-line notes: second line"
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" Notes | head -1)" "Line one 🎉" "[unicode] multi-line notes: first line"
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" Notes | tail -n 2 | od -An -c | tr -d ' ')" "$(printf 'CRLF a\r\nCRLF b\n' | od -An -c | tr -d ' ')" "[unicode] CRLF in notes reaches KeePassXC unchanged"
# Match the Unicode ordering of Python's sorted() in tags_of, regardless of the runner locale.
check "$(tags_of "$U" "$TITLE_EMOJI")" "$(printf '%s\n' "🔐secure" "עברית" "عربي" "cafe$(printf '\xcc\x81')" | LC_ALL=C sort | paste -sd, -)" "[unicode] KeePassXC reads the tags"
check "$(where_is "$U" "$TITLE_AR")" "$GROUP_AR" "[unicode] KeePassXC puts the Arabic entry in the Arabic group"
# The other direction: KeePassXC writes the vault, OxideVault must still read every value.
# KeePassXC 2.8's own save folds the CRLF in notes to LF (OxideVault keeps it, see above), so the
# comparison starts from KeePassXC's rewrite. This check pins that behaviour: if it ever fails,
# KeePassXC has changed and the note in the report is stale.
printf '%s\n%s\n' "$PW" "kpxc-unicode-secret" | keepassxc-cli add -q -p -u "kpxc.user" "$U" "Added By KeePassXC" >/dev/null 2>&1 || true
check "$(attr_in "$U" "$GROUP_EMOJI/$TITLE_EMOJI" Notes | tail -n 2 | od -An -c | tr -d ' ')" "$(printf 'CRLF a\nCRLF b\n' | od -An -c | tr -d ' ')" "[unicode] KeePassXC's own save folds CRLF in notes to LF (known behaviour)"
before="$(all_hashes "$U")"
ov_do "[unicode] OxideVault saves the vault KeePassXC rewrote" "$PW\n" set "$U" --name "Unicode, saved again"
check "$(all_hashes "$U")" "$before" "[unicode] KeePassXC sees identical entries after the OxideVault save"
check "$(kpxc_entries "$U" | wc -l | tr -d ' ')" "6" "[unicode] all six entries still present"

# 23d: an 8 MiB binary attachment, both directions. The file is deterministic synthetic data.
# Exported to a file, not --stdout: keepassxc-cli 2.8 mangles bytes above 0x7f on stdout (see fixtures/README.md).
echo "23d. 8 MiB attachment"
BIG="$RUN/big.bin"
python3 -I -c '
import sys
state, out = 0x9E3779B97F4A7C15, bytearray()
M = (1 << 64) - 1
while len(out) < 8 * 1024 * 1024:
    state ^= (state << 13) & M; state ^= state >> 7; state ^= (state << 17) & M
    out += state.to_bytes(8, "little")
open(sys.argv[1], "wb").write(bytes(out))' "$BIG"
BIG_SHA="$(shasum -a 256 "$BIG" | cut -d' ' -f1)"
L="$RUN/corpus-large.kdbx"
printf '%s\n' "$PW" | "$OV" new "$L" "Large attachment" >/dev/null 2>&1 || bad "[large] OxideVault creates the vault"
ov_do "[large] OxideVault adds an entry" "$PW\nbig-secret\n" create "$L" / "Big File" --username "big.user"
ov_do "[large] OxideVault attaches 8 MiB" "$PW\n" attach "$L" "Big File" "random.bin" "$BIG"
kpxc attachment-export "$L" "Big File" "random.bin" "$RUN/big-out.bin" >/dev/null || true
check "$(shasum -a 256 "$RUN/big-out.bin" 2>/dev/null | cut -d' ' -f1)" "$BIG_SHA" "[large] KeePassXC exports the attachment byte for byte (file)"
rm -f "$RUN/big-out.bin"
L2="$RUN/corpus-large-kpxc.kdbx"
printf '%s\n' "$PW" | "$OV" new "$L2" "Large attachment from KeePassXC" >/dev/null 2>&1 || bad "[large-kpxc] OxideVault creates the vault"
printf '%s\n%s\n' "$PW" "big-secret" | keepassxc-cli add -q -p -u "big.user" "$L2" "Big File" >/dev/null 2>&1 || true
kpxc attachment-import "$L2" "Big File" "random.bin" "$BIG" >/dev/null || bad "[large-kpxc] KeePassXC imports the attachment"
ov_do "[large-kpxc] OxideVault edits and saves the vault KeePassXC wrote" "$PW\n" edit "$L2" "Big File" --append-notes "edited by OxideVault"
kpxc attachment-export "$L2" "Big File" "random.bin" "$RUN/big-out2.bin" >/dev/null || true
check "$(shasum -a 256 "$RUN/big-out2.bin" 2>/dev/null | cut -d' ' -f1)" "$BIG_SHA" "[large-kpxc] attachment written by KeePassXC survives the OxideVault save"
rm -f "$RUN/big-out2.bin"
rm -f "$BIG"

echo "24. Password health exclusions survive saves in both applications"
Q="$RUN/quality-check.kdbx"
cp "$ROOT/fixtures/kdbx/interop-sample.kdbx" "$Q"
quality_check() {
  kpxc export -f xml "$1" | python3 -I -c '
import sys, xml.etree.ElementTree as ET
root = ET.parse(sys.stdin).getroot()
for entry in root.findall(".//Group/Entry"):
    if any(s.findtext("Key") == "Title" and s.findtext("Value") == sys.argv[1] for s in entry.findall("String")):
        print(entry.findtext("QualityCheck", "true").lower())
        break
' "$2"
}
ov_do "OxideVault excludes an entry from health checks" "$PW\n" health-exclusion "$Q" "Example Login" on
check "$(quality_check "$Q" "Example Login")" "false" "KeePassXC reads the exclusion set by OxideVault"
kpxc mkdir "$Q" "KeePassXC save" >/dev/null
check "$(quality_check "$Q" "Example Login")" "false" "KeePassXC keeps the exclusion on save"
ov_do "OxideVault saves after the KeePassXC rewrite" "$PW\n" set "$Q" --name "Health exclusions round trip"
check "$(quality_check "$Q" "Example Login")" "false" "OxideVault preserves the exclusion after KeePassXC writes the vault"
ov_do "OxideVault includes the entry again" "$PW\n" health-exclusion "$Q" "Example Login" off
check "$(quality_check "$Q" "Example Login")" "true" "KeePassXC sees the entry included again"

echo "25. Recover local edits after an independent writer changes the original"
if cargo test --locked --manifest-path "$ROOT/Cargo.toml" -p oxidevault-core --test recovery \
    recovery_reopens_both_writers_in_independent_reader -- --ignored --exact; then
  ok "Independent reader opens both KDBX versions with their respective edits and attachment"
else
  bad "two-writer KDBX recovery"
fi

echo
echo "Result: $pass passed, $fail failed. Vault kept at $VAULT"
[ "$fail" -eq 0 ]
