//! Compatibility corpus: vaults with Argon2id, with AES-KDF on KDBX 4, with a large binary
//! attachment and with emoji, right-to-left, combining and multi-line text. Each is opened, checked,
//! edited, saved and reopened without losing anything.
//!
//! The 8 MiB attachment vault is built in a temp dir at test time; only small vaults are committed.
//! `crates/oxidevault-core/tests/support/interop-roundtrip.sh` opens the same kinds of vaults with `keepassxc-cli`.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-OVR]

mod common;

use std::fs;
use std::path::Path;

use keepass::config::OuterCipherConfig;
use keepass::{Database, DatabaseKey};

use oxidevault_core::{
    Command, Credentials, CustomField, EntryEdit, EntryId, GroupNode, KdfSettings, Outcome, SearchScope, VaultService,
};
use sha2::{Digest, Sha256};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

const ATTACHMENT_SIZE: usize = 8 * 1024 * 1024;

/// One expected entry. Text uses `\u{..}` escapes so editors can't normalise it.
struct Expected {
    group: &'static [&'static str],
    title: &'static str,
    username: &'static str,
    password: &'static str,
    url: &'static str,
    notes: &'static str,
    tags: &'static [&'static str],
    fields: &'static [(&'static str, &'static str, bool)],
}

/// The content of `fixtures/xml/corpus-unicode.xml`, which `kdbx4-unicode.kdbx` was imported from.
const UNICODE: &[Expected] = &[
    Expected {
        group: &[],
        title: "Whitespace and CRLF",
        username: "  padded user  ",
        password: "  spaced password  ",
        url: "",
        notes: "windows\r\nline endings\r\nand a tab\there\n\ntrailing blank line\n",
        tags: &[],
        fields: &[("Multi", "one\ntwo\r\nthree", false)],
    },
    Expected {
        group: &["\u{c9}moji \u{1F510} Group"],
        title: "\u{1F510} Emoji Login \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
        username: "user\u{1F642}@example.test",
        password: "p\u{e4}\u{1F511}ss\u{301}w\u{f6}rd\u{2713}",
        url: "https://emoji.example.test/\u{2603}",
        notes: "Line one \u{1F389}\nLine two\n\nLine four after a blank line\n\u{1F1E9}\u{1F1EA} flag, \u{1F44D}\u{1F3FD} skin tone",
        tags: &["\u{1F510}secure", "\u{1F389}party"],
        fields: &[
            ("\u{1F4A1} Idea", "multi\nline\ncustom value \u{1F680}", false),
            ("\u{1F512} Secret", "line A\nline B \u{1F92B}", true),
        ],
    },
    Expected {
        group: &["\u{645}\u{62C}\u{645}\u{648}\u{639}\u{629} \u{639}\u{631}\u{628}\u{64A}\u{629}"],
        title: "\u{62D}\u{633}\u{627}\u{628} \u{627}\u{644}\u{628}\u{646}\u{643}",
        username: "\u{645}\u{633}\u{62A}\u{62E}\u{62F}\u{645}",
        password: "\u{643}\u{644}\u{645}\u{629}\u{627}\u{644}\u{633}\u{631}\u{661}\u{662}\u{663}",
        url: "",
        notes: "\u{627}\u{644}\u{633}\u{637}\u{631} \u{627}\u{644}\u{623}\u{648}\u{644}\n\u{627}\u{644}\u{633}\u{637}\u{631} \u{627}\u{644}\u{62B}\u{627}\u{646}\u{64A} \u{661}\u{662}\u{663}",
        tags: &["\u{639}\u{631}\u{628}\u{64A}", "\u{628}\u{646}\u{643}"],
        fields: &[
            (
                "\u{645}\u{644}\u{627}\u{62D}\u{638}\u{629}",
                "\u{642}\u{64A}\u{645}\u{629}\n\u{645}\u{62A}\u{639}\u{62F}\u{62F}\u{629} \u{627}\u{644}\u{623}\u{633}\u{637}\u{631}",
                false,
            ),
            ("\u{631}\u{645}\u{632}", "\u{633}\u{631}\u{64A}\u{661}", true),
        ],
    },
    Expected {
        group: &["\u{5E7}\u{5D1}\u{5D5}\u{5E6}\u{5D4} \u{5E2}\u{5D1}\u{5E8}\u{5D9}\u{5EA}"],
        title: "\u{5D7}\u{5E9}\u{5D1}\u{5D5}\u{5DF} \u{5D1}\u{5E0}\u{5E7}",
        username: "\u{5DE}\u{5E9}\u{5EA}\u{5DE}\u{5E9}",
        password: "\u{5E1}\u{5D9}\u{5E1}\u{5DE}\u{5D4}\u{5E9}\u{5DC}\u{5D5}\u{5DD}\u{5E7}\u{5E9}\u{5D4}",
        url: "",
        notes: "\u{5E9}\u{5D5}\u{5E8}\u{5D4} \u{5E8}\u{5D0}\u{5E9}\u{5D5}\u{5E0}\u{5D4}\n\u{5E9}\u{5D5}\u{5E8}\u{5D4} \u{5E9}\u{5E0}\u{5D9}\u{5D9}\u{5D4}",
        tags: &["\u{5E2}\u{5D1}\u{5E8}\u{5D9}\u{5EA}", "\u{5D1}\u{5E0}\u{5E7}"],
        fields: &[(
            "\u{5D4}\u{5E2}\u{5E8}\u{5D4}",
            "\u{5E2}\u{5E8}\u{5DA}\n\u{5E8}\u{5D1} \u{5E9}\u{5D5}\u{5E8}\u{5D5}\u{5EA}",
            false,
        )],
    },
    Expected {
        group: &["\u{5E7}\u{5D1}\u{5D5}\u{5E6}\u{5D4} \u{5E2}\u{5D1}\u{5E8}\u{5D9}\u{5EA}"],
        title: "Mixed \u{200F}\u{5E9}\u{5DC}\u{5D5}\u{5DD}\u{200E} and \u{645}\u{631}\u{62D}\u{628}\u{627} bidi",
        username: "bidi.user \u{200F}\u{5E9}\u{5DD}\u{200E}",
        password: "bidi-\u{202E}pass\u{202C}-1",
        url: "",
        notes: "LTR text, \u{200F}\u{5D0}\u{5D7}\u{5D3}\u{5E9}\u{5E0}\u{5D9}\u{5D9}\u{5DD}\u{200E}, 123 \u{661}\u{662}\u{663}\nsecond line",
        tags: &[],
        fields: &[],
    },
    Expected {
        group: &["Cafe\u{301} Combining"],
        title: "Cafe\u{301} decomposed",
        username: "n\u{303}u\u{308}ser",
        password: "pa\u{30A}ss\u{323}\u{307}word",
        url: "",
        notes: "Decomposed: e\u{301} a\u{308} o\u{302}\nPrecomposed: \u{e9} \u{e4} \u{f4}\nStacked: s\u{323}\u{307} a\u{300}\u{301}",
        tags: &["re\u{301}sume\u{301}", "cafe\u{301}"],
        fields: &[("Cafe\u{301} field", "va\u{301}lue\nwith a second line", false)],
    },
    Expected {
        group: &["Cafe\u{301} Combining"],
        title: "Caf\u{e9} precomposed",
        username: "n\u{fc}ser",
        password: "pa\u{e5}ss",
        url: "",
        notes: "",
        tags: &["caf\u{e9}"],
        fields: &[],
    },
];

