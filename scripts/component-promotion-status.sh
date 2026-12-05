#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Prints the provider components' promotion state of a commit, without Rust.
# Twin of `cargo xtask provider-components status`; both compute the same
# input projection digest (echo#1338, xtask/src/provider_status.rs).
#
# Usage: component-promotion-status.sh [--digest] [REV]
#   REV       commit to inspect (default HEAD), in the current repository.
#   --digest  print the input projection digest of REV instead of the state.
# Requires: git, jq, and sha256sum or shasum.
# Output: `current` or `pending` (or the digest) on stdout; errors on stderr.
# Effects: none; reads git objects only.
# Exit: 0 current (or digest printed), 3 pending, 1 error, 2 usage.

readonly RECORD_PATH="schemas/edict-provider/components/v1/promotion.json"
readonly INPUTS_PATH="schemas/edict-provider/components/v1/inputs.paths"
readonly PROJECTION_VERSION="echo.provider-component-inputs/v1"

fail() {
  printf 'component-promotion-status: %s\n' "$1" >&2
  exit 1
}

usage() {
  printf 'usage: component-promotion-status.sh [--digest] [REV]\n' >&2
  exit 2
}

# Prints an anchored ERE for one generator glob: `**` is any characters,
# `*` any characters except `/`, everything else literal.
glob_regex() {
  local glob="$1"
  local out=""
  local i=0
  local char
  while [[ $i -lt ${#glob} ]]; do
    char="${glob:$i:1}"
    if [[ "$char" == "*" && "${glob:$((i + 1)):1}" == "*" ]]; then
      out+=".*"
      i=$((i + 2))
      continue
    fi
    case "$char" in
      "*") out+="[^/]*" ;;
      [][.\(\)+?{}\|^\$\\]) out+="\\$char" ;;
      *) out+="$char" ;;
    esac
    i=$((i + 1))
  done
  printf '%s' "$out"
}

sha256_stdin() {
  local line
  if command -v sha256sum >/dev/null 2>&1; then
    line="$(sha256sum)" || fail "sha256sum failed"
  else
    line="$(shasum -a 256)" || fail "shasum failed"
  fi
  printf '%s\n' "${line%% *}"
}

# Prints the projection lines (unsorted) of commit $1 under list text $2.
projection_lines() {
  local commit="$1"
  local list="$2"
  local line
  local alternation=""
  [[ "$list" != *$'\r'* ]] || fail "$INPUTS_PATH: carriage return in the list"
  while IFS= read -r line || [[ -n "$line" ]]; do
    case "$line" in
      "" | "#"*) ;;
      "path "*) alternation+="${alternation:+|}$(glob_regex "${line#path }")" ;;
      "lock "*) printf '%s\n' "$line" ;;
      *) fail "$INPUTS_PATH: unknown line $line" ;;
    esac
  done <<<"$list"
  [[ -n "$alternation" ]] || return 0
  local pattern="^(${alternation})\$"
  local entry
  local meta
  local path
  local tree
  local separators
  separators="$(git ls-tree -r -z --full-tree "$commit" | tr -dc '\036' | wc -c)" || fail "git ls-tree $commit failed"
  [[ "${separators// /}" == "0" ]] || fail "a tree path holds byte 0x1e, which this script cannot frame"
  tree="$(git ls-tree -r -z --full-tree "$commit" | tr '\0' '\036')" || fail "git ls-tree $commit failed"
  while IFS= read -r -d $'\036' entry; do
    meta="${entry%%$'\t'*}"
    path="${entry#*$'\t'}"
    [[ "$path" =~ $pattern ]] || continue
    [[ "$path" != *$'\n'* ]] || fail "input path holds a newline"
    if [[ "$path" == *[$'\x80'-$'\xff']* ]]; then
      printf '%s' "$path" | iconv -f UTF-8 -t UTF-8 >/dev/null 2>&1 || fail "an input path is not UTF-8"
    fi
    printf '%s %s\t%s\n' "${meta%% *}" "${meta##* }" "$path"
  done <<<"$tree"
}

