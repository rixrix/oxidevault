---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:52:06.000Z"
tags: ["130-generation-and-totp"]
spec: spec.md
---

# Generated credentials, TOTP and passkey storage — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

The generator takes explicit options. Empty character selections cannot produce a password. The passphrase path chooses words and applies the selected separator and capitalisation. An estimate describes the selection space and does not measure the strength of an arbitrary saved password.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

Generation runs in the desktop and requires no write to the vault. The core interprets stored OTP settings and computes the code for a supplied time.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] -->

The standalone panel lets the user regenerate and copy a value. The entry editor can use a generated value in a draft. The entry view shows a usable one-time code and its remaining time.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-1] [FR-2] -->

Take at least one character from each enabled class, fill the remaining positions and shuffle. For TOTP, select the format by field presence so the same entry always uses the same source.

## [DES-OTP] Select, generate and edit a code

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

Look for legacy settings and seed first, then the OTP URL, then KeePass 2 fields. Preserve the active format on read. An explicit edit normalises the selected value. The entry editor keeps passkey attributes separate. See the [format comparison](../../research/res-totp-and-passkeys.md) for supported fields.

- [totp.rs](../../../crates/oxidevault-core/src/totp.rs) — `settings_of`, `code`, `set` and `remove` separate parsing, display and editing.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `has_passkey` identifies stored attributes.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Editing preserves fields outside the editable list.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

`GeneratorOptions` selects classes and length. `PassphraseOptions` holds the word count, separator and capitalisation. The `otp` field stores a protected URL. `TotpCode` carries the current code and seconds remaining.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

`generate` returns no value for an empty class selection. Password lengths are clamped to 4–128 characters and passphrases to 3–12 words. `Totp` takes an entry ID and Unix time. `SetTotp` accepts an OTP URL or Base32 seed. `RemoveTotp` targets one entry.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] -->

- [generator.rs](../../../crates/oxidevault-app/src/generator.rs) — `generate` and `generate_passphrase` construct the selected output.
- [generator_ui.rs](../../../crates/oxidevault-app/src/generator_ui.rs) — Standalone generator actions.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Generator actions within an entry.

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] -->

The generator uses `rand` and a bundled word list. The core uses `hmac`, `sha1` and `sha2` for supported TOTP algorithms.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

The standalone panel drops its zeroising value on dismissal, cover or lock. The text renderer can hold a separate copy. [Clipboard clearing](../230-session-safeguards/spec.md) applies to copied values. Code debug output masks the digits and invalid input errors omit the seed.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] [FR-3] -->

A present but invalid higher-priority setting can prevent a code even if another format is stored. Validate replacement input before editing so a failed change preserves the working setting.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-1] -->

Compare fixed-time codes across formats and check both sides of a period boundary. Save and reopen a title edit on an entry with passkey attributes to check their preservation.

- [edit_ui.rs](../../../crates/oxidevault-app/tests/edit_ui.rs) — `generator_honours_length_and_classes` and `passphrases_use_the_requested_word_count_separator_and_capitals` check both modes.
- [totp.rs](../../../crates/oxidevault-core/tests/totp.rs) — Time-based generation and mutation fixtures.
- [interop-roundtrip.sh](../../../crates/oxidevault-core/tests/support/interop-roundtrip.sh) — Comparisons with an independent reader.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

Reading preserves the original format. An explicit update writes `otp` and removes `TOTP Seed` and `TOTP Settings`. Removal clears those three fields and leaves KeePass 2 `TimeOtp-*` fields available.
