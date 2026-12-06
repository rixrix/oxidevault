# Testing and local development

- Cover every behavior change at the lowest level that can prove it: unit, service, UI, or KeePassXC round trip. Assert outcomes and make time-dependent tests independent of the real clock.
- Run the relevant test target while iterating. Use only [synthetic fixtures](../../fixtures/README.md).
- For visible GPUI changes, run the affected flow with a synthetic vault. Capture before-and-after screenshots when they help verify layout or visual state.
- Before each commit, run `scripts/check.sh` for workspace formatting, Clippy with warnings treated as errors, and workspace tests. The pre-commit hook covers formatting and linting. Enable it with `git config core.hooksPath .githooks`.
- After any change that writes vault data, run `scripts/check.sh --interop` with `keepassxc-cli` available. It runs the full checks plus the KeePassXC round trip.

| Task | Command |
| --- | --- |
| Run the app with a synthetic KDBX file | `cargo run -p oxidevault-app -- fixtures/kdbx/interop-sample.kdbx` |
| Run the core service integration tests | `cargo test -p oxidevault-core --test service` |
| Run the GPUI entry editor tests | `cargo test -p oxidevault-app --test edit_ui` |
| Build a temporary unsigned macOS app on the Desktop | `scripts/make-dev-app.sh` |

Bare `cargo build` and `cargo test` target `oxidevault-core` by default. Use `--workspace` when you need both crates.
