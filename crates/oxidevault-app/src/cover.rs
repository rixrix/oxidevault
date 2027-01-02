//! The cover over an idle vault that has unsaved changes. It takes the place of the whole
//! window content and asks for the master key again. The changes stay in the session behind it.
//!
//! The cover draws fixed text, its own two fields and a key file's name. It never reads a title,
//! a field or a status line from the session. It cannot uncover the vault itself: that happens
//! in `Session::check_credentials`, and only for the right credentials.
//!
//! @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3] [NFR-1]
//! @see docs/specs/230-session-safeguards/design.md [DES-COVER]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};

use crate::icons::{Ph, icon};
use crate::session::{CredentialsChecked, Session};
use crate::theme::{brand_tile, hint, icon_sm};
use crate::unlock::{key_file_row, password_row, typed_credentials};

/// The longest wait after a wrong answer.
const LONGEST_DELAY: Duration = Duration::from_secs(30);

/// How long an answer that nobody submits stays in the fields after the last input.
const FORGET_AFTER: Duration = Duration::from_secs(30);

// @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
// @see docs/specs/230-session-safeguards/design.md [DES-COVER]
/// The wait after the given number of wrong answers in a row: 1, 2, 4, 8, 16, then 30 seconds.
fn retry_delay(wrong: u32) -> Duration {
    let doublings = wrong.saturating_sub(1).min(5);
    Duration::from_secs(1 << doublings).min(LONGEST_DELAY)
}

/// The person confirmed twice that the app quits without saving.
pub(crate) struct DiscardAndQuit;

/// How far a request to quit from the cover has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quitting {
    No,
    /// Quit or close was chosen. The changes can be kept by unlocking, or discarded.
    Asked,
    /// Discarding was chosen and needs one more confirmation.
    Confirm,
}

pub struct CoverView {
    session: Entity<Session>,
    password: Entity<InputState>,
    key_file: Option<PathBuf>,
    /// The key file that was offered when the cover came up.
    offered: Option<PathBuf>,
    /// The last answer was wrong. Which part was wrong is not known here.
    refused: bool,
    checking: bool,
    /// The last answer was not looked at, because a running save has the vault.
    busy: bool,
    /// Wrong answers since the cover came up. The view lives as long as the cover, so nothing
    /// the person can open or close starts the count or the wait again.
    wrong: u32,
    wait_until: Option<Instant>,
    quitting: Quitting,
    /// Empties the fields when it is not replaced by newer input first.
    forget: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DiscardAndQuit> for CoverView {}

impl CoverView {
    pub(crate) fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Master password"));
        let subscriptions = vec![
            cx.subscribe_in(
                &password,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    InputEvent::Change => this.forget_later(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &session,
                window,
                |this, _, CredentialsChecked(accepted): &CredentialsChecked, window, cx| {
                    this.finish(*accepted, window, cx);
                },
            ),
        ];
        let key_file = session.read(cx).offered_key_file();
        Self {
            session,
            password,
            offered: key_file.clone(),
            key_file,
            refused: false,
            checking: false,
            busy: false,
            wrong: 0,
            wait_until: None,
            quitting: Quitting::No,
            forget: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn focus_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.password.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Quit or the close button was used. The cover stays and shows what can be done.
    pub(crate) fn ask_quit(&mut self, cx: &mut Context<Self>) {
        if self.quitting == Quitting::No {
            self.quitting = Quitting::Asked;
        }
        cx.notify();
    }

    /// Whole seconds until the next answer is taken, or `None` when one is taken now.
    fn wait_left(&self, cx: &Context<Self>) -> Option<u64> {
        let left = self
            .wait_until?
            .saturating_duration_since(cx.background_executor().now());
        (!left.is_zero()).then(|| left.as_millis().div_ceil(1000) as u64)
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taken = !self.checking && self.wait_left(cx).is_none();
        let credentials = taken.then(|| typed_credentials(&self.password, self.key_file.clone(), cx));
        // Never keep the master password in the text field, also when nothing checks it now.
        self.password.update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(credentials) = credentials {
            self.checking = self
                .session
                .update(cx, |session, cx| session.check_credentials(credentials, cx));
            self.busy = !self.checking;
        }
        cx.notify();
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// The answer changed. Without more input it is forgotten after a while, so a person who
    /// walks away from a half finished answer leaves nothing that opens the vault.
    fn forget_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FORGET_AFTER).await;
            this.update_in(cx, |this, window, cx| {
                this.password.update(cx, |input, cx| input.set_value("", window, cx));
                this.key_file.clone_from(&this.offered);
                cx.notify();
            })
            .ok();
        }));
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    fn finish(&mut self, accepted: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.checking = false;
        self.refused = !accepted;
        if accepted {
            return;
        }
        self.wrong = self.wrong.saturating_add(1);
        self.wait_until = Some(cx.background_executor().now() + retry_delay(self.wrong));
        self.focus_password(window, cx);
        cx.notify();
        // Redraw the time left until it is over.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let waiting = this.update(cx, |this, cx| {
                    cx.notify();
                    this.wait_left(cx).is_some()
                });
                if !waiting.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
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
            this.update_in(cx, |this, window, cx| this.set_key_file(Some(path), window, cx))
                .ok();
        })
        .detach();
    }

    /// Choose a key file, as the file dialog would.
    #[doc(hidden)]
    pub fn set_key_file(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.key_file = path;
        self.forget_later(window, cx);
        cx.notify();
    }

    /// The key file that the cover names now.
    #[doc(hidden)]
    pub fn key_file(&self) -> Option<&Path> {
        self.key_file.as_deref()
    }

    /// Whether the password field is empty.
    #[doc(hidden)]
    pub fn is_blank(&self, cx: &App) -> bool {
        self.password.read(cx).value().is_empty()
    }

    /// The message under the fields, if any.
    #[doc(hidden)]
    pub fn message(&self, cx: &Context<Self>) -> Option<SharedString> {
        if self.busy && self.session.read(cx).is_busy() {
            return Some("The vault is still being saved. Try again in a moment.".into());
        }
        let left = self.wait_left(cx);
        match (self.refused, left) {
            (false, _) => None,
            (true, None) => Some("Wrong password or key file.".into()),
            (true, Some(seconds)) => {
                Some(format!("Wrong password or key file. You can try again in {seconds} s.").into())
            }
        }
    }

    fn set_quitting(&mut self, quitting: Quitting, window: &mut Window, cx: &mut Context<Self>) {
        self.quitting = quitting;
        self.focus_password(window, cx);
        cx.notify();
    }

    fn quit_question(&self, cx: &Context<Self>) -> Option<gpui::Div> {
        let (text, discard) = match self.quitting {
            Quitting::No => return None,
            Quitting::Asked => (
                "Unlock first to save your changes, or quit without them.",
                div().debug_selector(|| "cover-discard".into()).child(
                    Button::new("cover-discard")
                        .label("Discard changes and quit…")
                        .on_click(cx.listener(|this, _, window, cx| this.set_quitting(Quitting::Confirm, window, cx))),
                ),
            ),
            Quitting::Confirm => (
                "Quit and lose your unsaved changes? The vault file stays as it was last saved.",
                div().debug_selector(|| "cover-discard-confirm".into()).child(
                    Button::new("cover-discard-confirm")
                        .danger()
                        .icon(icon(Ph::Trash))
                        .label("Discard and quit")
                        .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                            // The second half of a double click on the button before this one
                            // is no confirmation.
                            if event.click_count() < 2 {
                                cx.emit(DiscardAndQuit);
                            }
                        })),
                ),
            ),
        };
        Some(
            v_flex()
                .debug_selector(|| "cover-quit".into())
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().text_sm().child(text))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(div().debug_selector(|| "cover-stay".into()).child(
                            Button::new("cover-stay").label("Keep my changes").on_click(
                                cx.listener(|this, _, window, cx| this.set_quitting(Quitting::No, window, cx)),
                            ),
                        ))
                        .child(discard),
                ),
        )
    }
}

