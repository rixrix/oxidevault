//! Git hosts: the list below the projects, the form that adds one, and the facts of a Git
//! credential card.
//!
//! A Git host belongs to the open vault and to no project, so it has its own area. The person
//! types the host, chooses an entry by title and one of its fields by name. No value is shown.
// @see docs/specs/320-approvals/spec.md [FR-6]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/420-git-helper/spec.md [FR-3]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::description_list::DescriptionList;
use gpui_component::input::Input;
use gpui_component::table::TableRow;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};

use super::projects::alias_tag;
use super::{
    Action, Cells, Col, GitForm, Panel, alias_state_text, choice, display_text, slug, table, tagged, use_text,
};
use crate::access::git::{canonical_host, password_field};
use crate::access::{GitHostRow, GitSummary};
use crate::icons::{Ph, icon};
use crate::theme::{card, divided, hint, section_title};

/// The host and what it receives are the long columns.
const COLS: [Col; 4] = [
    Col::flex(130.),
    Col::Flex { min: 130., grow: 2. },
    Col::Fixed(112.),
    Col::Fixed(100.),
];
const HEADS: [(&str, Col); 4] = [("Host", COLS[0]), ("Gives", COLS[1]), ("State", COLS[2]), ("", COLS[3])];

/// What the desktop cannot know about a request, and who gets the value.
const DISCLOSURE: &str =
    "The requester receives the selected field and any stored user name. Any program can ask and keep the result.";
const UNVERIFIED: &str = "OxideVault cannot verify the connection, Git operation or repository.";

/// `Password of “Example Login”`.
pub(super) fn source_text(field: &str, title: Option<&str>) -> String {
    match title {
        Some(title) => format!("{} of \u{201c}{}\u{201d}", display_text(field), display_text(title)),
        None => format!("{} of an entry that is not available", display_text(field)),
    }
}

impl Panel {
    /// The Git hosts of this vault and the form that adds one.
    pub(super) fn git_hosts(&self, cx: &Context<Self>) -> Div {
        let suspended = self.state.suspended;
        let rows: Vec<TableRow> = self
            .state
            .git_hosts
            .iter()
            .enumerate()
            .map(|(index, row)| self.git_host_row(index, row, cx))
            .collect();
        let area = v_flex()
            .gap_2()
            .child(section_title("Git hosts", None, cx))
            .child(tagged(
                "git-hosts-hint",
                hint(
                    "One entry of this vault can answer Git for each HTTPS host. Every request asks you.",
                    cx,
                ),
            ))
            .when(!rows.is_empty(), |el| el.child(table("Git hosts", &HEADS, rows)));
        match &self.git_form {
            Some(form) => area.child(self.git_form_view(form, cx)),
            None => area
                .child(
                    h_flex().child(tagged(
                        "git-host-add",
                        Button::new("git-host-add")
                            .small()
                            .label("Add Git host…")
                            .icon(icon(Ph::Plus))
                            .disabled(suspended)
                            .on_click(cx.listener(|panel, _, window, cx| panel.open_git_form(window, cx))),
                    )),
                )
                .children(self.gate("git-host-add", suspended, "Resume local access to add a Git host.", cx)),
        }
    }

