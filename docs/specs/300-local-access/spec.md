---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:50.000Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["300-local-access"]
---

# Local Access

## References

[Technical design](design.md) · [Preview limits](../../../README.md#status-of-local-access) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## Problem Statement

Local Access lets a person pair a terminal or browser with one running desktop and review its requests there. It starts off. Only Apple silicon macOS development builds can enable the broker. Production desktop packages keep it disabled. [Project bindings](../310-project-bindings/spec.md) select eligible fields and [approvals](../320-approvals/spec.md) govern individual operations.

## User Stories

### Primary Users

Vault owners who use a terminal, a coding agent or a browser on the same Mac.

### Stories

- As a vault owner, I want to compare pairing codes and check the proposed use so I can recognise the client asking to connect.
- As a terminal user, I want to inspect my pending request without seeing another pairing’s activity.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Enable access from an unlocked vault only when the endpoint, storage and enable record are available. Scope the broker to that vault. Turning access off ends outstanding authority. A saved pairing alone cannot turn it on. | Must Have |
| FR-2 | Require a desktop pairing decision for the selected client role. Show the code and proposed use. Distinguish terminal labels and person or agent use. Changing use cancels the old waiting request and timed approvals. Revocation prevents further use of that pairing. | Must Have |
| FR-3 | Check local peer identity, then authenticate enrolled requests by role and credential. Reject malformed, oversized, replayed or incompatible messages before the requested operation runs. Keep connection capacity bounded. | Must Have |
| FR-4 | Limit an unauthenticated diagnostic probe to protocol and build metadata. A paired terminal may query vault state and its project status without releasing values. Its overview shows only that pairing’s activity, pending request and approvals while the vault is open and visible. | Must Have |
| FR-5 | Keep a bounded history of administrative decisions and requested releases. Record intent before delivery. If the receipt is missing, leave the delivery outcome unknown. Never present approval as proof that a command completed. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Keep raw credentials and vault fields out of history, notifications and diagnostics. Local labels and build identifiers are informational. Software with control of the same operating system account remains within the trust boundary. | No raw credential or field value in recorded or displayed metadata. |

## Acceptance Criteria

Use the [synthetic walkthrough](../../../fixtures/local-access/README.md) in an isolated development profile.

- [ ] Start with access disabled. Enable in the preview, pair a terminal and check its declared use. Reject a second pairing and verify the rejected client cannot read project state.
- [ ] With two paired clients, queue a request from one. The other overview must omit it. Lock or cover the window and verify neither overview returns rows. Unlock and refresh.
- [ ] Revoke a terminal with a pending request. The request must not complete successfully. Reconnect with the old pairing and verify that pairing is required again.
- [ ] Use an isolated store that rejects writes. Enabling must fail without granting access. Restore a writable store and enable explicitly. Check that an unfinished delivery appears as unknown after reopen.
- [ ] Send an incompatible frame to the test broker and verify no operation runs. Inspect the history and diagnostics after a valid request and check that the synthetic field value is absent.

## Non-Goals (Out of Scope)

Remote access, production enablement and protection against software controlling the same operating system account fall outside the preview.

## Open Questions

Do the Dock badge and notification appear for a waiting request on a real desktop? The [preview checklist](../../../README.md#status-of-local-access) keeps both checks open.

## Dependencies

A [desktop vault session](../100-vault-lifecycle/spec.md) supplies the active vault. The broker needs an account-owned endpoint and writable local storage.
