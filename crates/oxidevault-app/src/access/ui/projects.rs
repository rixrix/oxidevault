//! The Projects tab: the project table, one project's alias table and the binding picker.
//!
//! Binding starts from a project. The user picks an alias, searches entry titles, picks an
//! entry, then one of its eligible fields, then a purpose. No alias is typed.
//!
//! A project is shown by its folder name with its home-relative path beneath it. The whole
//! path is in a tooltip. Both are escaped for control and bidirectional characters.
//!
//! **Add project folder** takes one or several folders from the picker. Each is shown for
//! confirmation, one at a time, and its template is read only after **Add**.
// @see docs/specs/310-project-bindings/spec.md [FR-2] [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::description_list::DescriptionList;
use gpui_component::input::Input;
use gpui_component::table::TableRow;
use gpui_component::tag::Tag;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::template;

use super::copy::{CopyText, key_for};
use super::{
    Action, Adding, Cells, Col, Notice, Panel, Picker, ProjectName, alias_state_text, breakable, display_text,
    empty_state, environment_label, project_state_text, slug, table, tagged,
};
use crate::access::{AliasRow, AliasState, BindingProject, BindingPurpose, ProjectAliases, ProjectKey, ProjectState};
use crate::icons::{Ph, icon};
use crate::theme::{card, hint, section_title};

pub(super) fn alias_tag(state: AliasState) -> Tag {
    match state {
        AliasState::Ready => Tag::success(),
        AliasState::Unbound => Tag::secondary(),
        AliasState::NotInTemplate => Tag::warning(),
        AliasState::EntryMissing | AliasState::EntryRecycled | AliasState::EntryExpired | AliasState::FieldMissing => {
            Tag::danger()
        }
    }
    .small()
    .child(alias_state_text(state))
}

fn project_tag(state: ProjectState) -> Tag {
    match state {
        ProjectState::Ready => Tag::secondary(),
        _ => Tag::danger(),
    }
    .small()
    .child(project_state_text(state))
}

/// The command that runs a program with this project's values.
fn run_command(environment: Option<&str>) -> CopyText {
    CopyText::RunCommand {
        environment: environment.map(str::to_owned),
    }
}

/// The command that shows this project to the desktop from its folder.
fn setup_command(environment: Option<&str>) -> CopyText {
    CopyText::SetupCommand {
        environment: environment.map(str::to_owned),
    }
}

/// A command with its copy action. Nothing is drawn for a command that cannot be built.
fn command_line(panel: &Panel, name: &str, selector: &str, command: CopyText, cx: &Context<Panel>) -> Option<Div> {
    let text = command.text()?;
    Some(
        h_flex()
            .gap_2()
            .items_center()
            .child(tagged(selector, text).text_sm().font_family("monospace"))
            .children(panel.copy_control(name, command, cx)),
    )
}

/// The project list: the folder is the long column, and the actions wrap under each other.
const PROJECT_COLS: [Col; 5] = [
    Col::flex(130.),
    Col::Fixed(88.),
    Col::Fixed(64.),
    Col::Fixed(112.),
    Col::Fixed(124.),
];
const PROJECT_HEADS: [(&str, Col); 5] = [
    ("Project", PROJECT_COLS[0]),
    ("Environment", PROJECT_COLS[1]),
    ("Aliases", PROJECT_COLS[2]),
    ("State", PROJECT_COLS[3]),
    ("", PROJECT_COLS[4]),
];

/// The alias table: what an alias receives is the long column.
const ALIAS_COLS: [Col; 5] = [
    Col::flex(90.),
    Col::flex(120.),
    Col::Flex { min: 130., grow: 2. },
    Col::Fixed(112.),
    Col::Fixed(100.),
];
const ALIAS_HEADS: [(&str, Col); 5] = [
    ("Alias", ALIAS_COLS[0]),
    ("Keys", ALIAS_COLS[1]),
    ("Receives", ALIAS_COLS[2]),
    ("State", ALIAS_COLS[3]),
    ("", ALIAS_COLS[4]),
];

