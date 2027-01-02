---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:44.000Z"
updated_at: "2027-01-02T02:13:44.000Z"
tags: ["210-search-and-navigation"]
---

# Search and navigation

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

The list filters the current scope. The command palette offers a second route to an entry in another group or to an application command.

## Requirements

| ID | Behaviour |
| --- | --- |
| FR-1 | Filter by all active entries, a group and its descendants, a tag or the recycle bin. Match every query term case-insensitively across title, username, URL, tags, group path, unprotected notes or custom field names. An empty query returns the scope. Distinguish an empty scope from no matches. |
| FR-2 | Start a search from printable non-whitespace input outside a text field. Use Up, Down, Page Up and Page Down for selection. In the list, Home and End reach the first and last rows. Preserve text cursor behaviour in the search field. Enter moves focus to detail. |
| FR-3 | Open the palette with Command+K on macOS or Ctrl+K elsewhere while the vault is unlocked and no prompt blocks it. Offer up to eight entries before typing and up to thirty matching entries afterwards, plus matching commands. Search active entries across groups by title, username, URL host, group path and tags. |
| FR-4 | Route menus, shortcuts and palette commands to the same actions. Apply an entry shortcut only to the highlighted entry after selection succeeds. If a draft blocks navigation, preserve the draft and ask first. |
| FR-5 | Reach group, tag and folder controls by keyboard. Keep disclosure and selection separate, skip hidden descendants, and restore focus after a popup closes. Use the shell when the original control is gone. |
| NFR-1 | Keep protected values and custom field values out of search. Do not persist palette queries, results or recent selections. Clear the palette on exit from the vault or when the session is covered. |

## Acceptance examples

- Place a synthetic entry in a second group. Limit the sidebar to the first group and find the other entry through its URL host in the palette. A search for a path component that occurs only in its URL must not find it there.
- Create an unsaved draft, navigate toward another entry and choose to stay. The original draft and selection must survive. A copy action must never act on the old selection in place of the requested entry.
- Collapse one of two sibling folders and traverse in both directions. Its hidden children must leave the tab order. The other folder keeps its state. Check native speech separately under [desktop acceptance](https://github.com/rixrix/oxidevault/issues/13).
