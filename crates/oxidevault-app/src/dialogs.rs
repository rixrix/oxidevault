//! Dialogs: the few modal prompts the design allows (confirm permanent delete / empty bin /
//! delete group, unsaved changes on Lock or when switching entries), the change-master-key form, plus small input and picker dialogs for group
//! names, "move to group" and the entry history viewer.
//!
//! Panes open a dialog by setting `Session::prompt` (plain data, see [`Prompt`]); the single
//! [`Dialogs`] view owned by the shell renders it as an overlay and carries out the answer.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-4] [FR-5] [FR-8] [FR-12] [DES-UI] [DES-ERR]
//! @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-3] [FR-5] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Command, EntryDetail, EntryId, GroupId, GroupNode, HistoryItem, Outcome, SearchScope};

use crate::entry_detail::format_date;
use crate::icons::{Ph, icon};
use crate::key_form::{KeyForm, KeyFormEvent};
use crate::session::Session;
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
    /// Permanent delete of an entry (it is in the recycle bin).
    ConfirmDeleteEntry(EntryId),
    ConfirmDeleteGroup(GroupId),
    ConfirmEmptyBin,
    History(EntryId),
    /// Lock was requested with unsaved changes.
    UnsavedOnLock,
    /// Another entry was picked while the editor holds changes.
    UnsavedOnSwitch {
        to: EntryId,
    },
    /// The change-master-key form.
    ChangeKey,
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
    Switch { choice: SwitchChoice, to: EntryId },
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
    /// The prompt the current widgets were built for.
    shown: Option<Prompt>,
    error: Option<String>,
    history: Option<HistoryState>,
    /// The new-key form while the change-master-key dialog is open.
    key_form: Option<Entity<KeyForm>>,
    _key_form_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogEvent> for Dialogs {}

impl Focusable for Dialogs {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dialogs {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            shown: None,
            error: None,
            history: None,
            key_form: None,
            _key_form_subscription: None,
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
        self.error = None;
        self.history = None;
        // Leaving the key dialog drops the form, and with it the typed passwords.
        self.key_form = None;
        self._key_form_subscription = None;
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
                let form = cx.new(|cx| KeyForm::new(window, cx));
                self._key_form_subscription =
                    Some(cx.subscribe_in(&form, window, |this, _, _: &KeyFormEvent, window, cx| {
                        this.accept(window, cx);
                    }));
                form.update(cx, |form, cx| form.focus(window, cx));
                self.key_form = Some(form);
            }
            Some(_) => window.focus(&self.focus, cx),
            None => {}
        }
        cx.notify();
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

    fn restore_version(&mut self, id: EntryId, index: usize, cx: &mut Context<Self>) {
        match self
            .session
            .update(cx, |s, cx| s.execute(Command::RestoreHistory { id, index }, cx))
        {
            Ok(_) => {
                self.session.update(cx, |s, cx| {
                    s.prompt = None;
                    s.set_status("Restored the earlier version.", cx);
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
                        s.set_status("Group created.", cx);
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
                        s.set_status("Group renamed.", cx);
                    }),
                    Err(err) => {
                        self.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            }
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
            Prompt::MoveGroup { .. }
            | Prompt::MoveEntry { .. }
            | Prompt::History(_)
            | Prompt::UnsavedOnLock
            | Prompt::UnsavedOnSwitch { .. } => {}
        }
    }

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

    fn lock_choice(&mut self, choice: LockChoice, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_prompt(None, cx));
        cx.emit(DialogEvent::Lock(choice));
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
        Prompt::ConfirmDeleteEntry(_) => "Delete permanently?",
        Prompt::ConfirmDeleteGroup(_) => "Delete group?",
        Prompt::ConfirmEmptyBin => "Empty the recycle bin?",
        Prompt::History(_) => "Earlier versions",
        Prompt::UnsavedOnLock => "Unsaved changes",
        Prompt::UnsavedOnSwitch { .. } => "Unsaved changes in the editor",
        Prompt::ChangeKey => "Change master key",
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
            Prompt::UnsavedOnLock => {
                body = body.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Lock now and keep your changes, or throw them away?"),
                );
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
                            .label("Discard and lock")
                            .on_click(cx.listener(|this, _, _, cx| this.lock_choice(LockChoice::DiscardAndLock, cx))),
                    )
                    .child(
                        Button::new("save-lock")
                            .primary()
                            .icon(icon(Ph::FloppyDisk))
                            .label("Save and lock")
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
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .icon(icon(Ph::Key))
                            .label("Change master key")
                            .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx))),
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
            .track_focus(&self.focus)
            .w(px(if matches!(prompt, Prompt::ChangeKey) {
                520.
            } else {
                440.
            }))
            .max_h_full()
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
                    "enter" => {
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
                        .gap_2()
                        .items_start()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(icon_sm(Ph::Warning, cx.theme().danger))
                        .child(div().flex_1().min_w_0().child(error)),
                )
            })
            .child(buttons);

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
        Prompt::MoveGroup { .. } | Prompt::MoveEntry { .. } => Ph::Folder,
        Prompt::ConfirmDeleteEntry(_) | Prompt::ConfirmDeleteGroup(_) => Ph::Trash,
        Prompt::ConfirmEmptyBin => Ph::Recycle,
        Prompt::History(_) => Ph::ClockCounterClockwise,
        Prompt::UnsavedOnLock => Ph::Lock,
        Prompt::ChangeKey => Ph::Key,
    }
}

/// Convenience for panes: the scope a "New group" should use as parent.
pub fn new_group_parent(session: &Session) -> Option<GroupId> {
    match &session.scope {
        SearchScope::Group(id) => Some(*id),
        _ => session.tree.as_ref().map(|t| t.id),
    }
}
