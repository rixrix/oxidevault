# Testing and local development

- Cover every behavior change at the lowest level that can prove it: unit, service, UI, or KeePassXC round trip. Assert outcomes and make time-dependent tests independent of the real clock.
- Use only [synthetic fixtures](../../fixtures/README.md).
- Before each commit, run `scripts/check.sh` for workspace formatting, Clippy with warnings treated as errors, and workspace tests. The pre-commit hook covers formatting and linting. Enable it with `git config core.hooksPath .githooks`.
- After any change that writes vault data, run `scripts/check.sh --interop` with `keepassxc-cli` available. It runs the full checks plus the KeePassXC round trip.

| Task | Command |
| --- | --- |
| Run the app with a synthetic KDBX file | `cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx` |
| Build a temporary unsigned macOS app on the Desktop | `scripts/make-dev-app.sh` |

Bare `cargo build` and `cargo test` target `oxidevault-core` by default. Use `--workspace` when you need both crates.