impl Panel {
    /// Open the folder picker. The folders it returns are queued for confirmation. Nothing is
    /// read from any of them until the user chooses **Add** for it.
    fn choose_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.environment.read(cx).value().trim().to_owned();
        // Check the name before it can reach a path. Empty means the default template.
        if !name.is_empty() && !template::valid_environment(&name) {
            self.fail(
                "Use lowercase letters, digits, hyphens and underscores for the environment name, at most 32.",
                cx,
            );
            return;
        }
        let environment = (!name.is_empty()).then_some(name);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add project folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(folders))) = paths.await else { return };
            this.update_in(cx, |panel, window, cx| {
                // The folder picker can outlast the idle time.
                if panel.covered {
                    panel.fail("The vault was idle, so no folder was added. Choose it again.", cx);
                    return;
                }
                panel
                    .environment
                    .update(cx, |input, cx| input.set_value("", window, cx));
                for folder in folders {
                    let known = panel
                        .adding
                        .iter()
                        .any(|waiting| waiting.folder == folder && waiting.environment == environment);
                    if !known {
                        panel.adding.push_back(Adding {
                            folder,
                            environment: environment.clone(),
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// **Add** on the folder card: the first read of the folder happens after this.
    pub(super) fn confirm_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(Adding { folder, environment }) = self.adding.pop_front() {
            cx.emit(Action::AddProject { folder, environment });
        }
        cx.notify();
    }

    /// **Not now** on the folder card. Nothing was read.
    pub(super) fn skip_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(skipped) = self.adding.pop_front() {
            let name = ProjectName::new(&skipped.folder, self.home());
            self.set_notice(
                Some(Notice {
                    text: format!("Skipped {}. Nothing was read from the folder.", name.full),
                    failed: false,
                }),
                cx,
            );
        }
        cx.notify();
    }

    fn open_project(&mut self, key: ProjectKey, cx: &mut Context<Self>) {
        self.opened = Some(key);
        self.picker = None;
        self.git_form = None;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    fn close_project(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.picker = None;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    /// Open the picker for one alias. No entry is chosen in advance, including for a change.
    pub(super) fn open_picker(&mut self, row: &AliasRow, window: &mut Window, cx: &mut Context<Self>) {
        let purpose = row.bound.as_ref().map(|bound| &bound.purpose);
        let (owner, repo, workflow) = match purpose {
            Some(BindingPurpose::Workflow { owner, repo, workflow }) => (owner.clone(), repo.clone(), workflow.clone()),
            _ => Default::default(),
        };
        let Some(key) = self.opened.as_ref() else { return };
        let project = match BindingProject::open(key) {
            Ok(project) => project,
            Err(message) => {
                self.fail(&message, cx);
                return;
            }
        };
        self.picker = Some(Picker {
            project,
            alias: row.alias.clone(),
            entry: None,
            field: None,
            workflow: key.environment.is_none() && matches!(purpose, Some(BindingPurpose::Workflow { .. })),
        });
        for (input, text) in [
            (&self.search, String::new()),
            (&self.owner, owner),
            (&self.repo, repo),
            (&self.workflow, workflow),
        ] {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.search.update(cx, |input, cx| input.focus(window, cx));
        self.notice = None;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    pub(super) fn save_binding(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else {
            return;
        };
        let (Some((entry, _)), Some(field)) = (&picker.entry, &picker.field) else {
            self.fail("Choose an entry and one of its fields.", cx);
            return;
        };
        let purpose = if picker.workflow {
            BindingPurpose::Workflow {
                owner: self.owner.read(cx).value().to_string(),
                repo: self.repo.read(cx).value().to_string(),
                workflow: self.workflow.read(cx).value().to_string(),
            }
        } else {
            BindingPurpose::Run
        };
        cx.emit(Action::Bind {
            project: picker.project.clone(),
            alias: picker.alias.clone(),
            entry: *entry,
            field: field.clone(),
            purpose,
        });
    }

    pub(super) fn projects_tab(&self, cx: &Context<Self>) -> AnyElement {
        if !self.state.enabled {
            return hint("Enable local access to see the projects of this vault.", cx).into_any_element();
        }
        match (&self.opened, &self.picker) {
            (Some(key), Some(picker)) => self.picker_view(key, picker, cx).into_any_element(),
            (Some(key), None) => self.alias_list(key, cx).into_any_element(),
            (None, _) => v_flex()
                .gap_4()
                .child(self.project_list(cx))
                .child(self.git_hosts(cx))
                .into_any_element(),
        }
    }

    /// The folder name with its home-relative path beneath it. The whole path is the tooltip.
    /// `selector` names the clickable name for tests and `index` keeps the elements apart.
    fn project_cell(&self, selector: String, name: &ProjectName, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let muted = cx.theme().muted_foreground;
        let full = SharedString::from(name.full.clone());
        self.note(format!("project-name-{index}"), name.name.clone());
        self.note(format!("project-relative-{index}"), name.relative.clone());
        self.note(format!("project-tooltip-{index}"), name.full.clone());
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(name.name.clone()),
                    )
                    .child(div().text_xs().text_color(muted).child(breakable(&name.relative))),
            )
    }

    /// **Pause project** or, while the project is paused, **Resume project**. Pausing refuses the
    /// project's requests and ends its timed approvals. `pattern` names the control: the `{}`
    /// becomes `pause` or `resume`.
    fn pause_control(&self, pattern: &str, key: ProjectKey, paused: bool, cx: &Context<Self>) -> Div {
        let word = if paused { "resume" } else { "pause" };
        let selector = pattern.replace("{}", word);
        let button = Button::new(SharedString::from(selector.clone())).small();
        if paused {
            tagged(
                selector,
                button
                    .label("Resume project")
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::ResumeProject(key.clone())))),
            )
        } else {
            tagged(
                selector,
                button
                    .label("Pause project")
                    .tooltip("Refuse this project's requests and end its timed approvals until you resume it")
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::PauseProject(key.clone())))),
            )
        }
    }

    fn project_list(&self, cx: &Context<Self>) -> Div {
        let state = &self.state;
        let hover = cx.theme().accent;
        let rows: Vec<TableRow> = state
            .projects
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let key = row.project.clone();
                let opening = key.clone();
                let pausing = key.clone();
                let paused = state.paused.contains(&key);
                let state_name = slug(project_state_text(row.state));
                let name = ProjectName::new(&row.project.path, self.home());
                let summary = if row.state != ProjectState::Ready {
                    None
                } else if row.total > 0 && row.ready == row.total {
                    Some(("Ready".to_owned(), Tag::success()))
                } else {
                    let missing = row.total.saturating_sub(row.ready);
                    Some((format!("{missing} not bound"), Tag::secondary()))
                };
                let cells = Cells::new(&PROJECT_COLS, "projects", index);
                TableRow::new()
                    .id(("project-table-row", index))
                    .hover(move |style| style.bg(hover))
                    .child(
                        cells.put(
                            self.project_cell(format!("project-row-{index}"), &name, index, cx)
                                .cursor_pointer()
                                .on_click(cx.listener(move |panel, _, _, cx| panel.open_project(key.clone(), cx))),
                        ),
                    )
                    .child(cells.put(self.said(
                        format!("project-environment-{index}"),
                        environment_label(row.project.environment.as_deref()).to_owned(),
                    )))
                    .child(
                        cells.put(
                            tagged(
                                format!("project-ready-{index}-{}-{}", row.ready, row.total),
                                format!("{} of {}", row.ready, row.total),
                            )
                            .text_sm(),
                        ),
                    )
                    .child(
                        cells.put(
                            h_flex()
                                .gap_2()
                                .when(paused, |el| {
                                    el.child(self.note_tag(format!("project-paused-{index}"), "Paused", Tag::warning()))
                                })
                                .when(row.state != ProjectState::Ready, |el| {
                                    el.child(self.note_tag(
                                        format!("project-row-state-{index}-{state_name}"),
                                        project_state_text(row.state),
                                        Tag::danger(),
                                    ))
                                })
                                .when_some(summary, |el, (text, tag)| {
                                    self.note(format!("project-summary-{index}"), text.clone());
                                    el.child(tagged(format!("project-summary-{index}"), tag.small().child(text)))
                                }),
                        ),
                    )
                    .child(
                        cells.put(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .child(tagged(
                                    format!("project-open-{index}"),
                                    Button::new(("project-open", index)).small().label("Open").on_click(
                                        cx.listener(move |panel, _, _, cx| panel.open_project(opening.clone(), cx)),
                                    ),
                                ))
                                .child(self.pause_control(&format!("project-{{}}-{index}"), pausing, paused, cx)),
                        ),
                    )
            })
            .collect();
        let suspended = state.suspended;
        let add = h_flex()
            .gap_2()
            .items_center()
            .child(tagged(
                "access-add-project",
                Button::new("access-add-project")
                    .small()
                    .label("Add project folder…")
                    .icon(icon(Ph::FolderPlus))
                    .disabled(suspended)
                    .on_click(cx.listener(|panel, _, window, cx| panel.choose_project(window, cx))),
            ))
            .child(tagged("access-environment", Input::new(&self.environment).small()).w_72())
            .children(self.gate(
                "access-add-project",
                suspended,
                "Resume local access to add a project.",
                cx,
            ));
        let empty = rows.is_empty();
        v_flex()
            .gap_3()
            .child(add)
            .when(empty, |el| {
                let next = "No projects yet. Run `oxidevault-cli setup` in a project folder, or add a folder here.";
                self.note("projects-next", next);
                el.child(empty_state(
                    "projects-empty",
                    "No projects",
                    next,
                    self.copy_control("setup", setup_command(None), cx),
                ))
            })
            .when(!empty, |el| {
                el.child(table("Projects", &PROJECT_HEADS, rows)).child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(tagged(
                            "project-setup-hint",
                            hint("Or run `oxidevault-cli setup` in the folder.", cx),
                        ))
                        .children(self.copy_control("setup", setup_command(None), cx)),
                )
            })
    }

    fn alias_list(&self, key: &ProjectKey, cx: &Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let removal = key.clone();
        let name = ProjectName::new(&key.path, self.home());
        let breadcrumb = tagged(
            "project-breadcrumb",
            Breadcrumb::new()
                .child(
                    BreadcrumbItem::new("Local access")
                        .on_click(cx.listener(|panel, _, _, cx| panel.close_project(cx))),
                )
                .child(BreadcrumbItem::new("Projects").on_click(cx.listener(|panel, _, _, cx| panel.close_project(cx))))
                .child(BreadcrumbItem::new(name.name.clone())),
        );
        self.note("project-breadcrumb", format!("Local access › Projects › {}", name.name));
        let header = h_flex()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(tagged(
                        "project-back",
                        Button::new("project-back")
                            .small()
                            .label("All projects")
                            .on_click(cx.listener(|panel, _, _, cx| panel.close_project(cx))),
                    ))
                    .child(breadcrumb),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(self.state.paused.contains(key), |el| {
                        el.child(self.note_tag("project-paused".to_owned(), "Paused", Tag::warning()))
                    })
                    .child(self.pause_control("project-{}", key.clone(), self.state.paused.contains(key), cx))
                    .child(tagged(
                        "project-remove",
                        Button::new("project-remove")
                            .small()
                            .danger()
                            .label("Remove project…")
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.request_removal(Action::RemoveProject(removal.clone()), cx);
                            })),
                    )),
            );
        let file = template::file_name(key.environment.as_deref()).unwrap_or_default();
        self.note("project-path", name.name.clone());
        self.note("project-folder", name.relative.clone());
        self.note("project-tooltip", name.full.clone());
        let full = SharedString::from(name.full.clone());
        let folder = div()
            .id("project-folder-value")
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
            .child(tagged("project-path", name.name.clone()).font_weight(gpui::FontWeight::SEMIBOLD))
            .child(
                tagged("project-folder", breakable(&name.relative))
                    .text_xs()
                    .text_color(muted),
            )
            .into_any_element();
        let details = |aliases: Option<&ProjectAliases>| {
            let template_text = aliases.map_or_else(
                || file.clone(),
                |aliases| format!("{file} · {}", project_state_text(aliases.state)),
            );
            self.note("project-template", template_text.clone());
            // The folder takes a whole row: a long path wraps at its slashes there and not one
            // word to a line in a third of the width.
            DescriptionList::horizontal()
                .small()
                .columns(2)
                .item("Folder", folder, 2)
                .item(
                    "Environment",
                    tagged(
                        "project-environment",
                        environment_label(key.environment.as_deref()).to_owned(),
                    )
                    .into_any_element(),
                    1,
                )
                .item(
                    "Template",
                    tagged("project-template", template_text).into_any_element(),
                    1,
                )
        };
        let Some(aliases) = &self.state.opened else {
            return v_flex().gap_3().child(header).child(details(None));
        };
        let state_name = slug(project_state_text(aliases.state));
        let problem = match aliases.state {
            ProjectState::Ready => None,
            ProjectState::FolderMissing => {
                Some("The folder was moved, removed or replaced. Remove this project and add the folder again.")
            }
            ProjectState::TemplateMissing => Some("The template file is no longer in this folder."),
            ProjectState::TemplateInvalid => {
                Some("The template file cannot be read as a template. Check it with `oxidevault-cli check --offline`.")
            }
        };
        let rows: Vec<TableRow> = aliases
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| self.alias_row(index, row, aliases.state, cx))
            .collect();
        let row = self.state.projects.iter().find(|row| row.project == *key);
        let all_ready =
            row.is_some_and(|row| row.state == ProjectState::Ready && row.total > 0 && row.ready == row.total);
        let progress = row
            .filter(|row| row.state == ProjectState::Ready && row.total > 0)
            .map(|row| {
                let text = if all_ready {
                    format!("{} of {} ready.", row.ready, row.total)
                } else {
                    format!(
                        "{} of {} ready. Bind the aliases that are not ready to finish.",
                        row.ready, row.total
                    )
                };
                self.said("project-progress", text)
            });
        let empty = rows.is_empty();
        v_flex()
            .gap_3()
            .child(header)
            .child(details(Some(aliases)))
            .children(command_line(
                self,
                "setup",
                "project-setup-line",
                setup_command(key.environment.as_deref()),
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(tagged(
                        format!("project-state-{state_name}"),
                        project_tag(aliases.state),
                    ))
                    .when_some(problem, |el, text| el.child(div().text_sm().child(text))),
            )
            .when(empty, |el| {
                el.child(tagged(
                    "aliases-empty",
                    hint(
                        "This template names no alias. Add a line such as KEY={{alias}} to the template file.",
                        cx,
                    ),
                ))
            })
            .when(!empty, |el| {
                el.child(section_title("Aliases", None, cx))
                    .child(table("Aliases", &ALIAS_HEADS, rows))
            })
            .children(progress)
            .when(all_ready, |el| {
                el.child(
                    card(cx)
                        .p_3()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .child("Every alias is ready. Run a command with these values:"),
                        )
                        .children(command_line(
                            self,
                            "run",
                            "project-run-line",
                            run_command(key.environment.as_deref()),
                            cx,
                        )),
                )
            })
    }

    /// One alias: its name, its template keys with their copy actions, what it receives, its
    /// state, and its **Bind** and **Unbind** actions. A later task adds an action here with
    /// one more button in the last cell.
    fn alias_row(&self, index: usize, row: &AliasRow, project: ProjectState, cx: &Context<Self>) -> TableRow {
        let muted = cx.theme().muted_foreground;
        let alias = &row.alias;
        let workflow = row
            .bound
            .as_ref()
            .is_some_and(|bound| matches!(bound.purpose, BindingPurpose::Workflow { .. }));
        // A run and a workflow binding may share an alias. The suffix keeps their names apart.
        let suffix = if workflow { "-workflow" } else { "" };
        let bound_to = row.bound.as_ref().map(|bound| {
            let title = bound
                .entry
                .and_then(|id| self.state.titles.iter().find(|(entry, _)| *entry == id))
                .map(|(_, title)| format!("\u{201c}{}\u{201d}", display_text(title)))
                .unwrap_or_else(|| "an entry that is not available".to_owned());
            let purpose = match &bound.purpose {
                BindingPurpose::Run => "run command".to_owned(),
                BindingPurpose::Workflow { owner, repo, workflow } => {
                    format!("workflow status of {owner}/{repo} · {workflow}")
                }
            };
            format!("{} of {title} · {purpose}", display_text(&bound.field))
        });
        // Binding reads the template, so it needs the project folder and a declared alias.
        let can_bind = project == ProjectState::Ready && row.state != AliasState::NotInTemplate;
        let suspended = self.state.suspended;
        let picked = row.clone();
        let unbind = row.bound.as_ref().map(|bound| (bound.binding.clone(), alias.clone()));
        let keys = if row.keys.is_empty() {
            // No key in the template uses this alias. Offer a line that would.
            let line = CopyText::TemplateLine {
                key: key_for(alias),
                alias: alias.clone(),
            };
            v_flex().children(line.text().map(|text| {
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("Template line: {text}"))
                    .children(self.copy_control(&format!("template-{alias}{suffix}-{}", key_for(alias)), line, cx))
            }))
        } else {
            // One template line per key, each with its own copy action.
            v_flex().gap_1().children(row.keys.iter().map(|key| {
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .child(tagged(format!("alias-key-{alias}-{key}"), key.clone()))
                    .children(self.copy_control(
                        &format!("template-{alias}{suffix}-{key}"),
                        CopyText::TemplateLine {
                            key: key.clone(),
                            alias: alias.clone(),
                        },
                        cx,
                    ))
            }))
        };
        let receives = match bound_to {
            Some(text) => tagged(format!("alias-bound-{alias}{suffix}"), text).text_xs(),
            None => self
                .said(format!("alias-unbound-{alias}{suffix}"), "—")
                .text_xs()
                .text_color(muted),
        };
        let cells = Cells::new(&ALIAS_COLS, "aliases", index);
        TableRow::new()
            .id(("alias-row", index))
            .child(
                cells.put(
                    div().debug_selector(move || format!("alias-row-{index}")).child(
                        tagged(format!("alias-name-{alias}{suffix}"), alias.clone())
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    ),
                ),
            )
            .child(cells.put(keys))
            .child(cells.put(receives))
            .child(cells.put(tagged(
                format!("alias-state-{alias}{suffix}-{}", slug(alias_state_text(row.state))),
                alias_tag(row.state),
            )))
            .child(
                cells.put(
                    v_flex()
                        .gap_1()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .when(can_bind, |el| {
                                    el.child(tagged(
                                        format!("alias-bind-{alias}{suffix}"),
                                        Button::new(("alias-bind", index))
                                            .small()
                                            .label(if row.bound.is_some() { "Change" } else { "Bind" })
                                            .disabled(suspended)
                                            .on_click(cx.listener(move |panel, _, window, cx| {
                                                panel.open_picker(&picked, window, cx);
                                            })),
                                    ))
                                })
                                .when_some(unbind, |el, (binding, name)| {
                                    el.child(tagged(
                                        format!("alias-unbind-{alias}{suffix}"),
                                        Button::new(("alias-unbind", index)).small().label("Unbind…").on_click(
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.request_removal(
                                                    Action::Unbind {
                                                        binding: binding.clone(),
                                                        alias: name.clone(),
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ))
                                }),
                        )
                        .children(if can_bind {
                            self.gate(
                                &format!("alias-bind-{alias}{suffix}"),
                                suspended,
                                "Resume local access to change a binding.",
                                cx,
                            )
                        } else {
                            None
                        }),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_and_setup_lines_name_a_named_environment_only() {
        let text = |command: CopyText| command.text().expect("a valid environment name");
        assert_eq!(text(run_command(None)), "oxidevault-cli run -- /bin/pwd");
        assert_eq!(
            text(run_command(Some("staging"))),
            "oxidevault-cli run --env staging -- /bin/pwd"
        );
        assert_eq!(text(setup_command(None)), "oxidevault-cli setup");
        assert_eq!(
            text(setup_command(Some("staging"))),
            "oxidevault-cli setup --env staging"
        );
    }
}
