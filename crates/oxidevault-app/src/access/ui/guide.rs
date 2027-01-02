//! The first-run setup guide: a stepper with a terminal track and a browser track.
//!
//! A step is **Done** only from recorded state: pairs, projects, bindings, browser
//! registration and the history. The first step that is not done is **Now** and the rest are
//! **To do**. A track the person has not started is never marked from the other track, and
//! the browser track has no project step, so a browser-only setup never shows a project as
//! to do.
//!
//! The guide is not drawn once setup has been completed, even after the last client is
//! revoked. **Show setup guide** brings it back and
//! **Hide setup guide** closes it again.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, Div, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::Button;
use gpui_component::input::Input;
use gpui_component::radio::Radio;
use gpui_component::stepper::{Stepper, StepperItem};
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::Role;

use super::copy::CopyText;
use super::{Panel, Tab, ViewState, group, tagged};
use crate::access::{HistoryOperation, HistoryOutcome};
use crate::theme::hint;

/// What the person connects. The tracks share only the first step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Track {
    Terminal,
    Browser,
}

impl Track {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Browser => "browser",
        }
    }
}

/// Where a step stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StepState {
    Done,
    /// The first step that is not done.
    Now,
    Todo,
}

impl StepState {
    /// The word in the selector and in the tag.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Now => "now",
            Self::Todo => "todo",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Done => "Done",
            Self::Now => "Now",
            Self::Todo => "To do",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    TurnOn,
    PairTerminal,
    AddProject,
    Bind,
    TryRun,
    Register,
    PairBrowser,
    TryFill,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::TurnOn => "Turn on",
            Self::PairTerminal => "Pair a terminal",
            Self::AddProject => "Add a project",
            Self::Bind => "Bind an alias",
            Self::TryRun | Self::TryFill => "Try it",
            Self::Register => "Register the browser",
            Self::PairBrowser => "Pair the browser",
        }
    }
}

/// Whether a step is recorded as done. Each answer reads one recorded fact.
fn recorded(state: &ViewState, kind: Kind) -> bool {
    let paired = |role: Role| state.clients.iter().any(|client| client.role == role);
    let delivered = |operation: HistoryOperation| {
        state
            .history
            .iter()
            .any(|row| row.operation == operation && row.outcome == HistoryOutcome::Delivered)
    };
    match kind {
        Kind::TurnOn => state.enabled,
        Kind::PairTerminal => paired(Role::Terminal),
        Kind::AddProject => !state.projects.is_empty(),
        Kind::Bind => state.projects.iter().any(|row| row.ready > 0),
        Kind::TryRun => delivered(HistoryOperation::Run),
        Kind::Register => state
            .browsers
            .iter()
            .any(|(_, found)| matches!(found, Some(super::BrowserState::Registered))),
        Kind::PairBrowser => paired(Role::Browser),
        Kind::TryFill => delivered(HistoryOperation::Fill),
    }
}

fn kinds(track: Track) -> &'static [Kind] {
    match track {
        Track::Terminal => &[
            Kind::TurnOn,
            Kind::PairTerminal,
            Kind::AddProject,
            Kind::Bind,
            Kind::TryRun,
        ],
        Track::Browser => &[Kind::TurnOn, Kind::Register, Kind::PairBrowser, Kind::TryFill],
    }
}

fn marked(state: &ViewState, track: Track) -> Vec<(Kind, StepState)> {
    let mut now_seen = false;
    kinds(track)
        .iter()
        .map(|kind| {
            let step = if now_seen {
                StepState::Todo
            } else if recorded(state, *kind) {
                StepState::Done
            } else {
                now_seen = true;
                StepState::Now
            };
            (*kind, step)
        })
        .collect()
}

/// Every step of a track with its title and state.
pub(crate) fn steps(state: &ViewState, track: Track) -> Vec<(&'static str, StepState)> {
    marked(state, track)
        .into_iter()
        .map(|(kind, step)| (kind.title(), step))
        .collect()
}

/// Whether every step of a track is recorded as done.
pub(crate) fn complete(state: &ViewState, track: Track) -> bool {
    kinds(track).iter().all(|kind| recorded(state, *kind))
}

/// Whether setup was completed at some point: a track is complete, or a run or a fill was
/// delivered, which needs every step before it. Revoking the last client undoes a step but
/// not this.
pub(crate) fn ever_completed(state: &ViewState) -> bool {
    complete(state, Track::Terminal)
        || complete(state, Track::Browser)
        || recorded(state, Kind::TryRun)
        || recorded(state, Kind::TryFill)
}

