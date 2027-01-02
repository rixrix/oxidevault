---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:44.000Z"
updated_at: "2027-01-02T02:13:44.000Z"
tags: ["210-search-and-navigation"]
spec: spec.md
---

# Search and navigation — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Scoped search

<!-- @see spec.md [FR-1] [NFR-1] -->

The [sidebar](../../../crates/oxidevault-app/src/sidebar.rs) changes the scope. The [entry list](../../../crates/oxidevault-app/src/entry_list.rs) forwards the query to [Session](../../../crates/oxidevault-app/src/session.rs). Both changes trigger `reload`, which sends a list command through the service. [Core search](../../../crates/oxidevault-core/src/search.rs) collects matching entries in group order, excluding the bin outside its own scope or subgroups. Query terms can match different fields of one entry. The list renders fixed-height rows for the current viewport.

## [DES-FOCUS] Keyboard routing

<!-- @see spec.md [FR-2] [FR-4] [FR-5] -->

[Shell](../../../crates/oxidevault-app/src/shell.rs) routes keys through `on_key_down`. The [list](../../../crates/oxidevault-app/src/entry_list.rs) checks `typed_text` and `navigate` and uses the visible height to calculate a page. Selection goes through the session request path so the [editor decision](../200-desktop-shell/design.md#des-edit-detail-and-exit-decisions) can interrupt it. [Sidebar](../../../crates/oxidevault-app/src/sidebar.rs) maintains collapsed group IDs separately from the active filter. A tag retains its identity when a new tag sorts before it. Dialog dismissal can return focus to the invoking control or fall back to the host shell.

## [DES-PALETTE] Entry ranking and action dispatch

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

[Palette](../../../crates/oxidevault-app/src/palette.rs) builds an in-memory index of summaries on open. `url_host` removes credentials, port, path, query and fragment. `rank` prefers title prefix, title substring, username, host, group, then tag. `sections` sums scores across all terms and preserves input order for ties. Commands come from the [action table](../../../crates/oxidevault-app/src/actions.rs) and match their labels independently of the entry limit.

`confirm` requests an entry through `request_show` in [session.rs](../../../crates/oxidevault-app/src/session.rs), which can widen the scope to all entries. For a shortcut, `entry_shortcut` defers dispatch and rechecks the selected ID and absence of a prompt. `reset` clears the index, query, rows and return target.

## Verification

- [browse_ui.rs](../../../crates/oxidevault-app/tests/browse_ui.rs) covers matching and changing selection. [Core search tests](../../../crates/oxidevault-core/tests/search.rs) exercise field and scope rules.
- [palette_ui.rs](../../../crates/oxidevault-app/tests/palette_ui.rs) checks `the_palette_index_holds_no_protected_value`, `the_table_the_menus_and_the_palette_list_the_same_actions` and `moving_the_selection_with_editor_changes_asks_first`.
- [focus_ui.rs](../../../crates/oxidevault-app/tests/focus_ui.rs) checks `sidebar_tag_focus_stays_on_the_same_tag_after_insertion` and `preferences_returns_to_shell_when_the_invoking_tag_disappears`. These are headless focus checks.
