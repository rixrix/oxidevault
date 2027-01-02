//! The standalone password generator: a panel over the shell, opened from the palette or the File
//! menu through the action table, with no entry open.
//!
//! The generator code is the one the entry editor uses ([`crate::generator`]): the OS-seeded
//! random source, the look-alike rule and the entropy estimate are unchanged. The strength shown is
//! that entropy estimate, labelled as such: bits from the chosen character sets and the length (or
//! the word count), as if every character were drawn at random.
//!
//! Nothing is stored and there is no history. The generated value lives in a zeroizing string in
//! this panel only; closing the panel, locking, switching vaults and the cover of an idle vault
//! all drop it, and the options go back to their defaults on the next open. A copy goes through
//! [`Session::copy_secret`], so it uses the same clipboard timer and the same countdown as any other
//! copy. The drawn text is a copy held by the text system, which this code cannot wipe.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-5]
//! @see docs/specs/200-desktop-shell/design.md [DES-GEN]
//! @see docs/specs/130-generation-and-totp/spec.md [FR-1]
//! @see docs/specs/130-generation-and-totp/design.md [DES-OVR]

use gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{
    ActiveTheme as _, Disableable as _, FocusTrapElement as _, Selectable as _, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use oxidevault_core::SecretString;

use crate::actions::OpenGenerator;
use crate::generator::{
    self, GeneratorOptions, MAX_LENGTH, MAX_WORDS, MIN_LENGTH, MIN_WORDS, PassphraseOptions, Strength,
};
use crate::icons::{Ph, icon};
use crate::session::{Session, SessionEvent};
use crate::theme::{hint, scrim, strength_meter};

/// What the panel makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Password,
    Passphrase,
}

