// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The effect program node budget derived from the Core artifact's length
//! (flyingrobots/echo#1237).
#![allow(clippy::expect_used, reason = "test fixtures fail loudly")]
use super::{
    model::{effect_program_node_budget, MAX_ARTIFACT_BYTES, MAX_PROGRAM_NODES},
    syntax::Parser,
    EvaluationError as Error,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

/// `T0` is `U64`, and each `Tk` is a record of two `T(k-1)` fields, so typing
/// `Tk` materializes `3 * 2^k - 1` nodes: one per type name entered.
fn doubling_types(levels: usize) -> Value {
    let mut types = vec![(text("T0"), Value::Map(vec![(text("kind"), text("U64"))]))];
    for level in 1..=levels {
        let inner = text(&format!("T{}", level - 1));
        types.push((
            text(&format!("T{level}")),
            Value::Map(vec![
                (text("kind"), text("Record")),
                (
                    text("fields"),
                    Value::Map(vec![(text("a"), inner.clone()), (text("b"), inner)]),
                ),
            ]),
        ));
    }
    Value::Map(types)
}

/// Types `T15`, whose need is `3 * 2^15 - 1 = 98,303` nodes, under the budget
/// derived for a Core artifact of `core_artifact_bytes`.
fn type_t15(core_artifact_bytes: usize) -> Result<(), Error> {
    let types = doubling_types(15);
    let mut parser = Parser {
        types: &types,
        coordinate: "node.budget@1",
        remaining: effect_program_node_budget(core_artifact_bytes),
    };
    parser.ty("T15", 0).map(drop)
}

#[test]
fn the_budget_is_never_below_the_fixed_floor() {
    assert_eq!(effect_program_node_budget(0), MAX_PROGRAM_NODES);
    assert_eq!(effect_program_node_budget(MAX_PROGRAM_NODES), 65_536);
}

#[test]
fn the_budget_is_one_node_per_core_artifact_byte_above_the_floor() {
    // The revised ReplaceRange's Core artifact is 598,007 bytes; typing its
    // helpers needs 176,081 nodes (echo#1124 harness).
    assert_eq!(effect_program_node_budget(598_007), 598_007);
}

#[test]
fn the_budget_is_never_above_the_artifact_byte_limit() {
    assert_eq!(effect_program_node_budget(usize::MAX), MAX_ARTIFACT_BYTES);
}

#[test]
fn a_program_whose_need_equals_its_budget_is_typed() {
    assert_eq!(type_t15(98_303), Ok(()));
}

#[test]
fn a_program_one_node_over_its_budget_is_refused() {
    assert_eq!(type_t15(98_302), Err(Error::UnsupportedProgram));
}

#[test]
fn a_small_artifact_keeps_the_fixed_budget() {
    // 98,303 nodes from a 1 KiB artifact exceed the 65,536 floor.
    assert_eq!(type_t15(1_024), Err(Error::UnsupportedProgram));
}
