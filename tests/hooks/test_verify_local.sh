#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.." || exit 1

PASS=0
FAIL=0

pass() {
  echo "  PASS: $1"
  PASS=$((PASS + 1))
}

fail() {
  echo "  FAIL: $1"
  FAIL=$((FAIL + 1))
}

if grep -R -q -- 'cargo clippy -p warp-core --bin gen_sin_qtr_lut' .github/workflows; then
  fail "CI workflow binary clippy should follow gen_sin_qtr_lut to warp-math"
else
  pass "CI workflow binary clippy follows gen_sin_qtr_lut to warp-math"
fi
if grep -q -- 'cargo clippy -p warp-math --all-targets -- -D warnings -D missing_docs' .github/workflows/ci.yml; then
  pass "CI clippy covers all warp-math targets"
else
  fail "CI clippy should cover all warp-math targets"
fi
if grep -q -- 'cargo test -p warp-math --features det_fixed' .github/workflows/ci.yml; then
  pass "CI runs the fixed warp-math integration tests directly"
else
  fail "CI must run warp-math det_fixed tests, not only the dependent warp-core crate"
fi
if grep -q -- 'cargo clippy -p warp-math --all-targets --features det_fixed -- -D warnings -D missing_docs' .github/workflows/ci.yml; then
  pass "CI strictly lints fixed warp-math integration tests"
else
  fail "CI must lint warp-math det_fixed tests and adapters directly"
fi
if grep -q -- 'cargo +1.100.1 clippy -p echo-edict-provider-lowerer --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs' .github/workflows/ci.yml; then
  pass "CI clippy covers the wasm-only Edict provider adapter"
else
  fail "CI clippy should cover the wasm-only Edict provider adapter"
fi
if awk '
  /^permissions:$/ { in_permissions = 1; next }
  in_permissions && /^[^[:space:]]/ { in_permissions = 0 }
  in_permissions && /^[[:space:]]+contents:[[:space:]]+read$/ { found = 1 }
  END { exit(found ? 0 : 1) }
' .github/workflows/ci.yml; then
  pass "CI workflow declares least-privilege contents read permissions"
else
  fail "CI workflow should declare least-privilege contents read permissions"
fi
if grep -R -q -- 'cargo test -p warp-core --features golden_prng --test prng_golden_regression' .github/workflows; then
  fail "CI workflow PRNG golden regression should run from warp-math"
else
  pass "CI workflow PRNG golden regression runs from warp-math"
fi
if grep -R -q -- 'cargo test -p warp-core --test trig_golden_vectors' .github/workflows; then
  fail "determinism workflow trig golden vectors should run from warp-math"
else
  pass "determinism workflow trig golden vectors run from warp-math"
fi
if grep -R -q -- 'cargo test -p warp-core --test deterministic_sin_cos_tests' .github/workflows; then
  fail "determinism workflow sin/cos tests should run from warp-math"
else
  pass "determinism workflow sin/cos tests run from warp-math"
fi
if grep -q -- 'cargo build --release --target wasm32-unknown-unknown -p warp-wasm --features engine' .github/workflows/det-gates.yml \
  && grep -q -- '--remap-path-prefix=${repo_root}=/workspace' .github/workflows/det-gates.yml; then
  pass "WASM reproducibility gate remaps checkout paths for warp-wasm"
else
  fail "WASM reproducibility gate should remap checkout paths for warp-wasm"
fi
if grep -q 'crates/warp-math' det-policy.yaml; then
  pass "determinism policy classifies warp-math explicitly"
else
  fail "determinism policy should classify warp-math explicitly"
fi
if grep -q 'PATHS_DEFAULT=.*crates/warp-math' scripts/ban-globals.sh; then
  pass "global-state guard scans warp-math by default"
else
  fail "global-state guard should scan warp-math by default"
fi
if grep -q 'PATHS_DEFAULT=.*crates/warp-math' scripts/ban-nondeterminism.sh; then
  pass "nondeterminism guard scans warp-math by default"
else
  fail "nondeterminism guard should scan warp-math by default"
fi
if grep -Fq '\bstd::thread::available_parallelism\b' scripts/ban-nondeterminism.sh; then
  pass "nondeterminism guard rejects ambient host parallelism probes"
else
  fail "nondeterminism guard should reject ambient host parallelism probes"
fi
if grep -Fq '\bstd::fs(::|[[:space:]]*[;,{])' scripts/ban-nondeterminism.sh \
  && grep -Fq '\bstd::env(::|[[:space:]]*[;,{])' scripts/ban-nondeterminism.sh \
  && grep -Fq '\bstd::process(::|[[:space:]]*[;,{])' scripts/ban-nondeterminism.sh; then
  pass "nondeterminism guard rejects env/fs/process namespace imports"
else
  fail "nondeterminism guard should reject env/fs/process namespace imports"
fi
if scripts/check-warp-core-serialization-boundaries.sh >/dev/null 2>&1; then
  pass "warp-core keeps serde and serialization plumbing at explicit boundaries"
else
  fail "warp-core must not expose direct serde or non-boundary serialization plumbing"
fi
if DETERMINISM_FORCE_NO_RG=1 scripts/check-warp-core-serialization-boundaries.sh >/dev/null 2>&1; then
  pass "warp-core serialization guard works without ripgrep"
else
  fail "warp-core serialization guard should work without ripgrep"
fi
if DETERMINISM_FORCE_NO_RG=1 scripts/ban-nondeterminism.sh >/dev/null 2>&1; then
  pass "nondeterminism guard works without ripgrep"
else
  fail "nondeterminism guard should work without ripgrep"
fi

guard_tmp="$(mktemp -d)"
trap 'rm -rf "$guard_tmp"' EXIT
mkdir -p "$guard_tmp/scripts/lib" "$guard_tmp/crates/warp-core/src"
cp scripts/ban-nondeterminism.sh "$guard_tmp/scripts/ban-nondeterminism.sh"
cp scripts/check-warp-core-serialization-boundaries.sh \
  "$guard_tmp/scripts/check-warp-core-serialization-boundaries.sh"
cp scripts/lib/determinism-scan.sh "$guard_tmp/scripts/lib/determinism-scan.sh"
cat >"$guard_tmp/crates/warp-core/Cargo.toml" <<'EOF'
[package]
name = "warp-core"
version = "0.0.0"
EOF
cat >"$guard_tmp/crates/warp-core/src/lib.rs" <<'EOF'
use std::{
    env,
    fs,
    process,
};
use std::collections::{HashMap, HashSet};
use std::thread as host_thread;
use rustc_hash::FxHashMap;

type BadMap = HashMap<u64, u64>;
type BadSet = HashSet<u64>;
type BadFx = FxHashMap<u64, u64>;

pub fn leak() {
    let _ = env::var("ECHO_WORKERS");
    let _ = fs::read("x");
    let _ = process::id();
    let _ = host_thread::available_parallelism();
}
EOF
if (
  cd "$guard_tmp" &&
    DETERMINISM_PATHS=crates/warp-core bash scripts/ban-nondeterminism.sh >/dev/null 2>&1
); then
  fail "nondeterminism guard should reject grouped std imports and unqualified unordered containers"
else
  pass "nondeterminism guard rejects grouped std imports and unqualified unordered containers"
fi

rm -f "$guard_tmp/scripts/check-warp-core-serialization-boundaries.sh"
cat >"$guard_tmp/crates/warp-core/src/lib.rs" <<'EOF'
pub fn ok() {}
EOF
missing_guard_output="$(
  cd "$guard_tmp" &&
    DETERMINISM_PATHS=crates/warp-core bash scripts/ban-nondeterminism.sh 2>&1 || true
)"
if printf '%s\n' "$missing_guard_output" | grep -q 'missing required guard'; then
  pass "nondeterminism guard fails closed when serialization guard is missing"
else
  fail "nondeterminism guard should fail closed when serialization guard is missing"
fi

extract_log_section() {
  local section="$1"
  local content="$2"
  printf '%s\n' "$content" | awk -v header="--- ${section} ---" '
    $0 == header { flag = 1; next }
    /^--- .* ---$/ && flag { exit }
    flag { print }
  '
}

run_detect() {
  local tmp
  tmp="$(mktemp)"
  printf '%s\n' "$@" >"$tmp"
  VERIFY_CHANGED_FILES_FILE="$tmp" scripts/verify-local.sh detect
  rm -f "$tmp"
}

run_detect_pre_commit() {
  local tmp
  tmp="$(mktemp)"
  printf '%s\n' "$@" >"$tmp"
  VERIFY_CHANGED_FILES_FILE="$tmp" VERIFY_STAMP_SUBJECT="test-index-tree" scripts/verify-local.sh detect-pre-commit
  rm -f "$tmp"
}

run_fixture_detect() {
  local mode="$1"
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts" "$tmp/crates/warp-core/src"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"
  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  (
    cd "$tmp"
    git init -q
    git config user.name "verify-local-test"
    git config user.email "verify-local-test@example.com"
    git config commit.gpgsign false
    git branch -M main
    printf '%s\n' 'pub fn anchor() {}' > crates/warp-core/src/lib.rs
    git add rust-toolchain.toml crates/warp-core/src/lib.rs
    git commit -qm "base"

    case "$mode" in
      branch-delete)
        git checkout -qb feat/delete
        git rm -q crates/warp-core/src/lib.rs
        git commit -qm "delete critical file"
        ./scripts/verify-local.sh detect
        ;;
      pre-commit-delete)
        git checkout -qb feat/delete
        git rm -q crates/warp-core/src/lib.rs
        ./scripts/verify-local.sh detect-pre-commit
        ;;
      *)
        echo "unknown fixture mode: $mode" >&2
        exit 1
        ;;
    esac
  )

  rm -rf "$tmp"
}

