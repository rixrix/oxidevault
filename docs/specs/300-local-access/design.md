---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:50.000Z"
updated_at: "2027-01-02T03:50:52.000Z"
tags: ["300-local-access"]
spec: spec.md
---

# Local Access — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

[DesktopAccess in mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) controls the session. `enable` checks the development build, vault path and root, verifies an owner-only directory, starts the listener and records the transition. A locked endpoint retained for a [held approval](../320-approvals/design.md#des-lock-lock-and-reopen) may rejoin the same vault. Switching vaults ends the old scope. `disable` shuts down the service. A previously delivered value cannot be recalled.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-3] -->

A terminal client or browser host connects to the local Unix socket. I/O workers pass requests to the desktop foreground, where the broker checks the active vault and handles decisions.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] [FR-4] [FR-5] -->

The [Local Access screen](../../../crates/oxidevault-app/src/access/ui.rs) separates the [setup guide](../../../crates/oxidevault-app/src/access/ui/guide.rs), [client controls](../../../crates/oxidevault-app/src/access/ui/clients.rs), [project management](../../../crates/oxidevault-app/src/access/ui/projects.rs), [browser registration](../../../crates/oxidevault-app/src/access/ui/browsers.rs) and [activity](../../../crates/oxidevault-app/src/access/ui/activity.rs). The [binding design](../310-project-bindings/design.md) covers project identity. The guide follows the chosen track. Completing the browser track does not require a terminal project.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] [FR-5] -->

Pairing identifies a client across sessions. Enabling the broker and approving an operation remain separate decisions so a saved pairing cannot reopen access. History records what the desktop observed.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-2] [FR-5] [NFR-1] -->

A `Pair` stores an identifier, role and credential digest with optional client and use metadata. An event records the vault, peer, operation and outcome. The raw credential and field values stay out of this store.

## [DES-API] API Contracts

<!-- @see spec.md [FR-3] [FR-4] -->

`DoctorProbe` returns protocol and build information, with additional state according to the caller’s access. `ClientOverview` requires a paired terminal and returns only its own view.

## [DES-PAIR] Enrollment and revocation

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

In [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs), `pair` opens a 120-second enrollment window for one role. `request` associates the challenge with the connection. The person checks the comparison code and confirms on the desktop. A client label selects a separate terminal credential file. It does not prove the identity of a process. [credential.rs](../../../crates/oxidevault-access/src/credential.rs) handles terminal storage. [registration.rs](../../../crates/oxidevault-app/src/access/registration.rs) keeps native messaging registration separate from pairing and checks ownership before changing a manifest.

The [store](../../../crates/oxidevault-app/src/access/store.rs) keeps pair digests and role metadata. The broker authenticates before associating the connection with a pair. `set_client_use` invalidates authority created under the old use. A legacy pairing can be shown as use unset. Git credential requests require an explicit person pairing. `revoke_client` removes the enrollment.

## [DES-WIRE] Connection and frame handling

<!-- @see spec.md [FR-3] [NFR-1] -->

[transport.rs](../../../crates/oxidevault-access/src/transport.rs) verifies the Unix peer and owns the endpoint guard. [server.rs](../../../crates/oxidevault-app/src/access/server.rs) assigns a fresh connection number and routes requests to the foreground. It accepts at most 16 simultaneous connections, four authenticated connections per pairing. It gives a new connection five seconds for its first frame. Waiting for a reply does not give an I/O worker access to the vault.

[protocol.rs](../../../crates/oxidevault-access/src/protocol.rs) defines version 4. `read_incoming` checks bounded frames with a 64 KiB payload limit. An unsupported version can receive a version refusal without reaching an operation handler. The [shared terminal client](../../../crates/oxidevault-access/src/terminal_client.rs) correlates one outstanding request and reply. A protocol mismatch calls for matching builds. Use the build comparison to diagnose mismatched tools. It provides no proof of identity.

## [DES-STATUS] Read-only observations

<!-- @see spec.md [FR-4] [NFR-1] -->

`probe` in [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) withholds project information from unpaired and locked callers. A missing path and an unregistered path produce the same absence of project information. [status.rs](../../../crates/oxidevault-access/src/status.rs) defines the machine-readable status document including a next step for failures.

