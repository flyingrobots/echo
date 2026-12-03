// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Raw single-byte counting, its structural needle and its helper-frame bound.
use super::{
    evaluate::{expression, Meter},
    functions::{check_roots, decode},
    model::MAX_PROGRAM_NODES,
    syntax::Parser,
    EvaluationError as Error, EvaluationLimits,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(k, v)| (Value::Text(k.into()), v))
            .collect(),
    )
}
fn text(value: &str) -> Value {
    Value::Text(value.into())
}
fn bytes(value: &[u8]) -> Value {
    map([
        ("kind", text("const")),
        (
            "value",
            map([
                ("kind", text("bytes")),
                ("value", Value::Bytes(value.to_vec())),
            ]),
        ),
    ])
}
fn integer(value: u64) -> Value {
    map([
        ("kind", text("const")),
        (
            "value",
            map([
                ("kind", text("int")),
                ("width", text("U64")),
                ("value", Value::Integer(i128::from(value))),
            ]),
        ),
    ])
}
fn local(id: &str, ty: &str) -> Value {
    map([
        ("id", text(id)),
        ("alphaName", text(id)),
        ("type", text(ty)),
    ])
}
fn reference(local: &Value) -> Value {
    map([("kind", text("local")), ("ref", local.clone())])
}
fn call(callee: &str, types: &[&str], args: Vec<Value>) -> Value {
    map([
        ("kind", text("call")),
        ("callee", text(callee)),
        (
            "typeArgs",
            Value::Array(types.iter().map(|ty| text(ty)).collect()),
        ),
        ("args", Value::Array(args)),
    ])
}
fn count(operand: Value) -> Value {
    call(
        "core.bytes.count",
        &["Bytes<max=32>"],
        vec![operand, bytes(b"\n")],
    )
}
fn add(left: Value, right: Value) -> Value {
    call("core.integer.add", &["U64"], vec![left, right])
}
fn limits(steps: u64, allocated: u64) -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1024,
        max_input_bytes: 1024,
        max_output_bytes: 1024,
        max_steps: steps,
        max_allocated_bytes: allocated,
    }
}
fn parsed(wire: &Value) -> Result<super::model::Expr, Error> {
    let types = Value::Map(vec![]);
    let mut parser = Parser {
        types: &types,
        coordinate: "count.example@1",
        remaining: MAX_PROGRAM_NODES,
    };
    parser.expr(wire, 0)
}
fn usage(operand: &[u8], needle: u8) -> Result<(Value, (u64, u64)), Error> {
    let wire = call(
        "core.bytes.count",
        &["Bytes<max=32>"],
        vec![bytes(operand), bytes(&[needle])],
    );
    let expr = parsed(&wire)?;
    check_roots(&BTreeMap::new(), [&expr], [])?;
    let mut meter = Meter::new(limits(1024, 4096));
    let value = expression(&expr, &BTreeMap::new(), &BTreeMap::new(), &mut meter, 0)?;
    Ok((value, meter.usage()))
}

#[test]
fn count_is_raw_byte_counting_with_one_complete_scan() -> Result<(), Error> {
    let (_, (base_steps, base_allocated)) = usage(b"", b'\n')?;
    for (operand, needle, want) in [
        (&b""[..], b'\n', 0),
        (&b"abc"[..], b'\n', 0),
        (&b"\n\n\n"[..], b'\n', 3),
        (&b"a\nb\r\nc"[..], b'\n', 2),
        (&b"\r"[..], b'\n', 0),
        (&b"\0a\0"[..], 0, 2),
        (&[0xff, 0x00, 0xff, 0xff][..], 0xff, 3),
        (&[0x80, b'\n', 0xc0, 0x80][..], 0x80, 2),
    ] {
        let (value, (steps, allocated)) = usage(operand, needle)?;
        assert_eq!(value, Value::Integer(want), "{operand:?} counting {needle}");
        let length = operand.len() as u64;
        assert_eq!(steps, base_steps + length, "one complete scan");
        assert_eq!(allocated, base_allocated + length);
        let wire = call(
            "core.bytes.count",
            &["Bytes<max=32>"],
            vec![bytes(operand), bytes(&[needle])],
        );
        let expr = parsed(&wire)?;
        assert_eq!(
            expression(
                &expr,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut Meter::new(limits(steps - 1, allocated)),
                0
            ),
            Err(Error::StepBudgetExceeded)
        );
    }
    Ok(())
}

