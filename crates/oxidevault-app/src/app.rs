//! Main view: unlock screen and vault screen.
//!
//! Slow work (unlock, save) runs on the background executor; the vault is moved into the task
//! and handed back, so the UI never blocks and never holds two copies.
//!
//! @see docs/specs/vault-first-slice/vault-first-slice.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [FR-8] [FR-9] [FR-10] [FR-11] [DES-UI]

use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, ClipboardItem, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use oxidevault_core::{
    EntryDetail, EntryId, EntrySummary, LoginEdit, Preservation, SaveError, SecretString, UnlockError, Vault,
};

const CLIPBOARD_CLEAR_AFTER: Duration = Duration::from_secs(30);
const IDLE_LOCK_AFTER: Duration = Duration::from_secs(5 * 60);
const IDLE_CHECK_EVERY: Duration = Duration::from_secs(10);

/// The editable form for the selected entry.
struct EntryForm {
    id: EntryId,
    title: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    url: Entity<InputState>,
    notes: Entity<TextareaState>,
    detail: EntryDetail,
    password_visible: bool,
}

enum Screen {
    Locked { error: Option<SharedString>, busy: bool },
    Unlocked(Box<Unlocked>),
}

struct Unlocked {
    /// `None` only while a save is running on the background executor.
    vault: Option<Vault>,
    name: SharedString,
    read_only_reason: Option<SharedString>,
    results: Vec<EntrySummary>,
    form: Option<EntryForm>,
    confirm_discard: bool,
}

pub struct OxideVault {
    path_input: Entity<InputState>,
    password_input: Entity<InputState>,
    search_input: Entity<InputState>,
    screen: Screen,
    status: Option<SharedString>,
    last_activity: Instant,
    /// Bumped on every copy, so an older clear timer doesn't wipe a newer copy.
    clipboard_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl OxideVault {
    pub fn new(initial_path: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/vault.kdbx").default_value(initial_path));
        let password_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Master password"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search title, user, URL, tag, group"));

