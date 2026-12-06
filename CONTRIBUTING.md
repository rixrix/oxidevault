# Contributing to OxideVault

Report suspected vulnerabilities through the [private reporting process](SECURITY.md). Use synthetic data in issues, tests, screenshots and pull requests.

## Set up a checkout

Use stable Rust with Cargo, rustfmt and Clippy. The desktop app also needs native build tools. On macOS install the Xcode Command Line Tools. The [platform workflow](.github/workflows/platform-builds.yml) lists Linux build packages. Interoperability tests need Python 3 and `keepassxc-cli` from KeePassXC on the path.

Run commands at the root of your working branch. Cargo defaults to the vault core. Select the app explicitly or use `--workspace` for both crates.

```sh
cargo run --locked -p oxidevault-app
scripts/check.sh --quick
scripts/check.sh
scripts/check.sh --interop
```

The quick check covers formatting and linting. The full check also builds API documentation with warnings treated as errors and runs workspace tests. The interoperability check adds a round trip through KeePassXC. An optional pre-commit hook runs the quick check. Enable it with `git config core.hooksPath .githooks`.

## Plan the change

Track public bugs, tasks and proposals in [GitHub Issues](https://github.com/rixrix/oxidevault/issues). Use [GitHub Projects](https://github.com/rixrix/oxidevault/projects) for priority and scheduling. Include the intended outcome and the platforms affected. Discuss changes to the file format, dependencies or security boundaries with the maintainer before implementation. For planned features, link the relevant [specification](docs/specs/) and requirement IDs.

## Write and review the change

- Keep the patch focused. Follow the [Rust conventions](docs/agents/rust.md) and use the existing vault service. The core owns KDBX operations. The GPUI app owns presentation.
- Add a regression test for a bug when existing coverage misses it. For behavior changes, cover the expected result and relevant failure paths. Use the [testing guide](docs/agents/testing.md) to choose the smallest test that proves the change.
- Review the [security checklist](docs/security/crypto-checklist.md) for keys, secrets, parsing, saving or dependency updates. Update the [threat model](docs/security/threat-model.md) when a protection or assumption changes.
- Use an imperative Conventional Commits title, ideally within 72 characters. Omit the body and trailers. Put rationale and verification evidence in the pull request.

## Before submitting

Run `scripts/check.sh` before each commit. Run `scripts/check.sh --interop` for changes that write vault data. In the pull request, link the issue if applicable, describe the user-visible effect, and list the platforms and checks run. Identify skipped checks and remaining risks. Include a synthetic example for compatibility changes and a screenshot for visual changes when it helps review.

For dependency changes, explain why the dependency is needed, review the lockfile diff and licence, and refresh the [third-party notices](THIRD_PARTY_NOTICES.txt) as needed. For user-visible changes, update the relevant documentation.
