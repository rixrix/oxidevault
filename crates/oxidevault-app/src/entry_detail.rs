//! Right pane: the selected entry, read-only, or the entry editor while one is open.
//!
//! Editing lives in `entry_editor.rs`; this pane opens and closes it and keeps the contract the
//! shell relies on: `has_unsaved` reports an open editor with changes, `commit` applies it.
//! Also: open the URL in the browser, copy values, save an attachment to a chosen file, and the
//! history viewer entry point.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-6] [FR-7] [FR-8] [FR-9] [DES-UI]

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Command, EntryDetail, EntryId, GroupId, Outcome, TotpCode};

use crate::actions::{CopyPassword, CopyTotp, CopyUsername, EditEntry};
use crate::dialogs::Prompt;
use crate::entry_editor::{EditorEvent, EntryEditor};
use crate::session::{EditorRequest, Session};

/// What to open the editor for once a window is at hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    New(Option<GroupId>),
    Edit,
}

pub struct EntryDetailView {
    session: Entity<Session>,
    detail: Option<EntryDetail>,
    editor: Option<Entity<EntryEditor>>,
    plan: Option<Plan>,
    _editor_subscription: Option<Subscription>,
    /// Protected values currently shown in clear ("password" or "field:<name>").
    revealed: HashSet<String>,
    totp: Option<TotpCode>,
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "2 Dec 2026" (UTC) from Unix seconds.
pub fn format_date(ts: i64) -> String {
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

pub fn format_size(bytes: usize) -> String {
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
            detail: None,
            editor: None,
            plan: None,
            _editor_subscription: None,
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

    /// Follow the session: the shown entry, and requests from menus to open the editor.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (detail, request) = {
            let s = self.session.read(cx);
            (s.detail.clone(), s.editor_request)
        };
        let old_id = self.detail.as_ref().map(|d| d.summary.id);
        if old_id != detail.as_ref().map(|d| d.summary.id) {
            self.revealed.clear();
            self.totp = None;
        }
        self.detail = detail;
        if let Some(request) = request {
            self.session.update(cx, |s, _| s.editor_request = None);
            match request {
                EditorRequest::New => self.begin_new(cx),
                EditorRequest::Edit => self.begin_edit(cx),
            }
        }
        self.ensure_editor(window, cx);
        self.refresh_totp(cx);
        cx.notify();
    }

    /// Create the editor view once a window is available.
    fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        let Some(plan) = self.plan.take() else { return };
        let session = self.session.clone();
        let editor = match plan {
            Plan::New(group) => {
                let Some(group) = group.or_else(|| self.session.read(cx).target_group()) else { return };
                cx.new(|cx| EntryEditor::new_entry(session, group, window, cx))
            }
            Plan::Edit => {
                let Some(detail) = self.detail.clone() else { return };
                let id = detail.summary.id;
                cx.new(|cx| EntryEditor::edit_entry(session, id, &detail, window, cx))
            }
        };
        self._editor_subscription = Some(cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::Closed => {
                this.editor = None;
                this._editor_subscription = None;
                cx.notify();
            }
        }));
        self.editor = Some(editor);
    }

    /// Ask the core for the current code. Failures (command not available, bad secret) just
    /// leave the "TOTP configured" fallback; they never reach the status line.
    fn refresh_totp(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref().filter(|d| d.has_totp && d.totp.is_some()) else {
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

    /// True while the editor is open (or about to open).
    pub fn is_editing(&self) -> bool {
        self.editor.is_some() || self.plan.is_some()
    }

    /// The open editor, if any.
    pub fn editor(&self) -> Option<Entity<EntryEditor>> {
        self.editor.clone()
    }

    /// Open the editor for the shown entry.
    pub fn begin_edit(&mut self, cx: &mut Context<Self>) {
        if !self.is_editing() && self.detail.is_some() && self.session.read(cx).is_writable() {
            self.plan = Some(Plan::Edit);
            cx.notify();
        }
    }

    /// Open the editor for a new entry in the selected group (or the root).
    pub fn begin_new(&mut self, cx: &mut Context<Self>) {
        if !self.is_editing() && self.session.read(cx).is_writable() {
            self.plan = Some(Plan::New(None));
            cx.notify();
        }
    }

    /// Replace the title in the editor, as typing would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_title_draft(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_editor(window, cx);
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |e, cx| e.set_title(title, window, cx));
        }
    }

    /// Edit button / ⌘E: open the editor, or finish it (Done) if it is open.
    pub fn toggle_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.clone() {
            if let Err(message) = editor.update(cx, |e, cx| e.done(cx)) {
                self.session.update(cx, |s, cx| s.set_status(message, cx));
            }
            return;
        }
        if self.plan.take().is_none() {
            self.begin_edit(cx);
        }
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

    /// True if an open editor has changes not yet pushed into the session.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|e| e.read(cx).has_changes(cx))
    }

    /// Push an open editor's changes into the session (in memory; saving is separate). The
    /// editor stays open.
    pub fn commit(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(editor) = self.editor.clone() else { return Ok(()) };
        if !editor.read(cx).has_changes(cx) {
            return Ok(());
        }
        editor.update(cx, |e, cx| e.apply(cx))
    }

    /// Copy the username (`false`) or password (`true`) of the shown entry.
    pub fn copy(&mut self, password: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        let (value, label) =
            if password { (d.password.to_string(), "Password") } else { (d.summary.username.clone(), "Username") };
        self.copy_value(value, label, cx);
    }

    /// Open the entry's URL in the default browser (http and https only).
    pub fn open_url(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.detail.as_ref().map(|d| d.summary.url.trim().to_string()) else { return };
        match browser_url(&url) {
            Some(url) => cx.open_url(&url),
            None => self.session.update(cx, |s, cx| s.set_status("Only http and https links can be opened.", cx)),
        }
    }

    /// Save an attachment to a file the user picks. Nothing is written elsewhere.
    pub fn save_attachment(&mut self, id: EntryId, name: String, cx: &mut Context<Self>) {
        let bytes = match self.session.update(cx, |s, cx| s.execute(Command::ReadAttachment { id, name: name.clone() }, cx)) {
            Ok(Outcome::Bytes(bytes)) => bytes,
            Ok(_) => return,
            Err(err) => {
                self.session.update(cx, |s, cx| s.set_status(err.to_string(), cx));
                return;
            }
        };
        let dir = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Downloads"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let target = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            let result = cx.background_executor().spawn(async move { std::fs::write(path, bytes) }).await;
            this.update(cx, |this, cx| {
                let message = match result {
                    Ok(()) => "Attachment saved.".to_string(),
                    Err(err) => format!("Couldn't save the attachment: {err}"),
                };
                this.session.update(cx, |s, cx| s.set_status(message, cx));
            })
            .ok();
        })
        .detach();
    }
}

