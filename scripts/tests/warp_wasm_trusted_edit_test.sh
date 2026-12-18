#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Builds warp-wasm with the trusted-edit-host feature for wasm32-unknown-unknown
# and runs the module under node, so a committing tick actually executes on wasm32.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

if ! command -v wasm-pack >/dev/null 2>&1; then
  echo "error: wasm-pack is required" >&2
  exit 127
fi

cd "${REPO_ROOT}/crates/warp-wasm"
wasm-pack build --target nodejs --out-dir pkg-trusted-edit --out-name trusted_edit \
  -- --features trusted-edit-host
cd "${REPO_ROOT}"
node --test scripts/tests/warp_wasm_trusted_edit_test.mjs
