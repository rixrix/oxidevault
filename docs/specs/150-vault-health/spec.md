---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["150-vault-health"]
---

# Vault health

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Find passwords that merit review and entries whose expiry dates have passed. The report describes the unlocked vault at the time of the scan.

## User Stories

### Primary Users

People reviewing passwords and expiry dates in an unlocked vault.

### Stories

- I can open each entry that shares a password without exposing that password in the list.
- I can distinguish a weak password from one that was too long to score.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Report exact password reuse across eligible active entries. Skip empty passwords, recycled entries and entries excluded from quality checks. Each affected entry can appear in several lists. | Must Have |
| FR-2 | Report weak passwords with estimator scores of 0 or 1. Count passwords longer than 100 characters as unscored. They still participate in reuse checks. | Must Have |
| FR-3 | List eligible entries whose enabled expiry date is at or before the scan time. Report group, entry, distinct password and passkey counts with their respective scopes. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Keep the scan read-only and limit the report to findings and statistics. | No change to the vault or dirty flag, no passwords in the findings and no partial report after cancellation. |

## Acceptance Criteria

- [ ] Use the same synthetic password in two eligible entries. Both should appear. Exclude one and verify the pair disappears after saving and reopening.
- [ ] Compare enabled and disabled dates at the scan time. An enabled expiry at that instant is expired.
- [ ] Cancel during scoring. Verify that no partial result replaces the current view and that scanning alone did not dirty the vault.
- [ ] Use a known weak fixture and two identical 101-character passwords. Only the weak fixture belongs in the weak list. Both long passwords count as unscored and reused. No finding displays the password.
- [ ] Compare the active group, entry and passkey counts with the distinct password count after excluding one entry from quality checks.

## Non-Goals (Out of Scope)

The report neither changes passwords nor renews expired entries. It describes a snapshot and requires a fresh scan after edits.

## Open Questions

None recorded for this scope.

## Dependencies

[Entries and groups](../120-entries/spec.md) provide the active tree, expiry dates and quality flags. [Passkey storage](../130-generation-and-totp/spec.md) supplies the marker used for counting entries with passkeys.
