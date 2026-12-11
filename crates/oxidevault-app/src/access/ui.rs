//! Attended controls for the unlocked desktop. Only metadata reaches this view: names of
//! projects, aliases, entries and fields. It never receives a field value.
//!
//! The screen has six areas. Status and pending requests stay above the tabs, so a request
//! can be answered from any tab. Projects, Clients, Browser and Activity are tabs.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-8] [FR-11] [DES-FLOW]

mod areas;
mod copy;
mod projects;

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::Role;
use oxidevault_core::EntryId;

use super::registration::{Browser, State as BrowserState};
use super::{
    AliasState, ApprovalId, BindingProject, BindingPurpose, ClientRow, HistoryOperation, HistoryRow, ProjectAliases,
    ProjectKey, ProjectRequest, ProjectRow, ProjectState, PromptSummary,
};
use crate::icons::{Ph, icon};
use crate::theme::{card, scrim};

/// Entry titles listed at once in the binding picker.
pub(crate) const MATCH_LIMIT: usize = 8;
/// History rows drawn at once.
const HISTORY_LIMIT: usize = 200;
/// How long **Allow once** ignores input after an approval card appears, so a click or key
/// press aimed at something else cannot approve a request that has just arrived.
pub(crate) const ALLOW_GUARD: Duration = Duration::from_millis(500);

pub(crate) enum Action {
    Back,
    /// The view changed what it shows. The desktop recomputes the rows and changes nothing.
    Refresh,
    Enable,
    Disable,
    Resume,
    Pair(Role, String),
    Decide {
        id: ApprovalId,
        allow: bool,
        login: Option<EntryId>,
    },
    ConfirmProject(u64),
    DeclineProject(u64),
    AddProject {
        folder: PathBuf,
        environment: Option<String>,
    },
    RemoveProject(ProjectKey),
    Bind {
        project: BindingProject,
        alias: String,
        entry: EntryId,
        field: String,
        purpose: BindingPurpose,
    },
    Unbind {
        binding: String,
        alias: String,
    },
    Revoke {
        id: String,
        label: String,
    },
    ConfigureBrowser(Browser, bool),
}

/// What the view asks the desktop to look up for its next state.
#[derive(Default)]
pub(crate) struct Query {
    /// The project whose alias list is open.
    pub opened: Option<ProjectKey>,
    /// Search text of the open binding picker.
    pub search: Option<String>,
    /// The entry chosen in the picker, whose eligible fields are needed.
    pub entry: Option<EntryId>,
}

#[derive(Default)]
pub(crate) struct ViewState {
    pub enabled: bool,
    pub suspended: bool,
    pub pending: Option<PromptSummary>,
    /// Time left to answer `pending`.
    pub remaining: Option<Duration>,
    /// The card for `pending` appeared less than [`ALLOW_GUARD`] ago, so **Allow once**
    /// does not answer yet.
    pub allow_guarded: bool,
    pub project_requests: Vec<ProjectRequest>,
    /// Requests whose card appeared less than [`ALLOW_GUARD`] ago, so **Add** does not
    /// answer yet. **Not now** always answers.
    pub add_guarded: Vec<u64>,
    pub pairing_code: Option<String>,
    pub projects: Vec<ProjectRow>,
    /// Aliases of [`Query::opened`].
    pub opened: Option<ProjectAliases>,
    /// Titles of the entries the open project's aliases are bound to, where the entry is active.
    pub titles: Vec<(EntryId, String)>,
    /// Entry titles matching [`Query::search`], at most [`MATCH_LIMIT`].
    pub matches: Vec<(EntryId, String)>,
    /// Matching entries beyond `matches`.
    pub more_matches: usize,
    /// Eligible field names of [`Query::entry`], or why they cannot be listed.
    pub fields: Option<Result<Vec<String>, String>>,
    pub clients: Vec<ClientRow>,
    /// `None` when a browser's folder could not be read.
    pub browsers: Vec<(Browser, Option<BrowserState>)>,
    pub history: Vec<HistoryRow>,
}

