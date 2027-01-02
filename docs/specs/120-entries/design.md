---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:52:06.000Z"
tags: ["120-entries"]
spec: spec.md
---

# Entries, groups and history — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

The service dispatches commands against the active vault. The editor supplies a proposed change and the core validates additional data before insertion. A failed batch restores its snapshot. Search combines whitespace-separated terms across permitted metadata and notes. The [navigation design](../210-search-and-navigation/design.md) covers result selection.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

The desktop keeps an editor draft. `VaultService` routes commands to entry, group, history and attachment operations on the same database.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

The list shows summaries. Selecting an entry exposes its details, named attachments and earlier versions. The user can inspect a version before restoring it.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

Use entry IDs for selection and updates because titles can repeat and groups can change. A duplicate receives a new ID and starts without the source history.

## [DES-TREE] Movement and deletion

<!-- @see spec.md [FR-2] -->

Group moves check ancestry before altering the tree. Moving an entry records its former parent. When recycling is disabled or the item is already in the bin, deletion can be permanent. Restoration requires a suitable destination outside the bin.

- [groups.rs](../../../crates/oxidevault-core/src/groups.rs) — `move_to` checks tree membership and `empty_recycle_bin` clears recycled content.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `duplicate`, `delete` and `restore` handle identity and placement.

## [DES-HISTORY] Snapshots and attachments

<!-- @see spec.md [FR-3] [FR-4] -->

Keep version restoration distinct from undoing an unsaved batch. Recover the selected entry state, including its attachments, while recording the displaced version. Reject attachment name collisions before mutation. A vault save persists the changes.

- [history.rs](../../../crates/oxidevault-core/src/history.rs) — `snapshot` and `restore` manage versions.
- [attachments.rs](../../../crates/oxidevault-core/src/attachments.rs) — `read`, `add` and `remove` operate on one entry.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

`EntrySummary` carries display metadata and flags for stored OTP and passkey fields. `EntryDetail` includes the password, notes, custom fields and attachment metadata. A history item identifies a version by index within one entry.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

`CreateEntryFull` takes the destination group, edit, optional TOTP and named attachments. `Batch` returns ordered outcomes or a single error. `HistoryVersion` takes an entry ID and index. `ReadAttachment` takes an entry ID and name.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [NFR-1] -->

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `execute_batch` restores the starting model on error.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `create_full` validates additional inputs and `update` applies edits.
- [search.rs](../../../crates/oxidevault-core/src/search.rs) — `list` limits search by scope and field.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Desktop draft fields and validation.

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

The `keepass` database supplies the group tree and version history. [Vault settings](../100-vault-lifecycle/design.md#des-settings-validate-the-full-change) govern recycling and history limits.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

Ordinary searches skip the recycle bin. Match unprotected notes and custom field names while excluding passwords and custom field values. The service blocks writes, including history restoration, on a read-only vault.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

Check ancestry and attachment names before changing the model. Reject nested batches and saves inside a batch. On a command error, restore both the database and the starting dirty flag.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

Use repeated titles, an invalid destination and a duplicate attachment name. After reopening, compare IDs, placement, version data and attachment bytes.

- [batch.rs](../../../crates/oxidevault-core/tests/batch.rs) — Grouped edits and failure handling.
- [entries.rs](../../../crates/oxidevault-core/tests/entries.rs) — Creation, duplicate and change cases.
- [search.rs](../../../crates/oxidevault-core/tests/search.rs) — Scope and query matching.
- [groups.rs](../../../crates/oxidevault-core/tests/groups.rs) — `group_operations_refuse_invalid_requests` checks invalid moves.
- [history.rs](../../../crates/oxidevault-core/tests/history.rs) — `restore_covers_fields_tags_expiry_and_attachments` checks a complete version.
- [attachments.rs](../../../crates/oxidevault-core/tests/attachments.rs) — Round trips and attachment naming rules.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

Only a vault save commits moves and restored versions to disk. Reopen the file to verify the destination and the history retained under the vault limits.
