//! The setup guide and the Clients, Browser and Activity tabs.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _, div,
    px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::Role;

use super::copy::CopyText;
use super::{Action, BrowserState, HISTORY_LIMIT, Panel, choice, short_time, slug, tagged};
use crate::access::{HistoryOperation, HistoryOutcome};
use crate::theme::{card, divided, hint};

pub(super) fn role_label(role: Role) -> &'static str {
    match role {
        Role::Terminal => "Terminal",
        Role::Browser => "Browser",
    }
}

/// Visible text for what a browser's folder holds for this installation.
pub(super) fn browser_state_text(state: Option<BrowserState>) -> &'static str {
    match state {
        Some(BrowserState::BrowserAbsent) => "Browser not found",
        Some(BrowserState::NotRegistered) => "Not registered",
        Some(BrowserState::Registered) => "Registered",
        Some(BrowserState::OtherInstallation) => "Registered for another installation",
        Some(BrowserState::Foreign) => "Another program's registration",
        None => "Could not read the registration",
    }
}

impl Panel {
    /// Setup is incomplete while local access is on and a pair or a project is missing.
    fn setup_incomplete(&self) -> bool {
        let state = &self.state;
        state.enabled && !state.suspended && (state.clients.is_empty() || state.projects.is_empty())
    }

