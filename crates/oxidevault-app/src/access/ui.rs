//! Attended controls for the unlocked desktop. Only metadata reaches this view.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [DES-SESSION]

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::button::Button;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_access::protocol::Role;
use oxidevault_core::EntryId;

use super::{ApprovalId, BindingPurpose, PromptSummary};

pub(crate) enum Action {
    Back,
    RegisterBrowser(bool),
    Enable,
    Disable,
    Resume,
    Pair(Role, String),
    Decide {
        id: ApprovalId,
        allow: bool,
        login: Option<EntryId>,
    },
    Bind {
        project: PathBuf,
        alias: String,
        entry: EntryId,
        field: String,
        purpose: BindingPurpose,
    },
    Revoke(String),
}

pub(crate) struct ViewState {
    pub enabled: bool,
    pub suspended: bool,
    pub pending: Option<PromptSummary>,
    pub pairing_code: Option<String>,
    pub records: Vec<(String, String)>,
    pub history: Vec<String>,
}

/// Session selection at the moment the user opens this page.
pub(crate) struct Selected {
    pub id: EntryId,
    pub title: String,
    pub fields: Vec<String>,
}

pub(crate) struct Panel {
    pub focus: FocusHandle,
    pub state: ViewState,
    pub notice: Option<String>,
    selected: Option<Selected>,
    project: Option<PathBuf>,
    field: Option<String>,
    alias: Entity<InputState>,
    workflow_mode: bool,
    pair_label: Entity<InputState>,
    owner: Entity<InputState>,
    repo: Entity<InputState>,
    workflow: Entity<InputState>,
    login: Option<(ApprovalId, EntryId)>,
}

impl EventEmitter<Action> for Panel {}

impl Panel {
    pub(crate) fn new(
        state: ViewState,
        selected: Option<Selected>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        Self {
            alias: input("Project alias"),
            pair_label: input("Client label (optional)"),
            owner: input("Repository owner"),
            repo: input("Repository name"),
            workflow: input("Workflow file name"),
            focus: cx.focus_handle(),
            state,
            notice: None,
            selected,
            project: None,
            field: None,
            workflow_mode: false,
            login: None,
        }
    }

    fn start_pair(&mut self, role: Role, cx: &mut Context<Self>) {
        let label = self.pair_label.read(cx).value().to_string();
        if label.chars().count() > 64 || label.chars().any(char::is_control) {
            self.notice = Some("Use at most 64 printable characters for the client label.".to_owned());
            cx.notify();
            return;
        }
        cx.emit(Action::Pair(role, label));
    }