    fn git_host_row(&self, index: usize, row: &GitHostRow, cx: &Context<Self>) -> TableRow {
        let cells = Cells::new(&COLS, "git-hosts", index);
        let (id, host) = (row.id.clone(), row.host.clone());
        TableRow::new()
            .id(("git-host-row", index))
            .child(
                cells.put(
                    self.said(format!("git-host-{index}"), display_text(&row.host))
                        .text_sm(),
                ),
            )
            .child(
                cells.put(
                    self.said(
                        format!("git-host-gives-{index}"),
                        source_text(&row.field, row.title.as_deref()),
                    )
                    .text_xs(),
                ),
            )
            .child(cells.put(tagged(
                format!("git-host-state-{index}-{}", slug(alias_state_text(row.state))),
                alias_tag(row.state),
            )))
            .child(
                cells.put(tagged(
                    format!("git-host-remove-{index}"),
                    Button::new(("git-host-remove", index))
                        .small()
                        .label("Remove…")
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.request_removal(
                                Action::RemoveGitHost {
                                    id: id.clone(),
                                    host: host.clone(),
                                },
                                cx,
                            );
                        })),
                )),
            )
    }

    pub(super) fn open_git_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_form = Some(GitForm {
            entry: None,
            field: "Password".to_owned(),
        });
        for input in [&self.git_host, &self.search] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.git_host.update(cx, |input, cx| input.focus(window, cx));
        self.notice = None;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    fn close_git_form(&mut self, cx: &mut Context<Self>) {
        self.git_form = None;
        cx.emit(Action::Refresh);
        cx.notify();
    }

    /// Why the form cannot be saved yet, or the host, entry and field it would save.
    fn git_choice(&self, form: &GitForm, cx: &gpui::App) -> Result<Action, &'static str> {
        if self.state.suspended {
            return Err("Resume local access to add a Git host.");
        }
        let Some(host) = canonical_host(self.git_host.read(cx).value().trim()) else {
            return Err(
                "Enter the host as Git names it, for example git.example.com or git.example.com:8443, \
                 without https:// or a path.",
            );
        };
        if self.state.git_hosts.iter().any(|row| row.host == host) {
            return Err("This host already has a credential. Remove it first.");
        }
        let Some((entry, _)) = &form.entry else {
            return Err("Choose an entry first.");
        };
        if !matches!(&self.state.fields, Some(Ok(fields)) if fields.contains(&form.field)) {
            return Err("Choose one of the entry's fields first.");
        }
        Ok(Action::AddGitHost {
            host,
            entry: *entry,
            field: form.field.clone(),
        })
    }

    fn save_git_host(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.git_form else { return };
        match self.git_choice(form, cx) {
            Ok(action) => cx.emit(action),
            Err(reason) => self.fail(reason, cx),
        }
    }

    fn git_form_view(&self, form: &GitForm, cx: &Context<Self>) -> Div {
        let saving = self.git_choice(form, cx);
        let summary = match (&saving, &form.entry) {
            (Ok(Action::AddGitHost { host, field, .. }), Some((_, title))) => format!(
                "Git can ask for {} for {}. You decide each time.",
                source_text(field, Some(title)),
                display_text(host)
            ),
            _ => "Without a port, the host matches only requests that name no port.".to_owned(),
        };
        let blocked = saving.is_err();
        let body = v_flex()
            .gap_3()
            .p_3()
            .child(section_title("1 Host", None, cx))
            .child(tagged("git-host-input", Input::new(&self.git_host)))
            .child(section_title("2 Entry", None, cx));
        let body = match &form.entry {
            None => self.git_entries(body, cx),
            Some((_, title)) => body.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(Ph::Check).size_4())
                    .child(
                        self.said(
                            "git-chosen-entry",
                            format!("Entry: \u{201c}{}\u{201d}", display_text(title)),
                        )
                        .text_sm(),
                    )
                    .child(tagged(
                        "git-entry-clear",
                        Button::new("git-entry-clear")
                            .small()
                            .ghost()
                            .label("Choose another entry")
                            .on_click(cx.listener(|panel, _, _, cx| {
                                if let Some(form) = &mut panel.git_form {
                                    form.entry = None;
                                }
                                cx.emit(Action::Refresh);
                                cx.notify();
                            })),
                    )),
            ),
        };
        let body = self.git_fields(body.child(section_title("3 Field", None, cx)), form, cx);
        card(cx).child(
            body.child(self.said("git-summary", summary).text_sm())
                .children(self.gate("git-save", blocked, saving.err().unwrap_or_default(), cx))
                .child(
                    h_flex()
                        .gap_2()
                        .child(tagged(
                            "git-cancel",
                            Button::new("git-cancel")
                                .small()
                                .label("Cancel")
                                .on_click(cx.listener(|panel, _, _, cx| panel.close_git_form(cx))),
                        ))
                        .child(tagged(
                            "git-save",
                            Button::new("git-save")
                                .primary()
                                .small()
                                .label("Save Git host")
                                .disabled(blocked)
                                .on_click(cx.listener(|panel, _, _, cx| panel.save_git_host(cx))),
                        )),
                ),
        )
    }

    /// The search and the entries whose title matches it.
    fn git_entries(&self, body: Div, cx: &Context<Self>) -> Div {
        let state = &self.state;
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
                        format!("git-entry-{index}"),
                        Button::new(("git-entry", index))
                            .small()
                            .label("Choose")
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                if let Some(form) = &mut panel.git_form {
                                    form.entry = Some((id, name.clone()));
                                    form.field = "Password".to_owned();
                                }
                                // The fields on screen are of the entry before this one.
                                panel.state.fields = None;
                                cx.emit(Action::Refresh);
                                cx.notify();
                            })),
                    ))
                    .into_any_element()
            })
            .collect();
        body.child(tagged("git-search", Input::new(&self.search)))
            .when(rows.is_empty(), |el| {
                el.child(tagged("git-no-match", hint("No entry title matches.", cx)))
            })
            .when(!rows.is_empty(), |el| el.child(divided(rows, cx)))
            .when(state.more_matches > 0, |el| {
                el.child(tagged(
                    "git-more",
                    hint(
                        format!(
                            "{} more. Type more of the title to narrow the list.",
                            state.more_matches
                        ),
                        cx,
                    ),
                ))
            })
    }

    /// The fields of the chosen entry that can be a password, by name.
    fn git_fields(&self, body: Div, form: &GitForm, cx: &Context<Self>) -> Div {
        match (&form.entry, &self.state.fields) {
            (None, _) | (Some(_), None) => body.child(hint(
                "Choose an entry first. The user name is sent with the field you choose.",
                cx,
            )),
            (Some(_), Some(Err(reason))) => body.child(tagged(
                "git-no-field",
                hint(format!("This entry cannot be used: {reason}"), cx),
            )),
            (Some(_), Some(Ok(fields))) => {
                let buttons: Vec<Div> = fields
                    .iter()
                    .filter(|name| password_field(name))
                    .enumerate()
                    .map(|(index, name)| {
                        let chosen = name.clone();
                        choice(
                            format!("git-field-{index}"),
                            format!("git-field-selected-{index}"),
                            Button::new(("git-field", index))
                                .small()
                                .label(display_text(name))
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    if let Some(form) = &mut panel.git_form {
                                        form.field.clone_from(&chosen);
                                    }
                                    cx.notify();
                                })),
                            form.field == *name,
                        )
                    })
                    .collect();
                if buttons.is_empty() {
                    body.child(tagged(
                        "git-no-field",
                        hint("This entry has no field that can be used as a password.", cx),
                    ))
                } else {
                    body.child(h_flex().flex_wrap().gap_1().children(buttons))
                }
            }
        }
    }

    /// The facts of a Git credential card. The host and the path come from the requester and
    /// are labelled so. The path is drawn only when the requester sent one.
    pub(super) fn git_facts(&self, git: &GitSummary, cx: &Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let whole =
            |selector: &'static str, text: String| self.said(selector, text).text_sm().min_w_0().whitespace_normal();
        let claimed = |selector: &'static str, text: &str| {
            v_flex()
                .child(whole(selector, display_text(text)))
                .child(
                    self.said(format!("{selector}-from"), "from the requester")
                        .text_xs()
                        .text_color(muted),
                )
                .into_any_element()
        };
        let mut facts = DescriptionList::horizontal()
            .small()
            .columns(1)
            .label_width(px(110.))
            .item("Host", claimed("approval-git-host", &git.host), 1);
        if let Some(path) = &git.path {
            facts = facts.item("Repository", claimed("approval-git-path", path), 1);
        }
        let facts = facts
            .item(
                "Source",
                whole("approval-git-source", source_text(&git.field, Some(&git.entry))).into_any_element(),
                1,
            )
            .item(
                "Requested by",
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .child(whole("approval-recipient", display_text(&git.recipient)))
                    .child(whole("approval-use", use_text(git.pairing_use).to_owned()))
                    .into_any_element(),
                1,
            );
        v_flex()
            .gap_2()
            .child(facts)
            .child(whole("approval-disclosure", DISCLOSURE.to_owned()))
            .child(whole("approval-git-unverified", UNVERIFIED.to_owned()))
    }
}
