#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Routes one pull request to `promotion-queue` or `main` (echo#1343), using
# the classifier scripts/route-pr.sh from the checkout this runs in. Run only
# by .github/workflows/route-pr.yml, from the default branch's checkout.
#
# Usage: route-pr-apply.sh OWNER/REPO PR_NUMBER
# Requires: gh (authenticated through GH_TOKEN), git, jq.
# Effects: reads the pull request and its files through the API and fetches
#          the head as git objects; when the base is wrong and the head and
#          base are unchanged, runs `gh pr edit --base` and posts one comment.
#          Never checks out or runs pull request code.
# Exit: 0 routed, left alone, or a retarget that failed (a warning; the
#       component checks still refuse a pending commit on main); 2 usage.

readonly QUEUE_BRANCH="promotion-queue"
readonly MAIN_BRANCH="main"
readonly FILE_LIMIT=3000

usage() {
  printf 'usage: route-pr-apply.sh OWNER/REPO PR_NUMBER\n' >&2
  exit 2
}

note() {
  printf 'route-pr: %s\n' "$1"
}

# Succeeds when the pull request is the promotion or a back-merge, which are
# never retargeted: head promotion-queue (queue to main), or a same-repository
# back-merge/* or promote/* branch into the queue.
is_exempt() {
  local base="$1" head_ref="$2" head_repo="$3" repo="$4"
  [[ "$head_repo" == "$repo" ]] || return 1
  if [[ "$base" == "$MAIN_BRANCH" && "$head_ref" == "$QUEUE_BRANCH" ]]; then
    return 0
  fi
  [[ "$base" == "$QUEUE_BRANCH" && ( "$head_ref" == back-merge/* || "$head_ref" == promote/* ) ]]
}

# Prints the head's promotion state, `current` or `pending`; anything the
# status script cannot read counts as `pending`.
head_state() {
  local pr="$1" head_sha="$2" fetched state
  git fetch --quiet --no-tags --depth=1 origin "refs/pull/${pr}/head" || {
    printf 'pending\n'
    return 0
  }
  fetched="$(git rev-parse FETCH_HEAD)"
  if [[ "$fetched" != "$head_sha" ]]; then
    printf 'pending\n'
    return 0
  fi
  state="$(scripts/component-promotion-status.sh "$head_sha" 2>/dev/null)" || state="pending"
  [[ "$state" == "current" ]] && printf 'current\n' || printf 'pending\n'
}

main() {
  [[ $# -eq 2 ]] || usage
  local repo="$1" pr="$2"
  local info base head_sha head_ref head_repo changed
  info="$(gh api "repos/${repo}/pulls/${pr}")" || {
    note "cannot read the pull request; leaving it alone"
    return 0
  }
  base="$(jq -r '.base.ref' <<<"$info")"
  head_sha="$(jq -r '.head.sha' <<<"$info")"
  head_ref="$(jq -r '.head.ref' <<<"$info")"
  head_repo="$(jq -r '.head.repo.full_name // ""' <<<"$info")"
  changed="$(jq -r '.changed_files' <<<"$info")"

  if [[ "$base" != "$MAIN_BRANCH" && "$base" != "$QUEUE_BRANCH" ]]; then
    note "base $base is neither $MAIN_BRANCH nor $QUEUE_BRANCH; nothing to do"
    return 0
  fi
  if is_exempt "$base" "$head_ref" "$head_repo" "$repo"; then
    note "the promotion and back-merge pull requests are never retargeted"
    return 0
  fi
  if ! gh api "repos/${repo}/branches/${QUEUE_BRANCH}" >/dev/null 2>&1; then
    note "$QUEUE_BRANCH does not exist; nothing to route to"
    return 0
  fi

  local files paths incomplete=0 lock_args=()
  local raw
  raw="$(gh api --paginate "repos/${repo}/pulls/${pr}/files")" || incomplete=1
  files="$(jq -s 'add // []' <<<"$raw")" || incomplete=1
  # The listing is relative to the current base. A branch cut from the queue
  # lists the queue's pending inputs against main, and nothing against the
  # queue; so on the queue also read the diff against main, or the pull request
  # would flip between the bases on every event. The compare API caps its file
  # list at 300, which counts as incomplete.
  if ((incomplete == 0)) && [[ "$base" != "$MAIN_BRANCH" ]]; then
    local against_main
    against_main="$(gh api "repos/${repo}/compare/${MAIN_BRANCH}...${head_sha}" --jq '.files')" || incomplete=1
    if ((incomplete == 0)); then
      if (($(jq 'length' <<<"$against_main") >= 300)); then
        incomplete=1
      else
        files="$(jq -s 'add' <<<"${files}${against_main}")" || incomplete=1
      fi
    fi
  fi
  # Both sides of a rename count. A path with a control character, a short
  # listing or a very large pull request means the list may be incomplete.
  if ((incomplete == 0)); then
    paths="$(jq -r '.[] | .filename, (.previous_filename // empty)' <<<"$files")" || incomplete=1
    if jq -e 'any(.[]; (.filename + (.previous_filename // "")) | test("[\u0001-\u001f]"))' \
      <<<"$files" >/dev/null; then
      incomplete=1
    fi
    if (($(jq 'length' <<<"$files") < changed || changed >= FILE_LIMIT)); then
      incomplete=1
    fi
  fi
  if ((incomplete == 0)) && grep -qxF 'Cargo.lock' <<<"$paths"; then
    local lock_file
    lock_file="$(mktemp)"
    if gh api -H 'Accept: application/vnd.github.raw' \
      "repos/${head_repo}/contents/Cargo.lock?ref=${head_sha}" >"$lock_file" 2>/dev/null; then
      lock_args=("$lock_file")
    fi
  fi

  local target flags=()
  ((incomplete == 1)) && flags=(--incomplete)
  if ((incomplete == 1)); then
    paths=""
  fi
  target="$(printf '%s\n' "$paths" |
    scripts/route-pr.sh ${flags[@]+"${flags[@]}"} \
      schemas/edict-provider/components/v1/inputs.paths ${lock_args[@]+"${lock_args[@]}"})" ||
    {
      note "the classifier failed; leaving the pull request alone"
      return 0
    }

  # A pull request that promotes by hand keeps main, on any classification.
  if [[ "$target" == "$QUEUE_BRANCH" && "$base" == "$MAIN_BRANCH" ]] &&
    [[ "$(head_state "$pr" "$head_sha")" == "current" ]]; then
    note "the head is promoted by hand (status current); keeping $MAIN_BRANCH"
    target="$MAIN_BRANCH"
  fi

  if [[ "$target" == "$base" ]]; then
    note "base $base is right; nothing to do"
    return 0
  fi

  # Check the head and the base again, so a stale listing never retargets.
  local again
  again="$(gh api "repos/${repo}/pulls/${pr}" --jq '[.head.sha, .base.ref] | join(" ")')" || return 0
  if [[ "$again" != "${head_sha} ${base}" ]]; then
    note "the head or the base moved while routing; the next event routes again"
    return 0
  fi

  if ! gh pr edit "$pr" --repo "$repo" --base "$target"; then
    printf '::warning::could not retarget #%s to %s; the component checks still refuse a pending commit on %s\n' \
      "$pr" "$target" "$MAIN_BRANCH"
    return 0
  fi
  local body
  body="$(mktemp)"
  if [[ "$target" == "$QUEUE_BRANCH" ]]; then
    printf '%s\n' "Retargeted to \`${QUEUE_BRANCH}\`: this pull request changes provider component inputs (listed in \`schemas/edict-provider/components/v1/inputs.paths\`), so it lands in the promotion waiting room, not in \`${MAIN_BRANCH}\`. To promote by hand instead, promote in this pull request and retarget it to \`${MAIN_BRANCH}\`." >"$body"
  else
    printf '%s\n' "Retargeted to \`${MAIN_BRANCH}\`: this pull request no longer changes provider component inputs." >"$body"
  fi
  gh pr comment "$pr" --repo "$repo" --body-file "$body" || :
}

main "$@"
