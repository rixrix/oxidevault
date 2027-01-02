//! Dialogs: the few modal prompts the design allows (confirm permanent delete / empty bin /
//! delete group, unsaved changes on Lock or Quit, when switching entries or when duplicating), the change-master-key form, the import,
//! CSV export and vault settings dialogs, plus small input and picker dialogs for group
//! names, "move to group" and the entry history viewer.
//!
//! Panes open a dialog by setting `Session::prompt` (plain data, see [`Prompt`]); the single
//! [`Dialogs`] view owned by the shell renders it as an overlay and carries out the answer.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
//! @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
//! @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
//! @see docs/specs/220-preferences/design.md [DES-WRITE]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{
    ActiveTheme as _, Disableable as _, FocusTrapElement as _, Selectable as _, Sizable as _, h_flex, v_flex,
};
use oxidevault_core::{Command, EntryDetail, EntryId, GroupId, GroupNode, HistoryItem, Outcome, SearchScope};

use crate::entry_detail::format_date;
use crate::health_ui::HealthView;
use crate::icons::{Ph, icon};
use crate::import_ui::{ImportView, Step};
use crate::key_form::{KeyForm, KeyFormEvent};
use crate::prefs::Prefs;
use crate::session::Session;
use crate::settings_ui::{SettingsForm, SettingsFormEvent};
use crate::theme::{hint, icon_button, icon_sm, icon_tile, scrim};

/// A dialog the session wants shown. Plain data, so any pane can request one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    NewGroup {
        parent: GroupId,
    },
    RenameGroup {
        id: GroupId,
        name: String,
    },
    MoveGroup {
        id: GroupId,
    },
    MoveEntry {
        id: EntryId,
    },
    /// The entry is bound in local access. Deleting or moving it needs this confirmation first.
    ConfirmBoundEntry {
        id: EntryId,
        moving: bool,
    },
    /// Permanent delete of an entry (it is in the recycle bin).
    ConfirmDeleteEntry(EntryId),
    ConfirmDeleteGroup(GroupId),
    ConfirmEmptyBin,
    History(EntryId),
    /// Lock was requested with unsaved changes.
    UnsavedOnLock,
    UnsavedOnVaultSwitch(PathBuf),
    /// Quitting, or closing the window, was requested with unsaved changes.
    UnsavedOnQuit,
    /// Another entry was picked while the editor holds changes.
    UnsavedOnSwitch {
        to: EntryId,
    },
    /// The change-master-key form.
    ChangeKey,
    /// Duplicate was requested while the editor holds changes.
    UnsavedOnDuplicate {
        id: EntryId,
    },
    /// Import an export file from another password manager.
    Import,
    /// The plaintext warning before exporting CSV.
    ExportCsv,
    /// Vault name, recycle bin, history and key derivation.
    VaultSettings,
    Preferences,
    /// Password findings for the active vault.
    VaultHealth,
}

/// The answer to the unsaved-changes prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockChoice {
    SaveAndLock,
    DiscardAndLock,
    Cancel,
}

/// The answer to the "editor has changes" prompt shown when another entry is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchChoice {
    /// Apply the editor's changes to the vault, then show the other entry.
    Apply,
    /// Throw the editor's changes away, then show the other entry.
    Discard,
    /// Keep editing.
    Stay,
}

pub enum DialogEvent {
    Lock(LockChoice),
    VaultSwitch(LockChoice, PathBuf),
    Quit(LockChoice),
    Switch {
        choice: SwitchChoice,
        to: EntryId,
    },
    /// The answer to "the editor has changes" when duplicating an entry.
    Duplicate {
        choice: SwitchChoice,
        id: EntryId,
    },
}

/// A group that can be picked as a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupOption {
    pub id: GroupId,
    /// "Email / Work" (root shown by its own name).
    pub label: String,
    pub depth: usize,
}

/// All groups except the recycle bin (and `exclude` with its subgroups), depth first.
pub fn group_options(tree: &GroupNode, exclude: Option<GroupId>) -> Vec<GroupOption> {
    fn walk(node: &GroupNode, path: &[String], depth: usize, exclude: Option<GroupId>, out: &mut Vec<GroupOption>) {
        if node.is_recycle_bin || exclude == Some(node.id) {
            return;
        }
        let mut here = path.to_vec();
        here.push(node.name.clone());
        out.push(GroupOption {
            id: node.id,
            label: here.join(" / "),
            depth,
        });
        for child in &node.children {
            walk(child, &here, depth + 1, exclude, out);
        }
    }
    let mut out = Vec::new();
    walk(tree, &[], 0, exclude, &mut out);
    out
}

