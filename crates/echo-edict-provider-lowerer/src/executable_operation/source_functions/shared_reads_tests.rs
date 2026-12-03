// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer's static cost against the shared `edict.core-cost/v2` corpus.
//!
//! Oracles: each module's Core budget is the compiler minimum (Amblicit
//! `26a201e7`, `edict.core-cost/v2`), so the lowerer must admit it and refuse
//! one step or one byte less. The copying costs are change-detection goldens
//! measured with this judgment as it is on `origin/main` at `ed37a03d`.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]
use super::*;
use echo_edict_canonical::decode_canonical_cbor_v1;

const READS: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/reads.core.cbor.hex");
const FILL: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/fill.core.cbor.hex");
const NESTED: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/nested.core.cbor.hex");
const MATCHES: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/matches.core.cbor.hex");
const INTEGERS: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/integers.core.cbor.hex");
const BYTES: &str =
    include_str!("../../../../warp-core/tests/fixtures/edict-core-cost-v2/bytes.core.cbor.hex");
const ATOM_READS: &str = include_str!(
    "../../../../warp-core/tests/fixtures/edict-core-cost-v2/atom-reads.core.cbor.hex"
);
const ATOM_SLICES: &str = include_str!(
    "../../../../warp-core/tests/fixtures/edict-core-cost-v2/atom-slices.core.cbor.hex"
);
const SHARED: &str = "core.cost.shared-reads/v1";

fn core(hex: &str) -> Value {
    decode_canonical_cbor_v1(&::hex::decode(hex.trim()).unwrap()).unwrap()
}

fn entry<'v>(value: &'v mut Value, key: &str) -> &'v mut Value {
    let Value::Map(fields) = value else {
        panic!("expected a map around {key}")
    };
    &mut fields
        .iter_mut()
        .find(|(name, _)| *name == Value::Text(key.into()))
        .unwrap_or_else(|| panic!("missing {key}"))
        .1
}

fn exports() -> Value {
    Value::Map(vec![
        (Value::Text("effects".into()), Value::Array(vec![])),
        (Value::Text("pureFunctions".into()), Value::Array(vec![])),
    ])
}

/// The corpus module with one taken from one budget axis.
fn below(hex: &str, axis: &str) -> Value {
    let mut core = core(hex);
    let budget = entry(
        entry(entry(&mut core, "intents"), "run"),
        "coreEvaluationBudget",
    );
    let Value::Integer(value) = entry(budget, axis) else {
        panic!("{axis} is an integer")
    };
    *value -= 1;
    core
}

fn copying(mut core: Value) -> Value {
    let Value::Array(capabilities) = entry(&mut core, "requiredCoreCapabilities") else {
        panic!("capabilities are a list")
    };
    capabilities.retain(|capability| *capability != Value::Text(SHARED.into()));
    core
}

fn admitted(core: &Value) -> bool {
    validate(core, &exports(), false, 0).is_ok()
}

/// The judgment admits the compiler minimum and refuses one less on each
/// axis. Output size is schedule-neutral; Echo's bound equals the compiler's.
fn assert_minimum_is_exact(hex: &str) {
    assert!(admitted(&core(hex)), "refused at the compiler minimum");
    assert!(!admitted(&below(hex, "maxSteps")), "admitted one step less");
    assert!(
        !admitted(&below(hex, "maxAllocatedBytes")),
        "admitted one byte less"
    );
    assert!(
        !admitted(&below(hex, "maxOutputBytes")),
        "admitted one output byte less"
    );
}

/// The copying (v1) whole-intent cost of the module without the capability.
fn copying_cost(hex: &str) -> (u64, u64, u64) {
    let core = copying(core(hex));
    let exports = exports();
    let mut proof = judged(
        &core,
        &exports,
        0,
        false,
        &mut crate::refusal_reason::Trail::new(),
    )
    .unwrap();
    let intent = get(get(&core, "intents").unwrap(), "run").unwrap();
    let (cost, output) = proof.intent_cost(intent, false).unwrap();
    (cost.steps, cost.bytes, output)
}

#[test]
fn shared_reads_of_a_full_list_are_judged_at_the_compiler_minimum() {
    assert_minimum_is_exact(READS);
}

#[test]
fn appends_to_capacity_are_judged_at_the_compiler_minimum() {
    assert_minimum_is_exact(FILL);
}

