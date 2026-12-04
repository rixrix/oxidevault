//! Middle pane: search field and the entry list.
//!
//! Phase 0 port of the Sprint 1 list. Virtual scrolling, keyboard navigation and empty states
//! arrive with task 4.2.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10] [FR-11] [DES-UI]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, v_flex};

use crate::session::Session;

pub struct EntryList {
    session: Entity<Session>,
    search: Entity<InputState>,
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
        Self { session, search }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }
}

impl Render for EntryList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let selected = session.selected;
        let count = session.results.len();
        let rows: Vec<_> = session
            .results
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let id = e.id;
                let title = if e.title.is_empty() { "(untitled)".to_string() } else { e.title.clone() };
                let group = e.group_path.join(" / ");
                v_flex()
                    .id(ElementId::NamedInteger("entry".into(), i as u64))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .when(selected == Some(id), |el| el.bg(cx.theme().accent))
                    .hover(|s| s.bg(cx.theme().muted))
                    .child(div().child(title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{}  {}", e.username, group)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.update(cx, |s, cx| s.select(Some(id), cx));
                    }))
            })
            .collect();

        v_flex()
            .size_full()
            .child(div().p_2().child(Input::new(&self.search)))
            .child(div().px_3().text_xs().text_color(cx.theme().muted_foreground).child(format!("{count} entries")))
            .child(v_flex().id("entries").flex_1().min_h_0().overflow_y_scroll().children(rows))
    }
}
