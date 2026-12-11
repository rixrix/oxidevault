//! Headless project configuration and local client contracts for OxideVault.

pub mod history;

pub mod template;

#[cfg(target_os = "macos")]
pub mod transport;

pub mod protocol;

#[cfg(target_os = "macos")]
pub mod credential;
