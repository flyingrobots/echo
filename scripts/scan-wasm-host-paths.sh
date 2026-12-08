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

# Extended regular expressions: home directories, macOS users and temp roots,
# CI runner and container workspaces, and a Windows drive letter (a lone letter, any
# case) followed by a backslash. `src/private/` in a crate path is not a host path. A forward-slash drive form is not scanned, because it
# matches URL schemes such as `https:/`.
patterns=('/home/' '/Users/' '/runner/' '/runneradmin/' '/root/' '/tmp/' '/__w/' '/private/(var|tmp|Users)/' '/opt/' '(^|[^A-Za-z0-9])[A-Za-z]:\\')
status=0
for file in "$@"; do
  if [ ! -f "$file" ] || [ ! -r "$file" ]; then
    echo "error: not a readable file: $file" >&2
    exit 2
  fi
  for pattern in "${patterns[@]}"; do
    # grep exits 1 for no match and 2 for an error; only 1 is acceptable.
    gstatus=0
    hits="$(LC_ALL=C grep -a -o -E -e "$pattern" "$file")" || gstatus=$?
    if [ "$gstatus" -gt 1 ]; then
      echo "error: grep failed on $file" >&2
      exit 2
    fi
    if [ -n "$hits" ]; then
      count="$(printf '%s\n' "$hits" | wc -l | tr -d ' ')"
      echo "FAIL: $file contains $count occurrence(s) of '$pattern'" >&2
      status=1
    fi
  done
done
if [ "$status" -eq 0 ]; then
  echo "ok: no absolute host paths in $*"
fi
exit "$status"
