---
afx: true
type: SPRINT
status: Approved
owner: "@richard-sentino"
version: "1.0"
created_at: "2026-12-05T01:21:55.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["03-vault-lifecycle", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Vault Lifecycle — Sprint Brief (Sprint 03)

> **Format**: Single-document SDD (spec + design + tasks).
> **Approval**: Scope approved on 2026-12-05: six items plus visual polish with good colour contrast.
> **Phases**: read `AGENTS.md` first. Each phase owns its files; `scripts/check.sh` must pass before a phase is reported done.

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [blueprint](../../00-blueprint/blueprint.md)
- **Previous sprint**: [02-daily-driver](../02-daily-driver/02-daily-driver.md) (Compatibility Contract, [DES-API], [DES-UI], [DES-TEST] still apply)
- **Behaviour reference**: [KeePassXC](https://github.com/keepassxreboot/keepassxc), for compatibility only: `src/core/Database.cpp` (new database defaults, `setKey`, KDF change), `src/format/KeePass2Writer.cpp` and `src/format/Kdbx4Writer.cpp` (which features force KDBX 4), `src/gui/wizard/` and `src/gui/databasekey/` (what a new vault and a key change set).

---

## 1. Spec

### Problem Statement

OxideVault can only work on vaults made elsewhere, opens KDBX 3.1 vaults read-only, can't change a vault's master key, and its editor can leave an entry half-changed when one step fails. These gaps stop it being usable on its own. The UI also needs a stronger visual identity with reliable colour contrast.

### Requirements

#### Functional Requirements

| ID   | Requirement                                                                                                                                                                                                                                                                                                              | Priority    |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------- |
| FR-1 | Create a new vault: choose a file, a name, and a password and/or key file. Written as KDBX 4 with Argon2 key derivation and the recycle bin enabled, as KeePassXC's defaults. Never overwrites an existing file.                                                                                                         | Must Have   |
| FR-2 | Upgrade a KDBX 3.x vault to KDBX 4 on request so it becomes writable. Nothing is written until the user saves; the upgrade is refused if anything would be lost.                                                                                                                                                         | Must Have   |
| FR-3 | Change the master password and/or key file of an open vault. Takes effect on the next save; a failed save leaves the old credentials working.                                                                                                                                                                            | Must Have   |
| FR-4 | Atomic changes: several commands applied as one. If any fails, none are applied. The editor's Done uses this.                                                                                                                                                                                                            | Must Have   |
| FR-5 | Editor fixes: custom field value boxes use the available width; the raw TOTP attributes are not listed as custom fields but are kept on save; selecting another entry while the editor is open asks to apply or discard; expiry uses a date picker if the toolkit has one that works, else stays a validated text field. | Must Have   |
| FR-6 | The entry list shows a TOTP and a passkey marker per entry (`EntrySummary.has_totp`, `has_passkey`).                                                                                                                                                                                                                     | Should Have |
| FR-7 | Visual identity: a restrained accent colour, clearer hierarchy and states, with text and icon contrast of at least WCAG AA (4.5:1 for text, 3:1 for icons and large text) in light and dark.                                                                                                                             | Must Have   |

#### Non-Functional Requirements

| ID    | Requirement   | Target                                                                                                          |
| ----- | ------------- | --------------------------------------------------------------------------------------------------------------- |
| NFR-1 | Compatibility | New, upgraded and re-keyed vaults open in KeePassXC 2.8 with the right credentials and identical content.       |
| NFR-2 | Data safety   | Every write still goes through the preservation guard and the atomic, verified save.                            |
| NFR-3 | Security      | New passwords and key material follow the rules in `AGENTS.md`; nothing secret in status text, logs or `Debug`. |
| NFR-4 | Quality       | `scripts/check.sh` passes; each behaviour has a test at the lowest level that proves it.                        |

### Acceptance Criteria

- [x] A vault created by OxideVault opens in `keepassxc-cli` with its password, its key file, and both. [FR-1] [NFR-1]
- [x] Creating over an existing file is refused and the file is untouched. [FR-1]
- [x] `fixtures/kdbx/kdbx31-minimal.kdbx` upgrades, saves as KDBX 4, reopens writable, and KeePassXC shows the same entries. [FR-2]
- [x] After a master-key change and save, the new credentials open the vault in both apps and the old ones don't. [FR-3]
- [x] A batch whose last command fails leaves the vault exactly as before (same model, not dirty). [FR-4]
- [x] Editor Done with one invalid step applies nothing and shows the error. [FR-4] [FR-5]
- [x] TOTP attributes hidden in the editor survive Done and Save. [FR-5]
- [x] List rows mark TOTP and passkey entries. [FR-6]
- [x] Contrast ratios for the chosen colours are computed and listed in the journal for light and dark. [FR-7]
- [x] Round-trip script covers create, upgrade and re-key. [NFR-1]

### Non-Goals (Out of Scope)

- KDF tuning UI, cipher choice, database settings screen, YubiKey.
- Converting KDBX 4 down to 3.x; merging vaults.
- Signing or packaging the app.

### Open Questions

| #   | Question                                                                                                                                                                      | Status   | Blocking | Resolution                                                                                                                                                                     |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1   | KDBX 3 keeps attachments in the XML and KDBX 4 in the inner header, so the preservation comparison will differ structurally on upgrade. Which differences are safe to accept? | Resolved | No       | `Meta/Binaries` may move (bytes proven by model equality) and timestamps may change encoding if they decode to the same second; anything else blocks the upgrade (`guard.rs`). |
| 2   | Does `gpui-component` 0.12 have a usable date picker?                                                                                                                         | Resolved | No       | Yes; the editor uses it (adds the `jiff` crate, already in the lock file).                                                                                                     |
| 3   | KeePassXC writes KDBX 4.0 for most vaults and the `keepass` crate only writes 4.1.                                                                                            | Resolved | No       | 4.0 vaults open writable and are saved as 4.1 after the guard passes (`vault.rs`); fixture `kdbx40-sample.kdbx`.                                                               |

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-OVR] Overview

