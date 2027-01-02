//! Tampered and damaged vault files: bit flips, truncation, trailing bytes and non-KDBX input must
//! all fail to unlock, never panic, and never put a password or entry value into an error.
//!
//! What the format lets us tell apart:
//! - KDBX 4.x authenticates the header (SHA-256 plus HMAC keyed from the master key) and every
//!   payload block (HMAC per block). The HMAC key comes from the credentials, so a wrong password
//!   and a damaged header or block are indistinguishable until the HMAC check fails: both surface
//!   as `WrongPassword`. Damage that breaks parsing before any key check (signature, version,
//!   header field framing, truncation) is reported as `Corrupt` or `UnsupportedFormat`.
//! - KDBX 3.1 has no header MAC. The only check is the decrypted "stream start bytes" marker, so
//!   a wrong key and any damage that changes the key or the first cipher block are again
//!   `WrongPassword`; damage further in shows up as a decrypt, hash-block or XML error.
//!
//! The tests therefore assert "an error, never a vault" for every case, and pin the error class
//! only where the format allows a distinction (not-a-vault input, truncation to nothing).
//! @see docs/specs/110-kdbx-storage/spec.md [FR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-OVR]

mod common;

use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use oxidevault_core::{Command, Credentials, Outcome, SearchScope, UnlockError, Vault, VaultService};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

const FIXTURES: [&str; 3] = ["interop-sample.kdbx", "kdbx40-sample.kdbx", "kdbx31-minimal.kdbx"];

/// Byte offsets of the regions worth damaging.
struct Layout {
    /// First byte after the outer header (the end-of-header field included).
    header_end: usize,
    major: u16,
    /// (field id, offset of the field's data) in file order.
    fields: Vec<(u8, usize)>,
}

impl Layout {
    fn field_data(&self, id: u8) -> usize {
        self.fields
            .iter()
            .find(|(i, _)| *i == id)
            .expect("header field present")
            .1
    }
}

fn layout(bytes: &[u8]) -> Layout {
    let major = u16::from_le_bytes([bytes[10], bytes[11]]);
    let len_width = if major >= 4 { 4 } else { 2 };
    let mut pos = 12;
    let mut fields = Vec::new();
    loop {
        let id = bytes[pos];
        let len_bytes = &bytes[pos + 1..pos + 1 + len_width];
        let len = len_bytes
            .iter()
            .rev()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        fields.push((id, pos + 1 + len_width));
        pos += 1 + len_width + len;
        if id == 0 {
            return Layout {
                header_end: pos,
                major,
                fields,
            };
        }
    }
}

/// Result of one unlock attempt; a panic is a distinct, failing outcome.
enum Attempt {
    Opened,
    Failed(UnlockError),
    Panicked,
}

impl Attempt {
    fn is_failed(&self) -> bool {
        matches!(self, Attempt::Failed(_))
    }
}

fn attempt(path: &Path) -> Attempt {
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        Vault::unlock(path, password(FIXTURE_PASSWORD)).map(|_| ())
    }));
    match result {
        Ok(Ok(())) => Attempt::Opened,
        Ok(Err(e)) => Attempt::Failed(e),
        Err(_) => Attempt::Panicked,
    }
}

/// Entry text and the password that must never appear in an error message.
fn secrets_of(name: &str) -> &'static [String] {
    static CACHE: Mutex<Vec<(String, &'static [String])>> = Mutex::new(Vec::new());
    let mut cache = CACHE.lock().expect("secrets cache");
    if let Some((_, found)) = cache.iter().find(|(n, _)| n == name) {
        return found;
    }
    let leaked: &'static [String] = Box::leak(read_secrets(name).into_boxed_slice());
    cache.push((name.to_string(), leaked));
    leaked
}

fn read_secrets(name: &str) -> Vec<String> {
    let mut service = VaultService::unlock(&fixture(name), Credentials::password(password(FIXTURE_PASSWORD)))
        .expect("unlock fixture");
    let Outcome::Entries(entries) = service
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    else {
        panic!("expected entries");
    };
    let mut secrets = vec![FIXTURE_PASSWORD.to_string()];
    for summary in entries {
        let Outcome::Entry(detail) = service.execute(Command::Entry(summary.id)).expect("entry") else {
            panic!("expected entry");
        };
        secrets.extend([
            summary.title.clone(),
            summary.username.clone(),
            summary.url.clone(),
            detail.password.to_string(),
            detail.notes.clone(),
        ]);
    }
    // Very short values would match ordinary words in a message.
    secrets.retain(|s| s.len() >= 5);
    secrets
}

