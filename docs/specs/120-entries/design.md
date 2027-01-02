---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["120-entries"]
spec: spec.md
---

# Entries, groups and history design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Commands and editable fields

<!-- @see spec.md [FR-1] [NFR-1] -->

The service dispatches commands against the active vault. The editor supplies a proposed change and the core validates additional data before insertion. A failed batch restores its snapshot. Search combines whitespace-separated terms across permitted metadata and notes. The [navigation design](../210-search-and-navigation/design.md) covers result selection.

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `execute_batch` restores the starting model on error.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `create_full` validates additional inputs and `update` applies edits.
- [search.rs](../../../crates/oxidevault-core/src/search.rs) — `list` limits search by scope and field.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Desktop draft fields and validation.
- [batch.rs](../../../crates/oxidevault-core/tests/batch.rs) — Grouped edits and failure handling.
- [entries.rs](../../../crates/oxidevault-core/tests/entries.rs) — Creation, duplicate and change cases.
- [search.rs](../../../crates/oxidevault-core/tests/search.rs) — Scope and query matching.

## [DES-TREE] Movement and deletion

<!-- @see spec.md [FR-2] -->

Group moves check ancestry before altering the tree. Moving an entry records its former parent. When recycling is disabled or the item is already in the bin, deletion can be permanent. Restoration requires a suitable destination outside the bin.

- [groups.rs](../../../crates/oxidevault-core/src/groups.rs) — `move_to` checks tree membership and `empty_recycle_bin` clears recycled content.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `duplicate`, `delete` and `restore` handle identity and placement.
- [groups.rs](../../../crates/oxidevault-core/tests/groups.rs) — `group_operations_refuse_invalid_requests` checks invalid moves.

## [DES-HISTORY] Snapshots and attachments

<!-- @see spec.md [FR-3] [FR-4] -->

Keep version restoration distinct from undoing an unsaved batch. Recover the selected entry state, including its attachments, while recording the displaced version. Reject attachment name collisions before mutation. A vault save persists the changes.

- [history.rs](../../../crates/oxidevault-core/src/history.rs) — `snapshot` and `restore` manage versions.
- [attachments.rs](../../../crates/oxidevault-core/src/attachments.rs) — `read`, `add` and `remove` operate on one entry.
- [history.rs](../../../crates/oxidevault-core/tests/history.rs) — `restore_covers_fields_tags_expiry_and_attachments` checks a complete version.
- [attachments.rs](../../../crates/oxidevault-core/tests/attachments.rs) — Round trips and attachment naming rules.
