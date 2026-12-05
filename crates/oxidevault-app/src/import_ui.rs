//! The import flow: choose an export file, map CSV columns if the headers aren't recognised,
//! look at a preview, and only then add the entries to the vault (in memory, until Save).
//!
//! The file is parsed on a background thread by `oxidevault_core::read_export`. The preview
//! shows counts and the importer's warnings (item titles and types only); entry values and
//! secrets are never put in the status line, a tooltip or a log, and the parsed plan is dropped
//! as soon as the import is applied or the dialog closes.
//!
//! @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-3] [FR-4] [NFR-2] [DES-UI]

use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::button::Button;
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{
    CsvMapping, GroupId, ImportError, ImportFormat, ImportPlan, csv_headers, detect_format, read_export,
};

use crate::dialogs::group_options;
use crate::icons::{Ph, icon};
use crate::session::Session;
use crate::theme::{hint, icon_sm, section_title};

/// How many warnings the preview lists before summing up the rest.
const MAX_WARNINGS_SHOWN: usize = 15;

/// Where the flow is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Waiting for a file.
    Pick,
    /// The CSV headers weren't recognised: assign columns.
    Mapping,
    /// The plan is ready; nothing has been written.
    Preview,
}

/// A field a generic CSV column can be assigned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvField {
    Title,
    Username,
    Password,
    Url,
    Notes,
    Group,
    Totp,
}

impl CsvField {
    const ALL: [CsvField; 7] = [
        Self::Title,
        Self::Username,
        Self::Password,
        Self::Url,
        Self::Notes,
        Self::Group,
        Self::Totp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Username => "Username",
            Self::Password => "Password",
            Self::Url => "URL",
            Self::Notes => "Notes",
            Self::Group => "Group",
            Self::Totp => "TOTP",
        }
    }

    fn slot(self, mapping: &mut CsvMapping) -> &mut Option<usize> {
        match self {
            Self::Title => &mut mapping.title,
            Self::Username => &mut mapping.username,
            Self::Password => &mut mapping.password,
            Self::Url => &mut mapping.url,
            Self::Notes => &mut mapping.notes,
            Self::Group => &mut mapping.group,
            Self::Totp => &mut mapping.totp,
        }
    }

    fn get(self, mapping: &CsvMapping) -> Option<usize> {
        match self {
            Self::Title => mapping.title,
            Self::Username => mapping.username,
            Self::Password => mapping.password,
            Self::Url => mapping.url,
            Self::Notes => mapping.notes,
            Self::Group => mapping.group,
            Self::Totp => mapping.totp,
        }
    }

    /// Header names (lower case) that suggest this field.
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Title => &["title", "name", "account", "site", "item"],
            Self::Username => &["username", "user name", "user", "login", "login name", "email"],
            Self::Password => &["password", "pass", "pwd"],
            Self::Url => &["url", "website", "web site", "uri", "address", "login uri"],
            Self::Notes => &["notes", "note", "extra", "comments", "comment"],
            Self::Group => &["group", "folder", "grouping", "category"],
            Self::Totp => &["totp", "otp", "otpauth", "authenticator", "one-time password"],
        }
    }
}

/// A first guess at the column assignment from the header names; the user can change it.
pub fn suggest_mapping(headers: &[String]) -> CsvMapping {
    let mut mapping = CsvMapping::default();
    for field in CsvField::ALL {
        let found = headers
            .iter()
            .position(|h| field.names().contains(&h.trim().to_lowercase().as_str()));
        *field.slot(&mut mapping) = found;
    }
    mapping
}

/// What a plan will add, as counts only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSummary {
    pub total: usize,
    pub with_totp: usize,
    pub with_attachments: usize,
    /// Entries per group path ("Email / Work"; "(top level)" for none), in first-seen order.
    pub groups: Vec<(String, usize)>,
}

