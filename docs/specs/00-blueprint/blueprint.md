# OxideVault — Product Blueprint

> Status: Draft, awaiting owner approval. Sprint 1 work started on the owner's go-ahead ("start the sprint");
> anything the owner changes here flows into the sprint brief.

## What it is

OxideVault is an independent, open-source desktop password manager written in Rust with the GPUI UI framework.
It reads and writes local KeePass-compatible vaults (KDBX 4.x) and treats KeePassXC as the behaviour reference.
macOS comes first.

It is an independent implementation: KeePassXC source is read to understand behaviour and file conventions, but no KeePassXC code or assets are copied into this repository.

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
| Secrets stay secret | No secrets in logs, no unencrypted temp files, clipboard auto-clears, auto-lock when idle. |
| UI-independent core | `oxidevault-core` has no GPUI dependency and is testable headless. |
| Honest verification | Each sprint states what was actually run versus what still needs a human. |

## Brand colour

OxideVault's accent is a rust/copper orange: rust is iron oxide, and no well-known password manager uses the hue (blue, green, red, teal, purple and gold are taken).

| Use | Light | Dark |
| --- | --- | --- |
| Primary (buttons, selection, app tile) | `#A9441A` | `#E58A5C` |
| Tint (selected rows, chips) | `#F8E4D8` | `#3B2A20` |
| Link | `#9A3D16` | `#F0A07A` |
| Focus ring | `#C0562A` | `#E58A5C` |

The values live only in `crates/oxidevault-app/src/theme.rs`, where a unit test holds every text pair to WCAG AA. Warnings stay amber and errors red, so the accent must stay visibly darker and browner than both.

## Roadmap

| Sprint | Goal | Status |
| --- | --- | --- |
| S1 `vault-first-slice` | Password unlock, browse, search, edit one login, atomic save, lock, reopen. Preservation guard. KeePassXC round-trip. | Committed — [sprint brief](../900-sprint/01-vault-first-slice/01-vault-first-slice.md) |
| S2 `daily-driver` | Full entry and group management, recycle bin, key files, attachments, history, TOTP, simple three-pane UI, command/event service (extension seam), end-to-end tests. | Built, awaiting owner sign-off — [sprint brief](../900-sprint/02-daily-driver/02-daily-driver.md) |
| S3 `vault-lifecycle` | Create a vault, upgrade KDBX 3.x, change the master key, atomic edits, visual identity. | Built — [sprint brief](../900-sprint/03-vault-lifecycle/03-vault-lifecycle.md) |
| Next: browser and passkeys | Browser bridge speaking the KeePassXC-Browser protocol; passkey registration and sign-in proven on a throwaway account in both apps. | Planned — [plan](../../research/res-totp-and-passkeys.md) |
| S4 convenience | Touch ID unlock, auto-type, password generator polish, health reports. | Planned |
| S5 data in and out | Import/export, command-line tool, vault merge, database settings. | Planned |
| S6 distribution | SSH agent, vault sharing (KeeShare), signed and packaged macOS app. | Planned |
| Later | Windows and Linux; loadable plugins. | Backlog |

**Scale**: KeePassXC is about 115,000 lines of its own C++ (GUI 50,500; core, formats, crypto, keys 30,900; browser and passkeys 8,000; CLI 4,800; auto-type 4,600; SSH agent 3,100; sharing 2,700; quick unlock 1,250; Linux secret service 8,100, not needed on macOS).

**Compatibility over parity**: OxideVault matches KeePassXC's data behaviour exactly (file format, fields, history, recycle bin, TOTP, passkey storage, browser protocol) and designs its own, simpler UI. Features without a OxideVault screen are preserved untouched in the vault.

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

## Build timeline

The owner is tracking how long the build takes. Times are UTC.
Each sprint records its start when work begins and its end at handoff; per-sprint detail lives in that sprint's `journal.md`.

| Sprint | Start (UTC) | End (UTC) | Elapsed | Notes |
| --- | --- | --- | --- | --- |
| S1 `vault-first-slice` (agent handoff) | 2026-12-04T12:47:06Z ("start the sprint") | 2026-12-04T19:27:00Z | 6 h 40 min wall clock; **~41 min active** (12:47–13:26 and 19:25–19:27). The 359-min gap 13:26–19:25 was an unanswered macOS permission prompt. | Model: Claude Opus 5.5 in Claude Code. Owner's GUI smoke test and approvals not yet included. |
| S2 `daily-driver` (agent handoff) | 2026-12-04T23:13:34Z (planning) | 2026-12-05T00:13:54Z | about 1 h 5 min wall clock, including waits for owner go-aheads | Lead: Claude Fable 5.2, medium effort. Six sub-agent runs: five Sonnet 5.5, one Haiku 5.5. Owner's look at the app not yet included. |
| S3 `vault-lifecycle` (agent handoff) | 2026-12-05T01:21:55Z | 2026-12-05T01:46:20Z | under 1 h wall clock | Lead: Claude Fable 5.2. Three sub-agent runs: two Sonnet 5.5, one Haiku 5.5. Screen review pending. |

## Reference

- KeePassXC reference: a local checkout of [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit
  `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (2026-12-02, "Docs: Add note about AutoOpen skipping (#14183)").
- KeePassXC used for interop testing: 2.8.0 (Homebrew cask).
- KDBX library review: [research/res-kdbx-library-review.md](../../research/res-kdbx-library-review.md).

## Open questions

| # | Question | Status |
| --- | --- | --- |
| 1 | Which open-source licence should OxideVault use? | Resolved — MIT (owner, 2026-12-05) |
| 2 | Upstream preservation fixes to `keepass` (unknown XML elements are dropped on read) or maintain a fork? | Open |
| 3 | Code-signing and notarisation identity for macOS distribution. | Open — not needed for S1 |
