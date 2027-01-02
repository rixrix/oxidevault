---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:09.594Z"
tags: ["430-browser-fill"]
spec: spec.md
---

# Browser login fill design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Extension boundary and pairing

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

WXT emits a Manifest V3 Chromium service worker and a Firefox event page. The manifests declare Chromium 106 and Firefox 153 minimum versions. Document targeting must also be available at runtime. The background owns a single pending operation. A six-digit pairing comparison expires after two minutes. Store the resulting pairing separately from login data using the target-specific storage policy.

- [wxt.config.ts](../../../extensions/browser/wxt.config.ts)
- [platform.ts](../../../extensions/browser/lib/platform.ts) — `credentialStore`
- [background.ts](../../../extensions/browser/entrypoints/background.ts) — `pair`, `confirm`
- [Tests in built.mjs](../../../extensions/browser/tests/built.mjs) — `loadBackground`

## [DES-GESTURE] User action and status

<!-- @see spec.md [FR-2] [FR-5] [NFR-1] -->

The browser action opens the popup. The shortcut and context menu pass the initiating tab directly. A later tab query can veto an obsolete target. Closing the popup does not cancel desktop approval. Navigation or removal of the pending tab can cancel it. The popup renders the background state using fixed text and actions. The options page reads actual shortcut assignments.

- [background.ts](../../../extensions/browser/entrypoints/background.ts) — `publish`, `handle`, `leaveApproval`
- [main.ts](../../../extensions/browser/entrypoints/popup/main.ts) — `act`, `draw`
- [state.ts](../../../extensions/browser/lib/state.ts) — `describe`
- [main.ts](../../../extensions/browser/entrypoints/options/main.ts)
- [Tests in extension.test.mjs](../../../extensions/browser/tests/extension.test.mjs)

## [DES-FORM] Document and field selection

<!-- @see spec.md [FR-3] [FR-4] [NFR-2] -->

Run in the isolated world of the top frame. Compare the form action with the expected origin and reject ambiguous destinations. Support a single unambiguous group of loose login inputs for script-handled logins. Save object identities and the nonce for the prepared target. Reclassify before writing, compare identities and action, and validate the complete field set before changing values.

- [form.ts](../../../extensions/browser/lib/form.ts) — `visitLoginForm`
- [background.ts](../../../extensions/browser/entrypoints/background.ts) — `inject`
- [Tests in built.mjs](../../../extensions/browser/tests/built.mjs) — `pageFunctionSource`
- [Tests in extension.test.mjs](../../../extensions/browser/tests/extension.test.mjs)

## [DES-DELIVERY] Ticket and acknowledgement

<!-- @see spec.md [FR-4] [FR-5] [NFR-2] -->

Authenticate on a native port, request approval and obtain a ticket. Reconfirm the active tab, document and fields before redeeming. Recheck again before injecting the login. Acknowledge receipt with the observed outcome. A cancelled write is distinct from an interrupted acknowledgement. A failed write may already have exposed values to page scripts. The [desktop approval contract](../320-approvals/spec.md) governs decisions.

- [background.ts](../../../extensions/browser/entrypoints/background.ts) — `fill`
- [native.ts](../../../extensions/browser/lib/native.ts) — `openHost`
- [Tests in leak.mjs](../../../extensions/browser/tests/leak.mjs) — `judge`
- [Tests in extension.test.mjs](../../../extensions/browser/tests/extension.test.mjs)

## [DES-HOST] Native messaging

<!-- @see spec.md [NFR-1] [NFR-2] -->

The native host checks the browser launch form and admits only the browser operation set. Native frames and desktop transport have distinct framing. Match each reply to the pending operation and its allowed result before forwarding it. Closing the native connection releases a pending request. The caller argument check alone cannot establish a user gesture.

- [main.rs](../../../crates/oxidevault-native-host/src/main.rs) — `caller_allowed`, `read_native`, `expected`, `admits`, `bridge`
- [protocol.ts](../../../extensions/browser/lib/protocol.ts) — `parseReply`
- [Tests in bridge.rs](../../../crates/oxidevault-native-host/tests/bridge.rs) — `wrong_extension_and_oversized_frames_never_produce_diagnostics_or_payloads`, `browser_sequence_uses_one_connection_and_disconnect_closes_a_pending_approval`

## Related files

| Area | Files |
| --- | --- |
| Extension pages | [options/index.html](../../../extensions/browser/entrypoints/options/index.html), [popup/index.html](../../../extensions/browser/entrypoints/popup/index.html), [welcome/index.html](../../../extensions/browser/entrypoints/welcome/index.html) |
| Presentation and messages | [style.css](../../../extensions/browser/entrypoints/popup/style.css), [guide.css](../../../extensions/browser/lib/guide.css), [messages.ts](../../../extensions/browser/lib/messages.ts), [make-icons.mjs](../../../extensions/browser/scripts/make-icons.mjs) |
| Local browser setup | [browser-demo.mjs](../../../fixtures/local-access/browser-demo.mjs), [login-page.mjs](../../../fixtures/local-access/login-page.mjs), [fixture-host.cjs](../../../extensions/browser/tests/fixture-host.cjs) |
| Browser checks | [browser-fixture.mjs](../../../extensions/browser/tests/browser-fixture.mjs), [browser-smoke.mjs](../../../extensions/browser/tests/browser-smoke.mjs) |
| Desktop integration | [browser_e2e.rs](../../../crates/oxidevault-app/tests/browser_e2e.rs), [desktop-smoke.mjs](../../../extensions/browser/tests/desktop-smoke.mjs), [desktop-steps.mjs](../../../extensions/browser/tests/desktop-steps.mjs) |
| Firefox integration | [firefox-fixture.mjs](../../../extensions/browser/tests/firefox-fixture.mjs), [firefox-smoke.mjs](../../../extensions/browser/tests/firefox-smoke.mjs), [firefox-steps.mjs](../../../extensions/browser/tests/firefox-steps.mjs) |
| Output checks | [firefox-leak.mjs](../../../extensions/browser/tests/firefox-leak.mjs), [leak-desktop.mjs](../../../extensions/browser/tests/leak-desktop.mjs), [leak-drivers.mjs](../../../extensions/browser/tests/leak-drivers.mjs) |
