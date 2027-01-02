---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["120-entries"]
---

# Entries, groups and history

Organise vault data without losing fields an editor did not change. An entry has a stable identity independent of its title or current group.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Create, inspect and edit logins, notes, custom fields, tags and expiry. A failed multi-part creation or command batch leaves the previous model and dirty flag intact. |
| FR-2 | Duplicate into the same group with a new identity and no copied history. Move entries and groups without creating a cycle. Recycle eligible deletions and restore an entry to its previous available group or the root. |
| FR-3 | List historical versions and restore a selected version while retaining the replaced state in history. Respect read-only restrictions. |
| FR-4 | Read, add and remove attachments by name. Refuse blank or duplicate names and preserve the original attachment on failure. |
| NFR-1 | Exclude recycled items from ordinary search. Never match a password or custom field value as a search term. Keep protected values out of list summaries. |

## Acceptance examples

- Create two entries with the same title. Edit one and verify the other is unchanged after reopening. A duplicate must have a distinct ID.
- Attempt a group move into its own child. Verify the hierarchy is unchanged. Recycle an entry, remove its former parent and restore to the root.
- Try to add an attachment twice. Verify the first bytes survive and a historical restore recovers the intended fields.
