//! Read-only password findings and vault statistics.
//!
//! @see docs/specs/150-vault-health/spec.md [FR-1]
//! @see docs/specs/150-vault-health/design.md [DES-OVR]
//! @see docs/specs/150-vault-health/spec.md [FR-2] [FR-3]
//! @see docs/specs/150-vault-health/design.md [DES-SCORE]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Task, Window, div, px, relative, uniform_list,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, h_flex, v_flex};
use oxidevault_core::{EntryId, HealthEntry, HealthReport};

use crate::entry_detail::format_date;
use crate::session::Session;

fn metric(
    label: &'static str,
    count: usize,
    comparison: Option<(usize, &'static str, Hsla)>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .p_3()
        .border_1()
        .border_color(theme.border)
        .rounded_md()
        .child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(label))
        .child(
            h_flex()
                .items_end()
                .gap_2()
                .child(
                    div()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(count.to_string()),
                )
                .when_some(comparison, |row, (total, basis, _)| {
                    row.child(
                        div()
                            .pb_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("of {total} {basis}")),
                    )
                }),
        )
        .when_some(comparison, |card, (total, _, color)| {
            let fraction = if total == 0 { 0. } else { count as f32 / total as f32 };
            card.child(
                div()
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .bg(theme.muted)
                    .overflow_hidden()
                    .child(div().h_full().w(relative(fraction)).rounded_full().bg(color)),
            )
        })
}

fn statistics(report: &HealthReport, cx: &App) -> impl IntoElement {
    let stats = &report.statistics;
    let theme = cx.theme();
    v_flex()
        .debug_selector(|| "health-statistics".into())
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .child(metric("Entries", stats.entries, None, cx))
                .child(metric("Groups", stats.groups, None, cx)),
        )
        .child(
            h_flex()
                .gap_3()
                .child(metric(
                    "Distinct passwords",
                    stats.distinct_passwords,
                    Some((report.checked, "checked", theme.warning)),
                    cx,
                ))
                .child(metric(
                    "Entries with passkeys",
                    stats.entries_with_passkeys,
                    Some((stats.entries, "entries", theme.primary)),
                    cx,
                )),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Counts exclude the recycle bin. Password counts respect report exclusions."),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Reused,
    Weak,
    Expired,
    Statistics,
}

impl Category {
    fn findings(self, report: &HealthReport) -> Option<&[HealthEntry]> {
        match self {
            Self::Reused => Some(&report.reused),
            Self::Weak => Some(&report.weak),
            Self::Expired => Some(&report.expired),
            Self::Statistics => None,
        }
    }
}

enum Scan {
    Busy,
    Running,
    Stale,
    Ready(Arc<HealthReport>),
}

pub(crate) struct HealthView {
    session: Entity<Session>,
    scan: Scan,
    category: Category,
    cancelled: Arc<AtomicBool>,
    _task: Option<Task<()>>,
}