/// A full copy of what a user sees in one entry. Attachments are (name, size, SHA-256 prefix).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    group: Vec<String>,
    title: String,
    username: String,
    password: String,
    url: String,
    notes: String,
    tags: Vec<String>,
    fields: Vec<(String, String, bool)>,
    attachments: Vec<(String, usize, String)>,
}

fn open(path: &Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

fn reopen(service: VaultService) -> VaultService {
    let path = service.path().to_path_buf();
    service.lock();
    open(&path)
}

fn run(service: &mut VaultService, command: Command) -> Outcome {
    service.execute(command).expect("command")
}

fn save(service: &mut VaultService) {
    assert!(matches!(run(service, Command::Save), Outcome::Saved));
}

fn sha_prefix(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Every entry in the vault (recycle bin included), sorted by group and title.
fn snapshot(service: &mut VaultService) -> Vec<Row> {
    let Outcome::Entries(list) = run(
        service,
        Command::List {
            scope: SearchScope::All,
            query: String::new(),
        },
    ) else {
        panic!("list")
    };
    let mut rows: Vec<Row> = list
        .into_iter()
        .map(|s| {
            let Outcome::Entry(d) = run(service, Command::Entry(s.id)) else {
                panic!("entry")
            };
            let attachments = d
                .attachments
                .iter()
                .map(|a| {
                    let Outcome::Bytes(bytes) = run(
                        service,
                        Command::ReadAttachment {
                            id: s.id,
                            name: a.name.clone(),
                        },
                    ) else {
                        panic!("bytes")
                    };
                    (a.name.clone(), a.size, sha_prefix(&bytes))
                })
                .collect();
            let mut tags = s.tags.clone();
            tags.sort();
            Row {
                group: s.group_path.clone(),
                title: s.title.clone(),
                username: s.username.clone(),
                password: d.password.to_string(),
                url: s.url.clone(),
                notes: d.notes.clone(),
                tags,
                fields: d
                    .custom_fields
                    .iter()
                    .map(|f| (f.name.clone(), f.value.to_string(), f.protected))
                    .collect(),
                attachments,
            }
        })
        .collect();
    rows.sort_by(|a, b| (&a.group, &a.title).cmp(&(&b.group, &b.title)));
    rows
}

fn find<'a>(rows: &'a [Row], title: &str) -> &'a Row {
    rows.iter().find(|r| r.title == title).expect("entry present")
}

