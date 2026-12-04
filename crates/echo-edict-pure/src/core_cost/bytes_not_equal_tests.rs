// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! `!=` on `Bytes` and `Bool` is audited like `==` and charged the same (flyingrobots/echo#1232).
//!
//! Oracle: the compiler accepts `!=` wherever the operands are comparable and
//! refuses only the ordered operators on unordered shapes
//! (`amblicit-syntax/src/compiler.rs:4642`), and its tariff for a comparison
//! ignores the operator (`target_ir/fold_work.rs`, `Compare`).
use super::{prepare, validate, Trail, Types, Value};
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
fn ordered_operators_stay_refused_on_bytes_and_bool() {
    for op in ["<", "<=", ">", ">="] {
        for (ty, other) in [("Bytes<max=8>", "Bytes<max=8>"), ("Bool", "Bool")] {
            let (core, exports) = fixture(op, ty, other);
            assert!(validate(&core, &exports, false, 0).is_err(), "{op} on {ty}");
        }
    }
}

/// The audited charge of `same`, as (ticks, storage).
fn charge(op: &str, ty: &str, other: &str) -> Option<(u128, u128)> {
    let (core, exports) = fixture(op, ty, other);
    let mut types = Types::new(&core);
    let (_, summaries) = prepare(&core, &exports, &mut types, 0, false, &mut Trail::new()).ok()?;
    let summary = summaries.get("generic.compare@1.same")?;
    Some((summary.charge.ticks, summary.charge.storage))
}
#[test]
fn not_equal_is_charged_what_equal_is_charged() {
    for (ty, other) in [
        ("Bytes<max=8>", "Bytes<max=8>"),
        ("Bytes<max=8>", "Bytes<max=300>"),
        ("Bool", "Bool"),
    ] {
        let equal = charge("==", ty, other);
        assert!(equal.is_some(), "== on {ty} against {other} is audited");
        assert_eq!(charge("!=", ty, other), equal, "{ty} against {other}");
    }
}
