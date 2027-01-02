---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:18.000Z"
updated_at: "2027-01-02T03:52:10.758Z"
tags: ["220-preferences"]
---

# Application preferences

## References

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Preferences apply across vaults in the current application profile. A vault's own name, key derivation and history settings stay in the [vault](../100-vault-lifecycle/spec.md).

## User Stories

### Primary Users

People who use one desktop profile to open different local vaults.

### Stories

- As a vault user, I want my appearance and timer choices to apply across vaults so I can set them once.
- As a user with many folders, I want to choose how the next vault opens without disrupting the tree I am browsing.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Start with System appearance, auto-save off and encrypted backups on. Offer System, Light and Dark. An accepted appearance change takes effect immediately. A forced appearance survives a system appearance change. | Must Have |
| FR-2 | Offer idle intervals of 1, 5, 10 or 15 minutes and clipboard intervals of 10, 15, 30 or 60 seconds. Default to 5 minutes and 30 seconds. Apply the clipboard interval to the next copy. Disable the auto-save control in a read-only session. | Must Have |
| FR-3 | Start with folders expanded. Allow the user to stage a different default and either cancel or save it. Apply the saved choice when a vault opens, leaving current folder disclosure unchanged. Keep the root available. | Must Have |
| FR-4 | Remember pane widths and tag disclosure alongside the other settings. Invalid or absent widths fall back independently to 220 pixels for the sidebar and 320 for the entry list. Preserve the user's choices when a narrower window temporarily reduces the visible widths. | Must Have |
| FR-5 | If the preferences dialog cannot persist a change, show a retryable error and keep the previously applied setting. A missing or unreadable preference file allows startup with defaults. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Store the last vault and key-file paths, dismissed format notice path and application settings only. Do not store passwords, key contents, entry data, search terms or folder identifiers. | Only application settings and the specified paths in `prefs.conf`. No vault contents or per-folder state. |

## Acceptance Criteria

- [ ] Start with an empty profile. Check the appearance, backup and auto-save defaults. Select Dark and change the system appearance. Expect Dark to remain active.
- [ ] Copy a synthetic value, change the clipboard interval and copy again after the first deadline. Only the second copy uses the new interval.
- [ ] Choose Collapsed, cancel and reopen the vault. Then save Collapsed and open a different synthetic vault with nested groups. Expect the old behaviour after cancellation and the new behaviour on the next open after saving.
- [ ] Make the preference destination unwritable. Verify that the dialog stays usable and the setting takes effect only after a successful retry. Compare untouched settings before and after.
- [ ] Save a sidebar width and tag disclosure after setting a clipboard interval. Verify all three after restart. Inspect the preferences file for synthetic entry markers.

The application profile can reveal file locations. Use an isolated profile for testing and keep its contents out of reports.

## Non-Goals (Out of Scope)

The profile does not control vault key derivation or entry history. The folder default does not record which individual groups a user expanded.

## Open Questions

Do both vaults pick up the saved profile after a full native restart on each platform? Fresh test windows alone cannot answer this.

## Dependencies

The [desktop shell](../200-desktop-shell/spec.md) supplies layout changes. [Session safeguards](../230-session-safeguards/spec.md) consume the timer choices and [storage](../110-kdbx-storage/spec.md) uses the backup preference.
