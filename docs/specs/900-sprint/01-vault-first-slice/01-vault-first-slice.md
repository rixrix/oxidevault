---
afx: true
type: SPRINT
status: Draft
owner: "@richard-sentino"
version: "1.0"
created_at: "2026-12-04T12:47:06.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["vault-first-slice", "sprint"]
approval:
  spec: Draft # awaiting approval
  design: Draft # gated on spec: Approved
  tasks: Draft # gated on design: Approved
---

# Vault First Slice — Sprint Brief

> **Format**: Single-document SDD (spec + design + tasks).
> **Approval**: All sections are Draft and await approval. Re-approval in order: Spec → Design → Tasks.

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [docs/specs/00-blueprint/blueprint.md](../../00-blueprint/blueprint.md)
- **Research**: [KDBX library review](../../../research/res-kdbx-library-review.md), [TOTP and passkeys plan](../../../research/res-totp-and-passkeys.md)
- **Behaviour reference**: [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (2026-12-02). Read for behaviour only; no code or assets copied.
  Paths below are relative to that repository.

| Topic                                                 | KeePassXC source                                                                                  |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| Inner XML read/write                                  | `src/format/KdbxXmlReader.cpp`, `src/format/KdbxXmlWriter.cpp`                                    |
| KDBX 4 container                                      | `src/format/Kdbx4Reader.cpp`, `src/format/Kdbx4Writer.cpp`                                        |
| Saving (QSaveFile, backups, non-atomic fallback)      | `src/core/Database.cpp` (`Database::saveAs`, `performSave`)                                       |
| Entry fields, tags, history                           | `src/core/Entry.cpp`, `src/core/EntryAttributes.cpp`                                              |
| Custom data and its internal keys                     | `src/core/CustomData.cpp`                                                                         |
| Group tree, search flags                              | `src/core/Group.cpp`                                                                              |
| TOTP attributes (`otp`, `TOTP Seed`, `TOTP Settings`) | `src/core/Totp.h`, `src/core/Totp.cpp`                                                            |
| Passkey attributes (`KPEX_PASSKEY_*`)                 | `src/core/EntryAttributes.cpp`, `src/browser/BrowserPasskeys.cpp`, `src/browser/PasskeyUtils.cpp` |

---

## 1. Spec

### Problem Statement

OxideVault needs a first slice a person can actually use on a real KeePassXC vault: unlock it, find a login, change it, save, and lock, without any risk of corrupting the vault or silently losing data the app doesn't understand yet.

### User Stories

#### Primary Users

A KeePassXC user on macOS trying OxideVault on a copy of their vault.

#### Stories

**As a** KeePassXC user **I want** to unlock my vault with its password and find a login quickly **so that** I can use OxideVault day to day.

**As a** KeePassXC user **I want** to edit a login and save **so that** the change shows up when I next open the vault in KeePassXC, with nothing else touched.

**As a** cautious user **I want** OxideVault to refuse to save anything it can't keep intact **so that** trying it can't damage my vault.

### Requirements

#### Functional Requirements

| ID    | Requirement                                                                                                                                     | Priority    |
| ----- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ----------- |
| FR-1  | Unlock a KDBX 4.x (4.0, 4.1) vault with a password. A wrong password shows a clear error and changes nothing.                                   | Must Have   |
| FR-2  | Browse all entries outside the recycle bin, showing title, username, URL and group path.                                                        | Must Have   |
| FR-3  | Search by title, username, URL, tags and group name (case-insensitive, all terms must match). Passwords and notes are not searched.             | Must Have   |
| FR-4  | Show one entry: standard fields, password hidden until revealed, custom field names, attachment names, TOTP/passkey badges.                     | Must Have   |
| FR-5  | Edit a login's title, username, password, URL and notes. The previous version goes to the entry's history and the modification time is updated. | Must Have   |
| FR-6  | Save atomically: temp file in the same folder, flushed, read back, then renamed over the original. Any failure leaves the original intact.      | Must Have   |
| FR-7  | Preservation guard: at unlock, check that saving would keep everything; otherwise open read-only with the reason and refuse to save.            | Must Have   |
| FR-8  | Refuse to save if the vault file changed on disk since it was unlocked or last saved.                                                           | Must Have   |
| FR-9  | Lock: drop decrypted data and the master password, return to the unlock screen; the vault can be reopened.                                      | Must Have   |
| FR-10 | Copy username or password; the clipboard is cleared after 30 seconds if it still holds the copied value.                                        | Should Have |
| FR-11 | Auto-lock after 5 minutes without input.                                                                                                        | Should Have |

#### Non-Functional Requirements

| ID    | Requirement    | Target                                                                                                                                                   |
| ----- | -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| NFR-1 | Security       | No secrets in logs, errors or `Debug` output; no unencrypted temp files; no home-made crypto; protected values zeroised on drop.                         |
| NFR-2 | Compatibility  | KeePassXC 2.8.0 opens vaults saved by OxideVault; untouched entries, custom fields, attachments, history, custom data and deleted objects are unchanged. |
| NFR-3 | Architecture   | `oxidevault-core` has no GPUI dependency; GPUI and gpui-component are pinned to exact versions.                                                          |
| NFR-4 | Responsiveness | Unlock and save run off the UI thread (they include slow key derivation).                                                                                |
| NFR-5 | Test data      | Synthetic fixtures only.                                                                                                                                 |

### Acceptance Criteria

- [x] Wrong password is reported as such and the file is unchanged. [FR-1] _(test + interop)_
- [x] A KeePassXC-created KDBX 4.1 vault unlocks; all 5 entries are listed with group paths. [FR-1] [FR-2]
- [x] Search finds entries by title, URL, tag and group; never by password. [FR-3]
- [x] Editing a login and saving: KeePassXC shows the new values, the old version in history, and the edited entry's custom fields unchanged. [FR-5] [NFR-2]
- [x] Every untouched entry, attachment (bytes), group, meta and deleted-object record is identical in KeePassXC's own export after a OxideVault save. [NFR-2]
- [x] A KDBX 3.1 vault opens read-only and refuses to save. [FR-7]
- [x] A vault with an element the library would drop is detected (unit tests on the comparator). [FR-7]
- [x] A save into a read-only folder, and a save that fails just before the rename, leave the original byte-identical with no temp files. [FR-6]
- [x] A vault changed on disk after unlock is not overwritten. [FR-8]
- [x] After lock, the vault reopens with the saved changes. [FR-9]
- [ ] The GPUI app unlocks, lists, searches, edits, saves, locks and reopens on macOS. [FR-1], [FR-2], [FR-3], [FR-4], [FR-5], [FR-6], [FR-7], [FR-8], [FR-9] _(smoke test pending, see Work Sessions)_
- [ ] Clipboard clears after 30 s; idle auto-lock after 5 min. [FR-10] [FR-11] _(manual check pending)_
- [ ] A KDBX 4.0 (Argon2) vault made in the KeePassXC GUI round-trips. [FR-1] _(needs KeePassXC GUI)_

### Non-Goals (Out of Scope)

- New entries/groups, delete, move, attachments editing, password generator, history UI.
- Key files, YubiKey, Touch ID, auto-type, browser integration.
- TOTP codes and passkeys (planned separately in S2/S3).
- Mobile, sync, Windows/Linux, KDBX 3.x writing.

### Open Questions

| #   | Question                                                | Status          | Blocking | Resolution                                                                                        |
| --- | ------------------------------------------------------- | --------------- | -------- | ------------------------------------------------------------------------------------------------- |
| 1   | Project licence                                         | Open            | No       | Decision pending (blueprint Q1).                                                                  |
| 2   | Should the guard also block "added" elements?           | Resolved        | No       | No — added defaults lose nothing; they're reported. Currently only `QualityCheck`.                |
| 3   | Keep all history versions vs trim to `HistoryMaxItems`? | Resolved for S1 | No       | Keep all; the library has no public trim. KeePassXC trims on its next save.                       |
| 4   | Is full Xcode required to build GPUI?                   | Resolved        | No       | No: `gpui-pre-platform` with `runtime_shaders` builds with Command Line Tools (journal VFS-D004). |

### Dependencies

- `keepass` 0.18.5 (MIT), `gpui-pre` 0.3.15 + `gpui-component` 0.12.0 (Apache-2.0).
- KeePassXC 2.8.0 / `keepassxc-cli` for fixtures and interop.
- macOS build tooling for GPUI (see Q4).

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-OVR] Overview

