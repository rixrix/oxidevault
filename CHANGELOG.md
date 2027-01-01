# Changelog

## [1.0.0] - 2027-01-02

### Desktop release

OxideVault 1.0.0 uses the same application code and KDBX support as 0.9.0. If you already use 0.9.0, you can open the same vaults without a migration.

- macOS users can download the universal disk image. Windows and Linux packages remain experimental.
- Local Access stays disabled in production builds. Terminal, coding agent and browser access remain development previews on Apple silicon Macs.
- OxideVault has not undergone an independent security audit. Keep a separate backup before editing an existing vault.

## [0.9.0] - 2027-01-01

### Added

- Check proposed commands for exposed credentials
- Check Claude Code and Codex hook events offline
- Scan local files and staged changes for exposed credentials
- Compare project files with bound values on the desktop
- Improve compact layouts, folder preferences and focus
- Offer to copy bindings between linked worktrees
- Print optional command hook examples
- Add one-time Git credentials for paired HTTPS hosts

### Fixed

- Bound cleanup when descendants retain output streams
- Describe cancellation without assuming its timing
- Stop masked commands when their launcher exits
- Stop suggesting a retry after denial

### Changed

- Create linked fixtures with older macOS Git

## [0.8.0] - 2026-12-27

### Added

- Add agent diagnostics, masking and request limits
- Add agent diagnostics, masking and request limits (#22)

### Fixed

- End what a detached command leaves behind
- Ask for permission to show the Dock badge
- Limit a test helper to Apple silicon
- Show help without launching the app
- Show help without launching the app (#25)

### Changed

- Revise the agent-ready local access brief to 2.20
- Run the workspace checks on Apple silicon
- Split unfinished agent work into a follow-up sprint
- Install a pinned ShellCheck on Intel runners
- Strengthen contributor security and publication guidance
- Update the parser used by the extension build
- Update the parser used by the extension build (#24)

## [0.7.0] - 2026-12-17

### Added

- Add a read-only terminal view and shell completions
- Add a read-only terminal view and shell completions (#20)

### Fixed

- Make sidebar filters keyboard accessible
- Make sidebar filters keyboard accessible (#18)
- Clarify terminal pairing and empty watch results
- Clarify terminal pairing and empty watch results (#21)

### Changed

- Update the feature table and delivery phases
- Update the feature table and delivery phases (#19)

## [0.6.0] - 2026-12-16

### Added

- Polish Sprint 10 vault controls
- Polish Sprint 10 vault controls (#14)
- Bring Sprint 10 desktop polish to main (#16)
- Add fill shortcuts and approve each login step
- Add fill shortcuts and approve each login step (#17)

### Fixed

- Keep keyboard focus inside dialogs and overlays

### Changed

- Sync keyboard fixes with the updated desktop branch

## [0.5.0] - 2026-12-15

### Added

- Add a command palette and full keyboard control
- Hide an idle vault that has unsaved changes
- Keep approval controls in place and tidy clients
- Add resizable panes, a generator and entry badges
- Hide idle vaults and make the desktop keyboard friendly (#11)

### Fixed

- Ask before quitting with unsaved changes
- Close the gaps a review found in the idle cover
- Keep the detail pane, password field and tables readable

### Changed

- Record the Phase 2 desktop work and its review
- Record the Phase 2 run in the real app
- Merge the Chromium run into the desktop branch
- Merge the Phase 1 sign-off into the desktop branch
- Record the sleep test of the idle vault
- Mark the sleep check of the idle vault
- Bring the overview and Sprint 10 plan up to date
- Sync with main and use the approval clock in grant tests

## [0.4.0] - 2026-12-15

### Added

- Expose a read-only projection of entry fields
- Add the local access protocol and transport crate
- Add the local access broker, approvals and screens
- Add oxidevault-cli with check, pair, run and lookup
- Add the Chromium extension and native host
- Add protocol v2 for projects, environments and history
- Rebuild the extension in TypeScript with a Firefox build
- Rebuild local access around projects and guided setup
- Add setup, status and environments with a minimal run
- Add protocol v3 for grants, project listing and status
- Add timed approvals and rebuild the local access screens
- Structure output and add projects and client labels
- Show popup states and end fills on navigation
- Add local access for terminals, agents and browsers (#6)
- Derive an entry revision for local access
- Add protocol version 4 with builds and wait times
- End timed approvals on entry change and user switch
- Explain declined, limited and outdated requests
- Close timed approval gaps and add protocol version 4 (#10)

### Fixed

- Gate the broker tests to the qualified platform
- Offer a new fill when the popup is reopened
- Use the desktop clock for approvals and project pauses
- Use the desktop clock for approvals and project pauses (#15)

### Changed

- Package and check the local access helpers
- Add the Sprint 09 brief and describe local access
- Check and package the extension builds and helper bundle
- Publish Sprint 09 revision 1.7 and the interface principles
- Add grant lifetimes and component maps to Sprint 09
- Let a timed approval outlast the vault lock in Sprint 09
- Add the attended run script and Phase 7 security limits
- Describe local access with a flow and a request card
- Correct the walkthrough and attended run script
- Add the Sprint 10 brief and journal
- Return to the login page before each toolbar action
- Record the Chromium acceptance run
- Mark the attended criteria of Phase 1

## [0.3.0] - 2026-12-10

### Added

- Recover conflicting edits as an encrypted KDBX copy
- Configure idle lock and clipboard timeouts
- Configure idle lock and clipboard timeouts

### Changed

- Defer remote tags until packages pass
- Run routine macOS checks on Intel
- Make the product blueprint the project entry point
- Push the candidate tag from the checkout
- Push the candidate tag from the checkout

## [0.2.6] - 2026-12-07

### Fixed

- Reserve space for the universal disk image
- Verify all packages before creating a draft

## [0.2.5] - 2026-12-07

### Fixed

- Preserve equivalent group setting values
- Explain read-only vaults above the footer
- Give About a dedicated screen

### Changed

- Add a local desktop release fallback

## [0.2.4] - 2026-12-07

### Fixed

- Standardize and verify desktop downloads

### Changed

- Move fixture tools into test support
- Publish from conventional commit history

## [0.2.3] - 2026-12-07

### Changed

- Label Windows ZIPs and Linux tarballs with a `-portable` suffix so extract-and-run downloads are easy to identify. The download page recognizes both filename formats.
- Run the KeePassXC interoperability suite in the local pre-push hook and on demand in CI.

### Fixed

- Make the Unicode tag interoperability check independent of the runner's locale.

## [0.2.2] - 2026-12-07

### Fixed

- Build, attach and verify the desktop downloads before publishing an immutable GitHub release. This replaces the v0.2.1 download release.

### Included from v0.2.1

- Windows x64 installer and portable ZIP, plus Debian installers and portable archives for Linux x86-64 and ARM64.
- Windows graphical startup without a console, executable and window icons, version metadata, and an in-app About dialog.
- Standalone download page, downloadable CI previews, and Rust tooling for installer packaging, macOS bundling, and fixture generation.

### Known limitations

- Windows builds are unsigned. Native Windows and Raspberry Pi desktop testing is pending.

## [0.2.1] - 2026-12-07

### Added

- Add a Windows x64 installer and Linux x86-64 and ARM64 Debian packages alongside the portable archives.
- Add downloadable preview builds, SHA-256 checksum files, and a standalone desktop download page.

### Fixed

- Launch the Windows app without a console and embed its icon and executable version information.
- Show About in an in-app dialog before and after unlock.

### Changed

- Move desktop packaging and fixture generation to Rust scripts. Use the native executable and bundled icon directly in the macOS app bundle.
- Enforce Rust lint, documentation, title and compatibility checks in CI. Document release verification, vault-save behavior and the project’s security and contributor standards.

### Known limitations

- Windows builds are unsigned. Native Windows and Raspberry Pi desktop testing is pending.

## [0.2.0] - 2026-12-05

### Added

- Open Vault Health from the footer to see charts and lists for weak and reused passwords and expired entries. Open any finding directly in the vault.
- View entry and group totals, distinct passwords, and how many entries have passkeys.
- Exclude individual entries from password health using KeePassXC's compatible quality-check flag.

### Fixed

- Keep built-in icons and creation and modification timestamps when transferring supported data through KeePassXC CSV. Warn about values that cannot be imported and disclose what CSV omits.
- Accept Bitwarden exports containing null placeholders in collection ID lists.
- Clarify KDBX 3 unlock errors when incorrect credentials and vault damage cannot be distinguished.

### Changed

- Expand interoperability coverage with ChaCha20, Twofish, and Argon2id fixtures and verify that KeePassXC preserves health exclusions.
- Refresh compatible dependencies and third-party license notices.

### Known limitations

- macOS archives are unsigned and unnotarized. Native Intel macOS desktop workflow testing is pending.
- Linux and Windows archives are experimental. Desktop workflow testing and Windows crash durability review are pending.

## [0.1.1] - 2026-12-05

### Added

- Add native Linux and Windows build checks and prepare release archives for Linux, Windows, Intel macOS and Apple Silicon macOS.
- Use platform-specific keyboard shortcuts and preference locations.

### Fixed

- Correct Windows vault save handling after atomic replacement.
- Preserve synthetic key-file and CSV fixture bytes across platforms.

### Known limitations

- Linux and Windows desktop testing is pending. Windows rename durability after a crash needs further review.
- Release archives are unsigned. Native Intel macOS desktop testing is pending.

## [0.1.0] - 2026-12-05

### Added

- First macOS release of OxideVault, a local desktop password manager built with Rust and GPUI. Create and unlock KeePass-compatible vaults with a password, a key file, or both.
- Manage entries, groups, tags, custom fields, attachments, history and the recycle bin. Generate passwords and passphrases, and display or copy TOTP codes.
- Import Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV and mapped CSV. Preview item types, folders and warnings before applying changes to a destination group. Export entries to CSV.
- Switch vaults, change the master key, configure key derivation, and upgrade KDBX 3.x files to KDBX 4. The app checks for preservation and external edits before saving and can keep an encrypted backup.
- Include two synthetic demo vaults, Studio and Field Notes. The About panel and footer identify the running build.

### Changed

- Imports retain declared empty folders and vaults and use KeePassXC-compatible extra URLs. Bitwarden collection placement is represented or reported in the preview, and archived 1Password entries carry an Archived tag.
- The import preview counts item types and distinct group paths once per plan, including groups with no entries.

### Fixed

- Editing vault metadata preserves existing key-derivation parameters. New settings are checked against the same work budget used to reopen the vault.
- Closing entry history returns keyboard shortcuts to the vault window. A failed save during a vault switch keeps the current vault and pending edits.

[0.1.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.1.0
[0.1.1]: https://github.com/rixrix/oxidevault/releases/tag/v0.1.1
[0.2.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.0
[0.2.1]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.1
[0.2.2]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.2
[0.2.3]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.3
[0.2.4]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.4
[0.2.5]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.5
[0.2.6]: https://github.com/rixrix/oxidevault/releases/tag/v0.2.6
[0.3.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.3.0
[0.4.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.4.0
[0.5.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.5.0
[0.6.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.6.0
[0.7.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.7.0
[0.8.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.8.0
[0.9.0]: https://github.com/rixrix/oxidevault/releases/tag/v0.9.0
[1.0.0]: https://github.com/rixrix/oxidevault/releases/tag/v1.0.0
