// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bounded-read meter's bytes-equality rule and the per-byte sites it
//! leaves charged (ruling C011, rule 2), at the pure evaluator's boundary.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{
    evaluate::{allocates_operand_length, expression, predicate, ByteStepMeter, Meter},
    model::{
        Comparison, Expr, Helper, IdentityIntrinsic, MatchArm, OptionOperation, Parameter,
        Predicate, RuntimeType,
    },
    EvaluationError, EvaluationLimits,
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
    Expr::local(name.to_owned())
}

fn unsigned(value: usize) -> Expr {
    Expr::constant(Value::Integer(i128::try_from(value).unwrap()))
}

fn bytes_type() -> RuntimeType {
    RuntimeType::Bytes { min: 0, max: 64 }
}

fn field(base: Expr, name: &str) -> Expr {
    Expr::Field(Box::new(base), name.into())
}

fn record(name: &str, value: Value) -> Value {
    Value::Map(vec![(Value::Text(name.into()), value)])
}

/// How the rule treats a form at bytes equality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Shown to allocate its length: no equality step per byte.
    Accepted,
    /// Can produce bytes, allocation not shown: the per-byte charge stays.
    Retained,
    /// Cannot produce a bytes value.
    NoBytes,
}

/// The test's own classification of every `Expr` variant, written from
/// ruling C011's enumeration and independently of `allocates_operand_length`.
/// It matches without a wildcard, so a new variant does not compile until it
/// is classified here; `BYTES_FORMS` must then name it and `cases` give it a row.
fn class(expr: &Expr) -> (&'static str, Class) {
    match expr {
        Expr::Constant(..) => ("Constant", Class::Accepted),
        Expr::Local(..) => ("Local", Class::Accepted),
        Expr::Field(base, _) => match base.as_ref() {
            Expr::Local(..) => ("Field of Local", Class::Accepted),
            Expr::Constant(..) => ("Field of Constant", Class::Accepted),
            Expr::Field(..) if class(base).1 == Class::Accepted => {
                ("Field of an accepted Field", Class::Accepted)
            }
            _ => ("Field of another base", Class::Retained),
        },
        Expr::ByteSlice { .. } => ("ByteSlice", Class::Accepted),
        Expr::ByteConcat { .. } => ("ByteConcat", Class::Accepted),
        Expr::Identity(..) => ("Identity", Class::Accepted),
        Expr::If(..) => ("If", Class::Retained),
        Expr::Match(..) => ("Match", Class::Retained),
        Expr::Call(..) => ("Call", Class::Retained),
        Expr::Fold { .. } => ("Fold", Class::Retained),
        Expr::ListAt { .. } => ("ListAt", Class::Retained),
        Expr::Option { operation, .. } => match operation {
            OptionOperation::Unwrap => ("Option unwrap", Class::Retained),
            OptionOperation::Default => ("Option default", Class::Retained),
            OptionOperation::Some | OptionOperation::None | OptionOperation::IsSome => {
                ("Option value or test", Class::NoBytes)
            }
        },
        Expr::Variant { .. }
        | Expr::List(_)
        | Expr::ListLength { .. }
        | Expr::ListAppend { .. }
        | Expr::ListConcat { .. }
        | Expr::Record(_)
        | Expr::OrderedRecord(_)
        | Expr::ByteUtf8 { .. }
        | Expr::ByteAt { .. }
        | Expr::ByteLength { .. }
        | Expr::ByteCount { .. }
        | Expr::UnsignedSubtract { .. }
        | Expr::UnsignedAdd { .. }
        | Expr::Integer { .. }
        | Expr::Fail(_) => ("no bytes value", Class::NoBytes),
    }
}

/// Every form `class` says can produce bytes; each needs one row in `cases`.
const BYTES_FORMS: [&str; 16] = [
    "Constant",
    "Local",
    "Field of Local",
    "Field of Constant",
    "Field of an accepted Field",
    "ByteSlice",
    "ByteConcat",
    "Identity",
    "Field of another base",
    "If",
    "Match",
    "Call",
    "Fold",
    "ListAt",
    "Option unwrap",
    "Option default",
];

