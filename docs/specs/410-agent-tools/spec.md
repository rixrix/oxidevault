---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["410-agent-tools"]
---

# Agent guidance and project checks

## References

[Design](design.md) · [Feature index](../README.md)

## Problem Statement

A developer can discover the supported workflow, check a proposed command or inspect project files without handing vault contents to a coding tool. The command and file pattern checks run offline. Exact comparison and workflow status require the Apple silicon macOS development preview, a paired client and desktop approval. Production Local Access is disabled.

## User Stories

### Primary Users

Developers reviewing a proposed agent command, staged changes or the files in a project.

### Stories

- As a developer, I want to check a command without running it so I can review a finding before execution.
- As a vault owner, I want to see exact matches on the desktop while the terminal reports only coverage.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Print `agent show skill`, `instructions` or `hooks` on request. Install nothing and write no project settings. Keep installation and trust decisions with the person. | Must Have |
| FR-2 | Read one UTF-8 command of at most 65,536 bytes through EOF for `scan --command`. Neither execute nor expand it. Return 0 for no recognised finding, 6 for a finding or uncheckable input. | Must Have |
| FR-3 | For `scan --hook`, accept a single supported Bash `PreToolUse` event from `claude-code` or `codex` up to 1 MiB. A clean event exits 0 silently. Refuse a finding or ambiguous input with status 2 and one fixed warning on stderr. | Must Have |
| FR-4 | Scan working files and staged changes separately. Report source, path, one-based line and kind without excerpts. Limit each file to 1 MiB. Include the supported home settings only when `--home` is requested. Distinguish incomplete traversal (5), findings (6) and no findings in checked text (0). | Must Have |
| FR-5 | Request `scan --exact` only for regular working files in a bound project. Show matches on the desktop. Return counts to the CLI only after verifying the receipt. No automatic retry or fallback after refusal. | Must Have |
| FR-6 | For `agent workflow-status`, name one binding and a 40-hex revision. Return only workflow status, conclusion and the optional failed job from the approved lookup. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Reports omit command text, matched values and file excerpts. Pattern checks can miss unfamiliar formats. Hooks do not erase host history or cover events the host does not send. | No command text, file excerpts or matched values in findings. |
| NFR-2 | Limit exact comparison to 1–512 paths, 32 KiB of encoded paths and 16 MiB of file data. Report coverage limits, including bound values shorter than 20 bytes omitted from comparison. | At most 512 paths, 32 KiB of encoded paths and 16 MiB of file data. Report when short values are omitted. |

## Acceptance Criteria

- [ ] In a disposable project print each guidance text, verify no settings changed and check that malformed or oversized input cannot produce a clean command or hook result.
- [ ] Stage a synthetic finding and replace it in the working file. Verify the index result remains separate. Make the index unreadable, observe incomplete coverage, repair it and repeat.
- [ ] Refuse an exact comparison and verify the request stops. On a new request verify the desktop alone shows matches. Reject a receipt referring to an unselected path. A valid receipt says nothing about the number of matches.
- [ ] Supply an invalid workflow revision and verify it is rejected. For a scripted approved reply, check stdout contains only the documented result.
- [ ] Request an exact comparison outside the path limit and check that it stops before approval. For a permitted comparison, verify that the CLI flags omitted short values.

## Non-Goals (Out of Scope)

The CLI does not install hooks, change trust settings, erase host history or guarantee that all sensitive text is recognised.

## Open Questions

Which host settings and execution modes invoke the expected checks in a live session? See [live agent checks](https://github.com/rixrix/oxidevault/issues/26).

## Dependencies

Offline checks use the [CLI](../400-cli-and-terminal/spec.md). Live operations also need a [project binding](../310-project-bindings/spec.md) and a fresh [desktop decision](../320-approvals/spec.md).
