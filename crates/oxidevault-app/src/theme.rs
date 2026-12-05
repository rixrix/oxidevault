//! Appearance: follow the system light/dark setting, plus the few small building blocks the
//! panes share so spacing, icons and cards look the same everywhere (theme colours only).
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-11] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, App, Div, ElementId, Hsla, ParentElement as _, SharedString, Styled as _, Window, div, px};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, Theme, h_flex, v_flex};

use crate::icons::{Ph, icon};

pub fn init(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}

/// A small Phosphor icon in `color` (16 px by default; pass a size for others).
pub fn icon_sm(name: Ph, color: Hsla) -> Icon {
    icon(name).size_4().text_color(color)
}

/// A quiet icon-only button with a tooltip, for actions that sit next to a value.
pub fn icon_button(id: impl Into<ElementId>, name: Ph, tooltip: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().small().icon(icon(name)).tooltip(tooltip)
}

/// A rounded card with a subtle border; rows go inside, separated with [`divided`].
pub fn card(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .overflow_hidden()
        .flex_shrink_0()
}

/// Put `rows` into a card with a divider line between neighbours.
pub fn divided(rows: Vec<AnyElement>, cx: &App) -> Div {
    let border = cx.theme().border;
    let last = rows.len().saturating_sub(1);
    card(cx).children(rows.into_iter().enumerate().map(move |(i, row)| {
        div()
            .w_full()
            .when(i != last, move |el| el.border_b_1().border_color(border))
            .child(row)
    }))
}

/// A small muted section heading, optionally with a leading icon.
pub fn section_title(text: impl Into<SharedString>, lead: Option<Ph>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_1p5()
        .items_center()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(muted)
        .when_some(lead, move |el, name| el.child(icon_sm(name, muted).size(px(14.))))
        .child(text.into())
}

/// A rounded tile with an icon, used as the "avatar" of headers and dialogs.
pub fn icon_tile(name: Ph, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_lg()
        .bg(theme.accent)
        .child(icon(name).size(px(size * 0.5)).text_color(theme.primary))
}
