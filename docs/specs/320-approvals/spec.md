---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:12.000Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["320-approvals"]
---

# Desktop approvals

## References

[Technical design](design.md) · [Preview limits](../../../README.md#status-of-local-access) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## Problem Statement

The desktop decides whether a [paired client](../300-local-access/spec.md) can perform one operation. Users can also grant a limited number of repeats of one exact terminal launch. These controls apply to the Apple silicon macOS development preview. Production desktop builds keep Local Access disabled.

## User Stories

### Primary Users

Vault owners deciding whether a local client can receive a value or perform a lookup.

### Stories

- As a vault owner, I want to review the exact plan on the card so I can deny an unexpected request without affecting the next one.
- As a developer, I want to prevent further runs under held approvals from the lock screen so I can withdraw permission without reopening my vault.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Show one actionable request at the front of a bounded queue with the requester, operation, relevant scope and remaining time. Keep one pending slot per connection and per authenticated pairing across connections. Never let a stale click act on a later request. | Must Have |
| FR-2 | Allow a single decision only for the displayed plan. Decline, disconnect, timeout, revocation, changed inputs or an unavailable history write must not release new values for that plan. Require a fresh request once a refusal is resolved. | Must Have |
| FR-3 | Only the desktop can create a timed approval for a terminal run. Match the client, folder, environment, program identity, arguments, template and bindings. Keep at least the approved level of masking. Bound uses, lifetime and concurrent approvals. Never renew on use. | Must Have |
| FR-4 | End ordinary timed approvals at lock or idle cover. Allow continued runs only when the user explicitly selects the option to keep working and the same plan remains eligible. Show a count and Stop all while locked. On reopening, compare held values before further use and report runs made under the exception. | Must Have |
| FR-5 | Apply terminal request limits before showing a card or serving a timed approval. Pause on repeated denials or unanswered requests. Allow clients to discover their status during a pause. Limit new requests independently of open connection counts. | Must Have |
| FR-6 | Keep browser login, Git credentials, workflow lookup, exact comparison, pairing and project setup outside timed command authority. Return only the fields or metadata appropriate to the approved operation. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Retain timed authority in desktop memory only. Protect the approved values separately when keeping a grant through lock. History can record intent and outcomes but cannot restore permissions after restart. Treat a missing receipt as unknown. | Zero grants restored after restart. No confirmed delivery without its receipt. |

## Acceptance Criteria

Use the [synthetic walkthrough](../../../fixtures/local-access/README.md) in an isolated development profile.

- [ ] Queue requests from two paired terminals. A second request from the first pairing cannot acquire another slot. Deny the first visible request. Verify its decision cannot release the next request.
- [ ] Allow a run for a short period. Repeat the same plan, then change one argument. Only the unchanged plan may bypass a new card. Change a covered entry and confirm the old grant ends.
- [ ] Check both lock choices. A held grant may serve only a matching request. Stop all from the lock screen, retry and verify no further release. Reopen the vault and inspect the report without exposing values.
- [ ] Use a controlled clock to reach a request limit, inspect status, then check recovery after the wait. A timed grant must not bypass a pause. A failed grant clock must end affected authority.
- [ ] Approve a browser step for one field. A different step must ask again. Verify that an approved desktop comparison returns a bounded receipt without match details and that cancelling it requires fresh consent.
- [ ] Restart the desktop after granting repeats. Confirm the old approval cannot serve a new run, even if the history still lists it.

## Non-Goals (Out of Scope)

An approval cannot recall a delivered value or stop a child process that is already running. A notification cannot authorise a request.

## Open Questions

Does macOS show a notification for a waiting approval when permission is granted? The [preview checklist](../../../README.md#status-of-local-access) calls for an attended check.

## Dependencies

[Local Access](../300-local-access/design.md) identifies the client and records intent. [Project bindings](../310-project-bindings/design.md#des-run-launch-inputs) determine which inputs a run can use. [Session safeguards](../230-session-safeguards/spec.md) govern locking and idle cover.
