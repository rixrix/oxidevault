---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:18.000Z"
updated_at: "2027-01-02T02:14:18.000Z"
tags: ["220-preferences"]
spec: spec.md
---

# Application preferences — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Application profile

<!-- @see spec.md [FR-1] [FR-2] [FR-5] [NFR-1] -->

[Prefs](../../../crates/oxidevault-app/src/prefs.rs) reads key-value lines from `OxideVault/prefs.conf`. The base is the user's Library/Application Support on macOS, an absolute XDG configuration home or the user's .config directory on Linux, and APPDATA on Windows. Tests can set a process override, which takes precedence over `OV_PREFS`. `load` starts from defaults and accepts recognised keys, including validated timer values. Path fields contain names only, never file contents.

## [DES-WRITE] Save before applying

<!-- @see spec.md [FR-1] [FR-2] [FR-5] -->

The [controls](../../../crates/oxidevault-app/src/preferences_ui.rs) send changes to `save_preferences` in [dialogs.rs](../../../crates/oxidevault-app/src/dialogs.rs). It ignores input under the cover and reloads the profile before changing a field. `try_save` in [prefs.rs](../../../crates/oxidevault-app/src/prefs.rs) writes and syncs a temporary file in the destination directory before persisting it. A failed write produces a generic message. Best-effort writes of paths or layout do not block opening the vault.

On success, [Session](../../../crates/oxidevault-app/src/session.rs) receives the timers and auto-save setting through `apply_preferences`. Enabling auto-save with pending changes schedules a save, subject to writability and recovery checks. The backup option controls the [save path](../110-kdbx-storage/design.md). For an appearance change, [follow_system](../../../crates/oxidevault-app/src/theme.rs) reads the stored choice, selects the mode and reapplies the palette. The same function handles operating system appearance events.

## [DES-LAYOUT] Next-open and continuous settings

<!-- @see spec.md [FR-3] [FR-4] [FR-5] [NFR-1] -->

[Dialogs](../../../crates/oxidevault-app/src/dialogs.rs) holds a pending folder choice until `accept`. A failed save retains that choice for retry. On the first tree, [seed_folders](../../../crates/oxidevault-app/src/sidebar.rs) marks expandable non-root groups, skipping the recycle bin. The session owns its individual choices. Tag disclosure is stored separately when toggled.

[store_pane_widths](../../../crates/oxidevault-app/src/prefs.rs) reloads the rest of the file, rounds requested sizes and clamps them to 160–400 and 240–560 pixels respectively. Loading ignores invalid sizes instead of clamping them. [Shell fitting](../200-desktop-shell/design.md#des-panes-size-and-focus) uses temporary dimensions.

## Verification

- [desktop_ui.rs](../../../crates/oxidevault-app/tests/desktop_ui.rs) covers `folder_startup_applies_on_reopen_and_survives_a_failed_save`, `folder_startup_in_fresh_windows_does_not_store_folder_identity` and `a_programmatic_resize_is_stored_once_and_other_keys_are_kept`.
- [edit_ui.rs](../../../crates/oxidevault-app/tests/edit_ui.rs) checks `auto_save_writes_after_each_change`. [warnings_ui.rs](../../../crates/oxidevault-app/tests/warnings_ui.rs) checks `backup_is_on_by_default_and_the_switch_turns_it_off`.
- [Theme tests](../../../crates/oxidevault-app/src/theme.rs) check the required colour pairs. A fresh GPUI test window does not establish native restart behaviour on every platform.