impl Drop for HealthView {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl HealthView {
    pub(crate) fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            session,
            scan: Scan::Busy,
            category: Category::Reused,
            cancelled: Arc::new(AtomicBool::new(false)),
            _task: None,
        };
        view.refresh(cx);
        view
    }

    // @see docs/specs/150-vault-health/spec.md [FR-2] [FR-3]
    // @see docs/specs/150-vault-health/design.md [DES-SCORE]
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scan, Scan::Running) {
            return;
        }
        let session = self.session.read(cx);
        let revision = session.revision;
        let Some(input) = session.health_scan() else {
            self.scan = Scan::Busy;
            cx.notify();
            return;
        };
        self.scan = Scan::Running;
        let cancelled = self.cancelled.clone();
        let background = cx.background_spawn(async move { input.finish(|| cancelled.load(Ordering::Relaxed)) });
        self._task = Some(cx.spawn(async move |view, cx| {
            let Some(report) = background.await else { return };
            let _ = view.update(cx, |view, cx| {
                view.scan = if view.session.read(cx).revision == revision {
                    Scan::Ready(Arc::new(report))
                } else {
                    Scan::Stale
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    // @see docs/specs/150-vault-health/spec.md [FR-1]
    // @see docs/specs/150-vault-health/design.md [DES-OVR]
    fn open_entry(&self, id: EntryId, cx: &mut Context<Self>) {
        self.session.update(cx, |session, cx| {
            session.set_prompt(None, cx);
            session.request_select(id, cx);
        });
    }
}

impl Render for HealthView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let report = match &self.scan {
            Scan::Ready(report) => Some(report.clone()),
            _ => None,
        };
        let controls = h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .child(
                h_flex().gap_2().children(
                    [
                        (
                            Category::Reused,
                            "Reused",
                            report.as_ref().map(|report| report.reused.len()),
                        ),
                        (Category::Weak, "Weak", report.as_ref().map(|report| report.weak.len())),
                        (
                            Category::Expired,
                            "Expired",
                            report.as_ref().map(|report| report.expired.len()),
                        ),
                        (Category::Statistics, "Statistics", None),
                    ]
                    .map(|(category, title, count)| {
                        div().debug_selector(move || format!("health-category-{title}")).child(
                            Button::new(title)
                                .ghost()
                                .label(count.map_or_else(|| title.to_owned(), |count| format!("{title} ({count})")))
                                .selected(self.category == category)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.category = category;
                                    cx.notify();
                                })),
                        )
                    }),
                ),
            )
            .child(
                Button::new("health-refresh")
                    .ghost()
                    .label("Refresh")
                    .disabled(matches!(self.scan, Scan::Running))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );
        let mut body = v_flex().gap_3().w_full().child(controls);
        let Some(report) = report else {
            let status = match self.scan {
                Scan::Busy => "The vault is busy. Refresh after it finishes.",
                Scan::Running => "Checking vault health…",
                Scan::Stale => "The vault changed during the scan. Refresh to check again.",
                Scan::Ready(_) => "",
            };
            return body.child(div().text_sm().text_color(muted).child(status));
        };
        let category = self.category;
        let Some(rows) = category.findings(&report) else {
            return body.child(statistics(&report, cx));
        };
        let count = rows.len();
        let theme = cx.theme();
        body = body
            .child(
                h_flex()
                    .gap_3()
                    .child(metric(
                        "Weak passwords",
                        report.weak.len(),
                        Some((report.checked - report.unscored, "scored", theme.warning)),
                        cx,
                    ))
                    .child(metric(
                        "Reused passwords",
                        report.reused.len(),
                        Some((report.checked, "checked", theme.primary)),
                        cx,
                    ))
                    .child(metric(
                        "Expired entries",
                        report.expired.len(),
                        Some((report.dated, "with expiry", theme.warning)),
                        cx,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("An entry can count in more than one chart."),
            );
        if category == Category::Weak && report.unscored != 0 {
            body = body.child(div().text_sm().text_color(muted).child(format!(
                "{} password(s) exceeded the 100-character scoring limit.",
                report.unscored
            )));
        }
        if count == 0 {
            let status = match category {
                Category::Reused => "No reused passwords found.",
                Category::Weak => "No weak passwords flagged by the estimate.",
                Category::Expired => "No expired entries found.",
                Category::Statistics => "",
            };
            return body.child(div().text_sm().text_color(muted).child(status));
        }
        let view = cx.entity().downgrade();
        body.child(
            uniform_list("health-findings", count, move |range, _, _| {
                let Some(rows) = category.findings(&report) else {
                    return Vec::new();
                };
                range
                    .map(|index| {
                        let row = &rows[index];
                        let id = row.id;
                        let view = view.clone();
                        let title = if row.title.is_empty() { "Untitled" } else { &row.title };
                        let mut group = if row.group_path.is_empty() {
                            "Root".to_string()
                        } else {
                            row.group_path.join(" / ")
                        };
                        if category == Category::Expired
                            && let Some(expiry) = row.expires
                        {
                            group = format!("Expired {} · {group}", format_date(expiry));
                        }
                        h_flex()
                            .h(px(48.))
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().truncate().child(title.to_owned()))
                                    .child(div().text_xs().text_color(muted).truncate().child(group)),
                            )
                            .child(
                                div().debug_selector(move || format!("health-open-{index}")).child(
                                    Button::new(ElementId::NamedInteger("health-open".into(), index as u64))
                                        .ghost()
                                        .label("Open entry")
                                        .on_click(move |_, _, cx| {
                                            let _ = view.update(cx, |view, cx| view.open_entry(id, cx));
                                        }),
                                ),
                            )
                    })
                    .collect()
            })
            .h(px(48. * count.min(6) as f32))
            .w_full(),
        )
    }
}
