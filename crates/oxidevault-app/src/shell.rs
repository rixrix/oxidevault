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
    Styled as _, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};

use crate::actions::{CopyPassword, CopyTotp, CopyUsername, EditEntry, Find, Lock, Save};
use crate::entry_detail::EntryDetailView;
use crate::entry_list::EntryList;
use crate::session::Session;
use crate::sidebar::Sidebar;

pub struct Shell {
    session: Entity<Session>,
    sidebar: Entity<Sidebar>,
    list: Entity<EntryList>,
    detail: Entity<EntryDetailView>,
    /// Set after the first Lock with unsaved changes; a second Lock discards them.
    confirm_discard: bool,
}

impl Shell {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(session.clone(), window, cx));
        let list = cx.new(|cx| EntryList::new(session.clone(), window, cx));
        let detail = cx.new(|cx| EntryDetailView::new(session.clone(), window, cx));
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        list.update(cx, |list, cx| list.focus_search(window, cx));
        Self { session, sidebar, list, detail, confirm_discard: false }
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
        self.confirm_discard = false;
        self.session.update(cx, |s, cx| s.save(cx));
    }

    pub fn lock(&mut self, cx: &mut Context<Self>) {
        if self.has_unsaved(cx) && !self.confirm_discard {
            self.confirm_discard = true;
            self.session.update(cx, |s, cx| s.set_status("Unsaved changes. Lock again to discard them.", cx));
            return;
        }
        self.session.update(cx, |s, cx| s.lock(cx));
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let saving = session.is_saving();
        let writable = session.is_writable();
        let name = session.name.clone();
        let read_only = session.read_only_reason.clone();
        let dirty = self.has_unsaved(cx);

        let top = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().text_lg().child(name))
            .when_some(read_only, |el, reason| el.child(div().text_sm().text_color(cx.theme().warning).child(reason)))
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
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &Lock, _, cx| this.lock(cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.list.update(cx, |list, cx| list.focus_search(window, cx));
            }))
            // Entry shortcuts work wherever focus is (usually the search field).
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
    }
}
