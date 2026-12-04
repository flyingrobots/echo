// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `ambyte-tariff/3` charges of `match`, `Not`, `All` and `Any` at the pure
//! evaluator's boundary (echo#1263, review of #1268).
//!
//! Oracle: amblicit `docs/design/ambyte-tariff-3-decision.md` Tables 1 and 2
//! (an event costs `5 + t` for the `t` logical bytes it touches; an integer is
//! its type's width), and the Ambyte oracle's cases in
//! `crates/ambyte-oracle/src/tests/tariff3.rs` (amblicit#436, a154e7e8)
//! where they are cited.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{expression, predicate, Meter},
    model::{Comparison, Expr, MatchArm, Predicate, RuntimeType, StaticType},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

const U8: u64 = u8::MAX as u64;

fn meter() -> Meter {
    Meter::new(EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    })
}

fn int(value: i128, width: u64) -> Expr {
    Expr::Constant(Value::Integer(value), Some(width))
}

fn compare(left: Expr, right: Expr) -> Predicate {
    Predicate::Compare {
        op: Comparison::Equal,
        left,
        right,
    }
}

fn text(key: &str) -> Value {
    Value::Text(key.into())
}

fn expression_charge(expr: &Expr, locals: &BTreeMap<&str, Value>) -> u64 {
    let mut meter = meter();
    expression(expr, locals, &BTreeMap::new(), &mut meter, 0).unwrap();
    meter.tariff_charge().unwrap()
}

fn predicate_charge(condition: &Predicate, locals: &BTreeMap<&str, Value>) -> u64 {
    let mut meter = meter();
    predicate(condition, locals, &BTreeMap::new(), &mut meter, 0).unwrap();
    meter.tariff_charge().unwrap()
}

fn option_u8() -> RuntimeType {
    RuntimeType::Variant {
        identity: "O".into(),
        cases: std::sync::Arc::new(BTreeMap::from([
            ("none".into(), None),
            ("some".into(), Some(RuntimeType::Unsigned(U8))),
        ])),
    }
}

fn variant_value(case: &str, payload: Option<Value>) -> Value {
    let mut fields = vec![(text("type"), text("O")), (text("case"), text(case))];
    fields.extend(payload.map(|payload| (text("payload"), payload)));
    Value::Map(fields)
}

fn match_on_v() -> Expr {
    Expr::Match(
        Box::new(Expr::Local("v".into(), StaticType::of(option_u8()))),
        vec![
            MatchArm {
                case: "none".into(),
                binder: None,
                body: int(0, 1),
            },
            MatchArm {
                case: "some".into(),
                binder: Some("p".into()),
                body: int(1, 1),
            },
        ],
    )
}

#[test]
fn a_match_selection_touches_the_active_payload() {
    let locals = BTreeMap::from([("v", variant_value("some", Some(Value::Integer(7))))]);
    // Ruling (gap 2): selection 5 + 1 (the u8 payload, not the tag text);
    // the taken arm's u8 constant 5 + 1.
    assert_eq!(expression_charge(&match_on_v(), &locals), 12);
}

#[test]
fn a_match_on_a_case_without_payload_touches_nothing() {
    let locals = BTreeMap::from([("v", variant_value("none", None))]);
    // Ruling (gap 2): selection 5 + 0; the taken arm's u8 constant 5 + 1.
    assert_eq!(expression_charge(&match_on_v(), &locals), 11);
}

#[test]
fn not_touches_its_operand_and_result() {
    let not = Predicate::Not(Box::new(compare(int(1, 1), int(1, 1))));
    // Inner compare 20 (as above); Not 5 + 1 + 1.
    assert_eq!(predicate_charge(&not, &BTreeMap::new()), 27);
}

#[test]
fn all_charges_only_the_items_it_evaluated() {
    let all = Predicate::All(vec![
        compare(int(1, 1), int(2, 1)),
        compare(int(1, 1), int(1, 1)),
    ]);
    // The first item is false (20) and short-circuits; the second is
    // inactive (0). All touches k = 1 operand Bool and its result: 5 + 1 + 1.
    assert_eq!(predicate_charge(&all, &BTreeMap::new()), 27);
}

#[test]
fn any_charges_every_item_it_evaluated() {
    let any = Predicate::Any(vec![
        compare(int(1, 1), int(2, 1)),
        compare(int(1, 1), int(1, 1)),
    ]);
    // Both items run (20 + 20); Any touches k = 2 Bools and its result:
    // 5 + 2 + 1.
    assert_eq!(predicate_charge(&any, &BTreeMap::new()), 48);
}
