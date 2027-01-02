//! TOTP: read KeePassXC's storage formats, generate codes, write the `otp` URL form.
//!
//! Storage precedence follows KeePassXC: `TOTP Settings` (+ `TOTP Seed`) first, then `otp`,
//! then the KeePass 2 `TimeOtp-*` attributes. Defaults are 30 s, 6 digits, SHA-1. Time is always
//! injected by the caller. Secrets and codes never appear in errors or `Debug` output.
//! @see docs/specs/130-generation-and-totp/spec.md [FR-2]
//! @see docs/specs/130-generation-and-totp/design.md [DES-OTP]

use data_encoding::{BASE64, BASE64_NOPAD, Encoding, HEXLOWER_PERMISSIVE, Specification};
use hmac::{Hmac, Mac};
use keepass::db::{Value, fields};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use crate::SecretString;
use crate::error::VaultError;
use crate::model::{EntryId, TotpCode, TotpFormat, TotpInfo};
use crate::vault::Vault;

const ATTR_OTP: &str = "otp";
const ATTR_SEED: &str = "TOTP Seed";
const ATTR_SETTINGS: &str = "TOTP Settings";
const KP2_SECRET: &str = "TimeOtp-Secret";
const KP2_SECRET_HEX: &str = "TimeOtp-Secret-Hex";
const KP2_SECRET_B32: &str = "TimeOtp-Secret-Base32";
const KP2_SECRET_B64: &str = "TimeOtp-Secret-Base64";
const KP2_ALGORITHM: &str = "TimeOtp-Algorithm";
const KP2_LENGTH: &str = "TimeOtp-Length";
const KP2_PERIOD: &str = "TimeOtp-Period";

const DEFAULT_DIGITS: u32 = 6;
const DEFAULT_STEP: u32 = 30;
const STEAM_DIGITS: u32 = 5;
const STEAM_ALPHABET: &[u8] = b"23456789BCDFGHJKMNPQRTVWXY";
const DECIMAL_ALPHABET: &[u8] = b"0123456789";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

struct Settings {
    secret: Zeroizing<Vec<u8>>,
    digits: u32,
    step: u32,
    algorithm: Algorithm,
    steam: bool,
    format: TotpFormat,
}

fn algorithm_by_name(name: &str) -> Algorithm {
    match name.to_uppercase().as_str() {
        "SHA512" | "HMAC-SHA-512" => Algorithm::Sha512,
        "SHA256" | "HMAC-SHA-256" => Algorithm::Sha256,
        _ => Algorithm::Sha1,
    }
}

/// Lenient unsigned parse: anything unparseable is 0, as Qt's `toUInt` does.
fn to_uint(s: &str) -> u32 {
    s.trim().parse().unwrap_or(0)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = h {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn query_items(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn item<'a>(items: &'a [(String, String)], key: &str) -> Option<&'a str> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn bound(v: u32, lo: u32, hi: u32) -> u32 {
    v.clamp(lo, hi)
}

/// Keep base32 letters and digits 2-7, map the look-alikes 0/1/8 to O/L/B and drop everything
/// else (spaces, dashes, padding), upper-casing the rest; then pad to a multiple of 8.
fn sanitize_base32(input: &str) -> String {
    let mut s: String = input
        .chars()
        .filter_map(|c| match c {
            '0' => Some('O'),
            '1' => Some('L'),
            '8' => Some('B'),
            'A'..='Z' | '2'..='7' => Some(c),
            'a'..='z' => Some(c.to_ascii_uppercase()),
            _ => None,
        })
        .collect();
    while !s.is_empty() && !s.len().is_multiple_of(8) {
        s.push('=');
    }
    s
}

#[allow(
    clippy::expect_used,
    reason = "The fixed alphabet has 32 distinct symbols and separate padding"
)]
fn base32() -> Encoding {
    let mut spec = Specification::new();
    spec.symbols.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567");
    spec.padding = Some('=');
    spec.check_trailing_bits = false;
    spec.encoding().expect("static base32 spec")
}

fn decode_base32(input: &str) -> Option<Zeroizing<Vec<u8>>> {
    let clean = sanitize_base32(input);
    if clean.is_empty() {
        return None;
    }
    let bytes = base32().decode(clean.as_bytes()).ok()?;
    if bytes.is_empty() {
        None
    } else {
        Some(Zeroizing::new(bytes))
    }
}