/// Count what `plan` contains. Reads no values, only group names and presence.
pub fn summarize(plan: &ImportPlan) -> PlanSummary {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for entry in &plan.entries {
        let label = if entry.group_path.is_empty() {
            "(top level)".to_string()
        } else {
            entry.group_path.join(" / ")
        };
        match groups.iter_mut().find(|(name, _)| *name == label) {
            Some((_, count)) => *count += 1,
            None => groups.push((label, 1)),
        }
    }
    PlanSummary {
        total: plan.entries.len(),
        with_totp: plan.entries.iter().filter(|e| e.totp.is_some()).count(),
        with_attachments: plan.entries.iter().filter(|e| !e.attachments.is_empty()).count(),
        groups,
    }
}

/// The name of a format, for the preview.
pub fn format_label(format: ImportFormat) -> &'static str {
    match format {
        ImportFormat::BitwardenJson => "Bitwarden (JSON)",
        ImportFormat::OnePassword1pux => "1Password (1PUX)",
        ImportFormat::LastPassCsv => "LastPass (CSV)",
        ImportFormat::KeePassXcCsv => "KeePassXC (CSV)",
        ImportFormat::GenericCsv => "CSV",
    }
}

/// What reading a file led to.
pub enum Loaded {
    /// A known format: the plan is ready to preview.
    Plan(Box<ImportPlan>),
    /// A CSV whose headers aren't recognised.
    NeedsMapping(Vec<String>),
}

/// Detect the format of `path` and read it, or report the headers for mapping. Blocking: run
/// it off the UI thread.
pub fn load(path: &Path) -> Result<Loaded, ImportError> {
    let format = detect_format(path)?;
    if format == ImportFormat::GenericCsv {
        return csv_headers(path).map(Loaded::NeedsMapping);
    }
    read_export(path, format, None).map(|plan| Loaded::Plan(Box::new(plan)))
}

/// Read `path` as a generic CSV with the chosen columns. Blocking.
pub fn load_mapped(path: &Path, mapping: &CsvMapping) -> Result<ImportPlan, ImportError> {
    read_export(path, ImportFormat::GenericCsv, Some(mapping))
}

pub struct ImportView {
    session: Entity<Session>,
    step: Step,
    path: Option<PathBuf>,
    headers: Vec<String>,
    mapping: CsvMapping,
    plan: Option<ImportPlan>,
    destination: Option<GroupId>,
    error: Option<SharedString>,
    loading: bool,
    /// Bumped for each file chosen, so a slow read of an earlier file is dropped.
    generation: u64,
}

