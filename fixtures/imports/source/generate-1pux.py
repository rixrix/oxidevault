# @see docs/specs/140-import-export/spec.md [FR-1]
# @see docs/specs/140-import-export/design.md [DES-OVR]
"""Write the fixed synthetic 1PUX fixture."""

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