/// The track the person has started. A browser pair or registration with no terminal pair and
/// no project means the browser track. Everything else, including nothing at all, is the
/// terminal track.
pub(crate) fn started_track(state: &ViewState) -> Track {
    let browser = recorded(state, Kind::PairBrowser) || recorded(state, Kind::Register);
    let terminal = recorded(state, Kind::PairTerminal) || recorded(state, Kind::AddProject);
    if browser && !terminal {
        Track::Browser
    } else {
        Track::Terminal
    }
}

impl Panel {
    // @see docs/specs/300-local-access/spec.md [FR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    /// Whether the guide is drawn: setup is open and either no track is complete or the
    /// person asked for the guide.
    pub(super) fn guide_visible(&self) -> bool {
        let state = &self.state;
        state.enabled && !state.suspended && (self.guide_shown || !(self.setup_done || ever_completed(state)))
    }

    pub(super) fn guide_track(&self) -> Option<Track> {
        self.guide_visible()
            .then(|| self.track.unwrap_or_else(|| started_track(&self.state)))
    }

    /// The step that is Now in the shown track.
    fn now_step(&self) -> Option<Kind> {
        let track = self.guide_track()?;
        marked(&self.state, track)
            .into_iter()
            .find_map(|(kind, step)| (step == StepState::Now).then_some(kind))
    }

    /// Whether the guide holds the pairing controls. They are drawn once: here while a pair
    /// step is Now, and on the Clients tab otherwise.
    pub(super) fn guide_pairs(&self) -> bool {
        matches!(self.now_step(), Some(Kind::PairTerminal | Kind::PairBrowser))
    }

    fn pick_track(&mut self, track: Track, cx: &mut Context<Self>) {
        self.track = Some(track);
        cx.notify();
    }

