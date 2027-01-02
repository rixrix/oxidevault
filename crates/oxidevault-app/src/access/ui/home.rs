//! The status header and the tab bar: the parts of the screen that stay the same on every tab.
//!
//! The header is a group box with a tag for the state and a tag for each count. The tab bar
//! is the library's tab bar, each tab with a count tag and, while selected, a check mark, so
//! the selected tab does not depend on a shade alone.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, Div, IntoElement, ParentElement as _, SharedString, Styled as _, div, px};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tab::{Tab as TabItem, TabBar};
use gpui_component::tag::Tag;
use gpui_component::{Sizable as _, h_flex, v_flex};

use super::{Action, Panel, Tab, group, tagged};
use crate::icons::{Ph, icon};
use crate::theme::hint;

/// `1 project`, `3 projects`.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

impl Panel {
    /// One count in the header, as a tag that says what it counts.
    fn count_tag(&self, name: &str, count: usize, noun: &str) -> Div {
        let text = counted(count, noun);
        self.texts
            .borrow_mut()
            .insert(format!("access-count-{name}"), text.clone());
        tagged(format!("access-count-{name}"), Tag::secondary().small().child(text))
    }

    /// The state, the counts, the controls that change the state, and one muted line under them.
    pub(super) fn status_header(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.state;
        // The notice after Pause says what pausing did. The hint then adds only what it does not.
        let pause_said = self
            .notice
            .as_ref()
            .is_some_and(|notice| !notice.failed && notice.text.starts_with("Paused local access."));
        let (name, text, hint_text) = if !state.enabled {
            (
                "off",
                "Off for this vault",
                "Let paired local clients request credentials or an operation. Each request is reviewed here.",
            )
        } else if state.suspended && self.paused_all {
            (
                "paused",
                "Paused for this vault",
                if pause_said {
                    "Resume to answer requests again."
                } else {
                    "Paused. Every request is refused and every timed approval has ended. Resume to answer requests again."
                },
            )
        } else if state.suspended {
            (
                "suspended",
                "Suspended for this vault",
                "Local access is paused. Resume it to answer new requests.",
            )
        } else {
            (
                "enabled",
                "Enabled for this vault",
                "Each request is reviewed here before anything is released.",
            )
        };
        let tag = match name {
            "enabled" => Tag::success(),
            "suspended" | "paused" => Tag::warning(),
            _ => Tag::secondary(),
        };
        let waiting = self.waiting_count();
        let controls = h_flex()
            .gap_2()
            .when(!state.enabled, |row| {
                row.child(tagged(
                    "access-enable",
                    Button::new("access-enable")
                        .primary()
                        .small()
                        .label("Enable local access")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Enable))),
                ))
            })
            .when(state.enabled && !state.suspended, |row| {
                row.child(tagged(
                    "access-pause",
                    Button::new("access-pause")
                        .small()
                        .label("Pause")
                        .tooltip("Refuse every request and end every timed approval until you resume")
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.paused_all = true;
                            cx.emit(Action::Pause);
                            cx.notify();
                        })),
                ))
            })
            .when(state.enabled && state.suspended, |row| {
                row.child(tagged(
                    "access-resume",
                    Button::new("access-resume")
                        .primary()
                        .small()
                        .label("Resume local access")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Resume))),
                ))
            })
            .when(state.enabled && !state.suspended && !self.guide_visible(), |row| {
                row.child(tagged(
                    "access-guide-show",
                    Button::new("access-guide-show")
                        .small()
                        .label("Show setup guide")
                        .on_click(cx.listener(|panel, _, _, cx| panel.show_guide(cx))),
                ))
            })
            .when(state.enabled, |row| {
                row.child(tagged(
                    "access-disable",
                    Button::new("access-disable")
                        .small()
                        .label("Turn off")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Disable))),
                ))
            });
        group("access-header")
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(self.state_tag(name, text, tag))
                                    .when(state.enabled, |row| {
                                        row.child(self.count_tag("projects", state.projects.len(), "project"))
                                            .child(self.count_tag("clients", state.clients.len(), "client"))
                                            .child(self.count_tag("waiting", waiting, "request"))
                                            .child(self.count_tag("grants", state.grants.len(), "grant"))
                                    }),
                            )
                            .child(controls),
                    )
                    // Setup and the waiting areas explain what to do while it is on.
                    .when(!state.enabled || state.suspended, |el| {
                        el.child(tagged("access-status-hint", hint(hint_text, cx)))
                    }),
            )
            .into_any_element()
    }

    /// The state word with a mark, so the state does not depend on colour.
    fn state_tag(&self, name: &str, text: &str, tag: Tag) -> Div {
        self.texts
            .borrow_mut()
            .insert(format!("access-status-{name}"), text.to_owned());
        tagged(format!("access-status-{name}"), tag.small().child(text.to_owned()))
    }

    fn show_guide(&mut self, cx: &mut Context<Self>) {
        self.guide_shown = true;
        cx.notify();
    }

    pub(super) fn hide_guide(&mut self, cx: &mut Context<Self>) {
        self.guide_shown = false;
        cx.notify();
    }

    /// The four tabs. Each carries the number of rows it lists where that is a count of
    /// things to act on.
    pub(super) fn tab_bar(&self, cx: &Context<Self>) -> TabBar {
        let selected = Tab::ALL.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        // The library slides its underline to a tab with a spring that needs a run of frames, and
        // a window that stops drawing leaves it half way, under the wrong tab. A bar named by
        // its tab starts each selection with the underline already in place.
        TabBar::new(SharedString::from(format!("access-tabs-{}", self.tab.key())))
            .underline()
            .selected_index(selected)
            .on_click(cx.listener(|panel, index: &usize, _, cx| {
                if let Some(tab) = Tab::ALL.get(*index) {
                    panel.select_tab(*tab, cx);
                }
            }))
            .children(Tab::ALL.into_iter().map(|tab| {
                let count = match tab {
                    Tab::Projects => self.state.projects.len(),
                    Tab::Clients => self.state.clients.len(),
                    Tab::Browser | Tab::Activity => 0,
                };
                let key = tab.key();
                let is_selected = self.tab == tab;
                // The marker is the tab's named control: clicking it reaches the tab. The
                // check inside it exists only while the tab is selected.
                let marker = tagged(
                    format!("access-tab-{key}"),
                    h_flex()
                        .min_w(px(12.))
                        .h(px(12.))
                        .items_center()
                        .when(is_selected, |el| {
                            el.child(icon(Ph::Check).size_3())
                                .child(tagged(format!("access-tab-selected-{key}"), div()))
                        }),
                );
                let item = TabItem::new().label(tab.label()).prefix(marker);
                if count > 0 {
                    self.texts
                        .borrow_mut()
                        .insert(format!("access-tab-count-{key}"), count.to_string());
                    item.suffix(tagged(
                        format!("access-tab-count-{key}"),
                        Tag::secondary().small().child(count.to_string()),
                    ))
                } else {
                    item
                }
            }))
    }
}
