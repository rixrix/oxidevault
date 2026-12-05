# OxideVault

<p>
  <img src="https://img.shields.io/badge/Rust-2024-B7410E?style=flat&logo=rust&logoColor=white" alt="Rust"/>
  <img src="https://img.shields.io/badge/UI-GPUI-4B5563?style=flat" alt="GPUI"/>
  <img src="https://img.shields.io/badge/vaults-KDBX_4.x-2E7D32?style=flat" alt="KDBX 4.x"/>
  <a href="https://agenticflowx.github.io/"><img src="https://img.shields.io/badge/Built_with-AFX-ea9d34?style=flat" alt="Built with AFX"/></a>
</p>

An independent, open-source password manager for KeePass-compatible vaults (KDBX 4.x), written in Rust with GPUI. [KeePassXC](https://github.com/keepassxreboot/keepassxc) is the behaviour reference; no KeePassXC code is used.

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

## Licence

To be decided.
