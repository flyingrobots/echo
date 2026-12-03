// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic, clippy::unnecessary_wraps)]
//! Witnesses of Echo's one calculation of the bound `U` (ruling C008 in
//! `docs/architecture/one-admission-path.md`, "The bound `U`: computation and
//! carriage").
//!
//! Every expected number is assembled here from C008's recurrence and the
//! prices of `ambyte-tariff/2`, cited beside it: the Ambyte specification's
//! Table 6b (`docs/SPEC_ambyte-core-semantics-v0.md`) and the tariff decision's
//! Table 2 (`docs/design/ambyte-tariff-2-decision.md`), both in
//! `flyingrobots/amblicit` at `f04228dfa8c2e2bd352e45bfb62376c62ae94d48`.
//! No expected value was produced by the code under test.

use echo_edict_canonical::decode_canonical_cbor_v1 as decode;
use echo_edict_canonical::CanonicalValueV1 as Value;
use echo_edict_semantic_bound::{
    bounded_read_domain, bounded_read_semantic_bound, BoundAgreement, BoundDomainRule,
    ChargedEvent, SemanticBound, SemanticBoundRefusal, SemanticBoundUnavailable, AMBYTE_TARIFF_2,
};

/// The retained Ambyte `node-atom-read` package (C008, Table 54; Echo's
/// retained fixture, `MANIFEST.json`).
const PACKAGE: &str = include_str!(
    "../../warp-core/tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex"
);

/// The read binding's type in the retained program (`MANIFEST.json`,
/// `declared_ceilings.read_max_bytes.source`).
const READ_TYPE: &str = "jedit.text@1.FactBytes";

/// The retained `M`: the `max` of `jedit.text@1.FactBytes` (C008, "Worked sum
/// for the retained program"; `MANIFEST.json`, `read_max_bytes`).
const RETAINED_M: u64 = 1_048_576;

/// `ambyte-tariff/2` prices, written out from the specification so that each
/// expected value names its terms. They are test oracles, not the code's
/// constants.
/// Typed atom read lookup fee `a` (spec Table 6b; tariff decision Table 2).
const READ_A: u64 = 5;
/// Typed atom read price per byte of `M`, `b` (spec Table 6b; tariff decision Table 2).
const READ_B: u64 = 1;
/// `Cmp` (spec Table 6b; tariff decision Table 2).
const CMP: u64 = 2;
/// `Require`, the guard (spec Table 6b; tariff decision Table 2).
const REQUIRE: u64 = 1;

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn entry<'a>(value: &'a Value, key: &str) -> &'a Value {
    let Value::Map(entries) = value else {
        panic!("{key}: not a map");
    };
    entries
        .iter()
        .find(|(name, _)| *name == text(key))
        .map_or_else(|| panic!("no field {key}"), |(_, value)| value)
}

fn entry_mut<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    let Value::Map(entries) = value else {
        panic!("{key}: not a map");
    };
    entries
        .iter_mut()
        .find(|(name, _)| *name == text(key))
        .map_or_else(|| panic!("no field {key}"), |(_, value)| value)
}

fn insert(value: &mut Value, key: &str, field: Value) {
    let Value::Map(entries) = value else {
        panic!("{key}: not a map");
    };
    entries.retain(|(name, _)| *name != text(key));
    entries.push((text(key), field));
}

fn remove(value: &mut Value, key: &str) {
    let Value::Map(entries) = value else {
        panic!("{key}: not a map");
    };
    entries.retain(|(name, _)| *name != text(key));
}

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(key, value)| (text(key), value.clone()))
            .collect(),
    )
}

fn embedded(value: &Value, key: &str) -> Value {
    let Value::Bytes(bytes) = entry(value, key) else {
        panic!("{key}: not a byte string");
    };
    decode(bytes).expect("embedded artifact is canonical")
}

/// The retained program, as the verifier reads it from the package.
struct Retained {
    intent: Value,
    configuration: Value,
    core: Value,
}

fn retained() -> Retained {
    let bytes = hex::decode(PACKAGE.trim()).expect("retained package hex");
    let package = decode(&bytes).expect("retained package is canonical");
    let program = embedded(&package, "program");
    let target_ir = embedded(&program, "target_ir_artifact");
    let intent = entry(entry(&target_ir, "intents"), "replaceRange").clone();
    Retained {
        intent,
        configuration: embedded(&program, "target_configuration_artifact"),
        core: embedded(&program, "core_artifact"),
    }
}

/// The retained Core artifact with the read binding's type record replaced.
fn core_with_type(record: Value) -> Value {
    let mut core = retained().core;
    *entry_mut(entry_mut(&mut core, "types"), READ_TYPE) = record;
    core
}

/// The retained Core artifact with `jedit.text@1.FactBytes` given maximum
/// `m`; its record keeps the retained shape `{ kind, max }`, minimum omitted.
fn core_max(m: u64) -> Value {
    let mut core = retained().core;
    let record = entry_mut(entry_mut(&mut core, "types"), READ_TYPE);
    *entry_mut(record, "max") = Value::Integer(i128::from(m));
    core
}

fn bound_at(m: u64) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core_max(m))
}

fn units(units: u64) -> Result<SemanticBound, SemanticBoundRefusal> {
    // The published identifier, written out (spec Table 6b; C008 Table 55),
    // so a change to the crate's constant cannot leave this green.
    Ok(SemanticBound {
        tariff: "ambyte-tariff/2",
        units,
    })
}

fn overflow(event: ChargedEvent) -> Result<SemanticBound, SemanticBoundRefusal> {
    Err(SemanticBoundRefusal::Unavailable(
        SemanticBoundUnavailable::Overflow { event },
    ))
}

fn unsupported(rule: BoundDomainRule) -> Result<SemanticBound, SemanticBoundRefusal> {
    Err(SemanticBoundRefusal::Unavailable(
        SemanticBoundUnavailable::UnsupportedConstruct { rule },
    ))
}

#[test]
fn retained_program_bound_is_table_54() {
    let Retained {
        intent,
        configuration,
        core,
    } = retained();
    // C008 Table 54: site 1, the typed atom read, `a + b × M`; site 2, the
    // comparison, `Cmp`; site 3, the guard, `Require`.
    let read = READ_A + READ_B * RETAINED_M;
    let expected = read + CMP + REQUIRE;
    assert_eq!(
        expected, 1_048_584,
        "C008 Table 54 and tariff decision Table 4"
    );
    assert_eq!(
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core),
        units(expected)
    );
}

#[test]
fn table_53_rows_hold_at_the_calculator() {
    let two_64_minus = |k: u64| u64::MAX - (k - 1);
    // C008 Table 53. Each `U` is `(5 + M) + 2 + 1`, added event by event.
    let rows = [
        (0, units(READ_A + CMP + REQUIRE)),
        (1, units(READ_A + READ_B + CMP + REQUIRE)),
        (
            RETAINED_M,
            units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE),
        ),
        // 2^64 − 9: 5 + M = 2^64 − 4, + 2 = 2^64 − 2, + 1 = 2^64 − 1.
        (two_64_minus(9), units(u64::MAX)),
        // 2^64 − 8: 5 + M = 2^64 − 3, + 2 = 2^64 − 1, + 1 overflows at the guard.
        (two_64_minus(8), overflow(ChargedEvent::Guard)),
        // 2^64 − 7 and − 6: 5 + M = 2^64 − 2 or − 1; + 2 overflows at the comparison.
        (two_64_minus(7), overflow(ChargedEvent::Comparison)),
        (two_64_minus(6), overflow(ChargedEvent::Comparison)),
        // 2^64 − 5 to 2^64 − 1: 5 + M already leaves u64 at the read.
        (two_64_minus(5), overflow(ChargedEvent::TypedAtomRead)),
        (two_64_minus(4), overflow(ChargedEvent::TypedAtomRead)),
        (two_64_minus(3), overflow(ChargedEvent::TypedAtomRead)),
        (two_64_minus(2), overflow(ChargedEvent::TypedAtomRead)),
        (u64::MAX, overflow(ChargedEvent::TypedAtomRead)),
    ];
    assert_eq!(two_64_minus(9), 18_446_744_073_709_551_607, "C008 Table 53");
    for (m, expected) in rows {
        assert_eq!(bound_at(m), expected, "M = {m}");
    }
}

