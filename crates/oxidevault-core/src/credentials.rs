//! Master key material: password and/or key file.
//!
//! Key-file parsing and key derivation are the `keepass` crate's (XML v1/v2, 32-byte binary,
//! 64-character hex, anything else SHA-256 hashed, as KeePassXC does); this module only loads the
//! parts and keeps them in zeroised memory while the vault is unlocked (needed to re-encrypt).
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-2] [DES-SEC]

use std::path::PathBuf;

use keepass::DatabaseKey;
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
