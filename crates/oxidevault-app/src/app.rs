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
use crate::access::registration::{self, Browser};
#[cfg(target_os = "macos")]
use crate::access::{DesktopAccess, PromptSummary, notify, ui as local_ui};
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
    /// When the approval card on screen first appeared, to show the time left.
    #[cfg(target_os = "macos")]
    access_shown: Option<(crate::access::ApprovalId, std::time::Instant)>,
    /// When the open screen last received its rows.
    #[cfg(target_os = "macos")]
    access_refreshed: Option<std::time::Instant>,
    /// The screen was last drawn with **Allow once** held back for a new card.
    #[cfg(target_os = "macos")]
    access_guarded: bool,
    /// When each project request card on screen first appeared, by request identifier.
    /// Holds only requests the broker still lists, so it is bounded like them.
    #[cfg(target_os = "macos")]
    project_shown: std::collections::BTreeMap<u64, std::time::Instant>,
    /// The screen was last drawn with **Add** held back on at least one project request.
    #[cfg(target_os = "macos")]
    project_guarded: bool,
    /// Which waiting requests were already announced outside the window.
    #[cfg(target_os = "macos")]
    access_notify: notify::Watch,
    /// Home folder and helper path for browser registration. `None` is this installation.
    #[cfg(target_os = "macos")]
    browser_paths: Option<(PathBuf, PathBuf)>,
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
            #[cfg(target_os = "macos")]
            access_shown: None,
            #[cfg(target_os = "macos")]
            access_refreshed: None,
            #[cfg(target_os = "macos")]
            access_guarded: false,
            #[cfg(target_os = "macos")]
            project_shown: std::collections::BTreeMap::new(),
            #[cfg(target_os = "macos")]
            project_guarded: false,
            #[cfg(target_os = "macos")]
            access_notify: notify::Watch::default(),
            #[cfg(target_os = "macos")]
            browser_paths: None,
            about_focus: cx.focus_handle(),
            notice: None,
            activity: Activity::new(cx.background_executor().now()),
            _subscriptions: Vec::new(),
        };
        #[cfg(target_os = "macos")]
        cx.on_release(|app, cx| app.access_notify.reset(&mut notify::System(cx)))
            .detach();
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
                        if let Err(reason) = this.access.disable() {
                            this.notice = Some(reason.into());
                        }
                        this.access_notify.reset(&mut notify::System(cx));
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
            } else if let Some(project) = self.access.project_requests(now).first() {
                let _ = self.access.decline_project(project.id, now);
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

/// How long an approval card can be answered. The queue enforces the same window from the
/// moment the card is first shown. This copy only labels the time left.
#[cfg(target_os = "macos")]
const APPROVAL_WINDOW: Duration = Duration::from_secs(60);

#[cfg(target_os = "macos")]
impl OxideVault {
    /// Open a desktop with an isolated local-access profile for integration tests. Browser
    /// registration is redirected below the same root, so no test reads or writes the
    /// user's browser folders: the home folder is `<root>/home` and the helper is
    /// `<root>/oxidevault-native-host`.
    #[doc(hidden)]
    pub fn with_access_root(
        initial_path: Option<PathBuf>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::new(initial_path, window, cx);
        app.browser_paths = Some((root.join("home"), root.join("oxidevault-native-host")));
        app.access = DesktopAccess::at(root);
        app
    }

    /// Whether the open settings panel is rendering this pairing comparison code.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn displayed_pairing_code_matches(&self, code: &str, cx: &gpui::App) -> bool {
        self.access_panel
            .as_ref()
            .and_then(|panel| panel.read(cx).pairing_code())
            == Some(code)
    }

    /// The notice on the open local access screen and whether it reports a failure.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_notice(&self, cx: &gpui::App) -> Option<(String, bool)> {
        let (text, failed) = self.access_panel.as_ref()?.read(cx).notice()?;
        Some((text.to_owned(), failed))
    }

    /// Selectors of every copy control the local access screen drew in its last frame.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_copy_controls(&self, cx: &gpui::App) -> Vec<String> {
        self.access_panel
            .as_ref()
            .map(|panel| panel.read(cx).copy_controls())
            .unwrap_or_default()
    }

    /// Title, body and confirm label of the confirmation open on the local access screen.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_confirmation(&self, cx: &gpui::App) -> Option<(String, String, String)> {
        let (title, body, confirm) = self.access_panel.as_ref()?.read(cx).confirmation()?;
        Some((title.to_owned(), body.to_owned(), confirm.to_owned()))
    }

    /// How many approvals wait for a decision: the visible card and those queued behind it.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_pending_approvals(&self) -> usize {
        self.access.pending_approvals()
    }

    fn close_access_for_vault_action(&mut self, cx: &mut Context<Self>) -> Option<Entity<Shell>> {
        self.access.suspend();
        self.access_notify.reset(&mut notify::System(cx));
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
            if let Err(reason) = self.access.disable() {
                self.notice = Some(reason.into());
            }
            self.access_notify.reset(&mut notify::System(cx));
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
            self.access_notify.reset(&mut notify::System(cx));
            self.refresh_access_panel(cx);
            cx.notify();
        }
    }

    fn browser_states(&self) -> Vec<(Browser, Option<registration::State>)> {
        Browser::ALL
            .into_iter()
            .map(|browser| {
                let state = match &self.browser_paths {
                    Some((home, host)) => registration::state_in(home, host, browser),
                    None => registration::browser_state(browser),
                };
                (browser, state.ok())
            })
            .collect()
    }

    /// Collect what the screen shows. Titles and field names are read. Field values are not.
    fn access_state(&mut self, query: &local_ui::Query, cx: &Context<Self>) -> local_ui::ViewState {
        let now = cx.background_executor().now();
        let pending = self.access.pending(now);
        let remaining = pending.as_ref().map(|request| {
            let shown = match self.access_shown {
                Some((id, at)) if id == request.id => at,
                _ => now,
            };
            self.access_shown = Some((request.id, shown));
            APPROVAL_WINDOW.saturating_sub(now.saturating_duration_since(shown))
        });
        if pending.is_none() {
            self.access_shown = None;
        }
        self.access_guarded = pending.as_ref().is_some_and(|request| !self.may_allow(request.id, now));
        let project_requests = self.access.project_requests(now);
        self.project_shown
            .retain(|id, _| project_requests.iter().any(|request| request.id == *id));
        for request in &project_requests {
            self.project_shown.entry(request.id).or_insert(now);
        }
        let add_guarded: Vec<_> = project_requests
            .iter()
            .map(|request| request.id)
            .filter(|id| !self.may_add(*id, now))
            .collect();
        self.project_guarded = !add_guarded.is_empty();
        let mut state = local_ui::ViewState {
            enabled: self.access.enabled(),
            suspended: self.access.suspended(),
            pending,
            remaining,
            allow_guarded: self.access_guarded,
            project_requests,
            add_guarded,
            pairing_code: self.access.pairing_code().map(str::to_owned),
            clients: self.access.clients(),
            browsers: self.browser_states(),
            history: self.access.history_rows(),
            ..Default::default()
        };
        let Some(entity) = self.session() else {
            return state;
        };
        let session = entity.read(cx);
        state.projects = self.access.projects(session);
        let needs_titles = query.opened.is_some() || query.search.is_some();
        // The same projection the broker uses for a fill: active, unexpired entries by title.
        let candidates = match session.access_service() {
            Some(service) if needs_titles => service.access_candidates(jiff::Timestamp::now().as_second()),
            _ => vec![],
        };
        if let Some(key) = &query.opened {
            let aliases = self.access.project_aliases(session, key);
            state.titles = aliases
                .rows
                .iter()
                .filter_map(|row| row.bound.as_ref()?.entry)
                .filter_map(|id| {
                    let found = candidates.iter().find(|candidate| candidate.id == id)?;
                    Some((id, found.title.clone()))
                })
                .collect();
            state.opened = Some(aliases);
        }
        if let Some(search) = &query.search {
            let needle = search.trim().to_lowercase();
            let mut matches: Vec<_> = candidates
                .iter()
                .filter(|candidate| candidate.title.to_lowercase().contains(&needle))
                .map(|candidate| (candidate.id, candidate.title.clone()))
                .collect();
            matches.sort_by_cached_key(|(_, title)| title.to_lowercase());
            state.more_matches = matches.len().saturating_sub(local_ui::MATCH_LIMIT);
            matches.truncate(local_ui::MATCH_LIMIT);
            state.matches = matches;
        }
        if let Some(entry) = query.entry {
            state.fields = Some(self.access.eligible_fields(session, entry));
        }
        state
    }

    /// Whether **Allow once** may answer this request now: its card has been on screen for
    /// at least [`local_ui::ALLOW_GUARD`]. A request whose card was never drawn cannot be
    /// allowed. This holds for every way the control can be activated.
    fn may_allow(&self, id: crate::access::ApprovalId, now: std::time::Instant) -> bool {
        matches!(self.access_shown, Some((shown, at))
            if shown == id && now.saturating_duration_since(at) >= local_ui::ALLOW_GUARD)
    }

    /// Whether **Add** may answer this project request now, by the rule of [`Self::may_allow`]:
    /// its card has been on screen for at least [`local_ui::ALLOW_GUARD`].
    fn may_add(&self, id: u64, now: std::time::Instant) -> bool {
        self.project_shown
            .get(&id)
            .is_some_and(|at| now.saturating_duration_since(*at) >= local_ui::ALLOW_GUARD)
    }

    fn refresh_access_panel(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.access_panel.clone() else {
            return;
        };
        // A terminal showed a known project, or one was just added. The screen follows it
        // inside the window. The window itself is never raised or activated for this.
        if let Some(key) = self.access.take_focus() {
            panel.update(cx, |panel, cx| panel.show_project(key, cx));
        }
        let query = panel.read(cx).query(cx);
        let state = self.access_state(&query, cx);
        self.access_refreshed = Some(cx.background_executor().now());
        panel.update(cx, |panel, cx| panel.set_state(state, cx));
    }

    /// The one place where the result of an action becomes a notice on the screen.
    fn show_access_result(&mut self, result: Result<Option<String>, String>, cx: &mut Context<Self>) {
        let notice = match result {
            Ok(None) => None,
            Ok(Some(text)) => Some(local_ui::Notice { text, failed: false }),
            Err(text) => Some(local_ui::Notice { text, failed: true }),
        };
        if let Some(panel) = &self.access_panel {
            panel.update(cx, |panel, cx| panel.set_notice(notice, cx));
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
        self.about_open = false;
        let panel = cx.new(|cx| local_ui::Panel::new(local_ui::ViewState::default(), window, cx));
        self.access_subscription = Some(cx.subscribe_in(
            &panel,
            window,
            |app, _, action: &local_ui::Action, window, cx| app.access_action(action, window, cx),
        ));
        let focus = panel.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.access_panel = Some(panel);
        self.refresh_access_panel(cx);
        cx.notify();
    }

    fn sync_access_indicator(&mut self, now: std::time::Instant, cx: &gpui::App) {
        let waiting = self.access.waiting_requests(now);
        self.access_notify.observe(waiting, &mut notify::System(cx));
    }

    fn start_access_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.access_watch = self.access_watch.wrapping_add(1);
        let watch = self.access_watch;
        cx.spawn_in(window, async move |app, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if !matches!(
                    app.update_in(cx, |app, _, cx| {
                        if app.access_watch != watch {
                            return false;
                        }
                        if !app.access.enabled() {
                            app.access_notify.reset(&mut notify::System(cx));
                            return false;
                        }
                        app.guard_access(cx);
                        let Some(entity) = app.session() else {
                            return false;
                        };
                        let now = cx.background_executor().now();
                        let changed = app.access.tick(entity.read(cx), now);
                        // Announce a new request outside the window. The window is not raised.
                        app.sync_access_indicator(now, cx);
                        // A new card holds Allow once back for a moment. Redraw when that ends.
                        let guard_over = (app.access_guarded
                            && app.access_shown.is_some_and(|(id, _)| app.may_allow(id, now)))
                            || (app.project_guarded && app.project_shown.keys().any(|id| app.may_add(*id, now)));
                        // A waiting card counts down, so redraw it once a second.
                        let counting = app.access_panel.is_some()
                            && app.access.has_pending()
                            && app
                                .access_refreshed
                                .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(1));
                        if changed || counting || guard_over {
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

    fn configure_browser(&mut self, browser: Browser, install: bool, cx: &mut Context<Self>) {
        let paths = self.browser_paths.clone();
        let task = cx.background_spawn(async move {
            match paths {
                Some((home, host)) => registration::configure_installation(&home, &host, browser, install),
                None => registration::configure_browser(browser, install),
            }
        });
        cx.spawn(async move |app, cx| {
            let result = task.await;
            let name = browser.label();
            let result = match (install, result) {
                (true, Ok(_)) => Ok(format!("{name} is registered for this installation.")),
                (false, Ok(true)) => Ok(format!("{name} registration removed.")),
                (false, Ok(false)) => Ok(format!("This installation has no {name} registration.")),
                (_, Err(error)) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    Err(format!("{name} already has a registration from another installation."))
                }
                (true, Err(error)) if error.kind() == std::io::ErrorKind::NotFound => Err(format!(
                    "Could not register {name}: the native host is missing. \
                     Install the desktop and native host together, then register again."
                )),
                (_, Err(_)) => Err(format!(
                    "Could not change the {name} registration. Check the installation and directory permissions."
                )),
            };
            app.update(cx, |app, cx| {
                app.refresh_access_panel(cx);
                app.show_access_result(result.map(Some), cx);
            })
            .ok();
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
        let serving = can_use && self.access.enabled() && !self.access.suspended();
        let result: Result<Option<String>, String> = match action {
            Action::Back => {
                if let Some(pending) = self.access.pending(now) {
                    let _ = self.access.decide(pending.id, false, session, now);
                } else if let Some(project) = self.access.project_requests(now).first() {
                    let _ = self.access.decline_project(project.id, now);
                }
                self.sync_access_indicator(now, cx);
                self.access_panel = None;
                self.access_subscription = None;
                if let Some(shell) = self.shell() {
                    let focus = shell.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
                return;
            }
            Action::Refresh => {
                // The view moved to another tab, project or search text. Any notice stays.
                self.refresh_access_panel(cx);
                return;
            }
            Action::ConfigureBrowser(browser, install) => {
                self.configure_browser(*browser, *install, cx);
                return;
            }
            // Input that reaches Allow once before its card has been on screen for the
            // guard time is dropped: nothing is approved, recorded or shown.
            Action::Decide { id, allow: true, .. } if !self.may_allow(*id, now) => return,
            // The same holds for Add on a project request: nothing is added or read.
            Action::ConfirmProject(id) if !self.may_add(*id, now) => return,
            Action::Disable => {
                let audit = self.access.disable();
                audit.map(|()| "Local access is off for this vault. Paired clients cannot send requests.".to_owned())
            }
            Action::Enable if can_use => {
                self.access_generation = session.access_generation;
                let result = self.access.enable(session);
                if result.is_ok() {
                    self.start_access_watch(window, cx);
                }
                result.map(|()| "Local access is on for this vault.".to_owned())
            }
            Action::Resume if can_use => {
                self.access_generation = session.access_generation;
                self.access.resume();
                Ok("Local access resumed for this vault.".to_owned())
            }
            Action::Pair(role, label) if serving => {
                self.access.pair(*role, label, now);
                Ok(match role {
                    oxidevault_access::protocol::Role::Terminal => {
                        "Waiting for a terminal client. Run oxidevault-cli pair within two minutes \
                         and compare the code before you allow the pair."
                    }
                    oxidevault_access::protocol::Role::Browser => {
                        "Waiting for a browser client. Click the extension within two minutes \
                         and compare the code before you allow the pair."
                    }
                }
                .to_owned())
            }
            Action::Decide { id, allow, login } if !*allow || serving => {
                // Read what the card showed before the answer removes it.
                let subject = self
                    .access
                    .pending(now)
                    .filter(|request| request.id == *id)
                    .map(|request| decision_subject(&request));
                let selection = if *allow && let Some(entry) = login {
                    self.access.choose_login(*id, *entry)
                } else {
                    Ok(())
                };
                selection
                    .and_then(|()| self.access.decide(*id, *allow, session, now))
                    .map(|()| match (subject, *allow) {
                        (Some(Subject::Pair(label)), true) => {
                            format!("Paired {label}. It is listed under Clients.")
                        }
                        (Some(subject), true) => format!("Allowed once: {}.", subject.text()),
                        (Some(subject), false) => format!("Denied: {}.", subject.text()),
                        (None, true) => "Allowed the request once.".to_owned(),
                        (None, false) => "Denied the request.".to_owned(),
                    })
            }
            Action::ConfirmProject(id) if serving => self.access.confirm_project(session, *id, now).map(|key| {
                format!(
                    "Added project {}. Bind its aliases below.",
                    local_ui::project_label(&key)
                )
            }),
            Action::DeclineProject(id) => {
                let folder = self
                    .access
                    .project_requests(now)
                    .into_iter()
                    .find(|request| request.id == *id)
                    .map(|request| local_ui::project_label(&request.project));
                self.access.decline_project(*id, now).map(|()| match folder {
                    Some(folder) => {
                        format!("Dismissed the request to add {folder}. Nothing was read from the folder.")
                    }
                    None => "Dismissed the project request. Nothing was read from the folder.".to_owned(),
                })
            }
            Action::AddProject { folder, environment } if serving => self
                .access
                .add_project(session, folder, environment.as_deref())
                .map(|key| {
                    format!(
                        "Added project {}. Bind its aliases below.",
                        local_ui::project_label(&key)
                    )
                }),
            Action::RemoveProject(key) => {
                let bindings = self
                    .access
                    .project_aliases(session, key)
                    .rows
                    .iter()
                    .filter(|row| row.bound.is_some())
                    .count();
                let result = self.access.remove_project(key);
                if result.is_ok()
                    && let Some(panel) = &self.access_panel
                {
                    panel.update(cx, |panel, cx| panel.project_removed(key, cx));
                }
                result.map(|()| {
                    format!(
                        "Removed project {} with {}.",
                        local_ui::project_label(key),
                        local_ui::binding_count(bindings)
                    )
                })
            }
            Action::Bind {
                project,
                alias,
                entry,
                field,
                purpose,
            } if serving => {
                let result = self
                    .access
                    .bind(session, project, alias, *entry, field, purpose.clone());
                if result.is_ok()
                    && let Some(panel) = &self.access_panel
                {
                    panel.update(cx, local_ui::Panel::binding_saved);
                }
                result.map(|()| format!("Bound {alias} to the field {}.", local_ui::display_text(field)))
            }
            Action::Unbind { binding, alias } => self
                .access
                .unbind(binding)
                .map(|()| format!("Removed the binding of {alias}.")),
            Action::Revoke { id, label } => self
                .access
                .revoke_client(id)
                .map(|()| format!("Revoked {label}. It can no longer send requests.")),
            _ => Err("Finish the current vault action, then resume local access.".to_string()),
        }
        .map(Some)
        // A failure says what was not done, then why.
        .map_err(|reason| format!("Could not {}. {reason}", attempted(action)));
        self.sync_access_indicator(now, cx);
        self.refresh_access_panel(cx);
        self.show_access_result(result, cx);
        cx.notify();
    }
}

/// What an approval card asked for, as a notice names it. Names only: no value, and for a
/// pair no comparison code.
#[cfg(target_os = "macos")]
enum Subject {
    /// The label of the client that asked to pair.
    Pair(String),
    Other(String),
}

#[cfg(target_os = "macos")]
impl Subject {
    fn text(&self) -> String {
        match self {
            Self::Pair(label) => format!("pairing with {label}"),
            Self::Other(text) => text.clone(),
        }
    }
}

#[cfg(target_os = "macos")]
fn decision_subject(request: &PromptSummary) -> Subject {
    // The first detail line of a card names its client, site or repository.
    let first = request.details.first().cloned().unwrap_or_default();
    if let Some(run) = &request.run {
        let project = request
            .project
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let environment = request.environment.as_deref().unwrap_or("default");
        Subject::Other(format!("{} for {project} (environment {environment})", run.program))
    } else if request.heading.starts_with("Pair this") {
        Subject::Pair(first)
    } else if request.heading.starts_with("Choose a login") {
        Subject::Other(format!("a fill on {first}"))
    } else if request.heading.starts_with("Read workflow status") {
        Subject::Other(format!("a workflow status read of {first}"))
    } else {
        Subject::Other("the request".to_owned())
    }
}

/// What an action set out to do, for the notice of a failure. It names the target.
#[cfg(target_os = "macos")]
fn attempted(action: &local_ui::Action) -> String {
    use local_ui::Action;
    use oxidevault_access::protocol::Role;
    match action {
        Action::Enable => "turn on local access for this vault".to_owned(),
        Action::Disable => "turn off local access for this vault".to_owned(),
        Action::Resume => "resume local access for this vault".to_owned(),
        Action::Pair(Role::Terminal, _) => "start pairing a terminal client".to_owned(),
        Action::Pair(Role::Browser, _) => "start pairing a browser client".to_owned(),
        Action::Decide { allow: true, .. } => "allow the request".to_owned(),
        Action::Decide { allow: false, .. } => "deny the request".to_owned(),
        Action::ConfirmProject(_) => "add the requested project".to_owned(),
        Action::DeclineProject(_) => "dismiss the project request".to_owned(),
        Action::AddProject { folder, environment } => format!(
            "add project {} (environment {})",
            folder.display(),
            environment.as_deref().unwrap_or("default")
        ),
        Action::RemoveProject(key) => format!("remove project {}", local_ui::project_label(key)),
        Action::Bind { alias, field, .. } => format!("bind {alias} to the field {}", local_ui::display_text(field)),
        Action::Unbind { alias, .. } => format!("remove the binding of {alias}"),
        Action::Revoke { label, .. } => format!("revoke {label}"),
        Action::ConfigureBrowser(browser, _) => format!("change the {} registration", browser.label()),
        Action::Back | Action::Refresh => "finish this step".to_owned(),
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64", debug_assertions))]
#[path = "access/workflow_e2e.rs"]
mod workflow_e2e;
