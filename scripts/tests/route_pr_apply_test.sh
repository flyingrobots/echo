#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Tests scripts/route-pr-apply.sh against stub `gh` and `git` commands
# (echo#1343): which calls it makes for each kind of pull request.

set -euo pipefail

script_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd -- "${script_root}/../.." && pwd)"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# A scratch checkout: the scripts under test, the real input list, a stub
# status script, and stub gh and git commands first on PATH.
work="$tmp/work"
mkdir -p "$work/scripts" "$work/schemas/edict-provider/components/v1" "$tmp/bin"
cp "$repo_root/scripts/route-pr.sh" "$repo_root/scripts/route-pr-apply.sh" "$work/scripts/"
cp "$repo_root/schemas/edict-provider/components/v1/inputs.paths" \
  "$work/schemas/edict-provider/components/v1/inputs.paths"

cat >"$work/scripts/component-promotion-status.sh" <<'EOF'
#!/usr/bin/env bash
cat "$FIX/status"
EOF

cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
case "$1" in
  fetch) exit 0 ;;
  rev-parse) cat "$FIX/fetched" ;;
  *) exit 1 ;;
esac
EOF

cat >"$tmp/bin/gh" <<'EOF'
#!/usr/bin/env bash
# Stub gh: answers from $FIX, logs mutations to $FIX/calls.
case "$1" in
  pr)
    printf '%s\n' "$*" >>"$FIX/calls"
    ;;
  api)
    shift
    args="$*"
    case "$args" in
      *branches/promotion-queue*) [[ -e "$FIX/queue-exists" ]] ;;
      *pulls/*/files*) cat "$FIX/files.json" ;;
      *contents/Cargo.lock*) cat "$FIX/Cargo.lock" ;;
      *--jq*)
        n=$(($(cat "$FIX/reads" 2>/dev/null || echo 0)))
        echo $((n + 1)) >"$FIX/reads"
        expr="${args##*--jq }"
        jq -r "$expr" "$FIX/pr-again.json"
        ;;
      *pulls/*) cat "$FIX/pr.json" ;;
      *) exit 1 ;;
    esac
    ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$work/scripts/"*.sh "$tmp/bin/git" "$tmp/bin/gh"

sha="1111111111111111111111111111111111111111"

# scenario NAME BASE HEAD_REF HEAD_REPO FILES_JSON [options...]; prints calls.
scenario() {
  local name="$1" base="$2" head_ref="$3" head_repo="$4" files="$5"
  export FIX="$tmp/fix-$name"
  mkdir -p "$FIX"
  : >"$FIX/calls"
  local count
  count="$(jq 'length' <<<"$files")"
  jq -n --arg base "$base" --arg ref "$head_ref" --arg repo "$head_repo" --arg sha "$sha" \
    --argjson n "$count" \
    '{base: {ref: $base}, head: {sha: $sha, ref: $ref, repo: {full_name: $repo}}, changed_files: $n}' \
    >"$FIX/pr.json"
  cp "$FIX/pr.json" "$FIX/pr-again.json"
  printf '%s\n' "$files" >"$FIX/files.json"
  printf 'pending\n' >"$FIX/status"
  printf '%s\n' "$sha" >"$FIX/fetched"
  touch "$FIX/queue-exists"
}

run() {
  local name="${FIX##*fix-}"
  (cd "$work" && PATH="$tmp/bin:$PATH" ROUTING_MODE="${MODE:-enforce}" scripts/route-pr-apply.sh flyingrobots/echo 7) >"$FIX/out" 2>&1 ||
    fail "$FIX: exited $?: $(cat "$FIX/out")"
  [[ -z "${ROUTE_TEST_DEBUG:-}" ]] || sed "s|^|  [$name] |" "$FIX/out" >&2
}

calls() { cat "$FIX/calls"; }

lowerer='[{"filename":"crates/echo-edict-provider-lowerer/src/lib.rs"}]'
docs='[{"filename":"docs/topics/Foo.md"}]'

# A component source PR into main moves to the queue and says why.
scenario source main feat/x flyingrobots/echo "$lowerer"
run
[[ "$(calls)" == *"pr edit 7 --repo flyingrobots/echo --base promotion-queue"* ]] || fail "source: no retarget: $(calls)"
[[ "$(calls)" == *"pr comment 7"* ]] || fail "source: no comment"

# A docs-only PR into main stays.
scenario docs main feat/x flyingrobots/echo "$docs"
run
[[ -z "$(calls)" ]] || fail "docs on main: unexpected calls: $(calls)"

# A docs-only PR into the queue moves back to main.
scenario back promotion-queue feat/x flyingrobots/echo "$docs"
run
[[ "$(calls)" == *"--base main"* ]] || fail "docs on queue: no retarget to main: $(calls)"

# A component PR already on the queue stays.
scenario queued promotion-queue feat/x flyingrobots/echo "$lowerer"
run
[[ -z "$(calls)" ]] || fail "source on queue: unexpected calls: $(calls)"

# A rename out of a component directory counts on its old path.
scenario rename main feat/x flyingrobots/echo \
  '[{"filename":"docs/moved.rs","previous_filename":"crates/echo-edict-provider-lowerer/src/old.rs"}]'
run
[[ "$(calls)" == *"--base promotion-queue"* ]] || fail "rename: old path not counted: $(calls)"

# The promotion (queue to main) and a back-merge are never retargeted.
scenario promotion main promotion-queue flyingrobots/echo "$lowerer"
run
[[ -z "$(calls)" ]] || fail "promotion PR: unexpected calls: $(calls)"
scenario backmerge promotion-queue back-merge/main-1 flyingrobots/echo "$docs"
run
[[ -z "$(calls)" ]] || fail "back-merge PR: unexpected calls: $(calls)"
scenario promote promotion-queue promote/6d8216dc135e flyingrobots/echo \
  '[{"filename":"schemas/edict-provider/components/v1/promotion.json"}]'
run
[[ -z "$(calls)" ]] || fail "promote/* PR into the queue: unexpected calls: $(calls)"
# A fork cannot borrow the exemption by naming its branch.
scenario fork main promotion-queue someone/echo "$lowerer"
run
[[ "$(calls)" == *"--base promotion-queue"* ]] || fail "fork: exemption borrowed: $(calls)"

# A hand-promoted PR (status current) keeps main.
scenario hand main feat/x flyingrobots/echo "$lowerer"
printf 'current\n' >"$FIX/status"
run
[[ -z "$(calls)" ]] || fail "hand promotion: unexpected calls: $(calls)"
# ... unless the fetched head is not the one listed.
printf '2222222222222222222222222222222222222222\n' >"$FIX/fetched"
run
[[ "$(calls)" == *"--base promotion-queue"* ]] || fail "stale fetch: kept main: $(calls)"

# No queue branch: nothing to route to.
scenario noqueue main feat/x flyingrobots/echo "$lowerer"
mv "$FIX/queue-exists" "$FIX/queue-gone"
run
[[ -z "$(calls)" ]] || fail "no queue: unexpected calls: $(calls)"

# A short listing is incomplete: route to the queue.
scenario short main feat/x flyingrobots/echo "$docs"
jq '.changed_files = 400' "$FIX/pr.json" >"$FIX/pr.tmp" && cp "$FIX/pr.tmp" "$FIX/pr.json"
cp "$FIX/pr.json" "$FIX/pr-again.json"
run
[[ "$(calls)" == *"--base promotion-queue"* ]] || fail "short listing: not routed to the queue: $(calls)"

# The head moved while routing: no retarget.
scenario moved main feat/x flyingrobots/echo "$lowerer"
jq '.head.sha = "3333333333333333333333333333333333333333"' "$FIX/pr.json" >"$FIX/pr-again.json"
run
[[ -z "$(calls)" ]] || fail "moved head: unexpected calls: $(calls)"

# A PR into another branch is left alone.
scenario other release/1 feat/x flyingrobots/echo "$lowerer"
run
[[ -z "$(calls)" ]] || fail "other base: unexpected calls: $(calls)"

# Advisory mode (the default) never retargets and never comments, whatever it
# would decide: nothing reaches the queue before activation.
scenario advisory main feat/x flyingrobots/echo "$lowerer"
MODE=advisory run
[[ -z "$(calls)" ]] || fail "advisory mode retargeted: $(calls)"
[[ "$(cat "$FIX/out")" == *"advisory"* ]] || fail "advisory mode did not say what it would do"
scenario advisory2 promotion-queue feat/x flyingrobots/echo "$docs"
MODE=advisory run
[[ -z "$(calls)" ]] || fail "advisory mode retargeted off the queue: $(calls)"
# An unset mode is advisory.
scenario unset main feat/x flyingrobots/echo "$lowerer"
(cd "$work" && env -u ROUTING_MODE PATH="$tmp/bin:$PATH" scripts/route-pr-apply.sh flyingrobots/echo 7) >"$FIX/out" 2>&1
[[ -z "$(calls)" ]] || fail "default mode retargeted: $(calls)"

echo "ok: route-pr-apply"