pub struct GeneratorPanel {
    session: Entity<Session>,
    open: bool,
    kind: Kind,
    options: GeneratorOptions,
    passphrase: PassphraseOptions,
    length: Entity<SliderState>,
    words: Entity<SliderState>,
    /// The latest result. Dropped, and so zeroed, whenever the panel goes away.
    value: Option<SecretString>,
    return_focus: Option<FocusHandle>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

fn slider(min: usize, max: usize, value: usize) -> SliderState {
    SliderState::new()
        .min(min as f32)
        .max(max as f32)
        .step(1.)
        .default_value(value as f32)
}

impl GeneratorPanel {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let options = GeneratorOptions::default();
        let passphrase = PassphraseOptions::default();
        let length = cx.new(|_| slider(MIN_LENGTH, MAX_LENGTH, options.length));
        let words = cx.new(|_| slider(MIN_WORDS, MAX_WORDS, passphrase.words));
        let subscriptions = vec![
            // Every way out of the vault drops the value.
            cx.subscribe(&session, |this, _, _: &SessionEvent, cx| this.reset(cx)),
            cx.observe_in(&session, window, |this, session, window, cx| {
                // A covered vault must not leave a generated value on screen.
                if this.open && session.read(cx).is_covered() {
                    this.reset(cx);
                } else if this.open && session.read(cx).prompt.is_some() {
                    this.close(false, window, cx);
                }
            }),
            cx.subscribe(&length, |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    this.options.length = (value.end().round() as usize).clamp(MIN_LENGTH, MAX_LENGTH);
                    this.regenerate(cx);
                }
            }),
            cx.subscribe(&words, |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    this.passphrase.words = (value.end().round() as usize).clamp(MIN_WORDS, MAX_WORDS);
                    this.regenerate(cx);
                }
            }),
        ];
        Self {
            session,
            open: false,
            kind: Kind::Password,
            options,
            passphrase,
            length,
            words,
            value: None,
            return_focus: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The options in use. Used by tests.
    #[doc(hidden)]
    pub fn options(&self) -> GeneratorOptions {
        self.options
    }

    /// The generated text, if any. Used by tests, which assert that it is gone after a close.
    #[doc(hidden)]
    pub fn value(&self) -> Option<String> {
        self.value.as_ref().map(|value| value.to_string())
    }

    /// The strength line the panel shows, or `None` when no character set is chosen.
    #[doc(hidden)]
    pub fn strength_line(&self) -> Option<String> {
        self.estimate()
            .map(|(strength, bits, detail)| format!("{} · about {bits:.0} bits · {detail}", strength.label()))
    }

    fn estimate(&self) -> Option<(Strength, f64, String)> {
        let (bits, detail) = match self.kind {
            Kind::Password => (
                self.options.entropy_bits()?,
                format!("{} characters", self.options.length),
            ),
            Kind::Passphrase => (
                self.passphrase.entropy_bits(),
                format!("{} words", self.passphrase.words),
            ),
        };
        Some((Strength::from_bits(bits), bits, detail))
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-5]
    // @see docs/specs/200-desktop-shell/design.md [DES-GEN]
    /// Open the panel with fresh defaults and a first value, unless the vault is locked, covered
    /// or showing a dialog.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        {
            let session = self.session.read(cx);
            if session.prompt.is_some() || session.tree.is_none() || session.is_covered() {
                return;
            }
        }
        if window.has_active_dialog(cx) {
            return;
        }
        self.return_focus = window.focused(cx);
        self.kind = Kind::Password;
        self.options = GeneratorOptions::default();
        self.passphrase = PassphraseOptions::default();
        let (length, words) = (self.options.length as f32, self.passphrase.words as f32);
        self.length.update(cx, |state, cx| state.set_value(length, window, cx));
        self.words.update(cx, |state, cx| state.set_value(words, window, cx));
        self.open = true;
        self.regenerate(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(true, window, cx);
        } else {
            self.open(window, cx);
        }
    }

    /// Close and drop the value. With `restore`, keyboard focus goes back to where it was; the
    /// shell takes it if that place is gone.
    pub fn close(&mut self, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.return_focus.take();
        self.reset(cx);
        if restore && let Some(handle) = back {
            window.focus(&handle, cx);
        }
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-5]
    // @see docs/specs/200-desktop-shell/design.md [DES-GEN]
    /// Drop the value and close, without touching focus.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.value = None;
        self.return_focus = None;
        cx.notify();
    }

    // @see docs/specs/200-desktop-shell/spec.md [FR-5]
    // @see docs/specs/200-desktop-shell/design.md [DES-GEN]
    /// Make a new value from the current options.
    pub fn regenerate(&mut self, cx: &mut Context<Self>) {
        self.value = match self.kind {
            Kind::Password => generator::generate(&self.options),
            Kind::Passphrase => Some(generator::generate_passphrase(&self.passphrase)),
        }
        .map(SecretString::new);
        cx.notify();
    }

    /// Choose password or passphrase.
    pub fn set_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.regenerate(cx);
    }

    /// Change the character sets, as the check boxes do. Used by tests.
    #[doc(hidden)]
    pub fn set_options(&mut self, edit: impl FnOnce(&mut GeneratorOptions), cx: &mut Context<Self>) {
        edit(&mut self.options);
        self.regenerate(cx);
    }

    /// Move the length slider to `length`, as a drag or a key would. Used by tests.
    #[doc(hidden)]
    pub fn set_length(&mut self, length: usize, window: &mut Window, cx: &mut Context<Self>) {
        let length = length.clamp(MIN_LENGTH, MAX_LENGTH);
        self.length.update(cx, |state, cx| {
            state.set_value(length as f32, window, cx);
            cx.emit(SliderEvent::Change(gpui_component::slider::SliderValue::Single(
                length as f32,
            )));
        });
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    /// Copy the value through the session's clipboard timer. The panel stays open.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(value) = self.value.as_ref().map(|value| value.to_string()) else {
            return;
        };
        let label = match self.kind {
            Kind::Password => "Generated password",
            Kind::Passphrase => "Generated passphrase",
        };
        self.session
            .update(cx, |session, cx| session.copy_secret(value, label, cx));
    }
}

