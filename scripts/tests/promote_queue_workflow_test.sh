#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Pins promote-queue.yml to det-gates' G4 (echo#1341): the same builder image
# and the same candidate build commands, so the bytes a queue promotion writes
# come from the build G4 trusts, and the workflow stays dispatch-only.

set -euo pipefail

script_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd -- "${script_root}/../.." && pwd)"
g4="${repo_root}/.github/workflows/det-gates.yml"
queue="${repo_root}/.github/workflows/promote-queue.yml"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# Prints a step of a workflow, whitespace-normalised: from the line naming it
# to the line before the next step.
step() {
  awk -v name="$2" '
    /^ *- name: / {
      if (on) exit
      if (index($0, "- name: " name) > 0 && $0 ~ ("- name: " name "$")) on = 1
    }
    on { sub(/^ +/, ""); print }
  ' "$1"
}

image() {
  grep -m1 'image: docker.io/library/rust@sha256:' "$1" | sed 's/^ *//'
}

[[ -f "$queue" ]] || fail "promote-queue.yml is missing"

[[ -n "$(image "$g4")" ]] || fail "det-gates names no builder image"
[[ "$(image "$g4")" == "$(image "$queue")" ]] ||
  fail "builder image differs: $(image "$g4") vs $(image "$queue")"

for name in "Build isolated candidate" "Install runtime and outer build-driver toolchain" \
  "Install authenticated provider target"; do
  from_g4="$(step "$g4" "$name")"
  from_queue="$(step "$queue" "$name")"
  [[ -n "$from_g4" ]] || fail "det-gates has no step '$name'"
  [[ "$from_g4" == "$from_queue" ]] || fail "step '$name' differs between det-gates and promote-queue"
done

grep -q '^  workflow_dispatch:' "$queue" || fail "promote-queue.yml is not dispatchable"
if grep -qE '^  (pull_request|pull_request_target|push|schedule):' "$queue"; then
  fail "promote-queue.yml must run only on dispatch"
fi
grep -q 'ref: promotion-queue\|promotion-queue' "$queue" || fail "promote-queue.yml never names the queue"

echo "ok: promote-queue matches G4"
