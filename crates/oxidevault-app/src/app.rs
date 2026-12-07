//! Root view: switches between the unlock screen and the unlocked shell, and owns the status
//! line and the idle auto-lock.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [DES-ARCH] [DES-UI]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};

use crate::actions::About;
use crate::icons::{Ph, icon};
use crate::idle::{Activity, IDLE_CHECK_EVERY};
use crate::session::{Session, SessionEvent, Undo};
use crate::shell::Shell;
use crate::unlock::{UnlockEvent, UnlockView};

enum Screen {
    Locked(Entity<UnlockView>),
    Unlocked {
        session: Entity<Session>,
        shell: Entity<Shell>,
    },
}

pub struct OxideVault {
    screen: Screen,
    /// Message carried across a screen change, e.g. "Locked."
    notice: Option<SharedString>,
    activity: Activity,
    _subscriptions: Vec<Subscription>,
}

impl OxideVault {
    pub fn new(initial_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            screen: Screen::Locked(cx.new(|cx| UnlockView::new(initial_path, window, cx))),
            notice: None,
            activity: Activity::default(),
            _subscriptions: Vec::new(),
        };
        this.watch_screen(window, cx);
        this.start_idle_watch(window, cx);
        this
    }

    /// The unlock screen, when locked. Used by tests.
    #[doc(hidden)]
    pub fn unlock_view(&self) -> Option<Entity<UnlockView>> {
        match &self.screen {
            Screen::Locked(view) => Some(view.clone()),
            Screen::Unlocked { .. } => None,
        }
    }

    /// The shell, when unlocked. Used by tests.
    pub fn shell(&self) -> Option<Entity<Shell>> {
        match &self.screen {
            Screen::Unlocked { shell, .. } => Some(shell.clone()),
            Screen::Locked(_) => None,
        }
    }

    /// The session, when unlocked. Used by tests.
    pub fn session(&self) -> Option<Entity<Session>> {
        match &self.screen {
            Screen::Unlocked { session, .. } => Some(session.clone()),
            Screen::Locked(_) => None,
        }
    }

    fn watch_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subscriptions = match &self.screen {
            Screen::Locked(view) => vec![
                cx.subscribe_in(view, window, |this, view, _: &UnlockEvent, window, cx| {
                    let Some(service) = view.update(cx, |view, _| view.take_service()) else {
                        return;
                    };
                    let session = cx.new(|cx| Session::new(service, cx));
                    let shell = cx.new(|cx| Shell::new(session.clone(), window, cx));
                    this.screen = Screen::Unlocked { session, shell };
                    this.notice = None;
                    this.activity.touch();
                    this.watch_screen(window, cx);
                    cx.notify();
                }),
                cx.observe(view, |_, _, cx| cx.notify()),
            ],
            Screen::Unlocked { session, .. } => vec![
                cx.subscribe_in(session, window, |this, _, event: &SessionEvent, window, cx| {
                    // Dropping the session and shell drops every decrypted copy the UI held.
                    let path = match event {
                        SessionEvent::Locked => None,
                        SessionEvent::SwitchTo(path) => Some(path.clone()),
                    };
                    this.screen = Screen::Locked(cx.new(|cx| UnlockView::new(path, window, cx)));
                    this.notice.get_or_insert("Locked.".into());
                    this.watch_screen(window, cx);
                    cx.notify();
                }),
                cx.observe(session, |_, _, cx| cx.notify()),
            ],
        };
    }

    fn start_idle_watch(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_CHECK_EVERY).await;
                let alive = this.update(cx, OxideVault::check_idle).is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn check_idle(&mut self, cx: &mut Context<Self>) {
        let Screen::Unlocked { session, shell } = &self.screen else {
            return;
        };
        if !self.activity.is_idle() || session.read(cx).is_busy() {
            return;
        }
        if shell.read(cx).has_unsaved(cx) {
            // Don't throw away edits; ask the user to save or lock.
            session.update(cx, |s, cx| {
                s.set_status("Idle with unsaved changes: save or lock now.", cx);
            });
        } else {
            self.notice = Some("Locked after 5 minutes idle.".into());
            session.update(cx, super::session::Session::lock);
        }
    }

    /// The session, if it has something to undo.
    fn undo_session(&self, cx: &Context<Self>) -> Option<Entity<Session>> {
        match &self.screen {
            Screen::Unlocked { session, .. } if session.read(cx).undo.is_some() => Some(session.clone()),
            _ => None,
        }
    }

    fn status(&self, cx: &Context<Self>) -> SharedString {
        let current = match &self.screen {
            Screen::Locked(view) => view.read(cx).status(),
            Screen::Unlocked { session, .. } => session.read(cx).status.clone(),
        };
        current
            .or_else(|| self.notice.clone())
            .unwrap_or_else(|| "OxideVault".into())
    }
}

fn build_label() -> SharedString {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("OV_BUILD_ID") {
        Some(id) => format!("v{version} · build {id}").into(),
        None => concat!("v", env!("CARGO_PKG_VERSION")).into(),
    }
}

fn show_about(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, _| {
        dialog.title("About OxideVault").child(
            v_flex()
                .debug_selector(|| "about-content".into())
                .gap_3()
                .child(build_label())
                .child("Created by Richard Sentino. Built with Rust and GPUI using the AgenticFlowX development workflow.")
                .child(
                    v_flex()
                        .gap_1()
                        .child("Acknowledgements")
                        .child(
                            "Thanks to Dominik Reichl and KeePass for the KDBX format, and to the KeePassXC contributors for their interoperability reference. \
                             Thanks also to the maintainers of the keepass Rust crate, gpui-component and Phosphor Icons.",
                        ),
                ),
        )
    });
}

impl Render for OxideVault {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Closing the editor or a dialog drops the focused element. With nothing focused, actions
        // have no dispatch path: shortcuts stop working and the menu bar greys out. While a vault
        // is open, fall back to the shell itself.
        if let Screen::Unlocked { shell, .. } = &self.screen
            && window.focused(cx).is_none()
        {
            let handle = shell.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
        let body = match &self.screen {
            Screen::Locked(view) => view.clone().into_any_element(),
            Screen::Unlocked { shell, .. } => shell.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(|_: &About, window, cx| show_about(window, cx))
            .capture_key_down(cx.listener(|this, _, _, _| this.activity.touch()))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.activity.touch()))
            .child(div().flex_1().min_h_0().child(body))
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().sidebar)
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(self.status(cx)),
                    )
                    .when_some(self.shell(), |el, shell| {
                        el.child(
                            div().debug_selector(|| "footer-health".into()).child(
                                Button::new("footer-health")
                                    .ghost()
                                    .xsmall()
                                    .icon(icon(Ph::ShieldCheck))
                                    .label("Health")
                                    .on_click(move |_, _, cx| shell.update(cx, Shell::vault_health)),
                            ),
                        )
                    })
                    .child(
                        div().debug_selector(|| "footer-about".into()).child(
                            Button::new("about")
                                .ghost()
                                .xsmall()
                                .label("About")
                                .on_click(|_, window, cx| show_about(window, cx)),
                        ),
                    )
                    .child(div().flex_none().text_xs().child(build_label()))
                    .when_some(self.undo_session(cx), |el, session| {
                        let label = session.read(cx).undo.as_ref().map_or("Undo", Undo::label);
                        el.child(
                            Button::new("undo")
                                .ghost()
                                .xsmall()
                                .icon(icon(Ph::ArrowCounterClockwise))
                                .label(label)
                                .on_click(move |_, _, cx| {
                                    session.update(cx, super::session::Session::undo);
                                }),
                        )
                    }),
            )
    }
}
