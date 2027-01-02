//! The unlocked window: top bar and three panes.
//!
//! Pane contract (each pane is its own view over the shared [`Session`]):
//! - `Sidebar::new(session, window, cx)`
//! - `EntryList::new(session, window, cx)`, `EntryList::focus_search(window, cx)`
//! - `EntryDetailView::new(session, window, cx)`, `commit(cx)` to push pending edits into the
//!   session, `has_unsaved(cx)` to report edits not yet pushed.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-2]
//! @see docs/specs/200-desktop-shell/design.md [DES-PANES]
//! @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
//! @see docs/specs/200-desktop-shell/design.md [DES-EDIT]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, PathPromptOptions, Render, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::DialogEntrance;
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::resizable::{ResizablePanelEvent, ResizableState, h_resizable, resizable_panel};
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use oxidevault_core::EntryId;

use crate::actions::{
    ChangeMasterKey, CopyPassword, CopyTotp, CopyUsername, DeleteEntry, EditEntry, ExportCsv, Find, ImportVault, Lock,
    MoveToGroup, NewEntry, OpenGenerator, OpenPalette, OpenUrl, OpenVault, Preferences, Save, UpgradeFormat,
    VaultHealth, VaultSettings,
};
use crate::dialogs::{DialogEvent, Dialogs, LockChoice, Prompt, SwitchChoice};
use crate::entry_detail::EntryDetailView;
use crate::entry_list::{EntryList, EntryListEvent, typed_text};
use crate::generator_ui::GeneratorPanel;
use crate::icons::{Ph, icon};
use crate::palette::{Palette, PaletteEvent};
use crate::prefs::{LIST_WIDTHS, Prefs, SIDEBAR_WIDTHS};
use crate::session::{Recovery, Session, SessionEvent};
use crate::sidebar::Sidebar;
use crate::theme::{WARNING_TINT, brand_tile, icon_sm, tint};

/// The narrowest the detail pane may get, so a field row and its copy button stay usable. With the
/// sidebar and list at their narrowest (160 + 240) the window needs 760 px; `main.rs` keeps it wider.
pub const DETAIL_MIN_WIDTH: f32 = 360.;

pub struct Shell {
    session: Entity<Session>,
    sidebar: Entity<Sidebar>,
    list: Entity<EntryList>,
    detail: Entity<EntryDetailView>,
    dialogs: Entity<Dialogs>,
    palette: Entity<Palette>,
    generator: Entity<GeneratorPanel>,
    /// The three panes' sizes. Written to the preferences when a drag ends.
    panes: Entity<ResizableState>,
    /// The size each side pane starts with: the chosen widths, fitted to the window. Later sizes
    /// live in `panes`.
    first_widths: (f32, f32),
    /// The sidebar and list widths the person chose, also while a small window shows less.
    wanted_widths: (f32, f32),
    _panes_subscription: Subscription,
    /// Keeps keyboard focus inside the shell so menu items and shortcuts always have a target.
    focus_handle: FocusHandle,
    /// The banner's "Also switch to Argon2" checkbox (on by default).
    upgrade_argon2: bool,
    choosing_recovery_path: bool,
    _subscriptions: Vec<Subscription>,
}

// @see docs/specs/200-desktop-shell/spec.md [FR-2]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
/// The sidebar and list widths that leave the detail pane its smallest width in a window this wide.
/// The list gives way first, then the sidebar, and neither goes below its own smallest width.
fn fitted_widths((sidebar, list): (f32, f32), window: f32) -> (f32, f32) {
    let room = window - DETAIL_MIN_WIDTH;
    let list = list.min((room - sidebar).max(*LIST_WIDTHS.start() as f32));
    let sidebar = sidebar.min((room - list).max(*SIDEBAR_WIDTHS.start() as f32));
    (sidebar, list)
}

