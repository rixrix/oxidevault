//! Root view: switches between the unlock screen and the unlocked shell, and owns the status
//! line and the idle auto-lock.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-OVR]
//! @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
//! @see docs/specs/230-session-safeguards/design.md [DES-OVR]

use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    Keystroke, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    WeakFocusHandle, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};

#[cfg(target_os = "macos")]
use crate::access::registration::{self, Browser};
#[cfg(target_os = "macos")]
use crate::access::{DesktopAccess, PromptSummary, notify, ui as local_ui};
use crate::actions::{self, About, guard_quit};
use crate::cover::{CoverView, DiscardAndQuit};
use crate::icons::{Ph, icon};
use crate::idle::{Activity, IDLE_CHECK_EVERY, Keys, system_sleep_clock};
use crate::notify_ui::{Notice, Notifications, announcement};
use crate::session::{CredentialsChecked, Session, SessionEvent, Undo};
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

/// The cover over an idle vault with unsaved changes.
struct Covered {
    view: Entity<CoverView>,
    /// What had keyboard focus before, to go back to it.
    focus: Option<WeakFocusHandle>,
    _subscriptions: [Subscription; 2],
}

pub struct OxideVault {
    screen: Screen,
    /// While this is set it is the only thing the window draws.
    covered: Option<Covered>,
    about_open: bool,
    #[cfg(target_os = "macos")]
    access: DesktopAccess,
    #[cfg(target_os = "macos")]
    access_panel: Option<Entity<local_ui::Panel>>,
    /// Report and clipboard generations for the last explicit scan copy.
    #[cfg(target_os = "macos")]
    scan_copy: Option<(u64, u64)>,
    #[cfg(target_os = "macos")]
    access_subscription: Option<Subscription>,
    #[cfg(target_os = "macos")]
    access_generation: u64,
    #[cfg(target_os = "macos")]
    access_watch: u64,
    #[cfg(target_os = "macos")]
    paired_clients: bool,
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
    /// What held timed approvals ran while the vault was locked, shown once after unlock.
    #[cfg(target_os = "macos")]
    unlock_report: Vec<local_ui::report::ReportRow>,
    about_focus: FocusHandle,
    /// Message carried across a screen change, e.g. "Locked."
    notice: Option<SharedString>,
    announcement: Option<SharedString>,
    announcement_sequence: u64,
    notifications: Notifications,
    activity: Activity,
    keys: Keys,
    _subscriptions: Vec<Subscription>,
}

