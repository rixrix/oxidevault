//! Importers (Bitwarden JSON, 1PUX, LastPass CSV, KeePassXC CSV, generic CSV), hostile inputs,
//! applying a plan to a vault, and the CSV export.
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]

mod common;

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use oxidevault_core::{
    Command, Credentials, CsvMapping, EntryDetail, EntryId, EntrySummary, GroupId, GroupNode, ImportEntry, ImportError,
    ImportFormat, ImportPlan, Outcome, SearchScope, VaultError, VaultService, csv_headers, detect_format, read_export,
};
use zip::write::SimpleFileOptions;

use common::{FIXTURE_PASSWORD, password, scratch_copy};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/imports")
        .join(name)
}

fn plan(name: &str, format: ImportFormat) -> ImportPlan {
    read_export(&sample(name), format, None).expect("read export")
}

fn new_vault(dir: &Path) -> VaultService {
    VaultService::create(
        &dir.join("target.kdbx"),
        Credentials::password(password("ov-import-pw")),
        "Import",
    )
    .expect("create")
}

fn tree(s: &mut VaultService) -> GroupNode {
    match s.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t,
        other => panic!("unexpected {other:?}"),
    }
}

fn list(s: &mut VaultService) -> Vec<EntrySummary> {
    match s
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e,
        other => panic!("unexpected {other:?}"),
    }
}

fn detail(s: &mut VaultService, id: EntryId) -> EntryDetail {
    match s.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

fn by_title(s: &mut VaultService, title: &str) -> EntryDetail {
    let id = list(s)
        .into_iter()
        .find(|e| e.title == title)
        .expect("entry by title")
        .id;
    detail(s, id)
}

fn field<'a>(entry: &'a ImportEntry, name: &str) -> Option<(&'a str, bool)> {
    entry
        .edit
        .custom_fields
        .iter()
        .find(|f| f.name == name)
        .map(|f| (f.value.as_str(), f.protected))
}

fn entry<'a>(plan: &'a ImportPlan, title: &str) -> &'a ImportEntry {
    plan.entries
        .iter()
        .find(|e| e.edit.title == title)
        .unwrap_or_else(|| panic!("no entry titled {title}"))
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write");
    path
}

fn totp_code(s: &mut VaultService, id: EntryId) -> String {
    match s
        .execute(Command::Totp {
            id,
            at_unix: 1_700_000_000,
        })
        .expect("totp")
    {
        Outcome::Totp(c) => c.code,
        other => panic!("unexpected {other:?}"),
    }
}

/// A zip with the given entries, deflated.
fn zip_file(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(File::create(path).expect("create zip"));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer.start_file(*name, options).expect("start");
        writer.write_all(bytes).expect("write");
    }
    writer.finish().expect("finish");
}

/// Minimal `export.data` with one login that has the given document attached.
fn onepux_json(document_id: &str, file_name: &str) -> String {
    format!(
        r#"{{"accounts":[{{"attrs":{{"name":"Acct"}},"vaults":[{{"attrs":{{"name":"V"}},"items":[
        {{"categoryUuid":"006","state":"active","details":{{"documentAttributes":{{"fileName":"{file_name}","documentId":"{document_id}"}}}},
          "overview":{{"title":"Doc"}}}}]}}]}}]}}"#
    )
}

