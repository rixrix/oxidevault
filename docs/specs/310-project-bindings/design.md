---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:28.000Z"
updated_at: "2027-01-02T03:51:24.000Z"
tags: ["310-project-bindings"]
spec: spec.md
---

# Project bindings — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

[template.rs](../../../crates/oxidevault-access/src/template.rs) selects the file with `file_name`. A name contains 1–32 lowercase ASCII letters, digits, underscores or hyphens and starts with a letter or digit. The unnamed environment and the name `default` are distinct. `Template::parse` caps input at 65,536 bytes and 128 assignments. It treats `{{api}}` as one alias. Mixed text around an alias is invalid. The parser retains literals separately and rejects [reserved keys](../../../crates/oxidevault-access/tests/template_reserved.rs).

`purpose` reads only the immediately preceding comment, removes unsafe display characters, excludes commented assignments and caps the result at 256 bytes. Ordinary comments can still be displayed. The [desktop description operation](../../../crates/oxidevault-app/src/access/mod.rs) returns purposes and binding metadata. Use comments for descriptions only.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-5] -->

The CLI and desktop share the template parser. The desktop owns enrollment and mappings. It resolves the selected fields in the current vault and checks the project again at release.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

The Projects tab distinguishes a missing binding from a mapping that the template no longer uses. For a linked checkout, a separate card shows the source, destination and proposed mappings before copying.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

Adding the folder and copying bindings are separate writes. The first decision survives if the person declines the second or a source changes.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

A `Project` identifies a vault by path and root, then a folder and optional environment. A `Binding` adds the alias and purpose to that scope and references an entry and field. An absent environment selects the unnamed template.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

In the [shared protocol](../../../crates/oxidevault-access/src/protocol.rs), `ShowProject` carries the folder and optional environment. `CheckBindings` returns alias states. `Describe` returns the key metadata in key order. None of these requests releases field values.

## [DES-ADD] Enrollment and refusal

<!-- @see spec.md [FR-2] [NFR-1] -->

In [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs), `show_project` shares the desktop queue and per-client slot with approvals. `confirm_project` consumes the applicable card before adding the path. `decline_project` starts a 30-second quiet period. A waiting response gives the remaining whole seconds rounded up. The [Projects tab](../../../crates/oxidevault-app/src/access/ui/projects.rs) also supports choosing a folder directly. A known project can receive focus without an extra stored copy.

## [DES-BIND] Binding identity and lifecycle

<!-- @see spec.md [FR-3] [FR-5] [NFR-1] -->

[BindingProject and DesktopAccess](../../../crates/oxidevault-app/src/access/mod.rs) tie a picker to a directory identity. `bind` checks it again and resolves the entry and field in the current vault. [The picker](../../../crates/oxidevault-app/src/access/ui/bind.rs) presents one alias at a time. `project_aliases` reconciles the template with recorded mappings, including keys that no longer appear. A workflow binding belongs to the unnamed environment.

`pause_project` stops use and ends affected approvals. The pause lasts in memory until resume, lock or turn-off. Resuming allows fresh requests. [store.rs](../../../crates/oxidevault-app/src/access/store.rs) implements `remove_project` as one transaction covering the project and its bindings. A failed write must leave the recorded state intact.

## [DES-COPY] Linked checkout copy

<!-- @see spec.md [FR-4] [NFR-1] -->

[checkout.rs](../../../crates/oxidevault-app/src/access/checkout.rs) checks common Git storage, reciprocal worktree pointers and the project’s relative path. [worktree.rs](../../../crates/oxidevault-app/src/access/worktree.rs) uses `unique` to compare the template bytes of eligible sources in the same environment under a bounded deadline. `worktree_offer` requires a destination without existing bindings and a complete source mapping for run aliases. Ambiguous matches, unavailable candidates or a missed deadline leave manual binding available.

`copy_worktree` rechecks the proposed scope and source before committing the copy. [store.rs](../../../crates/oxidevault-app/src/access/store.rs) records the result with the new binding references. The desktop never transfers a timed approval or a workflow destination through this path.

## [DES-RUN] Launch inputs

<!-- @see spec.md [FR-5] [NFR-1] -->

In [launch.rs](../../../crates/oxidevault-app/src/access/launch.rs), `prepare` records the project identity and template digest. `recheck` compares the directory and current template against that scope. The [broker](../../../crates/oxidevault-app/src/access/mod.rs) also checks the executable and mapped fields before delivery. Executable identity does not freeze dependencies, interpreter input or working files. Review the code and folder shown on the card before allowing a command.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] -->

The shared parser lives in `oxidevault-access`. The desktop keeps enrollment, mapping, persistence and launch checks in `oxidevault-app/src/access`.

| Area | Files |
| --- | --- |
| Eligible fields and copied mappings | [access_projection.rs](../../../crates/oxidevault-core/tests/access_projection.rs), [copy.rs](../../../crates/oxidevault-app/src/access/ui/copy.rs) |
| Setup acceptance and shared steps | [local_access_setup_e2e.rs](../../../crates/oxidevault-app/tests/local_access_setup_e2e.rs), [access_flow.rs](../../../crates/oxidevault-app/tests/support/access_flow.rs) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-3] [FR-4] [FR-5] -->

Field selection depends on the open vault. The optional copy path needs consistent Git metadata and exactly one eligible source. A run also requires an independent [approval](../320-approvals/design.md).

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-4] [FR-5] [NFR-1] -->

Branch names help identify checkouts on screen. The copy decision relies on verified worktree relationships and matching templates. A project author controls comments, so keep sensitive text out of descriptions.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] [FR-3] [FR-5] -->

If the folder changes while the picker is open, reopen the intended directory before binding. If a waiting launch has stale inputs, correct the project and submit a fresh request.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

| Test source | Observable result |
| --- | --- |
| [Template validation](../../../crates/oxidevault-access/tests/template_reserved.rs) | `every_reserved_key_and_prefixed_key_is_refused_with_its_line_and_name` checks refusal without copying source text into errors. |
| [Enrollment and binding](../../../crates/oxidevault-app/src/access/mod.rs) | `show_project_holds_one_request_per_pair_and_reads_nothing_until_confirmed` checks consent. `binding_requires_the_enrolled_directory_that_the_picker_opened` checks directory replacement. |
| [Linked checkout](../../../crates/oxidevault-app/src/access/tests/worktree_tests.rs) | `worktree_copy_refusal_changes_and_failed_append_preserve_the_added_folder` checks recovery after an incomplete copy. |
| [Persistence](../../../crates/oxidevault-app/src/access/store.rs) | `removing_a_project_removes_its_bindings_in_one_write` checks removal as a unit. |
| [Environment separation](../../../crates/oxidevault-app/src/access/launch.rs) | `an_approved_plan_for_one_environment_cannot_release_for_another` checks a mismatched request. |
| Project description in [mod.rs](../../../crates/oxidevault-app/src/access/mod.rs) | `describe_lists_keys_and_purposes_and_no_value` checks the metadata-only response. |

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

In the development preview, enroll each folder and environment separately. Pause to suspend use temporarily. Remove the project to discard its stored mappings without removing the other checkout.
