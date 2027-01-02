---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:12:58.069Z"
updated_at: "2027-01-02T03:51:12.000Z"
tags: ["110-kdbx-storage"]
spec: spec.md
---

# KDBX storage and recovery — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] -->

The library parses the file into a model. A successful parse cannot establish that the same model can preserve unrecognised XML on write. Compare a round trip in memory and expose a read-only state when the guard finds a material difference. A format upgrade uses a separate comparison before it changes the in-memory model.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

The preservation guard examines the model during unlock. The vault owns revision checks and serialisation. The filesystem writer publishes either a replacement or a new recovery file.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-4] -->

The desktop flags a 4.0 conversion unless the user dismissed the notice for that path. A conflict offers a separate recovery copy so the user can keep both versions.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

Replacement and recovery have different destinations. A normal save may rotate the previous encrypted file. Recovery must leave both that file and the original path alone.

## [DES-SAVE] Replace a verified file

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

Compare the current file digest with the session baseline. This detects changes already visible at the check and leaves a race with concurrent writers. Reopen the serialised model for comparison. Write a same-directory temporary file, sync it, apply permissions and compare the bytes read back. Publish the optional backup before renaming the replacement.

- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `save` checks the baseline, calls `verified_bytes` and updates the session after success.
- [save.rs](../../../crates/oxidevault-core/src/save.rs) — `replace_atomically` orders read-back, `write_backup` and replacement.

## [DES-RECOVERY] Publish a separate copy

<!-- @see spec.md [FR-4] [NFR-1] -->

Resolve the destination parent, reject the source and reserved backup suffix, and require a free name at publication. The copy uses the working model, including pending credential changes. It does not advance the original baseline or resolve the conflict automatically.

- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `save_recovery_copy` checks the destination and prepares the encrypted bytes.
- [save.rs](../../../crates/oxidevault-core/src/save.rs) — `create_new` refuses replacement at publication.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

`Vault` holds the database, canonical path, file digest, preservation result, dirty flag and backup preference. A successful save updates the digest and clears the dirty flag.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

`upgrade_format` prepares an older vault in memory. `save` returns `ChangedOnDisk` on a digest mismatch. `save_recovery_copy` writes to a caller-supplied path without mutating the session.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] -->

- [guard.rs](../../../crates/oxidevault-core/src/guard.rs) — `check` evaluates the model and `check_upgrade` handles the explicit conversion.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `upgrade_format` prepares the conversion. Disk changes wait for a save.

| Area | Files |
| --- | --- |
| Synthetic compatibility corpus | [make-fixtures.rs](../../../scripts/make-fixtures.rs), [probe.rs](../../../crates/oxidevault-core/tests/probe.rs) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

`keepass` parses and serialises KDBX. `tempfile` provides same-directory writes and separate operations for replacement and exclusive creation.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [NFR-1] -->

Only encrypted vault bytes go to temporary files and backups. Recovery checks for occupied names both before encryption and at publication. The second check protects a file created during the write.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

A failure before rename, including a failed backup, leaves the source intact. On Unix, directory sync can fail after rename. The new file is already in place but durability is uncertain and the session retains its previous digest and dirty flag. Inspect the file before retrying. For a new recovery file, `CreatedButUnsynced` identifies this outcome. Windows skips the Unix directory sync.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

Compare reopened content and previous backup bytes. Exercise the recovery writer on both sides of publication with `recovery_faults_distinguish_before_and_after_publication` in `vault.rs`.

- [corpus.rs](../../../crates/oxidevault-core/tests/corpus.rs) — Preservation across the compatibility fixtures.
- [tamper.rs](../../../crates/oxidevault-core/tests/tamper.rs) — Rejection of malformed inputs and format-specific limits.
- [roundtrip.rs](../../../crates/oxidevault-core/tests/roundtrip.rs) — `edit_save_lock_reopen_preserves_everything_else` and `save_refuses_when_file_changed_on_disk` cover the two outcomes.
- [backup.rs](../../../crates/oxidevault-core/tests/backup.rs) — `failed_backup_stops_the_save_and_leaves_the_vault_untouched` covers backup failure.
- [recovery.rs](../../../crates/oxidevault-core/tests/recovery.rs) — `recovery_keeps_source_backup_checkpoint_and_pending_credentials` and `recovery_writers_racing_for_one_destination_publish_only_one_copy` exercise state preservation and contention.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] -->

A 3.x vault stays read-only until an explicit upgrade passes the preservation check. A supported 4.0 file converts in memory on open. Saving writes 4.1 in either case.
