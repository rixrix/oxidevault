//! Middle pane: search field and the virtualised entry list.
//!
//! Rows have a fixed height so `uniform_list` only builds the visible ones (smooth with 5,000
//! entries). Up/down move the selection; empty states cover "nothing here" and "no matches".
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10] [FR-11] [NFR-5] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, ScrollStrategy, StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle,
    Window, div, px, uniform_list,
};
use gpui_component::Disableable as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::SearchScope;

use crate::dialogs::Prompt;
use crate::icons::Ph;
use crate::session::{EditorRequest, Session};
use crate::theme::{icon_sm, icon_tile};

const ROW_HEIGHT: f32 = 56.;

/// Context menu of an entry row.
fn entry_menu(
    menu: gpui_component::menu::PopupMenu,
    session: &Entity<Session>,
    id: oxidevault_core::EntryId,
    in_bin: bool,
    writable: bool,
) -> gpui_component::menu::PopupMenu {
    let item = |label: &'static str, f: fn(&mut Session, oxidevault_core::EntryId, &mut Context<Session>)| {
        let session = session.clone();
        PopupMenuItem::new(label)
            .disabled(!writable)
            .on_click(move |_, _, cx| session.update(cx, |s, cx| f(s, id, cx)))
    };
    if in_bin {
        return menu
            .item(item("Restore", super::session::Session::restore_entry))
            .separator()
            .item(item("Delete permanently…", super::session::Session::delete_entry).danger());
    }
    menu.item(item("Edit", |s, id, cx| {
        s.select(Some(id), cx);
        s.request_editor(EditorRequest::Edit, cx);
    }))
    .item(item("Duplicate", super::session::Session::duplicate_entry))
    .item(item("Move to group…", |s, id, cx| {
        s.set_prompt(Some(Prompt::MoveEntry { id }), cx);
    }))
    .separator()
    .item(item("Delete", super::session::Session::delete_entry).danger())
}

pub struct EntryList {
    session: Entity<Session>,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
}

impl EntryList {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search title, user, URL, tag, group"));
        cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = search.read(cx).value().to_string();
                this.session.update(cx, |s, cx| s.set_query(query, cx));
            }
        })
        .detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self {
            session,
            search,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Move the selection by `delta` rows (clamped); with nothing selected, down picks the first.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (len, current) = {
            let s = self.session.read(cx);
            (
                s.results.len(),
                s.selected.and_then(|id| s.results.iter().position(|e| e.id == id)),
            )
        };
        if len == 0 {
            return;
        }
        let next = match current {
            Some(i) => (i as isize + delta).clamp(0, len as isize - 1) as usize,
            None => 0,
        };
        let id = self.session.read(cx).results[next].id;
        self.session.update(cx, |s, cx| s.select(Some(id), cx));
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    fn empty_message(&self, cx: &Context<Self>) -> &'static str {
        let s = self.session.read(cx);
        if !s.query.is_empty() {
            "No entries match your search."
        } else if s.scope == SearchScope::RecycleBin {
            "The recycle bin is empty."
        } else {
            "No entries here yet."
        }
    }
}

impl Render for EntryList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.session.read(cx).results.len();
        let writable = self.session.read(cx).is_writable();
        let theme = cx.theme();
        let (muted_fg, accent, accent_fg, hover, border, primary) = (
            theme.muted_foreground,
            theme.accent,
            theme.accent_foreground,
            theme.muted,
            theme.border,
            theme.primary,
        );

        let body = if count == 0 {
            let searching = !self.session.read(cx).query.is_empty();
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .px_4()
                .text_sm()
                .text_color(muted_fg)
                .child(icon_tile(
                    if searching { Ph::MagnifyingGlass } else { Ph::Key },
                    44.,
                    cx,
                ))
                .child(self.empty_message(cx))
                .into_any_element()
        } else {
            let session = self.session.clone();
            uniform_list("entries", count, move |range, _window, cx| {
                let s = session.read(cx);
                let selected = s.selected;
                let (in_bin, writable) = (s.scope == SearchScope::RecycleBin, s.is_writable());
                range
                    .filter_map(|i| s.results.get(i).map(|e| (i, e)))
                    .map(|(i, e)| {
                        let id = e.id;
                        let is_sel = selected == Some(id);
                        let title = if e.title.is_empty() {
                            "(untitled)".to_string()
                        } else {
                            e.title.clone()
                        };
                        let group = e.group_path.join(" / ");
                        let sub = match (e.username.is_empty(), group.is_empty()) {
                            (false, false) => format!("{} · {}", e.username, group),
                            (false, true) => e.username.clone(),
                            (true, _) => group,
                        };
                        let session = session.clone();
                        div()
                            .id(ElementId::NamedInteger("entry".into(), i as u64))
                            .h(px(ROW_HEIGHT))
                            .w_full()
                            .px_1()
                            .py_px()
                            .child(
                                h_flex()
                                    .size_full()
                                    .px_2()
                                    .gap_2p5()
                                    .items_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .when(is_sel, move |el| el.bg(accent).text_color(accent_fg))
                                    .when(!is_sel, move |el| el.hover(move |s| s.bg(hover)))
                                    .child(icon_sm(Ph::Key, if is_sel { primary } else { muted_fg }))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_px()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_color(muted_fg)
                                                    .child(sub),
                                            ),
                                    ),
                            )
                            .on_click({
                                let session = session.clone();
                                move |_, _, cx| {
                                    session.update(cx, |s, cx| s.select(Some(id), cx));
                                }
                            })
                            .context_menu(move |menu, _, _| entry_menu(menu, &session, id, in_bin, writable))
                    })
                    .collect()
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };

        v_flex()
            .id("entry-list")
            .size_full()
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                    "down" => {
                        this.step(1, cx);
                        cx.stop_propagation();
                    }
                    "up" => {
                        this.step(-1, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }),
            )
            .child(
                div()
                    .p_2()
                    .child(Input::new(&self.search).prefix(icon_sm(Ph::MagnifyingGlass, muted_fg))),
            )
            .child(div().px_3().pb_1().text_xs().text_color(muted_fg).child(match count {
                1 => "1 entry".to_string(),
                n => format!("{n} entries"),
            }))
            .child(body)
            .child(
                h_flex().p_2().border_t_1().border_color(border).items_center().child(
                    Button::new("new-entry")
                        .ghost()
                        .small()
                        .icon(crate::icons::icon(Ph::Plus))
                        .label("New entry  ⌘N")
                        .disabled(!writable)
                        .on_click({
                            let session = self.session.clone();
                            move |_, _, cx| session.update(cx, |s, cx| s.request_editor(EditorRequest::New, cx))
                        }),
                ),
            )
    }
}