#[test]
fn nested_list_rebuilding_folds_are_judged_at_the_compiler_minimum() {
    assert_minimum_is_exact(NESTED);
}

#[test]
fn variant_state_with_payload_binders_is_judged_at_the_compiler_minimum() {
    assert_minimum_is_exact(MATCHES);
}

#[test]
fn checked_integers_and_min_max_are_judged_at_the_compiler_minimum() {
    assert_minimum_is_exact(INTEGERS);
}

#[test]
fn copying_schedule_judges_the_corpus_exactly_as_before() {
    assert_eq!(copying_cost(READS), (160_635, 7_514_044, 32), "reads");
    assert_eq!(copying_cost(FILL), (131_793, 6_847_227, 1_758), "fill");
    assert_eq!(copying_cost(NESTED), (100_385, 4_567_145, 28), "nested");
    assert_eq!(copying_cost(MATCHES), (50_800, 2_253_602, 28), "matches");
}

#[test]
fn shared_schedule_is_refused_on_the_read_route() {
    // The bounded-read and graph-read charges have no shared-read rules.
    assert!(validate(&core(READS), &exports(), true, 0).is_err());
}

#[test]
fn shared_capability_admits_only_the_pure_inventory() {
    assert!(super::super::capabilities::validate(&core(READS)).is_ok());
    let mut duplicated = core(READS);
    let Value::Array(capabilities) = entry(&mut duplicated, "requiredCoreCapabilities") else {
        panic!("capabilities are a list")
    };
    capabilities.push(Value::Text(SHARED.into()));
    assert!(super::super::capabilities::validate(&duplicated).is_err());
}

/// The corpus module with its output budget set to `output`.
fn with_output(mut core: Value, output: i128) -> Value {
    let budget = entry(
        entry(entry(&mut core, "intents"), "run"),
        "coreEvaluationBudget",
    );
    *entry(budget, "maxOutputBytes") = Value::Integer(output);
    core
}

/// Every byte operation (`len`, `slice`, `count`, `at`, `isUtf8` and
/// concatenation) under amblicit#340: each call keeps its copying charge and
/// is charged the value it builds in full (echo#1016, family 5). The step
/// and allocation minimums are exactly the compiler's.
///
/// The output bound is not: it is the ordinary judgment's, the same under
/// either schedule, and Echo's is 142 bytes where the compiler's is 79. So
/// this program is judged with Echo's output bound, pinned here.
#[test]
fn byte_operations_are_judged_at_the_compiler_minimum() {
    const ECHO_OUTPUT: i128 = 142;
    assert!(
        !admitted(&core(BYTES)),
        "the compiler's output bound now fits"
    );
    let exact = |hex: &str| with_output(core(hex), ECHO_OUTPUT);
    assert!(admitted(&exact(BYTES)), "refused at the compiler minimum");
    assert!(
        !admitted(&with_output(below(BYTES, "maxSteps"), ECHO_OUTPUT)),
        "admitted one step less"
    );
    assert!(
        !admitted(&with_output(below(BYTES, "maxAllocatedBytes"), ECHO_OUTPUT)),
        "admitted one byte less"
    );
    assert!(
        !admitted(&with_output(core(BYTES), ECHO_OUTPUT - 1)),
        "admitted one output byte less than Echo's bound"
    );
}

/// Exports with one imported zero-argument pure helper that no intent calls.
fn exports_with_unused_import() -> Value {
    let text = |value: &str| Value::Text(value.into());
    let map = |fields: Vec<(&str, Value)>| {
        Value::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text(key), value))
                .collect(),
        )
    };
    let body = map(vec![
        ("locals", Value::Array(vec![])),
        ("bindings", Value::Array(vec![])),
        (
            "result",
            map(vec![
                ("kind", text("const")),
                (
                    "value",
                    map(vec![
                        ("kind", text("bytes")),
                        ("value", Value::Bytes(vec![1])),
                    ]),
                ),
            ]),
        ),
    ]);
    let helper = map(vec![
        ("coordinate", text("imported.lib@1.one")),
        ("source", text("edict")),
        ("parameterTypes", Value::Array(vec![])),
        ("typeParameters", Value::Array(vec![])),
        ("returnType", text("Bytes<exact=1>")),
        (
            "body",
            map(vec![("params", Value::Array(vec![])), ("body", body)]),
        ),
    ]);
    Value::Map(vec![
        (text("effects"), Value::Array(vec![])),
        (text("pureFunctions"), Value::Array(vec![helper])),
    ])
}

