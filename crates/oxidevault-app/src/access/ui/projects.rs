//! The Projects tab: the project list, one project's aliases and the binding picker.
//!
//! Binding starts from a project. The user picks an alias, searches entry titles, picks an
//! entry, then one of its eligible fields, then a purpose. No alias is typed.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::template;

use super::copy::{CopyText, key_for};
use super::{
    Action, Panel, Picker, alias_state_text, choice, display_text, environment_label, project_state_text, slug, tagged,
};
use crate::access::{AliasRow, AliasState, BindingProject, BindingPurpose, ProjectKey, ProjectState};
use crate::icons::{Ph, icon};
use crate::theme::{card, divided, hint, section_title};

fn alias_tag(state: AliasState) -> Tag {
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

impl Panel {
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
            multiple: false,
            prompt: Some("Add project folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else { return };
            let Some(folder) = paths.pop() else { return };
            this.update_in(cx, |panel, window, cx| {
                panel
                    .environment
                    .update(cx, |input, cx| input.set_value("", window, cx));
                cx.emit(Action::AddProject { folder, environment });
            })
            .ok();
        })
        .detach();
    }

    fn open_project(&mut self, key: ProjectKey, cx: &mut Context<Self>) {
        self.opened = Some(key);
        self.picker = None;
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
    fn open_picker(&mut self, row: &AliasRow, window: &mut Window, cx: &mut Context<Self>) {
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

    fn save_binding(&mut self, cx: &mut Context<Self>) {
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
            (None, _) => self.project_list(cx).into_any_element(),
        }
    }

    fn project_list(&self, cx: &Context<Self>) -> Div {
        let state = &self.state;
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().accent;
        let rows: Vec<AnyElement> = state
            .projects
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let key = row.project.clone();
                let state_name = slug(project_state_text(row.state));
                h_flex()
                    .id(("project-row", index))
                    .debug_selector(move || format!("project-row-{index}"))
                    .w_full()
                    .p_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |panel, _, _, cx| panel.open_project(key.clone(), cx)))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_sm().child(row.project.path.display().to_string()))
                            .child(div().text_xs().text_color(muted).child(format!(
                                "Environment: {}",
                                environment_label(row.project.environment.as_deref())
                            ))),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .items_center()
                            .when(row.state != ProjectState::Ready, |el| {
                                el.child(tagged(
                                    format!("project-row-state-{index}-{state_name}"),
                                    project_tag(row.state),
                                ))
                            })
                            .child(
                                tagged(
                                    format!("project-ready-{index}-{}-{}", row.ready, row.total),
                                    format!("{}/{} ready", row.ready, row.total),
                                )
                                .text_sm(),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        let add = h_flex()
            .gap_2()
            .items_center()
            .child(tagged(
                "access-add-project",
                Button::new("access-add-project")
                    .small()
                    .label("Add project folder…")
                    .disabled(state.suspended)
                    .on_click(cx.listener(|panel, _, window, cx| panel.choose_project(window, cx))),
            ))
            .child(tagged("access-environment", Input::new(&self.environment).small()).w_72());
        v_flex()
            .gap_3()
            .child(add)
            .when(rows.is_empty(), |el| {
                el.child(tagged(
                    "projects-empty",
                    hint(
                        "No projects yet. Run `oxidevault-cli setup` in a project folder, or add a folder here.",
                        cx,
                    ),
                ))
                .children(command_line(
                    self,
                    "setup",
                    "project-setup-line",
                    setup_command(None),
                    cx,
                ))
            })
            .when(!rows.is_empty(), |el| el.child(divided(rows, cx)))
    }

    fn alias_list(&self, key: &ProjectKey, cx: &Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let removal = key.clone();
        let header = h_flex()
            .gap_2()
            .items_center()
            .justify_between()
            .child(tagged(
                "project-back",
                Button::new("project-back")
                    .small()
                    .label("All projects")
                    .on_click(cx.listener(|panel, _, _, cx| panel.close_project(cx))),
            ))
            .child(tagged(
                "project-remove",
                Button::new("project-remove")
                    .small()
                    .danger()
                    .label("Remove project")
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.request_removal(Action::RemoveProject(removal.clone()), cx);
                    })),
            ));
        let title = v_flex()
            .child(
                tagged("project-path", key.path.display().to_string())
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD),
            )
            .child(div().text_xs().text_color(muted).child(format!(
                "Environment: {} · file {}",
                environment_label(key.environment.as_deref()),
                template::file_name(key.environment.as_deref()).unwrap_or_default()
            )));
        let Some(aliases) = &self.state.opened else {
            return v_flex().gap_3().child(header).child(title);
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
        let rows: Vec<AnyElement> = aliases
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| self.alias_row(index, row, aliases.state, cx))
            .collect();
        let row = self.state.projects.iter().find(|row| row.project == *key);
        let all_ready =
            row.is_some_and(|row| row.state == ProjectState::Ready && row.total > 0 && row.ready == row.total);
        v_flex()
            .gap_3()
            .child(header)
            .child(title)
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
            .when(rows.is_empty(), |el| {
                el.child(tagged(
                    "aliases-empty",
                    hint(
                        "This template names no alias. Add a line such as KEY={{alias}} to the template file.",
                        cx,
                    ),
                ))
            })
            .when(!rows.is_empty(), |el| {
                el.child(section_title("Aliases", None, cx)).child(divided(rows, cx))
            })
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

    fn alias_row(&self, index: usize, row: &AliasRow, project: ProjectState, cx: &Context<Self>) -> AnyElement {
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
        let picked = row.clone();
        let unbind = row.bound.as_ref().map(|bound| (bound.binding.clone(), alias.clone()));
        h_flex()
            .debug_selector(move || format!("alias-row-{index}"))
            .w_full()
            .p_2()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                tagged(format!("alias-name-{alias}{suffix}"), alias.clone())
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(tagged(
                                format!("alias-state-{alias}{suffix}-{}", slug(alias_state_text(row.state))),
                                alias_tag(row.state),
                            )),
                    )
                    .when(!row.keys.is_empty(), |el| {
                        // One template line per key, each with its own copy action.
                        el.child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .child("Keys:")
                                .children(row.keys.iter().map(|key| {
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(tagged(format!("alias-key-{alias}-{key}"), key.clone()))
                                        .children(self.copy_control(
                                            &format!("template-{alias}{suffix}-{key}"),
                                            CopyText::TemplateLine {
                                                key: key.clone(),
                                                alias: alias.clone(),
                                            },
                                            cx,
                                        ))
                                })),
                        )
                    })
                    .when(row.keys.is_empty(), |el| {
                        // No key in the template uses this alias. Offer a line that would.
                        let line = CopyText::TemplateLine {
                            key: key_for(alias),
                            alias: alias.clone(),
                        };
                        el.children(line.text().map(|text| {
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("Template line: {text}"))
                                .children(self.copy_control(
                                    &format!("template-{alias}{suffix}-{}", key_for(alias)),
                                    line,
                                    cx,
                                ))
                        }))
                    })
                    .when_some(bound_to, |el, text| {
                        el.child(
                            tagged(format!("alias-bound-{alias}{suffix}"), text)
                                .text_xs()
                                .text_color(muted),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .when(can_bind, |el| {
                        el.child(tagged(
                            format!("alias-bind-{alias}{suffix}"),
                            Button::new(("alias-bind", index))
                                .small()
                                .label(if row.bound.is_some() { "Change" } else { "Bind" })
                                .disabled(self.state.suspended)
                                .on_click(
                                    cx.listener(move |panel, _, window, cx| panel.open_picker(&picked, window, cx)),
                                ),
                        ))
                    })
                    .when_some(unbind, |el, (binding, name)| {
                        el.child(tagged(
                            format!("alias-unbind-{alias}{suffix}"),
                            Button::new(("alias-unbind", index))
                                .small()
                                .label("Unbind")
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.request_removal(
                                        Action::Unbind {
                                            binding: binding.clone(),
                                            alias: name.clone(),
                                        },
                                        cx,
                                    );
                                })),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn picker_view(&self, key: &ProjectKey, picker: &Picker, cx: &Context<Self>) -> Div {
        let state = &self.state;
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex()
            .gap_3()
            .child(
                tagged("picker-title", format!("Bind alias {}", picker.alias)).font_weight(gpui::FontWeight::SEMIBOLD),
            )
            .child(div().text_xs().text_color(muted).child(format!(
                "{} · environment {}",
                key.path.display(),
                environment_label(key.environment.as_deref())
            )));
        match &picker.entry {
            None => {
                let rows: Vec<AnyElement> = state
                    .matches
                    .iter()
                    .enumerate()
                    .map(|(index, (id, title))| {
                        let (id, name) = (*id, title.clone());
                        let label: SharedString = if title.is_empty() {
                            "(no title)".into()
                        } else {
                            display_text(title).into()
                        };
                        h_flex()
                            .w_full()
                            .p_2()
                            .justify_between()
                            .items_center()
                            .child(div().text_sm().child(label))
                            .child(tagged(
                                format!("picker-entry-{index}"),
                                Button::new(("picker-entry", index))
                                    .small()
                                    .label("Choose")
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        if let Some(picker) = &mut panel.picker {
                                            picker.entry = Some((id, name.clone()));
                                            picker.field = None;
                                        }
                                        cx.emit(Action::Refresh);
                                        cx.notify();
                                    })),
                            ))
                            .into_any_element()
                    })
                    .collect();
                body = body
                    .child(section_title("1. Choose an entry", None, cx))
                    .child(tagged("picker-search", Input::new(&self.search)))
                    .when(rows.is_empty(), |el| {
                        el.child(tagged("picker-no-match", hint("No entry title matches.", cx)))
                    })
                    .when(!rows.is_empty(), |el| el.child(divided(rows, cx)))
                    .when(state.more_matches > 0, |el| {
                        el.child(tagged(
                            "picker-more",
                            hint(
                                format!(
                                    "{} more. Type more of the title to narrow the list.",
                                    state.more_matches
                                ),
                                cx,
                            ),
                        ))
                    });
            }
            Some((_, title)) => {
                body = body.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(icon(Ph::Check).size_4())
                        .child(
                            tagged(
                                "picker-chosen-entry",
                                format!("Entry: \u{201c}{}\u{201d}", display_text(title)),
                            )
                            .text_sm(),
                        )
                        .child(tagged(
                            "picker-entry-clear",
                            Button::new("picker-entry-clear")
                                .small()
                                .ghost()
                                .label("Choose another entry")
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    if let Some(picker) = &mut panel.picker {
                                        picker.entry = None;
                                        picker.field = None;
                                    }
                                    cx.emit(Action::Refresh);
                                    cx.notify();
                                })),
                        )),
                );
                body = body.child(section_title("2. Choose a field", None, cx));
                body = match &state.fields {
                    Some(Ok(fields)) if !fields.is_empty() => {
                        body.child(h_flex().flex_wrap().gap_1().children(fields.iter().enumerate().map(
                            |(index, name)| {
                                let chosen = name.clone();
                                // The outer name counts the fields. The inner one names the field.
                                tagged(
                                    format!("picker-field-{index}"),
                                    choice(
                                        format!("picker-field-{}", slug(name)),
                                        format!("picker-field-selected-{}", slug(name)),
                                        Button::new(("picker-field", index))
                                            .small()
                                            .label(display_text(name))
                                            .on_click(cx.listener(move |panel, _, _, cx| {
                                                if let Some(picker) = &mut panel.picker {
                                                    picker.field = Some(chosen.clone());
                                                }
                                                cx.notify();
                                            })),
                                        picker.field.as_ref() == Some(name),
                                    ),
                                )
                            },
                        )))
                    }
                    Some(Ok(_)) => body.child(tagged(
                        "picker-no-field",
                        hint("This entry has no field that can be bound.", cx),
                    )),
                    Some(Err(reason)) => body.child(tagged(
                        "picker-no-field",
                        hint(format!("This entry cannot be bound: {reason}"), cx),
                    )),
                    None => body,
                };
                body = body.child(section_title("3. Choose a purpose", None, cx)).child(
                    h_flex()
                        .gap_2()
                        .child(choice(
                            "picker-purpose-run",
                            "picker-purpose-selected-run",
                            Button::new("picker-purpose-run")
                                .small()
                                .label("Run command")
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    if let Some(picker) = &mut panel.picker {
                                        picker.workflow = false;
                                    }
                                    cx.notify();
                                })),
                            !picker.workflow,
                        ))
                        .when(key.environment.is_none(), |row| {
                            row.child(choice(
                                "picker-purpose-workflow",
                                "picker-purpose-selected-workflow",
                                Button::new("picker-purpose-workflow")
                                    .small()
                                    .label("Read workflow status")
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        if let Some(picker) = &mut panel.picker {
                                            picker.workflow = true;
                                        }
                                        cx.notify();
                                    })),
                                picker.workflow,
                            ))
                        }),
                );
                if picker.workflow {
                    body = body
                        .child(tagged("picker-owner", Input::new(&self.owner)))
                        .child(tagged("picker-repo", Input::new(&self.repo)))
                        .child(tagged("picker-workflow", Input::new(&self.workflow)));
                }
            }
        }
        let ready = picker.entry.is_some() && picker.field.is_some();
        body.child(
            h_flex()
                .gap_2()
                .child(tagged(
                    "picker-cancel",
                    Button::new("picker-cancel")
                        .small()
                        .label("Cancel")
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.picker = None;
                            cx.notify();
                        })),
                ))
                .child(tagged(
                    "picker-save",
                    Button::new("picker-save")
                        .primary()
                        .small()
                        .label("Save binding")
                        .disabled(!ready || state.suspended)
                        .on_click(cx.listener(|panel, _, _, cx| panel.save_binding(cx))),
                )),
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
