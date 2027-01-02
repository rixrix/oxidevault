//! The Clients tab: one table of paired terminals and browsers, with a single action column.
// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _};
use gpui_component::button::Button;
use gpui_component::table::TableRow;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::{PairingUse, Role};

use super::copy::CopyText;
use super::{
    Action, Cells, Col, Panel, display_text, empty_state, pause_text, short_time, slug, table, tagged, use_text,
};
use crate::access::{ClientRow, HistoryOperation};
use crate::theme::{card, hint};

pub(super) fn role_label(role: Role) -> &'static str {
    match role {
        Role::Terminal => "Terminal",
        Role::Browser => "Browser",
    }
}

/// The clients table. The client and its label are the long columns.
const COLS: [Col; 6] = [
    Col::flex(110.),
    Col::flex(90.),
    Col::Fixed(76.),
    Col::Fixed(100.),
    Col::Fixed(100.),
    Col::Fixed(112.),
];
const HEADS: [(&str, Col); 6] = [
    ("Client", COLS[0]),
    ("Client label", COLS[1]),
    ("Kind", COLS[2]),
    ("Paired", COLS[3]),
    ("Last request", COLS[4]),
    ("", COLS[5]),
];

/// A client with no request for this long, and paired for longer, is marked unused.
const UNUSED_SECONDS: i64 = 7 * 24 * 60 * 60;

/// What the record says about a client's use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Upkeep {
    /// A request within seven days.
    Active,
    /// Paired within seven days, or its age is not recorded: too early to call it unused.
    Recent,
    /// Paired for longer than seven days, and the record shows no request in that time.
    Unused,
    /// No request is recorded, but the record was trimmed after the window began, or a time
    /// cannot be read, so the client may have been used. It is never removed with the unused.
    Unknown,
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// Classify one client. `shown` is the newest request the history on screen names, which is
/// taken with the record's own last request, whichever is later.
///
/// Only a request the record shows, or a complete record, can make a client unused. Trimming
/// drops the oldest records first, so the newest request survives it: a client whose newest
/// request is older than the window is unused whatever was trimmed.
pub(super) fn upkeep(client: &ClientRow, shown: Option<&str>, now: jiff::Timestamp) -> Upkeep {
    let cutoff = now.as_second().saturating_sub(UNUSED_SECONDS);
    let parse = |text: &str| text.parse::<jiff::Timestamp>().map(jiff::Timestamp::as_second);
    let mut last = None;
    for text in client.last_request.as_deref().into_iter().chain(shown) {
        let Ok(at) = parse(text) else { return Upkeep::Unknown };
        last = last.max(Some(at));
    }
    if let Some(last) = last {
        return if last >= cutoff { Upkeep::Active } else { Upkeep::Unused };
    }
    let Some(created) = client.created.as_deref() else {
        return Upkeep::Recent;
    };
    match parse(created) {
        Err(_) => Upkeep::Unknown,
        Ok(created) if created >= cutoff => Upkeep::Recent,
        Ok(_) => match client.record_from.as_deref().map(parse) {
            None => Upkeep::Unused,
            Some(Ok(from)) if from <= cutoff => Upkeep::Unused,
            Some(_) => Upkeep::Unknown,
        },
    }
}

impl Panel {
    /// The state of one client now.
    fn client_upkeep(&self, client: &ClientRow) -> Upkeep {
        upkeep(
            client,
            self.last_request_time(client).as_deref(),
            jiff::Timestamp::now(),
        )
    }

    /// Identifiers of the clients that are unused now.
    pub(super) fn unused_ids(&self) -> Vec<String> {
        self.state
            .clients
            .iter()
            .filter(|client| self.client_upkeep(client) == Upkeep::Unused)
            .map(|client| client.id.clone())
            .collect()
    }

