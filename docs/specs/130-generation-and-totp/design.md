---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["130-generation-and-totp"]
spec: spec.md
---

# Generated credentials, TOTP and passkey storage design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Generation belongs to the desktop

<!-- @see spec.md [FR-1] [NFR-1] -->

The generator takes explicit options. Empty character selections cannot produce a password. The passphrase path chooses words and applies the selected separator and capitalisation. An estimate describes the selection space and does not measure the strength of an arbitrary saved password.

- [generator.rs](../../../crates/oxidevault-app/src/generator.rs) — `generate` and `generate_passphrase` construct the selected output.
- [generator_ui.rs](../../../crates/oxidevault-app/src/generator_ui.rs) — Standalone generator actions.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Generator actions within an entry.
- [edit_ui.rs](../../../crates/oxidevault-app/tests/edit_ui.rs) — `generator_honours_length_and_classes` and `passphrases_use_the_requested_word_count_separator_and_capitals` check both modes.

## [DES-OTP] Select, generate and edit a code

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

Look for legacy settings and seed first, then the OTP URL, then KeePass 2 fields. Preserve the active format on read. An explicit edit normalises the selected value. The entry editor keeps passkey attributes separate. See the [format comparison](../../research/res-totp-and-passkeys.md) for supported fields.

- [totp.rs](../../../crates/oxidevault-core/src/totp.rs) — `settings_of`, `code`, `set` and `remove` separate parsing, display and editing.
- [entries.rs](../../../crates/oxidevault-core/src/entries.rs) — `has_passkey` identifies stored attributes.
- [entry_editor.rs](../../../crates/oxidevault-app/src/entry_editor.rs) — Editing preserves fields outside the editable list.
- [totp.rs](../../../crates/oxidevault-core/tests/totp.rs) — Time-based generation and mutation fixtures.
- [interop-roundtrip.sh](../../../crates/oxidevault-core/tests/support/interop-roundtrip.sh) — Comparisons with an independent reader.
