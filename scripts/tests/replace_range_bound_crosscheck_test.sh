#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
# The ReplaceRange bound cross-check must refuse a work directory that already
# holds files: a stale build or provider copy left there would otherwise be
# reused, and the check could pass against old artifacts (echo#1334).
# The scratch directory lives under TMPDIR and is left to the system.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
cd "$root"
work=$(mktemp -d "${TMPDIR:-/tmp}/echo-rr-crosscheck-test.XXXXXX")

cat > "$work/compiler" <<'SH'
#!/usr/bin/env bash
touch "$(dirname "$0")/compiler-ran"
exit 1
SH
chmod +x "$work/compiler"
mkdir -p "$work/run/build-stale"

if bash scripts/replace-range-bound-crosscheck.sh "$work/compiler" \
  schemas/edict-provider/package/v1 "$work/run" >"$work/out.txt" 2>&1; then
  echo "crosscheck test: a non-empty work directory was accepted" >&2
  exit 1
fi
if [[ -e "$work/compiler-ran" ]]; then
  echo "crosscheck test: the compiler ran in a non-empty work directory" >&2
  exit 1
fi
if ! grep -q "work directory must be empty" "$work/out.txt"; then
  echo "crosscheck test: refusal does not name the cause" >&2
  sed 's/^/    /' "$work/out.txt" >&2
  exit 1
fi
echo "crosscheck test: ok"
