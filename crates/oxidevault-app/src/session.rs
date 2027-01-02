//! The unlocked session: the one object every pane reads from and sends commands through.
//!
//! Panes hold an `Entity<Session>`, observe it, and call its methods. They never own vault
//! data themselves, so each pane can be developed and replaced independently.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-OVR]
//! @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
//! @see docs/specs/230-session-safeguards/design.md [DES-COVER]
//! @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
//! @see docs/specs/230-session-safeguards/design.md [DES-CLIP]

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, AppContext as _, ClipboardItem, Context, EventEmitter, SharedString};
use oxidevault_core::{
    Command, Credentials, EntryDetail, EntryId, EntrySummary, GroupId, GroupNode, ImportPlan, Outcome, Preservation,
    SaveError, SearchScope, SecretString, VaultError, VaultService, VaultSettings,
};

use crate::dialogs::Prompt;
use crate::notify_ui::{Countdown, Notice};
use crate::prefs::Prefs;
use crate::settings_ui::STANDARD_ARGON2;

/// What a pane asks the detail pane to open (set by menus, taken by the detail view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorRequest {
    New,
    Edit,
}

/// The last destructive action, offered as "Undo" in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undo {
    /// An entry was moved to the recycle bin; undo restores it.
    RestoreEntry(EntryId),
    /// An import is in memory and not saved; undo restores the vault's checkpoint exactly.
    DiscardImport,
}

impl Undo {
    /// The button label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::RestoreEntry(_) => "Undo",
            Self::DiscardImport => "Discard import",
        }
    }
}

pub enum SessionEvent {
    /// The vault was locked; the session holds no data any more.
    Locked,
    SwitchTo(PathBuf),
    /// Locked as above, and the app quits next.
    Quit,
}

/// The answer to [`Session::check_credentials`]. True means the window is no longer covered.
pub(crate) struct CredentialsChecked(pub(crate) bool);

