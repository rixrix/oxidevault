# Testing and local development

- Use a separate Cargo target directory for each checkout. Tests resolve fixture paths at compile time, so a reused binary can point at another checkout.
- Cover every behavior change at the lowest level that can prove it: unit, service, UI, or KeePassXC round trip. Assert observable outcomes.
- Run the relevant test target while iterating. Use only [synthetic fixtures](../../fixtures/README.md).
- For visible GPUI changes, run the affected flow with a synthetic vault. Capture before-and-after screenshots when they help verify layout or visual state.
- Reproduce a regression before fixing it where practical. Assert the user-visible outcome, including the expected error and preserved state on failure. Fixture setup failures must fail the test. Mark genuine environment dependencies with a reason on `#[ignore]` and record separate runs. Use fixed clocks or inputs for deterministic cases.
- For parsers, cover malformed, truncated and boundary inputs. For writes, check reopen, preservation and failure before replacement. For sensitive output, assert that a synthetic marker stays out of errors and debug text. Record the platform and any untested paths.
- Before each commit, run `scripts/check.rs` for workspace formatting, Clippy, API documentation and tests against the lockfile. Clippy and rustdoc warnings fail the check. Enable the repository hooks with `git config core.hooksPath .githooks`. The pre-commit hook covers formatting and linting. The pre-push hook runs `scripts/check.rs --interop-only` with KeePassXC.
- After any change that writes vault data, run `scripts/check.rs --interop` with `keepassxc-cli` available. It runs the full checks plus the KeePassXC round trip.

| Task | Command |
| --- | --- |
| Run the app with a synthetic KDBX file | `cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx` |
| Run the core service integration tests | `cargo test -p oxidevault-core --test service` |
| Run the GPUI entry editor tests | `cargo test -p oxidevault-app --test edit_ui` |
| Build an ad-hoc signed development app on the Desktop | `scripts/mac-bundle.rs dev` |
| Package a native Windows or Linux release build | `rust-script scripts/package-desktop.rs <cargo-version> <output-directory>` |

Bare `cargo build` and `cargo test` target `oxidevault-core` by default. Use `--workspace` when you need both crates.

The Rust commands replace the shell commands recorded in older sprint journals. Use `scripts/check.rs` for the former check script and `scripts/mac-bundle.rs dev [directory]` or `scripts/mac-bundle.rs release <directory>` for macOS packaging. The development bundle uses a working copy of Studio unless `OV_VAULT` selects another file. A release build requires a destination without an existing OxideVault app.

Build the Windows or Linux executable with `cargo build --locked --release -p oxidevault-app` before running the packager. Windows needs Inno Setup 6.3 or later. Linux needs `dpkg-dev` and `desktop-file-utils`. The macOS bundle copies the checked-in `AppIcon.icns` from the app's packaging directory. Update that asset when the source artwork in `docs/assets/oxidevault-icon.svg` changes.