[overview.rs](../../../crates/oxidevault-app/src/access/overview.rs) scopes `overview` by pairing and limits refreshes to one per 250 ms across its connections. The reply bounds projects, approvals and activity to 64, 8 and 50 rows respectively. Polling consumes neither an approval nor a run. A pending launch can include arguments supplied by the same pairing, so keep secrets out of arguments even when a terminal display omits them.

## [DES-STORE] Administrative history and receipts

<!-- @see spec.md [FR-1] [FR-5] [NFR-1] -->

In [store.rs](../../../crates/oxidevault-app/src/access/store.rs), `update` writes a complete state transaction before exposing the change. Recovery reads complete records. The store rotates at its byte threshold and retains up to 500 completed records with a separate limit of 200 completed grant uses. [history.rs](../../../crates/oxidevault-access/src/history.rs) models administrative targets using names and identifiers. `intent` precedes delivery and `finish` records the observed outcome. The desktop can display metadata about an approval after restart without restoring its authority.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

| Area | Files |
| --- | --- |
| Shared identity and build information | [lib.rs](../../../crates/oxidevault-access/src/lib.rs), [account.rs](../../../crates/oxidevault-access/src/account.rs), [build_id.rs](../../../crates/oxidevault-access/src/build_id.rs) |
| Display sanitisation and overview | [sanitize.rs](../../../crates/oxidevault-access/src/sanitize.rs), [home.rs](../../../crates/oxidevault-app/src/access/ui/home.rs), [columns.rs](../../../crates/oxidevault-app/src/access/ui/columns.rs) |
| Protocol compatibility | [contract_v2.rs](../../../crates/oxidevault-access/tests/contract_v2.rs), [contract_v3.rs](../../../crates/oxidevault-access/tests/contract_v3.rs), [protocol.rs](../../../crates/oxidevault-access/tests/protocol.rs), [status.rs](../../../crates/oxidevault-access/tests/status.rs) |
| Scripted broker and rejection checks | [tests/scripted_broker.rs](../../../crates/oxidevault-access/tests/scripted_broker.rs), [support/scripted_broker.rs](../../../crates/oxidevault-access/tests/support/scripted_broker.rs), [broker_negative.rs](../../../crates/oxidevault-app/tests/broker_negative.rs) |
| Desktop scenarios | [local_access_screen.rs](../../../crates/oxidevault-app/tests/local_access_screen.rs), [local_access_ui.rs](../../../crates/oxidevault-app/tests/local_access_ui.rs), [access_ui.rs](../../../crates/oxidevault-app/tests/support/access_ui.rs) |
| Synthetic walkthrough | [attended.sh](../../../fixtures/local-access/attended.sh) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-3] -->

The endpoint needs an owner-only directory and a verifiable local peer. Terminal credentials and browser native messaging manifests have separate storage and ownership checks.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

A comparison code lets the person confirm the intended enrollment. Labels and build identifiers cannot authenticate a process. Software controlling the same account remains within the trust boundary.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-3] [FR-5] -->

A failed enable record leaves access off. Restore writable storage and enable again. If a delivery receipt never arrives, the history shows an unknown outcome.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

| Test source | Observable result |
| --- | --- |
| [Endpoint ownership](../../../crates/oxidevault-access/tests/local_transport.rs) | `peer_checks_and_duplicate_listener` checks the peer boundary and duplicate-listener handling on macOS. |
| [Wire contract](../../../crates/oxidevault-access/tests/contract_v4.rs) | `version_3_and_version_4_refuse_each_other` verifies incompatible clients do not proceed. |
| [Broker observations](../../../crates/oxidevault-app/src/access/mod.rs) | `the_probe_answers_by_what_the_peer_may_know` checks each level of visibility. |
| [Persistence](../../../crates/oxidevault-app/src/access/store.rs) | `a_failed_write_leaves_neither_the_change_nor_its_record` checks rollback. |
| [Use changes](../../../crates/oxidevault-app/src/access/tests/grant_tests.rs) | `changing_the_use_ends_its_approvals_and_cancels_its_waiting_request` checks that earlier authority ends. |
| Setup guide in [screen_tests.rs](../../../crates/oxidevault-app/src/access/ui/screen_tests.rs) | `the_setup_guide_is_gone_once_a_track_is_complete_and_returns_only_from_show_setup_guide` covers setup completion and deliberate reopening. |

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-2] -->

The broker starts disabled. Only an Apple silicon macOS development build can enable it. To withdraw access, turn it off. Revoke a pairing to prevent its reuse when the broker next starts.