fn group_names(node: &GroupNode, out: &mut Vec<String>) {
    for child in &node.children {
        out.push(child.name.clone());
        group_names(child, out);
    }
}

fn all_group_names(service: &mut VaultService) -> Vec<String> {
    let Outcome::Tree(root) = run(service, Command::Tree) else {
        panic!("tree")
    };
    let mut names = Vec::new();
    group_names(&root, &mut names);
    names.sort();
    names
}

fn root_group(service: &mut VaultService) -> GroupNode {
    let Outcome::Tree(root) = run(service, Command::Tree) else {
        panic!("tree")
    };
    root
}

/// (major version, outer cipher id) read from the unencrypted file header.
fn header_info(path: &Path) -> (u16, [u8; 16]) {
    let bytes = fs::read(path).expect("read");
    let major = u16::from_le_bytes([bytes[10], bytes[11]]);
    let len_width = if major >= 4 { 4 } else { 2 };
    let mut pos = 12;
    loop {
        let id = bytes[pos];
        let len = bytes[pos + 1..pos + 1 + len_width]
            .iter()
            .rev()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        let data = &bytes[pos + 1 + len_width..pos + 1 + len_width + len];
        if id == 2 {
            return (major, data.try_into().expect("16-byte cipher id"));
        }
        assert_ne!(id, 0, "no cipher field in the header");
        pos += 1 + len_width + len;
    }
}

const CIPHER_AES256: [u8; 16] = [
    0x31, 0xc1, 0xf2, 0xe6, 0xbf, 0x71, 0x43, 0x50, 0xbe, 0x58, 0x05, 0x21, 0x6a, 0xfc, 0x5a, 0xff,
];

