//! Master key material: password and/or key file.
//!
//! Key-file parsing and key derivation are the `keepass` crate's (XML v1/v2, 32-byte binary,
//! 64-character hex, anything else SHA-256 hashed, as KeePassXC does); this module only loads the
//! parts and keeps them in zeroised memory while the vault is unlocked (needed to re-encrypt).
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use hmac::{Hmac, Mac as _};
use keepass::DatabaseKey;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::SecretString;
use crate::error::UnlockError;
use crate::model::Credentials;

/// The largest key file that is read. Generated key files have a few hundred bytes at most. Any
/// other file can serve as one too, such as a photo, so the limit leaves ample room for those and
/// still bounds the memory that a wrong choice can take.
pub(crate) const MAX_KEY_FILE_BYTES: u64 = 64 * 1024 * 1024;

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
/// Read a key file of at most [`MAX_KEY_FILE_BYTES`] into memory that is wiped on drop.
///
/// The type is checked before the file is opened, because opening a named pipe waits until
/// something writes to it, and again on the open file, which another program can have replaced in
/// between. A regular file on a disk that does not answer can still block, so callers read key
/// files off the UI thread where that matters.
fn read_key_file(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    let regular = |metadata: fs::Metadata| {
        if metadata.is_file() {
            Ok(metadata.len())
        } else {
            Err(io::Error::other("it is not a regular file"))
        }
    };
    regular(fs::metadata(path)?)?;
    let file = File::open(path)?;
    let too_large = || {
        let megabytes = MAX_KEY_FILE_BYTES / (1024 * 1024);
        io::Error::other(format!("it is larger than {megabytes} MB"))
    };
    let size = regular(file.metadata()?)?;
    if size > MAX_KEY_FILE_BYTES {
        return Err(too_large());
    }
    // Room for the whole file, so that growing leaves no copy behind that is not wiped.
    let mut bytes = Zeroizing::new(Vec::with_capacity(usize::try_from(size).unwrap_or(0) + 1));
    // The file can grow while it is read, so the limit holds for what arrives too.
    file.take(MAX_KEY_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_KEY_FILE_BYTES {
        return Err(too_large());
    }
    // KeePassXC refuses an empty key file instead of hashing nothing.
    if bytes.is_empty() {
        return Err(io::Error::other("the key file is empty"));
    }
    Ok(bytes)
}

pub(crate) struct KeyParts {
    password: Option<SecretString>,
    key_file: Option<Zeroizing<Vec<u8>>>,
    key_file_path: Option<PathBuf>,
}

impl KeyParts {
    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    pub(crate) fn load(credentials: Credentials) -> Result<Self, UnlockError> {
        let Credentials { password, key_file } = credentials;
        if password.is_none() && key_file.is_none() {
            return Err(UnlockError::NoCredentials);
        }
        let bytes = match &key_file {
            None => None,
            Some(path) => {
                let read = read_key_file(path).map_err(|e| UnlockError::KeyFile {
                    path: path.clone(),
                    reason: e.to_string(),
                })?;
                Some(read)
            }
        };
        Ok(Self {
            password,
            key_file: bytes,
            key_file_path: key_file,
        })
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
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

    /// See [`crate::VaultService::has_password`].
    pub(crate) fn has_password(&self) -> bool {
        self.password.as_ref().is_some_and(|password| !password.is_empty())
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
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
