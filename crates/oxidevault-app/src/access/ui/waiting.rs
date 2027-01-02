//! The waiting area: every request that needs the user, above the tabs.
//!
//! It holds the approval card, the project requests from terminals and the folder the user
//! chose in the picker and has not confirmed yet. A run card is a description list and a table of
//! keys with **Deny**, **Allow for…** and **Allow once**; no other card offers a time. A new card
//! is one more child of [`Panel::waiting_area`].
// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::description_list::DescriptionList;
use gpui_component::progress::Progress;
use gpui_component::table::TableRow;
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};

use oxidevault_access::protocol::{PairingUse, Role};

use super::copy::CopyText;
use super::{
    Action, CardKey, Cells, Col, Panel, ProjectName, arguments_text, changed_text, compact_empty, display_text,
    environment_scope, group, masking_text, reserved_choice, table, tagged, use_text,
};
use crate::access::{ApprovalId, ProjectRequest, PromptSummary, RunSummary};
use crate::theme::hint;

/// What the checkout row says about where it came from.
const CHECKOUT_NOTE: &str = "Read from the project folder. Treat it as a hint, not a check.";

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// How long a pairing lasts. Only the kind is known, terminal or browser, and the label the
/// client chose is never used for this: the sentence is true for every browser. Firefox keeps
/// its credential in memory, so its pairing ends when it quits; any other browser keeps it
/// until it is revoked.
pub(super) fn pairing_lasts(role: Role) -> &'static str {
    match role {
        Role::Terminal => "This pairing lasts until you revoke it on the Clients tab.",
        Role::Browser => {
            "If this is Firefox, the pairing ends when Firefox quits. In any other browser it lasts until \
             you revoke it on the Clients tab."
        }
    }
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Whom this pairing is for and what follows from it. The person confirms it with **Pair**.
pub(super) fn pairing_use_text(pairing_use: PairingUse) -> &'static str {
    match pairing_use {
        PairingUse::Agent => {
            "Paired for: agent. The CLI always masks the output of its commands. You can change this on the Clients tab."
        }
        PairingUse::Person => {
            "Paired for: person. If a coding agent will use it, click Deny and pair with `oxidevault-cli pair --agent`."
        }
    }
}

/// The keys table of a run card: the source is the long column.
const COLS: [Col; 2] = [Col::flex(110.), Col::Flex { min: 160., grow: 2. }];
const HEADS: [(&str, Col); 2] = [("Key", COLS[0]), ("Source", COLS[1])];

#[derive(Clone, Copy, PartialEq)]
pub(super) struct DecisionView {
    request: ApprovalId,
    button: usize,
    size: gpui::Size<gpui::Pixels>,
}

impl Panel {
    /// The click that foregrounds the window is never consent. GPUI also sends
    /// keyboard clicks to a focused button after scrolling it out of view.
    pub(super) fn approval_click(&self, event: &ClickEvent) -> bool {
        match event {
            ClickEvent::Keyboard(key) => {
                let view = self.scroll.bounds();
                view.contains(&key.bounds.origin) && view.contains(&key.bounds.bottom_right())
            }
            _ => !event.first_focus(),
        }
    }

    pub(super) fn page_decision(&mut self, event: &gpui::KeyDownEvent, _: &mut gpui::Window, cx: &mut Context<Self>) {
        // Leave a few lines of context between pages of a long command.
        let page = self.scroll.bounds().size.height * 0.9;
        let delta = match event.keystroke.key.as_str() {
            "pageup" => page,
            "pagedown" => -page,
            _ => return,
        };
        let offset = self.scroll.offset();
        self.scroll.set_offset(gpui::point(offset.x, offset.y + delta));
        cx.stop_propagation();
        cx.notify();
    }