impl Render for CoverView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, card, page, danger) = (theme.border, theme.popover, theme.sidebar, theme.danger);
        let waiting = self.wait_left(cx).is_some();
        v_flex()
            .debug_selector(|| "cover".into())
            .size_full()
            .items_center()
            .justify_center()
            .bg(page)
            .child(
                v_flex()
                    .id("cover-card")
                    .w(px(520.))
                    .p_8()
                    .gap_5()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(card)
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
                                    .child("Your unsaved changes are kept"),
                            )
                            .child(hint(
                                "The vault was idle, so its content is hidden. Enter your master password, \
                                 key file or both to continue.",
                                cx,
                            ))
                            // Always shown, because it must not tell that there was a change.
                            .child(hint(
                                "If you changed the master key and have not saved yet, enter the new one.",
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_3()
                            .child(password_row(&self.password, cx))
                            .child(key_file_row(
                                self.key_file.as_ref(),
                                self.checking,
                                cx.listener(|this, _, window, cx| this.set_key_file(None, window, cx)),
                                cx.listener(|this, _, window, cx| this.pick_key_file(window, cx)),
                                cx,
                            )),
                    )
                    .when_some(self.message(cx), |el, message| {
                        el.child(
                            h_flex()
                                .debug_selector(|| "cover-error".into())
                                .gap_2()
                                .items_start()
                                .text_sm()
                                .text_color(danger)
                                .child(icon_sm(Ph::Warning, danger))
                                .child(div().flex_1().min_w_0().child(message)),
                        )
                    })
                    .child(
                        div().debug_selector(|| "cover-unlock".into()).child(
                            Button::new("cover-unlock")
                                .primary()
                                .icon(icon(Ph::LockOpen))
                                .label(if self.checking { "Checking…" } else { "Unlock" })
                                .disabled(self.checking || waiting)
                                .w_full()
                                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                        ),
                    )
                    .children(self.quit_question(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_grows_and_stops_at_thirty_seconds() {
        let seconds: Vec<_> = (1..=8).map(|wrong| retry_delay(wrong).as_secs()).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(retry_delay(u32::MAX), LONGEST_DELAY);
    }
}
