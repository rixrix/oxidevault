//! In-app notifications. Clipboard notices receive display metadata and a countdown, never the value.
//!
//! @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
//! @see docs/specs/230-session-safeguards/design.md [DES-CLIP]

use gpui::{
    Anchor, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Render, SharedString, Styled as _, WeakEntity, Window, div,
};
use gpui_component::button::Button;
use gpui_component::live_region::LiveRegion;
use gpui_component::notification::{Notification, NotificationDelivery, NotificationList};

use crate::session::Session;

// @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
// @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
/// Keep a live region mounted without drawing a second copy of its text or taking up room.
pub(crate) fn announcement(id: impl Into<gpui::ElementId>, message: SharedString) -> LiveRegion {
    LiveRegion::new(id, message)
        .absolute()
        .size(gpui::px(1.))
        .overflow_hidden()
        .text_color(gpui::transparent_black())
}

pub(crate) enum Notice {
    Copy {
        message: SharedString,
        spoken: SharedString,
        generation: u64,
        countdown: Entity<Countdown>,
    },
    CopyEnded,
    Result {
        message: SharedString,
        spoken: Option<&'static str>,
        failed: bool,
    },
}

pub(crate) struct Countdown(pub(crate) u64);

impl Render for Countdown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .debug_selector(|| format!("copy-countdown-{}", self.0))
            .child(format!("Clipboard clears in {}s.", self.0))
    }
}

/// Own these layers so lock and cover can unmount them immediately. The toolkit's window-level
/// clear starts an exit animation, which would leave vault text visible across that boundary.
#[derive(Default)]
pub(crate) struct Notifications {
    copy: Option<Entity<NotificationList>>,
    results: Option<Entity<NotificationList>>,
}

struct ClipboardNotice;
struct ResultNotice;

impl Notifications {
    pub(crate) fn show(
        &mut self,
        notice: &Notice,
        session: WeakEntity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> SharedString {
        match notice {
            Notice::Copy {
                message,
                spoken,
                generation,
                countdown,
            } => {
                let countdown = countdown.clone();
                let generation = *generation;
                let notification = Notification::info(message.clone())
                    .id::<ClipboardNotice>()
                    .placement(Anchor::TopRight)
                    .autohide(false)
                    .content(move |_, _, _| {
                        let session = session.clone();
                        div()
                            .child(countdown.clone())
                            .child(
                                div().debug_selector(|| "copy-clear-now".into()).child(
                                    Button::new("copy-clear-now")
                                        .label("Clear now")
                                        .on_click(move |_, _, cx| {
                                            session
                                                .update(cx, |session, cx| session.finish_copy(generation, cx))
                                                .ok();
                                        }),
                                ),
                            )
                            .into_any_element()
                    });
                Self::push(&mut self.copy, notification, window, cx);
                spoken.clone()
            }
            Notice::CopyEnded => {
                self.copy = None;
                "Clipboard copy ended.".into()
            }
            Notice::Result {
                message,
                spoken,
                failed,
            } => {
                self.result(message.clone(), *failed, None, window, cx);
                spoken.map_or_else(|| message.clone(), SharedString::from)
            }
        }
    }

    pub(crate) fn result(
        &mut self,
        message: SharedString,
        failed: bool,
        selector: Option<&'static str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let notification = match (failed, selector) {
            (true, None) => Notification::error(message),
            (false, None) => Notification::success(message),
            (failed, Some(selector)) => {
                use gpui_component::notification::NotificationType;
                Notification::new()
                    .with_type(if failed {
                        NotificationType::Error
                    } else {
                        NotificationType::Success
                    })
                    .content(move |_, _, _| {
                        div()
                            .debug_selector(move || selector.into())
                            .child(message.clone())
                            .into_any_element()
                    })
            }
        };
        Self::push(
            &mut self.results,
            notification.id::<ResultNotice>().placement(Anchor::BottomRight),
            window,
            cx,
        );
    }

    // @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
    // @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
    fn push(list: &mut Option<Entity<NotificationList>>, notice: Notification, window: &mut Window, cx: &mut App) {
        list.get_or_insert_with(|| cx.new(|cx| NotificationList::new(window, cx)))
            .update(cx, |list, cx| {
                list.push(notice.delivery(NotificationDelivery::InApp), window, cx);
            });
    }

    pub(crate) fn layers(&self) -> impl gpui::IntoElement {
        div()
            .absolute()
            .inset_0()
            .children(self.results.clone())
            .children(self.copy.clone())
    }
}
