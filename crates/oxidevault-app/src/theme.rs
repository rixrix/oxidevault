//! Appearance: follow the system light/dark setting.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-11]

use gpui::{App, Window};
use gpui_component::Theme;

pub fn init(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}
