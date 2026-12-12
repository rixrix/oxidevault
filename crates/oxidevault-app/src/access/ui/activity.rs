//! The Activity tab: filters by operation, project and client, and one table of the history,
//! newest first.
//!
//! The operation filter lists every operation the history records, including the three kinds
//! of a timed approval. The project filter lists the folders of the Projects tab and the
//! client filter the pairs of the Clients tab. The three combine: a row is shown when it
//! passes each one that is set.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-17] [DES-MULTI]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::table::TableRow;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::history::GrantKind;

use super::copy::CopyText;
use super::{
    Cells, Col, HISTORY_LIMIT, Panel, ProjectName, choice, display_text, empty_state, short_time, slug, table, tagged,
};
use crate::access::{HistoryOperation, HistoryOutcome};
use crate::theme::hint;

/// Every operation the filter offers, in display order: the requests and changes, then the
/// three kinds of a timed approval.
fn filter_operations() -> impl Iterator<Item = HistoryOperation> {
    HistoryOperation::ALL
        .into_iter()
        .chain(GrantKind::ALL.into_iter().map(HistoryOperation::Grant))
}

/// The history table: short columns keep a width, the long ones share the rest.
const COLS: [Col; 6] = [
    Col::Fixed(128.),
    Col::Fixed(112.),
    Col::flex(90.),
    Col::flex(90.),
    Col::Fixed(88.),
    Col::Fixed(96.),
];
const HEADS: [(&str, Col); 6] = [
    ("Time", COLS[0]),
    ("Operation", COLS[1]),
    ("Caller", COLS[2]),
    ("Scope", COLS[3]),
    ("Environment", COLS[4]),
    ("Outcome", COLS[5]),
];

impl Panel {
    pub(super) fn activity_tab(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.state;
        if !state.enabled {
            return hint("Enable local access to see the history of this vault.", cx).into_any_element();
        }
        let filter = self.filter;
        let option = |selector: String, label: &'static str, value: Option<HistoryOperation>| {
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
            .child(option("activity-filter-all".into(), "All", None))
            .children(filter_operations().map(|operation| {
                option(
                    format!("activity-filter-{}", slug(operation.label())),
                    operation.label(),
                    Some(operation),
                )
            }));
        // One line of choices per filter, led by its name. `All` clears that filter only.
        let line = |name: &'static str, options: Vec<gpui::Div>| {
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .w_16()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(name),
                )
                .children(options)
        };
        let folders: Vec<PathBuf> = state.projects.iter().fold(Vec::new(), |mut folders, row| {
            if !folders.contains(&row.project.path) {
                folders.push(row.project.path.clone());
            }
            folders
        });
        let by_project = |key: String, label: String, value: Option<PathBuf>| {
            let selected = self.filter_project == value;
            choice(
                format!("activity-project-{key}"),
                format!("activity-project-selected-{key}"),
                Button::new(SharedString::from(format!("activity-project-{key}")))
                    .xsmall()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.filter_project.clone_from(&value);
                        cx.notify();
                    })),
                selected,
            )
        };
        let mut projects = vec![by_project("all".into(), "All".into(), None)];
        for (index, folder) in folders.iter().enumerate() {
            let name = ProjectName::new(folder, state.home.as_deref());
            // Two folders of one name are told apart by their paths.
            let twin = folders
                .iter()
                .any(|other| other != folder && other.file_name() == folder.file_name());
            let label = if twin { name.relative } else { display_text(&name.name) };
            self.note(format!("activity-project-{index}"), name.full);
            projects.push(by_project(index.to_string(), label, Some(folder.clone())));
        }
        let by_client = |key: String, label: String, value: Option<String>| {
            let selected = self.filter_client == value;
            choice(
                format!("activity-client-{key}"),
                format!("activity-client-selected-{key}"),
                Button::new(SharedString::from(format!("activity-client-{key}")))
                    .xsmall()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.filter_client.clone_from(&value);
                        cx.notify();
                    })),
                selected,
            )
        };
        let mut clients = vec![by_client("all".into(), "All".into(), None)];
        for (index, client) in state.clients.iter().enumerate() {
            // The label the client chose for itself, then the desktop's own label for it.
            let label = match &client.client_label {
                Some(own) => format!("{} · {}", display_text(own), display_text(&client.label)),
                None => display_text(&client.label),
            };
            self.note(format!("activity-client-{index}"), label.clone());
            clients.push(by_client(index.to_string(), label, Some(client.id.clone())));
        }
        let filtered = filter.is_some() || self.filter_project.is_some() || self.filter_client.is_some();
        let shown: Vec<_> = state
            .history
            .iter()
            .filter(|row| filter.is_none_or(|operation| row.operation == operation))
            .filter(|row| self.filter_project.is_none() || row.project == self.filter_project)
            .filter(|row| self.filter_client.is_none() || row.client == self.filter_client)
            .collect();
        let hidden = shown.len().saturating_sub(HISTORY_LIMIT);
        let rows: Vec<TableRow> = shown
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
                let danger = cx.theme().danger;
                self.note(format!("activity-caller-{index}"), row.caller.clone());
                self.note(format!("activity-scope-{index}"), row.scope.clone());
                let cells = Cells::new(&COLS, "activity", index);
                TableRow::new()
                    .id(("activity-row", index))
                    .child(
                        cells.put(
                            div()
                                .debug_selector(move || format!("activity-row-{index}"))
                                .child(short_time(&row.time)),
                        ),
                    )
                    .child(cells.put(tagged(
                        format!("activity-row-{index}-{operation}-{result}"),
                        row.operation.label(),
                    )))
                    .child(cells.put(display_text(&row.caller)))
                    .child(cells.put(display_text(&row.scope)))
                    .child(cells.put(row.environment.clone().unwrap_or_else(|| "—".into())))
                    .child(cells.put(div().when(failed, |el| el.text_color(danger)).child(outcome)))
            })
            .collect();
        let next = if filtered {
            "No history for these filters. Choose All in each to see every row."
        } else {
            "No history yet. Run a command through the CLI and its request is recorded here."
        };
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(line("Operation", vec![filters]))
                    .child(line("Project", projects))
                    .child(line("Client", clients)),
            )
            .when(rows.is_empty(), |el| {
                self.note("activity-next", next);
                el.child(empty_state(
                    "activity-empty",
                    "No history",
                    next,
                    // Choosing All is the next step under a filter, and needs no command.
                    (!filtered)
                        .then(|| self.copy_control("activity", CopyText::RunCommand { environment: None }, cx))
                        .flatten(),
                ))
            })
            .when(!rows.is_empty(), |el| el.child(table("History", &HEADS, rows)))
            .when(hidden > 0, |el| {
                el.child(hint(format!("{hidden} older rows are not shown."), cx))
            })
            .into_any_element()
    }
}
