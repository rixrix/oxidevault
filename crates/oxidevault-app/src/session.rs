//! The unlocked session: the one object every pane reads from and sends commands through.
//!
//! Panes hold an `Entity<Session>`, observe it, and call its methods. They never own vault
//! data themselves, so each pane can be developed and replaced independently.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-13] [DES-ARCH]

use std::time::Duration;

use gpui::{App, AppContext as _, ClipboardItem, Context, EventEmitter, SharedString};
use oxidevault_core::{
    Command, EntryDetail, EntryId, EntrySummary, GroupNode, Outcome, Preservation, SearchScope, SecretString,
    VaultError, VaultService,
};

pub const CLIPBOARD_CLEAR_AFTER: Duration = Duration::from_secs(30);

pub enum SessionEvent {
    /// The vault was locked; the session holds no data any more.
    Locked,
}

pub struct Session {
    /// `None` only while a save runs on the background executor, or after locking.
    service: Option<VaultService>,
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
    saving: bool,
    /// Bumped on every copy, so an older clear timer doesn't wipe a newer copy.
    clipboard_generation: u64,
    last_copied: Option<SecretString>,
}

impl EventEmitter<SessionEvent> for Session {}

impl Session {
    pub fn new(service: VaultService, _cx: &mut Context<Self>) -> Self {
        let read_only_reason = match service.preservation() {
            Preservation::Writable { .. } => None,
            Preservation::ReadOnly { issues } => {
                Some(issues.first().map(|i| format!("Read-only: {i}")).unwrap_or_else(|| "Read-only".into()).into())
            }
        };
        let mut this = Self {
            name: service.name().into(),
            read_only_reason,
            service: Some(service),
            scope: SearchScope::All,
            query: String::new(),
            results: Vec::new(),
            selected: None,
            detail: None,
            tree: None,
            tags: Vec::new(),
            status: None,
            revision: 0,
            saving: false,
            clipboard_generation: 0,
            last_copied: None,
        };
        this.reload();
        this
    }

    // ---- state ----

    pub fn is_writable(&self) -> bool {
        self.read_only_reason.is_none()
    }

    pub fn is_dirty(&self) -> bool {
        self.service.as_ref().is_some_and(VaultService::is_dirty)
    }

    pub fn is_saving(&self) -> bool {
        self.saving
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
        let service = self.service.as_mut().ok_or(VaultError::InvalidOperation("The vault is busy saving.".into()))?;
        let outcome = service.execute(command)?;
        if is_write && !matches!(outcome, Outcome::Changed(false)) {
            self.revision += 1;
            self.reload();
        }
        cx.notify();
        Ok(outcome)
    }

    /// Like [`Session::execute`], but reports a failure in the status line.
    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) -> Option<Outcome> {
        match self.execute(command, cx) {
            Ok(outcome) => Some(outcome),
            Err(err) => {
                self.set_status(err.to_string(), cx);
                None
            }
        }
    }

    fn reload(&mut self) {
        let Some(service) = self.service.as_mut() else { return };
        let list = Command::List { scope: self.scope.clone(), query: self.query.clone() };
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

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query;
            self.reload();
            cx.notify();
        }
    }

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
        if self.saving {
            return;
        }
        if !self.is_dirty() {
            self.set_status("Nothing to save.", cx);
            return;
        }
        let Some(mut service) = self.service.take() else { return };
        self.saving = true;
        self.set_status("Saving…", cx);
        let task = cx.background_spawn(async move {
            let result = service.execute(Command::Save);
            (service, result)
        });
        cx.spawn(async move |this, cx| {
            let (service, result) = task.await;
            this.update(cx, |this, cx| {
                this.service = Some(service);
                this.saving = false;
                this.set_status(
                    match result {
                        Ok(_) => "Saved.".to_string(),
                        Err(err) => format!("Not saved: {err}"),
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    /// Lock: drop the decrypted vault and clear anything we put on the clipboard.
    /// Does nothing while a save is running.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if let Some(service) = self.service.take() {
            service.lock();
        }
        self.results.clear();
        self.detail = None;
        self.selected = None;
        self.tree = None;
        self.tags.clear();
        self.clear_clipboard_now(cx);
        cx.emit(SessionEvent::Locked);
        cx.notify();
    }

    // ---- clipboard ----

    /// Copy a value and clear it from the clipboard after [`CLIPBOARD_CLEAR_AFTER`] if it is
    /// still there.
    pub fn copy_secret(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        if value.is_empty() {
            self.set_status(format!("{label} is empty."), cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        self.clipboard_generation += 1;
        let generation = self.clipboard_generation;
        self.last_copied = Some(SecretString::new(value));
        self.set_status(format!("{label} copied. Clipboard clears in {}s.", CLIPBOARD_CLEAR_AFTER.as_secs()), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CLIPBOARD_CLEAR_AFTER).await;
            this.update(cx, |this, cx| {
                if this.clipboard_generation == generation && this.clear_clipboard_now(cx) {
                    this.set_status("Clipboard cleared.", cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Clear the clipboard if it still holds the last value we copied. Returns true if cleared.
    fn clear_clipboard_now(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(copied) = self.last_copied.take() else { return false };
        if clipboard_is(cx, &copied) {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            return true;
        }
        false
    }
}

fn clipboard_is(cx: &App, value: &str) -> bool {
    cx.read_from_clipboard().and_then(|item| item.text()).is_some_and(|t| t == value)
}
