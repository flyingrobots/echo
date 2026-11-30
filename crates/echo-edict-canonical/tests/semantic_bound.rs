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
use echo_edict_canonical::semantic_bound::{
    bounded_read_semantic_bound, BoundDomainRule, ChargedEvent, ReadBytesType, SemanticBound,
    SemanticBoundRefusal, SemanticBoundUnavailable, AMBYTE_TARIFF_2,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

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

/// Resolve a type coordinate through the retained Core type table, as a
/// caller does before it asks for `U`.
fn core_types(core: &Value) -> impl Fn(&str) -> Option<ReadBytesType> + '_ {
    move |coordinate| {
        let ty = entry(entry(core, "types"), coordinate);
        if *entry(ty, "kind") != text("Bytes") {
            return None;
        }
        let Value::Integer(max) = entry(ty, "max") else {
            return None;
        };
        Some(ReadBytesType {
            min: 0,
            max: u64::try_from(*max).ok()?,
        })
    }
}

/// A resolver that gives the read binding `Bytes { min: 0, max: m }`.
fn bytes_max(m: u64) -> impl Fn(&str) -> Option<ReadBytesType> {
    move |coordinate| (coordinate == READ_TYPE).then_some(ReadBytesType { min: 0, max: m })
}

fn bound_at(m: u64) -> Result<SemanticBound, SemanticBoundRefusal> {
    let Retained {
        intent,
        configuration,
        ..
    } = retained();
    bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, bytes_max(m))
}

fn units(units: u64) -> Result<SemanticBound, SemanticBoundRefusal> {
    Ok(SemanticBound {
        tariff: AMBYTE_TARIFF_2,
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
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, core_types(&core)),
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
        // Half the draws stay inside Echo's decoder limit (67,108,864), half
        // cover the whole of `u64`, including the overflow tail.
        let m = if round % 2 == 0 {
            raw % 67_108_865
        } else {
            raw
        };
        assert_eq!(
            bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, bytes_max(m)),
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
        bytes_max(RETAINED_M),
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
                    bytes_max(RETAINED_M)
                ),
                base,
                "{ceiling} = {value}"
            );
        }
    }
    for ceiling in ["maxReads", "maxReadBytes"] {
        for value in [0, 1, 7, i128::from(u64::MAX)] {
            let mut changed = configuration.clone();
            *entry_mut(&mut changed, ceiling) = Value::Integer(value);
            assert_eq!(
                bounded_read_semantic_bound(
                    AMBYTE_TARIFF_2,
                    &intent,
                    &changed,
                    bytes_max(RETAINED_M)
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
        Value::Array(vec![Value::Null]),
    );
    assert_eq!(
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, bytes_max(1)),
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
            bounded_read_semantic_bound(tariff, &intent, &configuration, bytes_max(1)),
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
    let first =
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, core_types(&core));
    // A refusal in between must leave nothing behind.
    let mut outside = intent.clone();
    remove(&mut outside, "basis");
    let refused =
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &outside, &configuration, core_types(&core));
    assert!(refused.is_err());
    let second =
        bounded_read_semantic_bound(AMBYTE_TARIFF_2, &intent, &configuration, core_types(&core));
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

fn constant() -> Value {
    map(&[("kind", text("const")), ("value", text("alpha"))])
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

/// One intent (and configuration, and read type) that violates one condition.
struct Case {
    name: &'static str,
    intent: Value,
    configuration: Value,
    read_type: Option<ReadBytesType>,
}

type Mutation = fn(&mut Value, &mut Value, &mut Option<ReadBytesType>);

/// Every condition of C008's domain, with the mutations that violate it alone.
/// The match has no wildcard, so a new condition does not compile without its
/// rows.
fn violations(rule: BoundDomainRule) -> Vec<(&'static str, Mutation)> {
    match rule {
        BoundDomainRule::D1ExactIntentFields => vec![
            ("pureBindings present", |intent, _, _| {
                insert(intent, "pureBindings", Value::Array(Vec::new()));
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
                "one otherwise valid input-constraint predicate",
                |intent, _, _| {
                    let constraint = map(&[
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
                    ]);
                    insert(intent, "inputConstraints", Value::Array(vec![constraint]));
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
            ("a binding type that is not Bytes", |_, _, read_type| {
                *read_type = None;
            }),
            ("a Bytes type with a minimum", |_, _, read_type| {
                *read_type = Some(ReadBytesType {
                    min: 1,
                    max: RETAINED_M,
                });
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
            ("failures that differ from the arms", |intent, _, _| {
                let Value::Array(failures) = entry_mut(read_step(intent), "obstructionFailures")
                else {
                    panic!("obstructionFailures");
                };
                failures.pop();
            }),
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
                    ("value", project(input_local(), "expected")),
                    ("arms", Value::Array(Vec::new())),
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

const RULES: [BoundDomainRule; 8] = [
    BoundDomainRule::D1ExactIntentFields,
    BoundDomainRule::D2NoInputConstraints,
    BoundDomainRule::D3OneNodeAtomRead,
    BoundDomainRule::D4OneEqualityRequirement,
    BoundDomainRule::D5OperandForms,
    BoundDomainRule::D6Order,
    BoundDomainRule::D7ResultAndBasis,
    BoundDomainRule::D8NoGraphReads,
];

#[test]
fn each_domain_condition_refuses_unsupported_construct() {
    let mut cases = 0usize;
    for rule in RULES {
        let rows = violations(rule);
        assert!(!rows.is_empty(), "{rule:?} has no row");
        for (name, mutate) in rows {
            let Retained {
                mut intent,
                mut configuration,
                ..
            } = retained();
            let mut read_type = Some(ReadBytesType {
                min: 0,
                max: RETAINED_M,
            });
            mutate(&mut intent, &mut configuration, &mut read_type);
            let case = Case {
                name,
                intent,
                configuration,
                read_type,
            };
            let resolved = case.read_type;
            assert_eq!(
                bounded_read_semantic_bound(
                    AMBYTE_TARIFF_2,
                    &case.intent,
                    &case.configuration,
                    move |coordinate| if coordinate == READ_TYPE {
                        resolved
                    } else {
                        None
                    },
                ),
                unsupported(rule),
                "{rule:?}: {}",
                case.name
            );
            cases += 1;
        }
    }
    assert_eq!(cases, 36, "rows in the table above");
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
            bytes_max(RETAINED_M)
        ),
        units(READ_A + READ_B * RETAINED_M + CMP + REQUIRE)
    );
}