impl Shell {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(session.clone(), window, cx));
        let list = cx.new(|cx| EntryList::new(session.clone(), window, cx));
        let detail = cx.new(|cx| EntryDetailView::new(session.clone(), window, cx));
        let focus_handle = cx.focus_handle();
        let palette = cx.new(|cx| Palette::new(session.clone(), window, cx));
        let generator = cx.new(|cx| GeneratorPanel::new(session.clone(), window, cx));
        let panes = cx.new(|_| ResizableState::default());
        let dialogs = cx.new(|cx| Dialogs::new(session.clone(), focus_handle.clone(), window, cx));
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            // Focus is taken back in this one place. Closing the editor, a dialog or the local
            // access screen removes the focused element; with nothing focused the shell's actions
            // have no dispatch path, so the menus would stay disabled until a click.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus_handle, cx)),
            cx.subscribe_in(
                &list,
                window,
                |this, _, event: &EntryListEvent, window, cx| match event {
                    EntryListEvent::OpenDetail => this.focus_detail(window, cx),
                },
            ),
            cx.subscribe_in(
                &palette,
                window,
                |this, _, event: &PaletteEvent, window, cx| match event {
                    PaletteEvent::ShowEntry => this.focus_detail(window, cx),
                },
            ),
            cx.observe_window_bounds(window, |this, window, cx| this.fit_panes(window, cx)),
            cx.subscribe(&dialogs, |this, _, event: &DialogEvent, cx| match event {
                DialogEvent::VaultSwitch(choice, path) => {
                    this.answer_leave(*choice, SessionEvent::SwitchTo(path.clone()), cx);
                }
                DialogEvent::Lock(choice) => this.answer_lock_prompt(*choice, cx),
                DialogEvent::Quit(choice) => this.answer_leave(*choice, SessionEvent::Quit, cx),
                DialogEvent::Switch { choice, to } => this.answer_switch_prompt(*choice, *to, cx),
                DialogEvent::Duplicate { choice, id } => this.answer_duplicate_prompt(*choice, *id, cx),
            }),
        ];
        list.update(cx, |list, cx| list.focus_search(window, cx));
        // A missing, malformed or out of range value was already replaced by the default.
        let prefs = Prefs::load();
        let wanted_widths = (prefs.sidebar_width as f32, prefs.list_width as f32);
        let first_widths = fitted_widths(wanted_widths, f32::from(window.viewport_size().width));
        Self {
            focus_handle,
            session,
            sidebar,
            list,
            detail,
            dialogs,
            palette,
            generator,
            _panes_subscription: Self::watch_panes(&panes, cx),
            panes,
            first_widths,
            wanted_widths,
            upgrade_argon2: true,
            choosing_recovery_path: false,
            _subscriptions: subscriptions,
        }
    }

    /// The shell's own focus target, used when no field has keyboard focus.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Move focus to the selected entry's detail, unless a question about the editor is open.
    fn focus_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).prompt.is_none() {
            self.detail.update(cx, |detail, cx| detail.focus(window, cx));
        }
    }

    /// The palette. Used by tests.
    pub fn palette(&self) -> Entity<Palette> {
        self.palette.clone()
    }

    /// The standalone generator. Used by tests.
    pub fn generator(&self) -> Entity<GeneratorPanel> {
        self.generator.clone()
    }

    /// The sidebar. Used by tests.
    pub fn sidebar(&self) -> Entity<Sidebar> {
        self.sidebar.clone()
    }

    /// The pane sizes, for tests that drag a divider.
    #[doc(hidden)]
    pub fn pane_state(&self) -> Entity<ResizableState> {
        self.panes.clone()
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-2]
    // @see docs/specs/200-desktop-shell/design.md [DES-PANES]
    /// Store the sidebar and list widths once a drag has ended. Nothing but the two numbers goes to
    /// the file.
    fn remember_panes(&mut self, panes: &Entity<ResizableState>, cx: &mut Context<Self>) {
        let sizes = panes.read(cx).sizes();
        if let [sidebar, list, ..] = sizes.as_slice() {
            self.wanted_widths = (f32::from(*sidebar), f32::from(*list));
            Prefs::store_pane_widths(self.wanted_widths.0, self.wanted_widths.1);
        }
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-2]
    // @see docs/specs/200-desktop-shell/design.md [DES-PANES]
    /// Keep room for the detail pane when the window changes size. The toolkit leaves the two side
    /// panes as they are, so in a smaller window they would push the detail out of it. The chosen
    /// widths are kept and come back when there is room again. Nothing is written.
    fn fit_panes(&mut self, window: &Window, cx: &mut Context<Self>) {
        let fitted = fitted_widths(self.wanted_widths, f32::from(window.viewport_size().width));
        let shown = match self.panes.read(cx).sizes().as_slice() {
            [sidebar, list, ..] => (f32::from(*sidebar), f32::from(*list)),
            _ => self.first_widths,
        };
        if (shown.0 - fitted.0).abs() < 1. && (shown.1 - fitted.1).abs() < 1. {
            return;
        }
        // A new state takes its sizes from the panels below. Its resize call works from the last
        // layout, so two calls in a row would undo each other.
        self.first_widths = fitted;
        self.panes = cx.new(|_| ResizableState::default());
        self._panes_subscription = Self::watch_panes(&self.panes, cx);
        cx.notify();
    }

    /// One event per finished drag, never one per frame: the file is written once.
    fn watch_panes(panes: &Entity<ResizableState>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(panes, |this, panes, _: &ResizablePanelEvent, cx| {
            this.remember_panes(&panes, cx);
        })
    }

    /// The entry list. Used by tests.
    pub fn list(&self) -> Entity<EntryList> {
        self.list.clone()
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-2]
    // @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
    /// Keys typed while nothing that takes text has focus: the shell itself or the detail view.
    /// A printable character starts a search; navigation keys drive the list.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focused) = window.focused(cx) else { return };
        let on_shell = focused == self.focus_handle;
        if !on_shell && focused != *self.detail.read(cx).focus_target() {
            return;
        }
        if on_shell
            && self
                .list
                .update(cx, |list, cx| list.navigate(event.keystroke.key.as_str(), window, cx))
        {
            cx.stop_propagation();
        } else if let Some(text) = typed_text(event) {
            self.list.update(cx, |list, cx| list.start_search(&text, window, cx));
            cx.stop_propagation();
        }
    }

    // @see docs/specs/120-entries/spec.md [FR-2]
    // @see docs/specs/120-entries/design.md [DES-TREE]
    /// Ask where to move the selected entry. A bound entry is warned about first, through the same
    /// session call as the list's context menu.
    pub fn move_selected(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let allowed = session.is_writable()
            && !session.is_busy()
            && session.prompt.is_none()
            && session.scope != oxidevault_core::SearchScope::RecycleBin;
        if self.detail.read(cx).is_editing() || !allowed {
            return;
        }
        if let Some(id) = session.selected {
            self.session.update(cx, |s, cx| s.move_entry_prompt(id, cx));
        }
    }

    /// True if the vault or any pane has changes that aren't saved to disk.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.session.read(cx).is_dirty() || self.detail.read(cx).has_unsaved(cx)
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if let Err(message) = self.detail.update(cx, super::entry_detail::EntryDetailView::commit) {
            self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
            return;
        }
        self.session.update(cx, super::session::Session::save);
    }

    // @see docs/specs/110-kdbx-storage/spec.md [FR-4]
    // @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
    /// Commit the editor only after the user has picked a path. Cancelling preserves its draft.
    fn choose_recovery_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if self.choosing_recovery_path || session.is_busy() || session.recovery.is_none() {
            return;
        }
        let Some(dir) = session.current_path().and_then(|p| p.parent()) else {
            return;
        };
        let target = cx.prompt_for_new_path(dir, Some("Recovered.kdbx"));
        self.choosing_recovery_path = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = target.await;
            this.update(cx, |this, cx| {
                this.choosing_recovery_path = false;
                cx.notify();
                let session = this.session.read(cx);
                // The file picker can outlast the idle time.
                if session.is_covered() {
                    this.session.update(cx, |s, cx| {
                        s.set_status("The vault was idle, so no copy was saved. Save the copy again.", cx);
                    });
                    return;
                }
                if session.is_busy() || session.recovery.is_none() {
                    return;
                }
                match answer {
                    Ok(Ok(Some(path))) => {
                        if this
                            .detail
                            .update(cx, super::entry_detail::EntryDetailView::commit)
                            .is_err()
                        {
                            this.session.update(cx, |s, cx| {
                                s.notify_result("Resolve the entry editor’s error before saving a copy.", true, cx);
                            });
                            return;
                        }
                        this.session.update(cx, |s, cx| s.save_recovery_copy(path, cx));
                    }
                    Ok(Ok(None)) => {}
                    _ => this.session.update(cx, |s, cx| {
                        s.notify_result("Couldn’t open the file picker. Try again.", true, cx);
                    }),
                }
            })
            .ok();
        })
        .detach();
    }

    fn may_reopen_original(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        matches!(session.recovery, Some(Recovery::Copied { revision, .. }) if session.revision == revision)
            && !self.detail.read(cx).has_unsaved(cx)
            && !session.is_busy()
            && !self.choosing_recovery_path
    }

    fn reopen_original(&mut self, cx: &mut Context<Self>) {
        if self.may_reopen_original(cx)
            && let Some(path) = self.session.read(cx).current_path().map(std::path::Path::to_path_buf)
        {
            self.session
                .update(cx, |s, cx| s.leave(SessionEvent::SwitchTo(path), cx));
        }
    }

    /// Lock, unless there are unsaved changes: then ask (Save and lock / Discard and lock /
    /// Cancel). Nothing is locked until the prompt is answered.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if session.is_covered() || session.prompt == Some(Prompt::UnsavedOnLock) {
            return;
        }
        if self.has_unsaved(cx) {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnLock), cx));
            return;
        }
        self.session.update(cx, super::session::Session::lock);
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    /// True if the app can quit now. Otherwise ask about the unsaved changes, or let the running
    /// save finish first. The session then emits [`SessionEvent::Quit`], unless the answer was
    /// Cancel or the save failed.
    pub(crate) fn may_quit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.has_unsaved(cx) {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnQuit), cx));
            return false;
        }
        // A running save holds the vault, so its changes don't count as unsaved until it fails.
        if self.session.read(cx).is_saving() {
            self.session
                .update(cx, |s, cx| s.save_then_leave(SessionEvent::Quit, cx));
            return false;
        }
        true
    }

    pub(crate) fn choose_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).is_busy() || self.session.read(cx).prompt.is_some() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Switch vault".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                this.update(cx, |this, cx| this.switch_vault(path, cx)).ok();
            }
        })
        .detach();
    }

    /// Open the selected vault after resolving any changes in this one.
    pub fn switch_vault(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if session.is_busy()
            || session.is_covered()
            || session.prompt.is_some()
            || session.current_path().is_some_and(|current| {
                current == path
                    || current
                        .canonicalize()
                        .is_ok_and(|p| path.canonicalize().as_ref().ok() == Some(&p))
            })
        {
            return;
        }
        if self.has_unsaved(cx) {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnVaultSwitch(path)), cx));
        } else {
            self.session
                .update(cx, |s, cx| s.leave(SessionEvent::SwitchTo(path), cx));
        }
    }

    /// The answer to the unsaved-changes prompt (also what its buttons do).
    pub fn answer_lock_prompt(&mut self, choice: LockChoice, cx: &mut Context<Self>) {
        self.answer_leave(choice, SessionEvent::Locked, cx);
    }

    /// Quit without saving, from the cover of an idle vault. A save that was already running
    /// still finishes first.
    pub(crate) fn discard_and_quit(&mut self, cx: &mut Context<Self>) {
        self.answer_leave(LockChoice::DiscardAndLock, SessionEvent::Quit, cx);
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    fn answer_leave(&mut self, choice: LockChoice, next: SessionEvent, cx: &mut Context<Self>) {
        match choice {
            LockChoice::Cancel => {}
            // Discarding a draft must not cut off a running save of earlier changes.
            LockChoice::DiscardAndLock if self.session.read(cx).is_saving() => {
                self.session.update(cx, |s, cx| s.save_then_leave(next, cx));
            }
            LockChoice::DiscardAndLock => self.session.update(cx, |s, cx| s.leave(next, cx)),
            LockChoice::SaveAndLock => {
                if let Err(message) = self.detail.update(cx, super::entry_detail::EntryDetailView::commit) {
                    self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
                    return;
                }
                self.session.update(cx, |s, cx| s.save_then_leave(next, cx));
            }
        }
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    /// The answer to "the editor has changes" when another entry was picked (also what its
    /// buttons do). Apply keeps the editor open, with its error, if the vault refuses the
    /// changes.
    pub fn answer_switch_prompt(&mut self, choice: SwitchChoice, to: EntryId, cx: &mut Context<Self>) {
        match choice {
            SwitchChoice::Stay => {}
            SwitchChoice::Discard => {
                self.detail
                    .update(cx, super::entry_detail::EntryDetailView::close_editor);
                self.session.update(cx, |s, cx| s.select(Some(to), cx));
            }
            SwitchChoice::Apply => {
                if let Err(message) = self.detail.update(cx, super::entry_detail::EntryDetailView::commit) {
                    self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
                    return;
                }
                self.detail
                    .update(cx, super::entry_detail::EntryDetailView::close_editor);
                self.session.update(cx, |s, cx| s.select(Some(to), cx));
            }
        }
    }

    /// The answer to "the editor has changes" when duplicating an entry. Apply keeps the editor
    /// open, with its error, if the vault refuses the changes.
    pub fn answer_duplicate_prompt(&mut self, choice: SwitchChoice, id: EntryId, cx: &mut Context<Self>) {
        match choice {
            SwitchChoice::Stay => return,
            SwitchChoice::Discard => {}
            SwitchChoice::Apply => {
                if let Err(message) = self.detail.update(cx, super::entry_detail::EntryDetailView::commit) {
                    self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
                    return;
                }
            }
        }
        self.detail
            .update(cx, super::entry_detail::EntryDetailView::close_editor);
        self.session.update(cx, |s, cx| s.duplicate_entry(id, cx));
    }

    /// Open a dialog that changes the vault (import, settings): a writable, idle vault only.
    fn open_editing_prompt(&mut self, prompt: Prompt, what: &str, cx: &mut Context<Self>) {
        let (writable, busy) = {
            let s = self.session.read(cx);
            (s.is_writable(), s.is_busy())
        };
        if !writable || busy {
            let message = format!("{what} after the vault is writable.");
            self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
            return;
        }
        self.session.update(cx, |s, cx| s.set_prompt(Some(prompt), cx));
    }

    /// Open the import dialog.
    pub fn import(&mut self, cx: &mut Context<Self>) {
        self.open_editing_prompt(Prompt::Import, "Import", cx);
    }

    /// Open the vault settings dialog.
    pub fn vault_settings(&mut self, cx: &mut Context<Self>) {
        self.open_editing_prompt(Prompt::VaultSettings, "Change the settings", cx);
    }

    fn preferences(&mut self, cx: &mut Context<Self>) {
        if !self.session.read(cx).is_busy() {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::Preferences), cx));
        }
    }

    /// Open the read-only Vault Health report.
    pub fn vault_health(&mut self, cx: &mut Context<Self>) {
        if !self.session.read(cx).is_busy() {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::VaultHealth), cx));
        }
    }

    /// Dismiss the KDBX 4.1 notice for this vault.
    pub fn dismiss_kdbx40_notice(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, Session::dismiss_kdbx40_notice);
    }

    /// Open the CSV export warning (reading works on a read-only vault too).
    pub fn export_csv(&mut self, cx: &mut Context<Self>) {
        if self.session.read(cx).is_busy() {
            return;
        }
        self.session
            .update(cx, |s, cx| s.set_prompt(Some(Prompt::ExportCsv), cx));
    }

    /// Whether the banner's "Also switch to Argon2" box is ticked.
    pub fn upgrade_argon2(&self) -> bool {
        self.upgrade_argon2
    }

    /// Tick or untick the banner's Argon2 box.
    pub fn set_upgrade_argon2(&mut self, on: bool, cx: &mut Context<Self>) {
        self.upgrade_argon2 = on;
        cx.notify();
    }

    /// Open the change-master-key dialog (a writable vault only).
    pub fn change_master_key(&mut self, cx: &mut Context<Self>) {
        let (writable, busy) = {
            let s = self.session.read(cx);
            (s.is_writable(), s.is_busy())
        };
        if !writable || busy {
            self.session.update(cx, |s, cx| {
                s.notify_result("Change the master key after the vault is writable.", true, cx);
            });
            return;
        }
        self.session
            .update(cx, |s, cx| s.set_prompt(Some(Prompt::ChangeKey), cx));
    }

    /// Upgrade a KDBX 3 vault (nothing is written until Save).
    pub fn upgrade_format(&mut self, cx: &mut Context<Self>) {
        let argon2 = self.upgrade_argon2;
        self.session.update(cx, |s, cx| s.upgrade_format(argon2, cx));
    }

    /// The detail pane (and its editor). Used by tests.
    pub fn detail(&self) -> Entity<EntryDetailView> {
        self.detail.clone()
    }

    /// The dialog layer. Used by tests.
    pub fn dialogs(&self) -> Entity<Dialogs> {
        self.dialogs.clone()
    }

    pub fn new_entry(&mut self, cx: &mut Context<Self>) {
        self.detail.update(cx, super::entry_detail::EntryDetailView::begin_new);
    }

    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if self.detail.read(cx).is_editing() {
            return;
        }
        let selected = self.session.read(cx).selected;
        if let Some(id) = selected {
            self.session.update(cx, |s, cx| s.delete_entry(id, cx));
        }
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let saving = session.is_saving();
        let busy = session.is_busy();
        let writable = session.is_writable();
        let can_upgrade = session.can_upgrade();
        let upgrading = session.is_upgrading();
        let upgrade_argon2 = self.upgrade_argon2;
        let kdbx40_notice = writable && session.kdbx40_notice();
        let name = session.name.clone();
        let read_only = session.read_only_reason.clone();
        let editing = self.detail.read(cx).is_editing();
        let dirty = self.has_unsaved(cx);

        let theme = cx.theme();
        let (border, warning, background, foreground) =
            (theme.border, theme.warning, theme.background, theme.foreground);
        let me = cx.entity();
        // One primary button per screen: Done while the editor is open, otherwise Save once
        // there is something to save.
        // Vault-level commands live at the bottom of the sidebar, next to the vault's groups.
        let vault_menu = Button::new("vault-menu")
            .ghost()
            .icon(icon(Ph::SlidersHorizontal))
            .label("Vault")
            .tooltip("Vault settings, health, import and export")
            .dropdown_menu(move |menu, _, _| {
                let switcher = me.clone();
                let (key, upgrade) = (me.clone(), me.clone());
                let (settings, import, export) = (me.clone(), me.clone(), me.clone());
                let health = me.clone();
                let timers = me.clone();
                #[cfg(not(all(target_os = "macos", target_arch = "aarch64", debug_assertions)))]
                let menu = menu.item(PopupMenuItem::new("Local access unavailable in this build").disabled(true));
                #[cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]
                let menu = menu.item(
                    PopupMenuItem::new("Local access…")
                        .disabled(busy)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::LocalAccess), cx)),
                );
                let menu = menu
                    .item(
                        PopupMenuItem::new("Switch Vault…")
                            .disabled(busy)
                            .on_click(move |_, window, cx| switcher.update(cx, |s, cx| s.choose_vault(window, cx))),
                    )
                    .item(
                        PopupMenuItem::new("Vault settings…")
                            .disabled(!writable || busy)
                            .on_click(move |_, _, cx| settings.update(cx, Shell::vault_settings)),
                    )
                    .item(
                        PopupMenuItem::new("Preferences…")
                            .disabled(busy)
                            .on_click(move |_, _, cx| timers.update(cx, Shell::preferences)),
                    )
                    .item(
                        PopupMenuItem::new("Vault Health…")
                            .disabled(busy)
                            .on_click(move |_, _, cx| health.update(cx, Shell::vault_health)),
                    )
                    .item(
                        PopupMenuItem::new("Change master key…")
                            .disabled(!writable || busy)
                            .on_click(move |_, _, cx| key.update(cx, Shell::change_master_key)),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new("Import…")
                            .disabled(!writable || busy)
                            .on_click(move |_, _, cx| import.update(cx, Shell::import)),
                    )
                    .item(
                        PopupMenuItem::new("Export as CSV…")
                            .disabled(busy)
                            .on_click(move |_, _, cx| export.update(cx, Shell::export_csv)),
                    );
                if can_upgrade {
                    menu.item(
                        PopupMenuItem::new("Upgrade to KDBX 4")
                            .on_click(move |_, _, cx| upgrade.update(cx, Shell::upgrade_format)),
                    )
                } else {
                    menu
                }
            });

        let save = Button::new("save")
            .icon(icon(Ph::FloppyDisk))
            .label(if saving { "Saving…" } else { "Save" })
            .tooltip(crate::actions::tooltip::<Save>("Save"))
            .disabled(saving || !writable)
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let save = if dirty && !editing && !can_upgrade {
            save.primary()
        } else {
            save
        };
        let top = h_flex()
            .px_4()
            .h(px(52.))
            .flex_none()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(brand_tile(30.))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .when(dirty, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .text_xs()
                                .bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                                .child("Unsaved changes"),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div().debug_selector(|| "header-settings".into()).child(
                            Button::new("open-preferences")
                                .ghost()
                                .small()
                                .label("Preferences")
                                .on_click(cx.listener(|shell, _, _, cx| shell.preferences(cx))),
                        ),
                    )
                    .child(div().h(px(20.)).w_px().bg(border))
                    .child(
                        h_flex()
                            .debug_selector(|| "header-actions".into())
                            .gap_2()
                            .items_center()
                            .child(save)
                            .child(
                                Button::new("lock")
                                    .icon(icon(Ph::Lock))
                                    .label("Lock")
                                    .tooltip(crate::actions::tooltip::<Lock>("Lock"))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.lock(cx))),
                            ),
                    ),
            );

        let footer_notice = || {
            h_flex()
                .flex_none()
                .px_4()
                .py_2p5()
                .gap_3()
                .items_center()
                .border_t_1()
                .border_color(border)
                .bg(tint(warning, WARNING_TINT, background))
                .text_color(foreground)
                .child(div().flex_none().child(icon_sm(Ph::Warning, warning)))
        };

        let recovery_notice = session.recovery.as_ref().map(|recovery| {
            let active = session.current_path()
                .map_or_else(|| "the original vault".into(), |path| path.display().to_string());
            let (message, credentials) = match recovery {
                Recovery::Needed => {
                    let credentials = if session.has_pending_key_change() {
                        "The copy will use the pending master credentials."
                    } else {
                        "The copy will use this session’s master credentials."
                    };
                    (format!("{active} changed on disk. Save your edits to a separate encrypted KDBX file."), credentials)
                }
                Recovery::Copied { path, new_credentials, revision } => {
                    let mut message = format!("Saved {}. You are still editing {active}.", path.display());
                    if session.revision != *revision || self.detail.read(cx).has_unsaved(cx) {
                        message.push_str(" Newer edits still need saving.");
                    }
                    let credentials = if *new_credentials {
                        "Open the copy with the new credentials selected before the copy. The original file was left untouched."
                    } else {
                        "Open the copy with the master credentials used at the time of the copy."
                    };
                    (message, credentials)
                }
            };
            let keep = Button::new("keep-editing")
                .label("Keep editing")
                .disabled(busy || self.choosing_recovery_path)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.update(cx, |s, cx| {
                        s.recovery = None;
                        cx.notify();
                    });
                }));
            let action = if self.may_reopen_original(cx) {
                div().debug_selector(|| "recovery-reopen".into()).child(
                    Button::new("reopen-original")
                        .label("Reopen original")
                        .on_click(cx.listener(|this, _, _, cx| this.reopen_original(cx))),
                )
            } else {
                div().debug_selector(|| "recovery-save-copy".into()).child(
                    Button::new("save-copy")
                        .label("Save edits as a copy…")
                        .disabled(busy || self.choosing_recovery_path)
                        .on_click(cx.listener(|this, _, window, cx| this.choose_recovery_copy(window, cx))),
                )
            };
            footer_notice()
                .debug_selector(|| "save-conflict".into())
                .child(v_flex().flex_1().min_w_0()
                    .child(div().text_sm().child(message))
                    .child(div().text_xs().child(credentials)))
                .child(div().debug_selector(|| "recovery-keep-editing".into()).child(keep))
                .child(action)
        });
        let upgrade_notice = (can_upgrade || upgrading).then(|| {
            footer_notice()
                .debug_selector(|| "vault-upgrade-notice".into())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("This vault uses the older KDBX 3 format, so it is open read-only."),
                        )
                        .child(div().text_xs().child(
                            "Upgrading to KDBX 4 lets you edit it. Other apps need KDBX 4 support to open it \
                             afterwards, and nothing on disk changes until you save.",
                        ))
                        .child(
                            Checkbox::new("upgrade-argon2")
                                .label("Also switch to Argon2 key derivation (recommended)")
                                .checked(upgrade_argon2)
                                .disabled(busy)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.set_upgrade_argon2(*checked, cx);
                                })),
                        ),
                )
                .child(
                    Button::new("upgrade")
                        .primary()
                        .icon(icon(Ph::ArrowsClockwise))
                        .label(if upgrading { "Upgrading…" } else { "Upgrade to KDBX 4" })
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.upgrade_format(cx))),
                )
        });

        let read_only_notice = read_only.filter(|_| !can_upgrade && !upgrading).map(|reason| {
            footer_notice()
                .debug_selector(|| "vault-read-only-notice".into())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Vault is read-only"),
                        )
                        .child(div().text_xs().child(
                            "OxideVault couldn’t verify that saving would preserve all vault data. You can still view \
                             your entries. To edit them, use the app that last saved this vault, then reopen it here.",
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .debug_selector(|| "vault-read-only-details".into())
                        .child(Button::new("read-only-details").small().label("Details").on_click(
                            move |_, window, cx| {
                                let reason = reason.clone();
                                window.open_dialog(cx, move |dialog, _, _| {
                                    // The reason can name a group. Without a transition the dialog is gone
                                    // at once when the vault locks or is covered, instead of fading out.
                                    dialog
                                        .entrance(DialogEntrance::None)
                                        .title("Why this vault is read-only")
                                        .child(
                                            div()
                                                .debug_selector(|| "vault-read-only-diagnostic".into())
                                                .child(reason.clone()),
                                        )
                                });
                            },
                        )),
                )
        });

        let notice = kdbx40_notice.then(|| {
            footer_notice()
                .child(div().flex_1().min_w_0().text_sm().child(
                    "This vault is in KDBX 4.0 format. Saving will write KDBX 4.1, which current \
                     KeePass-compatible apps read.",
                ))
                .child(
                    Button::new("dismiss-kdbx40")
                        .label("Got it")
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_kdbx40_notice(cx))),
                )
        });

        v_flex()
            .debug_selector(|| "vault-shell".into())
            .size_full()
            .relative()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &OpenVault, window, cx| this.choose_vault(window, cx)))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &Lock, _, cx| this.lock(cx)))
            .on_action(cx.listener(|this, _: &ChangeMasterKey, _, cx| this.change_master_key(cx)))
            .on_action(cx.listener(|this, _: &UpgradeFormat, _, cx| this.upgrade_format(cx)))
            .on_action(cx.listener(|this, _: &ImportVault, _, cx| this.import(cx)))
            .on_action(cx.listener(|this, _: &ExportCsv, _, cx| this.export_csv(cx)))
            .on_action(cx.listener(|this, _: &VaultSettings, _, cx| this.vault_settings(cx)))
            .on_action(cx.listener(|this, _: &Preferences, _, cx| this.preferences(cx)))
            .on_action(cx.listener(|this, _: &VaultHealth, _, cx| this.vault_health(cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.list.update(cx, |list, cx| list.focus_search(window, cx));
            }))
            // Entry shortcuts work wherever focus is (usually the search field).
            .on_action(cx.listener(|this, _: &NewEntry, _, cx| this.new_entry(cx)))
            .on_action(cx.listener(|this, _: &DeleteEntry, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &MoveToGroup, _, cx| this.move_selected(cx)))
            .on_action(cx.listener(|this, _: &OpenUrl, _, cx| {
                this.detail.update(cx, super::entry_detail::EntryDetailView::open_url);
            }))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                this.palette.update(cx, |palette, cx| palette.toggle(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenGenerator, window, cx| {
                this.generator.update(cx, |generator, cx| generator.toggle(window, cx));
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| {
                this.detail
                    .update(cx, super::entry_detail::EntryDetailView::toggle_edit);
            }))
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.detail.update(cx, |d, cx| d.copy(false, cx))))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.detail.update(cx, |d, cx| d.copy(true, cx))))
            .on_action(cx.listener(|this, _: &CopyTotp, _, cx| {
                this.detail.update(cx, super::entry_detail::EntryDetailView::copy_totp);
            }))
            .child(top)
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("panes")
                        .with_state(&self.panes)
                        .child(
                            resizable_panel()
                                .size(px(self.first_widths.0))
                                .size_range(px(*SIDEBAR_WIDTHS.start() as f32)..px(*SIDEBAR_WIDTHS.end() as f32))
                                .fixed()
                                .child(
                                    div()
                                        .debug_selector(|| "pane-sidebar".into())
                                        .size_full()
                                        .border_r_1()
                                        .border_color(cx.theme().border)
                                        .bg(cx.theme().sidebar)
                                        .flex()
                                        .flex_col()
                                        .child(div().flex_1().min_h_0().child(self.sidebar.clone()))
                                        .child(
                                            h_flex()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_1p5()
                                                .border_t_1()
                                                .border_color(cx.theme().border)
                                                .child(vault_menu),
                                        ),
                                ),
                        )
                        .child(
                            resizable_panel()
                                .size(px(self.first_widths.1))
                                .size_range(px(*LIST_WIDTHS.start() as f32)..px(*LIST_WIDTHS.end() as f32))
                                .fixed()
                                .child(
                                    div()
                                        .debug_selector(|| "pane-list".into())
                                        .size_full()
                                        .border_r_1()
                                        .border_color(cx.theme().border)
                                        .child(self.list.clone()),
                                ),
                        )
                        .child(
                            // The detail keeps room for its fields and the approval-free copy buttons.
                            resizable_panel().size_range(px(DETAIL_MIN_WIDTH)..px(f32::MAX)).child(
                                div()
                                    .debug_selector(|| "pane-detail".into())
                                    .size_full()
                                    .min_w_0()
                                    .child(self.detail.clone()),
                            ),
                        ),
                ),
            )
            .children(recovery_notice)
            .children(upgrade_notice)
            .children(read_only_notice)
            .children(notice)
            .child(self.palette.clone())
            .child(self.generator.clone())
            .child(self.dialogs.clone())
    }
}