run_fake_verify() {
  local mode="$1"
  local changed_file="$2"
  local lane_mode="${3:-parallel}"
  local use_nextest="${4:-0}"
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts/hooks" "$tmp/bin" "$tmp/.git" "$tmp/.githooks" "$tmp/tests/hooks"
  mkdir -p "$tmp/crates/warp-core/src" "$tmp/crates/warp-core/tests/common" "$tmp/crates/warp-math/src" "$tmp/crates/bin-only/src"
  mkdir -p "$tmp/crates/warp-math/src/bin"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"
  cat >"$tmp/scripts/verify-edict-provider-host-v1.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "edict-provider-host-v1" >>"$VERIFY_FAKE_HOOK_LOG"
EOF
  chmod +x "$tmp/scripts/verify-edict-provider-host-v1.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/crates/warp-core/Cargo.toml" <<'EOF'
[package]
name = "warp-core"
version = "0.0.0"
edition = "2021"

[[test]]
name = "causal_anchor_external_consumer_tests"
required-features = ["native_rule_bootstrap", "trusted_runtime"]

# Mapped in verify-local.sh to host_test; the manifest adds a requirement
# the mapping does not know, over a multiline array.
[[test]]
name = "optic_invocation_admission_tests"
required-features = [
    "manifest_only_feature", # declared only here
    "host_test",
]

[[test]]
name = "parallel_engine_integration_multiwarp"
required-features = ["delta_validate"]

[[test]]
name = "parallel_merge_tripwire"
required-features = ["delta_validate"]

[[test]]
name = "parallel_merge_warpopkey"
required-features = ["delta_validate"]

[[test]]
name = "parallel_openportal_rules"
required-features = ["delta_validate"]

[[test]]
name = "parallel_stress_multiwarp"
required-features = ["delta_validate"]
EOF
  printf '%s\n' 'pub fn anchor() {}' >"$tmp/crates/warp-core/src/lib.rs"
  printf '%s\n' '#[cfg(test)] mod tests { #[test] fn ok() {} }' >"$tmp/crates/warp-core/src/observation.rs"
  printf '%s\n' '#[cfg(test)] mod tests { #[test] fn ok() {} }' >"$tmp/crates/warp-core/src/trusted_runtime_host.rs"
  printf '%s\n' 'pub fn helper() {}' >"$tmp/crates/warp-core/tests/common/mod.rs"

  cat >"$tmp/crates/warp-math/Cargo.toml" <<'EOF'
[package]
name = "warp-math"
version = "0.0.0"
edition = "2021"
EOF
  printf '%s\n' 'pub fn anchor() {}' >"$tmp/crates/warp-math/src/lib.rs"
  printf '%s\n' '#[cfg(test)] mod tests { #[test] fn ok() {} }' >"$tmp/crates/warp-math/src/prng.rs"
  printf '%s\n' 'pub fn no_inline_tests() {}' >"$tmp/crates/warp-math/src/mat4.rs"
  printf '%s\n' '#[test] fn root_level_is_not_a_module_tests_filter() {}' >"$tmp/crates/warp-math/src/root_level_test.rs"
  printf '%s\n' '#[cfg(test)] mod fixture_tests { #[test] fn ok() {} }' >"$tmp/crates/warp-math/src/fixture_tests.rs"
  printf '%s\n' 'fn main() {}' >"$tmp/crates/warp-math/src/bin/gen_sin_qtr_lut.rs"

  cat >"$tmp/crates/bin-only/Cargo.toml" <<'EOF'
[package]
name = "bin-only"
version = "0.0.0"
edition = "2021"
EOF
  cat >"$tmp/crates/bin-only/src/main.rs" <<'EOF'
fn main() {}
EOF

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s|%s\n' "${CARGO_TARGET_DIR:-}" "$*" >>"${VERIFY_FAKE_CARGO_LOG}"
exit 0
EOF
  cat >"$tmp/bin/cargo-nextest" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${VERIFY_FAKE_NEXTEST_LOG:-}" ]]; then
  printf '%s|%s\n' "${CARGO_TARGET_DIR:-}" "$*" >>"${VERIFY_FAKE_NEXTEST_LOG}"
fi
exit 0
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
  exit 0
fi
exit 0
EOF
  cat >"$tmp/bin/rg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/bin/npx" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${VERIFY_FAKE_NPX_LOG:-}" ]]; then
  printf 'NPX|%s\n' "$*" >>"${VERIFY_FAKE_NPX_LOG}"
fi
exit 0
EOF
  cat >"$tmp/bin/pnpm" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${VERIFY_FAKE_PNPM_LOG:-}" ]]; then
  printf 'PNPM|%s\n' "$*" >>"${VERIFY_FAKE_PNPM_LOG}"
fi
exit 0
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--verify" && "${3:-}" == "@{upstream}" ]]; then
  if [[ "${VERIFY_FAKE_GIT_HAS_UPSTREAM:-1}" == "1" ]]; then
    printf 'origin/main\n'
    exit 0
  fi
  exit 1
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD^{tree}" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${3:-}" == "--diff-filter=ACMRTUXBD" && "${4:-}" == "@{upstream}...HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_BRANCH_DIFF:-}"
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${3:-}" == "--diff-filter=ACMRTUXBD" && "${4:-}" == "HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_WORKTREE_DIFF:-}"
  exit 0
fi
if [[ "${1:-}" == "ls-files" && "${2:-}" == "--others" && "${3:-}" == "--exclude-standard" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_UNTRACKED:-}"
  exit 0
fi
if [[ "${1:-}" == "write-tree" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
if [[ "${1:-}" == "read-tree" ]]; then
  exit 0
fi
if [[ "${1:-}" == "add" ]]; then
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--short" && "${3:-}" == "HEAD" ]]; then
  printf '%.12s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/cargo-nextest" "$tmp/bin/rustup" "$tmp/bin/rg" "$tmp/bin/npx" "$tmp/bin/pnpm" "$tmp/bin/git"

cat >"$tmp/tests/hooks/test_verify_local.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "test_verify_local.sh" >>"$VERIFY_FAKE_HOOK_LOG"
EOF
  cat >"$tmp/tests/hooks/test_hook_timing.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "test_hook_timing.sh" >>"$VERIFY_FAKE_HOOK_LOG"
EOF
  cat >"$tmp/tests/hooks/test_runtime_schema_validation.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "test_runtime_schema_validation.sh" >>"$VERIFY_FAKE_HOOK_LOG"
EOF
  cat >"$tmp/.githooks/pre-push" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake canonical pre-push"
EOF
  cat >"$tmp/scripts/hooks/pre-commit" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake legacy pre-commit shim"
EOF
  chmod +x \
    "$tmp/tests/hooks/test_verify_local.sh" \
    "$tmp/tests/hooks/test_hook_timing.sh" \
    "$tmp/tests/hooks/test_runtime_schema_validation.sh" \
    "$tmp/.githooks/pre-push" \
    "$tmp/scripts/hooks/pre-commit"

  local changed
  changed="$(mktemp)"
  printf '%s\n' "$changed_file" >"$changed"
  local cargo_log
  cargo_log="$(mktemp)"
  local npx_log
  npx_log="$(mktemp)"
  local pnpm_log
  pnpm_log="$(mktemp)"
  local nextest_log
  nextest_log="$(mktemp)"
  local hook_log
  hook_log="$(mktemp)"

  local output
  local -a verify_env=(
    "PATH=$tmp/bin:$PATH"
    "VERIFY_FORCE=1"
    "VERIFY_USE_NEXTEST=$use_nextest"
    "VERIFY_LANE_MODE=$lane_mode"
    "VERIFY_STAMP_SUBJECT=test-head"
    "VERIFY_CHANGED_FILES_FILE=$changed"
    "VERIFY_FAKE_CARGO_LOG=$cargo_log"
    "VERIFY_FAKE_NPX_LOG=$npx_log"
    "VERIFY_FAKE_PNPM_LOG=$pnpm_log"
    "VERIFY_FAKE_NEXTEST_LOG=$nextest_log"
    "VERIFY_FAKE_HOOK_LOG=$hook_log"
  )
  if [[ -n "${VERIFY_FAKE_TIMING_FILE:-}" ]]; then
    verify_env+=("VERIFY_TIMING_FILE=$VERIFY_FAKE_TIMING_FILE")
  fi
  if [[ -n "${VERIFY_LOCAL_RUSTDOC+x}" ]]; then
    verify_env+=("VERIFY_LOCAL_RUSTDOC=$VERIFY_LOCAL_RUSTDOC")
  fi
  if [[ -n "${VERIFY_LOCAL_HOOK_TESTS+x}" ]]; then
    verify_env+=("VERIFY_LOCAL_HOOK_TESTS=$VERIFY_LOCAL_HOOK_TESTS")
  fi
  if [[ -n "${VERIFY_LOCAL_FULL_TESTS+x}" ]]; then
    verify_env+=("VERIFY_LOCAL_FULL_TESTS=$VERIFY_LOCAL_FULL_TESTS")
  fi
  output="$(
    cd "$tmp" && \
    env "${verify_env[@]}" \
    ./scripts/verify-local.sh "$mode"
  )"

  printf '%s\n' "$output"
  echo "--- cargo-log ---"
  cat "$cargo_log"
  echo "--- npx-log ---"
  cat "$npx_log"
  echo "--- pnpm-log ---"
  cat "$pnpm_log"
  echo "--- nextest-log ---"
  cat "$nextest_log"
  echo "--- hook-log ---"
  cat "$hook_log"

  rm -f "$changed" "$cargo_log" "$npx_log" "$pnpm_log" "$nextest_log" "$hook_log"
  rm -rf "$tmp"
}

run_fake_full_worktree_classification() {
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts/hooks" "$tmp/bin" "$tmp/.git" "$tmp/.githooks" "$tmp/tests/hooks"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s|%s\n' "${CARGO_TARGET_DIR:-}" "$*" >>"${VERIFY_FAKE_CARGO_LOG}"
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  cat >"$tmp/bin/rg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/bin/npx" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${VERIFY_FAKE_NPX_LOG:-}" ]]; then
  printf 'NPX|%s\n' "$*" >>"${VERIFY_FAKE_NPX_LOG}"
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--verify" && "${3:-}" == "@{upstream}" ]]; then
  printf 'origin/main\n'
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
if [[ "${1:-}" == "write-tree" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
if [[ "${1:-}" == "read-tree" ]]; then
  exit 0
fi
if [[ "${1:-}" == "add" ]]; then
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${3:-}" == "--diff-filter=ACMRTUXBD" && "${4:-}" == "@{upstream}...HEAD" ]]; then
  printf '%s\n' 'docs/spec/SPEC-0009-wasm-abi-v3.md'
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${3:-}" == "--diff-filter=ACMRTUXBD" && "${4:-}" == "HEAD" ]]; then
  printf '%s\n' 'crates/warp-core/src/lib.rs'
  exit 0
fi
if [[ "${1:-}" == "ls-files" && "${2:-}" == "--others" && "${3:-}" == "--exclude-standard" ]]; then
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustup" "$tmp/bin/rg" "$tmp/bin/npx" "$tmp/bin/git"

  cat >"$tmp/tests/hooks/test_verify_local.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake hook coverage"
EOF
  chmod +x "$tmp/tests/hooks/test_verify_local.sh"

  local cargo_log
  cargo_log="$(mktemp)"
  local timing_log
  timing_log="$(mktemp)"

  local output
  output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_FORCE=1 \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_TIMING_FILE="$timing_log" \
    VERIFY_FAKE_GIT_TREE="tree-worktree-full" \
    ./scripts/verify-local.sh full
  )"

  printf '%s\n' "$output"
  echo "--- timing-log ---"
  cat "$timing_log"
  echo "--- cargo-log ---"
  cat "$cargo_log"

  rm -f "$cargo_log" "$timing_log"
  rm -rf "$tmp"
}

run_fake_full_lane_exit_timing() {
  local lane_mode="$1"
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts/hooks" "$tmp/bin" "$tmp/.git" "$tmp/.githooks" "$tmp/tests/hooks"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 0
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
  exit 0
fi
exit 0
EOF
  cat >"$tmp/bin/rg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/bin/npx" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 0
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--verify" && "${3:-}" == "@{upstream}" ]]; then
  printf 'origin/main\n'
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf 'fake-head\n'
  exit 0
fi
if [[ "${1:-}" == "write-tree" ]]; then
  printf 'fake-tree\n'
  exit 0
fi
if [[ "${1:-}" == "read-tree" || "${1:-}" == "add" ]]; then
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${4:-}" == "@{upstream}...HEAD" ]]; then
  printf '%s\n' 'scripts/verify-local.sh'
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${4:-}" == "HEAD" ]]; then
  printf '%s\n' 'scripts/verify-local.sh'
  exit 0
fi
if [[ "${1:-}" == "ls-files" && "${2:-}" == "--others" && "${3:-}" == "--exclude-standard" ]]; then
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustup" "$tmp/bin/rg" "$tmp/bin/npx" "$tmp/bin/git"

  cat >"$tmp/tests/hooks/test_verify_local.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake hook coverage"
EOF
  cat >"$tmp/scripts/check_spdx.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/scripts/ban-nondeterminism.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 0
EOF
  chmod +x \
    "$tmp/tests/hooks/test_verify_local.sh" \
    "$tmp/scripts/check_spdx.sh" \
    "$tmp/scripts/ban-nondeterminism.sh"

  local timing_log
  timing_log="$(mktemp)"
  local output
  output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_FORCE=1 \
    VERIFY_LANE_MODE="$lane_mode" \
    VERIFY_TIMING_FILE="$timing_log" \
    ./scripts/verify-local.sh full 2>&1 || true
  )"

  printf '%s\n' "$output"
  echo "--- timing-log ---"
  cat "$timing_log"

  rm -f "$timing_log"
  rm -rf "$tmp"
}

run_fake_full_timing_escape() {
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts/hooks" "$tmp/bin" "$tmp/.git" "$tmp/.githooks" "$tmp/tests/hooks"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 0
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
fi
exit 0
EOF
  cat >"$tmp/bin/rg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/bin/npx" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 0
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--verify" && "${3:-}" == "@{upstream}" ]]; then
  printf 'origin/main\n'
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf 'fake-head\n'
  exit 0
fi
if [[ "${1:-}" == "write-tree" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-fake-tree}"
  exit 0
fi
if [[ "${1:-}" == "read-tree" || "${1:-}" == "add" ]]; then
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${4:-}" == "@{upstream}...HEAD" ]]; then
  printf '%s\n' 'docs/spec/SPEC-0009-wasm-abi-v3.md'
  exit 0
fi
if [[ "${1:-}" == "diff" && "${2:-}" == "--name-only" && "${4:-}" == "HEAD" ]]; then
  printf '%s\n' 'crates/warp-core/src/lib.rs'
  exit 0
fi
if [[ "${1:-}" == "ls-files" && "${2:-}" == "--others" && "${3:-}" == "--exclude-standard" ]]; then
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustup" "$tmp/bin/rg" "$tmp/bin/npx" "$tmp/bin/git"

  cat >"$tmp/tests/hooks/test_verify_local.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake hook coverage"
EOF
  chmod +x "$tmp/tests/hooks/test_verify_local.sh"

  local timing_log
  timing_log="$(mktemp)"
  (
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_FORCE=1 \
    VERIFY_TIMING_FILE="$timing_log" \
    VERIFY_FAKE_GIT_TREE='tree"quoted\subject' \
    ./scripts/verify-local.sh full >/dev/null
  )

  if ! command -v python3 >/dev/null 2>&1; then
    echo "  SKIP: python3 unavailable; skipping JSON timing escape fixture"
    rm -f "$timing_log"
    rm -rf "$tmp"
    return 77
  fi

  python3 - <<'PY' "$timing_log"
import json, sys
expected = 'tree"quoted\\subject'
rows = 0
run_rows = 0
with open(sys.argv[1], 'r', encoding='utf-8') as handle:
    for line in handle:
        rows += 1
        record = json.loads(line)
        assert record["subject"] == expected, record
        if record["record_type"] == "run":
            run_rows += 1
assert rows >= 1
assert run_rows == 1
PY

  rm -f "$timing_log"
  rm -rf "$tmp"
}

run_fake_full_stamp_sequence() {
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts/hooks" "$tmp/bin" "$tmp/.git" "$tmp/.githooks" "$tmp/tests/hooks"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s|%s\n' "${CARGO_TARGET_DIR:-}" "$*" >>"${VERIFY_FAKE_CARGO_LOG}"
exit 0
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
  exit 0
fi
exit 0
EOF
  cat >"$tmp/bin/rg" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exit 1
EOF
  cat >"$tmp/bin/npx" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${VERIFY_FAKE_NPX_LOG:-}" ]]; then
  printf 'NPX|%s\n' "$*" >>"${VERIFY_FAKE_NPX_LOG}"
fi
exit 0
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD^{tree}" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
if [[ "${1:-}" == "write-tree" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
if [[ "${1:-}" == "read-tree" ]]; then
  exit 0
fi
if [[ "${1:-}" == "add" ]]; then
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "--short" && "${3:-}" == "HEAD" ]]; then
  printf '%.12s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustup" "$tmp/bin/rg" "$tmp/bin/npx" "$tmp/bin/git"

  cat >"$tmp/tests/hooks/test_verify_local.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "fake hook coverage"
EOF
  chmod +x "$tmp/tests/hooks/test_verify_local.sh"

  local changed
  changed="$(mktemp)"
  printf '%s\n' 'scripts/verify-local.sh' >"$changed"
  local cargo_log
  cargo_log="$(mktemp)"

  local first_output second_output third_output
  first_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-a" \
    VERIFY_FAKE_GIT_TREE="tree-aaaaaaaaaaaa" \
    ./scripts/verify-local.sh full
  )"
  second_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-b" \
    VERIFY_FAKE_GIT_TREE="tree-aaaaaaaaaaaa" \
    ./scripts/verify-local.sh full
  )"
  third_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-c" \
    VERIFY_FAKE_GIT_TREE="tree-bbbbbbbbbbbb" \
    ./scripts/verify-local.sh full
  )"

  printf '%s\n' "$first_output"
  echo "--- second ---"
  printf '%s\n' "$second_output"
  echo "--- third ---"
  printf '%s\n' "$third_output"
  echo "--- cargo-log ---"
  cat "$cargo_log"

  rm -f "$changed" "$cargo_log"
  rm -rf "$tmp"
}

