//! Right pane: the selected entry, read-only, or the entry editor while one is open.
//!
//! Editing lives in `entry_editor.rs`; this pane opens and closes it and keeps the contract the
//! shell relies on: `has_unsaved` reports an open editor with changes, `commit` applies it.
//! Also: open the URL in the browser, copy values, save an attachment to a chosen file, and the
//! history viewer entry point.
//!
//! Each field row has a copy action with an accessible name and a tooltip, a click on the
//! one-time code copies it, and a badge marks an expired, soon-expiring or weak entry. A badge
//! shows only those words, never a value.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
//! @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
//! @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
//! @see docs/specs/230-session-safeguards/design.md [DES-CLIP]

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::progress::Progress;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Command, EntryDetail, EntryId, GroupId, Outcome, TotpCode};

use crate::actions::{CopyPassword, CopyTotp, CopyUsername, EditEntry};
use crate::dialogs::Prompt;
use crate::entry_editor::{EditorEvent, EntryEditor, is_managed_attribute};
use crate::icons::{Ph, icon};
use crate::session::binding_count;
use crate::session::{EditorRequest, Session};
use crate::theme::{WARNING_TINT, divided, hint, icon_button, icon_sm, icon_tile, section_title, tint};

/// An entry expiring within this many days gets the "Expires soon" badge.
pub const EXPIRING_SOON_DAYS: i64 = 14;

/// What a badge says about the shown entry. The words are all it shows: no date, no password text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// The expiry time has passed.
    Expired,
    /// The expiry falls within [`EXPIRING_SOON_DAYS`].
    ExpiresSoon,
    /// Vault Health would list the password as weak.
    WeakPassword,
}

impl Badge {
    pub fn label(self) -> &'static str {
        match self {
            Self::Expired => "Expired",
            Self::ExpiresSoon => "Expires soon",
            Self::WeakPassword => "Weak password",
        }
    }
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
/// The expiry badge for an entry that expires at `expires` (Unix seconds), seen at `now`. The
/// expired test is the one Vault Health uses: expiry at or before the moment of the check.
pub fn expiry_badge(expires: Option<i64>, now: i64) -> Option<Badge> {
    let expires = expires?;
    if expires <= now {
        Some(Badge::Expired)
    } else if expires - now <= EXPIRING_SOON_DAYS * 86_400 {
        Some(Badge::ExpiresSoon)
    } else {
        None
    }
}

/// What to open the editor for once a window is at hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    New(Option<GroupId>),
    Edit,
}

pub struct EntryDetailView {
    scroll: gpui::ScrollHandle,
    session: Entity<Session>,
    detail: Option<EntryDetail>,
    editor: Option<Entity<EntryEditor>>,
    plan: Option<Plan>,
    _editor_subscription: Option<Subscription>,
    /// Protected values currently shown in clear (`password` or `field:<name>`).
    revealed: HashSet<String>,
    totp: Option<TotpCode>,
    /// Focus target of the read view, so Enter in the list can move here.
    focus_handle: FocusHandle,
    /// Whether the shown entry's password is weak, for the entry and vault revision it was rated
    /// at. One estimate per entry and revision, never one per frame.
    weak: Option<(EntryId, u64, bool)>,
    /// The badges drawn last. Used by tests.
    badges: Vec<Badge>,
    /// The (accessible name, tooltip) of every icon button drawn last. Used by tests.
    buttons: Vec<(String, String)>,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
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
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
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
    if code.len() == 6 {
        format!("{} {}", &code[..3], &code[3..])
    } else {
        code.to_string()
    }
}

