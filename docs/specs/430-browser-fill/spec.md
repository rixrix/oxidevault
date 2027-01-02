---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:09.594Z"
tags: ["430-browser-fill"]
---

# Browser login fill

A person requests a login in a browser and approves the exact fields on the desktop. The Apple silicon macOS development preview supports Chromium and Firefox builds of the extension. Production Local Access is disabled. The [extension guide](../../../extensions/browser/README.md) covers installation and test prerequisites.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Pair a browser profile only after a comparison code is confirmed. Restrict the Chromium credential to trusted local extension contexts. Hold it in session storage on Firefox and pair again after a Firefox restart. |
| FR-2 | Use the popup, fill shortcut or context menu to initiate the same approval flow for the selected HTTPS tab. Show progress and the outcome. Never switch the request to another tab. |
| FR-3 | Require one eligible top-level login target. Determine whether it needs a username, password or both. Refuse ambiguous controls, alternate destinations, new-password and one-time-code inputs. Ask separately for each step of a multi-page login. |
| FR-4 | Send the origin, action, tab, document, nonce and required field set for approval. Check the target again before redemption and before writing. Fill only the requested fields, dispatch input and change events and never submit the form. |
| FR-5 | Report cancellation before writing separately from an uncertain result. Never retry a delivery automatically. A lost response after redemption can leave the outcome unknown. |
| NFR-1 | Keep browser messages distinct from terminal operations. Check the native host caller arguments, frame size, protocol version and reply type. The extension accepts popup commands only from its own packaged popup page. |
| NFR-2 | Do not store returned login values in extension storage or include them in status messages. Once written, a field is accessible to the page and its scripts. |

## Acceptance examples

- Pair with a synthetic desktop using the matching comparison code. Confirm that cancellation leaves no new pairing. After a Firefox restart, expect the profile to require pairing again.
- On a synthetic HTTPS page, verify both-field and separate-step logins. Deny the first request, observe unchanged inputs, then start a fresh request. Only approved fields may change and the page must remain unsubmitted.
- Reload at the same origin while waiting for approval or replace the original controls. Verify the replacement stays untouched. Without a document identifier, refuse the operation before desktop approval.
- Interrupt delivery after redemption. Verify the UI does not promise that access was prevented. Inspect the page before starting another fill.
