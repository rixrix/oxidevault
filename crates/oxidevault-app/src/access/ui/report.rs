//! What ran while the vault was locked: the report shown once after the next unlock.
//!
//! One row for each timed approval that kept working: the command, how many times it ran, the
//! first and last time, and why it ended when it has. The rows are built from the desktop's own
//! record, which names commands, counts and times and never holds a field value.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-18] [DES-SCREENS] [DES-GRANT]

use std::path::Path;

use gpui::{App, ClickEvent, Div, ParentElement as _, Styled as _, Window};
use gpui_component::button::Button;
use gpui_component::table::TableRow;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use super::{Cells, Col, ProjectName, command_text, environment_label, group, short_time, table, tagged};
use crate::access::{GrantEndReason, HeldRun};

/// One row of the report, as drawn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReportRow {
    pub command: String,
    pub project: String,
    pub uses: String,
    pub first: String,
    pub last: String,
    pub ended: String,
}

fn ended_text(reason: Option<GrantEndReason>) -> &'static str {
    match reason {
        None => "Still working",
        Some(GrantEndReason::Lifetime) => "Time ran out",
        Some(GrantEndReason::UseCount) => "Use limit reached",
        Some(GrantEndReason::Stopped) => "Stopped",
        Some(GrantEndReason::Locked) => "Ended at lock",
        Some(GrantEndReason::IdleSuspended) => "Ended when idle",
        Some(GrantEndReason::Paused) => "Paused",
        Some(GrantEndReason::TurnedOff) => "Local access turned off",
        Some(GrantEndReason::VaultSwitched) => "Another vault opened",
        Some(GrantEndReason::Quit) => "App quit",
        Some(GrantEndReason::PairRevoked) => "Client revoked",
        Some(GrantEndReason::ProjectRemoved) => "Project removed",
        Some(GrantEndReason::BindingChanged) => "Binding changed",
        Some(GrantEndReason::TemplateChanged) => "Template changed",
        Some(GrantEndReason::ProgramChanged) => "Program changed",
        Some(GrantEndReason::HistoryWriteFailed) => "Record could not be written",
        Some(GrantEndReason::Logout) => "Logged out",
        Some(GrantEndReason::EntryChanged) => "Entry changed",
    }
}

/// The rows for what ran. Paths, programs and arguments are escaped like everywhere else.
pub(crate) fn rows(runs: &[HeldRun], home: Option<&Path>) -> Vec<ReportRow> {
    runs.iter()
        .map(|run| {
            let command = command_text(&run.program, &run.arguments);
            let project = ProjectName::new(&run.project.path, home);
            ReportRow {
                command,
                project: format!(
                    "{} · {}",
                    project.relative,
                    environment_label(run.project.environment.as_deref())
                ),
                uses: if run.count == 1 {
                    "1 time".to_owned()
                } else {
                    format!("{} times", run.count)
                },
                first: short_time(&run.first),
                last: short_time(&run.last),
                ended: ended_text(run.ended).to_owned(),
            }
        })
        .collect()
}

/// The title and hint, then every cell, in reading order. A test that lists these has listed
/// every string of the report.
pub(crate) fn strings(rows: &[ReportRow]) -> Vec<String> {
    let mut all = vec![TITLE.to_owned(), HINT.to_owned(), DISMISS.to_owned()];
    for row in rows {
        all.extend([
            row.command.clone(),
            row.project.clone(),
            row.uses.clone(),
            row.first.clone(),
            row.last.clone(),
            row.ended.clone(),
        ]);
    }
    all
}

/// The report table: the command and the project are the long columns.
const COLS: [Col; 6] = [
    Col::Flex { min: 110., grow: 2. },
    Col::flex(100.),
    Col::Fixed(60.),
    Col::Fixed(128.),
    Col::Fixed(128.),
    Col::Fixed(84.),
];
const HEADS: [(&str, Col); 6] = [
    ("Command", COLS[0]),
    ("Project", COLS[1]),
    ("Ran", COLS[2]),
    ("First", COLS[3]),
    ("Last", COLS[4]),
    ("Grant", COLS[5]),
];

const TITLE: &str = "What ran while the vault was locked";
const HINT: &str = "Each run used a timed approval that kept working after the lock.";
const DISMISS: &str = "Dismiss";

/// The report over the vault. `dismiss` runs on **Dismiss**.
pub(crate) fn view(
    rows: &[ReportRow],
    cx: &App,
    dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let table_rows = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let cells = Cells::new(&COLS, "report", index);
            let cell =
                |name: &str, text: &str| cells.put(tagged(format!("report-{name}-{index}"), text.to_owned()).text_sm());
            TableRow::new()
                .id(("report-row", index))
                .child(cell("command", &row.command))
                .child(cell("project", &row.project))
                .child(cell("uses", &row.uses))
                .child(cell("first", &row.first))
                .child(cell("last", &row.last))
                .child(cell("ended", &row.ended))
        })
        .collect();
    tagged(
        "report",
        group("report-group").title(tagged("report-title", TITLE)).child(
            v_flex()
                .gap_2()
                .child(
                    tagged("report-hint", HINT)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(table("What ran while the vault was locked", &HEADS, table_rows))
                .child(h_flex().justify_end().child(tagged(
                    "report-dismiss",
                    Button::new("report-dismiss").small().label(DISMISS).on_click(dismiss),
                ))),
        ),
    )
    .px_3()
    .py_2()
}
