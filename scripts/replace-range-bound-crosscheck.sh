#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#
# Compiler bound = Echo bound for Jim's ReplaceRange (flyingrobots/echo#1334,
# ruling on flyingrobots/echo#1326). With the pinned compiler and this
# checkout's provider package:
#   1. at exactly 62,448,675 steps / 140,027,481 bytes the compiler admits the
#      program and Echo's checked lowerer and verifier accept it, with the
#      target configuration's maxAllocatedBytes equal to that byte bound;
#   2. one step or one byte less, the compiler refuses, naming its shared-read
#      Core work as exactly those figures;
#   3. with the configuration one byte below the bound, Echo's lowerer refuses,
#      naming its static allocation bound as 140,027,481.
# Usage: replace-range-bound-crosscheck.sh <amblicit> <provider-package> <work-dir>
set -euo pipefail

readonly STEPS=62448675
readonly BYTES=140027481
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
readonly FIXTURE="$ROOT/crates/warp-core/tests/fixtures/replace-range-bound-crosscheck/source"
# Each build runs the compiler from its own directory, so a relative path is
# resolved against the caller's directory here, and a bare name through PATH.
COMPILER="$1"
if [[ "$COMPILER" == */* ]]; then
  COMPILER="$(cd -- "$(dirname -- "$COMPILER")" && pwd)/$(basename -- "$COMPILER")"
else
  COMPILER="$(command -v -- "$COMPILER")" ||
    { echo "replace-range-bound-crosscheck: compiler not found: $1" >&2; exit 2; }
fi
readonly COMPILER PROVIDER="$2" WORK="$3"

# Each build reuses nothing: a stale build or provider copy left in the work
# directory could otherwise stand in for this run's artifacts.
if [[ -e "$WORK" && -n "$(ls -A -- "$WORK")" ]]; then
  echo "replace-range-bound-crosscheck: work directory must be empty: $WORK" >&2
  exit 2
fi

# Builds ReplaceRange in a fresh copy with the given Core budget and
# configured allocation; prints the build's last diagnostic message, or `ok`.
build() {
  local steps="$1" bytes="$2" configured="$3" dir="$WORK/build-$1-$2-$3"
  # `build` runs in a command substitution, where errexit does not apply,
  # so each staging step is checked before the compiler can run.
  { mkdir -p "$dir/.build" && cp -R "$FIXTURE/." "$dir/" &&
    cp -R "$PROVIDER" "$dir/.build/echo-provider"; } || { echo "input staging failed"; return 0; }
  python3 - "$dir" "$steps" "$bytes" "$configured" <<'PY'
import json, sys
root, steps, bytes_, configured = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
path = f"{root}/edict.lawpack.json"
document = json.load(open(path))
lawpack = document["lawpack"]
(budget,) = lawpack["targetAdapters"][0]["budgets"].values()
budget["maxSteps"], budget["maxAllocatedBytes"] = steps, bytes_
(config,) = [r["value"] for r in lawpack["localResources"] if r["name"] == "echo-config"]
config["budgetCeiling"]["steps"] = steps
config["maxAllocatedBytes"] = configured
json.dump(document, open(path, "w"), indent=2)
PY
  [[ $? -eq 0 ]] || { echo "budget edit failed"; return 0; }
  (cd "$dir" && printf '%s\n' '{"schema":"edict.compiler.settings/v1","type":"compilerSettings","operation":"build","lawpack":"edict.lawpack.json"}' |
    "$COMPILER" > lawpack.jsonl 2>&1) || { echo "lawpack build failed"; tail -3 "$dir/lawpack.jsonl" >&2; return 0; }
  python3 - "$dir" <<'PY'
# Re-pins each module's imports, as Jedit's `writePinnedRopeSources` does:
# the lawpack manifest digest, then each `use module` to its dependency's
# source digest (sha256 of canonical CBOR ["edict.digest/v1",
# "edict.source/v1", source bytes]).
import hashlib, re, sys
root = sys.argv[1]
modules = [("Octets", "octets@1"), ("Codec", "codec@1"), ("Identity", "identity@1"),
           ("Rope", "rope@1"), ("Flat", "flat@1"), ("Closure", "closure@1"),
           ("Build", "build@1"), ("Proposal", "proposal@1"), ("Plan", "plan@1"),
           ("ReplaceRange", "replace_range@2")]
def head(major, n):
    if n < 24: return bytes([major << 5 | n])
    if n < 256: return bytes([major << 5 | 24, n])
    if n < 65536: return bytes([major << 5 | 25]) + n.to_bytes(2, "big")
    return bytes([major << 5 | 26]) + n.to_bytes(4, "big")
def digest(source):
    parts = [b"edict.digest/v1", b"edict.source/v1"]
    data = head(4, 3) + b"".join(head(3, len(p)) + p for p in parts) + head(2, len(source)) + source
    return "sha256:" + hashlib.sha256(data).hexdigest()
lawpack = open(f"{root}/vendor/jedit-text-2/manifest.sha256").read().strip()
digests = {}
for name, coordinate in modules:
    path = f"{root}/src/{name}.edict"
    lines = open(path, "rb").read().decode().split("\n")
    out = []
    for line in lines:
        if line.startswith("use lawpack jedit.text@2 "):
            line = re.sub(r'digest "sha256:[0-9a-f]{64}"', f'digest "{lawpack}"', line)
        m = re.match(r'^use module (\S+) digest "sha256:[0-9a-f]{64}" as ', line)
        if m:
            line = re.sub(r'digest "sha256:[0-9a-f]{64}"', f'digest "{digests[m.group(1)]}"', line)
        out.append(line)
    pinned = "\n".join(out).encode()
    open(path, "wb").write(pinned)
    digests[f"jedit.text.{coordinate}"] = digest(pinned)
PY
  [[ $? -eq 0 ]] || { echo "source re-pin failed"; return 0; }
  (cd "$dir" && printf '%s\n' '{"schema":"edict.compiler.settings/v1","type":"compilerSettings","operation":"build","application":"edict.application.json"}' |
    "$COMPILER" > application.jsonl 2>&1) || true
  python3 - "$dir" <<'PY' || echo "result parse failed"
# Prints the build's outcome from its terminal status line: `ok` when it
# admitted the program and both artifacts exist (Echo's lowerer and its
# separate verifier ran); otherwise `<kind>: <message>` of its first error,
# with a lowerer refusal reduced to the static allocation bound it names.
import json, os, re, sys
root = sys.argv[1]
records = []
for line in open(f"{root}/application.jsonl"):
    try:
        records.append(json.loads(line))
    except ValueError:
        pass
statuses = [r for r in records if r.get("type") == "status"]
if not statuses or records[-1] is not statuses[-1]:
    print("no terminal status")
    sys.exit()
terminal = statuses[-1]
artifacts = [f"{root}/.build/application/{n}" for n in
             ("executable-operation-package.cbor", "verification-report.cbor")]
if terminal.get("status") == "ok":
    ok = terminal.get("checked", 0) >= 1 and all(
        os.path.isfile(a) and os.path.getsize(a) > 0 for a in artifacts)
    print("ok" if ok else "ok without artifacts")
    sys.exit()
errors = [r for r in records if r.get("type") == "diagnostic" and r.get("severity") == "error"]
if not errors:
    print(f"status {terminal.get('status')} without a diagnostic")
    sys.exit()
first = errors[0]
bound = re.search(r"static allocation bound (\d+)\b", first.get("message", ""))
if first.get("kind") == "ProviderLowererRefused" and bound:
    print(f"ProviderLowererRefused: static allocation bound {bound.group(1)}")
else:
    print(f"{first.get('kind')}: {first.get('message')}")
PY
}

expect() {
  local name="$1" want="$2" got="$3"
  if [[ "$got" != "$want" ]]; then
    echo "replace-range-bound-crosscheck: $name: expected '$want', got '$got'" >&2
    exit 1
  fi
  echo "replace-range-bound-crosscheck: $name: ok"
}

mkdir -p "$WORK"
readonly WORK_REPORT="InvalidBound: shared-read Core work steps=$STEPS, allocatedBytes=$BYTES exceeds operation budget"
expect "admitted at the bound" "ok" "$(build "$STEPS" "$BYTES" "$BYTES")"
expect "one step below" "$WORK_REPORT" "$(build "$((STEPS - 1))" "$BYTES" "$BYTES")"
expect "one byte below" "$WORK_REPORT" "$(build "$STEPS" "$((BYTES - 1))" "$BYTES")"
expect "configuration one byte below" "ProviderLowererRefused: static allocation bound $BYTES" \
  "$(build "$STEPS" "$BYTES" "$((BYTES - 1))")"
