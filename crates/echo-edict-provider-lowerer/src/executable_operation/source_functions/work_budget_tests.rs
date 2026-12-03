// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The helper judgment's work budget (flyingrobots/echo#1231).
use super::{judged, Judgment, Trail, Value, BUDGET, WORK};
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
/// [`judged`] under `budget` instead of [`WORK`], on this thread only.
fn judged_within<'a>(
    core: &'a Value,
    exports: &'a Value,
    trail: &mut Trail,
    budget: usize,
) -> Result<Judgment<'a>, ()> {
    let previous = BUDGET.with(|cell| cell.replace(budget));
    let outcome = judged(core, exports, 0, false, trail);
    BUDGET.with(|cell| cell.set(previous));
    outcome
}
/// The exact work the judgment of `count` helpers spends.
fn need(count: usize) -> usize {
    let (core, exports) = fixture(count);
    // Zero if the judgment refuses even without a budget; the tests then fail.
    judged_within(&core, &exports, &mut Trail::new(), usize::MAX)
        .map_or(0, |proof| usize::MAX - proof.work)
}
/// The refusal reason of `count` helpers under `budget`, or `None` if admitted.
fn refusal(count: usize, budget: usize) -> Option<RefusalReason> {
    let (core, exports) = fixture(count);
    let mut trail = Trail::new();
    match judged_within(&core, &exports, &mut trail, budget) {
        Ok(_) => None,
        Err(()) => Some(trail.refusal().reason()),
    }
}
#[test]
fn a_need_equal_to_the_budget_passes_and_one_unit_more_refuses() {
    let need = need(100);
    assert!(need > 65_536, "100 helpers need more than the old budget");
    assert_eq!(refusal(100, need), None);
    assert_eq!(refusal(100, need - 1), refusal(3_000, WORK));
    assert!(refusal(3_000, WORK).is_some());
}
#[test]
fn exhausting_the_budget_refuses_at_the_helper_function() {
    assert_eq!(
        refusal(3_000, WORK).map(RefusalReason::code),
        Some("effect-program.helpers.function")
    );
}
