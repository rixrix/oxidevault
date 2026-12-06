---
afx: true
type: SPRINT
status: Approved
owner: "@richard-sentino"
version: "1.0"
created_at: "2026-12-04T23:13:34.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["daily-driver", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Daily Driver — Sprint Brief (Sprint 02)

> **Format**: Single-document SDD (spec + design + tasks).
> **Approval**: Spec, Design and Tasks approved on 2026-12-04.
> **Phases**: Section 3 is split into phases with exclusive file ownership.

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [docs/specs/00-blueprint/blueprint.md](../../00-blueprint/blueprint.md) (grand plan, S2–S6)
- **Previous sprint**: [vault-first-slice](../01-vault-first-slice/01-vault-first-slice.md)
- **Research**: [KDBX library review](../../../research/res-kdbx-library-review.md), [TOTP and passkeys](../../../research/res-totp-and-passkeys.md)
- **Behaviour reference**: [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`. Behaviour only; no code or assets copied.

| Topic                                          | KeePassXC source                                                                                |
| ---------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| Recycle bin (create, recycle, empty)           | `src/core/Database.cpp` (`createRecycleBin`, `recycleEntry`, `recycleGroup`, `emptyRecycleBin`) |
| Deleted-object records                         | `src/core/Database.cpp` (`addDeletedObject`), `src/core/Entry.cpp`, `src/core/Group.cpp`        |
| Edit → history, history limits                 | `src/core/Entry.cpp` (`beginUpdate`, `endUpdate`, `truncateHistory`)                            |
| Key files (hashed, XML v1/v2, 32-byte, 64-hex) | `src/keys/FileKey.cpp`, `src/keys/FileKey.h`                                                    |
| TOTP storage and generation                    | `src/core/Totp.cpp`, `src/core/Totp.h`                                                          |
| Entry attributes, tags, expiry                 | `src/core/Entry.cpp`, `src/core/EntryAttributes.cpp`, `src/core/TimeInfo.cpp`                   |
| Attachments                                    | `src/core/EntryAttachments.cpp`                                                                 |
| Browser protocol (boundary only this sprint)   | `src/browser/BrowserAction.cpp`, `src/browser/BrowserService.cpp`                               |

---

## 1. Spec

### Problem Statement

Sprint 1 proved OxideVault can open, edit and safely save a KeePassXC vault, but it only edits five fields of existing logins in a bare window. To replace KeePassXC for everyday password use it needs full entry and group management, key files, TOTP, and a UI that is simpler and more polished than KeePassXC's — while every vault stays 1:1 compatible.

The UI is deliberately **not** a copy of KeePassXC. We match KeePassXC's _data behaviour_ exactly and design the screens freely.

### User Stories

#### Primary Users

A KeePassXC user on macOS who wants to use OxideVault daily on their real vault.

#### Stories

**As a** daily user **I want** to create, edit, organise and delete entries and groups **so that** I never need to switch back to KeePassXC for routine work.

**As a** daily user **I want** a clean three-pane window with fast search and keyboard shortcuts **so that** finding and copying a credential takes seconds.

**As a** user with a key file or TOTP codes **I want** those to work as they do in KeePassXC **so that** my existing vault just works.

**As a** cautious user **I want** every change to round-trip through KeePassXC unchanged **so that** I can use both apps on the same vault.

### Requirements

#### Functional Requirements

| ID    | Requirement                                                                                                                                                                                                                  | Priority    |
| ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------- |
| FR-1  | Open a vault with a file picker; remember the last vault and reopen to its unlock screen.                                                                                                                                    | Must Have   |
| FR-2  | Unlock with password, key file, or both. Key-file formats: XML v1/v2, 32-byte binary, 64-char hex, any other file hashed.                                                                                                    | Must Have   |
| FR-3  | Group tree: browse, create, rename, move and delete groups.                                                                                                                                                                  | Must Have   |
| FR-4  | Entries: create, duplicate, move between groups, and delete.                                                                                                                                                                 | Must Have   |
| FR-5  | Recycle bin exactly as KeePassXC: delete moves to the bin (created on first use when enabled); deleting from the bin or with the bin disabled is permanent and records a deleted object; restore; empty bin.                 | Must Have   |
| FR-6  | Entry editor for all data: standard fields, custom fields (add/rename/remove, protected toggle), tags, expiry date. One editor, no tabs of advanced options.                                                                 | Must Have   |
| FR-7  | Attachments: list, add from file, save to file, remove.                                                                                                                                                                      | Must Have   |
| FR-8  | History: list earlier versions of an entry, view one, restore one. Every edit adds a history version.                                                                                                                        | Should Have |
| FR-9  | TOTP: show live code with countdown and copy it, for `otp` URL, legacy `TOTP Seed`/`TOTP Settings`, KeePass 2 `TimeOtp-*`, and Steam. Add or replace TOTP by pasting an `otpauth://` URL or a secret (written as `otp` URL). | Must Have   |
| FR-10 | Search across the vault or within the selected group; filter by tag; include notes and custom field names (never protected values).                                                                                          | Must Have   |
| FR-11 | Polished UI: three-pane layout, light/dark following the system, keyboard shortcuts, native menu bar, context menus, toasts, empty states.                                                                                   | Must Have   |
| FR-12 | Unsaved-changes handling: visible state, save shortcut, confirm on lock/close; optional auto-save after each change (off by default).                                                                                        | Must Have   |
| FR-13 | Extension boundary: all vault operations go through one command/event service that the UI, a future CLI and the browser bridge can share.                                                                                    | Must Have   |
| FR-14 | Password generator (length, character classes) in the editor.                                                                                                                                                                | Could Have  |

#### Non-Functional Requirements

| ID    | Requirement                                                                                           | Target                                                                                                                                                                 |
| ----- | ----------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| NFR-1 | Compatibility contract (below) holds for every feature.                                               | Interop script passes for each FR that writes data.                                                                                                                    |
| NFR-2 | Data safety from Sprint 1 is kept: preservation guard, verified atomic save, changed-on-disk refusal. | No write path bypasses `Vault::save`.                                                                                                                                  |
| NFR-3 | Security                                                                                              | No secrets in logs/errors/`Debug`; no plaintext temp files (attachment export writes only where the user chose); no home-made crypto; clipboard auto-clear; idle lock. |
| NFR-4 | Architecture                                                                                          | `oxidevault-core` has no GPUI dependency; UI never touches the `keepass` crate directly; pinned GPUI versions.                                                         |
| NFR-5 | Responsiveness                                                                                        | Unlock/save off the UI thread; list stays smooth with 5,000 entries.                                                                                                   |
| NFR-6 | Testability                                                                                           | Each phase lands with tests; end-to-end flows automated.                                                                                                               |

### Compatibility Contract

Must behave exactly like KeePassXC 2.8 (verified by round trip):

- File format: KDBX 4.0/4.1 read and write; KDBX 3.x read-only.
- Standard field names (`Title`, `UserName`, `Password`, `URL`, `Notes`), custom attributes and their protection flags.
- Tags, expiry (`Expires` + `ExpiryTime`), timestamps updated on edit/move.
- History: previous version appended on each edit.
- Recycle bin and deleted-object records (FR-5).
- Attachments: names and bytes.
- TOTP storage formats (FR-9); codes equal `keepassxc-cli show -t`.
- Key-file formats (FR-2): a vault locked with a key file in either app opens in the other.
- Everything OxideVault has no UI for (auto-type, custom icons, passkey attributes, custom data, browser settings) is preserved untouched.

Free for us to design: every screen, layout, wording, shortcut and workflow.

### Acceptance Criteria

- [x] Vault chosen with the file picker; relaunch offers the same vault. [FR-1] _(remembering is tested; the native picker itself can't be driven headlessly)_
- [x] Vaults keyed by password only, key file only, and both unlock; KeePassXC opens vaults OxideVault saved with each. [FR-2]
- [x] Create/rename/move/delete group; KeePassXC shows the same tree. [FR-3]
- [x] Create/duplicate/move/delete entry; KeePassXC shows the same entries. [FR-4]
- [x] Deleted entry appears in KeePassXC's recycle bin; permanent delete appears in its deleted objects; restore works both ways. [FR-5]
- [x] Custom field added, renamed, protected and removed; tags and expiry set; KeePassXC shows identical values. [FR-6]
- [x] Attachment added in OxideVault exports byte-identical from KeePassXC, and the reverse. [FR-7]
- [x] History list shows prior versions; restoring one makes it current and keeps the replaced version. [FR-8]
- [x] TOTP codes match `keepassxc-cli show -t` for all four formats; RFC 6238 vectors pass. [FR-9]
- [x] Search finds by notes and custom field name, scopes to a group, filters by tag; protected values never match. [FR-10]
- [ ] Every primary action reachable by keyboard; light and dark both legible. [FR-11] _(shortcuts wired and tested headlessly; nobody has looked at the window yet)_
- [x] Lock/close with unsaved changes prompts; auto-save option saves after each change. [FR-12]
- [x] The UI crate has no `keepass` dependency; a headless test drives the same commands the UI uses. [FR-13] [NFR-4]
- [x] Untouched entries/fields stay identical in KeePassXC's export after every write operation. [NFR-1] [NFR-2]
- [x] Automated end-to-end flow passes: unlock → create → edit → attach → TOTP → delete → restore → save → lock → reopen → verify in KeePassXC. [NFR-6]

### Non-Goals (Out of Scope)

- Browser bridge and working passkeys (S3) — only the boundary (FR-13) and preserved storage.
- Touch ID, auto-type, health reports (S4); import/export, CLI, merge, database settings (S5); SSH agent, sharing, signed package (S6).
- Third-party loadable plugins.
- YubiKey challenge-response, custom icon editing, entry templates, placeholders/references resolution.
- Windows and Linux.

### Open Questions

| #   | Question                                                                         | Status   | Blocking | Resolution                                                                                                                                                                              |
| --- | -------------------------------------------------------------------------------- | -------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | History limits: the `keepass` crate has no public trim.                          | Resolved | No       | History is rebuilt after each edit (`Vault::finish_tracked_edit`): oldest first, trimmed to `HistoryMaxItems`. `HistoryMaxSize` is not applied (KeePassXC applies it on its next save). |
| 2   | Does GPUI's headless test mode (`test-support`) build and run on this toolchain? | Resolved | No       | Yes: `crates/oxidevault-app/tests/e2e_ui.rs` drives the real window with simulated input.                                                                                               |
| 3   | Auto-save default                                                                | Resolved | No       | Off by default (explicit save), option to turn on.                                                                                                                                      |
| 4   | Project licence                                                                  | Open     | No       | Decision pending (blueprint).                                                                                                                                                           |

### Dependencies

- Sprint 1 vault core and fixtures; `keepass` =0.18.5 (features `save_kdbx4`, `totp` to be evaluated in Phase 3).
- `gpui-pre` =0.3.15, `gpui-pre-platform` =0.3.15, `gpui-component` =0.12.0 (Sidebar, List/Table, Dialog, ContextMenu, Notification, Tag, Switch, TitleBar, Theme).
- KeePassXC 2.8.0 / `keepassxc-cli` for interop.

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-OVR] Overview

Widen the vault core from "edit a login" to full vault operations behind a single command/event service, split the app into one module per screen area, and build a simple three-pane UI on `gpui-component`. Every write still funnels through the Sprint 1 guard and atomic save.

### [DES-ARCH] Architecture

```text
┌──────────────────────────── oxidevault-app (GPUI) ────────────────────────────┐
│  unlock ─ shell ─┬─ sidebar ─ entry_list ─ entry_detail ─ entry_editor ─ dialogs │
│                  └─ actions/menus ─ clipboard ─ idle ─ prefs ─ theme             │
└───────────────────────────────────┬──────────────────────────────────────────────┘
                                    │  Command ▼        ▲ Outcome / Event
        future: CLI ───────────────►│                   │◄─────────── future: browser bridge (S3)
                                    ▼                   │
┌──────────────────────── oxidevault-core (no UI deps) ─────────────────────────┐
│  service.rs   VaultService::execute(Command) -> Result<Outcome, VaultError>      │
│  ├─ entries.rs      create / update / duplicate / move / delete / restore        │
│  ├─ groups.rs       tree / create / rename / move / delete / recycle bin         │
│  ├─ credentials.rs  password + key file                                          │
│  ├─ attachments.rs  list / add / read / remove                                   │
│  ├─ history.rs      list / view / restore                                        │
│  ├─ totp.rs         parse 4 formats / code at time / write otp URL               │
│  ├─ search.rs       scoped search, tag filter                                    │
│  └─ vault.rs · guard.rs · save.rs   (Sprint 1: unlock, preservation, atomic save)│
└───────────────────────────────────┬──────────────────────────────────────────────┘
                                    ▼
                         keepass =0.18.5 (KDBX, crypto)
```

`VaultService` owns the `Vault`. `Command` and `Outcome` are plain data enums (no closures, no UI types), so a CLI or the browser bridge can reuse them unchanged. This is the "room for plugins": an internal seam, not a loadable-plugin system.

### [DES-UI] User Interface & UX

Main window:

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●   Personal Vault                         [ 🔍 Search…  ⌘F ]   ● Save   Lock │
├───────────────┬──────────────────────────────┬────────────────────────────────────┤
│ ALL ENTRIES 42│ Title              Username  │ Example Login              [Edit]  │
│               │ ──────────────────────────── │ Email / Work                       │
│ GROUPS        │ ▸ Example Login    alice@…   │                                    │
│ ▾ Root        │   Mail Account     carol@…   │ Username  alice@example.com   ⧉    │
│   ▸ Email   12│   Bank             dave      │ Password  ••••••••••••     👁  ⧉    │
│   ▸ Work     9│   GitHub           erin   ⏱  │ URL       login.example.com   ↗    │
│   ▸ Finance  4│                              │ TOTP      492 133   ◔ 18s     ⧉    │
│               │                              │                                    │
│ TAGS          │                              │ Notes                              │
│  # login      │                              │  Recovery email is the work one.   │
│  # shared     │                              │                                    │
│               │                              │ Custom fields                      │
│ ♻ Recycle bin │                              │  Account Number  ACCT-0001    ⧉    │
│               │                              │  Recovery Code   ••••••   👁  ⧉    │
│               │                              │ Attachments   readme.txt  ⤓        │
│ + New group   │ + New entry             ⌘N   │ Tags  login · shared               │
│               │                              │ Modified 2 Dec · 3 earlier versions│
├───────────────┴──────────────────────────────┴────────────────────────────────────┤
│ Saved · Password copied, clears in 30s                                            │
└───────────────────────────────────────────────────────────────────────────────────┘
```

Unlock screen:

```text
┌───────────────────────────────────────────────┐
│                 OxideVault                  │
│                                               │
│  Vault     ~/Vaults/personal.kdbx   [Choose…] │
│  Password  [ •••••••••••••            👁 ]    │
│  Key file  none                     [Choose…] │
│                                               │
│                 [   Unlock   ]                │
│  Wrong password or key file.                  │
└───────────────────────────────────────────────┘
```

Entry editor (replaces the detail pane; one scrolling form, no tabs):

```text
┌ Edit entry ──────────────────────────── [Cancel] [Done] ┐
│ Title     [ Example Login                             ] │
│ Username  [ alice@example.com                         ] │
│ Password  [ ••••••••••••            👁 ] [Generate]     │
│ URL       [ https://login.example.com                 ] │
│ Notes     [                                           ] │
│ TOTP      configured                [Replace] [Remove]  │
│ Custom fields                                           │
│   [ Account Number ] [ ACCT-0001      ] [🔒 off] [✕]    │
│   + Add field                                           │
│ Tags      [ login ✕ ] [ shared ✕ ] [ + ]                │
│ Expires   [ off ]                                       │
│ Attachments  readme.txt [✕]   + Add file                │
│ Group     Email / Work  ▾                               │
└─────────────────────────────────────────────────────────┘
```

Principles: one way to do each thing; details visible without opening a dialog; destructive actions go to the recycle bin and show an Undo toast; dialogs only for confirm-permanent-delete, unsaved changes, and file pickers.

Shortcuts: ⌘O open, ⌘F search, ⌘N new entry, ⌘E edit, ⌘S save, ⌘L lock, ⌘B copy username, ⌘⇧C copy password, ⌘T copy TOTP, ⌫ delete, ↑/↓ list navigation, Esc cancel.

### [DES-DEC] Key Decisions

| Decision               | Options                                                      | Choice                        | Rationale                                                                                                                                               |
| ---------------------- | ------------------------------------------------------------ | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| UI parity              | Clone KeePassXC screens; own design                          | Own design                    | Functionality and simplicity; compatibility lives in data.                                                                                              |
| Extension seam         | Direct method calls; command/event service; loadable plugins | Command/event service         | Shared by UI, CLI and browser bridge; plugins deferred (security).                                                                                      |
| Save model             | Auto-save always; explicit; option                           | Explicit + optional auto-save | Predictable; each save re-runs the KDF, so auto-save is opt-in.                                                                                         |
| Delete                 | Immediate; recycle bin as KeePassXC                          | As KeePassXC                  | Contract item.                                                                                                                                          |
| TOTP engine            | `keepass` `totp` feature; own parser + RustCrypto HMAC       | Decide in Phase 3             | Crate parses `otpauth` only; legacy/Steam need our parser. No hand-written HMAC either way.                                                             |
| History order and trim | Use the crate's order (newest first); rebuild oldest first   | Rebuild after each edit       | The crate files the replaced version first; KDBX and KeePassXC expect oldest first and trim from the front. Rebuilding also allows the item-count trim. |
| E2E                    | GPUI headless tests; service-level flows + interop script    | Both if spike passes          | See [DES-TEST].                                                                                                                                         |
| List widget            | `List` vs `DataTable`                                        | `List` with virtual scrolling | Two-line rows, 5,000-entry target.                                                                                                                      |

### [DES-DATA] Data Model

```rust
pub struct Credentials { pub password: Option<SecretString>, pub key_file: Option<PathBuf> }

pub struct GroupNode { pub id: GroupId, pub name: String, pub entry_count: usize,
                       pub is_recycle_bin: bool, pub children: Vec<GroupNode> }

pub struct EntryDetail {            // extends Sprint 1
    pub summary: EntrySummary, pub password: SecretString, pub notes: String,
    pub custom_fields: Vec<CustomField>, pub tags: Vec<String>, pub expires: Option<Timestamp>,
    pub attachments: Vec<AttachmentInfo>, pub history_len: usize,
    pub totp: Option<TotpInfo>, pub has_passkey: bool, pub modified: Option<Timestamp>,
}
pub struct CustomField    { pub name: String, pub value: SecretString, pub protected: bool }
pub struct AttachmentInfo { pub name: String, pub size: usize }
pub struct TotpInfo       { pub digits: u8, pub period: u32, pub format: TotpFormat }
pub struct TotpCode       { pub code: String, pub seconds_left: u32 }

pub struct EntryEdit {              // full replacement of editable data
    pub title: String, pub username: String, pub password: SecretString, pub url: String, pub notes: String,
    pub custom_fields: Vec<CustomField>, pub tags: Vec<String>, pub expires: Option<Timestamp>,
}
pub enum SearchScope { All, Group(GroupId), Tag(String), RecycleBin }
```

### [DES-API] API Contracts

```rust
pub enum Command {
    // read
    Tree, List { scope: SearchScope, query: String }, Entry(EntryId), Tags,
    History(EntryId), HistoryVersion { id: EntryId, index: usize },
    Totp { id: EntryId, at_unix: u64 }, ReadAttachment { id: EntryId, name: String },
    // write (set dirty; nothing reaches disk until Save)
    CreateEntry { group: GroupId, edit: EntryEdit }, UpdateEntry { id: EntryId, edit: EntryEdit },
    DuplicateEntry(EntryId), MoveEntry { id: EntryId, to: GroupId },
    DeleteEntry(EntryId), RestoreEntry(EntryId), RestoreHistory { id: EntryId, index: usize },
    SetTotp { id: EntryId, otpauth_or_secret: SecretString }, RemoveTotp(EntryId),
    AddAttachment { id: EntryId, name: String, data: Vec<u8> }, RemoveAttachment { id: EntryId, name: String },
    CreateGroup { parent: GroupId, name: String }, RenameGroup { id: GroupId, name: String },
    MoveGroup { id: GroupId, to: GroupId }, DeleteGroup(GroupId), EmptyRecycleBin,
    Save,
}
pub enum Outcome { Tree(GroupNode), Entries(Vec<EntrySummary>), Entry(Box<EntryDetail>), Tags(Vec<String>),
                   History(Vec<HistoryItem>), Totp(TotpCode), Bytes(Vec<u8>),
                   Created(EntryId), GroupCreated(GroupId), Changed, Saved }

impl VaultService {
    pub fn unlock(path: &Path, credentials: Credentials) -> Result<Self, UnlockError>;
    pub fn execute(&mut self, command: Command) -> Result<Outcome, VaultError>;
    pub fn is_dirty(&self) -> bool; pub fn is_writable(&self) -> bool; pub fn lock(self);
}
```

Sprint 1's `Vault` methods stay as the implementation underneath; `update_login` becomes a thin wrapper over `UpdateEntry`.

### [DES-FILES] File Structure

| File                                                                                        | Purpose                                                                                      | Owner phase |
| ------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ----------- |
| `crates/oxidevault-core/src/service.rs`, `model.rs`                                         | Command/Outcome, data types, dispatch                                                        | 0           |
| `crates/oxidevault-core/src/entries.rs`, `groups.rs`, `search.rs`                           | Entry/group operations, recycle bin, search                                                  | 1           |
| `crates/oxidevault-core/src/credentials.rs`, `attachments.rs`, `history.rs`                 | Key files, attachments, history                                                              | 2           |
| `crates/oxidevault-core/src/totp.rs`                                                        | TOTP                                                                                         | 3           |
| `crates/oxidevault-app/src/{lib,main,app,session,unlock,prefs,actions,idle,theme,shell}.rs` | App root, shared session (commands, clipboard), unlock, prefs, menus/shortcuts, shell layout | 0           |
| `crates/oxidevault-app/src/{sidebar,entry_list,entry_detail}.rs`                            | Three-pane browsing UI (Phase 0 left working placeholders)                                   | 4           |
| `crates/oxidevault-app/src/{entry_editor,dialogs,generator}.rs`                             | Editing UI                                                                                   | 5           |
| `fixtures/**`, `scripts/interop-*.sh`, `docs/**`                                            | Fixtures, interop, docs                                                                      | 6           |
| `crates/*/tests/e2e*.rs`                                                                    | End-to-end                                                                                   | 7           |

### [DES-DEPS] Dependencies

Existing pins only, plus (Phase 3, if own TOTP parser) `hmac`, `sha1`, `sha2`, `base32`, `url` from RustCrypto/established crates. No new UI crates.

### [DES-SEC] Security Considerations

- Key file bytes are read into zeroised memory; only the path is remembered, never its content.
- `prefs` stores the last vault path and UI options only — never passwords, key material or entry data.
- Attachment export writes plaintext only to the user-chosen destination; attachment import reads straight into the vault.
- TOTP secrets and codes follow the password clipboard rules; codes aren't logged.
- Search never indexes protected values.
- `Command`/`Outcome` `Debug` output redacts secrets (required for future bridge logging).
- The service boundary performs no authorisation yet; S3 adds per-client approval before any external caller is connected.

### [DES-ERR] Error Handling

| Scenario                                   | Handling                                                                            |
| ------------------------------------------ | ----------------------------------------------------------------------------------- |
| Wrong password or key file                 | One message ("Wrong password or key file"), fields kept, focus password.            |
| Key file missing/unreadable                | Message names the file problem; no unlock attempt.                                  |
| Read-only vault                            | Banner with reason; write commands return `VaultError::ReadOnly`; UI disables them. |
| Delete root group / move group into itself | `VaultError::InvalidOperation`; UI prevents it.                                     |
| Duplicate custom field or attachment name  | Validation error in the editor.                                                     |
| Save fails                                 | Toast with reason; edits kept; original untouched (Sprint 1).                       |

### [DES-TEST] Testing Strategy

```text
unit (per module) ─► service flows (headless, Command-level) ─► interop script (KeePassXC) ─► UI e2e (GPUI)
```

- **Unit**: each core module; TOTP against RFC 6238 vectors.
- **Service flows**: `tests/e2e_service.rs` drives the full acceptance flow through `VaultService::execute` — exactly what the UI calls.
- **Interop**: `scripts/interop-roundtrip.sh` gains a section per write feature (create, move, delete/restore, custom fields, attachments, key file, TOTP), each checking KeePassXC's view and that everything untouched is identical.
- **UI e2e**: `crates/oxidevault-app/tests/e2e_ui.rs` with GPUI `TestAppContext` (`add_window`, `simulate_keystrokes`, `simulate_input`, `run_until_parked`): unlock → search → create → edit → save → lock. Phase 0 spikes whether `test-support` builds here. **Fallback** if not: UI logic kept in plain view-model structs tested without a window, plus a scripted manual checklist.
- **Visual check**: screenshots of the running app (screen review pending).

### [DES-AGENTS] Phase Execution Plan

```text
Phase 0 ──┬─► Phase 1 core: entries/groups ─┐
                 ├─► Phase 2 core: keys/attach/hist ├─► Phase 5 UI: editing ─┐
                 ├─► Phase 3 core: TOTP ────────────┤                        ├─► Phase 7: e2e + review
                 ├─► Phase 4 UI: browse ────────────┘                        │
                 └─► Phase 6 fixtures/interop (follows 1–3) ─────────────────┘
```

| Phase         | Role                                                 |
| ------------- | ---------------------------------------------------- |
| 0, 7          | Shape interfaces; final review of data-safety paths. |
| 1, 2, 3, 4, 5 | Implementation against fixed interfaces and tests.   |
| 6             | Mechanical fixture/script/doc work.                  |

Interfaces fixed by Phase 0 (phases code against these):

- Core: each phase fills in the function bodies in its own module (`entries.rs`, `groups.rs`, `search.rs`, `credentials.rs`, `attachments.rs`, `history.rs`, `totp.rs`); signatures and `service.rs` dispatch stay as they are. Functions take `&Vault`/`&mut Vault`, use `vault.db`, and set `vault.dirty = true` on a real change.
- Already working from Phase 0: `UpdateEntry` (all `EntryEdit` data), `List` with `SearchScope::All`, `Tags`, `Entry`, password and key-file unlock. Phases 1 and 2 add tests and the remaining behaviour.
- UI: every pane is a view over `Entity<Session>` (`session.rs`): read its public fields, call `execute`/`run`, `select`, `set_scope`, `set_query`, `copy_secret`, `save`, `lock`. Pane constructors and the detail pane's `commit`/`has_unsaved` are listed at the top of `shell.rs`.
- UI tests: follow `crates/oxidevault-app/tests/e2e_ui.rs`.

Rules per phase: touch only the phase's files; code against `service.rs`/`model.rs` as written (propose interface changes, don't make them); every phase ends with `cargo test -p oxidevault-core`, `cargo clippy --workspace --all-targets` clean, and a Work Sessions row. Phases run in waves: 1+2+4, then 3+5+6.

### [DES-ROLLOUT] Migration / Rollout Plan

- Local dev app via `scripts/make-dev-app.sh`. Recommend a vault copy until the round-trip results are signed off.
- Rollback: `git revert` per phase; phases don't share files.

### [DES-QUESTIONS] Open Technical Questions

| #   | Question                                                                                                                        | Status                                                                                 |
| --- | ------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| 1   | `test-support` on macOS without Xcode                                                                                           | Resolved: works                                                                        |
| 2   | Does `keepass` expose enough to create the recycle-bin group with KeePassXC's settings (icon 43, searching/auto-type disabled)? | Resolved: yes                                                                          |
| 3   | Attachment de-duplication in the binary pool on add/remove                                                                      | Resolved: handled by the crate; unused attachments are dropped when history is rebuilt |

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### Task Numbering Convention

- **0.x** — Foundation · **1.x–3.x** — Core · **4.x–5.x** — UI · **6.x** — Fixtures/interop · **7.x** — E2E and review

Each task group lists the only files it may edit.

### Phase 0: Foundation

> Ref: [DES-ARCH], [DES-API], [FR-13]

#### 0.1 Service boundary and data model

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/model.rs, crates/oxidevault-core/src/lib.rs, crates/oxidevault-core/src/error.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-13] [DES-API] [DES-DATA] -->

- [x] `Command`, `Outcome`, data types with redacting `Debug`
- [x] `VaultService` dispatching to module functions; unimplemented commands return `VaultError::NotImplemented`
- [x] Sprint 1 behaviour reachable through the service; existing tests still pass

#### 0.2 App module split and shell skeleton

<!-- files: crates/oxidevault-app/src/app.rs, crates/oxidevault-app/src/unlock.rs, crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/actions.rs, crates/oxidevault-app/src/clipboard.rs, crates/oxidevault-app/src/idle.rs, crates/oxidevault-app/src/theme.rs, crates/oxidevault-app/src/main.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-11] [DES-ARCH] [DES-UI] -->

- [x] One module per area; UI calls only `VaultService` (through `session.rs`); `keepass` not a dependency of the app
- [x] Three-pane shell with placeholder panes that Phase 4/5 fill in
- [x] Menu bar and shortcut table registered

#### 0.3 Open, remember, unlock

<!-- files: crates/oxidevault-app/src/unlock.rs, crates/oxidevault-app/src/prefs.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-1] [DES-SEC] -->

- [x] File picker for vault and key file; last vault and key-file paths persisted in app prefs

#### 0.4 UI test spike

<!-- files: crates/oxidevault-app/tests/e2e_ui.rs, crates/oxidevault-app/Cargo.toml -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-6] [DES-TEST] -->

- [x] Headless tests pass: wrong password stays locked; unlock → search → edit → save → lock → reopen

### Phase 1: Core — entries, groups, recycle bin, search

> Depends on: 0.1 · Ref: [DES-API]

#### 1.1 Entry operations

<!-- files: crates/oxidevault-core/src/entries.rs, crates/oxidevault-core/tests/entries.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-4] [FR-6] [DES-API] -->

- [x] Create, update (all `EntryEdit` data, history + timestamps), duplicate, move
- [x] Custom fields add/rename/remove/protect; tags; expiry

#### 1.2 Groups and recycle bin

<!-- files: crates/oxidevault-core/src/groups.rs, crates/oxidevault-core/tests/groups.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-5] [DES-API] -->

- [x] Tree with counts; create/rename/move/delete group
- [x] Recycle, restore, permanent delete with deleted-object record, empty bin — matching KeePassXC

#### 1.3 Search

<!-- files: crates/oxidevault-core/src/search.rs, crates/oxidevault-core/tests/search.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10] [DES-DATA] -->

- [x] Scope, tag filter, notes and custom field names; protected values excluded

### Phase 2: Core — key files, attachments, history

> Depends on: 0.1 · Ref: [DES-API]

#### 2.1 Credentials

<!-- files: crates/oxidevault-core/src/credentials.rs, crates/oxidevault-core/tests/credentials.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-2] [DES-SEC] -->

- [x] Password, key file, both; all key-file formats; guard and save work with each

#### 2.2 Attachments

<!-- files: crates/oxidevault-core/src/attachments.rs, crates/oxidevault-core/tests/attachments.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-7] [DES-SEC] -->

- [x] List, add, read, remove; history references stay valid

#### 2.3 History

<!-- files: crates/oxidevault-core/src/history.rs, crates/oxidevault-core/tests/history.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-8] -->

- [x] List, view version, restore version (current goes to history)

### Phase 3: Core — TOTP

> Depends on: 0.1 · Ref: [DES-DEC]

#### 3.1 TOTP

<!-- files: crates/oxidevault-core/src/totp.rs, crates/oxidevault-core/tests/totp.rs, crates/oxidevault-core/Cargo.toml -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-9] [DES-DEC] -->

- [x] Parse `otp` URL, legacy seed/settings, `TimeOtp-*`, Steam; code at injected time
- [x] Set/replace/remove writes KeePassXC's `otp` URL form
- [x] RFC 6238 vectors (SHA1/256/512) and a Steam vector pass

### Phase 4: UI — browse

> Depends on: 0.2 (stubs until Phase 1 lands) · Ref: [DES-UI]

#### 4.1 Sidebar

<!-- files: crates/oxidevault-app/src/sidebar.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-10] [DES-UI] -->

- [x] All entries, group tree with counts, tags, recycle bin; selection drives the list

#### 4.2 Entry list and search

<!-- files: crates/oxidevault-app/src/entry_list.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10] [FR-11] [NFR-5] [DES-UI] -->

- [x] Virtualised two-line rows, keyboard navigation, search field, empty states

#### 4.3 Entry detail

<!-- files: crates/oxidevault-app/src/entry_detail.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-6] [FR-7] [FR-9] [DES-UI] -->

- [x] All fields with copy/reveal, live TOTP with countdown, attachments (save to file), history count

### Phase 5: UI — editing

> Depends on: 1, 2, 3, 4 · Ref: [DES-UI]

#### 5.1 Entry editor

<!-- files: crates/oxidevault-app/src/entry_editor.rs, crates/oxidevault-app/src/generator.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-4] [FR-6] [FR-7] [FR-9] [FR-14] [DES-UI] -->

- [x] New/edit with all fields, custom fields, tags, expiry, attachments, TOTP set/remove, group picker
- [x] Password generator (Could Have)

#### 5.2 Dialogs, context menus, toasts

<!-- files: crates/oxidevault-app/src/dialogs.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-5] [FR-8] [FR-12] [DES-UI] [DES-ERR] -->

- [x] Group create/rename/move/delete; entry move/duplicate/delete with Undo toast; restore; empty bin confirm
- [x] History viewer and restore; unsaved-changes prompt; auto-save option

### Phase 6: Fixtures, interop, docs

> Depends on: 1, 2, 3 · Ref: [DES-TEST]

#### 6.1 Fixtures

<!-- files: fixtures/xml/interop-sample.xml, fixtures/kdbx/*, fixtures/keys/*, fixtures/README.md, scripts/make-fixtures.sh -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-1] [DES-TEST] -->

- [x] Key-file vaults (each format), TOTP entries for all four formats, recycle-bin-enabled vault, 5,000-entry vault generator

#### 6.2 Interop script

<!-- files: scripts/interop-roundtrip.sh, crates/oxidevault-core/examples/ov.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-1] [NFR-2] [DES-TEST] -->

- [x] One section per write feature, each with "KeePassXC sees it" and "everything else identical" checks

### Phase 7: End-to-end and review

> Depends on: all · Ref: [DES-TEST]

#### 7.1 End-to-end

<!-- files: crates/oxidevault-core/tests/e2e_service.rs, crates/oxidevault-app/tests/e2e_ui.rs -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-6] [DES-TEST] -->

- [x] Full acceptance flow at service level and UI level (or fallback)

#### 7.2 Review and handoff

<!-- files: docs/specs/900-sprint/02-daily-driver/journal.md, docs/specs/00-blueprint/blueprint.md -->
<!-- @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-2] [NFR-3] [DES-SEC] -->

- [x] Security and data-safety review of every write path; acceptance checklist run; timeline end recorded

### Cross-Reference Index

| Task     | Spec Requirement                                                         | Design Section        |
| -------- | ------------------------------------------------------------------------ | --------------------- |
| 0.1      | [FR-13]                                                                  | [DES-API], [DES-DATA] |
| 0.2, 0.3 | [FR-1], [FR-11]                                                          | [DES-ARCH], [DES-UI]  |
| 0.4, 7.1 | [NFR-6]                                                                  | [DES-TEST]            |
| 1.1      | [FR-4], [FR-6]                                                           | [DES-API]             |
| 1.2      | [FR-3], [FR-5]                                                           | [DES-API]             |
| 1.3      | [FR-10]                                                                  | [DES-DATA]            |
| 2.1      | [FR-2]                                                                   | [DES-SEC]             |
| 2.2      | [FR-7]                                                                   | [DES-SEC]             |
| 2.3      | [FR-8]                                                                   | [DES-API]             |
| 3.1      | [FR-9]                                                                   | [DES-DEC]             |
| 4.x      | [FR-3], [FR-6], [FR-7], [FR-9], [FR-10], [FR-11], [NFR-5]                | [DES-UI]              |
| 5.x      | [FR-3], [FR-4], [FR-5], [FR-6], [FR-7], [FR-8], [FR-9], [FR-12], [FR-14] | [DES-UI], [DES-ERR]   |
| 6.x      | [NFR-1], [NFR-2]                                                         | [DES-TEST]            |
| 7.2      | [NFR-2], [NFR-3]                                                         | [DES-SEC]             |

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 02-daily-driver.md. Do not add content below it. -->

| Date       | Task     | Action                                                                                         | Files Modified                                                                                                                                   | Agent | Human |
| ---------- | -------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ----- | ----- |
| 2026-12-04 | 0.1      | Coded + Verified (21 vault tests)                                                              | crates/oxidevault-core/src/{service,model,credentials,entries,search,groups,attachments,history,totp,vault,guard,error,lib}.rs, tests/service.rs | ✓     | -     |
| 2026-12-04 | 0.2, 0.3 | Coded (builds, clippy clean)                                                                   | `crates/oxidevault-app/src/**`                                                                                                                   | ✓     | -     |
| 2026-12-04 | 0.4      | Verified (2 headless UI tests)                                                                 | crates/oxidevault-app/tests/e2e_ui.rs                                                                                                            | ✓     | -     |
| 2026-12-04 | 1.1–1.3  | Coded + Verified (22 tests)                                                                    | crates/oxidevault-core/src/{entries,groups,search}.rs, tests/{entries,groups,search}.rs                                                          | ✓     | -     |
| 2026-12-04 | 2.1–2.3  | Coded + Verified (22 tests)                                                                    | crates/oxidevault-core/src/{credentials,attachments,history}.rs, `tests/*`, `fixtures/kdbx/keyfile-*`, `fixtures/keys/*`                         | ✓     | -     |
| 2026-12-04 | 4.1–4.3  | Coded + Verified (4 UI tests; not seen on screen)                                              | crates/oxidevault-app/src/{sidebar,entry_list,entry_detail}.rs, tests/browse_ui.rs                                                               | ✓     | -     |
| 2026-12-04 | fix      | History order and trim; reparse after moving an entry with history; shortcuts routed via shell | crates/oxidevault-core/src/{vault,entries,attachments,history}.rs, crates/oxidevault-app/src/shell.rs, scripts/interop-roundtrip.sh              | ✓     | -     |
| 2026-12-05 | 3.1      | Coded + Verified (15 tests; codes equal keepassxc-cli)                                         | crates/oxidevault-core/src/totp.rs, tests/totp.rs, Cargo.toml                                                                                    | ✓     | -     |
| 2026-12-05 | 5.1, 5.2 | Coded + Verified (14 UI tests; not seen on screen)                                             | `crates/oxidevault-app/src/**` , tests/edit_ui.rs                                                                                                | ✓     | -     |
| 2026-12-05 | 6.1, 6.2 | Coded + Verified (round trip 102/102)                                                          | `scripts/*`, crates/oxidevault-core/examples/ov.rs, `fixtures/**`                                                                                | ✓     | -     |
| 2026-12-05 | 7.1, 7.2 | Coded + Verified                                                                               | crates/oxidevault-core/tests/e2e_service.rs, crates/oxidevault-core/src/service.rs, crates/oxidevault-app/src/session.rs, docs                   | ✓     | -     |

<!-- SPRINT-SECTION-END: SESSIONS -->
