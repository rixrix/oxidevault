#!/usr/bin/env bash
# The project's quality gate. Run before every commit; everything must pass.
#
#   scripts/check.sh            format, lint (warnings are errors), tests
#   scripts/check.sh --quick    format and lint only (used by the pre-commit hook)
#   scripts/check.sh --interop  everything, plus the KeePassXC round trip (needs keepassxc-cli)
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== format"
cargo fmt --all -- --check

echo "== lint"
cargo clippy --workspace --all-targets -- -D warnings

[ "${1:-}" = "--quick" ] && exit 0

echo "== test"
cargo test --workspace --quiet

if [ "${1:-}" = "--interop" ]; then
  echo "== KeePassXC round trip"
  scripts/interop-roundtrip.sh | tail -1
fi
echo "All checks passed."
