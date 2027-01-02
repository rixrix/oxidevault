---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:09.594Z"
tags: ["420-git-helper"]
---

# Git over HTTPS

A person with a paired terminal can ask the desktop to supply a bound HTTPS login to Git once. This feature is part of the Apple silicon macOS development preview. Local Access remains off in production builds. A requester supplies the host and optional path, so a card cannot attest to the operation Git intends to perform.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Offer setup and undo instructions for a single host and optional explicit port. List the shared repository configuration and affected worktrees. Leave the configuration untouched. |
| FR-2 | Use `diagnose --git` to check the effective helper order for that host in every listed checkout. Refuse an ambiguous or unverifiable configuration. |
| FR-3 | Handle only a valid HTTPS `get` for an eligible person pairing. Require an exact host binding including any explicit port and a fresh desktop approval each time. Consume `store` and `erase` without saving or removing a credential. |
| FR-4 | Return no fields on refusal, missing binding, invalid input, mismatched supplied username or invalid response. Emit an approved password and any returned username in the Git helper protocol only. |
| NFR-1 | Bound a record to 64 KiB. Keep credentials and existing helper values out of setup output and diagnostics. Git receives the approved credential and can invoke other helpers if configuration changes. |

## Acceptance examples

- In a disposable repository with a linked checkout, compare configuration before and after printing setup instructions. Apply the reviewed settings, check both worktrees, undo and verify the previous effective order is restored.
- With a scripted synthetic desktop verify a matching approved request returns the expected fields. An invalid protocol or ambiguous input must not reach the desktop. A refused request must emit no fields.
- Check a conflicting username, a malformed response and the two inert operations. Confirm diagnostics contain no synthetic marker. Do not use the helper as a display command.