/// One executable operand per bytes-producing form, each yielding the payload
/// `a` of `length` bytes (Identity yields its fixed 32-byte digest), with the
/// number of `length`-byte allocations its own evaluation makes.
fn cases(length: usize) -> Vec<(Expr, u64)> {
    let some = Expr::Option {
        operation: OptionOperation::Some,
        item: bytes_type(),
        args: vec![local("a")],
    };
    vec![
        (Expr::constant(Value::Bytes(vec![b'a'; length])), 1),
        (local("a"), 1),
        (field(local("r"), "f"), 1),
        (
            field(
                Expr::constant(record("f", Value::Bytes(vec![b'a'; length]))),
                "f",
            ),
            1,
        ),
        (field(field(local("n"), "f"), "g"), 1),
        (
            // The Local copy and the sliced copy.
            Expr::ByteSlice {
                min: 0,
                max: 64,
                value: Box::new(local("a")),
                start: Box::new(unsigned(0)),
                end: Box::new(unsigned(length)),
            },
            2,
        ),
        (
            // The Local copy and the concatenated value.
            Expr::ByteConcat {
                left_min: 0,
                left_max: 64,
                right_min: 0,
                right_max: 64,
                left: Box::new(local("a")),
                right: Box::new(Expr::constant(Value::Bytes(Vec::new()))),
            },
            2,
        ),
        (
            // The Local copy; the digest itself is 32 bytes at every length.
            Expr::Identity(
                IdentityIntrinsic::AttachmentValueDigest,
                vec![Expr::constant(Value::Bytes(vec![7; 32])), local("a")],
            ),
            1,
        ),
        (field(Expr::Record(vec![("f".into(), local("a"))]), "f"), 1),
        (
            Expr::If(
                Box::new(Predicate::All(Vec::new())),
                Box::new(local("a")),
                Box::new(local("a")),
            ),
            1,
        ),
        (
            Expr::Match(
                Box::new(Expr::Variant {
                    identity: "v".into(),
                    case: "c".into(),
                    payload: Some(Box::new(local("a"))),
                }),
                vec![MatchArm {
                    case: "c".into(),
                    binder: Some("b".into()),
                    body: local("b"),
                }],
            ),
            0,
        ),
        (Expr::Call("h".into(), vec![local("a")]), 0),
        (
            Expr::Fold {
                initial: Box::new(local("a")),
                step: "h".into(),
                bound: 1,
                state: bytes_type(),
            },
            0,
        ),
        (
            Expr::ListAt {
                ty: RuntimeType::List {
                    item: Some(std::sync::Arc::new(bytes_type())),
                    max: 4,
                },
                value: Box::new(Expr::List(vec![local("a")])),
                index: Box::new(unsigned(0)),
            },
            0,
        ),
        (
            Expr::Option {
                operation: OptionOperation::Unwrap,
                item: bytes_type(),
                args: vec![some],
            },
            0,
        ),
        (
            Expr::Option {
                operation: OptionOperation::Default,
                item: bytes_type(),
                args: vec![
                    Expr::Option {
                        operation: OptionOperation::None,
                        item: bytes_type(),
                        args: Vec::new(),
                    },
                    local("a"),
                ],
            },
            0,
        ),
    ]
}

/// Helper `h(p) = p` over bytes, usable by `Call` and `Fold`.
fn helpers() -> BTreeMap<String, Helper> {
    BTreeMap::from([(
        "h".to_owned(),
        Helper {
            source_owned: true,
            fold_capability: true,
            params: vec![Parameter {
                id: "p".into(),
                ty: bytes_type(),
            }],
            bindings: Vec::new(),
            result: local("p"),
            ty: bytes_type(),
        },
    )])
}