run_fake_pre_push_stamp_sequence() {
  local tmp
  tmp="$(mktemp -d)"

  mkdir -p "$tmp/scripts" "$tmp/bin" "$tmp/.git" "$tmp/crates/warp-core/src"
  cp scripts/verify-local.sh "$tmp/scripts/verify-local.sh"
  chmod +x "$tmp/scripts/verify-local.sh"

  cat >"$tmp/rust-toolchain.toml" <<'EOF'
[toolchain]
channel = "1.90.0"
EOF

  cat >"$tmp/crates/warp-core/Cargo.toml" <<'EOF'
[package]
name = "warp-core"
version = "0.0.0"
edition = "2021"
EOF
  printf '%s\n' 'pub fn anchor() {}' >"$tmp/crates/warp-core/src/lib.rs"

  cat >"$tmp/bin/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
printf '%s|%s\n' "${CARGO_TARGET_DIR:-}" "$*" >>"${VERIFY_FAKE_CARGO_LOG}"
exit 0
EOF
  cat >"$tmp/bin/rustup" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "toolchain" && "${2:-}" == "list" ]]; then
  printf '1.90.0-aarch64-apple-darwin (default)\n'
  exit 0
fi
exit 0
EOF
  cat >"$tmp/bin/git" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_HEAD:-test-head}"
  exit 0
fi
if [[ "${1:-}" == "rev-parse" && "${2:-}" == "HEAD^{tree}" ]]; then
  printf '%s\n' "${VERIFY_FAKE_GIT_TREE:-test-tree}"
  exit 0
fi
echo "unexpected git invocation: $*" >&2
exit 1
EOF
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustup" "$tmp/bin/git"

  local changed
  changed="$(mktemp)"
  printf '%s\n' 'crates/warp-core/src/observation.rs' >"$changed"
  local changed_other
  changed_other="$(mktemp)"
  printf '%s\n' 'crates/warp-core/src/lib.rs' >"$changed_other"
  local cargo_log
  cargo_log="$(mktemp)"

  local first_output second_output third_output fourth_output
  first_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-a" \
    VERIFY_FAKE_GIT_TREE="tree-aaaaaaaaaaaa" \
    ./scripts/verify-local.sh pre-push
  )"
  second_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-b" \
    VERIFY_FAKE_GIT_TREE="tree-aaaaaaaaaaaa" \
    ./scripts/verify-local.sh pre-push
  )"
  third_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed_other" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-c" \
    VERIFY_FAKE_GIT_TREE="tree-aaaaaaaaaaaa" \
    ./scripts/verify-local.sh pre-push
  )"
  fourth_output="$(
    cd "$tmp" && \
    PATH="$tmp/bin:$PATH" \
    VERIFY_CHANGED_FILES_FILE="$changed" \
    VERIFY_FAKE_CARGO_LOG="$cargo_log" \
    VERIFY_FAKE_GIT_HEAD="commit-d" \
    VERIFY_FAKE_GIT_TREE="tree-bbbbbbbbbbbb" \
    ./scripts/verify-local.sh pre-push
  )"

  printf '%s\n' "$first_output"
  echo "--- second ---"
  printf '%s\n' "$second_output"
  echo "--- third ---"
  printf '%s\n' "$third_output"
  echo "--- fourth ---"
  printf '%s\n' "$fourth_output"
  echo "--- cargo-log ---"
  cat "$cargo_log"

  rm -f "$changed" "$changed_other" "$cargo_log"
  rm -rf "$tmp"
}

echo "=== verify-local classification ==="

docs_output="$(run_detect docs/plans/adr-0008-and-0009.md docs/ROADMAP/backlog/tooling-misc.md)"
if printf '%s\n' "$docs_output" | grep -q '^classification=docs$'; then
  pass "docs-only changes stay in docs mode"
else
  fail "docs-only changes should classify as docs"
  printf '%s\n' "$docs_output"
fi
if printf '%s\n' "$docs_output" | grep -q '^stamp_suite=docs$'; then
  pass "docs-only changes use the shared docs stamp suite"
else
  fail "docs-only changes should map to the docs stamp suite"
  printf '%s\n' "$docs_output"
fi

deleted_docs_output="$(run_fake_verify auto docs/spec/SPEC-0009-wasm-abi-v1.md)"
if printf '%s\n' "$deleted_docs_output" | grep -q '^NPX|'; then
  fail "deleted markdown paths should be skipped by docs lint"
  printf '%s\n' "$deleted_docs_output"
else
  pass "docs lint skips deleted markdown paths"
fi

reduced_output="$(run_detect \
  crates/warp-cli/src/main.rs \
  crates/warp-cli/src/main.rs \
  crates/echo-dry-tests/src/lib.rs \
)"
if printf '%s\n' "$reduced_output" | grep -q '^classification=reduced$'; then
  pass "non-critical crate changes use reduced mode"
else
  fail "non-critical crate changes should classify as reduced"
  printf '%s\n' "$reduced_output"
fi
if printf '%s\n' "$reduced_output" | grep -q '^stamp_suite=reduced$'; then
  pass "non-critical crate changes use the shared reduced stamp suite"
else
  fail "non-critical crate changes should map to the reduced stamp suite"
  printf '%s\n' "$reduced_output"
fi
if printf '%s\n' "$reduced_output" | grep -q '^changed_crates=echo-dry-tests,warp-cli$'; then
  pass "changed crate list is deduplicated and sorted"
else
  fail "changed crate list should be sorted and deduplicated"
  printf '%s\n' "$reduced_output"
fi

full_output="$(run_detect crates/warp-core/src/lib.rs)"
if printf '%s\n' "$full_output" | grep -q '^classification=full$'; then
  pass "warp-core changes force full verification"
else
  fail "warp-core changes should classify as full"
  printf '%s\n' "$full_output"
fi
if printf '%s\n' "$full_output" | grep -q '^stamp_suite=full$'; then
  pass "critical changes use the shared full stamp suite"
else
  fail "critical changes should map to the full stamp suite"
  printf '%s\n' "$full_output"
fi
if printf '%s\n' "$full_output" | grep -q '^stamp_context=full$'; then
  pass "full verification uses the shared full stamp context"
else
  fail "full verification should normalize to the shared full stamp context"
  printf '%s\n' "$full_output"
fi

full_worktree_output="$(run_fake_full_worktree_classification)"
if printf '%s\n' "$full_worktree_output" | grep -q '"classification":"full"'; then
  pass "manual full verification classifies against the live worktree tree"
else
  fail "manual full verification should classify unstaged critical paths as full"
  printf '%s\n' "$full_worktree_output"
fi

