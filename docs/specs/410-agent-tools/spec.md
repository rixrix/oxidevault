---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:16:09.594Z"
updated_at: "2027-01-02T02:16:09.594Z"
tags: ["410-agent-tools"]
---

# Agent guidance and project checks

A developer can discover the supported workflow, check a proposed command or inspect project files without handing vault contents to a coding tool. The command and file pattern checks run offline. Exact comparison and workflow status require the Apple silicon macOS development preview, a paired client and desktop approval. Production Local Access is disabled.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Print `agent show skill`, `instructions` or `hooks` on request. Install nothing and write no project settings. Keep installation and trust decisions with the person. |
| FR-2 | Read one UTF-8 command of at most 65,536 bytes through EOF for `scan --command`. Neither execute nor expand it. Return 0 for no recognised finding, 6 for a finding or uncheckable input. |
| FR-3 | For `scan --hook`, accept a single supported Bash `PreToolUse` event from `claude-code` or `codex` up to 1 MiB. A clean event exits 0 silently. Refuse a finding or ambiguous input with status 2 and one fixed warning on stderr. |
| FR-4 | Scan working files and staged changes separately. Report source, path, one-based line and kind without excerpts. Limit each file to 1 MiB. Include the supported home settings only when `--home` is requested. Distinguish incomplete traversal (5), findings (6) and no findings in checked text (0). |
| FR-5 | Request `scan --exact` only for regular working files in a bound project. Show matches on the desktop. Return counts to the CLI only after verifying the receipt. No automatic retry or fallback after refusal. |
| FR-6 | For `agent workflow-status`, name one binding and a 40-hex revision. Return only workflow status, conclusion and the optional failed job from the approved lookup. |
| NFR-1 | Reports omit command text, matched values and file excerpts. Pattern checks can miss unfamiliar formats. Hooks do not erase host history or cover events the host does not send. |
| NFR-2 | Limit exact comparison to 1–512 paths, 32 KiB of encoded paths and 16 MiB of file data. Report coverage limits, including bound values shorter than 20 bytes omitted from comparison. |

## Acceptance examples

- In a disposable project print each guidance text, verify no settings changed and check that malformed or oversized input cannot produce a clean command or hook result.
- Stage a synthetic finding and replace it in the working file. Verify the index result remains separate. Make the index unreadable, observe incomplete coverage, repair it and repeat.
- Refuse an exact comparison and verify the request stops. On a new request verify the desktop alone shows matches. Reject a receipt referring to an unselected path. A valid receipt says nothing about the number of matches.
- Supply an invalid workflow revision and verify it is rejected. For a scripted approved reply, check stdout contains only the documented result.