/// The result of the last action, shown under the status line.
pub(crate) struct Notice {
    pub text: String,
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tab {
    Projects,
    Clients,
    Browser,
    Activity,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Projects, Self::Clients, Self::Browser, Self::Activity];

    fn label(self) -> &'static str {
        match self {
            Self::Projects => "Projects",
            Self::Clients => "Clients",
            Self::Browser => "Browser",
            Self::Activity => "Activity",
        }
    }
}

/// A revoke, unbind or removal that waits for the user's confirmation.
struct Removal {
    action: Action,
    title: &'static str,
    /// Names the target: the client, the alias and its project, or the project.
    body: String,
    confirm: &'static str,
}

/// The binding picker for one alias of the open project.
struct Picker {
    project: BindingProject,
    alias: String,
    entry: Option<(EntryId, String)>,
    field: Option<String>,
    workflow: bool,
}

pub(crate) struct Panel {
    pub focus: FocusHandle,
    state: ViewState,
    notice: Option<Notice>,
    tab: Tab,
    opened: Option<ProjectKey>,
    picker: Option<Picker>,
    removal: Option<Removal>,
    /// Names of the copy controls in the frame being drawn, so they can be enumerated.
    copy_controls: RefCell<Vec<String>>,
    filter: Option<HistoryOperation>,
    login: Option<(ApprovalId, EntryId)>,
    environment: Entity<InputState>,
    search: Entity<InputState>,
    pair_label: Entity<InputState>,
    owner: Entity<InputState>,
    repo: Entity<InputState>,
    workflow: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Action> for Panel {}

/// A stable name for test selectors: lower case, with every other character as a hyphen.
pub(crate) fn slug(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// Wrap a control so tests and the walkthrough can find it by name.
fn tagged(selector: impl Into<String>, child: impl IntoElement) -> Div {
    let selector = selector.into();
    div().debug_selector(move || selector).child(child)
}

/// Visible text for each alias state. Every state reads differently.
pub(crate) fn alias_state_text(state: AliasState) -> &'static str {
    match state {
        AliasState::Unbound => "Not bound",
        AliasState::Ready => "Ready",
        AliasState::EntryMissing => "Entry deleted",
        AliasState::EntryRecycled => "Entry in recycle bin",
        AliasState::EntryExpired => "Entry expired",
        AliasState::FieldMissing => "Field missing",
        AliasState::NotInTemplate => "Not in template",
    }
}

/// Visible text for each project state. Every state reads differently.
pub(crate) fn project_state_text(state: ProjectState) -> &'static str {
    match state {
        ProjectState::Ready => "Template read",
        ProjectState::FolderMissing => "Folder moved or missing",
        ProjectState::TemplateMissing => "Template file missing",
        ProjectState::TemplateInvalid => "Template file cannot be used",
    }
}

/// `2026-12-11T09:30:00.123Z` as `2026-12-11 09:30:00 UTC`. Other text is shown as stored.
fn short_time(stamp: &str) -> String {
    match (stamp.get(..10), stamp.get(11..19)) {
        (Some(day), Some(time)) if stamp.as_bytes().get(10) == Some(&b'T') => format!("{day} {time} UTC"),
        _ => stamp.to_owned(),
    }
}

fn environment_label(environment: Option<&str>) -> &str {
    match environment {
        Some("default") => "named default",
        Some(name) => name,
        None => "default",
    }
}

fn environment_scope(environment: Option<&str>) -> String {
    let filename = oxidevault_access::template::file_name(environment).unwrap_or_default();
    format!("{} ({filename})", environment_label(environment))
}

/// Escape formatting controls and literal backslashes at the final display boundary.
pub(crate) fn display_text(text: &str) -> String {
    text.escape_debug().to_string()
}

/// A project as notices and confirmations name it: its folder and its environment.
pub(crate) fn project_label(key: &ProjectKey) -> String {
    format!(
        "{} (environment {})",
        key.path.display(),
        environment_label(key.environment.as_deref())
    )
}

