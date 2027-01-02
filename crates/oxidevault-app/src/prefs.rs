//! App preferences: the last opened vault and key-file *paths*, the session timers, auto-save and backup toggles, the
//! vault whose KDBX 4.1 notice was dismissed, and the window layout (two pane widths and whether the tags section is
//! collapsed). Never passwords, key material or entry data.
//!
//! Stored as `key=value` lines in the platform configuration directory.
//! Override the file with `OV_PREFS`, used by tests.
//!
//! @see docs/specs/220-preferences/spec.md [FR-1] [NFR-1]
//! @see docs/specs/220-preferences/design.md [DES-OVR]
//! @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
//! @see docs/specs/220-preferences/design.md [DES-LAYOUT]

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

pub(crate) const IDLE_MINUTES: [u64; 4] = [1, 5, 10, 15];
pub(crate) const CLIPBOARD_SECONDS: [u64; 4] = [10, 15, 30, 60];

/// Allowed widths of the sidebar and the entry list, in logical pixels. A stored value outside its range is
/// ignored and the default is used, so a damaged file can never make a pane unusable.
pub const SIDEBAR_WIDTHS: std::ops::RangeInclusive<u32> = 160..=400;
pub const LIST_WIDTHS: std::ops::RangeInclusive<u32> = 240..=560;
pub const DEFAULT_SIDEBAR_WIDTH: u32 = 220;
pub const DEFAULT_LIST_WIDTH: u32 = 320;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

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
    pub appearance: Appearance,
    /// The one vault whose "saving will write KDBX 4.1" notice was dismissed: a path, like
    /// `last_vault`.
    pub kdbx40_notice_dismissed: Option<PathBuf>,
    /// Width of the sidebar pane, within [`SIDEBAR_WIDTHS`].
    pub sidebar_width: u32,
    /// Width of the entry list pane, within [`LIST_WIDTHS`].
    pub list_width: u32,
    /// The sidebar's tags section is folded away.
    pub tags_collapsed: bool,
    /// Initial disclosure of nested folders, applied only on vault open.
    pub folders_collapsed: bool,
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
            appearance: Appearance::System,
            kdbx40_notice_dismissed: None,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            list_width: DEFAULT_LIST_WIDTH,
            tags_collapsed: false,
            folders_collapsed: false,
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
    // @see docs/specs/220-preferences/spec.md [FR-1]
    // @see docs/specs/220-preferences/design.md [DES-OVR]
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
                Some(("appearance", value)) => {
                    prefs.appearance = Appearance::ALL
                        .into_iter()
                        .find(|mode| mode.key() == value)
                        .unwrap_or_default();
                }
                Some(("kdbx40_notice_dismissed", v)) if !v.is_empty() => {
                    prefs.kdbx40_notice_dismissed = Some(PathBuf::from(v));
                }
                Some(("sidebar_width", v)) => {
                    if let Ok(width) = v.parse()
                        && SIDEBAR_WIDTHS.contains(&width)
                    {
                        prefs.sidebar_width = width;
                    }
                }
                Some(("list_width", v)) => {
                    if let Ok(width) = v.parse()
                        && LIST_WIDTHS.contains(&width)
                    {
                        prefs.list_width = width;
                    }
                }
                Some(("folders_collapsed", v)) => prefs.folders_collapsed = v == "1",
                Some(("tags_collapsed", v)) => prefs.tags_collapsed = v == "1",
                _ => {}
            }
        }
        prefs
    }

    // @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
    // @see docs/specs/220-preferences/design.md [DES-LAYOUT]
    /// Remember the two pane widths (best effort), keeping every other stored value. A width outside its
    /// range is clamped, so the file only ever holds a usable number.
    pub fn store_pane_widths(sidebar: f32, list: f32) {
        let clamp = |value: f32, range: &std::ops::RangeInclusive<u32>| {
            // A NaN or negative width saturates to 0 and lands on the range's lower end.
            (value.round() as u32).clamp(*range.start(), *range.end())
        };
        Self {
            sidebar_width: clamp(sidebar, &SIDEBAR_WIDTHS),
            list_width: clamp(list, &LIST_WIDTHS),
            ..Self::load()
        }
        .save();
    }

    // @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
    // @see docs/specs/220-preferences/design.md [DES-LAYOUT]
    /// Remember whether the tags section is collapsed (best effort), keeping every other stored value.
    pub fn store_tags_collapsed(collapsed: bool) {
        Self {
            tags_collapsed: collapsed,
            ..Self::load()
        }
        .save();
    }

    /// Best effort: a failure to remember a path must never block using the vault.
    pub fn save(&self) {
        let _ = self.try_save();
    }

    // @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
    // @see docs/specs/220-preferences/design.md [DES-WRITE]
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
            + &format!(
                "backup_before_save={}\nappearance={}\n",
                self.backup_before_save,
                self.appearance.key()
            )
            + &line("kdbx40_notice_dismissed", &self.kdbx40_notice_dismissed)
            + &format!(
                "idle_minutes={}\nclipboard_seconds={}\n",
                self.idle_minutes, self.clipboard_seconds
            )
            + &format!(
                "sidebar_width={}\nlist_width={}\ntags_collapsed={}\nfolders_collapsed={}\n",
                self.sidebar_width,
                self.list_width,
                u8::from(self.tags_collapsed),
                u8::from(self.folders_collapsed)
            );
        // A short write must leave the previous timers and other preferences usable.
        let mut pending = NamedTempFile::new_in(dir)?;
        pending.write_all(text.as_bytes())?;
        pending.as_file().sync_all()?;
        pending.persist(file)?;
        Ok(())
    }
}
