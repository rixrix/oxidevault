---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["430-browser-fill"]
---

# Browser login fill

## References

[Design](design.md) · [Feature index](../README.md)

## Problem Statement

A person requests a login in a browser and approves the exact fields on the desktop. The Apple silicon macOS development preview supports Chromium and Firefox builds of the extension. Production Local Access is disabled. The [extension guide](../../../extensions/browser/README.md) covers installation and test prerequisites.

## User Stories

### Primary Users

People signing in to an HTTPS site from a paired Chromium or Firefox profile.

### Stories

- As a browser user, I want to confirm the site and fields for each login step so I can decline an unexpected password request.
- As a vault owner, I want to know when delivery is uncertain so I can inspect the page before requesting another fill.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Pair a browser profile only after a comparison code is confirmed. Restrict the Chromium credential to trusted local extension contexts. Hold it in session storage on Firefox and pair again after a Firefox restart. | Must Have |
| FR-2 | Use the popup, fill shortcut or context menu to initiate the same approval flow for the selected HTTPS tab. Show progress and the outcome. Never switch the request to another tab. | Must Have |
| FR-3 | Require one eligible top-level login target. Determine whether it needs a username, password or both. Refuse ambiguous controls, alternate destinations, new-password and one-time-code inputs. Ask separately for each step of a multi-page login. | Must Have |
| FR-4 | Send the origin, action, tab, document, nonce and required field set for approval. Check the target again before redemption and before writing. Fill only the requested fields, dispatch input and change events and never submit the form. | Must Have |
| FR-5 | Report cancellation before writing separately from an uncertain result. Never retry a delivery automatically. A lost response after redemption can leave the outcome unknown. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Keep browser messages distinct from terminal operations. Check the native host caller arguments, frame size, protocol version and reply type. The extension accepts popup commands only from its own packaged popup page. | Only valid browser messages and matching replies pass the native bridge. |
| NFR-2 | Do not store returned login values in extension storage or include them in status messages. Once written, a field is accessible to the page and its scripts. | No returned login values in extension storage or status text. |

## Acceptance Criteria

- [ ] Pair with a synthetic desktop using the matching comparison code. Confirm that cancellation leaves no new pairing. After a Firefox restart, expect the profile to require pairing again.
- [ ] On a synthetic HTTPS page, verify both-field and separate-step logins. Deny the first request, observe unchanged inputs, then start a fresh request. Only approved fields may change and the page must remain unsubmitted.
- [ ] Reload at the same origin while waiting for approval or replace the original controls. Verify the replacement stays untouched. Without a document identifier, refuse the operation before desktop approval.
- [ ] Interrupt delivery after redemption. Verify the UI does not promise that access was prevented. Inspect the page before starting another fill.
- [ ] Check that an unexpected native caller or oversized frame yields no payload. After a successful fill, inspect extension storage and status text for the synthetic login values.

## Non-Goals (Out of Scope)

Safari, subframe logins, automatic submission, password creation and one-time-code entry are outside this preview.

## Open Questions

Do physical shortcuts, toolbar clicks and context menus initiate the expected fill in both stable browsers? See [attended checks](../../../README.md#status-of-local-access).

## Dependencies

The extension needs document targeting and a registered native host. [Local Access](../300-local-access/spec.md) pairs the profile and [desktop approvals](../320-approvals/spec.md) authorise each step.
