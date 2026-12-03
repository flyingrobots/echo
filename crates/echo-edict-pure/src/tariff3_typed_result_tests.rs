// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `ambyte-tariff/3` sizes a call, `match`, fold or option result by its
//! type (F3 of #1268), and charges a failed arithmetic event its operands
//! (F4), under both cost schedules (echo#1263).
//!
//! Oracle: the Ambyte oracle's cases in
//! `crates/ambyte-oracle/src/tests/tariff3.rs` (amblicit#441, 2d507789,
//! `a_call_branch_or_fold_result_counts_its_type_width`: an `i8` call result
//! compared with a constant 25, a fold result 42; and amblicit#436,
//! `failed_arithmetic_charges_its_operands_only`: 47). A `match` is the
//! oracle's branch, an option's unwrap is sized by Table 1 of amblicit
//! `docs/design/ambyte-tariff-3-decision.md`. Each program here returns
//! `if r == 1 then 1 else 0` as `u8`, which adds the selection (6) and the
//! taken constant (6) to the oracle's charge.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{run_with_meter, Meter},
    functions::CostSchedule,
    model::{
        Comparison, Expr, Helper, MatchArm, OptionOperation, Parameter, Predicate, Program,
        RuntimeType,
    },
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

const U8: RuntimeType = RuntimeType::Unsigned(u8::MAX as u64);
/// The selection and taken constant of the comparing result.
const RESULT: u64 = 12;

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    }
}

fn u8c(value: i128) -> Expr {
    Expr::Constant(Value::Integer(value), Some(1))
}

fn helper(params: Vec<Parameter>, fold_capability: bool) -> Helper {
    Helper {
        source_owned: true,
        fold_capability,
        params,
        bindings: Vec::new(),
        result: u8c(1),
        ty: U8,
    }
}

fn program(r: Expr, schedule: CostSchedule) -> Program {
    let helpers = BTreeMap::from([
        ("one".to_owned(), helper(Vec::new(), false)),
        (
            "bad".to_owned(),
            Helper {
                result: Expr::Fail("Bad".into()),
                ..helper(Vec::new(), false)
            },
        ),
        (
            "step".to_owned(),
            helper(
                vec![Parameter {
                    id: "acc".into(),
                    ty: U8,
                }],
                true,
            ),
        ),
    ]);
    Program {
        input_id: "in".into(),
        input_type: RuntimeType::Record(Vec::new().into()),
        output_type: U8,
        constraints: Vec::new(),
        bindings: Vec::new(),
        helpers,
        result: Expr::If(
            Box::new(Predicate::Compare {
                op: Comparison::Equal,
                left: r,
                right: u8c(1),
            }),
            Box::new(u8c(1)),
            Box::new(u8c(0)),
        ),
        limits: limits(),
        schedule,
    }
}

fn charge(r: impl Fn() -> Expr) -> [u64; 2] {
    [CostSchedule::Copying, CostSchedule::SharedReads].map(|schedule| {
        let mut meter = Meter::new(limits());
        let _ = run_with_meter(&program(r(), schedule), Value::Map(Vec::new()), &mut meter);
        meter.tariff_charge().unwrap()
    })
}

#[test]
fn a_call_result_counts_its_type_width() {
    // Oracle: call 5, callee const 6, const 6, compare 8: 25.
    let call = || Expr::Call("one".into(), Vec::new());
    assert_eq!(charge(call), [25 + RESULT; 2]);
}

#[test]
fn a_fold_result_counts_its_type_width() {
    // Oracle: initial const 6, two rounds of 5 + body const 6, const 6,
    // compare 8: 42.
    let fold = || Expr::Fold {
        initial: Box::new(u8c(1)),
        step: "step".into(),
        bound: 2,
        state: U8,
    };
    assert_eq!(charge(fold), [42 + RESULT; 2]);
}

#[test]
fn a_match_result_counts_its_type_width() {
    // As the oracle's branch: the scrutinee's variant without payload 5,
    // its selection 5, the taken arm's const 6, const 6, compare 8: 30.
    let matched = || {
        Expr::Match(
            Box::new(Expr::Variant {
                identity: "V".into(),
                case: "a".into(),
                payload: None,
            }),
            vec![MatchArm {
                case: "a".into(),
                binder: None,
                body: u8c(1),
            }],
        )
    };
    assert_eq!(charge(matched), [30 + RESULT; 2]);
}

#[test]
fn an_unwrapped_option_counts_its_item_width() {
    // Table 1: a present option is its item. The item const 6, `some`
    // 5 + 1 + 1 = 7, `unwrap` 5 + 1 + 1 = 7, const 6, compare 8: 34.
    let unwrapped = || Expr::Option {
        operation: OptionOperation::Unwrap,
        item: U8,
        args: vec![Expr::Option {
            operation: OptionOperation::Some,
            item: U8,
            args: vec![u8c(1)],
        }],
    };
    assert_eq!(charge(unwrapped), [34 + RESULT; 2]);
}

#[test]
fn a_failed_addition_charges_its_operands() {
    // Oracle: consts 13 + 13, the failed add 5 + 8 + 8: 47. The frame ends
    // there, so nothing of the result is charged.
    let overflow = || Expr::UnsignedAdd {
        max: u64::MAX,
        left: Box::new(Expr::Constant(
            Value::Integer(i128::from(u64::MAX)),
            Some(8),
        )),
        right: Box::new(Expr::Constant(Value::Integer(1), Some(8))),
    };
    assert_eq!(charge(overflow), [47; 2]);
}

#[test]
fn a_call_keeps_its_charge_when_its_helper_body_fails() {
    // R3-F4 of #1268. Oracle (`evaluator/mod.rs`, `Op::Call`): the call is
    // charged 5 when its instance starts, before its body runs; the body's
    // `fail` adds 5. The program then fails, so nothing else is charged: 10.
    let call = || Expr::Call("bad".into(), Vec::new());
    assert_eq!(charge(call), [10; 2]);
}

#[test]
fn an_absent_checked_result_touches_only_its_operands() {
    // R3-F5 of #1268, ruled on the oracle: arithmetic that delivers nothing
    // touches its operands only (`touched_bytes`, `Op::Arith`; amblicit#436,
    // `failed_arithmetic_charges_its_operands_only`), and an absent option
    // has size 0 (Table 1). `200 + 100` in `u8` overflows: two constants
    // 6 + 6 and the arithmetic 5 + 1 + 1: 19.
    use super::model::IntegerOperation;
    let checked = || Expr::Integer {
        operation: IntegerOperation::CheckedAdd,
        max: u8::MAX.into(),
        left: Box::new(u8c(200)),
        right: Box::new(u8c(100)),
    };
    let charges = [CostSchedule::Copying, CostSchedule::SharedReads].map(|schedule| {
        let mut program = program(u8c(1), schedule);
        program.output_type = RuntimeType::Option(std::sync::Arc::new(U8));
        program.result = checked();
        let mut meter = Meter::new(limits());
        let _ = run_with_meter(&program, Value::Map(Vec::new()), &mut meter);
        meter.tariff_charge().unwrap()
    });
    assert_eq!(charges, [19; 2]);
}