/// C008's recurrence written out independently: `5 + 1 × M`, then `+ 2`,
/// then `+ 1`, each checked.
fn hand_recurrence(m: u64) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Some(read) = READ_B
        .checked_mul(m)
        .and_then(|bytes| READ_A.checked_add(bytes))
    else {
        return overflow(ChargedEvent::TypedAtomRead);
    };
    let Some(compared) = read.checked_add(CMP) else {
        return overflow(ChargedEvent::Comparison);
    };
    let Some(guarded) = compared.checked_add(REQUIRE) else {
        return overflow(ChargedEvent::Guard);
    };
    units(guarded)
}

#[test]
fn bound_agrees_with_the_hand_recurrence_across_m() {
    // A fixed-seed linear congruential generator (Knuth's MMIX constants):
    // the same 512 values of `M` on every run.
    let mut state: u64 = 0x5eed_1075;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state
    };
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    for round in 0..512 {
        let raw = next();
        // Half the draws stay inside Echo's decoder limit (67,108,864); the
        // other 256 sample the whole `u64` range. None of those 256 falls in
        // the overflow tail (M >= 2^64 - 8, computed for this seed); the
        // explicit Table 53 vectors cover that tail.
        let m = if round % 2 == 0 {
            raw % 67_108_865
        } else {
            raw
        };
        assert_eq!(
            bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core_max(m)),
            hand_recurrence(m),
            "M = {m}"
        );
    }
}

#[test]
fn u_follows_m_not_ceilings() {
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    let base = bounded_read_semantic_bound(
        AMBYTE_TARIFF_2,
        &intent,
        &configuration,
        &core_max(RETAINED_M),
    );
    assert_eq!(base, units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE));
    // The five execution ceilings of C008 Table 50: three in the intent's
    // `coreEvaluationBudget`, two in the lowering configuration.
    for ceiling in ["maxSteps", "maxAllocatedBytes", "maxOutputBytes"] {
        for value in [0, 1, 7, i128::from(u64::MAX)] {
            let mut changed = intent.clone();
            *entry_mut(entry_mut(&mut changed, "coreEvaluationBudget"), ceiling) =
                Value::Integer(value);
            assert_eq!(
                bounded_read_semantic_bound(
                    AMBYTE_TARIFF_2,
                    &changed,
                    &configuration,
                    &core_max(RETAINED_M)
                ),
                base,
                "{ceiling} = {value}"
            );
        }
    }
    // In the schema's ranges (`maxReads: 1..65536`, `maxReadBytes: 1..67108864`).
    for (ceiling, top) in [("maxReads", 65_536), ("maxReadBytes", 67_108_864)] {
        for value in [1, 7, top] {
            let mut changed = configuration.clone();
            *entry_mut(&mut changed, ceiling) = Value::Integer(value);
            assert_eq!(
                bounded_read_semantic_bound(
                    AMBYTE_TARIFF_2,
                    &intent,
                    &changed,
                    &core_max(RETAINED_M)
                ),
                base,
                "{ceiling} = {value}"
            );
        }
    }
    // With the ceilings fixed, `U` moves by `b` = 1 per byte of `M` (spec L2).
    for m in [0, 1, RETAINED_M - 1, RETAINED_M, RETAINED_M + 1, 67_108_864] {
        let below = bound_at(m).expect("in range");
        let above = bound_at(m + 1).expect("in range");
        assert_eq!(above.units - below.units, READ_B, "M = {m}");
    }
}

#[test]
fn unsupported_tariff_is_refused_before_the_domain() {
    let Retained {
        mut intent,
        configuration,
        ..
    } = retained();
    // Outside the domain (D2) as well, so the order of the two checks shows.
    insert(
        &mut intent,
        "inputConstraints",
        Value::Array(vec![valid_constraint()]),
    );
    assert_eq!(
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core_max(1)),
        unsupported(BoundDomainRule::D2NoInputConstraints),
        "the same intent under the supported tariff is outside the domain"
    );
    for tariff in [
        "ambyte-oracle-tariff/1",
        "ambyte-tariff/3",
        "",
        "Ambyte-Tariff/2",
    ] {
        assert_eq!(
            bounded_read_semantic_bound(tariff, &intent, &configuration, &core_max(1)),
            Err(SemanticBoundRefusal::UnsupportedTariff),
            "tariff {tariff:?}"
        );
    }
}

#[test]
fn the_same_intent_gives_the_same_result() {
    let Retained {
        intent,
        configuration,
        core,
    } = retained();
    let first = bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core);
    // A refusal in between must leave nothing behind.
    let mut outside = intent.clone();
    remove(&mut outside, "basis");
    let refused = bounded_read_semantic_bound(AMBYTE_TARIFF_2, &outside, &configuration, &core);
    assert_eq!(refused, unsupported(BoundDomainRule::D1ExactIntentFields));
    let second = bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, &core);
    assert_eq!(first, second);
    assert_eq!(first, units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE));
}

// --- The domain, D1 to D8 ---------------------------------------------------

fn input_local() -> Value {
    map(&[
        ("kind", text("local")),
        (
            "ref",
            map(&[
                ("id", text("arg.0")),
                ("type", text("jedit.text.replace_range@1.Input")),
                ("alphaName", text("$arg0")),
            ]),
        ),
    ])
}

fn project(base: Value, field: &str) -> Value {
    map(&[
        ("kind", text("field")),
        ("base", base),
        ("field", text(field)),
    ])
}

/// A schema-valid constant: `const-expr` holding a tagged `core-bytes-value`.
fn constant() -> Value {
    map(&[
        ("kind", text("const")),
        (
            "value",
            map(&[
                ("kind", text("bytes")),
                ("value", Value::Bytes(b"alpha".to_vec())),
            ]),
        ),
    ])
}

/// A schema-valid `input-constraint`.
fn valid_constraint() -> Value {
    map(&[
        ("coordinate", text("jedit.text.replace_range@1.where.0")),
        ("source", text("where")),
        (
            "predicate",
            map(&[
                ("kind", text("compare")),
                ("op", text("==")),
                ("left", project(input_local(), "expected")),
                ("right", project(input_local(), "expected")),
            ]),
        ),
    ])
}

/// A schema-valid `echo-bounded-read-graph-reads` declaration.
fn valid_graph_reads() -> Value {
    map(&[
        ("maxEdgeScans", Value::Integer(1)),
        ("maxClosureNodes", Value::Integer(1)),
        ("maxClosureDepth", Value::Integer(1)),
    ])
}

fn local(id: &str) -> Value {
    map(&[
        ("kind", text("local")),
        (
            "ref",
            map(&[
                ("id", text(id)),
                ("type", text(READ_TYPE)),
                ("alphaName", text("$x")),
            ]),
        ),
    ])
}

fn read_step(intent: &mut Value) -> &mut Value {
    let Value::Array(steps) = entry_mut(intent, "steps") else {
        panic!("steps");
    };
    &mut steps[0]
}

fn requirement(intent: &mut Value) -> &mut Value {
    let Value::Array(requirements) = entry_mut(intent, "requirements") else {
        panic!("requirements");
    };
    &mut requirements[0]
}

fn predicate(intent: &mut Value) -> &mut Value {
    entry_mut(requirement(intent), "predicate")
}

/// A mutation of the intent, the configuration and the Core artifact.
type Mutation = fn(&mut Value, &mut Value, &mut Value);

