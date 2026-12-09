---
afx: true
type: SPRINT
status: Approved
owner: "@richard-sentino"
version: "1.0"
created_at: "2026-12-09T07:20:30.243Z"
updated_at: "2026-12-09T07:58:27.663Z"
tags: ["07-save-conflict-recovery", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Save conflict recovery — Sprint 07

<!-- SPRINT-SECTION-START: SPEC -->

## References

- [Feature ticket](https://github.com/rixrix/oxidevault/issues/1)
- [Vault integrity and filesystem assumptions](https://github.com/rixrix/oxidevault/blob/main/docs/security/threat-model.md)

## 1. Spec

### Problem statement

When another writer updates an open vault, the desktop app refuses to replace it. A user with unsaved edits needs to keep both versions and be able to tell which file contains which edits.

### Requirements

#### [FR-1] Resolve a detected conflict

Manual save, auto-save and save before leaving the vault surface a persistent recovery action. The user can save a separate encrypted copy or keep editing. Cancelling the picker or encountering a write error retains the local edits for retry.

#### [FR-2] Preserve both versions

The new KDBX contains the accepted local edits. The source vault and its previous-version backup retain their exact bytes. An occupied destination, the source path and its reserved backup name are ineligible. Recovery honours the existing read-only guard.

#### [FR-3] Explain the session outcome

Resolve any active editor draft before writing. Identify which vault the user is working in after success. If a password or key-file change is pending, explain which credentials open the copy. Reopening the original requires an explicit choice and the normal unlock flow.

#### [NFR-1] Protect vault contents

Only encrypted KDBX bytes reach temporary and final files. Recovery status and diagnostics omit field values and credentials. Run encryption and disk I/O off the UI thread.

### Acceptance Criteria

- Trigger a conflict during manual save, auto-save, or save before leaving. Cancel recovery and confirm that the local edits remain available for retry.
- Recover two distinguishable edits into separate vaults. Reopen both with an independent KDBX reader and compare the source and backup bytes before and after recovery.
- Reject a protected or occupied destination. Verify that a pending credential change applies to the copy and that reopening the source requires a fresh unlock.

### Scope

The scope covers conflicts detected at save time. Automatic merging, file watching, synchronization, and changes to the existing concurrency guarantees belong to separate work.

<!-- SPRINT-SECTION-END: SPEC -->

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-UI] Desktop interaction

Route the typed save conflict to the desktop session. Show a persistent notice near the footer, including actions to save a copy and continue editing. The user chooses the destination. A cancelled picker, an invalid editor draft, or a failed copy leaves a usable session. A recovery completion must belong to the originating session.

### [DES-SAVE] Verified KDBX creation

Keep serialization and file creation behind the vault service. Reuse encrypted serialization, decrypt-and-compare verification, and the existing create-new writer with atomic collision detection. Reserve the original and its backup destination even if the backup has yet to be created. If directory synchronization fails after publication, tell the user the copy may already exist and retain their edits.

### [DES-SESSION] Credentials and transitions

Take the copy from the current writable model with its current credentials. A successful copy does not apply a pending credential rotation to the original. Respect save-and-lock and switch requests without discarding unsaved work on failure. Make the active file explicit after recovery.

### [DES-TEST] Verification

Drive the real desktop views using a synthetic vault and two writers making distinguishable edits. Exercise cancellation, collision, retry, pending credentials, and lock or switch. Compare bytes of the original and its backup before and after recovery. Reopen both vaults using an independent KDBX reader. Run the workspace and interoperability gate and record actual platform coverage in the journal.

### Key Decisions

| Decision | Rationale |
| --- | --- |
| Create a new verified KDBX with atomic collision detection. | Each writer keeps a recoverable version even if another file appears at the chosen destination. |
| Keep the source session open after saving a copy. | The user can choose when to leave the session and unlock the externally edited original. |

<!-- SPRINT-SECTION-END: DESIGN -->

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### 1.1 Track public scope

<!-- @see docs/specs/900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md [FR-1] [DES-UI] -->

- [x] File the feature ticket with observable completion criteria and link it from this brief.

### 2.1 Implement the verified copy

<!-- @see docs/specs/900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md [FR-2] [NFR-1] [DES-SAVE] -->

- [x] Create the encrypted recovery file through the service and test destination protection and failure behavior.

### 2.2 Add the conflict workflow

<!-- @see docs/specs/900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md [FR-1] [FR-3] [DES-UI] [DES-SESSION] -->

- [x] Wire the conflict notice, picker, and session transitions into desktop save paths.

### 3.1 Verify the two-writer flow

<!-- @see docs/specs/900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md [FR-1] [FR-2] [FR-3] [NFR-1] [DES-TEST] -->

- [x] Exercise the desktop and independent-reader paths and record gate results and platform limits.

<!-- SPRINT-SECTION-END: TASKS -->

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

| Date | Task | Action | Files Modified | Agent | Human |
| --- | --- | --- | --- | --- | --- |
| 2026-12-09 | 1.1 | Recorded approved scope, design, tasks and public ticket | Sprint brief and journal | [x] | [x] |
| 2026-12-09 | 2.1, 2.2 | Implemented and exercised verified creation and desktop recovery | Core save, desktop session, shell and recovery tests | [x] | [ ] |
| 2026-12-09 | 3.1 | Verified macOS and Linux recovery and recorded Windows coverage limits | Sprint journal and verification tests | [x] | [ ] |

<!-- SPRINT-SECTION-END: SESSIONS -->
