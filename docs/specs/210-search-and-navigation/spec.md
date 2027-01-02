---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:44.000Z"
updated_at: "2027-01-02T03:52:10.752Z"
tags: ["210-search-and-navigation"]
---

# Search and navigation

## References

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

The list filters the current scope. The command palette offers a second route to an entry in another group or to an application command.

## User Stories

### Primary Users

People who browse an unlocked vault, search across groups or run commands by keyboard.

### Stories

- As a vault user, I want to narrow the list to one group so I can distinguish similarly named entries.
- As a keyboard user, I want to find an entry outside that group and act on it without copying from the wrong selection.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Filter by all active entries, a group and its descendants, a tag or the recycle bin. Match every query term case-insensitively across title, username, URL, tags, group path, unprotected notes or custom field names. An empty query returns the scope. Distinguish an empty scope from no matches. | Must Have |
| FR-2 | Start a search from printable non-whitespace input outside a text field. Use Up, Down, Page Up and Page Down for selection. In the list, Home and End reach the first and last rows. Preserve text cursor behaviour in the search field. Enter moves focus to detail. | Must Have |
| FR-3 | Open the palette with Command+K on macOS or Ctrl+K elsewhere while the vault is unlocked and no prompt blocks it. Offer up to eight entries before typing and up to thirty matching entries afterwards, plus matching commands. Search active entries across groups by title, username, URL host, group path and tags. | Must Have |
| FR-4 | Route menus, shortcuts and palette commands to the same actions. Apply an entry shortcut only to the highlighted entry after selection succeeds. If a draft blocks navigation, preserve the draft and ask first. | Must Have |
| FR-5 | Reach group, tag and folder controls by keyboard. Keep disclosure and selection separate, and skip hidden descendants. When Preferences closes, return focus to the control that opened it or to the shell if that control disappeared. The palette remembers its own return target. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Keep protected values and custom field values out of search. Do not persist palette queries, results or recent selections. Clear the palette on exit from the vault or when the session is covered. | No matches based on protected or custom field values. No palette history on disk or retained palette results after cover or exit. |

## Acceptance Criteria

- [ ] Filter a group using one term from a title and another from an unprotected note. Verify the matching row, then try a term unique to a protected field. Expect no match. Clear the query and check that the group remains selected.
- [ ] Use Page Down in a populated list and press Enter to focus detail. Open the palette, press Escape with an empty query and check that focus returns to the previous control. Close Preferences after its invoking tag disappears and check that the shell takes focus.
- [ ] Place a synthetic entry in a second group. Limit the sidebar to the first group and find the other entry through its URL host in the palette. A search for a path component that occurs only in its URL must not find it there.
- [ ] Create an unsaved draft, navigate toward another entry and choose to stay. The original draft and selection must survive. A copy action must never act on the old selection in place of the requested entry.
- [ ] Collapse one of two sibling folders and traverse in both directions. Its hidden children must leave the tab order. The other folder keeps its state.

## Non-Goals (Out of Scope)

The palette excludes the recycle bin and searches only the host portion of URLs. Its entry cap does not limit matching commands.

## Open Questions

How do native screen readers announce focus after folder disclosure and popup dismissal? Check native speech separately under [desktop acceptance](https://github.com/rixrix/oxidevault/issues/13).

## Dependencies

The [desktop shell](../200-desktop-shell/spec.md) routes keys and handles pending edits. Search uses [entry metadata](../120-entries/spec.md) and clears the palette under the [idle cover](../230-session-safeguards/spec.md).
