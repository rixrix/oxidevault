---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["400-cli-and-terminal"]
---

# Command line and terminal monitor

## References

[Design](design.md) · [Feature index](../README.md)

## Problem Statement

A person at a terminal can check the project, request one command and inspect activity without using the terminal as an approval surface. Live operations require the Apple silicon macOS development preview. Production builds keep Local Access disabled. Use `check --offline` to check syntax without a desktop connection.

## User Stories

### Primary Users

People launching commands from a shell and developers monitoring a paired agent.

### Stories

- As a developer, I want to check a template offline so I can fix syntax errors before pairing.
- As a terminal user, I want to see whether my command is waiting for approval so I know when to return to the desktop.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Parse command options before the `--` separator. Preserve the child arguments that follow. Offer help, a version and completion scripts for bash, zsh and fish. | Must Have |
| FR-2 | Select `.env.oxidevault` or the named environment’s template in the current project. Check template syntax offline or report binding readiness online. Reject invalid labels, reserved keys and unsafe template inputs before launch. | Must Have |
| FR-3 | Pair interactively, optionally with `--agent`, and keep the selected terminal label’s pairing separate. `setup` guides the person through pairing and binding and reports each alias as it becomes ready. | Must Have |
| FR-4 | Report readiness with `status`, list environments with `status --all`, list bound folders with `projects` and describe keys, purposes and states with `describe`. `diagnose` and `doctor` identify the first failed check and its next step. | Must Have |
| FR-5 | For `run`, require a desktop decision or a matching active grant, check that the approved plan still matches and launch with the minimal child environment. Preserve the child’s exit status. | Must Have |
| FR-6 | Mask redirected output by default. Allow a person to choose `--mask` or `--no-mask`. An agent pairing always masks both streams and cannot opt out. With explicit `--mask`, supervise the command group even if the launcher exits. | Must Have |
| FR-7 | Open `watch` only on an interactive terminal. Show the paired client’s overview, projects, approvals and activity read-only. Discard stale data and restore terminal state on exit. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Keep values out of discovery results and guidance. Where supported, `--json` writes one document to stdout. Separate waiting messages, hints and errors from the result. | One JSON document on stdout for a supported JSON result. No field values in discovery output. |
| NFR-2 | Masking reduces accidental disclosure in captured output. An approved program still receives its inputs and can transform, store or transmit them. | Recognised bound values split across writes appear as `[masked]` on masked streams. |

## Acceptance Criteria

- [ ] With a disposable project, check a valid template offline, then correct an invalid template and repeat. A successful syntax check says nothing about whether aliases are bound.
- [ ] With two labelled synthetic sessions, verify each sees its own pairing. Cancel setup, reconnect and inspect the missing binding. Piped status must be one parseable document with no synthetic value.
- [ ] Decline a request and verify the child never starts. On a freshly approved request verify the intended child starts once, a caller-only variable is absent, a bound marker is masked across write boundaries and the child status is preserved.
- [ ] Disconnect the monitor and verify old rows disappear. Reopen it after restoring the desktop connection, then quit with `q`. A redirected invocation must emit no terminal control sequences.
- [ ] Check shell completions for bash, zsh and fish. Pass a child option after `--` and verify the child receives it unchanged. Verify an agent pairing refuses `--no-mask`.

## Non-Goals (Out of Scope)

The monitor cannot approve requests. Masking cannot prevent an approved program from using its inputs or protect arbitrary transformations of them.

## Open Questions

None recorded for the terminal commands or monitor.

## Dependencies

Online commands use [Local Access](../300-local-access/spec.md). Launching a command with vault values requires [project bindings](../310-project-bindings/spec.md) and [desktop approval](../320-approvals/spec.md). `watch` needs an interactive terminal and the companion monitor.
