<p align="center">
  <img src="docs/assets/oxidevault-logo.svg" width="112" height="125" alt="">
</p>

<h1 align="center">OxideVault</h1>

<p align="center">A local-only desktop password manager. Nothing leaves your device, and nothing gets lost on save.</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#features">Features</a> ·
  <a href="#no-analytics">No analytics</a> ·
  <a href="#privacy-and-security">Privacy and security</a> ·
  <a href="#vault-compatibility">Vault compatibility</a> ·
  <a href="#end-to-end-checks">End-to-end checks</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

OxideVault is an open-source password manager built in [Rust](https://rust-lang.org/) with [GPUI](https://gpui.rs/). Open your existing [KDBX](https://keepass.info/help/kb/kdbx.html) vault, the format used by KeePass and compatible apps, and keep using it elsewhere.

![The Studio demo vault in OxideVault, with groups on the left and the Letterpress calendar login selected.](docs/assets/vault-view.png)

- **Keep your vault intact.** If saving could lose data, OxideVault opens the file read-only.
- **Keep using other apps.** Our tests save in OxideVault and reopen in KeePassXC, then edit in KeePassXC and reopen in OxideVault.
- **Work offline.** You can use every vault feature without an account, cloud sync or telemetry.

> [!IMPORTANT]
> **Early development.** OxideVault has yet to undergo an independent security audit. Start with the sample vault or a copy of your own, and keep a separate backup.

## Platform status

| Platform             | Build                        | Desktop testing                              |
| -------------------- | ---------------------------- | -------------------------------------------- |
| macOS, Apple Silicon | Release archive              | Tested with the Studio fixture and KeePassXC |
| macOS, Intel         | Release archive              | Native desktop testing pending               |
| Linux, x86-64        | Experimental release archive | Desktop testing pending                      |
| Windows, x86-64      | Experimental release archive | Desktop testing pending                      |

Linux and Windows have passed native vault-core tests and release compilation. Their desktop workflows and packaging need further testing. Windows directory-entry durability after a crash needs review. All release builds are unsigned. Linux requires a compatible X11 or Wayland desktop and Vulkan graphics support.

## Quick start

Download the macOS app for Apple Silicon or Intel from the [latest release](https://github.com/rixrix/oxidevault/releases/latest), unzip it, and move OxideVault to Applications. The app is **unsigned and not notarized**. macOS may block the first launch. Open System Settings → Privacy & Security and choose **Open Anyway** after attempting to open it.

To build from source on macOS, install the current stable Rust toolchain and the Xcode Command Line Tools, then run these commands to open a disposable copy of the Studio demo vault. The desktop build has been tested with Rust 1.100.1.

```bash
git clone --branch v0.2.0 https://github.com/rixrix/oxidevault.git
cd oxidevault
oxidevault_demo="$(mktemp -d)"
cp fixtures/kdbx/studio.kdbx "$oxidevault_demo/studio.kdbx"
cargo run --locked -p oxidevault-app -- "$oxidevault_demo/studio.kdbx"
```

Unlock Studio with `@dminpw`. To start at the unlock screen and choose your own vault, run `cargo run -p oxidevault-app` without a file argument.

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

## No analytics

OxideVault collects no analytics or telemetry. We don’t count app launches, track which features you use, or receive reports about your vault activity. This applies to every installation, with nothing to opt out of.

## Privacy and security

OxideVault handles vaults, imports, exports, and app preferences on your device. It works offline and has no online account or built-in cloud sync.

| Safeguard         | Behaviour                                                                                                                                                                            |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Vault encryption  | The pinned `keepass` crate handles KDBX encryption, key derivation, and integrity checks.                                                                                            |
| Data preservation | OxideVault checks whether it can round-trip the vault before allowing edits. If the check fails, the vault opens read-only.                                                          |
| Verified saves    | OxideVault checks for external changes before saving. It writes encrypted bytes to a temporary file beside the vault, flushes and verifies them, then atomically replaces the vault. |
| Local backup      | By default, saving keeps one previous encrypted copy beside the vault as `<name>.old.kdbx`.                                                                                          |

Read about the limits of clipboard clearing, memory handling, and backups in the [threat model](docs/security/threat-model.md). To report a suspected vulnerability privately, see the [security reporting guide](SECURITY.md).

## Vault compatibility

| Format   | Support                                                  |
| -------- | -------------------------------------------------------- |
| KDBX 4.1 | Read and write.                                          |
| KDBX 4.0 | Read. Saving writes KDBX 4.1, with notice in the app.    |
| KDBX 3.x | Read-only, with an explicit upgrade to KDBX 4 available. |

### End-to-end checks

The Apple Silicon macOS qualification passed **327 interoperability checks** with KeePassXC 2.8.0 and 299 Rust and headless UI tests. The suite edits KDBX files with the OxideVault core and `keepassxc-cli` using synthetic data. Run `scripts/check.sh --interop` to repeat it.

| Workflow            | What the suite verifies                                                                                                                                                                                                                                                                                                 |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Open, edit and save | Each app reopens the other's edits. The corpus covers AES, ChaCha20 and Twofish. Untouched entries retain their contents, and a failed save leaves the original vault intact.                                                                                                                                           |
| Unlock and upgrade  | Passwords, key files and combined credentials work across apps. A KDBX 3.1 upgrade preserves entries and attachment bytes.                                                                                                                                                                                              |
| Entry data          | Groups, protected custom fields, tags, the recycle bin, four TOTP formats, Unicode text and an 8 MiB binary attachment survive the relevant round trips.                                                                                                                                                                |
| Import and export   | KeePassXC reads the vaults created from sample exports. Checks cover empty groups, additional URLs, protected custom fields with colliding names and the archive marker. A KeePassXC-generated CSV round trip compares supported fields, including nested groups, built-in icons, timestamps, multiline notes and TOTP. |

In a separate macOS app check, the import preview showed five entries across four item types and flagged an unsupported item. After saving and locking the vault, KeePassXC reopened it. The optional core tests also passed for live TOTP comparison, search over 5,000 entries and fixture preservation diagnostics.

## Roadmap

A browser extension and auto-type are planned. Release builds are currently unsigned.

| Stage           | Focus                                                                                                           |
| --------------- | --------------------------------------------------------------------------------------------------------------- |
| Next            | Vault health reports, advanced search, more import formats, and reloading a vault after another app changes it. |
| Security review | Review the vault library's cryptographic code, fuzz file parsers, and harden the macOS build.                   |
| Later           | Signed macOS downloads, Touch ID, auto-type, and browser sign-in with passkeys.                                 |

See the [project blueprint](docs/specs/00-blueprint/blueprint.md) for the development roadmap.

## Development

[`oxidevault-core`](crates/oxidevault-core) handles vault access without a UI dependency. [`oxidevault-app`](crates/oxidevault-app) provides the GPUI desktop interface.

```bash
scripts/check.sh           # Format, lint, and test
scripts/check.sh --interop # Also run the KeePassXC round trip (requires keepassxc-cli)
```

Run `scripts/make-dev-app.sh` to build a temporary, unsigned `OxideVault.app` for local use. The bundle opens a working copy of **Studio** with the demo password `@dminpw`. The footer shows the version and UTC build number. A second demo vault, [Field Notes](fixtures/kdbx/field-notes.kdbx), uses the same password.

Development follows the [AgenticFlowX](https://agenticflowx.github.io/) workflow. See the [AI declaration](AI-DECLARATION.md) for how the project uses AI during development.

## Acknowledgements

Thanks to Dominik Reichl and [KeePass](https://keepass.info) for the KDBX format, and to the [KeePassXC](https://keepassxc.org) contributors for their open-source work, which serves as a reference for interoperability.

OxideVault uses the [`keepass` Rust crate](https://github.com/sseemayer/keepass-rs) for vault parsing and encryption. The desktop UI uses [GPUI](https://www.gpui.rs), gpui-component, and [Phosphor icons](https://phosphoricons.com).

## Licence

OxideVault is licensed under the [MIT Licence](LICENSE). Third-party components retain their own licences. See the [third-party notices](THIRD_PARTY_NOTICES.txt), including the Phosphor and Lucide icon licences. Regenerate and review these notices whenever dependencies change.
