//! Appearance: one copper accent for light and dark, laid over the toolkit theme, plus the few
//! small building blocks the panes share so spacing, icons and cards look the same everywhere.
//!
//! The palette lives here and nowhere else: panes ask the theme for `primary`, `accent`, `link`
//! and friends, never for a literal colour. Every foreground/background pair the UI relies on is
//! listed in [`required_pairs`] and checked against WCAG AA by the unit tests, in both modes.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-2]
//! @see docs/specs/200-desktop-shell/design.md [DES-PANES]
//! @see docs/specs/200-desktop-shell/spec.md [NFR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-PANES]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, ParentElement as _, Rgba, SharedString,
    Styled as _, Window, div, px, rgb,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, Theme, ThemeColor, h_flex, v_flex};

use crate::generator::Strength;
use crate::icons::{Ph, icon};
use crate::prefs::{Appearance, Prefs};

// @see docs/specs/200-desktop-shell/spec.md [FR-2]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
/// Keep the thumb outside the scrolling content. GPUI reads the same offset and
/// viewport used by wheel and keyboard scrolling, and hides an unneeded track.
/// Change the track identity when filtering or resizing can hide overflow. A hidden GPUI thumb
/// misses mouse-up and could otherwise keep dragging on the next gesture.
pub(crate) fn pane_viewport(
    name: &'static str,
    window: &Window,
    generation: usize,
    handle: &(impl gpui_component::scroll::ScrollbarHandle + Clone),
    content: impl gpui::IntoElement,
) -> gpui::Div {
    use gpui_component::scroll::{Scrollbar, ScrollbarMode};

    let viewport = window.viewport_size();
    let track = format!(
        "{name}-{generation}-{}-{}",
        f32::from(viewport.width),
        f32::from(viewport.height)
    );
    gpui::div()
        .relative()
        .size_full()
        .debug_selector(move || name.into())
        .child(content)
        .child(Scrollbar::vertical(handle).id(track).mode(ScrollbarMode::Always))
}

/// Every colour the app overrides, as 0xRRGGBB. One set per mode; the accent hue is a copper
/// (`primary`, `accent`, `link`, `ring`), the greys are warm, and red, amber and green only
/// appear for danger, warning and success.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub background: u32,
    pub foreground: u32,
    pub muted: u32,
    pub muted_foreground: u32,
    pub border: u32,
    /// Outline of inputs and switches: stronger than `border`, at least 3:1 on the background.
    pub control_border: u32,
    pub popover: u32,
    pub sidebar: u32,
    pub primary: u32,
    pub primary_hover: u32,
    pub primary_active: u32,
    pub on_primary: u32,
    /// Soft copper tint: selected rows, tiles, hover of quiet buttons.
    pub accent: u32,
    pub on_accent: u32,
    pub secondary: u32,
    pub secondary_hover: u32,
    pub secondary_active: u32,
    pub on_secondary: u32,
    pub link: u32,
    pub link_hover: u32,
    pub ring: u32,
    pub danger: u32,
    pub danger_hover: u32,
    pub danger_active: u32,
    pub on_danger: u32,
    pub warning: u32,
    pub warning_hover: u32,
    pub warning_active: u32,
    pub on_warning: u32,
    pub success: u32,
    pub success_hover: u32,
    pub success_active: u32,
    pub on_success: u32,
    /// Dialog scrim colour and opacity.
    pub scrim: u32,
    pub scrim_alpha: f32,
    /// Opacity of the copper over the background for selected text.
    pub selection_alpha: f32,
}