/// Runs `left == right` with locals `a` (the payload), `r = {f: a}` and
/// `n = {f: {g: a}}`; returns the outcome and the meter's usage.
fn compare(
    selection: ByteStepMeter,
    length: usize,
    left: Expr,
    right: Expr,
    max_allocated_bytes: u64,
) -> (Result<bool, EvaluationError>, (u64, u64)) {
    let payload = Value::Bytes(vec![b'a'; length]);
    let locals = BTreeMap::from([
        ("a", payload.clone()),
        ("r", record("f", payload.clone())),
        ("n", record("f", record("g", payload))),
    ]);
    let helpers = helpers();
    let mut meter = Meter::new(EvaluationLimits {
        max_allocated_bytes,
        ..limits()
    });
    let compare = Predicate::Compare {
        op: Comparison::Equal,
        left,
        right,
    };
    let outcome = match selection {
        ByteStepMeter::Shared => predicate(&compare, &locals, &helpers, &mut meter, 0),
        ByteStepMeter::BoundedRead => {
            meter.with_bounded_read(|meter| predicate(&compare, &locals, &helpers, meter, 0))
        }
    };
    (outcome, meter.usage())
}

/// The operand on the other side: a Local of the same bytes, or for Identity
/// the same Identity, since a digest equals only a digest.
fn partner(form: &Expr) -> Expr {
    match form {
        Expr::Identity(intrinsic, _) => Expr::Identity(
            *intrinsic,
            vec![Expr::constant(Value::Bytes(vec![7; 32])), local("a")],
        ),
        _ => local("a"),
    }
}

#[test]
fn every_bytes_producing_form_has_one_executed_row() {
    let names: Vec<&str> = cases(3).iter().map(|(form, _)| class(form).0).collect();
    assert_eq!(names, BYTES_FORMS, "one row per bytes-producing form");
    for (form, _) in cases(3) {
        let (name, expected) = class(&form);
        assert_ne!(expected, Class::NoBytes, "{name}");
        assert_eq!(
            allocates_operand_length(&form),
            expected == Class::Accepted,
            "{name}: the rule's classification"
        );
    }
}

