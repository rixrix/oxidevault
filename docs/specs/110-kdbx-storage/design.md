---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:12:58.069Z"
updated_at: "2027-01-02T02:12:58.069Z"
tags: ["110-kdbx-storage"]
spec: spec.md
---

# KDBX storage and recovery design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Preservation before editing

<!-- @see spec.md [FR-1] -->

The library parses the file into a model. A successful parse cannot establish that the same model can preserve unrecognised XML on write. Compare a round trip in memory and expose a read-only state when the guard finds a material difference. A format upgrade uses a separate comparison before it changes the in-memory model.

- [guard.rs](../../../crates/oxidevault-core/src/guard.rs) — `check` evaluates the model and `check_upgrade` handles the explicit conversion.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `upgrade_format` prepares the conversion. Disk changes wait for a save.
- [corpus.rs](../../../crates/oxidevault-core/tests/corpus.rs) — Preservation across the compatibility fixtures.
- [tamper.rs](../../../crates/oxidevault-core/tests/tamper.rs) — Rejection of malformed inputs and format-specific limits.

## [DES-SAVE] Replace a verified file

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

Compare the current file digest with the session baseline. This detects changes already visible at the check and does not lock out a concurrent writer. Reopen the serialised model for comparison. Write a same-directory temporary file, sync it, apply permissions and compare the bytes read back. Publish the optional backup before renaming the replacement. A failure before rename leaves the source intact. A directory sync error after rename on Unix may occur after publication, so inspect the file before retrying.

- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `save` checks the baseline, calls `verified_bytes` and updates the session after success.
- [save.rs](../../../crates/oxidevault-core/src/save.rs) — `replace_atomically` orders read-back, `write_backup` and replacement.
- [roundtrip.rs](../../../crates/oxidevault-core/tests/roundtrip.rs) — `edit_save_lock_reopen_preserves_everything_else` and `save_refuses_when_file_changed_on_disk` cover the two outcomes.
- [backup.rs](../../../crates/oxidevault-core/tests/backup.rs) — `failed_backup_stops_the_save_and_leaves_the_vault_untouched` covers backup failure.

## [DES-RECOVERY] Publish a separate copy

<!-- @see spec.md [FR-4] [NFR-1] -->

Resolve the destination parent, reject the source and reserved backup suffix, and require a free name at publication. The copy uses the working model, including pending credential changes. It does not advance the original baseline or resolve the conflict automatically.

- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `save_recovery_copy` checks the destination and prepares the encrypted bytes.
- [save.rs](../../../crates/oxidevault-core/src/save.rs) — `create_new` refuses replacement at publication.
- [recovery.rs](../../../crates/oxidevault-core/tests/recovery.rs) — `recovery_keeps_source_backup_checkpoint_and_pending_credentials` and `recovery_writers_racing_for_one_destination_publish_only_one_copy` exercise state preservation and contention.

## Related files

| Area | Files |
| --- | --- |
| Synthetic compatibility corpus | [make-fixtures.rs](../../../scripts/make-fixtures.rs), [probe.rs](../../../crates/oxidevault-core/tests/probe.rs) |
