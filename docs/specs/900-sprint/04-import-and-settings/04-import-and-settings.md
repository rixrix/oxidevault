---
afx: true
type: SPRINT
status: Approved
owner: "@richard-sentino"
version: "1.1"
created_at: "2026-12-05T01:57:36.000Z"
updated_at: "2026-12-05T08:10:29.000Z"
tags: ["04-import-and-settings", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Import and Settings — Sprint Brief (Sprint 04)

> **Format**: Single-document SDD (spec + design + tasks).
> **Approval**: Original scope (13 items) and the new dependencies approved on 2026-12-05.
> **Phases**: read `AGENTS.md` first. Each phase owns its files; `scripts/check.sh` must pass before a phase is reported done.

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [blueprint](../../00-blueprint/blueprint.md)
- **Previous sprints**: [02-daily-driver](../02-daily-driver/02-daily-driver.md) (Compatibility Contract, [DES-UI]), [03-vault-lifecycle](../03-vault-lifecycle/03-vault-lifecycle.md)
- **Formats** (write importers from the vendors' published documentation, not from another project's code): Bitwarden "Export vault data" JSON; 1Password "1PUX format"; LastPass CSV export columns (`url,username,password,totp,extra,name,grouping,fav`); KeePassXC CSV export columns.
- **Behaviour reference** for what an imported entry should look like in a KDBX vault: [KeePassXC](https://github.com/keepassxreboot/keepassxc), for compatibility only.

---

## 1. Spec

### Problem Statement

People arrive from other password managers. OxideVault needs to bring their data in safely, let them manage vault settings without another app, and close the loose ends left by Sprint 03.

### Requirements

#### Functional Requirements

| ID    | Requirement                                                                                                                                                                                                        | Priority    |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------- |
| FR-1  | Import a Bitwarden unencrypted JSON export: folders become groups; logins, secure notes, cards and identities become entries; custom fields, TOTP, URIs (first is URL, the rest custom fields) and notes are kept. | Must Have   |
| FR-2  | Import a 1Password `.1pux` export: accounts and vaults become groups; items become entries with fields, sections as custom fields, TOTP, tags, notes and file attachments.                                         | Must Have   |
| FR-3  | Import and export CSV: import LastPass CSV and KeePassXC CSV by recognising their headers, and any other CSV by column mapping; export the vault as KeePassXC-style CSV after an explicit plaintext warning.       | Must Have   |
| FR-4  | Import preview: before anything is written, show counts by group and type, what can't be imported and why, and where it will go. Import is all-or-nothing and only in memory until Save.                           | Must Have   |
| FR-5  | Vault settings: name, description, recycle bin on/off, history limits (items and size), key-derivation function and strength. Applied on Save.                                                                     | Must Have   |
| FR-6  | Upgrading a KDBX 3.x vault offers to switch key derivation to Argon2 (KeePassXC's default for KDBX 4).                                                                                                             | Should Have |
| FR-7  | Creating an entry with TOTP and attachments is one atomic step.                                                                                                                                                    | Must Have   |
| FR-8  | Editor: passkey attributes (`KPEX_PASSKEY_*`, `KPXC_PASSKEY_USERNAME`) are hidden but kept on save, like TOTP attributes; duplicating an entry with unsaved editor changes asks to apply or discard first.         | Must Have   |
| FR-9  | Password generator: passphrases from a bundled word list, exclude look-alike characters, and a strength estimate.                                                                                                  | Should Have |
| FR-10 | An app icon in the brand colour, used by the macOS app bundle.                                                                                                                                                     | Should Have |
| FR-11 | A real KDBX 3.x file whose upgrade would lose data is refused (test with a fixture).                                                                                                                               | Must Have   |
| FR-12 | Switch from an open vault to another local vault, protecting unsaved vault changes and editor drafts.                                                                                                              | Must Have   |

#### Non-Functional Requirements

| ID    | Requirement   | Target                                                                                                                                                                                                                                                                        |
| ----- | ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| NFR-1 | Compatibility | An imported and saved vault opens in KeePassXC 2.8 with the same entries, fields, TOTP codes and attachment bytes.                                                                                                                                                            |
| NFR-2 | Security      | Export files are plaintext: read them, never copy or cache them, keep parsed secrets in zeroising types, and tell the user to delete the export afterwards. Nothing from an import appears in logs, errors or status text. CSV export writes only to the path the user chose. |
| NFR-3 | Robustness    | A malformed, truncated or hostile export (huge file, zip bomb, path traversal names in a zip, unknown item types) produces an error or a warning, never a panic, a hang or a write outside the vault. Size limits are enforced.                                               |
| NFR-4 | Dependencies  | Only `serde`/`serde_json`, `zip` (deflate only, no default features beyond what's needed) and `csv` are added, in `oxidevault-core`.                                                                                                                                          |
| NFR-5 | Quality       | `scripts/check.sh` passes; importers are tested against synthetic exports in `fixtures/imports/`.                                                                                                                                                                             |

### Acceptance Criteria

- [ ] Each importer turns its synthetic export into the expected groups, entries, fields, TOTP and attachments. [FR-1] [FR-2] [FR-3]
- [ ] Imported TOTP produces the same code as `keepassxc-cli show -t` after save. [NFR-1]
- [ ] The preview lists unsupported items; cancelling leaves the vault untouched and not dirty. [FR-4]
- [ ] A failing import (bad item in the middle) changes nothing. [FR-4]
- [ ] Hostile inputs in [NFR-3] are rejected without panic; a test covers each. [NFR-3]
- [ ] CSV export then CSV import reproduces titles, usernames, passwords, URLs, notes and groups. [FR-3]
- [ ] Settings changes survive save and reopen and are shown by `keepassxc-cli db-info` where it reports them. [FR-5]
- [ ] Upgrade with Argon2 chosen saves as KDBX 4 with Argon2 and opens in KeePassXC. [FR-6]
- [ ] A new entry with an invalid TOTP secret creates nothing. [FR-7]
- [ ] Passkey attributes survive an editor Done and Save; the duplicate prompt appears. [FR-8]
- [ ] Generated passphrases use the requested word count and separator. [FR-9]
- [ ] The app shows the icon. [FR-10]
- [ ] The lossy-upgrade fixture is refused and stays KDBX 3. [FR-11]
- [x] Switch between two synthetic vaults through the Vault menu and Cmd-O. A cancelled picker or save prompt preserves the original session, and a failed save prevents the switch. The new vault requires its own credentials. [FR-12]

### Non-Goals (Out of Scope)

- Bitwarden password-protected exports, 1Password OPVault, importing passkeys, merging duplicates, importing into an existing entry.
- Health report, browser integration, signing.

### Open Questions

| #   | Question                                                                         | Status | Blocking | Resolution                                              |
| --- | -------------------------------------------------------------------------------- | ------ | -------- | ------------------------------------------------------- |
| 1   | Synthetic samples are written from the published formats. Do real exports match? | Open   | No       | Samples from real exports pending (throwaway accounts). |

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-OVR] Overview

Importers are pure parsers in `oxidevault-core` that turn a file into an `ImportPlan` without touching a vault. The UI shows the plan; applying it is one atomic vault operation. Settings and the atomic create are small additions to `VaultService`.

### [DES-API] API Contracts

Stubbed in `crates/oxidevault-core/src/{import,settings}.rs` and `service.rs`; keep these signatures.

```rust
pub enum ImportFormat { BitwardenJson, OnePassword1pux, LastPassCsv, KeePassXcCsv, GenericCsv }
pub struct CsvMapping { pub title: Option<usize>, pub username: Option<usize>, pub password: Option<usize>,
                        pub url: Option<usize>, pub notes: Option<usize>, pub group: Option<usize>, pub totp: Option<usize> }
pub struct ImportEntry { pub group_path: Vec<String>, pub edit: EntryEdit, pub totp: Option<SecretString>,
                         pub attachments: Vec<(String, Vec<u8>)> }
pub struct ImportPlan { pub format: ImportFormat, pub entries: Vec<ImportEntry>, pub warnings: Vec<String> }

pub fn detect_format(path: &Path) -> Result<ImportFormat, ImportError>;
pub fn csv_headers(path: &Path) -> Result<Vec<String>, ImportError>;
pub fn read_export(path: &Path, format: ImportFormat, mapping: Option<&CsvMapping>) -> Result<ImportPlan, ImportError>;

pub enum KdfSettings { AesKdf { rounds: u64 }, Argon2d { iterations: u64, memory_kib: u64, parallelism: u32 },
                       Argon2id { iterations: u64, memory_kib: u64, parallelism: u32 } }
pub struct VaultSettings { pub name: String, pub description: String, pub recycle_bin_enabled: bool,
                           pub history_max_items: Option<u32>, pub history_max_size: Option<u64>, pub kdf: KdfSettings }

impl VaultService {
    pub fn import(&mut self, plan: &ImportPlan, into: GroupId) -> Result<usize, VaultError>;  // entries created; atomic
    pub fn export_csv(&self, path: &Path) -> Result<usize, VaultError>;                       // refuses an existing path
    pub fn settings(&self) -> VaultSettings;
    pub fn set_settings(&mut self, settings: &VaultSettings) -> Result<bool, VaultError>;     // false if unchanged
}
pub enum Command { /* … */ CreateEntryFull { group: GroupId, edit: EntryEdit, totp: Option<SecretString>,
                                             attachments: Vec<(String, Vec<u8>)> } }           // atomic; Outcome::Created
```

- Warnings and errors name item titles and types only, never field values.
- `import` creates missing groups under `into`, reuses existing ones by name, and uses the same rollback as `Batch`.
- Limits: export file at most 64 MiB; at most 100,000 items; each attachment at most 16 MiB; zip entries read by name from the archive index with their declared and actual sizes checked, never extracted to disk.
- KDF changes take effect at the next Save; Argon2 memory is bounded (8 MiB to 1 GiB) and iterations at least 1.

### [DES-UI] User Interface & UX

- **Import** (File menu and the top-bar menu): choose a file → format is detected (CSV with unknown headers shows a column-mapping step) → preview (counts per group, warnings, destination group picker, a reminder to delete the export file) → Import. The result is unsaved until Save, with one Undo-style "Discard import" while still unsaved.
- **Export CSV** (File menu): a warning dialog that the file is unencrypted, then a save dialog.
- **Vault settings** (top-bar menu): one dialog with name, description, recycle bin, history limits, and key derivation as three presets (Standard, Strong, Custom) with an estimate of unlock time measured on this machine.
- **Upgrade banner**: a checkbox "Also switch to Argon2 key derivation (recommended)", on by default.
- **Switch Vault** (Vault menu, File → Open Vault, or Cmd-O): choose the next file while the current vault stays open. Once a different file is selected, resolve unsaved edits, lock the current vault and show the unlock screen for the selected file.
- **Editor**: as FR-7 and FR-8.
- **Generator**: a Password / Passphrase switch, word count, separator, capitalise, exclude look-alikes; a strength bar with a plain word (Weak, Fair, Strong, Excellent) based on estimated entropy.
- **Icon**: the supplied copper shield in `docs/assets/oxidevault-icon.svg` is packaged as `AppIcon.icns`. The unlock screen and vault header use the angular crest in `docs/assets/oxidevault-logo.svg`. The persistent footer shows the package version and the dev bundle’s UTC build number.
- Follow the theme rules in `AGENTS.md`: colours from `theme.rs` only, new pairs added to the contrast test.

### [DES-FILES] File Structure

| Files                                                                                                                                                           | Phase |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----- |
| `crates/oxidevault-core/**`, root `Cargo.toml` dependencies, `fixtures/imports/*` needed by core tests                                                          | 1     |
| `crates/oxidevault-app/**`, `scripts/make-dev-app.sh`                                                                                                           | 2     |
| `fixtures/imports/**` (richer samples), `scripts/interop-roundtrip.sh`, `crates/oxidevault-core/examples/ov.rs`, `fixtures/kdbx/**`, `scripts/make-fixtures.sh` | 3     |

### [DES-TEST] Testing Strategy

Parser unit tests per format against synthetic exports, including hostile inputs; service tests for import, settings, atomic create and CSV round trip; headless UI tests for the import flow, settings dialog, generator and editor fixes; round-trip steps that import each sample, save, and verify entries, TOTP and attachments with `keepassxc-cli`.

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### Phase 1: Core

> Owns `crates/oxidevault-core/src`, `crates/oxidevault-core/tests`, dependency lines in `Cargo.toml`

#### 1.1 Importers

<!-- files: crates/oxidevault-core/src/import.rs, crates/oxidevault-core/src/import/*.rs, crates/oxidevault-core/tests/import.rs, fixtures/imports/* -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-2] [NFR-3] [DES-API] -->

- [x] Bitwarden JSON, 1PUX, LastPass CSV, KeePassXC CSV, generic CSV with mapping; format detection; limits and hostile-input tests
- [x] `VaultService::import` (atomic) and `export_csv`

#### 1.2 Settings and KDF

<!-- files: crates/oxidevault-core/src/settings.rs, crates/oxidevault-core/src/service.rs, crates/oxidevault-core/tests/settings.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-5] [FR-6] [DES-API] -->

- [x] `settings` / `set_settings` with bounds; history limits applied; tests

#### 1.3 Atomic create and upgrade refusal

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/entries.rs, crates/oxidevault-core/tests/batch.rs, crates/oxidevault-core/tests/lifecycle.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-7] [FR-11] [DES-API] -->

- [x] `Command::CreateEntryFull`; a lossy KDBX 3 fixture built in the test and refused

### Phase 2: App

> Owns `crates/oxidevault-app`, `scripts/make-dev-app.sh` · Codes against the stubs

#### 2.1 Import, export and settings screens

<!-- files: crates/oxidevault-app/src/import_ui.rs, crates/oxidevault-app/src/settings_ui.rs, crates/oxidevault-app/src/dialogs.rs, crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/session.rs, crates/oxidevault-app/tests/import_ui.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-3] [FR-4] [FR-5] [FR-6] [DES-UI] -->

- [x] Import flow with preview and mapping, CSV export warning, settings dialog, Argon2 option on upgrade; headless tests

#### 2.2 Editor, generator, icon

<!-- files: crates/oxidevault-app/src/entry_editor.rs, crates/oxidevault-app/src/generator.rs, crates/oxidevault-app/assets/*, scripts/make-dev-app.sh, crates/oxidevault-app/tests/edit_ui.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-7] [FR-8] [FR-9] [FR-10] [DES-UI] -->

- [x] One-step new entry, passkey attributes hidden, duplicate prompt, passphrases and strength, app icon

### Phase 3: Samples and interop

> Runs after Phase 1

#### 3.1 Samples and round trip

<!-- files: fixtures/imports/*, scripts/interop-roundtrip.sh, crates/oxidevault-core/examples/ov.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [NFR-1] [DES-TEST] -->

- [x] Richer synthetic exports per format; driver subcommands `import`, `export-csv`, `set`; round-trip steps verified with `keepassxc-cli`

### Phase 4: Finish

#### 4.1 Run Phase 3

- [x] Run the samples and interop phase (task 3.1)

#### 4.2 TOTP secret validation

<!-- files: crates/oxidevault-core/src/totp.rs, crates/oxidevault-core/tests/totp.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-7] -->

- [x] Reject text that is not a plausible base32 secret (today "this is !!! not a secret" is accepted)

#### 4.3 True discard for an import

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-app/src/import_ui.rs, crates/oxidevault-app/src/session.rs -->
<!-- @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-4] -->

- [x] A vault snapshot taken before an import that "Discard import" restores exactly (today the imported items go to the recycle bin and the vault stays dirty)

#### 4.4 Screen review and real exports

Carried into Phase 6 (tasks 6.3 and 6.5).

### Phase 5: Security hardening (doable now)

> Taken from a security-review brief of 2026-12-05. Items here need no new tooling and no decisions beyond this list. Deeper items are in the [06-security-review](../06-security-review/06-security-review.md) draft.

#### 5.1 Tampered and damaged vault files

<!-- files: crates/oxidevault-core/tests/tamper.rs -->

- [x] Bit flips in the header, the header HMAC, an HMAC block and the payload; truncation at several offsets; a wrong-length file: each gives an error, never a panic, and never an unlocked vault
- [x] A file that declares an absurd key-derivation cost (billions of AES rounds, or Argon2 beyond 4 GiB or 256 GiB of total passes) is refused before any work starts, so a damaged or crafted header can't hang unlock
- [x] Error messages for these cases contain no field values and distinguish "wrong password or key file" from "file is damaged" only as far as the format allows

#### 5.2 Backup before save

<!-- files: crates/oxidevault-core/src/save.rs, crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/tests/roundtrip.rs, crates/oxidevault-app/src/prefs.rs, crates/oxidevault-app/src/settings_ui.rs -->

- [x] Optional backup of the previous file before it is replaced (one encrypted copy beside the vault, same permissions), on by default, with an app preference to turn it off; a failed backup stops the save
- [x] Tests: the backup equals the previous file byte for byte and opens with the old state

#### 5.3 Wider compatibility corpus

<!-- files: fixtures/kdbx/*, scripts/make-fixtures.sh, scripts/interop-roundtrip.sh, crates/oxidevault-core/tests/corpus.rs -->

- [x] Vaults with Argon2id, with AES-KDF on KDBX 4, with a large (8 MiB) binary attachment, and with emoji, right-to-left and multi-line values: written by OxideVault, verified by `keepassxc-cli`, and the other way round where the tool can produce them
- [ ] Fixtures made in the KeePassXC app for what its command-line tool can't create: ChaCha20 cipher, Twofish, Argon2id

#### 5.4 Visible warnings

<!-- files: crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/settings_ui.rs, crates/oxidevault-core/src/settings.rs -->

- [x] A one-time notice when a KDBX 4.0 vault will be saved as 4.1 (today this is silent)
- [x] A warning in Vault settings for weak key derivation (AES-KDF, or Argon2 below KeePassXC's defaults) and for KDBX 3.x

#### 5.5 Threat model and security notes

<!-- files: docs/security/threat-model.md, README.md -->

- [x] A short threat model: what OxideVault protects against (a stolen vault file, a crash during save, a hostile import file) and what it does not (malware or another user on an unlocked machine, memory inspection)
- [x] An honest note on secrets in memory: what is zeroised, and the limits (text fields, clipboard, third-party buffers)
- [x] README: a Security section stating that the project has not had a professional audit

#### 5.6 Checklist for cryptographic code paths

<!-- files: docs/security/crypto-checklist.md -->

- [x] A checklist reviewers apply to any change that touches keys, saving or parsing; linked from `AGENTS.md`

#### Findings left open

- KDBX 4: bytes appended after the final block are ignored on open and dropped by the next save (the vault library stops at the terminator). Content is unaffected.
- KDBX 3.1: a wrong password is reported as a damaged file, because the format has no keyed check to tell the two apart.
- KDBX 3.1: header bytes without meaning (minor version, end-of-header filler) are not authenticated by the format.
- KeePassXC 2.8 folds CRLF to LF in notes when it saves; `keepassxc-cli attachment-export --stdout` alters binary data, so the round-trip script exports to a file.
- The Argon2 warning fires below 64 MiB of memory or on a single pass; pass counts are not compared, because KeePassXC tunes them per machine.

### Phase 6: Remaining work (pick up here)

The last recorded gate for phases 1–5 passed 275/275 KeePassXC round-trip checks. Phase 5.3 still needs the app-made fixtures tracked in 6.4. The source comparison in [journal IS-D003](journal.md#is-d003---compatibility-review) identified tasks 6.8–6.11 against the original requirements. Task 6.12 adds the maintainer-requested Switch Vault flow.

**Pickup order.** Continue with 6.11 (CSV metadata and cross-application verification), then recheck the CSV screens. Tasks 6.4–6.5 need sample files and 6.7 needs maintainer decisions. Finish with the acceptance review in 6.6. Run `scripts/check.sh --interop` for changes that write vault data.

#### 6.1 Fixture notes

<!-- files: fixtures/README.md -->

- [x] List `kdbx/kdbx4-argon2id.kdbx`, `kdbx/kdbx4-aes.kdbx` and `kdbx/kdbx4-unicode.kdbx` with how each is made (`scripts/make-fixtures.sh --corpus`, sources `xml/corpus-aes.xml` and `xml/corpus-unicode.xml`), and note that the 8 MiB attachment vault is generated at test time and never committed

#### 6.2 README additions

<!-- files: README.md, SECURITY.md -->

Keep the README's current structure and tone. KeePass is named in the first paragraph only, not in the tagline. The maintainer supplied the unlock and vault screenshots for the README.

- [x] Three short "why" lines between the first paragraph and Quick start: keeps the vault intact (read-only if a save could lose data), stays compatible (checked both ways against KeePassXC), stays local (no account, sync or telemetry)
- [x] A "Not yet" line beside the Roadmap: no browser extension, no auto-type, no packaged download
- [x] Features and Roadmap added to the navigation links under the tagline
- [x] Quick start begins with the `git clone` and `cd` lines so the block is complete on its own
- [x] `SECURITY.md` at the repository root: how to report a vulnerability privately, and a link to `docs/security/threat-model.md`

#### 6.3 Screen review

<!-- files: crates/oxidevault-app/src/* (fixes only) -->

Run `scripts/make-dev-app.sh`, open the Studio sample (`@dminpw`; use `ov-fixture-password` for the version-specific fixtures), and check each screen in light and dark mode. Fix what is wrong; add a headless UI test for each fix where one can prove it.

- [x] Sprint 03 screens: new-vault form, change master key dialog, KDBX 3 upgrade banner (`fixtures/kdbx/kdbx31-minimal.kdbx`), history viewer
- [x] Sprint 04 screens: import preview and discard, CSV export warning, Vault settings (check the selected preset and its checkmark), passphrase generator
- [x] Phase 5 screens: KDBX 4.0 notice banner (`fixtures/kdbx/kdbx40-sample.kdbx`), weak key-derivation warning in Vault settings, the "Keep a backup when saving" switch
- [x] The "Vault" menu at the bottom of the sidebar opens and every item works; shortcuts still work after closing the editor or a dialog
- [x] The app icon shows in the Dock and the app switcher

#### 6.4 Fixtures from the KeePassXC app (task 5.3, second item)

<!-- files: fixtures/kdbx/*, fixtures/README.md, crates/oxidevault-core/tests/corpus.rs, scripts/interop-roundtrip.sh -->

Needs vaults made by hand in the KeePassXC app, because `keepassxc-cli` can only create AES-256 with AES-KDF. Synthetic content only, password `ov-fixture-password`.

- [ ] Once supplied: a ChaCha20 vault, a Twofish vault and an Argon2id vault are added to the corpus test (open, check cipher and KDF, edit, save, reopen, nothing lost) and to the round trip
- [ ] If a cipher can't be read or written, the vault opens read-only or is refused with a clear message; record the result under "Findings left open"

#### 6.5 Real exports

<!-- files: crates/oxidevault-core/src/import/*, fixtures/imports/* -->

- [ ] Exports from throwaway accounts (kept only in the git-ignored `real-exports/`, never committed or quoted) import correctly; each difference from the synthetic samples becomes a fix plus a new synthetic sample that reproduces it

#### 6.6 Acceptance check

<!-- files: this document -->

- [ ] Each acceptance criterion in section 1 is matched to the test that proves it and ticked; any criterion without a test gets one

#### 6.7 Findings to decide

These are recorded under "Findings left open" in Phase 5. Each needs a decision before code:

- [ ] KDBX 4 trailing bytes: keep ignoring them, or refuse the file
- [ ] KDBX 3.1 wrong password shown as "damaged": reword the message for 3.x files so it covers both cases

#### 6.8 Settings that can be saved and reopened

- [x] Align the form, benchmark and core write checks with the unlock cost ceiling. Test that an over-budget combination is rejected before measuring or dirtying the vault, using validation alone. Save and reopen an ordinary custom setting through both applications. [FR-5] [NFR-1]
- [x] Preserve the original KDF when changing only metadata. Test an accepted existing vault with a non-whole-MiB cost and one outside the form’s editable range. A rename must preserve its exact parameters through save and reopen. [FR-5]

#### 6.9 Preserve import structure and meaning

- [x] Represent declared groups independently of entries. Test empty and nested groups, a group-only import into a chosen destination, cancellation, discard and save/reopen. [FR-1] [FR-2] [FR-4]
- [x] Store extra Bitwarden and 1PUX URLs using KeePassXC’s numbered additional-URL attributes. Test primary and multiple additional URLs through save/reopen, including a source custom field that collides with a reserved name. Verify both values survive. [FR-1] [FR-2] [NFR-1]
- [x] Report unsupported organization collection placement in the Bitwarden preview when a folder cannot be represented. Preserve or explicitly report the archived state for 1PUX items. Test that neither case silently presents the item as an ordinary ungrouped or active login. [FR-4]

#### 6.10 Complete the import preview

- [x] Carry source item types into the preview and show counts per type alongside group counts. Use a generic entry label for CSV. Test a mixed Bitwarden export containing a skipped type so totals distinguish planned entries from warnings. [FR-4]
- [x] Build the summary once per plan and count by structured group path. Test many distinct groups and two distinct paths that render with the same separator. Check responsiveness with a large synthetic plan. [FR-4] [NFR-3]

#### 6.11 CSV metadata and cross-application verification

- [ ] Export the actual built-in icon number. On KeePassXC CSV import, retain supported icon and timestamp metadata or disclose omissions in the preview. Explain the unsupported fields and attachments in the export dialog so users know what a CSV transfer will keep. Retain the existing recycle-bin exclusion. [FR-3] [FR-4]
- [ ] Extend the interop checks beyond the existing title comparison. Read a CSV produced by KeePassXC from a synthetic vault with nested groups, a non-default icon and multiline notes. Check the actual supported fields, timestamps and TOTP after OxideVault saves it, and inspect the CSV OxideVault writes back. [FR-3] [NFR-1]

#### 6.12 Switch Vault from an open session

- [x] Wire the existing File → Open Vault action and Cmd-O in the unlocked shell and expose “Switch Vault…” in the Vault menu. Allow clean read-only sessions to switch. Cancelling the picker or selecting the same vault preserves the current selection and editor. [FR-12]
- [x] For a different target, offer Save and Switch, Discard and Switch, or Cancel when the vault or editor has changes. Reuse guarded save and lock handling. Validation or save failure keeps the source open. Prevent overlapping switches while a save is in flight. [FR-12]
- [x] After a confirmed switch, release the old session and show the selected vault’s unlock screen. Failed authentication stays on that screen. Cover both entry points with two synthetic vaults, including a draft, an unsaved import, cancellation, save failure and successful save/reopen. Verify old selections, undo state and credentials do not carry across. [FR-12]

#### 6.13 macOS Intel and Apple Silicon releases

- [x] Build the macOS app for Intel (x86-64) and Apple Silicon (arm64) on native GitHub Actions runners. Check that each executable has the intended architecture.
- [ ] Run the quality gate and verify launch, vault unlock, edit, save and reopen on each architecture. Check KeePassXC interoperability on both.
- [ ] Publish architecture-labelled macOS archives and SHA-256 checksums for both builds. Document the supported macOS versions and unsigned, unnotarized status in the README and release notes.

### Cross-Reference Index

| Task | Spec Requirement                                 | Design Section        |
| ---- | ------------------------------------------------ | --------------------- |
| 1.1  | [FR-1], [FR-2], [FR-3], [FR-4], [NFR-2], [NFR-3] | [DES-API]             |
| 1.2  | [FR-5], [FR-6]                                   | [DES-API]             |
| 1.3  | [FR-7], [FR-11]                                  | [DES-API]             |
| 2.1  | [FR-3], [FR-4], [FR-5], [FR-6]                   | [DES-UI]              |
| 2.2  | [FR-7], [FR-8], [FR-9], [FR-10]                  | [DES-UI]              |
| 3.1  | [NFR-1]                                          | [DES-TEST]            |
| 6.8  | [FR-5], [NFR-1]                                  | [DES-API], [DES-UI]   |
| 6.9  | [FR-1], [FR-2], [FR-4], [NFR-1]                  | [DES-API]             |
| 6.10 | [FR-4], [NFR-3]                                  | [DES-UI]              |
| 6.11 | [FR-3], [FR-4], [NFR-1]                          | [DES-API], [DES-TEST] |
| 6.12 | [FR-12]                                          | [DES-UI], [DES-TEST]  |
| 6.13 | [FR-10], [NFR-1]                                 | [DES-TEST]            |

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 04-import-and-settings.md. Do not add content below it. -->

| Date       | Task                | Action                                                                                                                                                                                        | Files Modified                                                                                                | Agent | Human |
| ---------- | ------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- | ----- | ----- |
| 2026-12-05 | 0                   | Spec and stubs                                                                                                                                                                                | `docs/specs/900-sprint/04-import-and-settings/*`, crates/oxidevault-core/src/{import,settings,service,lib}.rs | ✓     | -     |
| 2026-12-05 | 1.1–1.3             | Coded; gate passed                                                                                                                                                                            | `crates/oxidevault-core/**`, `fixtures/imports/*`                                                             | ✓     | -     |
| 2026-12-05 | 2.1–2.2             | Coded; gate passed; screen review pending                                                                                                                                                     | `crates/oxidevault-app/**`, scripts/make-dev-app.sh                                                           | ✓     | -     |
| 2026-12-05 | 5.1–5.6             | Coded; gate passed with KeePassXC round trip 275/275; app-made cipher fixtures pending                                                                                                        | `crates/oxidevault-core/**`, `crates/oxidevault-app/**`, `fixtures/**`, `scripts/*`, `docs/security/*`        | ✓     | -     |
| 2026-12-05 | 6.8–6.12            | Added Switch Vault, reviewed pinned reference and current base, spot-checked additional URLs and revised pickup order                                                                         | Sprint brief and journal                                                                                      | ✓     | -     |
| 2026-12-05 | 6.3, 6.8, 6.12      | Completed macOS screen review, fixed dialog focus, verified switch/save behavior and KDF limits, added demo vaults, app branding and build footer. Gate passed with 275/275 KeePassXC checks. | App and core crates, fixtures, bundle scripts, brand assets, README and journal                               | ✓     | -     |
| 2026-12-05 | 6.1, 6.2, 6.9, 6.10 | Preserve groups, item state and extra URLs. Cache and test the preview by type and group. Document fixtures, features, E2E coverage and roadmap.                                              | Import parsers, service, UI, tests, fixtures, interoperability script, README, security policy and blueprint  | ✓     | -     |
| 2026-12-05 | 6.13                | Added Intel and Apple Silicon macOS build, testing and release tasks.                                                                                                                         | Sprint brief                                                                                                  | ✓     | -     |
| 2026-12-05 | 6.13                | Prepared native Intel and Apple Silicon release automation; desktop testing remains pending on Intel.                                                                                         | Release workflows, README, changelog and journal                                                              | ✓     | -     |

<!-- SPRINT-SECTION-END: SESSIONS -->
