// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bounded-read meter's bytes-equality rule and the per-byte sites it
//! leaves charged (ruling C011, rule 2), at the pure evaluator's boundary.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{allocates_operand_length, expression, predicate, ByteStepMeter, Meter},
    model::{Comparison, Expr, IdentityIntrinsic, Predicate},
    EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

const LENGTHS: [usize; 2] = [3, 40];

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    }
}

fn local(name: &str) -> Expr {
    Expr::Local(name.to_owned())
}

fn bytes_constant(length: usize) -> Expr {
    Expr::Constant(Value::Bytes(vec![b'a'; length]))
}

fn unsigned(value: usize) -> Expr {
    Expr::Constant(Value::Integer(i128::try_from(value).unwrap()))
}

/// Steps of one `Equal` comparison of `left` and `right`, with locals `a`
/// (the payload) and `r` (a record whose field `f` is the payload), under the
/// given selection. Both operands evaluate to `length` bytes of `a`.
fn equality_steps(selection: ByteStepMeter, length: usize, left: Expr, right: Expr) -> u64 {
    let payload = Value::Bytes(vec![b'a'; length]);
    let record = Value::Map(vec![(Value::Text("f".into()), payload.clone())]);
    let locals = BTreeMap::from([("a", payload), ("r", record)]);
    let mut meter = Meter::new(limits());
    let compare = Predicate::Compare {
        op: Comparison::Equal,
        left,
        right,
    };
    let equal = match selection {
        ByteStepMeter::Shared => predicate(&compare, &locals, &BTreeMap::new(), &mut meter, 0),
        ByteStepMeter::BoundedRead => meter
            .with_bounded_read(|meter| predicate(&compare, &locals, &BTreeMap::new(), meter, 0)),
    }
    .unwrap();
    assert!(equal, "operands of length {length} are equal");
    meter.usage().0
}

/// The operand forms shown to allocate their length, each built to yield
/// `length` bytes of `a`.
fn shown_forms(length: usize) -> Vec<(&'static str, Expr)> {
    vec![
        ("Local", local("a")),
        ("Constant", bytes_constant(length)),
        (
            "Field of Local",
            Expr::Field(Box::new(local("r")), "f".into()),
        ),
        (
            "ByteSlice",
            Expr::ByteSlice {
                min: 0,
                max: 64,
                value: Box::new(local("a")),
                start: Box::new(unsigned(0)),
                end: Box::new(unsigned(length)),
            },
        ),
        (
            "ByteConcat",
            Expr::ByteConcat {
                left_min: 0,
                left_max: 64,
                right_min: 0,
                right_max: 64,
                left: Box::new(local("a")),
                right: Box::new(bytes_constant(0)),
            },
        ),
    ]
}

/// Operand forms for which allocation of the length is not shown, each built
/// to yield `length` bytes of `a`.
fn retained_forms() -> Vec<(&'static str, Expr)> {
    vec![
        (
            "If",
            Expr::If(
                Box::new(Predicate::All(Vec::new())),
                Box::new(local("a")),
                Box::new(local("a")),
            ),
        ),
        (
            "Field of Record",
            Expr::Field(
                Box::new(Expr::Record(vec![("f".into(), local("a"))])),
                "f".into(),
            ),
        ),
    ]
}

#[test]
fn bytes_equality_of_equal_operands_charges_no_step_per_byte() {
    for length in LENGTHS {
        for (index, (name, form)) in shown_forms(length).into_iter().enumerate() {
            let again = shown_forms(length).remove(index).1;
            let shared = equality_steps(ByteStepMeter::Shared, length, again, local("a"));
            let bounded = equality_steps(ByteStepMeter::BoundedRead, length, form, local("a"));
            // The shared meter charges max(len) = `length` steps at equality;
            // the bounded-read meter charges none for these forms.
            assert_eq!(
                shared - bounded,
                u64::try_from(length).unwrap(),
                "{name} at length {length}: shared {shared}, bounded-read {bounded}"
            );
        }
    }
    let [short, long] = LENGTHS
        .map(|length| equality_steps(ByteStepMeter::BoundedRead, length, local("a"), local("a")));
    assert_eq!(short, long, "Local == Local is constant in length");
}

