#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Ambyte witness W9 (flyingrobots/echo#1056). Runs the out-of-workspace
# package tests/ambyte-w9-conformance:
#   1. format and lint the package;
#   2. run every part test: each passes only if it finishes for real or stops
#      exactly at its recorded frontier (this gates);
#   3. require that every listed part ran (zero is a failure);
#   4. run the top-level `w9_typed_read_conformance`, which must fail with
#      "W9 not met: N frontier assertion(s) remain" while N > 0, N being the
#      number of frontier lines from step 2, and must pass when N = 0.
# The frontier count and list go to the job summary.

set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
readonly MANIFEST="$ROOT/tests/ambyte-w9-conformance/Cargo.toml"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/ambyte-w9-conformance}"
readonly TEST=w9_typed_read_conformance
# The two-read aggregate (flyingrobots/amblicit#411): every two-read part must
# finish for real; it is run on its own below and skipped from the parts run.
readonly TWO_TEST=w9_two_read_conformance
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
# Mutation mode belongs to scripts/ambyte-w9-low-u-mutation.sh alone.
unset W9_LOW_U_MUTATION

cargo +1.100.1 fmt --manifest-path "$MANIFEST" --all -- --check
cargo +1.100.1 clippy --manifest-path "$MANIFEST" --locked --all-targets -- -D warnings

listed="$(cargo +1.100.1 test --manifest-path "$MANIFEST" --locked --test "$TEST" -- --list 2>/dev/null |
  grep -c '^part::.*: test$' || true)"
if [[ "$listed" -eq 0 ]]; then
  echo "no W9 part tests listed" >&2
  exit 1
fi

parts_log="$(mktemp)"
top_log="$(mktemp)"
trap 'rm -f "$parts_log" "$top_log"' EXIT

cargo +1.100.1 test --manifest-path "$MANIFEST" --locked --test "$TEST" -- \
  --skip "$TEST" --skip "$TWO_TEST" --skip reader:: --nocapture --test-threads=1 2>&1 | tee "$parts_log"
passed="$(sed -n 's/^test result: ok\. \([0-9]*\) passed; 0 failed.*/\1/p' "$parts_log")"
if [[ "${passed:-0}" -ne "$listed" ]]; then
  echo "expected $listed W9 part tests to pass, $passed did" >&2
  exit 1
fi

# The harness's own tests (flyingrobots/echo#1114: the oracle reads the
# invocation bytes Echo admits).
cargo +1.100.1 test --manifest-path "$MANIFEST" --locked --test "$TEST" -- \
  --exact reader::one_field_change_reaches_both_runtimes 2>&1 | tee "$top_log"
if ! grep -qx 'running 1 test' "$top_log" ||
  ! grep -Eq '^test reader::one_field_change_reaches_both_runtimes \.\.\. ok$' "$top_log"; then
  echo "expected the reader test to run and pass" >&2
  exit 1
fi

cargo +1.100.1 test --manifest-path "$MANIFEST" --locked --test "$TEST" -- \
  --exact "$TWO_TEST" 2>&1 | tee "$top_log"
if ! grep -qx 'running 1 test' "$top_log" || ! grep -Eq "^test $TWO_TEST \.\.\. ok$" "$top_log"; then
  echo "expected exactly one two-read aggregate test named $TWO_TEST to run and pass" >&2
  exit 1
fi

frontiers="$(grep -c '^W9-FRONTIER ' "$parts_log" || true)"
{
  echo "### Ambyte W9 conformance"
  echo
  echo "Parts: $listed. Frontier assertions remaining: $frontiers."
  echo
  grep '^W9-FRONTIER ' "$parts_log" | cut -c1-300 | sed 's/^/- /' || true
} >>"$summary"
echo "W9 frontier assertions remaining: $frontiers"

set +e
cargo +1.100.1 test --manifest-path "$MANIFEST" --locked --test "$TEST" -- \
  --exact "$TEST" >"$top_log" 2>&1
status=$?
set -e
# Exactly one top-level test must have run, by name: a renamed or removed
# test runs zero and exits 0.
if ! grep -qx 'running 1 test' "$top_log" || ! grep -Eq "^test $TEST \.\.\. (ok|FAILED)$" "$top_log"; then
  cat "$top_log" >&2
  echo "expected exactly one top-level test named $TEST to run" >&2
  exit 1
fi
if [[ "$frontiers" -eq 0 ]]; then
  if [[ "$status" -ne 0 ]]; then
    cat "$top_log" >&2
    echo "no frontier remains, but $TEST failed" >&2
    exit 1
  fi
  echo "W9 conformance: all parts pass at $(git -C "$ROOT" rev-parse --short=8 HEAD)"
  exit 0
fi
if [[ "$status" -eq 0 ]] || ! grep -q "W9 not met: $frontiers frontier assertion(s) remain" "$top_log"; then
  cat "$top_log" >&2
  echo "$TEST must fail with exactly $frontiers remaining frontier assertion(s)" >&2
  exit 1
fi
echo "$TEST fails as expected: W9 not met, $frontiers frontier assertion(s) remain"
