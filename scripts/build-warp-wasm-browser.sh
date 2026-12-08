#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Builds the browser package of warp-wasm (feature `trusted-edit-host`, the
# `wasm-bindgen --target web` glue) with no absolute host path in the output,
# then scans the result and fails on any leak.
#
# Usage: scripts/build-warp-wasm-browser.sh OUT_DIR
# Requires: node, the pinned Rust toolchain (rust-toolchain.toml) with the
# wasm32-unknown-unknown target, and wasm-bindgen CLI at exactly the version
# locked in Cargo.lock.
# Output: OUT_DIR/warp_wasm_bg.wasm, warp_wasm.js, warp_wasm.d.ts,
#   warp_wasm_bg.wasm.d.ts.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd -P)"

if [ "$#" -ne 1 ]; then
  echo "usage: $0 OUT_DIR" >&2
  exit 2
fi
OUT_DIR="$1"

locked="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, "", $0); print; exit }' "${REPO_ROOT}/Cargo.lock")"
if [ -z "$locked" ]; then
  echo "error: wasm-bindgen is not in Cargo.lock" >&2
  exit 1
fi
if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen ${locked} is required (cargo install wasm-bindgen-cli --version ${locked} --locked)" >&2
  exit 127
fi
cli="$(wasm-bindgen --version | awk '{ print $2 }')"
if [ "$cli" != "$locked" ]; then
  echo "error: wasm-bindgen CLI ${cli} does not match Cargo.lock ${locked}" >&2
  exit 1
fi

cargo_home="${CARGO_HOME:-${HOME}/.cargo}"
rustup_home="${RUSTUP_HOME:-${HOME}/.rustup}"
# Rewrite every host root a compiler diagnostic or panic location could embed.
export RUSTFLAGS="--remap-path-prefix=${REPO_ROOT}=/workspace --remap-path-prefix=${cargo_home}=/cargo --remap-path-prefix=${rustup_home}=/rustup"

cd "$REPO_ROOT"
cargo build --release --locked --target wasm32-unknown-unknown \
  -p warp-wasm --features trusted-edit-host
mkdir -p "$OUT_DIR"
module="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}/wasm32-unknown-unknown/release/warp_wasm.wasm"
# wasm-bindgen 0.2.106 orders its `__wbindgen_cast_*` imports differently from
# run to run on identical input, so rerun it (bounded) until they come out in
# the canonical ascending order. The cargo output itself is deterministic.
canonical=0
for attempt in $(seq 1 40); do
  wasm-bindgen --target web --out-dir "$OUT_DIR" --out-name warp_wasm "$module"
  if node "${SCRIPT_DIR}/wasm-import-order.mjs" "${OUT_DIR}/warp_wasm_bg.wasm"; then
    echo "canonical wasm-bindgen import order on attempt ${attempt}"
    canonical=1
    break
  fi
done
if [ "$canonical" -ne 1 ]; then
  echo "error: wasm-bindgen never produced the canonical import order in 40 attempts" >&2
  exit 1
fi

"${SCRIPT_DIR}/scan-wasm-host-paths.sh" "${OUT_DIR}/warp_wasm_bg.wasm" "${OUT_DIR}/warp_wasm.js" \
  "${OUT_DIR}/warp_wasm.d.ts" "${OUT_DIR}/warp_wasm_bg.wasm.d.ts"
