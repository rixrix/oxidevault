---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:12.000Z"
updated_at: "2027-01-02T03:53:01.000Z"
tags: ["320-approvals"]
spec: spec.md
---

# Desktop approvals — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-2] -->

[policy.rs](../../../crates/oxidevault-app/src/access/policy.rs) bounds the queue at eight items. `enqueue` attaches a process-local ticket to the precomputed payload. A queued item has a 60-second deadline from enqueue. `visible` begins its separate 60-second decision period when shown. `dispatch` moves the approved payload once. The connection, ticket and session generation prevent a late decision or disconnect from releasing a replacement request.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-5] -->

The broker checks request limits before a card or repeat. The foreground queue holds the prepared operation. The desktop alone can approve it, create a timed grant or release the result.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] -->

[waiting.rs](../../../crates/oxidevault-app/src/access/ui/waiting.rs) renders the applicable request above the tabs. The [panel](../../../crates/oxidevault-app/src/access/ui.rs) delays the allow actions for 500 ms when the card appears or the window returns to the front. Deny remains available. [notify.rs](../../../crates/oxidevault-app/src/access/notify.rs) tracks waiting items for the badge and notification request. Notification delivery depends on the platform and permission state. A notification cannot approve a request.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] [FR-6] -->

Only the visible head of the queue accepts a decision. A reconnect cannot transfer a decision to a new ticket. Only a terminal launch can qualify for repeats.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

A pending item records its ticket, connection, optional pairing, plan, queue and display times, and approval state. A timed grant keeps the approved launch scope, lifetime and use count in memory.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] -->

`approve` checks the current visible ticket and marks it once. `deny` removes the current unapproved item. `dispatch` checks the connection and consumes the approved plan during handoff.

## [DES-RELEASE] One-time release

<!-- @see spec.md [FR-2] [FR-6] [NFR-1] -->

[DesktopAccess in mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) routes a decision through `answer` and `release`. The broker checks the client, current vault and [launch inputs](../310-project-bindings/design.md#des-run-launch-inputs) again. [store.rs](../../../crates/oxidevault-app/src/access/store.rs) records intent before handoff. For operations with a delivery receipt, `receipt` correlates the acknowledgement with the connection. Recording intent alone cannot prove delivery or later use. Once a value has left the desktop, stopping approval cannot erase the recipient’s copy.

## [DES-GRANT] Exact repeat rules

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

[timed.rs](../../../crates/oxidevault-app/src/access/ui/timed.rs) offers 15 minutes, 30 minutes, one hour, four hours or a custom time from five minutes to twelve hours. [history.rs](../../../crates/oxidevault-access/src/history.rs) defines `grant_use_limit` as 100 uses per started 15 minutes. The desktop permits up to eight active grants. [grants.rs](../../../crates/oxidevault-app/src/access/grants.rs) compares the pairing, project, environment, program, arguments and masking level in `covers` and checks elapsed time and use count in `spent`. Wall-clock changes do not extend authority. A failed or backwards monotonic reading ends the affected grants.

In [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs), `approve_for` handles creation. The broker checks the stored template, executable identity and bindings in `grant_fault` before serving a repeat through `grant_release`. The broker compares covered entries on changes, at two-second intervals and before use when available. Moving a covered entry or editing even an unrelated field on that entry ends the grant. Pausing the project, removing a mapping, changing the pairing use, switching vaults, quitting or stopping access also ends affected authority.

## [DES-LOCK] Lock and reopen

<!-- @see spec.md [FR-4] [NFR-1] -->

When the person opts in, [grants.rs](../../../crates/oxidevault-app/src/access/grants.rs) keeps a separate wiping holder for the values bound to that grant. Ordinary vault locking still proceeds. `held_only` in [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) checks a matching held launch while the vault is unavailable. It cannot use the holder to answer unrelated requests. `vault_opened` triggers revalidation. A changed value ends access. Dropping the holder clears its copies. The desktop also checks the console owner. If the owner changes or cannot be read, `end_on_user_switch` shuts down access. Switching back requires the user to enable it again.

The [lock strip](../../../crates/oxidevault-app/src/access/ui/lock.rs) exposes a count and Stop all without revealing keys or commands. `stop_all_grants` reduces authority without an unlock. The [unlock report](../../../crates/oxidevault-app/src/access/ui/report.rs) summarises unattended runs. Stopping further runs does not stop an existing child process.

## [DES-LIMIT] Terminal backoff

<!-- @see spec.md [FR-1] [FR-5] -->

[limiter.rs](../../../crates/oxidevault-app/src/access/limiter.rs) checks counted requests in `admit` using rolling one-minute limits of 30 per terminal pairing and 60 across all terminals. Three consecutive denials pause a pairing for five minutes. Six denials within ten minutes pause terminal clients together. Three consecutive unanswered shown cards pause their client until the wait ends or the user returns. The [Clients tab](../../../crates/oxidevault-app/src/access/ui/clients.rs) exposes resume controls. State survives a lock and resets at process exit.

## [DES-SCOPE] Operation-specific decisions

<!-- @see spec.md [FR-2] [FR-6] [NFR-1] -->

A browser ticket in [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) is single-use and bound to the connection, origin, chosen entry and requested fields. [git.rs](../../../crates/oxidevault-app/src/access/git.rs) restricts Git credentials to explicit person pairings and a bound HTTPS host with the exact port choice. `release_git` rechecks the binding. A provided path gives context only. [provider.rs](../../../crates/oxidevault-app/src/access/provider.rs) performs a read-only workflow lookup and returns build information to the caller.

For an exact project comparison, [exact.rs](../../../crates/oxidevault-app/src/access/exact.rs) uses `begin_scan` to start a single approved job and `poll_scan` to handle completion. [scan.rs](../../../crates/oxidevault-app/src/access/scan.rs) confines reads to selected files within the approved project. Short values below 20 bytes are excluded. Findings stay on the desktop. A receipt can report examined and skipped files without disclosing which values matched. A cancelled or invalidated job cannot authorize a later scan.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] -->

