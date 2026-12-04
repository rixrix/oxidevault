//! Right pane: the selected entry.
//!
//! Read-only detail view (task 4.3). "Edit" toggles the Sprint 1 inline form, which stays until
//! the full editor arrives with task 5.1.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-6] [FR-7] [FR-9] [DES-UI]

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    ElementId, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tag::Tag;
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Command, EntryDetail, EntryEdit, EntryId, Outcome, SecretString, TotpCode};

use crate::actions::{CopyPassword, CopyTotp, CopyUsername, EditEntry};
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
    /// Showing the inline edit form instead of the read-only view.
    editing: bool,
    /// Protected values currently shown in clear ("password" or a custom field name).
    revealed: HashSet<String>,
    totp: Option<TotpCode>,
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "2 Dec 2026" (UTC) from Unix seconds.
fn format_date(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day} {} {year}", NAMES[(month - 1) as usize])
}

fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

/// "492 133" style grouping for readability.
fn spaced(code: &str) -> String {
    if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.to_string() }
}

impl EntryDetailView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&session, window, |this, _, window, cx| this.sync(window, cx)).detach();
        let mut this = Self {
            session,
            form: None,
            form_detail: None,
            editing: false,
            revealed: HashSet::new(),
            totp: None,
        };
        this.sync(window, cx);
        // Refresh the TOTP code every second while an entry with TOTP is shown.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.refresh_totp(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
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
        if current.map(|c| c.0) != selected {
            self.editing = false;
            self.revealed.clear();
            self.totp = None;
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
        self.refresh_totp(cx);
        cx.notify();
    }

    /// Ask the core for the current code. Failures (command not available, bad secret) just
    /// leave the "TOTP configured" fallback; they never reach the status line.
    fn refresh_totp(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.form_detail.as_ref().filter(|d| d.has_totp && d.totp.is_some()) else {
            if self.totp.take().is_some() {
                cx.notify();
            }
            return;
        };
        let command = Command::Totp { id: d.summary.id, at_unix: now_unix() };
        let code = match self.session.update(cx, |s, cx| s.execute(command, cx)) {
            Ok(Outcome::Totp(code)) => Some(code),
            _ => None,
        };
        if code != self.totp {
            self.totp = code;
            cx.notify();
        }
    }

    /// True while the inline edit form is shown.
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// Switch to the edit form (the same as pressing "Edit").
    pub fn begin_edit(&mut self, cx: &mut Context<Self>) {
        if !self.editing {
            self.toggle_edit(cx);
        }
    }

    /// Replace the title in the edit form, as typing would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_title_draft(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.form {
            let title = title.to_string();
            form.title.update(cx, |input, cx| input.set_value(title, window, cx));
        }
    }

    pub fn toggle_edit(&mut self, cx: &mut Context<Self>) {
        if self.form.is_none() {
            return;
        }
        if self.editing {
            if let Err(message) = self.commit(cx) {
                self.session.update(cx, |s, cx| s.set_status(message, cx));
                return;
            }
            // The commit bumped the revision and `sync` rebuilt the form; leave edit mode.
            self.revealed.clear();
        }
        self.editing = !self.editing;
        cx.notify();
    }

    fn copy_value(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.copy_secret(value, label, cx));
    }

    pub fn copy_totp(&mut self, cx: &mut Context<Self>) {
        if let Some(code) = self.totp.as_ref().map(|t| t.code.clone()) {
            self.copy_value(code, "TOTP code", cx);
        }
    }

    fn toggle_reveal(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.revealed.remove(&key) {
            self.revealed.insert(key);
        }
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

    /// Copy the username (`false`) or password (`true`) of the shown entry.
    pub fn copy(&mut self, password: bool, cx: &mut Context<Self>) {
        if !self.editing {
            let Some(d) = &self.form_detail else { return };
            let (value, label) =
                if password { (d.password.to_string(), "Password") } else { (d.summary.username.clone(), "Username") };
            self.copy_value(value, label, cx);
            return;
        }
        let Some(form) = &self.form else { return };
        let (input, label) = if password { (&form.password, "Password") } else { (&form.username, "Username") };
        let value = input.read(cx).value().to_string();
        self.session.update(cx, |s, cx| s.copy_secret(value, label, cx));
    }
}

