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
| 01 `vault-first-slice` | Password unlock, browse, search, edit a login, atomic save, lock. Preservation guard. First KeePassXC round trip. | Done — [brief](../900-sprint/01-vault-first-slice/01-vault-first-slice.md) |
| 02 `daily-driver` | Entries, groups, recycle bin, key files, attachments, history, TOTP, three-pane UI, command service, end-to-end tests. | Done — [brief](../900-sprint/02-daily-driver/02-daily-driver.md) |
| 03 `vault-lifecycle` | Create a vault, upgrade KDBX 3.x, change the master key, atomic edits, KDBX 4.0 support, visual identity. | Done; screen review pending — [brief](../900-sprint/03-vault-lifecycle/03-vault-lifecycle.md) |
| 04 `import-and-settings` | Importers (Bitwarden, 1Password, LastPass, CSV), CSV export, vault settings, passphrases, app icon; security hardening (Phase 5). | Built; Phase 4 nearly done, Phase 5 open — [brief](../900-sprint/04-import-and-settings/04-import-and-settings.md) |
| 05 `health-and-reach` | Reports, references, advanced search, reload on change, app settings, more importers. | Draft; scope awaits the owner — [brief](../900-sprint/05-health-and-reach/05-health-and-reach.md) |
| 06 `security-review` | Review of the vault library's cryptographic paths, fuzzing, dependency advisories, macOS hardening. | Draft; scope awaits the owner — [brief](../900-sprint/06-security-review/06-security-review.md) |
| Later | Browser integration and passkey sign-in, command-line tool, merge, signed app with Touch ID and auto-type, Windows and Linux. | Backlog |

### Features

| Area | Have | Next (Sprint 05 draft) | Later |
| --- | --- | --- | --- |
| Vault files | KDBX 4.x read and write, 4.0 saved as 4.1, 3.x read with upgrade, create, re-key, settings | Reload when the file changes | Merge, several vaults at once |
| Safety | Preservation guard, verified atomic save, changed-on-disk refusal, atomic edits | Backup before save, history size limit | File locking |
| Security | No home-made crypto, zeroised secrets, hostile-import limits, strict lints | Tamper tests, wider corpus, weak-setting warnings, threat model (Sprint 04 Phase 5) | Library crypto review, fuzzing, dependency advisories, macOS hardening, professional audit (Sprint 06) |
| Entries | Create, edit, duplicate, move, delete, restore, custom fields, tags, expiry, attachments, history | Field references and placeholders, attachment preview | Templates, favourites, custom icons |
| Unlock | Password, key file, both | App settings for lock and clipboard timeouts | Touch ID, YubiKey |
| One-time codes | Four storage formats, live codes, set and remove | QR display | — |
| Search | Terms, group scope, tags | Advanced syntax | — |
| Import and export | Bitwarden JSON, 1Password 1PUX, LastPass and KeePassXC CSV, generic CSV, CSV export | Chrome, Firefox and Dashlane CSV | Encrypted exports, passkey import, HTML and XML export |
| Reports | — | Health check, statistics, passkeys list | Breach check |
| Passkeys | Storage preserved and marked | — | Browser sign-in |
| App | Three-pane UI, editor, generator with passphrases, rust accent theme, icon | — | Signed package, auto-type, shortcuts editor |

### High-level tasks

1. **Finish Sprint 04**: Phase 4 is done except the remaining screen review and real exports from throwaway accounts. Phase 5 (security hardening that needs no new tooling) is next: tamper tests, backup before save, wider corpus, visible warnings, threat model, crypto checklist.
2. **Owner picks the Sprint 05 scope** from the draft, then the lead writes its design and tasks.
3. **Build Sprint 05**: lead writes spec and stubs; implementation by lower-cost sub-agents; samples and round-trip checks last; one screen review at the end.
4. **Decide on distribution**: a signing identity unlocks Touch ID, auto-type and a packaged app.
5. **Talk to the KeePassXC team** before any browser-integration work.
6. **Decide the Sprint 06 security questions**: fuzzing route, installing an advisory checker, and whether to fork or upstream library fixes.
7. **Push to GitHub** when the owner is ready (remote is configured; nothing is pushed yet).

**Scale**: KeePassXC is about 115,000 lines of its own C++ (GUI 50,500; core, formats, crypto, keys 30,900; browser and passkeys 8,000; CLI 4,800; auto-type 4,600; SSH agent 3,100; sharing 2,700; quick unlock 1,250; Linux secret service 8,100, not needed on macOS). The feature-by-feature gap survey is in the Sprint 05 draft.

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

## Build timeline

The owner is tracking how long the build takes. Times are UTC.
Each sprint records its start when work begins and its end at handoff; per-sprint detail lives in that sprint's `journal.md`.

| Sprint | Start (UTC) | End (UTC) | Elapsed | Notes |
| --- | --- | --- | --- | --- |
| S1 `vault-first-slice` (agent handoff) | 2026-12-04T12:47:06Z ("start the sprint") | 2026-12-04T19:27:00Z | 6 h 40 min wall clock; **~41 min active** (12:47–13:26 and 19:25–19:27). The 359-min gap 13:26–19:25 was an unanswered macOS permission prompt. | Model: Claude Opus 5.5 in Claude Code. Owner's GUI smoke test and approvals not yet included. |
| S2 `daily-driver` (agent handoff) | 2026-12-04T23:13:34Z (planning) | 2026-12-05T00:13:54Z | about 1 h 5 min wall clock, including waits for owner go-aheads | Lead: Claude Fable 5.2, medium effort. Six sub-agent runs: five Sonnet 5.5, one Haiku 5.5. Owner's look at the app not yet included. |
| S3 `vault-lifecycle` (agent handoff) | 2026-12-05T01:21:55Z | 2026-12-05T01:46:20Z | under 1 h wall clock | Lead: Claude Fable 5.2. Three sub-agent runs: two Sonnet 5.5, one Haiku 5.5. Screen review pending. |
| S4 `import-and-settings` | 2026-12-05 (same day as S3) | _Phase 4 open_ | — | Lead: Claude Fable 5.2. Two Sonnet 5.5 sub-agent runs so far; Haiku run and screen review after the usage reset. |

## Reference

- KeePassXC reference: a local checkout of [KeePassXC](https://github.com/keepassxreboot/keepassxc) at commit
  `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (2026-12-02, "Docs: Add note about AutoOpen skipping (#14183)").
- KeePassXC used for interop testing: 2.8.0 (Homebrew cask).
- KDBX library review: [research/res-kdbx-library-review.md](../../research/res-kdbx-library-review.md).

## Decisions

- The UI toolkit (`gpui-pre`, `gpui-pre-platform`, `gpui-component`) is a deliberate choice by the owner and is treated as trusted; it stays pinned to exact versions (2026-12-05).
- There is no native file format and none is planned; KDBX is the only format.

## Open questions

| # | Question | Status |
| --- | --- | --- |
| 1 | Which open-source licence should OxideVault use? | Resolved — MIT (owner, 2026-12-05) |
| 2 | Upstream preservation fixes to `keepass` (unknown XML elements are dropped on read) or maintain a fork? | Open |
| 3 | Code-signing and notarisation identity for macOS distribution. | Open — not needed for S1 |
