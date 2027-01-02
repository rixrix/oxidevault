---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:58.120Z"
tags: ["400-cli-and-terminal"]
---

# Command line and terminal monitor

A person at a terminal can check the project, request one command and inspect activity without using the terminal as an approval surface. Live operations require the Apple silicon macOS development preview. Production builds keep Local Access disabled. Use `check --offline` to check syntax without a desktop connection.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Parse command options before the `--` separator. Preserve the child arguments that follow. Offer help, a version and completion scripts for bash, zsh and fish. |
| FR-2 | Select `.env.oxidevault` or the named environment’s template in the current project. Check template syntax offline or report binding readiness online. Reject invalid labels, reserved keys and unsafe template inputs before launch. |
| FR-3 | Pair interactively, optionally with `--agent`, and keep the selected terminal label’s pairing separate. `setup` guides the person through pairing and binding and reports each alias as it becomes ready. |
| FR-4 | Report readiness with `status`, list environments with `status --all`, list bound folders with `projects` and describe keys, purposes and states with `describe`. `diagnose` and `doctor` identify the first failed check and its next step. |
| FR-5 | For `run`, require a desktop decision or a matching active grant, check that the approved plan still matches and launch with the minimal child environment. Preserve the child’s exit status. |
| FR-6 | Mask redirected output by default. Allow a person to choose `--mask` or `--no-mask`. An agent pairing always masks both streams and cannot opt out. With explicit `--mask`, supervise the command group even if the launcher exits. |
| FR-7 | Open `watch` only on an interactive terminal. Show the paired client’s overview, projects, approvals and activity read-only. Discard stale data and restore terminal state on exit. |
| NFR-1 | Keep values out of discovery results and guidance. Where supported, `--json` writes one document to stdout. Separate waiting messages, hints and errors from the result. |
| NFR-2 | Masking reduces accidental disclosure in captured output. An approved program still receives its inputs and can transform, store or transmit them. |

## Acceptance examples

- With a disposable project, check a valid template offline, then correct an invalid template and repeat. A successful syntax check says nothing about whether aliases are bound.
- With two labelled synthetic sessions, verify each sees its own pairing. Cancel setup, reconnect and inspect the missing binding. Piped status must be one parseable document with no synthetic value.
- Decline a request and verify the child never starts. On a freshly approved request verify the intended child starts once, a caller-only variable is absent, a bound marker is masked across write boundaries and the child status is preserved.
- Disconnect the monitor and verify old rows disappear. Reopen it after restoring the desktop connection, then quit with `q`. A redirected invocation must emit no terminal control sequences.
