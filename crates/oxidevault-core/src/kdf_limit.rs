//! Refuses to run a key derivation whose cost in the file header is absurd.
//!
//! The cost parameters sit in the outer header, which is read before any key is checked: KDBX 3
//! does not authenticate them at all, and KDBX 4 covers them only with an unkeyed hash until the
//! key has been derived. A damaged or crafted file could therefore ask for billions of rounds
//! or terabytes of memory and hang the app at the unlock screen. This module reads only the
//! header framing (no cryptography) and stops such a file before the vault library sees it.
//! Anything it can't make sense of is left for the library to reject with its own error.
//! @see docs/specs/100-vault-lifecycle/spec.md [NFR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use crate::error::UnlockError;

const SIGNATURE_1: u32 = 0x9AA2_D903;
const SIGNATURE_2: u32 = 0xB54B_FB67;
/// Signatures (8 bytes), then minor and major version (2 bytes each).
const VERSION_HEADER_LEN: usize = 12;
const END_OF_HEADER: u8 = 0;
const KDBX3_TRANSFORM_ROUNDS: u8 = 6;
const KDBX4_KDF_PARAMETERS: u8 = 11;
const VARIANT_U32: u8 = 0x04;
const VARIANT_U64: u8 = 0x05;

/// The most AES-KDF rounds a vault may ask for; the same ceiling vault settings accept.
pub(crate) const MAX_AES_ROUNDS: u64 = 1_000_000_000;
/// Argon2 ceilings: 4 GiB of memory, and 256 GiB of memory passes in total (memory times
/// iterations), which is more than a hundred times what a one-second derivation needs.
const MAX_ARGON2_MEMORY_BYTES: u64 = 4 << 30;
pub(crate) const MAX_ARGON2_WORK_BYTES: u64 = 256 << 30;
const MAX_ARGON2_PARALLELISM: u64 = 255;

// @see docs/specs/100-vault-lifecycle/spec.md [NFR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
/// Check the key-derivation cost declared in a vault file's header.
pub(crate) fn check(file: &[u8]) -> Result<(), UnlockError> {
    match declared_cost(file) {
        Some(cost) if cost.is_absurd() => Err(UnlockError::KdfTooCostly),
        _ => Ok(()),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Cost {
    aes_rounds: Option<u64>,
    argon2_iterations: Option<u64>,
    argon2_memory_bytes: Option<u64>,
    argon2_parallelism: Option<u64>,
}

impl Cost {
    // @see docs/specs/100-vault-lifecycle/spec.md [NFR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    fn is_absurd(&self) -> bool {
        let memory = self.argon2_memory_bytes.unwrap_or(0);
        let work = memory.saturating_mul(self.argon2_iterations.unwrap_or(0));
        self.aes_rounds.is_some_and(|r| r > MAX_AES_ROUNDS)
            || memory > MAX_ARGON2_MEMORY_BYTES
            || work > MAX_ARGON2_WORK_BYTES
            || self.argon2_parallelism.is_some_and(|p| p > MAX_ARGON2_PARALLELISM)
    }
}

/// A forward-only reader over untrusted bytes; every read is bounds-checked.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
}

fn le_u64(bytes: &[u8]) -> Option<u64> {
    bytes.try_into().ok().map(u64::from_le_bytes)
}

fn le_u32(bytes: &[u8]) -> Option<u64> {
    bytes.try_into().ok().map(|b| u64::from(u32::from_le_bytes(b)))
}

/// The cost a file's header declares, or `None` if this isn't a KDBX 3 or 4 header we can follow.
fn declared_cost(file: &[u8]) -> Option<Cost> {
    let mut reader = Reader(file);
    if reader.u32()? != SIGNATURE_1 || reader.u32()? != SIGNATURE_2 {
        return None;
    }
    let _minor = reader.u16()?;
    let major = reader.u16()?;
    debug_assert_eq!(file.len() - reader.0.len(), VERSION_HEADER_LEN);
    match major {
        3 => kdbx3_cost(&mut reader),
        4 => kdbx4_cost(&mut reader),
        _ => None,
    }
}

/// KDBX 3 header fields are `id: u8, length: u16, data`.
fn kdbx3_cost(reader: &mut Reader<'_>) -> Option<Cost> {
    loop {
        let id = reader.u8()?;
        let len = usize::from(reader.u16()?);
        let data = reader.take(len)?;
        match id {
            END_OF_HEADER => return Some(Cost::default()),
            KDBX3_TRANSFORM_ROUNDS => {
                return Some(Cost {
                    aes_rounds: le_u64(data),
                    ..Cost::default()
                });
            }
            _ => {}
        }
    }
}

/// KDBX 4 header fields are `id: u8, length: u32, data`; the KDF field holds a variant dictionary.
fn kdbx4_cost(reader: &mut Reader<'_>) -> Option<Cost> {
    loop {
        let id = reader.u8()?;
        let len = usize::try_from(reader.u32()?).ok()?;
        let data = reader.take(len)?;
        match id {
            END_OF_HEADER => return Some(Cost::default()),
            KDBX4_KDF_PARAMETERS => return kdf_dictionary_cost(data),
            _ => {}
        }
    }
}

