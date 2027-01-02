---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:01.000Z"
tags: ["400-cli-and-terminal"]
spec: spec.md
---

# Command line and terminal monitor — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

The parser separates CLI options from the child argument vector. Dispatch keeps help and syntax checks local. The selected environment scopes the template and request together. A template is read from the project, so a caller cannot supply an unrelated path. Agent-specific commands and the Git helper have their own contracts in [agent tools](../410-agent-tools/spec.md) and [Git over HTTPS](../420-git-helper/spec.md).

- [args.rs](../../../crates/oxidevault-cli/src/args.rs) — `parse`
- [main.rs](../../../crates/oxidevault-cli/src/main.rs) — `dispatch`, `check`
- [Tests in check.rs](../../../crates/oxidevault-cli/tests/check.rs) — `template_must_be_a_regular_file_inside_the_project`
- [Tests in phase4.rs](../../../crates/oxidevault-cli/tests/phase4.rs) — `all_shells_have_completions`

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-2] [FR-3] [FR-5] [FR-7] -->

`oxidevault-cli` reads the project template and requests live operations over [Local Access](../300-local-access/design.md). The desktop decides whether to release inputs. The CLI starts the child locally. `oxidevault-tui` polls the desktop for a read-only view.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-3] [FR-4] [FR-7] [NFR-1] -->

Use `setup` for interactive guidance and `diagnose` or `doctor` for the first failed check. In `watch`, switch between views and press `q` to leave. A waiting request points the person back to the desktop.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-5] [FR-6] -->

An offline check validates syntax without claiming that bindings are ready. For a launch, the desktop reports the pairing use so the CLI can enforce masking even if a caller asks for less.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-3] [FR-5] [FR-6] [FR-7] -->

A label selects a pairing. A launch names the project, optional environment, executable, argument vector and masking level. The monitor reads an overview of pending work, projects, approvals and activity without receiving the child environment.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-4] [FR-5] [NFR-1] -->

On commands supporting `--json`, stdout carries the result document. Guidance goes to stderr. For `run`, the arguments after `--` belong to the child and the command preserves its exit status.

## [DES-PAIR] Pairing and setup

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

`OXIDEVAULT_CLIENT` selects a label of 1–32 lowercase ASCII letters, digits, hyphens or underscores. Each label selects its own token location. Pairing needs a desktop pairing window and interactive comparison. Setup can reconnect while awaiting alias bindings. A closed window, cancelled setup or missing binding leaves the person to resume deliberately.

- [client.rs](../../../crates/oxidevault-cli/src/client.rs) — `select_label`, `pair`
- [status.rs](../../../crates/oxidevault-cli/src/status.rs) — `setup`
- [Tests in guide.rs](../../../crates/oxidevault-cli/tests/guide.rs) — `setup_reconnects_when_the_desktop_closes_the_connection_and_reports_each_alias_once`
- [Tests in terminal_client.rs](../../../crates/oxidevault-cli/tests/terminal_client.rs) — `enrollment_persists_bearer_only_after_comparison`, `each_labelled_session_presents_its_own_token_and_a_full_desktop_names_the_limit`
- [Tests in session.rs](../../../crates/oxidevault-cli/tests/session.rs) — `a_session_admits_the_client_and_any_other_answer_is_refused`

## [DES-READ] Metadata and error reporting

<!-- @see spec.md [FR-4] [NFR-1] -->

Status reports desktop, Local Access, vault, pairing and alias state in that order. A listed key can still be unready. The purpose in a key description comes from template comments, so authors should keep comments free of secrets. Diagnostics compare protocol and build, and can check a named interpreter without starting the program. The renderer separates result data from guidance and honours `NO_COLOR`. When the broker supplies a wait, preserve the code and retry interval in the relevant refusal reports.

- [status.rs](../../../crates/oxidevault-cli/src/status.rs) — `status`, `status_all`, `projects`
- [describe.rs](../../../crates/oxidevault-cli/src/describe.rs) — `describe`
- [diagnose.rs](../../../crates/oxidevault-cli/src/diagnose.rs) — `diagnose`, `pause_row`
- [main.rs](../../../crates/oxidevault-cli/src/main.rs) — `refusal`
- [guide.rs](../../../crates/oxidevault-cli/src/guide.rs) — `wait_message`, `version_message`, `unreachable`
- [render.rs](../../../crates/oxidevault-cli/src/render.rs) — `status_json`
- [Tests in diagnose.rs](../../../crates/oxidevault-cli/tests/diagnose.rs) — `an_answer_without_a_vault_state_is_not_reported_as_ready`
- [Tests in render.rs](../../../crates/oxidevault-cli/tests/render.rs) — `every_command_keeps_its_streams_apart`
- [Tests in describe.rs](../../../crates/oxidevault-cli/tests/describe.rs) — `the_keys_are_listed_with_kind_alias_purpose_and_state`
- [Tests in wait_refusals.rs](../../../crates/oxidevault-cli/tests/wait_refusals.rs) — `projects_json_adds_the_code_and_the_wait_and_keeps_its_other_members`

## [DES-RUN] One approved launch

<!-- @see spec.md [FR-5] [FR-6] [NFR-2] -->

