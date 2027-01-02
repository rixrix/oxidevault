---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:49.224Z"
updated_at: "2027-01-02T03:51:12.000Z"
tags: ["100-vault-lifecycle"]
spec: spec.md
---

# Vault lifecycle — Design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-4] [NFR-1] -->

The desktop uses the UI-independent service. Unlock reads the vault, checks its declared cost, constructs the database key and determines whether editing is safe. The [storage guard](../110-kdbx-storage/design.md) controls writability. Lock consumes the service, so further commands require another session.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-4] -->

Each `VaultService` owns one unlocked `Vault`. The desktop chooses the next file and resolves unfinished work before switching sessions.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

The unlock form collects the password and key file. A separate form changes those factors on an open vault. Vault settings show derivation warnings alongside editable limits.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-4] -->

A [covered session](../../adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md) keeps unsaved work. The desktop verifies the working credentials without reopening a file that may still require the previous ones.

## [DES-KEYS] Pending credential changes

<!-- @see spec.md [FR-2] [NFR-1] -->

Load key-file input into a zeroising buffer. Only after validation does the vault replace its credential parts and mark itself dirty. Cover checks and recovery copies use the new credentials immediately. The original file still opens with the old credentials until replacement.

- [credentials.rs](../../../crates/oxidevault-core/src/credentials.rs) — `load` reads the selected factors and `database_key` supplies the library key.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `change_credentials` updates the working vault.

## [DES-SETTINGS] Validate the full change

<!-- @see spec.md [FR-3] [NFR-1] -->

Vault settings travel inside the database. Keep desktop preferences such as appearance outside that model. Check history bounds, the individual derivation parameters and the combined work limit before applying settings. Surface warnings independently of errors.

- [settings.rs](../../../crates/oxidevault-core/src/settings.rs) — `validate` and `apply` handle the vault model.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

`Credentials` carries a password, a key-file path or both. `KeyParts` retains the loaded factors for writes. `VaultSettings` describes the database name, recycle bin, history limits and derivation parameters.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] -->

`create` and `unlock` return a service on success. `change_credentials` and `set_settings` update its working state. `verify_credentials` checks the current factors. `lock` consumes the service.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

- [service.rs](../../../crates/oxidevault-core/src/service.rs) — `unlock`, `execute` and `lock` define the session boundary.
- [vault.rs](../../../crates/oxidevault-core/src/vault.rs) — `create` and `unlock_with` initialise the model and file baseline.
- [kdf_limit.rs](../../../crates/oxidevault-core/src/kdf_limit.rs) — `check` rejects excessive declared work before derivation.

| Area | Files |
| --- | --- |
| Desktop unlock and vault settings | [unlock.rs](../../../crates/oxidevault-app/src/unlock.rs), [key_form.rs](../../../crates/oxidevault-app/src/key_form.rs), [settings_ui.rs](../../../crates/oxidevault-app/src/settings_ui.rs) |
| Core types and errors | [lib.rs](../../../crates/oxidevault-core/src/lib.rs), [model.rs](../../../crates/oxidevault-core/src/model.rs), [error.rs](../../../crates/oxidevault-core/src/error.rs) |
| Service examples and fixtures | [ov.rs](../../../crates/oxidevault-core/examples/ov.rs), [mod.rs](../../../crates/oxidevault-core/tests/common/mod.rs) |
| Session checks | [e2e_service.rs](../../../crates/oxidevault-core/tests/e2e_service.rs), [service.rs](../../../crates/oxidevault-core/tests/service.rs), [lifecycle_ui.rs](../../../crates/oxidevault-app/tests/lifecycle_ui.rs) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] -->

The `keepass` library opens the database with the assembled key. [Storage and recovery](../110-kdbx-storage/design.md) verifies encrypted bytes before creating or replacing a file.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-1] [FR-2] [NFR-1] -->

Check declared work before derivation. Keep key material out of errors and debug output. Cover verification gives the same rejection for a mismatch, an omitted factor or an unreadable key file.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-2] [FR-3] -->

An occupied creation path stays untouched. Rejected credentials leave the working key intact. A save failure before replacement leaves the old file in place. If Unix directory sync fails after replacement, the file can already require the new credentials. Check the file before retrying.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] -->

Compare the session and file separately before and after save. Exercise excessive derivation costs in `absurd_costs_are_refused` and invalid settings with a clean vault.

- [lifecycle.rs](../../../crates/oxidevault-core/tests/lifecycle.rs) — `create_refuses_an_existing_file_and_leaves_it_untouched` checks preservation.
- [credentials.rs](../../../crates/oxidevault-core/tests/credentials.rs) — Single and combined credentials and rejected key files.
- [lifecycle.rs](../../../crates/oxidevault-core/tests/lifecycle.rs) — `changed_password_applies_on_save_and_the_old_one_stops_working` checks the transition.
- [settings.rs](../../../crates/oxidevault-core/tests/settings.rs) — Invalid values and persistence after reopening.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-2] -->

New vaults use KDBX 4. After changing credentials, verify that the replacement reopens with the new factors. A rotating backup still requires the factors in effect when the previous file was written.
