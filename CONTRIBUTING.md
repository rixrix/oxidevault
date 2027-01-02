# Contributing to OxideVault

We welcome [bug reports and feature requests](README.md#contributing) from everyone. Only collaborators with write access to this repository may submit pull requests. Report suspected vulnerabilities through the [private reporting process](SECURITY.md). Use synthetic data in issues, tests, screenshots and pull requests.

## Set up a checkout

Use stable Rust with Cargo, rustfmt and Clippy. The desktop app also needs native build tools. Install the Xcode Command Line Tools on macOS. The [platform workflow](.github/workflows/platform-builds.yml) lists Linux build packages. Interoperability tests need Python 3 and `keepassxc-cli` from KeePassXC on the path.

Run commands at the repository root. Cargo defaults to the vault core. Select the app explicitly or use `--workspace` for all targets.

Install [ShellCheck](https://www.shellcheck.net/) with your package manager. The checks use [rust-script](https://rust-script.org/) and [rumdl](https://github.com/rvben/rumdl). The commands below match the versions configured in CI.

Prefer Rust scripts for repository automation. Register standalone entry points in `scripts/Cargo.toml` so workspace checks cover them too.

```sh
cargo install --locked rust-script --version '=0.36.0'
cargo install --locked rumdl --version '=0.3.11'
git config --local core.hooksPath .githooks
cargo run --locked -p oxidevault-app
```

The pre-commit hook checks the working tree and leaves the index alone. Review partially staged changes with `git diff --cached`. The commit message hook applies the same [title rules](docs/agents/git.md) as the pull request check. The pre-push hook runs the KeePassXC round trip using Bash, Python 3 and `keepassxc-cli` from your path.

| Command | Purpose |
| --- | --- |
| `scripts/check.rs --quick` | Check Rust formatting, Clippy, shell syntax, ShellCheck, and Markdown lint and formatting |
| `scripts/check.rs` | Also build API documentation with warnings treated as errors and run workspace tests |
| `scripts/check.rs --interop` | Also exercise vault exchange with KeePassXC |
| `scripts/check.rs --interop-only` | Run only the KeePassXC round trip |
| `cargo fmt --all` and `rumdl fmt .` | Apply Rust and Markdown formatting locally. Review the diff before staging. |

The Rust scripts are also Cargo workspace targets, so formatting, Clippy and tests cover the tooling. On systems without executable shebang support, invoke scripts with `rust-script scripts/check.rs`.

## VS Code

Open the repository folder and select **Extensions → Show Recommended Extensions**. Install rust-analyzer for Rust, CodeLLDB for debugging, rumdl for Markdown and ShellCheck for shell diagnostics. The TOML and GitHub Actions extensions provide configuration editing support. Make sure the terminal tools are on the editor's path.

Saving Rust runs rustfmt and requests Clippy diagnostics. Saving Markdown formats and lints the file. ShellCheck reports shell problems on save. Press **F5** to build and debug the desktop app at the unlock screen, or select the attach configuration for a running instance. Use synthetic vaults because a debugger can expose decrypted values. **Tasks → Run Task** lists verification commands. Open each worktree in its own window to target its checkout.

## Plan the change

Track public bugs, tasks and proposals in [GitHub Issues](https://github.com/rixrix/oxidevault/issues). Use [GitHub Projects](https://github.com/rixrix/oxidevault/projects) for priority and scheduling. Include the intended outcome and the platforms affected. Discuss changes to the file format, dependencies or security boundaries with the maintainer before implementation. Find the relevant [feature specification and design](docs/specs/README.md). Cite the requirement and design IDs in the change description.

## Keep the feature documents current

Follow the [reference guide](docs/agents/sprints.md). Update affected behaviour, design, code and tests together. Put source references in file headers and at the functions or tests the design names. Keep the links valid through renames. Leave the feature task files empty and track work in GitHub Issues.

Run `rust-script scripts/check-specs.rs` from the repository root to check paths and IDs. Check that each linked requirement describes the code and that the design points back to the right implementation and test. A valid ID alone cannot establish that a feature works.

## Write and review the change

- Keep the patch focused. Follow the [Rust conventions](docs/agents/rust.md) and use the existing vault service. The core owns KDBX operations. The GPUI app owns presentation.
- Add a regression test for a bug when existing coverage misses it. For behavior changes, cover the expected result and relevant failure paths. Use the [testing guide](docs/agents/testing.md) to choose the smallest test that proves the change.
- Review the [security checklist](docs/security/crypto-checklist.md) for keys, secrets, parsing, saving or dependency updates. Update the [threat model](docs/security/threat-model.md) when a protection or assumption changes.
- Use an imperative Conventional Commits title of at most 72 characters. Omit the commit body and trailers. Put rationale and verification evidence in the pull request.

## Before submitting

Every pull request must link an existing GitHub issue in its description, including small fixes and documentation changes. If no issue covers the change, open one first. Use `Refs #123` for partial work and `Closes #123` when the change completes the issue.

Run `scripts/check.rs` before each commit. Run `scripts/check.rs --interop` for changes that write vault data. Describe the user-visible effect and list the platforms and checks run. Identify skipped checks and remaining risks. Include a synthetic example for compatibility changes and a screenshot for visual changes when it helps review.

For dependency changes, explain why the dependency is needed, review the lockfile diff and licence, and refresh the [third-party notices](THIRD_PARTY_NOTICES.txt) as needed. For user-visible changes, update the relevant documentation.