/// Imported helpers have no shared-read rule, so a module under the schedule
/// is refused when it imports one, called or not, as the runtime refuses it
/// (`edict_pure::shared_reads::admit_helpers`). The copying route admits the
/// same module, so the refusal is the schedule's.
#[test]
fn shared_schedule_refuses_an_unused_imported_helper() {
    let exports = exports_with_unused_import();
    // The copying cost of this module is (160_635, 7_514_044); see above.
    let mut copying = copying(core(READS));
    let budget = entry(
        entry(entry(&mut copying, "intents"), "run"),
        "coreEvaluationBudget",
    );
    *entry(budget, "maxSteps") = Value::Integer(160_635);
    *entry(budget, "maxAllocatedBytes") = Value::Integer(7_514_044);
    assert!(
        validate(&copying, &exports, false, 0).is_ok(),
        "the copying route refused the well-formed import"
    );
    assert!(
        validate(&core(READS), &exports, false, 0).is_err(),
        "the shared-read schedule admitted an imported helper"
    );
}

/// The `fill` corpus module rewritten so its fold state alternates between
/// two list-bound shapes forever: `swap` maps `{a, b}` to `{a: b, b: a}`
/// from `{a: [], b: [0]}`, under `bound` rounds and an ample budget.
fn cyclic_fold(bound: u64, max_steps: u64) -> Value {
    let text = |value: &str| Value::Text(value.into());
    let map = |fields: Vec<(&str, Value)>| {
        Value::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text(key), value))
                .collect(),
        )
    };
    let pair = "cost.adversarial@1.Pair";
    let local = |id: &str, ty: &str| {
        map(vec![
            ("id", text(id)),
            ("type", text(ty)),
            ("alphaName", text(&format!("${}", id.replace('.', "")))),
        ])
    };
    let read = |id: &str, ty: &str| map(vec![("kind", text("local")), ("ref", local(id, ty))]);
    let field = |base: Value, name: &str| {
        map(vec![
            ("kind", text("field")),
            ("base", base),
            ("field", text(name)),
        ])
    };
    let zero = map(vec![
        ("kind", text("const")),
        (
            "value",
            map(vec![
                ("kind", text("int")),
                ("value", Value::Integer(0)),
                ("width", text("U64")),
            ]),
        ),
    ]);
    let list = |values: Vec<Value>| {
        map(vec![
            ("kind", text("list")),
            ("values", Value::Array(values)),
        ])
    };
    let mut core = core(FILL);
    let Value::Map(types) = entry(&mut core, "types") else {
        panic!("types are a map")
    };
    types.push((
        text("Pair"),
        map(vec![
            ("kind", text("Record")),
            (
                "fields",
                map(vec![
                    ("a", text("List<U64,max=1>")),
                    ("b", text("List<U64,max=1>")),
                ]),
            ),
        ]),
    ));
    let Value::Map(functions) = entry(&mut core, "functions") else {
        panic!("functions are a map")
    };
    functions.push((
        text("swap"),
        map(vec![
            ("params", Value::Array(vec![local("arg.0", pair)])),
            ("returnType", text(pair)),
            (
                "body",
                map(vec![
                    ("locals", Value::Array(vec![])),
                    ("bindings", Value::Array(vec![])),
                    (
                        "result",
                        map(vec![
                            ("kind", text("record")),
                            (
                                "fields",
                                map(vec![
                                    ("a", field(read("arg.0", pair), "b")),
                                    ("b", field(read("arg.0", pair), "a")),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]),
    ));
    let intent = entry(entry(&mut core, "intents"), "run");
    let input = "cost.adversarial@1.In";
    *entry(intent, "body") = map(vec![
        (
            "nodes",
            Value::Array(vec![
                map(vec![
                    ("kind", text("let")),
                    (
                        "value",
                        map(vec![
                            ("kind", text("record")),
                            (
                                "fields",
                                map(vec![("a", list(vec![])), ("b", list(vec![zero]))]),
                            ),
                        ]),
                    ),
                    ("binding", local("local.0", pair)),
                ]),
                map(vec![
                    ("kind", text("let")),
                    (
                        "value",
                        map(vec![
                            ("kind", text("fold")),
                            ("step", text("cost.adversarial@1.swap")),
                            ("bound", Value::Integer(bound.into())),
                            ("initial", read("local.0", pair)),
                            ("stateType", text(pair)),
                        ]),
                    ),
                    ("binding", local("local.1", pair)),
                ]),
            ]),
        ),
        (
            "locals",
            Value::Array(vec![
                local("arg.0", input),
                local("local.0", pair),
                local("local.1", pair),
            ]),
        ),
        (
            "result",
            map(vec![
                ("kind", text("record")),
                ("fields", map(vec![("acc", list(vec![]))])),
            ]),
        ),
    ]);
    let budget = entry(intent, "coreEvaluationBudget");
    *entry(budget, "maxSteps") = Value::Integer(max_steps.into());
    *entry(budget, "maxAllocatedBytes") = Value::Integer((1_u64 << 62).into());
    core
}

/// The least step budget the judgment admits for `cyclic_fold(bound, _)`.
fn cyclic_minimum(bound: u64) -> u64 {
    let (mut low, mut high) = (0_u64, 1_u64 << 62);
    assert!(
        admitted(&cyclic_fold(bound, high)),
        "refused at bound {bound}"
    );
    while low < high {
        let middle = low + (high - low) / 2;
        if admitted(&cyclic_fold(bound, middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    high
}

/// A fold whose state cycles is judged without walking its authored
/// bound: a billion rounds are judged within the work limit, and the
/// charge equals walking every round, whole cycles plus a remainder.
#[test]
fn a_cycling_fold_state_is_judged_without_walking_its_bound() {
    let [zero, one, two] = [0, 1, 2].map(cyclic_minimum);
    let (first, second) = (one - zero, two - one);
    let billion = 1_000_000_000_u64;
    assert_eq!(
        cyclic_minimum(billion),
        zero + (billion / 2) * (first + second)
    );
    assert_eq!(
        cyclic_minimum(billion + 1),
        zero + (billion / 2) * (first + second) + first
    );
}

/// `len` and `at` on a 4,352-byte atom (amblicit#423): each reads a stored
/// length or one octet, so each charges its byte operand one cell, not its
/// bytes, and the step and allocation minimums are exactly the compiler's.
/// As for `bytes`, the output bound is Echo's own (54 bytes; the
/// compiler's is 23), pinned here.
#[test]
fn byte_reads_on_an_atom_are_judged_at_the_compiler_minimum() {
    const ECHO_OUTPUT: i128 = 54;
    let exact = |core: Value| with_output(core, ECHO_OUTPUT);
    assert!(
        admitted(&exact(core(ATOM_READS))),
        "refused at the compiler minimum"
    );
    assert!(
        !admitted(&exact(below(ATOM_READS, "maxSteps"))),
        "admitted one step less"
    );
    assert!(
        !admitted(&exact(below(ATOM_READS, "maxAllocatedBytes"))),
        "admitted one byte less"
    );
    assert!(
        !admitted(&with_output(core(ATOM_READS), ECHO_OUTPUT - 1)),
        "admitted one output byte less than Echo's bound"
    );
}

/// `slice(atom, 0, 4) == b"abcd"` on a 4,352-byte atom (amblicit#430):
/// `slice` charges its operand one cell and its result in full, and the
/// equality scans the shorter operand. The step and allocation minimums are
/// exactly the compiler's; the output bound is Echo's own (47 bytes; the
/// compiler's is 23).
#[test]
fn slice_and_equality_on_an_atom_are_judged_at_the_compiler_minimum() {
    const ECHO_OUTPUT: i128 = 47;
    let exact = |core: Value| with_output(core, ECHO_OUTPUT);
    assert!(
        admitted(&exact(core(ATOM_SLICES))),
        "refused at the compiler minimum"
    );
    assert!(
        !admitted(&exact(below(ATOM_SLICES, "maxSteps"))),
        "admitted one step less"
    );
    assert!(
        !admitted(&exact(below(ATOM_SLICES, "maxAllocatedBytes"))),
        "admitted one byte less"
    );
}