// ---- detection ----

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn every_sample_is_detected_by_content() {
    let expected = [
        ("bitwarden-sample.json", ImportFormat::BitwardenJson),
        ("onepassword-sample.1pux", ImportFormat::OnePassword1pux),
        ("lastpass-sample.csv", ImportFormat::LastPassCsv),
        ("keepassxc-sample.csv", ImportFormat::KeePassXcCsv),
        ("generic-sample.csv", ImportFormat::GenericCsv),
    ];
    for (name, format) in expected {
        assert_eq!(detect_format(&sample(name)).expect(name), format, "{name}");
    }
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn detection_goes_by_content_not_by_file_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let renamed = dir.path().join("export.dat");
    fs::copy(sample("bitwarden-sample.json"), &renamed).expect("copy");
    assert_eq!(detect_format(&renamed).expect("detect"), ImportFormat::BitwardenJson);
    let renamed = dir.path().join("export.txt");
    fs::copy(sample("onepassword-sample.1pux"), &renamed).expect("copy");
    assert_eq!(detect_format(&renamed).expect("detect"), ImportFormat::OnePassword1pux);
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn csv_headers_are_returned_for_column_mapping() {
    let headers = csv_headers(&sample("generic-sample.csv")).expect("headers");
    assert_eq!(
        headers,
        ["Name", "Account", "Secret", "Address", "Comment", "Folder", "OneTime"]
    );
}

// ---- Bitwarden ----

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn bitwarden_sample_becomes_the_expected_entries() {
    let plan = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    assert_eq!(plan.entries.len(), 5, "the unknown item type is skipped");
    assert_eq!(plan.warnings.len(), 1);
    assert!(plan.warnings[0].contains("Future Item Type") && plan.warnings[0].contains("unsupported"));

    let mail = entry(&plan, "Example Mail");
    assert_eq!(mail.group_path, ["Email"]);
    assert_eq!(mail.edit.username, "alice@example.com");
    assert_eq!(mail.edit.password.as_str(), "bw-mail-pass-001");
    assert_eq!(mail.edit.url, "https://mail.example.com/login");
    assert_eq!(mail.edit.notes, "Primary mailbox.\nSecond line.");
    assert_eq!(mail.totp.as_ref().map(|t| t.as_str()), Some("JBSWY3DPEHPK3PXP"));
    assert_eq!(field(mail, "KP2A_URL_1"), Some(("https://mail.example.org/", false)));
    assert_eq!(field(mail, "Recovery code"), Some(("rc-4821-0073", true)));
    assert_eq!(field(mail, "Account tier"), Some(("family", false)));
    assert_eq!(field(mail, "Newsletter"), Some(("true", false)));

    assert_eq!(entry(&plan, "Tracker").group_path, ["Work", "Projects"]);
    let note = entry(&plan, "Wi-Fi note");
    assert!(note.group_path.is_empty() && note.edit.notes.contains("example-guest"));
    let card = entry(&plan, "Example Card");
    assert_eq!(field(card, "Card number"), Some(("4111111111111111", true)));
    assert_eq!(field(card, "Security code"), Some(("123", true)));
    assert_eq!(field(card, "Cardholder name"), Some(("Alice Example", false)));
    let identity = entry(&plan, "Example Identity");
    assert_eq!(identity.edit.username, "aliceex");
    assert_eq!(field(identity, "Social security number"), Some(("000-00-0000", true)));
    assert_eq!(field(identity, "City"), Some(("Exampleville", false)));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn bitwarden_odd_values_are_kept_safely() {
    let dir = tempfile::tempdir().expect("tempdir");
    let json = r#"{"folders":[{"id":"f","name":"A/B/C"}],"items":[
      {"type":1,"name":"Odd","folderId":"f","notes":7,
       "fields":[{"name":"Title","value":"clash","type":0},{"name":"otp","value":"x","type":0},
                 {"name":"","value":"unnamed","type":0},{"name":"linked","value":null,"type":3},
                 {"name":"Title","value":"clash2","type":0}],
       "login":{"username":"u","password":123,"totp":"steam://JBSWY3DPEHPK3PXP",
                "uris":[{"uri":""},{"uri":"https://a.example"},{"uri":"https://b.example"}]},
       "passwordHistory":[{"password":"hist-secret-9"}]},
      {"type":1,"name":"Bad totp","login":{"totp":"!!! ???"}},
      {"type":1,"name":"Missing folder","folderId":"nope"}]}"#;
    let path = write(dir.path(), "odd.json", json.as_bytes());
    let plan = read_export(&path, ImportFormat::BitwardenJson, None).expect("read");
    let odd = entry(&plan, "Odd");
    assert_eq!(odd.group_path, ["A", "B", "C"]);
    assert_eq!(odd.edit.password.as_str(), "123");
    assert_eq!(odd.edit.url, "https://a.example");
    assert_eq!(field(odd, "KP2A_URL_1"), Some(("https://b.example", false)));
    // Names the vault reserves are never reused for custom fields.
    assert_eq!(field(odd, "Title (2)"), Some(("clash", false)));
    assert_eq!(field(odd, "Title (3)"), Some(("clash2", false)));
    assert_eq!(field(odd, "otp (2)"), Some(("x", false)));
    assert_eq!(field(odd, "Field"), Some(("unnamed", false)));
    assert!(
        odd.totp
            .as_ref()
            .is_some_and(|t| t.starts_with("otpauth://totp/Steam") && t.contains("encoder=steam"))
    );
    let bad = entry(&plan, "Bad totp");
    assert!(bad.totp.is_none());
    assert_eq!(field(bad, "One-time password"), Some(("!!! ???", true)));
    assert!(
        plan.entries
            .iter()
            .any(|e| e.edit.title == "Missing folder" && e.group_path.is_empty())
    );
    let text = plan.warnings.join("\n");
    for expected in [
        "linked custom field",
        "password history",
        "Bad totp",
        "folder isn't in the export",
    ] {
        assert!(text.contains(expected), "missing warning: {expected}\n{text}");
    }
    assert!(!text.contains("!!! ???") && !text.contains("hist-secret-9"));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn deep_folder_nesting_is_folded() {
    let dir = tempfile::tempdir().expect("tempdir");
    let name = (0..60).map(|i| format!("g{i}")).collect::<Vec<_>>().join("/");
    let json =
        format!(r#"{{"folders":[{{"id":"f","name":"{name}"}}],"items":[{{"type":2,"name":"n","folderId":"f"}}]}}"#);
    let path = write(dir.path(), "deep.json", json.as_bytes());
    let plan = read_export(&path, ImportFormat::BitwardenJson, None).expect("read");
    assert_eq!(plan.entries[0].group_path.len(), 16);
}

// ---- 1Password ----

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn onepux_sample_becomes_the_expected_entries() {
    let plan = plan("onepassword-sample.1pux", ImportFormat::OnePassword1pux);
    assert_eq!(plan.entries.len(), 4, "the trashed item is skipped");
    assert_eq!(plan.warnings.len(), 1);
    assert!(plan.warnings[0].contains("Trashed Note") && plan.warnings[0].contains("trash"));

    let site = entry(&plan, "Example Site");
    assert_eq!(site.group_path, ["Example Family", "Personal"]);
    assert_eq!(site.edit.username, "frank");
    assert_eq!(site.edit.password.as_str(), "op-login-pass-001");
    assert_eq!(site.edit.url, "https://site.example.com");
    assert_eq!(site.edit.notes, "Login for the example site.");
    assert_eq!(site.edit.tags, ["shopping", "family"]);
    assert_eq!(field(site, "KP2A_URL_1"), Some(("https://m.example.com", false)));
    assert_eq!(field(site, "Security: PIN"), Some(("op-pin-4417", true)));
    assert_eq!(
        field(site, "Security: Recovery email"),
        Some(("frank.recovery@example.com", false))
    );
    assert_eq!(field(site, "Security: Birthday"), Some(("2000-01-01", false)));
    assert!(
        site.totp
            .as_ref()
            .is_some_and(|t| t.contains("secret=JBSWY3DPEHPK3PXP"))
    );

    let doc = entry(&plan, "Example Document");
    assert_eq!(doc.attachments.len(), 1);
    assert_eq!(doc.attachments[0].0, "notes.txt");
    assert_eq!(
        doc.attachments[0].1,
        "Attachment for the 1PUX sample.\n".repeat(2).into_bytes()
    );

    assert_eq!(entry(&plan, "Office Note").group_path, ["Example Family", "Work"]);
    assert_eq!(entry(&plan, "Office Note").edit.tags, ["work"]);
    let card = entry(&plan, "Work Card");
    assert_eq!(field(card, "number"), Some(("4111111111111111", true)));
    assert_eq!(field(card, "expiry date"), Some(("2031/04", false)));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn onepux_unknown_category_and_missing_attachment_are_warnings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = r#"{"accounts":[{"attrs":{"name":"A"},"vaults":[{"attrs":{"name":"V"},"items":[
      {"categoryUuid":"999","details":{"notesPlain":"n","sections":[{"title":"S","fields":[{"title":"odd","value":{"hologram":"x"}}]}]},"overview":{"title":"Strange"}},
      {"categoryUuid":"006","details":{"documentAttributes":{"fileName":"gone.txt","documentId":"nope"}},"overview":{"title":"Orphan"}}]}]}]}"#;
    let path = dir.path().join("w.1pux");
    zip_file(&path, &[("export.data", data.as_bytes())]);
    let plan = read_export(&path, ImportFormat::OnePassword1pux, None).expect("read");
    assert_eq!(plan.entries.len(), 2);
    let text = plan.warnings.join("\n");
    assert!(text.contains("Strange") && text.contains("unknown item type"));
    assert!(text.contains("unknown kind"));
    assert!(text.contains("Orphan") && text.contains("isn't in the export"));
    assert!(entry(&plan, "Orphan").attachments.is_empty());
}

