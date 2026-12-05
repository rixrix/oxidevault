//! The unlocked window: top bar and three panes.
//!
//! Pane contract (each pane is its own view over the shared [`Session`]):
//! - `Sidebar::new(session, window, cx)`
//! - `EntryList::new(session, window, cx)`, `EntryList::focus_search(window, cx)`
//! - `EntryDetailView::new(session, window, cx)`, `commit(cx)` to push pending edits into the
//!   session, `has_unsaved(cx)` to report edits not yet pushed.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-11] [FR-12] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};

use crate::actions::{CopyPassword, CopyTotp, CopyUsername, DeleteEntry, EditEntry, Find, Lock, NewEntry, Save};
use crate::dialogs::{DialogEvent, Dialogs, LockChoice, Prompt};
use crate::entry_detail::EntryDetailView;
use crate::entry_list::EntryList;
use crate::session::Session;
use crate::sidebar::Sidebar;

pub struct Shell {
    session: Entity<Session>,
    sidebar: Entity<Sidebar>,
    list: Entity<EntryList>,
    detail: Entity<EntryDetailView>,
    dialogs: Entity<Dialogs>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(session.clone(), window, cx));
        let list = cx.new(|cx| EntryList::new(session.clone(), window, cx));
        let detail = cx.new(|cx| EntryDetailView::new(session.clone(), window, cx));
        let dialogs = cx.new(|cx| Dialogs::new(session.clone(), window, cx));
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe(&dialogs, |this, _, event: &DialogEvent, cx| match event {
                DialogEvent::Lock(choice) => this.answer_lock_prompt(*choice, cx),
            }),
        ];
        list.update(cx, |list, cx| list.focus_search(window, cx));
        Self { session, sidebar, list, detail, dialogs, _subscriptions: subscriptions }
    }

    /// True if the vault or any pane has changes that aren't saved to disk.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.session.read(cx).is_dirty() || self.detail.read(cx).has_unsaved(cx)
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if let Err(message) = self.detail.update(cx, |detail, cx| detail.commit(cx)) {
            self.session.update(cx, |s, cx| s.set_status(message, cx));
            return;
        }
        self.session.update(cx, |s, cx| s.save(cx));
    }

    /// Lock, unless there are unsaved changes: then ask (Save and lock / Discard and lock /
    /// Cancel). Nothing is locked until the prompt is answered.
    pub fn lock(&mut self, cx: &mut Context<Self>) {
        if self.session.read(cx).prompt == Some(Prompt::UnsavedOnLock) {
            return;
        }
        if self.has_unsaved(cx) {
            self.session.update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnLock), cx));
            return;
        }
        self.session.update(cx, |s, cx| s.lock(cx));
    }

    /// The answer to the unsaved-changes prompt (also what its buttons do).
    pub fn answer_lock_prompt(&mut self, choice: LockChoice, cx: &mut Context<Self>) {
        match choice {
            LockChoice::Cancel => {}
            LockChoice::DiscardAndLock => self.session.update(cx, |s, cx| s.lock(cx)),
            LockChoice::SaveAndLock => {
                if let Err(message) = self.detail.update(cx, |detail, cx| detail.commit(cx)) {
                    self.session.update(cx, |s, cx| s.set_status(message, cx));
                    return;
                }
                self.session.update(cx, |s, cx| s.save_and_lock(cx));
            }
        }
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
        self.detail.update(cx, |d, cx| d.begin_new(cx));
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
        let writable = session.is_writable();
        let name = session.name.clone();
        let read_only = session.read_only_reason.clone();
        let auto_save = session.auto_save;
        let dirty = self.has_unsaved(cx);

        let top = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().text_lg().child(name))
            .when_some(read_only, |el, reason| el.child(div().text_sm().text_color(cx.theme().warning).child(reason)))
            .child({
                let session = self.session.clone();
                Switch::new("auto-save")
                    .checked(auto_save)
                    .label("Auto-save")
                    .on_click(move |on, _, cx| {
                        let on = *on;
                        session.update(cx, |s, cx| s.set_auto_save(on, cx));
                    })
            })
            .child(
                Button::new("save")
                    .primary()
                    .label(if saving { "Saving…" } else if dirty { "Save •" } else { "Save" })
                    .disabled(saving || !writable)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(
                Button::new("lock")
                    .label("Lock")
                    .disabled(saving)
                    .on_click(cx.listener(|this, _, _, cx| this.lock(cx))),
            );

        v_flex()
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &Lock, _, cx| this.lock(cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.list.update(cx, |list, cx| list.focus_search(window, cx));
            }))
            // Entry shortcuts work wherever focus is (usually the search field).
            .on_action(cx.listener(|this, _: &NewEntry, _, cx| this.new_entry(cx)))
            .on_action(cx.listener(|this, _: &DeleteEntry, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| this.detail.update(cx, |d, cx| d.toggle_edit(cx))))
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.detail.update(cx, |d, cx| d.copy(false, cx))))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.detail.update(cx, |d, cx| d.copy(true, cx))))
            .on_action(cx.listener(|this, _: &CopyTotp, _, cx| this.detail.update(cx, |d, cx| d.copy_totp(cx))))
            .child(top)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(220.))
                            .h_full()
                            .border_r_1()
                            .border_color(cx.theme().border)
                            .child(self.sidebar.clone()),
                    )
                    .child(
                        div()
                            .w(px(320.))
                            .h_full()
                            .border_r_1()
                            .border_color(cx.theme().border)
                            .child(self.list.clone()),
                    )
                    .child(div().flex_1().h_full().min_w_0().child(self.detail.clone())),
            )
            .child(self.dialogs.clone())
    }
}