/// Find a group by id.
pub fn find_group(node: &GroupNode, id: GroupId) -> Option<&GroupNode> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|c| find_group(c, id))
}

struct HistoryState {
    items: Vec<HistoryItem>,
    /// The version being looked at.
    viewing: Option<(usize, Box<EntryDetail>)>,
    reveal: bool,
}

pub struct Dialogs {
    session: Entity<Session>,
    /// Text for the name dialogs.
    input: Entity<InputState>,
    focus: FocusHandle,
    shell_focus: FocusHandle,
    first_preference: FocusHandle,
    preference_invoker: Option<FocusHandle>,
    /// The prompt the current widgets were built for.
    shown: Option<Prompt>,
    pub(crate) folder_choice: Option<bool>,
    error: Option<String>,
    history: Option<HistoryState>,
    /// The new-key form while the change-master-key dialog is open.
    key_form: Option<Entity<KeyForm>>,
    _key_form_subscription: Option<Subscription>,
    /// The import flow while the import dialog is open.
    import_view: Option<Entity<ImportView>>,
    /// The settings form while the vault settings dialog is open.
    settings_form: Option<Entity<SettingsForm>>,
    health_view: Option<Entity<HealthView>>,
    _settings_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogEvent> for Dialogs {}

impl Focusable for Dialogs {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dialogs {
    pub fn new(
        session: Entity<Session>,
        shell_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Group name"));
        let subscriptions = vec![
            cx.observe_in(&session, window, |this, _, window, cx| this.sync(window, cx)),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.accept(window, cx);
                }
            }),
        ];
        Self {
            session,
            input,
            focus: cx.focus_handle(),
            shell_focus,
            first_preference: cx.focus_handle(),
            preference_invoker: None,
            shown: None,
            folder_choice: None,
            error: None,
            history: None,
            key_form: None,
            _key_form_subscription: None,
            import_view: None,
            settings_form: None,
            health_view: None,
            _settings_subscription: None,
            _subscriptions: subscriptions,
        }
    }

    /// Rebuild what the dialog shows when the requested prompt changed.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.session.read(cx).prompt.clone();
        if prompt == self.shown {
            cx.notify();
            return;
        }
        self.shown = prompt.clone();
        self.folder_choice = None;
        self.error = None;
        self.history = None;
        // Leaving the key dialog drops the form, and with it the typed passwords.
        self.key_form = None;
        self._key_form_subscription = None;
        self.import_view = None;
        self.settings_form = None;
        self.health_view = None;
        self._settings_subscription = None;
        let text = match &prompt {
            Some(Prompt::RenameGroup { name, .. }) => name.clone(),
            _ => String::new(),
        };
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        match &prompt {
            Some(Prompt::NewGroup { .. } | Prompt::RenameGroup { .. }) => {
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            Some(Prompt::History(id)) => {
                self.load_history(*id, cx);
                window.focus(&self.focus, cx);
            }
            Some(Prompt::ChangeKey) => {
                let session = self.session.clone();
                let form = cx.new(|cx| KeyForm::for_session(session, window, cx));
                self._key_form_subscription =
                    Some(cx.subscribe_in(&form, window, |this, _, _: &KeyFormEvent, window, cx| {
                        this.accept(window, cx);
                    }));
                form.update(cx, |form, cx| form.focus(window, cx));
                self.key_form = Some(form);
            }
            Some(Prompt::Import) => {
                let session = self.session.clone();
                self.import_view = Some(cx.new(|cx| ImportView::new(session, cx)));
                window.focus(&self.focus, cx);
            }
            Some(Prompt::Preferences) => {
                self.preference_invoker = window.focused(cx);
                window.focus(&self.first_preference, cx);
            }
            Some(Prompt::VaultSettings) => self.open_settings(window, cx),
            Some(Prompt::VaultHealth) => {
                let session = self.session.clone();
                self.health_view = Some(cx.new(|cx| HealthView::new(session, cx)));
                window.focus(&self.focus, cx);
            }
            Some(_) => window.focus(&self.focus, cx),
            None if self.session.read(cx).current_path().is_some() && self.focus.contains_focused(window, cx) => {
                let invoker = self
                    .preference_invoker
                    .take()
                    .filter(|handle| handle.is_rendered(window));
                window.focus(invoker.as_ref().unwrap_or(&self.shell_focus), cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.session.read(cx).settings() else {
            window.focus(&self.focus, cx);
            return;
        };
        let form = cx.new(|cx| SettingsForm::new(settings, window, cx));
        self._settings_subscription =
            Some(
                cx.subscribe_in(&form, window, |this, _, _: &SettingsFormEvent, window, cx| {
                    this.accept(window, cx);
                }),
            );
        form.update(cx, |form, cx| form.focus(window, cx));
        self.settings_form = Some(form);
    }

    /// The import flow of the open import dialog. Used by headless tests.
    #[doc(hidden)]
    pub fn import_view(&self) -> Option<Entity<ImportView>> {
        self.import_view.clone()
    }

    /// The form of the open vault settings dialog. Used by headless tests.
    #[doc(hidden)]
    pub fn settings_form(&self) -> Option<Entity<SettingsForm>> {
        self.settings_form.clone()
    }

    // @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
    // @see docs/specs/220-preferences/design.md [DES-WRITE]
    pub(crate) fn save_preferences(
        &mut self,
        change: impl FnOnce(&mut Prefs),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.read(cx).is_covered() {
            return;
        }
        let mut prefs = Prefs::load();
        let appearance = prefs.appearance;
        change(&mut prefs);
        if prefs.try_save().is_err() {
            self.error = Some("Could not save preferences. Check the app preferences directory and try again.".into());
        } else {
            self.error = None;
            self.session
                .update(cx, |session, cx| session.apply_preferences(&prefs, cx));
            if prefs.appearance != appearance {
                crate::theme::follow_system(Some(window), cx);
            }
        }
        cx.notify();
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
    /// Validate the settings form and hand the result to the session; errors stay in the dialog.
    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.settings_form.clone() else { return };
        let settings = match form.read(cx).settings(cx) {
            Ok(settings) => settings,
            Err(message) => {
                self.error = Some(message);
                cx.notify();
                return;
            }
        };
        match self.session.update(cx, |s, cx| s.apply_settings(&settings, cx)) {
            Ok(changed) => self.session.update(cx, |s, cx| {
                s.prompt = None;
                if !changed {
                    s.notify_result("Vault settings unchanged.", false, cx);
                }
            }),
            Err(err) => {
                self.error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    /// Ask where to write the CSV, then export there.
    fn choose_export_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .map(|home| home.join("Documents"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let target = cx.prompt_for_new_path(&dir, Some("oxidevault-export.csv"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            this.update(cx, |this, cx| {
                // The file picker can outlast the idle time.
                if this.session.read(cx).is_covered() {
                    this.error = Some("The vault was idle, so nothing was exported. Export it again.".into());
                    return;
                }
                this.export_to(&path, cx);
            })
            .ok();
        })
        .detach();
    }

    // @see docs/specs/140-import-export/spec.md [FR-4]
    // @see docs/specs/140-import-export/design.md [DES-CSV]
    /// Write the plaintext CSV to `path` (which must not exist) and close the dialog; an error
    /// stays in the dialog.
    pub fn export_to(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match self.session.update(cx, |s, cx| s.export_csv(path, cx)) {
            Ok(_) => self.session.update(cx, |s, cx| s.set_prompt(None, cx)),
            Err(err) => {
                self.error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    fn load_history(&mut self, id: EntryId, cx: &mut Context<Self>) {
        let items = match self.session.update(cx, |s, cx| s.execute(Command::History(id), cx)) {
            Ok(Outcome::History(items)) => items,
            Ok(_) => Vec::new(),
            Err(err) => {
                self.error = Some(err.to_string());
                Vec::new()
            }
        };
        self.history = Some(HistoryState {
            items,
            viewing: None,
            reveal: false,
        });
    }

    fn view_version(&mut self, id: EntryId, index: usize, cx: &mut Context<Self>) {
        match self
            .session
            .update(cx, |s, cx| s.execute(Command::HistoryVersion { id, index }, cx))
        {
            Ok(Outcome::Entry(detail)) => {
                if let Some(h) = &mut self.history {
                    h.viewing = Some((index, detail));
                    h.reveal = false;
                }
                self.error = None;
            }
            Ok(_) => {}
            Err(err) => self.error = Some(err.to_string()),
        }
        cx.notify();
    }

    // @see docs/specs/120-entries/spec.md [FR-3] [FR-4]
    // @see docs/specs/120-entries/design.md [DES-HISTORY]
    fn restore_version(&mut self, id: EntryId, index: usize, cx: &mut Context<Self>) {
        match self
            .session
            .update(cx, |s, cx| s.execute(Command::RestoreHistory { id, index }, cx))
        {
            Ok(_) => {
                self.session.update(cx, |s, cx| {
                    s.prompt = None;
                    s.notify_result("Restored the earlier version.", false, cx);
                });
            }
            Err(err) => {
                self.error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    /// Type into the name field, as the user would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_input_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// The new-key form of the open change-master-key dialog. Used by headless tests.
    #[doc(hidden)]
    pub fn key_form(&self) -> Option<Entity<KeyForm>> {
        self.key_form.clone()
    }

    /// The error shown in the dialog, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_prompt(None, cx));
    }

    // @see docs/specs/220-preferences/spec.md [FR-3] [FR-5]
    // @see docs/specs/220-preferences/design.md [DES-LAYOUT]
    /// Carry out the primary action of the current dialog (button or Enter).
    pub fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.shown.clone() else { return };
        let name = self.input.read(cx).value().to_string();
        match prompt {
            Prompt::NewGroup { parent } => {
                let result = self
                    .session
                    .update(cx, |s, cx| s.execute(Command::CreateGroup { parent, name }, cx));
                match result {
                    Ok(_) => self.session.update(cx, |s, cx| {
                        s.prompt = None;
                        s.notify_result("Group created.", false, cx);
                    }),
                    Err(err) => {
                        self.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            }
            Prompt::RenameGroup { id, .. } => {
                let result = self
                    .session
                    .update(cx, |s, cx| s.execute(Command::RenameGroup { id, name }, cx));
                match result {
                    Ok(_) => self.session.update(cx, |s, cx| {
                        s.prompt = None;
                        s.notify_result("Group renamed.", false, cx);
                    }),
                    Err(err) => {
                        self.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            }
            Prompt::ConfirmBoundEntry { id, moving } => self.session.update(cx, |s, cx| {
                s.prompt = None;
                if moving {
                    s.set_prompt(Some(Prompt::MoveEntry { id }), cx);
                } else {
                    s.delete_entry_checked(id, cx);
                }
            }),
            Prompt::ConfirmDeleteEntry(id) => self.session.update(cx, |s, cx| {
                s.prompt = None;
                s.delete_entry_now(id, cx);
            }),
            Prompt::ConfirmDeleteGroup(id) => self.session.update(cx, |s, cx| {
                s.prompt = None;
                s.delete_group(id, cx);
            }),
            Prompt::ConfirmEmptyBin => self.session.update(cx, |s, cx| {
                s.prompt = None;
                s.empty_recycle_bin(cx);
            }),
            Prompt::ChangeKey => self.change_key(window, cx),
            Prompt::Import => {
                if let Some(view) = self.import_view.clone()
                    && view.update(cx, |view, cx| view.proceed(window, cx))
                {
                    self.session.update(cx, |s, cx| s.set_prompt(None, cx));
                }
            }
            Prompt::VaultSettings => self.apply_settings(cx),
            Prompt::Preferences => {
                if let Some(choice) = self.folder_choice {
                    self.save_preferences(|prefs| prefs.folders_collapsed = choice, window, cx);
                    if self.error.is_some() {
                        return;
                    }
                }
                self.close(cx);
            }
            Prompt::ExportCsv => self.choose_export_file(window, cx),
            Prompt::MoveGroup { .. }
            | Prompt::MoveEntry { .. }
            | Prompt::History(_)
            | Prompt::VaultHealth
            | Prompt::UnsavedOnVaultSwitch(_)
            | Prompt::UnsavedOnLock
            | Prompt::UnsavedOnQuit
            | Prompt::UnsavedOnSwitch { .. }
            | Prompt::UnsavedOnDuplicate { .. } => {}
        }
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    /// Validate the form and hand the new key to the session; errors stay in the dialog.
    fn change_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.key_form.clone() else { return };
        let credentials = match form.read(cx).credentials(cx) {
            Ok(credentials) => credentials,
            Err(message) => {
                self.error = Some(message);
                cx.notify();
                return;
            }
        };
        match self.session.update(cx, |s, cx| s.change_credentials(credentials, cx)) {
            Ok(()) => {
                form.update(cx, |form, cx| form.clear(window, cx));
                self.session.update(cx, |s, cx| s.set_prompt(None, cx));
            }
            Err(err) => {
                self.error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    fn switch_choice(&mut self, choice: SwitchChoice, to: EntryId, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_prompt(None, cx));
        cx.emit(DialogEvent::Switch { choice, to });
    }

    fn duplicate_choice(&mut self, choice: SwitchChoice, id: EntryId, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_prompt(None, cx));
        cx.emit(DialogEvent::Duplicate { choice, id });
    }

    /// Resolve the current lock, vault-switch or quit confirmation.
    pub fn lock_choice(&mut self, choice: LockChoice, cx: &mut Context<Self>) {
        let event = match &self.shown {
            Some(Prompt::UnsavedOnVaultSwitch(path)) => DialogEvent::VaultSwitch(choice, path.clone()),
            Some(Prompt::UnsavedOnLock) => DialogEvent::Lock(choice),
            Some(Prompt::UnsavedOnQuit) => DialogEvent::Quit(choice),
            _ => return,
        };
        self.close(cx);
        cx.emit(event);
    }

    fn pick_target(&mut self, prompt: &Prompt, to: GroupId, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.prompt = None;
            match prompt {
                Prompt::MoveEntry { id } => s.move_entry(*id, to, cx),
                Prompt::MoveGroup { id } => s.move_group(*id, to, cx),
                _ => {}
            }
        });
    }
}

fn title_of(prompt: &Prompt) -> &'static str {
    match prompt {
        Prompt::NewGroup { .. } => "New group",
        Prompt::RenameGroup { .. } => "Rename group",
        Prompt::MoveGroup { .. } => "Move group to",
        Prompt::MoveEntry { .. } => "Move entry to",
        Prompt::ConfirmBoundEntry { moving: true, .. } => "Move an entry that local access uses?",
        Prompt::ConfirmBoundEntry { moving: false, .. } => "Delete an entry that local access uses?",
        Prompt::ConfirmDeleteEntry(_) => "Delete permanently?",
        Prompt::ConfirmDeleteGroup(_) => "Delete group?",
        Prompt::ConfirmEmptyBin => "Empty the recycle bin?",
        Prompt::History(_) => "Earlier versions",
        Prompt::UnsavedOnLock | Prompt::UnsavedOnVaultSwitch(_) | Prompt::UnsavedOnQuit => "Unsaved changes",
        Prompt::UnsavedOnSwitch { .. } | Prompt::UnsavedOnDuplicate { .. } => "Unsaved changes in the editor",
        Prompt::ChangeKey => "Change master key",
        Prompt::Import => "Import",
        Prompt::ExportCsv => "Export as CSV",
        Prompt::VaultSettings => "Vault settings",
        Prompt::Preferences => "Preferences",
        Prompt::VaultHealth => "Vault Health",
    }
}

impl Render for Dialogs {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(prompt) = self.shown.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, popover, border, overlay) = (theme.muted_foreground, theme.popover, theme.border, scrim(cx));
        let tree = self.session.read(cx).tree.clone();

        let mut body = v_flex().gap_2();
        let mut buttons = h_flex().gap_2().justify_end();

        match &prompt {
            Prompt::NewGroup { .. } | Prompt::RenameGroup { .. } => {
                body = body.child(Input::new(&self.input));
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .icon(icon(if matches!(prompt, Prompt::NewGroup { .. }) {
                                Ph::FolderPlus
                            } else {
                                Ph::PencilSimple
                            }))
                            .label(if matches!(prompt, Prompt::NewGroup { .. }) {
                                "Create"
                            } else {
                                "Rename"
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::MoveGroup { .. } | Prompt::MoveEntry { .. } => {
                let exclude = if let Prompt::MoveGroup { id } = &prompt {
                    Some(*id)
                } else {
                    None
                };
                let options = tree.as_ref().map(|t| group_options(t, exclude)).unwrap_or_default();
                let rows = options.into_iter().enumerate().map(|(i, option)| {
                    let (target, p) = (option.id, prompt.clone());
                    div().pl(px(12. * option.depth as f32)).child(
                        Button::new(gpui::ElementId::NamedInteger("target".into(), i as u64))
                            .ghost()
                            .small()
                            .icon(icon(Ph::Folder))
                            .label(option.label.clone())
                            .on_click(cx.listener(move |this, _, _, cx| this.pick_target(&p, target, cx))),
                    )
                });
                body = body.child(
                    v_flex()
                        .id("targets")
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .gap_px()
                        .children(rows),
                );
                buttons = buttons.child(
                    Button::new("cancel")
                        .icon(icon(Ph::X))
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                );
            }
            Prompt::ConfirmBoundEntry { id, moving } => {
                let session = self.session.read(cx);
                let title = session
                    .detail
                    .as_ref()
                    .filter(|detail| detail.summary.id == *id)
                    .map(|detail| detail.summary.title.clone())
                    .or_else(|| {
                        session
                            .results
                            .iter()
                            .find(|entry| entry.id == *id)
                            .map(|entry| entry.title.clone())
                    })
                    .unwrap_or_default();
                let warning = crate::session::bound_entry_warning(&title, &session.uses_of(*id), *moving);
                body = body.child(
                    div()
                        .debug_selector(|| "bound-entry-warning".into())
                        .text_sm()
                        .text_color(muted)
                        .child(warning),
                );
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(if *moving {
                        Button::new("ok")
                            .primary()
                            .icon(icon(Ph::Folder))
                            .label("Choose where to move it")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)))
                    } else {
                        Button::new("ok")
                            .danger()
                            .icon(icon(Ph::Trash))
                            .label("Delete anyway")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)))
                    });
            }
            Prompt::ConfirmDeleteEntry(_) => {
                body = body.child(div().text_sm().text_color(muted).child(
                    "This entry will be deleted for good and can't be restored. It is recorded as deleted in the vault.",
                ));
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .danger()
                            .icon(icon(Ph::Trash))
                            .label("Delete permanently")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::ConfirmDeleteGroup(id) => {
                let (name, count) = tree
                    .as_ref()
                    .and_then(|t| find_group(t, *id))
                    .map(|g| (g.name.clone(), g.entry_count))
                    .unwrap_or_default();
                body = body.child(div().text_sm().text_color(muted).child(format!(
                    "Delete the group \"{name}\" with everything in it ({count} entries directly inside)? \
                     It goes to the recycle bin when the vault uses one, otherwise it is deleted for good."
                )));
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .danger()
                            .icon(icon(Ph::Trash))
                            .label("Delete group")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::ConfirmEmptyBin => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Everything in the recycle bin is deleted for good."),
                );
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .danger()
                            .icon(icon(Ph::Recycle))
                            .label("Empty recycle bin")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::UnsavedOnLock | Prompt::UnsavedOnVaultSwitch(_) | Prompt::UnsavedOnQuit => {
                let (question, discard, save) = match prompt {
                    Prompt::UnsavedOnVaultSwitch(_) => (
                        "Save changes before switching vaults?",
                        "Discard and switch",
                        "Save and switch",
                    ),
                    Prompt::UnsavedOnQuit => ("Save changes before quitting?", "Discard and quit", "Save and quit"),
                    _ => ("Save changes before locking?", "Discard and lock", "Save and lock"),
                };
                body = body.child(div().text_sm().text_color(muted).child(question));
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.lock_choice(LockChoice::Cancel, cx))),
                    )
                    .child(
                        Button::new("discard")
                            .danger()
                            .icon(icon(Ph::Trash))
                            .label(discard)
                            .on_click(cx.listener(|this, _, _, cx| this.lock_choice(LockChoice::DiscardAndLock, cx))),
                    )
                    .child(
                        Button::new("save-lock")
                            .primary()
                            .icon(icon(Ph::FloppyDisk))
                            .label(save)
                            .on_click(cx.listener(|this, _, _, cx| this.lock_choice(LockChoice::SaveAndLock, cx))),
                    );
            }
            Prompt::UnsavedOnSwitch { to } => {
                let to = *to;
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("The editor has changes that aren't in the vault yet. Apply them, or discard them?"),
                );
                buttons = buttons
                    .child(
                        Button::new("stay")
                            .icon(icon(Ph::PencilSimple))
                            .label("Keep editing")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.switch_choice(SwitchChoice::Stay, to, cx)),
                            ),
                    )
                    .child(
                        Button::new("discard-switch")
                            .danger()
                            .outline()
                            .icon(icon(Ph::Trash))
                            .label("Discard")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.switch_choice(SwitchChoice::Discard, to, cx)),
                            ),
                    )
                    .child(
                        Button::new("apply-switch")
                            .primary()
                            .icon(icon(Ph::Check))
                            .label("Apply")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.switch_choice(SwitchChoice::Apply, to, cx)),
                            ),
                    );
            }
            Prompt::UnsavedOnDuplicate { id } => {
                let id = *id;
                body = body.child(div().text_sm().text_color(muted).child(
                    "The editor has changes that aren't in the vault yet. Apply them first so the copy includes \
                     them, or discard them?",
                ));
                buttons = buttons
                    .child(
                        Button::new("stay")
                            .icon(icon(Ph::PencilSimple))
                            .label("Keep editing")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.duplicate_choice(SwitchChoice::Stay, id, cx)),
                            ),
                    )
                    .child(
                        Button::new("discard-duplicate")
                            .danger()
                            .outline()
                            .icon(icon(Ph::Trash))
                            .label("Discard")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.duplicate_choice(SwitchChoice::Discard, id, cx);
                            })),
                    )
                    .child(
                        Button::new("apply-duplicate")
                            .primary()
                            .icon(icon(Ph::Check))
                            .label("Apply")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.duplicate_choice(SwitchChoice::Apply, id, cx)),
                            ),
                    );
            }
            Prompt::Import => {
                if let Some(view) = &self.import_view {
                    body = body.child(view.clone());
                    let (label, enabled, step) = {
                        let v = view.read(cx);
                        (v.primary_label(), v.can_proceed(), v.step())
                    };
                    buttons = buttons
                        .child(
                            Button::new("cancel")
                                .icon(icon(Ph::X))
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                        )
                        .child(
                            Button::new("ok")
                                .primary()
                                .icon(icon(if step == Step::Preview { Ph::Check } else { Ph::File }))
                                .label(label)
                                .disabled(!enabled)
                                .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                        );
                }
            }
            Prompt::ExportCsv => {
                body = body.child(div().text_sm().text_color(muted).child(
                    "The CSV file is not encrypted: every password, note and one-time-password secret in this vault will \
                     be readable by anyone who gets the file. Save it somewhere private, use it, then delete it and \
                     empty the Trash. It is written only where you choose. CSV omits attachments, custom fields, \
                     custom icons, tags, password history and entries in the recycle bin.",
                ));
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .danger()
                            .icon(icon(Ph::ArrowSquareOut))
                            .label("Export unencrypted…")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::VaultHealth => {
                body = body.children(self.health_view.clone());
                buttons = buttons.child(
                    Button::new("health-close")
                        .label("Close")
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                );
            }
            Prompt::Preferences => {
                body = crate::preferences_ui::controls(
                    body,
                    self.session.read(cx),
                    self.folder_choice,
                    &self.first_preference,
                    cx,
                );
                buttons = buttons.child(
                    Button::new("preferences-done")
                        .label(if self.folder_choice.is_some() {
                            "Cancel folder change"
                        } else {
                            "Done"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                );
                if self.folder_choice.is_some() {
                    buttons = buttons.child(
                        div().debug_selector(|| "save-folders".into()).child(
                            Button::new("save-folders")
                                .primary()
                                .label("Save folders")
                                .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                        ),
                    );
                }
            }
            Prompt::VaultSettings => {
                if let Some(form) = &self.settings_form {
                    body = body.child(form.clone());
                }
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .icon(icon(Ph::Check))
                            .label("Apply")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                    );
            }
            Prompt::ChangeKey => {
                body = body.child(hint(
                    "Choose a new master password and/or key file. It applies when you save; until then the file on \
                     disk still opens with the current key.",
                    cx,
                ));
                if let Some(form) = &self.key_form {
                    body = body.child(form.clone());
                }
                buttons = buttons
                    .child(
                        div().debug_selector(|| "change-key-cancel".into()).child(
                            Button::new("cancel")
                                .icon(icon(Ph::X))
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "change-key-ok".into()).child(
                            Button::new("ok")
                                .primary()
                                .icon(icon(Ph::Key))
                                .label("Change master key")
                                .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
                        ),
                    );
            }
            Prompt::History(id) => {
                let id = *id;
                if let Some(h) = &self.history {
                    let rows = h.items.iter().rev().map(|item| {
                        let index = item.index;
                        let selected = h.viewing.as_ref().is_some_and(|(i, _)| *i == index);
                        let when = item.modified.map(format_date).unwrap_or_else(|| "unknown date".into());
                        let title = if item.title.is_empty() {
                            "(untitled)".to_string()
                        } else {
                            item.title.clone()
                        };
                        Button::new(gpui::ElementId::NamedInteger("version".into(), index as u64))
                            .ghost()
                            .small()
                            .selected(selected)
                            .icon(icon(Ph::ClockCounterClockwise))
                            .label(format!("{when} · {title}"))
                            .on_click(cx.listener(move |this, _, _, cx| this.view_version(id, index, cx)))
                    });
                    body = body.child(if h.items.is_empty() {
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("This entry has no earlier versions.")
                            .into_any_element()
                    } else {
                        v_flex()
                            .id("versions")
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .gap_px()
                            .children(rows)
                            .into_any_element()
                    });
                    if let Some((index, d)) = &h.viewing {
                        let index = *index;
                        let field = |label: &'static str, value: String| {
                            h_flex()
                                .gap_2()
                                .child(div().w(px(80.)).flex_none().text_sm().text_color(muted).child(label))
                                .child(div().flex_1().min_w_0().text_sm().child(value))
                        };
                        let password = if h.reveal {
                            d.password.to_string()
                        } else {
                            "••••••••••".to_string()
                        };
                        body = body.child(
                            v_flex()
                                .gap_1()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(border)
                                .child(field("Title", d.summary.title.clone()))
                                .child(field("Username", d.summary.username.clone()))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(div().flex_1().child(field("Password", password)))
                                        .child(
                                            icon_button(
                                                "history-reveal",
                                                if h.reveal { Ph::EyeSlash } else { Ph::Eye },
                                                if h.reveal { "Hide password" } else { "Show password" },
                                            )
                                            .on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    if let Some(h) = &mut this.history {
                                                        h.reveal = !h.reveal;
                                                    }
                                                    cx.notify();
                                                },
                                            )),
                                        ),
                                )
                                .child(field("URL", d.summary.url.clone()))
                                .when(!d.notes.is_empty(), |el| el.child(field("Notes", d.notes.clone()))),
                        );
                        buttons = buttons.child(
                            Button::new("restore-version")
                                .primary()
                                .icon(icon(Ph::ArrowCounterClockwise))
                                .label("Restore this version")
                                .on_click(cx.listener(move |this, _, _, cx| this.restore_version(id, index, cx))),
                        );
                    }
                }
                buttons = buttons.child(
                    Button::new("close")
                        .icon(icon(Ph::X))
                        .label("Close")
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                );
            }
        }

        let card = v_flex()
            .id("dialog")
            .w(px(
                if matches!(
                    prompt,
                    Prompt::ChangeKey | Prompt::Import | Prompt::VaultSettings | Prompt::VaultHealth
                ) {
                    520.
                } else {
                    440.
                },
            ))
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(popover)
            .shadow_lg()
            .on_key_down(cx.listener(
                |this, event: &KeyDownEvent, window, cx| match event.keystroke.key.as_str() {
                    "escape" => {
                        if this.shown == Some(Prompt::UnsavedOnLock) {
                            this.lock_choice(LockChoice::Cancel, cx);
                        } else {
                            this.close(cx);
                        }
                        cx.stop_propagation();
                    }
                    // Preferences buttons handle Enter on key-up. Accepting on
                    // key-down could save a pending choice while cancelling.
                    "enter" if this.shown != Some(Prompt::Preferences) => {
                        this.accept(window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                },
            ))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(icon_tile(dialog_icon(&prompt), 32., cx))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title_of(&prompt)),
                    ),
            )
            .child(body)
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    h_flex()
                        .debug_selector(|| "dialog-error".into())
                        .gap_2()
                        .items_start()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(icon_sm(Ph::Warning, cx.theme().danger))
                        .child(div().flex_1().min_w_0().child(error)),
                )
            })
            .child(buttons)
            .focus_trap("vault-dialog", &self.focus);

        // Full-window scrim; it swallows mouse input so the panes behind stay inert.
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(overlay)
            .flex()
            .items_center()
            .justify_center()
            .child(card)
            .into_any_element()
    }
}

