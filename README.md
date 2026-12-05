# OxideVault

<p>
  <img src="https://img.shields.io/badge/Rust-2024_edition-A9441A?style=flat&logo=rust&logoColor=white" alt="Rust"/>
  <img src="https://img.shields.io/badge/UI-GPUI-A9441A?style=flat" alt="GPUI"/>
  <img src="https://img.shields.io/badge/vaults-KDBX_4.x-A9441A?style=flat" alt="KDBX 4.x"/>
  <a href="https://agenticflowx.github.io/"><img src="https://img.shields.io/badge/Built_with-AgenticFlowX-A9441A?style=flat" alt="Built with AgenticFlowX"/></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-A9441A?style=flat" alt="MIT"/></a>
</p>

OxideVault is an independent, open-source password manager written in Rust.

OxideVault supports KeePass 2.x `.kdbx` databases (KDBX 4.x read and write, KDBX 3.x read-only), so you can keep using an existing vault and open it in other KeePass-compatible apps.

Built with [Rust](https://www.rust-lang.org), [GPUI](https://www.gpui.rs) and [AgenticFlowX](https://github.com/AgenticFlowX/afx).

> Early development. Try it on a copy of your vault.

## Features

- Unlock with a password, a key file, or both
- Browse, search, create and edit entries; groups, tags, recycle bin, attachments, history
- TOTP codes, password generator
- Clipboard auto-clear and idle auto-lock

## Roadmap

- [ ] Passkeys for browser sign-in
- [ ] Touch ID unlock, auto-type
- [ ] Packaged macOS app
- [ ] Windows and Linux

## Safety

- Before allowing any save, OxideVault checks that re-writing your vault keeps everything. If not, the vault opens read-only.
- Saves are atomic and verified; a failed save leaves the original file untouched.
- It won't overwrite a vault that changed on disk since you opened it.

## Build and run

Needs Rust 1.89+ and the Xcode Command Line Tools on macOS (full Xcode isn't required).

```bash
cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx   # password: ov-fixture-password
scripts/check.sh                                                   # format, lint, tests
scripts/check.sh --interop                                         # plus the KeePassXC round trip (needs keepassxc-cli)
scripts/make-dev-app.sh                                            # temporary OxideVault.app on the Desktop
```

## Layout

- `crates/oxidevault-core` — vault core (no UI): unlock, search, edit, safe save, one command interface
- `crates/oxidevault-app` — GPUI desktop app
- `fixtures/`, `scripts/` — synthetic test vaults, quality gate, KeePassXC round-trip script
- `docs/` — blueprint, sprint specs, research

## Compatibility and acknowledgements

OxideVault is written from scratch in Rust. It contains no code or assets from KeePass, KeePassXC or KeePassX.

- The KDBX file format comes from [KeePass](https://keepass.info) by Dominik Reichl.
- [KeePassXC](https://keepassxc.org) is used as the reference for interoperability: OxideVault's test suite checks that vaults it writes open correctly in KeePassXC, and the other way round. Thank you to the KeePassXC team for a well-documented, open implementation.
- Vault parsing and encryption use the [`keepass`](https://github.com/sseemayer/keepass-rs) crate (MIT). The UI uses GPUI and gpui-component (Apache-2.0) and Phosphor icons (MIT).

OxideVault is an independent project. It is not affiliated with, endorsed by, or sponsored by the KeePass, KeePassXC or KeePassX projects. Those names belong to their respective owners and are used here only to describe compatibility.

## Licence

[MIT](LICENSE). Third-party components keep their own licences; the Phosphor icon licence is in `crates/oxidevault-app/assets/icons/LICENSE-phosphor`.

## AI assistance

OxideVault is built with AI assistance, initially with Anthropic's Claude, under the maintainer's direction. Work follows the spec-first [AgenticFlowX](https://github.com/AgenticFlowX/afx) workflow, and every change, whoever or whatever wrote it, has to pass the same tests, lint gate and KeePassXC round-trip checks.
