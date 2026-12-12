//! The bind panel: one alias of the open project, in three labelled steps.
//!
//! 1 **Entry**, 2 **Field**, 3 **Use**, then one line that says what the key will receive and
//! the two actions. Fields list names only. A suggestion offers the entry and field the same
//! alias name already has in another project of the vault. Using it fills the steps and
//! nothing more: no binding exists until the person chooses **Save binding**.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-17] [DES-SCREENS] [DES-MULTI]

use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};

use super::{Action, Panel, Picker, ProjectName, choice, display_text, environment_label, slug, tagged};
use crate::access::ProjectKey;
use crate::icons::{Ph, icon};
use crate::theme::{divided, hint, section_title};

impl Panel {
    /// A step title, named for tests and recorded with its text.
    fn step(&self, name: &str, text: &str, cx: &Context<Self>) -> Div {
        self.note(format!("picker-step-{name}"), text);
        tagged(format!("picker-step-{name}"), section_title(text.to_owned(), None, cx))
    }

    /// What the key or keys of this alias will receive, in one line.
    fn bind_summary(&self, picker: &Picker, cx: &Context<Self>) -> String {
        let keys: Vec<&str> = self
            .state
            .opened
            .iter()
            .flat_map(|aliases| &aliases.rows)
            .filter(|row| row.alias == picker.alias)
            .flat_map(|row| row.keys.iter().map(String::as_str))
            .collect();
        let receiver = if keys.is_empty() {
            format!("Alias {}", picker.alias)
        } else {
            keys.join(", ")
        };
        match (&picker.entry, &picker.field) {
            (Some((_, title)), Some(field)) if picker.workflow => format!(
                "The workflow status read of {}/{} will use {} of \u{201c}{}\u{201d}.",
                display_text(self.owner.read(cx).value().as_ref()),
                display_text(self.repo.read(cx).value().as_ref()),
                display_text(field),
                display_text(title)
            ),
            (Some((_, title)), Some(field)) => format!(
                "{receiver} will receive {} of \u{201c}{}\u{201d}.",
                display_text(field),
                display_text(title)
            ),
            _ => format!("Choose an entry and one of its fields to see what {receiver} will receive."),
        }
    }

    pub(super) fn picker_view(&self, key: &ProjectKey, picker: &Picker, cx: &Context<Self>) -> Div {
        let state = &self.state;
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex()
            .gap_3()
            .child(
                tagged("picker-title", format!("Bind alias {}", picker.alias)).font_weight(gpui::FontWeight::SEMIBOLD),
            )
            .child(div().text_xs().text_color(muted).child(format!(
                "{} · environment {}",
                ProjectName::new(&key.path, self.home()).full,
                environment_label(key.environment.as_deref())
            )))
            .child(self.step("entry", "1 Entry", cx));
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
                    })
                    .children(self.suggestion_line(picker, cx));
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
            }
        }
        body = body.child(self.step("field", "2 Field", cx));
        body = match (&picker.entry, &state.fields) {
            (None, _) | (Some(_), None) => body.child(tagged(
                "picker-field-hint",
                hint("Choose an entry first. Its fields are listed here by name.", cx),
            )),
            (Some(_), Some(Ok(fields))) if !fields.is_empty() => {
                body.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(fields.iter().enumerate().map(|(index, name)| {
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
                        })),
                )
            }
            (Some(_), Some(Ok(_))) => body.child(tagged(
                "picker-no-field",
                hint("This entry has no field that can be bound.", cx),
            )),
            (Some(_), Some(Err(reason))) => body.child(tagged(
                "picker-no-field",
                hint(format!("This entry cannot be bound: {reason}"), cx),
            )),
        };
        body = body.child(self.step("use", "3 Use", cx)).child(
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
        let summary = self.bind_summary(picker, cx);
        let ready = picker.entry.is_some() && picker.field.is_some();
        let save_reason = if state.suspended {
            "Resume local access to save a binding."
        } else if picker.entry.is_none() {
            "Choose an entry first."
        } else {
            "Choose one of the entry's fields first."
        };
        body.child(self.said("picker-summary", summary).text_sm())
            .children(self.gate("picker-save", !ready || state.suspended, save_reason, cx))
            .child(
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

    /// The line that offers the entry and field of the same alias in another project. It
    /// fills the steps when the person chooses it. It saves nothing.
    fn suggestion_line(&self, picker: &Picker, cx: &Context<Self>) -> Option<Div> {
        let suggestion = self.state.suggestion.as_ref()?;
        let project = ProjectName::new(&suggestion.project.path, self.home()).name;
        let text = format!(
            "Suggested: \u{201c}{}\u{201d} ({}) is bound to {} in {project}.",
            display_text(&suggestion.title),
            display_text(&suggestion.field),
            picker.alias
        );
        let (entry, title, field) = (suggestion.entry, suggestion.title.clone(), suggestion.field.clone());
        Some(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(
                    self.said("picker-suggestion", text)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(tagged(
                    "picker-suggestion-use",
                    Button::new("picker-suggestion-use")
                        .small()
                        .label("Use suggestion")
                        .tooltip("Fill the steps below. Nothing is saved until you choose Save binding.")
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            if let Some(picker) = &mut panel.picker {
                                picker.entry = Some((entry, title.clone()));
                                picker.field = Some(field.clone());
                            }
                            cx.emit(Action::Refresh);
                            cx.notify();
                        })),
                )),
        )
    }
}
