#!/usr/bin/env bash
# echo#1124: reproduce the ReplaceRange cost profile end to end.
# Usage: reproduce.sh <jedit worktree, npm ci done> <amblicit binary> <out dir> <steps> <allocated bytes>
# <steps> and <allocated bytes> are the package's exact static minimums: the
# compiler reports them when the budget is lower (see README).
# The amblicit binary is built from flyingrobots/amblicit
# measure/dump-lowering-request-1124 (fcf54590: #416 plus a request dump hook).
# Needs Node 22 and the Rust toolchain of rust-toolchain.toml.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
echo_root=$(cd "$here/../.." && pwd)
J=$(cd "$1" && pwd); C=$2; OUT=$3; STEPS=$4; ALLOC=$5
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
# 1. The public compiler builds the package with the lawpack budget at its
#    exact static minimum and writes the provider lowering request.
"$here/build-request.sh" "$J" "$echo_root" "$C" "$OUT/request" "$STEPS" "$ALLOC"
# 2. Echo's lowerer lowers that request natively.
(cd "$echo_root" && REPLACE_RANGE_REQUEST="$OUT/request" REPLACE_RANGE_PACKAGE="$OUT/package.cbor" \
  cargo test -q -p echo-edict-provider-lowerer --test replace_range_measure -- --ignored --nocapture)
# 3. jedit's schema-2 runtime cases.
node "$here/write-cases.mjs" "$J" "$OUT/cases.json"
# 4. The metered evaluation with attribution.
(cd "$here" && cargo run -q --release -- "$OUT/package.cbor" "$OUT/cases.json" "$OUT/profile.json" "$STEPS" "$ALLOC")
