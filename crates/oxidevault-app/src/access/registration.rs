//! Explicit per-user native-messaging registration for each supported browser. Every browser
//! reads its own folder, so each gets its own manifest. A stable sidecar lock serializes
//! cooperating installations. The marker and exact prior executable path protect a different
//! installation's registration during repair and removal.
// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
// @see docs/specs/430-browser-fill/spec.md [FR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const NAME: &str = "dev.oxidevault.browser";
const FILENAME: &str = "dev.oxidevault.browser.json";
const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";
const GECKO_ID: &str = "browser@oxidevault.dev";
const MARKER: &str = "OxideVault browser access (managed by OxideVault)";
const GUARD: &str = ".dev.oxidevault.browser.lock";
const SUPPORT: &str = "Library/Application Support";

/// A browser with its own native-messaging folder. A browser that reads another
/// browser's folder needs no entry of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Browser {
    Chrome,
    Chromium,
    Edge,
    Firefox,
}

/// What one browser's folder holds for this installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The browser has neither a per-user folder nor an application, so it is not installed.
    BrowserAbsent,
    /// The browser's application exists but it has never run, so it has no per-user folder
    /// yet. Registering creates the folder it will read at its first start.
    NeverOpened,
    NotRegistered,
    /// The manifest is ours and names this installation's helper.
    Registered,
    /// The manifest is ours but names a helper at another path: a moved installation,
    /// which repair can update, or a second installation, which repair refuses.
    OtherInstallation,
    /// Something else occupies the manifest's place. It is never overwritten or removed.
    Foreign,
}

impl Browser {
    pub(crate) const ALL: [Self; 4] = [Self::Chrome, Self::Chromium, Self::Edge, Self::Firefox];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Chromium => "Chromium",
            Self::Edge => "Edge",
            Self::Firefox => "Firefox",
        }
    }

    /// Per-user folders whose presence shows the browser has run for this user.
    fn data_folders(self) -> &'static [&'static str] {
        match self {
            Self::Chrome => &["Google/Chrome"],
            Self::Chromium => &["Chromium"],
            Self::Edge => &["Microsoft Edge"],
            // Profiles live in one folder and native manifests in the other.
            Self::Firefox => &["Firefox", "Mozilla"],
        }
    }

    pub(crate) fn manifest_directory(self, home: &Path) -> PathBuf {
        let folder = match self {
            Self::Chrome => "Google/Chrome",
            Self::Chromium => "Chromium",
            Self::Edge => "Microsoft Edge",
            Self::Firefox => "Mozilla",
        };
        home.join(SUPPORT).join(folder).join("NativeMessagingHosts")
    }

    /// The application bundle's fixed name.
    fn application(self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome.app",
            Self::Chromium => "Chromium.app",
            Self::Edge => "Microsoft Edge.app",
            Self::Firefox => "Firefox.app",
        }
    }

    /// Whether the application exists in one of `roots`, by its fixed name. Only the
    /// existence of the folder is looked at, through a link too, because a package manager
    /// may link the bundle in. Nothing is opened or run.
    fn installed_in(self, roots: &[PathBuf]) -> bool {
        roots.iter().any(|root| root.join(self.application()).is_dir())
    }

    fn present(self, home: &Path) -> bool {
        self.data_folders()
            .iter()
            .any(|folder| fs::symlink_metadata(home.join(SUPPORT).join(folder)).is_ok_and(|meta| meta.is_dir()))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    description: String,
    path: PathBuf,
    #[serde(rename = "type")]
    transport: String,
    // The Chromium family names the caller by origin and Firefox by extension identifier.
    // Firefox rejects a manifest with a property it does not know, so write only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    allowed_origins: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    allowed_extensions: Option<Vec<String>>,
}

impl Manifest {
    fn new(browser: Browser, host: &Path) -> Self {
        let (allowed_origins, allowed_extensions) = match browser {
            Browser::Firefox => (None, Some(vec![GECKO_ID.into()])),
            _ => (Some(vec![ORIGIN.into()]), None),
        };
        Self {
            name: NAME.into(),
            description: MARKER.into(),
            path: host.into(),
            transport: "stdio".into(),
            allowed_origins,
            allowed_extensions,
        }
    }

