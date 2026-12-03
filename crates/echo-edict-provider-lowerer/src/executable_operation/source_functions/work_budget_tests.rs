// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The helper judgment's work budget (flyingrobots/echo#1231).
use super::{judged, Trail, Value, WORK};
use crate::refusal_reason::RefusalReason;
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
    padded(count, 0)
}
/// [`fixture`], whose first helper's first field name is `pad` bytes longer.
fn padded(count: usize, pad: usize) -> (Value, Value) {
    let ty = |pad: usize| {
        let spec: Vec<String> = (0..64)
            .map(|n| match n {
                0 => format!("f{n:05}{}:U64", "p".repeat(pad)),
                _ => format!("f{n:05}:U64"),
            })
            .collect();
        format!("Record<{}>", spec.join(","))
    };
    let helper = |index: usize| {
        let parameter = map([
            ("id", text("arg.0")),
            ("alphaName", text("arg.0")),
            ("type", text(&ty(if index == 0 { pad } else { 0 }))),
        ]);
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
    judged(&core, &exports, 0, false, &mut Trail::new()).is_ok()
}
#[test]
fn the_budget_is_two_to_the_twenty_first() {
    assert_eq!(WORK, 2_097_152);
}
#[test]
fn a_judgment_over_the_old_budget_and_under_the_new_one_is_admitted() {
    // 100 helpers need about 77,000 units: over 65,536, well under the budget.
    assert!(fits(100));
}
#[test]
fn a_judgment_over_the_new_budget_is_still_refused() {
    // 3,000 helpers need about 2,300,000 units, over the budget.
    assert!(!fits(3_000));
}
/// The work left after judging, or the refusal reason.
fn left(count: usize, pad: usize) -> Result<usize, RefusalReason> {
    let (core, exports) = padded(count, pad);
    let mut trail = Trail::new();
    judged(&core, &exports, 0, false, &mut trail)
        .map(|proof| proof.work)
        .map_err(|()| trail.refusal().reason())
}
#[test]
fn a_need_equal_to_the_budget_passes_and_one_unit_more_refuses() {
    // 2,720 helpers leave a few dozen units of the budget; padding the first
    // field name by that many bytes spends exactly the rest.
    let rest = left(2_720, 0);
    assert!(
        matches!(rest, Ok(r) if r < 64),
        "2,720 helpers nearly fill the budget: {rest:?}"
    );
    let rest = rest.unwrap_or(0);
    assert_eq!(
        left(2_720, rest),
        Ok(0),
        "a need equal to the budget passes"
    );
    assert_eq!(
        left(2_720, rest + 1),
        Err(RefusalReason::HelperFunction),
        "one unit more refuses"
    );
    assert_eq!(left(3_000, 0), Err(RefusalReason::HelperFunction));
}
#[test]
fn exhausting_the_budget_refuses_at_the_helper_function() {
    assert_eq!(
        left(3_000, 0).map_err(RefusalReason::code),
        Err("effect-program.helpers.function")
    );
}
