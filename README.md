# OxideVault

<p>
  <img src="https://img.shields.io/badge/Rust-2024-B7410E?style=flat&logo=rust&logoColor=white" alt="Rust"/>
  <img src="https://img.shields.io/badge/UI-GPUI-4B5563?style=flat" alt="GPUI"/>
  <img src="https://img.shields.io/badge/vaults-KDBX_4.x-2E7D32?style=flat" alt="KDBX 4.x"/>
  <a href="https://agenticflowx.github.io/"><img src="https://img.shields.io/badge/Built_with-AFX-ea9d34?style=flat" alt="Built with AFX"/></a>
</p>

OxideVault is an independent, open-source password manager written in Rust.

OxideVault supports KeePass 2.x `.kdbx` databases (KDBX 4.x read and write, KDBX 3.x read-only), so you can keep using an existing vault and open it in other KeePass-compatible apps.

> Early development. Try it on a copy of your vault.

## Roadmap

- [x] Unlock with a password, a key file, or both
- [x] Browse, search, create and edit entries; groups, tags, recycle bin, attachments, history
- [x] TOTP codes, password generator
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
cargo test -p oxidevault-core
cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx   # password: ov-fixture-password
scripts/interop-roundtrip.sh                                         # needs keepassxc-cli
scripts/make-dev-app.sh                                              # temporary OxideVault.app on the Desktop
```

## Layout

- `crates/oxidevault-core` — vault core (no UI)
- `crates/oxidevault-app` — GPUI desktop app
- `fixtures/`, `scripts/` — synthetic test vaults, KeePassXC round-trip script
- `docs/` — blueprint, specs, research

## Built with AFX

OxideVault is developed with [AgenticFlowX (AFX)](https://github.com/AgenticFlowX/afx), a spec-driven workflow for AI-assisted development. Specs and decisions live in [`docs/`](docs/), code links back to them with `@see` comments, and agent instructions are in [AGENTS.md](AGENTS.md).

## Compatibility and acknowledgements

OxideVault is written from scratch in Rust. It contains no code or assets from KeePass, KeePassXC or KeePassX.

- The KDBX file format comes from [KeePass](https://keepass.info) by Dominik Reichl.
- [KeePassXC](https://keepassxc.org) is used as the reference for interoperability: OxideVault's test suite checks that vaults it writes open correctly in KeePassXC, and the other way round. Thank you to the KeePassXC team for a well-documented, open implementation.
- Vault parsing and encryption use the [`keepass`](https://github.com/sseemayer/keepass-rs) crate (MIT). The UI uses [GPUI](https://www.gpui.rs) and gpui-component (Apache-2.0) and [Phosphor](https://phosphoricons.com) icons (MIT).

OxideVault is an independent project. It is not affiliated with, endorsed by, or sponsored by the KeePass, KeePassXC or KeePassX projects. Those names belong to their respective owners and are used here only to describe compatibility.

## Licence

[MIT](LICENSE). Third-party components keep their own licences; the Phosphor icon licence is in `crates/oxidevault-app/assets/icons/LICENSE-phosphor`.
