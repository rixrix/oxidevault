# OxideVault product blueprint

OxideVault is an open-source desktop password manager for local KDBX vaults on macOS, Linux and Windows. Users can manage credentials and one-time codes offline. Vault operations stay on the device and require no account. The application collects no telemetry.

## Features

The [feature table](../../../README.md#features) describes what users can do and which features are in preview.

- **Vault management.** Create, unlock, switch, and back up local vaults. Recover conflicting edits into a separate encrypted file.
- **Credentials.** Search and organise entries, generate passwords and passphrases, and display time-based one-time passwords. Manage attachments and entry history.
- **Keyboard and layout.** Find entries and run commands from a palette, move through the app by keyboard and resize its panes.
- **Local access.** Let a terminal command, a coding agent or a browser use a credential after approval on the desktop. This preview requires a development build on an Apple silicon Mac.
- **Migration.** Preview imported entries before saving and export entries to CSV.
- **Security.** Review weak, reused, or expired credentials. Limit exposure with idle locking and timed clipboard clearing. Set appearance and session safeguards in Preferences.

## Architecture

The GPUI desktop app accesses local vaults through `VaultService`. The UI-independent Rust core owns KDBX parsing, encryption, and verified writes.

On macOS, `oxidevault-cli watch` opens a separate read-only terminal view of the current pairing’s requests, approvals and activity. Only the desktop can approve requests.

![The desktop app reads and writes encrypted KDBX files through the Rust core. A browser extension and a CLI for terminals and coding agents are in preview and reach the vault only through the desktop app. A mobile app is under consideration.](../../assets/architecture.svg)

## Delivery phases

| Phase | Status | High-level tasks |
| --- | --- | --- |
| Desktop vault management | Implemented | Support local KDBX vaults, entry editing, migration, and vault health. [Desktop features](../../../README.md#features) |
| Desktop safeguards | Implemented | Preserve conflicting edits and give users control over session timeouts. [Save conflict recovery](../900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md) is merged. [Security timers](../900-sprint/08-security-timers/08-security-timers.md) are merged. |
| Additional clients | Apple silicon preview | Pair local terminals and a browser with the unlocked desktop for approved environment release, workflow status and login fill. Support several projects per vault and time-limited approval of one exact command, which can opt to keep working after the vault locks. [Sprint 09](../900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md) |
| Interface overhaul | Desktop and browser changes merged | The desktop adds a command palette, resizable panes, Preferences and a clipboard countdown. The browser extension requests approval for each login step. Keyboard and browser checks continue. Terminal improvements and a read-only full-screen view are planned. [Sprint 10](../900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md) |
| Agent readiness | Planned | Help coding agents find the approved path, explain refused requests, reduce leaks around approved commands and answer Git credential requests. [Sprint 10](../900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md) |

Mobile vault access and cloud-hosted agents remain exploratory. [Product roadmap](../../../README.md#architecture)

## Design principles

- **Data preservation.** Open a vault read-only when the application cannot safely preserve its contents.
- **Interoperability.** Preserve compatibility with other KDBX applications. The behavioural reference is [KeePassXC at revision 2bc4c18](https://github.com/keepassxreboot/keepassxc/tree/2bc4c186808a877226d3ec5bc1ed247d0dccc70e).
- **Session security.** Limit exposure of decrypted credentials and preserve unfinished edits during inactivity. [Idle-lock policy](../../adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md)
- **Plain, guided interfaces.** Use the platform's standard controls, group related facts, label them, and show the next step on every surface: desktop, command line and browser extension. Add hints where a person needs them. [Interface principles](../900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md#des-ux-interface-principles-for-every-surface)
- **Visual identity.** Use the rust/copper accent defined in the [desktop theme](../../../crates/oxidevault-app/src/theme.rs).
