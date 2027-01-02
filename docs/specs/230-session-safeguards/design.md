---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:51.000Z"
updated_at: "2027-01-02T02:14:51.000Z"
tags: ["230-session-safeguards"]
spec: spec.md
---

# Session safeguards — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Expiry checks

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

[Activity](../../../crates/oxidevault-app/src/idle.rs) records a monotonic instant and, on macOS, a second reading from a clock that includes sleep. `is_idle` triggers on either elapsed threshold, or on a missing or reversed reading from a configured sleep clock. `Keys` distinguishes a new press from repeated events. The [root view](../../../crates/oxidevault-app/src/app.rs) checks on a one-second timer and on input, wake and render paths. `enforce_idle` can consume the event that revealed expiry before a handler acts on the vault.

## [DES-COVER] Hold, verify and resume

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

The [root view](../../../crates/oxidevault-app/src/app.rs) asks the shell for unsaved work and the session for busy state. Its `cover` removes transient layers and saves a weak focus target. [Session](../../../crates/oxidevault-app/src/session.rs) moves the service out of the ordinary command path. A busy worker may already hold it. A completed save can make the cover unnecessary, in which case the next idle check locks the session.

[CoverView](../../../crates/oxidevault-app/src/cover.rs) handles the answer without rendering vault fields. `retry_delay` doubles from one second up to thirty. The input timeout is thirty seconds. [Session](../../../crates/oxidevault-app/src/session.rs) checks a held service in the background through `check_credentials`. Only success makes the service available again. A late response after quitting cannot revive it. On resume, `uncover` in [app.rs](../../../crates/oxidevault-app/src/app.rs) restores focus where possible and resets activity. Local Access remains suspended until resumed. See the [idle policy](../../adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md).

## [DES-CLIP] One active copy

<!-- @see spec.md [FR-4] [FR-5] -->

[Session](../../../crates/oxidevault-app/src/session.rs) rejects empty copies and ignores copy requests while covered. `copy_entry_value` retains the last value in a secret string and assigns a generation to the countdown. Both the timer and the button call `finish_copy`. It ignores old generations. `clear_clipboard_now` takes the remembered value and writes an empty string only on an exact text match. The timer can run behind a cover. A lock also checks the clipboard on exit.

[Notifications](../../../crates/oxidevault-app/src/notify_ui.rs) display the remaining seconds. The live region receives a separate message once per action. A title containing the copied value is omitted and a label containing that value becomes a generic field label.

## Verification

- [idle.rs](../../../crates/oxidevault-app/src/idle.rs) includes `an_unreadable_or_reversed_clock_counts_as_idle` and `a_held_key_counts_once`.
- [cover_ui.rs](../../../crates/oxidevault-app/tests/cover_ui.rs) includes `an_open_draft_is_covered_and_comes_back_as_it_was`, `an_old_picker_saves_no_recovery_copy` and `the_clipboard_is_cleared_on_its_own_timer_behind_the_cover`.
- [desktop_ui.rs](../../../crates/oxidevault-app/tests/desktop_ui.rs) covers `clear_now_and_an_older_timer_leave_a_newer_copy_alone` and `repeated_copy_announces_once_per_action_without_title_or_countdown`. A live-region assertion alone cannot establish spoken output.
