---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T02:14:49.224Z"
tags: ["100-vault-lifecycle"]
spec: spec.md
---

# Vault lifecycle design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] One service per open vault

<!-- @see spec.md [FR-1] [FR-4] [NFR-1] -->

The desktop uses the UI-independent service. Unlock reads the vault, checks its declared cost, constructs the database key and determines whether editing is safe. The [storage guard](../110-kdbx-storage/design.md) controls writability. Lock consumes the service, so further commands require another session.

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `unlock`, `execute` and `lock` define the session boundary.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `create` and `unlock_with` initialise the model and file baseline.
- [kdf_limit.rs](../../../crates/oxidevault-core/src/kdf_limit.rs) — `check` rejects excessive declared work before derivation.
- [lifecycle.rs](../../../crates/oxidevault-core/tests/lifecycle.rs) — `create_refuses_an_existing_file_and_leaves_it_untouched` checks preservation.
- [credentials.rs](../../../crates/oxidevault-core/tests/credentials.rs) — Single and combined credentials and rejected key files.

## [DES-KEYS] Pending credential changes

<!-- @see spec.md [FR-2] [NFR-1] -->

Key-file input is read into a zeroising buffer. Retain the selected credential parts to construct a database key for writes. Validate replacement inputs before changing the session. Distinguish a change in memory from a successful replacement on disk.

- [credentials.rs](../../../crates/oxidevault-core/src/credentials.rs) — `load` reads the selected factors and `database_key` supplies the library key.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `change_credentials` updates the working vault.
- [lifecycle.rs](../../../crates/oxidevault-core/tests/lifecycle.rs) — `changed_password_applies_on_save_and_the_old_one_stops_working` checks the transition.

## [DES-SETTINGS] Validate the full change

<!-- @see spec.md [FR-3] [NFR-1] -->

Vault settings travel inside the database. Keep desktop preferences such as appearance outside that model. Check history bounds, the individual derivation parameters and the combined work limit before applying settings. Surface warnings independently of errors.

- [settings.rs](../../../crates/oxidevault-core/src/settings.rs) — `validate` and `apply` handle the vault model.
- [settings.rs](../../../crates/oxidevault-core/tests/settings.rs) — Invalid values and persistence after reopening.

## Related files

| Area | Files |
| --- | --- |
| Desktop unlock and vault settings | [unlock.rs](../../../crates/oxidevault-app/src/unlock.rs), [key_form.rs](../../../crates/oxidevault-app/src/key_form.rs), [settings_ui.rs](../../../crates/oxidevault-app/src/settings_ui.rs) |
| Core types and errors | [lib.rs](../../../crates/oxidevault-core/src/lib.rs), [model.rs](../../../crates/oxidevault-core/src/model.rs), [error.rs](../../../crates/oxidevault-core/src/error.rs) |
| Service examples and fixtures | [ov.rs](../../../crates/oxidevault-core/examples/ov.rs), [mod.rs](../../../crates/oxidevault-core/tests/common/mod.rs) |
| Session checks | [e2e_service.rs](../../../crates/oxidevault-core/tests/e2e_service.rs), [service.rs](../../../crates/oxidevault-core/tests/service.rs), [lifecycle_ui.rs](../../../crates/oxidevault-app/tests/lifecycle_ui.rs) |
