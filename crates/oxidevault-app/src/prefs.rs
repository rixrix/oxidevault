//! App preferences: the last opened vault and key-file *paths*, the session timers, auto-save and backup toggles, and
//! the vault whose KDBX 4.1 notice was dismissed. Never passwords, key material
//! or entry data.
//!
//! Stored as `key=value` lines in the platform configuration directory.
//! Override the file with `OV_PREFS`, used by tests.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-1] [DES-SEC]
//! @see docs/specs/900-sprint/08-security-timers/08-security-timers.md [FR-1] [DES-TIMERS]

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

pub(crate) const IDLE_MINUTES: [u64; 4] = [1, 5, 10, 15];
pub(crate) const CLIPBOARD_SECONDS: [u64; 4] = [10, 15, 30, 60];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub last_vault: Option<PathBuf>,
    pub last_key_file: Option<PathBuf>,
    /// Save to disk after every change (off by default).
    pub auto_save: bool,
    pub idle_minutes: u64,
    pub clipboard_seconds: u64,
    /// Keep the previous file as `<name>.old.kdbx` beside the vault when saving (on by default).
    pub backup_before_save: bool,
    /// The one vault whose "saving will write KDBX 4.1" notice was dismissed: a path, like
    /// `last_vault`.
    pub kdbx40_notice_dismissed: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            last_vault: None,
            last_key_file: None,
            auto_save: false,
            idle_minutes: 5,
            clipboard_seconds: 30,
            backup_before_save: true,
            kdbx40_notice_dismissed: None,
        }
    }
}

static FILE_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Use a different preferences file for this process (tests).
pub fn set_file_override(path: PathBuf) {
    if let Ok(mut slot) = FILE_OVERRIDE.lock() {
        *slot = Some(path);
    }
}

fn file() -> Option<PathBuf> {
    if let Some(path) = FILE_OVERRIDE.lock().ok().and_then(|slot| slot.clone()) {
        return Some(path);
    }
    if let Some(path) = std::env::var_os("OV_PREFS") {
        return Some(PathBuf::from(path));
    }
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|path| PathBuf::from(path).is_absolute())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    #[cfg(target_os = "windows")]
    let base = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(base.join("OxideVault/prefs.conf"))
}

impl Prefs {
    pub fn load() -> Self {
        let mut prefs = Self::default();
        let Some(text) = file().and_then(|f| std::fs::read_to_string(f).ok()) else {
            return prefs;
        };
        for line in text.lines() {
            match line.split_once('=') {
                Some(("last_vault", v)) if !v.is_empty() => prefs.last_vault = Some(PathBuf::from(v)),
                Some(("last_key_file", v)) if !v.is_empty() => prefs.last_key_file = Some(PathBuf::from(v)),
                Some(("idle_minutes", v)) => {
                    if let Ok(minutes) = v.parse()
                        && IDLE_MINUTES.contains(&minutes)
                    {
                        prefs.idle_minutes = minutes;
                    }
                }
                Some(("clipboard_seconds", v)) => {
                    if let Ok(seconds) = v.parse()
                        && CLIPBOARD_SECONDS.contains(&seconds)
                    {
                        prefs.clipboard_seconds = seconds;
                    }
                }
                Some(("auto_save", v)) => prefs.auto_save = v == "true",
                Some(("backup_before_save", v)) => prefs.backup_before_save = v != "false",
                Some(("kdbx40_notice_dismissed", v)) if !v.is_empty() => {
                    prefs.kdbx40_notice_dismissed = Some(PathBuf::from(v));
                }
                _ => {}
            }
        }
        prefs
    }

    /// Best effort: a failure to remember a path must never block using the vault.
    pub fn save(&self) {
        let _ = self.try_save();
    }

    pub(crate) fn try_save(&self) -> io::Result<()> {
        let file = file().ok_or_else(|| io::Error::other("No preferences directory available"))?;
        let dir = file
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let line = |key: &str, value: &Option<PathBuf>| {
            format!(
                "{key}={}\n",
                value
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        };
        let text = line("last_vault", &self.last_vault)
            + &line("last_key_file", &self.last_key_file)
            + &format!("auto_save={}\n", self.auto_save)
            + &format!("backup_before_save={}\n", self.backup_before_save)
            + &line("kdbx40_notice_dismissed", &self.kdbx40_notice_dismissed)
            + &format!(
                "idle_minutes={}\nclipboard_seconds={}\n",
                self.idle_minutes, self.clipboard_seconds
            );
        // A short write must leave the previous timers and other preferences usable.
        let mut pending = NamedTempFile::new_in(dir)?;
        pending.write_all(text.as_bytes())?;
        pending.as_file().sync_all()?;
        pending.persist(file)?;
        Ok(())
    }
}
