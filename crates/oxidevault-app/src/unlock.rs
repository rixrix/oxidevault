//! Unlock screen: choose a vault, enter a password and/or pick a key file. The same card also
//! creates a new vault (file, name, new master key), so there is one place to start.
//!
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Credentials, SecretString, UnlockError, VaultError, VaultService};

use crate::actions::OpenVault;
use crate::icons::{Ph, icon};
use crate::key_form::{KeyForm, KeyFormEvent};
use crate::prefs::Prefs;
use crate::theme::{brand_tile, hint, icon_sm};

const LABEL_WIDTH: f32 = 88.;

/// What the password and key file fields stand for, on the unlock screen and on the cover of an
/// idle vault. An empty password box with a key file means "key file only".
pub(crate) fn typed_credentials(password: &Entity<InputState>, key_file: Option<PathBuf>, cx: &App) -> Credentials {
    let password = SecretString::new(password.read(cx).value().to_string());
    Credentials {
        password: (!password.is_empty() || key_file.is_none()).then_some(password),
        key_file,
    }
}

fn field_label(text: &'static str, cx: &App) -> gpui::Div {
    div()
        .w(px(LABEL_WIDTH))
        .flex_none()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// The password row of the unlock screen and of the cover.
pub(crate) fn password_row(input: &Entity<InputState>, cx: &App) -> gpui::Div {
    h_flex()
        .gap_2()
        .items_center()
        .child(field_label("Password", cx))
        .child(div().flex_1().child(Input::new(input).aria_label("Password")))
}

/// The key file row of the unlock screen and of the cover. It shows the file's name only.
pub(crate) fn key_file_row(
    key_file: Option<&PathBuf>,
    busy: bool,
    clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    choose: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let has_key_file = key_file.is_some();
    let name = key_file.map_or_else(
        || "none".into(),
        |p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        },
    );
    h_flex()
        .gap_2()
        .items_center()
        .child(field_label("Key file", cx))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .text_sm()
                .text_color(if has_key_file { foreground } else { muted })
                .child(icon_sm(Ph::File, muted))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().child(name)),
        )
        .when(has_key_file, |el| {
            el.child(
                Button::new("clear-key-file")
                    .accessibility_label("Clear key file")
                    .ghost()
                    .icon(icon(Ph::X))
                    .label("Clear")
                    .disabled(busy)
                    .on_click(clear),
            )
        })
        .child(
            Button::new("choose-key-file")
                .accessibility_label("Choose key file")
                .icon(icon(Ph::File))
                .label("Choose…")
                .disabled(busy)
                .on_click(choose),
        )
}

pub enum UnlockEvent {
    /// A vault was unlocked or created; take it with [`UnlockView::take_service`].
    Unlocked,
}

/// What the card is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unlock,
    NewVault,
}

/// Everything needed to create a vault, checked.
pub struct NewVaultPlan {
    pub path: PathBuf,
    pub name: String,
    pub credentials: Credentials,
}

impl std::fmt::Debug for NewVaultPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewVaultPlan")
            .field("path", &self.path)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
/// Check the new-vault form and turn it into a plan, or say what is wrong. A path without an
/// extension gets `.kdbx`; an empty name falls back to the file name. An existing file is
/// refused here as well as in the core, so the user hears about it before the slow key setup.
/// Report the result of [key validation](crate::key_form::validate_new_key) last.
pub fn plan_new_vault(
    file: &str,
    name: &str,
    credentials: Result<Credentials, String>,
) -> Result<NewVaultPlan, String> {
    let file = file.trim();
    if file.is_empty() {
        return Err("Choose where to save the vault.".into());
    }
    let mut path = PathBuf::from(file);
    if path.extension().is_none() {
        path.set_extension("kdbx");
    }
    if path.file_stem().is_none() {
        return Err("Enter a file name for the vault.".into());
    }
    if path.parent().is_some_and(|p| !p.as_os_str().is_empty() && !p.is_dir()) {
        return Err("The folder for the vault doesn't exist.".into());
    }
    if path.exists() {
        return Err(
            "A file with that name already exists. OxideVault never overwrites a file; choose another name.".into(),
        );
    }
    let name = name.trim();
    let name = if name.is_empty() {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        name.to_string()
    };
    Ok(NewVaultPlan {
        path,
        name,
        credentials: credentials?,
    })
}

