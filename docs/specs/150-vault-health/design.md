---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:52:06.000Z"
tags: ["150-vault-health"]
spec: spec.md
---

# Vault health — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

Collect active entries outside the bin. Count active entries and groups separately from the quality-check subset. Count distinct nonempty passwords using the same population as reuse. Store identifying metadata and expiry information in the findings.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

The desktop requests a snapshot from the open session and runs strength estimation in the background. It compares the session revision when the result arrives.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

Reused, Weak and Expired list affected entries. Selecting a row opens the entry by ID. Statistics separates totals for the active vault from the subset checked for password quality.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

Reuse compares exact strings, including case and whitespace. Check expiry independently of password presence. A password over 100 characters remains eligible for reuse but is too long to score without truncation.

## [DES-SCORE] Score and cancel

<!-- @see spec.md [FR-2] [NFR-1] -->

Pass bounded candidates to the strength calculation. Cache scores during the scan so a shared password is scored once. Drop remaining candidates on cancellation and return no report. Single-entry indicators use the same threshold.

- [health.rs](../../../crates/oxidevault-core/src/health.rs) — `finish` checks cancellation. `is_weak_password` and `one_password_is_rated_by_the_rule_the_report_uses` keep the indicator and report consistent.
- [health_ui.rs](../../../crates/oxidevault-app/src/health_ui.rs) — Report presentation and navigation to the affected entry.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

Each `HealthEntry` contains an ID, title, group path and optional expiry. `HealthReport` holds three lists and counts. Active totals include entries excluded from quality checks, groups below the root including empty groups, and entries with passkeys.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

`health_scan(as_of)` returns a `HealthScan`. An enabled expiry at or before `as_of` qualifies. `finish` accepts a cancellation check and returns an optional `HealthReport`.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `health_scan` prepares the scan for a supplied timestamp.
- [health.rs](../../../crates/oxidevault-core/src/health.rs) — `password_reuse` groups matches. `reuse_reports_each_eligible_entry_and_leaves_the_vault_unchanged` and `expiry_checks_enabled_dates_and_persists_exclusions_across_reopen` cover scope and persistence.

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

[Entry operations](../120-entries/design.md) supply active IDs, group counts and expiry data. `zxcvbn` scores eligible passwords. Scores 0 and 1 count as weak.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

Keep passwords in the scan input and out of `HealthEntry`. Temporary scoring candidates use `SecretString`. The scan reads the vault without changing its dirty state.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

An unavailable session leaves the view busy. A revision change during scoring marks the result stale. Closing the view signals cancellation and prevents publication of an unfinished report.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

Use two exact matches and variants differing by case or whitespace. Compare the report with the entry indicator, check expiry at the scan instant and cancel during scoring. Reopen after changing a quality exclusion to verify its effect on the next scan.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

The report exists only in memory. Recompute it from the current entries, expiry flags and saved exclusions when the view opens. No vault conversion is required.