#[test]
fn count_parser_requires_one_structural_byte_needle_and_exact_signature() {
    let operand = bytes(b"a\nb");
    for (types, args) in [
        (vec!["Bytes<max=32>"], vec![operand.clone(), bytes(b"")]),
        (vec!["Bytes<max=32>"], vec![operand.clone(), bytes(b"\r\n")]),
        (vec!["Bytes<max=32>"], vec![operand.clone(), integer(10)]),
        (
            vec!["Bytes<max=32>"],
            vec![
                operand.clone(),
                reference(&local("arg.0", "Bytes<exact=1>")),
            ],
        ),
        (vec!["Bytes<max=32>"], vec![operand.clone()]),
        (
            vec!["Bytes<max=32>"],
            vec![operand.clone(), bytes(b"\n"), bytes(b"\n")],
        ),
        (vec![], vec![operand.clone(), bytes(b"\n")]),
        (vec!["U64"], vec![operand.clone(), bytes(b"\n")]),
        (
            vec!["Bytes<max=32>", "Bytes<max=32>"],
            vec![operand, bytes(b"\n")],
        ),
    ] {
        let wire = call("core.bytes.count", &types, args.clone());
        assert!(parsed(&wire).is_err(), "{types:?} {args:?}");
    }
}

fn helpers(functions: Vec<(&'static str, Value)>) -> Result<(), Error> {
    let core = map([
        ("functions", map(functions)),
        ("intents", Value::Map(vec![])),
        ("types", Value::Map(vec![])),
    ]);
    let exports = map([
        ("pureFunctions", Value::Array(vec![])),
        ("effects", Value::Array(vec![])),
    ]);
    let types = Value::Map(vec![]);
    let mut parser = Parser {
        types: &types,
        coordinate: "count.example@1",
        remaining: MAX_PROGRAM_NODES,
    };
    decode(&core, &exports, &mut parser).map(|_| ())
}
fn function(bindings: Vec<(Value, Value)>, result: Value) -> Value {
    let locals = bindings.iter().map(|(local, _)| local.clone()).collect();
    map([
        (
            "params",
            Value::Array(vec![local("arg.0", "Bytes<max=32>")]),
        ),
        ("returnType", text("U64")),
        (
            "body",
            map([
                ("locals", Value::Array(locals)),
                (
                    "bindings",
                    Value::Array(
                        bindings
                            .into_iter()
                            .map(|(binding, value)| {
                                map([
                                    ("kind", text("let")),
                                    ("binding", binding),
                                    ("value", value),
                                ])
                            })
                            .collect(),
                    ),
                ),
                ("result", result),
            ]),
        ),
    ])
}

#[test]
fn helper_addition_uses_the_count_bound_directly_and_through_let_bindings() {
    let text_bytes = reference(&local("arg.0", "Bytes<max=32>"));
    let breaks = local("local.0", "U64");
    for (addend, accepted) in [(1, true), (u64::MAX - 32, true), (u64::MAX - 31, false)] {
        let direct = function(vec![], add(count(text_bytes.clone()), integer(addend)));
        let bound = function(
            vec![(breaks.clone(), count(text_bytes.clone()))],
            add(reference(&breaks), integer(addend)),
        );
        for (shape, helper) in [("direct", direct), ("let", bound)] {
            assert_eq!(
                helpers(vec![("lines", helper)]).is_ok(),
                accepted,
                "{shape} + {addend}"
            );
        }
    }
}

#[test]
fn helper_results_do_not_carry_the_count_bound() {
    let text_bytes = reference(&local("arg.0", "Bytes<max=32>"));
    let breaks = function(vec![], count(text_bytes.clone()));
    let lines = function(
        vec![],
        add(
            call("count.example@1.breaks", &[], vec![text_bytes]),
            integer(1),
        ),
    );
    assert_eq!(
        helpers(vec![("breaks", breaks.clone()), ("lines", lines)]),
        Err(Error::UnsupportedProgram)
    );
    assert_eq!(helpers(vec![("breaks", breaks)]), Ok(()));
}

fn compare(op: &str, left: Value, right: Value) -> Value {
    map([
        ("kind", text("compare")),
        ("op", text(op)),
        ("left", left),
        ("right", right),
    ])
}
fn all(values: Vec<Value>) -> Value {
    map([("kind", text("all")), ("values", Value::Array(values))])
}
/// A `U64` helper answering `1` when `predicate` holds, else `0`.
fn predicate_function(predicate: Value) -> Value {
    let result = map([
        ("kind", text("if")),
        ("predicate", predicate),
        ("then", integer(1)),
        ("else", integer(0)),
    ]);
    map([
        (
            "params",
            Value::Array(vec![local("arg.0", "Bytes<max=32>")]),
        ),
        ("returnType", text("U64")),
        (
            "body",
            map([
                ("locals", Value::Array(vec![])),
                ("bindings", Value::Array(vec![])),
                ("result", result),
            ]),
        ),
    ])
}

/// Inside a helper, an earlier conjunct of one `all` that compares a term
/// with a constant bounds an addition in a later conjunct; the same addition
/// before the guard, or one unit too far, is refused. Caller constraints
/// never reach the helper, so the guard must be the helper's own.
#[test]
fn helper_conjunct_prefix_bounds_a_later_addition() {
    let text_bytes = reference(&local("arg.0", "Bytes<max=32>"));
    let guard = compare("<=", count(text_bytes.clone()), integer(10));
    let sum = |addend: u64| {
        compare(
            "==",
            add(count(text_bytes.clone()), integer(addend)),
            integer(u64::MAX),
        )
    };
    let fits = helpers(vec![(
        "fits",
        predicate_function(all(vec![guard.clone(), sum(u64::MAX - 10)])),
    )]);
    assert!(fits.is_ok(), "the guard bounds the sum: {fits:?}");
    assert!(
        helpers(vec![(
            "overflows",
            predicate_function(all(vec![guard.clone(), sum(u64::MAX - 9)]))
        )])
        .is_err(),
        "one past the guarded ceiling overflows"
    );
    assert!(
        helpers(vec![(
            "unguarded",
            predicate_function(all(vec![sum(u64::MAX - 10), guard]))
        )])
        .is_err(),
        "a later conjunct proves nothing for an earlier one"
    );
}

/// A helper that tests `breaks + breaks <= 64` under `depth` negations, with
/// `breaks` bound to a count of at most 32, either after or before a guard
/// over another term that the sum never needs.
fn deep_guarded_sum(guard_first: bool, depth: usize) -> Value {
    let text_bytes = reference(&local("arg.0", "Bytes<max=32>"));
    let breaks = local("local.0", "U64");
    let mut sum = compare(
        "<=",
        add(reference(&breaks), reference(&breaks)),
        integer(64),
    );
    for _ in 0..depth {
        sum = map([("kind", text("not")), ("value", sum)]);
    }
    let guard = compare("<=", count(text_bytes.clone()), integer(10));
    let conjuncts = if guard_first {
        vec![guard, sum]
    } else {
        vec![sum, guard]
    };
    function(
        vec![(breaks, count(text_bytes))],
        map([
            ("kind", text("if")),
            ("predicate", all(conjuncts)),
            ("then", integer(1)),
            ("else", integer(0)),
        ]),
    )
}

/// The deepest negation in `1..=90` under which the helper is accepted.
fn deepest_accepted(guard_first: bool) -> usize {
    let accepts = |depth| helpers(vec![("sum", deep_guarded_sum(guard_first, depth))]).is_ok();
    let (mut accepted, mut refused) = (1, 91);
    assert!(accepts(accepted), "a shallow sum is accepted");
    while refused - accepted > 1 {
        let middle = accepted + (refused - accepted) / 2;
        if accepts(middle) {
            accepted = middle;
        } else {
            refused = middle;
        }
    }
    accepted
}

/// A helper addition that fits without the conjunct-prefix facts is judged
/// without them, so an unneeded earlier guard does not deepen its judgment.
#[test]
fn an_unneeded_conjunct_guard_leaves_a_deep_sum_its_depth() {
    let guard_after = deepest_accepted(false);
    assert!(
        (2..90).contains(&guard_after),
        "the bisection found a real limit below 90: {guard_after}"
    );
    let guard_first = deepest_accepted(true);
    assert!(
        guard_first >= guard_after,
        "an unneeded guard cut the nesting from {guard_after} to {guard_first}"
    );
}

/// The certificate of one helper: its single body's `[label, nodes, rounds,
/// ceilings]`.
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fixture that fails loudly on an unexpected shape"
)]
fn certified_body(helper: Value) -> Vec<Value> {
    let core = map([
        ("functions", map([("lines", helper)])),
        ("intents", Value::Map(vec![])),
        ("types", Value::Map(vec![])),
    ]);
    let exports = map([
        ("pureFunctions", Value::Array(vec![])),
        ("effects", Value::Array(vec![])),
    ]);
    let types = Value::Map(vec![]);
    let mut parser = Parser {
        types: &types,
        coordinate: "count.example@1",
        remaining: MAX_PROGRAM_NODES,
    };
    let recorder = std::cell::RefCell::new(crate::certificate::Recorder::default());
    super::functions::decode_pure_recorded(&core, &exports, &mut parser, Some(&recorder))
        .expect("accepted");
    let certificate = recorder.into_inner().finish(Vec::new(), Vec::new());
    let Value::Map(fields) = certificate else {
        panic!("map")
    };
    let Some((_, Value::Array(bodies))) = fields.into_iter().find(|(k, _)| k == &text("bodies"))
    else {
        panic!("bodies")
    };
    let [Value::Array(body)] = bodies.as_slice() else {
        panic!("one body")
    };
    body.clone()
}

