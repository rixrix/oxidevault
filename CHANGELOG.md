# Changelog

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
