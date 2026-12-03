#!/usr/bin/env bash
# echo#1124 harness: build the revised rope ReplaceRange with the public
# compiler and write the exact provider lowering request to $OUT.
# Usage: build-request.sh <jedit-worktree> <echo-worktree> <amblicit-binary> <out-dir> <steps> <allocBytes>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
J=$1; E=$2; C=$3; OUT=$4; steps=$5; alloc=$6
R=$J/edict/replace-range
CONFIG_ALLOC=16777216 node "$here/rope-build.mjs" "$J" "$E" "$steps" "$alloc" 4194304 4194304
cd "$R/rope"
mkdir -p .build
[ -d .build/echo-provider ] || cp -R "$E/schemas/edict-provider/package/v1" .build/echo-provider
settings() { printf '{"schema":"edict.compiler.settings/v1","type":"compilerSettings","operation":"build","%s":"edict.%s.json"}\n' "$1" "$1"; }
settings lawpack | "$C" > "$OUT.lawpack.jsonl" 2>&1 || { tail -5 "$OUT.lawpack.jsonl"; exit 2; }
node -e "import('$R/tests/rope-modules.mjs').then(m => m.writePinnedRopeSources('$R/rope/src'))"
python3 - "$R/rope/edict.application.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d['coreCostSchedule'] = 'edict.core-cost/v2'
d['target']['pureIntrinsics']['catalog'] = 'generated/resources/resource.target-intrinsics-3.cbor'
json.dump(d, open(p, 'w'), indent=2)
PY
AMBLICIT_DUMP_REQUEST="$OUT" sh -c "$(declare -f settings); settings application | '$C'" > "$OUT.app.jsonl" 2>&1 || true
grep -o '"kind":"[A-Za-z]*"[^}]*message":"[^"]\{0,250\}' "$OUT.app.jsonl" | head -5 || true