/// Each form, on the LEFT and then on the RIGHT of an equality of equal bytes.
/// Accepted forms: the shared meter charges `max(len)` more steps (32 for
/// Identity), and allocation grows by `length` per length-sized allocation.
/// Retained forms: both meters charge the same.
#[test]
fn bytes_equality_of_equal_operands_charges_no_step_per_byte() {
    let mut wrong = Vec::new();
    let mut bounded_steps = BTreeMap::new();
    for length in LENGTHS {
        for index in 0..BYTES_FORMS.len() {
            let row = || cases(length).swap_remove(index);
            let (name, class) = class(&row().0);
            let compared = if name == "Identity" { 32 } else { length };
            for side in ["left", "right"] {
                let run = |selection| {
                    let (form, other) = (row().0, partner(&row().0));
                    let (left, right) = if side == "left" {
                        (form, other)
                    } else {
                        (other, form)
                    };
                    let (outcome, usage) = compare(selection, length, left, right, 1 << 24);
                    assert_eq!(outcome, Ok(true), "{name} on the {side} at {length}");
                    usage
                };
                let (shared, bounded) =
                    (run(ByteStepMeter::Shared), run(ByteStepMeter::BoundedRead));
                let removed = if class == Class::Accepted {
                    u64::try_from(compared).unwrap()
                } else {
                    0
                };
                if shared.0 - bounded.0 != removed {
                    wrong.push(format!(
                        "{name} on the {side} at length {length}: shared {shared:?}, bounded-read {bounded:?}, expected {removed} fewer steps"
                    ));
                }
                assert_eq!(shared.1, bounded.1, "{name}: allocation is the same");
                bounded_steps.insert((index, side, length), bounded.0);
            }
        }
    }
    // Discriminating control for retained forms, which a charge lost from both
    // meters alike would pass above: under this kind's meter, a retained form's
    // steps grow by exactly the compared-length delta, because equality is its
    // only per-byte step site (no retained row copies or scans bytes).
    let delta = u64::try_from(LENGTHS[1] - LENGTHS[0]).unwrap();
    for (index, name) in BYTES_FORMS.iter().enumerate() {
        if class(&cases(LENGTHS[0]).swap_remove(index).0).1 != Class::Retained {
            continue;
        }
        for side in ["left", "right"] {
            let grown = bounded_steps[&(index, side, LENGTHS[1])]
                - bounded_steps[&(index, side, LENGTHS[0])];
            if grown != delta {
                wrong.push(format!(
                    "{name} on the {side}: bounded-read steps grew by {grown}, expected {delta}"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} cases wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Identity's operand is its fixed 32-byte digest at every payload length.
#[test]
fn identity_operand_is_thirty_two_bytes() {
    for length in LENGTHS {
        let locals = BTreeMap::from([("a", Value::Bytes(vec![b'a'; length]))]);
        let digest = expression(
            &partner(&Expr::Identity(
                IdentityIntrinsic::AttachmentValueDigest,
                Vec::new(),
            )),
            &locals,
            &BTreeMap::new(),
            &mut Meter::new(limits()),
            0,
        )
        .unwrap();
        assert!(
            matches!(&digest, Value::Bytes(bytes) if bytes.len() == 32),
            "{digest:?}"
        );
    }
}

/// Absolute allocation of one Identity operand over local `a` of 3 bytes,
/// derived from the charge sites: the 32-byte type constant is copied
/// (`Meter::charge`: one 64-byte cell plus 32 bytes = 96), the Local is copied
/// (64 + 3 = 67), validation allocates nothing, and the digest result goes
/// through `copy_bytes` (`charge_bytes`: 64 + 32 = 96). Total 259; one byte
/// less is refused.
#[test]
fn identity_operand_allocates_its_thirty_two_byte_result() {
    let locals = BTreeMap::from([("a", Value::Bytes(vec![b'a'; 3]))]);
    let form = partner(&Expr::Identity(
        IdentityIntrinsic::AttachmentValueDigest,
        Vec::new(),
    ));
    let run = |max_allocated_bytes| {
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes,
            ..limits()
        });
        let outcome =
            meter.with_bounded_read(|meter| expression(&form, &locals, &BTreeMap::new(), meter, 0));
        (outcome.map(|_| ()), meter.usage().1)
    };
    assert_eq!(run(259), (Ok(()), 259));
    assert_eq!(run(258).0, Err(EvaluationError::AllocationBudgetExceeded));
}

/// The guard the waiver rests on: an accepted operand's evaluation allocates
/// `length` bytes per length-sized allocation (counted by hand per form in
/// `cases`, plus one for the partner Local), and with one byte less than the
/// comparison's whole allocation the run is refused before it compares.
#[test]
fn accepted_operands_allocate_their_length_before_the_comparison() {
    let delta = u64::try_from(LENGTHS[1] - LENGTHS[0]).unwrap();
    for index in 0..BYTES_FORMS.len() {
        let row = |length| cases(length).swap_remove(index);
        let (name, class) = class(&row(3).0);
        if class != Class::Accepted {
            continue;
        }
        // The form's own length-sized allocations plus the partner's one.
        let allocations = row(3).1 + 1;
        let [short, long] = LENGTHS.map(|length| {
            let form = row(length).0;
            let other = partner(&form);
            let (outcome, usage) =
                compare(ByteStepMeter::BoundedRead, length, form, other, 1 << 24);
            assert_eq!(outcome, Ok(true));
            usage.1
        });
        assert_eq!(long - short, allocations * delta, "{name}");
        let form = row(LENGTHS[1]).0;
        let other = partner(&form);
        let (outcome, _) = compare(
            ByteStepMeter::BoundedRead,
            LENGTHS[1],
            form,
            other,
            long - 1,
        );
        assert_eq!(
            outcome,
            Err(EvaluationError::AllocationBudgetExceeded),
            "{name} one byte short"
        );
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
                vec![Expr::constant(Value::Bytes(vec![7; 32])), local("a")],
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
