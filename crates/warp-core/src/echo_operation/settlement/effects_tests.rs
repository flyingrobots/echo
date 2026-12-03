// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! C021 rule 6 and C019 rule 4 at the effect settlement pass: coverage, M1,
//! M2 and fixed operations taking capacity first.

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

fn derived(footprint: &Footprint, operations: usize) -> EvaluatedEffectV1<'_> {
    EvaluatedEffectV1::Derived {
        footprint,
        operations,
    }
}

#[test]
fn a_covered_effect_that_fits_commits_and_takes_its_operations() {
    let keys = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let mut allowance = OperationAllowanceV1::after_fixed(4, 1);
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 3)),
        EffectSettlementV1::Committed
    );
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 1)),
        EffectSettlementV1::DeferredCapacity,
        "the first effect used what the fixed operation left"
    );
}

#[test]
fn a_footprint_outside_the_keys_is_refused_not_deferred() {
    let keys = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let mut allowance = OperationAllowanceV1::after_fixed(4, 4);
    assert!(matches!(
        allowance.settle(&keys, &derived(&writes(2), 1)),
        EffectSettlementV1::RefusedOutsideKeys(EffectKeyCoverageError::Uncovered { .. })
    ));
}

#[test]
fn a_patch_over_the_limit_alone_is_m1_whatever_is_left() {
    let keys = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let mut allowance = OperationAllowanceV1::after_fixed(4, 0);
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 5)),
        EffectSettlementV1::BudgetExceeded
    );
}

#[test]
fn a_patch_that_fits_alone_but_not_in_what_fixed_operations_left_is_m2() {
    let keys = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let mut allowance = OperationAllowanceV1::after_fixed(4, 3);
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 2)),
        EffectSettlementV1::DeferredCapacity
    );
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 1)),
        EffectSettlementV1::Committed,
        "a deferred effect takes nothing from the allowance"
    );
}

#[test]
fn a_language_failure_settles_nothing_and_takes_nothing() {
    let keys = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let mut allowance = OperationAllowanceV1::after_fixed(1, 0);
    assert_eq!(
        allowance.settle(&keys, &EvaluatedEffectV1::Failed),
        EffectSettlementV1::Failed
    );
    assert_eq!(
        allowance.settle(&keys, &derived(&writes(1), 1)),
        EffectSettlementV1::Committed
    );
}

#[test]
fn the_effect_pass_evaluates_only_selected_effects_after_fixed_capacity() {
    use super::super::selection::{plan_v1, SelectionInputV1};
    let fixed = writes(1);
    let blocked = DeclaredEffectKeys::exact_of_footprint(&writes(1));
    let fits = DeclaredEffectKeys::exact_of_footprint(&writes(2));
    let too_big = DeclaredEffectKeys::exact_of_footprint(&writes(3));
    let failing = DeclaredEffectKeys::exact_of_footprint(&writes(4));
    let inputs = [
        SelectionInputV1::Fixed {
            footprint: &fixed,
            operations: 2,
        },
        SelectionInputV1::Effect(&blocked),
        SelectionInputV1::Effect(&fits),
        SelectionInputV1::Effect(&too_big),
        SelectionInputV1::Effect(&failing),
    ];
    let plan = plan_v1(&inputs, 1_024, 1_024, 4);
    let keys = [(1, &blocked), (2, &fits), (3, &too_big), (4, &failing)];
    let mut evaluated = Vec::new();
    let outcomes = effect_pass_v1(&plan, &keys, 4, |index| {
        evaluated.push(index);
        match index {
            2 => Some((writes(2), 2)),
            3 => Some((writes(3), 1)),
            _ => None,
        }
    });
    assert_eq!(evaluated, vec![2, 3, 4]);
    assert_eq!(
        outcomes,
        vec![
            (1, EffectPassOutcomeV1::Deferred(vec![0])),
            (
                2,
                EffectPassOutcomeV1::Settled(EffectSettlementV1::Committed)
            ),
            (
                3,
                EffectPassOutcomeV1::Settled(EffectSettlementV1::DeferredCapacity)
            ),
            (4, EffectPassOutcomeV1::Settled(EffectSettlementV1::Failed)),
        ]
    );
}