/// Damage a scratch copy of `name` with `damage`, then require a clean, leak-free failure.
/// Returns the error so callers can pin its class where the format allows.
fn expect_rejected(name: &str, label: &str, damage: impl FnOnce(&mut Vec<u8>)) -> UnlockError {
    let (_dir, path) = scratch_copy(name);
    let mut bytes = fs::read(&path).expect("read copy");
    damage(&mut bytes);
    fs::write(&path, &bytes).expect("write damaged copy");

    match attempt(&path) {
        Attempt::Opened => panic!("{name} [{label}]: damaged file unlocked"),
        Attempt::Panicked => panic!("{name} [{label}]: unlock panicked"),
        Attempt::Failed(e) => {
            let text = format!("{e} || {e:?}");
            for secret in secrets_of(name) {
                assert!(
                    !text.contains(secret.as_str()),
                    "{name} [{label}]: error leaks a secret: {text}"
                );
            }
            e
        }
    }
}

fn flip(bytes: &mut [u8], offset: usize, bit: u8) {
    bytes[offset] ^= 1 << bit;
}

/// Offsets for one fixture: (label, offset). Regions that do not exist in 3.1 are omitted.
fn flip_targets(bytes: &[u8]) -> Vec<(&'static str, usize)> {
    let l = layout(bytes);
    let mut targets = vec![("signature", 3), ("major version", 10), ("first header field", 12)];
    if l.major >= 4 {
        targets.extend([
            ("last header byte", l.header_end - 1),
            ("mid header", 12 + (l.header_end - 12) / 2),
            ("header sha256 first byte", l.header_end),
            ("header sha256 last byte", l.header_end + 31),
            ("header hmac first byte", l.header_end + 32),
            ("header hmac last byte", l.header_end + 63),
            ("block 0 tag first byte", l.header_end + 64),
            ("block 0 tag last byte", l.header_end + 95),
            ("block 0 size", l.header_end + 96),
            ("payload first byte", l.header_end + 100),
            (
                "payload middle",
                l.header_end + 100 + (bytes.len() - l.header_end - 100) / 2,
            ),
        ]);
    } else {
        // The 3.1 end-of-header filler (CR LF CR LF) is ignored; see
        // `kdbx31_header_bytes_without_meaning_are_not_authenticated`.
        // Field 4 is the master seed, 5 the transform seed. The transform rounds (field 6) are
        // left out here on purpose; see `kdbx31_transform_rounds_flip_must_not_hang`.
        targets.extend([
            ("master seed", l.field_data(4)),
            ("transform seed", l.field_data(5)),
            ("payload first byte (stream start bytes)", l.header_end),
            ("payload second block", l.header_end + 16),
            ("payload middle", l.header_end + (bytes.len() - l.header_end) / 2),
        ]);
    }
    targets.push(("last file byte", bytes.len() - 1));
    targets
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx31_transform_rounds_flip_must_not_hang() {
    // TransformRounds is a u64 in header field 6 and nothing authenticates it. Flipping bit 0 of
    // its sixth byte adds 2^40 rounds, which would run effectively forever; unlock refuses the
    // cost before deriving anything.
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut bytes = fs::read(&path).expect("read copy");
    let offset = layout(&bytes).field_data(6) + 5;
    flip(&mut bytes, offset, 0);
    fs::write(&path, &bytes).expect("write damaged copy");

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(attempt(&path).is_failed());
    });
    let finished = rx.recv_timeout(Duration::from_secs(20));
    assert_eq!(finished, Ok(true), "unlock did not finish within 20 s");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx4_absurd_argon2_cost_is_refused_before_any_work() {
    // The KDF parameters are covered only by an unkeyed hash until the key is derived, so a
    // crafted file could ask for any cost. Raise the Argon2 iteration count (`I`, a u64 in the
    // KDF dictionary) to 2^40 and check unlock refuses instead of starting the derivation.
    let (_dir, path) = scratch_copy("kdbx40-sample.kdbx");
    let mut bytes = fs::read(&path).expect("read copy");
    let key = [0x05, 1, 0, 0, 0, b'I', 8, 0, 0, 0];
    let at = bytes
        .windows(key.len())
        .position(|w| w == key)
        .expect("Argon2 iterations item");
    bytes[at + key.len() + 5] = 1;
    fs::write(&path, &bytes).expect("write damaged copy");

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(matches!(
            Vault::unlock(&path, password(FIXTURE_PASSWORD)),
            Err(UnlockError::KdfTooCostly)
        ));
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(20)),
        Ok(true),
        "expected a prompt refusal"
    );
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn bit_flips_never_unlock() {
    for name in FIXTURES {
        let original = fs::read(fixture(name)).expect("read fixture");
        for (label, offset) in flip_targets(&original) {
            expect_rejected(name, &format!("{label} @{offset}"), |b| flip(b, offset, 0));
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn bit_flips_in_authenticated_kdbx4_regions_read_as_wrong_password_or_corrupt() {
    // Header, header MAC, block tag and payload all feed an HMAC keyed by the credentials, so the
    // only honest answer is "wrong password or key file" (or Corrupt when parsing fails first).
    for name in ["interop-sample.kdbx", "kdbx40-sample.kdbx"] {
        let original = fs::read(fixture(name)).expect("read fixture");
        let l = layout(&original);
        for (label, offset) in [
            ("sha256", l.header_end + 5),
            ("hmac", l.header_end + 40),
            ("block tag", l.header_end + 70),
            ("payload", l.header_end + 120),
        ] {
            let e = expect_rejected(name, label, |b| flip(b, offset, 3));
            assert!(
                matches!(e, UnlockError::WrongPassword | UnlockError::Corrupt(_)),
                "{name} [{label}]: {e:?}"
            );
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn truncation_never_unlocks() {
    for name in FIXTURES {
        let original = fs::read(fixture(name)).expect("read fixture");
        let l = layout(&original);
        let len = original.len();
        let mut cuts = vec![
            ("empty file", 0),
            ("one byte", 1),
            ("inside signature", 5),
            ("signature only", 8),
            ("inside version", 10),
            ("start of header fields", 12),
            ("mid header", 12 + (l.header_end - 12) / 2),
            ("header end", l.header_end),
            ("mid payload", l.header_end + (len - l.header_end) / 2),
            ("last byte missing", len - 1),
        ];
        if l.major >= 4 {
            cuts.extend([
                ("inside header sha256", l.header_end + 10),
                ("inside header hmac", l.header_end + 50),
                ("inside first block tag", l.header_end + 80),
                ("inside first block size", l.header_end + 98),
            ]);
        }
        for (label, cut) in cuts {
            expect_rejected(name, &format!("{label} cut at {cut}"), |b| b.truncate(cut));
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn empty_and_tiny_files_are_not_a_wrong_password() {
    for name in FIXTURES {
        for cut in [0usize, 1, 5, 11] {
            let e = expect_rejected(name, &format!("cut at {cut}"), |b| b.truncate(cut));
            assert!(
                matches!(
                    e,
                    UnlockError::Corrupt(_)
                        | UnlockError::LegacyUnlockFailed
                        | UnlockError::UnsupportedFormat(_)
                        | UnlockError::Io { .. }
                ),
                "{name} cut at {cut}: {e:?}"
            );
        }
    }
}

/// Bytes appended after the end of the encrypted payload.
fn extras() -> [(&'static str, Vec<u8>); 3] {
    [
        ("one zero byte", vec![0u8]),
        ("sixteen 0xff bytes", vec![0xff; 16]),
        ("4 KiB of pattern", (0..4096u32).map(|i| (i % 251) as u8).collect()),
    ]
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn trailing_bytes_on_kdbx31_never_unlock() {
    // The 3.1 payload is one padded cipher stream, so extra bytes break decryption.
    for (label, extra) in extras() {
        expect_rejected("kdbx31-minimal.kdbx", label, |b| b.extend_from_slice(&extra));
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn trailing_bytes_after_kdbx4_terminator_are_ignored() {
    // Finding: KDBX 4 ends at the zero-length terminating HMAC block and the reader (`keepass`
    // crate) never looks past it, so appended bytes sit outside every authenticated region and
    // the vault still unlocks. The decrypted content is untouched, so this is not a way to alter
    // data, but a save rewrites the file and silently drops the extra bytes.
    for name in ["interop-sample.kdbx", "kdbx40-sample.kdbx"] {
        for (label, extra) in extras() {
            let (_dir, path) = scratch_copy(name);
            let mut bytes = fs::read(&path).expect("read copy");
            bytes.extend_from_slice(&extra);
            fs::write(&path, &bytes).expect("write damaged copy");
            assert!(matches!(attempt(&path), Attempt::Opened), "{name} [{label}]");
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx31_header_bytes_without_meaning_are_not_authenticated() {
    // KDBX 4 covers the whole header (signature, version, filler) in the header hash and HMAC.
    // KDBX 3.1 has no header MAC and the reader ignores the minor version and the end-of-header
    // filler, so flipping those still unlocks. No data is affected: they carry no meaning.
    let original = fs::read(fixture("kdbx31-minimal.kdbx")).expect("read fixture");
    let filler = layout(&original).header_end - 1;
    for offset in [8usize, 9, filler] {
        let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
        let mut bytes = original.clone();
        flip(&mut bytes, offset, 0);
        fs::write(&path, &bytes).expect("write damaged copy");
        assert!(matches!(attempt(&path), Attempt::Opened), "kdbx31 byte {offset}");
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx4_minor_version_and_header_filler_are_authenticated() {
    for name in ["interop-sample.kdbx", "kdbx40-sample.kdbx"] {
        let original = fs::read(fixture(name)).expect("read fixture");
        let last_header_byte = layout(&original).header_end - 1;
        for offset in [8usize, 9, last_header_byte] {
            expect_rejected(name, &format!("byte {offset}"), |b| flip(b, offset, 0));
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn non_kdbx_input_is_rejected_as_not_a_vault() {
    let pseudo_random: Vec<u8> = (0..8192u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let cases: [(&str, Vec<u8>); 4] = [
        ("random-looking bytes", pseudo_random),
        (
            "plain text",
            b"this is not a vault, just a note about groceries\n".repeat(20),
        ),
        ("zero bytes", vec![0u8; 4096]),
        ("xml", b"<?xml version=\"1.0\"?><KeePassFile></KeePassFile>".to_vec()),
    ];
    for (label, content) in cases {
        let e = expect_rejected("kdbx40-sample.kdbx", label, |b| *b = content.clone());
        assert!(
            matches!(e, UnlockError::Corrupt(_) | UnlockError::UnsupportedFormat(_)),
            "{label}: {e:?}"
        );
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn right_signature_with_garbage_after_it_is_rejected() {
    // A file that passes the signature check but nothing else.
    for name in FIXTURES {
        expect_rejected(name, "signature then garbage", |b| {
            b.truncate(12);
            b.extend((0..512u32).map(|i| (i.wrapping_mul(97) >> 2) as u8));
        });
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn undamaged_fixtures_still_unlock() {
    // Guards the tests above: the harness must be able to succeed on an intact copy.
    for name in FIXTURES {
        let (_dir, path) = scratch_copy(name);
        assert!(matches!(attempt(&path), Attempt::Opened), "{name}");
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn wrong_password_on_intact_file_is_distinct_from_damage() {
    for name in FIXTURES {
        let (_dir, path) = scratch_copy(name);
        let err = Vault::unlock(&path, password("not-the-password")).expect_err("must fail");
        if layout(&fs::read(&path).expect("read copy")).major >= 4 {
            assert!(matches!(err, UnlockError::WrongPassword), "{name}: {err:?}");
        } else {
            // KDBX 3 cannot reliably distinguish a wrong key from corrupted ciphertext.
            assert!(matches!(err, UnlockError::LegacyUnlockFailed), "{name}: {err:?}");
        }
    }
}
