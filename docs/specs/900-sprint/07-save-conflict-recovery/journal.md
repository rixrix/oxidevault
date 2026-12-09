---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-09T07:20:30.243Z"
updated_at: "2026-12-09T07:59:02.409Z"
tags: ["07-save-conflict-recovery", "journal"]
---

# Save conflict recovery journal

<!-- prefix: SCR -->

## Discussions

### SCR-D001 — Sprint approval

The maintainer approved the spec, design and tasks for encrypted recovery after a detected save conflict. Verification uses synthetic data, distinct edits from two writers, and an independent KDBX reader. [Public ticket](https://github.com/rixrix/oxidevault/issues/1)

### SCR-D002 — Desktop and filesystem checks

The working tree is based on revision `a0543d2`. On macOS 26.6.1 ARM64, four headless desktop cases exercised manual save, auto-save, save and lock, and switching vaults with a picker outstanding. The core cases covered a pending password and key file, occupied destinations, two writers competing for one filename, and an independent KDBX reader. A fault-injection test covered errors before publication and after directory synchronization was attempted.

In a separate native macOS run, a user entered a new synthetic entry while a second KDBX writer changed the original file. The Save button offered recovery. The native save panel created the copy, and **Reopen original** returned to the unlock screen. An independent KDBX reader found the new entry only in the copy, the external edit only in the original, and the original retained its pre-recovery SHA-256.

Recovery reserves filenames ending in `.old.kdbx` across directories, including case variants. This keeps new recovery files separate from rotating backups even on filesystems that normalize names. The source stays open after a copy, and later edits require a new recovery decision.

### SCR-D003 — Platform verification before review

| Platform | Check | Result |
| --- | --- | --- |
| macOS 26.6.1 ARM64, Rust 1.100.1 | `scripts/check.rs --interop` | Formatting, lint, Clippy, API docs, 312 workspace tests and 328 KDBX interoperability checks passed. The independent reader was version 2.8.0. |
| macOS ARM64 | `scripts/make-fixtures.rs --large`, then `cargo test --locked -p oxidevault-core -- --ignored` | All four opt-in tests passed, including the large synthetic vault and independent recovery check. |
| Linux ARM64, Debian 12, Rust 1.100.1 | `cargo test --locked -p oxidevault-core` and the independent recovery check | 216 default tests passed under an ordinary user. The independent reader (2.7.4) verified the two revisions and their attachment. The initial run as root could write to the read-only test directory and was repeated under ordinary permissions. |
| Linux ARM64, Debian 12 | `cargo test --locked -p oxidevault-app --test edit_ui recovery` | All four desktop scenarios passed in the headless GPUI backend. The native Linux file chooser remains unverified. |
| Windows x64 GNU target, Rust 1.97.1 | `cargo check --locked --target x86_64-pc-windows-gnu -p oxidevault-core --tests` on macOS | Core and test targets passed type checking. Native Windows execution and its file picker await a Windows runner. |

The manual platform workflow includes the desktop recovery cases for Windows and Linux. The tests use GPUI's test picker to exercise selection, cancellation, and file writes. The native macOS save panel was verified separately.

### SCR-D004 — Sprint document verification

Applied the seven checks in the AFX sprint verification guide using the AFX document query helper and explicit assertions for approvals and traceability. The brief now presents its acceptance criteria and key decisions separately. All three functional requirements, one non-functional requirement and four design anchors resolve from the task references. All four task groups have parseable completion criteria. Markdown lint and format checks passed.