fn expected_rows(items: &[Expected]) -> Vec<Row> {
    let mut rows: Vec<Row> = items
        .iter()
        .map(|e| {
            let mut tags: Vec<String> = e.tags.iter().map(|t| (*t).to_string()).collect();
            tags.sort();
            Row {
                group: e.group.iter().map(|g| (*g).to_string()).collect(),
                title: e.title.into(),
                username: e.username.into(),
                password: e.password.into(),
                url: e.url.into(),
                notes: e.notes.into(),
                tags,
                fields: e
                    .fields
                    .iter()
                    .map(|(n, v, p)| ((*n).into(), (*v).into(), *p))
                    .collect(),
                attachments: Vec::new(),
            }
        })
        .collect();
    for row in &mut rows {
        row.fields.sort();
    }
    rows.sort_by(|a, b| (&a.group, &a.title).cmp(&(&b.group, &b.title)));
    rows
}

fn sorted_fields(mut rows: Vec<Row>) -> Vec<Row> {
    for row in &mut rows {
        row.fields.sort();
    }
    rows
}

fn scratch(name: &str) -> (tempfile::TempDir, VaultService) {
    let (dir, path) = scratch_copy(name);
    let service = open(&path);
    (dir, service)
}

/// Edit one entry, add one, save and reopen; every other row must be identical afterwards.
fn edit_save_reopen(name: &str, edited_title: &str) -> (tempfile::TempDir, VaultService) {
    let (dir, mut service) = scratch(name);
    let before = snapshot(&mut service);
    let id = entry_by_title(&mut service, edited_title);
    let Outcome::Entry(d) = run(&mut service, Command::Entry(id)) else {
        panic!("entry")
    };
    let mut edit = EntryEdit::from(&*d);
    edit.notes
        .push_str("\nAppended \u{1F4DD} \u{5E9}\u{5DC}\u{5D5}\u{5DD}\n");
    edit.custom_fields.push(CustomField {
        name: "Added \u{645}\u{631}\u{62D}\u{628}\u{627}".into(),
        value: oxidevault_core::SecretString::new("added\nvalue".into()),
        protected: true,
    });
    assert!(matches!(
        run(&mut service, Command::UpdateEntry { id, edit }),
        Outcome::Changed(true)
    ));
    let root = root_group(&mut service);
    let created = EntryEdit {
        title: "Added \u{1F600} Entry".into(),
        username: "new.user".into(),
        password: oxidevault_core::SecretString::new("new-\u{1F511}-pw".into()),
        tags: vec!["added".into()],
        ..EntryEdit::default()
    };
    run(
        &mut service,
        Command::CreateEntry {
            group: root.id,
            edit: created,
        },
    );
    save(&mut service);
    let mut service = reopen(service);
    let after = snapshot(&mut service);
    assert_eq!(after.len(), before.len() + 1, "one entry added, none lost");
    for row in &before {
        let now = find(&after, &row.title);
        if row.title == edited_title {
            assert!(now.notes.starts_with(&row.notes), "edited notes keep their old text");
            assert!(now.notes.ends_with("Appended \u{1F4DD} \u{5E9}\u{5DC}\u{5D5}\u{5DD}\n"));
            assert_eq!(now.fields.len(), row.fields.len() + 1);
            assert_eq!(
                Row {
                    notes: String::new(),
                    fields: Vec::new(),
                    ..now.clone()
                },
                Row {
                    notes: String::new(),
                    fields: Vec::new(),
                    ..row.clone()
                }
            );
        } else {
            assert_eq!(now, row, "untouched entry {:?} changed", row.title);
        }
    }
    assert_eq!(find(&after, "Added \u{1F600} Entry").password, "new-\u{1F511}-pw");
    (dir, service)
}

fn entry_by_title(service: &mut VaultService, title: &str) -> EntryId {
    let Outcome::Entries(list) = run(
        service,
        Command::List {
            scope: SearchScope::All,
            query: String::new(),
        },
    ) else {
        panic!("list")
    };
    list.iter().find(|e| e.title == title).expect("entry").id
}

