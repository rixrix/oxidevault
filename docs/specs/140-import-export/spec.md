---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["140-import-export"]
---

# Import and export

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Review an export from another password manager before applying it to a vault. CSV export is a plaintext interchange format and cannot substitute for an encrypted vault backup.

## User Stories

### Primary Users

People migrating from another password manager or transferring selected fields by CSV.

### Stories

- I can preview skipped items and the proposed hierarchy before applying an import.
- I can undo the import while keeping my earlier unsaved work.
- I can export active entries to a fresh file without overwriting a previous export.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Preview Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV and generic CSV. Allow explicit column mapping for generic input. Identify skipped data and refuse unsupported or malformed input before mutation. | Must Have |
| FR-2 | Apply a reviewed plan under the chosen group. Reuse matching groups outside the recycle bin. A failed application must restore the prior model and dirty state. | Must Have |
| FR-3 | Support undo through a single checkpoint before saving. Restore earlier unsaved work when undoing an import. A successful save clears the checkpoint. | Must Have |
| FR-4 | Export active entries to a new CSV file. Include passwords and available OTP URLs. Omit recycled entries, attachments and custom fields. Refuse existing destinations. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Bound reads and limit exposure of import data. | Limit the input file to 64 MiB and the import to 100,000 items. No temporary copy of the export or credential values in parser diagnostics. |

## Acceptance Criteria

- [ ] Preview a synthetic export, cancel and compare the destination. Repeat with a chosen group and verify the imported hierarchy after reopening.
- [ ] Start with an unsaved edit. Apply an import, undo it and verify that the original edit remains dirty. Repeat with an invalid destination and confirm no partial groups survive.
- [ ] Export to a free path, inspect the synthetic records and try the same path again. The second attempt must leave the first file intact. Remove the disposable export.
- [ ] Reject an oversized file and an invalid CSV mapping. Check for unchanged vault contents, no temporary export copy and no synthetic credential values in diagnostics.

## Non-Goals (Out of Scope)

CSV omits attachments and custom fields. It cannot reproduce a full vault or protect the plaintext it contains.

## Open Questions

None recorded for this scope.

## Dependencies

[Entry operations](../120-entries/spec.md) create imported items. A successful [vault save](../110-kdbx-storage/spec.md) clears the import checkpoint.
