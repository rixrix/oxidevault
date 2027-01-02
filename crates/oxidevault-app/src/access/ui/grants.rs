//! The grants area: active timed approvals, above the tabs.
//!
//! Each row names the project, environment, program, end time and use count. It never holds a
//! grant's keys' values and never shows the grant id. **Stop** sits in the action cell of
//! [`Panel::grant_row`], named `grant-actions-<index>`, and ends that grant at once.
// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, div};
use gpui_component::button::Button;
use gpui_component::table::TableRow;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};

use super::copy::CopyText;
use super::{
    Action, Cells, Col, Panel, ProjectName, breakable, command_text, compact_empty, environment_label, group,
    masking_text, table, tagged,
};
use crate::access::GrantRow;

/// `14:32`, in the time zone of this computer.
pub(super) fn clock_time(unix_seconds: u64) -> String {
    i64::try_from(unix_seconds)
        .ok()
        .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
        .map_or_else(
            || "unknown".to_owned(),
            |at| {
                let local = at.to_zoned_datetime(jiff::tz::TimeZone::system());
                format!("{:02}:{:02}", local.hour(), local.minute())
            },
        )
}

/// The grants table. The program and the project path are the long columns.
const COLS: [Col; 6] = [
    Col::flex(120.),
    Col::Fixed(92.),
    Col::Flex { min: 140., grow: 2. },
    Col::Fixed(76.),
    Col::Fixed(70.),
    Col::Fixed(72.),
];
const HEADS: [(&str, Col); 6] = [
    ("Project", COLS[0]),
    ("Environment", COLS[1]),
    ("Program", COLS[2]),
    ("Until", COLS[3]),
    ("Uses", COLS[4]),
    ("", COLS[5]),
];

impl Panel {
    /// The grants area, or `None` while local access is off.
    pub(super) fn grants_area(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let state = &self.state;
        if !state.enabled {
            return None;
        }
        let count = state.grants.len();
        self.note("access-grants-title", format!("Active grants ({count})"));
        let body = if state.grants.is_empty() {
            let next =
                "No timed approvals. Approve a run request for a time and it is listed here. To make a request, run:";
            self.note("access-grants-next", next);
            // The command is drawn before its Copy button, as every other hint draws one.
            let command = CopyText::RunCommand { environment: None };
            let action = h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .children(command.text().map(|text| {
                    self.said("access-grants-command", text)
                        .text_sm()
                        .font_family("monospace")
                }))
                .children(self.copy_control("grants", command, cx));
            v_flex().child(compact_empty("access-grants-empty", next, Some(action), cx))
        } else {
            let rows = state
                .grants
                .iter()
                .enumerate()
                .map(|(index, grant)| self.grant_row(index, grant, cx))
                .collect();
            v_flex().child(table("Active grants", &HEADS, rows))
        };
        Some(
            group("access-grants")
                .title(tagged(
                    "access-grants-title",
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(format!("Active grants ({count})")),
                ))
                .child(body)
                .into_any_element(),
        )
    }

    fn grant_row(&self, index: usize, grant: &GrantRow, cx: &Context<Self>) -> TableRow {
        let name = ProjectName::new(&grant.project.path, self.home());
        let muted = cx.theme().muted_foreground;
        let program = command_text(&grant.program, &grant.arguments);
        let id = grant.id;
        let until = format!("until {}", clock_time(grant.expires_at));
        let uses = format!("{} of {}", grant.used, grant.use_limit);
        let cells = Cells::new(&COLS, "grants", index);
        TableRow::new()
            .id(("grant-row", index))
            .child(
                cells.put(
                    // The folder as a home-relative path: two folders with one name differ here.
                    {
                        self.note(format!("grant-project-{index}"), name.relative.clone());
                        tagged(format!("grant-project-{index}"), breakable(&name.relative))
                    }
                    .text_sm()
                    .min_w_0()
                    .whitespace_normal(),
                ),
            )
            .child(cells.put(self.said(
                format!("grant-environment-{index}"),
                environment_label(grant.project.environment.as_deref()).to_owned(),
            )))
            .child(
                cells.put(
                    v_flex()
                        .child(self.said(format!("grant-program-{index}"), program).text_sm())
                        .child(
                            self.said(format!("grant-output-{index}"), masking_text(grant.masking))
                                .text_xs()
                                .text_color(muted),
                        )
                        .when(grant.held, |el| {
                            el.child(
                                self.said(format!("grant-held-{index}"), "Keeps working after lock")
                                    .text_xs()
                                    .text_color(muted),
                            )
                        }),
                ),
            )
            .child(cells.put(self.said(format!("grant-until-{index}"), until)))
            .child(cells.put(self.said(format!("grant-uses-{index}"), uses)))
            .child(
                cells.put(tagged(
                    format!("grant-actions-{index}"),
                    h_flex().flex_wrap().child(tagged(
                        format!("grant-stop-{index}"),
                        Button::new(("grant-stop", index))
                            .small()
                            .label("Stop")
                            .tooltip("Stop this timed approval. The next request asks again.")
                            // Stopping only reduces access, so it asks nothing first.
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::StopGrant(id)))),
                    )),
                )),
            )
    }
}
