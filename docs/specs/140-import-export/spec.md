---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["140-import-export"]
---

# Import and export

Review an export from another password manager before applying it to a vault. CSV export is a plaintext interchange format and cannot substitute for an encrypted vault backup.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Preview Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV and generic CSV. Allow explicit column mapping for generic input. Identify skipped data and refuse unsupported or malformed input before mutation. |
| FR-2 | Apply a reviewed plan under the chosen group. Reuse matching groups outside the recycle bin. A failed application must restore the prior model and dirty state. |
| FR-3 | Support undo through a single checkpoint before saving. Restore earlier unsaved work when undoing an import. A successful save clears the checkpoint. |
| FR-4 | Export active entries to a new CSV file. Include passwords and available OTP URLs. Omit recycled entries, attachments and custom fields. Refuse existing destinations. |
| NFR-1 | Bound input while reading. Avoid copying export data to temporary storage. Do not include credential values in parser diagnostics. |

## Acceptance examples

- Preview a synthetic export, cancel and compare the destination. Repeat with a chosen group and verify the imported hierarchy after reopening.
- Start with an unsaved edit. Apply an import, undo it and verify that the original edit remains dirty. Repeat with an invalid destination and confirm no partial groups survive.
- Export to a free path, inspect the synthetic records and try the same path again. The second attempt must leave the first file intact. Remove the disposable export.