// ---- Argon2id ----

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn argon2id_vault_opens_with_expected_kdf_and_content() {
    let path = fixture("kdbx4-argon2id.kdbx");
    let (major, cipher) = header_info(&path);
    assert_eq!(major, 4);
    assert_eq!(cipher, CIPHER_AES256);
    let mut service = open(&path);
    assert!(service.is_writable());
    assert_eq!(
        service.settings().kdf,
        KdfSettings::Argon2id {
            iterations: 2,
            memory_kib: 8192,
            parallelism: 2
        }
    );
    let rows = snapshot(&mut service);
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Argon2id Login", "KeePassXC Added", "Work Login"]);
    let login = find(&rows, "Argon2id Login");
    assert_eq!(login.username, "harriet");
    assert_eq!(login.password, "corpus-argon2id-secret");
    assert_eq!(login.tags, ["argon2id", "corpus"]);
    assert_eq!(login.fields, [("Region".into(), "argon2id-field-value".into(), false)]);
    assert_eq!(find(&rows, "Work Login").group, ["Work"]);
    assert_eq!(find(&rows, "KeePassXC Added").password, "kpxc-added-secret");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn argon2id_vault_survives_edit_save_reopen_with_same_kdf() {
    let (_dir, mut service) = edit_save_reopen("kdbx4-argon2id.kdbx", "Argon2id Login");
    assert_eq!(
        service.settings().kdf,
        KdfSettings::Argon2id {
            iterations: 2,
            memory_kib: 8192,
            parallelism: 2
        }
    );
    assert_eq!(header_info(service.path()).0, 4);
    assert_eq!(snapshot(&mut service).len(), 4);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn keepassxc_cipher_fixtures_keep_their_cipher_and_kdf_after_save() {
    for (name, cipher) in [
        ("kdbx4-keepassxc-chacha20.kdbx", OuterCipherConfig::ChaCha20),
        ("kdbx4-keepassxc-twofish.kdbx", OuterCipherConfig::Twofish),
        ("kdbx4-keepassxc-argon2id.kdbx", OuterCipherConfig::AES256),
    ] {
        let (_dir, mut service) = edit_save_reopen(name, "Argon2id Login");
        assert_eq!(
            service.settings().kdf,
            KdfSettings::Argon2id {
                iterations: 2,
                memory_kib: 8192,
                parallelism: 2,
            },
            "{name}"
        );
        let read_cipher = |path: &Path| {
            let bytes = fs::read(path).expect("read fixture");
            Database::parse(&bytes, DatabaseKey::new().with_password(FIXTURE_PASSWORD))
                .expect("parse fixture")
                .config
                .outer_cipher_config
        };
        assert_eq!(read_cipher(&fixture(name)), cipher, "{name}");
        assert_eq!(read_cipher(service.path()), cipher, "{name}");
        assert_eq!(
            find(&snapshot(&mut service), "KeePassXC Fixture Entry").password,
            "synthetic-cli-entry"
        );
    }
}

// ---- AES-KDF on KDBX 4 ----

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn aes_kdf_vault_on_kdbx4_opens_with_expected_kdf_and_content() {
    let path = fixture("kdbx4-aes.kdbx");
    let (major, cipher) = header_info(&path);
    assert_eq!(major, 4);
    assert_eq!(cipher, CIPHER_AES256);
    let mut service = open(&path);
    assert!(service.is_writable(), "KDBX 4 with AES-KDF is writable");
    assert!(matches!(service.settings().kdf, KdfSettings::AesKdf { rounds } if rounds > 1_000_000));
    let rows = snapshot(&mut service);
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Plain Login", "Second Login", "Team Wiki"]);
    let login = find(&rows, "Plain Login");
    assert_eq!(login.notes, "First line\nSecond line");
    assert_eq!(login.tags, ["plain", "sample"]);
    assert_eq!(
        login.fields,
        [
            ("Recovery code".to_string(), "aes-recovery-0001".to_string(), true),
            ("Region".to_string(), "eu-west".to_string(), false)
        ]
    );
    assert_eq!(find(&rows, "Team Wiki").group, ["Team"]);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn aes_kdf_vault_survives_edit_save_reopen_with_same_kdf() {
    let path = fixture("kdbx4-aes.kdbx");
    let KdfSettings::AesKdf { rounds } = open(&path).settings().kdf else {
        panic!("expected AES-KDF")
    };
    let (_dir, mut service) = edit_save_reopen("kdbx4-aes.kdbx", "Plain Login");
    assert_eq!(service.settings().kdf, KdfSettings::AesKdf { rounds });
    assert_eq!(header_info(service.path()).0, 4);
    assert_eq!(snapshot(&mut service).len(), 4);
}

// ---- emoji, right-to-left, combining and multi-line text ----

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn unicode_vault_reads_every_value_exactly() {
    let (_dir, mut service) = scratch("kdbx4-unicode.kdbx");
    assert!(service.is_writable());
    assert_eq!(header_info(service.path()).0, 4);
    let mut rows = snapshot(&mut service);
    // KeePassXC's XML import stores CRLF as LF (checked: the fixture holds LF only), so compare
    // line endings folded here. The OxideVault-written test below keeps CRLF exactly.
    let mut expected = expected_rows(UNICODE);
    for row in rows.iter_mut().chain(expected.iter_mut()) {
        row.notes = row.notes.replace("\r\n", "\n");
        for field in &mut row.fields {
            field.1 = field.1.replace("\r\n", "\n");
        }
    }
    assert_eq!(sorted_fields(rows), expected);
    let mut names = all_group_names(&mut service);
    names.sort();
    let mut want: Vec<String> = UNICODE
        .iter()
        .flat_map(|e| e.group.iter().map(|g| (*g).to_string()))
        .collect();
    want.sort();
    want.dedup();
    assert_eq!(names, want);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn unicode_vault_survives_edit_save_reopen() {
    let (_dir, mut service) = edit_save_reopen(
        "kdbx4-unicode.kdbx",
        "\u{1F510} Emoji Login \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
    );
    let rows = snapshot(&mut service);
    // Decomposed and precomposed spellings stay two different entries.
    assert_ne!(
        find(&rows, "Cafe\u{301} decomposed").title,
        find(&rows, "Caf\u{e9} precomposed").title
    );
    assert_eq!(rows.len(), UNICODE.len() + 1);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn unicode_vault_written_by_oxidevault_reads_back_exactly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("unicode-ov.kdbx");
    let mut service = VaultService::create(
        &path,
        Credentials::password(password(FIXTURE_PASSWORD)),
        "Unicode \u{1F510}",
    )
    .expect("create");
    for e in UNICODE {
        let mut group = root_group(&mut service).id;
        for name in e.group {
            let root = root_group(&mut service);
            group = match root.children.iter().find(|c| c.name == *name) {
                Some(existing) => existing.id,
                None => {
                    let Outcome::GroupCreated(id) = run(
                        &mut service,
                        Command::CreateGroup {
                            parent: group,
                            name: (*name).into(),
                        },
                    ) else {
                        panic!("group")
                    };
                    id
                }
            };
        }
        let edit = EntryEdit {
            title: e.title.into(),
            username: e.username.into(),
            password: oxidevault_core::SecretString::new(e.password.into()),
            url: e.url.into(),
            notes: e.notes.into(),
            custom_fields: e
                .fields
                .iter()
                .map(|(n, v, p)| CustomField {
                    name: (*n).into(),
                    value: oxidevault_core::SecretString::new((*v).into()),
                    protected: *p,
                })
                .collect(),
            tags: e.tags.iter().map(|t| (*t).to_string()).collect(),
            ..EntryEdit::default()
        };
        run(&mut service, Command::CreateEntry { group, edit });
    }
    save(&mut service);
    let mut service = reopen(service);
    assert_eq!(service.name(), "Unicode \u{1F510}");
    assert_eq!(sorted_fields(snapshot(&mut service)), expected_rows(UNICODE));
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn unicode_vault_keeps_its_content_when_the_kdf_changes() {
    let (_dir, mut service) = scratch("kdbx4-unicode.kdbx");
    let before = snapshot(&mut service);
    let mut settings = service.settings();
    settings.kdf = KdfSettings::Argon2id {
        iterations: 2,
        memory_kib: 8192,
        parallelism: 2,
    };
    assert!(service.set_settings(&settings).expect("set kdf"));
    save(&mut service);
    let mut service = reopen(service);
    assert_eq!(service.settings().kdf, settings.kdf);
    assert_eq!(snapshot(&mut service), before);
    // And back to AES-KDF.
    let mut settings = service.settings();
    settings.kdf = KdfSettings::AesKdf { rounds: 20_000 };
    assert!(service.set_settings(&settings).expect("set kdf"));
    save(&mut service);
    let mut service = reopen(service);
    assert_eq!(service.settings().kdf, KdfSettings::AesKdf { rounds: 20_000 });
    assert_eq!(snapshot(&mut service), before);
}

// ---- large binary attachment (generated here; not committed) ----

/// 8 MiB of deterministic, incompressible-looking bytes covering every byte value.
fn large_attachment() -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut out = Vec::with_capacity(ATTACHMENT_SIZE);
    while out.len() < ATTACHMENT_SIZE {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(ATTACHMENT_SIZE);
    out
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn large_attachment_round_trips_byte_for_byte() {
    let data = large_attachment();
    let want = Sha256::digest(&data);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("large-attachment.kdbx");
    let mut service = VaultService::create(
        &path,
        Credentials::password(password(FIXTURE_PASSWORD)),
        "Large attachment",
    )
    .expect("create");
    let root = root_group(&mut service).id;
    let Outcome::Created(id) = run(
        &mut service,
        Command::CreateEntry {
            group: root,
            edit: EntryEdit {
                title: "Big File".into(),
                password: oxidevault_core::SecretString::new("big-secret".into()),
                ..EntryEdit::default()
            },
        },
    ) else {
        panic!("created")
    };
    run(
        &mut service,
        Command::AddAttachment {
            id,
            name: "random.bin".into(),
            data: data.clone(),
        },
    );
    save(&mut service);

    let mut service = reopen(service);
    let id = entry_by_title(&mut service, "Big File");
    let read = |service: &mut VaultService| {
        let Outcome::Bytes(bytes) = run(
            service,
            Command::ReadAttachment {
                id,
                name: "random.bin".into(),
            },
        ) else {
            panic!("bytes")
        };
        bytes
    };
    let bytes = read(&mut service);
    assert_eq!(bytes.len(), ATTACHMENT_SIZE);
    assert_eq!(Sha256::digest(&bytes), want, "attachment hash after save and reopen");

    // An unrelated edit, a second save and a second reopen keep it intact.
    let Outcome::Entry(d) = run(&mut service, Command::Entry(id)) else {
        panic!("entry")
    };
    assert_eq!(d.attachments.len(), 1);
    assert_eq!(d.attachments[0].size, ATTACHMENT_SIZE);
    let mut edit = EntryEdit::from(&*d);
    edit.notes = "edited after the attachment was stored \u{1F4CE}".into();
    run(&mut service, Command::UpdateEntry { id, edit });
    save(&mut service);
    let mut service = reopen(service);
    let id = entry_by_title(&mut service, "Big File");
    let Outcome::Bytes(again) = run(
        &mut service,
        Command::ReadAttachment {
            id,
            name: "random.bin".into(),
        },
    ) else {
        panic!("bytes")
    };
    assert_eq!(Sha256::digest(&again), want, "attachment hash after a second save");
    assert_eq!(bytes, data);
}
