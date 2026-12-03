// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `!=` on `Bytes` and `Bool` is judged at the charge of `==` (flyingrobots/echo#1232).
//!
//! Oracle: the compiler accepts `!=` wherever the operands are comparable and
//! refuses only the ordered operators on unordered shapes
//! (`amblicit-syntax/src/compiler.rs:4642`), and its tariff for a comparison
//! ignores the operator (`target_ir/fold_work.rs`, `Compare`).
use super::{judged, validate, Trail, Value};
fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(k, v)| (Value::Text(k.into()), v))
            .collect(),
    )
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn local(id: &str, ty: &str) -> Value {
    map([
        ("id", text(id)),
        ("alphaName", text(id)),
        ("type", text(ty)),
    ])
}
fn reference(v: &Value) -> Value {
    map([("kind", text("local")), ("ref", v.clone())])
}
fn boolean(value: bool) -> Value {
    map([
        ("kind", text("const")),
        (
            "value",
            map([("kind", text("bool")), ("value", Value::Bool(value))]),
        ),
    ])
}
/// `same(a, b)` returns whether the comparison holds.
fn fixture(op: &str, ty: &str, other: &str) -> (Value, Value) {
    let left = local("arg.0", ty);
    let right = local("arg.1", other);
    let result = map([
        ("kind", text("if")),
        (
            "predicate",
            map([
                ("kind", text("compare")),
                ("op", text(op)),
                ("left", reference(&left)),
                ("right", reference(&right)),
            ]),
        ),
        ("then", boolean(true)),
        ("else", boolean(false)),
    ]);
    let function = map([
        ("params", Value::Array(vec![left, right])),
        ("returnType", text("Bool")),
        (
            "body",
            map([
                ("locals", Value::Array(vec![])),
                ("bindings", Value::Array(vec![])),
                ("result", result),
            ]),
        ),
    ]);
    (
        map([
            ("coordinate", text("generic.compare@1")),
            ("types", map([])),
            ("intents", map([])),
            ("functions", map([("same", function)])),
        ]),
        map([
            ("effects", Value::Array(vec![])),
            ("pureFunctions", Value::Array(vec![])),
        ]),
    )
}
fn cost(op: &str, ty: &str, other: &str) -> Option<(u64, u64)> {
    let (core, exports) = fixture(op, ty, other);
    let mut proof = judged(&core, &exports, 0, false, &mut Trail::new()).ok()?;
    let fact = proof.function("generic.compare@1.same", 1).ok()?;
    Some((fact.cost.steps, fact.cost.bytes))
}
#[test]
fn not_equal_is_admitted_on_bytes_and_bool() {
    for (ty, other) in [("Bytes<max=8>", "Bytes<max=8>"), ("Bool", "Bool")] {
        let (core, exports) = fixture("!=", ty, other);
        assert!(
            validate(&core, &exports, false, 0).is_ok(),
            "!= on {ty} against {other}"
        );
    }
}
#[test]
fn not_equal_costs_what_equal_costs() {
    for (ty, other) in [
        ("Bytes<max=8>", "Bytes<max=8>"),
        ("Bytes<max=8>", "Bytes<max=300>"),
        ("Bool", "Bool"),
    ] {
        let equal = cost("==", ty, other);
        assert!(equal.is_some(), "== on {ty} against {other} is judged");
        assert_eq!(cost("!=", ty, other), equal, "{ty} against {other}");
    }
}
#[test]
fn ordered_operators_stay_refused_on_bytes_and_bool() {
    for op in ["<", "<=", ">", ">="] {
        for (ty, other) in [("Bytes<max=8>", "Bytes<max=8>"), ("Bool", "Bool")] {
            let (core, exports) = fixture(op, ty, other);
            assert!(validate(&core, &exports, false, 0).is_err(), "{op} on {ty}");
        }
    }
}
