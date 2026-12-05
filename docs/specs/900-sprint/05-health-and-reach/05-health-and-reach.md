---
afx: true
type: SPRINT
status: Draft
owner: "@richard-sentino"
version: "0.1"
created_at: "2026-12-05T02:38:49.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["05-health-and-reach", "sprint"]
approval:
  spec: Draft # awaiting scope selection
  design: Draft # gated on spec: Approved
  tasks: Draft # gated on design: Approved
---

# Health and Reach — Sprint Brief (Sprint 05, draft)

> **Format**: Single-document SDD. This is a draft backlog to choose from; design and tasks are written once the scope is approved.
> **Start condition**: Sprint 04 Phase 4 is finished first.

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [blueprint](../../00-blueprint/blueprint.md)
- **Previous sprint**: [04-import-and-settings](../04-import-and-settings/04-import-and-settings.md)
- **Behaviour reference**: [KeePassXC](https://github.com/keepassxreboot/keepassxc) at the commit recorded in the blueprint, read for compatibility only. The source paths below say where each behaviour can be studied; nothing is copied.

---

## 1. Spec

### Problem Statement

OxideVault covers daily use, vault lifecycle and import. The next step is to help people keep a vault healthy and to reach the remaining features KeePassXC users rely on, in the order that gives the most value for the least risk.

### Candidates

| ID  | Feature                                                                                               | Size   | Notes                                                                                                                                                                                         |
| --- | ----------------------------------------------------------------------------------------------------- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| C-1 | Health report: weak, reused and expired passwords, with a per-entry "exclude from reports" flag       | Medium | Strength estimate and expiry already exist. Reference: `src/core/PasswordHealth.cpp`, `src/gui/reports/ReportsWidgetHealthcheck.cpp`; the exclude flag is the entry's `QualityCheck` element. |
| C-2 | More importers: Chrome/Firefox CSV, Dashlane CSV, Proton Pass JSON, Bitwarden password-protected JSON | Medium | CSV ones are small; the two encrypted or zipped ones need care.                                                                                                                               |
| C-3 | Enforce the history size limit (`HistoryMaxSize`)                                                     | Small  | Last known gap against KeePassXC's history rules. Reference: `src/core/Entry.cpp` (`truncateHistory`).                                                                                        |
| C-4 | Passkey import from Bitwarden into KeePassXC's passkey attributes                                     | Medium | Needs its own verification.                                                                                                                                                                   |
| C-5 | Entry templates and favourites                                                                        | Small  |                                                                                                                                                                                               |
| C-6 | Standard passphrase word list                                                                         | Small  | Needs a licence check before bundling.                                                                                                                                                        |

### Feature gap against KeePassXC (survey, 2026-12-05)

Found by listing KeePassXC's source areas and comparing with what OxideVault has. "Fit" is a judgement of value against risk.

| ID   | KeePassXC feature                                                                                    | Where to study it                                                           | OxideVault today                                                  | Fit                                                                                              |
| ---- | ---------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| G-1  | Statistics report (entry counts, unique passwords, average length, etc.)                             | `src/core/DatabaseStats.h`, `src/gui/reports/ReportsWidgetStatistics.cpp`   | None                                                              | Good; cheap alongside C-1                                                                        |
| G-2  | Passkeys report (list entries holding passkeys)                                                      | `src/gui/reports/ReportsWidgetPasskeys.cpp`                                 | Markers in the list only                                          | Good; small                                                                                      |
| G-3  | Breach check against an offline hash list                                                            | `src/core/HibpOffline.cpp`, `src/gui/reports/ReportsWidgetHibp.cpp`         | None                                                              | Later; needs a large downloaded file. The online check needs network access and a privacy design |
| G-4  | Field references and placeholders (`{USERNAME}`, `{REF:...}`)                                        | `src/core/EntryPlaceholders.h`, `src/core/Entry.cpp` (`resolvePlaceholder`) | Stored and preserved, shown raw                                   | Good; needed for vaults that use references                                                      |
| G-5  | Advanced search syntax (`user:`, `url:`, `tag:`, `-exclude`, quotes)                                 | `src/core/EntrySearcher.cpp`                                                | Plain terms, scope and tag filter                                 | Good; small                                                                                      |
| G-6  | Merge two vaults                                                                                     | `src/core/Merger.cpp`, `src/gui/MergeDialog.cpp`                            | None; the `keepass` crate has merge code behind a private feature | Later; data-safety heavy                                                                         |
| G-7  | Reload when the file changes on disk                                                                 | `src/core/FileWatcher.cpp`                                                  | Refuses to save, asks to reopen                                   | Good; small to medium                                                                            |
| G-8  | Several vaults open at once (tabs)                                                                   | `src/gui/DatabaseTabWidget.cpp`                                             | One vault per window                                              | Medium; UI work                                                                                  |
| G-9  | TOTP QR code display and export                                                                      | `src/gui/TotpExportSettingsDialog.cpp`, `src/qrcode/`                       | None                                                              | Small; needs a QR library                                                                        |
| G-10 | Attachment preview                                                                                   | `src/gui/entry/PreviewEntryAttachmentsDialog.cpp`                           | Save to file only                                                 | Small for text and images                                                                        |
| G-11 | Custom icons and site icon download                                                                  | `src/gui/EditWidgetIcons.cpp`, `src/gui/IconDownloader.cpp`                 | Preserved, not shown                                              | Icons: medium. Download needs network access: later                                              |
| G-12 | Entry colours, auto-type settings, per-entry browser settings in the editor                          | `src/gui/entry/EditEntryWidget.cpp`                                         | Preserved, not editable                                           | Later; low value until auto-type and the browser bridge exist                                    |
| G-13 | HTML and XML export                                                                                  | `src/format/HtmlExporter.cpp`, `src/format/KdbxXmlWriter.cpp`               | CSV export                                                        | Small                                                                                            |
| G-14 | Application settings (clipboard and lock timeouts, lock on sleep or screen lock, minimise behaviour) | `src/gui/ApplicationSettingsWidget.cpp`, `src/core/InactivityTimer.cpp`     | Fixed 30 s and 5 min                                              | Good; small                                                                                      |
| G-15 | Customisable shortcuts                                                                               | `src/gui/ShortcutSettingsPage.cpp`                                          | Fixed                                                             | Later                                                                                            |
| G-16 | Command-line tool (32 commands)                                                                      | `src/cli/`                                                                  | A test driver only                                                | Planned with the private command-line work                                                       |
| G-17 | Auto-type                                                                                            | `src/autotype/`                                                             | None                                                              | Needs a signed app and accessibility permission                                                  |
| G-18 | Browser integration and passkey sign-in                                                              | `src/browser/`                                                              | Storage preserved                                                 | Own sprint; talk to the KeePassXC team first                                                     |
| G-19 | SSH agent                                                                                            | `src/sshagent/`                                                             | None                                                              | Later                                                                                            |
| G-20 | Quick unlock (Touch ID)                                                                              | `src/quickunlock/`                                                          | None                                                              | Needs a signed app                                                                               |
| G-21 | Vault sharing (KeeShare)                                                                             | `src/keeshare/`                                                             | None                                                              | Later                                                                                            |
| G-22 | YubiKey challenge-response                                                                           | `src/keys/ChallengeResponseKey.h`, `src/keys/drivers/`                      | None; the `keepass` crate has a feature for it                    | Medium; needs hardware to test                                                                   |
| G-23 | Update check                                                                                         | `src/gui/UpdateCheckDialog.cpp`                                             | None                                                              | Only once there are releases                                                                     |

### Suggested scope for Sprint 05

C-1 with G-1 and G-2 (one Reports screen), C-2 (CSV importers first), C-3, G-4, G-5, G-7 and G-14. All are local, need no signing and no network access, and each closes a visible gap.

### Non-Goals (Out of Scope)

- Anything that needs code signing (G-17, G-20), network access (G-3 online, icon download) or a security design of its own (G-16, G-18).

### Open Questions

| #   | Question                           | Status | Blocking | Resolution |
| --- | ---------------------------------- | ------ | -------- | ---------- |
| 1   | Which candidates are in Sprint 05? | Open   | Yes      | -          |

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

Written after the scope is approved.

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

Written after the design is approved.

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 05-health-and-reach.md. Do not add content below it. -->

| Date | Task | Action | Files Modified | Agent | Human |
| ---- | ---- | ------ | -------------- | ----- | ----- |

<!-- SPRINT-SECTION-END: SESSIONS -->
