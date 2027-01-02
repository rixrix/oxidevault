//! Steps of the project-first local access screen, driven through its controls.
//!
//! Include this beside `access_ui.rs`: `use super::access_ui` resolves to that module.
//!
//! @see docs/specs/310-project-bindings/spec.md [FR-3]
//! @see docs/specs/310-project-bindings/design.md [DES-BIND]

use std::path::Path;

use gpui::VisualTestContext;

use super::access_ui::{click, draw};

/// A selector built at run time. Test selectors live for the whole test process.
pub(crate) fn named(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

/// Whether a control or state text is on screen now.
pub(crate) fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    draw(cx);
    cx.debug_bounds(selector).is_some()
}

/// Choose folders in the folder picker without confirming any of them. The screen then shows
/// the first folder for confirmation and has read nothing from any of them.
#[allow(dead_code, reason = "not every test binary adds a project from the folder picker")]
pub(crate) fn pick_folders(folders: &[&Path], environment: Option<&str>, cx: &mut VisualTestContext) {
    if let Some(name) = environment {
        click("access-environment", cx);
        cx.simulate_input(name);
    }
    click("access-add-project", cx);
    let folders: Vec<_> = folders.iter().map(|folder| folder.to_path_buf()).collect();
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files);
        Some(folders)
    });
    draw(cx);
}

/// Add a folder from the project list with the folder picker and confirm it. The screen
/// then opens the project's alias list.
#[allow(dead_code, reason = "not every test binary adds a project from the folder picker")]
pub(crate) fn add_project(folder: &Path, environment: Option<&str>, cx: &mut VisualTestContext) {
    pick_folders(&[folder], environment, cx);
    assert!(shown("access-add-card", cx), "a chosen folder waits for confirmation");
    click("access-add-confirm", cx);
    draw(cx);
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
/// Bind one alias of the open project: search entry titles, choose the first match, choose
/// a field by name and save with the default purpose.
pub(crate) fn bind(alias: &str, title: &str, field: &str, cx: &mut VisualTestContext) {
    click(named(format!("alias-bind-{alias}")), cx);
    click("picker-search", cx);
    cx.simulate_input(title);
    click("picker-entry-0", cx);
    let field: String = field
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    click(named(format!("picker-field-{field}")), cx);
    click("picker-save", cx);
    assert!(!shown("picker-save", cx), "saving returns to the alias list");
}

/// Click a revoke, unbind or remove control and confirm the dialog it opens.
#[allow(dead_code, reason = "not every test binary removes something")]
pub(crate) fn confirm(selector: &'static str, cx: &mut VisualTestContext) {
    click(selector, cx);
    assert!(shown("access-confirm", cx), "{selector} asks before acting");
    click("access-confirm-ok", cx);
    assert!(!shown("access-confirm", cx));
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Answer the visible run card with **Allow for…**: open it, choose `lifetime` (the selector of
/// one of its options, such as `access-lifetime-15m`), tick **Keep working after the vault
/// locks** when `keep`, and confirm. Every step is a click on the real control.
#[allow(dead_code, reason = "not every test binary approves for a time")]
pub(crate) fn allow_for(lifetime: &'static str, keep: bool, cx: &mut VisualTestContext) {
    click("access-allow-for", cx);
    click(lifetime, cx);
    if keep {
        click("access-keep", cx);
    }
    click("access-allow-for-confirm", cx);
}