impl EntryDetailView {
    fn render_form(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (Some(form), Some(d)) = (&self.form, &self.form_detail) else { return div().into_any_element() };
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
            .child(
                h_flex().justify_end().child(
                    Button::new("done").primary().label("Done").on_click(cx.listener(|this, _, _, cx| this.toggle_edit(cx))),
                ),
            )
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

impl EntryDetailView {
    /// One labelled row: label column, value, then trailing buttons.
    fn field_row(
        &self,
        label: &'static str,
        value: gpui::AnyElement,
        buttons: Vec<gpui::AnyElement>,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        h_flex()
            .gap_3()
            .items_start()
            .min_h(gpui::px(28.))
            .child(div().w(gpui::px(96.)).flex_none().pt_1().text_sm().text_color(cx.theme().muted_foreground).child(label))
            .child(div().flex_1().min_w_0().pt_1().text_sm().child(value))
            .child(h_flex().gap_1().flex_none().children(buttons))
            .into_any_element()
    }

    fn render_read(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(d) = self.form_detail.clone() else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let mini = |id: ElementId, text: &'static str| Button::new(id).ghost().small().label(text);

        let title = if d.summary.title.is_empty() { "(untitled)".to_string() } else { d.summary.title.clone() };
        let group = d.summary.group_path.join(" / ");
        let mut rows: Vec<gpui::AnyElement> = Vec::new();

        // Username
        let username = d.summary.username.clone();
        rows.push(self.field_row(
            "Username",
            div().child(username.clone()).into_any_element(),
            vec![
                mini("copy-user".into(), "Copy")
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_value(username.clone(), "Username", cx)))
                    .into_any_element(),
            ],
            cx,
        ));

        // Password
        let shown = self.revealed.contains("password");
        let password = d.password.to_string();
        rows.push(self.field_row(
            "Password",
            div().child(if shown { password.clone() } else { "••••••••••".to_string() }).into_any_element(),
            vec![
                mini("reveal-pass".into(), if shown { "Hide" } else { "Show" })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_reveal("password".into(), cx)))
                    .into_any_element(),
                mini("copy-pass".into(), "Copy")
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_value(password.clone(), "Password", cx)))
                    .into_any_element(),
            ],
            cx,
        ));

        // URL
        if !d.summary.url.is_empty() {
            let url = d.summary.url.clone();
            rows.push(self.field_row(
                "URL",
                div().child(url.clone()).into_any_element(),
                vec![
                    mini("copy-url".into(), "Copy")
                        .on_click(cx.listener(move |this, _, _, cx| this.copy_value(url.clone(), "URL", cx)))
                        .into_any_element(),
                ],
                cx,
            ));
        }

        // TOTP
        if d.has_totp {
            match &self.totp {
                Some(t) => rows.push(self.field_row(
                    "TOTP",
                    h_flex()
                        .gap_2()
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(spaced(&t.code)))
                        .child(div().text_xs().text_color(muted).child(format!("{}s", t.seconds_left)))
                        .into_any_element(),
                    vec![
                        mini("copy-totp".into(), "Copy")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_totp(cx)))
                            .into_any_element(),
                    ],
                    cx,
                )),
                None => rows.push(self.field_row(
                    "TOTP",
                    div().text_color(muted).child("TOTP configured").into_any_element(),
                    vec![],
                    cx,
                )),
            }
        }

        // Notes
        let notes = (!d.notes.is_empty()).then(|| {
            v_flex()
                .gap_1()
                .child(div().text_sm().text_color(muted).child("Notes"))
                .child(div().text_sm().child(d.notes.clone()))
                .into_any_element()
        });

        // Custom fields
        let mut custom: Vec<gpui::AnyElement> = Vec::new();
        for (i, f) in d.custom_fields.iter().enumerate() {
            let key = format!("field:{}", f.name);
            let visible = !f.protected || self.revealed.contains(&key);
            let value = f.value.to_string();
            let mut buttons = Vec::new();
            if f.protected {
                let key = key.clone();
                buttons.push(
                    mini(ElementId::NamedInteger("reveal-field".into(), i as u64), if visible { "Hide" } else { "Show" })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_reveal(key.clone(), cx)))
                        .into_any_element(),
                );
            }
            let (copy_value, copy_label) = (value.clone(), f.name.clone());
            buttons.push(
                mini(ElementId::NamedInteger("copy-field".into(), i as u64), "Copy")
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_value(copy_value.clone(), &copy_label, cx)))
                    .into_any_element(),
            );
            let shown = if visible { value } else { "••••••••".to_string() };
            custom.push(
                h_flex()
                    .gap_3()
                    .child(div().w(gpui::px(96.)).flex_none().text_sm().text_color(muted).child(f.name.clone()))
                    .child(div().flex_1().min_w_0().text_sm().child(shown))
                    .child(h_flex().gap_1().flex_none().children(buttons))
                    .into_any_element(),
            );
        }

        let footer = {
            let mut parts = Vec::new();
            if let Some(ts) = d.modified {
                parts.push(format!("Modified {}", format_date(ts)));
            }
            parts.push(match d.history_len {
                1 => "1 earlier version".to_string(),
                n => format!("{n} earlier versions"),
            });
            parts.join(" · ")
        };

        v_flex()
            .id("entry-detail-read")
            .size_full()
            .p_4()
            .gap_3()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_xl().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                            .when(!group.is_empty(), |el| el.child(div().text_sm().text_color(muted).child(group))),
                    )
                    .child(
                        Button::new("edit")
                            .label("Edit")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_edit(cx))),
                    ),
            )
            .child(v_flex().gap_1().children(rows))
            .children(notes)
            .when(!custom.is_empty(), |el| {
                el.child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().text_color(muted).child("Custom fields"))
                        .children(custom),
                )
            })
            .when(!d.attachments.is_empty(), |el| {
                el.child(
                    v_flex().gap_1().child(div().text_sm().text_color(muted).child("Attachments")).children(
                        d.attachments.iter().map(|a| {
                            div().text_sm().child(format!("{}  ({})", a.name, format_size(a.size)))
                        }),
                    ),
                )
            })
            .when(!d.summary.tags.is_empty(), |el| {
                el.child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .children(d.summary.tags.iter().map(|t| Tag::secondary().child(t.clone()))),
                )
            })
            .when_some(d.expires, |el, ts| {
                el.child(div().text_sm().child(format!("Expires {}", format_date(ts))))
            })
            .when(d.has_passkey, |el| el.child(div().text_sm().text_color(muted).child("Passkey stored")))
            .child(div().text_xs().text_color(muted).child(footer))
            .into_any_element()
    }
}

impl Render for EntryDetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.form.is_none() || self.form_detail.is_none() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child("Select an entry to see its details")
                .into_any_element();
        }
        let body = if self.editing { self.render_form(cx) } else { self.render_read(cx) };
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.copy(false, cx)))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.copy(true, cx)))
            .on_action(cx.listener(|this, _: &CopyTotp, _, cx| this.copy_totp(cx)))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| this.toggle_edit(cx)))
            .child(body)
            .into_any_element()
    }
}