/// Every condition of C008's domain, with the mutations that violate it alone.
/// The match has no wildcard, so a new condition does not compile without its
/// rows.
fn violations(rule: BoundDomainRule) -> Vec<(&'static str, Mutation)> {
    match rule {
        BoundDomainRule::D1ExactIntentFields => vec![
            ("pureBindings present", |intent, _, _| {
                // `[1* target-ir-ordered-pure-binding]`: one well-formed binding.
                let binding = map(&[
                    ("id", text("replaceRange.let.0")),
                    (
                        "binding",
                        map(&[
                            ("id", text("local.9")),
                            ("type", text(READ_TYPE)),
                            ("alphaName", text("$local9")),
                        ]),
                    ),
                    ("value", project(input_local(), "expected")),
                ]);
                insert(intent, "pureBindings", Value::Array(vec![binding]));
            }),
            ("externalActionRequests present", |intent, _, _| {
                insert(intent, "externalActionRequests", Value::Array(Vec::new()));
            }),
            ("an unknown intent field", |intent, _, _| {
                insert(intent, "extra", Value::Null);
            }),
            ("operationProfile absent", |intent, _, _| {
                remove(intent, "operationProfile");
            }),
            ("coreEvaluationBudget absent", |intent, _, _| {
                remove(intent, "coreEvaluationBudget");
            }),
        ],
        BoundDomainRule::D2NoInputConstraints => vec![
            (
                // C008's case: one otherwise valid predicate with the Core and
                // target IR artifacts kept consistent (the lowerer requires the
                // two `inputConstraints` equal, `relation.rs`, `validate`).
                "one valid input-constraint predicate in both Core and target IR",
                |intent, _, core| {
                    let constraints = Value::Array(vec![valid_constraint()]);
                    let core_intent = entry_mut(entry_mut(core, "intents"), "replaceRange");
                    insert(core_intent, "inputConstraints", constraints.clone());
                    insert(intent, "inputConstraints", constraints);
                },
            ),
            (
                // Distinct: the calculation reads only the target IR's
                // constraints, so the refusal does not depend on the Core copy.
                "a valid predicate in the target IR only",
                |intent, _, _| {
                    insert(
                        intent,
                        "inputConstraints",
                        Value::Array(vec![valid_constraint()]),
                    );
                },
            ),
            ("inputConstraints not an array", |intent, _, _| {
                insert(intent, "inputConstraints", Value::Null);
            }),
        ],
        BoundDomainRule::D3OneNodeAtomRead => vec![
            ("a second read step", |intent, _, _| {
                let mut second = read_step(intent).clone();
                *entry_mut(&mut second, "id") = text("replaceRange.step.1");
                let Value::Array(steps) = entry_mut(intent, "steps") else {
                    panic!("steps");
                };
                steps.push(second);
            }),
            ("another intrinsic", |intent, _, _| {
                *entry_mut(read_step(intent), "targetIntrinsic") =
                    text("echo.dpo@1.outgoing-edges-read");
            }),
            ("a binding type that is not Bytes", |_, _, core| {
                // A complete `core-string-type` record, so only the kind differs.
                *entry_mut(entry_mut(core, "types"), READ_TYPE) = map(&[
                    ("kind", text("String")),
                    ("max", Value::Integer(8)),
                    ("canonical", text("raw-utf8")),
                ]);
            }),
            ("a Bytes type with a minimum", |_, _, core| {
                insert(
                    entry_mut(entry_mut(core, "types"), READ_TYPE),
                    "min",
                    Value::Integer(1),
                );
            }),
            ("a binding type the Core does not define", |_, _, core| {
                remove(entry_mut(core, "types"), READ_TYPE);
            }),
            ("an unknown read step field", |intent, _, _| {
                insert(read_step(intent), "extra", Value::Null);
            }),
            ("an obstruction arm holding an if", |intent, _, _| {
                let arms = entry_mut(read_step(intent), "obstructionArms");
                let arm = entry_mut(arms, "echo.atom-missing/v1");
                *entry_mut(arm, "value") = map(&[
                    ("kind", text("if")),
                    ("predicate", map(&[("kind", text("true"))])),
                    ("then", constant()),
                    ("else", constant()),
                ]);
            }),
            (
                "an obstruction arm calling with an argument",
                |intent, _, _| {
                    let arms = entry_mut(read_step(intent), "obstructionArms");
                    let arm = entry_mut(arms, "echo.atom-missing/v1");
                    *entry_mut(entry_mut(arm, "value"), "args") = Value::Array(vec![constant()]);
                },
            ),
        ],
        BoundDomainRule::D4OneEqualityRequirement => vec![
            ("a requirement whose op is !=", |intent, _, _| {
                *entry_mut(predicate(intent), "op") = text("!=");
            }),
            ("a predicate that is not a comparison", |intent, _, _| {
                *predicate(intent) = map(&[("kind", text("true"))]);
            }),
            ("a second requirement", |intent, _, _| {
                let mut second = requirement(intent).clone();
                *entry_mut(&mut second, "id") = text("replaceRange.require.1");
                let Value::Array(requirements) = entry_mut(intent, "requirements") else {
                    panic!("requirements");
                };
                requirements.push(second);
            }),
            ("a failure that continues", |intent, _, _| {
                let on_failure = entry_mut(requirement(intent), "onFailure");
                *entry_mut(on_failure, "kind") = text("continueObstructed");
            }),
            ("a terminal failure with a payload", |intent, _, _| {
                let on_failure = entry_mut(requirement(intent), "onFailure");
                let reason = entry_mut(on_failure, "reason");
                *entry_mut(reason, "payload") = map(&[("x", constant())]);
            }),
        ],
        BoundDomainRule::D5OperandForms => vec![
            ("a constant operand in the comparison", |intent, _, _| {
                *entry_mut(predicate(intent), "right") = constant();
            }),
            ("an if operand", |intent, _, _| {
                *entry_mut(predicate(intent), "right") = map(&[
                    ("kind", text("if")),
                    ("predicate", map(&[("kind", text("true"))])),
                    ("then", project(input_local(), "expected")),
                    ("else", project(input_local(), "expected")),
                ]);
            }),
            ("a match operand", |intent, _, _| {
                *entry_mut(predicate(intent), "right") = map(&[
                    ("kind", text("match")),
                    ("scrutinee", project(input_local(), "expected")),
                    (
                        "arms",
                        Value::Array(vec![map(&[
                            ("case", text("some")),
                            ("body", project(input_local(), "expected")),
                        ])]),
                    ),
                ]);
            }),
            ("a fold operand", |intent, _, _| {
                *entry_mut(predicate(intent), "right") = map(&[
                    ("kind", text("fold")),
                    ("initial", project(input_local(), "expected")),
                    ("step", text("helper")),
                    ("bound", Value::Integer(1)),
                    ("stateType", text(READ_TYPE)),
                ]);
            }),
            ("two input projections", |intent, _, _| {
                *entry_mut(predicate(intent), "left") = project(input_local(), "expected");
            }),
            ("a two-field projection operand", |intent, _, _| {
                *entry_mut(predicate(intent), "right") =
                    project(project(input_local(), "address"), "nodeId");
            }),
            ("the bare input as an operand", |intent, _, _| {
                *entry_mut(predicate(intent), "right") = input_local();
            }),
            ("a local naming another step", |intent, _, _| {
                *entry_mut(predicate(intent), "left") = local("replaceRange.require.0");
            }),
            ("a read input that is not one projection", |intent, _, _| {
                *entry_mut(read_step(intent), "input") =
                    project(project(input_local(), "address"), "nodeId");
            }),
        ],
        BoundDomainRule::D6Order => vec![
            ("an order that omits the requirement", |intent, _, _| {
                insert(
                    intent,
                    "executionOrder",
                    Value::Array(vec![text("replaceRange.step.0")]),
                );
            }),
            ("the requirement before the read", |intent, _, _| {
                insert(
                    intent,
                    "executionOrder",
                    Value::Array(vec![
                        text("replaceRange.require.0"),
                        text("replaceRange.step.0"),
                    ]),
                );
            }),
            ("a third order entry", |intent, _, _| {
                insert(
                    intent,
                    "executionOrder",
                    Value::Array(vec![
                        text("replaceRange.step.0"),
                        text("replaceRange.require.0"),
                        text("replaceRange.require.0"),
                    ]),
                );
            }),
        ],
        BoundDomainRule::D7ResultAndBasis => vec![
            ("a result that is an input projection", |intent, _, _| {
                insert(intent, "result", project(input_local(), "expected"));
            }),
            ("a basis that is the bare input", |intent, _, _| {
                insert(intent, "basis", input_local());
            }),
            ("a constant basis", |intent, _, _| {
                insert(intent, "basis", constant());
            }),
        ],
        BoundDomainRule::D8NoGraphReads => {
            vec![("a configuration with graphReads", |_, configuration, _| {
                insert(
                    configuration,
                    "graphReads",
                    map(&[
                        ("maxEdgeScans", Value::Integer(1)),
                        ("maxClosureNodes", Value::Integer(1)),
                        ("maxClosureDepth", Value::Integer(1)),
                    ]),
                );
            })]
        }
    }
}

