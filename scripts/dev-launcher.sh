#!/bin/sh
# Finder launches the dev bundle without a Rust toolchain or a repository working directory.
set -eu
dir=$(cd "$(dirname "$0")" && pwd)
vault=${OV_VAULT:-$(cat "$dir/../Resources/demo-path")}
if [ -f "$vault" ]; then
  exec "$dir/oxidevault-bin" "$vault"
fi
exec "$dir/oxidevault-bin"
