---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["100-vault-lifecycle"]
---

# Vault lifecycle

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

A vault owner needs to know which credentials unlock a file and which resume an open session, especially while a change is pending. The desktop manages the handoff between vaults. Each service instance holds the state of one vault.

## User Stories

### Primary Users

People creating, opening or changing the settings of a local KDBX vault.

### Stories

- I can combine a password and a key file so that opening my vault requires both.
- After changing my credentials, I can resume a covered session and save the change without losing my edits.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Create a KDBX 4 vault at a free path or open a supported file with a password, key file or both. Refuse missing credentials and leave existing files untouched on creation failure. | Must Have |
| FR-2 | On a writable vault, use an accepted password or key file change immediately for the session cover and on disk when the vault file is replaced. A rejected change preserves the working credentials. | Must Have |
| FR-3 | Read and edit the vault name, recycle bin, history limits and key derivation settings. Reject invalid combinations without partially applying them. | Must Have |
| FR-4 | Lock by discarding the unlocked session. Require fresh credentials to reopen. Use the [desktop safeguards](../230-session-safeguards/spec.md) when unsaved work prevents an idle lock. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Limit key derivation work and keep key material out of diagnostics. | Reject excessive declared costs before derivation. No key material appears in errors or debug output. |

## Acceptance Criteria

- [ ] Create a disposable vault with both factors. Reopen with the matching pair and verify that omitting one fails.
- [ ] Change credentials, save and reopen with the new pair. Repeat with a missing new key file and confirm the original still works.
- [ ] Offer invalid settings and compare settings and dirty state before and after. A clean lock must require a new unlock.
- [ ] Change the password and cover the unsaved session. Only the new password resumes it. Before replacement, the file still opens with the old password.
- [ ] Check that an excessive declared cost is refused before derivation and that synthetic key material stays out of errors and debug output.

## Non-Goals (Out of Scope)

An unlocked vault retains credential material for saving. Memory locking is not guaranteed.

## Open Questions

None recorded for this scope.

## Dependencies

[KDBX storage](../110-kdbx-storage/spec.md) determines writability and when credentials reach disk. [Session safeguards](../230-session-safeguards/spec.md) determine when the desktop covers the vault.
