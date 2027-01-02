---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:18.000Z"
updated_at: "2027-01-02T02:14:18.000Z"
tags: ["220-preferences"]
---

# Application preferences

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

Preferences apply across vaults in the current application profile. A vault's own name, key derivation and history settings stay in the [vault](../100-vault-lifecycle/spec.md).

## Requirements

| ID | Behaviour |
| --- | --- |
| FR-1 | Start with System appearance, auto-save off and encrypted backups on. Offer System, Light and Dark. An accepted appearance change takes effect immediately. A forced appearance survives a system appearance change. |
| FR-2 | Offer idle intervals of 1, 5, 10 or 15 minutes and clipboard intervals of 10, 15, 30 or 60 seconds. Default to 5 minutes and 30 seconds. Apply the clipboard interval to the next copy. Disable auto-save for a read-only session. |
| FR-3 | Start with folders expanded. Allow the user to stage a different default and either cancel or save it. Apply the saved choice when a vault opens, leaving current folder disclosure unchanged. Keep the root available. |
| FR-4 | Remember pane widths and tag disclosure alongside the other settings. Invalid or absent widths fall back independently to 220 pixels for the sidebar and 320 for the entry list. Preserve the user's choices when a narrower window temporarily reduces the visible widths. |
| FR-5 | If the preferences dialog cannot persist a change, show a retryable error and keep the previously applied setting. A missing or unreadable preference file allows startup with defaults. |
| NFR-1 | Store the last vault and key-file paths, dismissed format notice path and application settings only. Do not store passwords, key contents, entry data, search terms or folder identifiers. |

## Acceptance examples

- Choose Collapsed, cancel and reopen the vault. Then save Collapsed and open a different synthetic vault with nested groups. Expect the old behaviour after cancellation and the new behaviour on the next open after saving.
- Make the preference destination unwritable. Verify that the dialog stays usable and the setting takes effect only after a successful retry. Compare untouched settings before and after.
- Save a sidebar width and tag disclosure after setting a clipboard interval. Verify all three after restart. Inspect the preferences file for synthetic entry markers.

The application profile can reveal file locations. Use an isolated profile for testing and keep its contents out of reports.