/// Decode a secret the user is setting now. Reading stored data stays as tolerant as
/// KeePassXC ([`decode_base32`] drops stray characters), but new input must look like a real
/// base32 secret: only base32 characters apart from spaces, hyphens and padding, and at least
/// 16 of them (80 bits, the shortest secret services issue). Arbitrary text is refused rather
/// than silently turned into a secret nobody chose.
fn decode_new_secret(input: &str) -> Option<Zeroizing<Vec<u8>>> {
    let compact: Zeroizing<String> = Zeroizing::new(input.chars().filter(|c| !matches!(c, ' ' | '-' | '=')).collect());
    let is_base32 = |c: char| c.is_ascii_alphabetic() || ('2'..='7').contains(&c);
    if compact.len() < 16 || !compact.chars().all(is_base32) {
        return None;
    }
    decode_base32(&compact)
}

fn base_settings(secret: Zeroizing<Vec<u8>>, format: TotpFormat) -> Settings {
    Settings {
        secret,
        digits: DEFAULT_DIGITS,
        step: DEFAULT_STEP,
        algorithm: Algorithm::Sha1,
        steam: false,
        format,
    }
}

/// KeePassXC's `parseSettings`: `raw` is the `otp` / `TOTP Settings` text, `seed` the legacy key.
fn parse_settings(raw: &str, seed: &str) -> Option<Settings> {
    if raw.is_empty() && seed.is_empty() {
        return None;
    }
    let mut digits = DEFAULT_DIGITS;
    let mut step = DEFAULT_STEP;
    let mut algorithm = Algorithm::Sha1;
    let mut steam = false;
    let key: String;
    let format;
    let scheme_ok = raw.len() >= 10 && raw[..10].eq_ignore_ascii_case("otpauth://");
    if scheme_ok {
        format = TotpFormat::OtpUrl;
        let query = raw
            .split_once('?')
            .map(|(_, q)| q.split('#').next().unwrap_or(""))
            .unwrap_or("");
        let items = query_items(query);
        key = item(&items, "secret").unwrap_or("").to_string();
        if let Some(v) = item(&items, "digits") {
            digits = to_uint(v);
        }
        if let Some(v) = item(&items, "period") {
            step = to_uint(v);
        }
        if let Some(v) = item(&items, "encoder") {
            steam = v == "steam";
        }
        if let Some(v) = item(&items, "algorithm") {
            algorithm = algorithm_by_name(v);
        }
    } else {
        let items = query_items(raw);
        if let Some(k) = item(&items, "key") {
            // "KeeOtp" plugin form; reported as legacy storage.
            format = TotpFormat::LegacySeed;
            key = k.to_string();
            if let Some(v) = item(&items, "size") {
                digits = to_uint(v);
            }
            if let Some(v) = item(&items, "step") {
                step = to_uint(v);
            }
            if let Some(v) = item(&items, "otpHashMode") {
                algorithm = algorithm_by_name(v);
            }
        } else {
            if seed.is_empty() {
                return None;
            }
            format = TotpFormat::LegacySeed;
            key = seed.to_string();
            let vars: Vec<&str> = raw.split(';').collect();
            if vars.len() >= 2 {
                if vars[1] == "S" {
                    steam = true;
                    digits = STEAM_DIGITS;
                } else {
                    step = to_uint(vars[0]);
                    digits = to_uint(vars[1]);
                }
            }
        }
    }
    let secret = decode_base32(&key)?;
    let mut s = base_settings(secret, if steam { TotpFormat::Steam } else { format });
    s.digits = bound(digits, 1, 10);
    s.step = bound(step, 1, 86400);
    s.algorithm = algorithm;
    s.steam = steam;
    Some(s)
}

