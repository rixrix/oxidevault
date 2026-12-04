# OxideVault — agent instructions

Independent, open-source password manager in Rust + GPUI, compatible with KeePass 2.x (KDBX) vaults. Not affiliated with KeePass or KeePassXC. See `docs/specs/00-blueprint/blueprint.md`.
This file is the single source of agent instructions; `CLAUDE.md` only imports it.

## Rules

- Work on `main`. Don't commit or push unless the owner asks.
- [KeePassXC](https://github.com/keepassxreboot/keepassxc) is a read-only **behaviour reference** (use a local checkout; the reference commit is recorded in `docs/specs/00-blueprint/blueprint.md`). Never copy its code or assets here.
- No home-made crypto. KDBX goes through the `keepass` crate; primitives from RustCrypto.
- Never risk vault data: saves must pass the preservation guard (`crates/oxidevault-core/src/guard.rs`) and the atomic save path. If data can't be kept, refuse to save.
- No secrets in logs, errors, `Debug` output or unencrypted temp files.
- Fixtures are synthetic only (`fixtures/README.md`).
- `oxidevault-core` must not depend on GPUI. GPUI (`gpui-pre`), `gpui-pre-platform` and `gpui-component` stay pinned to exact versions.
- Don't put local paths, usernames or other personal details in committed files.

## Workflow (AFX)

- Work is tracked with [AgenticFlowX](https://github.com/AgenticFlowX/afx). Config: `.afx.yaml`.
- Blueprint: `docs/specs/00-blueprint/blueprint.md`. Sprints live in `docs/specs/900-sprint/<NN>-<slug>/` (sprint format: `<NN>-<slug>.md` + `journal.md`), numbered in order. Research: `docs/research/res-<slug>.md`.
- Code links to requirements with `@see docs/specs/900-sprint/<NN>-<slug>/<NN>-<slug>.md [FR-x] [DES-x]` comments; list IDs explicitly, no ranges.
- Update the sprint journal as you go, and the Build timeline in `docs/specs/00-blueprint/blueprint.md` (start/end UTC per sprint) at each handoff.
- Approval gates (spec → design → tasks) belong to the owner.

## Checks

```bash
cargo test -p oxidevault-core
cargo clippy --workspace --all-targets
scripts/interop-roundtrip.sh      # needs keepassxc-cli
cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx
scripts/make-dev-app.sh            # temporary unsigned OxideVault.app on the Desktop
```