impl Render for GeneratorPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let (mono, popover, border, muted) = (
            theme.mono_font_family.clone(),
            theme.popover,
            theme.border,
            theme.muted_foreground,
        );
        let overlay = scrim(cx);
        let me = cx.entity();
        let options = self.options;
        let check = |id: &'static str, label: &'static str, on: bool, set: fn(&mut GeneratorOptions, bool)| {
            let me = me.clone();
            Checkbox::new(id)
                .label(label)
                .checked(on)
                .on_click(move |checked, _, cx| {
                    let checked = *checked;
                    me.update(cx, |this, cx| this.set_options(|options| set(options, checked), cx));
                })
        };
        let kind = |id: &'static str, label: &'static str, which: Kind| {
            Button::new(id)
                .small()
                .label(label)
                .selected(self.kind == which)
                .on_click(cx.listener(move |this, _, _, cx| this.set_kind(which, cx)))
        };
        let (slider_row, sets) = match self.kind {
            Kind::Password => (
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .w(px(72.))
                            .text_sm()
                            .child(format!("Length {}", self.options.length)),
                    )
                    .child(
                        div().flex_1().child(
                            Slider::new(&self.length)
                                .horizontal()
                                .accessibility_label("Password length"),
                        ),
                    ),
                Some(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(check("generator-lower", "a-z", options.lower, |o, v| o.lower = v))
                        .child(check("generator-upper", "A-Z", options.upper, |o, v| o.upper = v))
                        .child(check("generator-digits", "0-9", options.digits, |o, v| o.digits = v))
                        .child(check("generator-symbols", "!@#", options.symbols, |o, v| o.symbols = v))
                        .child(check(
                            "generator-lookalikes",
                            "No look-alikes (I l 1 | O 0)",
                            options.exclude_lookalikes,
                            |o, v| o.exclude_lookalikes = v,
                        )),
                ),
            ),
            Kind::Passphrase => (
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .w(px(72.))
                            .text_sm()
                            .child(format!("Words {}", self.passphrase.words)),
                    )
                    .child(
                        div().flex_1().child(
                            Slider::new(&self.words)
                                .horizontal()
                                .accessibility_label("Passphrase words"),
                        ),
                    ),
                None,
            ),
        };
        let result = match &self.value {
            Some(value) => div()
                .id("generator-value")
                .debug_selector(|| "generator-value".into())
                .w_full()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .font_family(mono)
                .text_base()
                .child(value.to_string())
                .into_any_element(),
            None => div()
                .debug_selector(|| "generator-value".into())
                .w_full()
                .px_3()
                .py_2()
                .text_sm()
                .text_color(muted)
                .child("Pick at least one kind of character.")
                .into_any_element(),
        };
        let strength = match self.estimate() {
            Some((strength, bits, detail)) => strength_meter(
                strength,
                &format!("{} · about {bits:.0} bits · {detail}", strength.label()),
                cx,
            )
            .debug_selector(|| "generator-strength".into())
            .into_any_element(),
            None => div().into_any_element(),
        };
        div()
            .id("generator")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(72.))
            .bg(overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(true, window, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenGenerator, window, cx| this.close(true, window, cx)))
            .child(
                v_flex()
                    .w(px(520.))
                    .max_w_full()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(popover)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child("Password generator"))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(kind("generator-kind-password", "Password", Kind::Password))
                                    .child(kind("generator-kind-passphrase", "Passphrase", Kind::Passphrase)),
                            ),
                    )
                    .child(result)
                    .child(slider_row)
                    .children(sets)
                    .child(strength)
                    .child(hint(
                        "Strength is estimated from the character sets and the length, as if every character were chosen at random. \
                         Nothing is saved.",
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("generator-regenerate")
                                    .icon(icon(Ph::ArrowsClockwise))
                                    .label("Generate again")
                                    .on_click(cx.listener(|this, _, _, cx| this.regenerate(cx))),
                            )
                            .child(
                                div().debug_selector(|| "generator-copy".into()).child(
                                    Button::new("generator-copy")
                                        .primary()
                                        .icon(icon(Ph::Copy))
                                        .label("Copy")
                                        .accessibility_label("Copy generated password")
                                        .disabled(self.value.is_none())
                                        .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                                ),
                            )
                            .child(
                                div().debug_selector(|| "generator-close".into()).child(
                                    Button::new("generator-close")
                                        .label("Close")
                                        .on_click(cx.listener(|this, _, window, cx| this.close(true, window, cx))),
                                ),
                            ),
                    ),
            )
            .focus_trap("generator-overlay", &self.focus)
            .into_any_element()
    }
}
