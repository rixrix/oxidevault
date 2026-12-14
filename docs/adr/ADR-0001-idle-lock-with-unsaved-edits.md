---
afx: true
type: "ADR"
status: "Superseded"
owner: "@rixrix"
version: "1.1"
created_at: "2026-12-09T08:20:07.000Z"
updated_at: "2026-12-14T07:30:00.000Z"
tags: ["adr", "idle-lock", "vault-editing"]
---

# ADR-0001 — Idle locking with unsaved edits

Superseded by [ADR-0002](ADR-0002-cover-an-idle-vault-with-unsaved-changes.md) on 14 December 2026. An idle vault with unsaved changes is now covered instead of staying open and readable.

## Context

Sprint 08 introduces configurable vault idle and clipboard clear timeouts. Today the app uses five minutes and thirty seconds respectively. A user may leave a newly generated password in the entry editor or apply changes to the open vault before saving the KDBX file. Either state holds work that closing the vault could lose.

## Decision

Keep the existing idle-lock policy. When the idle timeout expires and the vault is ready to lock, lock it if there are no unsaved changes. If the editor contains unapplied changes or the vault contains changes awaiting a file save, keep the vault unlocked and preserve both the edits and the original file. The user chooses when to save or explicitly discard changes. Clipboard clearing runs on its own timer.

For Sprint 08, place “Unsaved changes keep your vault unlocked.” beside the idle-timeout setting. When edits prevent an idle lock, show “Vault still unlocked. Save your changes or lock the vault.” in the footer. Choosing Lock uses the existing confirmation for unsaved changes.

## Rationale

An unfinished password may already be in use on another service. Losing it could lock the user out of that account. Automatically saving it to the KDBX file could publish a partial edit to other applications that open the file. Keeping the edit in the current session preserves the user's ability to finish or discard it.

## Consequences

An unattended vault can stay readable beyond the configured interval while edits are pending. The setting explains this before it happens, and the footer tells the returning user what happened and how to lock the vault.

Sprint verification should exercise three states with a synthetic vault. A clean vault must lock at timeout. An unapplied editor change and a change awaiting a file save must each survive the timeout with the vault unlocked, the original file intact and the warning visible.

## Alternatives Considered

- **Lock and restore an encrypted draft after unlock.** This would allow a firm lock deadline. It needs a separate decision about draft storage, recovery failures and a KDBX file changed by another application during the lock.
- **Discard or save automatically, then lock.** Discarding could lose the only copy of a credential. Saving could write an edit the user intended to cancel.
