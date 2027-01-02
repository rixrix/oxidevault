//! Attended controls for the unlocked desktop. Only metadata reaches this view: names of
//! projects, aliases, entries and fields. It never receives a field value.
//!
//! The screen has a status header with counts, the waiting and grants
//! areas, the setup guide while setup is open, then four tabs with a table each. The
//! waiting and grants areas sit above the tabs, so a request can be answered from any tab.
//!
//! One file per area: `home` (header and tab bar), `waiting`, `grants`, `guide`, `projects`,
//! `git` (hosts and their card), `clients`, `browsers`, `activity`, and `copy` for setup commands.
//! The session guards scan report copies.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]

mod activity;
mod bind;
mod browsers;
#[cfg(test)]
mod card_tests;
mod clients;
mod columns;
mod copy;
mod git;
mod grants;
mod guide;
mod home;
pub(crate) mod lock;
mod projects;
pub(crate) mod report;
#[cfg(test)]
mod screen_tests;
mod timed;
mod waiting;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled as _, Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::table::{Table, TableBody, TableHeader, TableRow};
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, FocusTrapElement as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::{Masking, PairingUse, Role};
use oxidevault_core::EntryId;

pub(crate) use timed::lifetime_text;

use columns::{Cells, Col};

use super::registration::{Browser, State as BrowserState};
use super::{
    AliasState, ApprovalId, BindingProject, BindingPurpose, ClientRow, GitHostRow, GrantRow, HistoryOperation,
    HistoryRow, PauseReason, ProjectAliases, ProjectKey, ProjectRequest, ProjectRow, ProjectState, PromptSummary,
};
use crate::icons::{Ph, icon};
use crate::theme::scrim;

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
    CancelScan,
    DismissScan(u64),
    CopyScan(u64),
    Enable,
    Disable,
    Resume,
    Pair(Role, String),
    Decide {
        id: ApprovalId,
        allow: bool,
        login: Option<EntryId>,
    },
    /// **Allow for…** on a run card: approve for a time, optionally keeping the grant after the
    /// vault locks. The desktop applies the same guard as for **Allow once**.
    AllowFor {
        id: ApprovalId,
        lifetime_secs: u32,
        keep: bool,
    },
    /// **Stop** on a grant row. The id is the broker's own and is never drawn.
    StopGrant(u64),
    /// **Pause** on the header: refuse every request and end every grant.
    Pause,
    PauseProject(ProjectKey),
    ResumeProject(ProjectKey),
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
    /// Let a field of an entry answer Git for a host of this vault.
    AddGitHost {
        host: String,
        entry: EntryId,
        field: String,
    },
    RemoveGitHost {
        id: String,
        host: String,
    },
    Revoke {
        id: String,
        label: String,
    },
    /// **Resume** on a client the limiter paused.
    ResumeClient {
        id: String,
        label: String,
    },
    /// Who works through a terminal's pairing. Ends its timed approvals and waiting request.
    SetClientUse {
        id: String,
        label: String,
        pairing_use: PairingUse,
    },
    ConfigureBrowser(Browser, bool),
}

// @see docs/specs/300-local-access/spec.md [FR-2]
// @see docs/specs/300-local-access/design.md [DES-PAIR]
/// How the output of a run is protected, as a card and an approval row say it. It is what
/// the client states, so no text says that the desktop masks anything.
pub(crate) fn masking_text(masking: Masking) -> &'static str {
    match masking {
        Masking::Off => "Output is not masked",
        Masking::Terminal => "Output goes to the terminal, not masked",
        Masking::Stdout | Masking::Stderr | Masking::Captured => "Captured output is masked",
        Masking::Full => "All output is masked",
    }
}

/// Who works through a pairing. A pair stored before the use existed has none set.
pub(crate) fn use_text(pairing_use: Option<PairingUse>) -> &'static str {
    match pairing_use {
        Some(PairingUse::Person) => "person",
        Some(PairingUse::Agent) => "agent",
        None => "use not set",
    }
}

// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Why a client is paused, and for how long still.
pub(crate) fn pause_text(reason: PauseReason, remaining: Duration) -> String {
    let why = match reason {
        PauseReason::Denied => "3 requests denied in a row",
        PauseReason::DeniedTogether => "6 requests denied in 10 minutes, all clients together",
        PauseReason::Unanswered => "3 requests in a row not answered",
    };
    let minutes = remaining.as_secs().div_ceil(60).max(1);
    format!("Paused: {why}. {minutes} min left.")
}