    /// Open the same pairing window as Clients, keeping the code and confirmation there.
    pub(super) fn pair_another(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.state.enabled
            || self.state.suspended
            || self.picker.is_some()
            || self.tab == Tab::Clients
            || self.guide_pairs()
            || !recorded(&self.state, Kind::PairTerminal)
        {
            return None;
        }
        Some(
            h_flex().child(tagged(
                "access-pair-another",
                Button::new("access-pair-another")
                    .small()
                    .label("Pair another terminal")
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.select_tab(Tab::Clients, cx);
                        panel.start_pair(Role::Terminal, cx);
                    })),
            )),
        )
    }

    /// Keep the default identity intact and suggest a label unused by this vault.
    fn pair_command(&self) -> CopyText {
        if !recorded(&self.state, Kind::PairTerminal) {
            return CopyText::PairCommand;
        }
        let mut number = 2;
        loop {
            let label = format!("terminal{number}");
            if !self
                .state
                .clients
                .iter()
                .any(|client| client.client_label.as_deref() == Some(label.as_str()))
            {
                return CopyText::PairNumbered(number);
            }
            number += 1;
        }
    }

    /// A desktop started from Finder may have a different search path from the terminal.
    fn cli_discovery(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_1()
            .child(self.guide_command("cli-discovery", "cli-check", CopyText::CheckCli, cx))
            .when(cfg!(target_os = "macos"), |el| {
                el.child(hint(
                    "If missing, run this in the same Terminal window. Adjust the app location if needed.",
                    cx,
                ))
                .child(
                    self.said(
                        "cli-path",
                        r#"export PATH="/Applications/OxideVault.app/Contents/MacOS:$PATH""#,
                    )
                    .text_sm()
                    .font_family("monospace"),
                )
            })
            .when(!cfg!(target_os = "macos"), |el| {
                el.child(hint(
                    "If missing, add the folder containing oxidevault-cli to your shell’s PATH.",
                    cx,
                ))
            })
    }

    pub(super) fn pairing_controls(&self, cx: &Context<Self>) -> Div {
        let pair = self.pair_command();
        let numbered = matches!(pair, CopyText::PairNumbered(_));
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
            .child(self.cli_discovery(cx))
            .when(numbered, |el| {
                el.child(hint(
                    "You can use the same window. Keep the OXIDEVAULT_CLIENT prefix for this pairing’s later commands.",
                    cx,
                ))
            })
            .child(self.guide_command("pair-command-line", "pair", pair, cx))
            .when_some(self.state.pairing_code.as_ref(), |el, code| {
                let line = tagged("pairing-code", format!("Pairing code: {code}"))
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD);
                #[cfg(any(test, debug_assertions))]
                let line = {
                    let visible = self.pairing_visible.clone();
                    line.on_children_prepainted(move |children, window, _| {
                        let view = window.content_mask().bounds;
                        visible.set(matches!(children.as_slice(), [text] if !text.is_empty()
                            && text.left() >= view.left() && text.top() >= view.top()
                            && text.right() <= view.right() && text.bottom() <= view.bottom()));
                    })
                };
                el.child(line).child(hint(
                    "Compare this code with the one the client shows before you allow the pair.",
                    cx,
                ))
            })
    }

    /// A command in a monospace line with its copy action.
    fn guide_command(&self, selector: &'static str, copy_name: &str, copy: CopyText, cx: &Context<Self>) -> Div {
        let text = copy.text().unwrap_or_default();
        h_flex()
            .gap_2()
            .items_center()
            .child(self.said(selector, text).text_sm().font_family("monospace"))
            .children(self.copy_control(copy_name, copy, cx))
    }

    /// What to do for the step that is Now. One short block: the sentence, the command with
    /// its copy action, or the control that does it.
    fn next_step(&self, kind: Kind, cx: &Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let sentence =
            |selector: &'static str, text: &'static str| self.said(selector, text).text_sm().text_color(muted);
        let setup = || {
            v_flex()
                .gap_1()
                .child(sentence(
                    "guide-setup-text",
                    "In the project folder, run this. It pairs this terminal and shows the project here. \
                     Nothing is read from the folder until you choose Add.",
                ))
                .child(self.guide_command(
                    "guide-setup-line",
                    "setup-guide",
                    CopyText::SetupCommand { environment: None },
                    cx,
                ))
        };
        let open = |name: &'static str, label: &'static str, tab: Tab| {
            tagged(
                name,
                Button::new(name)
                    .small()
                    .label(label)
                    .on_click(cx.listener(move |panel, _, _, cx| panel.select_tab(tab, cx))),
            )
        };
        match kind {
            Kind::TurnOn => v_flex(),
            Kind::PairTerminal => v_flex()
                .gap_2()
                .child(sentence(
                    "guide-next",
                    "Check the CLI in Terminal, then click Pair terminal and run `oxidevault-cli pair`.",
                ))
                .child(self.pairing_controls(cx))
                .child(setup()),
            Kind::AddProject => v_flex()
                .gap_2()
                .child(setup())
                .child(sentence("guide-next", "Or use Add project folder on the Projects tab.")),
            Kind::Bind => v_flex()
                .gap_2()
                .child(sentence(
                    "guide-next",
                    "Open a project on the Projects tab and choose Bind for each alias.",
                ))
                .child(open("guide-open-projects", "Open Projects", Tab::Projects)),
            Kind::TryRun => v_flex()
                .gap_1()
                .child(sentence("guide-next", "In the project folder, run:"))
                .child(self.guide_command(
                    "guide-run-line",
                    "guide-run",
                    CopyText::RunCommand { environment: None },
                    cx,
                )),
            Kind::Register => v_flex()
                .gap_2()
                .child(sentence(
                    "guide-next",
                    "Register the native messaging host for your browser on the Browsers tab, then pair the browser.",
                ))
                .child(open("guide-open-browsers", "Open Browsers", Tab::Browser)),
            Kind::PairBrowser => v_flex()
                .gap_2()
                .child(sentence(
                    "guide-next",
                    "Click Pair browser, then use the extension button to start pairing.",
                ))
                .child(self.pairing_controls(cx)),
            Kind::TryFill => v_flex().gap_1().child(sentence(
                "guide-next",
                "Open a page with a login form and choose Fill in the extension. The request appears here.",
            )),
        }
    }

    /// The guide, or `None` while setup is closed.
    pub(super) fn guide(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let track = self.guide_track()?;
        let marks = marked(&self.state, track);
        let now = marks.iter().position(|(_, step)| *step == StepState::Now);
        self.note("guide-track", track.label());
        let radio = |which: Track, label: &'static str| {
            let name = format!("guide-track-{}", which.label());
            tagged(
                name.clone(),
                Radio::new(gpui::SharedString::from(name))
                    .label(label)
                    .checked(track == which)
                    .on_click(cx.listener(move |panel, _, _, cx| panel.pick_track(which, cx))),
            )
        };
        let stepper = Stepper::new("guide-stepper")
            .small()
            .selected_index(now.unwrap_or(marks.len()))
            .items(marks.iter().enumerate().map(|(index, (kind, step))| {
                let number = index + 1;
                let tag = match step {
                    StepState::Done => Tag::success(),
                    StepState::Now => Tag::primary(),
                    StepState::Todo => Tag::secondary(),
                };
                // The last step has no connector to give way, so it keeps the width of its own
                // label and tag. The others share what is left.
                StepperItem::new()
                    .when(index + 1 == marks.len(), gpui::Styled::flex_shrink_0)
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w(gpui::px(64.))
                            .child(self.said(format!("guide-step-{number}-title"), kind.title()).text_sm())
                            .child(self.note_tag(format!("guide-step-{number}-{}", step.word()), step.text(), tag)),
                    )
            }));
        let current = marks
            .iter()
            .find_map(|(kind, step)| (*step == StepState::Now).then_some(*kind));
        let finished = complete(&self.state, track);
        Some(
            tagged(
                "access-guide",
                group("access-guide-box")
                    .title(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Set up local access"),
                            )
                            .when(self.guide_shown, |row| {
                                row.child(tagged(
                                    "access-guide-hide",
                                    Button::new("access-guide-hide")
                                        .small()
                                        .label("Hide setup guide")
                                        .on_click(cx.listener(|panel, _, _, cx| panel.hide_guide(cx))),
                                ))
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_4()
                                    .items_center()
                                    .child(div().text_sm().child("What do you want to connect?"))
                                    .child(radio(Track::Terminal, "A terminal or coding tool"))
                                    .child(radio(Track::Browser, "A browser")),
                            )
                            .child(stepper)
                            .when_some(current, |el, kind| el.child(self.next_step(kind, cx)))
                            .when(finished, |el| {
                                el.child(tagged(
                                    "guide-complete",
                                    hint("This track is complete. Hide the guide when you are done with it.", cx),
                                ))
                            }),
                    ),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ClientRow, ProjectKey, ProjectRow, ProjectState};
    use super::*;

    fn client(role: Role) -> ClientRow {
        ClientRow {
            id: "synthetic".into(),
            role,
            label: "Synthetic".into(),
            created: None,
            client_label: None,
            pause: None,
            pairing_use: None,
            last_request: None,
            record_from: None,
        }
    }

    fn project(ready: usize) -> ProjectRow {
        ProjectRow {
            project: ProjectKey {
                path: "/synthetic/project".into(),
                environment: None,
            },
            state: ProjectState::Ready,
            ready,
            total: 2,
        }
    }

    fn words(state: &ViewState, track: Track) -> Vec<&'static str> {
        steps(state, track).into_iter().map(|(_, step)| step.word()).collect()
    }

    #[test]
    fn a_bound_project_without_a_pair_never_shows_pairing_as_to_do() {
        let state = ViewState {
            enabled: true,
            projects: vec![project(1)],
            ..Default::default()
        };
        // Pairing is the next thing to do. It is not queued behind steps that are done.
        assert_eq!(words(&state, Track::Terminal), ["done", "now", "todo", "todo", "todo"]);
    }

    #[test]
    fn a_browser_only_setup_never_shows_a_project_step() {
        let state = ViewState {
            enabled: true,
            clients: vec![client(Role::Browser)],
            ..Default::default()
        };
        assert_eq!(started_track(&state), Track::Browser);
        let titles: Vec<_> = steps(&state, Track::Browser)
            .into_iter()
            .map(|(title, _)| title)
            .collect();
        assert!(titles.iter().all(|title| !title.contains("project")), "{titles:?}");
        assert_eq!(words(&state, Track::Browser), ["done", "now", "todo", "todo"]);
    }

    #[test]
    fn a_track_is_complete_only_when_every_step_is_recorded() {
        let state = ViewState {
            enabled: true,
            clients: vec![client(Role::Terminal)],
            projects: vec![project(1)],
            ..Default::default()
        };
        assert!(!complete(&state, Track::Terminal));
        assert_eq!(words(&state, Track::Terminal), ["done", "done", "done", "done", "now"]);
        assert_eq!(started_track(&state), Track::Terminal);
    }
}