/// `1 binding`, `2 bindings`.
pub(crate) fn binding_count(count: usize) -> String {
    if count == 1 {
        "1 binding".to_owned()
    } else {
        format!("{count} bindings")
    }
}

/// One option of a set. The selected option carries a check mark in addition to its shade,
/// so the choice does not depend on telling two shades apart. `mark` names the check for
/// tests and exists only while the option is selected.
fn choice(selector: impl Into<String>, mark: impl Into<String>, button: Button, selected: bool) -> Div {
    let button = if selected { button.icon(icon(Ph::Check)) } else { button };
    tagged(selector, button.selected(selected)).when(selected, |el| el.child(tagged(mark, div())))
}

impl Panel {
    pub(crate) fn new(state: ViewState, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let search = input("Search entry titles");
        let environment = input("Environment (optional, for example staging)");
        let pair_label = input("Client label (optional)");
        let owner = input("Repository owner");
        let repo = input("Repository name");
        let workflow = input("Workflow file name");
        let subscription = cx.subscribe(&search, |panel: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && panel.picker.is_some() {
                cx.emit(Action::Refresh);
            }
        });
        Self {
            focus: cx.focus_handle(),
            state,
            notice: None,
            tab: Tab::Projects,
            opened: None,
            picker: None,
            removal: None,
            copy_controls: RefCell::default(),
            filter: None,
            login: None,
            environment,
            search,
            pair_label,
            owner,
            repo,
            workflow,
            _subscriptions: vec![subscription],
        }
    }

    /// What the desktop must look up for the next [`ViewState`].
    pub(crate) fn query(&self, cx: &gpui::App) -> Query {
        Query {
            opened: self.opened.clone(),
            search: self
                .picker
                .as_ref()
                .filter(|picker| picker.entry.is_none())
                .map(|_| self.search.read(cx).value().to_string()),
            entry: self
                .picker
                .as_ref()
                .and_then(|picker| picker.entry.as_ref())
                .map(|(id, _)| *id),
        }
    }

    pub(crate) fn set_state(&mut self, state: ViewState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    /// The one place where the result of an action becomes visible.
    pub(crate) fn set_notice(&mut self, notice: Option<Notice>, cx: &mut Context<Self>) {
        self.notice = notice;
        cx.notify();
    }

    pub(crate) fn pairing_code(&self) -> Option<&str> {
        self.state.pairing_code.as_deref()
    }

    /// The notice on screen and whether it reports a failure.
    pub(crate) fn notice(&self) -> Option<(&str, bool)> {
        self.notice.as_ref().map(|notice| (notice.text.as_str(), notice.failed))
    }

    /// Every copy control drawn in the last frame, by selector.
    pub(crate) fn copy_controls(&self) -> Vec<String> {
        self.copy_controls.borrow().clone()
    }

    /// Title, body and confirm label of the open confirmation.
    pub(crate) fn confirmation(&self) -> Option<(&str, &str, &str)> {
        self.removal
            .as_ref()
            .map(|removal| (removal.title, removal.body.as_str(), removal.confirm))
    }

    /// Follow the broker's focus hint: show this project's alias list. An open picker is
    /// left alone, so a terminal cannot interrupt a binding the user is choosing.
    pub(crate) fn show_project(&mut self, key: ProjectKey, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return;
        }
        self.tab = Tab::Projects;
        self.opened = Some(key);
        cx.notify();
    }

    /// The binding was stored. Return to the alias list.
    pub(crate) fn binding_saved(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        cx.notify();
    }

    /// The open project was removed. Return to the project list.
    pub(crate) fn project_removed(&mut self, key: &ProjectKey, cx: &mut Context<Self>) {
        if self.opened.as_ref() == Some(key) {
            self.opened = None;
            self.picker = None;
        }
        cx.notify();
    }

    fn fail(&mut self, text: &str, cx: &mut Context<Self>) {
        self.set_notice(
            Some(Notice {
                text: text.to_owned(),
                failed: true,
            }),
            cx,
        );
    }

    /// Every revoke, unbind and removal leaves the view through here. Nothing is emitted
    /// until the user confirms, and the confirmation names what would be removed.
    fn request_removal(&mut self, action: Action, cx: &mut Context<Self>) {
        let state = &self.state;
        let (title, body, confirm) = match &action {
            Action::Revoke { id, label } => {
                let role = state
                    .clients
                    .iter()
                    .find(|client| client.id == *id)
                    .map_or("paired", |client| areas::role_label(client.role));
                (
                    "Revoke this client?",
                    format!(
                        "\u{201c}{label}\u{201d} ({role} client) will no longer be able to send requests to this \
                         desktop. Pair it again to restore access."
                    ),
                    "Revoke client",
                )
            }
            Action::Unbind { binding, alias } => {
                let project = self
                    .opened
                    .as_ref()
                    .map_or_else(|| "this project".to_owned(), project_label);
                let bound = state
                    .opened
                    .iter()
                    .flat_map(|aliases| &aliases.rows)
                    .filter_map(|row| row.bound.as_ref())
                    .find(|bound| bound.binding == *binding)
                    .map(|bound| format!(" to the field {}", bound.field))
                    .unwrap_or_default();
                (
                    "Remove this binding?",
                    format!(
                        "Alias {alias} of {project} will no longer be bound{bound}. \
                         The vault entry and the template file are not changed."
                    ),
                    "Unbind",
                )
            }
            Action::RemoveProject(key) => {
                let bindings = state
                    .opened
                    .as_ref()
                    .filter(|_| self.opened.as_ref() == Some(key))
                    .map(|aliases| aliases.rows.iter().filter(|row| row.bound.is_some()).count());
                let with = bindings.map_or_else(|| "its bindings".to_owned(), binding_count);
                (
                    "Remove this project?",
                    format!(
                        "{} will be removed from this list with {with}. \
                         The folder and its files are not changed.",
                        project_label(key)
                    ),
                    "Remove project",
                )
            }
            // Nothing else removes anything, so nothing else waits for a confirmation.
            _ => {
                cx.emit(action);
                return;
            }
        };
        self.removal = Some(Removal {
            action,
            title,
            body,
            confirm,
        });
        cx.notify();
    }

    fn cancel_removal(&mut self, cx: &mut Context<Self>) {
        self.removal = None;
        cx.notify();
    }

    fn confirm_removal(&mut self, cx: &mut Context<Self>) {
        if let Some(removal) = self.removal.take() {
            cx.emit(removal.action);
        }
        cx.notify();
    }

    /// The confirmation over the screen, in the form of the vault's own delete dialogs:
    /// a title, what will happen, Cancel and a red action. Everything behind it is inert.
    fn removal_dialog(&self, removal: &Removal, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let dialog = tagged(
            "access-confirm",
            v_flex()
                .gap_3()
                .child(
                    tagged("access-confirm-title", removal.title)
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD),
                )
                .child(
                    tagged("access-confirm-body", removal.body.clone())
                        .text_sm()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(tagged(
                            "access-confirm-cancel",
                            Button::new("access-confirm-cancel")
                                .icon(icon(Ph::X))
                                .label("Cancel")
                                .on_click(cx.listener(|panel, _, _, cx| panel.cancel_removal(cx))),
                        ))
                        .child(tagged(
                            "access-confirm-ok",
                            Button::new("access-confirm-ok")
                                .danger()
                                .icon(icon(Ph::Trash))
                                .label(removal.confirm)
                                .on_click(cx.listener(|panel, _, _, cx| panel.confirm_removal(cx))),
                        )),
                ),
        )
        .w(px(440.))
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .shadow_lg();
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(scrim(cx))
            .flex()
            .items_center()
            .justify_center()
            .child(dialog)
    }

    fn start_pair(&mut self, role: Role, cx: &mut Context<Self>) {
        let label = self.pair_label.read(cx).value().to_string();
        if label.chars().count() > 64 || label.chars().any(char::is_control) {
            self.fail("Use at most 64 printable characters for the client label.", cx);
            return;
        }
        cx.emit(Action::Pair(role, label));
    }

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    /// Escape answers the most pressing thing first: close a confirmation without acting,
    /// then deny a request, then leave the picker, then the alias list, then the screen.
    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.removal.is_some() {
            self.cancel_removal(cx);
        } else if let Some(pending) = &self.state.pending {
            cx.emit(Action::Decide {
                id: pending.id,
                allow: false,
                login: None,
            });
        } else if self.picker.take().is_some() {
            cx.notify();
        } else if self.tab == Tab::Projects && self.opened.take().is_some() {
            cx.emit(Action::Refresh);
            cx.notify();
        } else {
            cx.emit(Action::Back);
        }
    }

    fn status(&self, cx: &Context<Self>) -> Div {
        let state = &self.state;
        let (name, text) = if !state.enabled {
            ("off", "Off for this vault")
        } else if state.suspended {
            ("suspended", "Suspended for this vault")
        } else {
            ("enabled", "Enabled for this vault")
        };
        let turn_off = || {
            tagged(
                "access-disable",
                Button::new("access-disable")
                    .small()
                    .label("Turn off")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Disable))),
            )
        };
        h_flex()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                tagged(format!("access-status-{name}"), text)
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(!state.enabled, |row| {
                        row.child(tagged(
                            "access-enable",
                            Button::new("access-enable")
                                .primary()
                                .small()
                                .label("Enable local access")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Enable))),
                        ))
                    })
                    .when(state.enabled && state.suspended, |row| {
                        row.child(tagged(
                            "access-resume",
                            Button::new("access-resume")
                                .primary()
                                .small()
                                .label("Resume local access")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Resume))),
                        ))
                    })
                    .when(state.enabled, |row| row.child(turn_off())),
            )
    }

    /// One approval card. A run leads with the program and its arguments, then the project
    /// and environment, then each released value by entry title and field name.
    fn pending(&self, request: &PromptSummary, cx: &Context<Self>) -> Div {
        let id = request.id;
        let muted = cx.theme().muted_foreground;
        let selected = self
            .login
            .filter(|(request_id, _)| *request_id == id)
            .map(|(_, entry)| entry);
        let chosen = request.choices.is_empty()
            || selected.is_some_and(|entry| request.choices.iter().any(|(choice, _)| *choice == entry));
        let guarded = self.state.allow_guarded;
        let line = |selector: &'static str, text: String| tagged(selector, text).text_sm();
        let mut body = v_flex().gap_1().child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(request.heading.clone()),
        );
        if let Some(run) = &request.run {
            let arguments = if run.arguments.is_empty() {
                "none".to_owned()
            } else {
                run.arguments
                    .iter()
                    .map(|argument| format!("{argument:?}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let project = request
                .project
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            body = body
                .child(line(
                    "approval-program",
                    format!("Program: {}", display_text(&run.program)),
                ))
                .child(line("approval-arguments", format!("Arguments: {arguments}")))
                .child(line("approval-project", format!("Project: {}", display_text(&project))))
                .child(line(
                    "approval-environment",
                    format!("Environment: {}", environment_scope(request.environment.as_deref())),
                ))
                .children(run.values.iter().enumerate().map(|(index, value)| {
                    tagged(
                        format!("approval-value-{index}"),
                        format!(
                            "{} receives {} of \u{201c}{}\u{201d} (alias {})",
                            value.key,
                            display_text(&value.field),
                            display_text(&value.entry),
                            value.alias
                        ),
                    )
                    .text_sm()
                }))
                .when(run.literals > 0, |body| {
                    let noun = if run.literals == 1 { "key" } else { "keys" };
                    body.child(line("approval-literals", format!("{} literal {noun}", run.literals)).text_color(muted))
                })
                .child(
                    line(
                        "approval-recipient",
                        format!("Requested by: {}", display_text(&run.recipient)),
                    )
                    .text_color(muted),
                )
                .child(line(
                    "approval-disclosure",
                    "The approved child can read and print these values.".into(),
                ));
        } else {
            body = body.children(
                request
                    .details
                    .iter()
                    .map(|text| div().text_sm().child(display_text(text))),
            );
        }
        if let Some(remaining) = self.state.remaining {
            body = body
                .child(line("approval-remaining", format!("Expires in {} s", remaining.as_secs())).text_color(muted));
        }
        tagged("access-pending", body)
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().primary)
            .child(
                v_flex()
                    .gap_2()
                    .pt_2()
                    .children(request.choices.iter().enumerate().map(|(index, (entry, title))| {
                        let entry = *entry;
                        choice(
                            format!("access-login-{index}"),
                            format!("access-login-selected-{index}"),
                            Button::new(("choose-login", index))
                                .small()
                                .label(display_text(title))
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.login = Some((id, entry));
                                    cx.notify();
                                })),
                            selected == Some(entry),
                        )
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(tagged(
                                "access-deny",
                                Button::new("access-deny")
                                    .label("Deny")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(Action::Decide {
                                            id,
                                            allow: false,
                                            login: None,
                                        });
                                    })),
                            ))
                            .child(
                                tagged(
                                    "access-allow",
                                    Button::new("access-allow")
                                        .primary()
                                        .label("Allow once")
                                        // Greyed out while the guard runs. Deny stays available.
                                        .disabled(!chosen || guarded)
                                        .on_click(cx.listener(move |panel, _, _, cx| {
                                            if panel.state.allow_guarded {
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
                    ),
            )
    }

    /// A terminal named a folder the desktop does not know. Nothing is read until Add.
    fn project_request(&self, index: usize, request: &ProjectRequest, cx: &Context<Self>) -> Div {
        let id = request.id;
        let guarded = self.state.add_guarded.contains(&id);
        let muted = cx.theme().muted_foreground;
        let seconds = request.remaining.as_secs();
        tagged(
            format!("project-request-{index}"),
            v_flex()
                .gap_1()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Add this project?"))
                .child(
                    div()
                        .text_sm()
                        .child(format!("Folder: {}", request.project.path.display())),
                )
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
                .child(div().text_sm().text_color(muted).child(format!(
                    "Nothing in this folder is read until you add it. Expires in {seconds} s"
                )))
                .child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .child(tagged(
                            format!("project-request-decline-{index}"),
                            Button::new(("project-request-decline", index))
                                .small()
                                .label("Not now")
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::DeclineProject(id)))),
                        ))
                        .child(
                            tagged(
                                format!("project-request-add-{index}"),
                                Button::new(("project-request-add", index))
                                    .primary()
                                    .small()
                                    .label("Add")
                                    // Greyed out while the guard runs. Not now stays available.
                                    .disabled(guarded)
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        if panel.state.add_guarded.contains(&id) {
                                            return;
                                        }
                                        cx.emit(Action::ConfirmProject(id));
                                    })),
                            )
                            .when(guarded, |el| {
                                el.child(tagged(format!("project-request-add-guarded-{index}"), div()))
                            }),
                        ),
                ),
        )
        .p_3()
        .border_1()
        .rounded_md()
        .border_color(cx.theme().border)
    }

    fn tabs(&self, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_1()
            .pb_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(Tab::ALL.into_iter().map(|tab| {
                let count = match tab {
                    Tab::Projects => self.state.projects.len(),
                    Tab::Clients => self.state.clients.len(),
                    Tab::Browser | Tab::Activity => 0,
                };
                let label = if count > 0 {
                    format!("{} ({count})", tab.label())
                } else {
                    tab.label().to_owned()
                };
                let name = slug(tab.label());
                choice(
                    format!("access-tab-{name}"),
                    format!("access-tab-selected-{name}"),
                    Button::new(gpui::SharedString::from(format!("access-tab-{name}")))
                        .small()
                        .ghost()
                        .label(label)
                        .on_click(cx.listener(move |panel, _, _, cx| panel.select_tab(tab, cx))),
                    self.tab == tab,
                )
            }))
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Leaving the picker removes the focused search input. Without a focused element
        // inside the screen, Escape and the menu shortcuts would stop reaching it.
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.copy_controls.borrow_mut().clear();
        let state = &self.state;
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let heading = h_flex()
            .justify_between()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Local access"),
            )
            .child(tagged(
                "access-back",
                Button::new("access-back")
                    .small()
                    .label("Back to vault")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Back))),
            ));
        let mut content = v_flex()
            .gap_3()
            .p_4()
            .w_full()
            .max_w(px(860.))
            .child(heading)
            .child(card(cx).p_3().child(self.status(cx)))
            .when_some(self.notice.as_ref(), |el, notice| {
                el.child(
                    tagged("access-notice", notice.text.clone())
                        .text_sm()
                        .when(notice.failed, |el| {
                            el.text_color(danger).child(tagged("access-notice-failed", div()))
                        }),
                )
            });
        if !state.enabled {
            content =
                content.child(div().text_sm().text_color(muted).child(
                    "Let paired local clients request credentials or an operation. Each request is reviewed here.",
                ));
        }
        // Requests stay above the tabs, so they can be answered from every tab.
        if let Some(pending) = state.pending.as_ref() {
            content = content.child(self.pending(pending, cx));
        }
        for (index, request) in state.project_requests.iter().enumerate() {
            content = content.child(self.project_request(index, request, cx));
        }
        if let Some(guide) = self.guide(cx) {
            content = content.child(guide);
        }
        content = content.child(self.tabs(cx)).child(match self.tab {
            Tab::Projects => self.projects_tab(cx),
            Tab::Clients => self.clients_tab(cx),
            Tab::Browser => self.browser_tab(cx),
            Tab::Activity => self.activity_tab(cx),
        });
        let screen = div()
            .id("local-access-panel")
            .debug_selector(|| "local-access-panel".into())
            .size_full()
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|panel, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    panel.escape(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                h_flex()
                    .items_start()
                    .justify_center()
                    .border_b_1()
                    .border_color(border)
                    .child(content),
            );
        // The confirmation sits outside the scrolling screen, so it stays in view.
        div()
            .relative()
            .size_full()
            .child(screen)
            .when_some(self.removal.as_ref(), |el, removal| {
                el.child(self.removal_dialog(removal, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn approval_text_identifies_the_template_and_keeps_metadata_on_one_line() {
        assert_eq!(environment_scope(None), "default (.env.oxidevault)");
        assert_eq!(
            environment_scope(Some("default")),
            "named default (.env.oxidevault.default)"
        );
        let metadata = "field\nProgram: other\u{202e}\u{2066}\u{2028}";
        let label = display_text(metadata);
        assert!(oxidevault_access::protocol::displayable(&label));
        assert!(!label.contains('\u{2028}'));
        assert_ne!(label, display_text(&label));
        assert_eq!(display_text("Élodie field"), "Élodie field");
    }

    #[test]
    fn every_alias_and_project_state_has_its_own_text() {
        let aliases = [
            AliasState::Unbound,
            AliasState::Ready,
            AliasState::EntryMissing,
            AliasState::EntryRecycled,
            AliasState::EntryExpired,
            AliasState::FieldMissing,
            AliasState::NotInTemplate,
        ];
        let projects = [
            ProjectState::Ready,
            ProjectState::FolderMissing,
            ProjectState::TemplateMissing,
            ProjectState::TemplateInvalid,
        ];
        let texts: BTreeSet<_> = aliases
            .into_iter()
            .map(alias_state_text)
            .chain(projects.into_iter().map(project_state_text))
            .collect();
        assert_eq!(texts.len(), aliases.len() + projects.len());
        let selectors: BTreeSet<_> = texts.iter().map(|text| slug(text)).collect();
        assert_eq!(selectors.len(), texts.len());
    }

    #[test]
    fn times_are_shortened_and_other_text_is_kept() {
        assert_eq!(short_time("2026-12-11T09:30:00.123456Z"), "2026-12-11 09:30:00 UTC");
        assert_eq!(short_time("not a time"), "not a time");
        assert_eq!(slug("Synthetic token/2"), "synthetic-token-2");
    }
}