    fn choose_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose project folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else { return };
            let Some(path) = paths.pop() else { return };
            this.update(cx, |panel, cx| {
                panel.project = Some(path);
                panel.notice = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn bind(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(selected), Some(field)) = (&self.project, &self.selected, &self.field) else {
            self.notice = Some("Choose a project folder and an entry field.".into());
            cx.notify();
            return;
        };
        let alias = self.alias.read(cx).value().to_string();
        if alias.is_empty() {
            self.notice = Some("Enter the alias declared by this project.".into());
            cx.notify();
            return;
        }
        let purpose = if self.workflow_mode {
            BindingPurpose::Workflow {
                owner: self.owner.read(cx).value().to_string(),
                repo: self.repo.read(cx).value().to_string(),
                workflow: self.workflow.read(cx).value().to_string(),
            }
        } else {
            BindingPurpose::Run
        };
        cx.emit(Action::Bind {
            project: project.clone(),
            alias,
            entry: selected.id,
            field: field.clone(),
            purpose,
        });
    }

    fn pending(&self, request: &PromptSummary, cx: &Context<Self>) -> gpui::Div {
        let id = request.id;
        let selected = self
            .login
            .filter(|(request_id, _)| *request_id == id)
            .map(|(_, entry)| entry);
        let may_allow = request.choices.is_empty()
            || selected.is_some_and(|entry| request.choices.iter().any(|(choice, _)| *choice == entry));
        v_flex()
            .gap_2()
            .p_3()
            .border_1()
            .rounded_md()
            .border_color(cx.theme().border)
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(request.heading.clone()),
            )
            .children(request.details.iter().map(|text| div().text_sm().child(text.clone())))
            .children(request.choices.iter().enumerate().map(|(index, (entry, title))| {
                let entry = *entry;
                div().debug_selector(move || format!("access-login-{index}")).child(
                    Button::new(("choose-login", index))
                        .small()
                        .label(title.clone())
                        .selected(selected == Some(entry))
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.login = Some((id, entry));
                            cx.notify();
                        })),
                )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().debug_selector(|| "access-deny".into()).child(
                            Button::new("access-deny")
                                .label("Deny")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(Action::Decide {
                                        id,
                                        allow: false,
                                        login: None,
                                    });
                                })),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "access-allow".into()).child(
                            Button::new("access-allow")
                                .label("Allow once")
                                .disabled(!may_allow)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(Action::Decide {
                                        id,
                                        allow: true,
                                        login: selected,
                                    });
                                })),
                        ),
                    ),
            )
    }

    fn binding(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let Some(selected) = &self.selected else {
            return div()
                .text_sm()
                .child("Select an entry in the vault, then open Local access to create a binding.")
                .into_any_element();
        };
        v_flex()
            .gap_2()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Project binding"))
            .child(div().text_sm().child(format!("Entry: {}", selected.title)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().debug_selector(|| "access-project".into()).child(
                            Button::new("choose-project")
                                .small()
                                .label("Choose project folder…")
                                .on_click(cx.listener(|panel, _, window, cx| panel.choose_project(window, cx))),
                        ),
                    )
                    .when_some(self.project.as_ref(), |row, path| {
                        row.child(div().text_xs().child(path.display().to_string()))
                    }),
            )
            .child(
                div()
                    .debug_selector(|| "access-alias".into())
                    .child(Input::new(&self.alias)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(selected.fields.iter().enumerate().map(|(index, name)| {
                        let name = name.clone();
                        let name_is_password = name == "Password";
                        div()
                            .debug_selector(move || {
                                if name_is_password {
                                    "access-password".into()
                                } else {
                                    format!("access-field-{index}")
                                }
                            })
                            .child(
                                Button::new(("bind-field", index))
                                    .small()
                                    .label(name.clone())
                                    .selected(self.field.as_ref() == Some(&name))
                                    .on_click(cx.listener(move |panel, _, _, cx| {
                                        panel.field = Some(name.clone());
                                        cx.notify();
                                    })),
                            )
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("purpose-run")
                            .small()
                            .label("Run command")
                            .selected(!self.workflow_mode)
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.workflow_mode = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("purpose-workflow")
                            .small()
                            .label("Read workflow status")
                            .selected(self.workflow_mode)
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.workflow_mode = true;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.workflow_mode, |form| {
                form.child(Input::new(&self.owner))
                    .child(Input::new(&self.repo))
                    .child(Input::new(&self.workflow))
            })
            .child(
                div()
                    .self_start()
                    .debug_selector(|| "access-save-binding".into())
                    .child(
                        Button::new("save-binding")
                            .small()
                            .label("Save binding")
                            .on_click(cx.listener(|panel, _, _, cx| panel.bind(cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.state;
        let border = cx.theme().border;
        let status = if !state.enabled {
            "Off for this vault"
        } else if state.suspended {
            "Suspended"
        } else {
            "Enabled for this vault"
        };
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
            .child(
                div().debug_selector(|| "access-back".into()).child(
                    Button::new("access-back")
                        .small()
                        .label("Back to vault")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Back))),
                ),
            );
        let mut content = v_flex()
            .gap_4()
            .p_4()
            .w_full()
            .max_w(px(720.))
            .child(heading)
            .child(div().text_sm().child(status))
            .when_some(self.notice.as_ref(), |el, note| {
                el.child(div().text_sm().child(note.clone()))
            });
        content = content.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("register-browser")
                        .small()
                        .label("Register or repair Chrome host")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::RegisterBrowser(true)))),
                )
                .child(
                    Button::new("unregister-browser")
                        .small()
                        .label("Remove Chrome registration")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::RegisterBrowser(false)))),
                ),
        );
        if state.enabled {
            if !state.suspended {
                content = content.child(
                    div()
                        .debug_selector(|| "access-pair-label".into())
                        .child(Input::new(&self.pair_label)),
                );
            }
            content = content.child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(state.suspended, |row| {
                        row.child(
                            div().debug_selector(|| "access-resume".into()).child(
                                Button::new("access-resume")
                                    .label("Resume local access")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Resume))),
                            ),
                        )
                    })
                    .child(
                        div().debug_selector(|| "access-disable".into()).child(
                            Button::new("access-disable")
                                .small()
                                .label("Turn off")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Disable))),
                        ),
                    )
                    .when(!state.suspended, |row| {
                        row.child(
                            div().debug_selector(|| "access-pair-terminal".into()).child(
                                Button::new("pair-terminal")
                                    .small()
                                    .label("Pair terminal")
                                    .on_click(cx.listener(|panel, _, _, cx| panel.start_pair(Role::Terminal, cx))),
                            ),
                        )
                        .child(
                            div().debug_selector(|| "access-pair-browser".into()).child(
                                Button::new("pair-browser")
                                    .small()
                                    .label("Pair browser")
                                    .on_click(cx.listener(|panel, _, _, cx| panel.start_pair(Role::Browser, cx))),
                            ),
                        )
                    }),
            );
            if let Some(code) = &state.pairing_code {
                content = content.child(
                    div()
                        .debug_selector(|| "pairing-code".into())
                        .child(format!("Pairing code: {code}")),
                );
            }
            if let Some(pending) = state.pending.as_ref() {
                content = content.child(self.pending(pending, cx));
            }
            if !state.suspended {
                content = content.child(self.binding(cx));
            }
            if !state.records.is_empty() {
                content = content
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Paired clients and bindings"),
                    )
                    .children(state.records.iter().enumerate().map(|(i, (id, label))| {
                        let id = id.clone();
                        h_flex()
                            .gap_2()
                            .justify_between()
                            .child(div().text_sm().child(label.clone()))
                            .child(
                                div().debug_selector(move || format!("access-revoke-{i}")).child(
                                    Button::new(("revoke", i))
                                        .small()
                                        .label("Revoke")
                                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::Revoke(id.clone())))),
                                ),
                            )
                    }));
            }
            if !state.history.is_empty() {
                content = content
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Recent activity"))
                    .children(state.history.iter().map(|s| div().text_xs().child(s.clone())));
            }
        } else {
            content =
                content
                    .child(div().text_sm().child(
                        "Let paired local clients request credentials or an operation. Review each request here.",
                    ))
                    .child(
                        div().self_start().debug_selector(|| "access-enable".into()).child(
                            Button::new("access-enable")
                                .label("Enable local access")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Enable))),
                        ),
                    );
        }
        div()
            .id("local-access-panel")
            .debug_selector(|| "local-access-panel".into())
            .size_full()
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|panel, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    if let Some(pending) = &panel.state.pending {
                        cx.emit(Action::Decide {
                            id: pending.id,
                            allow: false,
                            login: None,
                        });
                    } else {
                        cx.emit(Action::Back);
                    }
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
            )
    }
}