    /// Reveal the focused decision once per focus or viewport change. A timer tick must
    /// never pull someone back down while they scroll up to inspect the command.
    fn decision_marker<const N: usize>(
        &self,
        request: ApprovalId,
        buttons: [gpui::FocusHandle; N],
    ) -> impl IntoElement {
        let previous = self.decision_view.clone();
        let scroll = self.scroll.clone();
        gpui::canvas(
            move |bounds, window, _| {
                let view = scroll.bounds();
                let current = buttons
                    .iter()
                    .position(|button| button.is_focused(window))
                    .map(|button| DecisionView {
                        request,
                        button,
                        size: view.size,
                    });
                if previous.replace(current) == current || current.is_none() || view.size.height <= px(0.) {
                    return;
                }
                let below = bounds.bottom() - view.bottom() + px(12.);
                let above = bounds.top() - view.top() - px(12.);
                let shift = below.max(px(0.)) + above.min(px(0.));
                if shift != px(0.) {
                    let offset = scroll.offset();
                    scroll.set_offset(gpui::point(offset.x, offset.y - shift));
                    window.refresh();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// How many requests wait for the person: the visible card, those behind it, the project
    /// requests and the folder in the picker.
    pub(super) fn waiting_count(&self) -> usize {
        let state = &self.state;
        usize::from(state.pending.is_some()) + state.behind + state.project_requests.len() + self.adding.len().min(1)
    }

    /// The visible cards in the order they first appeared. Cards that went are forgotten and
    /// new ones come last, approval first, then project requests, then the chosen folder.
    fn ordered_cards(&self) -> Vec<CardKey> {
        let state = &self.state;
        let live: Vec<CardKey> = state
            .pending
            .iter()
            .map(|pending| CardKey::Approval(pending.id))
            .chain(
                state
                    .project_requests
                    .iter()
                    .map(|request| CardKey::Project(request.id)),
            )
            .chain(self.adding.front().map(|_| CardKey::Folder))
            .collect();
        let mut order = self.card_order.borrow_mut();
        order.retain(|key| live.contains(key));
        for key in live {
            if !order.contains(&key) {
                order.push(key);
            }
        }
        order.clone()
    }

    // @see docs/specs/320-approvals/spec.md [FR-1]
    // @see docs/specs/320-approvals/design.md [DES-OVR]
    /// The area above the tabs. Drawn while local access is on or something still waits.
    pub(super) fn waiting_area(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let state = &self.state;
        if !state.enabled && state.pending.is_none() && state.project_requests.is_empty() {
            return None;
        }
        let count = self.waiting_count();
        self.note("access-waiting-title", format!("Waiting for you ({count})"));
        let mut body = v_flex().gap_3();
        // Cards keep the order in which they first appeared. A card that arrives later is
        // added below, so no button of a card moves because another one came.
        // @see docs/specs/320-approvals/spec.md [FR-1]
        // @see docs/specs/320-approvals/design.md [DES-OVR]
        for key in self.ordered_cards() {
            match key {
                CardKey::Approval(_) => {
                    if let Some(pending) = state.pending.as_ref() {
                        body = body.child(self.pending(pending, cx));
                    }
                }
                CardKey::Project(id) => {
                    if let Some((index, request)) = state
                        .project_requests
                        .iter()
                        .enumerate()
                        .find(|(_, request)| request.id == id)
                    {
                        body = body.child(self.project_request(index, request, cx));
                    }
                }
                CardKey::Folder => {
                    if let Some(folder) = self.adding.front() {
                        body = body.child(self.add_folder_card(folder, cx));
                    }
                }
            }
        }
        // The other approvals are not drawn and the queue is not changed: the person is told
        // that they exist and that the visible one comes first. The line is below every
        // card, where its appearing moves none of them.
        if state.pending.is_some() && state.behind > 0 {
            let text = if state.behind == 1 {
                "1 more request is waiting behind this one.".to_owned()
            } else {
                format!("{} more requests are waiting behind this one.", state.behind)
            };
            body = body.child(
                self.said("access-waiting-behind", text)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        if count == 0 && (state.scanning || state.scan.is_some()) {
            return None;
        }
        if count == 0 {
            let (next, copy) = if state.projects.is_empty() {
                (
                    "Nothing is waiting. Add a project first: run `oxidevault-cli setup` in a project folder.",
                    CopyText::SetupCommand { environment: None },
                )
            } else {
                (
                    "Nothing is waiting. Run a command through the CLI and its request appears here.",
                    CopyText::RunCommand { environment: None },
                )
            };
            self.note("access-waiting-next", next);
            body = body.child(compact_empty(
                "access-waiting-empty",
                next,
                self.copy_control("waiting", copy, cx),
                cx,
            ));
        }
        Some(
            group("access-waiting")
                .title(tagged(
                    "access-waiting-title",
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(format!("Waiting for you ({count})")),
                ))
                .child(body)
                .into_any_element(),
        )
    }

    /// Keep progress and the private report below all waiting decisions. Callbacks identify
    /// the report by generation so they never retain its contents or copy a replacement.
    pub(super) fn scan_area(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.state.enabled || self.state.suspended {
            return None;
        }
        if self.state.scanning {
            return Some(
                group("access-scan")
                    .title("Scanning project files…")
                    .child(tagged(
                        "access-cancel-scan",
                        Button::new("access-cancel-scan")
                            .small()
                            .label("Cancel scan")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::CancelScan))),
                    ))
                    .into_any_element(),
            );
        }
        let report = self.state.scan.as_ref()?;
        let generation = report.generation;
        self.copy_controls.borrow_mut().push("copy-scan-report".into());
        Some(
            group("access-scan")
                .title("Exact scan results")
                .child(
                    h_flex()
                        .gap_2()
                        .child(tagged(
                            "access-dismiss-scan",
                            Button::new(("access-dismiss-scan", generation))
                                .small()
                                .label("Dismiss")
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::DismissScan(generation)))),
                        ))
                        .child(tagged(
                            "copy-scan-report",
                            Button::new(("copy-scan-report", generation))
                                .small()
                                .label("Copy report")
                                .tooltip("Copy the report to the clipboard until dismissal, lock or timeout")
                                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                                    if !event.first_focus() {
                                        cx.emit(Action::CopyScan(generation));
                                    }
                                })),
                        )),
                )
                .child(
                    div()
                        .id(("scan-report", generation))
                        .w_full()
                        .max_h(px(192.))
                        .overflow_scroll()
                        .child(
                            self.said("access-scan-report", report.text.clone())
                                .text_sm()
                                .whitespace_nowrap(),
                        ),
                )
                .into_any_element(),
        )
    }

    /// A folder from the picker. Nothing in it is read until **Add**, the rule that holds
    /// for a folder a terminal names.
    fn add_folder_card(&self, folder: &super::Adding, cx: &Context<Self>) -> Div {
        let name = ProjectName::new(&folder.folder, self.home());
        let queued = self.adding.len();
        let muted = cx.theme().muted_foreground;
        let environment = environment_scope(folder.environment.as_deref());
        tagged(
            "access-add-card",
            v_flex()
                .gap_1()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Add this folder?"))
                .child(
                    self.said("access-add-folder", format!("Folder: {}", name.full))
                        .text_sm(),
                )
                .child(
                    self.said("access-add-environment", format!("Environment: {environment}"))
                        .text_sm(),
                )
                .when(queued > 1, |el| {
                    let text = if queued == 2 {
                        "1 more folder waits after this one.".to_owned()
                    } else {
                        format!("{} more folders wait after this one.", queued - 1)
                    };
                    el.child(self.said("access-add-queued", text).text_sm().text_color(muted))
                })
                .child(hint("Nothing in this folder is read until you add it.", cx))
                .child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .child(tagged(
                            "access-add-cancel",
                            Button::new("access-add-cancel")
                                .small()
                                .label("Not now")
                                .on_click(cx.listener(|panel, _, _, cx| panel.skip_folder(cx))),
                        ))
                        .child(tagged(
                            "access-add-confirm",
                            Button::new("access-add-confirm")
                                .primary()
                                .small()
                                .label("Add")
                                .on_click(cx.listener(|panel, _, _, cx| panel.confirm_folder(cx))),
                        )),
                ),
        )
        .p_3()
        .border_1()
        .rounded_md()
        .border_color(cx.theme().border)
    }

    /// One approval card. A run is a description list of what runs and where, then a table of
    /// each key and where its value comes from. Every path, program and argument is shown
    /// whole, with control and bidirectional characters escaped.
    fn pending(&self, request: &PromptSummary, cx: &Context<Self>) -> Div {
        use gpui::InteractiveElement as _;

        let id = request.id;
        let muted = cx.theme().muted_foreground;
        let selected = self
            .login
            .filter(|(request_id, _)| *request_id == id)
            .map(|(_, entry)| entry);
        let chosen = request.choices.is_empty()
            || selected.is_some_and(|entry| request.choices.iter().any(|login| login.id == entry));
        let guarded = self.state.allow_guarded;
        let allow_reason = if chosen {
            "Available in a moment, so a stray click cannot approve this request."
        } else {
            "Choose the login to fill first."
        };
        // A value that wraps instead of being cut off: the text of a path or an argument is
        // what the person approves.
        let whole =
            |selector: &'static str, text: String| self.said(selector, text).text_sm().min_w_0().whitespace_normal();
        let mut body = v_flex().gap_2().child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(request.heading.clone()),
        );
        if let Some(run) = &request.run {
            let arguments = arguments_text(&run.arguments);
            let project = request
                .project
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            let mut facts = DescriptionList::horizontal()
                .small()
                .columns(1)
                .label_width(px(110.))
                .item(
                    "Program",
                    h_flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(whole("approval-program", display_text(&run.program)))
                        .children(run.program_changed.map(|seconds| {
                            self.said("approval-program-changed", changed_text(seconds))
                                .text_sm()
                                .text_color(cx.theme().warning)
                        }))
                        .into_any_element(),
                    1,
                )
                .item(
                    "Arguments",
                    whole("approval-arguments", arguments).into_any_element(),
                    1,
                )
                .item(
                    "Project",
                    whole("approval-project", display_text(&project)).into_any_element(),
                    1,
                )
                .item(
                    "Environment",
                    whole(
                        "approval-environment",
                        environment_scope(request.environment.as_deref()),
                    )
                    .into_any_element(),
                    1,
                )
                .item(
                    "Requested by",
                    // On one line while it fits: the card stays short enough to answer without
                    // scrolling.
                    h_flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(whole("approval-recipient", display_text(&run.recipient)))
                        .child(whole("approval-use", use_text(run.pairing_use).to_owned()))
                        .into_any_element(),
                    1,
                );
            // Read from the folder before the card was first drawn, so the row never moves a
            // control. The folder can say anything, so the card says where it came from.
            if let Some((_, found)) = self.checkout.as_ref().filter(|(id, _)| *id == request.id) {
                self.note("approval-checkout-note", CHECKOUT_NOTE);
                facts = facts.item(
                    "Checkout",
                    v_flex()
                        .child(
                            self.said("approval-checkout", found.text())
                                .text_sm()
                                .min_w_0()
                                .whitespace_normal(),
                        )
                        .child(
                            self.said("approval-checkout-note", CHECKOUT_NOTE)
                                .text_xs()
                                .text_color(muted),
                        )
                        .into_any_element(),
                    1,
                );
            }
            body = body.child(facts);
            let rows: Vec<TableRow> = run
                .values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    let source = format!(
                        "{} of \u{201c}{}\u{201d}",
                        display_text(&value.field),
                        display_text(&value.entry)
                    );
                    self.note(
                        format!("approval-value-{index}"),
                        format!("{} receives {source} (alias {})", value.key, value.alias),
                    );
                    let cells = Cells::new(&COLS, "keys", index);
                    TableRow::new()
                        .id(("approval-key-row", index))
                        .child(cells.put(tagged(format!("approval-value-{index}"), value.key.clone())))
                        .child(
                            cells.put(
                                v_flex()
                                    .child(self.said(format!("approval-source-{index}"), source).text_sm())
                                    .child(
                                        self.said(format!("approval-alias-{index}"), format!("alias {}", value.alias))
                                            .text_xs()
                                            .text_color(muted),
                                    ),
                            ),
                        )
                })
                .collect();
            body = if rows.is_empty() {
                body.child(
                    self.said("approval-no-keys", "No key receives a vault value.")
                        .text_sm()
                        .text_color(muted),
                )
            } else {
                body.child(table("Keys and where each value comes from", &HEADS, rows))
            };
            body = body.children(self.literal_keys(run, cx));
            body = body.child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .child(
                        self.said(
                            "approval-disclosure",
                            "The approved child can read and print these values.",
                        )
                        .text_sm(),
                    )
                    .child(
                        self.said("approval-output", masking_text(run.masking))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    ),
            );
        } else if let Some(git) = &request.git {
            body = body.child(self.git_facts(git, cx));
        } else {
            body = body.children(request.details.iter().enumerate().map(|(index, text)| {
                let shown = display_text(text);
                if request.project.is_some()
                    || (!request.choices.is_empty()
                        && (index == 3 || (index == 1 && !text.starts_with("Form action:"))))
                {
                    self.note(format!("approval-detail-{index}"), shown.clone());
                }
                div().text_sm().child(shown)
            }));
            if let Some(pairing_use) = request.pairing_use {
                body = body.child(self.said("approval-pair-use", pairing_use_text(pairing_use)).text_sm());
            }
            if let Some(role) = request.pairing {
                body = body.child(
                    self.said("approval-pair-lasts", pairing_lasts(role))
                        .text_sm()
                        .text_color(muted),
                );
            }
        }
        if let Some(remaining) = self.state.remaining {
            body = body
                .child(
                    self.said("approval-remaining", format!("Expires in {} s", remaining.as_secs()))
                        .text_sm()
                        .text_color(muted),
                )
                .child(
                    tagged(
                        "approval-remaining-bar",
                        Progress::new("approval-remaining-bar")
                            .accessibility_label("Time left to answer this request")
                            .value(remaining.as_secs_f32() / 60. * 100.),
                    )
                    .w_48(),
                );
        }
        // A pairing is not a one-time release, so its button does not say so.
        // @see docs/specs/300-local-access/spec.md [FR-2]
        // @see docs/specs/300-local-access/design.md [DES-PAIR]
        let answer = if request.pairing.is_some() {
            "Pair"
        } else {
            "Allow once"
        };
        self.note("access-allow-label", answer);
        let timed_offered = request.run.is_some() && !self.state.grant_cap;
        let timed_open = self.timed.as_ref().is_some_and(|timed| timed.id == id);
        let fill = !request.choices.is_empty();
        tagged("access-pending", body)
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().primary)
            .child(
                v_flex()
                    .gap_2()
                    .pt_2()
                    .when(fill, |el| {
                        el.child(
                            self.said(
                                "access-login-title",
                                "Choose one entry to fill. Nothing is filled until you choose.",
                            )
                            .text_sm()
                            .text_color(muted),
                        )
                    })
                    .children(request.choices.iter().enumerate().map(|(index, login)| {
                        let entry = login.id;
                        // The title and the user name beside it, whole: a long title wraps
                        // inside the button and is never cut.
                        let text = if login.user.is_empty() {
                            display_text(&login.title)
                        } else {
                            format!("{} \u{b7} {}", display_text(&login.title), display_text(&login.user))
                        };
                        reserved_choice(
                            format!("access-login-{index}"),
                            format!("access-login-selected-{index}"),
                            Button::new(("choose-login", index))
                                .small()
                                .h_auto()
                                .py_1()
                                .child(
                                    self.said(format!("access-login-text-{index}"), text)
                                        .min_w_0()
                                        .whitespace_normal(),
                                )
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.login = Some((id, entry));
                                    cx.notify();
                                })),
                            selected == Some(entry),
                        )
                    }))
                    .child(
                        h_flex()
                            .relative()
                            .gap_2()
                            .on_key_down(cx.listener(Self::page_decision))
                            .child(self.decision_marker(
                                id,
                                [self.deny.clone(), self.allow_for.clone(), self.allow_once.clone()],
                            ))
                            .child(tagged(
                                "access-deny",
                                Button::new("access-deny")
                                    .track_focus(&self.deny)
                                    .label("Deny")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(Action::Decide {
                                            id,
                                            allow: false,
                                            login: None,
                                        });
                                    })),
                            ))
                            .when(timed_offered, |row| {
                                row.child(
                                    tagged(
                                        "access-allow-for",
                                        Button::new("access-allow-for")
                                            .track_focus(&self.allow_for)
                                            .label("Allow for…")
                                            .selected(timed_open)
                                            .disabled(guarded)
                                            .on_click(cx.listener(move |panel, event: &ClickEvent, window, cx| {
                                                if !panel.approval_click(event) {
                                                    return;
                                                }
                                                panel.toggle_timed(id, window, cx);
                                            })),
                                    )
                                    .when(timed_open, |el| el.child(tagged("access-allow-for-open", div()))),
                                )
                            })
                            .child(
                                tagged(
                                    "access-allow",
                                    Button::new("access-allow")
                                        .track_focus(&self.allow_once)
                                        .primary()
                                        .label(answer)
                                        // Greyed out while the guard runs. Deny stays available.
                                        .disabled(!chosen || guarded)
                                        .on_click(cx.listener(move |panel, event: &ClickEvent, _, cx| {
                                            if panel.state.allow_guarded || !panel.approval_click(event) {
                                                return;
                                            }
                                            cx.emit(Action::Decide {
                                                id,
                                                allow: true,
                                                login: selected,
                                            });
                                        })),
                                )
                                .when(guarded, |el| el.child(tagged("access-allow-guarded", div()))),
                            ),
                    )
                    .children(self.gate("access-allow", !chosen || guarded, allow_reason, cx))
                    .when(timed_offered, |el| {
                        // Recorded with the other gates. The reason is the one drawn above.
                        let _ = self.gate("access-allow-for", guarded, allow_reason, cx);
                        el
                    })
                    .when(request.run.is_some() && self.state.grant_cap, |el| {
                        el.child(
                            self.said(
                                "access-allow-for-absent",
                                "Allow for… is not offered while 8 timed approvals are active. \
                                 Stop one in the list above, or use Allow once.",
                            )
                            .text_xs()
                            .text_color(muted),
                        )
                    })
                    .children(
                        request
                            .run
                            .as_ref()
                            .filter(|_| timed_offered && timed_open)
                            .and_then(|run| self.timed_panel(run, cx)),
                    ),
            )
    }

    /// The template's literal keys. The names are always listed. The values stay behind **Show**,
    /// collapsed by default, because a literal may have been pasted into the file by mistake.
    /// Both come from the template file and never from the vault, go through the same escaping
    /// as the arguments and wrap whole.
    fn literal_keys(&self, run: &RunSummary, cx: &Context<Self>) -> Vec<AnyElement> {
        if run.literals.is_empty() {
            return Vec::new();
        }
        let muted = cx.theme().muted_foreground;
        let count = run.literals.len();
        let noun = if count == 1 { "key" } else { "keys" };
        let names = run
            .literals
            .iter()
            .map(|literal| display_text(&literal.key))
            .collect::<Vec<_>>()
            .join(", ");
        let open = self.literals_open;
        let mut rows = vec![
            h_flex()
                .gap_2()
                .items_start()
                .child(
                    self.said("approval-literals", format!("{count} literal {noun}: {names}"))
                        .text_sm()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(muted),
                )
                .child(tagged(
                    "approval-literals-show",
                    Button::new("approval-literals-show")
                        .small()
                        .label(if open { "Hide" } else { "Show" })
                        .selected(open)
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.literals_open = !panel.literals_open;
                            cx.notify();
                        })),
                ))
                .into_any_element(),
        ];
        if open {
            rows.extend(run.literals.iter().enumerate().map(|(index, literal)| {
                self.said(
                    format!("approval-literal-{index}"),
                    format!("{} = \"{}\"", display_text(&literal.key), display_text(&literal.value)),
                )
                .text_sm()
                .min_w_0()
                .whitespace_normal()
                .into_any_element()
            }));
        }
        rows
    }

    /// Folder consent and reference copying use separate tickets and click guards.
    fn project_request(&self, index: usize, request: &ProjectRequest, cx: &Context<Self>) -> Div {
        let id = request.id;
        let guarded = self.state.add_guarded.contains(&id);
        let muted = cx.theme().muted_foreground;
        let seconds = request.remaining.as_secs();
        let (title, action, note, guard) = if request.offer.is_some() {
            (
                "Copy bindings to this worktree?",
                "Copy bindings",
                format!("Choose “Not now” for manual setup. Expires in {seconds} s"),
                "Available in a moment, so a stray click cannot copy bindings.",
            )
        } else {
            (
                "Add this project?",
                "Add",
                format!("Nothing in this folder is read until you add it. Expires in {seconds} s"),
                "Available in a moment, so a stray click cannot add this project.",
            )
        };
        tagged(
            format!("project-request-{index}"),
            v_flex()
                .gap_1()
                .child(self.said("project-request-title", title).font_weight(gpui::FontWeight::SEMIBOLD))
                .child(div().text_sm().child(format!(
                    "Folder: {}",
                    display_text(&request.project.path.display().to_string())
                )))
                .child(div().text_sm().child(format!(
                    "Environment: {}",
                    environment_scope(request.project.environment.as_deref())
                )))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(format!("Requested by: {}", display_text(&request.client))),
                )
                .when_some(request.offer.as_ref(), |el, offer| {
                    let path = display_text(&offer.source.path.display().to_string());
                    let source = format!("From: {path} · {}", offer.from.text());
                    let target = format!("To: {}", offer.to.text());
                    let warning = "Code in this checkout can receive these values when you approve a command. Approvals and later binding changes stay separate.";
                    el.child(self.said("worktree-source", source).text_sm())
                        .child(self.said("worktree-target", target).text_sm())
                        .children(offer.rows.iter().enumerate().map(|(i, row)| {
                            let alias = display_text(&row.alias);
                            let entry = display_text(&row.title);
                            let field = display_text(&row.field);
                            let mapping = format!("{alias} → “{entry}” · {field}");
                            self.said(format!("worktree-alias-{i}"), mapping).text_sm()
                        }))
                        .child(self.said("worktree-warning", warning).text_sm())
                })
                .child(div().text_sm().text_color(muted).child(note))
                .child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .when(request.offer.is_some(), |row| {
                            row.relative()
                                .on_key_down(cx.listener(Self::page_decision))
                                .child(self.decision_marker(ApprovalId(id), [self.skip_copy.clone(), self.confirm_copy.clone()]))
                        })
                        .child(tagged(
                            format!("project-request-decline-{index}"),
                            Button::new(("project-request-decline", index))
                                .when(request.offer.is_some(), |b| b.track_focus(&self.skip_copy))
                                .small()
                                .label("Not now")
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::DeclineProject(id)))),
                        ))
                        .child(
                            tagged(
                                format!("project-request-add-{index}"),
                                Button::new(("project-request-add", index))
                                .when(request.offer.is_some(), |b| b.track_focus(&self.confirm_copy))
                                    .primary()
                                    .small()
                                    .label(action)
                                    // Greyed out while the guard runs. Not now stays available.
                                    .disabled(guarded)
                                    .on_click(cx.listener(move |panel, event: &ClickEvent, _, cx| {
                                        if panel.state.add_guarded.contains(&id) || !panel.approval_click(event) {
                                            return;
                                        }
                                        cx.emit(Action::ConfirmProject(id));
                                    })),
                            )
                            .when(guarded, |el| {
                                el.child(tagged(format!("project-request-add-guarded-{index}"), div()))
                            }),
                        ),
                )
                .children(self.gate(
                    &format!("project-request-add-{index}"),
                    guarded,
                    guard,
                    cx,
                )),
        )
        .p_3()
        .border_1()
        .rounded_md()
        .border_color(cx.theme().border)
    }
}
