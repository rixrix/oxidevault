---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["120-entries"]
---

# Entries, groups and history

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Organise vault data without losing fields an editor did not change. An entry has a stable identity independent of its title or current group.

## User Stories

### Primary Users

People editing logins, organising folders or recovering a previous entry version.

### Stories

- I can move one of two identically named entries while keeping its attachments and history.
- I can restore a previous version and still recover the version it replaced.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Create, inspect and edit logins, notes, custom fields, tags and expiry. A failed multi-part creation or command batch leaves the previous model and dirty flag intact. | Must Have |
| FR-2 | Duplicate into the same group with a new identity and no copied history. Move entries and groups without creating a cycle. Recycle eligible deletions and restore an entry to its previous available group or the root. | Must Have |
| FR-3 | List historical versions and restore a selected version while retaining the replaced state in history. Respect read-only restrictions. | Must Have |
| FR-4 | Read, add and remove attachments by name. Refuse blank or duplicate names and preserve the original attachment on failure. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Limit ordinary search and list results to permitted data. | No recycled items in ordinary search, no matches on passwords or custom field values and no protected values in list summaries. |

## Acceptance Criteria

- [ ] Create two entries with the same title. Edit one and verify the other is unchanged after reopening. A duplicate must have a distinct ID.
- [ ] Attempt a group move into its own child. Verify the hierarchy is unchanged. Recycle an entry, remove its former parent and restore to the root.
- [ ] Try to add an attachment twice. Verify the first bytes survive and a historical restore recovers the intended fields.
- [ ] Fail the last command of a batch. Check that the model and dirty flag match their starting values.
- [ ] Search for unique synthetic markers held only in a password, a custom field value or a recycled entry. Expect no ordinary matches. Inspect the summary for protected values.

## Non-Goals (Out of Scope)

Restoring entry history covers one entry. Recovering an entire vault file belongs to [storage and recovery](../110-kdbx-storage/spec.md).

## Open Questions

None recorded for this scope.

## Dependencies

[Vault lifecycle](../100-vault-lifecycle/spec.md) supplies the open session. [Search and navigation](../210-search-and-navigation/spec.md) defines how the desktop selects and displays results.
