<p align="center">
  <img src="docs/assets/oxidevault-logo.svg" width="112" height="125" alt="">
</p>

<h1 align="center">OxideVault</h1>

<p align="center">A desktop password manager for KeePass-compatible vaults.</p>

<p align="center">
  <a href="https://github.com/rixrix/oxidevault/releases/latest">Download</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#vault-compatibility">Compatibility</a> ·
  <a href="SECURITY.md">Report a vulnerability</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

OxideVault opens and saves standard [KDBX files](https://keepass.info/help/kb/kdbx.html). You can keep using the same vault with other compatible apps. It runs offline, requires no account, and collects no analytics or telemetry. The desktop app is built with [Rust](https://www.rust-lang.org/) and [GPUI](https://www.gpui.rs/).

> [!IMPORTANT]
> OxideVault is in early development. The v0.2.0 builds are unsigned and the project has yet to undergo an independent security audit. Try the sample vault first and keep a separate backup before editing an existing vault.

![The Studio demo vault in OxideVault, with groups, entries and a selected login.](docs/assets/vault-view.png)

## Platform status

The [v0.2.0 release](https://github.com/rixrix/oxidevault/releases/tag/v0.2.0) lists archives and SHA-256 checksums. Compare the downloaded archive with its published checksum before unpacking it. The checksum detects a mismatch but cannot authenticate the publisher.

| Platform | Verification for v0.2.0 |
| --- | --- |
| macOS, Apple Silicon | Desktop tested with the Studio fixture and KeePassXC |
| macOS, Intel | Release build available |
| Linux, x86-64 | Experimental. Core tests and compilation passed. Requires X11 or Wayland and Vulkan |
| Windows, x86-64 | Experimental. Core tests and compilation passed. Crash durability after file replacement is unverified |

Desktop workflows on Intel macOS, Linux and Windows have no recorded verification for this release.

## Quick start

On macOS, unzip the archive and move OxideVault to Applications. macOS may block the first launch because the app is unsigned and lacks notarization.

To try a disposable sample on macOS, install stable Rust and the Xcode Command Line Tools. The following commands build v0.2.0 and open a temporary copy of Studio.

```bash
git clone --branch v0.2.0 https://github.com/rixrix/oxidevault.git
cd oxidevault
oxidevault_demo="$(mktemp -d)"
cp fixtures/kdbx/studio.kdbx "$oxidevault_demo/studio.kdbx"
cargo run --locked -p oxidevault-app -- "$oxidevault_demo/studio.kdbx"
```

Unlock Studio with `@dminpw`. To start at the unlock screen and choose your own vault, run `cargo run --locked -p oxidevault-app` without a file argument.

<details>
<summary>See the unlock screen</summary>

![OxideVault unlock screen with a vault picker, master password field, and optional key file.](docs/assets/login-view.png)

</details>

## Features

- Create and switch vaults, change the master key, and tune key derivation. Unlock with a password, a key file, or both.
- Search and organise entries with groups and tags. Manage custom fields, attachments, entry history, and the recycle bin.
- Generate passwords and passphrases, and view time-based one-time passwords (TOTP).
- Open **Health** in the footer to find weak or reused passwords, review expired entries, and see entry, group, password and passkey counts. Edit an affected entry to fix it or exclude it from health checks.
- Import Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV, or generic CSV. Preview item counts, groups and warnings before applying an import. Export entries to plaintext CSV.
- Automatically clear copied secrets from the clipboard and lock the vault after inactivity.

## Vault compatibility

| Format   | Support                                                  |
| -------- | -------------------------------------------------------- |
| KDBX 4.1 | Read and write.                                          |
| KDBX 4.0 | Read. Saving writes KDBX 4.1, with notice in the app.    |
| KDBX 3.x | Read-only, with an explicit upgrade to KDBX 4 available. |

OxideVault checks whether it can preserve the vault contents before allowing edits. When that check fails, the vault opens read-only. The [interoperability tests](docs/agents/testing.md#v020-interoperability-evidence) exercise edits in both directions with KeePassXC, including attachments, history and key files.

## Privacy and security

- **Storage.** Vaults stay in the location you choose. OxideVault has no built-in sync. Other software can copy files from a synced folder.
- **Saving.** OxideVault checks for external edits, writes encrypted data to a temporary file beside the vault, and verifies the bytes before replacing the original. By default it keeps one encrypted backup as `<name>.old.kdbx`.
- **Exposure.** An unlocked vault holds decrypted data in memory. Clipboard managers can retain copied values. CSV exports contain plaintext. Old backups retain the credentials used when they were created.

Read the [threat model](docs/security/threat-model.md) for platform limits and the [security policy](SECURITY.md) for supported releases and private reporting.

## Development

The [contributor guide](CONTRIBUTING.md) covers setup, Rust conventions, tests and review. See the [project blueprint](docs/specs/00-blueprint/blueprint.md) for architecture, [GitHub Issues](https://github.com/rixrix/oxidevault/issues) for public work, [Projects](https://github.com/rixrix/oxidevault/projects) for planning, and the [changelog](CHANGELOG.md) for shipped changes.

Development follows the [AgenticFlowX](https://agenticflowx.github.io/) workflow. The [AI declaration](AI-DECLARATION.md) describes how coding agents contribute.

## Acknowledgements

Thanks to Dominik Reichl and [KeePass](https://keepass.info) for the KDBX format, and to the [KeePassXC](https://keepassxc.org) contributors for their open-source work, which serves as a reference for interoperability.

OxideVault uses the [`keepass` Rust crate](https://github.com/sseemayer/keepass-rs) for vault parsing and encryption. The desktop UI uses [GPUI](https://www.gpui.rs), gpui-component, and [Phosphor icons](https://phosphoricons.com).

## Licence

OxideVault is licensed under the [MIT Licence](LICENSE). Third-party components retain their own licences. See the [third-party notices](THIRD_PARTY_NOTICES.txt), including the Phosphor and Lucide icon licences. Regenerate and review these notices whenever dependencies change.
