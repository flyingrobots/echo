// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The static `ambyte-tariff/3` bound of pure expressions (echo#1298).
//!
//! Oracle: the compiler's `effectBound` rules in Amblicit
//! `crates/amblicit-syntax/src/target_ir/effect_bound.rs` at `bdf320bb`: an
//! event costs `5 + t` for the `t` logical bytes it touches; a helper call is
//! a call-overhead event plus the body priced once at its parameters'
//! maxima; a fold is its initial value plus, per round, a loop-round event,
//! a call-overhead event and the step's body; a branch or match is charged
//! at its costliest arm; any other call is one event over its operands and
//! result at their type maxima. Every expected value is computed by hand in
//! the comment above it.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    model::{
        Binding, Comparison, Expr, Helper, MatchArm, Parameter, Predicate, RuntimeType, StaticType,
    },
    static_bound::{BoundError, Pricer, Scope},
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;
use std::sync::Arc;

const U8: RuntimeType = RuntimeType::Unsigned(u8::MAX as u64);

fn u8_const(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(1))
}

fn typed(id: &str, ty: RuntimeType) -> Expr {
    Expr::Local(id.into(), StaticType::of(ty))
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::UnsignedAdd {
        max: u8::MAX.into(),
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn helper(params: Vec<(&str, RuntimeType)>, result: Expr, ty: RuntimeType) -> Helper {
    Helper {
        source_owned: true,
        fold_capability: true,
        params: params
            .into_iter()
            .map(|(id, ty)| Parameter { id: id.into(), ty })
            .collect(),
        bindings: Vec::new(),
        result,
        ty,
    }
}

fn price(expr: &Expr, helpers: &BTreeMap<String, Helper>) -> Result<u64, BoundError> {
    Pricer::new(helpers, &BTreeMap::new())
        .expr(expr, &Scope::new())
        .map(|(units, _)| units)
}

/// `double(x: u8) = x + x`, a source helper.
fn double() -> BTreeMap<String, Helper> {
    BTreeMap::from([(
        "double".to_owned(),
        helper(vec![("x", U8)], add(typed("x", U8), typed("x", U8)), U8),
    )])
}

#[test]
fn a_helper_call_is_its_overhead_its_arguments_and_its_body_once() {
    // Body: `x + x` is one event over two u8 operands and a u8 result,
    // 5 + 3 = 8. Call: overhead 5, argument `7u8` 5 + 1 = 6, body 8: 19.
    let call = Expr::Call("double".into(), vec![u8_const(7)]);
    assert_eq!(price(&call, &double()).unwrap(), 19);
}

#[test]
fn a_helper_body_is_priced_once_however_often_it_is_called() {
    // Each call: overhead 5 + argument 6 + body 8 = 19; a record of two
    // calls is 38 plus the record event over two u8 fields, 5 + 2 = 7: 45.
    let call = || Expr::Call("double".into(), vec![u8_const(7)]);
    let record = Expr::Record(vec![("a".into(), call()), ("b".into(), call())]);
    assert_eq!(price(&record, &double()).unwrap(), 45);
}

#[test]
fn a_fold_is_its_initial_value_and_each_round_at_its_bound() {
    // Step `inc(s: u8) = s + 1u8`: the constant 6, the add 5 + 3 = 8: 14.
    // Round: loop 5 + overhead 5 + step 14 = 24; three rounds 72; the
    // initial `0u8` 6: 78.
    let helpers = BTreeMap::from([(
        "inc".to_owned(),
        helper(vec![("s", U8)], add(typed("s", U8), u8_const(1)), U8),
    )]);
    let fold = Expr::Fold {
        initial: Box::new(u8_const(0)),
        step: "inc".into(),
        bound: 3,
        state: U8,
    };
    assert_eq!(price(&fold, &helpers).unwrap(), 78);
}

#[test]
fn a_branch_is_its_predicate_its_selection_and_its_costliest_arm() {
    // Predicate `a == 1u8`: the constant 6, the comparison over 1 + 1
    // bytes and its Bool, 5 + 3 = 8: 14. Selection 5 + 1 = 6. Arms: the
    // record `{x: 2u8}` is 6 + (5 + 1) = 12; the local `b` is 0. 14 + 6 +
    // 12 = 32.
    let branch = Expr::If(
        Box::new(Predicate::Compare {
            op: Comparison::Equal,
            left: typed("a", U8),
            right: u8_const(1),
        }),
        Box::new(Expr::Record(vec![("x".into(), u8_const(2))])),
        Box::new(typed(
            "b",
            RuntimeType::Record(Arc::from(vec![("x".into(), U8)])),
        )),
    );
    assert_eq!(price(&branch, &BTreeMap::new()).unwrap(), 32);
}

#[test]
fn a_match_is_its_scrutinee_a_selection_and_its_costliest_arm() {
    // Scrutinee `v: Either` (case A holds a u16, B nothing) sizes 2:
    // selection 5 + 2 = 7. Arm A returns its binder, 0; arm B the constant
    // `3u16`, 5 + 2 = 7. 0 + 7 + 7 = 14.
    let either = RuntimeType::Variant {
        identity: "m.Either".into(),
        cases: Arc::new(BTreeMap::from([
            ("A".to_owned(), Some(RuntimeType::Unsigned(u16::MAX.into()))),
            ("B".to_owned(), None),
        ])),
    };
    let matched = Expr::Match(
        Box::new(typed("v", either)),
        vec![
            MatchArm {
                case: "A".into(),
                binder: Some("p".into()),
                body: Expr::local("p".into()),
            },
            MatchArm {
                case: "B".into(),
                binder: None,
                body: Expr::Constant(Value::Integer(3), Some(2)),
            },
        ],
    );
    assert_eq!(price(&matched, &BTreeMap::new()).unwrap(), 14);
}

#[test]
fn a_prelude_call_is_one_event_over_its_operands_and_result_at_their_maxima() {
    // `core.bytes.length(bs)`, `bs: Bytes<max=10>`: operand 10, result u64
    // 8: 5 + 18 = 23.
    let length = Expr::ByteLength {
        min: 0,
        max: 10,
        value: Box::new(typed("bs", RuntimeType::Bytes { min: 0, max: 10 })),
    };
    assert_eq!(price(&length, &BTreeMap::new()).unwrap(), 23);
}

#[test]
fn a_list_length_touches_only_its_result_and_an_index_its_index_and_item() {
    // `core.list.length(xs)`: 5 + 8 = 13. `core.list.at(xs, i)`, `i: u64`,
    // `xs: List<u16, max=4>`: 5 + 8 + 2 = 15.
    let list = RuntimeType::List {
        item: Some(Arc::new(RuntimeType::Unsigned(u16::MAX.into()))),
        max: 4,
    };
    let length = Expr::ListLength {
        ty: list.clone(),
        value: Box::new(typed("xs", list.clone())),
    };
    assert_eq!(price(&length, &BTreeMap::new()).unwrap(), 13);
    let at = Expr::ListAt {
        ty: list.clone(),
        value: Box::new(typed("xs", list)),
        index: Box::new(typed("i", RuntimeType::Unsigned(u64::MAX))),
    };
    assert_eq!(price(&at, &BTreeMap::new()).unwrap(), 15);
}

#[test]
fn a_helper_reads_its_untyped_locals_from_its_parameters_and_bindings() {
    // `twice(x: u8) = let y = x + x; y + y`: two adds of 8 each, 16. Call:
    // 5 + 6 + 16 = 27.
    let mut body = helper(
        vec![("x", U8)],
        add(Expr::local("y".into()), Expr::local("y".into())),
        U8,
    );
    body.bindings.push(Binding {
        id: "y".into(),
        ty: U8,
        value: add(Expr::local("x".into()), Expr::local("x".into())),
    });
    let helpers = BTreeMap::from([("twice".to_owned(), body)]);
    let call = Expr::Call("twice".into(), vec![u8_const(1)]);
    assert_eq!(price(&call, &helpers).unwrap(), 27);
}

#[test]
fn overflow_is_refused_never_wrapped() {
    let helpers = BTreeMap::from([(
        "inc".to_owned(),
        helper(vec![("s", U8)], add(typed("s", U8), u8_const(1)), U8),
    )]);
    let fold = Expr::Fold {
        initial: Box::new(u8_const(0)),
        step: "inc".into(),
        bound: u64::MAX,
        state: U8,
    };
    assert_eq!(price(&fold, &helpers), Err(BoundError::Overflow));
}

#[test]
fn a_value_with_no_static_maximum_is_refused_never_priced_as_zero() {
    // An untyped local outside every scope, and an integer literal with no
    // recorded width.
    assert!(matches!(
        price(&Expr::local("ghost".into()), &BTreeMap::new()),
        Err(BoundError::Unsized(_))
    ));
    assert!(matches!(
        price(&Expr::constant(Value::Integer(1)), &BTreeMap::new()),
        Err(BoundError::Unsized(_))
    ));
}

#[test]
fn an_unpriced_construct_is_refused() {
    // A recursive helper, and a call to no known helper.
    let helpers = BTreeMap::from([(
        "loop".to_owned(),
        helper(
            vec![("x", U8)],
            Expr::Call("loop".into(), vec![typed("x", U8)]),
            U8,
        ),
    )]);
    let call = Expr::Call("loop".into(), vec![u8_const(1)]);
    assert!(matches!(
        price(&call, &helpers),
        Err(BoundError::Unsupported(_))
    ));
    let unknown = Expr::Call("nowhere".into(), vec![]);
    assert!(matches!(
        price(&unknown, &BTreeMap::new()),
        Err(BoundError::Unsupported(_))
    ));
}

#[test]
fn a_byte_count_prices_its_needle_as_the_literal_operand_it_was() {
    // `core.bytes.count(bs, 0x0a)`, `bs: Bytes<max=10>`: the needle is a
    // one-byte constant operand, 5 + 1 = 6; the call touches 10 + 1 and
    // its u64 result 8: 5 + 19 = 24. Total 30 (Baker Street finding 1 on
    // #1300).
    let count = Expr::ByteCount {
        min: 0,
        max: 10,
        value: Box::new(typed("bs", RuntimeType::Bytes { min: 0, max: 10 })),
        needle: b'\n',
    };
    assert_eq!(price(&count, &BTreeMap::new()).unwrap(), 30);
}

fn u64_const(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(8))
}

fn at(list: Expr) -> Expr {
    Expr::ListAt {
        ty: U8,
        value: Box::new(list),
        index: Box::new(u64_const(0)),
    }
}

#[test]
fn a_field_of_a_listed_record_is_priced() {
    // Amblicit `a448baf2` (amblicit#446): `core.list.at([{x: 1u8}], 0u64).x`.
    // `{x: 1u8}`: the constant 6 and the record 5 + 1 = 6: 12. The list:
    // 12 + (5 + 1) = 18. The read: the index 13 and 5 + (8 + 1) = 14: 45.
    // `.x`: 5 + (1 + 1) = 7: 52.
    let record = Expr::Record(vec![("x".into(), u8_const(1))]);
    let expr = Expr::Field(Box::new(at(Expr::List(vec![record]))), "x".into());
    assert_eq!(price(&expr, &BTreeMap::new()).unwrap(), 52);
}

#[test]
fn an_item_of_a_listed_list_is_priced() {
    // Amblicit `a448baf2`: `core.list.at(core.list.at([[1u8, 2u8]], 0u64),
    // 0u64)`. `[1u8, 2u8]`: 6 + 6 + (5 + 2) = 19; the outer list 19 + (5 +
    // 2) = 26; the outer read 13 + 5 + (8 + 2) = 28: 54; the inner read 13
    // + 5 + (8 + 1) = 27: 81.
    let inner = Expr::List(vec![u8_const(1), u8_const(2)]);
    let expr = at(at(Expr::List(vec![inner])));
    assert_eq!(price(&expr, &BTreeMap::new()).unwrap(), 81);
}

#[test]
fn an_empty_list_literal_has_no_item_bytes() {
    assert_eq!(price(&Expr::List(Vec::new()), &BTreeMap::new()).unwrap(), 5);
}
