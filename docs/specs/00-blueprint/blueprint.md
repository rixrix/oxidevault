# OxideVault product blueprint

OxideVault is an open-source desktop password manager for local KDBX vaults on macOS, Linux and Windows. Users can manage credentials and one-time codes offline. Vault operations stay on the device and require no account. The application collects no telemetry.

## Desktop 1.0.0

[Version 1.0.0](https://github.com/rixrix/oxidevault/releases/tag/v1.0.0) ships the desktop application with the same [KDBX compatibility](../../../README.md#vault-compatibility) as 0.9.0. The macOS disk image supports Apple silicon and Intel. Windows and Linux downloads remain experimental. Production builds keep Local Access disabled.

## Features

The [feature index](../README.md) connects requirements to designs, implementation and tests. Start with [vault lifecycle](../100-vault-lifecycle/spec.md), [desktop navigation](../210-search-and-navigation/spec.md) or the [Local Access preview](../300-local-access/spec.md).

The [feature table](../../../README.md#features) describes what users can do and which features are in preview.

- **Vault management.** Create, unlock, switch, and back up local vaults. Recover conflicting edits into a separate encrypted file.
- **Credentials.** Search and organise entries, generate passwords and passphrases, and display time-based one-time passwords. Manage attachments and entry history.
- **Keyboard and layout.** Find entries and run commands from a palette, move through the app by keyboard and resize its panes.
- **Local access.** Let a terminal command, a coding agent or a browser use a credential after approval on the desktop. This preview requires a development build on an Apple silicon Mac.
- **Migration.** Preview imported entries before saving and export entries to CSV.
- **Security.** Review weak, reused, or expired credentials. Limit exposure with idle locking and timed clipboard clearing. Set appearance and session safeguards in Preferences.

## Architecture

The GPUI desktop app accesses local vaults through `VaultService`. The UI-independent Rust core owns KDBX parsing, encryption, and verified writes.

In the [Apple silicon development preview](../../../README.md#status-of-local-access), `oxidevault-cli watch` opens a separate read-only terminal view of the current pairing’s requests, approvals and activity. Only the desktop can approve requests.

![The desktop app reads and writes encrypted KDBX files through the Rust core. A browser extension and a CLI for terminals and coding agents are in preview and reach the vault only through the desktop app. A mobile app is under consideration.](../../assets/architecture.svg)

## Delivery phases

Desktop vault management and safeguards shipped first. The current work is verifying desktop usability and qualifying the development preview. The [walkthrough](../../../fixtures/local-access/README.md) describes the supported test setup.

| Phase | Status | High-level tasks |
| --- | --- | --- |
| Desktop vault management | Implemented | Support local KDBX vaults, entry editing, migration, and vault health. [Desktop features](../../../README.md#features) |
| Desktop safeguards | Implemented | Preserve conflicting edits and give users control over session timeouts. [Save conflict recovery](../900-sprint/07-save-conflict-recovery/07-save-conflict-recovery.md) is merged. [Security timers](../900-sprint/08-security-timers/08-security-timers.md) are merged. |
| Additional clients | Development preview | Pair terminals and browsers, approve a command or a login step, and inspect requests in the read-only terminal view. [Sprint 09](../900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md) |
| Interface overhaul | Desktop changes shipped, acceptance open | Pane widths adapt to the window, scrollbars support dragging and users can choose how folders open. The minimum window size remains 960 × 720. Follow [window and folder behaviour](https://github.com/rixrix/oxidevault/issues/23) and [keyboard and screen reader checks](https://github.com/rixrix/oxidevault/issues/13). |
| Agent readiness | Development preview | The CLI checks commands, scans files and staged changes, supplies optional hook examples and masks command output. Linked checkouts require separate approval. The [HTTPS Git helper](../../../fixtures/local-access/README.md#git-over-https) requires a person to pair a client and approve each request. See [Sprint 10](../900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md) and [live agent checks](https://github.com/rixrix/oxidevault/issues/26). |

Mobile vault access and cloud-hosted agents remain exploratory. [Product roadmap](../../../README.md#architecture)

## Design principles

- **Data preservation.** Open a vault read-only when the application cannot safely preserve its contents.
- **Interoperability.** Preserve compatibility with other KDBX applications. The behavioural reference is [KeePassXC at revision 2bc4c18](https://github.com/keepassxreboot/keepassxc/tree/2bc4c186808a877226d3ec5bc1ed247d0dccc70e).
- **Session security.** Limit exposure of decrypted credentials and preserve unfinished edits during inactivity. [Idle-lock policy](../../adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md)
- **Plain, guided interfaces.** Use the platform's standard controls, group related facts, label them, and show the next step on every surface: desktop, command line and browser extension. Add hints where a person needs them. [Interface principles](../900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md#des-ux-interface-principles-for-every-surface)
- **Visual identity.** Use the rust/copper accent defined in the [desktop theme](../../../crates/oxidevault-app/src/theme.rs).
