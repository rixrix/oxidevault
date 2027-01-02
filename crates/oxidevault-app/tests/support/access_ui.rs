//! Shared production-control harness for local access on macOS.
//!
//! @see docs/specs/300-local-access/spec.md [FR-1]
//! @see docs/specs/300-local-access/design.md [DES-OVR]

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::{actions, app::OxideVault};

// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
pub(crate) fn open(
    path: PathBuf,
    profile: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<OxideVault>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut opened = None;
    let window = cx.add_window(|window, cx| {
        let app = cx.new(|cx| OxideVault::with_access_root(Some(path), profile, window, cx));
        opened = Some(app.clone());
        gpui_component::Root::new(app, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    cx.simulate_input("ov-fixture-password");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let app = opened.expect("desktop");
    assert!(
        app.read_with(cx, |app, _| app.session().is_some()),
        "synthetic fixture unlock"
    );
    (app, cx)
}

pub(crate) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Click a control. **Allow once**, **Allow for…** and **Add** on a project request ignore
/// input for half a second after their card appears, so this waits that out first. Use
/// [`click_at_once`] to click inside that time.
pub(crate) fn click(id: &'static str, cx: &mut VisualTestContext) {
    if id == "access-allow" || id == "access-allow-for" || id.starts_with("project-request-add-") {
        // The first draw puts the card on screen, which starts its guard.
        draw(cx);
        cx.background_executor.advance_clock(Duration::from_millis(700));
    }
    click_at_once(id, cx);
}

/// Click a control now, without letting any time pass first.
#[allow(dead_code, reason = "not every test binary clicks inside the guard time")]
pub(crate) fn click_at_once(id: &'static str, cx: &mut VisualTestContext) {
    draw(cx);
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    draw(cx);
}

/// Wait until a control is no longer drawn, as when the desktop withdraws a card.
#[allow(dead_code, reason = "not every test binary waits for a card to go")]
pub(crate) fn wait_gone(id: &'static str, cx: &mut VisualTestContext) {
    for _ in 0..150 {
        cx.background_executor.advance_clock(Duration::from_millis(100));
        draw(cx);
        if cx.debug_bounds(id).is_none() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {id} to go");
}

pub(crate) fn wait_for(id: &'static str, cx: &mut VisualTestContext) {
    for _ in 0..150 {
        cx.background_executor.advance_clock(Duration::from_millis(100));
        draw(cx);
        if cx.debug_bounds(id).is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {id}");
}
