# OxideVault

OxideVault is an open-source credential manager with a Rust core for local KDBX vaults and a GPUI desktop app.

## Start with the blueprint

Read the [product blueprint](docs/specs/00-blueprint/blueprint.md) first. It is the project entry point for the product overview, feature list, architecture diagram, and delivery phases. When planning work, list the relevant phases in order, identify the current phase, and link its sprint or issue.

Update the blueprint when the product scope, architecture, or phases change. Keep task checklists in sprint records, decision rationale in ADRs, and test evidence in sprint journals.

## Project layout

[`oxidevault-core`](crates/oxidevault-core/) owns vault operations. [`oxidevault-app`](crates/oxidevault-app/) is the GPUI desktop app and accesses vaults through `VaultService`.

## Build and verification

- Use Cargo and run commands from the root of the active worktree.
- Install the [contributor tools](CONTRIBUTING.md) and run `scripts/check.rs` before each commit. It checks Rust, shell and Markdown, builds API docs and runs workspace tests. On macOS, `scripts/mac-bundle.rs dev` builds a temporary unsigned app.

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
