#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Tests scripts/promotion-guard.sh on throwaway git repositories (echo#1341):
# what a queue-to-main promotion pull request may contain.

set -euo pipefail

script_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
guard="${script_root}/../promotion-guard.sh"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.test
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.test
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

components=schemas/edict-provider/components/v1
package=schemas/edict-provider/package/v1

# A fresh repository with `main` and a `promotion-queue` branch at the same commit.
new_repo() {
  local dir="$tmp/$1"
  git init -q -b main "$dir"
  mkdir -p "$dir/$components" "$dir/$package" "$dir/src"
  echo base >"$dir/src/lib.rs"
  echo base >"$dir/$components/lowerer.echo-dpo.component.wasm"
  echo base >"$dir/$components/promotion.json"
  echo base >"$dir/$package/provider-manifest.echo.json"
  git -C "$dir" add -A
  git -C "$dir" commit -q -m base
  git -C "$dir" branch promotion-queue
  printf '%s' "$dir"
}

# merge_pr DIR NUMBER FILE: a feature branch changing FILE, merged into the
# queue with GitHub's merge-commit subject.
merge_pr() {
  local dir="$1" number="$2" file="$3"
  git -C "$dir" checkout -q -b "feature-$number" promotion-queue
  mkdir -p "$(dirname "$dir/$file")"
  echo "change $number" >"$dir/$file"
  git -C "$dir" add -A
  git -C "$dir" commit -q -m "feature $number"
  git -C "$dir" checkout -q promotion-queue
  git -C "$dir" merge -q --no-ff -m "Merge pull request #$number from someone/feature-$number" "feature-$number"
}

# promote DIR [EXTRA_FILE]: the promotion commit on the queue.
promote() {
  local dir="$1" extra="${2:-}"
  git -C "$dir" checkout -q promotion-queue
  echo promoted >"$dir/$components/lowerer.echo-dpo.component.wasm"
  echo promoted >"$dir/$components/promotion.json"
  echo promoted >"$dir/$package/provider-manifest.echo.json"
  if [[ -n "$extra" ]]; then
    mkdir -p "$(dirname "$dir/$extra")"
    echo sneaked >"$dir/$extra"
  fi
  git -C "$dir" add -A
  git -C "$dir" commit -q -m "chore(providers): promote components"
}

# run_guard DIR [BODY]: prints the guard's output, sets $status.
run_guard() {
  local dir="$1" body="${2:-}"
  local body_file="$tmp/body.md"
  printf '%s' "$body" >"$body_file"
  status=0
  out="$(cd "$dir" && "$guard" main promotion-queue "$body_file" 2>&1)" || status=$?
}

expect_ok() {
  [[ "$status" -eq 0 ]] || fail "$1: wanted exit 0, got $status: $out"
}

expect_refusal() {
  [[ "$status" -eq 1 ]] || fail "$1: wanted exit 1, got $status: $out"
  [[ "$out" == *"$2"* ]] || fail "$1: output lacks '$2': $out"
}

# A listed merge plus a promotion commit passes.
repo="$(new_repo ok)"
merge_pr "$repo" 12 crates/foo/src/lib.rs
merge_pr "$repo" 13 docs/a.md
promote "$repo"
run_guard "$repo" $'Merges:\n- #12\n- #13\n'
expect_ok "listed merges and a promotion"

# The body must list every merged pull request.
run_guard "$repo" $'Merges:\n- #12\n'
expect_refusal "an unlisted merge" "#13"

# A promotion commit that touches anything but the regenerated set is refused.
repo="$(new_repo extra)"
merge_pr "$repo" 12 crates/foo/src/lib.rs
promote "$repo" crates/foo/sneaked.rs
run_guard "$repo" $'- #12\n'
expect_refusal "a promotion touching other paths" "crates/foo/sneaked.rs"

# A commit on the queue that is not a merge and not a promotion is refused
# (a squash merge would look like this).
repo="$(new_repo squash)"
git -C "$repo" checkout -q promotion-queue
echo squashed >"$repo/src/lib.rs"
git -C "$repo" add -A
git -C "$repo" commit -q -m "feat: squashed change (#14)"
run_guard "$repo" $'- #14\n'
expect_refusal "a squash commit" "src/lib.rs"

# A merge that is not a pull request merge or a back-merge of main is refused.
repo="$(new_repo odd)"
git -C "$repo" checkout -q -b odd promotion-queue
echo odd >"$repo/src/odd.rs"
git -C "$repo" add -A
git -C "$repo" commit -q -m odd
git -C "$repo" checkout -q promotion-queue
git -C "$repo" merge -q --no-ff -m "Merge branch 'odd' into promotion-queue" odd
run_guard "$repo" ''
expect_refusal "an unnamed merge" "not a pull request merge"

# A back-merge of main into the queue is allowed, with main's own changes.
repo="$(new_repo back)"
git -C "$repo" checkout -q main
echo main-change >"$repo/docs.md"
git -C "$repo" add -A
git -C "$repo" commit -q -m "main moved"
git -C "$repo" checkout -q promotion-queue
merge_pr "$repo" 15 crates/foo/src/lib.rs
git -C "$repo" merge -q --no-ff -m "Merge branch 'main' into promotion-queue" main
promote "$repo"
run_guard "$repo" $'- #15\n'
expect_ok "a back-merge of main"

# An octopus merge is refused, whatever its subject.
repo="$(new_repo octopus)"
git -C "$repo" checkout -q -b oct-a promotion-queue
echo a >"$repo/src/a.rs"
git -C "$repo" add -A
git -C "$repo" commit -q -m a
git -C "$repo" checkout -q -b oct-b promotion-queue
echo b >"$repo/src/b.rs"
git -C "$repo" add -A
git -C "$repo" commit -q -m b
git -C "$repo" checkout -q promotion-queue
git -C "$repo" merge -q --no-ff -m "Merge pull request #16 from someone/oct" oct-a oct-b
run_guard "$repo" $'- #16\n'
expect_refusal "an octopus merge" "exactly two parents"

# A pull request merge whose second parent is already on main is not a pull
# request merge (a forged subject over a back-merge).
repo="$(new_repo forged)"
git -C "$repo" checkout -q main
echo main-change >"$repo/docs.md"
git -C "$repo" add -A
git -C "$repo" commit -q -m "main moved"
git -C "$repo" checkout -q promotion-queue
git -C "$repo" merge -q --no-ff -m "Merge pull request #17 from someone/forged" main
run_guard "$repo" $'- #17\n'
expect_refusal "a forged pull request subject" "already on main"

# The generation evidence that `regenerate --write` rewrites is allowed.
repo="$(new_repo evidence)"
promote "$repo" "schemas/edict-provider/package/v1/generated/evidence/review.provider-generation.json"
run_guard "$repo" ''
expect_ok "generation evidence in a promotion"

# The regenerated set is exact: a wasm elsewhere under schemas is refused.
repo="$(new_repo looseglob)"
promote "$repo" "schemas/edict-provider/elsewhere/evil.echo-dpo.component.wasm"
run_guard "$repo" ''
expect_refusal "a loose glob match" "evil.echo-dpo.component.wasm"

# An empty queue has nothing to promote.
repo="$(new_repo empty)"
run_guard "$repo" ''
expect_refusal "an empty queue" "nothing to promote"

echo "ok: promotion-guard"