#[test]
fn bytes_equality_keeps_its_per_byte_charge_for_forms_not_shown_to_allocate() {
    for length in LENGTHS {
        for (index, (name, form)) in retained_forms().into_iter().enumerate() {
            let again = retained_forms().remove(index).1;
            let shared = equality_steps(ByteStepMeter::Shared, length, again, local("a"));
            let bounded = equality_steps(ByteStepMeter::BoundedRead, length, form, local("a"));
            assert_eq!(
                bounded, shared,
                "{name} at length {length} keeps the equality charge"
            );
        }
    }
    let [short, long] = LENGTHS.map(|length| {
        equality_steps(
            ByteStepMeter::BoundedRead,
            length,
            retained_forms().remove(0).1,
            local("a"),
        )
    });
    assert_eq!(
        long - short,
        u64::try_from(LENGTHS[1] - LENGTHS[0]).unwrap(),
        "If == Local charges one step per compared byte"
    );
}

#[test]
fn only_the_enumerated_forms_are_shown_to_allocate_their_length() {
    let boxed = || Box::new(local("a"));
    let retained = [
        Expr::If(Box::new(Predicate::All(Vec::new())), boxed(), boxed()),
        Expr::Match(boxed(), Vec::new()),
        Expr::Call("helper".into(), Vec::new()),
        Expr::Field(
            Box::new(Expr::Record(vec![("f".into(), local("a"))])),
            "f".into(),
        ),
        Expr::Field(
            Box::new(Expr::Call("helper".into(), Vec::new())),
            "f".into(),
        ),
        Expr::Fail("failure".into()),
        Expr::List(Vec::new()),
        Expr::Record(Vec::new()),
    ];
    for form in &retained {
        assert!(!allocates_operand_length(form), "{form:?} is retained");
    }
    let shown = [
        local("a"),
        bytes_constant(1),
        Expr::Field(
            Box::new(Expr::Field(Box::new(local("r")), "f".into())),
            "g".into(),
        ),
        Expr::Identity(IdentityIntrinsic::AttachmentValueDigest, Vec::new()),
    ];
    for form in &shown {
        assert!(allocates_operand_length(form), "{form:?} is shown");
    }
}

/// Steps of evaluating `form` over local `a` of `length` bytes.
fn expression_steps(selection: ByteStepMeter, length: usize, form: &Expr) -> u64 {
    let locals = BTreeMap::from([("a", Value::Bytes(vec![b'a'; length]))]);
    let mut meter = Meter::new(limits());
    match selection {
        ByteStepMeter::Shared => expression(form, &locals, &BTreeMap::new(), &mut meter, 0),
        ByteStepMeter::BoundedRead => {
            meter.with_bounded_read(|meter| expression(form, &locals, &BTreeMap::new(), meter, 0))
        }
    }
    .unwrap();
    meter.usage().0
}

#[test]
fn other_per_byte_sites_stay_charged_under_both_meters() {
    let forms = [
        (
            "UTF-8 validation",
            Expr::ByteUtf8 {
                min: 0,
                max: 64,
                value: Box::new(local("a")),
            },
        ),
        (
            "byte counting",
            Expr::ByteCount {
                min: 0,
                max: 64,
                value: Box::new(local("a")),
                needle: b'a',
            },
        ),
        (
            "byte copy",
            Expr::ByteSlice {
                min: 0,
                max: 64,
                value: Box::new(local("a")),
                start: Box::new(unsigned(0)),
                end: Box::new(unsigned(0)),
            },
        ),
        (
            "attachment digest hashing",
            Expr::Identity(
                IdentityIntrinsic::AttachmentValueDigest,
                vec![Expr::Constant(Value::Bytes(vec![7; 32])), local("a")],
            ),
        ),
    ];
    let delta = u64::try_from(LENGTHS[1] - LENGTHS[0]).unwrap();
    for (name, form) in &forms {
        for selection in [ByteStepMeter::Shared, ByteStepMeter::BoundedRead] {
            let [short, long] = LENGTHS.map(|length| expression_steps(selection, length, form));
            // `ByteUtf8` and `ByteCount` charge one step per validated or
            // counted byte; `AttachmentValueDigest` one per hashed byte. The
            // `ByteSlice` over a fixed empty range copies no byte, so its
            // per-byte copy charge is shown below with a varied range.
            let expected = if *name == "byte copy" { 0 } else { delta };
            assert_eq!(long - short, expected, "{name} under {selection:?}");
        }
    }
    for selection in [ByteStepMeter::Shared, ByteStepMeter::BoundedRead] {
        let [short, long] = LENGTHS.map(|length| {
            expression_steps(
                selection,
                length,
                &Expr::ByteSlice {
                    min: 0,
                    max: 64,
                    value: Box::new(local("a")),
                    start: Box::new(unsigned(0)),
                    end: Box::new(unsigned(length)),
                },
            )
        });
        assert_eq!(long - short, delta, "byte copy under {selection:?}");
    }
}
