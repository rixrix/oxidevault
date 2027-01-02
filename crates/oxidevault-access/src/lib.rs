// OxideVault · rixrix/oxidevault · OVLT-4F564C54
//! Headless project configuration and local client contracts for OxideVault.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]

#[cfg(target_os = "macos")]
pub mod account;

pub mod build_id;

pub mod encoding;

pub mod history;

pub mod hooks;

pub mod matchers;

pub mod template;

#[cfg(target_os = "macos")]
pub mod transport;

pub mod protocol;

pub mod status;

#[cfg(target_os = "macos")]
pub mod credential;

pub mod sanitize;
pub mod view;

#[cfg(target_os = "macos")]
pub mod terminal_client;