/// The conditions in order. The match has no wildcard, so a new condition
/// must be placed here, and the table test then demands its rows.
const fn next_rule(rule: BoundDomainRule) -> Option<BoundDomainRule> {
    match rule {
        BoundDomainRule::D1ExactIntentFields => Some(BoundDomainRule::D2NoInputConstraints),
        BoundDomainRule::D2NoInputConstraints => Some(BoundDomainRule::D3OneNodeAtomRead),
        BoundDomainRule::D3OneNodeAtomRead => Some(BoundDomainRule::D4OneEqualityRequirement),
        BoundDomainRule::D4OneEqualityRequirement => Some(BoundDomainRule::D5OperandForms),
        BoundDomainRule::D5OperandForms => Some(BoundDomainRule::D6Order),
        BoundDomainRule::D6Order => Some(BoundDomainRule::D7ResultAndBasis),
        BoundDomainRule::D7ResultAndBasis => Some(BoundDomainRule::D8NoGraphReads),
        BoundDomainRule::D8NoGraphReads => None,
    }
}

#[test]
fn each_domain_condition_refuses_unsupported_construct() {
    let mut cases = 0usize;
    let mut rules = 0usize;
    let mut next = Some(BoundDomainRule::D1ExactIntentFields);
    while let Some(rule) = next {
        next = next_rule(rule);
        rules += 1;
        let rows = violations(rule);
        assert!(!rows.is_empty(), "{rule:?} has no row");
        for (name, mutate) in rows {
            let Retained {
                mut intent,
                mut configuration,
                mut core,
            } = retained();
            mutate(&mut intent, &mut configuration, &mut core);
            assert_eq!(
                bounded_read_semantic_bound("ambyte-tariff/2", &intent, &configuration, &core),
                unsupported(rule),
                "{rule:?}: {name}"
            );
            cases += 1;
        }
    }
    assert_eq!(rules, 8, "C008 D1 to D8");
    assert_eq!(cases, 37, "rows in the table above");
}

#[test]
fn the_unmutated_retained_intent_is_in_the_domain() {
    // The calibration of the table above: without a mutation, every row's
    // starting point computes the retained bound.
    assert_eq!(
        bound_at(RETAINED_M),
        units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE)
    );
}

#[test]
fn a_supplied_semantic_bound_is_not_an_input() {
    // C008 D1 admits `semanticBound`; Table 51: the calculation never takes
    // the supplied bound as input.
    let Retained {
        mut intent,
        configuration,
        ..
    } = retained();
    insert(
        &mut intent,
        "semanticBound",
        map(&[
            ("tariff", text(AMBYTE_TARIFF_2)),
            ("units", Value::Integer(7)),
        ]),
    );
    assert_eq!(
        bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &intent,
            &configuration,
            &core_max(RETAINED_M)
        ),
        units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE)
    );
}

// --- Review of #1099: input contract -------------------------------------

#[test]
fn a_duplicated_steps_key_is_refused() {
    let Retained {
        mut intent,
        configuration,
        ..
    } = retained();
    let mut steps = entry(&intent, "steps").clone();
    let Value::Array(items) = &mut steps else {
        panic!("steps");
    };
    let mut second = items[0].clone();
    *entry_mut(&mut second, "id") = text("replaceRange.step.1");
    items.push(second);
    let Value::Map(entries) = &mut intent else {
        panic!("intent");
    };
    entries.push((text("steps"), steps));
    assert!(matches!(
        bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &intent,
            &configuration,
            &core_max(RETAINED_M)
        ),
        Err(SemanticBoundRefusal::Unavailable(
            SemanticBoundUnavailable::UnsupportedConstruct { .. }
        ))
    ));
}

/// Ruling C013, V1: the bound calculation does not validate the
/// `obstructionFailures` list, so a reordered or empty list has the same
/// result in every implementation. The compiler's calculation is to drop its
/// sorted-and-equal list check under the same ruling; that change is in
/// flyingrobots/amblicit#387. Agreement on this input is claimed only after
/// both calculations have changed and a differential test compares their
/// tagged results. List validation belongs to the decoders.
#[test]
fn obstruction_failure_order_and_empty_arms_are_left_to_the_decoder() {
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    let expected = units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE);
    let mut reordered = intent.clone();
    let Value::Array(failures) = entry_mut(read_step(&mut reordered), "obstructionFailures") else {
        panic!("obstructionFailures");
    };
    failures.reverse();
    assert_eq!(
        bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &reordered,
            &configuration,
            &core_max(RETAINED_M)
        ),
        expected,
        "a reordered failure list"
    );
    let mut empty = intent;
    insert(
        read_step(&mut empty),
        "obstructionFailures",
        Value::Array(Vec::new()),
    );
    insert(
        read_step(&mut empty),
        "obstructionArms",
        Value::Map(Vec::new()),
    );
    assert_eq!(
        bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &empty,
            &configuration,
            &core_max(RETAINED_M)
        ),
        expected,
        "an empty mapping"
    );
}

#[test]
fn an_obstruction_arm_with_a_type_argument_is_unsupported() {
    let Retained {
        mut intent,
        configuration,
        ..
    } = retained();
    let arms = entry_mut(read_step(&mut intent), "obstructionArms");
    let arm = entry_mut(arms, "echo.atom-missing/v1");
    *entry_mut(entry_mut(arm, "value"), "typeArgs") = Value::Array(vec![text(READ_TYPE)]);
    assert!(matches!(
        bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &intent,
            &configuration,
            &core_max(RETAINED_M)
        ),
        Err(SemanticBoundRefusal::Unavailable(
            SemanticBoundUnavailable::UnsupportedConstruct { .. }
        ))
    ));
}

#[test]
fn graph_reads_with_another_violation_is_unsupported_construct() {
    let Retained {
        mut intent,
        mut configuration,
        ..
    } = retained();
    insert(&mut configuration, "graphReads", valid_graph_reads());
    insert(
        &mut intent,
        "inputConstraints",
        Value::Array(vec![valid_constraint()]),
    );
    // Echo's calculation refuses this input (through D2, as it happens; C008
    // fixes no order among D1 to D8, ruling C013 V3, so the condition named is
    // diagnostic and only the subreason is asserted). The compiler does not
    // reach its calculation here: its emission path emits no bound for a
    // graph-read configuration (owner decision N2). That is a decision not to
    // emit, not a disagreement between calculations.
    let result = bounded_read_semantic_bound(
        "ambyte-tariff/2",
        &intent,
        &configuration,
        &core_max(RETAINED_M),
    );
    assert_eq!(
        BoundAgreement::of(&result),
        BoundAgreement::UnsupportedConstruct
    );
}

// --- M comes from the Core artifact --------------------------------------

fn bound_with_core(core: &Value) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    bounded_read_semantic_bound("ambyte-tariff/2", &intent, &configuration, core)
}

fn bytes_record(entries: &[(&str, Value)]) -> Value {
    let mut all = vec![("kind", text("Bytes"))];
    all.extend(entries.iter().cloned());
    map(&all)
}

#[test]
fn m_is_the_core_maximum_not_the_read_ceiling() {
    // The retained configuration keeps `maxReadBytes` = 1,048,576 (C008 Table
    // 50: an execution ceiling); `M` follows the Core type alone.
    assert_eq!(
        bound_with_core(&core_max(1000)),
        units(READ_A + READ_B * 1000 + CMP + REQUIRE)
    );
}

