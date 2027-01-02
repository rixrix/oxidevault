---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:51.000Z"
updated_at: "2027-01-02T03:52:10.759Z"
tags: ["230-session-safeguards"]
---

# Session safeguards

## References

[Design and verification](design.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## Problem Statement

A clean session can lock immediately on inactivity. With unsaved work, the desktop must hide the vault without silently discarding a draft or writing it to disk. Clipboard clearing proceeds independently.

## User Stories

### Primary Users

People who step away from an unlocked vault or copy a credential into another application.

### Stories

- As an editor, I want the vault hidden when I step away so I can resume a private draft after proving my identity.
- As a user copying a credential, I want it removed when the timer ends without erasing text I copied afterwards.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Measure time since user input against the [selected interval](../220-preferences/spec.md). A held key cannot keep the session alive indefinitely. Check for expiry before the next action reaches the vault. On macOS also count sleep and treat a failed or reversed sleep clock as expired. | Must Have |
| FR-2 | Lock a clean idle vault, including one with an untouched editor. Cover a dirty session, changed editor or busy session. Hide vault fields, dialogs, generated values and notices. Allow a running save to finish and lock if nothing unsaved remains. | Must Have |
| FR-3 | Restore the covered session only after checking its credentials. Preserve the draft on failure, delay retries and discard unsubmitted answers after inactivity. Do not offer the remembered key file when that file alone is the key. Require a second confirmation to discard work and quit under the cover. | Must Have |
| FR-4 | For a nonempty copied value, show a countdown and **Clear now**. Use the interval selected at copy time. A later copy replaces the active timer. On expiry, manual clear or session exit, clear only if clipboard text still matches the last value. | Must Have |
| FR-5 | Keep the copied value out of notices. A visual confirmation can identify the source entry. Keep its title and countdown out of the spoken copy announcement. Remove visible notices immediately on cover or lock. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Block stale picker results and editor actions while covered. Preserve the in-memory session only as long as needed to save, resume or discard it. Do not describe cover as clearing decrypted memory. | No vault action from a stale picker or a covered editor. Release the held session on lock or confirmed exit. |

## Acceptance Criteria

- [ ] Leave a clean vault idle with an untouched editor. Expect the unlock screen. Repeat with a changed editor and expect a cover that hides the entry and any copy notice.
- [ ] Copy a synthetic value from an entry with a distinctive title. Check that the spoken message contains neither the title nor the countdown. Use **Clear now** and verify that the matching clipboard text disappears.
- [ ] Hold a key beyond expiry with a modified editor. Check that a cover replaces the vault. A wrong answer keeps the cover. The correct answer restores the original draft without a file change.
- [ ] Open an attachment picker, let the session expire and finish the picker. Expect no write. Attempt to quit from the cover and cancel the discard confirmation. Resume with the original work intact.
- [ ] Copy two synthetic values in succession. Let the first deadline pass and verify that the second remains. Replace the clipboard externally with different text before the second deadline. Clearing must preserve the replacement.

## Non-Goals (Out of Scope)

Cover hides the vault while retaining unsaved work in memory. Outside macOS, the desktop uses the standard monotonic clock alone. Time asleep may not count there. Clearing the current clipboard cannot remove clipboard history or distinguish identical text copied by another application.

## Open Questions

What does a native screen reader announce during repeated copies and countdown updates? A headless live-region check cannot establish spoken output.

## Dependencies

The [desktop shell](../200-desktop-shell/spec.md) reports pending edits and handles lock and exit. In a development build, the separate [timed approval policy](../320-approvals/spec.md) governs previously approved commands across lock.