    fn owned(&self, browser: Browser) -> bool {
        let expected = Self::new(browser, &self.path);
        self.name == NAME
            && self.description == MARKER
            && self.transport == "stdio"
            && self.allowed_origins == expected.allowed_origins
            && self.allowed_extensions == expected.allowed_extensions
            && self.path.is_absolute()
    }
}

fn current_installation() -> io::Result<(PathBuf, PathBuf)> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(invalid)?;
    let executable = std::env::current_exe()?.canonicalize()?;
    Ok((home, executable.with_file_name("oxidevault-native-host")))
}

/// Apply a user's explicit registration choice for the native host shipped beside this app.
///
/// Registering covers Chrome and every other browser whose folder is present. Removing
/// covers every browser. Each folder is attempted, and the first failure is reported
/// after the rest. Returns whether any folder changed or is now registered.
#[allow(
    dead_code,
    reason = "the screen configures one browser at a time; the combined choice is kept with its tests"
)]
pub(crate) fn configure_current(install: bool) -> io::Result<bool> {
    let (home, host) = current_installation()?;
    configure_all(&home, &host, install)
}

/// Register or repair (`install`), or remove, this installation's manifest for one browser.
///
/// Registering returns `Ok(true)`. Removing returns whether a manifest was removed. A
/// manifest that is not ours, or that belongs to another installation still in place,
/// is refused with `AlreadyExists` on registering and left alone on removing.
pub(crate) fn configure_browser(browser: Browser, install: bool) -> io::Result<bool> {
    let (home, host) = current_installation()?;
    configure_installation(&home, &host, browser, install)
}

/// Report what one browser's folder holds for this installation. Reads only.
pub(crate) fn browser_state(browser: Browser) -> io::Result<State> {
    let (home, host) = current_installation()?;
    state_with(&home, &host, browser, &application_roots(&home))
}

/// The folders a browser application is looked for in: the system one and the user's own.
fn application_roots(home: &Path) -> [PathBuf; 2] {
    [PathBuf::from("/Applications"), home.join("Applications")]
}

