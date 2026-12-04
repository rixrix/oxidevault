//! Right pane: the selected entry.
//!
//! Phase 0 port of the Sprint 1 inline form (standard fields, copy, reveal). The read-only
//! detail layout arrives with task 4.3 and the full editor with task 5.1.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-6] [FR-7] [FR-9] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::button::Button;
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme as _, h_flex, v_flex};
use oxidevault_core::{Command, EntryDetail, EntryEdit, EntryId, SecretString};

use crate::actions::{CopyPassword, CopyUsername};
use crate::session::Session;

struct Form {
    id: EntryId,
    /// Session revision this form was built from.
    revision: u64,
    title: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    url: Entity<InputState>,
    notes: Entity<TextareaState>,
    password_visible: bool,
}

impl Form {
    /// The entry's data with the form's standard fields applied.
    fn edit(&self, detail: &EntryDetail, cx: &App) -> EntryEdit {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        EntryEdit {
            title: text(&self.title),
            username: text(&self.username),
            password: SecretString::new(text(&self.password)),
            url: text(&self.url),
            notes: self.notes.read(cx).value().to_string(),
            ..EntryEdit::from(detail)
        }
    }

    fn differs(&self, detail: &EntryDetail, cx: &App) -> bool {
        let edit = self.edit(detail, cx);
        edit.title != detail.summary.title
            || edit.username != detail.summary.username
            || edit.password != detail.password
            || edit.url != detail.summary.url
            || edit.notes != detail.notes
    }
}

pub struct EntryDetailView {
    session: Entity<Session>,
    form: Option<Form>,
    /// The entry the form was built for, kept so edits survive a selection change.
    form_detail: Option<EntryDetail>,
}

impl EntryDetailView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&session, window, |this, _, window, cx| this.sync(window, cx)).detach();
        let mut this = Self { session, form: None, form_detail: None };
        this.sync(window, cx);
        this
    }

    /// Rebuild the form when the selection or the vault data changed.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (selected, revision) = {
            let s = self.session.read(cx);
            (s.selected, s.revision)
        };
        let current = self.form.as_ref().map(|f| (f.id, f.revision));
        if current == selected.map(|id| (id, revision)) {
            cx.notify();
            return;
        }
        // Selection moved away: keep the edits (unsaved, in memory) instead of dropping them.
        if self.form.as_ref().is_some_and(|f| Some(f.id) != selected)
            && let Err(message) = self.commit(cx) {
                self.session.update(cx, |s, cx| s.set_status(message, cx));
            }
        let revision = self.session.read(cx).revision;
        let detail = self.session.read(cx).detail.clone();
        self.form = detail.as_ref().map(|d| {
            let field = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
                let value = value.to_string();
                cx.new(|cx| InputState::new(window, cx).default_value(value))
            };
            let password = d.password.to_string();
            let notes = d.notes.clone();
            Form {
                id: d.summary.id,
                revision,
                title: field(&d.summary.title, window, cx),
                username: field(&d.summary.username, window, cx),
                url: field(&d.summary.url, window, cx),
                password: cx.new(|cx| InputState::new(window, cx).masked(true).default_value(password)),
                notes: cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12).default_value(notes)),
                password_visible: false,
            }
        });
        self.form_detail = detail;
        cx.notify();
    }

    /// True if the form has edits not yet pushed into the session.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        match (&self.form, &self.form_detail) {
            (Some(form), Some(detail)) => form.differs(detail, cx),
            _ => false,
        }
    }

    /// Push the form's edits into the session (in memory; saving is separate).
    pub fn commit(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let (Some(form), Some(detail)) = (&self.form, &self.form_detail) else { return Ok(()) };
        if !form.differs(detail, cx) {
            return Ok(());
        }
        let command = Command::UpdateEntry { id: form.id, edit: form.edit(detail, cx) };
        self.session.update(cx, |s, cx| s.execute(command, cx)).map(|_| ()).map_err(|e| e.to_string())
    }

    fn copy(&mut self, password: bool, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let (input, label) = if password { (&form.password, "Password") } else { (&form.username, "Username") };
        let value = input.read(cx).value().to_string();
        self.session.update(cx, |s, cx| s.copy_secret(value, label, cx));
    }
}

impl Render for EntryDetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(form), Some(d)) = (&self.form, &self.form_detail) else {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child("Select an entry")
                .into_any_element();
        };
        let label = |text: &'static str| div().text_sm().text_color(cx.theme().muted_foreground).child(text);
        let badges = [
            d.has_totp.then_some("TOTP (codes arrive later this sprint)"),
            d.has_passkey.then_some("Passkey (sign-in arrives in a later sprint)"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let group = d.summary.group_path.join(" / ");
        let custom = d
            .custom_fields
            .iter()
            .map(|f| if f.protected { format!("{} (protected)", f.name) } else { f.name.clone() })
            .collect::<Vec<_>>()
            .join(", ");
        let attachments = d.attachments.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
        let tags = d.summary.tags.join(" · ");

        v_flex()
            .id("entry-detail")
            .size_full()
            .p_4()
            .gap_2()
            .overflow_y_scroll()
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.copy(false, cx)))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.copy(true, cx)))
            .when(!group.is_empty(), |el| el.child(label("Group")).child(div().child(group)))
            .child(label("Title"))
            .child(Input::new(&form.title))
            .child(label("Username"))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&form.username))).child(
                    Button::new("copy-user").label("Copy").on_click(cx.listener(|this, _, _, cx| this.copy(false, cx))),
                ),
            )
            .child(label("Password"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&form.password)))
                    .child(
                        Button::new("reveal")
                            .label(if form.password_visible { "Hide" } else { "Show" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(form) = &mut this.form {
                                    form.password_visible = !form.password_visible;
                                    let masked = !form.password_visible;
                                    form.password.update(cx, |input, cx| input.set_masked(masked, window, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("copy-pass")
                            .label("Copy")
                            .on_click(cx.listener(|this, _, _, cx| this.copy(true, cx))),
                    ),
            )
            .child(label("URL"))
            .child(Input::new(&form.url))
            .child(label("Notes"))
            .child(Textarea::new(&form.notes))
            .when(!tags.is_empty(), |el| el.child(label("Tags")).child(div().text_sm().child(tags)))
            .when(!custom.is_empty(), |el| {
                el.child(label("Other fields (kept as-is)")).child(div().text_sm().child(custom))
            })
            .when(!attachments.is_empty(), |el| {
                el.child(label("Attachments (kept as-is)")).child(div().text_sm().child(attachments))
            })
            .when(!badges.is_empty(), |el| {
                el.child(div().text_sm().text_color(cx.theme().muted_foreground).child(badges))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} earlier versions in history", d.history_len)),
            )
            .into_any_element()
    }
}
