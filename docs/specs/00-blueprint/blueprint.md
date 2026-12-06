# OxideVault — Product Blueprint

## What it is

OxideVault is an open-source credential manager with a Rust core for local KDBX vaults and a GPUI desktop app.
It opens an existing KDBX vault and keeps it usable in other compatible apps. Vault operations stay on the device. OxideVault works offline and collects no analytics or telemetry.
The desktop app targets macOS, Linux and Windows. See the [development stack](../../../README.md#development-stack) for build requirements and the [release notes](https://github.com/rixrix/oxidevault/releases) for version-specific limitations.

OxideVault is an independent implementation. KeePassXC provides the reference for interoperability.

## Core use cases

1. **Passwords** — unlock a local vault, find a login, copy or edit it, save safely.
2. **TOTP** — show and copy one-time codes stored in the KeePassXC format.
3. **Migration** — inspect an import, see the item types and warnings, choose a destination group, then save or discard the changes.
4. **Multiple vault files** — switch files in one window and resolve pending edits before unlocking the next vault.
5. **Passkeys** — preserve stored passkey attributes when editing a vault.

## Principles

| Principle | What it means in practice |
| --- | --- |
| Preserve vault data | Open read-only when the preservation check detects a mismatch. |
| Interoperate with KeePassXC | Test edits in both directions using the synthetic vault corpus. |
| No home-made crypto | KDBX crypto comes from the `keepass` crate and RustCrypto primitives. |
| Local only | Works offline. No account, no cloud sync, no analytics or telemetry. |
| Limit secret exposure | Keep secrets out of logs and temporary files. Use idle locking and timed clipboard clearing. |
| UI-independent core | `oxidevault-core` has no GPUI dependency and is testable headless. |

## Brand colour

OxideVault's accent is a rust/copper orange.

| Use | Light | Dark |
| --- | --- | --- |
| Primary (buttons, selection, app tile) | `#A9441A` | `#E58A5C` |
| Tint (selected rows, chips) | `#F8E4D8` | `#3B2A20` |
| Link | `#9A3D16` | `#F0A07A` |
| Focus ring | `#C0562A` | `#E58A5C` |

See [theme.rs](../../../crates/oxidevault-app/src/theme.rs) for the palette and the text contrast pairs covered by tests. Warnings stay amber and errors red, so the accent must stay visibly darker and browner than both.

## Scope and decisions

See the [README](../../../README.md) for current features and compatibility. Use [GitHub Issues](https://github.com/rixrix/oxidevault/issues) and [Projects](https://github.com/rixrix/oxidevault/projects) for proposed work and priorities. The [sprint records](../900-sprint/) preserve requirements, decisions and verification evidence. Historical proposals may differ from the current release.

## Verification

The service tests exercise unlock, edit, save and reopen through the same vault API as the desktop app. Headless GPUI tests exercise user actions on the unlock screen, editor, import preview and settings. The cross-application suite exchanges synthetic vaults with KeePassXC and checks group paths, field values, one-time codes, attachments and history after saving. See the [test commands and coverage](../../agents/testing.md).

## Architecture at a glance

The [architecture diagram](../../../README.md#architecture) shows the desktop app available today and the planned browser extension and CLI. A mobile app and agent integration are under consideration.

The GPUI app calls `VaultService` in `oxidevault-core` for unlock, search, edits and saves. The core wraps the `keepass` crate for KDBX parsing and writing. The app handles clipboard access and idle locking.

## Reference

- KeePassXC behaviour reference: [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`.
- KeePassXC used for interop testing: 2.8.0 (Homebrew cask).
- KDBX library review: [research/res-kdbx-library-review.md](../../research/res-kdbx-library-review.md).

## Decisions

- The UI toolkit (`gpui-pre`, `gpui-pre-platform`, `gpui-component`) is a deliberate choice and is treated as trusted; it stays pinned to exact versions.
- KDBX is the vault format.
- OxideVault is released under the MIT licence.