#[test]
fn a_missing_or_wrong_kind_or_malformed_type_is_unsupported() {
    let mut missing = retained().core;
    remove(entry_mut(&mut missing, "types"), READ_TYPE);
    let cases = [
        ("missing coordinate", missing),
        (
            "String",
            core_with_type(map(&[
                ("kind", text("String")),
                ("max", Value::Integer(8)),
                ("canonical", text("raw-utf8")),
            ])),
        ),
        (
            "Nominal",
            core_with_type(map(&[
                ("kind", text("Nominal")),
                ("contract", text(READ_TYPE)),
                ("representation", text("Bytes<max=8>")),
            ])),
        ),
        ("no max", core_with_type(bytes_record(&[]))),
        (
            "negative max",
            core_with_type(bytes_record(&[("max", Value::Integer(-1))])),
        ),
    ];
    for (name, core) in cases {
        assert_eq!(
            bound_with_core(&core),
            unsupported(BoundDomainRule::D3OneNodeAtomRead),
            "{name}"
        );
    }
}

#[test]
fn the_agreement_key_drops_only_diagnostic_detail() {
    let ok = units(8);
    assert_eq!(
        BoundAgreement::of(&ok),
        BoundAgreement::Bound(SemanticBound {
            tariff: "ambyte-tariff/2",
            units: 8
        })
    );
    assert_eq!(
        BoundAgreement::of(&Err(SemanticBoundRefusal::UnsupportedTariff)),
        BoundAgreement::UnsupportedTariff
    );
    assert_eq!(
        BoundAgreement::of(&unsupported(BoundDomainRule::D2NoInputConstraints)),
        BoundAgreement::of(&unsupported(BoundDomainRule::D8NoGraphReads)),
    );
    assert_eq!(
        BoundAgreement::of(&overflow(ChargedEvent::Guard)),
        BoundAgreement::Overflow
    );
    assert_ne!(BoundAgreement::of(&units(8)), BoundAgreement::of(&units(9)));
}

// --- Second review: type resolution as Echo's decoders resolve it ----------

fn bound_with_binding_type(
    core: &Value,
    coordinate: &str,
) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Retained {
        mut intent,
        configuration,
        ..
    } = retained();
    let binding = entry_mut(read_step(&mut intent), "binding");
    *entry_mut(binding, "type") = text(coordinate);
    bounded_read_semantic_bound("ambyte-tariff/2", &intent, &configuration, core)
}

/// Two map-valued keys with the same associations in a different order:
/// equal canonical key bytes, so the codec refuses such a map
/// (`encode_canonical_cbor_v1`, `DuplicateMapKey`).
fn canonically_duplicated_map() -> Value {
    let one = map(&[("a", Value::Integer(1)), ("b", Value::Integer(2))]);
    let other = map(&[("b", Value::Integer(2)), ("a", Value::Integer(1))]);
    Value::Map(vec![(one, Value::Null), (other, Value::Null)])
}

fn class(intent: &Value, configuration: &Value, core: &Value) -> BoundAgreement {
    BoundAgreement::of(&bounded_read_semantic_bound(
        "ambyte-tariff/2",
        intent,
        configuration,
        core,
    ))
}

#[test]
fn map_keys_equal_in_canonical_bytes_are_duplicates_where_read() {
    // The Core's `types` map is read: the read's type is looked up in it.
    let Retained {
        intent,
        configuration,
        mut core,
    } = retained();
    let Value::Map(types) = entry_mut(&mut core, "types") else {
        panic!("types");
    };
    let Value::Map(duplicated) = canonically_duplicated_map() else {
        panic!("map");
    };
    types.extend(duplicated);
    assert_eq!(
        class(&intent, &configuration, &core),
        BoundAgreement::UnsupportedConstruct
    );
}

#[test]
fn a_repeated_semantic_bound_key_is_refused() {
    // The intent map itself is read, so a repeated key in it is refused even
    // when the key names the field whose value is never read.
    let Retained {
        mut intent,
        configuration,
        core,
    } = retained();
    let carried = map(&[
        ("tariff", text("ambyte-tariff/2")),
        ("units", Value::Integer(1_048_584)),
    ]);
    let Value::Map(entries) = &mut intent else {
        panic!("intent");
    };
    entries.push((text("semanticBound"), carried.clone()));
    entries.push((text("semanticBound"), carried));
    assert_eq!(
        class(&intent, &configuration, &core),
        BoundAgreement::UnsupportedConstruct
    );
}

#[test]
fn the_carried_bound_is_opaque() {
    // C008 (the clarifying paragraph after D1 to D8): the calculation never
    // reads a carried `semanticBound`. Absent, right, wrong and malformed
    // carried values give one result.
    let Retained {
        intent,
        configuration,
        core,
    } = retained();
    let absent = class(&intent, &configuration, &core);
    assert_eq!(
        absent,
        BoundAgreement::Bound(SemanticBound {
            tariff: "ambyte-tariff/2",
            units: READ_A + READ_B * RETAINED_M + CMP + REQUIRE
        })
    );
    let carried = [
        map(&[
            ("tariff", text("ambyte-tariff/2")),
            ("units", Value::Integer(1_048_584)),
        ]),
        map(&[
            ("tariff", text("ambyte-tariff/2")),
            ("units", Value::Integer(7)),
        ]),
        canonically_duplicated_map(),
        Value::Null,
    ];
    for value in carried {
        let mut with = intent.clone();
        insert(&mut with, "semanticBound", value.clone());
        assert_eq!(class(&with, &configuration, &core), absent, "{value:?}");
    }
}

#[test]
fn nothing_in_an_unread_subtree_changes_the_result() {
    // The calculation reads: the intent's keys; `steps`, `requirements`,
    // `executionOrder`, `result` and `basis` as far as D3 to D7 look; the
    // emptiness of `inputConstraints`; the configuration's keys (for
    // `graphReads`); the Core's `coordinate`, the keys of `types` and the read
    // type's record (its keys, `kind` and `max`), each import's keys, `ref`
    // keys and `ref.id`, and the `ref.digest` of every qualifying import.
    // Every other subtree is unread, and a
    // value the codec would refuse there changes nothing.
    type Edit = fn(&mut Value, &mut Value, &mut Value, Value);
    let Retained {
        intent,
        configuration,
        core,
    } = retained();
    let expected = class(&intent, &configuration, &core);
    let poison = canonically_duplicated_map;
    let unread: [(&str, Edit); 10] = [
        ("operationProfile", |i, _, _, v| {
            insert(i, "operationProfile", v);
        }),
        ("coreEvaluationBudget", |i, _, _, v| {
            insert(i, "coreEvaluationBudget", v);
        }),
        ("configuration maxReads", |_, c, _, v| {
            insert(c, "maxReads", v);
        }),
        ("configuration apiVersion", |_, c, _, v| {
            insert(c, "apiVersion", v);
        }),
        ("another Core field", |_, _, k, v| {
            insert(k, "extraField", v);
        }),
        ("another Core type", |_, _, k, v| {
            insert(entry_mut(k, "types"), "Other", v);
        }),
        ("obstructionFailures", |i, _, _, v| {
            insert(read_step(i), "obstructionFailures", v);
        }),
        ("an import's alias", |_, _, k, v| {
            let Value::Array(imports) = entry_mut(k, "imports") else {
                panic!("imports");
            };
            insert(&mut imports[0], "alias", v);
        }),
        ("an import's kind", |_, _, k, v| {
            let Value::Array(imports) = entry_mut(k, "imports") else {
                panic!("imports");
            };
            insert(&mut imports[0], "kind", v);
        }),
        ("an arm's binder", |i, _, _, v| {
            let arms = entry_mut(read_step(i), "obstructionArms");
            insert(entry_mut(arms, "echo.atom-missing/v1"), "binder", v);
        }),
    ];
    for (name, edit) in unread {
        let (mut i, mut c, mut k) = (intent.clone(), configuration.clone(), core.clone());
        edit(&mut i, &mut c, &mut k, poison());
        assert_eq!(class(&i, &c, &k), expected, "{name}");
    }
}

// --- Third review: type-reference forms ------------------------------------

// --- Ruling on flyingrobots/echo#1100, V2: the lookup matrix ----------------

