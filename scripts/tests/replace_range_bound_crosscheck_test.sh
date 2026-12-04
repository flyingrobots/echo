#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
# Regression tests for scripts/replace-range-bound-crosscheck.sh (echo#1334).
# A stub compiler replays the compiler's JSONL shapes (edict.cli.diagnostic/v1
# and a terminal edict.cli.event/v1 status line), so each case runs in
# seconds. The real compiler runs in the host contract.
# The scratch directory lives under TMPDIR and is left to the system.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
cd "$root"
work=$(mktemp -d "${TMPDIR:-/tmp}/echo-rr-crosscheck-test.XXXXXX")
provider=schemas/edict-provider/package/v1

mkdir -p "$work/bin"
cat > "$work/bin/stub.py" <<'PY'
import json, os, sys
COMPACT = {"separators": (",", ":")}
STEPS, BYTES = 62392116, 139937630
mode = os.environ.get("STUB_MODE", "exact")
open(os.environ["STUB_LOG"], "a").write("ran\n")
request = json.loads(sys.stdin.readline())
def status(state, checked=0):
    print(json.dumps({"schema": "edict.cli.event/v1", "type": "status",
                      "status": state, "checked": checked}, **COMPACT))
def refuse(kind, message):
    print(json.dumps({"schema": "edict.cli.diagnostic/v1", "type": "diagnostic",
                      "severity": "error", "kind": kind, "message": message}, **COMPACT))
    if mode == "late-ok":
        accept()
    else:
        status("error")
        sys.exit(2)
def accept():
    os.makedirs(".build/application", exist_ok=True)
    for name in ("executable-operation-package.cbor", "verification-report.cbor"):
        open(f".build/application/{name}", "wb").write(b"\xa0")
    status("ok", 1)
    sys.exit(0)
if "lawpack" in request:
    os.makedirs("vendor/jedit-text-2", exist_ok=True)
    open("vendor/jedit-text-2/manifest.sha256", "w").write("sha256:" + "0" * 64)
    status("ok", 1)
    sys.exit(0)
lawpack = json.load(open("edict.lawpack.json"))["lawpack"]
(budget,) = lawpack["targetAdapters"][0]["budgets"].values()
(config,) = [r["value"] for r in lawpack["localResources"] if r["name"] == "echo-config"]
if budget["maxSteps"] < STEPS or budget["maxAllocatedBytes"] < BYTES:
    refuse("InvalidBound", f"shared-read Core work steps={STEPS}, "
           f"allocatedBytes={BYTES} exceeds operation budget")
if config["maxAllocatedBytes"] < BYTES:
    bound = "1399376300" if mode == "long-bound" else str(BYTES)
    refuse("ProviderLowererRefused", "provider lowerer refused application semantics: "
           f"configured maxAllocatedBytes {config['maxAllocatedBytes']} is below "
           f"the program's static allocation bound {bound}")
accept()
PY
cat > "$work/bin/amblicit" <<'SH'
#!/usr/bin/env bash
exec python3 "$(dirname "$0")/stub.py"
SH
chmod +x "$work/bin/amblicit"

# run <case> <compiler> <provider> <mode>: runs the cross-check in a fresh
# work directory; leaves its output in $work/<case>.out.
run() {
  local name="$1" compiler="$2" prov="$3" mode="$4"
  STUB_MODE="$mode" STUB_LOG="$work/$name.log" \
    bash scripts/replace-range-bound-crosscheck.sh "$compiler" "$prov" \
    "$work/$name.run" >"$work/$name.out" 2>&1
}
fail() {
  echo "crosscheck test: $1" >&2
  sed 's/^/    /' "$work/$2.out" >&2
  exit 1
}

# A non-empty work directory is refused before the compiler runs.
mkdir -p "$work/stale.run/build-stale"
if run stale "$work/bin/amblicit" "$provider" exact; then
  fail "a non-empty work directory was accepted" stale
fi
[[ ! -e "$work/stale.log" ]] || fail "the compiler ran in a non-empty work directory" stale
grep -q "work directory must be empty" "$work/stale.out" ||
  fail "the non-empty refusal does not name its cause" stale

# A compiler given relative to the caller's directory is still found after
# each build changes directory; the exact figures pass all four cases.
(cd "$work" && STUB_MODE=exact STUB_LOG="$work/relative.log" \
  bash "$root/scripts/replace-range-bound-crosscheck.sh" bin/amblicit \
  "$root/$provider" "$work/relative.run") >"$work/relative.out" 2>&1 ||
  fail "the exact figures failed with a relative compiler path" relative

# A failed input copy stops the case before the compiler builds it.
if run staging "$work/bin/amblicit" "$work/no-such-provider" exact; then
  fail "a missing provider package was accepted" staging
fi
[[ ! -e "$work/staging.log" ]] || fail "the compiler ran after the provider copy failed" staging

# A longer number that merely contains the bound is not the bound.
if run longbound "$work/bin/amblicit" "$provider" long-bound; then
  fail "static allocation bound 1399376300 was taken for 139937630" longbound
fi

# A refusal message that is not the terminal result does not count: the
# build that ends in status ok was admitted, not refused.
if run lateok "$work/bin/amblicit" "$provider" late-ok; then
  fail "a non-terminal refusal message was taken for a refusal" lateok
fi

echo "crosscheck test: ok"
