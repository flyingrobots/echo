#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Guards the queue-to-main promotion pull request (echo#1341, design on
# echo#1336): its commits must be listed pull request merges, back-merges of
# main, or promotion commits that touch only the regenerated set.
#
# Usage: promotion-guard.sh BASE HEAD [PR_BODY_FILE]   (run inside the repository)
#   BASE, HEAD   revisions: the PR's base (main) and head (promotion-queue).
#   PR_BODY_FILE the pull request body; when given, it must mention `#N` for
#                every pull request merged into the queue.
# Checks each commit on the first-parent path BASE..HEAD:
#   - a merge commit has exactly two parents and is `Merge pull request #N from
#     ...` (N must be listed) over a second parent not yet on BASE, or a
#     back-merge whose second parent is already reachable from BASE;
#   - any other commit may touch only the regenerated set: component bytes, the
#     provider manifest, `promotion.json` and the component contract README.
# A squash-merged or direct commit therefore fails unless it is a promotion.
# Effects: none; reads git objects. Exit: 0 passes, 1 refused (reasons on
# stderr), 2 usage.

usage() {
  printf 'usage: promotion-guard.sh BASE HEAD [PR_BODY_FILE]\n' >&2
  exit 2
}

# Succeeds when the path is one `regenerate --write` writes (or the contract
# README that the promotion procedure updates by hand).
in_regenerated_set() {
  local assets="crates/echo-wesley-gen/assets/v1/edict-provider"
  case "$1" in
    schemas/edict-provider/components/v1/promotion.json) return 0 ;;
    schemas/edict-provider/components/v1/README.md) return 0 ;;
    schemas/edict-provider/components/v1/lowerer.echo-dpo.component.wasm) return 0 ;;
    schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm) return 0 ;;
    schemas/edict-provider/package/v1/components/lowerer.echo-dpo.component.wasm) return 0 ;;
    schemas/edict-provider/package/v1/components/verifier.echo-dpo.component.wasm) return 0 ;;
    schemas/edict-provider/package/v1/provider-manifest.echo.json) return 0 ;;
    "$assets"/package/v1/components/lowerer.echo-dpo.component.wasm) return 0 ;;
    "$assets"/package/v1/components/verifier.echo-dpo.component.wasm) return 0 ;;
    "$assets"/package/v1/provider-manifest.echo.json) return 0 ;;
    schemas/edict-provider/package/v1/generated/evidence/provenance.provider-generation.json) return 0 ;;
    schemas/edict-provider/package/v1/generated/evidence/review.provider-generation.json) return 0 ;;
    "$assets"/package/v1/generated/evidence/provenance.provider-generation.json) return 0 ;;
    "$assets"/package/v1/generated/evidence/review.provider-generation.json) return 0 ;;
    *) return 1 ;;
  esac
}

main() {
  [[ $# -ge 2 && $# -le 3 ]] || usage
  local base="$1" head="$2" body_file="${3:-}"
  local commits commit parents subject second file
  local problems="" merged=""
  commits="$(git rev-list --first-parent --reverse "${base}..${head}")" || exit 1
  if [[ -z "$commits" ]]; then
    printf 'promotion-guard: nothing to promote: %s has no commits beyond %s\n' "$head" "$base" >&2
    exit 1
  fi
  while IFS= read -r commit; do
    parents="$(git rev-list --parents -n 1 "$commit")"
    subject="$(git log -1 --format=%s "$commit")"
    # shellcheck disable=SC2086 # split the parent list on purpose
    set -- $parents
    if [[ $# -ge 3 ]]; then
      if [[ $# -ne 3 ]]; then
        problems+="  ${commit:0:12} is a merge without exactly two parents: ${subject}"$'\n'
        continue
      fi
      second="$3"
      if git merge-base --is-ancestor "$second" "$base"; then
        # Everything it brings is already on the base: a back-merge. A pull
        # request subject over it is forged.
        if [[ "$subject" =~ ^Merge\ pull\ request\ \# ]]; then
          problems+="  ${commit:0:12} has a pull request subject but its second parent is already on ${base}: ${subject}"$'\n'
        fi
      elif [[ "$subject" =~ ^Merge\ pull\ request\ \#([0-9]+)\ from\  ]]; then
        merged+="${BASH_REMATCH[1]} "
      else
        problems+="  ${commit:0:12} is not a pull request merge or a back-merge of ${base}: ${subject}"$'\n'
      fi
      continue
    fi
    while IFS= read -r file; do
      [[ -n "$file" ]] || continue
      in_regenerated_set "$file" ||
        problems+="  ${commit:0:12} (${subject}) touches ${file}, outside the regenerated set"$'\n'
    done < <(git diff-tree --no-commit-id --name-only -r "$commit")
  done <<<"$commits"

  if [[ -n "$body_file" ]]; then
    local number
    for number in $merged; do
      grep -qE "#${number}([^0-9]|\$)" "$body_file" ||
        problems+="  the pull request body does not list #${number}"$'\n'
    done
  fi
  if [[ -n "$problems" ]]; then
    printf 'promotion-guard: refused:\n%s' "$problems" >&2
    exit 1
  fi
  printf 'promotion-guard: ok (%s merged pull requests listed)\n' "$(wc -w <<<"$merged" | tr -d ' ')"
}

main "$@"
