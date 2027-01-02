// OxideVault · rixrix/oxidevault · OVLT-4F564C54
//! OxideVault desktop app (GPUI).
//!
//! All vault access goes through `oxidevault_core::VaultService` via [`session::Session`];
//! this crate never touches the KDBX library directly.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-OVR]

#![cfg_attr(not(test), deny(clippy::expect_used, clippy::panic))]

pub mod actions;
pub mod app;
pub mod cover;
pub mod dialogs;
pub mod entry_detail;
pub mod entry_editor;
pub mod entry_list;
pub mod generator;
pub mod generator_ui;
mod health_ui;
pub mod icons;
pub mod idle;
pub mod import_ui;
pub mod key_form;
mod notify_ui;
pub mod palette;
mod preferences_ui;
pub mod prefs;
pub mod session;
pub mod settings_ui;
pub mod shell;
pub mod sidebar;
pub mod theme;
pub mod unlock;

#[cfg(target_os = "macos")]
pub(crate) mod access;

#[cfg(all(test, target_os = "macos"))]
extern crate self as oxidevault_app;