parallel_exit_timing_output="$(run_fake_full_lane_exit_timing parallel)"
if printf '%s\n' "$parallel_exit_timing_output" | grep -q '"record_type":"lane".*"name":"guards".*"exit_status":1'; then
  pass "parallel lane timing records preserve failing guard exits"
else
  fail "parallel lane timing should record failing guard exits"
  printf '%s\n' "$parallel_exit_timing_output"
fi

sequential_exit_timing_output="$(run_fake_full_lane_exit_timing sequential)"
if printf '%s\n' "$sequential_exit_timing_output" | grep -q '"record_type":"lane".*"name":"guards".*"exit_status":1'; then
  pass "sequential lane timing records preserve failing guard exits"
else
  fail "sequential lane timing should record failing guard exits"
  printf '%s\n' "$sequential_exit_timing_output"
fi

timing_escape_rc=0
run_fake_full_timing_escape || timing_escape_rc=$?
if [[ "$timing_escape_rc" -eq 0 ]]; then
  pass "timing records remain valid JSON when subject values need escaping"
elif [[ "$timing_escape_rc" -eq 77 ]]; then
  :
else
  fail "timing records should escape JSON string fields"
fi

workflow_output="$(run_detect .github/workflows/ci.yml)"
if printf '%s\n' "$workflow_output" | grep -q '^classification=full$'; then
  pass "workflow changes force full verification"
else
  fail "workflow changes should classify as full"
  printf '%s\n' "$workflow_output"
fi

exact_output="$(run_detect Cargo.toml)"
if printf '%s\n' "$exact_output" | grep -q '^classification=full$'; then
  pass "exact critical paths force full verification"
else
  fail "exact critical paths should classify as full"
  printf '%s\n' "$exact_output"
fi
if printf '%s\n' "$exact_output" | grep -q '^stamp_suite=full$'; then
  pass "exact critical paths use the shared full stamp suite"
else
  fail "exact critical paths should map to the full stamp suite"
  printf '%s\n' "$exact_output"
fi

pre_commit_output="$(run_detect_pre_commit crates/warp-core/src/lib.rs)"
if printf '%s\n' "$pre_commit_output" | grep -q '^classification=full$'; then
  pass "pre-commit classification uses staged files"
else
  fail "pre-commit detection should classify staged critical paths as full"
  printf '%s\n' "$pre_commit_output"
fi
if printf '%s\n' "$pre_commit_output" | grep -q '^stamp_context=pre-commit$'; then
  pass "pre-commit uses the index-backed stamp context"
else
  fail "pre-commit detection should report the pre-commit stamp context"
  printf '%s\n' "$pre_commit_output"
fi

deleted_branch_output="$(run_fixture_detect branch-delete)"
if printf '%s\n' "$deleted_branch_output" | grep -q '^classification=full$'; then
  pass "deleting a critical path still forces full branch verification"
else
  fail "critical-path deletions should classify as full in branch detection"
  printf '%s\n' "$deleted_branch_output"
fi

deleted_pre_commit_output="$(run_fixture_detect pre-commit-delete)"
if printf '%s\n' "$deleted_pre_commit_output" | grep -q '^classification=full$'; then
  pass "staged deletion of a critical path forces full pre-commit verification"
else
  fail "critical-path staged deletions should classify as full in pre-commit detection"
  printf '%s\n' "$deleted_pre_commit_output"
fi
if printf '%s\n' "$deleted_pre_commit_output" | grep -q '^stamp_context=pre-commit$'; then
  pass "critical-path staged deletions keep the pre-commit stamp context"
else
  fail "critical-path staged deletions should report the pre-commit stamp context"
  printf '%s\n' "$deleted_pre_commit_output"
fi

if grep -Eq 'scripts/verify-local\.sh pre-commit' .githooks/pre-commit; then
  pass "canonical pre-commit hook delegates staged crate verification to verify-local"
else
  fail "canonical pre-commit hook should delegate staged crate verification to verify-local"
fi

coverage_output=""
if command -v python3 >/dev/null 2>&1; then
  coverage_output="$(python3 - <<'PY'
from pathlib import Path
import re

text = Path("scripts/verify-local.sh").read_text()

def parse_array(name: str) -> list[str]:
    match = re.search(rf'readonly {name}=\((.*?)\n\)', text, re.S)
    if not match:
        raise SystemExit(f"missing array: {name}")
    items: list[str] = []
    for line in match.group(1).splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        items.append(line.strip('"'))
    return items

critical_crates = {
    prefix[len("crates/"):-1]
    for prefix in parse_array("FULL_CRITICAL_PREFIXES")
    if prefix.startswith("crates/")
}
full_packages = set(parse_array("FULL_LOCAL_PACKAGES"))
full_clippy_core = set(parse_array("FULL_LOCAL_CLIPPY_CORE_PACKAGES"))
full_clippy_support = set(parse_array("FULL_LOCAL_CLIPPY_SUPPORT_PACKAGES"))
full_clippy_bins = set(parse_array("FULL_LOCAL_CLIPPY_BIN_ONLY_PACKAGES"))
full_test_packages = set(parse_array("FULL_LOCAL_TEST_PACKAGES"))
fast_lib_only = set(parse_array("FAST_CLIPPY_LIB_ONLY_PACKAGES"))

missing_build = sorted(critical_crates - full_packages)
missing_clippy = sorted(critical_crates - (full_clippy_core | full_clippy_support | full_clippy_bins))
print("missing_build=" + ",".join(missing_build))
print("missing_clippy=" + ",".join(missing_clippy))
active_package_sets = (
    critical_crates
    | full_packages
    | full_clippy_core
    | full_clippy_support
    | full_clippy_bins
    | full_test_packages
    | fast_lib_only
)
print("legacy_ttd_browser_absent=" + str("ttd-browser" not in active_package_sets).lower())
print("warp_core_fast_lib_only=" + str("warp-core" in fast_lib_only).lower())
PY
)"
  if printf '%s\n' "$coverage_output" | grep -q '^missing_build=$'; then
    pass "every full-critical crate is included in the full build/clippy package set"
  else
    fail "full-critical crates must all be present in FULL_LOCAL_PACKAGES"
    printf '%s\n' "$coverage_output"
  fi
  if printf '%s\n' "$coverage_output" | grep -q '^missing_clippy=$'; then
    pass "every full-critical crate is covered by one of the curated local clippy lanes"
  else
    fail "full-critical crates must all be present in the local clippy lane package sets"
    printf '%s\n' "$coverage_output"
  fi
  if printf '%s\n' "$coverage_output" | grep -q '^legacy_ttd_browser_absent=true$'; then
    pass "legacy ttd-browser is absent from active verify-local package sets"
  else
    fail "legacy ttd-browser must not remain in active verify-local package sets"
    printf '%s\n' "$coverage_output"
  fi
  if printf '%s\n' "$coverage_output" | grep -q '^warp_core_fast_lib_only=true$'; then
    pass "warp-core uses the narrowed fast local clippy scope"
  else
    fail "warp-core should stay in the narrowed fast local clippy package set"
    printf '%s\n' "$coverage_output"
  fi
else
  echo "  SKIP: python3 unavailable; skipping verify-local coverage parser assertions"
fi

if grep -q '^verify-ultra-fast:' Makefile; then
  pass "Makefile exposes an ultra-fast edit-loop lane"
else
  fail "Makefile should expose verify-ultra-fast for the shortest local loop"
fi

if grep -q '^verify-full-sequential:' Makefile; then
  pass "Makefile exposes a sequential fallback for the parallel full verifier"
else
  fail "Makefile should expose verify-full-sequential as a fallback path"
fi

fake_full_output="$(run_fake_verify full crates/warp-core/src/lib.rs)"
if printf '%s\n' "$fake_full_output" | grep -q '\[verify-local\] full: launching '; then
  pass "full verification fans out into explicit parallel lanes"
else
  fail "full verification should launch the curated local lane set"
  printf '%s\n' "$fake_full_output"
fi
if printf '%s\n' "$fake_full_output" | grep -q 'critical local gate (targeted-rust)'; then
  pass "critical crate changes use the targeted-rust full scope"
else
  fail "critical crate changes should use the targeted-rust full scope"
  printf '%s\n' "$fake_full_output"
fi
if printf '%s\n' "$fake_full_output" | grep -q 'target/verify-lanes/full-clippy-core'; then
  pass "full verification isolates clippy into its own target dir"
else
  fail "full verification should route clippy through an isolated target dir"
  printf '%s\n' "$fake_full_output"
fi
if grep -Eq '\[verify-local\] full: lanes=.*tests-ci-owned' <<< "$fake_full_output"; then
  pass "full local verification leaves broad Cargo test lanes to CI by default"
else
  fail "full local verification should show the CI-owned Cargo test lane"
  printf '%s\n' "$fake_full_output"
fi
if printf '%s\n' "$fake_full_output" | grep -q 'target/verify-lanes/full-tests-warp-core'; then
  fail "full local verification should not launch broad Cargo test lanes by default"
  printf '%s\n' "$fake_full_output"
else
  pass "full local verification avoids broad Cargo test lanes by default"
fi
VERIFY_LOCAL_FULL_TESTS=1
fake_full_with_tests_output="$(run_fake_verify full crates/warp-core/src/lib.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_full_with_tests_output" | grep -q 'target/verify-lanes/full-tests-warp-core'; then
  pass "full local verification keeps an explicit Cargo test lane opt-in"
else
  fail "full local verification should keep an explicit Cargo test lane opt-in"
  printf '%s\n' "$fake_full_with_tests_output"
fi
if printf '%s\n' "$fake_full_output" | grep -q 'doc -p warp-core'; then
  fail "full local verification should leave rustdoc to CI by default"
  printf '%s\n' "$fake_full_output"
else
  pass "full local verification leaves rustdoc to CI by default"
fi
VERIFY_LOCAL_RUSTDOC=1
fake_full_rustdoc_output="$(run_fake_verify full crates/warp-core/src/lib.rs)"
unset VERIFY_LOCAL_RUSTDOC
if printf '%s\n' "$fake_full_rustdoc_output" | grep -q 'doc -p warp-core'; then
  pass "full local verification keeps an explicit rustdoc opt-in"
else
  fail "full local verification should keep an explicit rustdoc opt-in"
  printf '%s\n' "$fake_full_rustdoc_output"
fi

fake_full_seq_output="$(run_fake_verify full crates/warp-core/src/lib.rs sequential)"
if printf '%s\n' "$fake_full_seq_output" | grep -q '\[verify-local\] full: launching '; then
  fail "sequential fallback should not launch parallel lanes"
  printf '%s\n' "$fake_full_seq_output"
else
  pass "sequential fallback dispatches through the non-parallel runner"
fi
if printf '%s\n' "$fake_full_output" | grep -q -- '--test invariant_property_tests'; then
  fail "local warp-core full verification should stay on the smoke suite"
  printf '%s\n' "$fake_full_output"
else
  pass "local warp-core full verification stays on the smoke suite"
fi

fake_full_stamp_output="$(run_fake_full_stamp_sequence)"
if printf '%s\n' "$fake_full_stamp_output" | grep -q 'reusing cached explicit-lane verification for tree tree-aaaaaaa'; then
  pass "full verification stamp reuse keys off the working tree instead of HEAD"
else
  fail "full verification should reuse the cache for a different commit with the same working tree"
  printf '%s\n' "$fake_full_stamp_output"
fi
if [[ "$(printf '%s\n' "$fake_full_stamp_output" | awk '/--- cargo-log ---/{flag=1; next} flag && NF {count++} END {print count+0}')" == "2" ]]; then
  pass "same-tree cache reuse suppresses the duplicate full rerun"
else
  fail "same-tree cache reuse should skip the duplicate full cargo invocation"
  printf '%s\n' "$fake_full_stamp_output"
