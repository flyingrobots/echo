#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Writes manifest.json beside a browser build of warp-wasm: provenance and the
# sha256 of every file. Reads its provenance from the environment so CI states
# exactly what built the bytes.
#
# Usage: ECHO_COMMIT=... TOOLCHAIN=... WASM_BINDGEN=... RUN_ID=... \
#          PROMOTION_STATUS=... TRIGGER_EVENT=... TRIGGER_REF=... scripts/write-warp-wasm-browser-manifest.sh DIR
# Requires: jq, and sha256sum or shasum.
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 DIR" >&2
  exit 2
fi
dir="$1"
: "${ECHO_COMMIT:?}" "${TOOLCHAIN:?}" "${WASM_BINDGEN:?}" "${RUN_ID:?}" "${PROMOTION_STATUS:?}" "${TRIGGER_EVENT:?}" "${TRIGGER_REF:?}"

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  else
    shasum -a 256 "$1" | awk '{ print $1 }'
  fi
}

files='[]'
for name in warp_wasm_bg.wasm warp_wasm.js warp_wasm.d.ts warp_wasm_bg.wasm.d.ts; do
  digest="$(sha256_file "${dir}/${name}")"
  files="$(jq -c --arg path "$name" --arg sha256 "$digest" '. + [{path: $path, sha256: $sha256}]' <<<"$files")"
done

jq -n --argjson files "$files" \
  --arg commit "$ECHO_COMMIT" --arg toolchain "$TOOLCHAIN" \
  --arg bindgen "$WASM_BINDGEN" --arg run "$RUN_ID" --arg promotion "$PROMOTION_STATUS" \
  --arg event "$TRIGGER_EVENT" --arg ref "$TRIGGER_REF" '{
    schema: "echo.warp-wasm-browser-build/v1",
    echoRepository: "https://github.com/flyingrobots/echo",
    echoCommit: $commit,
    componentPromotionStatus: $promotion,
    trust: "trusted-host-demo; not an app-safe package (echo#516)",
    triggerEvent: $event,
    triggerRef: $ref,
    feature: "trusted-edit-host",
    target: "web",
    rustToolchain: $toolchain,
    wasmBindgenCli: $bindgen,
    workflowRunId: $run,
    files: $files
  }' >"${dir}/manifest.json"
