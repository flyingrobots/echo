#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly ROOT
readonly MANIFEST="$ROOT/tests/edict-provider-host-v1/Cargo.toml"
readonly HOST_TARGET_DIR="$ROOT/target/edict-provider-host-v1"
readonly COMPONENT_TARGET_DIR="$ROOT/target/provider-lowerer-local"
readonly VERIFIER_COMPONENT_TARGET_DIR="$ROOT/target/provider-verifier-local"

component="${ECHO_PROVIDER_LOWERER_COMPONENT:-schemas/edict-provider/components/v1/lowerer.echo-dpo.component.wasm}"
if [[ "$component" != /* ]]; then
  component="$ROOT/$component"
fi
readonly component

verifier_component="${ECHO_PROVIDER_VERIFIER_COMPONENT:-schemas/edict-provider/components/v1/verifier.echo-dpo.component.wasm}"
if [[ "$verifier_component" != /* ]]; then
  verifier_component="$ROOT/$verifier_component"
fi
readonly verifier_component

cd "$ROOT"

# CI runs the three phases as parallel jobs (flyingrobots/echo#1345); a local
# run with no argument runs all of them in order.
#   host     the conformance, host and generated-helper contract tests
#   package  components, fmt, package and resource tests, clippy, the corpus
#   witness  the pinned public compiler witnesses (CI, or opt-in locally)
readonly PHASE="${1:-all}"
case "$PHASE" in
  all | host | package | witness) ;;
  *)
    echo "usage: $0 [all|host|package|witness]" >&2
    exit 2
    ;;
esac
run_phase() {
  [[ "$PHASE" == all || "$PHASE" == "$1" ]]
}

# Prints the time since the previous mark, so the CI log shows each step's cost.
step_started=$SECONDS
step_name=setup
mark_step() {
  echo "phase timing: ${step_name}: $((SECONDS - step_started))s"
  step_name="$1"
  step_started=$SECONDS
}
trap 'mark_step end' EXIT

if run_phase package; then
mark_step components
cargo +1.100.1 xtask provider-lowerer-component build \
  --target-dir "$COMPONENT_TARGET_DIR"
cargo +1.100.1 xtask provider-lowerer-component audit \
  --input "$component"
cargo +1.100.1 xtask provider-verifier-component build \
  --target-dir "$VERIFIER_COMPONENT_TARGET_DIR"
cargo +1.100.1 xtask provider-verifier-component audit \
  --input "$verifier_component"

mark_step host-fmt
cargo +1.100.1 fmt --manifest-path "$MANIFEST" --all -- --check
fi

if run_phase host; then
mark_step conformance_contract
CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 test \
    --manifest-path "$MANIFEST" \
    --locked \
    --test conformance_contract

mark_step host_contract
ECHO_PROVIDER_LOWERER_COMPONENT="$component" \
  ECHO_PROVIDER_VERIFIER_COMPONENT="$verifier_component" \
  CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 test \
    --manifest-path "$MANIFEST" \
    --locked \
    --test host_contract

mark_step generated_helper_contract
CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 test \
    --manifest-path "$MANIFEST" \
    --locked \
    --test generated_helper_contract
fi

if run_phase package; then
mark_step package_contract
CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 test \
    --manifest-path "$MANIFEST" \
    --locked \
    --test package_contract

mark_step verifier_resource_sync
CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 test \
    --manifest-path "$MANIFEST" \
    --locked \
    --test verifier_resource_sync

mark_step host-clippy
CARGO_TARGET_DIR="$HOST_TARGET_DIR" \
  cargo +1.100.1 clippy \
    --manifest-path "$MANIFEST" \
    --locked \
    --all-targets \
    -- \
    -D warnings

mark_step core-cost-v2-corpus
# The shared edict.core-cost/v2 corpus (flyingrobots/echo#1001) must be exactly
# what the pinned Amblicit compiler produces at each program's minimum budgets.
readonly CORPUS_MANIFEST="$ROOT/tests/edict-core-cost-v2-corpus/Cargo.toml"
readonly CORPUS_TARGET_DIR="$ROOT/target/edict-core-cost-v2-corpus"
cargo +1.100.1 fmt --manifest-path "$CORPUS_MANIFEST" --all -- --check
CARGO_TARGET_DIR="$CORPUS_TARGET_DIR" \
  cargo +1.100.1 clippy \
    --manifest-path "$CORPUS_MANIFEST" \
    --locked \
    --all-targets \
    -- \
    -D warnings
CARGO_TARGET_DIR="$CORPUS_TARGET_DIR" \
  cargo +1.100.1 run \
    --release \
    --manifest-path "$CORPUS_MANIFEST" \
    --locked \
    -- "$ROOT/crates/warp-core/tests/fixtures/edict-core-cost-v2" --check
fi

# Public compiler witnesses for typed outgoing-edge and guided closure reads,
# for a flat authored effect program, and for an authored effect program with
# an effect step under the echo.dpo@2 effect target profile.
# The unmodified Amblicit compiler, built from a pinned public revision,
# compiles authored source through the checked provider package and its
# separate verifier; the predecessor package must refuse the byte-read
# control (effect_v2_admission, C010 requirement 3).
# Building the compiler is heavy, so a local run must opt in explicitly.
if [[ "$PHASE" == witness && "${CI:-}" != "true" && "${ECHO_GRAPH_READ_PUBLIC_WITNESS:-}" != "1" ]]; then
  echo "the witness phase needs CI=true or ECHO_GRAPH_READ_PUBLIC_WITNESS=1" >&2
  exit 2
fi
if run_phase witness && [[ "${CI:-}" == "true" || "${ECHO_GRAPH_READ_PUBLIC_WITNESS:-}" == "1" ]]; then
  # One compiler for every profile: originally the merge commit of flyingrobots/amblicit#440
  # on design/ambyte-language, which admits only /v3 catalogs, publishes
  # effect-bound-v1 (CDDL 9609bac2..., manifest 88af3d9d...), carries #401's
  # semanticBound emission (Echo rulings C010 and C015 rule 9; owner amendment
  # A2), #421's derived verifier input cap, the byte-cost rules of #424 and
  # #432, which this provider's lowerer and verifier charge, and the
  # effectBound and effectKeys emission of #428 and #440 (ruling C022 rule 6).
  # Moved to the merge of flyingrobots/amblicit#444, which adds #440, #441 and
  # #442's 4 MiB application-artifact read limit: the certificate-carrying
  # lowerer and verifier exceed the former 1 MiB. Moved to the merge of
  # flyingrobots/amblicit#453 (flyingrobots/echo#1312), which emits effect
  # failure-arm payloads (#448, #449) and publishes arm-payloads-v1 (CDDL
  # 642f6cde..., manifest 0e7fa6b1...), the pack this provider carries.
  # Moved to the merge of flyingrobots/amblicit#455 (flyingrobots/echo#1326,
  # #1334), whose shared-read meter no longer charges a branch arm's block
  # result, so its ReplaceRange bound equals Echo's.
  # Moved to the merge of ambyte-lang/ambyte#501 (flyingrobots/echo#1456),
  # which adds the collections-slot optic lowering; every existing witness
  # still passes at this revision. The provider is unchanged, so the
  # predecessor and its arm-payload control stay as they are: the control
  # exercises the rule that differs between the two providers, and no compiler
  # change in this range (including #478's `fail`-arm effect-bound shape)
  # alters it.
  # Moved to the merge of ambyte-lang/ambyte#503 (flyingrobots/echo#1650),
  # which accepts the `capabilityOffer` provider-manifest artifact kind that
  # flyingrobots/echo#1454 publishes; no existing witness uses the kind, and
  # every one is expected to pass unchanged at this revision.
  readonly AMBLICIT_REVISION=d5f0243864837a69e7ceadd79ad6a1de9e418aec
  # The predecessor provider: Echo's provider one generation behind this one,
  # main's at the merge of flyingrobots/echo#1316, whose package carries the
  # effect-bound-v1 contract schema and so refuses arm-payloads-v1 output.
  # It must refuse the pinned compiler's output cleanly (C010 requirement 3,
  # amended 2026-12-03).
  readonly OLD_PROVIDER_REVISION=fad3e7cff5cc4e7901f83f6f0e94adfe3140bd5e
  readonly AMBLICIT_ROOT="$ROOT/target/amblicit-$AMBLICIT_REVISION"
  readonly GRAPH_READ_FIXTURES="$ROOT/crates/warp-core/tests/fixtures/edict-graph-read"

  mark_step compiler-install
  if [[ ! -x "$AMBLICIT_ROOT/bin/amblicit" ]]; then
    cargo +1.100.1 install --locked \
      --git https://github.com/ambyte-lang/ambyte \
      --rev "$AMBLICIT_REVISION" \
      --root "$AMBLICIT_ROOT" \
      --bin amblicit \
      amblicit-cli
  fi

  if ! git -C "$ROOT" cat-file -e "$OLD_PROVIDER_REVISION^{commit}" 2>/dev/null; then
    git -C "$ROOT" fetch --no-tags --depth=1 origin "$OLD_PROVIDER_REVISION"
  fi
  mkdir -p "$ROOT/target"
  witness_dir="$(mktemp -d "$ROOT/target/graph-read-witness.XXXXXX")"
  readonly witness_dir
  mkdir "$witness_dir/old-provider"
  git -C "$ROOT" archive "$OLD_PROVIDER_REVISION" schemas/edict-provider/package/v1 |
    tar -x -C "$witness_dir/old-provider"

  mark_step graph_read_publication
  cargo +1.100.1 run --locked -p xtask --example graph_read_publication -- \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$GRAPH_READ_FIXTURES" \
    --control "$ROOT/crates/echo-edict-provider-lowerer/tests/fixtures/node-atom-read/source" \
    --work-root "$witness_dir/run" \
    --check

  # Predecessor control (C010 requirement 3, amended 2026-12-03): the provider
  # one generation behind refuses, cleanly and typed, a program that exercises
  # the rule that changed, built by the pinned compiler at its new minimum.
  # The control program is chosen per pin move to exercise the changed rule;
  # a control the predecessor accepts is not a control. For the arm-payloads-v1
  # pack (flyingrobots/echo#1312) it is link-arm-payload: `link` whose read
  # arms build obstruction payloads, so its Core and Target IR arms carry
  # `payload`, which the predecessor's package schema refuses
  # (ArtifactSchemaMismatch at request validation). The current provider
  # builds it at the compiler's minimum, (257, 8836).
  # The example's own controls (below-minimum and predecessor refusals)
  # are unit-tested; CI runs no other `cargo test` over xtask examples.
  mark_step effect_v2_admission
  cargo +1.100.1 test --locked -p xtask --example effect_v2_admission
  mkdir -p "$witness_dir/arm-payload-control/source"
  cp "$ROOT/crates/warp-core/tests/fixtures/edict-effect-v2-admission/link-arm-payload-source/"* \
    "$witness_dir/arm-payload-control/source/"
  cargo +1.100.1 run --locked -p xtask --example effect_v2_admission -- \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --old-provider "$witness_dir/old-provider/schemas/edict-provider/package/v1" \
    --expect-refusal "InvalidProviderInvocation:ArtifactSchemaMismatch@core.artifact,ArtifactSchemaMismatch@semantic_inputs.artifact.artifact#06-target-ir" \
    --fixtures "$witness_dir/arm-payload-control" \
    --work-root "$witness_dir/arm-payload-control-run"

  mark_step effect_program_publication
  # Public compiler witness for a flat authored effect program: the checked
  # lowerer emits an edict-effect-program/v1 package and the separate verifier
  # accepts it; the predecessor provider must refuse the same source.
  readonly OLD_EFFECT_PROVIDER_REVISION=a9792ddc4d757a6c01e2e190c41ec9b521706472
  if ! git -C "$ROOT" cat-file -e "$OLD_EFFECT_PROVIDER_REVISION^{commit}" 2>/dev/null; then
    git -C "$ROOT" fetch --no-tags --depth=1 origin "$OLD_EFFECT_PROVIDER_REVISION"
  fi
  mkdir "$witness_dir/old-effect-provider"
  git -C "$ROOT" archive "$OLD_EFFECT_PROVIDER_REVISION" schemas/edict-provider/package/v1 |
    tar -x -C "$witness_dir/old-effect-provider"

  cargo +1.100.1 run --locked -p xtask --example effect_program_publication -- \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --old-provider "$witness_dir/old-effect-provider/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-program" \
    --work-root "$witness_dir/effect-run" \
    --check

  # Public compiler witness for a source helper with a precondition (#989):
  # the call is proven by the intent's `where` clause, the checked lowerer
  # emits the package and the verifier accepts it; the predecessor provider's
  # contract pack predates preconditions and must refuse the Core.
  cargo +1.100.1 run --locked -p xtask --example effect_program_publication -- \
    --name precondition \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --old-provider "$witness_dir/old-effect-provider/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-function-precondition" \
    --work-root "$witness_dir/precondition-run" \
    --check

  # Public compiler witness for source helpers that build, test and consume an
  # Option (#995): the checked lowerer emits the package and the verifier
  # accepts it; the provider promoted before Option support must refuse it at
  # Echo's lowerer.
  readonly OLD_OPTION_PROVIDER_REVISION=d527f47176d506deae30d3ee4bbf36b924e7bb30
  if ! git -C "$ROOT" cat-file -e "$OLD_OPTION_PROVIDER_REVISION^{commit}" 2>/dev/null; then
    git -C "$ROOT" fetch --no-tags --depth=1 origin "$OLD_OPTION_PROVIDER_REVISION"
  fi
  mkdir "$witness_dir/old-option-provider"
  git -C "$ROOT" archive "$OLD_OPTION_PROVIDER_REVISION" schemas/edict-provider/package/v1 |
    tar -x -C "$witness_dir/old-option-provider"
  cargo +1.100.1 run --locked -p xtask --example effect_program_publication -- \
    --name option \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --old-provider "$witness_dir/old-option-provider/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-option-value" \
    --work-root "$witness_dir/option-run" \
    --check

  # Public compiler witness for every checked integer form and min/max (#998):
  # the checked lowerer emits the package and the verifier accepts it; the
  # provider promoted before checked-integer support must refuse it at Echo's
  # lowerer.
  readonly OLD_CHECKED_PROVIDER_REVISION=9141e79519d3fb8253a928c60d6b42cff76b31af
  if ! git -C "$ROOT" cat-file -e "$OLD_CHECKED_PROVIDER_REVISION^{commit}" 2>/dev/null; then
    git -C "$ROOT" fetch --no-tags --depth=1 origin "$OLD_CHECKED_PROVIDER_REVISION"
  fi
  mkdir "$witness_dir/old-checked-provider"
  git -C "$ROOT" archive "$OLD_CHECKED_PROVIDER_REVISION" schemas/edict-provider/package/v1 |
    tar -x -C "$witness_dir/old-checked-provider"
  cargo +1.100.1 run --locked -p xtask --example effect_program_publication -- \
    --name checked \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --old-provider "$witness_dir/old-checked-provider/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-checked-integer" \
    --work-root "$witness_dir/checked-run" \
    --check

  # The require-payload packages through one real Tick (echo#1321): their
  # charges, bounds and refusal details. No CI workflow step runs these
  # trusted_runtime lib tests otherwise.
  mark_step require_payload-lib-tests
  cargo +1.100.1 test --locked -p warp-core --features trusted_runtime --lib \
    trusted_runtime_host::effect_tick_tests::require_payload

  mark_step effect_step_publication
  # Public compiler witness for an authored effect program with an effect step
  # under the echo.dpo@2 effect target profile (#985): the checked lowerer
  # emits its package and the separate verifier accepts it; the same program
  # under echo.dpo@1, and under a substituted echo.dpo@2 profile, must be
  # refused at Echo's lowerer, and so must the same read called without a
  # failure map although its intrinsic declares failures.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name read \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-step" \
    --work-root "$witness_dir/effect-step-run" \
    --check

  # The same witness for a program calling all five echo.dpo@2 mutation
  # intrinsics without a failure map (amblicit#311), with the same controls.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name write \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-mutations" \
    --work-root "$witness_dir/effect-mutations-run" \
    --check

  # Public source witness for a bounded loop and both statement-branch arms,
  # compiled to structured echo.span-ir/v3 under the current echo.dpo@2 profile.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name structured \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-structured" \
    --work-root "$witness_dir/effect-structured-run" \
    --check

  # The same witness for a program whose helper comes from a digest-pinned
  # source module (echo#1009): the compiler sends an edict.source-closure/v1
  # source and the lowerer checks its `use module` pins.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name source-module \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-source-module" \
    --work-root "$witness_dir/effect-source-module-run" \
    --check

  # The same witness for a program that reads a node's outgoing edges through
  # echo.dpo@2.outgoing-edge-read and writes an edge to what it read
  # (echo#982), with the same echo.dpo@1 and substituted-profile controls.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name link \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-graph-read" \
    --work-root "$witness_dir/effect-graph-read-run" \
    --check

  # The same witness for `link` with adapter keyTemplates (echo#1260): the
  # compiler writes effectBound and effectKeys, the lowerer writes the
  # envelope's effect_profile and key_declaration, and the Tick tests run
  # these bytes unchanged.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name link-keys \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-link-keys" \
    --work-root "$witness_dir/effect-link-keys-run" \
    --check

  # The same witness for a program that stages an edge write and then fails
  # its read (echo#1283); the Tick test settles it beside a committing link.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name staged-then-failed \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-staged-then-failed" \
    --work-root "$witness_dir/effect-staged-then-failed-run" \
    --check

  # The same witness for `link` with a failing `require` whose reason carries
  # a payload, and with a payload-free reason, under each cost schedule
  # (echo#1321); the Tick test compares their charges.
  for name in require-payload require-payload-shared require-reason require-reason-shared; do
    cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
      --name "$name" \
      --compiler "$AMBLICIT_ROOT/bin/amblicit" \
      --provider "$ROOT/schemas/edict-provider/package/v1" \
      --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-$name" \
      --work-root "$witness_dir/effect-$name-run" \
      --check
  done

  # The same witness for a program that reads a guided closure through
  # echo.dpo@2.closure-read with a declared selector (echo#1016).
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name closure \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-closure-read" \
    --work-root "$witness_dir/effect-closure-read-run" \
    --check

  # Public source witness for a helper with a declared typed failure that
  # the intent maps to a terminal obstruction (core.failure/v1, #996).
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name typed \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-typed-failure" \
    --work-root "$witness_dir/effect-typed-failure-run" \
    --check

  # Public source witness for a fallible record whose authored field order
  # decides the escaping failure (orderedRecord, #997): { z: fail First, a: fail Second }.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name ordered-z \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-ordered-record-z" \
    --work-root "$witness_dir/effect-ordered-record-z-run" \
    --check

  # Public source witness for a fallible record whose authored field order
  # decides the escaping failure (orderedRecord, #997): { a: fail Second, z: fail First }.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name ordered-a \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-effect-ordered-record-a" \
    --work-root "$witness_dir/effect-ordered-record-a-run" \
    --check

  # Public source witness for the three echo.dpo@2 ContentAddressV1 identity
  # constructors, bound to the catalog v2 contracts (echo#972).
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name identity \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-content-address" \
    --work-root "$witness_dir/effect-identity-run" \
    --check

  # Public source witness for a Buffer bump whose ReplaceAtom names the
  # attachment value digest of the atom it read (echo#1011), and its control
  # that digests bytes it never read.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name bump \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-attachment-digest" \
    --work-root "$witness_dir/effect-bump-run" \
    --check

  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name unread \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-attachment-digest/controls/unread-bytes" \
    --work-root "$witness_dir/effect-unread-run" \
    --check

  # The same identity constructors called from a source helper and from a
  # fold step (echo#1005), with the same echo.dpo@1 and substituted-profile
  # controls.
  cargo +1.100.1 run --locked -p xtask --example effect_step_publication -- \
    --name helper \
    --compiler "$AMBLICIT_ROOT/bin/amblicit" \
    --provider "$ROOT/schemas/edict-provider/package/v1" \
    --fixtures "$ROOT/crates/warp-core/tests/fixtures/edict-helper-identity" \
    --work-root "$witness_dir/effect-helper-identity-run" \
    --check

  # Compiler bound = Echo bound for Jim's ReplaceRange (echo#1334): the
  # pinned compiler admits exactly Echo's 62,448,675 steps / 140,027,481
  # bytes and refuses one less, and Echo's lowerer names the same byte bound.
  bash "$ROOT/scripts/tests/replace_range_bound_crosscheck_test.sh"
  "$ROOT/scripts/replace-range-bound-crosscheck.sh" \
    "$AMBLICIT_ROOT/bin/amblicit" \
    "$ROOT/schemas/edict-provider/package/v1" \
    "$witness_dir/replace-range-bound"
fi