pub const LIGHT: Palette = Palette {
    background: 0xFBF9F6,
    foreground: 0x1E1A17,
    muted: 0xF0ECE7,
    muted_foreground: 0x5F574F,
    border: 0xDDD6CE,
    control_border: 0x8B8178,
    popover: 0xFFFFFF,
    sidebar: 0xF5F1EC,
    primary: 0xA9441A,
    primary_hover: 0x8F3814,
    primary_active: 0x7A2F10,
    on_primary: 0xFFFFFF,
    accent: 0xF8E4D8,
    on_accent: 0x4A1E0C,
    secondary: 0xEFEAE4,
    secondary_hover: 0xE7E1DA,
    secondary_active: 0xDED7CF,
    on_secondary: 0x2A2420,
    link: 0x9A3D16,
    link_hover: 0x7A2F10,
    ring: 0xC0562A,
    danger: 0xB3261E,
    danger_hover: 0x9A1F18,
    danger_active: 0x851A14,
    on_danger: 0xFFFFFF,
    warning: 0x8A5A00,
    warning_hover: 0x744B00,
    warning_active: 0x5E3D00,
    on_warning: 0xFFFFFF,
    success: 0x1E6B3A,
    success_hover: 0x185A31,
    success_active: 0x134A28,
    on_success: 0xFFFFFF,
    scrim: 0x1E140C,
    scrim_alpha: 0.45,
    selection_alpha: 0.22,
};

pub const DARK: Palette = Palette {
    background: 0x171411,
    foreground: 0xF3EEE9,
    muted: 0x24201C,
    muted_foreground: 0xB3AAA1,
    border: 0x3A342E,
    control_border: 0x7D746B,
    popover: 0x1F1B17,
    sidebar: 0x1C1814,
    primary: 0xE58A5C,
    primary_hover: 0xEE9C72,
    primary_active: 0xF4AE8A,
    on_primary: 0x1A0F09,
    accent: 0x3B2A20,
    on_accent: 0xFBE7DB,
    secondary: 0x2C2722,
    secondary_hover: 0x363029,
    secondary_active: 0x40382F,
    on_secondary: 0xEDE7E1,
    link: 0xF0A07A,
    link_hover: 0xF6B696,
    ring: 0xE58A5C,
    danger: 0xF2766C,
    danger_hover: 0xF68B82,
    danger_active: 0xF9A199,
    on_danger: 0x2A0A07,
    warning: 0xE3A63A,
    warning_hover: 0xEBB555,
    warning_active: 0xF1C36F,
    on_warning: 0x241700,
    success: 0x5FC184,
    success_hover: 0x77CC97,
    success_active: 0x8FD6A9,
    on_success: 0x07200F,
    scrim: 0x000000,
    scrim_alpha: 0.62,
    selection_alpha: 0.38,
};

fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Palette {
    /// The palette for the current mode.
    fn of(is_dark: bool) -> &'static Palette {
        if is_dark { &DARK } else { &LIGHT }
    }

    fn scrim_color(&self) -> Hsla {
        hsla(self.scrim).opacity(self.scrim_alpha)
    }

    fn selection_color(&self) -> Hsla {
        hsla(self.primary).opacity(self.selection_alpha)
    }

    /// Lay this palette over the toolkit's colours.
    fn apply(&self, c: &mut ThemeColor) {
        c.background = hsla(self.background);
        c.foreground = hsla(self.foreground);
        c.muted = hsla(self.muted);
        c.muted_foreground = hsla(self.muted_foreground);
        c.border = hsla(self.border);
        c.input = hsla(self.control_border);
        c.popover = hsla(self.popover);
        c.popover_foreground = hsla(self.foreground);
        c.group_box = hsla(self.sidebar);
        c.group_box_foreground = hsla(self.foreground);

        c.sidebar = hsla(self.sidebar);
        c.sidebar_foreground = hsla(self.foreground);
        c.sidebar_border = hsla(self.border);
        c.sidebar_accent = hsla(self.accent);
        c.sidebar_accent_foreground = hsla(self.on_accent);
        c.sidebar_primary = hsla(self.primary);
        c.sidebar_primary_foreground = hsla(self.on_primary);

        c.primary = hsla(self.primary);
        c.primary_hover = hsla(self.primary_hover);
        c.primary_active = hsla(self.primary_active);
        c.primary_foreground = hsla(self.on_primary);
        c.button_primary = hsla(self.primary);
        c.button_primary_hover = hsla(self.primary_hover);
        c.button_primary_active = hsla(self.primary_active);
        c.button_primary_foreground = hsla(self.on_primary);

        c.accent = hsla(self.accent);
        c.accent_foreground = hsla(self.on_accent);
        c.list_active = hsla(self.accent);
        c.list_active_border = hsla(self.primary);
        c.list_hover = hsla(self.muted);
        // Without these a table keeps the toolkit's own colours, which are near black on dark.
        c.table = hsla(self.background);
        c.table_head = hsla(self.muted);
        c.table_head_foreground = hsla(self.muted_foreground);
        c.table_foot = hsla(self.muted);
        c.table_foot_foreground = hsla(self.muted_foreground);
        c.table_even = hsla(self.background);
        c.table_hover = hsla(self.muted);
        c.table_active = hsla(self.accent);
        c.table_active_border = hsla(self.primary);
        c.table_row_border = hsla(self.border);
        c.drop_target = hsla(self.accent);
        c.drag_border = hsla(self.primary);

        c.secondary = hsla(self.secondary);
        c.secondary_hover = hsla(self.secondary_hover);
        c.secondary_active = hsla(self.secondary_active);
        c.secondary_foreground = hsla(self.on_secondary);
        c.button = hsla(self.secondary);
        c.button_hover = hsla(self.secondary_hover);
        c.button_active = hsla(self.secondary_active);
        c.button_foreground = hsla(self.on_secondary);
        c.button_secondary = hsla(self.secondary);
        c.button_secondary_hover = hsla(self.secondary_hover);
        c.button_secondary_active = hsla(self.secondary_active);
        c.button_secondary_foreground = hsla(self.on_secondary);

        c.link = hsla(self.link);
        c.link_hover = hsla(self.link_hover);
        c.link_active = hsla(self.link_hover);
        c.ring = hsla(self.ring);
        c.selection = self.selection_color();
        c.caret = hsla(self.primary);

        c.danger = hsla(self.danger);
        c.danger_hover = hsla(self.danger_hover);
        c.danger_active = hsla(self.danger_active);
        c.danger_foreground = hsla(self.on_danger);
        c.button_danger = hsla(self.danger);
        c.button_danger_hover = hsla(self.danger_hover);
        c.button_danger_active = hsla(self.danger_active);
        c.button_danger_foreground = hsla(self.on_danger);

        c.warning = hsla(self.warning);
        c.warning_hover = hsla(self.warning_hover);
        c.warning_active = hsla(self.warning_active);
        c.warning_foreground = hsla(self.on_warning);
        c.button_warning = hsla(self.warning);
        c.button_warning_hover = hsla(self.warning_hover);
        c.button_warning_active = hsla(self.warning_active);
        c.button_warning_foreground = hsla(self.on_warning);

        c.success = hsla(self.success);
        c.success_hover = hsla(self.success_hover);
        c.success_active = hsla(self.success_active);
        c.success_foreground = hsla(self.on_success);
        c.button_success = hsla(self.success);
        c.button_success_hover = hsla(self.success_hover);
        c.button_success_active = hsla(self.success_active);
        c.button_success_foreground = hsla(self.on_success);

        c.progress_bar = hsla(self.primary);
        c.slider_bar = hsla(self.primary);
        c.slider_thumb = hsla(self.primary);
        c.switch = hsla(self.control_border);
        c.switch_thumb = hsla(self.popover);
        // The toolkit's own overlay colour is nearly invisible; give it a real scrim.
        c.overlay = self.scrim_color();
    }
}

/// Follow the system light/dark setting and lay the accent palette over it, now and whenever
/// the system appearance changes.
pub fn init(window: &mut Window, cx: &mut App) {
    follow_system(Some(window), cx);
    window
        .observe_window_appearance(|window, cx| follow_system(Some(window), cx))
        .detach();
}