// @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
// @see docs/specs/230-session-safeguards/design.md [DES-COVER]
/// Where the vault is while the window is covered. [`Session::service`] is empty for all of that
/// time, so every command, save, export and settings change is refused by the same check that
/// refuses them during a save, also when it comes from a file picker that was open before.
enum Cover {
    /// The window is not covered.
    Off,
    Held(Box<VaultService>),
    /// A save or upgrade that was already running has the vault and hands it back here.
    Away,
    /// A background thread compares credentials with the vault.
    Checking {
        dirty: bool,
    },
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
/// Recovery belongs to this unlocked session. Only the copied revision can be left without
/// another unsaved-changes decision.
pub(crate) enum Recovery {
    Needed,
    Copied {
        path: PathBuf,
        revision: u64,
        new_credentials: bool,
    },
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// A local access binding with no field value. Git hosts have no project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryUse {
    pub entry: EntryId,
    pub project: Option<(PathBuf, Option<String>)>,
    /// The project alias or the exact Git host.
    pub name: String,
    pub field: String,
}

/// The warning shown before a bound entry is deleted or moved. It names how many bindings the
/// entry has and where the first few are.
pub fn bound_entry_warning(title: &str, uses: &[&EntryUse], moving: bool) -> String {
    let count = uses.len();
    let bindings = binding_count(count);
    let places = uses
        .iter()
        .take(3)
        .map(|used| {
            let Some((path, _)) = &used.project else {
                return format!("Git host {}", used.name.escape_debug());
            };
            let folder = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            format!("{} in {}", used.name, folder.escape_debug())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let more = if count > 3 {
        format!(" and {} more", count - 3)
    } else {
        String::new()
    };
    let title = title.escape_debug();
    if moving {
        format!(
            "\u{201c}{title}\u{201d} has {bindings} in local access ({places}{more}). Moving it keeps them, \
             because they follow the entry, not its group. A timed approval that covers it will end, \
             because the entry no longer matches what you approved."
        )
    } else {
        format!(
            "\u{201c}{title}\u{201d} has {bindings} in local access ({places}{more}). Deleting it stops \
             those keys from receiving a value until you bind them to another entry. A timed approval that covers it will end."
        )
    }
}

/// `1 binding`, `3 bindings`.
pub fn binding_count(count: usize) -> String {
    if count == 1 {
        "1 binding".to_owned()
    } else {
        format!("{count} bindings")
    }
}

pub struct Session {
    /// `None` only while a save runs on the background executor, while the window is covered, or
    /// after locking.
    service: Option<VaultService>,
    cover: Cover,
    /// Detect even a very short background handoff between two foreground polls.
    #[cfg(target_os = "macos")]
    pub(crate) access_generation: u64,
    pub name: SharedString,
    pub read_only_reason: Option<SharedString>,
    pub scope: SearchScope,
    pub query: String,
    pub results: Vec<EntrySummary>,
    pub selected: Option<EntryId>,
    pub detail: Option<EntryDetail>,
    /// `None` until the core provides the group tree.
    pub tree: Option<GroupNode>,
    pub tags: Vec<String>,
    pub status: Option<SharedString>,
    /// Bumped whenever vault data changes, so panes know to rebuild what they show.
    pub revision: u64,
    /// The open confirmation / input dialog, if any (rendered by `dialogs::Dialogs`).
    pub prompt: Option<Prompt>,
    pub undo: Option<Undo>,
    /// Pending request for the detail pane to open the editor.
    pub editor_request: Option<EditorRequest>,
    /// Pending request to show another entry; the detail pane answers it, because it may have to
    /// ask about an open editor first.
    pub select_request: Option<EntryId>,
    /// Pending request to duplicate an entry; the detail pane answers it, because it may have
    /// to ask about an open editor first.
    pub duplicate_request: Option<EntryId>,
    /// Save to disk after every change (preference; off by default).
    pub auto_save: bool,
    pub(crate) idle_minutes: u64,
    pub(crate) clipboard_seconds: u64,
    /// Show the notice that saving will write KDBX 4.1 for a vault opened as KDBX 4.0.
    kdbx40_notice: bool,
    saving: bool,
    /// The KDBX 3 to 4 upgrade is running in the background.
    upgrading: bool,
    /// The key file to remember once the save that applies a master-key change succeeds
    /// (`Some(None)` means the change removed the key file).
    pending_key_file: Option<Option<PathBuf>>,
    /// Lock as soon as the running save succeeds ("Save and lock").
    after_save: Option<SessionEvent>,
    pub(crate) recovery: Option<Recovery>,
    /// Where local access uses entries, set by the desktop whenever its bindings change.
    pub entry_uses: Vec<EntryUse>,
    /// A project the entry detail asked the local access screen to show: folder and environment.
    pub project_link: Option<(PathBuf, Option<String>)>,
    /// Bumped on every copy, so an older clear timer doesn't wipe a newer copy.
    clipboard_generation: u64,
    last_copied: Option<SecretString>,
}

impl EventEmitter<SessionEvent> for Session {}
impl EventEmitter<Notice> for Session {}
impl EventEmitter<CredentialsChecked> for Session {}

impl Session {
    pub fn new(service: VaultService, _cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::load();
        let kdbx40_notice =
            service.opened_as_kdbx40() && prefs.kdbx40_notice_dismissed.as_deref() != Some(service.path());
        let mut this = Self {
            name: service.name().into(),
            read_only_reason: read_only_reason(&service),
            service: Some(service),
            cover: Cover::Off,
            #[cfg(target_os = "macos")]
            access_generation: 0,
            scope: SearchScope::All,
            query: String::new(),
            results: Vec::new(),
            selected: None,
            detail: None,
            tree: None,
            tags: Vec::new(),
            status: None,
            revision: 0,
            prompt: None,
            undo: None,
            editor_request: None,
            select_request: None,
            duplicate_request: None,
            auto_save: prefs.auto_save,
            idle_minutes: prefs.idle_minutes,
            clipboard_seconds: prefs.clipboard_seconds,
            kdbx40_notice,
            saving: false,
            upgrading: false,
            pending_key_file: None,
            after_save: None,
            recovery: None,
            entry_uses: Vec::new(),
            project_link: None,
            clipboard_generation: 0,
            last_copied: None,
        };
        this.reload();
        this
    }

    // ---- state ----

    #[cfg(target_os = "macos")]
    pub(crate) fn access_service(&self) -> Option<&VaultService> {
        self.held_service()
    }

    /// The vault, whether or not the window is covered. For facts about it and for local access,
    /// which has its own idle rules. Commands use `service`, which a cover empties.
    fn held_service(&self) -> Option<&VaultService> {
        match &self.cover {
            Cover::Held(service) => Some(service),
            _ => self.service.as_ref(),
        }
    }

    /// Take the vault back from a background thread.
    fn put_service(&mut self, service: VaultService) {
        if self.is_covered() {
            self.cover = Cover::Held(Box::new(service));
        } else {
            self.service = Some(service);
        }
    }

    fn take_service(&mut self) -> Option<VaultService> {
        #[cfg(target_os = "macos")]
        {
            self.access_generation = self.access_generation.wrapping_add(1);
        }
        self.service.take()
    }

    pub fn is_writable(&self) -> bool {
        self.read_only_reason.is_none()
    }

    pub fn is_dirty(&self) -> bool {
        match self.cover {
            Cover::Checking { dirty } => dirty,
            _ => self.held_service().is_some_and(VaultService::is_dirty),
        }
    }

    // @see docs/specs/150-vault-health/spec.md [FR-1]
    // @see docs/specs/150-vault-health/design.md [DES-OVR]
    pub(crate) fn health_scan(&self) -> Option<oxidevault_core::HealthScan> {
        self.service
            .as_ref()
            .map(|service| service.health_scan(jiff::Timestamp::now().as_second()))
    }

    pub fn is_saving(&self) -> bool {
        self.saving
    }

    /// True while a save, the format upgrade or a check of credentials holds the vault on a
    /// background thread.
    pub fn is_busy(&self) -> bool {
        self.saving || self.upgrading || matches!(self.cover, Cover::Checking { .. })
    }

    /// True while the window is covered. The vault takes no command then.
    pub fn is_covered(&self) -> bool {
        !matches!(self.cover, Cover::Off)
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// Cover the vault after the idle time. Only [`Session::check_credentials`] undoes this.
    pub(crate) fn cover(&mut self, cx: &mut Context<Self>) {
        if self.is_covered() {
            return;
        }
        self.cover = match self.service.take() {
            Some(service) => Cover::Held(Box::new(service)),
            None => Cover::Away,
        };
        cx.notify();
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// Compare credentials with the covered vault on a background thread, and uncover it if they
    /// are its own. Emits [`CredentialsChecked`]. Returns false, without a check, when a save,
    /// an upgrade or another check has the vault.
    pub(crate) fn check_credentials(&mut self, credentials: Credentials, cx: &mut Context<Self>) -> bool {
        let dirty = self.is_dirty();
        let service = match std::mem::replace(&mut self.cover, Cover::Checking { dirty }) {
            Cover::Held(service) => service,
            other => {
                self.cover = other;
                return false;
            }
        };
        cx.notify();
        let task = cx.background_spawn(async move {
            let accepted = service.verify_credentials(credentials).is_ok();
            (service, accepted)
        });
        // Detached: the vault comes back here whatever happens to the view that asked.
        cx.spawn(async move |this, cx| {
            let (service, accepted) = task.await;
            this.update(cx, |this, cx| {
                // The person quit without waiting for the answer, so there is no session to
                // give the vault back to.
                if !matches!(this.cover, Cover::Checking { .. }) {
                    service.lock();
                    return;
                }
                if accepted {
                    this.cover = Cover::Off;
                    this.service = Some(*service);
                    // An upgrade that finished meanwhile could not refresh these.
                    this.reload();
                } else {
                    this.cover = Cover::Held(service);
                }
                cx.emit(CredentialsChecked(accepted));
                cx.notify();
            })
            .ok();
        })
        .detach();
        true
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// The key file to offer on the cover: the one remembered for this vault, as on the unlock
    /// screen. `None` without a password in the vault's credentials, because the key file alone
    /// would then open it for anyone. A file from an unsaved master-key change is not offered: it
    /// would show that the key was changed.
    pub(crate) fn offered_key_file(&self) -> Option<PathBuf> {
        if !self.held_service().is_some_and(VaultService::has_password) {
            return None;
        }
        let prefs = Prefs::load();
        prefs
            .last_key_file
            .filter(|file| prefs.last_vault.as_deref() == self.current_path() && file.exists())
    }

    pub(crate) fn is_upgrading(&self) -> bool {
        self.upgrading
    }

    /// True if the vault is read-only only because it is KDBX 3.x and can be upgraded.
    pub fn can_upgrade(&self) -> bool {
        !self.is_busy() && self.service.as_ref().is_some_and(VaultService::can_upgrade)
    }

    /// True while the "saving will write KDBX 4.1" notice should be shown.
    pub fn kdbx40_notice(&self) -> bool {
        self.kdbx40_notice
    }

    /// Hide the KDBX 4.1 notice and remember that for this vault.
    pub fn dismiss_kdbx40_notice(&mut self, cx: &mut Context<Self>) {
        self.kdbx40_notice = false;
        if let Some(service) = &self.service {
            Prefs {
                kdbx40_notice_dismissed: Some(service.path().to_path_buf()),
                ..Prefs::load()
            }
            .save();
        }
        cx.notify();
    }

    pub fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(text.into());
        cx.notify();
    }

    // ---- commands ----

    /// Run a command. After a successful write, lists and the open entry are reloaded and
    /// `revision` is bumped.
    pub fn execute(&mut self, command: Command, cx: &mut Context<Self>) -> Result<Outcome, VaultError> {
        let is_write = command.is_write();
        let command_name = command.name();
        let service = self
            .service
            .as_mut()
            .ok_or(VaultError::InvalidOperation("The vault is busy.".into()))?;
        let outcome = service.execute(command)?;
        if is_write && !matches!(outcome, Outcome::Changed(false)) {
            self.revision += 1;
            self.undo = None;
            self.reload();
            if self.auto_save && !matches!(command_name, "Save") {
                self.schedule_auto_save(cx);
            }
        }
        // Reads don't notify: panes read while rendering and polling (TOTP) and would loop.
        if is_write {
            cx.notify();
        }
        Ok(outcome)
    }

    /// Like [`Session::execute`], but shows a notification on failure.
    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) -> Option<Outcome> {
        match self.execute(command, cx) {
            Ok(outcome) => Some(outcome),
            Err(err) => {
                self.notify_result(err.to_string(), true, cx);
                None
            }
        }
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-1]
    // @see docs/specs/200-desktop-shell/design.md [DES-OVR]
    // @see docs/specs/210-search-and-navigation/spec.md [FR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
    fn reload(&mut self) {
        let Some(service) = self.service.as_mut() else { return };
        let list = Command::List {
            scope: self.scope.clone(),
            query: self.query.clone(),
        };
        if let Ok(Outcome::Entries(entries)) = service.execute(list) {
            self.results = entries;
        }
        // The tree and tags arrive with later phases; until then these stay empty.
        self.tree = match service.execute(Command::Tree) {
            Ok(Outcome::Tree(tree)) => Some(tree),
            _ => None,
        };
        if let Ok(Outcome::Tags(tags)) = service.execute(Command::Tags) {
            self.tags = tags;
        }
        self.detail = self.selected.and_then(|id| match service.execute(Command::Entry(id)) {
            Ok(Outcome::Entry(detail)) => Some(*detail),
            _ => None,
        });
        if self.detail.is_none() {
            self.selected = None;
        }
    }

    /// Summaries of every entry outside the recycle bin, whatever the list shows now. They are
    /// the same summaries the list holds and carry no protected field.
    pub(crate) fn all_entries(&mut self) -> Vec<EntrySummary> {
        let all = Command::List {
            scope: SearchScope::All,
            query: String::new(),
        };
        match self.service.as_mut().map(|service| service.execute(all)) {
            Some(Ok(Outcome::Entries(entries))) => entries,
            _ => Vec::new(),
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// [`Session::request_select`], showing every group first when the list does not hold the
    /// entry. Otherwise it would be open in the detail and missing from the list.
    pub(crate) fn request_show(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if !self.results.iter().any(|entry| entry.id == id) {
            self.set_scope(SearchScope::All, cx);
        }
        self.request_select(id, cx);
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query;
            self.reload();
            cx.notify();
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
    pub fn set_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            self.reload();
            cx.notify();
        }
    }

    pub fn select(&mut self, id: Option<EntryId>, cx: &mut Context<Self>) {
        if self.selected != id {
            self.selected = id;
            self.reload();
            cx.notify();
        }
    }

    /// Save in the background. The vault is moved into the task and handed back, so the UI
    /// never blocks and never holds two copies.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.start_save(None, cx);
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    /// Save, then lock if (and only if) the save succeeded.
    pub(crate) fn save_then_leave(&mut self, next: SessionEvent, cx: &mut Context<Self>) {
        if self.saving {
            self.after_save = Some(next);
        } else if self.is_dirty() {
            self.start_save(Some(next), cx);
        } else {
            self.leave(next, cx);
        }
    }

    pub(crate) fn current_path(&self) -> Option<&Path> {
        self.held_service().map(VaultService::path)
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-2] [FR-3]
    // @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
    fn start_save(&mut self, next: Option<SessionEvent>, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if !self.is_dirty() {
            self.notify_result("Nothing to save.", false, cx);
            return;
        }
        let Some(mut service) = self.take_service() else { return };
        self.saving = true;
        self.after_save = next;
        self.set_status("Saving…", cx);
        service.set_backup_before_save(Prefs::load().backup_before_save);
        let task = cx.background_spawn(async move {
            let result = service.execute(Command::Save);
            (service, result)
        });
        cx.spawn(async move |this, cx| {
            let (service, result) = task.await;
            this.update(cx, |this, cx| {
                this.put_service(service);
                this.saving = false;
                let next = this.after_save.take().filter(|_| result.is_ok());
                if matches!(result, Err(VaultError::Save(SaveError::ChangedOnDisk))) {
                    this.recovery = Some(Recovery::Needed);
                }
                if result.is_ok() {
                    this.recovery = None;
                    // The file is KDBX 4.1 now; there is nothing left to warn about.
                    this.kdbx40_notice = false;
                }
                let key_changed = result.is_ok() && this.remember_new_key_file();
                if result.is_ok() && matches!(this.undo, Some(Undo::DiscardImport)) {
                    // Saved: the import is part of the file now and can't be discarded.
                    this.undo = None;
                }
                let failed = result.is_err();
                this.status = None;
                this.notify_result(
                    match result {
                        Ok(_) if key_changed => "Saved. The new master key is active.".to_string(),
                        Ok(_) => "Saved.".to_string(),
                        Err(VaultError::Save(SaveError::ChangedOnDisk)) => {
                            "Save conflict. Your edits are still open.".into()
                        }
                        Err(err) => format!("Not saved: {err}"),
                    },
                    failed,
                    cx,
                );
                if let Some(next) = next {
                    this.leave(next, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn has_pending_key_change(&self) -> bool {
        self.pending_key_file.is_some()
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-4]
    // @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
    /// Save a snapshot without acknowledging the original save, its checkpoint or a pending leave.
    pub(crate) fn save_recovery_copy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.recovery.is_none() || self.is_busy() {
            return;
        }
        let Some(service) = self.take_service() else { return };
        self.saving = true;
        self.set_status("Saving encrypted copy…", cx);
        let task = cx.background_spawn(async move {
            let result = service.save_recovery_copy(&path);
            (service, path, result)
        });
        cx.spawn(async move |this, cx| {
            let (service, path, result) = task.await;
            this.update(cx, |this, cx| {
                this.put_service(service);
                this.saving = false;
                this.after_save = None;
                match result {
                    Ok(()) => {
                        this.recovery = Some(Recovery::Copied {
                            path,
                            revision: this.revision,
                            new_credentials: this.has_pending_key_change(),
                        });
                        this.status = None;
                        this.notify_result("Encrypted copy saved. The original vault is still open.", false, cx);
                    }
                    Err(err) => {
                        this.recovery = Some(Recovery::Needed);
                        this.status = None;
                        this.notify_result(err.to_string(), true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// After a save that applied a master-key change: remember the new key file (a path, never
    /// key material) for the next unlock. Returns true if a key change was pending.
    fn remember_new_key_file(&mut self) -> bool {
        let Some(key_file) = self.pending_key_file.take() else {
            return false;
        };
        Prefs {
            last_key_file: key_file,
            ..Prefs::load()
        }
        .save();
        true
    }

    /// Upgrade a KDBX 3.x vault to KDBX 4 in the background (it runs key derivation), and with
    /// `argon2` also switch its key derivation to Argon2. Nothing is written to disk until the
    /// next save; if the core refuses, the vault stays read-only and the reason is shown in the
    /// status line.
    pub fn upgrade_format(&mut self, argon2: bool, cx: &mut Context<Self>) {
        if !self.can_upgrade() {
            return;
        }
        let Some(mut service) = self.take_service() else { return };
        self.upgrading = true;
        self.set_status("Upgrading to KDBX 4…", cx);
        let task = cx.background_spawn(async move {
            let result = service.upgrade_format();
            let kdf = (result.is_ok() && argon2).then(|| switch_to_argon2(&mut service));
            (service, result, kdf)
        });
        cx.spawn(async move |this, cx| {
            let (service, result, kdf) = task.await;
            this.update(cx, |this, cx| {
                this.read_only_reason = read_only_reason(&service);
                this.put_service(service);
                this.upgrading = false;
                match result {
                    Ok(()) => {
                        this.revision += 1;
                        this.reload();
                        let note = match kdf {
                            Some(Ok(())) => " with Argon2 key derivation".to_string(),
                            Some(Err(err)) => format!(" (key derivation not changed: {err})"),
                            None => String::new(),
                        };
                        this.set_status(
                            format!("Upgraded to KDBX 4{note} in memory. Save to write the file."),
                            cx,
                        );
                    }
                    Err(err) => {
                        this.status = None;
                        this.notify_result(format!("Not upgraded: {err}"), true, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    // ---- settings, import, export ----

    /// The vault's settings, for the settings dialog.
    pub fn settings(&self) -> Option<VaultSettings> {
        self.service.as_ref().map(VaultService::settings)
    }

    /// Apply new vault settings in memory (they reach the file at the next save). Returns
    /// whether anything changed; the error, if any, is for the dialog to show.
    pub fn apply_settings(&mut self, new: &VaultSettings, cx: &mut Context<Self>) -> Result<bool, VaultError> {
        let service = self
            .service
            .as_mut()
            .ok_or(VaultError::InvalidOperation("The vault is busy.".into()))?;
        let changed = service.set_settings(new)?;
        if changed {
            self.name = service.name().into();
            self.revision += 1;
            self.undo = None;
            self.reload();
            self.set_status("Vault settings changed. Save to apply them.", cx);
            if self.auto_save {
                self.schedule_auto_save(cx);
            }
        }
        Ok(changed)
    }

    // @see docs/specs/140-import-export/spec.md [FR-2] [FR-3]
    // @see docs/specs/140-import-export/design.md [DES-APPLY]
    /// Apply an import plan under `into`, in memory only. On success the status shows counts
    /// only and "Discard import" is offered until the next save. All or nothing.
    pub fn import_plan(
        &mut self,
        plan: &ImportPlan,
        into: GroupId,
        cx: &mut Context<Self>,
    ) -> Result<usize, VaultError> {
        let service = self
            .service
            .as_mut()
            .ok_or(VaultError::InvalidOperation("The vault is busy.".into()))?;
        let count = service.import(plan, into)?;
        self.revision += 1;
        self.reload();
        self.undo = Some(Undo::DiscardImport);
        let imported = if count == 0 {
            "Imported group structure".into()
        } else {
            format!("Imported {count} entries")
        };
        self.notify_result(
            format!("{imported}. Not saved yet: save to keep them, or discard the import."),
            false,
            cx,
        );
        if self.auto_save {
            self.schedule_auto_save(cx);
        }
        Ok(count)
    }

    /// Take an unsaved import out again by restoring the checkpoint the import took: the vault
    /// is exactly as it was before, including whether it had unsaved changes.
    fn discard_import(&mut self, cx: &mut Context<Self>) {
        let restored = match self.service.as_mut() {
            Some(service) => service.restore_checkpoint(),
            None => Err(VaultError::InvalidOperation("The vault is busy.".into())),
        };
        match restored {
            Ok(()) => {
                self.revision += 1;
                self.reload();
                // A group the import made may be the open scope; it is gone now.
                if let SearchScope::Group(id) = self.scope
                    && !self.tree.as_ref().is_some_and(|t| has_group(t, id))
                {
                    self.scope = SearchScope::All;
                    self.reload();
                }
                self.notify_result("Import discarded.", false, cx);
            }
            Err(err) => self.notify_result(err.to_string(), true, cx),
        }
        cx.notify();
    }

    // @see docs/specs/140-import-export/spec.md [FR-4]
    // @see docs/specs/140-import-export/design.md [DES-CSV]
    /// Write the vault as plaintext CSV to `path`, which must not exist. The status shows the
    /// file name and a count, nothing from the vault.
    pub fn export_csv(&mut self, path: &Path, cx: &mut Context<Self>) -> Result<usize, VaultError> {
        let service = self
            .service
            .as_ref()
            .ok_or(VaultError::InvalidOperation("The vault is busy.".into()))?;
        let count = service.export_csv(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.set_status(
            format!("Exported {count} entries to {name}. The file is not encrypted: delete it when you are done."),
            cx,
        );
        Ok(count)
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    /// Replace the master password and/or key file. It takes effect at the next save; until
    /// then the file on disk still opens with the old key. The error, if any, is for the caller
    /// (the dialog) to show.
    pub fn change_credentials(&mut self, new: Credentials, cx: &mut Context<Self>) -> Result<(), VaultError> {
        let key_file = new.key_file.clone();
        let service = self
            .service
            .as_mut()
            .ok_or(VaultError::InvalidOperation("The vault is busy.".into()))?;
        service.change_credentials(new)?;
        self.pending_key_file = Some(key_file);
        self.revision += 1;
        self.undo = None;
        self.set_status("Master key changed. Save to apply it.", cx);
        if self.auto_save {
            self.schedule_auto_save(cx);
        }
        Ok(())
    }

    // @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
    // @see docs/specs/220-preferences/design.md [DES-WRITE]
    /// Auto-save runs after the current batch of commands (the editor sends several in a row).
    fn schedule_auto_save(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| {
                if this.auto_save && this.recovery.is_none() && this.is_dirty() && this.is_writable() {
                    this.start_save(None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Turn auto-save on or off and remember the choice.
    pub fn set_auto_save(&mut self, on: bool, cx: &mut Context<Self>) {
        self.auto_save = on;
        Prefs {
            auto_save: on,
            ..Prefs::load()
        }
        .save();
        if on && self.is_dirty() {
            self.schedule_auto_save(cx);
        }
        cx.notify();
    }

    // @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
    // @see docs/specs/220-preferences/design.md [DES-WRITE]
    pub(crate) fn apply_preferences(&mut self, prefs: &Prefs, cx: &mut Context<Self>) {
        self.idle_minutes = prefs.idle_minutes;
        self.clipboard_seconds = prefs.clipboard_seconds;
        let enable_auto_save = prefs.auto_save && !self.auto_save;
        self.auto_save = prefs.auto_save;
        if enable_auto_save && self.is_dirty() {
            self.schedule_auto_save(cx);
        }
        cx.notify();
    }

    /// Lock: drop the decrypted vault and clear anything we put on the clipboard.
    /// Does nothing while a save is running.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        self.leave(SessionEvent::Locked, cx);
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    pub(crate) fn leave(&mut self, next: SessionEvent, cx: &mut Context<Self>) {
        // A key file on a disk that does not answer can hold a check for ever. A check writes
        // nothing, so quitting does not wait for it: the vault ends with the process.
        let quits_a_check = matches!((&self.cover, &next), (Cover::Checking { .. }, SessionEvent::Quit));
        if self.is_busy() && !quits_a_check {
            return;
        }
        if let Some(service) = self.take_service() {
            service.lock();
        }
        if let Cover::Held(service) = std::mem::replace(&mut self.cover, Cover::Off) {
            service.lock();
        }
        self.results.clear();
        self.detail = None;
        self.selected = None;
        self.tree = None;
        self.tags.clear();
        self.prompt = None;
        self.undo = None;
        self.editor_request = None;
        self.select_request = None;
        self.duplicate_request = None;
        self.pending_key_file = None;
        self.recovery = None;
        self.clear_clipboard_now(cx);
        cx.emit(next);
        cx.notify();
    }

    // ---- menu / dialog actions ----

    /// The group new entries and groups go into: the selected group, else the root.
    pub fn target_group(&self) -> Option<GroupId> {
        match &self.scope {
            SearchScope::Group(id) => Some(*id),
            _ => self.tree.as_ref().map(|t| t.id),
        }
    }

    pub fn set_prompt(&mut self, prompt: Option<Prompt>, cx: &mut Context<Self>) {
        self.prompt = prompt;
        cx.notify();
    }

    pub fn request_editor(&mut self, request: EditorRequest, cx: &mut Context<Self>) {
        self.editor_request = Some(request);
        cx.notify();
    }

    /// Ask to show another entry. Unlike [`Session::select`] this lets the detail pane ask
    /// "apply or discard?" first when its editor holds changes.
    pub fn request_select(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.selected == Some(id) {
            return;
        }
        self.select_request = Some(id);
        cx.notify();
    }

    /// Delete an entry: to the recycle bin (with Undo), or after confirmation if the delete
    /// would be permanent.
    pub fn delete_entry(&mut self, id: EntryId, cx: &mut Context<Self>) {
        // An entry that local access uses says so first. Confirming continues the flow below.
        if self.is_bound(id) {
            self.set_prompt(Some(Prompt::ConfirmBoundEntry { id, moving: false }), cx);
        } else {
            self.delete_entry_checked(id, cx);
        }
    }

    /// Whether any alias of any project is bound to a field of this entry.
    pub fn is_bound(&self, id: EntryId) -> bool {
        self.entry_uses.iter().any(|used| used.entry == id)
    }

    /// Every place local access uses this entry.
    pub fn uses_of(&self, id: EntryId) -> Vec<&EntryUse> {
        self.entry_uses.iter().filter(|used| used.entry == id).collect()
    }

    /// Ask where to move an entry. An entry that local access uses says so first.
    pub fn move_entry_prompt(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.is_bound(id) {
            self.set_prompt(Some(Prompt::ConfirmBoundEntry { id, moving: true }), cx);
        } else {
            self.set_prompt(Some(Prompt::MoveEntry { id }), cx);
        }
    }

    // @see docs/specs/120-entries/spec.md [FR-2]
    // @see docs/specs/120-entries/design.md [DES-TREE]
    /// The delete flow after any warning about bindings.
    pub fn delete_entry_checked(&mut self, id: EntryId, cx: &mut Context<Self>) {
        // Ask first whenever the delete would be permanent: the entry is already in the bin,
        // or this vault has no recycle bin.
        let bin_enabled = self.service.as_ref().is_some_and(VaultService::recycle_bin_enabled);
        if self.scope == SearchScope::RecycleBin || !bin_enabled {
            self.set_prompt(Some(Prompt::ConfirmDeleteEntry(id)), cx);
        } else {
            self.delete_entry_now(id, cx);
        }
    }

    /// Delete without asking. Recycles when the vault's recycle bin is enabled.
    pub fn delete_entry_now(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.run(Command::DeleteEntry(id), cx).is_none() {
            return;
        }
        if self.selected == Some(id) {
            self.select(None, cx);
        }
        let recycled = matches!(self.execute_read(Command::Entry(id)), Some(Outcome::Entry(_)));
        if recycled {
            self.undo = Some(Undo::RestoreEntry(id));
            self.notify_result("Moved to the recycle bin.", false, cx);
        } else {
            self.notify_result("Deleted permanently.", false, cx);
        }
    }

    fn execute_read(&mut self, command: Command) -> Option<Outcome> {
        self.service.as_mut()?.execute(command).ok()
    }

    pub fn restore_entry(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.run(Command::RestoreEntry(id), cx).is_some() {
            self.notify_result("Restored.", false, cx);
        }
    }

    /// Undo the last delete.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        match self.undo.take() {
            Some(Undo::RestoreEntry(id)) => self.restore_entry(id, cx),
            Some(Undo::DiscardImport) => self.discard_import(cx),
            None => {}
        }
    }

    /// Ask to duplicate an entry. The detail pane answers it so it can ask "apply or discard?"
    /// first when its editor holds changes.
    pub fn request_duplicate(&mut self, id: EntryId, cx: &mut Context<Self>) {
        self.duplicate_request = Some(id);
        cx.notify();
    }

    pub fn duplicate_entry(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if let Some(Outcome::Created(new_id)) = self.run(Command::DuplicateEntry(id), cx) {
            self.select(Some(new_id), cx);
            self.notify_result("Duplicated.", false, cx);
        }
    }

    pub fn move_entry(&mut self, id: EntryId, to: GroupId, cx: &mut Context<Self>) {
        if self.run(Command::MoveEntry { id, to }, cx).is_some() {
            self.notify_result("Moved.", false, cx);
        }
    }

    pub fn move_group(&mut self, id: GroupId, to: GroupId, cx: &mut Context<Self>) {
        if self.run(Command::MoveGroup { id, to }, cx).is_some() {
            self.notify_result("Group moved.", false, cx);
        }
    }

    pub fn empty_recycle_bin(&mut self, cx: &mut Context<Self>) {
        if self.run(Command::EmptyRecycleBin, cx).is_some() {
            self.notify_result("Recycle bin emptied.", false, cx);
        }
    }

    pub fn delete_group(&mut self, id: GroupId, cx: &mut Context<Self>) {
        let was_scope = self.scope == SearchScope::Group(id);
        if self.run(Command::DeleteGroup(id), cx).is_some() {
            if was_scope {
                self.set_scope(SearchScope::All, cx);
            }
            self.notify_result("Group deleted.", false, cx);
        }
    }

    // ---- clipboard ----

    /// Copy a value and clear it from the clipboard after the timeout selected at copy time if it is
    /// still there.
    pub fn copy_secret(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        self.copy_entry_value(value, label, None, cx);
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    pub(crate) fn copy_entry_value(&mut self, value: String, label: &str, title: Option<&str>, cx: &mut Context<Self>) {
        if self.is_covered() {
            return;
        }
        if value.is_empty() {
            self.notify_result(format!("{label} is empty."), true, cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        self.clipboard_generation += 1;
        let generation = self.clipboard_generation;
        // Titles and custom field names are vault data. Keep them out of
        // speech and suppress a visual title containing the copied value.
        let title = title.filter(|name| !name.contains(value.as_str()));
        let label = if label.contains(value.as_str()) { "Field" } else { label };
        self.last_copied = Some(SecretString::new(value));
        let seconds = self.clipboard_seconds;
        let countdown = cx.new(|_| Countdown(seconds));
        let message = match title.filter(|title| !title.is_empty()) {
            Some(title) => format!("{label} copied from {title}."),
            None => format!("{label} copied."),
        };
        cx.emit(Notice::Copy {
            message: message.into(),
            spoken: format!("{label} copied.").into(),
            generation,
            countdown: countdown.clone(),
        });
        let deadline = cx.background_executor().now() + Duration::from_secs(seconds);
        cx.spawn(async move |session, cx| {
            loop {
                let clock = cx.background_executor();
                let remaining = deadline.saturating_duration_since(clock.now());
                clock.timer(remaining.min(Duration::from_secs(1))).await;
                let remaining = deadline.saturating_duration_since(cx.background_executor().now());
                let active = session
                    .update(cx, |session, cx| {
                        if session.clipboard_generation != generation {
                            return false;
                        }
                        if remaining.is_zero() {
                            session.finish_copy(generation, cx);
                            return false;
                        }
                        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
                        countdown.update(cx, |countdown, cx| {
                            countdown.0 = seconds;
                            cx.notify();
                        });
                        true
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }

    /// Identifies a timed copy so its source can withdraw it without clearing a later copy.
    #[cfg(target_os = "macos")]
    pub(crate) fn clipboard_generation(&self) -> u64 {
        self.clipboard_generation
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    pub(crate) fn finish_copy(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.clipboard_generation == generation && self.last_copied.is_some() {
            self.clipboard_generation += 1;
            self.clear_clipboard_now(cx);
            cx.emit(Notice::CopyEnded);
        }
    }

    pub(crate) fn notify_result(&mut self, message: impl Into<SharedString>, failed: bool, cx: &mut Context<Self>) {
        cx.emit(Notice::Result {
            message: message.into(),
            spoken: None,
            failed,
        });
        cx.notify();
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    /// Clear the clipboard if it still holds the last value we copied. Returns true if cleared.
    fn clear_clipboard_now(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(copied) = self.last_copied.take() else {
            return false;
        };
        if clipboard_is(cx, &copied) {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            return true;
        }
        false
    }
}

/// Switch a just-upgraded vault to Argon2 key derivation (takes effect at the next save).
fn switch_to_argon2(service: &mut VaultService) -> Result<(), VaultError> {
    let mut settings = service.settings();
    settings.kdf = STANDARD_ARGON2;
    service.set_settings(&settings).map(|_| ())
}

fn has_group(tree: &GroupNode, id: GroupId) -> bool {
    tree.id == id || tree.children.iter().any(|child| has_group(child, id))
}

/// The first failed preservation check to show in the read-only notice's details.
fn read_only_reason(service: &VaultService) -> Option<SharedString> {
    match service.preservation() {
        Preservation::Writable { .. } => None,
        Preservation::ReadOnly { issues } => Some(issues.first().map_or_else(
            || "The save check did not provide a reason.".into(),
            |issue| issue.to_string().into(),
        )),
    }
}

fn clipboard_is(cx: &App, value: &str) -> bool {
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .is_some_and(|t| t == value)
}
