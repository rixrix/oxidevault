//! The strip on the lock screen: how many timed approvals are still working, and **Stop all**.
//!
//! Stopping only reduces access, so it asks for no password. The strip shows a count and fixed
//! words. It never shows a project path, a program, an argument or a key name: whoever stands at
//! a locked screen learns that something runs, not what.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-18] [DES-SCREENS] [DES-GRANT]

use gpui::{App, ClickEvent, Div, ParentElement as _, Styled as _, Window};
use gpui_component::ActiveTheme as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Sizable as _, h_flex, v_flex};

use super::tagged;

/// Every string the strip draws for `count` working approvals, in reading order. The strip is
/// built from these, so a test that lists them has listed everything on it.
pub(crate) fn lines(count: usize) -> [String; 3] {
    let noun = if count == 1 {
        "timed approval is"
    } else {
        "timed approvals are"
    };
    [
        format!("{count} {noun} still working while the vault is locked."),
        "Stop all".to_owned(),
        "Stopping needs no password. Unlock the vault to see what ran.".to_owned(),
    ]
}

/// The same strip over the cover of an idle vault with unsaved changes. The vault is hidden there
/// and not locked, so it makes no promise about the report that an unlock shows.
pub(crate) fn covered_lines(count: usize) -> [String; 3] {
    let noun = if count == 1 {
        "timed approval is"
    } else {
        "timed approvals are"
    };
    [
        format!("{count} {noun} still working while the vault is hidden."),
        "Stop all".to_owned(),
        "Stopping needs no password.".to_owned(),
    ]
}

/// The strip, built from [`lines`] or [`covered_lines`]. `stop_all` runs on **Stop all**.
pub(crate) fn strip(
    text: [String; 3],
    cx: &App,
    stop_all: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let [summary, stop, hint] = text;
    let theme = cx.theme();
    tagged(
        "lock-grants",
        h_flex()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(tagged("lock-grants-count", summary).text_sm())
                    .child(
                        tagged("lock-grants-hint", hint)
                            .text_xs()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .child(tagged(
                "lock-stop-all",
                Button::new("lock-stop-all")
                    .small()
                    .danger()
                    .label(stop)
                    .on_click(stop_all),
            )),
    )
    .px_3()
    .py_2()
    .border_b_1()
    .border_color(theme.border)
}