A UI-free vault crate wraps the `keepass` crate with three safety layers — a preservation guard at unlock, a verified in-memory save, and an atomic file replace — and a GPUI app drives it from background tasks.

### [DES-ARCH] Architecture

```text
oxidevault-app (bin "oxidevault", GPUI)
  ├─ UnlockView ──(background task)──▶ Vault::unlock
  ├─ VaultView: search box, entry list, detail/edit form, save, lock
  └─ clipboard auto-clear timer, idle auto-lock timer
            │
            ▼
oxidevault-core (lib, no UI deps)
  ├─ vault.rs  Vault { db, password, disk_hash, preservation, dirty }
  ├─ guard.rs  preservation check (XML structure + model round trip)
  ├─ save.rs   atomic replace (temp file → fsync → read back → rename → dir fsync)
  └─ error.rs  UnlockError / SaveError / VaultError (no secrets)
            │
            ▼
keepass 0.18.5 (parse, get_xml, save_kdbx4, crypto)
```

### [DES-PRES] Preservation guard

At unlock (vault untouched):

1. Decrypt the original inner XML with `Database::get_xml`.
2. Clone the parsed model, set a 1-round AES-KDF (probe only, in zeroised memory, never on disk), save to memory, then `get_xml` and `parse` that output.
3. **XML check:** canonicalise both documents into `path → value` maps keyed by stable identities (group/entry UUID, field key, custom-data key, history index). Protected values compare by presence only (they're stream-encrypted per save). Ignored: `Meta/Generator`, `Meta/HeaderHash`. Equivalences (unit-tested): empty element = absent; boolean case; tag delimiter `,`/`;`/tab; entries and subgroups ordered as two separate lists.
4. **Model check:** the reloaded model must equal the saved model (covers decrypted protected values and attachment bytes).
5. Missing / Changed / Reordered / ModelMismatch → read-only. Added → allowed and reported.

KDBX 3.x → read-only (library can't write it).

### [DES-SAVE] Save

1. Refuse if read-only (guard) or if the file's SHA-256 differs from the hash at unlock/last save.
2. Serialise to zeroised memory with the vault's own KDF settings.
3. Decrypt that output and require model equality with the in-memory vault.
4. Write to `.<name>.ov-save-XXXX.tmp` in the same folder (0600 by default, then the original's permissions), `sync_all` (F_FULLFSYNC on macOS), read back and compare bytes, rename over the original, fsync the folder.
5. Update the disk hash; clear the dirty flag. On failure, the in-memory edit stays so the user can retry.

The remaining race is between step 1's hash check and the rename; it's small but not closed (KeePassXC has the same window).

### [DES-UI] User Interface & UX

- **Unlock screen**: vault path (from the command line or the last used), masked password field, Unlock button, error line. Unlock runs in a background task with a "Unlocking…" state.
- **Vault screen**: top bar (vault name, read-only badge with reason, Save, Lock); left pane search box + entry list (title, username, group path); right pane detail/edit form (title, username, password with reveal toggle, URL, notes), Copy username / Copy password, custom field and attachment names, TOTP/passkey badges.
- Unsaved edits are shown with a dot on Save; Lock with unsaved changes asks for confirmation.
- Status line for transient messages ("Saved", "Copied — clears in 30 s", errors).

### [DES-DEC] Key Decisions

| Decision       | Options                                                | Choice                    | Rationale                                                                           |
| -------------- | ------------------------------------------------------ | ------------------------- | ----------------------------------------------------------------------------------- |
| KDBX library   | `keepass`, forks, write our own                        | `keepass` =0.18.5         | Established, MIT, KDBX 4 write; no own crypto. Data-loss risk handled by the guard. |
| Loss detection | Trust library, compare model only, compare XML + model | XML + model               | The model alone can't show what the reader ignored.                                 |
| Probe cost     | Full KDF, cheap probe KDF                              | 1-round AES-KDF for probe | Unlock costs 2 real KDF runs instead of 4; probe bytes never leave memory.          |
| GPUI source    | Zed git rev, crates.io `gpui` 0.2.2, `gpui-pre` 0.3.15 | `gpui-pre` =0.3.15        | Matches `gpui-component` 0.12.0; exact crates.io pin.                               |
| Widgets        | Hand-rolled text input, `gpui-component`               | `gpui-component` =0.12.0  | Text input, masking, buttons; Apache-2.0.                                           |
| History trim   | Trim ourselves, keep all                               | Keep all                  | Library has no public trim; manual history surgery risks attachment refs.           |

### [DES-DATA] Data Model

```rust
pub struct EntrySummary { id: EntryId, title, username, url: String, group_path: Vec<String>, tags: Vec<String> }
pub struct EntryDetail  { summary, password: SecretString, notes: String,
                          custom_fields: Vec<(String, bool /*protected*/)>, attachments: Vec<String>,
                          history_len: usize, has_totp: bool, has_passkey: bool }
pub struct LoginEdit    { title, username: String, password: SecretString, url, notes: String }
pub enum   Preservation { Writable { added: Vec<PreservationIssue> }, ReadOnly { issues: Vec<PreservationIssue> } }
```

### [DES-API] API Contracts

```rust
impl Vault {
    pub fn unlock(path: impl AsRef<Path>, password: SecretString) -> Result<Vault, UnlockError>;
    pub fn entries(&self) -> Vec<EntrySummary>;
    pub fn search(&self, query: &str) -> Vec<EntrySummary>;
    pub fn entry(&self, id: EntryId) -> Option<EntryDetail>;
    pub fn update_login(&mut self, id: EntryId, edit: &LoginEdit) -> Result<bool, VaultError>;
    pub fn save(&mut self) -> Result<(), SaveError>;
    pub fn lock(self);
    pub fn preservation(&self) -> &Preservation; pub fn is_writable(&self) -> bool; pub fn is_dirty(&self) -> bool;
}
```

### [DES-FILES] File Structure

| File                                                       | Purpose                                  |
| ---------------------------------------------------------- | ---------------------------------------- |
| `crates/oxidevault-core/src/{vault,guard,save,error}.rs`   | Vault core                               |
| `crates/oxidevault-core/tests/roundtrip.rs`                | Round-trip and failure-path tests        |
| `crates/oxidevault-core/examples/ov.rs`                    | Headless driver for interop runs         |
| `crates/oxidevault-app/src/*.rs`                           | GPUI app                                 |
| `fixtures/xml/interop-sample.xml`, `fixtures/kdbx/*.kdbx`  | Synthetic fixtures                       |
| `scripts/make-fixtures.sh`, `scripts/interop-roundtrip.sh` | Fixture generation, KeePassXC round trip |

### [DES-DEPS] Dependencies

`keepass` =0.18.5, `roxmltree`, `sha2`, `tempfile`, `thiserror`, `zeroize`; app: `gpui-pre` =0.3.15, `gpui-component` =0.12.0.

### [DES-SEC] Security Considerations

- Master password kept as `Zeroizing<String>` while unlocked (needed to re-encrypt on save), dropped on lock.
- Protected entry values are `secrecy::SecretBox` inside the library; our copies use `Zeroizing`.
- Decrypted XML buffers for the guard are `Zeroizing<Vec<u8>>`. Unprotected fields (titles, usernames, URLs, notes) exist in ordinary memory while unlocked, as in KeePassXC.
- `Debug` for `Vault`, `EntryDetail`, `LoginEdit` redacts secrets. Error messages never include values. Preservation issues show structural paths (UUIDs, field names) only.
- Temp files contain only encrypted KDBX bytes.
- Clipboard: copied secrets are cleared after 30 s if unchanged. Marking clipboard items as concealed (`org.nspasteboard.ConcealedType`) isn't available through GPUI's clipboard API yet — follow-up.

### [DES-ERR] Error Handling

| Scenario                 | Handling                                                                          |
| ------------------------ | --------------------------------------------------------------------------------- |
| Wrong password           | `UnlockError::WrongPassword`; unlock screen shows it, password field cleared.     |
| Not a KDBX / damaged     | `UnsupportedFormat` / `Corrupt`; shown on unlock screen.                          |
| Vault can't be preserved | Opens read-only; banner lists the first reason; Save disabled.                    |
| Changed on disk          | `SaveError::ChangedOnDisk`; edits kept; user must reopen.                         |
| Write failure            | `SaveError::Io` / `VerificationFailed`; original untouched; edits kept for retry. |

### [DES-TEST] Testing Strategy

- Unit: guard comparator (identical, ignored metadata, dropped element, changed value, lost protection, reorder, tag/ordering equivalences, added defaults); injected failure before rename.
- Integration (`tests/roundtrip.rs`): wrong password, browse/search, edit→save→lock→reopen with model-level equality of everything untouched, no-op edit, KDBX 3.1 read-only, changed-on-disk, read-only folder.
- Interop (`scripts/interop-roundtrip.sh`): KeePassXC creates → OxideVault edits → KeePassXC verifies (attributes, attachments bytes, history count, TOTP, full XML export of untouched parts) → failed save → KeePassXC edits → OxideVault reopens.
- Manual: GPUI smoke test on macOS.

### [DES-ROLLOUT] Migration / Rollout Plan

- Local builds only. Recommend users try OxideVault on a copy of their vault until S1 is approved.

### [DES-QUESTIONS] Open Technical Questions

| #   | Question                                                                                         | Status |
| --- | ------------------------------------------------------------------------------------------------ | ------ |
| 1   | Close the hash-check-to-rename race (e.g. `renamex_np` with `RENAME_EXCL`-style swap + compare)? | Open   |
| 2   | Concealed clipboard type on macOS via GPUI                                                       | Open   |

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### Task Numbering Convention

- **1.x** — Vault core
- **2.x** — Interop verification
- **3.x** — GPUI app
- **4.x** — Planning for S2/S3

### Phase 1: Vault core

> Ref: [DES-ARCH], [DES-PRES], [DES-SAVE]

#### 1.1 Workspace and fixtures

<!-- files: Cargo.toml, fixtures/xml/interop-sample.xml, scripts/make-fixtures.sh, fixtures/kdbx/*.kdbx -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [NFR-3] [NFR-5] -->

- [x] Workspace with `oxidevault-core` (default member) and `oxidevault-app`
- [x] Synthetic XML fixture; KeePassXC-generated KDBX 4.1 and KDBX 3.1 fixtures

#### 1.2 Unlock, browse, search, edit

<!-- files: crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/src/error.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [FR-9] -->

- [x] `Vault::unlock` with distinct wrong-password error
- [x] `entries`, `search`, `entry`, `update_login` with history tracking
- [x] Redacting `Debug`; zeroised secrets

#### 1.3 Preservation guard

<!-- files: crates/oxidevault-core/src/guard.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-7] [DES-PRES] -->

- [x] XML + model round-trip check; read-only on loss
- [x] Unit tests for every comparison rule

#### 1.4 Atomic save

<!-- files: crates/oxidevault-core/src/save.rs, crates/oxidevault-core/src/vault.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-6] [FR-8] [DES-SAVE] -->

- [x] Changed-on-disk refusal, in-memory verification, atomic replace
- [x] Failure tests (read-only folder, injected fault before rename)

### Phase 2: Interop verification

> Ref: [DES-TEST], [NFR-2]

#### 2.1 KeePassXC round trip

<!-- files: scripts/interop-roundtrip.sh, crates/oxidevault-core/examples/ov.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [NFR-2] [DES-TEST] -->

- [x] Automated two-way round trip with `keepassxc-cli` (31 checks)
- [ ] KDBX 4.0 (Argon2) vault from KeePassXC GUI — pending

### Phase 3: GPUI app

> Ref: [DES-UI]

#### 3.1 App shell and unlock

<!-- files: crates/oxidevault-app/src/main.rs, crates/oxidevault-app/src/app.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-1] [FR-9] [NFR-4] [DES-UI] -->

- [x] Unlock screen with background unlock (built; not yet seen running)
- [x] Lock returns to unlock screen (built; not yet seen running)

#### 3.2 Browse, search, edit, save

<!-- files: crates/oxidevault-app/src/app.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-2] [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [FR-8] [DES-UI] -->

- [x] Search + list + detail/edit form, Save with read-only and error handling (built; not yet seen running)

#### 3.3 Clipboard and auto-lock

<!-- files: crates/oxidevault-app/src/app.rs -->
<!-- @see docs/specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md [FR-10] [FR-11] -->

- [x] Copy with 30 s clear; 5 min idle lock (built; idle lock is postponed when there are unsaved changes)

#### 3.4 macOS smoke test

- [x] Build and launch on macOS without Xcode (process ran, no errors)
- [ ] Walk the slice by hand — screen review pending

### Phase 4: Planning

#### 4.1 TOTP and passkeys plan

<!-- files: docs/research/res-totp-and-passkeys.md -->

- [x] Storage map, browser flow, next proof definition

### Cross-Reference Index

| Task | Spec Requirement                                                                                  | Design Section       |
| ---- | ------------------------------------------------------------------------------------------------- | -------------------- |
| 1.1  | [NFR-3], [NFR-5]                                                                                  | [DES-FILES]          |
| 1.2  | [FR-1], [FR-2], [FR-3], [FR-4], [FR-5], [FR-9]                                                    | [DES-API], [DES-SEC] |
| 1.3  | [FR-7]                                                                                            | [DES-PRES]           |
| 1.4  | [FR-6], [FR-8]                                                                                    | [DES-SAVE]           |
| 2.1  | [NFR-2]                                                                                           | [DES-TEST]           |
| 3.x  | [FR-1], [FR-2], [FR-3], [FR-4], [FR-5], [FR-6], [FR-7], [FR-8], [FR-9], [FR-10], [FR-11], [NFR-4] | [DES-UI]             |
| 4.1  | —                                                                                                 | —                    |

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 01-vault-first-slice.md. Do not add content below it. -->

| Date       | Task    | Action                          | Files Modified                                     | Agent | Human |
| ---------- | ------- | ------------------------------- | -------------------------------------------------- | ----- | ----- |
| 2026-12-04 | 1.1     | Coded                           | Cargo.toml, `fixtures/*`, scripts/make-fixtures.sh | ✓     | -     |
| 2026-12-04 | 1.2–1.4 | Coded + Verified (16 tests)     | `crates/oxidevault-core/**`                        | ✓     | -     |
| 2026-12-04 | 2.1     | Verified (31/31 interop checks) | scripts/interop-roundtrip.sh, examples/ov.rs       | ✓     | -     |
| 2026-12-04 | 3.1–3.3 | Coded, built, clippy clean      | `crates/oxidevault-app/**`                         | ✓     | -     |
| 2026-12-04 | 3.4     | Launched (no visual check)      | —                                                  | ✓     | -     |
| 2026-12-04 | 4.1     | Coded                           | docs/research/res-totp-and-passkeys.md             | ✓     | -     |

<!-- SPRINT-SECTION-END: SESSIONS -->
