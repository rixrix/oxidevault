---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["130-generation-and-totp"]
---

# Generated credentials, TOTP and passkey storage

Generate a password or passphrase independently of an entry. Maintain time-based codes in vault entries. Preserve passkey fields during ordinary editing. Registration and sign-in with passkeys are outside this feature.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Generate a password from the selected character groups or a passphrase from words. Changing generator settings alone must leave the vault unchanged. |
| FR-2 | Read legacy KeeOtp, OTP URL and KeePass 2 settings. Display and copy a code when the settings are usable. Derive its time step from the requested time and period. |
| FR-3 | Accept a supported OTP URL or Base32 input. Validate before editing. Store a protected OTP URL and remove obsolete legacy values. Removal leaves KeePass 2 TimeOtp fields intact, so another stored setting may still supply a code. |
| NFR-1 | Keep passkey attributes out of ordinary editable fields and preserve them across unrelated edits. Treat generated values and OTP seeds as secrets. |

## Acceptance examples

- Generate a passphrase without an open editor. Cancel and confirm no entry was added.
- Set a synthetic TOTP, inspect the result on either side of a time-step boundary and compare with the expected fixture. Try an invalid replacement and verify the saved setting remains usable.
- Edit the title on a synthetic entry with passkey fields, save and reopen. Compare the protected fields without printing their contents.