/// [`browser_state`] for a given home folder. Applications are looked for only below that
/// home, never in the system's `/Applications`, so a synthetic home gives the same answer on
/// every machine.
pub(crate) fn state_in(home: &Path, host: &Path, browser: Browser) -> io::Result<State> {
    state_with(home, host, browser, &[home.join("Applications")])
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// [`state_in`] with the folders to look for the application in.
///
/// A browser counts as installed when its profile folder or its application exists. One
/// that is installed and has never run has no profile folder, so it is reported as
/// [`State::NeverOpened`] and can be registered.
pub(crate) fn state_with(home: &Path, host: &Path, browser: Browser, roots: &[PathBuf]) -> io::Result<State> {
    match existing(&browser.manifest_directory(home).join(FILENAME)) {
        Ok(Some(manifest)) if !manifest.owned(browser) => Ok(State::Foreign),
        Ok(Some(manifest)) if manifest.path == host => Ok(State::Registered),
        Ok(Some(_)) => Ok(State::OtherInstallation),
        Ok(None) if browser.present(home) => Ok(State::NotRegistered),
        Ok(None) if browser.installed_in(roots) => Ok(State::NeverOpened),
        Ok(None) => Ok(State::BrowserAbsent),
        Err(error) if error.kind() == ErrorKind::InvalidData => Ok(State::Foreign),
        Err(error) => Err(error),
    }
}

fn configure_all(home: &Path, host: &Path, install: bool) -> io::Result<bool> {
    let mut changed = false;
    let mut failure = None;
    for browser in Browser::ALL {
        if install && browser != Browser::Chrome && !browser.present(home) {
            continue;
        }
        match configure_installation(home, host, browser, install) {
            Ok(done) => changed |= done,
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    failure.map_or(Ok(changed), Err)
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
pub(crate) fn configure_installation(home: &Path, host: &Path, browser: Browser, install: bool) -> io::Result<bool> {
    let directory = browser.manifest_directory(home);
    let receipts = home.join(SUPPORT).join("OxideVault/browser-installations");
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
        let removed = unregister(browser, &directory, host)?
            || match moved_from {
                Some(old) => unregister(browser, &directory, old)?,
                None => false,
            };
        // The receipt also serves the other browsers. Keep it while any of them still
        // holds a manifest that only this receipt can repair or remove.
        let in_use = Browser::ALL.iter().any(|other| {
            matches!(
                existing(&other.manifest_directory(home).join(FILENAME)),
                Ok(Some(manifest)) if manifest.owned(*other)
                    && (manifest.path == host || Some(manifest.path.as_path()) == moved_from)
            )
        });
        if removed && previous.is_some() && !in_use {
            fs::remove_file(receipt)?;
        }
        return Ok(removed);
    }
    DirBuilder::new().recursive(true).mode(0o700).create(&receipts)?;
    let mut temp = NamedTempFile::new_in(&receipts)?;
    // After a move, keep the recorded old path until every browser has been repaired.
    let pending_repair = moved_from.is_some_and(|old| {
        Browser::ALL.iter().any(|other| {
            *other != browser
                && matches!(
                    existing(&other.manifest_directory(home).join(FILENAME)),
                    Ok(Some(manifest)) if manifest.owned(*other) && manifest.path == old
                )
        })
    });
    register(browser, &directory, host, moved_from)?;
    if pending_repair {
        return Ok(true);
    }
    serde_json::to_writer(temp.as_file_mut(), host)?;
    temp.as_file().sync_all()?;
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
/// this installation. Supply the recorded path independently of the shared browser manifest.
pub(crate) fn register(
    browser: Browser,
    directory: &Path,
    host: &Path,
    previous_host: Option<&Path>,
) -> io::Result<()> {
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
        if !current.owned(browser) {
            return Err(ErrorKind::AlreadyExists.into());
        }
        if current.path == host {
            return Ok(());
        }
        if Some(current.path.as_path()) != previous_host {
            return Err(ErrorKind::AlreadyExists.into());
        }
    }
    let record = Manifest::new(browser, host);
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
pub(crate) fn unregister(browser: Browser, directory: &Path, host: &Path) -> io::Result<bool> {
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
    if !current.owned(browser) || current.path != host {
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

    fn home() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("temp dir");
        let home = temp.path().canonicalize().expect("home");
        (temp, home)
    }

    fn manifest_json(home: &Path, browser: Browser) -> serde_json::Value {
        serde_json::from_slice(&fs::read(browser.manifest_directory(home).join(FILENAME)).unwrap()).unwrap()
    }

    #[test]
    fn repairing_a_moved_host_requires_its_own_receipt() {
        for browser in Browser::ALL {
            let (_temp, home) = home();
            let original = home.join("host");
            let moved = home.join("moved-host");
            let second = home.join("another-host");
            host(&original);
            fs::copy(&original, &second).expect("independent installation");
            assert!(configure_installation(&home, &original, browser, true).expect("initial install"));
            fs::rename(&original, &moved).expect("move within volume");
            assert_eq!(state_in(&home, &moved, browser).unwrap(), State::OtherInstallation);
            assert!(configure_installation(&home, &second, browser, true).is_err());
            assert!(!configure_installation(&home, &second, browser, false).expect("other removal"));
            assert!(configure_installation(&home, &moved, browser, true).expect("repair"));
            assert_eq!(state_in(&home, &moved, browser).unwrap(), State::Registered);
            assert!(configure_installation(&home, &moved, browser, false).expect("remove"));
            assert!(!browser.manifest_directory(&home).join(FILENAME).exists());
        }
    }

    #[test]
    fn install_relocate_and_remove_own_registration() {
        for browser in Browser::ALL {
            let temp = tempfile::tempdir().unwrap();
            let directory = browser.manifest_directory(temp.path());
            let old = temp.path().join("old host");
            let new = temp.path().join("moved host");
            host(&old);
            register(browser, &directory, &old, None).unwrap();
            let manifest_path = directory.join(FILENAME);
            let manifest = existing(&manifest_path).unwrap().unwrap();
            assert_eq!(manifest.path, old);
            assert!(manifest.owned(browser));
            fs::rename(&old, &new).unwrap();
            assert_eq!(
                register(browser, &directory, &new, None).unwrap_err().kind(),
                ErrorKind::AlreadyExists
            );
            register(browser, &directory, &new, Some(&old)).unwrap();
            assert!(!unregister(browser, &directory, &old).unwrap());
            assert_eq!(existing(&manifest_path).unwrap().unwrap().path, new);
            assert!(unregister(browser, &directory, &new).unwrap());
            assert!(!unregister(browser, &directory, &new).unwrap());
        }
    }

    #[test]
    fn preserve_unrelated_manifests_and_reject_symlink_destinations() {
        for browser in Browser::ALL {
            let (_temp, home) = home();
            let directory = browser.manifest_directory(&home);
            fs::create_dir_all(&directory).unwrap();
            let helper = home.join("native-host");
            host(&helper);
            let name = directory.join(FILENAME);
            fs::write(&name, b"synthetic other registration").unwrap();
            assert_eq!(state_in(&home, &helper, browser).unwrap(), State::Foreign);
            assert!(register(browser, &directory, &helper, None).is_err());
            assert!(unregister(browser, &directory, &helper).is_err());
            assert!(configure_installation(&home, &helper, browser, true).is_err());
            assert!(configure_installation(&home, &helper, browser, false).is_err());
            assert_eq!(fs::read(&name).unwrap(), b"synthetic other registration");
            fs::remove_file(&name).unwrap();
            std::os::unix::fs::symlink(&helper, &name).unwrap();
            assert_eq!(state_in(&home, &helper, browser).unwrap(), State::Foreign);
            assert!(register(browser, &directory, &helper, Some(&helper)).is_err());
            assert!(unregister(browser, &directory, &helper).is_err());
            assert_eq!(fs::read(&helper).unwrap(), b"synthetic");
        }
    }

    #[test]
    fn each_browser_gets_its_own_folder_and_caller_form() {
        let (_temp, home) = home();
        let helper = home.join("native-host");
        host(&helper);
        let support = home.join(SUPPORT);
        for (browser, folder) in [
            (Browser::Chrome, "Google/Chrome/NativeMessagingHosts"),
            (Browser::Chromium, "Chromium/NativeMessagingHosts"),
            (Browser::Edge, "Microsoft Edge/NativeMessagingHosts"),
            (Browser::Firefox, "Mozilla/NativeMessagingHosts"),
        ] {
            assert_eq!(browser.manifest_directory(&home), support.join(folder));
            assert_eq!(state_in(&home, &helper, browser).unwrap(), State::BrowserAbsent);
            assert!(configure_installation(&home, &helper, browser, true).unwrap());
            assert_eq!(state_in(&home, &helper, browser).unwrap(), State::Registered);
            let manifest = manifest_json(&home, browser);
            let mut expected = serde_json::json!({
                "name": NAME,
                "description": MARKER,
                "path": helper,
                "type": "stdio",
            });
            if browser == Browser::Firefox {
                expected["allowed_extensions"] = serde_json::json!([GECKO_ID]);
            } else {
                expected["allowed_origins"] = serde_json::json!([ORIGIN]);
            }
            assert_eq!(manifest, expected, "{}", browser.label());
        }
        // A manifest written for one family is not accepted as ours in the other's folder.
        let chrome = Browser::Chrome.manifest_directory(&home).join(FILENAME);
        let firefox = Browser::Firefox.manifest_directory(&home).join(FILENAME);
        fs::copy(&chrome, &firefox).unwrap();
        assert_eq!(state_in(&home, &helper, Browser::Firefox).unwrap(), State::Foreign);
        assert!(configure_installation(&home, &helper, Browser::Firefox, true).is_err());
        assert!(!configure_installation(&home, &helper, Browser::Firefox, false).unwrap());
        assert_eq!(fs::read(&firefox).unwrap(), fs::read(&chrome).unwrap());
    }

    #[test]
    fn the_combined_choice_skips_absent_browsers_and_never_touches_a_foreign_manifest() {
        let (_temp, home) = home();
        let helper = home.join("native-host");
        host(&helper);
        let support = home.join(SUPPORT);
        fs::create_dir_all(support.join("Firefox")).unwrap();
        let edge = Browser::Edge.manifest_directory(&home);
        fs::create_dir_all(&edge).unwrap();
        fs::write(edge.join(FILENAME), b"synthetic other registration").unwrap();
        assert_eq!(
            state_in(&home, &helper, Browser::Firefox).unwrap(),
            State::NotRegistered
        );
        // The foreign manifest is reported, and the other folders are still handled.
        assert!(configure_all(&home, &helper, true).is_err());
        assert_eq!(
            Browser::ALL.map(|browser| state_in(&home, &helper, browser).unwrap()),
            [
                State::Registered,
                State::BrowserAbsent,
                State::Foreign,
                State::Registered
            ]
        );
        assert!(!support.join("Chromium").exists());
        assert!(configure_all(&home, &helper, false).is_err());
        assert_eq!(fs::read(edge.join(FILENAME)).unwrap(), b"synthetic other registration");
        assert_eq!(
            Browser::ALL.map(|browser| state_in(&home, &helper, browser).unwrap()),
            [
                State::NotRegistered,
                State::BrowserAbsent,
                State::Foreign,
                State::NotRegistered
            ]
        );
    }

    #[test]
    fn a_moved_installation_repairs_every_browser_before_forgetting_its_old_path() {
        let (_temp, home) = home();
        let original = home.join("host");
        let moved = home.join("moved-host");
        host(&original);
        for browser in Browser::ALL {
            assert!(configure_installation(&home, &original, browser, true).unwrap());
        }
        fs::rename(&original, &moved).unwrap();
        // Repair one browser at a time, as the per-browser controls do.
        for browser in Browser::ALL {
            assert_eq!(state_in(&home, &moved, browser).unwrap(), State::OtherInstallation);
            assert!(configure_installation(&home, &moved, browser, true).unwrap());
            assert_eq!(state_in(&home, &moved, browser).unwrap(), State::Registered);
        }
        // Removing one browser keeps the receipt the others need.
        assert!(configure_installation(&home, &moved, Browser::Chrome, false).unwrap());
        fs::rename(&moved, &original).unwrap();
        assert!(configure_installation(&home, &original, Browser::Firefox, true).unwrap());
        assert!(configure_all(&home, &original, false).unwrap());
        for browser in Browser::ALL {
            assert!(!browser.manifest_directory(&home).join(FILENAME).exists());
        }
    }

    #[test]
    fn an_installed_browser_that_never_ran_is_found_by_its_application() {
        let (_temp, home) = home();
        let helper = home.join("native-host");
        host(&helper);
        let roots = [home.join("Applications"), home.join("System Applications")];
        for browser in Browser::ALL {
            assert_eq!(
                state_with(&home, &helper, browser, &roots).unwrap(),
                State::BrowserAbsent
            );
        }
        // Each browser's own fixed bundle name, in either folder, and nothing else.
        fs::create_dir_all(roots[0].join("Google Chrome.app")).unwrap();
        fs::create_dir_all(roots[1].join("Firefox.app")).unwrap();
        fs::create_dir_all(roots[0].join("Chromium Fork.app")).unwrap();
        fs::write(roots[0].join("Microsoft Edge.app"), b"a file is not an application").unwrap();
        assert_eq!(
            Browser::ALL.map(|browser| state_with(&home, &helper, browser, &roots).unwrap()),
            [
                State::NeverOpened,
                State::BrowserAbsent,
                State::BrowserAbsent,
                State::NeverOpened
            ]
        );
        // Once the profile folder exists the browser has run.
        fs::create_dir_all(home.join(SUPPORT).join("Google/Chrome")).unwrap();
        assert_eq!(
            state_with(&home, &helper, Browser::Chrome, &roots).unwrap(),
            State::NotRegistered
        );
        // Registering the never-opened browser works and reads back as registered.
        assert!(configure_installation(&home, &helper, Browser::Firefox, true).unwrap());
        assert_eq!(
            state_with(&home, &helper, Browser::Firefox, &roots).unwrap(),
            State::Registered
        );
    }
}
