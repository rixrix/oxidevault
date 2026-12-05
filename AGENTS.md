# OxideVault — agent instructions

Local-only, open-source desktop password manager for KeePass-compatible (KDBX) vaults, built in Rust with GPUI. Not affiliated with KeePass or KeePassXC. See `docs/specs/00-blueprint/blueprint.md`.
This file is the single source of agent instructions; `CLAUDE.md` only imports it.

## Workspace boundary

- This checkout is the public project root. Its parent is a private workspace, and the parent's `docs/` is a separate private Git repository.
- Draft internal documents, sprint plans, research and other private working material in the private workspace first. Copy or adapt material into this checkout only when the maintainer authorizes publication, after checking it for private details.
- Keep private workspace content, secrets, local paths and personal details out of this repository and its remote. Check the correct repository and its status before staging, committing or pushing.

## Project rules

- Work on `main`. Don't commit or push unless the maintainer asks.
- [KeePassXC](https://github.com/keepassxreboot/keepassxc) is a read-only **behaviour reference** for compatibility (use a local checkout; the reference commit is recorded in `docs/specs/00-blueprint/blueprint.md`). Never copy its code or assets here. Describe the relationship as compatibility only, never as a port, rewrite or derivative.
- No home-made crypto. KDBX goes through the `keepass` crate; primitives from RustCrypto.
- Never risk vault data: saves must pass the preservation guard (`crates/oxidevault-core/src/guard.rs`) and the atomic save path. If data can't be kept, refuse to save.
- No secrets in logs, errors, `Debug` output or unencrypted temp files.
- Any change that touches keys, saving, parsing or a dependency version is checked against `docs/security/crypto-checklist.md`; the threat model is `docs/security/threat-model.md`.
- Fixtures are synthetic only (`fixtures/README.md`).
- `oxidevault-core` must not depend on GPUI, and `oxidevault-app` must not depend on the `keepass` crate: all vault access goes through `VaultService`. GPUI (`gpui-pre`), `gpui-pre-platform` and `gpui-component` stay pinned to exact versions.
- Don't put local paths, usernames or other personal details in committed files.
- Colours come from `crates/oxidevault-app/src/theme.rs` only (accent: rust/copper, see the blueprint's Brand colour). No colour literals in views, and every new pair goes into the contrast test.

## Quality gate

`scripts/check.sh` must pass before every commit: `cargo fmt --check`, `cargo clippy` with warnings as errors, and all tests. The pre-commit hook (`git config core.hooksPath .githooks`) runs the format and lint part. Run `scripts/check.sh --interop` after any change that writes vault data.

- Lints live in the root `Cargo.toml` under `[workspace.lints]`; every crate inherits them. Don't weaken them to get a change through.
- `#[allow(...)]` needs a one-line reason next to it and the narrowest possible scope. Never `#![allow]` a whole crate or module for convenience.
- New dependencies need a reason, a permissive licence, and the maintainer's agreement.

## Rust practices

- **Imports**: one `use` block per file in three groups separated by a blank line, in this order: `std`, external crates, then `crate::`/`super::`. rustfmt sorts within each group. Import names explicitly: no glob imports (`use foo::*`), except `use super::*` in a test module and the crate-root re-export, and no unused imports.
- **Errors**: return `Result` with the crate's `thiserror` types. No `unwrap()`, `expect()` or `panic!` in non-test code, except where an invariant is proven on the same lines and the comment says why. Error messages never contain field values.
- **Ownership**: borrow by default (`&str`, `&[T]`, `&T`); take ownership only when the function keeps the value. Don't `clone()` to quiet the borrow checker without understanding why it's needed.
- **Types over comments**: make invalid states unrepresentable (enums, newtypes such as `EntryId`, `SecretString`) instead of documenting rules callers must remember.
- **Secrets**: hold them in `SecretString`/`Zeroizing`, never in a plain `String` that outlives the call, and give types that contain them a redacting `Debug`.
- **No `unsafe`** (forbidden by lint), no `todo!`/`unimplemented!`/`dbg!`, no `println!`/`eprintln!` in library code.
- **Functions and modules**: small and single-purpose; one module per area with the narrowest visibility that works (`pub(crate)` before `pub`). No dead code, no commented-out code, no speculative abstractions.
- **Tests**: every behaviour change comes with a test at the lowest level that can prove it (unit → service → UI → KeePassXC round trip). Tests assert outcomes, use the synthetic fixtures, and never depend on timing or the real clock.
- **Docs**: public items and modules have a doc comment saying what they are for; comments explain why, not what.

## Commits

- One line only: a Conventional Commits title (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `style:`, `chore:`), imperative, under about 72 characters. No body and no trailers.
- Group related files into one commit and unrelated changes into separate commits (for example: code with its tests; docs on their own; formatting on its own).
- The old project name and any wording that implies derivation from another project must not appear in commit messages or files.

## Workflow (AFX)

- Work is tracked with [AgenticFlowX](https://github.com/AgenticFlowX/afx). Config: `.afx.yaml`.
- Blueprint: `docs/specs/00-blueprint/blueprint.md`. Sprints live in `docs/specs/900-sprint/<NN>-<slug>/` (sprint format: `<NN>-<slug>.md` + `journal.md`), numbered in order. Research: `docs/research/res-<slug>.md`.
- Code links to requirements with `@see docs/specs/900-sprint/<NN>-<slug>/<NN>-<slug>.md [FR-x] [DES-x]` comments; list IDs explicitly, no ranges.
- Update the sprint journal as you go. The blueprint stays high level (what the product is, features, phases): no status notes, timings or to-do lists there.
- Approval gates (spec → design → tasks) belong to the maintainer.

## Commands

```bash
scripts/check.sh                   # format, lint, tests
scripts/check.sh --interop         # plus the KeePassXC round trip (needs keepassxc-cli)
cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx
scripts/make-dev-app.sh            # temporary unsigned OxideVault.app on the Desktop
```
