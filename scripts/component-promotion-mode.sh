#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Decides which provider component checks a pull request runs, from its base
# branch and the promotion state of its commit (echo#1339, design on echo#1336).
#
# Usage: component-promotion-mode.sh BASE STATE
#   BASE   the pull request's base branch name (github.base_ref), not a ref path.
#   STATE  `current` or `pending`, as printed by
#          `cargo xtask provider-components status` or
#          `scripts/component-promotion-status.sh`.
# Output: `committed` (compare against the committed bytes, today's checks) or
#         `rehearse` (build and audit, then regenerate in the workspace and test).
# Effects: none.
# Exit: 0 mode printed, 1 pending on a base other than promotion-queue,
#       2 usage.

readonly QUEUE_BRANCH="promotion-queue"

usage() {
  printf 'usage: component-promotion-mode.sh BASE current|pending\n' >&2
  exit 2
}

main() {
  [[ $# -eq 2 ]] || usage
  local base="$1"
  local state="$2"
  case "$state" in
    current)
      printf 'committed\n'
      ;;
    pending)
      if [[ "$base" == "$QUEUE_BRANCH" ]]; then
        printf 'rehearse\n'
      else
        printf 'component sources changed without promotion: retarget to %s, or promote in this PR\n' \
          "$QUEUE_BRANCH" >&2
        exit 1
      fi
      ;;
    *)
      usage
      ;;
  esac
}

main "$@"
