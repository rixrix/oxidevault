---
afx: true
type: SPRINT
status: Approved
owner: "@richard-sentino"
version: "1.0"
created_at: "2026-12-09T08:26:10.000Z"
updated_at: "2026-12-09T08:31:19.000Z"
tags: ["08-security-timers", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Security timers — Sprint 08

<!-- SPRINT-SECTION-START: SPEC -->

## References

- [Feature ticket](https://github.com/rixrix/oxidevault/issues/3)
- [ADR-0001 on unsaved edits](../../../adr/ADR-0001-idle-lock-with-unsaved-edits.md)

## 1. Spec

### Problem statement

Desktop users need to choose how long an unattended vault stays open and how long a copied credential remains on the clipboard. An unfinished password can be the only copy of a credential already in use.

### Requirements

#### [FR-1] Configure local timers

Offer finite idle-lock and clipboard-clear intervals in app preferences. Keep five minutes and thirty seconds as the defaults for existing installations. Support read-only vaults.

#### [FR-2] Preserve unfinished work

Lock a clean, idle vault. Keep the vault unlocked if the editor has unapplied changes or the open vault is waiting for a file save. Explain the exception next to the setting. When it occurs, tell the user in the footer how to save or lock.

#### [FR-3] Clear copied secrets independently

Use the clipboard interval in effect at copy time. Protect newer copies from earlier timers, preserve other clipboard contents and retain clearing on lock.

### Acceptance Criteria

- Change both settings through the desktop UI, confirm the original KDBX bytes stay intact and verify the selections survive a new session.
- Verify a clean vault locks and an unfinished editor or a modified vault survives timeout with a visible warning. Explicit save and lock must preserve the edited value on reopen.
- Check clipboard contents immediately before and at expiration, after another copy and on manual lock.

### Scope

The trigger is desktop app inactivity. Encrypted drafts, operating-system sleep and operating-system screen-lock handling are separate features.

<!-- SPRINT-SECTION-END: SPEC -->

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-TIMERS] App preferences and runtime

Use the existing preferences file and validate each interval independently. Keep the active selections in the unlocked session. Track input with the executor's monotonic clock and check for inactivity every ten seconds. Reuse the existing idle check, unsaved-state detection, manual lock flow and clipboard ownership check.

### Key Decisions

| Decision | Rationale |
| --- | --- |
| Offer idle intervals of 1, 5, 10 and 15 minutes and clipboard intervals of 10, 15, 30 and 60 seconds. | All choices retain a bounded exposure window. |
| Show the app-level controls under Vault → Security timers. | Changing a timer is independent of permission to write the vault file. |

<!-- SPRINT-SECTION-END: DESIGN -->

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### 1.1 Expose and apply timer preferences

<!-- @see docs/specs/900-sprint/08-security-timers/08-security-timers.md [FR-1] [FR-2] [FR-3] [DES-TIMERS] -->

- [x] Connect the controls to preferences, idle locking, the footer and clipboard clearing.

### 2.1 Verify the desktop outcomes

<!-- @see docs/specs/900-sprint/08-security-timers/08-security-timers.md [FR-1] [FR-2] [FR-3] [DES-TIMERS] -->

- [x] Exercise the synthetic vault through the desktop views and record the results in the journal.

<!-- SPRINT-SECTION-END: TASKS -->

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

| Date | Task | Action | Files modified | Agent | Human |
| --- | --- | --- | --- | --- | --- |
| 2026-12-09 | 1.1 | Implemented the accepted timeout policy and preference controls | Desktop app, README, threat model | [x] | [ ] |
| 2026-12-09 | 2.1 | Verified the timer settings and the idle-lock flows using synthetic vaults | Desktop end-to-end tests and sprint journal | [x] | [ ] |

<!-- SPRINT-SECTION-END: SESSIONS -->
