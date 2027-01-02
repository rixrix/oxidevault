---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["100-vault-lifecycle"]
---

# Vault lifecycle

Create or open a local vault and work through an unlocked session. The desktop owns the handoff between vaults. Each service instance holds the state of one vault.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Create a KDBX 4 vault at a free path or open a supported file with a password, key file or both. Refuse missing credentials and leave existing files untouched on creation failure. |
| FR-2 | Change the password or key file of a writable vault. Apply the change on a successful save. A rejected credential change must preserve the working credentials. |
| FR-3 | Read and edit the vault name, recycle bin, history limits and key derivation settings. Reject invalid combinations without partially applying them. |
| FR-4 | Lock by discarding the unlocked session. Require fresh credentials to reopen. Use the [desktop safeguards](../230-session-safeguards/spec.md) when unsaved work prevents an idle lock. |
| NFR-1 | Bound key derivation work before opening. Keep key material out of diagnostic output. An unlocked vault retains credential material for saving. Memory locking is not guaranteed. |

## Acceptance examples

- Create a disposable vault with both factors. Reopen with the matching pair and verify that omitting one fails.
- Change credentials, save and reopen with the new pair. Repeat with a missing new key file and confirm the original still works.
- Offer invalid settings and compare settings and dirty state before and after. A clean lock must require a new unlock.