/// A variant dictionary is a `u16` version, then `type: u8, key length: u32, key, value length:
/// u32, value` items until a zero type. AES-KDF stores its rounds under `R`; Argon2 stores
/// iterations under `I`, memory in bytes under `M` and parallelism under `P`.
fn kdf_dictionary_cost(data: &[u8]) -> Option<Cost> {
    let mut reader = Reader(data);
    let _version = reader.u16()?;
    let mut cost = Cost::default();
    loop {
        let kind = reader.u8()?;
        if kind == 0 {
            return Some(cost);
        }
        let key_len = usize::try_from(reader.u32()?).ok()?;
        let key = reader.take(key_len)?;
        let value_len = usize::try_from(reader.u32()?).ok()?;
        let value = reader.take(value_len)?;
        let number = match kind {
            VARIANT_U64 => le_u64(value),
            VARIANT_U32 => le_u32(value),
            _ => None,
        };
        match key {
            b"R" => cost.aes_rounds = number,
            b"I" => cost.argon2_iterations = number,
            b"M" => cost.argon2_memory_bytes = number,
            b"P" => cost.argon2_parallelism = number,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version_header(major: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&SIGNATURE_1.to_le_bytes());
        out.extend_from_slice(&SIGNATURE_2.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&major.to_le_bytes());
        out
    }

    fn kdbx3(rounds: u64) -> Vec<u8> {
        let mut out = version_header(3);
        out.extend_from_slice(&[2, 16, 0]);
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&[KDBX3_TRANSFORM_ROUNDS, 8, 0]);
        out.extend_from_slice(&rounds.to_le_bytes());
        out
    }

    fn item(kind: u8, key: &[u8], value: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(key);
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value);
        out
    }

    fn kdbx4(items: &[Vec<u8>]) -> Vec<u8> {
        let mut dict = 0x0100u16.to_le_bytes().to_vec();
        dict.extend(item(0x42, b"$UUID", &[7; 16]));
        for i in items {
            dict.extend_from_slice(i);
        }
        dict.push(0);
        let mut out = version_header(4);
        out.extend_from_slice(&[2, 16, 0, 0, 0]);
        out.extend_from_slice(&[0; 16]);
        out.push(KDBX4_KDF_PARAMETERS);
        out.extend_from_slice(&(dict.len() as u32).to_le_bytes());
        out.extend(dict);
        out
    }

    fn argon2(iterations: u64, memory_bytes: u64, parallelism: u32) -> Vec<u8> {
        kdbx4(&[
            item(VARIANT_U64, b"I", &iterations.to_le_bytes()),
            item(VARIANT_U64, b"M", &memory_bytes.to_le_bytes()),
            item(VARIANT_U32, b"P", &parallelism.to_le_bytes()),
        ])
    }

    #[test]
    fn ordinary_costs_pass() {
        for file in [
            kdbx3(60_000),
            kdbx3(MAX_AES_ROUNDS),
            argon2(10, 64 << 20, 2),
            argon2(40, 1 << 30, 8),
            argon2(1, 4 << 30, 255),
            kdbx4(&[item(VARIANT_U64, b"R", &100_000_000u64.to_le_bytes())]),
        ] {
            assert!(check(&file).is_ok(), "{:?}", declared_cost(&file));
        }
    }

    #[test]
    fn absurd_costs_are_refused() {
        for file in [
            kdbx3(MAX_AES_ROUNDS + 1),
            kdbx3(1 << 40),
            kdbx3(u64::MAX),
            kdbx4(&[item(VARIANT_U64, b"R", &u64::MAX.to_le_bytes())]),
            argon2(10, (4 << 30) + 1, 2),
            argon2(1 << 40, 64 << 20, 2),
            argon2(u64::MAX, u64::MAX, 2),
            argon2(10, 64 << 20, 256),
        ] {
            assert!(
                matches!(check(&file), Err(UnlockError::KdfTooCostly)),
                "{:?}",
                declared_cost(&file)
            );
        }
    }

    #[test]
    fn anything_unreadable_is_left_to_the_vault_library() {
        let whole = argon2(u64::MAX, u64::MAX, 2);
        for len in 0..whole.len() - 1 {
            assert!(check(&whole[..len]).is_ok(), "cut at {len}");
        }
        assert!(check(b"not a vault at all").is_ok());
        assert!(check(&version_header(5)).is_ok());
        // A field that claims more bytes than the file has.
        let mut lying = version_header(4);
        lying.extend_from_slice(&[KDBX4_KDF_PARAMETERS, 0xFF, 0xFF, 0xFF, 0xFF, 1, 2, 3]);
        assert!(check(&lying).is_ok());
    }
}
