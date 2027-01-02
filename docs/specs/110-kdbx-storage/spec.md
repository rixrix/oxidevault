---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:12:58.069Z"
updated_at: "2027-01-02T02:12:58.069Z"
tags: ["110-kdbx-storage"]
---

# KDBX storage and recovery

Preserve the vault that another editor wrote. If saving the current edits would discard data or overwrite a detected external change, keep the edits available for a safe next step.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Open KDBX 3.x read-only until an explicit, safe upgrade. Report the 4.0 conversion before saving as 4.1. Block writes when preservation cannot be established. |
| FR-2 | Check the original file against the opened revision before saving. Verify the encrypted replacement and clear the dirty flag only after a successful save. |
| FR-3 | When backups are enabled, retain the previous encrypted file as a single rotating sibling named `<stem>.old.kdbx`. Stop before replacement if the backup fails. |
| FR-4 | After a conflict, let the user save pending edits to a new encrypted file with the current credentials. Preserve the original, the backup, the session path and the pending state. |
| NFR-1 | Use encrypted bytes for temporary vault files. An occupied recovery destination must never be overwritten, even if another writer creates it during the save. |

## Acceptance examples

- Edit an entry in a synthetic 4.1 vault, save, lock and reopen. The edit persists, unrelated fields remain intact and the backup matches the previous file.
- Change the file in another editor before saving. Expect a conflict. Choose an occupied recovery name, then retry with a free name. Verify that both writers’ versions reopen independently.
- Make the backup destination unwritable. The save must stop before replacing the original. Remove the obstacle and retry with the pending changes.
