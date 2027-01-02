---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:51.000Z"
updated_at: "2027-01-02T03:52:10.759Z"
tags: ["230-session-safeguards"]
spec: spec.md
---

# Session safeguards — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

[Activity](../../../crates/oxidevault-app/src/idle.rs) records a monotonic instant and, on macOS, a second reading from a clock that includes sleep. `is_idle` triggers on either elapsed threshold, or on a missing or reversed reading from a configured sleep clock. `Keys` distinguishes a new press from repeated events. The [root view](../../../crates/oxidevault-app/src/app.rs) checks on a one-second timer and on input, wake and render paths. `enforce_idle` can consume the event that revealed expiry before a handler acts on the vault.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

The root view decides when to lock or cover. The session controls access to the vault service and runs clipboard cleanup on a separate deadline. The credential prompt can ask the session to verify an answer without direct access to vault fields.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [FR-5] -->

Cover replaces vault content and notices with a credential prompt. A user can retry after the delay or confirm discard and quit. During normal use, the copy notice displays seconds remaining and **Clear now**. Its spoken message omits the title and countdown.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [NFR-1] -->

A clean vault can lock immediately. A changed draft or busy session needs a cover so expiry does not force an unrequested save or discard. Clipboard cleanup remains separate because hiding the window leaves copied text available to other applications.

## [DES-COVER] Hold, verify and resume

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

The [root view](../../../crates/oxidevault-app/src/app.rs) asks the shell for unsaved work and the session for busy state. Its `cover` removes transient layers and saves a weak focus target. [Session](../../../crates/oxidevault-app/src/session.rs) moves the service out of the ordinary command path. A busy worker may already hold it. A completed save can make the cover unnecessary, in which case the next idle check locks the session.

[CoverView](../../../crates/oxidevault-app/src/cover.rs) handles the answer without rendering vault fields. `retry_delay` doubles from one second up to thirty. The input timeout is thirty seconds. [Session](../../../crates/oxidevault-app/src/session.rs) checks a held service in the background through `check_credentials`. Only success makes the service available again. A late response after quitting cannot revive it. On resume, `uncover` in [app.rs](../../../crates/oxidevault-app/src/app.rs) restores focus where possible and resets activity. Local Access remains suspended until resumed. See the [idle policy](../../adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md).

## [DES-CLIP] One active copy

<!-- @see spec.md [FR-4] [FR-5] -->

[Session](../../../crates/oxidevault-app/src/session.rs) rejects empty copies and ignores copy requests while covered. `copy_entry_value` retains the last value in a secret string and assigns a generation to the countdown. Both the timer and the button call `finish_copy`. It ignores old generations. `clear_clipboard_now` takes the remembered value and writes an empty string only on an exact text match. The timer can run behind a cover. A lock also checks the clipboard on exit.

[Notifications](../../../crates/oxidevault-app/src/notify_ui.rs) display the remaining seconds. The live region receives a separate message once per action. A title containing the copied value is omitted and a label containing that value becomes a generic field label.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-2] [FR-3] [FR-4] -->

`Cover::Off` permits normal session access. `Held` owns the service, `Away` tracks a service already with a worker and `Checking` preserves the dirty flag during verification. Clipboard state pairs a generation number with the last copied secret. The countdown belongs to that generation.

## [DES-API] API Contracts

<!-- @see spec.md [FR-3] [FR-4] -->

`check_credentials` returns whether verification started. The later `CredentialsChecked` event reports acceptance. A busy service cannot start another check. `finish_copy` takes a generation number so an old button or timer cannot end a newer copy.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] -->

[idle.rs](../../../crates/oxidevault-app/src/idle.rs) measures activity and [app.rs](../../../crates/oxidevault-app/src/app.rs) enforces expiry. [cover.rs](../../../crates/oxidevault-app/src/cover.rs) owns the answer form. [session.rs](../../../crates/oxidevault-app/src/session.rs) manages the service and clipboard. [notify_ui.rs](../../../crates/oxidevault-app/src/notify_ui.rs) renders notices.

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

[Preferences](../220-preferences/design.md) supplies timeout choices. The [shell](../200-desktop-shell/design.md) reports unsaved changes. GPUI supplies the monotonic timer and clipboard access. Only macOS adds the clock that counts sleep.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-2] [FR-3] [FR-4] [NFR-1] -->

A covered session can still hold decrypted data. The cover blocks ordinary vault commands and stale picker results. It offers a remembered key file only for the same vault when the file exists and the held service requires a password. Clipboard comparison cannot distinguish a replacement with identical text or clear clipboard history.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

A failed or reversed reading from a configured sleep clock triggers expiry. A rejected answer leaves the service held and starts the retry delay. After thirty seconds without input the form clears the password and restores the offered key-file choice. If clipboard text has changed, cleanup leaves the replacement alone.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

- [idle.rs](../../../crates/oxidevault-app/src/idle.rs) includes `an_unreadable_or_reversed_clock_counts_as_idle` and `a_held_key_counts_once`.
- [cover_ui.rs](../../../crates/oxidevault-app/tests/cover_ui.rs) includes `an_open_draft_is_covered_and_comes_back_as_it_was`, `an_old_picker_saves_no_recovery_copy` and `the_clipboard_is_cleared_on_its_own_timer_behind_the_cover`.
- [desktop_ui.rs](../../../crates/oxidevault-app/tests/desktop_ui.rs) covers `clear_now_and_an_older_timer_leave_a_newer_copy_alone` and `repeated_copy_announces_once_per_action_without_title_or_countdown`. A live-region assertion alone cannot establish spoken output.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-4] -->

The cover and copy generation last only for the desktop session. Existing vaults require no migration. A change to the clipboard preference affects the next copy and leaves the current deadline intact.
