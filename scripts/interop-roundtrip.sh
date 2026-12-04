#!/usr/bin/env bash
# KeePassXC <-> OxideVault round trip on a disposable vault.
#
#   1. KeePassXC (keepassxc-cli) creates a fresh vault from the synthetic XML fixture.
#   2. OxideVault rejects a wrong password.
#   3. OxideVault edits one login and saves.
#   4. KeePassXC reopens it: the edit is there, the old version is in history, and every
#      untouched entry, custom field, attachment and TOTP is byte-for-byte the same.
#   5. A save into a read-only directory fails and leaves the vault untouched.
#   6. KeePassXC edits the vault again and OxideVault reopens it (other direction).
#
# Decrypted data is only ever piped between processes or hashed; nothing unencrypted is written
# to disk. The vault and password are synthetic. Usage: scripts/interop-roundtrip.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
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

echo "Building OxideVault headless driver..."
cargo build -q --manifest-path "$ROOT/Cargo.toml" -p oxidevault-core --example ov
OV="$ROOT/target/debug/examples/ov"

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
[ "$(shasum -a 256 "$VAULT" | cut -c1-16)" != "$SHA_BEFORE_EDIT" ] && ok "file was rewritten" || bad "file unchanged"
check "$(ls -A "$RUN" | grep -c 'ov-save' || true)" "0" "no temp files left"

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

echo
echo "Result: $pass passed, $fail failed. Vault kept at $VAULT"
[ "$fail" -eq 0 ]