Resolve the executable and check script interpreter availability before asking for release. Bind the request to the directory, template and program identity. Recheck before execution. A changed plan stops the launch. Start from a fixed search path, account home and eligible temporary, terminal and locale settings, then apply the template. Distinguish an explicit approval from a grant on stderr. A denial ends the attempt.

- [run.rs](../../../crates/oxidevault-cli/src/run.rs) — `launch`, `child_environment`
- [interpreter.rs](../../../crates/oxidevault-cli/src/interpreter.rs) — `missing`
- [Tests in terminal_client.rs](../../../crates/oxidevault-cli/tests/terminal_client.rs) — `foreground_cli_runs_child_once_and_preserves_exit_code`, `an_acknowledged_release_still_refuses_an_implicit_shell_or_replaced_project`
- [Tests in child_environment.rs](../../../crates/oxidevault-cli/tests/child_environment.rs) — `the_child_receives_the_baseline_present_in_the_caller_and_the_template_keys`

## [DES-MASK] Stream handling and cleanup

<!-- @see spec.md [FR-6] [NFR-2] -->

Apply masking to captured streams. The byte filter holds possible match prefixes between chunks and replaces recognised whole values and common encoded forms with `[masked]`. Inputs declared as literals are outside this guarantee. A fully masked command runs without a controlling terminal. Explicit `--mask` also starts a worker before authentication to handle the loss of the launcher. An uncatchable signal to that worker is outside this protection. The parent limits how long inherited writers can delay shutdown. An output failure stops the affected command group.

- [run.rs](../../../crates/oxidevault-cli/src/run.rs) — `applied`
- [mask.rs](../../../crates/oxidevault-cli/src/mask.rs) — `push`, `finish`, `every_form_is_masked_at_every_split`
- [spawn.rs](../../../crates/oxidevault-cli/src/spawn.rs) — `start`
- [launcher.rs](../../../crates/oxidevault-cli/src/spawn/launcher.rs) — `supervise`
- [Tests in masking.rs](../../../crates/oxidevault-cli/tests/masking.rs) — `a_supervised_agent_run_masks_both_streams_and_preserves_status`, `a_killed_masked_launcher_leaves_no_silent_group`, `an_abandoned_stream_does_not_flush_a_partial_match`

## [DES-WATCH] Read-only terminal view

<!-- @see spec.md [FR-7] [NFR-1] -->

Resolve the companion alongside the running CLI. The monitor polls for an authenticated overview, replaces the latest response and clears the data after two seconds without a fresh sample. Input switches views or leaves the screen. Only the desktop makes decisions. A terminal guard restores state even after partial setup or unwinding.

- [watch.rs](../../../crates/oxidevault-cli/src/watch.rs) — `launch`
- [main.rs](../../../crates/oxidevault-tui/src/main.rs) — `poll`
- [view.rs](../../../crates/oxidevault-tui/src/view.rs) — `expire`
- [terminal.rs](../../../crates/oxidevault-tui/src/terminal.rs) — `restore`
- [Tests in tests.rs](../../../crates/oxidevault-tui/src/view/tests.rs) — `lost_or_stale_connections_clear_rows_and_paste_is_inert`
- [Tests in redirect.rs](../../../crates/oxidevault-tui/tests/redirect.rs) — `redirected_view_has_no_screen_or_control_sequences`

## [DES-FILES] File Structure

<!-- @see spec.md [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] -->

| Area | Files |
| --- | --- |
| Shared view model and terminal fixtures | [view.rs](../../../crates/oxidevault-access/src/view.rs), [harness.rs](../../../crates/oxidevault-cli/tests/fixtures/harness.rs), [cli.rs](../../../crates/oxidevault-app/tests/support/cli.rs) |
| Process launch and environment | [launch_e2e.rs](../../../crates/oxidevault-app/tests/launch_e2e.rs), [launch_probe.rs](../../../crates/oxidevault-app/tests/support/launch_probe.rs), [caller.sh](../../../crates/oxidevault-app/tests/probes/caller.sh), [environment_keys.awk](../../../crates/oxidevault-app/tests/probes/environment_keys.awk), [terminal_child.py](../../../crates/oxidevault-app/tests/probes/terminal_child.py) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-2] [FR-3] [FR-5] [FR-7] -->

The CLI shares the [template rules](../310-project-bindings/design.md) with the desktop. A run needs a resolvable executable. `watch` needs `oxidevault-tui` beside the CLI and a terminal for both input and output.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-4] [FR-5] [FR-6] [NFR-1] [NFR-2] -->

Keep secrets out of arguments and template comments. The approved child can store, transform or transmit its inputs. Stream filtering only reduces accidental disclosure in the output it captures.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-3] [FR-4] [FR-5] [FR-7] -->

Resume interrupted setup explicitly. Check the reported wait before retrying a paused request. A stale plan requires a new launch request. The monitor clears stale rows if the desktop stops responding.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [NFR-1] [NFR-2] -->

Use the linked CLI tests to distinguish local syntax success from a ready pairing. In the launch tests, compare child arguments, environment, both output streams and exit status. Monitor tests check disconnects and redirected output independently.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-3] [FR-7] -->

Install matching preview tools alongside the Apple silicon macOS development app. `check --offline` remains available without pairing. Quit the monitor to restore the terminal and revoke the pairing on the desktop to end access.
