# OxideVault

OxideVault is an open-source, local-only desktop password manager for KeePass-compatible KDBX vaults, built in Rust with GPUI.

- Use Cargo. Run `scripts/check.sh` for full workspace verification before each commit. On macOS, `scripts/make-dev-app.sh` builds a temporary unsigned app.
- Keep vault data, secrets, personal details, and machine-specific paths out of commits. Use synthetic vaults for testing.
- Make changes in a linked Git worktree. Commit or push only when the maintainer requests that action.

Read the guide that applies to your task.

| When | Guide |
| --- | --- |
| Changing Rust code, dependencies, or UI | [Rust and GPUI](docs/agents/rust.md) |
| Handling vault data, secrets, or compatibility | [Vault security and compatibility](docs/agents/security.md) |
| Developing locally or verifying changes | [Testing and local development](docs/agents/testing.md) |
| Working with Git | [Git workflow](docs/agents/git.md) |
| Planning or implementing a sprint | [Sprints with AgenticFlowX](docs/agents/sprints.md) |
