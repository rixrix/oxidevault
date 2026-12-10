//! Explicit per-user Chrome native-messaging registration. A stable sidecar lock serializes
//! cooperating installations. The marker and exact prior executable path protect a different
//! installation's registration during repair and removal.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const NAME: &str = "dev.oxidevault.browser";
const FILENAME: &str = "dev.oxidevault.browser.json";
const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";
const MARKER: &str = "OxideVault browser access (managed by OxideVault)";
const GUARD: &str = ".dev.oxidevault.browser.lock";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    description: String,
    path: PathBuf,
    #[serde(rename = "type")]
    transport: String,
    allowed_origins: Vec<String>,
}

impl Manifest {
    fn owned(&self) -> bool {
        self.name == NAME
            && self.description == MARKER
            && self.transport == "stdio"
            && self.allowed_origins == [ORIGIN]
            && self.path.is_absolute()
    }
}

pub(crate) fn chrome_manifest_directory(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts")
}

/// Apply a user's explicit registration choice for the native host shipped beside this app.
pub(crate) fn configure_current(install: bool) -> io::Result<bool> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(invalid)?;
    let executable = std::env::current_exe()?.canonicalize()?;
    let host = executable.with_file_name("oxidevault-native-host");
    configure_installation(&home, &host, install)
}

fn configure_installation(home: &Path, host: &Path, install: bool) -> io::Result<bool> {
    let directory = chrome_manifest_directory(home);
    let receipts = home.join("Library/Application Support/OxideVault/browser-installations");
    let metadata = fs::symlink_metadata(host)?;
    if !metadata.is_file() {
        return Err(invalid());
    }
    let born = metadata
        .created()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| invalid())?
        .as_nanos();
    let receipt = receipts.join(format!("{}-{}-{born}.json", metadata.dev(), metadata.ino()));
    let previous: Option<PathBuf> = match fs::symlink_metadata(&receipt) {
        Ok(meta) if meta.is_file() && meta.len() <= 8192 => {
            Some(serde_json::from_slice(&fs::read(&receipt)?).map_err(|_| invalid())?)
        }
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // A move preserves the host identity on this volume. A second copy cannot obtain
    // the moved installation's receipt, and an existing old path is never superseded.
    let moved_from = match previous.as_deref() {
        Some(old) if old.is_absolute() && old != host => match fs::symlink_metadata(old) {
            Err(e) if e.kind() == ErrorKind::NotFound => Some(old),
            Err(e) => return Err(e),
            Ok(_) => None,
        },
        _ => None,
    };
    if !install {
        let removed = unregister(&directory, host)?
            || match moved_from {
                Some(old) => unregister(&directory, old)?,
                None => false,
            };
        if removed && previous.is_some() {
            fs::remove_file(receipt)?;
        }
        return Ok(removed);
    }
    DirBuilder::new().recursive(true).mode(0o700).create(&receipts)?;
    let mut temp = NamedTempFile::new_in(&receipts)?;
    serde_json::to_writer(temp.as_file_mut(), host)?;
    temp.as_file().sync_all()?;
    register(&directory, host, moved_from)?;
    temp.persist(receipt)?;
    File::open(receipts)?.sync_all()?;
    Ok(true)
}

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn directory_lock(dir: &Path) -> io::Result<File> {
    if !dir.is_absolute() || !fs::symlink_metadata(dir)?.is_dir() {
        return Err(invalid());
    }
    let path = dir.join(GUARD);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return Err(invalid()),
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    guard.try_lock().map_err(io::Error::from)?;
    Ok(guard)
}

fn existing(path: &Path) -> io::Result<Option<Manifest>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !meta.is_file() || meta.len() > 8192 {
        return Err(invalid());
    }
    serde_json::from_slice(&fs::read(path)?)
        .map(Some)
        .map_err(|_| invalid())
}

