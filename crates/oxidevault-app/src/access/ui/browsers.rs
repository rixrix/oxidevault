//! The Browsers tab: a table of the browsers this computer has, and the ones it does not
//! have under a collapsed **Not installed** group, so the list shows what can be acted on.
// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::collapsible::Collapsible;
use gpui_component::table::TableRow;
use gpui_component::tag::Tag;
use gpui_component::{Sizable as _, h_flex, v_flex};

use super::{Action, Browser, BrowserState, Cells, Col, Panel, empty_state, slug, table, tagged};
use crate::icons::{Ph, icon};
use crate::theme::hint;

/// Visible text for what a browser's folder holds for this installation.
pub(super) fn browser_state_text(state: Option<BrowserState>) -> &'static str {
    match state {
        Some(BrowserState::BrowserAbsent) => "Browser not found",
        Some(BrowserState::NeverOpened) => "Installed, not opened yet",
        Some(BrowserState::NotRegistered) => "Not registered",
        Some(BrowserState::Registered) => "Registered",
        Some(BrowserState::OtherInstallation) => "Registered for another installation",
        Some(BrowserState::Foreign) => "Another program's registration",
        None => "Could not read the registration",
    }
}

/// The browsers table. The state is the long column.
const COLS: [Col; 3] = [Col::flex(110.), Col::Flex { min: 150., grow: 2. }, Col::Fixed(170.)];
const HEADS: [(&str, Col); 3] = [("Browser", COLS[0]), ("State", COLS[1]), ("", COLS[2])];

impl Panel {
    fn browser_row(&self, browser: Browser, state: Option<BrowserState>, cx: &Context<Self>) -> TableRow {
        let name = slug(browser.label());
        let text = browser_state_text(state);
        let tag = match state {
            Some(BrowserState::Registered) => Tag::success(),
            Some(BrowserState::NotRegistered | BrowserState::NeverOpened | BrowserState::BrowserAbsent) => {
                Tag::secondary()
            }
            _ => Tag::warning(),
        };
        let ours = matches!(state, Some(BrowserState::Registered | BrowserState::OtherInstallation));
        let row_name = name.clone();
        let cells = Cells::new(&COLS, "browsers", &name);
        TableRow::new()
            .id(SharedString::from(format!("browser-row-{name}")))
            .child(cells.put(tagged(format!("browser-row-{row_name}"), browser.label()).text_sm()))
            .child(cells.put(self.note_tag(format!("browser-state-{name}-{}", slug(text)), text, tag)))
            .child(
                cells.put(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        // A manifest from another program is never overwritten.
                        .when(state != Some(BrowserState::Foreign), |el| {
                            el.child(tagged(
                                format!("browser-register-{name}"),
                                Button::new(SharedString::from(format!("browser-register-{name}")))
                                    .small()
                                    .label(if ours { "Repair" } else { "Register" })
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        panel.pin_browser(browser);
                                        cx.emit(Action::ConfigureBrowser(browser, true));
                                    })),
                            ))
                        })
                        .when(ours, |el| {
                            el.child(tagged(
                                format!("browser-remove-{name}"),
                                Button::new(SharedString::from(format!("browser-remove-{name}")))
                                    .small()
                                    .label("Remove")
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        panel.pin_browser(browser);
                                        cx.emit(Action::ConfigureBrowser(browser, false));
                                    })),
                            ))
                        }),
                ),
            )
    }

    /// Whether a browser is listed under **Not installed**. A browser the person has just
    /// registered or removed stays in the group it was in, so its row keeps its place and no
    /// other button moves under the pointer. The pin ends when the person leaves the tab.
    fn listed_absent(&self, browser: Browser, state: Option<BrowserState>) -> bool {
        self.pinned_browsers
            .get(&browser)
            .copied()
            .unwrap_or(state == Some(BrowserState::BrowserAbsent))
    }

    /// Hold a browser's row where it is drawn now, before its state changes.
    fn pin_browser(&mut self, browser: Browser) {
        let state = self
            .state
            .browsers
            .iter()
            .find(|(found, _)| *found == browser)
            .and_then(|(_, state)| *state);
        let absent = self.listed_absent(browser, state);
        self.pinned_browsers.insert(browser, absent);
    }

    pub(super) fn browser_tab(&self, cx: &Context<Self>) -> AnyElement {
        let (absent, present): (Vec<_>, Vec<_>) = self
            .state
            .browsers
            .iter()
            .partition(|(browser, state)| self.listed_absent(*browser, *state));
        let heads = HEADS;
        let installed = present.len();
        let hidden = absent.len();
        let open = self.absent_open;
        let toggle = format!("Not installed ({hidden})");
        self.note("browser-absent-title", toggle.clone());
        v_flex()
            .gap_3()
            .child(tagged(
                "browser-hint",
                hint(
                    "Register the native messaging host so the browser extension can reach this desktop. \
                     Then pair the browser.",
                    cx,
                ),
            ))
            .when(installed == 0, |el| {
                let next = "No supported browser was found. Install one, or open one once so it makes its \
                            folder. Or choose Register on one of the browsers listed under Not installed.";
                self.note("browsers-next", next);
                el.child(empty_state("browsers-empty", "No browser found", next, None))
            })
            .when(installed > 0, |el| {
                let rows = present
                    .iter()
                    .map(|(browser, state)| self.browser_row(*browser, *state, cx))
                    .collect();
                el.child(table("Installed browsers", &heads, rows))
            })
            .when(hidden > 0, |el| {
                let rows = absent
                    .iter()
                    .map(|(browser, state)| self.browser_row(*browser, *state, cx))
                    .collect();
                el.child(
                    v_flex()
                        .gap_2()
                        .child(tagged(
                            "browser-absent-toggle",
                            Button::new("browser-absent-toggle")
                                .small()
                                .ghost()
                                .icon(icon(if open { Ph::CaretDown } else { Ph::CaretRight }))
                                .label(toggle)
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    panel.absent_open = !panel.absent_open;
                                    cx.notify();
                                })),
                        ))
                        .child(Collapsible::new().open(open).content(tagged(
                            "browser-absent-group",
                            table("Browsers not installed", &heads, rows),
                        ))),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_browser_state_has_its_own_text() {
        let states = [
            Some(BrowserState::BrowserAbsent),
            Some(BrowserState::NeverOpened),
            Some(BrowserState::NotRegistered),
            Some(BrowserState::Registered),
            Some(BrowserState::OtherInstallation),
            Some(BrowserState::Foreign),
            None,
        ];
        let texts: BTreeSet<_> = states.into_iter().map(browser_state_text).collect();
        assert_eq!(texts.len(), states.len());
    }
}