fi

fake_pre_push_stamp_output="$(run_fake_pre_push_stamp_sequence)"
if printf '%s\n' "$fake_pre_push_stamp_output" | grep -q 'reusing cached pre-push verification for tree tree-aaaaaaa'; then
  pass "pre-push verification stamp reuse keys off the pushed tree"
else
  fail "pre-push verification should cache exact-slice results for the same tree"
  printf '%s\n' "$fake_pre_push_stamp_output"
fi
if [[ "$(printf '%s\n' "$fake_pre_push_stamp_output" | awk '/--- cargo-log ---/{flag=1; next} flag && NF {count++} END {print count+0}')" == "6" ]]; then
  pass "pre-push cache reuse suppresses only duplicate exact-slice cargo commands"
else
  fail "pre-push cache reuse should rerun cargo for different changed-file slices and skip only exact duplicates"
  printf '%s\n' "$fake_pre_push_stamp_output"
fi

fake_fast_output="$(run_fake_verify fast crates/warp-core/src/lib.rs)"
if printf '%s\n' "$fake_fast_output" | grep -q 'clippy -p warp-core --lib -- -D warnings -D missing_docs'; then
  pass "fast verification uses the narrowed warp-core clippy scope"
else
  fail "fast verification should run warp-core clippy on the narrowed local target set"
  printf '%s\n' "$fake_fast_output"
fi
if printf '%s\n' "$fake_fast_output" | grep -vq 'clippy -p warp-core --all-targets'; then
  pass "fast verification no longer uses warp-core all-targets clippy"
else
  fail "fast verification must not fall back to warp-core all-targets clippy"
  printf '%s\n' "$fake_fast_output"
fi

if fake_fast_unwritable_timing_output="$(
  VERIFY_FAKE_TIMING_FILE='/dev/null/verify-local/timing.jsonl' \
  run_fake_verify fast crates/warp-core/src/lib.rs 2>&1
)"; then
  pass "verify-local treats timing writes as best-effort when the path is unwritable"
else
  fail "verify-local must not fail just because the timing path is unwritable"
  printf '%s\n' "$fake_fast_unwritable_timing_output"
fi

fake_fast_nextest_output="$(run_fake_verify fast crates/bin-only/src/main.rs parallel 1)"
fake_fast_nextest_cargo_log="$(extract_log_section cargo-log "$fake_fast_nextest_output")"
if printf '%s\n' "$fake_fast_nextest_cargo_log" | grep -q 'nextest run -p bin-only --bins'; then
  pass "nextest uses target-aware args for bin-only crates"
else
  fail "nextest should use --bins for bin-only crates instead of hardcoded lib/test flags"
  printf '%s\n' "$fake_fast_nextest_output"
fi
if printf '%s\n' "$fake_fast_nextest_cargo_log" | grep -q 'nextest run -p bin-only --lib --tests'; then
  fail "nextest must not hardcode --lib --tests for bin-only crates"
  printf '%s\n' "$fake_fast_nextest_output"
else
  pass "nextest avoids invalid lib/test flags for bin-only crates"
fi

fake_ultra_fast_output="$(run_fake_verify ultra-fast crates/warp-core/src/coordinator.rs)"
if printf '%s\n' "$fake_ultra_fast_output" | grep -q 'ultra-fast verification for changed Rust crates: warp-core'; then
  pass "ultra-fast reports the narrowed changed Rust crate set"
else
  fail "ultra-fast should report the narrowed changed Rust crate set"
  printf '%s\n' "$fake_ultra_fast_output"
fi
if printf '%s\n' "$fake_ultra_fast_output" | grep -q 'cargo check -p warp-core'; then
  pass "ultra-fast runs cargo check on changed Rust crates"
else
  fail "ultra-fast should run cargo check on changed Rust crates"
  printf '%s\n' "$fake_ultra_fast_output"
fi
if printf '%s\n' "$fake_ultra_fast_output" | grep -q -- '--test inbox'; then
  pass "ultra-fast still pulls targeted runtime smoke for critical warp-core changes"
else
  fail "ultra-fast should keep targeted runtime smoke for critical warp-core changes"
  printf '%s\n' "$fake_ultra_fast_output"
fi
if printf '%s\n' "$fake_ultra_fast_output" | grep -q 'clippy -p warp-core'; then
  fail "ultra-fast should skip clippy to stay compile-first"
  printf '%s\n' "$fake_ultra_fast_output"
else
  pass "ultra-fast skips clippy"
fi
if printf '%s\n' "$fake_ultra_fast_output" | grep -q 'doc -p warp-core'; then
  fail "ultra-fast should skip rustdoc gates"
  printf '%s\n' "$fake_ultra_fast_output"
else
  pass "ultra-fast skips rustdoc gates"
fi

fake_ultra_fast_warp_wasm_output="$(run_fake_verify ultra-fast crates/warp-wasm/src/warp_kernel.rs)"
if printf '%s\n' "$fake_ultra_fast_warp_wasm_output" | grep -q -- 'test -p warp-wasm --features engine --lib'; then
  pass "ultra-fast preserves warp-wasm engine smoke selection"
else
  fail "ultra-fast should preserve warp-wasm engine smoke selection"
  printf '%s\n' "$fake_ultra_fast_warp_wasm_output"
fi

fake_ultra_fast_readme_output="$(run_fake_verify ultra-fast crates/warp-wasm/README.md)"
if printf '%s\n' "$fake_ultra_fast_readme_output" | grep -q 'cargo check -p warp-wasm'; then
  fail "ultra-fast should not wake Rust cargo for non-Rust critical crate docs"
  printf '%s\n' "$fake_ultra_fast_readme_output"
else
  pass "ultra-fast keeps non-Rust critical crate docs off Rust cargo"
fi

fake_ultra_fast_tooling_output="$(run_fake_verify ultra-fast scripts/verify-local.sh)"
if printf '%s\n' "$fake_ultra_fast_tooling_output" | grep -q '\[verify-local\]\[ultra-fast\] tooling smoke'; then
  pass "ultra-fast tooling changes stay on the tooling smoke lane"
else
  fail "ultra-fast tooling changes should stay on the tooling smoke lane"
  printf '%s\n' "$fake_ultra_fast_tooling_output"
fi
if printf '%s\n' "$fake_ultra_fast_tooling_output" | grep -q 'hook regression coverage'; then
  fail "ultra-fast tooling changes should not inherit the full hook regression suite"
  printf '%s\n' "$fake_ultra_fast_tooling_output"
else
  pass "ultra-fast tooling changes avoid the full hook regression suite"
fi

fake_ultra_fast_hook_output="$(run_fake_verify ultra-fast .githooks/pre-push)"
if printf '%s\n' "$fake_ultra_fast_hook_output" | grep -q '\[verify-local\]\[ultra-fast\] bash -n \.githooks/pre-push'; then
  pass "ultra-fast syntax-checks changed canonical hook entrypoints"
else
  fail "ultra-fast should syntax-check changed canonical hook entrypoints"
  printf '%s\n' "$fake_ultra_fast_hook_output"
fi

fake_ultra_fast_hook_readme_output="$(run_fake_verify ultra-fast scripts/hooks/README.md)"
if printf '%s\n' "$fake_ultra_fast_hook_readme_output" | grep -q '\[verify-local\]\[ultra-fast\] bash -n scripts/hooks/README.md'; then
  fail "ultra-fast should skip non-shell files in hook directories"
  printf '%s\n' "$fake_ultra_fast_hook_readme_output"
else
  pass "ultra-fast skips non-shell files in hook directories"
fi
if printf '%s\n' "$fake_ultra_fast_hook_readme_output" | grep -q '\[verify-local\]\[ultra-fast\] no changed shell tooling files'; then
  pass "non-shell hook docs do not fabricate shell smoke targets"
else
  fail "non-shell hook docs should not appear as shell tooling files"
  printf '%s\n' "$fake_ultra_fast_hook_readme_output"
fi

# Every feature-gated Edict operation must be selected with its runtime enabled.
for entry in edict_pure_unsigned_subtraction_tests:edict-pure-subtraction edict_pure_byte_length_tests:edict-pure-byte-length edict_byte_equality_tests:edict-byte-equality edict_byte_slice_tests:edict-byte-slice edict_node_read_tests:edict-node-read edict_byte_concat_tests:edict-byte-concat edict_byte_literal_tests:edict-byte-literals; do
  target="${entry%%:*}"
  fixture="${entry#*:}"
  for mode in pre-push full; do
    pure_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify "$mode" "crates/warp-core/tests/$target.rs")"
    if printf '%s\n' "$pure_output" | grep -q -- "test -p warp-core --features trusted_runtime --test $target"; then
      pass "$mode enables trusted_runtime for $target"
    else
      fail "$mode should execute $target with trusted_runtime"
      printf '%s\n' "$pure_output"
    fi
  done

  source_file=ReplaceRange.edict
  [[ "$target" != edict_byte_slice_tests ]] || source_file=LeafSlice.edict
  [[ "$target" != edict_byte_literal_tests ]] || source_file=Literal.edict
  for changed in crates/warp-core/src/edict_pure/syntax.rs "crates/warp-core/tests/fixtures/$fixture/$source_file"; do
    pure_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full "$changed")"
    if printf '%s\n' "$pure_output" | grep -q -- "test -p warp-core --features trusted_runtime --test $target"; then
      pass "full verification selects $target for $changed"
    else
      fail "full verification should select $target for $changed"
      printf '%s\n' "$pure_output"
    fi
  done

  for command in test clippy; do
    if grep -Eq "cargo $command -p warp-core --features trusted_runtime .*--test $target" .github/workflows/ci.yml; then
      pass "CI $command enables $target"
    else
      fail "CI $command should enable $target"
    fi
  done
done

slice_helper_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full crates/warp-core/tests/support/edict_byte_slice.rs)"
if printf '%s\n' "$slice_helper_output" | grep -q -- 'test -p warp-core --features trusted_runtime --test edict_byte_slice_tests'; then
  pass "byte-slice helper changes select the feature-enabled owning test"
else
  fail "byte-slice helper changes should select the feature-enabled owning test"
  printf '%s\n' "$slice_helper_output"
fi

concat_helper_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full crates/warp-core/tests/support/edict_byte_concat.rs)"
if printf '%s\n' "$concat_helper_output" | grep -q -- 'test -p warp-core --features trusted_runtime --test edict_byte_concat_tests'; then
  pass "byte-concat helper changes select the feature-enabled owning test"
else
  fail "byte-concat helper changes should select the feature-enabled owning test"
  printf '%s\n' "$concat_helper_output"
fi

# Bounded-read installation: every source its assertions depend on selects it.
for changed in crates/warp-core/src/echo_operation.rs crates/warp-core/src/echo_operation/bounded_read.rs crates/warp-core/src/effect_package_host.rs crates/warp-core/src/trusted_runtime_host.rs crates/warp-core/src/engine_impl.rs crates/warp-core/src/lib.rs crates/warp-core/src/edict_read.rs crates/warp-core/src/edict_read/decode.rs crates/warp-core/src/edict_pure/model.rs crates/warp-core/tests/fixtures/ambyte-node-atom-read/MANIFEST.json crates/warp-core/tests/bounded_read_installation_tests.rs; do
  installation_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full "$changed")"
  if printf '%s\n' "$installation_output" | grep -q -- 'test -p warp-core --features trusted_runtime --test bounded_read_installation_tests'; then
    pass "full verification selects bounded-read installation tests for $changed"
  else
    fail "full verification should select bounded-read installation tests for $changed"
    printf '%s\n' "$installation_output"
  fi
done