/// `Program changed 12 min ago`, from the seconds since the change.
pub(crate) fn changed_text(seconds: u64) -> String {
    match (seconds / 3_600, seconds / 60) {
        (0, 0) => "Program changed just now".to_owned(),
        (0, minutes) => format!("Program changed {minutes} min ago"),
        (hours, _) => format!("Program changed {hours} h ago"),
    }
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
    /// The alias of the open picker, whose binding in other projects may be suggested.
    pub suggest: Option<String>,
}

#[derive(Default)]
pub(crate) struct ViewState {
    pub enabled: bool,
    pub suspended: bool,
    pub pending: Option<PromptSummary>,
    pub scanning: bool,
    pub scan: Option<super::ScanDisplay>,
    /// Time left to answer `pending`.
    pub remaining: Option<Duration>,
    /// The card for `pending` appeared less than [`ALLOW_GUARD`] ago, so **Allow once**
    /// does not answer yet.
    pub allow_guarded: bool,
    pub project_requests: Vec<ProjectRequest>,
    /// Approvals that wait behind the visible card. Only the visible card is drawn.
    pub behind: usize,
    /// Requests whose card appeared less than [`ALLOW_GUARD`] ago, so **Add** does not
    /// answer yet. **Not now** always answers.
    pub add_guarded: Vec<u64>,
    pub pairing_code: Option<String>,
    pub projects: Vec<ProjectRow>,
    /// Git hosts of this vault. Names and states only.
    pub git_hosts: Vec<GitHostRow>,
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
    /// Active timed approvals, in approval order. Names and counts only.
    pub grants: Vec<GrantRow>,
    /// Eight timed approvals are active, so a run card offers **Allow once** only.
    pub grant_cap: bool,
    /// Minutes without input after which the vault locks, for the card's warning.
    pub idle_minutes: u64,
    /// Projects that are paused on their own.
    pub paused: Vec<ProjectKey>,
    /// An entry and field already bound to the open alias in another project of this vault.
    pub suggestion: Option<Suggestion>,
    /// The home folder, so project paths can be shown as `~/…`. `None` shows them whole.
    pub home: Option<PathBuf>,
}

/// A binding the person already made for the same alias name in another project. It is only
/// offered: nothing is bound until the person saves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Suggestion {
    pub project: ProjectKey,
    pub entry: EntryId,
    pub title: String,
    pub field: String,
}

/// The result of the last action, shown under the status line.
pub(crate) struct Notice {
    pub text: String,
    pub failed: bool,
}

impl Notice {
    pub(crate) fn into_notification(self) -> crate::notify_ui::Notice {
        crate::notify_ui::Notice::Result {
            spoken: Some(self.spoken()),
            message: self.text.into(),
            failed: self.failed,
        }
    }

    fn spoken(&self) -> &'static str {
        if self.failed {
            "Local access action failed. Review the message."
        } else if self.text.starts_with("Denied:") || self.text == "Denied the request." {
            "Request denied."
        } else {
            "Local access updated."
        }
    }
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
            Self::Browser => "Browsers",
            Self::Activity => "Activity",
        }
    }

    /// The name test selectors use: `access-tab-<key>`. It stays the singular it always was.
    fn key(self) -> &'static str {
        match self {
            Self::Projects => "projects",
            Self::Clients => "clients",
            Self::Browser => "browser",
            Self::Activity => "activity",
        }
    }
}

/// A folder chosen in the folder picker. Its template is not read until the user confirms.
struct Adding {
    folder: PathBuf,
    environment: Option<String>,
}

/// A control that may be disabled, as drawn in the last frame, with the reason it states.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Gate {
    pub name: String,
    pub disabled: bool,
    /// The sentence drawn beside the control while it is disabled. Empty while it is enabled.
    pub reason: String,
}

/// A card of the waiting area, by what identifies it. The area keeps the order in which cards
/// first appeared, so a card that arrives later never lands above one the person is reading.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CardKey {
    Approval(ApprovalId),
    Project(u64),
    Folder,
}

