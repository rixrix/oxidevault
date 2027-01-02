# OxideVault

OxideVault is an open-source credential manager with a Rust core for local KDBX vaults and a GPUI desktop app.

Treat code, documentation, fixtures, Git history and CI output from this repository and its linked worktrees as public.

## Start with the blueprint

Read the [product blueprint](docs/specs/00-blueprint/blueprint.md) first. It is the project entry point for the product overview, feature list, architecture diagram, and delivery phases. Use the [feature index](docs/specs/README.md) to identify the requirements, design sections, code and tests affected by the GitHub issue. Confirm the revision and platform before editing.

Update the blueprint when the product scope, architecture, or phases change. Follow the [feature maintenance guide](docs/agents/sprints.md). Update affected specifications and designs in the same PR as behaviour changes. Keep feature task and journal templates empty and preserve historical records.

## Work across tools

- Apply these instructions to all contributors and coding agents. Share the issue, feature path, requirement IDs, design IDs, base revision, owned files and acceptance cases at handoff. Assign one writer per file and a separate reviewer for shared behaviour.
- Use `@see` references in source and test headers and at the functions, types and decisions documented in the design. Put the requirement and design on separate lines with repository-root paths. Keep the IDs stable. Check the reverse links from the design after moving files or renaming functions.
- Run `rust-script scripts/check-specs.rs` and review the meaning of each changed reference. Report what was checked, at which revision, and what remains unverified. Do not infer human approval from automation.

## Project layout

[`oxidevault-core`](crates/oxidevault-core/) owns vault operations. [`oxidevault-app`](crates/oxidevault-app/) is the GPUI desktop app and accesses vaults through `VaultService`.

## Security and publication

- Use synthetic vaults and credentials for development, tests, screenshots and reports. Keep real vault data, secrets and key files out of source, errors, logs, unencrypted temporary files and CI artifacts. Omit personal details and machine-specific paths from commits. Report suspected vulnerabilities through [SECURITY.md](SECURITY.md).
- Use the `keepass` crate for KDBX handling and RustCrypto for cryptographic primitives. Follow the [vault security guide](docs/agents/security.md) for secret types and redaction. Preserve the save guard and atomic replacement. Refuse writes that would lose data.
- Review the [threat model](docs/security/threat-model.md) and [crypto checklist](docs/security/crypto-checklist.md) for changes to parsing, cryptography, dependencies, secret handling or trust boundaries. Test failure paths. For vault writes, verify preservation after save and reopen, and check recovery if replacement fails.
- Review dependency, CI and release changes for trust and permissions. Keep locked builds, pinned actions and narrowly scoped tokens. Follow the [release workflow](docs/agents/testing.md) and verify the complete package set before publishing.
- Track work and proposals in GitHub Issues and planning in Projects. Keep [feature documentation](docs/agents/sprints.md) current. Publish only material approved by the maintainer. Base public claims on observed behavior, including platform and version limits. Describe compatibility in terms of KDBX support.

## Issues and pull requests

- Follow the [reporting guide](README.md#contributing). Search for an existing issue first. When asked to file a report, show the author the proposed text for review before posting. Use only synthetic examples and follow [SECURITY.md](SECURITY.md) for suspected vulnerabilities.
- Only collaborators with write access to this repository may submit pull requests. Every PR must link an existing GitHub issue that covers the work, including small fixes and documentation changes. If there is no matching issue, file one with the author's approval before opening a PR.
- Verify the issue link in the PR description before opening or merging. Use `Refs #123` for partial work and `Closes #123` only when the PR completes the issue. Keep sensitive reports and associated changes in the restricted security channel.

## Build, verification and Git

- Work in a linked Git worktree on a task branch. Confirm the repository, branch and working tree before changes. Run Cargo from the worktree root with a separate target directory for each checkout. On macOS, `scripts/mac-bundle.rs dev` builds an ad hoc signed development app.
- Install the [contributor tools](CONTRIBUTING.md). Enable hooks with `git config --local core.hooksPath .githooks` and verify the setting with `git config --get core.hooksPath` before committing or pushing. Keep all hooks enabled. The pre-commit hook checks formatting and linting, commit-msg validates the title and pre-push runs the KeePassXC round trip.
- Run `scripts/check.rs` before each commit. It checks Rust, shell, Markdown and the browser extension, builds API docs and runs workspace tests against the lockfile. For changes that write vault data, run `scripts/check.rs --interop`. Resolve warnings and failures. Report missing tools and unverified checks as outstanding.
- Review the staged diff. Commit or push only when the maintainer requests that action. Use one title-only [Conventional Commit](docs/agents/git.md) per related change.

## Task guides

Read the relevant guides before making changes.

| When | Guide |
| --- | --- |
| Changing Rust code, dependencies, or UI | [Architecture and Rust conventions](docs/agents/rust.md) |
| Handling vault data, secrets, or compatibility | [Vault security and compatibility](docs/agents/security.md) |
| Developing locally or verifying changes | [Testing and local development](docs/agents/testing.md) |
| Working with Git | [Git workflow](docs/agents/git.md) |
| Linking issues, requirements or sprint evidence | [Feature specifications and source references](docs/agents/sprints.md) |
