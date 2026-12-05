//! A read-only report of weak and reused passwords.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    App, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Task, Window, div, px, relative, uniform_list,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, h_flex, v_flex};
use oxidevault_core::{EntryId, HealthReport};

use crate::session::Session;

fn metric(
    label: &'static str,
    count: usize,
    compared: usize,
    basis: &'static str,
    color: Hsla,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let fraction = if compared == 0 {
        0.
    } else {
        count as f32 / compared as f32
    };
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
                .child(
                    div()
                        .pb_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("of {compared} {basis}")),
                ),
        )
        .child(
            div()
                .h(px(8.))
                .w_full()
                .rounded_full()
                .bg(theme.muted)
                .overflow_hidden()
                .child(div().h_full().w(relative(fraction)).rounded_full().bg(color)),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Reused,
    Weak,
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
        let mut body = v_flex().gap_3().w_full();
        let Some(report) = report else {
            let status = match self.scan {
                Scan::Busy => "The vault is busy. Refresh after it finishes.",
                Scan::Running => "Checking passwords…",
                Scan::Stale => "The vault changed during the scan. Refresh to check again.",
                Scan::Ready(_) => "",
            };
            return body
                .child(controls)
                .child(div().text_sm().text_color(muted).child(status));
        };
        let theme = cx.theme();
        body = body
            .child(
                h_flex()
                    .gap_3()
                    .child(metric(
                        "Weak passwords",
                        report.weak.len(),
                        report.checked - report.unscored,
                        "scored",
                        theme.warning,
                        cx,
                    ))
                    .child(metric(
                        "Reused passwords",
                        report.reused.len(),
                        report.checked,
                        "checked",
                        theme.primary,
                        cx,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("An entry can count in both charts."),
            )
            .child(controls);
        let category = self.category;
        let rows = |report: &HealthReport| match category {
            Category::Reused => report.reused.len(),
            Category::Weak => report.weak.len(),
        };
        let count = rows(&report);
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
            };
            return body.child(div().text_sm().text_color(muted).child(status));
        }
        let view = cx.entity().downgrade();
        body.child(
            uniform_list("health-findings", count, move |range, _, _| {
                range
                    .map(|index| {
                        let row = match category {
                            Category::Reused => &report.reused[index],
                            Category::Weak => &report.weak[index],
                        };
                        let id = row.id;
                        let view = view.clone();
                        let title = if row.title.is_empty() { "Untitled" } else { &row.title };
                        let group = if row.group_path.is_empty() {
                            "Root".to_string()
                        } else {
                            row.group_path.join(" / ")
                        };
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
