#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Classifies a pull request's changed paths: which base branch should it
# target, `promotion-queue` or `main` (echo#1343, design on echo#1336)?
#
# Usage: route-pr.sh [--incomplete] INPUTS_FILE [HEAD_CARGO_LOCK] < paths
#   INPUTS_FILE      the generated list of component inputs
#                    (schemas/edict-provider/components/v1/inputs.paths), read
#                    from a trusted revision of the base repository, never from
#                    the pull request.
#   HEAD_CARGO_LOCK  the pull request head's Cargo.lock, needed only when
#                    Cargo.lock is among the changed paths.
#   --incomplete     the caller could not list every changed path.
#   stdin            one changed path per line. A renamed file contributes both
#                    its old and its new path, which the caller must list.
# Output: `promotion-queue` when any path matches a `path` glob of the list, the
#         list itself changed, a closure `lock` entry is missing or different in
#         HEAD_CARGO_LOCK, or the input is incomplete; otherwise `main`.
#         A Cargo.lock change without HEAD_CARGO_LOCK is routed to the queue.
# Effects: none. Reads the files it is given; no network, no git.
# Exit: 0 branch printed, 1 unreadable list or lock, 2 usage.
# Glob syntax is the status script's: `**` matches any characters, `*` any
# characters except `/`, everything else is literal.

readonly QUEUE_BRANCH="promotion-queue"
readonly MAIN_BRANCH="main"
readonly LIST_PATH="schemas/edict-provider/components/v1/inputs.paths"

fail() {
  printf 'route-pr: %s\n' "$1" >&2
  exit 1
}

usage() {
  printf 'usage: route-pr.sh [--incomplete] INPUTS_FILE [HEAD_CARGO_LOCK] < paths\n' >&2
  exit 2
}

# Prints an anchored ERE for one glob (same rules as component-promotion-status.sh).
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

# Prints one `name version source checksum` line per package of a Cargo.lock.
lock_entries() {
  awk '
    function flush() {
      if (name != "" && checksum != "") print name, version, source, checksum
      name = ""; version = ""; source = ""; checksum = ""
    }
    /^\[\[package\]\]/ { flush(); next }
    /^name = "/     { name = $3; gsub(/"/, "", name) }
    /^version = "/  { version = $3; gsub(/"/, "", version) }
    /^source = "/   { source = $3; gsub(/"/, "", source) }
    /^checksum = "/ { checksum = $3; gsub(/"/, "", checksum) }
    END { flush() }
  ' "$1"
}

# Succeeds when every `lock` line of the list is an entry of the Cargo.lock.
closure_intact() {
  local list="$1"
  local lock="$2"
  local entries
  entries="$(lock_entries "$lock")" || fail "cannot read $lock"
  local line
  while IFS= read -r line; do
    [[ "$line" == "lock "* ]] || continue
    printf '%s\n' "$entries" | grep -qxF -- "${line#lock }" || return 1
  done <"$list"
  return 0
}

# Succeeds when the path matches a glob of the list or is the list itself.
matches_inputs() {
  local list="$1"
  local candidate="$2"
  [[ "$candidate" == "$LIST_PATH" ]] && return 0
  local line regex
  while IFS= read -r line; do
    [[ "$line" == "path "* ]] || continue
    regex="$(glob_regex "${line#path }")"
    if printf '%s\n' "$candidate" | grep -qE -- "^${regex}\$"; then
      return 0
    fi
  done <"$list"
  return 1
}

route() {
  local incomplete="$1"
  local list="$2"
  local lock="$3"
  local candidate lock_changed=0
  [[ -r "$list" ]] || fail "cannot read the inputs list $list"
  if [[ "$incomplete" == 1 ]]; then
    printf '%s\n' "$QUEUE_BRANCH"
    return 0
  fi
  while IFS= read -r candidate || [[ -n "$candidate" ]]; do
    [[ -n "$candidate" ]] || continue
    if [[ "$candidate" == "Cargo.lock" ]]; then
      lock_changed=1
    elif matches_inputs "$list" "$candidate"; then
      printf '%s\n' "$QUEUE_BRANCH"
      return 0
    fi
  done
  if [[ "$lock_changed" == 1 ]]; then
    if [[ -z "$lock" ]] || ! closure_intact "$list" "$lock"; then
      printf '%s\n' "$QUEUE_BRANCH"
      return 0
    fi
  fi
  printf '%s\n' "$MAIN_BRANCH"
}

main() {
  local incomplete=0
  if [[ "${1:-}" == "--incomplete" ]]; then
    incomplete=1
    shift
  fi
  [[ $# -ge 1 && $# -le 2 ]] || usage
  [[ "$1" != -* ]] || usage
  route "$incomplete" "$1" "${2:-}"
}

main "$@"
