---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:50.000Z"
updated_at: "2027-01-02T02:19:16.937Z"
tags: ["300-local-access"]
---

# Local Access

Local Access lets a person pair a terminal or browser with one running desktop and review its requests there. It starts off. Only Apple silicon macOS development builds can enable the broker. Production desktop packages keep it disabled. [Project bindings](../310-project-bindings/spec.md) select eligible fields and [approvals](../320-approvals/spec.md) govern individual operations.

[Technical design](design.md) · [Preview limits](../../../README.md#status-of-local-access) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## Requirements

| ID | Behaviour |
| --- | --- |
| FR-1 | Enable access from an unlocked vault only when the endpoint, storage and enable record are available. Scope the broker to that vault. Turning access off ends outstanding authority. A saved pairing alone cannot turn it on. |
| FR-2 | Require a desktop pairing decision for the selected client role. Show the code and proposed use. Distinguish terminal labels and person or agent use. Changing use cancels the old waiting request and timed approvals. Revocation prevents further use of that pairing. |
| FR-3 | Check local peer identity, then authenticate enrolled requests by role and credential. Reject malformed, oversized, replayed or incompatible messages before the requested operation runs. Keep connection capacity bounded. |
| FR-4 | Limit an unauthenticated diagnostic probe to protocol and build metadata. A paired terminal may query vault state and its project status without releasing values. Its overview shows only that pairing’s activity, pending request and approvals while the vault is open and visible. |
| FR-5 | Keep a bounded history of administrative decisions and requested releases. Record intent before delivery. If the receipt is missing, leave the delivery outcome unknown. Never present approval as proof that a command completed. |
| NFR-1 | Keep raw credentials and vault fields out of history, notifications and diagnostics. Local labels and build identifiers are informational. Software with control of the same operating system account remains within the trust boundary. |

## Acceptance criteria

Use the [synthetic walkthrough](../../../fixtures/local-access/README.md) in an isolated development profile.

1. Start with access disabled. Enable in the preview, pair a terminal and check its declared use. Reject a second pairing and verify the rejected client cannot read project state.
2. With two paired clients, queue a request from one. The other overview must omit it. Lock or cover the window and verify neither overview returns rows. Unlock and refresh.
3. Revoke a terminal with a pending request. The request must not complete successfully. Reconnect with the old pairing and verify that pairing is required again.
4. Use an isolated store that rejects writes. Enabling must fail without granting access. Restore a writable store and enable explicitly. Check that an unfinished delivery appears as unknown after reopen.
