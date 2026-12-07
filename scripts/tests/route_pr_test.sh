#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Fixture tests for scripts/route-pr.sh, the pull request router's classifier
# (echo#1343). Pure: no network, no git.

set -euo pipefail

script_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd -- "${script_root}/../.." && pwd)"
route="${repo_root}/scripts/route-pr.sh"
real_list="${repo_root}/schemas/edict-provider/components/v1/inputs.paths"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

cat >"$tmp/inputs.paths" <<'LIST'
# Generated fixture.
path .cargo/config*
path Cargo.toml
path crates/lowerer/**
path crates/lowerer/tests/fixtures/one.rs
path crates/core/Cargo.toml
path rust-toolchain*
path xtask/src/**
lock dep-a 1.0.0 registry+https://example.test/index aaaa
lock dep-b 2.0.0 registry+https://example.test/index bbbb
LIST

# The head Cargo.lock of a PR that leaves the closure alone.
cat >"$tmp/Cargo.lock.same" <<'LOCK'
version = 4

[[package]]
name = "dep-a"
version = "1.0.0"
source = "registry+https://example.test/index"
checksum = "aaaa"

[[package]]
name = "dep-b"
version = "2.0.0"
source = "registry+https://example.test/index"
checksum = "bbbb"

[[package]]
name = "unrelated"
version = "9.0.0"
source = "registry+https://example.test/index"
checksum = "uuuu"
LOCK

# An unrelated package bumped.
sed 's/9\.0\.0/9.1.0/; s/uuuu/uuuv/' "$tmp/Cargo.lock.same" >"$tmp/Cargo.lock.unrelated"
# A closure package bumped.
sed 's/1\.0\.0/1.0.1/; s/aaaa/aaab/' "$tmp/Cargo.lock.same" >"$tmp/Cargo.lock.bump"
# The same name and version resolved from another source.
sed '/dep-a/,/aaaa/s/example\.test/other.test/' "$tmp/Cargo.lock.same" >"$tmp/Cargo.lock.source"
# A closure package gone from the lock.
sed '/dep-b/,/bbbb/d' "$tmp/Cargo.lock.same" >"$tmp/Cargo.lock.gone"

# expect WANT PATHS_TEXT [ROUTE ARGS...]: routes the paths, wants a branch.
expect() {
  local want="$1" paths="$2" got
  shift 2
  got="$(printf '%b' "$paths" | "$route" "$tmp/inputs.paths" "$@")" ||
    fail "route exited $? for: $paths"
  [[ "$got" == "$want" ]] || fail "wanted '$want', got '$got' for: $paths"
}

# Docs only go to main.
expect main 'docs/topics/Foo.md\nREADME.md\n'
# A lowerer source goes to the queue; so does a mixed set.
expect promotion-queue 'crates/lowerer/src/lib.rs\n'
expect promotion-queue 'docs/a.md\ncrates/lowerer/src/lib.rs\nREADME.md\n'
# An exact path, a single-star glob and a toolchain file.
expect promotion-queue 'crates/lowerer/tests/fixtures/one.rs\n'
expect promotion-queue 'rust-toolchain.toml\n'
expect promotion-queue '.cargo/config.toml\n'
expect promotion-queue 'Cargo.toml\n'
# Glob edges: `*` stops at a slash, a neighbour name is not a match.
expect main 'crates/core/src/lib.rs\n'
expect promotion-queue 'crates/core/Cargo.toml\n'
expect main 'crates/core/Cargo.toml.bak\n'
expect main 'crates/lowerer-extra/src/lib.rs\n'
expect main 'xtask/Cargo.lock\n'
expect main '.cargo/sub/config.toml\n'
expect promotion-queue 'xtask/src/deep/er/mod.rs\n'
# Regex metacharacters in a path are literal.
expect main 'crates/core/CargoXtoml\n'

# A change to the generated list itself means the closure changed.
expect promotion-queue 'schemas/edict-provider/components/v1/inputs.paths\n'

# A rename counts on both sides: out of a component dir, into one.
expect promotion-queue 'docs/moved.rs\ncrates/lowerer/src/old.rs\n'
expect promotion-queue 'crates/lowerer/src/new.rs\ndocs/was.rs\n'
# No paths at all is docs-only.
expect main ''

# Cargo.lock: only entries of the closure count.
expect main 'Cargo.lock\n' "$tmp/Cargo.lock.same"
expect main 'Cargo.lock\n' "$tmp/Cargo.lock.unrelated"
expect promotion-queue 'Cargo.lock\n' "$tmp/Cargo.lock.bump"
expect promotion-queue 'Cargo.lock\n' "$tmp/Cargo.lock.source"
expect promotion-queue 'Cargo.lock\n' "$tmp/Cargo.lock.gone"
# A lock change without the head lock to read is routed conservatively.
expect promotion-queue 'Cargo.lock\n'
# A lock the PR did not touch is not read at all.
expect main 'docs/a.md\n' "$tmp/Cargo.lock.bump"

# Incomplete enumeration routes to the queue.
got="$(printf 'docs/a.md\n' | "$route" --incomplete "$tmp/inputs.paths")" ||
  fail "--incomplete exited $?"
[[ "$got" == promotion-queue ]] || fail "--incomplete wanted the queue, got '$got'"

# Usage errors exit 2, and a missing list is an error, not main.
status=0
"$route" </dev/null >/dev/null 2>&1 || status=$?
[[ "$status" -eq 2 ]] || fail "no list: wanted exit 2, got $status"
status=0
"$route" "$tmp/missing.paths" </dev/null >/dev/null 2>&1 || status=$?
[[ "$status" -eq 1 ]] || fail "missing list: wanted exit 1, got $status"

# The router reads the list the status script reads.
status_list="$(sed -n 's/^readonly INPUTS_PATH="\(.*\)"$/\1/p' "${repo_root}/scripts/component-promotion-status.sh")"
[[ "$status_list" == "schemas/edict-provider/components/v1/inputs.paths" ]] ||
  fail "status script reads another list: $status_list"
[[ "${real_list}" == "${repo_root}/${status_list}" ]] || fail "test reads another list"

# Every path line of the real list routes to the queue, and a docs page does
# not (the list and the classifier cannot drift apart).
count=0
real_lines="$(grep '^path ' "$real_list")"
while IFS= read -r line; do
  glob="${line#path }"
  sample="${glob//\*\*/deep/er/file}"
  sample="${sample//\*/name}"
  got="$(printf '%s\n' "$sample" | "$route" "$real_list")"
  [[ "$got" == promotion-queue ]] || fail "real list: '$sample' (from '$glob') routed to $got"
  count=$((count + 1))
done <<<"$real_lines"
((count > 20)) || fail "real list yielded only $count path lines"
got="$(printf 'docs/topics/ProviderComponentPromotion.md\n' | "$route" "$real_list")"
[[ "$got" == main ]] || fail "real list: docs routed to $got"

echo "ok: route-pr ($count real path globs)"
