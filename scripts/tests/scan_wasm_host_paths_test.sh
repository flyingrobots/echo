#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# The scanner must fail on every host-path form and pass on clean bytes.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
SCAN="${REPO_ROOT}/scripts/scan-wasm-host-paths.sh"
# A fixed scratch directory under the (ignored) target directory: fixtures are
# overwritten on each run, so nothing needs deleting.
tmp="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}/scan-wasm-host-paths-test"
mkdir -p "$tmp"

printf 'clean /workspace/crates/warp-wasm/src/lib.rs /cargo/registry/src/x https://example.org/a serde-1.0.228/src/private/de.rs Original error:\\n' >"$tmp/clean.bin"
"$SCAN" "$tmp/clean.bin" >/dev/null

for leak in '/home/dev/.cargo/x.rs' '/Users/dev/git/echo/x.rs' '/runner/work/echo/x.rs' 'C:\Users\dev\x.rs' \
  'd:\a\echo\x.rs' '/root/.cargo/x.rs' '/runneradmin/x.rs' '/tmp/build/x.rs' '/__w/echo/x.rs' \
  '/private/var/x.rs' 'pre /private/tmp/x' '/opt/build/x.rs'; do
  printf 'pre\0%s\0post' "$leak" >"$tmp/leak.bin"
  if "$SCAN" "$tmp/leak.bin" >/dev/null 2>&1; then
    echo "FAIL: scanner accepted a file containing '$leak'" >&2
    exit 1
  fi
done

if "$SCAN" "$tmp/clean.bin" "$tmp/leak.bin" >/dev/null 2>&1; then
  echo "FAIL: scanner accepted a mixed set" >&2
  exit 1
fi
echo "ok: scan_wasm_host_paths_test"
