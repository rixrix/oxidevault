//! Root view: switches between the unlock screen and the unlocked shell, and owns the status
//! line and the idle auto-lock.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [DES-ARCH] [DES-UI]
//! @see docs/specs/900-sprint/08-security-timers/08-security-timers.md [FR-2] [DES-TIMERS]

use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use crate::actions::About;
use crate::icons::{Ph, icon};
use crate::idle::{Activity, IDLE_CHECK_EVERY};
use crate::session::{Session, SessionEvent, Undo};
use crate::shell::Shell;
use crate::theme::brand_tile;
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
    about_open: bool,
    about_focus: FocusHandle,
    /// Message carried across a screen change, e.g. "Locked."
    notice: Option<SharedString>,
    activity: Activity,
    _subscriptions: Vec<Subscription>,
}

impl OxideVault {
    pub fn new(initial_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            screen: Screen::Locked(cx.new(|cx| UnlockView::new(initial_path, window, cx))),
            about_open: false,
            about_focus: cx.focus_handle(),
            notice: None,
            activity: Activity::new(cx.background_executor().now()),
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
                    this.about_open = false;
                    this.notice = None;
                    this.activity.touch(cx.background_executor().now());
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
                    this.about_open = false;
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
        let minutes = session.read(cx).idle_minutes;
        if !self
            .activity
            .is_idle(cx.background_executor().now(), Duration::from_secs(minutes * 60))
            || session.read(cx).is_busy()
        {
            return;
        }
        if shell.read(cx).has_unsaved(cx) {
            // Don't throw away edits; ask the user to save or lock.
            session.update(cx, |s, cx| {
                s.set_status("Vault still unlocked. Save your changes or lock the vault.", cx);
            });
        } else {
            self.notice = Some("Locked after inactivity.".into());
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

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = true;
        window.focus(&self.about_focus, cx);
        cx.notify();
    }

    fn close_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about_open = false;
        match &self.screen {
            Screen::Locked(view) => view.update(cx, |view, cx| view.focus_primary_input(window, cx)),
            Screen::Unlocked { shell, .. } => {
                let focus = shell.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    fn about_view(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let (border, sidebar, muted) = (theme.border, theme.sidebar, theme.muted_foreground);
        v_flex()
            .size_full()
            .track_focus(&self.about_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_about(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .p_3()
                    .border_b_1()
                    .border_color(border)
                    .child(div().debug_selector(|| "about-back".into()).child(
                        Button::new("about-back")
                            .small()
                            .label("Back")
                            .on_click(cx.listener(|this, _, window, cx| this.close_about(window, cx))),
                    )),
            )
            .child(
                div().id("about-scroll").flex_1().min_h_0().overflow_y_scroll().child(
                    v_flex().w_full().items_center().p_6().child(
                        v_flex()
                            .debug_selector(|| "about-content".into())
                            .w_full()
                            .max_w(px(620.))
                            .gap_5()
                            .child(
                                v_flex()
                                    .gap_4()
                                    .p_6()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(border)
                                    .bg(sidebar)
                                    .child(h_flex().items_center().gap_4().child(brand_tile(64.)).child(
                                        v_flex()
                                            .min_w_0()
                                            .gap_1()
                                            .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).child("OxideVault"))
                                            .child(div().text_sm().text_color(muted).child(build_label())),
                                    ))
                                    .child(div().text_sm().child("Open and manage KDBX vaults"))
                                    .child(h_flex().flex_wrap().gap_2()
                                        .child(Button::new("about-source").small().icon(icon(Ph::ArrowSquareOut))
                                            .label("Source code")
                                            .on_click(|_, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY"))))
                                        .child(Button::new("about-releases").small().icon(icon(Ph::ArrowSquareOut))
                                            .label("Release notes")
                                            .on_click(|_, _, cx| cx.open_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/releases"))))),
                            )
                            .child(
                                v_flex()
                                    .gap_2()
                                    .px_2()
                                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("Credits"))
                                    .child(div().text_sm().text_color(muted).child(
                                        "Created by Richard Sentino with Rust and GPUI using the AgenticFlowX development workflow.",
                                    ))
                                    .child(div().text_sm().text_color(muted).child(
                                        "Thanks to Dominik Reichl for the KDBX format, the KeePassXC contributors for their interoperability reference, \
                                         and the maintainers of the keepass Rust crate, gpui-component, and Phosphor Icons.",
                                    )),
                            ),
                    ),
                ),
            )
    }
}

fn build_label() -> SharedString {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("OV_BUILD_ID") {
        Some(id) => format!("v{version} · build {id}").into(),
        None => concat!("v", env!("CARGO_PKG_VERSION")).into(),
    }
}

impl Render for OxideVault {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &About, window, cx| this.open_about(window, cx)))
            .capture_key_down(cx.listener(|this, _, _, cx| this.activity.touch(cx.background_executor().now())))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.activity.touch(cx.background_executor().now())));
        if self.about_open {
            return page.child(self.about_view(cx));
        }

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
        page.child(div().flex_1().min_h_0().child(body)).child(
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
                            .on_click(cx.listener(|this, _, window, cx| this.open_about(window, cx))),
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