// ---- CSV ----

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn lastpass_sample_becomes_the_expected_entries() {
    let plan = plan("lastpass-sample.csv", ImportFormat::LastPassCsv);
    assert_eq!(plan.entries.len(), 4);
    let shop = entry(&plan, "Example Shop");
    assert_eq!(shop.group_path, ["Shopping"]);
    assert_eq!(shop.edit.username, "carol");
    assert_eq!(shop.edit.password.as_str(), "lp-shop-pass-001");
    assert_eq!(shop.edit.notes, "Order notes: none");
    assert_eq!(shop.totp.as_ref().map(|t| t.as_str()), Some("JBSWY3DPEHPK3PXP"));
    let bank = entry(&plan, "Example Bank");
    assert_eq!(bank.group_path, ["Finance", "Banks"]);
    assert_eq!(bank.edit.notes, "Two lines\nof notes");
    let note = entry(&plan, "Example Secure Note");
    assert_eq!(note.edit.url, "", "LastPass's secure-note marker isn't a URL");
    assert_eq!(note.edit.notes, "Safe code is written on the card");
    let unnamed = entry(&plan, "news.example.com");
    assert_eq!(unnamed.group_path, ["Reading"]);
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn keepassxc_sample_becomes_the_expected_entries() {
    let plan = plan("keepassxc-sample.csv", ImportFormat::KeePassXcCsv);
    assert_eq!(plan.entries.len(), 3);
    assert!(
        entry(&plan, "Root Entry").group_path.is_empty(),
        "the root group's name is dropped"
    );
    let mail = entry(&plan, "Example Mail");
    assert_eq!(mail.group_path, ["Email"]);
    assert_eq!(mail.edit.notes, "Line one\nLine two");
    assert!(mail.totp.as_ref().is_some_and(|t| t.starts_with("otpauth://")));
    assert_eq!(entry(&plan, "Tracker").group_path, ["Work", "Projects"]);
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn keepassxc_csv_warns_when_metadata_cannot_be_imported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "metadata.csv",
        b"Group,Title,Username,Password,URL,Notes,Icon,Last Modified,Created\nRoot,Entry,,,,,invalid-icon,invalid-time,\n",
    );
    let plan = read_export(&path, ImportFormat::KeePassXcCsv, None).expect("parse");
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(
        plan.warnings,
        [
            "CSV line 2: icon could not be imported.",
            "CSV line 2: last modified could not be imported.",
        ]
    );
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn generic_csv_uses_the_column_mapping() {
    let mapping = CsvMapping {
        title: Some(0),
        username: Some(1),
        password: Some(2),
        url: Some(3),
        notes: Some(4),
        group: Some(5),
        totp: Some(6),
    };
    let plan = read_export(&sample("generic-sample.csv"), ImportFormat::GenericCsv, Some(&mapping)).expect("read");
    assert_eq!(plan.entries.len(), 2);
    let wiki = entry(&plan, "Example Wiki");
    assert_eq!(wiki.group_path, ["Docs", "Internal"]);
    assert_eq!(wiki.edit.password.as_str(), "gen-wiki-pass-001");
    assert_eq!(wiki.edit.notes, "Team wiki");
    assert!(entry(&plan, "Example Forum").totp.is_some());

    // Only some columns mapped: the rest stay empty.
    let few = CsvMapping {
        title: Some(0),
        password: Some(2),
        ..CsvMapping::default()
    };
    let plan = read_export(&sample("generic-sample.csv"), ImportFormat::GenericCsv, Some(&few)).expect("read");
    assert_eq!(entry(&plan, "Example Wiki").edit.username, "");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn generic_csv_needs_a_valid_mapping() {
    let none = read_export(&sample("generic-sample.csv"), ImportFormat::GenericCsv, None);
    assert!(matches!(none, Err(ImportError::Malformed(_))));
    let wild = CsvMapping {
        title: Some(99),
        ..CsvMapping::default()
    };
    let bad = read_export(&sample("generic-sample.csv"), ImportFormat::GenericCsv, Some(&wild));
    assert!(matches!(bad, Err(ImportError::Malformed(_))));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn csv_handles_a_bom_ragged_rows_and_blank_lines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let text =
        "\u{feff}url,username,password,extra,name,grouping\nhttps://a.example,u,p,n,A,G\n\nhttps://b.example,u2\n";
    let path = write(dir.path(), "r.csv", text.as_bytes());
    assert_eq!(detect_format(&path).expect("detect"), ImportFormat::LastPassCsv);
    let plan = read_export(&path, ImportFormat::LastPassCsv, None).expect("read");
    assert_eq!(plan.entries.len(), 2);
    assert_eq!(entry(&plan, "b.example").edit.username, "u2");
}

// ---- hostile and malformed input ----

fn assert_error_hides(error: &ImportError, secrets: &[&str]) {
    let shown = format!("{error} {error:?}");
    for secret in secrets {
        assert!(!shown.contains(secret), "error text leaks a value: {shown}");
    }
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn a_file_over_64_mib_is_refused_before_it_is_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, format) in [
        ("big.json", ImportFormat::BitwardenJson),
        ("big.csv", ImportFormat::GenericCsv),
        ("big.1pux", ImportFormat::OnePassword1pux),
    ] {
        let path = dir.path().join(name);
        File::create(&path)
            .expect("create")
            .set_len(64 * 1024 * 1024 + 1)
            .expect("sparse");
        let mapping = CsvMapping::default();
        let result = read_export(&path, format, Some(&mapping));
        assert!(matches!(result, Err(ImportError::TooLarge(_))), "{name}: {result:?}");
        assert!(matches!(detect_format(&path), Err(ImportError::TooLarge(_))), "{name}");
        assert!(matches!(csv_headers(&path), Err(ImportError::TooLarge(_))), "{name}");
    }
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn a_zip_bomb_is_refused_without_inflating_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    // 80 MiB of zeros deflates to about 80 KiB, so the file itself is small.
    let zeros = vec![0u8; 80 * 1024 * 1024];
    let path = dir.path().join("bomb.1pux");
    zip_file(&path, &[("export.data", &zeros)]);
    assert!(fs::metadata(&path).expect("meta").len() < 1024 * 1024);
    let result = read_export(&path, ImportFormat::OnePassword1pux, None);
    assert!(matches!(result, Err(ImportError::TooLarge(_))), "{result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn a_zip_entry_whose_header_lies_about_its_size_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("lie.1pux");
    let json = onepux_json("D", "a.txt").into_bytes();
    let mut writer = zip::ZipWriter::new(File::create(&path).expect("create"));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("export.data", stored).expect("start");
    writer.write_all(&json).expect("write");
    writer.finish().expect("finish");

    // Shrink the uncompressed size in the central directory entry (offset 24 from its signature).
    let mut bytes = fs::read(&path).expect("read");
    let at = bytes
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("central directory entry");
    bytes[at + 24..at + 28].copy_from_slice(&10u32.to_le_bytes());
    fs::write(&path, &bytes).expect("patch");
    let result = read_export(&path, ImportFormat::OnePassword1pux, None);
    assert!(result.is_err(), "a lying size must not import: {result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn zip_names_with_path_traversal_are_only_lookup_keys() {
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().join("work");
    fs::create_dir(&work).expect("mkdir");
    let path = work.join("evil.1pux");
    let data = onepux_json("DOCID", "../../escape/passwd.txt");
    zip_file(
        &path,
        &[
            ("export.data", data.as_bytes()),
            ("../../outside.txt", b"x"),
            ("/abs/outside.txt", b"x"),
            ("files/../../outside2.txt", b"x"),
            ("files/DOCID__../../escape/passwd.txt", b"payload"),
        ],
    );
    let plan = read_export(&path, ImportFormat::OnePassword1pux, None).expect("read");
    assert_eq!(plan.entries[0].attachments.len(), 1);
    assert_eq!(
        plan.entries[0].attachments[0].0, "passwd.txt",
        "folders are stripped from the name"
    );
    assert_eq!(plan.entries[0].attachments[0].1, b"payload");
    // Nothing was extracted anywhere.
    assert_eq!(fs::read_dir(dir.path()).expect("ls").count(), 1);
    assert_eq!(fs::read_dir(&work).expect("ls").count(), 1);
    assert!(!dir.path().join("outside.txt").exists() && !dir.path().join("escape").exists());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn an_attachment_over_16_mib_is_skipped_with_a_warning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fat.1pux");
    let big = vec![0u8; 16 * 1024 * 1024 + 1];
    let data = onepux_json("BIG", "big.bin");
    zip_file(&path, &[("export.data", data.as_bytes()), ("files/BIG__big.bin", &big)]);
    let plan = read_export(&path, ImportFormat::OnePassword1pux, None).expect("read");
    assert_eq!(plan.entries.len(), 1);
    assert!(plan.entries[0].attachments.is_empty());
    assert!(
        plan.warnings.iter().any(|w| w.contains("over 16 MiB")),
        "{:?}",
        plan.warnings
    );
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn a_zip_with_too_many_entries_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("many.1pux");
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut writer = zip::ZipWriter::new(File::create(&path).expect("create"));
    writer.start_file("export.data", options).expect("start");
    writer.write_all(onepux_json("D", "a").as_bytes()).expect("write");
    for i in 0..200_001 {
        writer.start_file(format!("files/{i}"), options).expect("start");
    }
    writer.finish().expect("finish");
    let result = read_export(&path, ImportFormat::OnePassword1pux, None);
    assert!(matches!(result, Err(ImportError::TooLarge(_))), "{result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn more_than_100_000_items_are_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let items = vec![r#"{"type":2,"name":"n"}"#; 100_001].join(",");
    let json = write(dir.path(), "many.json", format!(r#"{{"items":[{items}]}}"#).as_bytes());
    let result = read_export(&json, ImportFormat::BitwardenJson, None);
    assert!(matches!(result, Err(ImportError::TooLarge(_))), "{result:?}");

    let rows = "h1,h2\n".to_string() + &"a,b\n".repeat(100_001);
    let csv = write(dir.path(), "many.csv", rows.as_bytes());
    let mapping = CsvMapping {
        title: Some(0),
        ..CsvMapping::default()
    };
    let result = read_export(&csv, ImportFormat::GenericCsv, Some(&mapping));
    assert!(matches!(result, Err(ImportError::TooLarge(_))), "{result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn deeply_nested_json_is_an_error_not_a_stack_overflow() {
    let dir = tempfile::tempdir().expect("tempdir");
    let deep = format!(r#"{{"items":{}{}}}"#, "[".repeat(200_000), "]".repeat(200_000));
    let path = write(dir.path(), "deep.json", deep.as_bytes());
    let result = read_export(&path, ImportFormat::BitwardenJson, None);
    assert!(matches!(result, Err(ImportError::Malformed(_))), "{result:?}");
    // Detection skips values without recursing, so it may say yes; reading still refuses.
    let _ = detect_format(&path);

    let archive = dir.path().join("deep.1pux");
    let deep = format!(r#"{{"accounts":{}{}}}"#, "[".repeat(200_000), "]".repeat(200_000));
    zip_file(&archive, &[("export.data", deep.as_bytes())]);
    // Skipped values are walked without recursion, so this may read as an empty export; it
    // must never overflow the stack or import anything.
    let result = read_export(&archive, ImportFormat::OnePassword1pux, None);
    assert!(result.map_or(true, |plan| plan.is_empty()));

    // Valid JSON that isn't an export at all is refused too, not imported as nothing.
    let hollow = dir.path().join("hollow.1pux");
    zip_file(&hollow, &[("export.data", br#"{"hello":"world"}"#)]);
    assert!(read_export(&hollow, ImportFormat::OnePassword1pux, None).is_err());
    let hollow = write(dir.path(), "hollow.json", br#"{"hello":"world"}"#);
    assert!(read_export(&hollow, ImportFormat::BitwardenJson, None).is_err());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn truncated_empty_binary_and_wrong_format_files_are_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let json = fs::read(sample("bitwarden-sample.json")).expect("read");
    let cut = write(dir.path(), "cut.json", &json[..json.len() / 2]);
    assert!(matches!(
        read_export(&cut, ImportFormat::BitwardenJson, None),
        Err(ImportError::Malformed(_))
    ));
    assert!(matches!(detect_format(&cut), Err(ImportError::UnknownFormat)));

    let zipped = fs::read(sample("onepassword-sample.1pux")).expect("read");
    let cut = write(dir.path(), "cut.1pux", &zipped[..zipped.len() / 2]);
    assert!(read_export(&cut, ImportFormat::OnePassword1pux, None).is_err());
    assert!(detect_format(&cut).is_err());

    let empty = write(dir.path(), "empty", b"");
    assert!(matches!(detect_format(&empty), Err(ImportError::UnknownFormat)));
    assert!(matches!(csv_headers(&empty), Err(ImportError::Malformed(_))));
    let binary = write(
        dir.path(),
        "random.bin",
        &[0xff, 0x00, 0x13, 0x9c, 0x00, 0x80, 0x7f, 0x01],
    );
    assert!(matches!(detect_format(&binary), Err(ImportError::UnknownFormat)));
    let plain = write(dir.path(), "note.txt", b"just some words");
    assert!(matches!(detect_format(&plain), Err(ImportError::UnknownFormat)));

    // A zip that isn't a 1PUX, a CSV read as JSON, JSON read as a zip.
    let other = dir.path().join("other.zip");
    zip_file(&other, &[("readme.txt", b"hello")]);
    assert!(matches!(detect_format(&other), Err(ImportError::UnknownFormat)));
    assert!(read_export(&other, ImportFormat::OnePassword1pux, None).is_err());
    assert!(read_export(&sample("lastpass-sample.csv"), ImportFormat::BitwardenJson, None).is_err());
    assert!(read_export(&sample("bitwarden-sample.json"), ImportFormat::OnePassword1pux, None).is_err());
    assert!(read_export(&sample("generic-sample.csv"), ImportFormat::LastPassCsv, None).is_err());
    assert!(read_export(&sample("lastpass-sample.csv"), ImportFormat::KeePassXcCsv, None).is_err());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn a_directory_or_missing_path_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(read_export(dir.path(), ImportFormat::BitwardenJson, None).is_err());
    assert!(detect_format(&dir.path().join("missing.json")).is_err());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn csv_that_is_not_utf8_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "latin.csv",
        b"url,username,password,extra,name,grouping\nx,\xe9\xe8,p,,N,\n",
    );
    let result = read_export(&path, ImportFormat::LastPassCsv, None);
    assert!(matches!(result, Err(ImportError::Malformed(_))), "{result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn an_encrypted_bitwarden_export_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "enc.json",
        br#"{"encrypted":true,"passwordProtected":true,"data":"abc"}"#,
    );
    let result = read_export(&path, ImportFormat::BitwardenJson, None);
    assert!(matches!(result, Err(ImportError::Malformed(_))), "{result:?}");
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn errors_and_warnings_never_contain_field_values() {
    let dir = tempfile::tempdir().expect("tempdir");
    // The password has the wrong shape (an object in a list slot) so parsing fails on it.
    let bad = write(
        dir.path(),
        "bad.json",
        br#"{"items":[{"type":1,"name":"N","login":{"username":"leak-user","password":"leak-secret-1"}}],"folders":"leak-folder-2"}"#,
    );
    let error = read_export(&bad, ImportFormat::BitwardenJson, None).expect_err("bad shape");
    assert_error_hides(&error, &["leak-secret-1", "leak-user", "leak-folder-2"]);

    let plan = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    let shown = format!("{plan:?} {:?}", plan.entries[0]);
    for secret in [
        "bw-mail-pass-001",
        "rc-4821-0073",
        "JBSWY3DPEHPK3PXP",
        "4111111111111111",
    ] {
        assert!(!shown.contains(secret), "Debug leaks {secret}");
        assert!(!plan.warnings.join(" ").contains(secret));
    }
}

// ---- applying a plan ----

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn importing_bitwarden_builds_groups_entries_fields_and_totp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let count = service
        .import(&plan("bitwarden-sample.json", ImportFormat::BitwardenJson), root)
        .expect("import");
    assert_eq!(count, 5);
    assert!(service.is_dirty());

    let t = tree(&mut service);
    let names: Vec<_> = t.children.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"Email") && names.contains(&"Work"));
    let work = t.children.iter().find(|c| c.name == "Work").expect("work");
    assert_eq!(work.children[0].name, "Projects");
    assert_eq!(work.children[0].entry_count, 1);

    let mail = by_title(&mut service, "Example Mail");
    assert_eq!(mail.summary.group_path, ["Email"]);
    assert_eq!(mail.password.as_str(), "bw-mail-pass-001");
    assert!(mail.has_totp && mail.totp.is_some());
    assert_eq!(mail.history_len, 0, "a new entry has no history");
    let recovery = mail
        .custom_fields
        .iter()
        .find(|f| f.name == "Recovery code")
        .expect("field");
    assert!(recovery.protected);

    // The TOTP matches one set directly from the same secret.
    let reference = service
        .execute(Command::CreateEntry {
            group: root,
            edit: oxidevault_core::EntryEdit {
                title: "ref".into(),
                ..Default::default()
            },
        })
        .expect("create");
    let Outcome::Created(ref_id) = reference else {
        panic!("created")
    };
    service
        .execute(Command::SetTotp {
            id: ref_id,
            otpauth_or_secret: password("JBSWY3DPEHPK3PXP"),
        })
        .expect("set totp");
    assert_eq!(
        totp_code(&mut service, mail.summary.id),
        totp_code(&mut service, ref_id)
    );
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn importing_1pux_keeps_attachments_byte_for_byte_through_save_and_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service
        .import(&plan("onepassword-sample.1pux", ImportFormat::OnePassword1pux), root)
        .expect("import");
    service.execute(Command::Save).expect("save");
    let path = service.path().to_path_buf();
    service.lock();

    let mut service = VaultService::unlock(&path, Credentials::password(password("ov-import-pw"))).expect("unlock");
    assert!(service.is_writable());
    let doc = by_title(&mut service, "Example Document");
    assert_eq!(doc.summary.group_path, ["Example Family", "Personal"]);
    assert_eq!(doc.attachments.len(), 1);
    let Outcome::Bytes(bytes) = service
        .execute(Command::ReadAttachment {
            id: doc.summary.id,
            name: "notes.txt".into(),
        })
        .expect("read")
    else {
        panic!("bytes")
    };
    assert_eq!(bytes, "Attachment for the 1PUX sample.\n".repeat(2).into_bytes());
    let site = by_title(&mut service, "Example Site");
    assert_eq!(site.summary.tags, ["shopping", "family"]);
    assert!(site.totp.is_some());
}

// @see docs/specs/140-import-export/spec.md [FR-2]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn a_second_import_reuses_existing_groups_and_the_target_group_is_honoured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let Outcome::GroupCreated(inbox) = service
        .execute(Command::CreateGroup {
            parent: root,
            name: "Inbox".into(),
        })
        .expect("group")
    else {
        panic!("group")
    };
    let p = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    service.import(&p, inbox).expect("first");
    service.import(&p, inbox).expect("second");
    let t = tree(&mut service);
    let inbox = t.children.iter().find(|c| c.name == "Inbox").expect("inbox");
    assert_eq!(inbox.children.iter().filter(|c| c.name == "Email").count(), 1);
    assert_eq!(inbox.children.iter().filter(|c| c.name == "Work").count(), 1);
    assert_eq!(list(&mut service).len(), 10);
    assert!(list(&mut service).iter().all(|e| e.group_path[0] == "Inbox"));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn previewing_then_cancelling_leaves_the_vault_untouched_and_clean() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    service.execute(Command::Save).expect("save");
    let before = fs::read(service.path()).expect("read");
    let tree_before = format!("{:?}", tree(&mut service));

    // The preview is the plan itself; dropping it is "cancel".
    let preview = plan("onepassword-sample.1pux", ImportFormat::OnePassword1pux);
    assert!(!preview.entries.is_empty() && !preview.warnings.is_empty());
    drop(preview);

    assert!(!service.is_dirty());
    assert_eq!(format!("{:?}", tree(&mut service)), tree_before);
    assert!(list(&mut service).is_empty());
    assert_eq!(fs::read(service.path()).expect("read"), before);
}

// @see docs/specs/140-import-export/spec.md [FR-2]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn a_failing_import_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service.execute(Command::Save).expect("save");
    let tree_before = format!("{:?}", tree(&mut service));

    let mut p = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    // A bad item in the middle: an attachment with no name.
    p.entries[2].attachments.push((String::new(), vec![1, 2, 3]));
    let error = service.import(&p, root).expect_err("must fail");
    assert!(matches!(error, VaultError::InvalidOperation(_)), "{error:?}");
    assert!(!service.is_dirty(), "dirty flag restored");
    assert!(
        list(&mut service).is_empty(),
        "no entry from before the bad item survives"
    );
    assert_eq!(
        format!("{:?}", tree(&mut service)),
        tree_before,
        "no group survives either"
    );

    // Same for an invalid TOTP secret and a duplicate custom-field name.
    let mut p = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    p.entries[3].totp = Some(password("!!not base32!!"));
    assert!(service.import(&p, root).is_err());
    let mut p = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    let dup = p.entries[0].edit.custom_fields[0].clone();
    p.entries[4].edit.custom_fields.extend([dup.clone(), dup]);
    assert!(service.import(&p, root).is_err());
    assert!(!service.is_dirty());
    assert!(list(&mut service).is_empty());
    assert_eq!(format!("{:?}", tree(&mut service)), tree_before);
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn import_refuses_bad_destinations_read_only_vaults_and_oversize_plans() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let p = plan("lastpass-sample.csv", ImportFormat::LastPassCsv);

    assert!(matches!(
        service.import(&p, GroupId::new()),
        Err(VaultError::GroupNotFound)
    ));

    // Into the recycle bin: create it by deleting something.
    let Outcome::Created(id) = service
        .execute(Command::CreateEntry {
            group: root,
            edit: oxidevault_core::EntryEdit {
                title: "x".into(),
                ..Default::default()
            },
        })
        .expect("create")
    else {
        panic!("created")
    };
    service.execute(Command::DeleteEntry(id)).expect("recycle");
    let bin = tree(&mut service)
        .children
        .iter()
        .find(|c| c.is_recycle_bin)
        .expect("bin")
        .id;
    assert!(matches!(service.import(&p, bin), Err(VaultError::InvalidOperation(_))));

    let mut huge = p.clone();
    huge.entries = vec![p.entries[0].clone(); 100_001];
    assert!(matches!(
        service.import(&huge, root),
        Err(VaultError::InvalidOperation(_))
    ));

    let mut empty = p.clone();
    empty.entries.clear();
    let before = service.is_dirty();
    assert_eq!(service.import(&empty, root).expect("empty"), 0);
    assert_eq!(service.is_dirty(), before);

    // A KDBX 3 vault is read-only until upgraded.
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut old = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    let old_root = match old.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t.id,
        other => panic!("unexpected {other:?}"),
    };
    assert!(matches!(old.import(&p, old_root), Err(VaultError::ReadOnly)));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn imports_never_reuse_the_recycle_bin_as_a_destination_group() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let Outcome::Created(id) = service
        .execute(Command::CreateEntry {
            group: root,
            edit: oxidevault_core::EntryEdit {
                title: "x".into(),
                ..Default::default()
            },
        })
        .expect("create")
    else {
        panic!("created")
    };
    service.execute(Command::DeleteEntry(id)).expect("recycle");
    let mut p = plan("lastpass-sample.csv", ImportFormat::LastPassCsv);
    p.entries.truncate(1);
    p.entries[0].group_path = vec!["Recycle Bin".into()];
    service.import(&p, root).expect("import");
    // The imported entry is listed (the bin is excluded from listings), so it isn't in the bin.
    assert_eq!(list(&mut service).len(), 1);
}

// ---- CSV export ----

/// Title, username, password, URL, notes and group of every entry, as one comparable line each.
fn rows(s: &mut VaultService) -> Vec<String> {
    let mut rows: Vec<String> = list(s)
        .into_iter()
        .map(|e| {
            let d = detail(s, e.id);
            format!(
                "{}|{}|{}|{}|{}|{}",
                e.title,
                e.username,
                d.password.as_str(),
                e.url,
                d.notes,
                e.group_path.join("/")
            )
        })
        .collect();
    rows.sort();
    rows
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
#[test]
fn csv_export_then_import_reproduces_the_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut source = new_vault(dir.path());
    let root = tree(&mut source).id;
    for name in ["lastpass-sample.csv", "keepassxc-sample.csv"] {
        let format = detect_format(&sample(name)).expect("detect");
        source.import(&plan(name, format), root).expect("import");
    }
    let bw = plan("bitwarden-sample.json", ImportFormat::BitwardenJson);
    source.import(&bw, root).expect("import");
    let expected = rows(&mut source);
    assert!(expected.len() >= 12);

    let csv_path = dir.path().join("out.csv");
    let written = source.export_csv(&csv_path).expect("export");
    assert_eq!(written, expected.len());
    assert_eq!(detect_format(&csv_path).expect("detect"), ImportFormat::KeePassXcCsv);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&csv_path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the plaintext export is private to the owner");
    }

    let back = read_export(&csv_path, ImportFormat::KeePassXcCsv, None).expect("re-import");
    let dir2 = tempfile::tempdir().expect("tempdir");
    let mut target = new_vault(dir2.path());
    let target_root = tree(&mut target).id;
    target.import(&back, target_root).expect("import");
    assert_eq!(rows(&mut target), expected);

    // TOTP survives as an otpauth URL, and gives the same code.
    let src_mail = by_title(&mut source, "Example Mail");
    let dst_mail = by_title(&mut target, "Example Mail");
    assert!(dst_mail.totp.is_some());
    assert_eq!(
        totp_code(&mut source, src_mail.summary.id),
        totp_code(&mut target, dst_mail.summary.id)
    );
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
#[test]
fn csv_export_refuses_existing_paths_skips_the_recycle_bin_and_cleans_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service
        .import(&plan("lastpass-sample.csv", ImportFormat::LastPassCsv), root)
        .expect("import");
    let victim = list(&mut service)[0].id;
    service.execute(Command::DeleteEntry(victim)).expect("recycle");

    let existing = write(dir.path(), "existing.csv", b"keep me");
    let error = service.export_csv(&existing).expect_err("exists");
    assert!(matches!(error, VaultError::InvalidOperation(_)));
    assert_eq!(fs::read(&existing).expect("read"), b"keep me");

    #[cfg(unix)]
    {
        let target = write(dir.path(), "target.txt", b"keep me too");
        let link = dir.path().join("link.csv");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert!(service.export_csv(&link).is_err());
        assert_eq!(
            fs::read(&target).expect("read"),
            b"keep me too",
            "the link target is untouched"
        );
    }

    let missing_dir = dir.path().join("nope").join("out.csv");
    assert!(service.export_csv(&missing_dir).is_err());
    assert!(!dir.path().join("nope").exists());

    let out = dir.path().join("out.csv");
    assert_eq!(
        service.export_csv(&out).expect("export"),
        3,
        "the recycled entry is not exported"
    );
    let text = fs::read_to_string(&out).expect("read");
    assert!(text.starts_with("\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\""));
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
#[test]
fn csv_export_works_on_a_read_only_vault() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(!service.is_writable());
    let out = path.with_file_name("out.csv");
    assert_eq!(service.export_csv(&out).expect("export"), 1);
    assert!(fs::read_to_string(&out).expect("read").contains("Minimal Login"));
}

// ---- checkpoint and exact discard ----

fn snapshot_of(s: &mut VaultService) -> (GroupNode, Vec<String>) {
    let mut titles: Vec<String> = list(s).into_iter().map(|e| e.title).collect();
    titles.sort();
    (tree(s), titles)
}

// @see docs/specs/140-import-export/spec.md [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn restore_checkpoint_undoes_an_import_on_a_clean_vault() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let before = snapshot_of(&mut service);
    assert!(!service.is_dirty());
    assert!(!service.has_checkpoint());

    let imported = service
        .import(&plan("bitwarden-sample.json", ImportFormat::BitwardenJson), root)
        .expect("import");
    assert!(imported > 0 && service.is_dirty() && service.has_checkpoint());

    service.restore_checkpoint().expect("restore");
    assert_eq!(snapshot_of(&mut service), before);
    assert!(!service.is_dirty(), "clean again");
    assert!(!service.has_checkpoint(), "the checkpoint is used up");
}

// @see docs/specs/140-import-export/spec.md [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn restore_checkpoint_keeps_earlier_unsaved_edits_and_the_dirty_flag() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service
        .execute(Command::CreateGroup {
            parent: root,
            name: "Unsaved".into(),
        })
        .expect("group");
    let before = snapshot_of(&mut service);
    assert!(service.is_dirty());

    service
        .import(&plan("lastpass-sample.csv", ImportFormat::LastPassCsv), root)
        .expect("import");
    service.restore_checkpoint().expect("restore");
    assert_eq!(snapshot_of(&mut service), before);
    assert!(service.is_dirty(), "the earlier edit is still unsaved");
}

// @see docs/specs/140-import-export/spec.md [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn save_clears_the_checkpoint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service
        .import(&plan("lastpass-sample.csv", ImportFormat::LastPassCsv), root)
        .expect("import");
    assert!(service.has_checkpoint());
    service.execute(Command::Save).expect("save");
    assert!(!service.has_checkpoint());
    assert!(service.restore_checkpoint().is_err());
}

// @see docs/specs/140-import-export/spec.md [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn restore_without_a_checkpoint_is_an_error_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    assert!(matches!(
        service.restore_checkpoint(),
        Err(VaultError::InvalidOperation(_))
    ));
    assert!(!service.is_dirty());
}

