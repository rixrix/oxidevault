<p align="center">
  <img src="docs/assets/oxidevault-logo.svg" width="112" height="125" alt="">
</p>

<h1 align="center">OxideVault</h1>

<p align="center">A local-only desktop password manager. Nothing leaves your device, and nothing gets lost on save.</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#no-analytics">No analytics</a> ·
  <a href="#privacy-and-security">Privacy and security</a> ·
  <a href="#vault-compatibility">Vault compatibility</a>
</p>

OxideVault is an open-source password manager built in [Rust](https://rust-lang.org/) with [GPUI](https://gpui.rs/). Open your existing [KDBX](https://keepass.info/help/kb/kdbx.html) vault, the format used by KeePass and compatible apps, and keep using it elsewhere.

> [!IMPORTANT]
> **Early development.** OxideVault has yet to undergo an independent security audit. Start with the sample vault or a copy of your own, and keep a separate backup.

## Quick start

The desktop build targets macOS. With Rust 1.89 or later and the Xcode Command Line Tools installed, run these commands from the repository root to open a disposable copy of the sample vault.

```bash
oxidevault_demo="$(mktemp -d)"
cp fixtures/kdbx/interop-sample.kdbx "$oxidevault_demo/demo.kdbx"
cargo run -p oxidevault-app -- "$oxidevault_demo/demo.kdbx"
```

Unlock the sample with `ov-fixture-password`. To start at the unlock screen and choose a vault, run `cargo run -p oxidevault-app` without a file argument.

## Features

- Create a vault and unlock it with a password, a key file, or both.
- Search and organise entries with groups and tags. Manage custom fields, attachments, entry history, and the recycle bin.
- Generate passwords and passphrases, and view time-based one-time passwords (TOTP).
- Import Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV, or generic CSV. Export entries to plaintext CSV.
- Automatically clear copied secrets from the clipboard and lock the vault after inactivity.

## No analytics

OxideVault collects no analytics or telemetry. We don’t count app launches, track which features you use, or receive reports about your vault activity. This applies to every installation, with nothing to opt out of.

## Privacy and security

OxideVault handles vaults, imports, exports, and app preferences on your device. It works offline and has no online account or built-in cloud sync.

| Safeguard | Behaviour |
| --- | --- |
| Vault encryption | The pinned `keepass` crate handles KDBX encryption, key derivation, and integrity checks. |
| Data preservation | OxideVault checks whether it can round-trip the vault before allowing edits. If the check fails, the vault opens read-only. |
| Verified saves | OxideVault checks for external changes before saving. It writes encrypted bytes to a temporary file beside the vault, flushes and verifies them, then atomically replaces the vault. |
| Local backup | By default, saving keeps one previous encrypted copy beside the vault as `<name>.old.kdbx`. |

See the [threat model](docs/security/threat-model.md) for the limits of clipboard clearing, memory handling, and backups. Report suspected vulnerabilities privately to the repository maintainer.

## Vault compatibility

| Format | Support |
| --- | --- |
| KDBX 4.1 | Read and write. |
| KDBX 4.0 | Read. Saving writes KDBX 4.1, with notice in the app. |
| KDBX 3.x | Read-only, with an explicit upgrade to KDBX 4 available. |

The interoperability suite checks vaults in both directions with KeePassXC. It uses synthetic fixtures to verify edits and check that untouched data is preserved.

## Roadmap

- Security review and parser fuzzing.
- Packaged macOS builds, Touch ID unlock, and auto-type.
- Browser sign-in with passkeys.
- Windows and Linux support.

See the [project blueprint](docs/specs/00-blueprint/blueprint.md) for the development roadmap.

## Development

[`oxidevault-core`](crates/oxidevault-core) handles vault access without a UI dependency. [`oxidevault-app`](crates/oxidevault-app) provides the GPUI desktop interface.

```bash
scripts/check.sh           # Format, lint, and test
scripts/check.sh --interop # Also run the KeePassXC round trip (requires keepassxc-cli)
```

Run `scripts/make-dev-app.sh` to build a temporary, unsigned `OxideVault.app` for local use. The bundle opens a working copy of **Studio** with the demo password `@dminpw`. The footer shows the version and UTC build number. A second demo vault, [Field Notes](fixtures/kdbx/field-notes.kdbx), uses the same password.

## Acknowledgements

Thanks to Dominik Reichl and [KeePass](https://keepass.info) for the KDBX format, and to the [KeePassXC](https://keepassxc.org) contributors for their open-source work, which serves as a reference for interoperability.

OxideVault uses the [`keepass` Rust crate](https://github.com/sseemayer/keepass-rs) for vault parsing and encryption. The desktop UI uses [GPUI](https://www.gpui.rs), gpui-component, and [Phosphor icons](https://phosphoricons.com).

Development follows the [AgenticFlowX](https://agenticflowx.github.io/) workflow and uses AI-assisted tooling under maintainer direction.

## Licence

OxideVault is licensed under the [MIT Licence](LICENSE). Third-party components retain their own licences, including the [Phosphor icons](crates/oxidevault-app/assets/icons/LICENSE-phosphor).