inputs_digest() {
  local commit="$1"
  local list
  local lines
  local text
  local nuls
  nuls="$(git cat-file blob "$commit:$INPUTS_PATH" | tr -dc '\000' | wc -c)" || fail "$INPUTS_PATH is missing at $commit"
  [[ "${nuls// /}" == "0" ]] || fail "$INPUTS_PATH: NUL in the list"
  git cat-file blob "$commit:$INPUTS_PATH" | iconv -f UTF-8 -t UTF-8 >/dev/null 2>&1 || fail "$INPUTS_PATH at $commit is not UTF-8"
  list="$(git cat-file blob "$commit:$INPUTS_PATH")" || fail "$INPUTS_PATH is missing at $commit"
  lines="$(projection_lines "$commit" "$list")" || exit 1
  lines="$(printf '%s\n' "$lines" | LC_ALL=C sort -u | sed '/^$/d')" || fail "sort failed"
  text="$PROJECTION_VERSION"
  if [[ -n "$lines" ]]; then
    text+=$'\n'"$lines"
  fi
  printf '%s' "$text" | sha256_stdin
}

# Prints the record's `inputs` after the same validation xtask applies.
record_inputs() {
  local commit="$1"
  local record
  # The trailing x keeps the record's final newline through the substitution.
  record="$(git cat-file blob "$commit:$RECORD_PATH" && printf x)" || fail "$RECORD_PATH is missing at $commit"
  record="${record%x}"
  local canonical
  # Re-render in xtask's field order, so key order counts as in serde.
  canonical="$(jq --indent 2 '{
    apiVersion,
    g4: {
      runId: .g4.runId,
      sourceCommit: .g4.sourceCommit,
      lowererCandidateSha256: .g4.lowererCandidateSha256,
      verifierCandidateSha256: .g4.verifierCandidateSha256
    },
    inputs, lowererSha256, verifierSha256, packageArtifactSha256, manifestRawSha256
  }' <<<"$record" && printf x)" || fail "$RECORD_PATH at $commit is not valid JSON"
  [[ "${canonical%x}" == "$record" ]] || fail "$RECORD_PATH at $commit is not in its canonical form"
  local duplicates
  duplicates="$(jq -n --stream '[inputs | select(length == 2) | .[0]] | group_by(.) | map(select(length > 1)) | length' <<<"$record")" ||
    fail "$RECORD_PATH at $commit is not valid JSON"
  [[ "$duplicates" == "0" ]] || fail "$RECORD_PATH at $commit repeats a key"
  jq -er '
    def sha: type == "string" and test("^[0-9a-f]{64}$");
    select(
      type == "object"
      and (keys == ["apiVersion","g4","inputs","lowererSha256","manifestRawSha256","packageArtifactSha256","verifierSha256"])
      and .apiVersion == "echo.provider-component-promotion/v1"
      and (.g4 | type == "object")
      and (.g4 | keys == ["lowererCandidateSha256","runId","sourceCommit","verifierCandidateSha256"])
      and (.g4.runId | type == "number" and (tostring | test("^[0-9]{1,16}$")) and . < 9007199254740992)
      and (.g4.sourceCommit | type == "string" and test("^([0-9a-f]{40}|[0-9a-f]{64})$"))
      and ([.g4.lowererCandidateSha256, .g4.verifierCandidateSha256] | all(type == "array" and length == 2 and all(sha)))
      and ([.inputs, .lowererSha256, .verifierSha256, .packageArtifactSha256, .manifestRawSha256] | all(sha))
    ) | .inputs
  ' <<<"$record" || fail "$RECORD_PATH at $commit is not a valid promotion record"
}

main() {
  local mode="state"
  local rev=""
  while (($#)); do
    case "$1" in
      --digest) mode="digest" ;;
      --help | -h) usage ;;
      --) shift; break ;;
      -*) usage ;;
      *) [[ -z "$rev" ]] || usage; rev="$1" ;;
    esac
    shift
  done
  if (($#)); then
    [[ -z "$rev" && $# -eq 1 ]] || usage
    rev="$1"
  fi
  rev="${rev:-HEAD}"
  local commit
  commit="$(git rev-parse --verify --quiet "$rev^{commit}")" || fail "$rev is not a commit"
  local digest
  digest="$(inputs_digest "$commit")" || exit 1
  if [[ "$mode" == "digest" ]]; then
    printf '%s\n' "$digest"
    return 0
  fi
  local recorded
  recorded="$(record_inputs "$commit")" || exit 1
  if [[ "$recorded" == "$digest" ]]; then
    printf 'current\n'
  else
    printf 'pending\n'
    exit 3
  fi
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  set -euo pipefail
  export LC_ALL=C
  main "$@"
fi
