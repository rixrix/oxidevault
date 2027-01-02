---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["420-git-helper"]
---

# Git over HTTPS

## References

[Design](design.md) · [Feature index](../README.md)

## Problem Statement

A person with a paired terminal can ask the desktop to supply a bound HTTPS login to Git once. This feature is part of the Apple silicon macOS development preview. Local Access remains off in production builds. A requester supplies the host and optional path, so a card cannot attest to the operation Git intends to perform.

## User Stories

### Primary Users

People using Git over HTTPS from a paired terminal, including repositories with linked worktrees.

### Stories

- As a repository owner, I want to see every affected checkout before changing the shared helper order.
- As a Git user, I want to approve a login for one exact host and port so I can decide separately on the next request.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Offer setup and undo instructions for a single host and optional explicit port. List the shared repository configuration and affected worktrees. Leave the configuration untouched. | Must Have |
| FR-2 | Use `diagnose --git` to check the effective helper order for that host in every listed checkout. Refuse an ambiguous or unverifiable configuration. | Must Have |
| FR-3 | Handle only a valid HTTPS `get` for an eligible person pairing. Require an exact host binding including any explicit port and a fresh desktop approval each time. Consume `store` and `erase` without saving or removing a credential. | Must Have |
| FR-4 | Return no fields on refusal, missing binding, invalid input, mismatched supplied username or invalid response. Emit an approved password and any returned username in the Git helper protocol only. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Bound a record to 64 KiB. Keep credentials and existing helper values out of setup output and diagnostics. Git receives the approved credential and can invoke other helpers if configuration changes. | At most 65,536 bytes per record. No passwords or existing helper values in setup output or diagnostics. |

## Acceptance Criteria

- [ ] In a disposable repository with a linked checkout, compare configuration before and after printing setup instructions. Apply the reviewed settings, check both worktrees, undo and verify the previous effective order is restored.
- [ ] With a scripted synthetic desktop verify a matching approved request returns the expected fields. An invalid protocol or ambiguous input must not reach the desktop. A refused request must emit no fields.
- [ ] Check a conflicting username, a malformed response and the two inert operations. Confirm diagnostics contain no synthetic marker. Do not use the helper as a display command.
- [ ] Submit an oversized synthetic record and check that Git receives no fields and the desktop receives no request.

## Non-Goals (Out of Scope)

The helper does not configure Git, save credentials, support SSH or prove which Git operation requested a login.

## Open Questions

None recorded for the HTTPS helper.

## Dependencies

Git invokes the [CLI](../400-cli-and-terminal/spec.md) as a credential helper. The desktop needs a [person pairing](../300-local-access/spec.md), an eligible HTTPS binding and [one-time approval](../320-approvals/spec.md).