    /// **Remove unused**: one confirmation that names every client it would remove.
    fn request_unused_removal(&mut self, cx: &mut Context<Self>) {
        let ids = self.unused_ids();
        let clients: Vec<&ClientRow> = self.state.clients.iter().filter(|c| ids.contains(&c.id)).collect();
        if clients.is_empty() {
            return;
        }
        let names = clients
            .iter()
            .map(|client| {
                let short: String = client.id.chars().take(8).collect();
                let own = client
                    .client_label
                    .as_deref()
                    .map(display_text)
                    .filter(|own| !own.is_empty())
                    .map(|own| format!(" \u{201c}{own}\u{201d}"))
                    .unwrap_or_default();
                format!(
                    "{}{own} ({} client {short})",
                    display_text(&client.label),
                    role_label(client.role)
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let count = clients.len();
        let body = format!(
            "{names}. {} no request in 7 days and will no longer be able to send requests to this \
             desktop. Any of them can pair again. A client used in the last 7 days is not removed.",
            if count == 1 { "It made" } else { "Each made" }
        );
        let actions = clients
            .iter()
            .map(|client| Action::Revoke {
                id: client.id.clone(),
                label: client.label.clone(),
            })
            .collect();
        self.removal = Some(super::Removal {
            actions,
            unused_only: true,
            title: if count == 1 {
                "Remove this unused client?"
            } else {
                "Remove these unused clients?"
            },
            body,
            confirm: "Remove unused",
        });
        cx.notify();
    }

    /// When the client last asked for something, from the history. The history names a pair
    /// as `label (Role · first eight characters of its id)`.
    fn last_request_time(&self, client: &ClientRow) -> Option<String> {
        let start = format!("{} (", client.label);
        let end = format!("· {})", client.id.chars().take(8).collect::<String>());
        self.state
            .history
            .iter()
            .find(|row| {
                row.caller.starts_with(&start)
                    && row.caller.ends_with(&end)
                    && matches!(
                        row.operation,
                        HistoryOperation::Run
                            | HistoryOperation::WorkflowStatus
                            | HistoryOperation::Fill
                            | HistoryOperation::Scan
                            | HistoryOperation::Worktree
                            | HistoryOperation::GitCredential
                    )
            })
            .map(|row| row.time.clone())
    }

    fn last_request(&self, client: &ClientRow) -> String {
        self.last_request_time(client)
            .or_else(|| client.last_request.clone())
            .map_or_else(|| "—".to_owned(), |time| short_time(&time))
    }

    fn client_row(&self, index: usize, client: &ClientRow, cx: &Context<Self>) -> TableRow {
        let (id, label) = (client.id.clone(), client.label.clone());
        let created = client
            .created
            .as_deref()
            .map_or_else(|| "Before times were recorded".to_owned(), short_time);
        let short: String = client.id.chars().take(8).collect();
        let own = client
            .client_label
            .as_deref()
            .map_or_else(|| "—".to_owned(), display_text);
        let muted = cx.theme().muted_foreground;
        let cells = Cells::new(&COLS, "clients", index);
        TableRow::new()
            .id(("client-row", index))
            .child(
                cells.put(
                    v_flex()
                        .debug_selector(move || format!("client-row-{index}"))
                        .child(
                            self.said(format!("client-name-{index}"), display_text(&client.label))
                                .text_sm(),
                        )
                        .child(
                            self.said(format!("client-id-{index}"), short)
                                .text_xs()
                                .text_color(muted),
                        ),
                ),
            )
            .child(cells.put(self.said(format!("client-label-{index}"), own)))
            .child(
                cells.put(
                    v_flex()
                        .child(tagged(
                            format!("client-role-{index}-{}", slug(role_label(client.role))),
                            Tag::secondary().small().child(role_label(client.role)),
                        ))
                        .children((client.role == Role::Terminal).then(|| {
                            self.said(format!("client-use-{index}"), use_text(client.pairing_use))
                                .text_xs()
                                .text_color(muted)
                        })),
                ),
            )
            .child(cells.put(self.said(format!("client-paired-{index}"), created)))
            .child(
                cells.put(
                    v_flex()
                        .child(self.said(format!("client-last-{index}"), self.last_request(client)))
                        .children(match self.client_upkeep(client) {
                            Upkeep::Unused => Some(self.said(format!("client-upkeep-{index}"), "No request in 7 days")),
                            Upkeep::Unknown => Some(
                                self.said(
                                    format!("client-upkeep-{index}"),
                                    "No request recorded. Older history was trimmed, so it may have been used.",
                                )
                                .text_color(muted),
                            ),
                            Upkeep::Active | Upkeep::Recent => None,
                        })
                        .children(client.pause.map(|(reason, until)| {
                            let remaining = until.saturating_duration_since(cx.background_executor().now());
                            self.said(format!("client-paused-{index}"), pause_text(reason, remaining))
                                .text_color(cx.theme().warning)
                        }))
                        .text_xs(),
                ),
            )
            .child(
                cells.put(
                    v_flex()
                        .gap_1()
                        .items_start()
                        .children(self.resume_control(index, client, cx))
                        .children(self.use_controls(index, client, cx))
                        .child(tagged(
                            format!("access-revoke-{index}"),
                            Button::new(("revoke", index))
                                .small()
                                .label("Revoke…")
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.request_removal(
                                        Action::Revoke {
                                            id: id.clone(),
                                            label: label.clone(),
                                        },
                                        cx,
                                    );
                                })),
                        )),
                ),
            )
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    /// **Resume** on a paused client. The rate limit and the next denial still count.
    fn resume_control(&self, index: usize, client: &ClientRow, cx: &Context<Self>) -> Option<AnyElement> {
        client.pause?;
        let (id, label) = (client.id.clone(), client.label.clone());
        Some(
            tagged(
                format!("client-resume-{index}"),
                Button::new(("client-resume", index))
                    .small()
                    .label("Resume")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Action::ResumeClient {
                            id: id.clone(),
                            label: label.clone(),
                        });
                    })),
            )
            .into_any_element(),
        )
    }

    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// One button for each use this terminal's pairing does not have. A pairing with none
    /// set offers both. Either way the next request asks again, so nothing is confirmed first.
    fn use_controls(&self, index: usize, client: &ClientRow, cx: &Context<Self>) -> Vec<AnyElement> {
        if client.role != Role::Terminal {
            return Vec::new();
        }
        [
            (PairingUse::Agent, "Set to agent"),
            (PairingUse::Person, "Set to person"),
        ]
        .into_iter()
        .filter(|(pairing_use, _)| client.pairing_use != Some(*pairing_use))
        .map(|(pairing_use, text)| {
            let (id, label) = (client.id.clone(), client.label.clone());
            let name = format!("client-set-{}-{index}", use_text(Some(pairing_use)));
            tagged(
                name.clone(),
                Button::new(gpui::SharedString::from(name))
                    .small()
                    .label(text)
                    .tooltip("Ends this client's timed approvals and its waiting request.")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Action::SetClientUse {
                            id: id.clone(),
                            label: label.clone(),
                            pairing_use,
                        });
                    })),
            )
            .into_any_element()
        })
        .collect()
    }

    pub(super) fn clients_tab(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.state;
        if !state.enabled {
            return hint("Enable local access to see the paired clients.", cx).into_any_element();
        }
        let rows: Vec<TableRow> = state
            .clients
            .iter()
            .enumerate()
            .map(|(index, client)| self.client_row(index, client, cx))
            .collect();
        let unused = self.unused_ids().len();
        let next = if state.suspended {
            "No clients yet. Resume local access to pair one."
        } else {
            "No clients yet. Click Pair terminal, then run `oxidevault-cli pair`."
        };
        // Pairing controls are drawn once: in the guide while a pair step is Now, here after.
        let pairing = !state.suspended && !self.guide_pairs();
        v_flex()
            .gap_3()
            .when(rows.is_empty(), |el| {
                self.note("clients-next", next);
                el.child(empty_state(
                    "clients-empty",
                    "No clients",
                    next,
                    self.copy_control("clients-pair", CopyText::PairCommand, cx),
                ))
            })
            .when(unused > 0, |el| {
                let text = if unused == 1 {
                    "1 client made no request in 7 days.".to_owned()
                } else {
                    format!("{unused} clients made no request in 7 days.")
                };
                el.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(self.said("clients-unused", text).text_sm())
                        .child(tagged(
                            "access-remove-unused",
                            Button::new("access-remove-unused")
                                .small()
                                .label("Remove unused…")
                                .on_click(cx.listener(|panel, _, _, cx| panel.request_unused_removal(cx))),
                        )),
                )
            })
            .when(!rows.is_empty(), |el| el.child(table("Paired clients", &HEADS, rows)))
            .when(pairing, |el| el.child(card(cx).p_3().child(self.pairing_controls(cx))))
            .child(hint(
                "Give each coding session its own client so requests do not queue.",
                cx,
            ))
            .into_any_element()
    }
}
