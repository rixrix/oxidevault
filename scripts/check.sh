#!/usr/bin/env bash
# The project's quality gate. Run before every commit; everything must pass.
#
#   scripts/check.sh            format, lint (warnings are errors), docs, tests
#   scripts/check.sh --quick    format and lint only (used by the pre-commit hook)
#   scripts/check.sh --interop  everything, plus the KeePassXC round trip (needs keepassxc-cli)
set -euo pipefail
cd "$(dirname "$0")/.."

case "$#:${1:-}" in
  0:|1:--quick|1:--interop) ;;
  *) echo "Usage: scripts/check.sh [--quick|--interop]" >&2; exit 2 ;;
esac

echo "== format"
cargo fmt --all -- --check

echo "== lint"
cargo clippy --locked --workspace --all-targets -- -D warnings

[ "${1:-}" = "--quick" ] && exit 0

echo "== documentation"
RUSTDOCFLAGS="${RUSTDOCFLAGS:-} -D warnings" cargo doc --locked --workspace --no-deps --quiet

echo "== test"
cargo test --locked --workspace --quiet

if [ "${1:-}" = "--interop" ]; then
  echo "== KeePassXC round trip"
  scripts/interop-roundtrip.sh | awk '/^  FAIL / || /^Result: /'
fi
echo "All checks passed."