// @see docs/specs/140-import-export/spec.md [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[test]
fn a_manual_checkpoint_is_replaced_by_the_next_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    service.checkpoint();
    service
        .execute(Command::CreateGroup {
            parent: root,
            name: "A".into(),
        })
        .expect("group");
    service.checkpoint();
    let with_a = snapshot_of(&mut service);
    service
        .execute(Command::CreateGroup {
            parent: root,
            name: "B".into(),
        })
        .expect("group");
    service.restore_checkpoint().expect("restore");
    assert_eq!(snapshot_of(&mut service), with_a, "back to the second checkpoint");
    assert!(service.restore_checkpoint().is_err());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn declared_groups_survive_group_only_import_discard_and_save_in_the_chosen_destination() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bitwarden = write(
        dir.path(),
        "folders.json",
        br#"{"folders":[{"id":"1","name":"Kitchen/Recipes"}],"items":[]}"#,
    );
    let archive = dir.path().join("folders.1pux");
    zip_file(&archive, &[("export.data", br#"{"accounts":[{"attrs":{"name":"Studio"},"vaults":[{"attrs":{"name":"Accounts"},"items":[]}]},{"attrs":{"name":"Retired"},"vaults":[]}]}"#)]);
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    let Outcome::GroupCreated(inbox) = service
        .execute(Command::CreateGroup {
            parent: root,
            name: "Inbox".into(),
        })
        .expect("group")
    else {
        panic!("group")
    };
    service.execute(Command::Save).expect("save");
    for (source, format) in [
        (bitwarden, ImportFormat::BitwardenJson),
        (archive, ImportFormat::OnePassword1pux),
    ] {
        let before = tree(&mut service);
        let plan = read_export(&source, format, None).expect("preview");
        assert!(plan.entries.is_empty() && !plan.is_empty());
        assert_eq!(service.import(&plan, inbox).expect("import"), 0);
        assert!(service.is_dirty());
        service.restore_checkpoint().expect("discard");
        assert_eq!(tree(&mut service), before);
        assert!(!service.is_dirty());
        service.import(&plan, inbox).expect("import again");
        service.execute(Command::Save).expect("save");
    }
    let path = service.path().to_path_buf();
    service.lock();
    let mut service = VaultService::unlock(&path, Credentials::password(password("ov-import-pw"))).expect("reopen");
    let t = tree(&mut service);
    let inbox = t.children.iter().find(|g| g.name == "Inbox").expect("destination");
    let children = |g: &GroupNode| g.children.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(children(inbox), ["Kitchen", "Studio", "Retired"]);
    assert_eq!(children(&inbox.children[0]), ["Recipes"]);
    assert_eq!(children(&inbox.children[1]), ["Accounts"]);
    assert!(inbox.children[2].children.is_empty());
    assert!(list(&mut service).is_empty());
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn bitwarden_collection_placement_is_preserved_or_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "org.json",
        br#"{
        "folders":[{"id":"f","name":"Folder"}],
        "collections":[{"id":"c","name":"Team/Admin"},{"id":"d","name":"Unused"}],
        "items":[
            {"type":2,"name":"Placed","collectionIds":[null,"c"]},
            {"type":2,"name":"Unassigned","collectionIds":[null]},
            {"type":2,"name":"Multiple","collectionIds":["missing","c","d"]},
            {"type":2,"name":"Missing","collectionIds":["missing"]},
            {"type":2,"name":"Both","folderId":"f","collectionIds":["c"]}
        ]}"#,
    );
    let plan = read_export(&path, ImportFormat::BitwardenJson, None).expect("read");
    assert_eq!(entry(&plan, "Placed").group_path, ["Team", "Admin"]);
    assert!(entry(&plan, "Unassigned").group_path.is_empty());
    assert_eq!(entry(&plan, "Multiple").group_path, ["Team", "Admin"]);
    assert!(entry(&plan, "Missing").group_path.is_empty());
    assert_eq!(entry(&plan, "Both").group_path, ["Folder"]);
    assert!(plan.groups.contains(&vec!["Unused".into()]));
    for (title, note) in [
        ("Multiple", "only the first"),
        ("Missing", "missing"),
        ("Both", "memberships were omitted"),
    ] {
        assert!(plan.warnings.iter().any(|w| w.contains(title) && w.contains(note)));
    }
    assert_eq!(plan.warnings.len(), 3);
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn additional_urls_archived_state_and_colliding_fields_survive_save_and_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "urls.json",
        br#"{"items":[{"type":1,"name":"Bitwarden URLs",
       "login":{"uris":[{"uri":"https://one.example"},{"uri":"https://two.example"},{"uri":"https://three.example"}]},
       "fields":[{"name":"KP2A_URL_1","type":1,"value":"stored custom value"}]}]}"#,
    );
    let archive = dir.path().join("archived.1pux");
    zip_file(&archive, &[("export.data", br#"{"accounts":[{"attrs":{"name":"A"},"vaults":[{"attrs":{"name":"V"},"items":[{
        "state":"archived","categoryUuid":"001","overview":{"title":"1PUX URLs","url":"https://one.example",
        "urls":[{"url":"https://one.example"},{"url":"https://two.example"},{"url":"https://three.example"}],"tags":["Work"]},
        "details":{"loginFields":[{"name":"KP2A_URL_1","fieldType":"P","value":"stored custom value"}]}}]}]}]}"#)]);
    let mut service = new_vault(dir.path());
    let root = tree(&mut service).id;
    for (source, format) in [
        (path, ImportFormat::BitwardenJson),
        (archive, ImportFormat::OnePassword1pux),
    ] {
        let plan = read_export(&source, format, None).expect("parse");
        service.import(&plan, root).expect("apply");
    }
    service.execute(Command::Save).expect("save");
    let path = service.path().to_path_buf();
    service.lock();
    let mut service = VaultService::unlock(&path, Credentials::password(password("ov-import-pw"))).expect("reopen");
    for title in ["Bitwarden URLs", "1PUX URLs"] {
        let entry = by_title(&mut service, title);
        assert_eq!(entry.summary.url, "https://one.example");
        for (name, value, protected) in [
            ("KP2A_URL_1", "https://two.example", false),
            ("KP2A_URL_2", "https://three.example", false),
            ("Imported KP2A_URL_1", "stored custom value", true),
        ] {
            let field = entry.custom_fields.iter().find(|f| f.name == name).expect("attribute");
            assert_eq!((field.value.as_str(), field.protected), (value, protected));
        }
    }
    let archived = by_title(&mut service, "1PUX URLs");
    assert!(archived.summary.tags.contains(&"Archived".into()) && archived.summary.tags.contains(&"Work".into()));
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[test]
fn excess_declared_groups_are_refused_even_without_any_items() {
    let dir = tempfile::tempdir().expect("tempdir");
    let groups = vec!["{}"; 100_001].join(",");
    let path = write(
        dir.path(),
        "groups.json",
        format!(r#"{{"items":[],"folders":[{groups}]}}"#).as_bytes(),
    );
    assert!(matches!(
        read_export(&path, ImportFormat::BitwardenJson, None),
        Err(ImportError::TooLarge(_))
    ));
    let archive = dir.path().join("accounts.1pux");
    let data = format!(r#"{{"accounts":[{groups}]}}"#);
    zip_file(&archive, &[("export.data", data.as_bytes())]);
    assert!(matches!(
        read_export(&archive, ImportFormat::OnePassword1pux, None),
        Err(ImportError::TooLarge(_))
    ));
}
