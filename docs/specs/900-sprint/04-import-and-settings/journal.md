---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-05T01:57:36.000Z"
updated_at: "2026-12-05T09:13:47.000Z"
tags: ["04-import-and-settings", "journal"]
---

# Journal - Import and Settings

<!-- prefix: IS -->

## Captures

---

## Discussions

### IS-D001 - Scope and split

`status:active` `2026-12-05T01:57:36.000Z` `[kickoff, scope]`

**Context**: Importing 1Password and Bitwarden exports, then a 13-item batch including importers (LastPass added), vault settings and the Sprint 03 loose ends.

**Summary**: Importers are pure parsers producing a plan that the UI previews and the vault applies atomically. The spec and stubs come first, then implementation, then samples and interop.

**Decisions**:

- New dependencies approved: a JSON parser and a zip reader; `csv` added for the CSV formats.
- Real exports contain real secrets: testing uses throwaway accounts, and real export files never go into the repo.

**Related Files**: docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md
**Participants**: @richard-sentino

---

### IS-D002 - Security hardening

`status:active` `2026-12-05T05:12:58.000Z` `[security, phase-5]`

**Context**: Phase 5 took the items from a security-review brief that need no new tooling.

**Summary**: Tamper tests, backup before save, a wider compatibility corpus, visible warnings, a threat model and a checklist for cryptographic code paths. The tamper tests showed that a file could declare an unbounded key-derivation cost and hang unlock; unlock now reads the header framing first and refuses absurd costs.

**Decisions**:

- The backup is one encrypted copy named `<name>.old.kdbx`, on by default; a failed backup stops the save.
- The cost check uses generous ceilings (1,000,000,000 AES rounds; 4 GiB and 256 GiB of total Argon2 passes; parallelism 255) so no ordinary vault is refused. It parses framing only and leaves anything unreadable to the vault library.
- Trailing bytes after a KDBX 4 file are left as the vault library handles them and recorded as a finding.

**Related Files**: crates/oxidevault-core/src/kdf_limit.rs, crates/oxidevault-core/src/save.rs, crates/oxidevault-core/tests/{tamper,backup,corpus}.rs, docs/security/threat-model.md, docs/security/crypto-checklist.md
**Participants**: @richard-sentino

---

### IS-D003 - Compatibility review

Reviewed OxideVault `165c5e8` against the blueprint’s pinned KeePassXC checkout at `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`. The comparison covers import, CSV and vault settings. The new Phase 6 tasks are open implementation work.

| Area                     | Reference behavior and current evidence                                                                                                                                                                                                                                                                                                                 |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Settings                 | KeePassXC’s `DatabaseSettingsWidgetEncryption.cpp` uses a bounded benchmark to estimate rounds. OxideVault’s `settings_ui.rs` measures the entered cost and converts existing KiB to whole MiB. Core `settings.rs::write_kdf` checks individual bounds while `kdf_limit.rs` also enforces a total work budget on open. These are source findings.       |
| Structure and item state | KeePassXC’s `BitwardenReader.cpp` creates folders before entries and understands collections. `OPUXReader.cpp` marks archived items. OxideVault’s parsers build entry paths, its import plan has no independent group list, and its 1PUX converter only treats trashed state specially.                                                                 |
| Additional URLs          | Both reference readers use numbered attributes with the prefix defined in `EntryAttributes.cpp`. In a disposable vault made by the local example driver from `bitwarden-sample.json`, KeePassXC’s XML export showed five entries, one with `URL 2` and none with `KP2A_URL_1`. The parser tests currently assert the generic label.                     |
| Preview                  | FR-4 promises counts by item type. `import_ui.rs::summarize` counts entries, groups, TOTP and attachments. It scans the accumulated group labels for every entry and runs during preview rendering.                                                                                                                                                     |
| CSV                      | KeePassXC’s `CsvExporter.cpp` writes each entry’s built-in icon number and timestamps. OxideVault’s `transfer.rs::write_rows` writes a constant icon and `import/tabular.rs` skips these three columns. Core tests already cover basic field round trips. Section 20 of the interop script checks counts and titles after OxideVault reads its own CSV. |

The previous 275/275 result remains the historical baseline. The only runtime check in this review was the synthetic additional-URL comparison. Sprint 05 already tracks additional formats and passkey import, and Sprint 06 tracks parser fuzzing.

The maintainer also requested Switch Vault. File → Open Vault and Cmd-O are registered in `actions.rs`, but only the unlock view handles the action. KeePassXC exposes database selection through `DatabaseTabWidget.cpp`. Task 6.12 follows OxideVault’s existing single-session design and reuses the shell’s dirty-editor and save-before-lock handling.

---

### IS-D004 - Vault switching and native screen review

Worked on `main` with disposable vault copies. Studio (eight entries) and Field Notes (six entries) open in both OxideVault and KeePassXC. The fixtures use synthetic identities and the documented demo password.

Switch Vault is available from the Vault menu, File menu and Cmd-O. Tests cover cancellation, opening the current file, pending edits and imports, and saving before switching. A failed save after external replacement keeps the active session and its edits. The settings form and core writer check the same combined KDF ceiling as unlock. A metadata-only edit preserves the original KDF parameters through save and reopen.

Checked the Sprint 03, Sprint 04 and Phase 5 screens on macOS. The KDBX upgrade notice, weak-KDF warning, backup switch and selected preset were readable. The history viewer exposed a focus regression. After closing it, Cmd-N failed to open the editor. A headless regression test reproduced the failure, and the packaged app passed the same shortcut sequence after the fix. The original system appearance and Dock auto-hide setting were restored.

