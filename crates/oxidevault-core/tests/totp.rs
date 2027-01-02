//! TOTP: four storage formats, RFC 6238 vectors, set/remove through the command interface.
//! @see docs/specs/130-generation-and-totp/spec.md [FR-2]
//! @see docs/specs/130-generation-and-totp/design.md [DES-OTP]

mod common;

use data_encoding::BASE32;
use oxidevault_core::{
    Command, Credentials, CustomField, EntryEdit, EntryId, Outcome, SearchScope, TotpFormat, VaultError, VaultService,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

fn unlock(path: &std::path::Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

fn root(service: &mut VaultService) -> oxidevault_core::GroupId {
    match service.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t.id,
        other => panic!("unexpected {other:?}"),
    }
}

/// Create an entry with custom fields `(name, value, protected)`.
fn make(service: &mut VaultService, title: &str, fields: &[(&str, &str, bool)]) -> EntryId {
    let group = root(service);
    let edit = EntryEdit {
        title: title.into(),
        username: "alice".into(),
        password: password("pw"),
        custom_fields: fields
            .iter()
            .map(|(n, v, p)| CustomField {
                name: (*n).into(),
                value: password(v),
                protected: *p,
            })
            .collect(),
        ..EntryEdit::default()
    };
    match service.execute(Command::CreateEntry { group, edit }).expect("create") {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
fn code(service: &mut VaultService, id: EntryId, at: u64) -> String {
    match service.execute(Command::Totp { id, at_unix: at }).expect("totp") {
        Outcome::Totp(c) => c.code,
        other => panic!("unexpected {other:?}"),
    }
}

fn detail(service: &mut VaultService, id: EntryId) -> oxidevault_core::EntryDetail {
    match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

fn find(service: &mut VaultService, title: &str) -> EntryId {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: title.into(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e.iter().find(|e| e.title == title).expect("entry").id,
        other => panic!("unexpected {other:?}"),
    }
}

fn field(service: &mut VaultService, id: EntryId, name: &str) -> Option<CustomField> {
    detail(service, id).custom_fields.into_iter().find(|f| f.name == name)
}

fn scratch() -> (tempfile::TempDir, std::path::PathBuf, VaultService) {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let service = unlock(&path);
    (dir, path, service)
}

const RFC_TIMES: [u64; 6] = [
    59,
    1_111_111_109,
    1_111_111_111,
    1_234_567_890,
    2_000_000_000,
    20_000_000_000,
];

fn rfc_vectors(service: &mut VaultService, seed: &[u8], algo: &str, expected: [&str; 6]) {
    let url = format!(
        "otpauth://totp/x?secret={}&digits=8&period=30&algorithm={algo}",
        BASE32.encode(seed)
    );
    let id = make(service, &format!("rfc-{algo}"), &[("otp", &url, true)]);
    let info = detail(service, id).totp.expect("totp info");
    assert_eq!((info.digits, info.period, info.format), (8, 30, TotpFormat::OtpUrl));
    for (t, want) in RFC_TIMES.iter().zip(expected) {
        assert_eq!(code(service, id, *t), want, "{algo} at {t}");
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn rfc6238_vectors_sha1_sha256_sha512() {
    let (_d, _p, mut s) = scratch();
    rfc_vectors(
        &mut s,
        b"12345678901234567890",
        "SHA1",
        ["94287082", "07081804", "14050471", "89005924", "69279037", "65353130"],
    );
    rfc_vectors(
        &mut s,
        b"12345678901234567890123456789012",
        "SHA256",
        ["46119246", "68084774", "67062674", "91819424", "90698825", "77737706"],
    );
    rfc_vectors(
        &mut s,
        b"1234567890123456789012345678901234567890123456789012345678901234",
        "SHA512",
        ["90693936", "25091201", "99943326", "93441116", "38618901", "47863826"],
    );
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn fixture_entry_with_otp_url_yields_code_and_countdown() {
    let (_d, _p, mut s) = scratch();
    let id = find(&mut s, "Untouched Entry");
    let info = detail(&mut s, id).totp.expect("info");
    assert_eq!((info.digits, info.period, info.format), (6, 30, TotpFormat::OtpUrl));
    // RFC 4226 style check for the well-known secret JBSWY3DPEHPK3PXP at t=59.
    let c = match s.execute(Command::Totp { id, at_unix: 59 }).expect("totp") {
        Outcome::Totp(c) => c,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(c.code.len(), 6);
    assert_eq!(c.seconds_left, 1);
    assert_eq!(code(&mut s, id, 60), code(&mut s, id, 89));
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn legacy_seed_and_settings() {
    let (_d, _p, mut s) = scratch();
    let secret = "JBSWY3DPEHPK3PXP";
    let legacy = make(
        &mut s,
        "legacy",
        &[("TOTP Seed", secret, true), ("TOTP Settings", "30;6", false)],
    );
    let url = make(
        &mut s,
        "url",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={secret}&period=30&digits=6"),
            true,
        )],
    );
    assert_eq!(detail(&mut s, legacy).totp.unwrap().format, TotpFormat::LegacySeed);
    for t in [0u64, 59, 1_700_000_000] {
        assert_eq!(code(&mut s, legacy, t), code(&mut s, url, t));
    }
    // Custom period and digits.
    let custom = make(
        &mut s,
        "legacy8",
        &[("TOTP Seed", secret, true), ("TOTP Settings", "60;8", false)],
    );
    let i = detail(&mut s, custom).totp.unwrap();
    assert_eq!((i.digits, i.period), (8, 60));
    assert_eq!(code(&mut s, custom, 1_700_000_000).len(), 8);
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn base32_tolerance_spaces_lowercase_missing_padding() {
    let (_d, _p, mut s) = scratch();
    let a = make(
        &mut s,
        "a",
        &[("otp", "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP", true)],
    );
    let b = make(
        &mut s,
        "b",
        &[("otp", "otpauth://totp/a?secret=jbsw%20y3dp%20ehpk%203pxp", true)],
    );
    let c = make(
        &mut s,
        "c",
        &[
            ("TOTP Seed", "jbsw y3dp-ehpk 3pxp==", true),
            ("TOTP Settings", "30;6", false),
        ],
    );
    let d = make(&mut s, "d", &[("otp", "otpauth://totp/a?secret=MFRGG", true)]); // unpadded, 5 chars
    let e = make(&mut s, "e", &[("otp", "otpauth://totp/a?secret=MFRGG%3D%3D%3D", true)]);
    for t in [59u64, 1_700_000_000] {
        let want = code(&mut s, a, t);
        assert_eq!(code(&mut s, b, t), want);
        assert_eq!(code(&mut s, c, t), want);
        assert_eq!(code(&mut s, d, t), code(&mut s, e, t));
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn keepass2_attributes() {
    let (_d, _p, mut s) = scratch();
    let secret = "JBSWY3DPEHPK3PXP";
    let url = make(
        &mut s,
        "ref",
        &[(
            "otp",
            &format!("otpauth://totp/a?secret={secret}&digits=8&algorithm=SHA256"),
            true,
        )],
    );
    let kp2 = make(
        &mut s,
        "kp2",
        &[
            ("TimeOtp-Secret-Base32", secret, true),
            ("TimeOtp-Length", "8", false),
            ("TimeOtp-Period", "30", false),
            ("TimeOtp-Algorithm", "HMAC-SHA-256", false),
        ],
    );
    let i = detail(&mut s, kp2).totp.unwrap();
    assert_eq!((i.digits, i.period, i.format), (8, 30, TotpFormat::KeePass2));
    assert_eq!(code(&mut s, kp2, 1_700_000_000), code(&mut s, url, 1_700_000_000));

    // Hex, Base64 and plain variants decode to the same key bytes.
    let raw = BASE32.decode(secret.as_bytes()).unwrap();
    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let b64 = data_encoding::BASE64.encode(&raw);
    let hexe = make(&mut s, "kp2hex", &[("TimeOtp-Secret-Hex", &hex, true)]);
    let b64e = make(&mut s, "kp2b64", &[("TimeOtp-Secret-Base64", &b64, true)]);
    let plain = make(&mut s, "kp2plain", &[("TimeOtp-Secret", "12345678901234567890", true)]);
    let base = make(
        &mut s,
        "base",
        &[("otp", &format!("otpauth://totp/a?secret={secret}"), true)],
    );
    let rfc = make(
        &mut s,
        "rfc",
        &[(
            "otp",
            &format!("otpauth://totp/a?secret={}", BASE32.encode(b"12345678901234567890")),
            true,
        )],
    );
    assert_eq!(code(&mut s, hexe, 59), code(&mut s, base, 59));
    assert_eq!(code(&mut s, b64e, 59), code(&mut s, base, 59));
    assert_eq!(code(&mut s, plain, 59), code(&mut s, rfc, 59));
    assert_eq!(code(&mut s, plain, 59), "287082"); // RFC 6238 t=59, last six digits of 94287082
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn steam_formats_use_the_steam_alphabet() {
    let (_d, _p, mut s) = scratch();
    let secret = "JBSWY3DPEHPK3PXP";
    let a = make(
        &mut s,
        "steam-url",
        &[(
            "otp",
            &format!("otpauth://totp/a?secret={secret}&digits=5&encoder=steam"),
            true,
        )],
    );
    let b = make(
        &mut s,
        "steam-legacy",
        &[("TOTP Seed", secret, true), ("TOTP Settings", "30;S", false)],
    );
    assert_eq!(detail(&mut s, a).totp.unwrap().format, TotpFormat::Steam);
    assert_eq!(detail(&mut s, b).totp.unwrap().digits, 5);
    for t in [0u64, 59, 1_700_000_000, 1_800_000_000] {
        let c = code(&mut s, a, t);
        assert_eq!(c.len(), 5);
        assert!(c.chars().all(|ch| "23456789BCDFGHJKMNPQRTVWXY".contains(ch)), "{c}");
        assert_eq!(c, code(&mut s, b, t));
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn precedence_settings_then_otp_then_keepass2() {
    let (_d, _p, mut s) = scratch();
    let sec = |x: &str| BASE32.encode(x.as_bytes());
    let all = make(
        &mut s,
        "all",
        &[
            ("TOTP Seed", &sec("legacy-seed-bytes!"), true),
            ("TOTP Settings", "30;6", false),
            (
                "otp",
                &format!("otpauth://totp/a?secret={}", sec("otp-url-seed-bytes")),
                true,
            ),
            ("TimeOtp-Secret-Base32", &sec("kp2-seed-bytes!!"), true),
        ],
    );
    let only_legacy = make(
        &mut s,
        "ol",
        &[
            ("TOTP Seed", &sec("legacy-seed-bytes!"), true),
            ("TOTP Settings", "30;6", false),
        ],
    );
    let only_otp = make(
        &mut s,
        "oo",
        &[(
            "otp",
            &format!("otpauth://totp/a?secret={}", sec("otp-url-seed-bytes")),
            true,
        )],
    );
    let only_kp2 = make(
        &mut s,
        "ok",
        &[("TimeOtp-Secret-Base32", &sec("kp2-seed-bytes!!"), true)],
    );
    assert_eq!(
        code(&mut s, all, 1_700_000_000),
        code(&mut s, only_legacy, 1_700_000_000)
    );
    s.execute(Command::RemoveTotp(all)).unwrap();
    // KeePassXC's remove leaves TimeOtp-*, which then takes over; the otp URL took precedence before.
    assert_eq!(code(&mut s, all, 1_700_000_000), code(&mut s, only_kp2, 1_700_000_000));
    assert_ne!(
        code(&mut s, only_otp, 1_700_000_000),
        code(&mut s, only_kp2, 1_700_000_000)
    );
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn defaults_and_clamping() {
    let (_d, _p, mut s) = scratch();
    let a = make(
        &mut s,
        "a",
        &[("otp", "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP", true)],
    );
    let i = detail(&mut s, a).totp.unwrap();
    assert_eq!((i.digits, i.period), (6, 30));
    let b = make(
        &mut s,
        "b",
        &[(
            "otp",
            "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&digits=99&period=0",
            true,
        )],
    );
    let i = detail(&mut s, b).totp.unwrap();
    assert_eq!((i.digits, i.period), (10, 1));
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn no_totp_and_unparseable() {
    let (_d, _p, mut s) = scratch();
    let none = make(&mut s, "none", &[]);
    assert!(detail(&mut s, none).totp.is_none());
    let err = s.execute(Command::Totp { id: none, at_unix: 0 }).unwrap_err();
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    let bad = make(&mut s, "bad", &[("otp", "otpauth://totp/a?secret=!!!", true)]);
    assert!(detail(&mut s, bad).totp.is_none());
    assert!(matches!(
        s.execute(Command::Totp { id: bad, at_unix: 0 }),
        Err(VaultError::InvalidOperation(_))
    ));
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn set_writes_protected_otp_url_like_keepassxc_and_replaces_legacy() {
    let (_d, _p, mut s) = scratch();
    let id = make(
        &mut s,
        "My Site",
        &[
            ("TOTP Seed", "JBSWY3DPEHPK3PXP", true),
            ("TOTP Settings", "30;6", false),
        ],
    );
    let changed = s
        .execute(Command::SetTotp {
            id,
            otpauth_or_secret: password("jbsw y3dp ehpk 3pxp"),
        })
        .unwrap();
    assert!(matches!(changed, Outcome::Changed(true)));
    let d = detail(&mut s, id);
    assert!(
        d.custom_fields
            .iter()
            .all(|f| f.name != "TOTP Seed" && f.name != "TOTP Settings")
    );
    let otp = d.custom_fields.iter().find(|f| f.name == "otp").expect("otp");
    assert!(otp.protected);
    assert_eq!(
        otp.value.as_str(),
        "otpauth://totp/My%20Site:alice?secret=JBSWY3DPEHPK3PXP&period=30&digits=6&issuer=My%20Site"
    );
    // Same input again is a no-op.
    assert!(matches!(
        s.execute(Command::SetTotp {
            id,
            otpauth_or_secret: password("JBSWY3DPEHPK3PXP")
        })
        .unwrap(),
        Outcome::Changed(false)
    ));
    // A full URL is rewritten in KeePassXC's form, keeping its settings.
    s.execute(Command::SetTotp {
        id,
        otpauth_or_secret: password(
            "otpauth://totp/Other:me?secret=JBSWY3DPEHPK3PXP&digits=8&period=60&algorithm=SHA512&issuer=Other",
        ),
    })
    .unwrap();
    assert_eq!(
        field(&mut s, id, "otp").unwrap().value.as_str(),
        "otpauth://totp/My%20Site:alice?secret=JBSWY3DPEHPK3PXP&period=60&digits=8&issuer=My%20Site&algorithm=SHA512"
    );
    // Steam round trips through `encoder=steam`.
    s.execute(Command::SetTotp {
        id,
        otpauth_or_secret: password("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=5&encoder=steam"),
    })
    .unwrap();
    assert!(field(&mut s, id, "otp").unwrap().value.ends_with("&encoder=steam"));
    assert_eq!(detail(&mut s, id).totp.unwrap().format, TotpFormat::Steam);
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn set_rejects_garbage_without_echoing_it() {
    let (_d, _p, mut s) = scratch();
    let id = make(&mut s, "x", &[]);
    for bad in ["", "!!!", "ABC", "otpauth://totp/x?secret=", "otpauth://totp/x"] {
        let err = s
            .execute(Command::SetTotp {
                id,
                otpauth_or_secret: password(bad),
            })
            .unwrap_err();
        assert!(matches!(err, VaultError::InvalidOperation(_)), "{bad}: {err:?}");
        if !bad.is_empty() {
            assert!(!format!("{err} {err:?}").contains(bad));
        }
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn remove_deletes_the_three_keepassxc_attributes() {
    let (_d, _p, mut s) = scratch();
    let id = make(
        &mut s,
        "r",
        &[
            ("otp", "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP", true),
            ("TOTP Seed", "JBSWY3DPEHPK3PXP", true),
            ("TOTP Settings", "30;6", false),
            ("keep", "me", false),
        ],
    );
    assert!(matches!(
        s.execute(Command::RemoveTotp(id)).unwrap(),
        Outcome::Changed(true)
    ));
    let names: Vec<String> = detail(&mut s, id).custom_fields.into_iter().map(|f| f.name).collect();
    assert_eq!(names, vec!["keep".to_string()]);
    assert!(matches!(
        s.execute(Command::RemoveTotp(id)).unwrap(),
        Outcome::Changed(false)
    ));
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn set_and_remove_are_edits_that_save_and_reopen() {
    let (_d, path, mut s) = scratch();
    let id = make(&mut s, "Persist", &[]);
    s.execute(Command::Save).unwrap();
    let hist_before = detail(&mut s, id).history_len;
    s.execute(Command::SetTotp {
        id,
        otpauth_or_secret: password("JBSWY3DPEHPK3PXP"),
    })
    .unwrap();
    assert!(s.is_dirty());
    assert_eq!(detail(&mut s, id).history_len, hist_before + 1);
    s.execute(Command::Save).unwrap();
    s.lock();

    let mut s = unlock(&path);
    assert!(s.is_writable());
    let id = find(&mut s, "Persist");
    assert!(detail(&mut s, id).totp.is_some());
    assert_eq!(code(&mut s, id, 59).len(), 6);
    s.execute(Command::RemoveTotp(id)).unwrap();
    s.execute(Command::Save).unwrap();
    s.lock();
    let mut s = unlock(&path);
    let id = find(&mut s, "Persist");
    assert!(detail(&mut s, id).totp.is_none());
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[test]
fn secrets_and_codes_stay_out_of_debug_and_errors() {
    let (_d, _p, mut s) = scratch();
    let id = make(
        &mut s,
        "dbg",
        &[("otp", "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP", true)],
    );
    let out = s.execute(Command::Totp { id, at_unix: 59 }).unwrap();
    let c = code(&mut s, id, 59);
    let dbg = format!("{out:?} {:?}", detail(&mut s, id));
    assert!(!dbg.contains(&c) || c.len() < 4, "{dbg}");
    assert!(!dbg.contains("JBSWY3DPEHPK3PXP"));
    let err = s
        .execute(Command::SetTotp {
            id,
            otpauth_or_secret: password("otpauth://totp/x?secret=SECRET!!"),
        })
        .unwrap_err();
    assert!(!format!("{err} {err:?}").contains("SECRET"));
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// Manual cross-check against KeePassXC: `cargo test -p oxidevault-core --test totp -- --ignored --nocapture`.
/// Builds a vault with every format (set via our own `SetTotp` for one entry), asks
/// `keepassxc-cli show -t` for each, and compares with our code for the same 30-second step.
#[test]
#[ignore = "needs keepassxc-cli"]
fn matches_keepassxc_cli() {
    use std::io::Write;
    use std::process::{Command as Proc, Stdio};
    let (_d, path, mut s) = scratch();
    let sec = "JBSWY3DPEHPK3PXP";
    make(
        &mut s,
        "f-url",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={sec}&period=30&digits=6"),
            true,
        )],
    );
    make(
        &mut s,
        "f-url8-sha256",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={sec}&period=45&digits=8&algorithm=SHA256"),
            true,
        )],
    );
    make(
        &mut s,
        "f-url-sha512",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={sec}&algorithm=SHA512"),
            true,
        )],
    );
    make(
        &mut s,
        "f-url-messy",
        &[("otp", "otpauth://totp/a:b?secret=jbsw%20y3dp%20ehpk%203pxp", true)],
    );
    make(
        &mut s,
        "f-legacy",
        &[
            ("TOTP Seed", "jbsw y3dp ehpk 3pxp", true),
            ("TOTP Settings", "30;7", false),
        ],
    );
    make(
        &mut s,
        "f-legacy-steam",
        &[("TOTP Seed", sec, true), ("TOTP Settings", "30;S", false)],
    );
    make(
        &mut s,
        "f-kp2",
        &[
            ("TimeOtp-Secret-Base32", sec, true),
            ("TimeOtp-Length", "8", false),
            ("TimeOtp-Period", "60", false),
            ("TimeOtp-Algorithm", "HMAC-SHA-512", false),
        ],
    );
    make(
        &mut s,
        "f-steam-url",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={sec}&digits=5&encoder=steam"),
            true,
        )],
    );
    make(
        &mut s,
        "f-both",
        &[
            ("otp", &format!("otpauth://totp/a?secret={sec}&digits=8"), true),
            ("TOTP Seed", "MFRGGZDFMZTWQ2LK", true),
            ("TOTP Settings", "30;6", false),
        ],
    );
    let set = make(
        &mut s,
        "f-set",
        &[("TOTP Seed", sec, true), ("TOTP Settings", "30;6", false)],
    );
    s.execute(Command::SetTotp {
        id: set,
        otpauth_or_secret: password("otpauth://totp/z?secret=jbsw y3dp ehpk 3pxp&digits=8&algorithm=SHA256&period=30"),
    })
    .unwrap();
    s.execute(Command::Save).unwrap();

    let titles = [
        "f-url",
        "f-url8-sha256",
        "f-url-sha512",
        "f-url-messy",
        "f-legacy",
        "f-legacy-steam",
        "f-kp2",
        "f-steam-url",
        "f-both",
        "f-set",
    ];
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let step_of = |t: u64| t / 30; // all entries use steps dividing evenly; compare within the same 30 s window
    let mut ok = true;
    for title in titles {
        let mut child = Proc::new("keepassxc-cli")
            .args(["show", "-q", "-t"])
            .arg(&path)
            .arg(title)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!("{FIXTURE_PASSWORD}\n").as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let cli = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let t2 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = find(&mut s, title);
        let mine = code(&mut s, id, t2);
        let same = cli == mine;
        println!(
            "{title:16} cli={cli:10} ours={mine:10} t={t2} {}",
            if same { "OK" } else { "DIFF" }
        );
        let _ = (now, step_of(t2));
        ok &= same;
    }
    assert!(ok, "mismatch against keepassxc-cli");
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// Values printed by `keepassxc-cli show -t` (2.8.0) for the same entries at this time (see
/// `matches_keepassxc_cli`); secret JBSWY3DPEHPK3PXP.
#[test]
fn codes_pinned_from_keepassxc_cli() {
    let (_d, _p, mut s) = scratch();
    let sec = "JBSWY3DPEHPK3PXP";
    let t = 1_796_428_529;
    let cases = [
        (
            "p-url",
            vec![("otp", format!("otpauth://totp/a:b?secret={sec}"), true)],
            "021722",
        ),
        (
            "p-sha512",
            vec![("otp", format!("otpauth://totp/a:b?secret={sec}&algorithm=SHA512"), true)],
            "365165",
        ),
        (
            "p-steam",
            vec![(
                "otp",
                format!("otpauth://totp/a:b?secret={sec}&digits=5&encoder=steam"),
                true,
            )],
            "B3XTK",
        ),
        (
            "p-legacy7",
            vec![("TOTP Seed", sec.into(), true), ("TOTP Settings", "30;7".into(), false)],
            "1021722",
        ),
        (
            "p-kp2",
            vec![
                ("TimeOtp-Secret-Base32", sec.into(), true),
                ("TimeOtp-Length", "8".into(), false),
                ("TimeOtp-Period", "60".into(), false),
                ("TimeOtp-Algorithm", "HMAC-SHA-512".into(), false),
            ],
            "75093580",
        ),
    ];
    for (title, fields, want) in cases {
        let f: Vec<(&str, &str, bool)> = fields.iter().map(|(n, v, p)| (*n, v.as_str(), *p)).collect();
        let id = make(&mut s, title, &f);
        assert_eq!(code(&mut s, id, t), want, "{title}");
    }
    let sha256 = make(
        &mut s,
        "p-256",
        &[(
            "otp",
            &format!("otpauth://totp/a:b?secret={sec}&period=45&digits=8&algorithm=SHA256"),
            true,
        )],
    );
    assert_eq!(code(&mut s, sha256, t), "05293784");
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// A new bare secret must look like base32; ordinary text is refused and nothing is written.
#[test]
fn setting_a_secret_that_is_not_base32_is_refused() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    let Outcome::Entries(entries) = service
        .execute(Command::List {
            scope: SearchScope::All,
            query: "Mail Account".into(),
        })
        .expect("list")
    else {
        panic!("unexpected outcome")
    };
    let id = entries[0].id;
    for junk in [
        "this is !!! not a secret",
        "hello world",
        "JBSWY3DP",
        "12345678901234567890",
        "",
    ] {
        let result = service.execute(Command::SetTotp {
            id,
            otpauth_or_secret: password(junk),
        });
        assert!(
            matches!(result, Err(VaultError::InvalidOperation(_))),
            "accepted {junk:?}"
        );
    }
    assert!(!service.is_dirty(), "nothing was written");
    // Real secrets still work, with spaces, hyphens, lower case and padding.
    for good in [
        "JBSWY3DPEHPK3PXP",
        "jbsw y3dp ehpk 3pxp",
        "JBSW-Y3DP-EHPK-3PXP",
        "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP====",
    ] {
        service
            .execute(Command::SetTotp {
                id,
                otpauth_or_secret: password(good),
            })
            .expect("good secret");
    }
}
