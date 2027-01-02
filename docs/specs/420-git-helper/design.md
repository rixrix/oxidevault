---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:52:31.000Z"
tags: ["420-git-helper"]
spec: spec.md
---

# Git over HTTPS — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

Inspect the common repository configuration and enumerate linked worktrees. Refuse unsupported environment overrides, locked or prunable worktrees and configuration entries whose origin or order cannot be confirmed. Setup proposes a host-specific empty reset followed by the CLI helper. Review the checkout list before applying the instructions. The printed undo targets those exact values before further edits. Repeat diagnosis after any change to the helper chain.

- [git_config.rs](../../../crates/oxidevault-cli/src/git_config.rs) — `report`, `inspect`
- [Tests in git_credential.rs](../../../crates/oxidevault-cli/tests/git_credential.rs) — `setup_and_undo_share_only_the_repository_config`, `https_push_reaches_only_the_bound_helper_and_undo_restores_both_checkouts`

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

The CLI reads Git configuration to prepare setup and diagnosis. During a credential request, Git starts the helper, which reads one record from stdin and requests a login from the desktop. Only the helper response goes to Git on stdout.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

The setup report lists the shared file and affected checkouts before showing the proposed commands. The desktop card shows the requested host and any supplied path. Review the host and explicit port on each request.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

Linked checkouts share repository configuration, so diagnosis checks each checkout’s effective order. A successful check describes the current configuration only. The desktop decides each `get` separately.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-3] [FR-4] -->

The [desktop store](../../../crates/oxidevault-app/src/access/store.rs) associates a `GitHost` with a vault, lower-case host and entry field. An explicit `:443` distinguishes a binding from the same host without a port. The optional request path supplies context.

## [DES-API] API Contracts

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

`get` accepts an HTTPS record up to 64 KiB. The helper checks any supplied username against the returned username when both exist. A valid response carries a password and optional username. `store` and `erase` consume input and return no fields.

## [DES-REQUEST] Read one Git record

<!-- @see spec.md [FR-3] [NFR-1] -->

Accept a blank-line terminator or EOF after a complete newline-terminated field. Parse UTF-8, reject control characters, duplicate routing fields and unsupported sensitive inputs. Normalise host case before validating the request. Check the optional path with the protocol limits. A malformed request or an inert operation ends without opening a desktop session.

- [git.rs](../../../crates/oxidevault-cli/src/git.rs) — `record`, `parse`, `bounded_records_require_an_end_and_reject_extra_fields`
- [Tests in git_credential.rs](../../../crates/oxidevault-cli/tests/git_credential.rs) — `invalid_or_inert_inputs_never_connect`, `real_git_can_close_the_helper_pipe_after_the_last_field`

## [DES-REPLY] Desktop approval and result

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

The authenticated client delegates the decision to [desktop approvals](../320-approvals/spec.md). The helper accepts only a credential reply and checks field safety and username consistency before writing. A password-only response can complete an existing Git username. Empty output leaves Git free to continue its own configured flow. Resolve the missing binding or configuration problem before starting a new operation.

- [git.rs](../../../crates/oxidevault-cli/src/git.rs) — `helper`
- [Tests in git_credential.rs](../../../crates/oxidevault-cli/tests/git_credential.rs) — `only_the_approved_get_releases_a_pair`, `existing_username_can_complete_a_password_only_response`, `malformed_response_fields_never_reach_git`

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

The CLI separates configuration inspection in `git_config.rs` from credential input and output in `git.rs`. The [desktop handler](../../../crates/oxidevault-app/src/access/git.rs) checks the pairing and host binding.

| Area | Files |
| --- | --- |
| Synthetic HTTPS server | [git_https.py](../../../crates/oxidevault-cli/tests/fixtures/git_https.py) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-2] [FR-3] -->

Git must expose the effective helper order and linked worktrees. A live request requires an explicit [person pairing](../300-local-access/design.md#des-pair-enrollment-and-revocation) and an eligible vault binding.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [NFR-1] -->

The requester supplies the host and path. The desktop cannot verify the intended Git operation from those fields. Git receives the credential and may pass it to later helpers if the configuration changes.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

If the order or origin is ambiguous, inspect the shared configuration before applying changes. A refused request emits no fields. Git can still proceed through its own configured flow.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

Use a disposable repository and linked checkout to verify setup and undo in both. The synthetic HTTPS test checks helper selection. Scripted replies exercise refusal, malformed fields and a pre-existing username.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

In the development preview, review and apply the host-specific commands manually, then run `diagnose --git`. To roll back, use the printed undo before further edits and verify the previous order in every checkout.
