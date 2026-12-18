#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# MUTATION RUN, not conformance (flyingrobots/echo#1085, option 3).
#
# Copies the tree to a scratch directory, applies
# tests/ambyte-w9-conformance/mutations/low-u-guard-unpriced.patch there (the
# guard's price leaves the bound calculation shared by the compiler, lowerer,
# verifier and installation, so U' = M + 7), and runs the part
# `low_u_violation`. That part then rebuilds the package consistently from the
# mutated calculation, submits it publicly, runs `tick_once`, and requires
# `ChargeExceedsBound { charge: M + 8, bound: M + 7 }`, equal to the
# oracle's, with no reads and no proposal. The checked-out tree is never
# modified: the ordinary run (scripts/verify-ambyte-w9-conformance.sh) keeps
# rejecting unequal independent bounds.

set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
# The patch is overridable only to calibrate the job (a patch that leaves the
# effective price intact must make it fail).
readonly PATCH="${W9_MUTATION_PATCH:-tests/ambyte-w9-conformance/mutations/low-u-guard-unpriced.patch}"
readonly PART="part::low_u_violation"

scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
# Always its own target directory, inside the scratch copy: never shared with
# the ordinary run, whatever the caller exported.
export CARGO_TARGET_DIR="$scratch/target"

# One tar reads the whole list: xargs would split a long list across several
# tar invocations, whose concatenated archives the extractor stops reading
# after the first (tar: Cannot write: Broken pipe).
(cd "$ROOT" && git ls-files -z --cached --exclude-standard | grep -zv '^$' |
  while IFS= read -r -d '' file; do [[ -e "$file" ]] && printf '%s\0' "$file"; done |
  tar --null -T - -cf -) | tar -xf - -C "$scratch"

cd "$scratch"
git apply --check "$PATCH"
patch -p1 <"$PATCH"
if cmp -s "$ROOT/crates/echo-edict-semantic-bound/src/lib.rs" crates/echo-edict-semantic-bound/src/lib.rs; then
  echo "the mutation did not change the scratch copy" >&2
  exit 1
fi

log="$scratch/mutation.log"
W9_LOW_U_MUTATION=1 cargo +1.100.1 test --manifest-path tests/ambyte-w9-conformance/Cargo.toml --locked \
  --test w9_typed_read_conformance -- --exact "$PART" --nocapture 2>&1 | tee "$log"
if ! grep -q '^test result: ok\. 1 passed; 0 failed' "$log" || grep -q '^W9-FRONTIER ' "$log"; then
  echo "W9 low-U mutation run: the real runtime did not report the violation" >&2
  exit 1
fi
echo "W9 low-U mutation run: ChargeExceedsBound reported by the real tick (mutation evidence, not conformance)"
