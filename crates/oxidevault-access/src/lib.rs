//! Headless project configuration and local client contracts for OxideVault.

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
