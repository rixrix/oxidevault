---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-09T08:26:10.000Z"
updated_at: "2026-12-09T08:32:38.975Z"
tags: ["08-security-timers", "journal"]
---

# Sprint 08 journal

<!-- prefix: ST -->

## ST-D001 — Idle timeout and unsaved changes

Sprint 08 retains the manual save or discard decision for pending edits. The preference describes when idle locking can be deferred, and the footer names the current lock state. [ADR-0001](../../../adr/ADR-0001-idle-lock-with-unsaved-edits.md)

## ST-D002 — Desktop verification

Verified the working tree based on `8f9054e` on Apple Silicon, macOS 26.6.1, with Rust 1.100.1.

| Check | Result |
| --- | --- |
| `cargo test --locked -p oxidevault-app --test edit_ui idle` | Both headless GPUI scenarios passed. A read-only KDBX fixture exercised both settings, preference write failure and retry, clean idle lock, clipboard expiry, replacement and manual lock. A writable fixture retained a newly typed password and then the applied change through timeout. Its original bytes matched until explicit save, and the edited password survived reopen. |
| `scripts/check.rs` | Formatting, Markdown and shell lint, Clippy, API docs and 314 workspace tests passed. Four opt-in cases were excluded from this command. |
| `scripts/check.rs --interop-only` | All 328 interoperability checks passed. |
| `scripts/make-fixtures.rs --large`, then `cargo test --locked -p oxidevault-core -- --ignored` | All four opt-in cases passed, including the 5,000-entry synthetic vault and independent-reader checks. |
| AFX sprint verification | Checked frontmatter, section approvals, acceptance criteria, design decisions, task references, unique anchors and task parseability with the AFX document query helper and assertions. |

The desktop tests use GPUI's test clock and clipboard. Linux and Windows desktop execution is available in the manually dispatched platform workflow. The local run covered macOS.