# Bounded-read invocation decoding: the same sources, the decoder's own
# module and the test file select it.
for changed in crates/warp-core/src/echo_operation.rs crates/warp-core/src/echo_operation/bounded_read.rs crates/warp-core/src/echo_operation/bounded_read_invocation.rs crates/warp-core/src/effect_package_host.rs crates/warp-core/src/trusted_runtime_host.rs crates/warp-core/src/engine_impl.rs crates/warp-core/src/lib.rs crates/warp-core/src/edict_read.rs crates/warp-core/src/edict_read/decode.rs crates/warp-core/src/edict_pure/model.rs crates/warp-core/tests/fixtures/ambyte-node-atom-read/MANIFEST.json crates/warp-core/tests/bounded_read_invocation_tests.rs crates/warp-core/tests/bounded_read_invocation/decoding.rs crates/warp-core/tests/bounded_read_invocation/refusing_paths.rs; do
  invocation_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full "$changed")"
  if printf '%s\n' "$invocation_output" | grep -q -- 'test -p warp-core --features trusted_runtime --test bounded_read_invocation_tests'; then
    pass "full verification selects bounded-read invocation tests for $changed"
  else
    fail "full verification should select bounded-read invocation tests for $changed"
    printf '%s\n' "$invocation_output"
  fi
done

engine_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full crates/warp-core/src/engine_impl.rs)"
if printf '%s\n' "$engine_output" | grep -q -- '--test inbox'; then
  pass "engine changes still select the inbox tests"
else
  fail "engine changes should still select the inbox tests"
  printf '%s\n' "$engine_output"
fi

for changed in crates/warp-core/src/edict_read.rs crates/warp-core/src/edict_read/evaluate.rs; do
  read_output="$(VERIFY_LOCAL_FULL_TESTS=1 run_fake_verify full "$changed")"
  if printf '%s\n' "$read_output" | grep -q -- 'test -p warp-core --features trusted_runtime --test edict_node_read_tests'; then
    pass "full verification selects node read tests for $changed"
  else
    fail "full verification should select node read tests for $changed"
    printf '%s\n' "$read_output"
  fi
done

fake_pre_push_observation_output="$(run_fake_verify pre-push crates/warp-core/src/observation.rs)"
fake_pre_push_observation_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_observation_output")"
if printf '%s\n' "$fake_pre_push_observation_cargo_log" | grep -q 'test -p warp-core --lib observation::tests'; then
  pass "pre-push maps changed Rust modules to exact lib-module test slices"
else
  fail "pre-push should test the exact changed Rust module slice"
  printf '%s\n' "$fake_pre_push_observation_output"
fi
if printf '%s\n' "$fake_pre_push_observation_cargo_log" | grep -q 'test -p warp-core --lib$'; then
  fail "pre-push must not run the broad warp-core lib test lane for a single module"
  printf '%s\n' "$fake_pre_push_observation_output"
else
  pass "pre-push avoids broad lib test lanes for single-module Rust edits"
fi
if printf '%s\n' "$fake_pre_push_observation_cargo_log" | grep -Eq 'clippy -p warp-core|check -p warp-core'; then
  fail "pre-push must not run clippy/check when an exact changed-module test slice exists"
  printf '%s\n' "$fake_pre_push_observation_output"
else
  pass "pre-push does not add clippy/check on top of exact changed-module tests"
fi

fake_pre_push_warp_math_prng_output="$(run_fake_verify pre-push crates/warp-math/tests/prng_golden_regression.rs)"
fake_pre_push_warp_math_prng_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_prng_output")"
if printf '%s\n' "$fake_pre_push_warp_math_prng_cargo_log" | grep -q -- 'test -p warp-math --features golden_prng --test prng_golden_regression'; then
  pass "pre-push keeps required golden PRNG feature for the exact integration test"
else
  fail "pre-push should keep required golden_prng feature for prng_golden_regression"
  printf '%s\n' "$fake_pre_push_warp_math_prng_output"
fi

fake_pre_push_warp_math_fixed_output="$(run_fake_verify pre-push crates/warp-math/tests/dfix64_tests.rs)"
fake_pre_push_warp_math_fixed_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_fixed_output")"
if printf '%s\n' "$fake_pre_push_warp_math_fixed_cargo_log" | grep -q -- 'test -p warp-math --features det_fixed --test dfix64_tests'; then
  pass "pre-push keeps required fixed-point feature for the exact integration test"
else
  fail "pre-push should keep required det_fixed feature for dfix64_tests"
  printf '%s\n' "$fake_pre_push_warp_math_fixed_output"
fi

fake_pre_push_bunny_numeric_output="$(run_fake_verify pre-push crates/warp-math/tests/bunny_numeric_contract.rs)"
fake_pre_push_bunny_numeric_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_bunny_numeric_output")"
if printf '%s\n' "$fake_pre_push_bunny_numeric_cargo_log" | grep -q -- 'test -p warp-math --features det_fixed --test bunny_numeric_contract'; then
  pass "pre-push exercises the Bunny-backed DFix64 compatibility vectors"
else
  fail "pre-push must enable det_fixed for bunny_numeric_contract"
  printf '%s\n' "$fake_pre_push_bunny_numeric_output"
fi

fake_pre_push_warp_math_serde_output="$(run_fake_verify pre-push crates/warp-math/tests/determinism_policy_tests.rs)"
fake_pre_push_warp_math_serde_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_serde_output")"
if printf '%s\n' "$fake_pre_push_warp_math_serde_cargo_log" | grep -q -- 'test -p warp-math --features serde --test determinism_policy_tests'; then
  pass "pre-push keeps required serde feature for the exact integration test"
else
  fail "pre-push should keep required serde feature for determinism_policy_tests"
  printf '%s\n' "$fake_pre_push_warp_math_serde_output"
fi

for parallel_target in parallel_engine_integration_multiwarp parallel_merge_tripwire parallel_merge_warpopkey parallel_openportal_rules parallel_stress_multiwarp; do
  parallel_output="$(run_fake_verify pre-push "crates/warp-core/tests/${parallel_target}.rs")"
  parallel_cargo_log="$(extract_log_section cargo-log "$parallel_output")"
  if printf '%s\n' "$parallel_cargo_log" | grep -qE -- "test -p warp-core --features delta_validate --test ${parallel_target}\$"; then
    pass "pre-push keeps delta_validate for ${parallel_target}"
  else
    fail "pre-push omitted delta_validate for ${parallel_target}"
  fi
done

anchor_output="$(run_fake_verify pre-push crates/warp-core/tests/causal_anchor_external_consumer_tests.rs)"
anchor_cargo_log="$(extract_log_section cargo-log "$anchor_output")"
if printf '%s\n' "$anchor_cargo_log" | grep -qE -- "test -p warp-core --features native_rule_bootstrap,trusted_runtime --test causal_anchor_external_consumer_tests\$"; then
  pass "pre-push derives manifest features for causal_anchor_external_consumer_tests"
else
  fail "pre-push omitted manifest features for causal_anchor_external_consumer_tests"
fi

for module in decoding refusing_paths; do
  module_output="$(run_fake_verify pre-push "crates/warp-core/tests/bounded_read_invocation/${module}.rs")"
  module_cargo_log="$(extract_log_section cargo-log "$module_output")"
  if printf '%s\n' "$module_cargo_log" | grep -qE -- "--test bounded_read_invocation_tests\$"; then
    pass "pre-push selects bounded_read_invocation_tests for its ${module} module"
  else
    fail "pre-push should select bounded_read_invocation_tests for its ${module} module"
    printf '%s\n' "$module_output"
  fi
done

optic_output="$(run_fake_verify pre-push crates/warp-core/tests/optic_invocation_admission_tests.rs)"
optic_cargo_log="$(extract_log_section cargo-log "$optic_output")"
if printf '%s\n' "$optic_cargo_log" | grep -qE -- "test -p warp-core --features manifest_only_feature,host_test --test optic_invocation_admission_tests\$"; then
  pass "pre-push takes manifest features as the baseline for a mapped target"
else
  fail "pre-push ignored the manifest features of mapped optic_invocation_admission_tests"
  printf '%s\n' "$optic_cargo_log"
fi

fake_pre_push_warp_core_parallel_output="$(run_fake_verify pre-push crates/warp-core/tests/parallel_parallel_exec.rs)"
fake_pre_push_warp_core_parallel_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_core_parallel_output")"
if printf '%s\n' "$fake_pre_push_warp_core_parallel_cargo_log" | grep -q -- 'test -p warp-core --features delta_validate --test parallel_parallel_exec'; then
  pass "pre-push keeps required delta_validate feature for parallel execution integration test"
else
  fail "pre-push should keep required delta_validate feature for parallel_parallel_exec"
  printf '%s\n' "$fake_pre_push_warp_core_parallel_output"
fi

fake_pre_push_warp_core_recovery_output="$(run_fake_verify pre-push crates/warp-core/tests/scheduler_fault_recovery_authority.rs)"
fake_pre_push_warp_core_recovery_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_core_recovery_output")"
if printf '%s\n' "$fake_pre_push_warp_core_recovery_cargo_log" | grep -q -- 'test -p warp-core --features trusted_runtime --test scheduler_fault_recovery_authority'; then
  pass "pre-push keeps required trusted_runtime feature for scheduler fault recovery authority test"
else
  fail "pre-push should keep required trusted_runtime feature for scheduler_fault_recovery_authority"
  printf '%s\n' "$fake_pre_push_warp_core_recovery_output"
fi

fake_pre_push_provider_contract_output="$(run_fake_verify pre-push crates/warp-core/tests/provider_contract_admission_tests.rs)"
fake_pre_push_provider_contract_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_provider_contract_output")"
if printf '%s\n' "$fake_pre_push_provider_contract_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime --test provider_contract_admission_tests'; then
  pass "pre-push keeps required provider admission features for the exact integration test"
else
  fail "pre-push should keep required provider admission features for provider_contract_admission_tests"
  printf '%s\n' "$fake_pre_push_provider_contract_output"
fi

fake_pre_push_executable_operation_output="$(run_fake_verify pre-push crates/warp-core/tests/executable_operation_pipeline_tests.rs)"
fake_pre_push_executable_operation_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_executable_operation_output")"
if printf '%s\n' "$fake_pre_push_executable_operation_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime,host_test --test executable_operation_pipeline_tests'; then
  pass "pre-push keeps required scheduler Action features for the exact integration test"
else
  fail "pre-push should keep required scheduler Action features for executable_operation_pipeline_tests"
  printf '%s\n' "$fake_pre_push_executable_operation_output"
fi

fake_pre_push_installed_contract_output="$(run_fake_verify pre-push crates/warp-core/tests/installed_contract_registry_tests.rs)"
fake_pre_push_installed_contract_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_installed_contract_output")"
if printf '%s\n' "$fake_pre_push_installed_contract_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap --test installed_contract_registry_tests'; then
  pass "pre-push keeps required installed-contract feature for the exact integration test"
else
  fail "pre-push should keep required native_rule_bootstrap feature for installed_contract_registry_tests"
  printf '%s\n' "$fake_pre_push_installed_contract_output"
fi

fake_pre_push_external_contract_output="$(run_fake_verify pre-push crates/warp-core/tests/external_consumer_contract_fixture_tests.rs)"
fake_pre_push_external_contract_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_external_contract_output")"
if printf '%s\n' "$fake_pre_push_external_contract_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime --test external_consumer_contract_fixture_tests'; then
  pass "pre-push keeps required external contract features for the exact integration test"
else
  fail "pre-push should keep required external contract features for external_consumer_contract_fixture_tests"
  printf '%s\n' "$fake_pre_push_external_contract_output"
fi

