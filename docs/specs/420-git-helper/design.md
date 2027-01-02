---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:09.594Z"
tags: ["420-git-helper"]
spec: spec.md
---

# Git over HTTPS design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Configuration and rollback

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

Inspect the common repository configuration and enumerate linked worktrees. Refuse unsupported environment overrides, locked or prunable worktrees and configuration entries whose origin or order cannot be confirmed. Setup proposes a host-specific empty reset followed by the CLI helper. Review the checkout list before applying the instructions. The printed undo targets those exact values before further edits. Repeat diagnosis after any change to the helper chain.

- [git_config.rs](../../../crates/oxidevault-cli/src/git_config.rs) — `report`, `inspect`
- [Tests in git_credential.rs](../../../crates/oxidevault-cli/tests/git_credential.rs) — `setup_and_undo_share_only_the_repository_config`, `https_push_reaches_only_the_bound_helper_and_undo_restores_both_checkouts`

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

## Related files

| Area | Files |
| --- | --- |
| Synthetic HTTPS server | [git_https.py](../../../crates/oxidevault-cli/tests/fixtures/git_https.py) |