fn kp2_secret(entry: &keepass::db::EntryRef<'_>) -> Option<Zeroizing<Vec<u8>>> {
    let get = |n: &str| entry.get(n).filter(|v| !v.is_empty());
    if let Some(v) = get(KP2_SECRET_B32) {
        return decode_base32(v);
    }
    if let Some(v) = get(KP2_SECRET_HEX) {
        return HEXLOWER_PERMISSIVE.decode(v.trim().as_bytes()).ok().map(Zeroizing::new);
    }
    if let Some(v) = get(KP2_SECRET_B64) {
        let t = v.trim();
        return BASE64
            .decode(t.as_bytes())
            .or_else(|_| BASE64_NOPAD.decode(t.as_bytes()))
            .ok()
            .map(Zeroizing::new);
    }
    get(KP2_SECRET).map(|v| Zeroizing::new(v.as_bytes().to_vec()))
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
fn settings_of(vault: &Vault, id: EntryId) -> Option<Settings> {
    let entry = vault.db.entry(id)?;
    if entry.fields.contains_key(ATTR_SETTINGS) {
        return parse_settings(
            entry.get(ATTR_SETTINGS).unwrap_or(""),
            entry.get(ATTR_SEED).unwrap_or(""),
        );
    }
    if entry.fields.contains_key(ATTR_OTP) {
        return parse_settings(entry.get(ATTR_OTP).unwrap_or(""), "");
    }
    let secret = kp2_secret(&entry)?;
    let mut s = base_settings(secret, TotpFormat::KeePass2);
    if let Some(a) = entry.get(KP2_ALGORITHM).filter(|v| !v.is_empty()) {
        s.algorithm = algorithm_by_name(a);
    }
    if let Some(l) = entry.get(KP2_LENGTH).filter(|v| !v.is_empty()) {
        s.digits = to_uint(l);
    }
    if let Some(p) = entry.get(KP2_PERIOD).filter(|v| !v.is_empty()) {
        s.step = to_uint(p);
    }
    // KeePassXC refuses zero digits/period here (no clamping on this path).
    if s.digits == 0 || s.step == 0 {
        return None;
    }
    Some(s)
}

fn hmac_of(algorithm: Algorithm, key: &[u8], msg: &[u8]) -> Vec<u8> {
    macro_rules! run {
        ($h:ty) => {{
            let mut m = Hmac::<$h>::new_from_slice(key).expect("HMAC accepts any key length");
            m.update(msg);
            m.finalize().into_bytes().to_vec()
        }};
    }
    match algorithm {
        Algorithm::Sha1 => run!(Sha1),
        Algorithm::Sha256 => run!(Sha256),
        Algorithm::Sha512 => run!(Sha512),
    }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
fn generate(s: &Settings, at_unix: u64) -> TotpCode {
    let counter = at_unix / u64::from(s.step);
    let mac = hmac_of(s.algorithm, &s.secret, &counter.to_be_bytes());
    let offset = usize::from(mac[mac.len() - 1] & 0x0f);
    let binary = (u32::from(mac[offset] & 0x7f) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let alphabet = if s.steam { STEAM_ALPHABET } else { DECIMAL_ALPHABET };
    let base = alphabet.len() as u64;
    let digits = s.digits as usize;
    // KeePassXC computes the modulus as a 32-bit value (saturating for very long codes).
    let modulus = (base as f64).powi(s.digits as i32) as u32;
    let mut password = u64::from(binary) % u64::from(modulus);
    let mut out = vec![alphabet[0]; digits];
    let mut pos = 0usize;
    while password > 0 && pos < digits {
        let ch = alphabet[(password % base) as usize];
        // Decimal codes are written right to left; Steam codes left to right.
        let idx = if s.steam { pos } else { digits - 1 - pos };
        out[idx] = ch;
        password /= base;
        pos += 1;
    }
    let seconds_left = (u64::from(s.step) - at_unix % u64::from(s.step)) as u32;
    #[allow(clippy::expect_used, reason = "Both code alphabets contain only ASCII bytes")]
    let code = String::from_utf8(out).expect("ascii alphabet");
    TotpCode { code, seconds_left }
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// Settings of the entry's TOTP, if it has one that can be parsed.
pub(crate) fn info(vault: &Vault, id: EntryId) -> Option<TotpInfo> {
    settings_of(vault, id).map(|s| TotpInfo {
        digits: s.digits as u8,
        period: s.step,
        format: s.format,
    })
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-2]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
pub(crate) fn code(vault: &Vault, id: EntryId, at_unix: u64) -> Result<TotpCode, VaultError> {
    vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let s = settings_of(vault, id)
        .ok_or_else(|| VaultError::InvalidOperation("This entry has no usable TOTP configuration.".into()))?;
    Ok(generate(&s, at_unix))
}

/// The `otp` URL as KeePassXC writes it (label from title and username, `issuer` = title).
fn write_url(s: &Settings, title: &str, username: &str) -> String {
    let t = if title.is_empty() {
        "KeePassXC".to_string()
    } else {
        percent_encode(title)
    };
    let u = if username.is_empty() {
        "none".to_string()
    } else {
        percent_encode(username)
    };
    let key = base32().encode(&s.secret);
    let mut url = format!(
        "otpauth://totp/{t}:{u}?secret={}&period={}&digits={}&issuer={t}",
        percent_encode(&key),
        s.step,
        s.digits
    );
    if s.steam {
        url.push_str("&encoder=steam");
    }
    match s.algorithm {
        Algorithm::Sha1 => {}
        Algorithm::Sha256 => url.push_str("&algorithm=SHA256"),
        Algorithm::Sha512 => url.push_str("&algorithm=SHA512"),
    }
    url
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-3]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// Parse the user's input: an `otpauth://` URL or a bare base32 secret.
fn parse_input(otpauth_or_secret: &str) -> Result<Settings, VaultError> {
    let input = otpauth_or_secret.trim();
    let invalid = || VaultError::InvalidOperation("That is not a valid TOTP secret or otpauth:// URL.".into());
    Ok(if input.len() >= 10 && input[..10].eq_ignore_ascii_case("otpauth://") {
        let mut s = parse_settings(input, "").ok_or_else(invalid)?;
        s.format = TotpFormat::OtpUrl;
        s
    } else {
        base_settings(decode_new_secret(input).ok_or_else(invalid)?, TotpFormat::OtpUrl)
    })
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-3]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// The `otp` attribute value for a new entry, or an error if the input isn't a usable TOTP
/// secret. Lets callers check the input before they change anything.
pub(crate) fn otp_value(otpauth_or_secret: &str, title: &str, username: &str) -> Result<String, VaultError> {
    Ok(write_url(&parse_input(otpauth_or_secret)?, title, username))
}

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
/// The entry's TOTP as an `otpauth://` URL, whatever format it is stored in.
pub(crate) fn export_url(vault: &Vault, id: EntryId) -> Option<SecretString> {
    let settings = settings_of(vault, id)?;
    let entry = vault.db.entry(id)?;
    Some(Zeroizing::new(write_url(
        &settings,
        entry.get(fields::TITLE).unwrap_or(""),
        entry.get(fields::USERNAME).unwrap_or(""),
    )))
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-3]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
pub(crate) fn set(vault: &mut Vault, id: EntryId, otpauth_or_secret: &str) -> Result<bool, VaultError> {
    let settings = parse_input(otpauth_or_secret)?;
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    let url = write_url(
        &settings,
        entry.get(fields::TITLE).unwrap_or(""),
        entry.get(fields::USERNAME).unwrap_or(""),
    );
    let unchanged = entry.get(ATTR_OTP) == Some(url.as_str())
        && !entry.fields.contains_key(ATTR_SEED)
        && !entry.fields.contains_key(ATTR_SETTINGS)
        && entry.fields.get(ATTR_OTP).is_some_and(keepass::db::Value::is_protected);
    if unchanged {
        return Ok(false);
    }
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().edit(|e| {
        {
            let mut m = e.as_mut();
            m.fields.remove(ATTR_SEED);
            m.fields.remove(ATTR_SETTINGS);
        }
        e.set(ATTR_OTP, Value::protected(url));
    });
    vault.finish_tracked_edit(id);
    Ok(true)
}

// @see docs/specs/130-generation-and-totp/spec.md [FR-3]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// Removes `otp`, `TOTP Seed` and `TOTP Settings`, as KeePassXC's "remove TOTP" does. KeePass 2
/// `TimeOtp-*` attributes are left alone, as in KeePassXC.
pub(crate) fn remove(vault: &mut Vault, id: EntryId) -> Result<bool, VaultError> {
    let entry = vault.db.entry(id).ok_or(VaultError::EntryNotFound)?;
    if ![ATTR_OTP, ATTR_SEED, ATTR_SETTINGS]
        .iter()
        .any(|f| entry.fields.contains_key(*f))
    {
        return Ok(false);
    }
    let mut entry = vault.db.entry_mut(id).ok_or(VaultError::EntryNotFound)?;
    entry.track_changes().edit(|e| {
        let mut m = e.as_mut();
        m.fields.remove(ATTR_OTP);
        m.fields.remove(ATTR_SEED);
        m.fields.remove(ATTR_SETTINGS);
    });
    vault.finish_tracked_edit(id);
    Ok(true)
}