/// Register the current executable, or repair an owned registration previously recorded for
/// this installation. Supply the recorded path independently of the shared Chrome manifest.
pub(crate) fn register(directory: &Path, host: &Path, previous_host: Option<&Path>) -> io::Result<()> {
    if !directory.is_absolute() || !host.is_absolute() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let metadata = fs::symlink_metadata(host)?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return Err(invalid());
    }
    DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    let _guard = directory_lock(directory)?;
    let path = directory.join(FILENAME);
    let before = existing(&path)?;
    if let Some(current) = &before {
        if !current.owned() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        if current.path == host {
            return Ok(());
        }
        if Some(current.path.as_path()) != previous_host {
            return Err(ErrorKind::AlreadyExists.into());
        }
    }
    let record = Manifest {
        name: NAME.into(),
        description: MARKER.into(),
        path: host.into(),
        transport: "stdio".into(),
        allowed_origins: vec![ORIGIN.into()],
    };
    let mut temporary = NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), &record)?;
    temporary.write_all(b"\n")?;
    temporary.as_file().sync_all()?;
    if before.is_some() {
        temporary.persist(path)?;
    } else {
        temporary.persist_noclobber(path)?;
    }
    File::open(directory)?.sync_all()
}

/// Remove this installation's manifest. A different owner or missing file is left alone.
pub(crate) fn unregister(directory: &Path, host: &Path) -> io::Result<bool> {
    if !directory.is_absolute() || !host.is_absolute() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let _guard = match directory_lock(directory) {
        Ok(guard) => guard,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let path = directory.join(FILENAME);
    let Some(current) = existing(&path)? else {
        return Ok(false);
    };
    if !current.owned() || current.path != host {
        return Ok(false);
    }
    fs::remove_file(path)?;
    File::open(directory)?.sync_all()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(path: &Path) {
        fs::write(path, b"synthetic").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn repairing_a_moved_host_requires_its_own_receipt() {
        let temp = tempfile::tempdir().expect("temp dir");
        let home = temp.path().canonicalize().expect("home");
        let original = home.join("host");
        let moved = home.join("moved-host");
        let second = home.join("another-host");
        fs::write(&original, b"synthetic").expect("fixture");
        fs::set_permissions(&original, fs::Permissions::from_mode(0o700)).expect("executable");
        fs::copy(&original, &second).expect("independent installation");
        assert!(configure_installation(&home, &original, true).expect("initial install"));
        fs::rename(&original, &moved).expect("move within volume");
        assert!(configure_installation(&home, &second, true).is_err());
        assert!(!configure_installation(&home, &second, false).expect("other removal"));
        assert!(configure_installation(&home, &moved, true).expect("repair"));
        assert!(configure_installation(&home, &moved, false).expect("remove"));
        assert!(!chrome_manifest_directory(&home).join(FILENAME).exists());
    }

    #[test]
    fn install_relocate_and_remove_own_registration() {
        let temp = tempfile::tempdir().unwrap();
        let directory = chrome_manifest_directory(temp.path());
        let old = temp.path().join("old host");
        let new = temp.path().join("moved host");
        host(&old);
        register(&directory, &old, None).unwrap();
        let manifest_path = directory.join(FILENAME);
        let manifest = existing(&manifest_path).unwrap().unwrap();
        assert_eq!(manifest.path, old);
        assert!(manifest.owned());
        fs::rename(&old, &new).unwrap();
        assert_eq!(
            register(&directory, &new, None).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        register(&directory, &new, Some(&old)).unwrap();
        assert!(!unregister(&directory, &old).unwrap());
        assert_eq!(existing(&manifest_path).unwrap().unwrap().path, new);
        assert!(unregister(&directory, &new).unwrap());
        assert!(!unregister(&directory, &new).unwrap());
    }

    #[test]
    fn preserve_unrelated_manifests_and_reject_symlink_destinations() {
        let temp = tempfile::tempdir().unwrap();
        let directory = chrome_manifest_directory(temp.path());
        fs::create_dir_all(&directory).unwrap();
        let helper = temp.path().join("native-host");
        host(&helper);
        let name = directory.join(FILENAME);
        fs::write(&name, b"synthetic other registration").unwrap();
        assert!(register(&directory, &helper, None).is_err());
        assert!(unregister(&directory, &helper).is_err());
        assert_eq!(fs::read(&name).unwrap(), b"synthetic other registration");
        fs::remove_file(&name).unwrap();
        std::os::unix::fs::symlink(&helper, &name).unwrap();
        assert!(register(&directory, &helper, Some(&helper)).is_err());
        assert!(unregister(&directory, &helper).is_err());
        assert_eq!(fs::read(&helper).unwrap(), b"synthetic");
    }
}
