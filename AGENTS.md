# OxideVault

OxideVault is an open-source, local-only desktop password manager for KeePass-compatible KDBX vaults, built in Rust with GPUI.

## Project layout

[`oxidevault-core`](crates/oxidevault-core/) owns vault operations. [`oxidevault-app`](crates/oxidevault-app/) is the GPUI desktop app and accesses vaults through `VaultService`.

## Build and verification

- Use Cargo and run commands from the root of the active worktree.
- Run `scripts/check.sh` before each commit to check formatting, lint all targets, build API docs, and test both crates. On macOS, `scripts/make-dev-app.sh` builds a temporary unsigned app.

## Security and Git

- Use synthetic vaults for testing. Keep secrets and real vault data out of commits, logs, errors, and unencrypted temporary files. Keep personal details and machine-specific paths out of commits.
- Track work and proposals in GitHub Issues and planning in Projects. Keep public claims tied to observed behavior, with version and platform limits where relevant.
- Make changes in a linked Git worktree. Commit or push only when the maintainer requests that action.

## Task guides

Read the relevant guides before making changes.

| When | Guide |
| --- | --- |
| Changing Rust code, dependencies, or UI | [Architecture and Rust conventions](docs/agents/rust.md) |
| Handling vault data, secrets, or compatibility | [Vault security and compatibility](docs/agents/security.md) |
| Developing locally or verifying changes | [Testing and local development](docs/agents/testing.md) |
| Working with Git | [Git workflow](docs/agents/git.md) |
| Linking issues, requirements or sprint evidence | [Sprints with AgenticFlowX](docs/agents/sprints.md) |