pub struct UnlockView {
    mode: Mode,
    path_input: Entity<InputState>,
    password_input: Entity<InputState>,
    key_file: Option<PathBuf>,
    new_file_input: Entity<InputState>,
    new_name_input: Entity<InputState>,
    key_form: Entity<KeyForm>,
    error: Option<SharedString>,
    busy: Option<&'static str>,
    service: Option<VaultService>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<UnlockEvent> for UnlockView {}

#[derive(Clone, Copy)]
enum Pick {
    Vault,
    KeyFile,
    NewFile,
}

impl UnlockView {
    /// `initial_path` wins over the remembered vault.
    pub fn new(initial_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::load();
        let from_prefs = initial_path.is_none();
        let path = initial_path
            .or(prefs.last_vault)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Only offer the remembered key file together with the remembered vault.
        let key_file = if from_prefs {
            prefs.last_key_file.filter(|p| p.exists())
        } else {
            None
        };

        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("/path/to/vault.kdbx")
                .default_value(path)
        });
        let password_input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Master password"));
        let new_file_input = cx.new(|cx| InputState::new(window, cx).placeholder("Passwords.kdbx"));
        let new_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Shown in the window title"));
        let key_form = cx.new(|cx| KeyForm::new(window, cx));
        let on_enter = |this: &mut Self,
                        _: &Entity<InputState>,
                        event: &InputEvent,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit(window, cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&password_input, window, on_enter),
            cx.subscribe_in(&path_input, window, on_enter),
            cx.subscribe_in(&new_file_input, window, on_enter),
            cx.subscribe_in(&new_name_input, window, on_enter),
            cx.subscribe_in(&key_form, window, |this, _, _: &KeyFormEvent, window, cx| {
                this.submit(window, cx);
            }),
        ];
        password_input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            mode: Mode::Unlock,
            path_input,
            password_input,
            key_file,
            new_file_input,
            new_name_input,
            key_form,
            error: None,
            busy: None,
            service: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn take_service(&mut self) -> Option<VaultService> {
        self.service.take()
    }

    pub fn status(&self) -> Option<SharedString> {
        self.busy.map(Into::into)
    }

    /// The error shown on the card, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// True while the card shows the new-vault form.
    pub fn is_new_vault(&self) -> bool {
        self.mode == Mode::NewVault
    }

    pub(crate) fn focus_primary_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match self.mode {
            Mode::Unlock => &self.password_input,
            Mode::NewVault => &self.new_file_input,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The new-master-key form of the new-vault card. Used by headless tests.
    #[doc(hidden)]
    pub fn key_form(&self) -> Entity<KeyForm> {
        self.key_form.clone()
    }

    /// Fill the file and name boxes of the new-vault form, as typing would. Used by headless
    /// tests.
    #[doc(hidden)]
    pub fn set_new_vault_fields(&mut self, file: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (file, name) = (file.to_string(), name.to_string());
        self.new_file_input.update(cx, |i, cx| i.set_value(file, window, cx));
        self.new_name_input.update(cx, |i, cx| i.set_value(name, window, cx));
    }

    /// Show the new-vault form.
    pub fn begin_new_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.mode = Mode::NewVault;
        self.error = None;
        self.new_file_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Go back to the unlock form.
    pub fn back_to_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.mode = Mode::Unlock;
        self.error = None;
        self.key_form.update(cx, |form, cx| form.clear(window, cx));
        self.password_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Enter: unlock or create, whichever the card is for.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Unlock => self.unlock(window, cx),
            Mode::NewVault => self.create(window, cx),
        }
    }

    fn pick(&mut self, what: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Pick::NewFile => return self.pick_new_file(window, cx),
            Pick::Vault if self.mode != Mode::Unlock => return,
            Pick::Vault | Pick::KeyFile => {}
        }
        let prompt = match what {
            Pick::KeyFile => "Choose Key File",
            _ => "Open Vault",
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else { return };
            let Some(path) = paths.pop() else { return };
            this.update_in(cx, |this, window, cx| {
                match what {
                    Pick::Vault => {
                        let text = path.to_string_lossy().into_owned();
                        this.path_input
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        this.password_input.update(cx, |input, cx| input.focus(window, cx));
                    }
                    Pick::KeyFile => this.key_file = Some(path),
                    Pick::NewFile => {}
                }
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The save dialog for the new vault's file.
    fn pick_new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .map(|home| home.join("Documents"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let target = cx.prompt_for_new_path(&dir, Some("Passwords.kdbx"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            this.update_in(cx, |this, window, cx| {
                let text = path.to_string_lossy().into_owned();
                this.new_file_input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    pub fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let path = PathBuf::from(self.path_input.read(cx).value().trim());
        if path.as_os_str().is_empty() {
            self.error = Some("Choose a vault file.".into());
            cx.notify();
            return;
        }
        let key_file = self.key_file.clone();
        let credentials = typed_credentials(&self.password_input, key_file.clone(), cx);
        self.busy = Some("Unlocking…");
        self.error = None;
        cx.notify();

        let task = cx.background_spawn({
            let path = path.clone();
            async move { VaultService::unlock(&path, credentials) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| this.finish(result, key_file, window, cx))
                .ok();
        })
        .detach();
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
    /// Create the vault from the new-vault form (key derivation runs in the background).
    pub fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let plan = plan_new_vault(
            self.new_file_input.read(cx).value().as_ref(),
            self.new_name_input.read(cx).value().as_ref(),
            self.key_form.read(cx).credentials(cx),
        );
        let plan = match plan {
            Ok(plan) => plan,
            Err(message) => {
                self.error = Some(message.into());
                cx.notify();
                return;
            }
        };
        self.busy = Some("Creating the vault…");
        self.error = None;
        cx.notify();

        let key_file = plan.credentials.key_file.clone();
        let task = cx.background_spawn(async move { VaultService::create(&plan.path, plan.credentials, &plan.name) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| this.finish_create(result, key_file, window, cx))
                .ok();
        })
        .detach();
    }

    fn finish_create(
        &mut self,
        result: Result<VaultService, VaultError>,
        key_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        match result {
            Ok(service) => {
                // Never keep the new password in the form.
                self.key_form.update(cx, |form, cx| form.clear(window, cx));
                Prefs {
                    last_vault: Some(service.path().to_path_buf()),
                    last_key_file: key_file,
                    ..Prefs::load()
                }
                .save();
                self.service = Some(service);
                self.mode = Mode::Unlock;
                cx.emit(UnlockEvent::Unlocked);
            }
            Err(err) => self.error = Some(err.to_string().into()),
        }
        cx.notify();
    }

    fn finish(
        &mut self,
        result: Result<VaultService, UnlockError>,
        key_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        // Never keep the master password in the text field.
        self.password_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        match result {
            Ok(service) => {
                Prefs {
                    last_vault: Some(service.path().to_path_buf()),
                    last_key_file: key_file,
                    ..Prefs::load()
                }
                .save();
                self.service = Some(service);
                cx.emit(UnlockEvent::Unlocked);
            }
            Err(err) => {
                self.error = Some(err.to_string().into());
                self.password_input.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }
}

impl UnlockView {
    fn unlock_form(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let busy = self.busy.is_some();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(field_label("Vault", cx))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.path_input).aria_label("Vault file")),
                    )
                    .child(
                        Button::new("choose-vault")
                            .accessibility_label("Choose vault file")
                            .icon(icon(Ph::FolderOpen))
                            .label("Choose…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.pick(Pick::Vault, window, cx))),
                    ),
            )
            .child(password_row(&self.password_input, cx))
            .child(key_file_row(
                self.key_file.as_ref(),
                busy,
                cx.listener(|this, _, _, cx| {
                    this.key_file = None;
                    cx.notify();
                }),
                cx.listener(|this, _, window, cx| this.pick(Pick::KeyFile, window, cx)),
                cx,
            ))
            .into_any_element()
    }

    fn new_vault_form(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let busy = self.busy.is_some();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(field_label("File", cx))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.new_file_input).aria_label("New vault file")),
                    )
                    .child(
                        Button::new("choose-new-file")
                            .accessibility_label("Choose new vault file")
                            .icon(icon(Ph::FolderOpen))
                            .label("Choose…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.pick(Pick::NewFile, window, cx))),
                    ),
            )
            .child(
                h_flex().gap_2().items_center().child(field_label("Name", cx)).child(
                    div()
                        .flex_1()
                        .child(Input::new(&self.new_name_input).aria_label("Vault name")),
                ),
            )
            .child(self.key_form.clone())
            .into_any_element()
    }
}

impl Render for UnlockView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let creating = self.mode == Mode::NewVault;
        let busy = self.busy.is_some();
        let form = if creating {
            self.new_vault_form(cx)
        } else {
            self.unlock_form(cx)
        };

        let theme = cx.theme();
        let (border, card_bg, page_bg, danger, muted) = (
            theme.border,
            theme.popover,
            theme.sidebar,
            theme.danger,
            theme.muted_foreground,
        );
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(page_bg)
            .on_action(cx.listener(|this, _: &OpenVault, window, cx| this.pick(Pick::Vault, window, cx)))
            .child(
                v_flex()
                    .id("unlock-card")
                    .w(px(520.))
                    .p_8()
                    .gap_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .shadow_lg()
                    .child(
                        v_flex()
                            .items_center()
                            .gap_2()
                            .child(brand_tile(56.))
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("OxideVault"),
                            )
                            .child(hint(
                                if creating {
                                    "Create a new vault"
                                } else {
                                    "Unlock your vault"
                                },
                                cx,
                            )),
                    )
                    .child(form)
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            h_flex()
                                .gap_2()
                                .items_start()
                                .text_sm()
                                .text_color(danger)
                                .child(icon_sm(Ph::Warning, danger))
                                .child(div().flex_1().min_w_0().child(e)),
                        )
                    })
                    .child(if creating {
                        v_flex()
                            .gap_2()
                            .child(
                                Button::new("create-vault")
                                    .primary()
                                    .large()
                                    .icon(icon(Ph::Plus))
                                    .label(if busy { "Creating…" } else { "Create vault" })
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                            )
                            .child(
                                Button::new("back-to-unlock")
                                    .ghost()
                                    .icon(icon(Ph::LockOpen))
                                    .label("I already have a vault")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.back_to_unlock(window, cx))),
                            )
                    } else {
                        v_flex()
                            .gap_2()
                            .child(
                                Button::new("unlock")
                                    .primary()
                                    .large()
                                    .icon(icon(Ph::LockOpen))
                                    .label(if busy { "Unlocking…" } else { "Unlock" })
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                            )
                            .child(
                                Button::new("new-vault")
                                    .ghost()
                                    .icon(icon(Ph::Plus))
                                    .label("New vault…")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.begin_new_vault(window, cx))),
                            )
                    }),
            )
            .child(
                div()
                    .pt_4()
                    .text_xs()
                    .text_color(muted)
                    .child("Opens and writes KeePass 2.x (KDBX) vaults"),
            )
    }
}