Run [Build Windows and Linux downloads](https://github.com/rixrix/oxidevault/actions/workflows/release-experimental.yml) manually to download a setup file or package and its portable counterpart from the workflow artifacts. Open [downloads.html](../downloads.html) in a browser to preview the public download page against published GitHub releases.

After the quality and platform checks pass on `main`, [Publish desktop release](https://github.com/rixrix/oxidevault/actions/workflows/publish-desktop.yml) uses git-cliff to read the commits since the last release. A breaking commit title marked with `!` bumps the major version, `feat` bumps the minor version, and `fix` or `perf` bumps the patch version. Maintenance-only pushes skip the release. The workflow uses cargo-edit to update the workspace version and lockfile in a detached checkout. It hands the version and changelog commit to the build jobs as a Git bundle. The publish job pushes the tag only after verifying the complete package set. Release automation leaves `main` unchanged.

The same run builds the packages as workflow artifacts and verifies all seven downloads before opening a draft. The universal macOS disk image combines the Apple silicon and Intel executables after verifying that their bundle metadata and resources match. The publish job attaches the verified packages and `SHA256SUMS.txt`, downloads the attachments to check them against the originals, then publishes. Let the workflow publish the release. GitHub locks release assets on publication. To resume a failed workflow or draft, rerun its failed jobs or run **Publish desktop release** manually with the existing tag.

To sign the checksum manifest, configure the Actions secret `OXIDEVAULT_RELEASE_GPG_PRIVATE_KEY` with the release signing key, the secret `OXIDEVAULT_RELEASE_GPG_PASSPHRASE` if the key requires a passphrase, and the Actions variable `OXIDEVAULT_RELEASE_GPG_FINGERPRINT` with its full fingerprint. Sign the manifest with a dedicated release key. The workflow verifies and attaches `SHA256SUMS.txt.asc` and `release-signing-key.asc`. Publish the trusted fingerprint separately so recipients can verify the signing key before relying on the signature.

## Local desktop release

Use `rust-script scripts/release-local.rs` when GitHub-hosted runner time is unavailable. The script uses the same commit history, native packagers, asset names, and draft-first publication process. It still needs GitHub access to transfer the tag and publish the downloads.

On the release coordinator, install `git-cliff` 2.14.2, `cargo-edit` 0.13.13 with only the `set-version` feature, and authenticate the GitHub CLI. Work from an up-to-date, clean `main`. Preview the next tag with `plan`. When switching to local mode, let any active hosted publication finish or stop it before continuing. Setting the repository variable pauses automatic platform, coverage, and publication jobs. Platform and coverage checks remain available through manual dispatch.

```sh
git fetch origin --tags
rust-script scripts/release-local.rs plan
gh variable set OXIDEVAULT_RELEASE_MODE --repo rixrix/oxidevault --body local
rust-script scripts/release-local.rs prepare
```

`prepare` updates the workspace and changelog in a temporary checkout and creates a local tag. For a new candidate, copy the bundle to each builder. Replace `v0.2.5` below with the tag you plan to release.

```sh
mkdir -p target
git bundle create target/release-candidate.bundle refs/tags/v0.2.5 'v0.2.5^1..v0.2.5'
```

In each builder's checkout, fetch the normal repository history first, then load the candidate tag from the bundle. For a tag already on GitHub, fetch tags from `origin` and skip the bundle fetch.

```sh
git fetch origin main
git fetch /path/to/release-candidate.bundle refs/tags/v0.2.5:refs/tags/v0.2.5
git switch --detach v0.2.5
rust-script scripts/release-local.rs build v0.2.5 target/release-assets
```

Run `build` from the same tag on Windows x64, Linux x64 and ARM64, and macOS Intel and Apple silicon. Physical machines and VMs both work when they provide the required OS and architecture. Use the same platform dependencies as the hosted workflows. Copy each machine's output into one `target/release-assets` directory on a Mac checked out at the same tag, including both native macOS ZIPs and all `.sha256` files. If the tag predates the helper, pass the script's absolute path from a newer checkout while running in the tagged repo.

```sh
rust-script scripts/release-local.rs assemble v0.2.5 target/release-assets
rust-script scripts/release-local.rs verify v0.2.5 target/release-assets
rust-script scripts/release-local.rs publish v0.2.5 target/release-assets
```

`assemble` combines the two macOS builds into the universal DMG. `publish` requires all seven packages to pass checksum verification before pushing the tag and creating or updating a draft. It attaches `SHA256SUMS.txt`, downloads the attached files to verify them, and then publishes. Set `OXIDEVAULT_RELEASE_GPG_FINGERPRINT` in the local environment to sign with the corresponding key in the coordinator's GPG keyring. Rerun `publish` with the same tag and assets if it stops while the release is a draft. Remove the repository variable to restore automatic GitHub-hosted runs.

## Opt-in core tests

With Python 3 and `keepassxc-cli` on the path, run the following commands for live TOTP comparison, the 5,000-entry search test and preservation diagnostics. Manually run the [quality workflow](../../.github/workflows/platform-builds.yml) to run these tests and the KeePassXC round trip in CI.

```sh
scripts/make-fixtures.rs --large
cargo test --locked -p oxidevault-core -- --ignored
```

## Vault core line coverage

On 7 December 2026 the default core tests covered **92.1%** of instrumented source lines (3,580 of 3,885) at [d796937](https://github.com/rixrix/oxidevault/commit/d796937c7a921439dceb7f9deb672e38e6291b95). The local run passed 211 tests on Apple Silicon macOS with Rust 1.100.1 and LLVM 23.1.7. The measurement used `-C instrument-coverage` for workspace code and merged profiles from the core unit and integration test binaries with `llvm-profdata`.

The calculation sums covered and instrumented lines reported by `llvm-cov export` under `crates/oxidevault-core/src/`, including inline unit tests. Integration tests exercise the core, but their own source lines are outside the denominator. The desktop UI, scripts, dependencies and opt-in tests are outside this measurement.

The [coverage workflow](../../.github/workflows/coverage.yml) computes a separate result for each run on Linux and writes the counts to the job summary. Platform-specific paths and toolchain versions can change the denominator. The workflow has no percentage threshold.

To inspect coverage locally with a rustup-managed toolchain, run the following from the repository root. Use only the core source directory when comparing results.

```sh
rustup component add llvm-tools-preview
cargo install --locked cargo-llvm-cov --version '=0.9.2'
cargo llvm-cov --locked -p oxidevault-core --lib --tests
```

## Interoperability evidence

The [v0.2.0 release record](https://github.com/rixrix/oxidevault/blob/v0.2.0/README.md) reports that Apple Silicon macOS passed **327 interoperability checks** with KeePassXC 2.8.0 and 299 Rust and headless UI tests. The suite edits KDBX files with the OxideVault core and `keepassxc-cli` using synthetic data. Run `scripts/check.rs --interop` for the current suite. Check ignored tests separately with their prerequisites.

| Workflow | What the suite verifies |
| --- | --- |
| Open, edit and save | Each app reopens the other's edits. The corpus covers AES, ChaCha20 and Twofish. Untouched entries retain their contents, and a simulated failure before replacement leaves the original vault intact. |
| Unlock and upgrade | Passwords, key files and combined credentials work across apps. A KDBX 3.1 upgrade preserves entries and attachment bytes. |
| Entry data | Groups, protected custom fields, tags, the recycle bin, four TOTP formats, Unicode text and an 8 MiB binary attachment survive the relevant round trips. |
| Import and export | KeePassXC reads the vaults created from sample exports. Checks cover empty groups, additional URLs, protected custom fields with colliding names and the archive marker. A KeePassXC-generated CSV round trip compares supported fields, including nested groups, built-in icons, timestamps, multiline notes and TOTP. |

In a separate macOS app check, the import preview showed five entries across four item types and flagged an unsupported item. After saving and locking the vault, KeePassXC reopened it. The optional core tests also passed for live TOTP comparison, search over 5,000 entries and fixture preservation diagnostics.