/// A revoke, unbind or removal that waits for the user's confirmation.
struct Removal {
    /// Emitted one after the other when the person confirms. One for a single removal.
    actions: Vec<Action>,
    /// **Remove unused**: only the clients that are still unused at the confirmation go.
    unused_only: bool,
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

/// The form that adds a Git host. The host itself is in its own input.
struct GitForm {
    entry: Option<(EntryId, String)>,
    field: String,
}

pub(crate) struct Panel {
    pub focus: FocusHandle,
    state: ViewState,
    notice: Option<Notice>,
    notice_pending: bool,
    notice_sequence: u64,
    notifications: crate::notify_ui::Notifications,
    tab: Tab,
    opened: Option<ProjectKey>,
    picker: Option<Picker>,
    git_form: Option<GitForm>,
    removal: Option<Removal>,
    removal_focus: FocusHandle,
    cancel_focus: FocusHandle,
    /// Names of the copy controls in the frame being drawn, so they can be enumerated.
    copy_controls: RefCell<Vec<String>>,
    /// Track the whole comparison line inside the viewport without retaining its text.
    #[cfg(any(test, debug_assertions))]
    pairing_visible: Rc<Cell<bool>>,
    /// Text of the labelled facts in the frame being drawn, by selector.
    texts: RefCell<BTreeMap<String, String>>,
    /// Every control that can be disabled in the frame being drawn.
    gates: RefCell<Vec<Gate>>,
    /// The track the guide shows. `None` follows what has been recorded.
    track: Option<guide::Track>,
    /// **Show setup guide** was chosen, so the guide stays even when a track is complete.
    guide_shown: bool,
    /// Setup was completed at some point, so the guide opens only when asked for.
    setup_done: bool,
    /// Browsers whose row stays where it was while the person registers or removes them.
    pinned_browsers: BTreeMap<Browser, bool>,
    /// Order in which the visible cards first appeared.
    card_order: RefCell<Vec<CardKey>>,
    /// The keyboard focus of **Deny** on the visible card.
    deny: FocusHandle,
    allow_for: FocusHandle,
    allow_once: FocusHandle,
    skip_copy: FocusHandle,
    confirm_copy: FocusHandle,
    decision_view: Rc<Cell<Option<waiting::DecisionView>>>,
    /// Worktree and branch of the visible run card's folder, read once when the card appeared.
    checkout: Option<(ApprovalId, super::checkout::Checkout)>,
    /// The card whose folder has been read, whether or not it held a checkout, so a folder
    /// that is not a repository is not read again at every refresh.
    checkout_read: Option<ApprovalId>,
    /// The **Not installed** browser group is open.
    absent_open: bool,
    /// The window is covered, so this screen is hidden and takes no folder from a picker.
    pub covered: bool,
    /// Folders chosen in the picker and waiting for a confirmation, in order.
    adding: VecDeque<Adding>,
    filter: Option<HistoryOperation>,
    /// The Activity tab shows only rows about this project folder.
    filter_project: Option<PathBuf>,
    /// The Activity tab shows only rows of this pair, by its identifier.
    filter_client: Option<String>,
    login: Option<(ApprovalId, EntryId)>,
    /// A different card appeared. Focus moves to the screen's root at the next frame, so no
    /// allow control keeps the focus of the card before it and Enter cannot answer the new one.
    refocus: bool,
    /// **Show** of the literal keys is open on the visible run card. Closed for every new card.
    literals_open: bool,
    /// The **Allow for…** choices on the visible run card. Dropped when another card shows.
    timed: Option<timed::Timed>,
    /// The person chose **Pause**, so the suspended state is named as paused.
    paused_all: bool,
    /// The scroll of the screen, and whether the confirming action of **Allow for…** still has
    /// to be brought into view. The confirming action reports its place while it is laid out.
    scroll: ScrollHandle,
    reveal: Rc<Cell<bool>>,
    custom_amount: Entity<InputState>,
    environment: Entity<InputState>,
    search: Entity<InputState>,
    pair_label: Entity<InputState>,
    owner: Entity<InputState>,
    repo: Entity<InputState>,
    workflow: Entity<InputState>,
    git_host: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Action> for Panel {}

/// A path for drawing: a zero-width break after each slash, so a long path wraps between its
/// parts and not only at spaces. The text that tests and tooltips read stays as it was.
fn breakable(path: &str) -> String {
    path.replace('/', "/\u{200b}")
}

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

pub(super) fn environment_scope(environment: Option<&str>) -> String {
    let filename = oxidevault_access::template::file_name(environment).unwrap_or_default();
    format!("{} ({filename})", environment_label(environment))
}

/// Escape formatting controls and literal backslashes at the final display boundary. Letters
/// and marks that draw as nothing or as blank space, and the bidirectional and zero-width
/// format characters, are escaped too, so no text can look empty or reorder what is around it.
pub(crate) fn display_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.escape_debug() {
        if invisible(c) {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// A character that draws as nothing or as blank space although it is not white space:
/// the blank letters (Hangul fillers, braille blank), zero-width and soft characters, and
/// the bidirectional controls and isolates.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{061c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{2000}'..='\u{200f}'
            | '\u{2028}'..='\u{202f}'
            | '\u{205f}'..='\u{206f}'
            | '\u{2800}'
            | '\u{3000}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// Arguments as the approval card shows them: each in double quotes and escaped, separated
/// by a space, or `none`.
pub(crate) fn arguments_text(arguments: &[String]) -> String {
    if arguments.is_empty() {
        "none".to_owned()
    } else {
        arguments
            .iter()
            .map(|argument| format!("\"{}\"", display_text(argument)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A command on one line: the program, then each argument quoted as on the card.
pub(crate) fn command_text(program: &str, arguments: &[String]) -> String {
    std::iter::once(display_text(program))
        .chain(
            arguments
                .iter()
                .map(|argument| format!("\"{}\"", display_text(argument))),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

/// A project as notices and confirmations name it: its folder and its environment.
pub(crate) fn project_label(key: &ProjectKey) -> String {
    format!(
        "{} (environment {})",
        display_text(&key.path.display().to_string()),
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

/// [`choice`] for a list whose buttons sit above other controls. An unselected option holds the
/// place of the check mark with an invisible one, so choosing never changes the width of the
/// button, never re-wraps its text and never moves a control below it.
fn reserved_choice(selector: impl Into<String>, mark: impl Into<String>, button: Button, selected: bool) -> Div {
    let check = icon(Ph::Check);
    let button = if selected {
        button.icon(check)
    } else {
        button.icon(check.text_color(gpui::transparent_black()))
    };
    tagged(selector, button.selected(selected)).when(selected, |el| el.child(tagged(mark, div())))
}

/// A project folder as the screen shows it: its name, its home-relative path, and the whole
/// path for the tooltip. All three are escaped for control and bidirectional characters, so
/// a folder name cannot reorder or hide the text around it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectName {
    pub name: String,
    /// `~/Workspace/shop-api` below the home folder, the whole path elsewhere.
    pub relative: String,
    pub full: String,
}

impl ProjectName {
    pub(crate) fn new(path: &Path, home: Option<&Path>) -> Self {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let relative = match home.and_then(|home| path.strip_prefix(home).ok()) {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~/{}", display_text(&rest.display().to_string())),
            None => display_text(&path.display().to_string()),
        };
        Self {
            name: display_text(&name),
            relative,
            full: display_text(&path.display().to_string()),
        }
    }
}

/// An empty area: what is missing, the next step, and the control that does it.
fn empty_state(selector: &'static str, title: &'static str, next: impl Into<SharedString>, action: Option<Div>) -> Div {
    tagged(
        selector,
        Empty::new()
            .p_3()
            .gap_2()
            .header(
                EmptyHeader::new()
                    .title(EmptyTitle::new().child(title))
                    .description(EmptyDescription::new().child(next.into())),
            )
            .when_some(action, |empty, action| empty.content(EmptyContent::new().child(action))),
    )
}

/// The group box every area above the tabs uses. The library default pads each box with
/// 16 px and gaps of 12 to 16 px, which leaves the tabs below a short window. These are the
/// same box with tighter padding.
fn group(id: &'static str) -> GroupBox {
    GroupBox::new()
        .id(id)
        .outline()
        .gap_1()
        .content_style(StyleRefinement::default().p_2().gap_2())
}

/// A short empty area, for the areas above the tabs where height is scarce: one line that
/// names the next step, and the control that does it.
fn compact_empty(selector: &'static str, next: impl Into<SharedString>, action: Option<Div>, cx: &gpui::App) -> Div {
    tagged(
        selector,
        h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(next.into()),
            )
            .children(action),
    )
}

/// A table with its column heads. Every table of the screen is built here.
///
/// `heads` pairs each column head with its [`Col`], so a cell keeps to its column. Each head's
/// text is named `table-head-<table>-<column>` for tests.
fn table(name: &'static str, heads: &[(&'static str, Col)], rows: Vec<TableRow>) -> Table {
    let table_name = slug(name);
    Table::new()
        .small()
        .accessibility_label(name)
        .child(TableHeader::new().child(
            TableRow::new().children(heads.iter().enumerate().map(|(at, (text, col))| {
                columns::head(*col).child(tagged(format!("table-head-{table_name}-{at}"), *text))
            })),
        ))
        .child(TableBody::new().children(rows))
}

impl Panel {
    /// A labelled fact. The text is kept by selector, so tests read what was drawn.
    fn said(&self, selector: impl Into<String>, text: impl Into<String>) -> Div {
        let (selector, text) = (selector.into(), text.into());
        self.texts.borrow_mut().insert(selector.clone(), text.clone());
        tagged(selector, text)
    }

    /// Record a fact without drawing it here, because it is drawn as part of a larger element.
    fn note(&self, selector: impl Into<String>, text: impl Into<String>) {
        self.texts.borrow_mut().insert(selector.into(), text.into());
    }

    /// A tag that carries a state word, named and recorded like [`Self::said`].
    fn note_tag(&self, selector: String, text: &'static str, tag: Tag) -> Div {
        self.note(selector.clone(), text);
        tagged(selector, tag.small().child(text))
    }

    /// Record a control that may be disabled and, while it is, draw the reason beside it.
    /// Every `disabled(…)` of the screen goes through here, so none is left without a reason.
    fn gate(&self, name: &str, disabled: bool, reason: &'static str, cx: &Context<Self>) -> Option<Div> {
        self.gate_text(name, disabled, reason, cx)
    }

    /// [`Self::gate`] with a reason built at run time, such as the reason a custom time is refused.
    fn gate_text(&self, name: &str, disabled: bool, reason: impl Into<String>, cx: &Context<Self>) -> Option<Div> {
        let reason = reason.into();
        self.gates.borrow_mut().push(Gate {
            name: name.to_owned(),
            disabled,
            reason: if disabled { reason.clone() } else { String::new() },
        });
        disabled.then(|| {
            self.said(format!("{name}-reason"), reason)
                .text_xs()
                .text_color(cx.theme().muted_foreground)
        })
    }

    /// The home folder to shorten paths with.
    fn home(&self) -> Option<&Path> {
        self.state.home.as_deref()
    }

    /// The text of a labelled fact in the last frame.
    pub(crate) fn text(&self, selector: &str) -> Option<String> {
        self.texts.borrow().get(selector).cloned()
    }

    /// Every labelled fact of the last frame whose selector starts with `prefix`, in selector order.
    pub(crate) fn texts_prefixed(&self, prefix: &str) -> Vec<(String, String)> {
        self.texts
            .borrow()
            .iter()
            .filter(|(selector, _)| selector.starts_with(prefix))
            .map(|(selector, text)| (selector.clone(), text.clone()))
            .collect()
    }

    /// Every disabled-capable control of the last frame with the reason it stated.
    pub(crate) fn gates(&self) -> Vec<Gate> {
        self.gates.borrow().clone()
    }

    /// The setup guide as drawn: the track and each step's title and state word. `None` while
    /// the guide is not shown.
    pub(crate) fn guide_steps(&self) -> Option<(&'static str, Vec<(&'static str, &'static str)>)> {
        let track = self.guide_track()?;
        Some((
            track.label(),
            guide::steps(&self.state, track)
                .into_iter()
                .map(|(title, state)| (title, state.word()))
                .collect(),
        ))
    }

    /// The tab on screen, by its selector name.
    pub(crate) fn tab_key(&self) -> &'static str {
        self.tab.key()
    }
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
        let custom_amount = input("Number");
        let git_host = input("git.example.com");
        let subscription = cx.subscribe(&search, |panel: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && (panel.picker.is_some() || panel.git_form.is_some()) {
                cx.emit(Action::Refresh);
            }
        });
        let host = cx.subscribe(&git_host, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let amount = cx.subscribe(&custom_amount, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut panel = Self {
            focus: cx.focus_handle(),
            state,
            notice: None,
            notice_pending: false,
            notice_sequence: 0,
            notifications: Default::default(),
            tab: Tab::Projects,
            opened: None,
            picker: None,
            git_form: None,
            removal: None,
            removal_focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle(),
            copy_controls: RefCell::default(),
            #[cfg(any(test, debug_assertions))]
            pairing_visible: Rc::default(),
            texts: RefCell::default(),
            gates: RefCell::default(),
            track: None,
            guide_shown: false,
            setup_done: false,
            pinned_browsers: BTreeMap::new(),
            card_order: RefCell::default(),
            deny: cx.focus_handle(),
            allow_for: cx.focus_handle(),
            allow_once: cx.focus_handle(),
            skip_copy: cx.focus_handle(),
            confirm_copy: cx.focus_handle(),
            decision_view: Rc::default(),
            checkout: None,
            checkout_read: None,
            absent_open: false,
            covered: false,
            adding: VecDeque::new(),
            filter: None,
            filter_project: None,
            filter_client: None,
            login: None,
            refocus: false,
            scroll: ScrollHandle::new(),
            reveal: Rc::new(Cell::new(false)),
            literals_open: false,
            timed: None,
            paused_all: false,
            custom_amount,
            environment,
            search,
            pair_label,
            owner,
            repo,
            workflow,
            git_host,
            _subscriptions: vec![subscription, amount, host],
        };
        panel.adopt_state();
        panel
    }

    // @see docs/specs/320-approvals/spec.md [FR-1]
    // @see docs/specs/320-approvals/design.md [DES-OVR]
    /// What follows from a new state, whoever set it: the checkout of a new run card, the one
    /// login of a fill card, and whether setup has been completed.
    fn adopt_state(&mut self) {
        let pending = self.state.pending.as_ref();
        match pending {
            Some(request) => {
                // Read once per card, within a short time limit, and before the card is first
                // drawn: the row never appears later and moves nothing.
                if self.checkout_read != Some(request.id) {
                    self.checkout_read = Some(request.id);
                    // Only a command displays checkout information. A scan must not read
                    // from the project before the decision.
                    self.checkout = request
                        .project
                        .as_deref()
                        .filter(|_| request.run.is_some())
                        .and_then(|folder| super::checkout::read_within(folder, super::checkout::BUDGET))
                        .map(|found| (request.id, found));
                }
                // One matching login is chosen at once. **Allow once** is still the answer.
                if let [only] = request.choices.as_slice()
                    && self.login.is_none_or(|(id, _)| id != request.id)
                {
                    self.login = Some((request.id, only.id));
                }
            }
            None => {
                self.checkout = None;
                self.checkout_read = None;
            }
        }
        if guide::ever_completed(&self.state) {
            self.setup_done = true;
        }
    }

    /// What the desktop must look up for the next [`ViewState`].
    pub(crate) fn query(&self, cx: &gpui::App) -> Query {
        // The alias picker and the Git host form choose an entry the same way. One is open.
        let chosen = match (&self.picker, &self.git_form) {
            (Some(picker), _) => Some(&picker.entry),
            (None, Some(form)) => Some(&form.entry),
            (None, None) => None,
        };
        Query {
            opened: self.opened.clone(),
            search: chosen
                .filter(|entry| entry.is_none())
                .map(|_| self.search.read(cx).value().to_string()),
            entry: chosen.and_then(Option::as_ref).map(|(id, _)| *id),
            suggest: self.picker.as_ref().map(|picker| picker.alias.clone()),
        }
    }

    fn copy_ticket(state: &ViewState) -> Option<u64> {
        state.project_requests.iter().find(|r| r.offer.is_some()).map(|r| r.id)
    }

    pub(crate) fn set_state(&mut self, state: ViewState, cx: &mut Context<Self>) {
        #[cfg(any(test, debug_assertions))]
        if self.state.pairing_code != state.pairing_code {
            self.pairing_visible.set(false);
        }
        // The lifetime choices belong to one card. Another card, or none, starts clean, so the
        // last choice is never remembered.
        if self.timed.as_ref().is_some_and(|timed| {
            state
                .pending
                .as_ref()
                .is_none_or(|pending| pending.id != timed.id || pending.run.is_none())
        }) {
            self.timed = None;
        }
        if !state.suspended {
            self.paused_all = false;
        }
        if self.state.pending.as_ref().map(|pending| pending.id) != state.pending.as_ref().map(|pending| pending.id)
            || Self::copy_ticket(&self.state) != Self::copy_ticket(&state)
        {
            self.refocus = true;
            self.literals_open = false;
        }
        // A notice reports the last answered request. Once a new request arrives with nothing
        // else waiting, that report is about an older request and would read as the outcome of
        // the new one, so it goes. A failure stays until it is replaced.
        if self.state.pending.is_none()
            && state.pending.is_some()
            && self.notice.as_ref().is_some_and(|notice| !notice.failed)
        {
            self.notice = None;
        }
        // Discard the previous frame's private text immediately, even under an idle cover.
        self.texts.borrow_mut().remove("access-scan-report");
        self.state = state;
        self.adopt_state();
        cx.notify();
    }

    /// The one place where the result of an action becomes visible.
    pub(crate) fn set_notice(&mut self, notice: Option<Notice>, cx: &mut Context<Self>) {
        self.notice = notice;
        self.notice_pending = self.notice.is_some();
        if self.notice_pending {
            self.notice_sequence = self.notice_sequence.wrapping_add(1);
        }
        if self.notice.is_none() {
            self.notifications = Default::default();
        }
        cx.notify();
    }

    #[cfg(any(test, debug_assertions))]
    pub(crate) fn pairing_code(&self) -> Option<&str> {
        // An idle cover can preserve the last frame. A confirmation draws over it.
        if self.covered || self.removal.is_some() || !self.pairing_visible.get() {
            return None;
        }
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

    /// Follow the broker's focus hint: show this project's alias list. An open picker or Git
    /// host form is left alone, so a terminal cannot interrupt what the user is choosing.
    pub(crate) fn show_project(&mut self, key: ProjectKey, cx: &mut Context<Self>) {
        if self.picker.is_some() || self.git_form.is_some() {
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

    /// The Git host was stored. Close its form.
    pub(crate) fn git_host_saved(&mut self, cx: &mut Context<Self>) {
        self.git_form = None;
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
                let client = state.clients.iter().find(|client| client.id == *id);
                let role = client.map_or("paired", |client| clients::role_label(client.role));
                // Two clients of one kind share a label, so the dialog also names the client's
                // own label when it has one, and always the short id shown in the table.
                let own = client
                    .and_then(|client| client.client_label.as_deref())
                    .map(display_text)
                    .filter(|own| !own.is_empty());
                let short: String = id.chars().take(8).collect();
                let name = match own {
                    Some(own) => format!("{label} \u{201c}{own}\u{201d} ({role} client {short})"),
                    None => format!("{label} ({role} client {short})"),
                };
                (
                    "Revoke this client?",
                    format!(
                        "{name} will no longer be able to send requests to this desktop. Pair it again \
                         to restore access."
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
            Action::RemoveGitHost { id, host } => {
                let gives = state
                    .git_hosts
                    .iter()
                    .find(|row| row.id == *id)
                    .map(|row| format!(" with {}", git::source_text(&row.field, row.title.as_deref())))
                    .unwrap_or_default();
                (
                    "Remove this Git host?",
                    format!(
                        "Git requests for {} will no longer be answered{gives}. The vault entry is not \
                         changed.",
                        display_text(host)
                    ),
                    "Remove Git host",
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
            actions: vec![action],
            unused_only: false,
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
            // A client used since the confirmation opened is not removed with the others.
            let unused = removal.unused_only.then(|| self.unused_ids());
            for action in removal.actions {
                let keep = match (&action, &unused) {
                    (Action::Revoke { id, .. }, Some(unused)) => unused.contains(id),
                    _ => true,
                };
                if keep {
                    cx.emit(action);
                }
            }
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
                                .track_focus(&self.cancel_focus)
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
            .child(dialog.focus_trap("removal-dialog", &self.removal_focus))
    }

    /// Whether the person is typing in one of the screen's text fields.
    fn typing(&self, window: &Window, cx: &gpui::App) -> bool {
        [
            &self.custom_amount,
            &self.environment,
            &self.search,
            &self.pair_label,
            &self.owner,
            &self.repo,
            &self.workflow,
            &self.git_host,
        ]
        .into_iter()
        .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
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
        if tab != Tab::Browser {
            self.pinned_browsers.clear();
        }
        // The form is on the Projects tab only. Left open elsewhere it would take an Escape unseen.
        if tab != Tab::Projects {
            self.git_form = None;
        }
        self.tab = tab;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    /// Escape answers the most pressing thing first: close a confirmation without acting,
    /// then deny a request, then dismiss a chosen folder, then leave the picker, then the alias list, then the screen.
    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.removal.is_some() {
            self.cancel_removal(cx);
        } else if let Some(pending) = &self.state.pending {
            cx.emit(Action::Decide {
                id: pending.id,
                allow: false,
                login: None,
            });
        } else if self.state.scanning {
            cx.emit(Action::CancelScan);
        } else if let Some(report) = &self.state.scan {
            cx.emit(Action::DismissScan(report.generation));
        } else if self.adding.pop_front().is_some() || self.picker.take().is_some() || self.git_form.take().is_some() {
            // A folder waiting for a decision is dismissed without reading it, then the picker
            // or the Git host form.
            cx.notify();
        } else if self.tab == Tab::Projects && self.opened.take().is_some() {
            cx.emit(Action::Refresh);
            cx.notify();
        } else {
            cx.emit(Action::Back);
        }
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Leaving the picker removes the focused search input. Without a focused element
        // inside the screen, Escape and the menu shortcuts would stop reaching it.
        // A new card puts the focus on **Deny**, the answer that releases nothing, so Enter
        // or Space on a card that has just arrived can only refuse. A text field the person is
        // typing in keeps the focus: taking it would send their next characters to a button.
        // The card is then answered with the pointer or by Tab, and the guard still holds.
        // @see docs/specs/320-approvals/spec.md [FR-1]
        // @see docs/specs/320-approvals/design.md [DES-OVR]
        // A field that is no longer drawn can still be the window's focus. Only a field inside
        // the screen counts as typing, so a stale one never leaves the screen without focus.
        let inside = self.focus.contains_focused(window, cx);
        // The confirmation is a sibling of the screen. Keep focus on its controls
        // even when a request arrives, then restore Deny when it closes.
        if self.removal.is_some() {
            if !self.removal_focus.contains_focused(window, cx) {
                window.focus(&self.cancel_focus, cx);
            }
        } else if self.refocus || !inside {
            self.refocus = false;
            if !(inside && self.typing(window, cx)) {
                let target = if self.state.pending.is_some() {
                    &self.deny
                } else if Self::copy_ticket(&self.state).is_some() {
                    // Never inherit the Add button's affirmative focus.
                    &self.skip_copy
                } else {
                    &self.focus
                };
                window.focus(target, cx);
            }
        }
        #[cfg(any(test, debug_assertions))]
        self.pairing_visible.set(false);
        self.copy_controls.borrow_mut().clear();
        self.texts.borrow_mut().clear();
        self.gates.borrow_mut().clear();
        let theme = cx.theme();
        let border = theme.border;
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
            .child(self.status_header(cx));
        // Requests and grants stay above the tabs, so they can be answered from every tab.
        // Nothing that comes and goes sits above the cards: a notice, a grant or the guide
        // appearing never moves a button of a card. Notices are drawn on a separate layer.
        // @see docs/specs/320-approvals/spec.md [FR-1]
        // @see docs/specs/320-approvals/design.md [DES-OVR]
        content = content
            .children(self.waiting_area(cx))
            .children(self.scan_area(cx))
            .children(self.grants_area(cx))
            // Choosing an entry for a binding is the task in hand: the guide steps aside, and
            // the request cards above stay. It returns when the picker closes.
            .children(self.picker.is_none().then(|| self.guide(cx)).flatten())
            .children(self.pair_another(cx))
            .child(self.tab_bar(cx))
            .child(match self.tab {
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
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .child(
                h_flex()
                    .items_start()
                    .justify_center()
                    .border_b_1()
                    .border_color(border)
                    .child(content),
            );
        if std::mem::take(&mut self.notice_pending)
            && let Some(notice) = &self.notice
        {
            let selector = if notice.failed {
                "access-notice-failed"
            } else {
                "access-notice"
            };
            self.notifications
                .result(notice.text.clone().into(), notice.failed, Some(selector), window, cx);
        }
        // The confirmation sits outside the scrolling screen, so it stays in view.
        div()
            .relative()
            .size_full()
            .on_key_down(cx.listener(|panel, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    panel.escape(cx);
                    cx.stop_propagation();
                }
            }))
            .child(screen)
            .child(gpui::deferred(self.notifications.layers().into_any_element()))
            .child(crate::notify_ui::announcement(
                ("access-announcement", self.notice_sequence),
                self.notice
                    .as_ref()
                    .map(|notice| notice.spoken().into())
                    .unwrap_or_default(),
            ))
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
    fn a_project_name_is_escaped_and_shortened_below_home() {
        let home = Path::new("/synthetic/home");
        let shown = ProjectName::new(Path::new("/synthetic/home/work/shop-api"), Some(home));
        assert_eq!(
            (shown.name.as_str(), shown.relative.as_str(), shown.full.as_str()),
            ("shop-api", "~/work/shop-api", "/synthetic/home/work/shop-api")
        );
        assert_eq!(ProjectName::new(home, Some(home)).relative, "~");
        // Outside the home folder, and a folder that only shares its prefix, show whole.
        let other = ProjectName::new(Path::new("/synthetic/homework/a"), Some(home));
        assert_eq!(other.relative, "/synthetic/homework/a");
        // Control and bidirectional characters never reach the screen unescaped.
        let hostile = ProjectName::new(Path::new("/synthetic/home/a\nb\u{202e}c\u{2066}d"), Some(home));
        let hostile = [hostile.name, hostile.relative, hostile.full];
        let _ = hostile;
        let raw = Path::new("/synthetic/home/line\nbreak\u{202e}rtl");
        let escaped = ProjectName::new(raw, Some(home));
        for text in [&escaped.name, &escaped.relative, &escaped.full] {
            assert!(oxidevault_access::protocol::displayable(text), "{text}");
        }
        assert!(escaped.name.contains("\\n") && escaped.name.contains("\\u{202e}"));
    }

    #[test]
    fn times_are_shortened_and_other_text_is_kept() {
        assert_eq!(short_time("2026-12-11T09:30:00.123456Z"), "2026-12-11 09:30:00 UTC");
        assert_eq!(short_time("not a time"), "not a time");
        assert_eq!(slug("Synthetic token/2"), "synthetic-token-2");
    }
}
