#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Tests scripts/component-promotion-mode.sh, the base-ref switch of the
# provider component checks (echo#1339). Pure: no network, no git.

set -euo pipefail

script_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
mode="${script_root}/../component-promotion-mode.sh"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# expect_mode BASE STATE WANT: prints WANT on stdout and exits 0.
expect_mode() {
  local got
  got="$("$mode" "$1" "$2")" || fail "$1/$2 exited $?"
  [[ "$got" == "$3" ]] || fail "$1/$2: wanted '$3', got '$got'"
}

# expect_refusal BASE STATE: exits 1 with the retarget message on stderr.
expect_refusal() {
  local err status=0
  err="$("$mode" "$1" "$2" 2>&1 >/dev/null)" || status=$?
  [[ "$status" -eq 1 ]] || fail "$1/$2: wanted exit 1, got $status"
  [[ "$err" == *"retarget to promotion-queue, or promote in this PR"* ]] ||
    fail "$1/$2: refusal lacks the retarget message: $err"
}

expect_usage() {
  local status=0
  "$mode" "$@" >/dev/null 2>&1 || status=$?
  [[ "$status" -eq 2 ]] || fail "args '$*': wanted exit 2, got $status"
}

# A current commit keeps today's exact committed-bytes checks on any base.
expect_mode main current committed
expect_mode promotion-queue current committed
expect_mode feature-x current committed

# A pending commit is rehearsed on the queue only.
expect_mode promotion-queue pending rehearse

# A pending commit on main (or anywhere else) is refused.
expect_refusal main pending
expect_refusal feature-x pending
expect_refusal "" pending
# A queue-like name is not the queue.
expect_refusal promotion-queue-2 pending
expect_refusal refs/heads/main pending

# Anything else is a usage error, never a guess.
expect_usage
expect_usage main
expect_usage main unknown
expect_usage main current extra

echo "ok: component-promotion-mode"
