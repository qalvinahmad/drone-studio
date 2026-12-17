#!/bin/sh
# Builds the viewer's evaluator (show-core compiled to WebAssembly) into
# ui/src/assets/show.wasm. Needs the wasm32-unknown-unknown target:
#   rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")/.."
# Use rustup's toolchain when present: a Homebrew rustc next to rustup's
# wasm std would refuse to link.
if command -v rustup >/dev/null 2>&1; then
  export RUSTC="$(rustup which rustc)"
  CARGO="$(rustup which cargo)"
else
  CARGO=cargo
fi
CARGO_TARGET_DIR=target/wasm-build "$CARGO" build -p show-wasm --target wasm32-unknown-unknown --release
mkdir -p ui/src/assets
cp target/wasm-build/wasm32-unknown-unknown/release/show_wasm.wasm ui/src/assets/show.wasm
echo "ui/src/assets/show.wasm: $(wc -c < ui/src/assets/show.wasm) bytes"
