// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The helper audit's proof-work budget (flyingrobots/echo#1231).
use super::{prepare, types::PROOF_WORK, Trail, Types, Value};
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
/// `count` helpers, each with one parameter of a 64-field record type, so the
/// judgment parses `count` type texts of about 640 bytes and copies as many
/// type trees. The judgment of one costs 773 units of work.
fn fixture(count: usize) -> (Value, Value) {
    let spec: Vec<String> = (0..64).map(|n| format!("f{n:05}:U64")).collect();
    let ty = format!("Record<{}>", spec.join(","));
    let helper = |index: usize| {
        let parameter = map([
            ("id", text("arg.0")),
            ("alphaName", text("arg.0")),
            ("type", text(&ty)),
        ]);
        let _ = index;
        map([
            ("params", Value::Array(vec![parameter])),
            ("returnType", text("Bool")),
            (
                "body",
                map([
                    ("locals", Value::Array(vec![])),
                    ("bindings", Value::Array(vec![])),
                    (
                        "result",
                        map([
                            ("kind", text("const")),
                            (
                                "value",
                                map([("kind", text("bool")), ("value", Value::Bool(true))]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ])
    };
    let functions = (0..count)
        .map(|index| (Value::Text(format!("h{index:05}")), helper(index)))
        .collect();
    (
        map([
            ("coordinate", text("generic.work@1")),
            ("types", map([])),
            ("intents", map([])),
            ("functions", Value::Map(functions)),
        ]),
        map([
            ("effects", Value::Array(vec![])),
            ("pureFunctions", Value::Array(vec![])),
        ]),
    )
}
/// Whether the judgment of all `count` helpers fits the budget.
fn fits(count: usize) -> bool {
    let (core, exports) = fixture(count);
    let mut types = Types::new(&core);
    prepare(&core, &exports, &mut types, 0, false, &mut Trail::new()).is_ok()
}
#[test]
fn the_budget_is_two_to_the_twentieth() {
    assert_eq!(PROOF_WORK, 1_048_576);
}
#[test]
fn a_judgment_over_the_old_budget_and_under_the_new_one_is_admitted() {
    // 100 helpers need about 77,000 units: over 65,536, well under 524,288.
    assert!(fits(100));
}
#[test]
fn a_judgment_over_the_new_budget_is_still_refused() {
    // 3,000 helpers need more than 1,048,576 units under the audit's accounting.
    assert!(!fits(3_000));
}