fake_pre_push_trusted_host_output="$(run_fake_verify pre-push crates/warp-core/tests/trusted_runtime_host_loop_tests.rs)"
fake_pre_push_trusted_host_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_trusted_host_output")"
if printf '%s\n' "$fake_pre_push_trusted_host_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime,host_test --test trusted_runtime_host_loop_tests'; then
  pass "pre-push keeps required trusted-host features for the exact integration test"
else
  fail "pre-push should keep required trusted-host features for trusted_runtime_host_loop_tests"
  printf '%s\n' "$fake_pre_push_trusted_host_output"
fi

fake_pre_push_warp_core_helper_output="$(run_fake_verify pre-push crates/warp-core/tests/common/mod.rs)"
fake_pre_push_warp_core_helper_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_core_helper_output")"
if printf '%s\n' "$fake_pre_push_warp_core_helper_cargo_log" | grep -q -- '--test mod'; then
  fail "pre-push must not map nested integration-test helpers to a fake mod test target"
  printf '%s\n' "$fake_pre_push_warp_core_helper_output"
else
  pass "pre-push skips nested integration-test helper modules"
fi

fake_pre_push_warp_math_prng_src_output="$(run_fake_verify pre-push crates/warp-math/src/prng.rs)"
fake_pre_push_warp_math_prng_src_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_prng_src_output")"
if printf '%s\n' "$fake_pre_push_warp_math_prng_src_cargo_log" | grep -q -- 'test -p warp-math --lib prng::tests'; then
  pass "pre-push maps modules with inline tests to exact module test filters"
else
  fail "pre-push should map modules with inline tests to exact module test filters"
  printf '%s\n' "$fake_pre_push_warp_math_prng_src_output"
fi

fake_pre_push_trusted_runtime_src_output="$(run_fake_verify pre-push crates/warp-core/src/trusted_runtime_host.rs)"
fake_pre_push_trusted_runtime_src_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_trusted_runtime_src_output")"
if printf '%s\n' "$fake_pre_push_trusted_runtime_src_cargo_log" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime --lib trusted_runtime_host::tests'; then
  pass "pre-push keeps required features for trusted-runtime inline tests"
else
  fail "pre-push should keep required features for trusted_runtime_host inline tests"
  printf '%s\n' "$fake_pre_push_trusted_runtime_src_output"
fi

fake_pre_push_warp_math_root_test_output="$(run_fake_verify pre-push crates/warp-math/src/root_level_test.rs)"
fake_pre_push_warp_math_root_test_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_root_test_output")"
if printf '%s\n' "$fake_pre_push_warp_math_root_test_cargo_log" | grep -q -- 'test -p warp-math --lib root_level_test::tests'; then
  fail "pre-push must not synthesize module::tests filters from root-level test functions"
  printf '%s\n' "$fake_pre_push_warp_math_root_test_output"
else
  pass "pre-push avoids fake module filters for root-level test functions"
fi
if printf '%s\n' "$fake_pre_push_warp_math_root_test_cargo_log" | grep -q -- 'check -p warp-math --quiet'; then
  pass "pre-push falls back to crate check for root-level test-only modules"
else
  fail "pre-push should fall back to crate check for root-level test-only modules"
  printf '%s\n' "$fake_pre_push_warp_math_root_test_output"
fi

fake_pre_push_warp_math_fixture_tests_output="$(run_fake_verify pre-push crates/warp-math/src/fixture_tests.rs)"
fake_pre_push_warp_math_fixture_tests_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_fixture_tests_output")"
if printf '%s\n' "$fake_pre_push_warp_math_fixture_tests_cargo_log" | grep -q -- 'test -p warp-math --lib fixture_tests::tests'; then
  fail "pre-push must not synthesize module::tests filters from non-tests test modules"
  printf '%s\n' "$fake_pre_push_warp_math_fixture_tests_output"
else
  pass "pre-push avoids fake module filters for non-tests test modules"
fi

fake_pre_push_warp_math_mat4_src_output="$(run_fake_verify pre-push crates/warp-math/src/mat4.rs)"
fake_pre_push_warp_math_mat4_src_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_mat4_src_output")"
if printf '%s\n' "$fake_pre_push_warp_math_mat4_src_cargo_log" | grep -q -- 'test -p warp-math --lib mat4::tests'; then
  fail "pre-push must not run fake module test filters for modules without inline tests"
  printf '%s\n' "$fake_pre_push_warp_math_mat4_src_output"
else
  pass "pre-push avoids fake module test filters for modules without inline tests"
fi
if printf '%s\n' "$fake_pre_push_warp_math_mat4_src_cargo_log" | grep -q -- 'check -p warp-math --quiet'; then
  pass "pre-push falls back to crate check for modules without inline tests"
else
  fail "pre-push should fall back to crate check for modules without inline tests"
  printf '%s\n' "$fake_pre_push_warp_math_mat4_src_output"
fi

fake_pre_push_warp_math_bin_src_output="$(run_fake_verify pre-push crates/warp-math/src/bin/gen_sin_qtr_lut.rs)"
fake_pre_push_warp_math_bin_src_cargo_log="$(extract_log_section cargo-log "$fake_pre_push_warp_math_bin_src_output")"
if printf '%s\n' "$fake_pre_push_warp_math_bin_src_cargo_log" | grep -q -- 'test -p warp-math --lib bin::gen_sin_qtr_lut::tests'; then
  fail "pre-push must not treat src/bin files as lib module test filters"
  printf '%s\n' "$fake_pre_push_warp_math_bin_src_output"
else
  pass "pre-push does not treat src/bin files as lib module tests"
fi
if printf '%s\n' "$fake_pre_push_warp_math_bin_src_cargo_log" | grep -q -- 'test -p warp-math --bin gen_sin_qtr_lut'; then
  pass "pre-push maps src/bin files to exact binary tests"
