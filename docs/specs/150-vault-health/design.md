---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["150-vault-health"]
spec: spec.md
---

# Vault health design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Collect eligible entries

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

Collect active entries outside the bin. Count active entries and groups separately from the quality-check subset. Count distinct nonempty passwords using the same population as reuse. Store identifying metadata and expiry information in the findings.

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `health_scan` prepares the scan for a supplied timestamp.
- [health.rs](../../../crates/oxidevault-core/src/health.rs) — `password_reuse` groups matches. `reuse_reports_each_eligible_entry_and_leaves_the_vault_unchanged` and `expiry_checks_enabled_dates_and_persists_exclusions_across_reopen` cover scope and persistence.

## [DES-SCORE] Score and cancel

<!-- @see spec.md [FR-2] [NFR-1] -->

Pass bounded candidates to the strength calculation. Cache scores during the scan so a shared password is scored once. Drop remaining candidates on cancellation and return no report. Single-entry indicators use the same threshold.

- [health.rs](../../../crates/oxidevault-core/src/health.rs) — `finish` checks cancellation. `is_weak_password` and `one_password_is_rated_by_the_rule_the_report_uses` keep the indicator and report consistent.
- [health_ui.rs](../../../crates/oxidevault-app/src/health_ui.rs) — Report presentation and navigation to the affected entry.
