// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `ambyte-tariff/3` charges of single expressions and predicates at the pure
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
    model::{Comparison, Expr, Predicate, RuntimeType, StaticType},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

const U8: u64 = u8::MAX as u64;
const U16: u64 = u16::MAX as u64;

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

#[test]
fn u8_comparison_charges_one_byte_per_integer() {
    // Oracle (tariff3.rs, i8 compare): consts (5+1) + (5+1), compare 5+1+1+1.
    assert_eq!(
        predicate_charge(&compare(int(1, 1), int(2, 1)), &BTreeMap::new()),
        20
    );
}

#[test]
fn u64_comparison_charges_eight_bytes_per_integer() {
    // Oracle (tariff3.rs, u64 compare): consts (5+8) + (5+8), compare 5+8+8+1.
    assert_eq!(
        predicate_charge(&compare(int(1, 8), int(2, 8)), &BTreeMap::new()),
        48
    );
}

#[test]
fn u8_addition_charges_one_byte_per_integer() {
    let add = Expr::UnsignedAdd {
        max: U8,
        left: Box::new(int(1, 1)),
        right: Box::new(int(2, 1)),
    };
    // Oracle (tariff3.rs, u8 add): consts 6 + 6, add 5+1+1+1.
    assert_eq!(expression_charge(&add, &BTreeMap::new()), 20);
}

#[test]
fn u64_addition_charges_eight_bytes_per_integer() {
    let add = Expr::UnsignedAdd {
        max: u64::MAX,
        left: Box::new(int(1, 8)),
        right: Box::new(int(2, 8)),
    };
    // Oracle (tariff3.rs, u64 add): consts 13 + 13, add 5+8+8+8.
    assert_eq!(expression_charge(&add, &BTreeMap::new()), 55);
}

#[test]
fn typed_locals_are_sized_by_their_static_type() {
    let x = Expr::Local("x".into(), StaticType::of(RuntimeType::Unsigned(U16)));
    let y = Expr::Local("y".into(), StaticType::of(RuntimeType::Unsigned(U16)));
    let locals = BTreeMap::from([("x", Value::Integer(3)), ("y", Value::Integer(4))]);
    // Table 2: locals are no event; the compare touches two u16 and a Bool:
    // 5 + 2 + 2 + 1.
    assert_eq!(predicate_charge(&compare(x, y), &locals), 10);
}

#[test]
fn a_field_is_sized_by_its_field_type_through_a_nominal_record() {
    let record = RuntimeType::Nominal(
        "R".into(),
        std::sync::Arc::new(RuntimeType::Record(
            vec![
                ("a".into(), RuntimeType::Unsigned(U8)),
                ("b".into(), RuntimeType::Unsigned(u64::MAX)),
            ]
            .into(),
        )),
    );
    let field = Expr::Field(
        Box::new(Expr::Local("r".into(), StaticType::of(record))),
        "a".into(),
    );
    let locals = BTreeMap::from([(
        "r",
        Value::Map(vec![
            (text("a"), Value::Integer(1)),
            (text("b"), Value::Integer(2)),
        ]),
    )]);
    // Table 1: r is 1 + 8 = 9 bytes, r.a is 1. The field event touches its
    // base and result: 5 + 9 + 1 = 15; the u8 constant 6; the compare
    // 5 + 1 + 1 + 1 = 8.
    assert_eq!(predicate_charge(&compare(field, int(1, 1)), &locals), 29);
}

#[test]
fn a_record_is_the_sum_of_its_typed_operands() {
    let record = Expr::Record(vec![
        ("a".into(), int(1, 1)),
        (
            "b".into(),
            Expr::Local("x".into(), StaticType::of(RuntimeType::Unsigned(U16))),
        ),
    ]);
    let locals = BTreeMap::from([("x", Value::Integer(3))]);
    // Table 2: the u8 constant 5 + 1; the record touches the value it builds,
    // 1 + 2 bytes: 5 + 3.
    assert_eq!(expression_charge(&record, &locals), 14);
}
