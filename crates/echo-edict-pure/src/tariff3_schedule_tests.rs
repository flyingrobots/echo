// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The shared-read schedule meters `ambyte-tariff/3` with the copying
//! schedule's events (echo#1263, gap 4 of #1268): one program gives the same
//! charge under both. The step meter differs by design; the tariff does not.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{run_with_meter, Meter},
    functions::CostSchedule,
    model::{Binding, Comparison, Expr, MatchArm, Predicate, Program, RuntimeType, StaticType},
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

fn input_type() -> RuntimeType {
    RuntimeType::Record(
        vec![
            ("a".into(), RuntimeType::Unsigned(u64::from(u8::MAX))),
            ("b".into(), RuntimeType::Unsigned(u64::MAX)),
            ("c".into(), RuntimeType::Bytes { min: 0, max: 16 }),
        ]
        .into(),
    )
}

fn field(name: &str) -> Expr {
    Expr::Field(
        Box::new(Expr::Local("in".into(), StaticType::of(input_type()))),
        name.into(),
    )
}

fn compare(op: Comparison, left: Expr, right: Expr) -> Predicate {
    Predicate::Compare { op, left, right }
}

/// Integer widths, a typed field, a branch, `Not`, `Any`, `All` and a match
/// over a variant with and without payload.
fn program(schedule: CostSchedule) -> Program {
    let small = compare(
        Comparison::Less,
        field("a"),
        Expr::Constant(Value::Integer(9), Some(1)),
    );
    let condition = Predicate::Any(vec![
        Predicate::Not(Box::new(small)),
        Predicate::All(vec![compare(
            Comparison::Equal,
            field("c"),
            Expr::constant(Value::Bytes(b"abc".to_vec())),
        )]),
    ]);
    let variant = RuntimeType::Variant {
        identity: "V".into(),
        cases: std::sync::Arc::new(BTreeMap::from([
            ("none".into(), None),
            (
                "some".into(),
                Some(RuntimeType::Unsigned(u64::from(u8::MAX))),
            ),
        ])),
    };
    let chosen = Expr::If(
        Box::new(condition),
        Box::new(Expr::Variant {
            identity: "V".into(),
            case: "some".into(),
            payload: Some(Box::new(field("a"))),
        }),
        Box::new(Expr::Variant {
            identity: "V".into(),
            case: "none".into(),
            payload: None,
        }),
    );
    let matched = Expr::Match(
        Box::new(Expr::Local("v".into(), StaticType::of(variant.clone()))),
        vec![
            MatchArm {
                case: "none".into(),
                binder: None,
                body: Expr::Constant(Value::Integer(0), Some(8)),
            },
            MatchArm {
                case: "some".into(),
                binder: Some("p".into()),
                body: Expr::UnsignedAdd {
                    max: u64::MAX,
                    left: Box::new(field("b")),
                    right: Box::new(Expr::Constant(Value::Integer(1), Some(8))),
                },
            },
        ],
    );
    Program {
        input_id: "in".into(),
        input_type: input_type(),
        output_type: RuntimeType::Unsigned(u64::MAX),
        constraints: Vec::new(),
        bindings: vec![Binding {
            id: "v".into(),
            ty: variant,
            value: chosen,
        }],
        helpers: BTreeMap::new(),
        result: matched,
        limits: limits(),
        schedule,
    }
}

fn charge(schedule: CostSchedule, a: i128) -> u64 {
    let input = Value::Map(vec![
        (Value::Text("a".into()), Value::Integer(a)),
        (Value::Text("b".into()), Value::Integer(40)),
        (Value::Text("c".into()), Value::Bytes(b"abc".to_vec())),
    ]);
    let mut meter = Meter::new(limits());
    run_with_meter(&program(schedule), input, &mut meter).unwrap();
    // Both schedules meter tariff/3.
    meter.tariff_charge().unwrap()
}

#[test]
fn both_schedules_charge_the_same_tariff_for_one_program() {
    // a = 20 takes the `some` arm through Not; a = 3 takes it through All.
    for a in [20, 3] {
        assert_eq!(
            charge(CostSchedule::SharedReads, a),
            charge(CostSchedule::Copying, a),
            "a = {a}"
        );
    }
}
