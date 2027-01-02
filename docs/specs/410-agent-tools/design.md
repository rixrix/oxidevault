---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:01.000Z"
tags: ["410-agent-tools"]
spec: spec.md
---

# Agent guidance and project checks — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

Printed guidance comes from the build’s embedded texts. The [skill](../../../crates/oxidevault-cli/assets/agents/skill.md) includes the build identifier when printed. The shorter [instructions](../../../crates/oxidevault-cli/assets/agents/instructions.md) describe the same approval boundary. The user decides whether to install it in a trusted location. Use [terminal diagnostics](../400-cli-and-terminal/spec.md) to check a skill build. Printed [hook examples](../../../crates/oxidevault-cli/assets/agents/hooks.md) describe supported inputs and their limits. A real host’s settings, execution mode and observed behaviour require separate verification.

- [agent.rs](../../../crates/oxidevault-cli/src/agent.rs) — `show`
- [Tests in agent_pack.rs](../../../crates/oxidevault-cli/tests/agent_pack.rs) — `no_command_writes_a_file`, `hooks_are_opt_in_and_name_the_correct_offline_check`

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] -->

The CLI checks command text, hook events and files locally. Only exact comparison and workflow lookup cross the [desktop approval boundary](../320-approvals/design.md#des-scope-operation-specific-decisions). The desktop reads selected files or queries the provider.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-3] [FR-4] [FR-5] [NFR-1] -->

`agent show` prints text for review. The hook writes a fixed warning on refusal. File reports identify where to look, while an exact scan directs the person to the desktop for matches.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

A hook and a direct command use the same offline checker, but their callers expect different exit codes. Reading staged objects separately catches findings that a later edit has removed from the working file.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-4] [FR-5] [FR-6] [NFR-1] [NFR-2] -->

A file finding has a source, path, one-based line and kind. An exact request names the project, optional environment and sorted relative paths. A workflow request uses the project, binding and revision.

## [DES-API] API Contracts

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [NFR-2] -->

A command finding or invalid input returns 6. The corresponding hook refusal returns 2. An incomplete file traversal returns 5. In the [desktop protocol](../../../crates/oxidevault-access/src/protocol.rs), `Scanned` reports examined files, skipped paths and whether short values were omitted. `Workflow` carries status, optional conclusion and optional failed job.

## [DES-COMMAND] Command and hook boundaries

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

The command reader waits for EOF with one byte of overflow detection. Splitting preserves literal arguments for matching without invoking a shell. Hook routing precedes generic command parsing so malformed options receive the fixed host response. Validate the event before passing its command through the same checker. Report a finding by position and category.

- [command_check.rs](../../../crates/oxidevault-cli/src/command_check.rs) — `read`, `check`
- [hook.rs](../../../crates/oxidevault-cli/src/hook.rs) — `dispatch`
- [Tests in command_check.rs](../../../crates/oxidevault-cli/tests/command_check.rs) — `input_never_runs_or_expands`, `findings_name_the_argument_without_repeating_it`
- [Tests in hooks.rs](../../../crates/oxidevault-cli/tests/hooks.rs) — `both_hosts_use_the_same_offline_guard_without_echo_or_execution`, `command_and_envelope_have_independent_byte_limits`

## [DES-FILES] File Structure

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [NFR-1] -->

Keep the worktree and index as separate sources. Read the index by staged object ID. Skip links and Git internals during traversal. Binary and oversize files are skipped, while an unreadable repository can make the traversal incomplete. Container notes describe simple root `.dockerignore` cases only. A complete report can still contain skips. Inspect them before relying on coverage.

- [scan.rs](../../../crates/oxidevault-cli/src/scan.rs) — `run`, `walk`, `container`
- [index.rs](../../../crates/oxidevault-cli/src/scan/index.rs) — `visit`, `changes`
- [Tests in scan.rs](../../../crates/oxidevault-cli/tests/scan.rs) — `index_only_and_working_findings_stay_separate_and_read_only`, `broken_index_is_incomplete`

| Area | Files |
| --- | --- |
| Shared offline checks and hook events | [encoding.rs](../../../crates/oxidevault-access/src/encoding.rs), [hooks.rs](../../../crates/oxidevault-access/src/hooks.rs), [matchers.rs](../../../crates/oxidevault-access/src/matchers.rs) |

## [DES-EXACT] Desktop comparison

<!-- @see spec.md [FR-5] [NFR-1] [NFR-2] -->

Select project-relative paths, including hidden and ignored regular files. Exclude Git metadata, links, staged blobs and additional home settings. Check the encoded request before connecting. Ask the desktop once and validate the receipt against the original path set. The CLI counts examined, skipped and excluded files. It flags whether any bound value was too short to compare. Correct a size failure by reducing the scope before making a new request.

- [exact.rs](../../../crates/oxidevault-cli/src/scan/exact.rs) — `select`, `run`
- [render.rs](../../../crates/oxidevault-cli/src/render.rs) — `scan_receipt`
- [Tests in scan_exact.rs](../../../crates/oxidevault-cli/tests/scan_exact.rs) — `scan_exact_rejects_unrelated_incomplete_and_disclosing_receipts`, `scan_exact_never_retries_or_falls_back_after_refusal`

## [DES-LOOKUP] Workflow status

<!-- @see spec.md [FR-6] [NFR-1] -->

The command parser checks the requested revision. Dispatch binds the operation to the current project, alias and revision. An authenticated request waits for desktop approval. A reply of the wrong type is a transport failure. The provider credential stays on the desktop.

- [args.rs](../../../crates/oxidevault-cli/src/args.rs) — `parse`
- [main.rs](../../../crates/oxidevault-cli/src/main.rs) — `dispatch`
- [Tests in guide.rs](../../../crates/oxidevault-cli/tests/guide.rs) — `the_waiting_line_is_printed_once_without_control_characters`

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-3] [FR-4] [FR-5] [FR-6] -->

A hook relies on the host sending a supported Bash event. Staged checks use Git to read the index. Exact comparison and workflow lookup require a paired terminal and the relevant [project bindings](../310-project-bindings/spec.md).

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

The checker never executes the proposed command. A clean result covers only recognised patterns in checked input. Host history, omitted events and skipped files remain outside that result.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-3] [FR-4] [FR-5] [FR-6] -->

Treat an unreadable index as incomplete coverage. Reject an inconsistent receipt or unexpected workflow reply. After a refused exact comparison, a new request needs its own approval.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [NFR-1] [NFR-2] -->

Compare direct checks and hook responses on the same synthetic command. Stage a finding, remove it from the working file and check the two reports separately. Exercise invalid receipts and refused lookups without exposing the input or provider credential.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-3] [FR-5] [FR-6] -->

Users review the printed examples and choose whether to install them. Check the host’s actual execution mode before relying on a hook. Live requests require the Apple silicon macOS development preview.