// @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
// @see docs/specs/220-preferences/design.md [DES-WRITE]
pub(crate) fn follow_system(window: Option<&mut Window>, cx: &mut App) {
    use gpui_component::ThemeMode;
    match Prefs::load().appearance {
        Appearance::System => Theme::sync_system_appearance(window, cx),
        Appearance::Light => Theme::change(ThemeMode::Light, window, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
    apply_palette(cx);
}

/// Lay the palette for the current mode over the toolkit theme. Switching mode reloads the
/// toolkit colours, so call this after every mode change.
pub fn apply_palette(cx: &mut App) {
    let palette = Palette::of(cx.theme().is_dark());
    Theme::update(cx, |theme| palette.apply(&mut theme.colors));
}

/// The dialog scrim: dark enough to push the window behind it back in both modes.
pub fn scrim(cx: &App) -> Hsla {
    cx.theme().overlay
}

/// `color` at `alpha` laid over `base`: the solid colour a tinted fill appears as.
pub fn tint(color: Hsla, alpha: f32, base: Hsla) -> Hsla {
    let (c, b) = (Rgba::from(color), Rgba::from(base));
    let mix = |top: f32, below: f32| top * alpha + below * (1. - alpha);
    Rgba {
        r: mix(c.r, b.r),
        g: mix(c.g, b.g),
        b: mix(c.b, b.b),
        a: 1.,
    }
    .into()
}

/// The fill of a warning strip (the warning colour, faintly, over the page).
pub const WARNING_TINT: f32 = 0.12;

/// WCAG relative luminance of an opaque colour.
fn luminance(color: Hsla) -> f32 {
    let c = Rgba::from(color);
    let lin = |v: f32| {
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio between two opaque colours, 1.0 to 21.0.
pub fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The minimum for normal text.
pub const TEXT_CONTRAST: f32 = 4.5;
/// The minimum for icons, large text and control outlines.
pub const GRAPHIC_CONTRAST: f32 = 3.0;

/// A foreground/background pair the UI uses, and the contrast it must reach.
#[derive(Debug, Clone, Copy)]
pub struct Pair {
    pub name: &'static str,
    pub foreground: Hsla,
    pub background: Hsla,
    pub minimum: f32,
}

impl Pair {
    pub fn ratio(&self) -> f32 {
        contrast_ratio(self.foreground, self.background)
    }
}

// @see docs/specs/200-desktop-shell/spec.md [NFR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
/// Every pair the panes draw, read from the live theme colours. A pane that introduces a new
/// combination adds it here.
pub fn required_pairs(c: &ThemeColor) -> Vec<Pair> {
    let pair = |name, foreground, background, minimum| Pair {
        name,
        foreground,
        background,
        minimum,
    };
    let text = |name, foreground, background| pair(name, foreground, background, TEXT_CONTRAST);
    let graphic = |name, foreground, background| pair(name, foreground, background, GRAPHIC_CONTRAST);
    let warning_strip = tint(c.warning, WARNING_TINT, c.background);
    // In dark mode the toolkit fills inputs with the outline colour at 30% over the page.
    let input_fill = tint(c.input, 0.3, c.background);
    let selected_text = tint(Hsla { a: 1., ..c.selection }, c.selection.a, c.background);
    vec![
        text("text on page", c.foreground, c.background),
        text("text on muted", c.foreground, c.muted),
        text("text on dialog", c.popover_foreground, c.popover),
        text("text on sidebar", c.sidebar_foreground, c.sidebar),
        text("quiet text on page", c.muted_foreground, c.background),
        text("quiet text on muted", c.muted_foreground, c.muted),
        text("quiet text on dialog", c.muted_foreground, c.popover),
        text("quiet text on sidebar", c.muted_foreground, c.sidebar),
        text("quiet text on selected row", c.muted_foreground, c.accent),
        text("text on selected row", c.accent_foreground, c.accent),
        text("table heading", c.table_head_foreground, c.table_head),
        text("text in a table", c.foreground, c.table),
        text("quiet text in a table", c.muted_foreground, c.table),
        text("primary button", c.primary_foreground, c.primary),
        text("primary button hover", c.primary_foreground, c.primary_hover),
        text("primary button pressed", c.primary_foreground, c.primary_active),
        text("secondary button", c.secondary_foreground, c.secondary),
        text("secondary button hover", c.secondary_foreground, c.secondary_hover),
        text("secondary button pressed", c.secondary_foreground, c.secondary_active),
        text("link on page", c.link, c.background),
        text("link on dialog", c.link, c.popover),
        text("link hover on page", c.link_hover, c.background),
        text("danger text on page", c.danger, c.background),
        text("danger text on dialog", c.danger, c.popover),
        text("danger button", c.danger_foreground, c.danger),
        text("danger button hover", c.danger_foreground, c.danger_hover),
        text("danger button pressed", c.danger_foreground, c.danger_active),
        text("warning text on page", c.warning, c.background),
        text("warning text on dialog", c.warning, c.popover),
        text("warning strip text", c.foreground, warning_strip),
        text("warning strip label", c.warning, warning_strip),
        text("success text on page", c.success, c.background),
        text("success text on dialog", c.success, c.popover),
        graphic("strength meter segment on dialog", c.success, c.popover),
        graphic("weak-password chart bar", c.warning, c.muted),
        graphic("reused-password chart bar", c.primary, c.muted),
        text("success button", c.success_foreground, c.success),
        text("warning button", c.warning_foreground, c.warning),
        text("selected text", c.foreground, selected_text),
        text("text in an input", c.foreground, input_fill),
        text("placeholder in an input", c.muted_foreground, input_fill),
        text("secondary text in an input", c.secondary_foreground, input_fill),
        graphic("accent icon on page", c.primary, c.background),
        graphic("accent icon on selected row", c.primary, c.accent),
        graphic("accent icon on sidebar", c.primary, c.sidebar),
        graphic("accent icon on dialog", c.primary, c.popover),
        graphic("focus ring on page", c.ring, c.background),
        graphic("focus ring on dialog", c.ring, c.popover),
        graphic("input outline on page", c.input, c.background),
        graphic("input outline on dialog", c.input, c.popover),
        graphic("switch track on page", c.switch, c.background),
    ]
}

/// A small Phosphor icon in `color` (16 px by default; pass a size for others).
pub fn icon_sm(name: Ph, color: Hsla) -> Icon {
    icon(name).size_4().text_color(color)
}

#[cfg(test)]
thread_local! {
    // Keep only control kinds, never dynamic labels or field contents.
    pub(crate) static ICON_CONTROLS: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

// @see docs/specs/200-desktop-shell/spec.md [NFR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
/// A quiet icon-only button with a tooltip, for actions that sit next to a value.
pub fn icon_button(id: impl Into<ElementId>, icon_name: Ph, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    let id = id.into();
    #[cfg(test)]
    {
        let (ElementId::Name(kind) | ElementId::NamedInteger(kind, _)) = &id else {
            panic!("icon control needs a named ID");
        };
        assert!(!label.trim().is_empty(), "missing accessible name for {kind}");
        // An action repeated beside several rows needs a distinct, content-free name.
        if let ElementId::NamedInteger(_, index) = &id {
            let position = index + 1;
            let action = match kind.as_ref() {
                "attachment-remove" => "Remove attachment",
                "save-attachment" => "Save attachment",
                "field-remove" => "Remove custom field",
                "field-protected" if label.starts_with("Unprotect") => "Unprotect custom field",
                "field-protected" => "Protect custom field",
                "copy-field" => "Copy custom field",
                "reveal-field" if label.starts_with("Hide") => "Hide custom field",
                "reveal-field" => "Show custom field",
                "tag-remove" => "Remove tag",
                _ => panic!("add repeated icon control to the inventory"),
            };
            assert!(
                label.as_ref() == format!("{action} {position}"),
                "ambiguous name for {kind}"
            );
        }
        ICON_CONTROLS.with_borrow_mut(|controls| controls.insert(kind.to_string()));
    }
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(icon_name))
        .accessibility_label(label.clone())
        .tooltip(label)
}

/// A rounded card with a subtle border; rows go inside, separated with [`divided`].
pub fn card(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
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
            .flex_shrink_0()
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

/// A rounded tile with a soft copper fill and an accent icon: the "avatar" of headers, dialogs
/// and empty states.
pub fn icon_tile(name: Ph, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    tile(size, theme.accent).child(icon(name).size(px(size * 0.5)).text_color(theme.primary))
}

/// The copper and steel crest shared with the project documentation.
pub fn brand_tile(size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .child(gpui::img("brand/crest.svg").size_full())
}

fn tile(size: f32, fill: Hsla) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_lg()
        .bg(fill)
}

/// A four-segment strength bar with a caption. Weak is red, Fair amber, Strong and Excellent
/// green; unfilled segments use the control outline colour. All of these are in the contrast
/// test against the dialog fill.
pub fn strength_meter(strength: Strength, caption: &str, cx: &App) -> Div {
    let theme = cx.theme();
    let fill = match strength {
        Strength::Weak => theme.danger,
        Strength::Fair => theme.warning,
        Strength::Strong | Strength::Excellent => theme.success,
    };
    let (empty, filled) = (theme.input, strength.segments());
    v_flex()
        .gap_1()
        .child(h_flex().gap_1().children((0..4).map(|i| {
            div()
                .h(px(6.))
                .flex_1()
                .rounded_sm()
                .bg(if i < filled { fill } else { empty })
        })))
        .child(div().text_xs().text_color(fill).child(caption.to_string()))
}

/// A one-line explanation under a heading: muted, small, centred by the caller.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use gpui_component::ThemeMode;

    use super::*;

    #[test]
    fn contrast_math_matches_the_wcag_reference_values() {
        let black = hsla(0x000000);
        let white = hsla(0xFFFFFF);
        assert!((contrast_ratio(black, white) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(white, white) - 1.0).abs() < 0.001);
        // #767676 on white is the well-known 4.54:1 threshold grey.
        assert!((contrast_ratio(hsla(0x767676), white) - 4.54).abs() < 0.02);
    }

    fn assert_mode(mode: ThemeMode, cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Theme::change(mode, None, cx);
            apply_palette(cx);
            let pairs = required_pairs(&cx.theme().colors);
            assert!(pairs.len() > 30);
            let failing: Vec<String> = pairs
                .iter()
                .filter(|p| p.ratio() < p.minimum)
                .map(|p| format!("{}: {:.2} (needs {})", p.name, p.ratio(), p.minimum))
                .collect();
            assert!(failing.is_empty(), "{mode:?} pairs below AA: {failing:?}");
        });
    }

    #[gpui::test]
    fn light_palette_meets_wcag_aa(cx: &mut TestAppContext) {
        assert_mode(ThemeMode::Light, cx);
    }

    #[gpui::test]
    fn dark_palette_meets_wcag_aa(cx: &mut TestAppContext) {
        assert_mode(ThemeMode::Dark, cx);
    }

    #[gpui::test]
    fn palette_survives_a_mode_switch_and_the_scrim_is_visible(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            apply_palette(cx);
            assert_eq!(cx.theme().primary, hsla(LIGHT.primary));
            Theme::change(ThemeMode::Dark, None, cx);
            // The toolkit reloads its own colours on a mode switch; the palette goes back on.
            assert_ne!(cx.theme().primary, hsla(DARK.primary));
            apply_palette(cx);
            assert_eq!(cx.theme().primary, hsla(DARK.primary));
            let scrim = scrim(cx);
            assert!(scrim.a >= 0.4, "scrim opacity {}", scrim.a);
        });
    }
}