/// The icon shown in a dialog's header tile.
fn dialog_icon(prompt: &Prompt) -> Ph {
    match prompt {
        Prompt::NewGroup { .. } => Ph::FolderPlus,
        Prompt::RenameGroup { .. } | Prompt::UnsavedOnSwitch { .. } => Ph::PencilSimple,
        Prompt::MoveGroup { .. } | Prompt::MoveEntry { .. } | Prompt::ConfirmBoundEntry { moving: true, .. } => {
            Ph::Folder
        }
        Prompt::ConfirmDeleteEntry(_)
        | Prompt::ConfirmDeleteGroup(_)
        | Prompt::ConfirmBoundEntry { moving: false, .. } => Ph::Trash,
        Prompt::ConfirmEmptyBin => Ph::Recycle,
        Prompt::History(_) => Ph::ClockCounterClockwise,
        Prompt::UnsavedOnLock | Prompt::UnsavedOnVaultSwitch(_) | Prompt::UnsavedOnQuit => Ph::Lock,
        Prompt::ChangeKey => Ph::Key,
        Prompt::UnsavedOnDuplicate { .. } => Ph::Copy,
        Prompt::Import => Ph::DownloadSimple,
        Prompt::ExportCsv => Ph::ArrowSquareOut,
        Prompt::VaultSettings => Ph::SlidersHorizontal,
        Prompt::Preferences => Ph::Clock,
        Prompt::VaultHealth => Ph::ShieldCheck,
    }
}

/// Convenience for panes: the scope a "New group" should use as parent.
pub fn new_group_parent(session: &Session) -> Option<GroupId> {
    match &session.scope {
        SearchScope::Group(id) => Some(*id),
        _ => session.tree.as_ref().map(|t| t.id),
    }
}

#[cfg(test)]
mod accessibility_tests;
