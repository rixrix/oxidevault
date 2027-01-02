---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["130-generation-and-totp"]
---

# Generated credentials, TOTP and passkey storage

## References

[Design](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

Generate a password or passphrase independently of an entry. Maintain time-based codes in vault entries and preserve passkey fields during ordinary editing.

## User Stories

### Primary Users

People generating a login secret or maintaining an entry with one-time codes or stored passkey attributes.

### Stories

- I can try different passphrase settings without creating an entry.
- I can update a time-based code and edit the title without disturbing a stored passkey.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Generate a password from the selected character groups or a passphrase from words. Changing generator settings alone must leave the vault unchanged. | Must Have |
| FR-2 | Read legacy KeeOtp, OTP URL and KeePass 2 settings. Display and copy a code when the settings are usable. Derive its time step from the requested time and period. | Must Have |
| FR-3 | Accept a supported OTP URL or Base32 input. Validate before editing. Store a protected OTP URL and remove obsolete legacy values. Removal leaves KeePass 2 TimeOtp fields intact, so another stored setting may still supply a code. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Protect passkey attributes, generated values and OTP seeds. | Passkey fields stay outside the ordinary editor and survive unrelated edits. Generated secrets and OTP seeds stay out of diagnostics. |

## Acceptance Criteria

- [ ] Generate a passphrase without an open editor. Cancel and confirm no entry was added.
- [ ] Set a synthetic TOTP, inspect the result on either side of a time-step boundary and compare with the expected fixture. Try an invalid replacement and verify the saved setting remains usable.
- [ ] Edit the title on a synthetic entry with passkey fields, save and reopen. Compare the protected fields without printing their contents.
- [ ] Remove the OTP URL from an entry that also has usable KeePass 2 TimeOtp fields. Check that those fields still supply a code.
- [ ] Inspect diagnostics after invalid OTP input and generation. Check that no synthetic seed or generated value appears.

## Non-Goals (Out of Scope)

Passkey registration and sign-in are outside this feature. Generator estimates describe the selected options. [Vault health](../150-vault-health/spec.md) assesses saved passwords.

## Open Questions

None recorded for this scope.

## Dependencies

[Entries and history](../120-entries/spec.md) owns field edits. [Session safeguards](../230-session-safeguards/spec.md) govern copied values.
