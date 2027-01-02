//! The "new master key" form shared by the new-vault screen and the change-master-key dialog:
//! a password with confirmation and reveal, and an optional key file.
//!
//! The form only builds [`Credentials`]; whoever owns it decides what to do with them and wipes
//! the password fields afterwards with [`KeyForm::clear`].
//!
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]

use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Credentials, SecretString};

use crate::icons::{Ph, icon};
use crate::session::Session;
use crate::theme::{hint, icon_button, icon_sm};

const LABEL_WIDTH: f32 = 88.;

/// Enter was pressed in one of the password fields.
pub enum KeyFormEvent {
    Submit,
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
/// Turn what the user typed into credentials, or say what is wrong. Messages never contain the
/// password.
pub fn validate_new_key(password: &str, confirm: &str, key_file: Option<&Path>) -> Result<Credentials, String> {
    if password.is_empty() && key_file.is_none() {
        return Err("Enter a password, choose a key file, or both.".into());
    }
    if password != confirm {
        return Err("The two passwords don't match.".into());
    }
    if let Some(file) = key_file
        && !file.is_file()
    {
        return Err("The key file can't be found.".into());
    }
    Ok(Credentials {
        password: (!password.is_empty()).then(|| SecretString::new(password.to_string())),
        key_file: key_file.map(Path::to_path_buf),
    })
}

pub struct KeyForm {
    password: Entity<InputState>,
    confirm: Entity<InputState>,
    reveal: bool,
    key_file: Option<PathBuf>,
    /// The open vault this form changes. `None` on the new-vault screen.
    session: Option<Entity<Session>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<KeyFormEvent> for KeyForm {}

impl KeyForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("New master password")
        });
        let confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Repeat the password")
        });
        let on_enter =
            |_: &mut Self, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    cx.emit(KeyFormEvent::Submit);
                }
            };
        let subscriptions = vec![
            cx.subscribe_in(&password, window, on_enter),
            cx.subscribe_in(&confirm, window, on_enter),
        ];
        Self {
            password,
            confirm,
            reveal: false,
            key_file: None,
            session: None,
            _subscriptions: subscriptions,
        }
    }

    /// A form that changes the master key of an open vault.
    pub(crate) fn for_session(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            session: Some(session),
            ..Self::new(window, cx)
        }
    }

    // @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
    // @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
    /// Credentials from the form, or a message for the user.
    pub fn credentials(&self, cx: &gpui::App) -> Result<Credentials, String> {
        validate_new_key(
            self.password.read(cx).value().as_ref(),
            self.confirm.read(cx).value().as_ref(),
            self.key_file.as_deref(),
        )
    }

    /// Wipe both password fields (and hide them again).
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.password, &self.confirm] {
            input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.set_masked(true, window, cx);
            });
        }
        self.reveal = false;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.password.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Type into the password fields, as the user would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_passwords(&mut self, password: &str, confirm: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (password, confirm) = (password.to_string(), confirm.to_string());
        self.password.update(cx, |i, cx| i.set_value(password, window, cx));
        self.confirm.update(cx, |i, cx| i.set_value(confirm, window, cx));
    }

    /// Choose a key file, as the file dialog would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_key_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.key_file = path;
        cx.notify();
    }

    /// The chosen key file. Used by headless tests.
    #[doc(hidden)]
    pub fn key_file(&self) -> Option<&Path> {
        self.key_file.as_deref()
    }

    /// True while both password fields are empty and no key file is chosen.
    pub fn is_blank(&self, cx: &gpui::App) -> bool {
        self.password.read(cx).value().is_empty() && self.confirm.read(cx).value().is_empty() && self.key_file.is_none()
    }

    fn pick_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Key File".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else { return };
            let Some(path) = paths.pop() else { return };
            this.update(cx, |this, cx| {
                // The file picker can outlast the idle time. The form stays as it was left.
                if this.session.as_ref().is_some_and(|s| s.read(cx).is_covered()) {
                    return;
                }
                this.key_file = Some(path);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn toggle_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal = !self.reveal;
        let masked = !self.reveal;
        for input in [&self.password, &self.confirm] {
            input.update(cx, |input, cx| input.set_masked(masked, window, cx));
        }
        cx.notify();
    }
}

impl Render for KeyForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let label = |text: &'static str| {
            div()
                .w(px(LABEL_WIDTH))
                .flex_none()
                .text_sm()
                .text_color(muted)
                .child(text)
        };
        let key_file_name = self
            .key_file
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let has_key_file = key_file_name.is_some();
        let foreground = cx.theme().foreground;

        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(label("Password"))
                    .child(div().flex_1().child(Input::new(&self.password).aria_label("New password")))
                    .child(
                        icon_button(
                            "key-reveal",
                            if self.reveal { Ph::EyeSlash } else { Ph::Eye },
                            if self.reveal { "Hide passwords" } else { "Show passwords" },
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_reveal(window, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(label("Confirm"))
                    .child(div().flex_1().child(Input::new(&self.confirm).aria_label("Confirm password")))
                    // Same width as the reveal button above, so the two boxes line up.
                    .child(div().w(px(28.)).flex_none()),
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
                            .text_color(if has_key_file { foreground } else { muted })
                            .child(icon_sm(Ph::File, muted))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(key_file_name.unwrap_or_else(|| "optional".into())),
                            ),
                    )
                    .when(has_key_file, |row| {
                        row.child(
                            Button::new("key-file-clear").accessibility_label("Clear key file")
                                .ghost()
                                .small()
                                .icon(icon(Ph::X))
                                .label("Clear")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.key_file = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        div().debug_selector(|| "key-file-choose".into()).child(
                            Button::new("key-file-choose").accessibility_label("Choose key file")
                                .small()
                                .icon(icon(Ph::File))
                                .label("Choose…")
                                .on_click(cx.listener(|this, _, window, cx| this.pick_key_file(window, cx))),
                        ),
                    ),
            )
            .child(hint(
                "There is no way to recover a forgotten master key, so keep a copy of the password and key file somewhere safe.",
                cx,
            ))
    }
}
