---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:44.000Z"
updated_at: "2027-01-02T03:52:32.424Z"
tags: ["210-search-and-navigation"]
spec: spec.md
---

# Search and navigation — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

The [sidebar](../../../crates/oxidevault-app/src/sidebar.rs) changes the scope. The [entry list](../../../crates/oxidevault-app/src/entry_list.rs) forwards the query to [Session](../../../crates/oxidevault-app/src/session.rs). Both changes trigger `reload`, which sends a list command through the service. [Core search](../../../crates/oxidevault-core/src/search.rs) collects matching entries in group order, excluding the bin outside its own scope or subgroups. Query terms can match different fields of one entry. The list renders fixed-height rows for the current viewport.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

The list and palette share a session but issue separate requests. The list uses the current scope and query. The palette builds its own index across active entries and routes confirmed entries back through the same selection checks as the list.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-2] [FR-3] [FR-5] -->

Printable text outside a text field starts a list search. The palette opens with Command+K on macOS and Ctrl+K elsewhere. Escape clears a typed palette query first. With an empty query, Escape closes the palette and requests focus for its saved target.

## [DES-FOCUS] Keyboard routing

<!-- @see spec.md [FR-2] [FR-4] [FR-5] -->

[Shell](../../../crates/oxidevault-app/src/shell.rs) routes keys through `on_key_down`. The [list](../../../crates/oxidevault-app/src/entry_list.rs) checks `typed_text` and `navigate` and uses the visible height to calculate a page. Selection goes through the session request path so the [editor decision](../200-desktop-shell/design.md#des-edit-detail-and-exit-decisions) can interrupt it. [Sidebar](../../../crates/oxidevault-app/src/sidebar.rs) maintains collapsed group IDs separately from the active filter. A tag retains its identity when a new tag sorts before it.

Only Preferences records which control opened the dialog. When a dialog closes and still holds focus in the open vault, the shell takes focus unless Preferences can return it to that control. The palette manages its own return target.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

A list query can use the full URL and unprotected notes. The palette indexes the host and a smaller set of summary fields. Its independent query lets a user find another entry without first editing the list filter.

## [DES-PALETTE] Entry ranking and action dispatch

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

[Palette](../../../crates/oxidevault-app/src/palette.rs) builds an in-memory index of summaries on open. `url_host` removes credentials, port, path, query and fragment. `rank` prefers title prefix, title substring, username, host, group, then tag. `sections` sums scores across all terms and preserves input order for ties. Commands come from the [action table](../../../crates/oxidevault-app/src/actions.rs) and match their labels independently of the entry limit.

`confirm` requests an entry through `request_show` in [session.rs](../../../crates/oxidevault-app/src/session.rs), which can widen the scope to all entries. For a shortcut, `entry_shortcut` defers dispatch and rechecks the selected ID and absence of a prompt. `reset` clears the index, query, rows and return target.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-3] [FR-5] -->

The session holds a `SearchScope`, a query and matching entry summaries. The palette maintains a separate vector of `Indexed` summaries. Its displayed rows identify an entry by ID or a command by its action definition. Sidebar disclosure belongs to the view.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

`set_query` and `set_scope` each reload only when their input changes. `all_entries` uses `Command::List` with `SearchScope::All` and an empty query. If `request_show` cannot find an ID in the current results, it requests the All scope before `request_select`. This does not clear the list query.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-3] [FR-5] -->

[search.rs](../../../crates/oxidevault-core/src/search.rs) selects matching entries. [entry_list.rs](../../../crates/oxidevault-app/src/entry_list.rs) and [sidebar.rs](../../../crates/oxidevault-app/src/sidebar.rs) handle list and tree input. [palette.rs](../../../crates/oxidevault-app/src/palette.rs) builds result sections. [dialogs.rs](../../../crates/oxidevault-app/src/dialogs.rs) handles focus on prompt changes.

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-2] [FR-4] [FR-5] -->

The [desktop shell](../200-desktop-shell/design.md) owns fallback focus and the draft prompt. [Preferences](../220-preferences/design.md) supplies the initial folder disclosure policy.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

The list excludes protected data and custom field values. The palette only indexes summary fields and keeps no persistent query or result history. Session exit and cover reset the palette without returning focus to an entry.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-3] [FR-4] [FR-5] -->

If the summary request fails, `all_entries` returns an empty list. A command row or missing highlight cannot serve as an entry target. When a prompt takes over, the palette closes without restoring focus over the prompt.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

- [browse_ui.rs](../../../crates/oxidevault-app/tests/browse_ui.rs) covers matching and changing selection. [Core search tests](../../../crates/oxidevault-core/tests/search.rs) exercise field and scope rules.
- [palette_ui.rs](../../../crates/oxidevault-app/tests/palette_ui.rs) checks `the_palette_index_holds_no_protected_value`, `the_table_the_menus_and_the_palette_list_the_same_actions` and `moving_the_selection_with_editor_changes_asks_first`.
- [focus_ui.rs](../../../crates/oxidevault-app/tests/focus_ui.rs) checks `sidebar_tag_focus_stays_on_the_same_tag_after_insertion` and `preferences_returns_to_shell_when_the_invoking_tag_disappears`. These are headless focus checks.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

The palette builds its index from the open vault each time it opens. Desktop 1.0.0 needs no saved index, history file or conversion of existing entries.
