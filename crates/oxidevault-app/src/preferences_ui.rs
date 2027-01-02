//! App preference controls and persistence for the Preferences screen.
//!
//! @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
//! @see docs/specs/220-preferences/design.md [DES-WRITE]
//! @see docs/specs/220-preferences/spec.md [FR-3] [FR-5]
//! @see docs/specs/220-preferences/design.md [DES-LAYOUT]

use gpui::prelude::FluentBuilder as _;
use gpui::{Context, Div, InteractiveElement as _, ParentElement as _, Styled as _, Window, div};
use gpui_component::button::Button;
use gpui_component::switch::Switch;
use gpui_component::{Disableable as _, Selectable as _, Sizable as _, h_flex};

use crate::dialogs::Dialogs;
use crate::prefs::{Appearance, CLIPBOARD_SECONDS, IDLE_MINUTES};
use crate::session::Session;
use crate::theme::hint;

// @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
// @see docs/specs/220-preferences/design.md [DES-WRITE]
pub(crate) fn controls(
    body: Div,
    session: &Session,
    folder_choice: Option<bool>,
    first: &gpui::FocusHandle,
    cx: &Context<Dialogs>,
) -> Div {
    let prefs = crate::prefs::Prefs::load();
    body.child("Appearance")
        .child(h_flex().gap_1().children(Appearance::ALL.map(|appearance| {
            div()
                .debug_selector(move || format!("appearance-{}", appearance.key()))
                .child(
                    Button::new(gpui::SharedString::from(format!("appearance-{}", appearance.key())))
                        .small()
                        .when(appearance == Appearance::System, |button| button.track_focus(first))
                        .selected(appearance == prefs.appearance)
                        .label(appearance.label())
                        .on_click(cx.listener(move |dialog, _, window, cx| {
                            dialog.save_preferences(|prefs| prefs.appearance = appearance, window, cx);
                        })),
                )
        })))
        .child(
            h_flex().gap_2().items_center().child("Folders").children(
                [
                    (false, "Expanded", "folders-expanded"),
                    (true, "Collapsed", "folders-collapsed"),
                ]
                .map(|(collapsed, label, id)| {
                    div().debug_selector(move || id.into()).child(
                        Button::new(id)
                            .small()
                            .label(label)
                            .selected(folder_choice.unwrap_or(prefs.folders_collapsed) == collapsed)
                            .on_click(cx.listener(move |dialog, _, _, cx| {
                                dialog.folder_choice = (collapsed != prefs.folders_collapsed).then_some(collapsed);
                                cx.notify();
                            })),
                    )
                }),
            ),
        )
        .child(hint("Applies next time you open a vault.", cx))
        .child("Lock after inactivity")
        .child(h_flex().gap_1().children(IDLE_MINUTES.map(|minutes| {
            div().debug_selector(move || format!("idle-{minutes}")).child(
                Button::new(("idle-minutes", minutes))
                    .small()
                    .selected(minutes == session.idle_minutes)
                    .label(format!("{minutes} min"))
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.save_preferences(|prefs| prefs.idle_minutes = minutes, window, cx);
                    })),
            )
        })))
        .child(hint(
            "If you have unsaved changes, the app hides them until you unlock it.",
            cx,
        ))
        .child("Clear copied secrets after")
        .child(h_flex().gap_1().children(CLIPBOARD_SECONDS.map(|seconds| {
            div().debug_selector(move || format!("clipboard-{seconds}")).child(
                Button::new(("clipboard-seconds", seconds))
                    .small()
                    .selected(seconds == session.clipboard_seconds)
                    .label(format!("{seconds} s"))
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.save_preferences(|prefs| prefs.clipboard_seconds = seconds, window, cx);
                    })),
            )
        })))
        .child(hint("Applies the next time you copy a secret.", cx))
        .child(
            div().debug_selector(|| "preferences-auto-save".into()).child(
                Switch::new("auto-save")
                    .checked(session.auto_save)
                    .disabled(!session.is_writable())
                    .label("Auto-save")
                    .on_click(cx.listener(|dialog, on: &bool, window, cx| {
                        dialog.save_preferences(|prefs| prefs.auto_save = *on, window, cx);
                    })),
            ),
        )
        .child(
            div().debug_selector(|| "preferences-backup".into()).child(
                Switch::new("settings-backup")
                    .checked(prefs.backup_before_save)
                    .label("Keep an encrypted backup when saving")
                    .on_click(cx.listener(|dialog, on: &bool, window: &mut Window, cx| {
                        dialog.save_preferences(|prefs| prefs.backup_before_save = *on, window, cx);
                    })),
            ),
        )
}