/// One row of V2's lookup matrix: the binding's type text, the Core `types`
/// entries added (the retained `jedit.text@1.FactBytes` stays), and the
/// expected result: `Some(units)` priced, `None` refused as
/// `UnsupportedConstruct`. `C` is the retained Core coordinate
/// `jedit.text.replace_range@1`.
struct Row {
    name: &'static str,
    type_text: &'static str,
    entries: Vec<(&'static str, Value)>,
    expected: Option<u64>,
}

fn bytes_max_record(max: i128) -> Value {
    bytes_record(&[("max", Value::Integer(max))])
}

#[test]
fn the_v2_lookup_matrix() {
    let refused = None;
    let mut rows = vec![
        Row {
            name: "unqualified, one key",
            type_text: "Local",
            entries: vec![("Local", bytes_max_record(9))],
            // (5 + 9) + 2 + 1, spec Table 6b.
            expected: Some(READ_A + READ_B * 9 + CMP + REQUIRE),
        },
        Row {
            name: "unqualified, both keys",
            type_text: "Local",
            entries: vec![
                ("Local", bytes_max_record(9)),
                ("jedit.text.replace_range@1.Local", bytes_max_record(9)),
            ],
            expected: refused,
        },
        Row {
            name: "qualified with C, relative key only",
            type_text: "jedit.text.replace_range@1.Local",
            entries: vec![("Local", bytes_max_record(9))],
            expected: refused,
        },
        Row {
            name: "qualified with C, full key only",
            type_text: "jedit.text.replace_range@1.Local",
            entries: vec![("jedit.text.replace_range@1.Local", bytes_max_record(9))],
            expected: refused,
        },
        Row {
            name: "qualified with C, both keys",
            type_text: "jedit.text.replace_range@1.Local",
            entries: vec![
                ("Local", bytes_max_record(7)),
                ("jedit.text.replace_range@1.Local", bytes_max_record(1)),
            ],
            expected: refused,
        },
        Row {
            name: "full key only, unqualified text",
            type_text: "Local",
            entries: vec![("jedit.text.replace_range@1.Local", bytes_max_record(9))],
            expected: refused,
        },
        Row {
            name: "inline Bytes<max=7>",
            type_text: "Bytes<max=7>",
            entries: vec![],
            expected: refused,
        },
        Row {
            name: "inline Bytes<exact=0>",
            type_text: "Bytes<exact=0>",
            entries: vec![],
            expected: refused,
        },
        Row {
            name: "inline Bytes<exact=7>",
            type_text: "Bytes<exact=7>",
            entries: vec![],
            expected: refused,
        },
        Row {
            name: "inline Bytes<min=0,max=7>",
            type_text: "Bytes<min=0,max=7>",
            entries: vec![],
            expected: refused,
        },
        Row {
            name: "inline Bytes<min=1,max=7>",
            type_text: "Bytes<min=1,max=7>",
            entries: vec![],
            expected: refused,
        },
        Row {
            name: "explicit min: 0",
            type_text: "Local",
            entries: vec![(
                "Local",
                bytes_record(&[("min", Value::Integer(0)), ("max", Value::Integer(9))]),
            )],
            expected: refused,
        },
        Row {
            name: "an extra field",
            type_text: "Local",
            entries: vec![(
                "Local",
                bytes_record(&[("max", Value::Integer(9)), ("extra", Value::Null)]),
            )],
            expected: refused,
        },
        Row {
            name: "the retained external key",
            type_text: READ_TYPE,
            entries: vec![],
            // C008 Table 54: (5 + 1,048,576) + 2 + 1.
            expected: Some(READ_A + READ_B * RETAINED_M + CMP + REQUIRE),
        },
        Row {
            name: "a qualified key whose coordinate the Core does not import",
            type_text: "other.lib@1.Bytes8",
            entries: vec![("other.lib@1.Bytes8", bytes_max_record(8))],
            expected: refused,
        },
        Row {
            // V2's both-key rule concerns only the local pair `T` and `C.T`.
            // All four parties look `X` up verbatim here: the decoders strip
            // `C.` only when it prefixes `X`.
            name: "the retained external key, with C.X also defined",
            type_text: READ_TYPE,
            entries: vec![(
                "jedit.text.replace_range@1.jedit.text@1.FactBytes",
                bytes_max_record(1),
            )],
            // C008 Table 54: (5 + 1,048,576) + 2 + 1, from the original key.
            expected: Some(READ_A + READ_B * RETAINED_M + CMP + REQUIRE),
        },
        Row {
            name: "reserved Bool",
            type_text: "Bool",
            entries: vec![("Bool", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "reserved U8",
            type_text: "U8",
            entries: vec![("U8", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "reserved U16",
            type_text: "U16",
            entries: vec![("U16", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "reserved U32",
            type_text: "U32",
            entries: vec![("U32", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "reserved U64",
            type_text: "U64",
            entries: vec![("U64", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "decoders differ: Bytes< without >",
            type_text: "Bytes<max=7",
            entries: vec![("Bytes<max=7", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "decoders differ: Option<...>",
            type_text: "Option<Bytes<max=7>>",
            entries: vec![("Option<Bytes<max=7>>", bytes_max_record(7))],
            expected: refused,
        },
        Row {
            name: "decoders differ: a named Int record",
            type_text: "Local",
            entries: vec![(
                "Local",
                map(&[("kind", text("Int")), ("width", text("Bytes<max=7>"))]),
            )],
            expected: refused,
        },
    ];
    // The reserved bare constructor names, which a `named-ref` excludes
    // (Edict language specification, "Core Type Reference Identity"): the
    // constructors of `structural-ref` and the names the Core reference
    // classifier, which owns that judgment, reserves; plus `anonymous.record`.
    for name in [
        "String",
        "Bytes",
        "Record",
        "Option",
        "List",
        "Map",
        "CapabilityRef",
        "ExternalActionRequest",
        "Nominal",
        "Variant",
        "edict.external-action.request/v1",
        "anonymous.record",
    ] {
        rows.push(Row {
            name,
            type_text: name,
            entries: vec![(name, bytes_max_record(7))],
            expected: refused,
        });
    }
    assert_eq!(rows.len(), 36, "rows in the matrix");
    let mut mismatches = Vec::new();
    for row in rows {
        let core = retained().core;
        check_row(row, core, &mut mismatches);
    }
    // Import rows: the same coordinate imported twice under two aliases has
    // one qualifying coordinate; two distinct coordinates that could both
    // qualify `X` are undecidable.
    let mut aliased = retained().core;
    let Value::Array(imports) = entry_mut(&mut aliased, "imports") else {
        panic!("imports");
    };
    let mut second = imports[0].clone();
    insert(&mut second, "alias", text("text2"));
    imports.push(second);
    check_row(
        Row {
            name: "the retained key, its coordinate imported twice under two aliases",
            type_text: READ_TYPE,
            entries: vec![],
            // C008 Table 54: (5 + 1,048,576) + 2 + 1.
            expected: Some(READ_A + READ_B * RETAINED_M + CMP + REQUIRE),
        },
        aliased,
        &mut mismatches,
    );
    let mut two = retained().core;
    let Value::Array(imports) = entry_mut(&mut two, "imports") else {
        panic!("imports");
    };
    let mut other = imports[0].clone();
    *entry_mut(entry_mut(&mut other, "ref"), "id") = text("jedit");
    imports.push(other);
    check_row(
        Row {
            name: "two distinct imported coordinates that could both qualify X",
            type_text: READ_TYPE,
            entries: vec![],
            expected: None,
        },
        two,
        &mut mismatches,
    );
    let mut redigested = retained().core;
    let Value::Array(imports) = entry_mut(&mut redigested, "imports") else {
        panic!("imports");
    };
    let mut third = imports[0].clone();
    let Value::Array(digest) = entry_mut(entry_mut(&mut third, "ref"), "digest") else {
        panic!("digest");
    };
    digest[1] = Value::Bytes(vec![0; 32]);
    imports.push(third);
    check_row(
        Row {
            name: "one coordinate imported twice with different digests",
            type_text: READ_TYPE,
            entries: vec![],
            expected: None,
        },
        redigested,
        &mut mismatches,
    );
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

fn check_row(row: Row, mut core: Value, mismatches: &mut Vec<String>) {
    for (key, record) in row.entries {
        insert(entry_mut(&mut core, "types"), key, record);
    }
    let result = bound_with_binding_type(&core, row.type_text);
    let expected = row.expected.map_or_else(
        || BoundAgreement::UnsupportedConstruct,
        |units| {
            BoundAgreement::Bound(SemanticBound {
                tariff: "ambyte-tariff/2",
                units,
            })
        },
    );
    let actual = BoundAgreement::of(&result);
    if actual != expected {
        mismatches.push(format!(
            "{}: got {actual:?}, expected {expected:?}",
            row.name
        ));
    }
}

#[test]
fn a_repeated_key_in_an_import_reference_is_refused() {
    // Each import's `ref` is read for its `id` (V2's qualifier), so its keys
    // must be unique.
    let mut core = retained().core;
    let Value::Array(imports) = entry_mut(&mut core, "imports") else {
        panic!("imports");
    };
    let Value::Map(reference) = entry_mut(&mut imports[0], "ref") else {
        panic!("ref");
    };
    reference.push((text("id"), text("jedit.text@1")));
    assert_eq!(
        bound_with_core(&core),
        unsupported(BoundDomainRule::D3OneNodeAtomRead)
    );
}

/// A Core with coordinate `consuming`, one import `imported` (the retained
/// import, re-identified), and `types[key]` = `Bytes { max: 7 }`.
fn prefix_core(consuming: &str, imported: &str, key: &str) -> Value {
    let mut core = retained().core;
    insert(&mut core, "coordinate", text(consuming));
    let Value::Array(imports) = entry_mut(&mut core, "imports") else {
        panic!("imports");
    };
    *entry_mut(entry_mut(&mut imports[0], "ref"), "id") = text(imported);
    insert(entry_mut(&mut core, "types"), key, bytes_max_record(7));
    core
}

#[test]
fn the_consuming_prefix_is_tested_before_imported_qualifiers() {
    // Echo's decoders strip `C.` whenever it prefixes the text, even with an
    // empty rest, and look up only what remains (lowerer `relation/types.rs`,
    // `coordinate.strip_prefix(&prefix).unwrap_or(coordinate)`; `warp-core`
    // `edict_pure/syntax.rs`, `name.strip_prefix(self.coordinate)
    // .and_then(|name| name.strip_prefix('.')).unwrap_or(name)`).
    // The same seven (C, D, X) triples as the compiler's prefix test
    // (`amblicit-syntax` `tests/semantic_bound.rs`,
    // `the_consuming_prefix_is_refused_before_imported_qualifiers`), each
    // with `types[X] = Bytes { max: 7 }`. The expectations come from Echo's
    // two decoders: strip `C.` if it prefixes X, then look up the rest.
    let rows: [(&str, &str, &str, &str, Option<u64>); 7] = [
        // `a@1.b.` does not prefix X: decoders look X up verbatim and accept;
        // C013 case 2. (5 + 7) + 2 + 1, spec Table 6b.
        (
            "C = a@1.b, D = a@1, X = D.T (not under C)",
            "a@1.b",
            "a@1",
            "a@1.T",
            Some(READ_A + READ_B * 7 + CMP + REQUIRE),
        ),
        // Decoders look up "" and refuse.
        (
            "C = a@1.2, D = a@1, X = C. (empty suffix)",
            "a@1.2",
            "a@1",
            "a@1.2.",
            None,
        ),
        // Decoders look up "T", absent, and refuse.
        (
            "C = a@1.2, D = a@1, X = C.T",
            "a@1.2",
            "a@1",
            "a@1.2.T",
            None,
        ),
        // `a@1.` prefixes X: decoders look up "2.T", absent, and refuse.
        (
            "C = a@1, D = a@1.2, X = D.T",
            "a@1",
            "a@1.2",
            "a@1.2.T",
            None,
        ),
        // `a@1.` prefixes X: decoders look up "b.T", absent, and refuse.
        (
            "C = a@1, D = a@1.b, X = D.T",
            "a@1",
            "a@1.b",
            "a@1.b.T",
            None,
        ),
        // Decoders look up "T", absent, and refuse.
        (
            "C = a@1.b, D = a@1, X = C.T",
            "a@1.b",
            "a@1",
            "a@1.b.T",
            None,
        ),
        // `a@1.2.` does not prefix X: decoders look X up verbatim and
        // accept; C013 case 2. (5 + 7) + 2 + 1, spec Table 6b.
        (
            "C = a@1.2, D = a@1, X = D.T (not under C)",
            "a@1.2",
            "a@1",
            "a@1.T",
            Some(READ_A + READ_B * 7 + CMP + REQUIRE),
        ),
    ];
    let mut mismatches = Vec::new();
    for (name, consuming, imported, x, units) in rows {
        let result = bound_with_binding_type(&prefix_core(consuming, imported, x), x);
        let expected = units.map_or(BoundAgreement::UnsupportedConstruct, |units| {
            BoundAgreement::Bound(SemanticBound {
                tariff: "ambyte-tariff/2",
                units,
            })
        });
        let actual = BoundAgreement::of(&result);
        if actual != expected {
            mismatches.push(format!("{name}: got {actual:?}, expected {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn compared_alias_digests_must_be_valid_sha256_digests() {
    // Two aliases of the qualifying coordinate are compared by digest, and a
    // digest is `sha256-digest = [ algorithm: "sha256", bytes: bstr .size 32 ]`
    // (Core schema). An invalid digest cannot establish that two imports are
    // the same resource, even when the two invalid values are equal.
    for (name, digest) in [
        (
            "one byte",
            Value::Array(vec![text("sha256"), Value::Bytes(vec![0])]),
        ),
        (
            "another algorithm",
            Value::Array(vec![text("sha512"), Value::Bytes(vec![0; 32])]),
        ),
        ("text", text("sha256:00")),
    ] {
        let mut core = retained().core;
        let Value::Array(imports) = entry_mut(&mut core, "imports") else {
            panic!("imports");
        };
        insert(entry_mut(&mut imports[0], "ref"), "digest", digest.clone());
        let mut second = imports[0].clone();
        insert(&mut second, "alias", text("text2"));
        imports.push(second);
        assert_eq!(
            BoundAgreement::of(&bound_with_core(&core)),
            BoundAgreement::UnsupportedConstruct,
            "{name}"
        );
    }
}

#[test]
fn every_qualifying_import_digest_is_validated() {
    // The digest of every import whose `ref.id` qualifies the read type is
    // validated, a sole qualifier included.
    let mut sole = retained().core;
    let Value::Array(imports) = entry_mut(&mut sole, "imports") else {
        panic!("imports");
    };
    insert(
        entry_mut(&mut imports[0], "ref"),
        "digest",
        Value::Array(vec![text("sha256"), Value::Bytes(vec![0])]),
    );
    assert_eq!(
        BoundAgreement::of(&bound_with_core(&sole)),
        BoundAgreement::UnsupportedConstruct,
        "a sole qualifier with a short digest"
    );
    // An import that does not qualify the read type stays opaque.
    let mut other = retained().core;
    let Value::Array(imports) = entry_mut(&mut other, "imports") else {
        panic!("imports");
    };
    let mut unrelated = imports[0].clone();
    *entry_mut(entry_mut(&mut unrelated, "ref"), "id") = text("other.lib@1");
    insert(
        entry_mut(&mut unrelated, "ref"),
        "digest",
        Value::Array(vec![text("sha256"), Value::Bytes(vec![0])]),
    );
    imports.push(unrelated);
    assert_eq!(
        bound_with_core(&other),
        units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE),
        "a non-qualifying import with a malformed digest"
    );
}

/// Ruling C015 rules 2 and 7: membership is decided by the one domain
/// predicate, without a tariff and without pricing, and agrees with the
/// calculation's own membership check: inside for the retained program,
/// outside (`UnsupportedConstruct`) for an intent with `pureBindings` (D1) and
/// for a configuration that declares `graphReads` (D8).
#[test]
fn domain_predicate_agrees_with_the_calculation() {
    let Retained {
        intent,
        configuration,
        core,
    } = retained();
    assert_eq!(bounded_read_domain(&intent, &configuration, &core), Ok(()));

    let mut with_bindings = intent.clone();
    insert(&mut with_bindings, "pureBindings", Value::Array(vec![]));
    assert_eq!(
        bounded_read_domain(&with_bindings, &configuration, &core),
        Err(BoundDomainRule::D1ExactIntentFields)
    );
    assert_eq!(
        BoundAgreement::of(&bounded_read_semantic_bound(
            AMBYTE_TARIFF_2,
            &with_bindings,
            &configuration,
            &core
        )),
        BoundAgreement::UnsupportedConstruct
    );

    let mut graph = configuration.clone();
    insert(&mut graph, "graphReads", map(&[]));
    assert_eq!(
        bounded_read_domain(&intent, &graph, &core),
        Err(BoundDomainRule::D8NoGraphReads)
    );
    // No tariff is read: an intent inside the domain is a member whatever
    // tariff a carried bound names.
    assert_eq!(
        bounded_read_semantic_bound("ambyte-tariff/1", &intent, &configuration, &core),
        Err(SemanticBoundRefusal::UnsupportedTariff)
    );
}

// ---------------------------------------------------------------------------
// N typed reads (W9 beyond one read). The oracle is the compiler's formula
// (flyingrobots/amblicit#411, head `dab33964`):
// `U = sum(5 + M_i) + 3 * N` over N distinct straight-line reads, each
// followed by its own `==` comparison and guard. Summed here by hand from
// the tariff's prices; no expected value comes from the code under test.
// ---------------------------------------------------------------------------

/// The retained intent widened to a second read of another declared atom,
/// compared once by a second requirement: order read 0, requirement 0,
/// read 1, requirement 1; the result is the second read.
fn two_read_intent() -> Value {
    let Retained { mut intent, .. } = retained();
    let mut second = read_step(&mut intent).clone();
    *entry_mut(&mut second, "id") = text("replaceRange.step.1");
    let binding = entry_mut(&mut second, "binding");
    *entry_mut(binding, "id") = text("local.1");
    *entry_mut(binding, "alphaName") = text("$local1");
    let binding = binding.clone();
    *entry_mut(entry_mut(&mut second, "input"), "field") = text("second");

    let mut second_requirement = requirement(&mut intent).clone();
    *entry_mut(&mut second_requirement, "id") = text("replaceRange.require.1");
    let read_local = map(&[("kind", text("local")), ("ref", binding)]);
    let second_predicate = entry_mut(&mut second_requirement, "predicate");
    *entry_mut(second_predicate, "left") = read_local.clone();
    *entry_mut(second_predicate, "right") = project(input_local(), "expectedSecond");

    let Value::Array(steps) = entry_mut(&mut intent, "steps") else {
        panic!("steps");
    };
    steps.push(second);
    let Value::Array(requirements) = entry_mut(&mut intent, "requirements") else {
        panic!("requirements");
    };
    requirements.push(second_requirement);
    let first_step = text("replaceRange.step.0");
    let first_requirement = text("replaceRange.require.0");
    insert(
        &mut intent,
        "executionOrder",
        Value::Array(vec![
            first_step,
            first_requirement,
            text("replaceRange.step.1"),
            text("replaceRange.require.1"),
        ]),
    );
    insert(&mut intent, "result", read_local);
    intent
}

fn two_read_bound(intent: &Value) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Retained {
        configuration,
        core,
        ..
    } = retained();
    bounded_read_semantic_bound(AMBYTE_TARIFF_2, intent, &configuration, &core)
}

#[test]
fn two_reads_sum_each_reads_worst_case_and_both_fixed_charges() {
    // 2 * (5 + 1 * 1,048,576) + 2 * (2 + 1) = 2,097,162 + 6.
    let expected = 2 * (READ_A + READ_B * RETAINED_M) + 2 * (CMP + REQUIRE);
    assert_eq!(expected, 2_097_168);
    assert_eq!(two_read_bound(&two_read_intent()), units(2_097_168));
}

#[test]
fn one_read_keeps_the_retained_bound() {
    // (5 + 1,048,576) + 2 + 1; the fixture's size is a sanity check on the
    // file read, not evidence of the package bytes (`warp-core`'s fixture
    // test pins their SHA-256).
    assert_eq!(bound_at(RETAINED_M), units(1_048_584));
    assert_eq!(hex::decode(PACKAGE.trim()).expect("hex").len(), 10_572);
}

#[test]
fn the_domain_admits_two_distinct_reads() {
    let Retained {
        configuration,
        core,
        ..
    } = retained();
    assert_eq!(
        bounded_read_domain(&two_read_intent(), &configuration, &core),
        Ok(())
    );
}

#[test]
fn two_reads_of_one_atom_are_refused() {
    let mut intent = two_read_intent();
    let Value::Array(steps) = entry_mut(&mut intent, "steps") else {
        panic!("steps");
    };
    let first_field = entry(entry(&steps[0], "input"), "field").clone();
    *entry_mut(entry_mut(&mut steps[1], "input"), "field") = first_field;
    assert_eq!(
        two_read_bound(&intent),
        unsupported(BoundDomainRule::D3OneNodeAtomRead)
    );
}

#[test]
fn a_second_read_without_its_own_requirement_is_refused() {
    let mut intent = two_read_intent();
    let Value::Array(requirements) = entry_mut(&mut intent, "requirements") else {
        panic!("requirements");
    };
    requirements.pop();
    insert(
        &mut intent,
        "executionOrder",
        Value::Array(vec![
            text("replaceRange.step.0"),
            text("replaceRange.require.0"),
            text("replaceRange.step.1"),
        ]),
    );
    assert_eq!(
        two_read_bound(&intent),
        unsupported(BoundDomainRule::D4OneEqualityRequirement)
    );
}

#[test]
fn reads_under_control_flow_are_refused() {
    // A branch around the second read has no straight-line shape: the input
    // of the read, or an order entry, is not the plain form the domain names;
    // and `pureBindings` (where a `let` or a call would sit) is outside D1.
    let mut branched_input = two_read_intent();
    let Value::Array(steps) = entry_mut(&mut branched_input, "steps") else {
        panic!("steps");
    };
    *entry_mut(&mut steps[1], "input") = map(&[
        ("kind", text("if")),
        ("condition", constant()),
        ("then", project(input_local(), "second")),
        ("else", project(input_local(), "second")),
    ]);
    assert_eq!(
        two_read_bound(&branched_input),
        unsupported(BoundDomainRule::D5OperandForms)
    );

    let mut nested_order = two_read_intent();
    insert(
        &mut nested_order,
        "executionOrder",
        Value::Array(vec![
            text("replaceRange.step.0"),
            text("replaceRange.require.0"),
            map(&[
                ("kind", text("branch")),
                ("body", Value::Array(vec![text("replaceRange.step.1")])),
            ]),
            text("replaceRange.require.1"),
        ]),
    );
    assert_eq!(
        two_read_bound(&nested_order),
        unsupported(BoundDomainRule::D6Order)
    );

    let mut with_bindings = two_read_intent();
    insert(&mut with_bindings, "pureBindings", Value::Array(Vec::new()));
    assert_eq!(
        two_read_bound(&with_bindings),
        unsupported(BoundDomainRule::D1ExactIntentFields)
    );
}

#[test]
fn reordering_the_two_reads_is_refused() {
    let mut intent = two_read_intent();
    insert(
        &mut intent,
        "executionOrder",
        Value::Array(vec![
            text("replaceRange.step.0"),
            text("replaceRange.step.1"),
            text("replaceRange.require.0"),
            text("replaceRange.require.1"),
        ]),
    );
    assert_eq!(
        two_read_bound(&intent),
        unsupported(BoundDomainRule::D6Order)
    );
}

/// The compiler resolves steps and requirements by instruction id, so the
/// order of the two tables is not part of the domain: the same intent with
/// its requirement records swapped has the same bound.
#[test]
fn the_order_of_the_requirement_table_is_not_part_of_the_domain() {
    let mut intent = two_read_intent();
    let Value::Array(requirements) = entry_mut(&mut intent, "requirements") else {
        panic!("requirements");
    };
    requirements.reverse();
    assert_eq!(two_read_bound(&intent), units(2_097_168));
}
