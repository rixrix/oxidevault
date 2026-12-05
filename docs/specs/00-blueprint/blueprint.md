# OxideVault — Product Blueprint

## What it is

OxideVault is a local-only, open-source desktop password manager for KeePass-compatible vaults, built in Rust with GPUI.
It opens an existing KDBX vault and keeps it usable in other compatible apps. Vault operations stay on the device: there is no online account, no built-in sync, and no analytics or telemetry.
The desktop build targets macOS first.

It is an independent implementation: KeePassXC serves as the reference for interoperability, and no KeePassXC code or assets are copied into this repository.

## Core use cases

1. **Passwords** — unlock a local vault, find a login, copy or edit it, save safely.
2. **TOTP** — show and copy one-time codes stored in the KeePassXC format.
3. **Passkeys** — register and sign in to websites with passkeys stored in the vault, compatible with KeePassXC's storage.

## Principles

| Principle | What it means in practice |
| --- | --- |
| Never lose vault data | If we can't show a save keeps everything, we don't save. Read-only beats silent loss. |
| Interoperate with KeePassXC | A vault edited here opens in KeePassXC with nothing missing, and vice versa. |
| No home-made crypto | KDBX crypto comes from the `keepass` crate and RustCrypto primitives. |
| Local only | Works offline. No account, no cloud sync, no analytics or telemetry. |
| Secrets stay secret | No secrets in logs, no unencrypted temp files, clipboard auto-clears, auto-lock when idle. |
| UI-independent core | `oxidevault-core` has no GPUI dependency and is testable headless. |

## Brand colour

OxideVault's accent is a rust/copper orange: rust is iron oxide, and no well-known password manager uses the hue (blue, green, red, teal, purple and gold are taken).

| Use | Light | Dark |
| --- | --- | --- |
| Primary (buttons, selection, app tile) | `#A9441A` | `#E58A5C` |
| Tint (selected rows, chips) | `#F8E4D8` | `#3B2A20` |
| Link | `#9A3D16` | `#F0A07A` |
| Focus ring | `#C0562A` | `#E58A5C` |

The values live only in `crates/oxidevault-app/src/theme.rs`, where a unit test holds every text pair to WCAG AA. Warnings stay amber and errors red, so the accent must stay visibly darker and browner than both.

## Phases

| Phase | Goal | Status |
| --- | --- | --- |
| 1. [First slice](../900-sprint/01-vault-first-slice/01-vault-first-slice.md) | Unlock, browse, search, edit a login, atomic save, lock. Preservation guard. First KeePassXC round trip. | Done |
| 2. [Daily driver](../900-sprint/02-daily-driver/02-daily-driver.md) | Entries, groups, recycle bin, key files, attachments, history, one-time codes, three-pane UI. | Done |
| 3. [Vault lifecycle](../900-sprint/03-vault-lifecycle/03-vault-lifecycle.md) | Create a vault, upgrade KDBX 3.x, change the master key, KDBX 4.0 support, visual identity. | Done |
| 4. [Import and settings](../900-sprint/04-import-and-settings/04-import-and-settings.md) | Importers (Bitwarden, 1Password, LastPass, CSV), CSV export, vault settings, passphrases, security hardening. | In progress |
| 5. [Health and reach](../900-sprint/05-health-and-reach/05-health-and-reach.md) | Reports, references, advanced search, reload on change, app settings, more importers. | Planned |
| 6. [Security review](../900-sprint/06-security-review/06-security-review.md) | Review of the vault library's cryptographic paths, fuzzing, dependency advisories, macOS hardening. | Planned |
| Later | Browser integration and passkey sign-in, command-line tool, merge, signed app with Touch ID and auto-type, Windows and Linux. | Backlog |

## Features

| Area | Have | Next | Later |
| --- | --- | --- | --- |
| Vault files | KDBX 4.x read and write, 4.0 saved as 4.1, 3.x read with upgrade, create, re-key, settings | Reload when the file changes | Merge, several vaults at once |
| Safety | Preservation guard, verified atomic save, backup before save, changed-on-disk refusal, atomic edits | History size limit | File locking |
| Security | No home-made crypto, zeroised secrets, hostile-import limits, tamper tests, weak-setting warnings, [threat model](../../security/threat-model.md) | Library crypto review, fuzzing, dependency advisories | macOS hardening, independent security audit |
| Entries | Create, edit, duplicate, move, delete, restore, custom fields, tags, expiry, attachments, history | Field references and placeholders, attachment preview | Templates, favourites, custom icons |
| Unlock | Password, key file, both | App settings for lock and clipboard timeouts | Touch ID, YubiKey |
| One-time codes | Four storage formats, live codes, set and remove | QR display | — |
| Search | Terms, group scope, tags | Advanced syntax | — |
| Import and export | Bitwarden JSON, 1Password 1PUX, LastPass and KeePassXC CSV, generic CSV, CSV export | Chrome, Firefox and Dashlane CSV | Encrypted exports, passkey import, HTML and XML export |
| Reports | — | Health check, statistics, passkeys list | Breach check |
| Passkeys | Storage preserved and marked | — | Browser sign-in |
| App | Three-pane UI, editor, generator with passphrases, rust accent theme, icon | — | Signed package, auto-type, shortcuts editor |

**Compatibility over parity**: OxideVault matches KeePassXC's data behaviour exactly (file format, fields, history, recycle bin, TOTP, passkey storage) and designs its own, simpler UI. Features without an OxideVault screen are preserved untouched in the vault.

Out of scope until explicitly planned: mobile, sync, KDBX 3.x writing.

## Architecture at a glance

```
┌──────────────────────────────┐       ┌───────────────────────────────┐
│ oxidevault-app (GPUI, bin) │──────▶│ oxidevault-core (lib)      │
│ unlock / list / edit / lock  │       │ unlock, search, edit, guard,  │
│ clipboard, idle auto-lock    │       │ atomic save, lock             │
└──────────────────────────────┘       └──────────────┬────────────────┘
                                                      │
                                       ┌──────────────▼────────────────┐
                                       │ keepass 0.18.5 (MIT)          │
                                       │ KDBX parse / save_kdbx4       │
                                       └───────────────────────────────┘
```

## Reference

- KeePassXC behaviour reference: [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`.
- KeePassXC used for interop testing: 2.8.0 (Homebrew cask).
- KDBX library review: [research/res-kdbx-library-review.md](../../research/res-kdbx-library-review.md).

## Decisions

- The UI toolkit (`gpui-pre`, `gpui-pre-platform`, `gpui-component`) is a deliberate choice and is treated as trusted; it stays pinned to exact versions.
- There is no native file format and none is planned; KDBX is the only format.
- OxideVault is released under the MIT licence.