    /// The label input, both pair buttons and the comparison code. Drawn once: in the guide
    /// until the first pair exists, and on the Clients tab after that.
    fn pairing_controls(&self, cx: &Context<Self>) -> Div {
        // The command has a copy action. The comparison code below never has one: comparing
        // it by eye in both windows is the pairing check.
        let command = h_flex()
            .gap_2()
            .items_center()
            .child(
                tagged("pair-command-line", "oxidevault-cli pair")
                    .text_sm()
                    .font_family("monospace"),
            )
            .children(self.copy_control("pair", CopyText::PairCommand, cx));
        v_flex()
            .gap_2()
            .child(tagged("access-pair-label", Input::new(&self.pair_label).small()).w_72())
            .child(
                h_flex()
                    .gap_2()
                    .child(tagged(
                        "access-pair-terminal",
                        Button::new("pair-terminal")
                            .small()
                            .label("Pair terminal")
                            .on_click(cx.listener(|panel, _, _, cx| panel.start_pair(Role::Terminal, cx))),
                    ))
                    .child(tagged(
                        "access-pair-browser",
                        Button::new("pair-browser")
                            .small()
                            .label("Pair browser")
                            .on_click(cx.listener(|panel, _, _, cx| panel.start_pair(Role::Browser, cx))),
                    )),
            )
            .child(command)
            .when_some(self.state.pairing_code.as_ref(), |el, code| {
                el.child(
                    tagged("pairing-code", format!("Pairing code: {code}"))
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD),
                )
                .child(hint(
                    "Compare this code with the one the client shows before you allow the pair.",
                    cx,
                ))
            })
    }

    /// Three steps for a vault that has no pair or no project yet: enable, pair, add a project.
    pub(super) fn guide(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.setup_incomplete() {
            return None;
        }
        let state = &self.state;
        let muted = cx.theme().muted_foreground;
        let step = |number: usize, title: &'static str, done: bool| {
            let mark = if done { "done" } else { "todo" };
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(format!("{number}. {title}")),
                )
                .child(tagged(
                    format!("guide-step-{number}-{mark}"),
                    if done {
                        Tag::success().small().child("Done")
                    } else {
                        Tag::secondary().small().child("To do")
                    },
                ))
        };
        let paired = !state.clients.is_empty();
        let has_project = !state.projects.is_empty();
        Some(
            tagged(
                "access-guide",
                v_flex()
                    .gap_2()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Set up local access"))
                    .child(step(1, "Enable local access", true))
                    .child(step(2, "Pair a client", paired))
                    .when(!paired, |el| {
                        el.child(div().text_sm().text_color(muted).child(
                            "Click Pair terminal, then run `oxidevault-cli pair` in a terminal. \
                             For a browser, click Pair browser, then the extension button.",
                        ))
                        .child(self.pairing_controls(cx))
                    })
                    .child(step(3, "Add a project", has_project))
                    .when(!has_project, |el| {
                        el.child(div().text_sm().text_color(muted).child(
                            "Run `oxidevault-cli setup` in a project folder, or use Add project folder on the Projects tab.",
                        ))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_sm().font_family("monospace").child("oxidevault-cli setup"))
                                .children(self.copy_control(
                                    "setup-guide",
                                    CopyText::SetupCommand { environment: None },
                                    cx,
                                )),
                        )
                    }),
            )
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border),
        )
    }

    pub(super) fn clients_tab(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.state;
        if !state.enabled {
            return hint("Enable local access to see the paired clients.", cx).into_any_element();
        }
        let muted = cx.theme().muted_foreground;
        let rows: Vec<AnyElement> = state
            .clients
            .iter()
            .enumerate()
            .map(|(index, client)| {
                let (id, label) = (client.id.clone(), client.label.clone());
                let created = client.created.as_deref().map_or_else(
                    || "Paired before times were recorded".to_owned(),
                    |at| format!("Paired {}", short_time(at)),
                );
                let short: String = client.id.chars().take(8).collect();
                h_flex()
                    .debug_selector(move || format!("client-row-{index}"))
                    .w_full()
                    .p_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_sm().child(client.label.clone()))
                                    .child(tagged(
                                        format!("client-role-{index}-{}", slug(role_label(client.role))),
                                        Tag::secondary().small().child(role_label(client.role)),
                                    )),
                            )
                            .child(div().text_xs().text_color(muted).child(format!("{created} · {short}"))),
                    )
                    .child(tagged(
                        format!("access-revoke-{index}"),
                        Button::new(("revoke", index))
                            .small()
                            .label("Revoke")
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.request_removal(
                                    Action::Revoke {
                                        id: id.clone(),
                                        label: label.clone(),
                                    },
                                    cx,
                                );
                            })),
                    ))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .when(rows.is_empty(), |el| {
                el.child(tagged(
                    "clients-empty",
                    hint(
                        if state.suspended {
                            "No clients yet. Resume local access to pair one."
                        } else {
                            "No clients yet. Click Pair terminal, then run `oxidevault-cli pair`."
                        },
                        cx,
                    ),
                ))
            })
            .when(!rows.is_empty(), |el| el.child(divided(rows, cx)))
            // Until the first pair exists the guide above the tabs holds these controls.
            .when(!state.clients.is_empty() && !state.suspended, |el| {
                el.child(card(cx).p_3().child(self.pairing_controls(cx)))
            })
            .into_any_element()
    }

    pub(super) fn browser_tab(&self, cx: &Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .state
            .browsers
            .iter()
            .map(|(browser, state)| {
                let (browser, state) = (*browser, *state);
                let name = slug(browser.label());
                let text = browser_state_text(state);
                let tag = match state {
                    Some(BrowserState::Registered) => Tag::success(),
                    Some(BrowserState::NotRegistered | BrowserState::BrowserAbsent) => Tag::secondary(),
                    _ => Tag::warning(),
                };
                let ours = matches!(state, Some(BrowserState::Registered | BrowserState::OtherInstallation));
                h_flex()
                    .debug_selector({
                        let name = name.clone();
                        move || format!("browser-row-{name}")
                    })
                    .w_full()
                    .p_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_sm().child(browser.label()))
                            .child(tagged(
                                format!("browser-state-{name}-{}", slug(text)),
                                tag.small().child(text),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            // A manifest from another program is never overwritten.
                            .when(state != Some(BrowserState::Foreign), |el| {
                                el.child(tagged(
                                    format!("browser-register-{name}"),
                                    Button::new(SharedString::from(format!("browser-register-{name}")))
                                        .small()
                                        .label(if ours { "Repair" } else { "Register" })
                                        .on_click(cx.listener(move |_, _, _, cx| {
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
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(Action::ConfigureBrowser(browser, false));
                                        })),
                                ))
                            }),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .child(hint(
                "Register the native messaging host so the browser extension can reach this desktop. \
                 Then pair the browser.",
                cx,
            ))
            .child(divided(rows, cx))
            .into_any_element()
    }

    pub(super) fn activity_tab(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.state;
        if !state.enabled {
            return hint("Enable local access to see the history of this vault.", cx).into_any_element();
        }
        let muted = cx.theme().muted_foreground;
        let filter = self.filter;
        let choice = |selector: String, label: &'static str, value: Option<HistoryOperation>| {
            choice(
                selector.clone(),
                selector.replacen("activity-filter-", "activity-filter-selected-", 1),
                Button::new(SharedString::from(selector))
                    .xsmall()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.filter = value;
                        cx.notify();
                    })),
                filter == value,
            )
        };
        let filters = h_flex()
            .flex_wrap()
            .gap_1()
            .child(choice("activity-filter-all".into(), "All", None))
            .children(HistoryOperation::ALL.into_iter().map(|operation| {
                choice(
                    format!("activity-filter-{}", slug(operation.label())),
                    operation.label(),
                    Some(operation),
                )
            }));
        let shown: Vec<_> = state
            .history
            .iter()
            .filter(|row| filter.is_none_or(|operation| row.operation == operation))
            .collect();
        let hidden = shown.len().saturating_sub(HISTORY_LIMIT);
        let cell = |text: String, width: f32| div().flex_none().w(px(width)).overflow_hidden().child(text);
        let header = h_flex()
            .w_full()
            .px_2()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .child(cell("Time".into(), 170.))
            .child(cell("Operation".into(), 110.))
            .child(cell("Caller".into(), 150.))
            .child(div().flex_1().min_w_0().child("Scope"))
            .child(cell("Environment".into(), 90.))
            .child(cell("Outcome".into(), 110.));
        let rows: Vec<AnyElement> = shown
            .iter()
            .take(HISTORY_LIMIT)
            .enumerate()
            .map(|(index, row)| {
                let outcome = match (&row.receipt, row.outcome) {
                    (Some(receipt), outcome) => format!("{} ({receipt})", outcome.label()),
                    (None, outcome) => outcome.label().to_owned(),
                };
                let (operation, result) = (slug(row.operation.label()), slug(row.outcome.label()));
                let failed = matches!(
                    row.outcome,
                    HistoryOutcome::Failed | HistoryOutcome::Unknown | HistoryOutcome::Expired
                );
                h_flex()
                    .debug_selector(move || format!("activity-row-{index}"))
                    .w_full()
                    .p_2()
                    .gap_2()
                    .text_xs()
                    .child(cell(short_time(&row.time), 170.))
                    .child(
                        tagged(
                            format!("activity-row-{index}-{operation}-{result}"),
                            row.operation.label(),
                        )
                        .flex_none()
                        .w(px(110.)),
                    )
                    .child(cell(row.caller.clone(), 150.))
                    .child(div().flex_1().min_w_0().child(row.scope.clone()))
                    .child(cell(row.environment.clone().unwrap_or_else(|| "—".into()), 90.))
                    .child(cell(outcome, 110.).when(failed, |el| el.text_color(cx.theme().danger)))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .child(filters)
            .when(rows.is_empty(), |el| {
                el.child(tagged(
                    "activity-empty",
                    hint(
                        if filter.is_some() {
                            "No history for this operation. Choose All to see every row."
                        } else {
                            "No history yet. Requests and changes to pairs and bindings appear here."
                        },
                        cx,
                    ),
                ))
            })
            .when(!rows.is_empty(), |el| el.child(header).child(divided(rows, cx)))
            .when(hidden > 0, |el| {
                el.child(hint(format!("{hidden} older rows are not shown."), cx))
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