Three additions to `VaultService` (create, upgrade, change credentials) and one new command (`Batch`), all behind the existing guard and save path; UI screens for them; an editor that applies through one batch; and a small theme layer with an accent colour.

### [DES-API] API Contracts

Already stubbed in `crates/oxidevault-core/src/service.rs` and `model.rs`; keep these signatures:

```rust
impl VaultService {
    pub fn create(path: &Path, credentials: Credentials, name: &str) -> Result<Self, VaultError>;
    pub fn can_upgrade(&self) -> bool;
    pub fn upgrade_format(&mut self) -> Result<(), VaultError>;
    pub fn change_credentials(&mut self, new: Credentials) -> Result<(), VaultError>;
}
pub enum Command { /* … */ Batch(Vec<Command>) }   // no Save, no nested Batch
pub enum Outcome { /* … */ Batch(Vec<Outcome>) }
pub struct EntrySummary { /* … */ pub has_totp: bool, pub has_passkey: bool }   // already filled in
```

- `create`: build an empty database with the `keepass` crate's KDBX 4 defaults, set name, recycle bin enabled, write with the atomic save path to a path that must not exist, then open it normally so the guard runs.
- `upgrade_format`: `keepass::Database::upgrade`; re-run the preservation comparison against the original file; on success the vault is writable and dirty.
- `change_credentials`: needs a writable vault and non-empty credentials; swaps the key parts; dirty. `Vault::save` already encrypts with the current key parts and verifies by re-reading.
- `Batch`: snapshot the database and dirty flag, run the commands, restore the snapshot on the first error. `Session` treats a batch as one write (one revision bump, one auto-save).

### [DES-UI] User Interface & UX

- **Unlock screen**: a "New vault…" secondary action. New-vault form in the same card: file (save dialog), name, password with confirmation and reveal, optional key file; Create runs in the background.
- **Read-only banner**: for KDBX 3.x it offers "Upgrade to KDBX 4", with one sentence on what that means (other apps need KDBX 4 support; nothing changes on disk until Save).
- **Change master key**: a dialog from a top-bar menu or the File menu: new password with confirmation, optional key file, and a reminder that it applies on Save.
- **Editor**: as FR-5. Done builds one `Batch`.
- **List**: small Clock (TOTP) and Fingerprint (passkey) markers at the right of a row.
- **Visual identity** ([FR-7]): keep the calm layout. Add one accent hue (a rust/copper tone fits the name) used for the primary button, selection, focus rings, links and the app tile; neutral greys elsewhere; danger and warning colours only for their meanings. Define the accent in `theme.rs` for light and dark by overriding the toolkit theme's colours, never as scattered literals. Check every foreground/background pair with a small contrast function (a unit test in `theme.rs` asserting the ratios is ideal). Improve: selected and hover states, section spacing, the unlock card, empty states, button hierarchy (one primary per screen).

### [DES-FILES] File Structure

| Files                                                                                                              | Phase |
| ------------------------------------------------------------------------------------------------------------------ | ----- |
| `crates/oxidevault-core/**` (src, tests)                                                                           | 1     |
| `crates/oxidevault-app/**` (src, tests, assets)                                                                    | 2     |
| `scripts/interop-roundtrip.sh`, `scripts/make-fixtures.sh`, `crates/oxidevault-core/examples/ov.rs`, `fixtures/**` | 3     |

### [DES-TEST] Testing Strategy