/// Layout v1 (#1241): a `let` whose value carries a ceiling records it on
/// its body, and each operand of the later addition records its ceiling on
/// its own node, so the linear check reads each bound with one lookup.
#[test]
#[allow(clippy::panic, reason = "a test fails loudly on an unexpected shape")]
fn a_carried_let_ceiling_and_the_operand_ceilings_are_recorded() {
    let text_bytes = reference(&local("arg.0", "Bytes<max=32>"));
    let breaks = local("local.0", "U64");
    let body = certified_body(function(
        vec![(breaks.clone(), count(text_bytes))],
        add(reference(&breaks), integer(7)),
    ));
    let Value::Array(nodes) = &body[1] else {
        panic!("nodes")
    };
    // Pre-order: the let's count, its operand, then the addition and its
    // two operands.
    let ceilings: Vec<&Value> = nodes
        .iter()
        .map(|node| {
            let Value::Array(node) = node else {
                panic!("node")
            };
            assert_eq!(node.len(), 3, "[type, proofs, ceiling]");
            &node[2]
        })
        .collect();
    assert_eq!(
        ceilings,
        [
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &Value::Array(vec![Value::Integer(32), Value::Null]),
            &Value::Array(vec![Value::Integer(7), Value::Null])
        ],
        "each operand's [cap, witness]; its shape bounds it, so no fact is cited"
    );
    assert_eq!(
        body[3],
        Value::Array(vec![Value::Array(vec![
            Value::Integer(0),
            Value::Integer(32),
            Value::Null
        ])]),
        "the let's value is node 0 and carries 32, bounded by its shape"
    );
}