Verified the angular crest in the app, the copper shield in actual Dock and Cmd-Tab captures, and the footer in local build `0.1.0 · 20261205.060353`. Format, Clippy and workspace tests passed. The KeePassXC round trip passed all 275 checks.

### IS-D005 - About and analytics disclosure

The application menu and the footer both open About OxideVault. The panel identifies the author, shows the same build as the footer, and credits AgenticFlowX, Rust, GPUI and the projects acknowledged in the README. A headless UI test opens and dismisses About before and after unlocking a synthetic vault. The README has a dedicated No analytics section linked from its navigation.

### IS-D006 - Import compatibility and release qualification

Bitwarden and 1Password imports now retain empty groups and additional URLs. Conflicting source fields keep their value and protection under a distinct name. The preview reports omitted collection memberships. Archived 1Password items carry an Archived tag through save and reopen. The import service validates declared groups and applies groups and entries together under the selected destination with rollback on failure.

The preview prepares counts by source type and structured group path on the parser thread. Tests cover a mixed export with a skipped item, group-only cancel/apply/discard, paths with the same display separator and a 25,000-group CSV preview with destination changes.

A native macOS run opened About, unlocked a disposable Studio vault, previewed five Bitwarden entries across four types and displayed the skipped-item warning. The app saved and locked the vault. KeePassXC then read the imported additional URL from that same file. The cross-application suite passed 285 checks, including the protected additional-URL field collision, archive tag and group-only import. The workspace passed 294 standard tests. Three optional checks also exercised search on a 5,000-entry vault, preservation reports and TOTP comparison against KeePassXC.

Reviewed the import changes against the crypto checklist. No dependency, cipher or KDF changed. Parsing retains the size and count limits, and imports continue through the existing snapshot, preservation check and verified save paths. The README uses the maintainer's two screenshots and documents features, test coverage and the roadmap. The blueprint describes the current migration workflow and planned product phases.

### IS-D007 - macOS release packaging

Added a portable Apple Silicon app bundle and checksum to v0.1.0. The bundle was launched on macOS and its About panel confirmed the version and build. A GitHub Actions workflow builds and uploads unsigned bundles for future release tags. The README explains the unsigned and unnotarized status and first launch.

### IS-D008 - Linux and Windows build exploration

Enabled GPUI's X11 and Wayland backends on Linux, selected the Windows backend on Windows, adapted shortcuts and preference locations, and added native build-check jobs for both platforms. The Linux desktop compiles and stays running under an Xvfb virtual display for 15 seconds. The Linux core passed 207 tests as an unprivileged user. The macOS quality gate passed, and the Windows vault core cross-compiles. Windows directory sync after an atomic replacement needs native verification and platform-specific handling. Desktop packaging and platform-specific vault-save and UI verification remain before publishing binaries.

### IS-D009 - Windows save compatibility

Native Windows tests exposed access denied after a successful file replacement. The standard Windows file API cannot open a directory like a normal file. The save path now syncs directory entries on Unix and keeps the existing flushed and verified temporary-file and atomic replacement steps on Windows. Windows does not receive a directory flush from this path, so crash durability of the rename needs platform-specific review.

### IS-D010 - macOS architecture coverage

The maintainer requested macOS builds for Intel and Apple Silicon. Task 6.13 records native build and vault-workflow checks, architecture-labelled release artifacts and checksums. The existing v0.1.0 app artifact targets Apple Silicon.

### IS-D011 - Version 0.1.1 release preparation

Linux and Windows passed native vault-core tests and release compilation. Linux also passed an ARM64 virtual-display launch smoke test. Desktop workflow testing remains pending for Linux and Windows, and Windows rename durability after a crash requires review.

The release workflow builds macOS for Apple Silicon and Intel on native runners. Separate experimental Linux x86-64 and Windows x86-64 archives are built on their respective runners. Each archive has a SHA-256 checksum. Releases are unsigned. The README and blueprint describe platform status, and the changelog records version 0.1.1.

### IS-D012 - Third-party attribution review

Reviewed tracked documentation, source comments, fixtures and visual assets. An exact-match scan found no four-line code blocks or 18-word passages matching the local KeePassXC reference. This is a limited similarity check and cannot establish provenance or legal clearance. The project records the passphrase list as created for this project and the screenshots as supplied by the maintainer.

Audited the locked dependency graph for the four release targets with cargo-about 0.9.3. Collected licence texts, package attributions, Phosphor and Lucide icon licences and the cfg_aliases notice in THIRD_PARTY_NOTICES.txt. Some upstream crates did not supply a retrievable licence file, so the notices identify these with standard licence text and declared package authors. Upstream licence texts for 76 package versions were retrieved at recorded source revisions. Eight package versions still need individual licence-file verification. The objc2 upstream licence notes identify uncertainty about Apple SDK-derived bindings. The maintainer elected to leave releases available while this is reviewed. Review MPL-2.0 obligations and regenerate notices when dependencies change. See [the attribution review](../../../research/res-third-party-attribution.md).

The v0.1.1 packaging initially omitted third-party notices. The release packaging scripts were amended to include notices. The v0.1.0 Apple Silicon and v0.1.1 Linux, Windows and Apple Silicon archives were repackaged with notices and matching checksums after maintainer approval. Their executable bytes were checked against the original downloads. The Intel archive was verified, then repackaged with the same notices and a refreshed checksum.

### IS-D013 - v0.1.1 release completion

The four v0.1.1 archives were built on native GitHub Actions runners. Linux and Windows core tests passed. Both macOS runners passed the quality gate, and the archive binaries passed architecture checks. A lipo argument-order error initially blocked the macOS uploads. The workflow was corrected on main and the macOS jobs were rerun against the v0.1.1 tag. The Intel and Apple Silicon archives were then uploaded. Linux, Windows and Intel macOS desktop workflow testing remains pending.
