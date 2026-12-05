//! Unlock screen: choose a vault, enter a password and/or pick a key file.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-1] [FR-2] [DES-UI]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Credentials, SecretString, UnlockError, VaultService};

use crate::actions::OpenVault;
use crate::icons::{Ph, icon};
use crate::prefs::Prefs;
use crate::theme::{icon_sm, icon_tile};

pub enum UnlockEvent {
    /// A vault was unlocked; take it with [`UnlockView::take_service`].
    Unlocked,
}

pub struct UnlockView {
    path_input: Entity<InputState>,
    password_input: Entity<InputState>,
    key_file: Option<PathBuf>,
    error: Option<SharedString>,
    busy: bool,
    service: Option<VaultService>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<UnlockEvent> for UnlockView {}

#[derive(Clone, Copy)]
enum Pick {
    Vault,
    KeyFile,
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
        let on_enter = |this: &mut Self,
                        _: &Entity<InputState>,
                        event: &InputEvent,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.unlock(window, cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&password_input, window, on_enter),
            cx.subscribe_in(&path_input, window, on_enter),
        ];
        password_input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            path_input,
            password_input,
            key_file,
            error: None,
            busy: false,
            service: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn take_service(&mut self) -> Option<VaultService> {
        self.service.take()
    }

    pub fn status(&self) -> Option<SharedString> {
        self.busy.then(|| "Unlocking…".into())
    }

    fn pick(&mut self, what: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = match what {
            Pick::Vault => "Open Vault",
            Pick::KeyFile => "Choose Key File",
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
                }
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let path = PathBuf::from(self.path_input.read(cx).value().trim());
        if path.as_os_str().is_empty() {
            self.error = Some("Choose a vault file.".into());
            cx.notify();
            return;
        }
        let password = self.password_input.read(cx).value().to_string();
        let key_file = self.key_file.clone();
        // An empty password box with a key file means "key file only".
        let password = (!password.is_empty() || key_file.is_none()).then(|| SecretString::new(password));
        let credentials = Credentials {
            password,
            key_file: key_file.clone(),
        };
        self.busy = true;
        self.error = None;
        cx.notify();

        let task = cx.background_spawn({
            let path = path.clone();
            async move { VaultService::unlock(&path, credentials) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| this.finish(result, path, key_file, window, cx))
                .ok();
        })
        .detach();
    }

    fn finish(
        &mut self,
        result: Result<VaultService, UnlockError>,
        path: PathBuf,
        key_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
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
                let _ = path;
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

impl Render for UnlockView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = |text: &'static str| {
            div()
                .w(px(72.))
                .flex_none()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let key_file_name = self
            .key_file
            .as_ref()
            .map(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .unwrap_or_else(|| "none".into());
        let has_key_file = self.key_file.is_some();
        let busy = self.busy;

        let theme = cx.theme();
        let (border, bg, danger, muted) = (theme.border, theme.popover, theme.danger, theme.muted_foreground);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .on_action(cx.listener(|this, _: &OpenVault, window, cx| this.pick(Pick::Vault, window, cx)))
            .child(
                v_flex()
                    .w(px(520.))
                    .p_6()
                    .gap_4()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .shadow_md()
                    .child(
                        v_flex()
                            .items_center()
                            .gap_2()
                            .pb_2()
                            .child(icon_tile(Ph::Vault, 56., cx))
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("OxideVault"),
                            )
                            .child(div().text_sm().text_color(muted).child("Unlock your vault")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(label("Vault"))
                            .child(div().flex_1().child(Input::new(&self.path_input)))
                            .child(
                                Button::new("choose-vault")
                                    .icon(icon(Ph::FolderOpen))
                                    .label("Choose…")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.pick(Pick::Vault, window, cx))),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(label("Password"))
                            .child(div().flex_1().child(Input::new(&self.password_input))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(label("Key file"))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .items_center()
                                    .text_sm()
                                    .text_color(if has_key_file { cx.theme().foreground } else { muted })
                                    .child(icon_sm(Ph::File, muted))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(key_file_name),
                                    ),
                            )
                            .when(has_key_file, |el| {
                                el.child(
                                    Button::new("clear-key-file")
                                        .ghost()
                                        .icon(icon(Ph::X))
                                        .label("Clear")
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.key_file = None;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("choose-key-file")
                                    .icon(icon(Ph::File))
                                    .label("Choose…")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| this.pick(Pick::KeyFile, window, cx))),
                            ),
                    )
                    .child(
                        Button::new("unlock")
                            .primary()
                            .large()
                            .icon(icon(Ph::LockOpen))
                            .label(if busy { "Unlocking…" } else { "Unlock" })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                    )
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
                    }),
            )
    }
}
