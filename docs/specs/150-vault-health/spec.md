---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["150-vault-health"]
---

# Vault health

Find passwords that merit review and entries whose expiry dates have passed. The report describes the unlocked vault at the time of the scan.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Report exact password reuse across eligible active entries. Skip empty passwords, recycled entries and entries excluded from quality checks. Each affected entry can appear in several lists. |
| FR-2 | Report weak passwords with estimator scores of 0 or 1. Count passwords longer than 100 characters as unscored. They still participate in reuse checks. |
| FR-3 | List eligible entries whose enabled expiry date is at or before the scan time. Report group, entry, distinct password and passkey counts with their respective scopes. |
| NFR-1 | Keep scans read-only. Never put a password into the findings list. Cancellation must discard the unfinished report. |

## Acceptance examples

- Use the same synthetic password in two eligible entries. Both should appear. Exclude one and verify the pair disappears after saving and reopening.
- Compare enabled and disabled dates at the scan time. An enabled expiry at that instant is expired.
- Cancel during scoring. Verify that no partial result replaces the current view and that scanning alone did not dirty the vault.