/// The URL to hand to the browser: http(s) only; a bare host gets https://.
pub fn browser_url(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(url.to_string())
    } else if url.contains("://") || lower.starts_with("javascript:") || lower.starts_with("file:") {
        None
    } else {
        Some(format!("https://{url}"))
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
        let Some(d) = self.detail.clone() else { return div().into_any_element() };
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
                    mini("open-url".into(), "Open")
                        .on_click(cx.listener(|this, _, _, cx| this.open_url(cx)))
                        .into_any_element(),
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

        let entry_id = d.summary.id;
        let in_bin = self.session.read(cx).scope == oxidevault_core::SearchScope::RecycleBin;
        let history_len = d.history_len;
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
                    )
                    .child(
                        Button::new("delete")
                            .label(if in_bin { "Delete…" } else { "Delete" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |s, cx| s.delete_entry(entry_id, cx));
                            })),
                    )
                    .when(in_bin, |el| {
                        el.child(Button::new("restore").label("Restore").on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |s, cx| s.restore_entry(entry_id, cx));
                        })))
                    }),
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
                let id = d.summary.id;
                el.child(
                    v_flex().gap_1().child(div().text_sm().text_color(muted).child("Attachments")).children(
                        d.attachments.iter().enumerate().map(|(i, a)| {
                            let name = a.name.clone();
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().min_w_0().text_sm().child(format!("{}  ({})", a.name, format_size(a.size))))
                                .child(
                                    mini(ElementId::NamedInteger("save-attachment".into(), i as u64), "Save as…")
                                        .on_click(cx.listener(move |this, _, _, cx| this.save_attachment(id, name.clone(), cx))),
                                )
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
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_xs().text_color(muted).child(footer))
                    .when(history_len > 0, |el| {
                        el.child(mini("history".into(), "History").on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |s, cx| s.set_prompt(Some(Prompt::History(entry_id)), cx));
                        })))
                    }),
            )
            .into_any_element()
    }
}

impl Render for EntryDetailView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_editor(window, cx);
        if let Some(editor) = &self.editor {
            return div().size_full().child(editor.clone()).into_any_element();
        }
        if self.detail.is_none() {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child("Select an entry to see its details")
                .into_any_element();
        }
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.copy(false, cx)))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.copy(true, cx)))
            .on_action(cx.listener(|this, _: &CopyTotp, _, cx| this.copy_totp(cx)))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| this.toggle_edit(cx)))
            .child(self.render_read(cx))
            .into_any_element()
    }
}
