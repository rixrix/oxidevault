---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:58.120Z"
tags: ["410-agent-tools"]
spec: spec.md
---

# Agent guidance and project checks design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Opt-in instructions

<!-- @see spec.md [FR-1] [NFR-1] -->

Printed guidance comes from the build’s embedded texts. The [skill](../../../crates/oxidevault-cli/assets/agents/skill.md) includes the build identifier when printed. The shorter [instructions](../../../crates/oxidevault-cli/assets/agents/instructions.md) describe the same approval boundary. The user decides whether to install it in a trusted location. Use [terminal diagnostics](../400-cli-and-terminal/spec.md) to check a skill build. Printed [hook examples](../../../crates/oxidevault-cli/assets/agents/hooks.md) describe supported inputs and their limits. A real host’s settings, execution mode and observed behaviour require separate verification.

- [agent.rs](../../../crates/oxidevault-cli/src/agent.rs) — `show`
- [Tests in agent_pack.rs](../../../crates/oxidevault-cli/tests/agent_pack.rs) — `no_command_writes_a_file`, `hooks_are_opt_in_and_name_the_correct_offline_check`

## [DES-COMMAND] Command and hook boundaries

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

The command reader waits for EOF with one byte of overflow detection. Splitting preserves literal arguments for matching without invoking a shell. Hook routing precedes generic command parsing so malformed options receive the fixed host response. Validate the event before passing its command through the same checker. Report a finding by position and category.

- [command_check.rs](../../../crates/oxidevault-cli/src/command_check.rs) — `read`, `check`
- [hook.rs](../../../crates/oxidevault-cli/src/hook.rs) — `dispatch`
- [Tests in command_check.rs](../../../crates/oxidevault-cli/tests/command_check.rs) — `input_never_runs_or_expands`, `findings_name_the_argument_without_repeating_it`
- [Tests in hooks.rs](../../../crates/oxidevault-cli/tests/hooks.rs) — `both_hosts_use_the_same_offline_guard_without_echo_or_execution`, `command_and_envelope_have_independent_byte_limits`

## [DES-FILES] Working files and index

<!-- @see spec.md [FR-4] [NFR-1] -->

Keep the worktree and index as separate sources. Read the index by staged object ID. Skip links and Git internals during traversal. Binary and oversize files are skipped, while an unreadable repository can make the traversal incomplete. Container notes describe simple root `.dockerignore` cases only. A complete report can still contain skips. Inspect them before relying on coverage.

- [scan.rs](../../../crates/oxidevault-cli/src/scan.rs) — `run`, `walk`, `container`
- [index.rs](../../../crates/oxidevault-cli/src/scan/index.rs) — `visit`, `changes`
- [Tests in scan.rs](../../../crates/oxidevault-cli/tests/scan.rs) — `index_only_and_working_findings_stay_separate_and_read_only`, `broken_index_is_incomplete`

## [DES-EXACT] Desktop comparison

<!-- @see spec.md [FR-5] [NFR-1] [NFR-2] -->

Select project-relative paths, including hidden and ignored regular files. Exclude Git metadata, links, staged blobs and additional home settings. Check the encoded request before connecting. Ask the desktop once and validate the receipt against the original path set. The CLI prints counts of examined, skipped and excluded files and values left out of comparison. Correct a size failure by reducing the scope before making a new request.

- [exact.rs](../../../crates/oxidevault-cli/src/scan/exact.rs) — `select`, `run`
- [render.rs](../../../crates/oxidevault-cli/src/render.rs) — `scan_receipt`
- [Tests in scan_exact.rs](../../../crates/oxidevault-cli/tests/scan_exact.rs) — `scan_exact_rejects_unrelated_incomplete_and_disclosing_receipts`, `scan_exact_never_retries_or_falls_back_after_refusal`

## [DES-LOOKUP] Workflow status

<!-- @see spec.md [FR-6] [NFR-1] -->

The command parser checks the requested revision. Dispatch binds the operation to the current project, alias and revision. An authenticated request waits for desktop approval. A reply of the wrong type is a transport failure. The provider credential stays on the desktop.

- [args.rs](../../../crates/oxidevault-cli/src/args.rs) — `parse`
- [main.rs](../../../crates/oxidevault-cli/src/main.rs) — `dispatch`
- [Tests in guide.rs](../../../crates/oxidevault-cli/tests/guide.rs) — `the_waiting_line_is_printed_once_without_control_characters`

## Related files

| Area | Files |
| --- | --- |
| Shared offline checks and hook events | [encoding.rs](../../../crates/oxidevault-access/src/encoding.rs), [hooks.rs](../../../crates/oxidevault-access/src/hooks.rs), [matchers.rs](../../../crates/oxidevault-access/src/matchers.rs) |
