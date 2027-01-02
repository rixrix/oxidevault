---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:12:58.069Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["110-kdbx-storage"]
---

# KDBX storage and recovery

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Preserve the vault that another editor wrote. If saving the current edits would discard data or overwrite a detected external change, keep the edits available for a safe next step.

## User Stories

### Primary Users

Vault owners editing a file shared with another editor or opening an older KDBX version.

### Stories

- I can check an older vault before upgrading it so that I can keep the original if conversion would lose data.
- If another editor saves first, I can keep both versions and decide which changes to retain.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Open KDBX 3.x read-only until an explicit, safe upgrade. Report the 4.0 conversion before saving as 4.1. Block writes when preservation cannot be established. | Must Have |
| FR-2 | Check the original file against the opened revision before saving. Verify the encrypted replacement and clear the dirty flag only after a successful save. | Must Have |
| FR-3 | When backups are enabled, retain the previous encrypted file as a single rotating sibling named `<stem>.old.kdbx`. Stop before replacement if the backup fails. | Must Have |
| FR-4 | After a conflict, let the user save pending edits to a new encrypted file with the current credentials. Preserve the original, the backup, the session path and the pending state. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Protect temporary vault files and recovery destinations. | Temporary vault data is encrypted. A recovery write never replaces an occupied name, even if another writer claims it during the save. |

## Acceptance Criteria

- [ ] Edit an entry in a synthetic 4.1 vault, save, lock and reopen. The edit persists, unrelated fields remain intact and the backup matches the previous file.
- [ ] Change the file in another editor before saving. Expect a conflict. Choose an occupied recovery name, then retry with a free name. Verify that both writers’ versions reopen independently.
- [ ] Make the backup destination unwritable. The save must stop before replacing the original. Remove the obstacle and retry with the pending changes.
- [ ] Open a supported 3.x fixture read-only. Upgrade it, confirm the file is unchanged until save and reopen the result. Check the conversion notice on a 4.0 fixture with the notice enabled.
- [ ] Race two recovery writes to one name. Exactly one copy should appear. Check that temporary vault data contains no plaintext fixture marker.

## Non-Goals (Out of Scope)

The digest check provides no exclusive writer lock. Recovery keeps separate files and leaves merging to the user.

## Open Questions

None recorded for this scope.

## Dependencies

[Vault lifecycle](../100-vault-lifecycle/spec.md) supplies the working credentials. The [desktop shell](../200-desktop-shell/spec.md) presents conflicts and recovery choices.
