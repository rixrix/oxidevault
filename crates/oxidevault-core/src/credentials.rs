//! Master key material: password and/or key file.
//!
//! Key-file parsing and key derivation are the `keepass` crate's (XML v1/v2, 32-byte binary,
//! 64-character hex, anything else SHA-256 hashed, as KeePassXC does); this module only loads the
//! parts and keeps them in zeroised memory while the vault is unlocked (needed to re-encrypt).
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-2] [DES-SEC]
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-33] [DES-DESKTOP]

use std::path::PathBuf;

use hmac::{Hmac, Mac as _};
use keepass::DatabaseKey;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::SecretString;
use crate::error::UnlockError;
use crate::model::Credentials;

pub(crate) struct KeyParts {
    password: Option<SecretString>,
    key_file: Option<Zeroizing<Vec<u8>>>,
    key_file_path: Option<PathBuf>,
}

impl KeyParts {
    pub(crate) fn load(credentials: Credentials) -> Result<Self, UnlockError> {
        let Credentials { password, key_file } = credentials;
        if password.is_none() && key_file.is_none() {
            return Err(UnlockError::NoCredentials);
        }
        let bytes = match &key_file {
            None => None,
            Some(path) => {
                let read = std::fs::read(path).map_err(|e| UnlockError::KeyFile {
                    path: path.clone(),
                    reason: e.to_string(),
                })?;
                let read = Zeroizing::new(read);
                // KeePassXC refuses an empty key file instead of hashing nothing.
                if read.is_empty() {
                    return Err(UnlockError::KeyFile {
                        path: path.clone(),
                        reason: "the key file is empty".into(),
                    });
                }
                Some(read)
            }
        };
        Ok(Self {
            password,
            key_file: bytes,
            key_file_path: key_file,
        })
    }

    /// Build a fresh key for the `keepass` crate.
    pub(crate) fn database_key(&self) -> DatabaseKey {
        let mut key = DatabaseKey::new();
        if let Some(bytes) = &self.key_file {
            // Reading from memory can't fail; a malformed key file surfaces when the key is used.
            key = DatabaseKey::new().with_keyfile(&mut &bytes[..]).unwrap_or_default();
        }
        if let Some(password) = &self.password {
            key = key.with_password(password);
        }
        key
    }

    /// Whether `other` holds the same password and the same key file contents, with none missing
    /// and none extra. Both sides are reduced to one tag over all their parts and the tags are
    /// compared in constant time, so neither the answer nor its timing says which part differs.
    ///
    /// Key files are compared by their bytes, not by the key read from them: a rewritten key
    /// file with the same key inside is refused, which is the safe direction.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        let (Some(expected), Some(given)) = (self.tag(), other.tag()) else {
            return false;
        };
        let expected: Zeroizing<[u8; 32]> = Zeroizing::new(expected.finalize().into_bytes().into());
        given.verify_slice(&*expected).is_ok()
    }

    /// `None` is never expected, because HMAC takes a key of any length. It counts as no match.
    fn tag(&self) -> Option<Hmac<Sha256>> {
        let mut tag = Hmac::<Sha256>::new_from_slice(b"oxidevault key parts").ok()?;
        for part in [
            self.password.as_ref().map(|password| password.as_bytes()),
            self.key_file.as_ref().map(|bytes| bytes.as_slice()),
        ] {
            // The marker and the length keep "no password" apart from an empty one, and the
            // bytes of one part from those of the next.
            tag.update(&[u8::from(part.is_some())]);
            let bytes = part.unwrap_or_default();
            tag.update(&(bytes.len() as u64).to_le_bytes());
            tag.update(bytes);
        }
        Some(tag)
    }

    pub(crate) fn key_file_error(&self, reason: String) -> UnlockError {
        match &self.key_file_path {
            Some(path) => UnlockError::KeyFile {
                path: path.clone(),
                reason,
            },
            None => UnlockError::Corrupt(reason),
        }
    }
}