Unit and service tests in the core for each acceptance criterion; headless UI tests for new-vault, upgrade, change-key, batch Done and the editor fixes; round-trip sections with `keepassxc-cli`; a contrast unit test.

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### Phase 1: Core

> Owns `crates/oxidevault-core/src` and `crates/oxidevault-core/tests`

#### 1.1 Create a vault

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/tests/lifecycle.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-1] [DES-API] -->

- [x] `VaultService::create` with tests, including refusal to overwrite

#### 1.2 Upgrade KDBX 3.x

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/src/guard.rs, crates/oxidevault-core/tests/lifecycle.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-2] [DES-API] -->

- [x] `can_upgrade`, `upgrade_format`, guard decision for the format change, tests

#### 1.3 Change master key

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/src/credentials.rs, crates/oxidevault-core/tests/lifecycle.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-3] [DES-API] -->

- [x] `change_credentials` with tests, including a failed save keeping the old key working

#### 1.4 Batch

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/tests/batch.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-4] [DES-API] -->

- [x] `Command::Batch` with rollback, tests

### Phase 2: App

> Owns `crates/oxidevault-app` · Codes against the stubs; core features may return "not available yet" until Phase 1 lands

#### 2.1 New vault, upgrade, change key

<!-- files: crates/oxidevault-app/src/unlock.rs, crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/session.rs, crates/oxidevault-app/src/dialogs.rs, crates/oxidevault-app/tests/lifecycle_ui.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-1] [FR-2] [FR-3] [DES-UI] -->

- [x] Screens and flows with headless tests

#### 2.2 Editor and list

<!-- files: crates/oxidevault-app/src/entry_editor.rs, crates/oxidevault-app/src/entry_list.rs, crates/oxidevault-app/src/entry_detail.rs, crates/oxidevault-app/tests/edit_ui.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-4] [FR-5] [FR-6] [DES-UI] -->

- [x] Batch Done, the four editor fixes, list markers, tests

#### 2.3 Visual identity

<!-- files: crates/oxidevault-app/src/theme.rs, crates/oxidevault-app/src/*.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-7] [DES-UI] -->

- [x] Accent theme for light and dark with a contrast test; states and hierarchy pass

### Phase 3: Interop

> Runs after Phase 1 · Owns the files listed in [DES-FILES]

#### 3.1 Round trip for lifecycle

<!-- files: scripts/interop-roundtrip.sh, crates/oxidevault-core/examples/ov.rs -->
<!-- @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [NFR-1] -->

- [x] Driver subcommands `new`, `upgrade`, `rekey`; script steps checked with `keepassxc-cli`

### Cross-Reference Index

| Task | Spec Requirement       | Design Section |
| ---- | ---------------------- | -------------- |
| 1.1  | [FR-1]                 | [DES-API]      |
| 1.2  | [FR-2]                 | [DES-API]      |
| 1.3  | [FR-3]                 | [DES-API]      |
| 1.4  | [FR-4]                 | [DES-API]      |
| 2.1  | [FR-1], [FR-2], [FR-3] | [DES-UI]       |
| 2.2  | [FR-4], [FR-5], [FR-6] | [DES-UI]       |
| 2.3  | [FR-7]                 | [DES-UI]       |
| 3.1  | [NFR-1]                | [DES-TEST]     |

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 03-vault-lifecycle.md. Do not add content below it. -->

| Date       | Task    | Action                                            | Files Modified                                                                                                      | Agent | Human |
| ---------- | ------- | ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- | ----- | ----- |
| 2026-12-05 | 0       | Spec and stubs                                    | `docs/specs/900-sprint/03-vault-lifecycle/*`, crates/oxidevault-core/src/{service,model,entries}.rs                 | ✓     | -     |
| 2026-12-05 | 1.1–1.4 | Coded + Verified                                  | crates/oxidevault-core/src/{service,vault,guard,save}.rs, tests/{lifecycle,batch}.rs                                | ✓     | -     |
| 2026-12-05 | 2.1–2.3 | Coded + Verified (headless; screen check pending) | `crates/oxidevault-app/**`                                                                                          | ✓     | -     |
| 2026-12-05 | 3.1     | Coded + Verified (round trip 137/137)             | `scripts/*`, crates/oxidevault-core/examples/ov.rs, fixtures/kdbx/kdbx31-attachment.kdbx                            | ✓     | -     |
| 2026-12-05 | fix     | KDBX 4.0 vaults saved as 4.1                      | crates/oxidevault-core/src/vault.rs, tests/lifecycle.rs, fixtures/kdbx/kdbx40-sample.kdbx, scripts/make-fixtures.sh | ✓     | -     |

<!-- SPRINT-SECTION-END: SESSIONS -->
