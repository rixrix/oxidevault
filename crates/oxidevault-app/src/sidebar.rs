//! Left pane: scopes (all entries, groups, tags, recycle bin).
//!
//! Phase 0 placeholder: shows the "All entries" scope and any tags the core reports.
//! The group tree, counts and recycle bin arrive with task 4.1.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-10] [DES-UI]

use gpui::{Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use gpui_component::{ActiveTheme as _, v_flex};

use crate::session::Session;

pub struct Sidebar {
    session: Entity<Session>,
}

impl Sidebar {
    pub fn new(session: Entity<Session>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self { session }
    }
}

impl Render for Sidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let heading = |text: &'static str| div().pt_3().text_xs().text_color(cx.theme().muted_foreground).child(text);
        v_flex()
            .size_full()
            .p_3()
            .gap_1()
            .child(div().child(format!("All entries  {}", session.results.len())))
            .children((!session.tags.is_empty()).then(|| heading("TAGS")))
            .children(session.tags.iter().map(|tag| div().text_sm().child(format!("# {tag}"))))
    }
}
