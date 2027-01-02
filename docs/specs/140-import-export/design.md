---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:52:06.000Z"
tags: ["140-import-export"]
spec: spec.md
---

# Import and export — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

Detection and parsing precede mutation. A plan carries entries, group paths and warnings. Bound the input at 64 MiB and 100,000 items. Check ZIP expansion and attachment sizes while reading. Oversized attachments may be skipped rather than retained.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

Format-specific readers build an `ImportPlan` outside the active vault. The service applies that plan to a writable database. The CSV writer reads the active entries independently.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] -->

Choose a file, assign columns for an unrecognised CSV layout, then review item types, warnings and the destination group. Cancelling the preview discards the plan.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

Keep a single in-memory checkpoint so undo can restore work that already existed when import began. Export creates a new file to avoid overwriting another plaintext copy.

## [DES-APPLY] Commit or roll back the plan

<!-- @see spec.md [FR-2] [FR-3] -->

Reconstruct each path below the chosen group, using the same resolved group for later entries. Keep rollback on failure distinct from the user checkpoint that can undo a completed import before save.

- [transfer.rs](../../../crates/oxidevault-core/src/transfer.rs) — `apply` handles the transaction and group creation.
- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `checkpoint`, `import` and `restore_checkpoint` expose the workflow.

## [DES-CSV] Write a new plaintext file

<!-- @see spec.md [FR-4] [NFR-1] -->

Request exclusive creation, write quoted rows, flush the writer and sync the file. The exporter attempts to remove incomplete output on failure. CSV may disclose secrets even when the source is read-only.

- [transfer.rs](../../../crates/oxidevault-core/src/transfer.rs) — `export_csv` owns file creation and cleanup. `write_rows` defines the columns.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

`ImportPlan` carries the format, declared group paths, entries and warnings. An `ImportEntry` includes its path, field edits, optional TOTP and attachments. The checkpoint contains the previous database and dirty flag.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

`read_export` returns a plan or `ImportError`. `import` takes the plan and destination group ID and returns the entry count. `restore_checkpoint` consumes the checkpoint. `export_csv` takes a new path and returns the number of entries written.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [NFR-1] -->

- [import.rs](../../../crates/oxidevault-core/src/import.rs) — `detect_format`, `csv_headers` and `read_export` select a parser.
- [common.rs](../../../crates/oxidevault-core/src/import/common.rs) — Shared input limits and plan construction.
- [bitwarden.rs](../../../crates/oxidevault-core/src/import/bitwarden.rs) — Collection placement and field conversion.
- [onepux.rs](../../../crates/oxidevault-core/src/import/onepux.rs) — Archive members and attachment lookup.
- [tabular.rs](../../../crates/oxidevault-core/src/import/tabular.rs) — Known layouts and explicit column selection.

| Area | Files |
| --- | --- |
| Desktop preview and import checks | [import_ui.rs](../../../crates/oxidevault-app/src/import_ui.rs), [import_ui.rs](../../../crates/oxidevault-app/tests/import_ui.rs) |
| Synthetic archive generation | [generate-1pux.py](../../../fixtures/imports/source/generate-1pux.py) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

The parsers use `serde`, `zip` and `csv`. Import uses [entry creation](../120-entries/design.md) for fields and attachments. The exporter uses the [TOTP reader](../130-generation-and-totp/design.md#des-otp-select-generate-and-edit-a-code) for available OTP URLs.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-4] [NFR-1] -->

Read archive members in memory. Limit each retained attachment to 16 MiB and their total to 256 MiB. Keep credentials out of parser diagnostics. Treat the destination CSV as plaintext containing passwords and any exported OTP secrets.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

Reject an invalid mapping before applying anything. A failed import keeps the previous checkpoint. An occupied CSV path fails exclusive creation and the existing file remains untouched.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

Exercise malformed and oversized input, preview cancellation, failed application and undo over a dirty vault. Compare saved attachment bytes and check that a second export cannot replace the first.

- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `generic_csv_needs_a_valid_mapping` checks malformed input.
- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `a_failing_import_changes_nothing` and `restore_checkpoint_keeps_earlier_unsaved_edits_and_the_dirty_flag` check both paths.
- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `csv_export_works_on_a_read_only_vault` checks export independently of vault writability.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

Applying a plan changes the open vault in memory. Saving commits the import and clears the checkpoint. Check the resulting hierarchy after reopening and account for fields that CSV omits.
