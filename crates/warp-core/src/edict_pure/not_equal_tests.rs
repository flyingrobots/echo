// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `!=` on bytes and booleans is the negation of `==` at the same charge,
//! under both schedules (flyingrobots/echo#1232).
//!
//! Oracle: the compiler accepts `!=` wherever the operands are comparable and
//! its tariff for a comparison ignores the operator (`fold_work.rs`).
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{predicate, Meter},
    model::{Comparison, Expr, Predicate},
    shared_reads::{Evaluator, Locals},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    }
}

fn operands() -> Vec<(&'static str, Value, Value)> {
    vec![
        ("equal", Value::Bytes(vec![1; 5]), Value::Bytes(vec![1; 5])),
        ("differ", Value::Bytes(vec![1; 5]), Value::Bytes(vec![2; 5])),
        (
            "lengths",
            Value::Bytes(vec![1; 5]),
            Value::Bytes(vec![1; 9]),
        ),
        ("empty", Value::Bytes(vec![]), Value::Bytes(vec![])),
        ("bool-same", Value::Bool(true), Value::Bool(true)),
        ("bool-differ", Value::Bool(true), Value::Bool(false)),
    ]
}

fn compare(op: Comparison, left: &Value, right: &Value) -> Predicate {
    Predicate::Compare {
        op,
        left: Expr::Constant(left.clone()),
        right: Expr::Constant(right.clone()),
    }
}

#[test]
fn the_copying_evaluator_negates_equal_at_the_same_charge() {
    for (name, left, right) in operands() {
        let run = |op| {
            let mut meter = Meter::new(limits());
            let outcome = predicate(
                &compare(op, &left, &right),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut meter,
                0,
            );
            (outcome, meter.usage())
        };
        let (equal, equal_charge) = run(Comparison::Equal);
        let (not_equal, not_equal_charge) = run(Comparison::NotEqual);
        assert_eq!(not_equal.unwrap(), !equal.unwrap(), "{name}");
        assert_eq!(not_equal_charge, equal_charge, "{name}");
    }
}

#[test]
fn the_shared_evaluator_negates_equal_at_the_same_charge() {
    for (name, left, right) in operands() {
        let run = |op| {
            let helpers = BTreeMap::new();
            let mut meter = Meter::new(limits());
            let outcome = Evaluator {
                helpers: &helpers,
                meter: &mut meter,
            }
            .predicate(&compare(op, &left, &right), &mut Locals::new(), 0);
            (outcome, meter.usage())
        };
        let (equal, equal_charge) = run(Comparison::Equal);
        let (not_equal, not_equal_charge) = run(Comparison::NotEqual);
        assert_eq!(not_equal.unwrap(), !equal.unwrap(), "{name}");
        assert_eq!(not_equal_charge, equal_charge, "{name}");
    }
}