The desktop separates queue policy, rate limits and grant matching in `policy.rs`, `limiter.rs` and `grants.rs`. `access/ui/` contains the decision and revocation controls.

| Area | Files |
| --- | --- |
| Detect a change to a bound entry | [revision.rs](../../../crates/oxidevault-core/src/revision.rs), [access_revision.rs](../../../crates/oxidevault-core/tests/access_revision.rs) |
| Grant and Git controls | [grants.rs](../../../crates/oxidevault-app/src/access/ui/grants.rs), [git.rs](../../../crates/oxidevault-app/src/access/ui/git.rs) |
| Decision and scope checks | [grants.rs](../../../crates/oxidevault-app/tests/grants.rs), [many_projects.rs](../../../crates/oxidevault-app/tests/many_projects.rs), [tests.rs](../../../crates/oxidevault-app/src/access/scan/tests.rs), [workflow_e2e.rs](../../../crates/oxidevault-app/src/access/workflow_e2e.rs) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [FR-5] -->

The [Local Access broker](../300-local-access/design.md) supplies authenticated client identity and durable history. Grant checks also need a monotonic clock and the vault entry revisions.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

History carries no reusable permission. Only a grant explicitly marked to continue may hold its own values through lock. Other requests cannot use that holder.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] [FR-3] [FR-5] [NFR-1] -->

A failed intent write blocks release. A missing receipt leaves delivery unknown. A denial ends the attempt. A later operation needs a new request and must respect any pause.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [NFR-1] -->

| Test source | Observable result |
| --- | --- |
| [Queue](../../../crates/oxidevault-app/src/access/policy.rs) | `stale_click_disconnect_and_epoch_change_cannot_dispatch_a_new_operation` exercises cancellation and stale decisions. |
| [Timed approvals](../../../crates/oxidevault-app/src/access/tests/grant_tests.rs) | `the_use_cap_is_enforced_by_real_requests_unlocked_and_locked` and `a_clock_that_cannot_be_read_ends_each_grant_it_was_asked_about` cover both limits. |
| [Rate limits](../../../crates/oxidevault-app/src/access/limiter.rs) | `a_client_has_its_own_rate_and_a_refusal_uses_up_nothing` checks the rolling window. |
| [Git decisions](../../../crates/oxidevault-app/src/access/tests/git_tests.rs) | `an_allowed_request_gives_the_login_once_and_the_next_one_asks_again` checks repeated requests. |
| [Desktop comparison](../../../crates/oxidevault-app/src/access/tests/exact_tests.rs) | `exact_scan_equal_receipts_and_history_for_zero_one_and_many_matches` checks the result boundary. |
| Card input in [card_tests.rs](../../../crates/oxidevault-app/src/access/ui/card_tests.rs) | `neither_allow_action_accepts_input_while_the_card_is_guarded` checks accidental approvals. |
| Lock and reopen in [grant_tests.rs](../../../crates/oxidevault-app/src/access/tests/grant_tests.rs) | `while_locked_only_the_exact_plan_of_a_marked_grant_is_served` checks scope. `after_unlock_a_held_value_that_no_longer_matches_the_vault_is_never_served` checks revalidation. |
| History failure in [grant_tests.rs](../../../crates/oxidevault-app/src/access/tests/grant_tests.rs) | `a_failed_history_write_refuses_the_use_and_ends_the_grant` checks that no value is released. |

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

Timed approvals last at most for the current preview process. Use Stop all to end continued access while locked. After restart, a repeated command requires a new decision.