        let subscriptions = vec![
            cx.subscribe_in(&password_input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.unlock(window, cx);
                }
            }),
            cx.subscribe_in(&search_input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh_results(cx);
                }
            }),
        ];

        password_input.update(cx, |input, cx| input.focus(window, cx));
        let this = Self {
            path_input,
            password_input,
            search_input,
            screen: Screen::Locked { error: None, busy: false },
            status: None,
            last_activity: Instant::now(),
            clipboard_generation: 0,
            _subscriptions: subscriptions,
        };
        this.start_idle_watch(window, cx);
        this
    }

    // ---- unlock / lock -------------------------------------------------------------------

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Locked { busy: true, .. } | Screen::Unlocked(_)) {
            return;
        }
        let path = self.path_input.read(cx).value().trim().to_string();
        if path.is_empty() {
            self.screen = Screen::Locked { error: Some("Choose a vault file.".into()), busy: false };
            cx.notify();
            return;
        }
        let password = SecretString::new(self.password_input.read(cx).value().to_string());
        self.screen = Screen::Locked { error: None, busy: true };
        cx.notify();

        let task = cx.background_spawn(async move { Vault::unlock(&path, password) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| this.finish_unlock(result, window, cx)).ok();
        })
        .detach();
    }

    fn finish_unlock(&mut self, result: Result<Vault, UnlockError>, window: &mut Window, cx: &mut Context<Self>) {
        // Never keep the master password in the text field.
        self.password_input.update(cx, |input, cx| input.set_value("", window, cx));
        match result {
            Ok(vault) => {
                let read_only_reason = match vault.preservation() {
                    Preservation::Writable { .. } => None,
                    Preservation::ReadOnly { issues } => Some(
                        issues.first().map(|i| format!("Read-only: {i}")).unwrap_or_default().into(),
                    ),
                };
                self.screen = Screen::Unlocked(Box::new(Unlocked {
                    name: vault.name().into(),
                    results: vault.entries(),
                    vault: Some(vault),
                    read_only_reason,
                    form: None,
                    confirm_discard: false,
                }));
                self.search_input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
                self.status = None;
                self.last_activity = Instant::now();
            }
            Err(err) => {
                self.screen = Screen::Locked { error: Some(err.to_string().into()), busy: false };
                self.password_input.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn lock(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Unlocked(u) = &mut self.screen {
            if u.vault.is_none() {
                return; // saving; lock once it finishes
            }
            let unsaved = u.vault.as_ref().is_some_and(Vault::is_dirty) || form_differs(u, cx);
            if unsaved && !force && !u.confirm_discard {
                u.confirm_discard = true;
                self.status = Some("Unsaved changes. Click Lock again to discard them.".into());
                cx.notify();
                return;
            }
        }
        // Dropping the vault wipes decrypted data and the master password.
        self.screen = Screen::Locked { error: None, busy: false };
        self.search_input.update(cx, |input, cx| input.set_value("", window, cx));
        self.clear_clipboard_now(cx);
        self.status = Some("Locked.".into());
        self.password_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    // ---- browse / select / edit ----------------------------------------------------------

    fn refresh_results(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).value().to_string();
        if let Screen::Unlocked(u) = &mut self.screen
            && let Some(vault) = &u.vault {
                u.results = vault.search(&query);
            }
        cx.notify();
    }

    fn select(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        // Keep edits to the previous entry in memory (unsaved) rather than dropping them.
        if let Err(msg) = self.apply_form(cx) {
            self.status = Some(msg.into());
        }
        let Screen::Unlocked(u) = &mut self.screen else { return };
        let Some(detail) = u.vault.as_ref().and_then(|v| v.entry(id)) else { return };
        let field = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_string();
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let password = {
            let value = detail.password.to_string();
            cx.new(|cx| InputState::new(window, cx).masked(true).default_value(value))
        };
        u.form = Some(EntryForm {
            id,
            title: field(&detail.summary.title, window, cx),
            username: field(&detail.summary.username, window, cx),
            url: field(&detail.summary.url, window, cx),
            notes: {
                let value = detail.notes.clone();
                cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12).default_value(value))
            },
            password,
            detail,
            password_visible: false,
        });
        u.confirm_discard = false;
        cx.notify();
    }

    /// Copy the form into the vault (in memory). Returns an error message on failure.
    fn apply_form(&mut self, cx: &mut Context<Self>) -> Result<bool, String> {
        let Screen::Unlocked(u) = &mut self.screen else { return Ok(false) };
        let (Some(form), Some(vault)) = (&u.form, u.vault.as_mut()) else { return Ok(false) };
        let edit = form_edit(form, cx);
        let changed = vault.update_login(form.id, &edit).map_err(|e| e.to_string())?;
        if changed {
            if let Some(detail) = vault.entry(form.id)
                && let Some(form) = &mut u.form {
                    form.detail = detail;
                }
            let query = self.search_input.read(cx).value().to_string();
            u.results = vault.search(&query);
        }
        Ok(changed)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(msg) = self.apply_form(cx) {
            self.status = Some(msg.into());
            cx.notify();
            return;
        }
        let Screen::Unlocked(u) = &mut self.screen else { return };
        let Some(mut vault) = u.vault.take() else { return };
        if !vault.is_dirty() {
            u.vault = Some(vault);
            self.status = Some("Nothing to save.".into());
            cx.notify();
            return;
        }
        self.status = Some("Saving…".into());
        cx.notify();
        let task = cx.background_spawn(async move {
            let result = vault.save();
            (vault, result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (vault, result) = task.await;
            this.update_in(cx, |this, _, cx| this.finish_save(vault, result, cx)).ok();
        })
        .detach();
    }

    fn finish_save(&mut self, vault: Vault, result: Result<(), SaveError>, cx: &mut Context<Self>) {
        if let Screen::Unlocked(u) = &mut self.screen {
            u.vault = Some(vault);
            u.confirm_discard = false;
        }
        // If the user locked meanwhile the screen is Locked and the vault is dropped here.
        self.status = Some(match result {
            Ok(()) => "Saved.".into(),
            Err(err) => format!("Not saved: {err}").into(),
        });
        cx.notify();
    }

    // ---- clipboard and idle lock -----------------------------------------------------------

    fn copy_secret(&mut self, value: String, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        self.clipboard_generation += 1;
        let generation = self.clipboard_generation;
        self.status = Some(format!("{label} copied. Clipboard clears in {}s.", CLIPBOARD_CLEAR_AFTER.as_secs()).into());
        cx.notify();
        let secret = SecretString::new(value);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CLIPBOARD_CLEAR_AFTER).await;
            this.update(cx, |this, cx| {
                if this.clipboard_generation == generation && clipboard_is(cx, &secret) {
                    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                    this.status = Some("Clipboard cleared.".into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn clear_clipboard_now(&mut self, cx: &mut Context<Self>) {
        if self.clipboard_generation > 0
            && let Screen::Unlocked(u) = &self.screen
                && let Some(f) = &u.form
                    && clipboard_is(cx, &f.detail.password) {
                        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                    }
    }

    fn start_idle_watch(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_CHECK_EVERY).await;
                let keep_going = this
                    .update_in(cx, |this, window, cx| {
                        let idle = this.last_activity.elapsed() >= IDLE_LOCK_AFTER;
                        if let Screen::Unlocked(u) = &this.screen
                            && idle && u.vault.is_some() {
                                let unsaved = u.vault.as_ref().is_some_and(Vault::is_dirty) || form_differs(u, cx);
                                if unsaved {
                                    // Don't throw away edits; ask the user to save or lock.
                                    this.status = Some("Idle with unsaved changes: save or lock now.".into());
                                    cx.notify();
                                } else {
                                    this.lock(true, window, cx);
                                    this.status = Some("Locked after 5 minutes idle.".into());
                                }
                            }
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn touch(&mut self) {
        self.last_activity = Instant::now();
    }
}

fn clipboard_is(cx: &App, value: &str) -> bool {
    !value.is_empty() && cx.read_from_clipboard().and_then(|item| item.text()).is_some_and(|t| t == value)
}

fn form_edit(form: &EntryForm, cx: &App) -> LoginEdit {
    let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
    LoginEdit {
        title: text(&form.title),
        username: text(&form.username),
        password: SecretString::new(text(&form.password)),
        url: text(&form.url),
        notes: form.notes.read(cx).value().to_string(),
    }
}

fn form_differs(u: &Unlocked, cx: &App) -> bool {
    let Some(form) = &u.form else { return false };
    let edit = form_edit(form, cx);
    let d = &form.detail;
    edit.title != d.summary.title
        || edit.username != d.summary.username
        || edit.password.as_str() != d.password.as_str()
        || edit.url != d.summary.url
        || edit.notes != d.notes
}

// ---- rendering -------------------------------------------------------------------------------

impl Render for OxideVault {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.screen {
            Screen::Locked { error, busy } => self.render_locked(error.clone(), *busy, cx).into_any_element(),
            Screen::Unlocked(_) => self.render_unlocked(window, cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .capture_key_down(cx.listener(|this, _, _, _| this.touch()))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.touch()))
            .child(div().flex_1().min_h_0().child(body))
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.status.clone().unwrap_or_else(|| "OxideVault".into())),
            )
    }
}

impl OxideVault {
    fn render_locked(&self, error: Option<SharedString>, busy: bool, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(gpui::px(420.))
                    .gap_3()
                    .child(div().text_xl().child("Unlock vault"))
                    .child(Input::new(&self.path_input))
                    .child(Input::new(&self.password_input))
                    .when_some(error, |el, e| el.child(div().text_color(cx.theme().danger).child(e)))
                    .child(
                        Button::new("unlock")
                            .primary()
                            .label(if busy { "Unlocking…" } else { "Unlock" })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                    ),
            )
    }

    fn render_unlocked(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Screen::Unlocked(u) = &self.screen else { unreachable!() };
        let saving = u.vault.is_none();
        let dirty = u.vault.as_ref().is_some_and(Vault::is_dirty) || form_differs(u, cx);
        let writable = u.read_only_reason.is_none();
        let selected = u.form.as_ref().map(|f| f.id);

        let top = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().text_lg().child(u.name.clone()))
            .when_some(u.read_only_reason.clone(), |el, r| {
                el.child(div().text_sm().text_color(cx.theme().warning).child(r))
            })
            .child(
                Button::new("save")
                    .primary()
                    .label(if saving { "Saving…" } else if dirty { "Save •" } else { "Save" })
                    .disabled(saving || !writable)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .child(
                Button::new("lock")
                    .label("Lock")
                    .disabled(saving)
                    .on_click(cx.listener(|this, _, window, cx| this.lock(false, window, cx))),
            );

        let list = v_flex()
            .id("entries")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(u.results.iter().enumerate().map(|(i, e)| {
                let id = e.id;
                let group = if e.group_path.is_empty() { String::new() } else { e.group_path.join(" / ") };
                v_flex()
                    .id(ElementId::NamedInteger("entry".into(), i as u64))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .when(selected == Some(id), |el| el.bg(cx.theme().accent))
                    .hover(|s| s.bg(cx.theme().muted))
                    .child(div().child(if e.title.is_empty() { "(untitled)".to_string() } else { e.title.clone() }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{}  {}", e.username, group)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.select(id, window, cx)))
            }));

        let left = v_flex()
            .w(gpui::px(320.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(div().p_2().child(Input::new(&self.search_input)))
            .child(
                div()
                    .px_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} entries", u.results.len())),
            )
            .child(list);

        let right = match &u.form {
            None => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child("Select an entry")
                .into_any_element(),
            Some(form) => self.render_form(form, window, cx).into_any_element(),
        };

        v_flex().size_full().child(top).child(h_flex().flex_1().min_h_0().child(left).child(right))
    }

    fn render_form(&self, form: &EntryForm, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = |text: &'static str| div().text_sm().text_color(cx.theme().muted_foreground).child(text);
        let d = &form.detail;
        let badges = [
            d.has_totp.then_some("TOTP (codes arrive in Sprint 2)"),
            d.has_passkey.then_some("Passkey (sign-in arrives in Sprint 3)"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let group = d.summary.group_path.join(" / ");

        v_flex()
            .id("form")
            .flex_1()
            .p_4()
            .gap_2()
            .overflow_y_scroll()
            .when(!group.is_empty(), |el| el.child(label("Group")).child(div().child(group)))
            .child(label("Title"))
            .child(Input::new(&form.title))
            .child(label("Username"))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&form.username))).child(
                    Button::new("copy-user").label("Copy").on_click(cx.listener(|this, _, window, cx| {
                        if let Screen::Unlocked(u) = &this.screen
                            && let Some(f) = &u.form {
                                let v = f.username.read(cx).value().to_string();
                                this.copy_secret(v, "Username", window, cx);
                            }
                    })),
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
                                if let Screen::Unlocked(u) = &mut this.screen
                                    && let Some(f) = &mut u.form {
                                        f.password_visible = !f.password_visible;
                                        let masked = !f.password_visible;
                                        f.password.update(cx, |i, cx| i.set_masked(masked, window, cx));
                                    }
                                cx.notify();
                            })),
                    )
                    .child(Button::new("copy-pass").label("Copy").on_click(cx.listener(|this, _, window, cx| {
                        if let Screen::Unlocked(u) = &this.screen
                            && let Some(f) = &u.form {
                                let v = f.password.read(cx).value().to_string();
                                this.copy_secret(v, "Password", window, cx);
                            }
                    }))),
            )
            .child(label("URL"))
            .child(Input::new(&form.url))
            .child(label("Notes"))
            .child(Textarea::new(&form.notes))
            .when(!d.custom_fields.is_empty(), |el| {
                let names = d
                    .custom_fields
                    .iter()
                    .map(|(n, p)| if *p { format!("{n} (protected)") } else { n.clone() })
                    .collect::<Vec<_>>()
                    .join(", ");
                el.child(label("Other fields (kept as-is)")).child(div().text_sm().child(names))
            })
            .when(!d.attachments.is_empty(), |el| {
                el.child(label("Attachments (kept as-is)")).child(div().text_sm().child(d.attachments.join(", ")))
            })
            .when(!badges.is_empty(), |el| el.child(div().text_sm().text_color(cx.theme().muted_foreground).child(badges)))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} earlier versions in history", d.history_len)),
            )
    }
}
