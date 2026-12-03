// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Ruling C021 rules 1 to 4, at the reservation set: one fixed operation `F`
//! and one effect `E`, in both orders, interfering and disjoint.

use super::*;
use crate::{NodeId, NodeKey, WarpId};

fn node(byte: u8) -> NodeKey {
    NodeKey {
        warp_id: WarpId([7; 32]),
        local_id: NodeId([byte; 32]),
    }
}

fn writes(byte: u8) -> Footprint {
    let mut footprint = Footprint::default();
    footprint.n_write.insert(node(byte));
    footprint
}

fn reads(byte: u8) -> Footprint {
    let mut footprint = Footprint::default();
    footprint.n_read.insert(node(byte));
    footprint
}

fn effect_keys(footprint: &Footprint) -> DeclaredEffectKeys {
    DeclaredEffectKeys::exact_of_footprint(footprint)
}

#[test]
fn fixed_after_an_interfering_effect_is_blocked_by_it() {
    let mut set = ReservationSetV1::default();
    set.hold_effect(0, effect_keys(&writes(1)));
    assert_eq!(set.fixed_blockers(&reads(1)), vec![0]);
}

#[test]
fn effect_after_an_interfering_fixed_operation_is_deferred_by_it() {
    let mut set = ReservationSetV1::default();
    set.hold_fixed(0, writes(1));
    assert_eq!(set.effect_blockers(&effect_keys(&reads(1))), vec![0]);
}

#[test]
fn disjoint_fixed_and_effect_proceed_in_either_order() {
    let mut effect_first = ReservationSetV1::default();
    effect_first.hold_effect(0, effect_keys(&writes(1)));
    assert!(effect_first.fixed_blockers(&writes(2)).is_empty());

    let mut fixed_first = ReservationSetV1::default();
    fixed_first.hold_fixed(0, writes(2));
    assert!(fixed_first
        .effect_blockers(&effect_keys(&writes(1)))
        .is_empty());
}

#[test]
fn two_reads_of_one_slot_do_not_interfere_across_kinds() {
    let mut set = ReservationSetV1::default();
    set.hold_effect(0, effect_keys(&reads(1)));
    set.hold_fixed(1, reads(1));
    assert!(set.fixed_blockers(&reads(1)).is_empty());
    assert!(set.effect_blockers(&effect_keys(&reads(1))).is_empty());
}

#[test]
fn blockers_name_every_holder_in_the_order_taken() {
    let mut set = ReservationSetV1::default();
    set.hold_fixed(0, writes(1));
    set.hold_effect(2, effect_keys(&writes(1)));
    assert_eq!(set.fixed_blockers(&reads(1)), vec![0, 2]);
    assert_eq!(set.effect_blockers(&effect_keys(&reads(1))), vec![0, 2]);
}

#[test]
fn only_fixed_holdings_count_toward_the_fixed_comparison_limit() {
    let mut set = ReservationSetV1::default();
    set.hold_fixed(0, writes(1));
    set.hold_effect(1, effect_keys(&writes(2)));
    assert_eq!(set.fixed_count(), 1);
}

const LIMITS: (usize, usize, usize) = (1_024, 1_024, 8);

fn plan(inputs: &[SelectionInputV1<'_>]) -> SelectionPlanV1 {
    plan_v1(inputs, LIMITS.0, LIMITS.1, LIMITS.2)
}

#[test]
fn the_plan_selects_a_disjoint_effect_and_defers_an_interfering_one() {
    let f = writes(1);
    let first = effect_keys(&writes(2));
    let second = effect_keys(&writes(1));
    let plan = plan(&[
        SelectionInputV1::Fixed {
            footprint: &f,
            operations: 3,
        },
        SelectionInputV1::Effect(&first),
        SelectionInputV1::Decided,
        SelectionInputV1::Effect(&second),
    ]);
    assert_eq!(
        plan.decisions,
        vec![
            SelectionDecisionV1::FixedAccepted,
            SelectionDecisionV1::EffectSelected,
            SelectionDecisionV1::Decided,
            SelectionDecisionV1::EffectDeferred(vec![0]),
        ]
    );
    assert_eq!(plan.fixed_operations, 3);
}

#[test]
fn the_plan_blocks_a_fixed_operation_behind_a_selected_effect() {
    let e = effect_keys(&writes(1));
    let f = writes(1);
    let plan = plan(&[
        SelectionInputV1::Effect(&e),
        SelectionInputV1::Fixed {
            footprint: &f,
            operations: 1,
        },
    ]);
    assert_eq!(
        plan.decisions,
        vec![
            SelectionDecisionV1::EffectSelected,
            SelectionDecisionV1::FixedConflict(vec![0]),
        ]
    );
    assert_eq!(plan.fixed_operations, 0);
}

#[test]
fn the_plan_refuses_a_fixed_operation_over_the_operation_limit() {
    let a = writes(1);
    let b = writes(2);
    let plan = plan(&[
        SelectionInputV1::Fixed {
            footprint: &a,
            operations: 6,
        },
        SelectionInputV1::Fixed {
            footprint: &b,
            operations: 3,
        },
    ]);
    assert_eq!(
        plan.decisions,
        vec![
            SelectionDecisionV1::FixedAccepted,
            SelectionDecisionV1::FixedOverBudget,
        ]
    );
    assert_eq!(plan.fixed_operations, 6);
}

#[test]
fn the_plan_is_a_pure_function_of_its_inputs() {
    let f = writes(1);
    let e = effect_keys(&reads(1));
    let inputs = [
        SelectionInputV1::Fixed {
            footprint: &f,
            operations: 1,
        },
        SelectionInputV1::Effect(&e),
    ];
    assert_eq!(plan(&inputs), plan(&inputs));
}
