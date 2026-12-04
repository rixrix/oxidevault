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
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, v_flex};
use oxidevault_core::SearchScope;

use crate::session::Session;

const ROW_HEIGHT: f32 = 52.;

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
        Self { session, search, scroll: UniformListScrollHandle::new() }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Move the selection by `delta` rows (clamped); with nothing selected, down picks the first.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (len, current) = {
            let s = self.session.read(cx);
            (s.results.len(), s.selected.and_then(|id| s.results.iter().position(|e| e.id == id)))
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
        let theme = cx.theme();
        let (muted_fg, accent, accent_fg, hover, border) =
            (theme.muted_foreground, theme.accent, theme.accent_foreground, theme.muted, theme.border);

        let body = if count == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .text_sm()
                .text_color(muted_fg)
                .child(self.empty_message(cx))
                .into_any_element()
        } else {
            let session = self.session.clone();
            uniform_list("entries", count, move |range, _window, cx| {
                let s = session.read(cx);
                let selected = s.selected;
                range
                    .filter_map(|i| s.results.get(i).map(|e| (i, e)))
                    .map(|(i, e)| {
                        let id = e.id;
                        let is_sel = selected == Some(id);
                        let title = if e.title.is_empty() { "(untitled)".to_string() } else { e.title.clone() };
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
                            .px_3()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .border_b_1()
                            .border_color(border)
                            .cursor_pointer()
                            .when(is_sel, move |el| el.bg(accent).text_color(accent_fg))
                            .when(!is_sel, move |el| el.hover(move |s| s.bg(hover)))
                            .child(div().text_sm().overflow_hidden().whitespace_nowrap().child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .when(!is_sel, move |d| d.text_color(muted_fg))
                                    .child(sub),
                            )
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.select(Some(id), cx));
                            })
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                "down" => {
                    this.step(1, cx);
                    cx.stop_propagation();
                }
                "up" => {
                    this.step(-1, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .child(div().p_2().child(Input::new(&self.search)))
            .child(div().px_3().pb_1().text_xs().text_color(muted_fg).child(match count {
                1 => "1 entry".to_string(),
                n => format!("{n} entries"),
            }))
            .child(body)
    }
}
