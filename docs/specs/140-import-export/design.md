---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["140-import-export"]
spec: spec.md
---

# Import and export design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Build a plan without editing

<!-- @see spec.md [FR-1] [NFR-1] -->

Detection and parsing precede mutation. A plan carries entries, group paths and warnings. Bound the input at 64 MiB and 100,000 items. Check ZIP expansion and attachment sizes while reading. Oversized attachments may be skipped rather than retained.

- [import.rs](../../../crates/oxidevault-core/src/import.rs) — `detect_format`, `csv_headers` and `read_export` select a parser.
- [common.rs](../../../crates/oxidevault-core/src/import/common.rs) — Shared input limits and plan construction.
- [bitwarden.rs](../../../crates/oxidevault-core/src/import/bitwarden.rs) — Collection placement and field conversion.
- [onepux.rs](../../../crates/oxidevault-core/src/import/onepux.rs) — Archive members and attachment lookup.
- [tabular.rs](../../../crates/oxidevault-core/src/import/tabular.rs) — Known layouts and explicit column selection.
- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `generic_csv_needs_a_valid_mapping` checks malformed input.

## [DES-APPLY] Commit or roll back the plan

<!-- @see spec.md [FR-2] [FR-3] -->

Reconstruct each path below the chosen group, using the same resolved group for later entries. Keep rollback on failure distinct from the user checkpoint that can undo a completed import before save.

- [transfer.rs](../../../crates/oxidevault-core/src/transfer.rs) — `apply` handles the transaction and group creation.
- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `checkpoint`, `import` and `restore_checkpoint` expose the workflow.
- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `a_failing_import_changes_nothing` and `restore_checkpoint_keeps_earlier_unsaved_edits_and_the_dirty_flag` check both paths.

## [DES-CSV] Write a new plaintext file

<!-- @see spec.md [FR-4] [NFR-1] -->

Request exclusive creation, write quoted rows, flush the writer and sync the file. The exporter attempts to remove incomplete output on failure. CSV may disclose secrets even when the source is read-only.

- [transfer.rs](../../../crates/oxidevault-core/src/transfer.rs) — `export_csv` owns file creation and cleanup. `write_rows` defines the columns.
- [import.rs](../../../crates/oxidevault-core/tests/import.rs) — `csv_export_works_on_a_read_only_vault` checks export independently of vault writability.

## Related files

| Area | Files |
| --- | --- |
| Desktop preview and import checks | [import_ui.rs](../../../crates/oxidevault-app/src/import_ui.rs), [import_ui.rs](../../../crates/oxidevault-app/tests/import_ui.rs) |
| Synthetic archive generation | [generate-1pux.py](../../../fixtures/imports/source/generate-1pux.py) |
