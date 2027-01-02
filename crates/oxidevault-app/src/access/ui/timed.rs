//! The **Allow for…** choices of a run card.
//!
//! A timed approval takes two deliberate actions: open **Allow for…**, then choose a time. No
//! time is chosen in advance and the last one is never remembered, so the state here belongs
//! to one card and is dropped when another card shows. The desktop checks the lifetime again
//! and refuses one outside 5 minutes to 12 hours, so the checks here only say why in advance.
//!
//! The card names the keys that would stay available after the vault locks, and says that
//! the approval ends at lock when the chosen time is longer than the idle lock.
// @see docs/specs/320-approvals/spec.md [FR-3] [FR-4]
// @see docs/specs/320-approvals/design.md [DES-GRANT]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window,
    canvas, div, point, px,
};
use gpui_component::alert::Alert;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::history::{GRANT_LIFETIMES, MAX_GRANT_LIFETIME, MIN_GRANT_LIFETIME, grant_use_limit};

use super::grants::clock_time;
use super::{Action, Panel, choice, tagged};
use crate::access::{ApprovalId, RunSummary, ends_at_idle_lock};

/// The four listed times, with the name each has in a selector and on screen.
const PRESETS: [(&str, &str); 4] = [
    ("15m", "15 minutes"),
    ("30m", "30 minutes"),
    ("1h", "1 hour"),
    ("4h", "4 hours"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Lifetime {
    /// An index into [`GRANT_LIFETIMES`].
    Preset(usize),
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Unit {
    Minutes,
    Hours,
}

impl Unit {
    fn seconds(self) -> u64 {
        match self {
            Self::Minutes => 60,
            Self::Hours => 3_600,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Minutes => "minutes",
            Self::Hours => "hours",
        }
    }
}

/// What the person has chosen so far for the visible run card.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Timed {
    pub id: ApprovalId,
    pub lifetime: Option<Lifetime>,
    /// The unit of a custom time. Not chosen in advance either.
    pub unit: Option<Unit>,
    /// **Keep working after the vault locks.** Unticked until the person ticks it.
    pub keep: bool,
}

impl Timed {
    pub(super) fn new(id: ApprovalId) -> Self {
        Self {
            id,
            lifetime: None,
            unit: None,
            keep: false,
        }
    }
}

/// `15 minutes`, `1 hour`, `90 minutes`, `4 hours`. Other lengths are shown in seconds.
pub(crate) fn lifetime_text(seconds: u32) -> String {
    let plural = |count: u32, noun: &str| {
        if count == 1 {
            format!("1 {noun}")
        } else {
            format!("{count} {noun}s")
        }
    };
    if seconds.is_multiple_of(3_600) {
        plural(seconds / 3_600, "hour")
    } else if seconds.is_multiple_of(60) {
        plural(seconds / 60, "minute")
    } else {
        plural(seconds, "second")
    }
}

/// A custom time from a number and a unit, or the reason it cannot be used. The range is the
/// desktop's own: 5 minutes to 12 hours.
pub(super) fn parse_custom(amount: &str, unit: Option<Unit>) -> Result<u32, String> {
    let amount = amount.trim();
    if amount.is_empty() {
        return Err("Enter a whole number, then choose minutes or hours.".to_owned());
    }
    if amount.len() > 7 || !amount.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Use digits only, for example 90.".to_owned());
    }
    let Some(unit) = unit else {
        return Err("Choose minutes or hours.".to_owned());
    };
    let seconds = amount.parse::<u64>().unwrap_or(u64::MAX).saturating_mul(unit.seconds());
    let range = format!(
        "Choose a time from {} to {}.",
        lifetime_text(MIN_GRANT_LIFETIME),
        lifetime_text(MAX_GRANT_LIFETIME)
    );
    match u32::try_from(seconds) {
        Ok(seconds) if seconds < MIN_GRANT_LIFETIME => Err(format!("That is shorter than the minimum. {range}")),
        Ok(seconds) if seconds > MAX_GRANT_LIFETIME => Err(format!("That is longer than the maximum. {range}")),
        Ok(seconds) => Ok(seconds),
        Err(_) => Err(format!("That is longer than the maximum. {range}")),
    }
}

impl Panel {
    /// The time chosen for the open card: `Ok` once it can be sent, `Err` with the reason
    /// while it cannot, `None` while nothing is chosen.
    pub(super) fn chosen_lifetime(&self, cx: &App) -> Option<Result<u32, String>> {
        let timed = self.timed.as_ref()?;
        Some(match timed.lifetime? {
            Lifetime::Preset(index) => Ok(GRANT_LIFETIMES[index]),
            Lifetime::Custom => parse_custom(self.custom_amount.read(cx).value().as_ref(), timed.unit),
        })
    }

    /// **Allow for…** on the card for `id`: open the choices, or close them.
    pub(super) fn toggle_timed(&mut self, id: ApprovalId, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.allow_guarded {
            return;
        }
        if self.timed.as_ref().is_some_and(|timed| timed.id == id) {
            self.timed = None;
        } else {
            self.timed = Some(Timed::new(id));
            self.custom_amount
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.reveal.set(true);
        }
        cx.notify();
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// The confirming action. The same guard as **Allow once** holds here, and the desktop
    /// holds it again where the action is handled.
    fn confirm_timed(&mut self, cx: &mut Context<Self>) {
        if self.state.allow_guarded {
            return;
        }
        let (Some(timed), Some(Ok(lifetime_secs))) = (self.timed.as_ref(), self.chosen_lifetime(cx)) else {
            return;
        };
        cx.emit(Action::AllowFor {
            id: timed.id,
            lifetime_secs,
            keep: timed.keep,
        });
    }

    /// The choices under the buttons of a run card, once **Allow for…** is open.
    pub(super) fn timed_panel(&self, run: &RunSummary, cx: &Context<Self>) -> Option<Div> {
        let timed = self.timed.as_ref()?;
        let muted = cx.theme().muted_foreground;
        let guarded = self.state.allow_guarded;
        let chosen = self.chosen_lifetime(cx);
        let custom = timed.lifetime == Some(Lifetime::Custom);
        let confirm_disabled = !matches!(chosen, Some(Ok(_))) || guarded;
        let confirm_label = match chosen.as_ref().and_then(|chosen| chosen.as_ref().ok()) {
            Some(seconds) => format!("Allow for {}", lifetime_text(*seconds)),
            None => "Allow for…".to_owned(),
        };
        // The confirming action sits in the row of the choices, so choosing and confirming
        // are one place to look at and the pointer does not travel past the card's other
        // controls. It is never focused by default: **Deny** holds the focus.
        // @see docs/specs/320-approvals/spec.md [FR-3]
        // @see docs/specs/320-approvals/design.md [DES-GRANT]
        let options = h_flex()
            .relative()
            .gap_2()
            .items_center()
            .flex_wrap()
            .debug_selector(|| "access-lifetime-row".into())
            .on_key_down(cx.listener(Self::page_decision))
            .children(PRESETS.iter().enumerate().map(|(index, (key, label))| {
                choice(
                    format!("access-lifetime-{key}"),
                    format!("access-lifetime-selected-{key}"),
                    Button::new(("access-lifetime", index))
                        .small()
                        .label(*label)
                        .on_click(cx.listener(move |panel, event: &ClickEvent, _, cx| {
                            panel.pick_lifetime(Lifetime::Preset(index), event, cx);
                        })),
                    timed.lifetime == Some(Lifetime::Preset(index)),
                )
            }))
            .child(choice(
                "access-lifetime-custom",
                "access-lifetime-selected-custom",
                Button::new("access-lifetime-custom")
                    .small()
                    .label("Custom…")
                    .on_click(cx.listener(|panel, event: &ClickEvent, _, cx| {
                        panel.pick_lifetime(Lifetime::Custom, event, cx);
                    })),
                custom,
            ))
            .child(tagged(
                "access-allow-for-confirm",
                Button::new("access-allow-for-confirm")
                    .primary()
                    .small()
                    .label(confirm_label)
                    .disabled(confirm_disabled)
                    .on_click(cx.listener(|panel, event: &ClickEvent, _, cx| {
                        if panel.approval_click(event) {
                            panel.confirm_timed(cx);
                        }
                    })),
            ))
            .when(guarded, |el| el.child(tagged("access-allow-for-guarded", div())))
            .child(self.reveal_marker());
        let custom_row = custom.then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(tagged("access-custom-amount", Input::new(&self.custom_amount).small()).w_24())
                .children([Unit::Minutes, Unit::Hours].into_iter().map(|unit| {
                    choice(
                        format!("access-custom-unit-{}", unit.key()),
                        format!("access-custom-unit-selected-{}", unit.key()),
                        Button::new(("access-custom-unit", usize::from(unit == Unit::Hours)))
                            .small()
                            .label(unit.key())
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                if let Some(timed) = &mut panel.timed {
                                    timed.unit = Some(unit);
                                }
                                cx.notify();
                            })),
                        timed.unit == Some(unit),
                    )
                }))
        });
        let invalid = custom.then(|| chosen.clone()).flatten().and_then(Result::err);
        // The keys that would stay available, by name. A key set to literal text is not a value.
        let names = run.values.iter().map(|value| value.key.as_str()).collect::<Vec<_>>();
        let held = if names.is_empty() {
            "No key receives a vault value, so nothing is held.".to_owned()
        } else {
            format!("These keys stay available: {}.", names.join(", "))
        };
        let keep = timed.keep;
        let idle = self.state.idle_minutes;
        let seconds = chosen.as_ref().and_then(|chosen| chosen.as_ref().ok()).copied();
        let ends_at_lock = seconds.filter(|seconds| !keep && ends_at_idle_lock(*seconds, idle));
        // What was chosen, so the person confirms a time and not a button label alone.
        let summary = seconds.and_then(|seconds| {
            let now = jiff::Timestamp::now().as_second();
            let end = u64::try_from(now)
                .unwrap_or_default()
                .saturating_add(u64::from(seconds));
            let uses = grant_use_limit(seconds)?;
            Some(format!("until {}, up to {uses} uses", clock_time(end)))
        });
        let confirm_reason = match &chosen {
            None => "Choose how long first.".to_owned(),
            Some(Err(reason)) => reason.clone(),
            Some(Ok(_)) if guarded => "Available in a moment, so a stray click cannot approve this request.".to_owned(),
            Some(Ok(_)) => String::new(),
        };
        Some(
            tagged(
                "access-allow-for-panel",
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .justify_between()
                            .items_center()
                            .child(
                                self.said("access-allow-for-title", "Allow this command for how long?")
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                tagged(
                                    "access-keep",
                                    Checkbox::new("access-keep")
                                        .checked(keep)
                                        .label("Keep working after the vault locks")
                                        .on_click(cx.listener(|panel, checked: &bool, _, cx| {
                                            if let Some(timed) = &mut panel.timed {
                                                timed.keep = *checked;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .when(keep, |el| el.child(tagged("access-keep-selected", div()))),
                            ),
                    )
                    .child(
                        self.said(
                            "access-allow-for-hint",
                            "Nothing is chosen for you. The approval covers only this program, these arguments, \
                             this project and these keys. Each use is recorded.",
                        )
                        .text_xs()
                        .text_color(muted),
                    )
                    .child(options)
                    .children(self.gate_text("access-allow-for-confirm", confirm_disabled, confirm_reason, cx))
                    .children(custom_row)
                    .children(summary.map(|text| {
                        self.said("access-allow-for-chosen", text)
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    }))
                    .children(invalid.map(|reason| {
                        self.said("access-custom-reason", reason)
                            .text_xs()
                            .text_color(cx.theme().danger)
                    }))
                    .child(self.said("access-keep-keys", held).text_xs().text_color(muted))
                    .when(keep, |el| {
                        self.note(
                            "approval-keep-disclosure",
                            "For the whole time those values stay in this app's memory while nobody is watching, \
                             and the tool can run this approved command again. It cannot change the command, \
                             the arguments, the project or the keys, and it cannot reach any other entry.",
                        );
                        el.child(tagged(
                            "approval-keep-disclosure",
                            Alert::info(
                                "approval-keep-disclosure-alert",
                                "For the whole time those values stay in this app's memory while nobody is \
                                 watching, and the tool can run this approved command again. It cannot change the \
                                 command, the arguments, the project or the keys, and it cannot reach any other \
                                 entry.",
                            )
                            .small(),
                        ))
                    })
                    .when_some(ends_at_lock, |el, seconds| {
                        let text = format!(
                            "This approval ends when the vault locks, after {idle} minutes without input, \
                             before its {} are over. Tick the box to keep it working after the lock.",
                            lifetime_text(seconds)
                        );
                        self.note("approval-ends-at-lock", text.clone());
                        self.note("approval-idle-lock", format!("{idle} minutes"));
                        el.child(tagged(
                            "approval-ends-at-lock",
                            Alert::warning("approval-ends-at-lock-alert", text).small(),
                        ))
                        .child(tagged("approval-idle-lock", div()))
                    }),
            )
            .p_2()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border),
        )
    }

    /// An invisible element over the confirming action. While a reveal is due, it scrolls the
    /// screen just far enough that the action ends inside the visible area, then asks for one
    /// more frame at the new place. The window of the real desktop is 752 points high, and the
    /// card above the choices already fills most of it.
    fn reveal_marker(&self) -> impl IntoElement {
        let (scroll, due) = (self.scroll.clone(), self.reveal.clone());
        canvas(
            move |bounds, window, _| {
                if !due.get() {
                    return;
                }
                let view = scroll.bounds();
                let over = bounds.bottom() - (view.bottom() - px(12.));
                if over > px(0.) && view.size.height > px(0.) {
                    let offset = scroll.offset();
                    scroll.set_offset(point(offset.x, offset.y - over));
                    window.refresh();
                } else {
                    due.set(false);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn pick_lifetime(&mut self, lifetime: Lifetime, event: &ClickEvent, cx: &mut Context<Self>) {
        if !self.approval_click(event) {
            return;
        }
        if let Some(timed) = &mut self.timed {
            timed.lifetime = Some(lifetime);
        }
        self.reveal.set(true);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_time_needs_a_number_a_unit_and_the_desktops_range() {
        assert_eq!(parse_custom("90", Some(Unit::Minutes)), Ok(5_400));
        assert_eq!(parse_custom(" 2 ", Some(Unit::Hours)), Ok(7_200));
        assert_eq!(parse_custom("5", Some(Unit::Minutes)), Ok(300));
        assert_eq!(parse_custom("12", Some(Unit::Hours)), Ok(43_200));
        assert_eq!(parse_custom("720", Some(Unit::Minutes)), Ok(43_200));
        for (amount, unit, word) in [
            ("4", Unit::Minutes, "shorter"),
            ("0", Unit::Hours, "shorter"),
            ("13", Unit::Hours, "longer"),
            ("721", Unit::Minutes, "longer"),
            ("99999", Unit::Hours, "longer"),
        ] {
            let reason = parse_custom(amount, Some(unit)).expect_err("outside the range");
            assert!(
                reason.contains(word) && reason.contains("5 minutes to 12 hours"),
                "{reason}"
            );
        }
        assert!(parse_custom("", Some(Unit::Hours)).is_err());
        assert!(parse_custom("1.5", Some(Unit::Hours)).is_err());
        assert!(parse_custom("-1", Some(Unit::Hours)).is_err());
        assert!(parse_custom("123456789", Some(Unit::Hours)).is_err());
        assert_eq!(parse_custom("30", None), Err("Choose minutes or hours.".to_owned()));
        assert_eq!(lifetime_text(900), "15 minutes");
        assert_eq!(lifetime_text(3_600), "1 hour");
        assert_eq!(lifetime_text(14_400), "4 hours");
        assert_eq!(lifetime_text(60), "1 minute");
    }

    #[test]
    fn the_listed_times_are_the_desktops_five_lifetimes_less_custom() {
        let seconds: Vec<_> = (0..PRESETS.len()).map(|index| GRANT_LIFETIMES[index]).collect();
        assert_eq!(seconds, [900, 1_800, 3_600, 14_400]);
        let labels: Vec<_> = seconds.iter().map(|seconds| lifetime_text(*seconds)).collect();
        assert_eq!(labels, PRESETS.map(|(_, label)| label));
    }
}