impl EntryDetailView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&session, window, |this, _, window, cx| this.sync(window, cx))
            .detach();
        let mut this = Self {
            scroll: gpui::ScrollHandle::new(),
            session,
            detail: None,
            editor: None,
            plan: None,
            _editor_subscription: None,
            revealed: HashSet::new(),
            totp: None,
            focus_handle: cx.focus_handle(),
            weak: None,
            badges: Vec::new(),
            buttons: Vec::new(),
        };
        this.sync(window, cx);
        // Refresh the TOTP code every second while an entry with TOTP is shown.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, EntryDetailView::refresh_totp).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    /// Follow the session: the shown entry, and requests from menus to open the editor.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Picking another entry while the editor holds changes asks first; otherwise it just
        // switches (closing an editor with nothing in it).
        if let Some(to) = self.session.update(cx, |s, _| s.select_request.take()) {
            self.switch_to(to, cx);
        }
        if let Some(id) = self.session.update(cx, |s, _| s.duplicate_request.take()) {
            self.duplicate(id, cx);
        }
        let (detail, request) = {
            let s = self.session.read(cx);
            (s.detail.clone(), s.editor_request)
        };
        let old_id = self.detail.as_ref().map(|d| d.summary.id);
        if old_id != detail.as_ref().map(|d| d.summary.id) {
            self.scroll.set_offset(gpui::Point::default());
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

    /// Show another entry, asking "apply or discard?" if the open editor has changes.
    fn switch_to(&mut self, to: EntryId, cx: &mut Context<Self>) {
        if self.has_unsaved(cx) {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnSwitch { to }), cx));
            return;
        }
        self.close_editor(cx);
        self.session.update(cx, |s, cx| s.select(Some(to), cx));
    }

    /// Duplicate an entry, asking "apply or discard?" first if the open editor has changes.
    fn duplicate(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.has_unsaved(cx) {
            self.session
                .update(cx, |s, cx| s.set_prompt(Some(Prompt::UnsavedOnDuplicate { id }), cx));
            return;
        }
        self.close_editor(cx);
        self.session.update(cx, |s, cx| s.duplicate_entry(id, cx));
    }

    /// Close the editor without applying anything it holds.
    pub fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.plan = None;
        self.editor = None;
        self._editor_subscription = None;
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
                let Some(group) = group.or_else(|| self.session.read(cx).target_group()) else {
                    return;
                };
                let editor = cx.new(|cx| EntryEditor::new_entry(session, group, window, cx));
                // A new entry is ready to type into. Focus moves after this frame is drawn.
                let title = editor.clone();
                window.defer(cx, move |window, cx| {
                    title.update(cx, |editor, cx| editor.focus_title(window, cx));
                });
                editor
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
    /// **Open project** on a use of this entry: ask the desktop to show that project on the local
    /// access screen.
    fn open_use(&mut self, project: (std::path::PathBuf, Option<String>), window: &mut Window, cx: &mut Context<Self>) {
        self.session.update(cx, |s, _| s.project_link = Some(project));
        window.dispatch_action(Box::new(crate::actions::LocalAccess), cx);
    }

    // @see docs/specs/130-generation-and-totp/spec.md [FR-2] [FR-3]
    // @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
    fn refresh_totp(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref().filter(|d| d.has_totp && d.totp.is_some()) else {
            if self.totp.take().is_some() {
                cx.notify();
            }
            return;
        };
        let command = Command::Totp {
            id: d.summary.id,
            at_unix: now_unix(),
        };
        let code = match self.session.update(cx, |s, cx| s.execute(command, cx)) {
            Ok(Outcome::Totp(code)) => Some(code),
            _ => None,
        };
        if code != self.totp {
            self.totp = code;
            cx.notify();
        }
    }

    /// Move keyboard focus to the shown entry. Does nothing while the editor is open, which holds
    /// focus in its own fields.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.is_some() && !self.is_editing() {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// The focus target of the read view.
    pub fn focus_target(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// True while the editor is open (or about to open).
    pub fn is_editing(&self) -> bool {
        self.editor.is_some() || self.plan.is_some()
    }

    /// The badges drawn for the shown entry. Used by tests.
    #[doc(hidden)]
    pub fn badges(&self) -> Vec<Badge> {
        self.badges.clone()
    }

    /// The accessible name and tooltip of each icon button drawn in the read view. Used by tests.
    #[doc(hidden)]
    pub fn button_labels(&self) -> Vec<(String, String)> {
        self.buttons.clone()
    }

    /// The badges for `d` now. Weak uses the Vault Health rule on this one entry, unless the entry
    /// is excluded from health checks, as the report does; expiry is judged the same way.
    fn compute_badges(&mut self, d: &EntryDetail, cx: &Context<Self>) -> Vec<Badge> {
        if d.exclude_from_health {
            return Vec::new();
        }
        let mut badges = Vec::new();
        badges.extend(expiry_badge(d.expires, i64::try_from(now_unix()).unwrap_or(i64::MAX)));
        let key = (d.summary.id, self.session.read(cx).revision);
        let weak = match self.weak {
            Some((id, revision, weak)) if (id, revision) == key => weak,
            _ => {
                let weak = oxidevault_core::is_weak_password(d.password.as_str());
                self.weak = Some((key.0, key.1, weak));
                weak
            }
        };
        if weak {
            badges.push(Badge::WeakPassword);
        }
        badges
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
            if let Err(message) = editor.update(cx, super::entry_editor::EntryEditor::done) {
                self.session.update(cx, |s, cx| s.notify_result(message, true, cx));
            }
            return;
        }
        if self.plan.take().is_none() {
            self.begin_edit(cx);
        }
        cx.notify();
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    fn copy_value(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        let title = self.detail.as_ref().map(|detail| detail.summary.title.as_str());
        self.session
            .update(cx, |s, cx| s.copy_entry_value(value, label, title, cx));
    }

    // @see docs/specs/130-generation-and-totp/spec.md [FR-2] [FR-3]
    // @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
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

    // @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
    // @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
    /// Push an open editor's changes into the session (in memory; saving is separate). The
    /// editor stays open.
    pub fn commit(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(editor) = self.editor.clone() else {
            return Ok(());
        };
        if !editor.read(cx).has_changes(cx) {
            return Ok(());
        }
        editor.update(cx, super::entry_editor::EntryEditor::apply)
    }

    /// Copy the username (`false`) or password (`true`) of the shown entry.
    pub fn copy(&mut self, password: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        let (value, label) = if password {
            (d.password.to_string(), "Password")
        } else {
            (d.summary.username.clone(), "Username")
        };
        self.copy_value(value, label, cx);
    }

    /// Open the entry's URL in the default browser (http and https only).
    pub fn open_url(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.detail.as_ref().map(|d| d.summary.url.trim().to_string()) else {
            return;
        };
        match browser_url(&url) {
            Some(url) => cx.open_url(&url),
            None => self.session.update(cx, |s, cx| {
                s.notify_result("Only http and https links can be opened.", true, cx);
            }),
        }
    }

    // @see docs/specs/120-entries/spec.md [FR-3] [FR-4]
    // @see docs/specs/120-entries/design.md [DES-HISTORY]
    /// Save an attachment to a file the user picks. Nothing is written elsewhere.
    pub fn save_attachment(&mut self, id: EntryId, name: &str, cx: &mut Context<Self>) {
        let bytes = match self.session.update(cx, |s, cx| {
            s.execute(
                Command::ReadAttachment {
                    id,
                    name: name.to_string(),
                },
                cx,
            )
        }) {
            Ok(Outcome::Bytes(bytes)) => bytes,
            Ok(_) => return,
            Err(err) => {
                self.session
                    .update(cx, |s, cx| s.notify_result(err.to_string(), true, cx));
                return;
            }
        };
        let dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|h| std::path::PathBuf::from(h).join("Downloads"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let target = cx.prompt_for_new_path(&dir, Some(name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            // The file picker can outlast the idle time. Nothing leaves a locked or covered vault.
            let open = this.update(cx, |this, cx| {
                this.session.update(cx, |s, cx| {
                    if s.is_covered() {
                        s.set_status(
                            "The vault was idle, so the attachment was not saved. Save it again.",
                            cx,
                        );
                    }
                    !s.is_covered()
                })
            });
            if !open.unwrap_or(false) {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, bytes) })
                .await;
            this.update(cx, |this, cx| {
                let failed = result.is_err();
                let message = match result {
                    Ok(()) => "Attachment saved.".to_string(),
                    Err(err) => format!("Couldn't save the attachment: {err}"),
                };
                this.session.update(cx, |s, cx| s.notify_result(message, failed, cx));
            })
            .ok();
        })
        .detach();
    }
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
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
    /// One field of the card: a small label (with icon) above the value; the action icons sit
    /// right after the value, not at the far edge.
    fn field_row(
        &self,
        label: impl Into<gpui::SharedString>,
        lead: Ph,
        value: gpui::AnyElement,
        buttons: Vec<gpui::AnyElement>,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .px_4()
            .py_2p5()
            .gap_1()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(icon_sm(lead, muted).size(gpui::px(14.)))
                    .child(label.into()),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .min_h(gpui::px(28.))
                    .child(div().min_w_0().overflow_hidden().text_sm().child(value))
                    .child(h_flex().gap_0p5().flex_none().children(buttons)),
            )
            .into_any_element()
    }

    fn render_read(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(d) = self.detail.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, mono, border) = (theme.muted_foreground, theme.mono_font_family.clone(), theme.border);
        // Every icon-only button gets an accessible name; the tooltip may add a shortcut.
        let drawn = std::cell::RefCell::new(Vec::<(String, String)>::new());
        let tool = |id: ElementId, ph: Ph, name: &str, tip: gpui::SharedString| {
            drawn.borrow_mut().push((name.to_string(), tip.to_string()));
            icon_button(id, ph, name.to_owned()).tooltip(tip)
        };
        let badges = self.compute_badges(&d, cx);
        self.badges.clone_from(&badges);

        let title = if d.summary.title.is_empty() {
            "(untitled)".to_string()
        } else {
            d.summary.title.clone()
        };
        let mut rows: Vec<gpui::AnyElement> = Vec::new();

        // Username
        let username = d.summary.username.clone();
        rows.push(self.field_row(
            "Username",
            Ph::User,
            div().child(username.clone()).into_any_element(),
            vec![
                    tool(
                        "copy-user".into(),
                        Ph::Copy,
                        "Copy username",
                        crate::actions::tooltip::<CopyUsername>("Copy username"),
                    )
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
            Ph::Key,
            if shown {
                div()
                    .font_family(mono.clone())
                    .child(password.clone())
                    .into_any_element()
            } else {
                div().child("••••••••••").into_any_element()
            },
            vec![
                    tool(
                        "reveal-pass".into(),
                        if shown { Ph::EyeSlash } else { Ph::Eye },
                        if shown { "Hide password" } else { "Show password" },
                        (if shown { "Hide password" } else { "Show password" }).into(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_reveal("password".into(), cx)))
                    .into_any_element(),
                    tool(
                        "copy-pass".into(),
                        Ph::Copy,
                        "Copy password",
                        crate::actions::tooltip::<CopyPassword>("Copy password"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_value(password.clone(), "Password", cx)))
                    .into_any_element(),
                ],
            cx,
        ));

        // URL
        if !d.summary.url.is_empty() {
            let url = d.summary.url.clone();
            let (link, link_hover) = (cx.theme().link, cx.theme().link_hover);
            rows.push(
                self.field_row(
                    "URL",
                    Ph::Globe,
                    div()
                        .id("url-text")
                        .text_color(link)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(link_hover).underline())
                        .on_click(cx.listener(|this, _, _, cx| this.open_url(cx)))
                        .child(url.clone())
                        .into_any_element(),
                    vec![
                        tool(
                            "open-url".into(),
                            Ph::ArrowSquareOut,
                            "Open in browser",
                            crate::actions::tooltip::<crate::actions::OpenUrl>("Open in browser"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_url(cx)))
                        .into_any_element(),
                        tool("copy-url".into(), Ph::Copy, "Copy URL", "Copy URL".into())
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_value(url.clone(), "URL", cx)))
                            .into_any_element(),
                    ],
                    cx,
                ),
            );
        }

        // TOTP
        if d.has_totp {
            match &self.totp {
                Some(t) => {
                    let period = d.totp.as_ref().map(|i| i.period).filter(|p| *p > 0).unwrap_or(30);
                    let fraction = (t.seconds_left.min(period) as f32 / period as f32) * 100.;
                    rows.push(
                        self.field_row(
                            "One-time code",
                            Ph::Clock,
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(
                                    // A click on the code copies it, like the button beside it.
                                    div()
                                        .id("totp-code")
                                        .debug_selector(|| "totp-code".into())
                                        .cursor_pointer()
                                        .font_family(mono.clone())
                                        .text_2xl()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .on_click(cx.listener(|this, _, _, cx| this.copy_totp(cx)))
                                        .child(spaced(&t.code)),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(Progress::new("totp-left").w(gpui::px(56.)).value(fraction))
                                        .child(div().text_xs().text_color(muted).child(format!("{}s", t.seconds_left))),
                                )
                                .into_any_element(),
                            vec![
                                tool(
                                    "copy-totp".into(),
                                    Ph::Copy,
                                    "Copy one-time code",
                                    crate::actions::tooltip::<CopyTotp>("Copy one-time code"),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.copy_totp(cx)))
                                .into_any_element(),
                            ],
                            cx,
                        ),
                    );
                }
                None => rows.push(self.field_row(
                    "One-time code",
                    Ph::Clock,
                    div().text_color(muted).child("TOTP configured").into_any_element(),
                    vec![],
                    cx,
                )),
            }
        }

        // Notes
        if !d.notes.is_empty() {
            let notes = d.notes.clone();
            rows.push(self.field_row(
                "Notes",
                Ph::Note,
                div().child(d.notes.clone()).into_any_element(),
                vec![
                    tool("copy-notes".into(), Ph::Copy, "Copy notes", "Copy notes".into())
                        .on_click(cx.listener(move |this, _, _, cx| this.copy_value(notes.clone(), "Notes", cx)))
                        .into_any_element(),
                ],
                cx,
            ));
        }

        // Custom fields
        let mut custom: Vec<gpui::AnyElement> = Vec::new();
        // TOTP has its own row above and passkeys are only marked; don't show their raw attributes.
        for (i, f) in d
            .custom_fields
            .iter()
            .filter(|f| !is_managed_attribute(&f.name))
            .enumerate()
        {
            let key = format!("field:{}", f.name);
            let visible = !f.protected || self.revealed.contains(&key);
            let value = f.value.to_string();
            let mut buttons = Vec::new();
            if f.protected {
                let key = key.clone();
                buttons.push(
                    tool(
                        ElementId::NamedInteger("reveal-field".into(), i as u64),
                        if visible { Ph::EyeSlash } else { Ph::Eye },
                        &format!("{} custom field {}", if visible { "Hide" } else { "Show" }, i + 1),
                        (if visible { "Hide value" } else { "Show value" }).into(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_reveal(key.clone(), cx)))
                    .into_any_element(),
                );
            }
            let copy_value = value.clone();
            buttons.push(
                tool(
                    ElementId::NamedInteger("copy-field".into(), i as u64),
                    Ph::Copy,
                    &format!("Copy custom field {}", i + 1),
                    "Copy value".into(),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.copy_value(copy_value.clone(), "Custom field", cx)))
                .into_any_element(),
            );
            let shown = if visible {
                value
            } else {
                "••••••••".to_string()
            };
            let value_el = if f.protected && visible {
                div().font_family(mono.clone()).child(shown).into_any_element()
            } else {
                div().child(shown).into_any_element()
            };
            custom.push(self.field_row(f.name.clone(), Ph::SlidersHorizontal, value_el, buttons, cx));
        }

        let entry_id = d.summary.id;
        let uses: Vec<crate::session::EntryUse> =
            self.session.read(cx).uses_of(entry_id).into_iter().cloned().collect();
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

        // Group path as a breadcrumb: Folder  Email › Work
        let crumbs = {
            let mut row = h_flex().gap_1().items_center().text_sm().text_color(muted).flex_wrap();
            if d.summary.group_path.is_empty() {
                row = row.child(icon_sm(Ph::Folder, muted)).child("Root");
            } else {
                row = row.child(icon_sm(Ph::Folder, muted));
                for (i, part) in d.summary.group_path.iter().enumerate() {
                    if i > 0 {
                        row = row.child(icon_sm(Ph::CaretRight, muted).size(gpui::px(12.)));
                    }
                    row = row.child(part.clone());
                }
            }
            row
        };

        let read_view = v_flex()
            .id("entry-detail-read")
            .size_full()
            .p_6()
            .gap_5()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_3()
                    .child(icon_tile(Ph::Key, 48., cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(crumbs)
                            .when(!badges.is_empty(), |el| el.child(badge_row(&badges, cx))),
                    )
                    .child(
                        Button::new("edit")
                            .icon(icon(Ph::PencilSimple))
                            .label("Edit")
                            .tooltip(crate::actions::tooltip::<EditEntry>("Edit"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_edit(cx))),
                    )
                    .when(in_bin, |el| {
                        el.child(
                            Button::new("restore")
                                .icon(icon(Ph::ArrowCounterClockwise))
                                .label("Restore")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session.update(cx, |s, cx| s.restore_entry(entry_id, cx));
                                })),
                        )
                    })
                    .child(
                        Button::new("delete")
                            .danger()
                            .outline()
                            .icon(icon(Ph::Trash))
                            .label(if in_bin { "Delete…" } else { "Delete" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |s, cx| s.delete_entry(entry_id, cx));
                            })),
                    ),
            )
            .child(divided(rows, cx))
            .when(!custom.is_empty(), |el| {
                el.child(
                    v_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .child(section_title("Custom fields", Some(Ph::SlidersHorizontal), cx))
                        .child(divided(custom, cx)),
                )
            })
            .when(!d.attachments.is_empty(), |el| {
                let id = d.summary.id;
                let items: Vec<gpui::AnyElement> = d
                    .attachments
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let name = a.name.clone();
                        h_flex()
                            .px_4()
                            .py_2()
                            .gap_2()
                            .items_center()
                            .child(icon_sm(Ph::Paperclip, muted))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_sm()
                                    .child(a.name.clone()),
                            )
                            .child(div().flex_none().text_xs().text_color(muted).child(format_size(a.size)))
                            .child(
                                tool(
                                    ElementId::NamedInteger("save-attachment".into(), i as u64),
                                    Ph::DownloadSimple,
                                    &format!("Save attachment {}", i + 1),
                                    "Save attachment as…".into(),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| this.save_attachment(id, &name, cx))),
                            )
                            .into_any_element()
                    })
                    .collect();
                el.child(
                    v_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .child(section_title("Attachments", Some(Ph::Paperclip), cx))
                        .child(divided(items, cx)),
                )
            })
            .when(!uses.is_empty(), |el| {
                // Where local access uses this entry. Names of aliases, folders and fields only.
                let items: Vec<gpui::AnyElement> = uses
                    .iter()
                    .enumerate()
                    .map(|(i, used)| {
                        let Some((path, environment)) = &used.project else {
                            return div()
                                .px_4()
                                .py_2()
                                .text_sm()
                                .debug_selector(move || format!("entry-use-{i}"))
                                .child(format!(
                                    "Git host {} · field {}",
                                    used.name.escape_debug(),
                                    used.field.escape_debug()
                                ))
                                .into_any_element();
                        };
                        let folder = path
                            .file_name()
                            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                        let target = (path.clone(), environment.clone());
                        let environment = environment.clone().unwrap_or_else(|| "default".to_owned());
                        let text = format!(
                            "{} in {} · {} · field {}",
                            used.name,
                            folder.escape_debug(),
                            environment,
                            used.field.escape_debug()
                        );
                        h_flex()
                            .px_4()
                            .py_2()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .debug_selector(move || format!("entry-use-{i}"))
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .child(text),
                            )
                            .child(
                                div().debug_selector(move || format!("entry-use-open-{i}")).child(
                                    Button::new(ElementId::NamedInteger("entry-use-open".into(), i as u64))
                                        .small()
                                        .label("Open project")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_use(target.clone(), window, cx);
                                        })),
                                ),
                            )
                            .into_any_element()
                    })
                    .collect();
                el.child(
                    v_flex()
                        .id("entry-uses")
                        .debug_selector(|| "entry-uses".into())
                        .flex_shrink_0()
                        .gap_2()
                        .child(section_title(
                            format!("Used by local access ({})", binding_count(uses.len())),
                            Some(Ph::Key),
                            cx,
                        ))
                        .child(divided(items, cx)),
                )
            })
            .when(
                !d.summary.tags.is_empty() || d.expires.is_some() || d.has_passkey,
                |el| {
                    el.child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .children(d.summary.tags.iter().map(|t| Tag::secondary().child(t.clone())))
                            .when_some(d.expires, |row, ts| {
                                row.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(icon_sm(Ph::Clock, muted).size(gpui::px(14.)))
                                        .child(format!("Expires {}", format_date(ts))),
                                )
                            })
                            .when(d.has_passkey, |row| {
                                row.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(icon_sm(Ph::Fingerprint, muted).size(gpui::px(14.)))
                                        .child("Passkey stored"),
                                )
                            }),
                    )
                },
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .pt_3()
                    .border_t_1()
                    .border_color(border)
                    .debug_selector(|| "detail-footer".into())
                    .child(icon_sm(Ph::Clock, muted).size(gpui::px(14.)))
                    .child(div().text_xs().text_color(muted).child(footer))
                    .when(history_len > 0, |el| {
                        el.child(
                            Button::new("history")
                                .ghost()
                                .small()
                                .icon(icon(Ph::ClockCounterClockwise))
                                .label("History")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.set_prompt(Some(Prompt::History(entry_id)), cx));
                                })),
                        )
                    }),
            )
            .into_any_element();
        self.buttons = drawn.take();
        crate::theme::pane_viewport(
            "detail-viewport",
            window,
            self.session.read(cx).revision as usize,
            &self.scroll,
            read_view,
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
                .gap_2()
                .child(icon_tile(Ph::ShieldCheck, 56., cx))
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Select an entry"),
                )
                .child(hint(
                    if cfg!(target_os = "macos") {
                        "Its details show up here. ⌘F searches, ⌘N adds one."
                    } else {
                        "Its details show up here. Ctrl+F searches, Ctrl+N adds one."
                    },
                    cx,
                ))
                .into_any_element();
        }
        div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &CopyUsername, _, cx| this.copy(false, cx)))
            .on_action(cx.listener(|this, _: &CopyPassword, _, cx| this.copy(true, cx)))
            .on_action(cx.listener(|this, _: &CopyTotp, _, cx| this.copy_totp(cx)))
            .on_action(cx.listener(|this, _: &EditEntry, _, cx| this.toggle_edit(cx)))
            .child(self.render_read(window, cx))
            .into_any_element()
    }
}

/// The badges as small labelled chips. Colour backs up the words and never replaces them; the text
/// is the badge's fixed label.
fn badge_row(badges: &[Badge], cx: &App) -> gpui::Div {
    let theme = cx.theme();
    let (background, foreground, border) = (theme.background, theme.foreground, theme.border);
    h_flex()
        .gap_1p5()
        .flex_wrap()
        .pt_1()
        .children(badges.iter().map(|badge| {
            let accent = match badge {
                Badge::Expired => theme.danger,
                Badge::ExpiresSoon | Badge::WeakPassword => theme.warning,
            };
            let label = badge.label();
            h_flex()
                .debug_selector(move || format!("badge-{}", label.to_lowercase().replace(' ', "-")))
                .gap_1()
                .items_center()
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(tint(accent, WARNING_TINT, background))
                .text_xs()
                .text_color(foreground)
                .child(icon_sm(Ph::Warning, accent).size(gpui::px(12.)))
                .child(label)
        }))
}
