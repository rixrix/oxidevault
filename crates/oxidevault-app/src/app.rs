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

#[cfg(target_os = "macos")]
use crate::access::{DesktopAccess, ui as local_ui};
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
    #[cfg(target_os = "macos")]
    access: DesktopAccess,
    #[cfg(target_os = "macos")]
    access_panel: Option<Entity<local_ui::Panel>>,
    #[cfg(target_os = "macos")]
    access_subscription: Option<Subscription>,
    #[cfg(target_os = "macos")]
    access_generation: u64,
    #[cfg(target_os = "macos")]
    access_watch: u64,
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
            #[cfg(target_os = "macos")]
            access: DesktopAccess::default(),
            #[cfg(target_os = "macos")]
            access_panel: None,
            #[cfg(target_os = "macos")]
            access_subscription: None,
            #[cfg(target_os = "macos")]
            access_generation: 0,
            #[cfg(target_os = "macos")]
            access_watch: 0,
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
                    #[cfg(target_os = "macos")]
                    {
                        this.access.disable();
                        this.access_panel = None;
                        this.access_subscription = None;
                    }
                    this.screen = Screen::Locked(cx.new(|cx| UnlockView::new(path, window, cx)));
                    this.about_open = false;
                    this.notice.get_or_insert("Locked.".into());
                    this.watch_screen(window, cx);
                    cx.notify();
                }),
                cx.observe(session, |this, _, cx| {
                    #[cfg(target_os = "macos")]
                    this.guard_access(cx);
                    #[cfg(not(target_os = "macos"))]
                    let _ = this;
                    cx.notify();
                }),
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
        #[cfg(target_os = "macos")]
        self.guard_access(cx);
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

    fn touch(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        self.guard_access(cx);
        self.activity.touch(cx.background_executor().now());
    }

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if self.access_panel.take().is_some() {
            self.access_subscription = None;
            let now = cx.background_executor().now();
            if let Some(session) = self.session()
                && let Some(pending) = self.access.pending(now)
            {
                let _ = self.access.decide(pending.id, false, session.read(cx), now);
            }
        }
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
            .capture_key_down(cx.listener(|this, _, _, cx| this.touch(cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.touch(cx)));
        #[cfg(target_os = "macos")]
        let page = page
            .on_action(cx.listener(|this, _: &crate::actions::LocalAccess, window, cx| this.open_access(window, cx)));
        #[cfg(target_os = "macos")]
        if let Some(panel) = &self.access_panel {
            return page
                .on_action(cx.listener(|this, _: &crate::actions::Lock, _, cx| {
                    if let Some(shell) = this.close_access_for_vault_action(cx) {
                        shell.update(cx, Shell::lock);
                    }
                }))
                .on_action(cx.listener(|this, _: &crate::actions::OpenVault, window, cx| {
                    if let Some(shell) = this.close_access_for_vault_action(cx) {
                        shell.update(cx, |s, cx| s.choose_vault(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &crate::actions::Save, _, cx| {
                    if let Some(shell) = this.close_access_for_vault_action(cx) {
                        shell.update(cx, Shell::save);
                    }
                }))
                .child(panel.clone());
        }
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
        #[cfg(target_os = "macos")]
        let page = if self.access.enabled() && self.access.has_pending() {
            page.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_1()
                    .child("Local access request waiting")
                    .child(
                        Button::new("review-access")
                            .label("Review request")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.open_access(window, cx))),
                    ),
            )
        } else {
            page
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

#[cfg(target_os = "macos")]
impl OxideVault {
    /// Open a desktop with an isolated local-access profile for integration tests.
    #[doc(hidden)]
    pub fn with_access_root(
        initial_path: Option<PathBuf>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::new(initial_path, window, cx);
        app.access = DesktopAccess::at(root);
        app
    }

    /// Whether the open settings panel is rendering this pairing comparison code.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn displayed_pairing_code_matches(&self, code: &str, cx: &gpui::App) -> bool {
        self.access_panel
            .as_ref()
            .and_then(|panel| panel.read(cx).state.pairing_code.as_deref())
            == Some(code)
    }

    fn close_access_for_vault_action(&mut self, cx: &mut Context<Self>) -> Option<Entity<Shell>> {
        self.access.suspend();
        self.access_panel = None;
        self.access_subscription = None;
        cx.notify();
        self.shell()
    }

    fn guard_access(&mut self, cx: &mut Context<Self>) {
        if !self.access.enabled() || self.access.suspended() {
            return;
        }
        let Some(entity) = self.session() else {
            self.access.disable();
            return;
        };
        let session = entity.read(cx);
        let idle = self.activity.is_idle(
            cx.background_executor().now(),
            Duration::from_secs(session.idle_minutes * 60),
        );
        let suspended = idle || session.is_busy() || session.access_generation != self.access_generation;
        if suspended {
            self.access.suspend();
        }
        if suspended || self.access.observe_revision(session.revision) {
            self.refresh_access_panel(cx);
            cx.notify();
        }
    }

    fn access_state(&mut self, cx: &Context<Self>) -> local_ui::ViewState {
        local_ui::ViewState {
            enabled: self.access.enabled(),
            suspended: self.access.suspended(),
            pending: self.access.pending(cx.background_executor().now()),
            pairing_code: self.access.pairing_code().map(str::to_owned),
            records: self.access.records(),
            history: self.access.history(),
        }
    }

    fn refresh_access_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.access_panel.clone() {
            let state = self.access_state(cx);
            panel.update(cx, |p, cx| {
                p.state = state;
                cx.notify();
            });
        }
    }

    fn open_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cfg!(all(target_arch = "aarch64", debug_assertions)) {
            return;
        }
        let Some(entity) = self.session() else {
            return;
        };
        self.guard_access(cx);
        let session = entity.read(cx);
        if session.prompt.is_some() || session.is_busy() {
            return;
        }
        let selected = session.selected.and_then(|id| {
            let service = session.access_service()?;
            let fields = service
                .access_field_names(id, jiff::Timestamp::now().as_second())
                .ok()?;
            let title = session
                .detail
                .as_ref()
                .filter(|d| d.summary.id == id)?
                .summary
                .title
                .clone();
            Some(local_ui::Selected { id, title, fields })
        });
        self.about_open = false;
        let state = self.access_state(cx);
        let panel = cx.new(|cx| local_ui::Panel::new(state, selected, window, cx));
        self.access_subscription = Some(cx.subscribe_in(
            &panel,
            window,
            |app, _, action: &local_ui::Action, window, cx| app.access_action(action, window, cx),
        ));
        let focus = panel.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.access_panel = Some(panel);
        cx.notify();
    }

    fn start_access_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.access_watch = self.access_watch.wrapping_add(1);
        let watch = self.access_watch;
        cx.spawn_in(window, async move |app, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if !matches!(
                    app.update(cx, |app, cx| {
                        if !app.access.enabled() || app.access_watch != watch {
                            return false;
                        }
                        app.guard_access(cx);
                        let Some(entity) = app.session() else {
                            return false;
                        };
                        if app.access.tick(entity.read(cx), cx.background_executor().now()) {
                            app.refresh_access_panel(cx);
                            cx.notify();
                        }
                        true
                    }),
                    Ok(true)
                ) {
                    break;
                }
            }
        })
        .detach();
    }

    fn access_action(&mut self, action: &local_ui::Action, window: &mut Window, cx: &mut Context<Self>) {
        use local_ui::Action;
        self.guard_access(cx);
        let Some(entity) = self.session() else {
            return;
        };
        let session = entity.read(cx);
        let now = cx.background_executor().now();
        let can_use = !session.is_busy() && session.prompt.is_none();
        let mut message = None;
        let result = match action {
            Action::Back => {
                if let Some(pending) = self.access.pending(now) {
                    let _ = self.access.decide(pending.id, false, session, now);
                }
                self.access_panel = None;
                self.access_subscription = None;
                if let Some(shell) = self.shell() {
                    let focus = shell.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
                return;
            }
            Action::RegisterBrowser(install) => {
                let install = *install;
                let Some(panel) = self.access_panel.as_ref().map(Entity::downgrade) else {
                    return;
                };
                let task = cx.background_spawn(async move { crate::access::registration::configure_current(install) });
                cx.spawn(async move |_, cx| {
                    let result = task.await;
                    let note = match (install, result) {
                        (true, Ok(_)) => "Chrome is registered for this installation.",
                        (false, Ok(true)) => "Chrome registration removed.",
                        (false, Ok(false)) => "This installation has no Chrome registration.",
                        (_, Err(error)) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                            "Chrome already has a registration from another installation."
                        }
                        (true, Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                            "Native host missing. Install the desktop and native host together, then register again."
                        }
                        (_, Err(_)) => {
                            "Could not change Chrome registration. Check the installation and directory permissions."
                        }
                    };
                    panel
                        .update(cx, |p, cx| {
                            p.notice = Some(note.to_owned());
                            cx.notify();
                        })
                        .ok();
                })
                .detach();
                return;
            }
            Action::Disable => {
                self.access.disable();
                Ok(())
            }
            Action::Enable if can_use => {
                self.access_generation = session.access_generation;
                let result = self.access.enable(session);
                if result.is_ok() {
                    self.start_access_watch(window, cx);
                }
                result
            }
            Action::Resume if can_use => {
                self.access_generation = session.access_generation;
                self.access.resume();
                Ok(())
            }
            Action::Pair(role, label) if can_use && self.access.enabled() && !self.access.suspended() => {
                self.access.pair(*role, label, now);
                message = Some(
                    match role {
                        oxidevault_access::protocol::Role::Terminal => {
                            "Run oxidevault-cli pair within two minutes. Compare the code before approving."
                        }
                        oxidevault_access::protocol::Role::Browser => {
                            "Click the extension within two minutes. Compare the code before approving."
                        }
                    }
                    .to_string(),
                );
                Ok(())
            }
            Action::Decide { id, allow, login }
                if !*allow || (can_use && self.access.enabled() && !self.access.suspended()) =>
            {
                let selection = if *allow && let Some(entry) = login {
                    self.access.choose_login(*id, *entry)
                } else {
                    Ok(())
                };
                selection.and_then(|()| self.access.decide(*id, *allow, session, now))
            }
            Action::Bind {
                project,
                alias,
                entry,
                field,
                purpose,
            } if can_use && self.access.enabled() && !self.access.suspended() => {
                self.access
                    .bind(session, project, alias, *entry, field, purpose.clone())
            }
            Action::Revoke(id) => self.access.revoke(id),
            _ => Err("Finish the current vault action, then resume local access.".to_string()),
        };
        if let Err(err) = result {
            message = Some(err);
        }
        self.refresh_access_panel(cx);
        if let Some(panel) = &self.access_panel {
            panel.update(cx, |p, cx| {
                p.notice = message;
                cx.notify();
            });
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64", debug_assertions))]
#[path = "access/workflow_e2e.rs"]
mod workflow_e2e;