else
  fail "pre-push should map src/bin files to exact binary tests"
  printf '%s\n' "$fake_pre_push_warp_math_bin_src_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_default_output="$(run_fake_verify full crates/warp-core/src/provenance_store.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_default_output" | grep -q 'test -p warp-core --lib'; then
  pass "warp-core default smoke keeps the lib test lane"
else
  fail "warp-core default smoke should keep the lib test lane"
  printf '%s\n' "$fake_warp_core_default_output"
fi
if printf '%s\n' "$fake_warp_core_default_output" | grep -q -- '--test inbox'; then
  fail "warp-core default smoke should not always pull inbox"
  printf '%s\n' "$fake_warp_core_default_output"
else
  pass "warp-core default smoke avoids inbox when the file family does not need it"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_provider_contract_output="$(run_fake_verify full crates/warp-core/tests/provider_contract_admission_tests.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_provider_contract_output" | grep -q -- 'test -p warp-core --features native_rule_bootstrap,trusted_runtime --test provider_contract_admission_tests'; then
  pass "full verification keeps required provider admission test features"
else
  fail "full verification should keep required provider admission test features"
  printf '%s\n' "$fake_warp_core_provider_contract_output"
fi
if printf '%s\n' "$fake_warp_core_provider_contract_output" | grep -q -- 'clippy -p warp-core --features native_rule_bootstrap,trusted_runtime --test provider_contract_admission_tests'; then
  pass "full verification keeps required provider admission clippy features"
else
  fail "full verification should keep required provider admission clippy features"
  printf '%s\n' "$fake_warp_core_provider_contract_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_optic_artifact_output="$(run_fake_verify full crates/warp-core/src/optic_artifact.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_optic_artifact_output" | grep -q -- '--test optic_artifact_registry_tests'; then
  pass "optic artifact changes pull the registry smoke test"
else
  fail "optic artifact changes should pull the registry smoke test"
  printf '%s\n' "$fake_warp_core_optic_artifact_output"
fi
if printf '%s\n' "$fake_warp_core_optic_artifact_output" | grep -q -- '--test optic_invocation_admission_tests'; then
  pass "optic artifact changes pull the invocation admission smoke test"
else
  fail "optic artifact changes should pull the invocation admission smoke test"
  printf '%s\n' "$fake_warp_core_optic_artifact_output"
fi
if printf '%s\n' "$fake_warp_core_optic_artifact_output" | grep -q -- '--test causal_fact_publication_tests'; then
  pass "optic artifact changes pull the causal fact publication smoke test"
else
  fail "optic artifact changes should pull the causal fact publication smoke test"
  printf '%s\n' "$fake_warp_core_optic_artifact_output"
fi
if printf '%s\n' "$fake_warp_core_optic_artifact_output" | grep -q -- '--test capability_grant_intent_tests'; then
  pass "optic artifact changes pull the capability grant intent smoke test"
else
  fail "optic artifact changes should pull the capability grant intent smoke test"
  printf '%s\n' "$fake_warp_core_optic_artifact_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_causal_facts_output="$(run_fake_verify full crates/warp-core/src/causal_facts.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_causal_facts_output" | grep -q -- '--test causal_fact_publication_tests'; then
  pass "causal fact source changes pull the causal fact publication smoke test"
else
  fail "causal fact source changes should pull the causal fact publication smoke test"
  printf '%s\n' "$fake_warp_core_causal_facts_output"
fi
if printf '%s\n' "$fake_warp_core_causal_facts_output" | grep -q -- '--test optic_artifact_registry_tests'; then
  pass "causal fact source changes pull the artifact registry smoke test"
else
  fail "causal fact source changes should pull the artifact registry smoke test"
  printf '%s\n' "$fake_warp_core_causal_facts_output"
fi
if printf '%s\n' "$fake_warp_core_causal_facts_output" | grep -q -- '--test optic_invocation_admission_tests'; then
  pass "causal fact source changes pull the invocation admission smoke test"
else
  fail "causal fact source changes should pull the invocation admission smoke test"
  printf '%s\n' "$fake_warp_core_causal_facts_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_runtime_output="$(run_fake_verify full crates/warp-core/src/coordinator.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_runtime_output" | grep -q -- '--test inbox'; then
  pass "runtime-facing warp-core changes pull the inbox smoke test"
else
  fail "runtime-facing warp-core changes should pull the inbox smoke test"
  printf '%s\n' "$fake_warp_core_runtime_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_core_playback_output="$(run_fake_verify full crates/warp-core/src/playback.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_core_playback_output" | grep -q -- '--test playback_cursor_tests'; then
  pass "playback changes pull the playback cursor smoke test"
else
  fail "playback changes should pull the playback cursor smoke test"
  printf '%s\n' "$fake_warp_core_playback_output"
fi
if printf '%s\n' "$fake_warp_core_playback_output" | grep -q -- '--test outputs_playback_tests'; then
  pass "playback changes pull the outputs playback smoke test"
else
  fail "playback changes should pull the outputs playback smoke test"
  printf '%s\n' "$fake_warp_core_playback_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_math_prng_output="$(run_fake_verify full crates/warp-math/src/prng.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_math_prng_output" | grep -q -- 'test -p warp-math --features golden_prng --test prng_golden_regression'; then
  pass "PRNG changes pull the golden regression smoke test"
else
  fail "PRNG changes should pull the golden regression smoke test"
  printf '%s\n' "$fake_warp_math_prng_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_wasm_lib_output="$(run_fake_verify full crates/warp-wasm/src/lib.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_wasm_lib_output" | grep -q 'test -p warp-wasm --lib'; then
  pass "warp-wasm lib changes use the plain lib smoke lane"
else
  fail "warp-wasm lib changes should use the plain lib smoke lane"
  printf '%s\n' "$fake_warp_wasm_lib_output"
fi
if printf '%s\n' "$fake_warp_wasm_lib_output" | grep -q -- '--features engine --lib'; then
  fail "warp-wasm lib changes should not force the engine smoke lane"
  printf '%s\n' "$fake_warp_wasm_lib_output"
else
  pass "warp-wasm lib changes avoid the engine smoke lane"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_warp_wasm_kernel_output="$(run_fake_verify full crates/warp-wasm/src/warp_kernel.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_warp_wasm_kernel_output" | grep -q -- 'test -p warp-wasm --features engine --lib'; then
  pass "warp-kernel changes use the engine-enabled lib smoke lane"
else
  fail "warp-kernel changes should use the engine-enabled lib smoke lane"
  printf '%s\n' "$fake_warp_wasm_kernel_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_echo_wasm_abi_kernel_port_output="$(run_fake_verify full crates/echo-wasm-abi/src/kernel_port.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_echo_wasm_abi_kernel_port_output" | grep -q -- 'test -p echo-wasm-abi --lib'; then
  pass "echo-wasm-abi kernel-port changes keep the lib smoke lane"
else
  fail "echo-wasm-abi kernel-port changes should keep the lib smoke lane"
  printf '%s\n' "$fake_echo_wasm_abi_kernel_port_output"
fi

VERIFY_LOCAL_FULL_TESTS=1
fake_echo_wasm_abi_canonical_output="$(run_fake_verify full crates/echo-wasm-abi/src/canonical.rs)"
unset VERIFY_LOCAL_FULL_TESTS
if printf '%s\n' "$fake_echo_wasm_abi_canonical_output" | grep -q -- '--test canonical_vectors'; then
  pass "canonical ABI changes pull canonical vector coverage"
else
  fail "canonical ABI changes should pull canonical vector coverage"
  printf '%s\n' "$fake_echo_wasm_abi_canonical_output"
fi
if printf '%s\n' "$fake_echo_wasm_abi_canonical_output" | grep -q -- '--test non_canonical_floats'; then
  pass "canonical ABI changes pull non-canonical float coverage"
else
  fail "canonical ABI changes should pull non-canonical float coverage"
  printf '%s\n' "$fake_echo_wasm_abi_canonical_output"
fi
if printf '%s\n' "$fake_echo_wasm_abi_canonical_output" | grep -q -- 'test -p echo-wasm-abi --lib'; then
  fail "canonical ABI changes should not always force the lib smoke lane"
  printf '%s\n' "$fake_echo_wasm_abi_canonical_output"
else
  pass "canonical ABI changes avoid the generic lib smoke lane"
fi

fake_edict_component_output="$(run_fake_verify full schemas/edict-provider/components/v1/lowerer.echo-dpo.component.wasm)"
if printf '%s\n' "$fake_edict_component_output" | grep -q 'critical local gate (targeted-rust)'; then
  pass "checked Edict component changes select the lowerer Rust scope"
else
  fail "checked Edict component changes should select the lowerer Rust scope"
  printf '%s\n' "$fake_edict_component_output"
fi
if printf '%s\n' "$fake_edict_component_output" | grep -q -- 'clippy -p echo-edict-provider-lowerer --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs'; then
  pass "checked Edict component changes run wasm-target strict Clippy"
else
  fail "checked Edict component changes should run wasm-target strict Clippy"
  printf '%s\n' "$fake_edict_component_output"
fi
if printf '%s\n' "$fake_edict_component_output" | grep -q '^edict-provider-host-v1$'; then
  pass "checked Edict component changes run the isolated host witness"
else
  fail "checked Edict component changes should run the isolated host witness"
  printf '%s\n' "$fake_edict_component_output"
fi

fake_edict_wit_output="$(run_fake_verify full crates/echo-edict-provider-lowerer/wit/edict-target-provider.wit)"
if printf '%s\n' "$fake_edict_wit_output" | grep -q 'critical local gate (targeted-rust)'; then
  pass "Edict lowerer WIT changes select the lowerer Rust scope"
else
  fail "Edict lowerer WIT changes should select the lowerer Rust scope"
  printf '%s\n' "$fake_edict_wit_output"
fi
if printf '%s\n' "$fake_edict_wit_output" | grep -q -- 'clippy -p echo-edict-provider-lowerer --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs'; then
  pass "Edict lowerer WIT changes run wasm-target strict Clippy"
else
  fail "Edict lowerer WIT changes should run wasm-target strict Clippy"
  printf '%s\n' "$fake_edict_wit_output"
fi
if printf '%s\n' "$fake_edict_wit_output" | grep -q '^edict-provider-host-v1$'; then
  pass "Edict lowerer WIT changes run the isolated host witness"
else
  fail "Edict lowerer WIT changes should run the isolated host witness"
  printf '%s\n' "$fake_edict_wit_output"
fi

fake_edict_host_output="$(run_fake_verify full tests/edict-provider-host-v1/tests/provider_host.rs)"
if printf '%s\n' "$fake_edict_host_output" | grep -q -- 'clippy -p echo-edict-provider-lowerer --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs'; then
  pass "isolated Edict host changes run wasm-target strict Clippy"
else
  fail "isolated Edict host changes should run wasm-target strict Clippy"
  printf '%s\n' "$fake_edict_host_output"
fi
if printf '%s\n' "$fake_edict_host_output" | grep -q '^edict-provider-host-v1$'; then
  pass "isolated Edict host changes rerun the host witness"
else
  fail "isolated Edict host changes should rerun the host witness"
  printf '%s\n' "$fake_edict_host_output"
fi

fake_edict_host_script_output="$(run_fake_verify full scripts/verify-edict-provider-host-v1.sh)"
if printf '%s\n' "$fake_edict_host_script_output" | grep -q '^edict-provider-host-v1$'; then
  pass "Edict host verifier script changes rerun the host witness"
else
  fail "Edict host verifier script changes should rerun the host witness"
  printf '%s\n' "$fake_edict_host_script_output"
fi

assert_verifier_local_route() {
  local description="$1"
  local changed_file="$2"
  local preserve_lowerer_route="${3:-0}"
  local output
  output="$(run_fake_verify full "$changed_file")"

  if printf '%s\n' "$output" | grep -q 'critical local gate (targeted-rust)'; then
    pass "$description selects the targeted Rust scope"
  else
    fail "$description should select the targeted Rust scope"
    printf '%s\n' "$output"
  fi
  if printf '%s\n' "$output" | grep -q -- 'clippy -p echo-edict-provider-verifier --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs'; then
    pass "$description runs verifier wasm-target strict Clippy"
  else
    fail "$description should run verifier wasm-target strict Clippy"
    printf '%s\n' "$output"
  fi
  if printf '%s\n' "$output" | grep -q '^edict-provider-host-v1$'; then
    pass "$description runs the isolated Edict host witness"
  else
    fail "$description should run the isolated Edict host witness"
    printf '%s\n' "$output"
  fi
  if [[ "$preserve_lowerer_route" == "1" ]]; then
    if printf '%s\n' "$output" | grep -q -- 'clippy -p echo-edict-provider-lowerer --target wasm32-unknown-unknown --lib -- -D warnings -D missing_docs'; then
      pass "$description preserves the lowerer wasm-target route"
    else
      fail "$description should preserve the lowerer wasm-target route"
      printf '%s\n' "$output"
    fi
  fi
}

assert_verifier_local_route \
  "verifier crate changes" \
  crates/echo-edict-provider-verifier/src/lib.rs
assert_verifier_local_route \
  "verifier semantic-resource changes" \
  crates/echo-edict-provider-verifier/resources/resource.target-ir.cbor
assert_verifier_local_route \
  "verifier WIT changes" \
  crates/echo-edict-provider-verifier/wit/edict-target-provider.wit
assert_verifier_local_route \
  "checked verifier component changes" \
  schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm \
  1
assert_verifier_local_route \
  "shared Edict host changes" \
  tests/edict-provider-host-v1/tests/host_contract.rs \
  1
assert_verifier_local_route \
  "shared provider component-builder changes" \
  xtask/src/provider_lowerer_component.rs \
  1

fake_warp_wasm_readme_output="$(run_fake_verify full crates/warp-wasm/README.md)"
if printf '%s\n' "$fake_warp_wasm_readme_output" | grep -q 'critical local gate (tooling-only)'; then
  pass "non-rust critical crate docs stay off the Rust smoke lanes"
else
  fail "non-rust critical crate docs should stay off the Rust smoke lanes"
  printf '%s\n' "$fake_warp_wasm_readme_output"
fi
if printf '%s\n' "$fake_warp_wasm_readme_output" | grep -q 'tests-runtime'; then
  fail "non-rust critical crate docs should not launch runtime smoke lanes"
  printf '%s\n' "$fake_warp_wasm_readme_output"
else
  pass "non-rust critical crate docs skip runtime smoke lanes"
fi

fake_tooling_output="$(run_fake_verify full scripts/verify-local.sh)"
if printf '%s\n' "$fake_tooling_output" | grep -q 'critical local gate (tooling-only)'; then
  pass "tooling-only full verification uses the tooling-only scope"
else
  fail "tooling-only full verification should stay in tooling-only scope"
  printf '%s\n' "$fake_tooling_output"
fi
if printf '%s\n' "$fake_tooling_output" | grep -q 'fmt' \
  && printf '%s\n' "$fake_tooling_output" | grep -q 'guards'; then
  pass "tooling-only full verification keeps the local syntax and guard coverage"
else
  fail "tooling-only full verification should keep the local syntax and guard coverage"
  printf '%s\n' "$fake_tooling_output"
fi
if printf '%s\n' "$fake_tooling_output" | grep -q 'hook-tests'; then
  fail "tooling-only full verification should leave hook regressions to CI by default"
  printf '%s\n' "$fake_tooling_output"
else
  pass "tooling-only full verification leaves hook regressions to CI by default"
fi
if printf '%s\n' "$fake_tooling_output" | grep -q 'target/verify-lanes/full-clippy-core'; then
  fail "tooling-only full verification should not launch core Rust lanes"
  printf '%s\n' "$fake_tooling_output"
else
  pass "tooling-only full verification skips core Rust lanes"
fi
VERIFY_LOCAL_HOOK_TESTS=1
fake_tooling_hook_output="$(run_fake_verify full scripts/verify-local.sh)"
unset VERIFY_LOCAL_HOOK_TESTS
if printf '%s\n' "$fake_tooling_hook_output" | grep -q 'hook-tests'; then
  pass "tooling-only full verification keeps an explicit hook regression opt-in"
else
  fail "tooling-only full verification should keep an explicit hook regression opt-in"
  printf '%s\n' "$fake_tooling_hook_output"
fi
if printf '%s\n' "$fake_tooling_hook_output" | grep -q '^test_verify_local\.sh$'; then
  pass "verify-local changes run the focused verify-local hook regression"
else
  fail "verify-local changes should run the focused verify-local hook regression"
  printf '%s\n' "$fake_tooling_hook_output"
fi
if printf '%s\n' "$fake_tooling_hook_output" | grep -q '^test_runtime_schema_validation\.sh$'; then
  fail "verify-local changes should skip unrelated runtime schema hook tests"
  printf '%s\n' "$fake_tooling_hook_output"
else
  pass "verify-local changes skip unrelated runtime schema hook tests"
fi

fake_runtime_schema_output="$(run_fake_verify full schemas/runtime/artifact-a-identifiers.graphql)"
if printf '%s\n' "$fake_runtime_schema_output" | grep -q 'PNPM|schema:runtime:check'; then
  pass "runtime schema validation delegates to the pnpm script entrypoint"
else
  fail "runtime schema validation should delegate to the pnpm script entrypoint"
  printf '%s\n' "$fake_runtime_schema_output"
fi

echo "PASS: $PASS"
echo "FAIL: $FAIL"

if [[ $FAIL -gt 0 ]]; then
  exit 1
fi
