//! The Clients tab: one table of paired terminals and browsers, with a single action column.

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _};
use gpui_component::button::Button;
use gpui_component::table::TableRow;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, v_flex};
use oxidevault_access::protocol::Role;

use super::copy::CopyText;
use super::{Action, Cells, Col, Panel, display_text, empty_state, short_time, slug, table, tagged};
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
    Col::Fixed(90.),
];
const HEADS: [(&str, Col); 6] = [
    ("Client", COLS[0]),
    ("Client label", COLS[1]),
    ("Kind", COLS[2]),
    ("Paired", COLS[3]),
    ("Last request", COLS[4]),
    ("", COLS[5]),
];

impl Panel {
    /// When the client last asked for something, from the history. The history names a pair
    /// as `label (Role · first eight characters of its id)`.
    fn last_request(&self, client: &ClientRow) -> String {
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
                        HistoryOperation::Run | HistoryOperation::WorkflowStatus | HistoryOperation::Fill
                    )
            })
            .map_or_else(|| "—".to_owned(), |row| short_time(&row.time))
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
            .child(cells.put(tagged(
                format!("client-role-{index}-{}", slug(role_label(client.role))),
                Tag::secondary().small().child(role_label(client.role)),
            )))
            .child(cells.put(self.said(format!("client-paired-{index}"), created)))
            .child(cells.put(self.said(format!("client-last-{index}"), self.last_request(client))))
            .child(
                cells.put(tagged(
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
            )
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
            .when(!rows.is_empty(), |el| el.child(table("Paired clients", &HEADS, rows)))
            .when(pairing, |el| el.child(card(cx).p_3().child(self.pairing_controls(cx))))
            .child(hint(
                "Give each coding session its own client so requests do not queue.",
                cx,
            ))
            .into_any_element()
    }
}