impl OxideVault {
    // @see docs/specs/200-desktop-shell/spec.md [FR-1]
    // @see docs/specs/200-desktop-shell/design.md [DES-OVR]
    pub fn new(initial_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            screen: Screen::Locked(cx.new(|cx| UnlockView::new(initial_path, window, cx))),
            covered: None,
            about_open: false,
            #[cfg(target_os = "macos")]
            access: DesktopAccess::default(),
            #[cfg(target_os = "macos")]
            access_panel: None,
            #[cfg(target_os = "macos")]
            scan_copy: None,
            #[cfg(target_os = "macos")]
            access_subscription: None,
            #[cfg(target_os = "macos")]
            access_generation: 0,
            #[cfg(target_os = "macos")]
            access_watch: 0,
            #[cfg(target_os = "macos")]
            paired_clients: false,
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
            #[cfg(target_os = "macos")]
            unlock_report: Vec::new(),
            about_focus: cx.focus_handle(),
            notice: None,
            announcement: None,
            announcement_sequence: 0,
            notifications: Notifications::default(),
            activity: Activity::new(cx.background_executor().now(), system_sleep_clock()),
            keys: Keys::default(),
            _subscriptions: Vec::new(),
        };
        #[cfg(target_os = "macos")]
        cx.on_release(|app, cx| app.access_notify.reset(&mut notify::System(cx)))
            .detach();
        // Quitting ends every timed approval and wipes what a held one kept.
        #[cfg(target_os = "macos")]
        cx.on_app_quit(|app, cx| {
            app.clear_scan_copy(cx);
            app.access.quit();
            async {}
        })
        .detach();
        // A window in the background is not being read. When it comes to the front, the
        // card on it starts its answer guard again.
        cx.observe_window_activation(window, |app, window, cx| {
            if window.is_window_active() {
                app.check_idle(window, cx);
                #[cfg(target_os = "macos")]
                app.restart_guards(cx);
            }
        })
        .detach();
        Self::watch_wake_and_keys(window, cx);
        Self::watch_text::<InputState>(cx);
        Self::watch_text::<TextareaState>(cx);
        let app = cx.weak_entity();
        guard_quit(window, cx, move |cx| app.update(cx, Self::may_quit).unwrap_or(true));
        this.watch_screen(window, cx);
        this.start_idle_watch(window, cx);
        this
    }

    /// False while the open vault has changes to ask about or a save to finish.
    ///
    /// Under a cover the question is the cover's: saving needs the master key first.
    fn may_quit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(shell) = self.shell() else { return true };
        if let Some(covered) = &self.covered
            && shell.read(cx).has_unsaved(cx)
        {
            covered.view.update(cx, CoverView::ask_quit);
            return false;
        }
        if shell.update(cx, Shell::may_quit) {
            return true;
        }
        // The shell shows the question, so nothing may cover it.
        self.about_open = false;
        #[cfg(target_os = "macos")]
        if self.access_panel.is_some() {
            self.close_access_for_vault_action(cx);
        }
        cx.notify();
        false
    }

    /// The unlock screen, when locked. Used by tests.
    #[doc(hidden)]
    pub fn unlock_view(&self) -> Option<Entity<UnlockView>> {
        match &self.screen {
            Screen::Locked(view) => Some(view.clone()),
            Screen::Unlocked { .. } => None,
        }
    }

    /// The cover over an idle vault, when it is up. Used by tests.
    #[doc(hidden)]
    pub fn cover_view(&self) -> Option<Entity<CoverView>> {
        self.covered.as_ref().map(|covered| covered.view.clone())
    }

    /// Replace the clock that counts sleep with one the test moves, and count from now.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn set_sleep_clock(&mut self, clock: crate::idle::SleepClock, cx: &mut Context<Self>) {
        self.activity = Activity::new(cx.background_executor().now(), Some(clock));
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
                    // A held timed approval stays only for the vault it was approved in.
                    #[cfg(target_os = "macos")]
                    {
                        let same_vault = this.access.is_scoped_to(session.read(cx));
                        this.access.vault_opened(session.read(cx));
                        this.paired_clients = this.access.has_paired_clients();
                        // Read once: what held approvals ran while nobody was watching. A
                        // report belongs to the vault it ran for, so another vault's is dropped.
                        let home = std::env::var_os("HOME").map(PathBuf::from);
                        let held = this.access.take_unlock_report();
                        this.unlock_report = if same_vault {
                            local_ui::report::rows(&held, home.as_deref())
                        } else {
                            Vec::new()
                        };
                    }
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
                        SessionEvent::Locked | SessionEvent::Quit => None,
                        SessionEvent::SwitchTo(path) => Some(path.clone()),
                    };
                    #[cfg(target_os = "macos")]
                    {
                        // The session is already gone. A lock keeps the endpoint only for
                        // timed approvals marked to keep working. A switch ends them all.
                        if let Err(reason) = this.access.vault_left(path.is_some()) {
                            this.notice = Some(reason.into());
                        }
                        this.access_notify.reset(&mut notify::System(cx));
                        this.scan_copy = None;
                        this.access_panel = None;
                        this.access_subscription = None;
                        this.unlock_report.clear();
                    }
                    this.covered = None;
                    // Before the unlock screen takes the keyboard focus, which they give back.
                    this.announcement = None;
                    this.notifications = Notifications::default();
                    Self::close_layers(window, cx);
                    this.screen = Screen::Locked(cx.new(|cx| UnlockView::new(path, window, cx)));
                    this.about_open = false;
                    this.notice.get_or_insert("Locked.".into());
                    this.watch_screen(window, cx);
                    cx.notify();
                    if matches!(event, SessionEvent::Quit) {
                        cx.quit();
                    }
                }),
                cx.subscribe_in(session, window, |this, session, notice: &Notice, window, cx| {
                    if this.covered.is_none() && this.session().as_ref() == Some(session) {
                        this.announcement_sequence = this.announcement_sequence.wrapping_add(1);
                        this.announcement = Some(this.notifications.show(notice, session.downgrade(), window, cx));
                        cx.notify();
                    }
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
                let alive = this.update_in(cx, Self::check_idle).is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Check the idle time at the moments a timer can miss. Timers stand still while the machine
    /// sleeps, and a key with a shortcut runs its action before any view sees the key.
    fn watch_wake_and_keys(window: &Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let app = cx.weak_entity();
        cx.on_system_wake(move |cx| {
            let app = app.clone();
            handle
                .update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| app.system_woke(window, cx)).ok();
                })
                .ok();
        })
        .detach();
        let app = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle
                && app
                    .update(cx, |app, cx| app.key_pressed(&event.keystroke, window, cx))
                    .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        })
        .detach();
    }

    /// What runs when the system reports a wake. The test platform reports none, so tests call it.
    #[doc(hidden)]
    pub fn system_woke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_idle(window, cx);
    }

    /// Count text that reaches a text field as use of the app. An input method, dictation or the
    /// emoji picker commits text without any key event. A field reports no change when the app
    /// itself sets its value, so only a person's text counts.
    fn watch_text<T: EventEmitter<InputEvent>>(cx: &Context<Self>) {
        let app = cx.weak_entity();
        cx.observe_new::<T>(move |_, _, cx| {
            let app = app.clone();
            let field = cx.entity();
            App::subscribe(cx, &field, move |_, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    app.update(cx, Self::text_typed).ok();
                }
            })
            .detach();
        })
        .detach();
    }

    /// Text after the idle time does not count: the check that follows hides the vault.
    fn text_typed(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return };
        if self.covered.is_none() && self.keys.types() && !self.is_idle(session.read(cx), cx) {
            self.person_acted(cx);
        }
    }

    /// A key went down anywhere in the window. This runs before the key's shortcut and before any
    /// view sees it. True if the idle time had passed: the key goes no further then.
    fn key_pressed(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let counts = self.keys.pressed(key);
        // The cover takes the keys then.
        if self.covered.is_some() {
            return false;
        }
        if self.enforce_idle(window, cx) {
            return true;
        }
        if counts {
            self.count_input(cx);
        }
        false
    }

    fn is_idle(&self, session: &Session, cx: &Context<Self>) -> bool {
        self.activity.is_idle(
            cx.background_executor().now(),
            Duration::from_secs(session.idle_minutes * 60),
        )
    }

    fn check_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        self.guard_access(cx);
        self.enforce_idle(window, cx);
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    /// Past the idle time, lock a vault with nothing to lose and cover one with unsaved changes
    /// or a running save. True if that happened now: what caused the check must not reach the
    /// vault then.
    fn enforce_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Screen::Unlocked { session, shell } = &self.screen else {
            return false;
        };
        let (session, shell) = (session.clone(), shell.clone());
        let unsaved = session.read(cx).is_busy() || shell.read(cx).has_unsaved(cx);
        if self.covered.is_some() {
            // The save that was running has finished, so the cover keeps nothing any more.
            if !unsaved {
                self.notice = Some("Locked after inactivity.".into());
                session.update(cx, Session::lock);
            }
            return false;
        }
        if !self.is_idle(session.read(cx), cx) {
            return false;
        }
        #[cfg(target_os = "macos")]
        self.guard_access(cx);
        if unsaved {
            self.cover(&session, window, cx);
        } else {
            self.notice = Some("Locked after inactivity.".into());
            session.update(cx, Session::lock);
        }
        true
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// Hide the vault behind a question for the master key. The session, the open editor and the
    /// open dialog stay as they are.
    fn cover(&mut self, session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) {
        session.update(cx, Session::cover);
        self.announcement = None;
        self.notifications = Notifications::default();
        self.about_open = false;
        Self::close_layers(window, cx);
        self.tell_panel_covered(true, cx);
        let focus = window.focused(cx).map(|handle| handle.downgrade());
        let view = cx.new(|cx| CoverView::new(session.clone(), window, cx));
        view.update(cx, |view, cx| view.focus_password(window, cx));
        let subscriptions = [
            cx.subscribe_in(
                session,
                window,
                |this, _, CredentialsChecked(accepted): &CredentialsChecked, window, cx| {
                    if *accepted {
                        this.uncover(window, cx);
                    }
                },
            ),
            cx.subscribe(&view, |this, _, _: &DiscardAndQuit, cx| {
                if let Some(shell) = this.shell() {
                    shell.update(cx, Shell::discard_and_quit);
                }
            }),
        ];
        self.covered = Some(Covered {
            view,
            focus,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// Close what is drawn above the window's content: no lock and no cover hides it.
    fn close_layers(window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        window.close_all_dialogs(cx);
        window.close_sheet(cx);
        window.clear_notifications(cx);
    }

    /// The local access screen can have a folder picker open.
    fn tell_panel_covered(&self, covered: bool, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(panel) = &self.access_panel {
            panel.update(cx, |panel, cx| {
                panel.covered = covered;
                if covered {
                    panel.set_notice(None, cx);
                }
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (covered, cx);
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// The session accepted the master key. Show the vault as it was left.
    fn uncover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(covered) = self.covered.take() else { return };
        self.tell_panel_covered(false, cx);
        self.activity.touch(cx.background_executor().now());
        let focus = covered
            .focus
            .and_then(|handle| handle.upgrade())
            .or_else(|| self.shell().map(|shell| shell.read(cx).focus_handle().clone()));
        if let Some(focus) = focus {
            window.focus(&focus, cx);
        }
        // Local access stays suspended until it is resumed, as after any idle time.
        #[cfg(target_os = "macos")]
        self.restart_guards(cx);
        cx.notify();
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
    // @see docs/specs/230-session-safeguards/design.md [DES-COVER]
    /// Stop one action in front of every handler when the window is covered or its idle time has
    /// passed. A menu can send an action without any key or mouse event.
    fn guard_action<A: gpui::Action>(page: Div, cx: &Context<Self>) -> Div {
        page.capture_action(cx.listener(|this, _: &A, window, cx| {
            if this.covered.is_some() || this.enforce_idle(window, cx) {
                cx.stop_propagation();
            }
        }))
    }

    /// The session, if it has something to undo.
    fn undo_session(&self, cx: &Context<Self>) -> Option<Entity<Session>> {
        match &self.screen {
            Screen::Unlocked { session, .. } if session.read(cx).undo.is_some() => Some(session.clone()),
            _ => None,
        }
    }

    /// Text mirrored from the last notification into the window's live region.
    #[doc(hidden)]
    pub fn last_announcement(&self) -> Option<&str> {
        self.announcement.as_deref()
    }

    /// Identity of the current live notification, for headless checks.
    #[doc(hidden)]
    pub fn announcement_sequence(&self) -> u64 {
        self.announcement_sequence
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

    /// A mouse button went down. Input after the idle time does not count: it locks or covers the
    /// vault and goes no further.
    fn clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.covered.is_some() || self.enforce_idle(window, cx) {
            cx.stop_propagation();
            return;
        }
        self.count_input(cx);
    }

    /// The person used the keyboard or the mouse within the idle time.
    fn count_input(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        self.guard_access(cx);
        self.person_acted(cx);
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
    // @see docs/specs/230-session-safeguards/design.md [DES-OVR]
    /// Input that counts for the idle time. It also ends the pause of a client whose cards
    /// nobody answered.
    fn person_acted(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.activity.touch(now);
        #[cfg(target_os = "macos")]
        self.access.person_is_back(now);
    }

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if self.access_panel.is_some() {
            self.close_access_panel(cx);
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
            .text_color(cx.theme().foreground);
        // The cover is the whole page: no vault view, footer, screen or action handler with it.
        if let Some(covered) = &self.covered {
            if window.focused(cx).is_none() {
                covered.view.update(cx, |view, cx| view.focus_password(window, cx));
            }
            // What keeps working behind the cover can be stopped here, as on the lock screen.
            #[cfg(target_os = "macos")]
            let page = match self.session().map(|s| self.access.held_grants_served(s.read(cx))) {
                Some(served) if served > 0 => page.child(local_ui::lock::strip(
                    local_ui::lock::covered_lines(served),
                    cx,
                    cx.listener(|this, _, _, cx| this.stop_all_from_lock(cx)),
                )),
                _ => page,
            };
            return page.child(covered.view.clone());
        }
        // A frame past the idle time stays empty. The lock or the cover follows right after it.
        if let Screen::Unlocked { session, .. } = &self.screen
            && self.is_idle(session.read(cx), cx)
        {
            cx.defer_in(window, |this, window, cx| {
                this.enforce_idle(window, cx);
            });
            return page;
        }
        let page = page
            .relative()
            .child(gpui::deferred(self.notifications.layers().into_any_element()))
            .child(announcement("vault-status-announcement", self.status(cx)))
            .child(announcement(
                ("vault-notice-announcement", self.announcement_sequence),
                self.announcement.clone().unwrap_or_default(),
            ))
            .on_action(cx.listener(|this, _: &About, window, cx| this.open_about(window, cx)))
            .capture_key_up(cx.listener(|this, _, _, _| this.keys.released()))
            .on_modifiers_changed(cx.listener(|this, _, _, _| this.keys.released()))
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| this.clicked(window, cx)));
        let page = Self::guard_action::<About>(page, cx);
        let page = Self::guard_action::<actions::OpenVault>(page, cx);
        let page = Self::guard_action::<actions::Save>(page, cx);
        let page = Self::guard_action::<actions::Lock>(page, cx);
        let page = Self::guard_action::<actions::Find>(page, cx);
        let page = Self::guard_action::<actions::NewEntry>(page, cx);
        let page = Self::guard_action::<actions::EditEntry>(page, cx);
        let page = Self::guard_action::<actions::DeleteEntry>(page, cx);
        let page = Self::guard_action::<actions::CopyUsername>(page, cx);
        let page = Self::guard_action::<actions::CopyPassword>(page, cx);
        let page = Self::guard_action::<actions::CopyTotp>(page, cx);
        let page = Self::guard_action::<actions::ChangeMasterKey>(page, cx);
        let page = Self::guard_action::<actions::UpgradeFormat>(page, cx);
        let page = Self::guard_action::<actions::ImportVault>(page, cx);
        let page = Self::guard_action::<actions::ExportCsv>(page, cx);
        let page = Self::guard_action::<actions::VaultSettings>(page, cx);
        let page = Self::guard_action::<actions::LocalAccess>(page, cx);
        let page = Self::guard_action::<actions::Preferences>(page, cx);
        let page = Self::guard_action::<actions::VaultHealth>(page, cx);
        let page = Self::guard_action::<actions::MoveToGroup>(page, cx);
        let page = Self::guard_action::<actions::OpenUrl>(page, cx);
        let page = Self::guard_action::<actions::OpenPalette>(page, cx);
        let page = Self::guard_action::<actions::OpenGenerator>(page, cx);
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
        #[cfg(target_os = "macos")]
        let page = if cfg!(all(target_arch = "aarch64", debug_assertions))
            && self.session().is_some_and(|session| !session.read(cx).is_busy())
            && self.paired_clients
            && !self.access.enabled()
        {
            page.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_1()
                    .child("Local access is off. Paired clients are available.")
                    .child(
                        div().debug_selector(|| "enable-paired-local-access".into()).child(
                            Button::new("enable-paired-local-access")
                                .small()
                                .label("Turn on local access")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.access_action(&local_ui::Action::Enable, window, cx);
                                })),
                        ),
                    ),
            )
        } else {
            page
        };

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
        // The lock screen shows how many timed approvals still work and stops them without a
        // password. After an unlock, the report says what ran meanwhile.
        #[cfg(target_os = "macos")]
        let page = match &self.screen {
            Screen::Locked(_) if self.access.serving_locked() && self.access.held_grants() > 0 => {
                page.child(local_ui::lock::strip(
                    local_ui::lock::lines(self.access.held_grants()),
                    cx,
                    cx.listener(|this, _, _, cx| this.stop_all_from_lock(cx)),
                ))
            }
            Screen::Unlocked { .. } if !self.unlock_report.is_empty() => page.child(local_ui::report::view(
                &self.unlock_report,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.unlock_report.clear();
                    cx.notify();
                }),
            )),
            _ => page,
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

    /// The text of a labelled fact the local access screen drew in its last frame.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_text(&self, selector: &str, cx: &gpui::App) -> Option<String> {
        self.access_panel.as_ref()?.read(cx).text(selector)
    }

    /// Every control of the local access screen that can be disabled, as `(name, disabled,
    /// reason)`. The reason is empty while the control is enabled.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_gates(&self, cx: &gpui::App) -> Vec<(String, bool, String)> {
        self.access_panel
            .as_ref()
            .map(|panel| {
                panel
                    .read(cx)
                    .gates()
                    .into_iter()
                    .map(|gate| (gate.name, gate.disabled, gate.reason))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The setup guide as drawn: its track and each step's title and state word (`done`, `now`
    /// or `todo`). `None` while the guide is not shown.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_guide(&self, cx: &gpui::App) -> Option<(String, Vec<(String, String)>)> {
        let (track, steps) = self.access_panel.as_ref()?.read(cx).guide_steps()?;
        Some((
            track.to_owned(),
            steps
                .into_iter()
                .map(|(title, state)| (title.to_owned(), state.to_owned()))
                .collect(),
        ))
    }

    /// Every labelled fact of the local access screen's last frame whose selector starts with
    /// `prefix`, as `(selector, text)`.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_texts(&self, prefix: &str, cx: &gpui::App) -> Vec<(String, String)> {
        self.access_panel
            .as_ref()
            .map(|panel| panel.read(cx).texts_prefixed(prefix))
            .unwrap_or_default()
    }

    /// The tab on the local access screen: `projects`, `clients`, `browser` or `activity`.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_tab(&self, cx: &gpui::App) -> Option<&'static str> {
        Some(self.access_panel.as_ref()?.read(cx).tab_key())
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
    pub fn access_pending_approvals(&self, cx: &gpui::App) -> usize {
        // GPUI's test clock can stand still while another test holds the preferences lock.
        // Count with the same clock that enqueues, displays and expires the cards.
        self.access.pending_approvals(cx.background_executor().now())
    }

    /// The project folder and environment of the run request whose card is shown.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_pending_project(&mut self, cx: &mut Context<Self>) -> Option<(PathBuf, Option<String>)> {
        let pending = self.access.pending(cx.background_executor().now())?;
        Some((pending.project?, pending.environment))
    }

    /// Pause or resume one project and environment, as the project row's control does.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_pause_project(
        &mut self,
        folder: &std::path::Path,
        environment: Option<&str>,
        paused: bool,
        cx: &mut Context<Self>,
    ) {
        let key = crate::access::ProjectKey {
            path: folder.to_path_buf(),
            environment: environment.map(str::to_owned),
        };
        if paused {
            self.access.pause_project(&key, cx.background_executor().now());
        } else {
            self.access.resume_project(&key);
        }
        self.refresh_access_panel(cx);
        cx.notify();
    }

    /// Approve the visible run request for a time, as the card's **Allow for…** will.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_approve_for(
        &mut self,
        lifetime_secs: u32,
        keep_after_lock: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let now = cx.background_executor().now();
        let session = self.session().ok_or("The vault is locked.")?;
        let pending = self.access.pending(now).ok_or("No request is waiting.")?;
        let result = self
            .access
            .approve_for(pending.id, lifetime_secs, keep_after_lock, session.read(cx), now);
        self.refresh_access_panel(cx);
        cx.notify();
        result
    }

    /// Send **Allow for…** for the visible run card straight to the handler that answers the
    /// screen's own control, bypassing the screen's checks. It shows what the desktop does when
    /// the screen's checks are not there: the guard time and the broker's own validation.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_send_allow_for(
        &mut self,
        lifetime_secs: u32,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        if let Some(pending) = self.access.pending(now) {
            let action = local_ui::Action::AllowFor {
                id: pending.id,
                lifetime_secs,
                keep,
            };
            self.access_action(&action, window, cx);
        }
    }

    /// Active timed approvals as `(id, uses, use limit, held)`.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_grants(&mut self) -> Vec<(u64, u32, u32, bool)> {
        let rows = self.access.grants();
        rows.iter()
            .map(|row| (row.id, row.used, row.use_limit, row.held))
            .collect()
    }

    /// Stop every timed approval, as **Stop all** on the lock screen will.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_stop_grants(&mut self) -> usize {
        self.access.stop_all_grants()
    }

    /// Whether the endpoint is open for held timed approvals while the vault is locked.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_serving_locked(&self) -> bool {
        self.access.serving_locked()
    }

    /// Move grant lifetimes by a test clock, in milliseconds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_set_grant_clock(&mut self, millis: std::sync::Arc<std::sync::atomic::AtomicU64>) {
        self.access.set_grant_clock(millis);
    }

    /// Memory inspection for tests: the SHA-256 of every field value the desktop still
    /// holds for local access, and whether a vault session exists. No value is returned.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_secret_inventory(&self) -> (Vec<[u8; 32]>, bool) {
        (self.access.held_value_digests(), self.session().is_some())
    }

    /// What held timed approvals ran while locked, as `(program, arguments, count)`. Read once.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_unlock_report(&mut self) -> Vec<(String, Vec<String>, u32)> {
        let report = self.access.take_unlock_report();
        report
            .into_iter()
            .map(|run| (run.program, run.arguments, run.count))
            .collect()
    }

    /// Every string the unlock report drew, in reading order. Empty when no report is shown.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_report_text(&self) -> Vec<String> {
        if self.unlock_report.is_empty() {
            return vec![];
        }
        local_ui::report::strings(&self.unlock_report)
    }

    /// Every string the lock screen's strip drew, in reading order. Empty when it is not shown.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn access_lock_text(&self) -> Vec<String> {
        match &self.screen {
            Screen::Locked(_) if self.access.serving_locked() && self.access.held_grants() > 0 => {
                local_ui::lock::lines(self.access.held_grants()).to_vec()
            }
            _ => vec![],
        }
    }

    /// **Stop all** on the lock screen. Stopping only reduces access, so it needs no password.
    fn stop_all_from_lock(&mut self, cx: &mut Context<Self>) {
        let ended = self.access.stop_all_grants();
        self.notice = Some(
            match ended {
                1 => "Stopped 1 timed approval.".to_owned(),
                count => format!("Stopped {count} timed approvals."),
            }
            .into(),
        );
        cx.notify();
    }

    /// Tell the vault pane where local access uses each entry, so an entry's detail view can
    /// list them and a delete or move can warn first. Names only: no value is read.
    fn refresh_entry_uses(&mut self, cx: &mut Context<Self>) {
        let Some(entity) = self.session() else {
            return;
        };
        let mut uses = vec![];
        if self.access.enabled() {
            let session = entity.read(cx);
            for row in self.access.projects(session) {
                for alias in self.access.project_aliases(session, &row.project).rows {
                    if let Some(bound) = alias.bound
                        && let Some(entry) = bound.entry
                    {
                        uses.push(crate::session::EntryUse {
                            entry,
                            project: Some((row.project.path.clone(), row.project.environment.clone())),
                            name: alias.alias,
                            field: bound.field,
                        });
                    }
                }
            }
            for binding in self.access.git_hosts(session) {
                if let Some(entry) = binding.entry {
                    uses.push(crate::session::EntryUse {
                        entry,
                        project: None,
                        name: binding.host,
                        field: binding.field,
                    });
                }
            }
        }
        // No notification: nothing on screen changes until the person opens an entry.
        entity.update(cx, |session, _| session.entry_uses = uses);
    }

    fn clear_scan_copy(&mut self, cx: &mut Context<Self>) {
        if let Some((_, clipboard)) = self.scan_copy.take()
            && let Some(entity) = self.session()
        {
            entity.update(cx, |session, cx| session.finish_copy(clipboard, cx));
        }
    }

    fn close_access_panel(&mut self, cx: &mut Context<Self>) {
        self.access.cancel_scan();
        self.clear_scan_copy(cx);
        self.access_panel = None;
        self.access_subscription = None;
    }

    fn close_access_for_vault_action(&mut self, cx: &mut Context<Self>) -> Option<Entity<Shell>> {
        self.close_access_panel(cx);
        self.access.suspend();
        self.access_notify.reset(&mut notify::System(cx));
        cx.notify();
        self.shell()
    }

    fn guard_access(&mut self, cx: &mut Context<Self>) {
        if !self.access.enabled() {
            return;
        }
        if self.access.suspended() {
            // A save suspends local access and ends no approval. The idle time still does.
            let idle = self
                .session()
                .is_some_and(|s| self.covered.is_some() || self.is_idle(s.read(cx), cx));
            if idle && self.access.end_unmarked_at_idle() {
                self.refresh_access_panel(cx);
                cx.notify();
            }
            return;
        }
        let Some(entity) = self.session() else {
            if let Err(reason) = self.access.vault_left(false) {
                self.notice = Some(reason.into());
            }
            self.access_notify.reset(&mut notify::System(cx));
            return;
        };
        let session = entity.read(cx);
        let idle = self.covered.is_some() || self.is_idle(session, cx);
        let vault_action = session.is_busy() || session.access_generation != self.access_generation;
        let suspended = idle || vault_action;
        if vault_action {
            self.access.suspend();
            if idle {
                self.access.end_unmarked_at_idle();
            }
        } else if idle {
            // Idle suspension spares a timed approval marked to keep working.
            self.access.suspend_idle();
        }
        let revised = !suspended && self.access.observe_revision(session.revision);
        let ended = if revised {
            // A change the app made: end an approval whose entry changed now, not at the next tick.
            self.access
                .compare_after_change(session, cx.background_executor().now())
        } else {
            false
        };
        if ended {
            self.show_access_notice(cx);
        }
        if suspended || revised {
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
        // Approvals queued behind the visible card: the live ones less the card and the project
        // requests, which are counted on their own.
        let behind = self
            .access
            .waiting_requests(now)
            .iter()
            .filter(|waiting| matches!(waiting, crate::access::notify::Waiting::Approval(_)))
            .count()
            .saturating_sub(usize::from(pending.is_some()));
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
            behind,
            add_guarded,
            pairing_code: self.access.pairing_code().map(str::to_owned),
            clients: self.access.clients(),
            browsers: self.browser_states(),
            history: self.access.history_rows(),
            grants: self.access.grants(),
            grant_cap: self.access.grant_cap_reached(),
            home: match &self.browser_paths {
                Some((home, _)) => Some(home.clone()),
                None => std::env::var_os("HOME").map(PathBuf::from),
            },
            ..Default::default()
        };
        let Some(entity) = self.session() else {
            return state;
        };
        let session = entity.read(cx);
        if state.enabled && !state.suspended && !session.is_covered() {
            state.scanning = self.access.scanning();
            if !state.scanning {
                state.scan = self.access.scan_display();
            }
        }
        state.projects = self.access.projects(session);
        state.git_hosts = self.access.git_hosts(session);
        state.idle_minutes = session.idle_minutes;
        state.paused = state
            .projects
            .iter()
            .filter(|row| self.access.project_paused(&row.project))
            .map(|row| row.project.clone())
            .collect();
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
        if let (Some(alias), Some(open)) = (&query.suggest, &query.opened) {
            state.suggestion = self.suggestion_for(session, alias, open);
        }
        state
    }

    /// The entry and field the same alias name is bound to for a run in another project of this
    /// vault, when that entry can still be bound. A suggestion only: nothing is bound by it.
    fn suggestion_for(
        &self,
        session: &crate::session::Session,
        alias: &str,
        open: &crate::access::ProjectKey,
    ) -> Option<local_ui::Suggestion> {
        let service = session.access_service()?;
        let candidates = service.access_candidates(jiff::Timestamp::now().as_second());
        for row in self.access.projects(session) {
            if row.project == *open {
                continue;
            }
            for bound in self
                .access
                .project_aliases(session, &row.project)
                .rows
                .into_iter()
                .filter(|found| found.alias == alias)
                .filter_map(|found| found.bound)
                .filter(|bound| bound.purpose == crate::access::BindingPurpose::Run)
            {
                let Some(entry) = bound.entry else { continue };
                let Some(found) = candidates.iter().find(|candidate| candidate.id == entry) else {
                    continue;
                };
                let Ok(fields) = self.access.eligible_fields(session, entry) else {
                    continue;
                };
                if fields.contains(&bound.field) {
                    return Some(local_ui::Suggestion {
                        project: row.project,
                        entry,
                        title: found.title.clone(),
                        field: bound.field,
                    });
                }
            }
        }
        None
    }

    /// The window became active: every allow action waits [`local_ui::ALLOW_GUARD`] again,
    /// counted from now, here and in the broker. **Deny** and **Not now** stay available.
    fn restart_guards(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if let Some((_, shown)) = self.access_shown.as_mut() {
            *shown = now;
        }
        for shown in self.project_shown.values_mut() {
            *shown = now;
        }
        self.access.window_activated(now);
        if self.access_panel.is_some() {
            self.refresh_access_panel(cx);
        }
        cx.notify();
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
        let Some(panel) = self.access_panel.clone().filter(|_| self.covered.is_none()) else {
            // Under a cover the screen is not drawn, so no card on it may count as shown.
            return;
        };
        // A terminal showed a known project, or one was just added. The screen follows it
        // inside the window. The window itself is never raised or activated for this.
        if let Some(key) = self.access.take_focus() {
            panel.update(cx, |panel, cx| panel.show_project(key, cx));
        }
        let query = panel.read(cx).query(cx);
        let state = self.access_state(&query, cx);
        if let Some((copied, _)) = self.scan_copy
            && state.scan.as_ref().is_none_or(|scan| scan.generation != copied)
        {
            self.clear_scan_copy(cx);
        }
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
        } else if let Some(notice) = notice
            && let Some(session) = self.session()
        {
            session.update(cx, |_, cx| cx.emit(notice.into_notification()));
        }
    }

    // @see docs/specs/300-local-access/spec.md [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    /// Show the reason for a broker-initiated end. Only fixed messages may cross a lock.
    fn show_access_notice(&mut self, cx: &mut Context<Self>) {
        let visible = self.covered.is_none() && self.session().is_some();
        if let Some(text) = self.access.take_notice() {
            if visible {
                self.show_access_result(Err(text.to_owned()), cx);
            } else {
                self.notice = Some(text.into());
            }
            cx.notify();
        }
        if let Some(text) = self.access.take_ended_notice()
            && visible
        {
            self.show_access_result(Err(text), cx);
            cx.notify();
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
        // The entry detail's link to a project: show that project first.
        if let Some((path, environment)) = entity.update(cx, |s, _| s.project_link.take()) {
            let key = crate::access::ProjectKey { path, environment };
            if let Some(panel) = &self.access_panel {
                panel.update(cx, |panel, cx| panel.show_project(key, cx));
            }
        }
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
                        if app.access.serving_locked() {
                            // The vault is locked. Only timed approvals marked to keep
                            // working are served, until the last of them ends.
                            // After an unlock the open vault is passed, so every held
                            // value is compared with it until local access is rejoined.
                            let open = app.session();
                            let now = cx.background_executor().now();
                            if app.access.tick(open.as_ref().map(|entity| entity.read(cx)), now) {
                                cx.notify();
                            }
                            app.show_access_notice(cx);
                            return app.access.serving_locked();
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
                        let changed = app.access.tick(Some(entity.read(cx)), now);
                        app.show_access_notice(cx);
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
        // A folder picker of this screen can answer after the window was covered.
        if self.covered.is_some() {
            return;
        }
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
                self.close_access_panel(cx);
                if let Some(shell) = self.shell() {
                    let focus = shell.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
                return;
            }
            Action::CancelScan => {
                if self.access.scanning() {
                    self.access.cancel_scan();
                }
                self.refresh_access_panel(cx);
                return;
            }
            Action::DismissScan(generation) => {
                self.access.dismiss_scan(*generation);
                self.refresh_access_panel(cx);
                return;
            }
            Action::CopyScan(generation) => {
                if serving
                    && self.access_panel.is_some()
                    && !session.is_covered()
                    && !self.access.scanning()
                    && let Some(report) = self.access.scan_display()
                    && report.generation == *generation
                    && !report.text.is_empty()
                {
                    let clipboard = entity.update(cx, |session, cx| {
                        session.copy_secret(report.text, "Scan report", cx);
                        session.clipboard_generation()
                    });
                    self.scan_copy = Some((*generation, clipboard));
                    self.show_access_result(Ok(Some("Copied the scan report.".into())), cx);
                }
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
            Action::Decide { id, allow: true, .. } | Action::AllowFor { id, .. } if !self.may_allow(*id, now) => return,
            // The same holds for Add on a project request: nothing is added or read.
            Action::ConfirmProject(id) if !self.may_add(*id, now) => return,
            Action::StopGrant(id) => self
                .access
                .stop_grant(*id)
                .map(|()| "Stopped the timed approval. The next request asks again.".to_owned()),
            Action::Pause => {
                self.access.pause_all();
                Ok("Paused local access. Every request is refused and every timed approval has ended.".to_owned())
            }
            Action::PauseProject(key) => {
                self.access.pause_project(key, now);
                Ok(format!(
                    "Paused {}. Its requests are refused and its timed approvals have ended.",
                    local_ui::project_label(key)
                ))
            }
            Action::ResumeProject(key) => {
                self.access.resume_project(key);
                Ok(format!("Resumed {}.", local_ui::project_label(key)))
            }
            Action::Disable => {
                self.paired_clients = self.access.has_paired_clients();
                let audit = self.access.disable();
                audit.map(|()| "Local access is off for this vault. Paired clients cannot send requests.".to_owned())
            }
            Action::Enable if can_use => {
                self.access_generation = session.access_generation;
                let result = self.access.enable(session);
                if result.is_ok() {
                    self.access_notify.turned_on(&mut notify::System(cx));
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
            Action::AllowFor {
                id,
                lifetime_secs,
                keep,
            } if serving => {
                // Read what the card showed before the answer removes it.
                let subject = self
                    .access
                    .pending(now)
                    .filter(|request| request.id == *id)
                    .map(|request| decision_subject(&request));
                self.access
                    .approve_for(*id, *lifetime_secs, *keep, session, now)
                    .map(|()| {
                        let time = local_ui::lifetime_text(*lifetime_secs);
                        let after = if *keep {
                            " It keeps working after the vault locks."
                        } else {
                            ""
                        };
                        match subject {
                            Some(subject) => format!("Allowed for {time}: {}.{after}", subject.text()),
                            None => format!("Allowed the request for {time}.{after}"),
                        }
                    })
            }
            Action::ConfirmProject(id) if serving => {
                let copying = self
                    .access
                    .project_requests(now)
                    .iter()
                    .any(|r| r.id == *id && r.offer.is_some());
                self.access.confirm_project(session, *id, now).map(|key| {
                    let label = local_ui::project_label(&key);
                    if copying {
                        format!("Copied bindings to {label}. Command approval is still required.")
                    } else if self
                        .access
                        .project_requests(now)
                        .iter()
                        .any(|r| r.project == key && r.offer.is_some())
                    {
                        format!("Added project {label}. Review the suggested bindings.")
                    } else {
                        format!("Added project {label}. Bind its aliases below.")
                    }
                })
            }
            Action::DeclineProject(id) => {
                let request = self.access.project_requests(now).into_iter().find(|r| r.id == *id);
                self.access.decline_project(*id, now).map(|()| match request {
                    Some(r) if r.offer.is_some() => "No bindings copied. You can bind aliases manually.".to_owned(),
                    Some(r) => format!(
                        "Dismissed the request to add {}. Nothing was read from the folder.",
                        local_ui::project_label(&r.project)
                    ),
                    None => "Dismissed the project request.".to_owned(),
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
            Action::AddGitHost { host, entry, field } if serving => {
                let result = self.access.bind_git_host(session, host, *entry, field);
                if result.is_ok()
                    && let Some(panel) = &self.access_panel
                {
                    panel.update(cx, local_ui::Panel::git_host_saved);
                }
                result.map(|()| {
                    format!(
                        "Added Git host {}. Every request for it asks you.",
                        local_ui::display_text(host)
                    )
                })
            }
            Action::RemoveGitHost { id, host } => self
                .access
                .remove_git_host(id, now)
                .map(|()| format!("Removed Git host {}.", local_ui::display_text(host))),
            Action::Revoke { id, label } => self
                .access
                .revoke_client(id)
                .map(|()| format!("Revoked {label}. It can no longer send requests.")),
            Action::ResumeClient { id, label } => self
                .access
                .resume_client(id, now)
                .map(|()| format!("Resumed {label}. It can send requests again.")),
            Action::SetClientUse { id, label, pairing_use } => {
                self.access.set_client_use(id, *pairing_use, now).map(|()| {
                    format!(
                        "Set {label} to {}. Its timed approvals have ended.",
                        local_ui::use_text(Some(*pairing_use))
                    )
                })
            }
            _ => Err("Finish the current vault action, then resume local access.".to_string()),
        }
        .map(Some)
        // A failure says what was not done, then why.
        .map_err(|reason| format!("Could not {}. {reason}", attempted(action)));
        self.sync_access_indicator(now, cx);
        self.refresh_entry_uses(cx);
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
    let first = local_ui::display_text(request.details.first().map_or("", String::as_str));
    if let Some(run) = &request.run {
        let project = request
            .project
            .as_ref()
            .map(|path| local_ui::display_text(&path.display().to_string()))
            .unwrap_or_default();
        let environment = request.environment.as_deref().unwrap_or("default");
        Subject::Other(format!(
            "{} for {project} (environment {}) requested by {}",
            local_ui::display_text(&run.program),
            local_ui::display_text(environment),
            local_ui::display_text(&run.recipient)
        ))
    } else if let Some(git) = &request.git {
        // The path stays on the card. A notice outlives it.
        Subject::Other(format!(
            "a Git credential for {} requested by {}",
            local_ui::display_text(&git.host),
            local_ui::display_text(&git.recipient)
        ))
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
        Action::AllowFor { lifetime_secs, .. } => {
            format!("allow the request for {}", local_ui::lifetime_text(*lifetime_secs))
        }
        Action::StopGrant(_) => "stop the timed approval".to_owned(),
        Action::Pause => "pause local access".to_owned(),
        Action::PauseProject(key) => format!("pause {}", local_ui::project_label(key)),
        Action::ResumeProject(key) => format!("resume {}", local_ui::project_label(key)),
        Action::ConfirmProject(_) => "add the requested project".to_owned(),
        Action::DeclineProject(_) => "dismiss the project request".to_owned(),
        Action::AddProject { folder, environment } => format!(
            "add project {} (environment {})",
            local_ui::display_text(&folder.display().to_string()),
            environment.as_deref().unwrap_or("default")
        ),
        Action::RemoveProject(key) => format!("remove project {}", local_ui::project_label(key)),
        Action::Bind { alias, field, .. } => format!("bind {alias} to the field {}", local_ui::display_text(field)),
        Action::Unbind { alias, .. } => format!("remove the binding of {alias}"),
        Action::AddGitHost { host, .. } => format!("add Git host {}", local_ui::display_text(host)),
        Action::RemoveGitHost { host, .. } => format!("remove Git host {}", local_ui::display_text(host)),
        Action::Revoke { label, .. } => format!("revoke {label}"),
        Action::ResumeClient { label, .. } => format!("resume {label}"),
        Action::SetClientUse { label, pairing_use, .. } => {
            format!("set {label} to {}", local_ui::use_text(Some(*pairing_use)))
        }
        Action::ConfigureBrowser(browser, _) => format!("change the {} registration", browser.label()),
        Action::CancelScan | Action::DismissScan(_) | Action::CopyScan(_) | Action::Back | Action::Refresh => {
            "finish this step".to_owned()
        }
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64", debug_assertions))]
#[path = "access/workflow_e2e.rs"]
mod workflow_e2e;
