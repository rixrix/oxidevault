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

## Roadmap

| Sprint | Goal | Status |
| --- | --- | --- |
| S1 `vault-first-slice` | Password unlock, browse, search, edit one login, atomic save, lock, reopen. Preservation guard. KeePassXC round-trip. | Active — [sprint brief](specs/vault-first-slice/vault-first-slice.md) |
| S2 `totp` | Read KeePassXC `otp` / legacy `TOTP Seed` attributes, show live codes, copy code, then edit/add TOTP. | Planned — [plan](research/res-totp-and-passkeys.md) |
| S3 `passkeys-proof` | Prove browser registration and sign-in on a throwaway account with a passkey stored in the vault, usable by both apps. | Planned — [plan](research/res-totp-and-passkeys.md) |
| Later | Key files, YubiKey challenge-response, new entry/group, password generator, history UI, Touch ID quick unlock, auto-type. | Backlog |

Out of scope until explicitly planned: mobile, sync, Windows/Linux packaging, KDBX 3.x writing, full KeePassXC parity.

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

## Reference

- KeePassXC reference: a local checkout of [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit
  `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (2026-12-02, "Docs: Add note about AutoOpen skipping (#14183)").
- KeePassXC used for interop testing: 2.8.0 (Homebrew cask).
- KDBX library review: [research/res-kdbx-library-review.md](research/res-kdbx-library-review.md).

## Open questions

| # | Question | Status |
| --- | --- | --- |
| 1 | Which open-source licence should OxideVault use? KeePassXC is GPL, but we copy no code; `keepass` is MIT and GPUI is Apache-2.0. | Open — owner decision |
| 2 | Upstream preservation fixes to `keepass` (unknown XML elements are dropped on read) or maintain a fork? | Open |
| 3 | Code-signing and notarisation identity for macOS distribution. | Open — not needed for S1 |
