---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:18.000Z"
updated_at: "2027-01-02T02:13:18.000Z"
tags: ["200-desktop-shell"]
---

# Desktop shell

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

A user opens a local vault in one window, browses its contents and edits one entry at a time. A change of selection, vault or window state must leave a clear way to keep or discard unfinished work.

## Requirements

| ID | Behaviour |
| --- | --- |
| FR-1 | Accept an optional vault path and start at the unlock screen. Help arguments print usage and exit without opening a window. A failed unlock leaves the vault closed. After success, show the sidebar, entry list and detail pane for the same session. |
| FR-2 | Start at 1120 × 720 logical pixels with a minimum of 960 × 720. Fit the panes to the window, keep at least 360 pixels for detail, and restore the requested widths when space returns. Let the user drag scrollbars without moving dividers or selecting rows. |
| FR-3 | Show the selected entry or its editor in the detail pane. Allow explicit reveal, copy and one-time code actions. Mark expired entries, entries expiring within 14 days and weak passwords without printing a password in a badge. Route changes through the [entry model](../120-entries/spec.md). |
| FR-4 | Ask before leaving a changed editor. Before locking, quitting or switching vaults with unsaved changes, offer save, discard and cancel. Wait for an active save. If validation or a save fails, keep the user in the session with the error. |
| FR-5 | Open the standalone password or passphrase generator from a menu or palette without requiring a selected entry. Keep its value separate from entry edits. Copy via the [clipboard timer](../230-session-safeguards/spec.md) and release the panel value on dismissal, cover or lock. |
| NFR-1 | Give icon buttons accessible names and keep critical actions reachable in both appearance modes. Distinguish headless layout checks from native keyboard and screen-reader observations. |

## Acceptance examples

- With stored sidebar and list widths of 400 and 560, resize from 1600 to 960 pixels wide. Expect 360 and 240, then the original pair on returning to 1600. The preference file should not change.
- Make a draft invalid and attempt to save and quit. Correct the error without recreating the draft. On a valid save, reopen the vault and verify the change. A conflicting external edit follows [storage recovery](../110-kdbx-storage/spec.md).
- Open the generator, copy a synthetic value and lock. The panel must close and the copy must clear if it is still current.

The smaller 800 × 600 test viewport does not change the native minimum. Follow [window sizing](https://github.com/rixrix/oxidevault/issues/23) and [accessibility acceptance](https://github.com/rixrix/oxidevault/issues/13) for outstanding checks.
