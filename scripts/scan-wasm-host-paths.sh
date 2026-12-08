#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Fails when any given file embeds an absolute host path. A published browser
# artifact must not leak the path of the machine that built it.
#
# Usage: scripts/scan-wasm-host-paths.sh FILE...
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "usage: $0 FILE..." >&2
  exit 2
fi

# Patterns are fixed strings: home directories, macOS users, CI runners, and
# Windows drive paths (a drive letter, a colon and a backslash).
patterns=('/home/' '/Users/' '/runner/' '/runneradmin/' '/root/' 'C:\')
status=0
for file in "$@"; do
  if [ ! -f "$file" ]; then
    echo "error: not a file: $file" >&2
    exit 2
  fi
  for pattern in "${patterns[@]}"; do
    count="$({ grep -a -o -F -- "$pattern" "$file" || true; } | wc -l | tr -d ' ')"
    if [ "$count" -gt 0 ]; then
      echo "FAIL: $file contains $count occurrence(s) of '$pattern'" >&2
      status=1
    fi
  done
done
if [ "$status" -eq 0 ]; then
  echo "ok: no absolute host paths in $*"
fi
exit "$status"