impl ImportView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let destination = session.read(cx).target_group();
        Self {
            session,
            step: Step::Pick,
            path: None,
            headers: Vec::new(),
            mapping: CsvMapping::default(),
            plan: None,
            destination,
            error: None,
            loading: false,
            generation: 0,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The text of the last problem, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn summary(&self) -> Option<PlanSummary> {
        self.plan.as_ref().map(summarize)
    }

    pub fn warnings(&self) -> Vec<String> {
        self.plan.as_ref().map(|p| p.warnings.clone()).unwrap_or_default()
    }

    pub fn format(&self) -> Option<ImportFormat> {
        self.plan.as_ref().map(|p| p.format)
    }

    pub fn headers(&self) -> &[String] {
        &self.headers
    }

    pub fn mapping(&self) -> &CsvMapping {
        &self.mapping
    }

    pub fn destination(&self) -> Option<GroupId> {
        self.destination
    }

    /// True when the primary button can act now.
    pub fn can_proceed(&self) -> bool {
        !self.loading
            && match self.step {
                Step::Pick => true,
                Step::Mapping => self.mapping != CsvMapping::default(),
                Step::Preview => {
                    self.plan.as_ref().is_some_and(|p| !p.entries.is_empty()) && self.destination.is_some()
                }
            }
    }

    /// The label of the primary button.
    pub fn primary_label(&self) -> String {
        match self.step {
            Step::Pick => "Choose file…".into(),
            Step::Mapping => "Continue".into(),
            Step::Preview => match self.plan.as_ref().map(|p| p.entries.len()) {
                Some(1) => "Import 1 entry".into(),
                Some(n) => format!("Import {n} entries"),
                None => "Import".into(),
            },
        }
    }

    /// What the primary button does for the current step. `Ok(true)` means the import was
    /// applied and the dialog can close.
    pub fn proceed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_proceed() {
            return false;
        }
        match self.step {
            Step::Pick => self.choose_file(window, cx),
            Step::Mapping => self.continue_mapping(cx),
            Step::Preview => return self.apply(cx),
        }
        false
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose export".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else { return };
            let Some(path) = paths.pop() else { return };
            this.update(cx, |this, cx| this.open_path(path, cx)).ok();
        })
        .detach();
    }

    /// Read the export at `path` (on a background thread) and move to the mapping or preview
    /// step. Also what the file dialog calls.
    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        self.plan = None;
        self.path = Some(path.clone());
        cx.notify();
        let task = cx.background_spawn(async move { load(&path) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.finish_load(result, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn finish_load(&mut self, result: Result<Loaded, ImportError>, cx: &mut Context<Self>) {
        self.loading = false;
        match result {
            Ok(Loaded::Plan(plan)) => {
                self.plan = Some(*plan);
                self.step = Step::Preview;
            }
            Ok(Loaded::NeedsMapping(headers)) => {
                self.mapping = suggest_mapping(&headers);
                self.headers = headers;
                self.step = Step::Mapping;
            }
            Err(err) => {
                self.error = Some(err.to_string().into());
                self.step = Step::Pick;
            }
        }
        cx.notify();
    }

    /// Assign a CSV column (by index) to a field, or `None` to leave the field out.
    pub fn set_column(&mut self, field: CsvField, column: Option<usize>, cx: &mut Context<Self>) {
        *field.slot(&mut self.mapping) = column;
        cx.notify();
    }

    fn continue_mapping(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else { return };
        self.generation += 1;
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        cx.notify();
        let mapping = self.mapping.clone();
        let task = cx.background_spawn(async move { load_mapped(&path, &mapping) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(plan) => {
                        this.plan = Some(plan);
                        this.step = Step::Preview;
                    }
                    Err(err) => this.error = Some(err.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Choose the group the import goes under.
    pub fn set_destination(&mut self, group: GroupId, cx: &mut Context<Self>) {
        self.destination = Some(group);
        cx.notify();
    }

    /// Add the plan to the vault (in memory). The plan is dropped on success; on a failure the
    /// vault is unchanged and the plan stays for another try.
    fn apply(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(plan), Some(destination)) = (self.plan.as_ref(), self.destination) else {
            return false;
        };
        match self.session.update(cx, |s, cx| s.import_plan(plan, destination, cx)) {
            Ok(_) => {
                self.plan = None;
                true
            }
            Err(err) => {
                self.error = Some(err.to_string().into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for ImportView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (danger, border) = (cx.theme().danger, cx.theme().border);
        let body = match self.step {
            Step::Pick => v_flex()
                .gap_2()
                .child(hint(
                    "Choose an export file from Bitwarden (JSON), 1Password (1PUX), LastPass or KeePassXC (CSV), or any \
                     other CSV. Nothing is added until you have seen a preview.",
                    cx,
                ))
                .when(self.loading, |el| el.child(hint("Reading the file…", cx)))
                .into_any_element(),
            Step::Mapping => self.render_mapping(cx),
            Step::Preview => self.render_preview(cx),
        };
        v_flex()
            .gap_3()
            .child(body)
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .text_sm()
                        .text_color(danger)
                        .child(icon_sm(Ph::Warning, danger))
                        .child(div().flex_1().min_w_0().child(error)),
                )
            })
            .when(self.step != Step::Pick, |el| {
                el.child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child(
                            "The export file is not encrypted. Delete it once you have checked the import, and empty \
                             the Trash.",
                        ),
                )
            })
    }
}

impl ImportView {
    fn render_mapping(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        let me = cx.entity();
        let rows = CsvField::ALL.into_iter().map(|field| {
            let chosen = field
                .get(&self.mapping)
                .and_then(|i| self.headers.get(i))
                .cloned()
                .unwrap_or_else(|| "(none)".into());
            let headers = self.headers.clone();
            let me = me.clone();
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .text_sm()
                        .text_color(muted)
                        .child(field.label()),
                )
                .child(
                    Button::new(gpui::ElementId::NamedInteger("map".into(), field as u64))
                        .small()
                        .label(chosen)
                        .dropdown_caret(true)
                        .dropdown_menu(move |menu, _, _| {
                            let none = me.clone();
                            let mut menu = menu.item(
                                PopupMenuItem::new("(none)")
                                    .on_click(move |_, _, cx| none.update(cx, |t, cx| t.set_column(field, None, cx))),
                            );
                            for (i, header) in headers.iter().enumerate() {
                                let me = me.clone();
                                menu = menu.item(PopupMenuItem::new(header.clone()).on_click(move |_, _, cx| {
                                    me.update(cx, |t, cx| t.set_column(field, Some(i), cx));
                                }));
                            }
                            menu
                        }),
                )
        });
        v_flex()
            .gap_2()
            .child(hint(
                "These column names aren't from a known export. Say which column holds what; leave a field on (none) to skip it.",
                cx,
            ))
            .children(rows)
            .when(self.loading, |el| el.child(hint("Reading the file…", cx)))
            .into_any_element()
    }

    fn render_preview(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        let me = cx.entity();
        let Some(plan) = &self.plan else {
            return div().into_any_element();
        };
        let summary = summarize(plan);
        let format = format_label(plan.format);
        let tree = self.session.read(cx).tree.clone();
        let options = tree.as_ref().map(|t| group_options(t, None)).unwrap_or_default();
        let destination = self
            .destination
            .and_then(|id| options.iter().find(|o| o.id == id))
            .map(|o| o.label.clone())
            .unwrap_or_else(|| "Choose a group".into());
        let group_rows = summary.groups.iter().map(|(name, count)| {
            h_flex()
                .gap_2()
                .text_sm()
                .child(div().flex_1().min_w_0().child(name.clone()))
                .child(div().text_color(muted).child(count.to_string()))
        });
        let shown = plan.warnings.iter().take(MAX_WARNINGS_SHOWN);
        let more = plan.warnings.len().saturating_sub(MAX_WARNINGS_SHOWN);
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .child(format!("{format}: {} entries can be imported.", summary.total)),
            )
            .child(hint(
                format!(
                    "{} with a one-time password, {} with attachments.",
                    summary.with_totp, summary.with_attachments
                ),
                cx,
            ))
            .child(
                v_flex()
                    .id("import-groups")
                    .gap_1()
                    .max_h(px(140.))
                    .overflow_y_scroll()
                    .child(section_title("Entries per group", Some(Ph::Folder), cx))
                    .children(group_rows),
            )
            .when(!plan.warnings.is_empty(), |el| {
                el.child(
                    v_flex()
                        .id("import-warnings")
                        .gap_1()
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .child(section_title(
                            format!("{} things can't be imported", plan.warnings.len()),
                            Some(Ph::Warning),
                            cx,
                        ))
                        .children(shown.map(|w| div().text_sm().text_color(warning).child(w.clone())))
                        .when(more > 0, |el| el.child(hint(format!("…and {more} more."), cx))),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().text_color(muted).child("Import into"))
                    .child(
                        Button::new("import-destination")
                            .small()
                            .icon(icon(Ph::Folder))
                            .label(destination)
                            .dropdown_caret(true)
                            .dropdown_menu(move |menu, _, _| {
                                let mut menu = menu;
                                for option in options.clone() {
                                    let me = me.clone();
                                    let indent = "  ".repeat(option.depth);
                                    menu = menu.item(
                                        PopupMenuItem::new(format!(
                                            "{indent}{}",
                                            option.label.rsplit(" / ").next().unwrap_or_default()
                                        ))
                                        .on_click(move |_, _, cx| {
                                            me.update(cx, |t, cx| t.set_destination(option.id, cx));
                                        }),
                                    );
                                }
                                menu
                            }),
                    ),
            )
            .child(hint(
                "Nothing is written to the vault file until you save. Until then you can discard the import.",
                cx,
            ))
            .into_any_element()
    }
}
