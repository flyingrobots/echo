// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The reservation set of one Action batch's selection pass (ruling C021,
//! rules 1 to 3).
//!
//! The pass walks the batch in ingress order. An accepted `FixedOperation`
//! holds its actual footprint; a selected effect holds its declared keys.
//! A holding lasts until the Tick attempt ends, whatever later happens to its
//! holder, so nothing is ever released here. Fixed against fixed is decided
//! by `footprints_conflict`, unchanged; any comparison with an effect is key
//! interference, with the fixed footprint read as exact keys.

use crate::edict_effects::DeclaredEffectKeys;
use crate::Footprint;

/// One holding of the reservation set.
#[derive(Debug)]
enum Holding {
    /// An accepted fixed operation's actual footprint, with its exact keys
    /// computed only once an effect is compared with it.
    Fixed {
        footprint: Box<Footprint>,
        exact_keys: std::cell::OnceCell<DeclaredEffectKeys>,
    },
    /// A selected effect's declared keys.
    Effect(DeclaredEffectKeys),
}

/// The holdings of one selection pass, in the order they were taken.
#[derive(Debug, Default)]
pub(super) struct ReservationSetV1 {
    held: Vec<(u32, Holding)>,
    fixed_count: usize,
}

impl ReservationSetV1 {
    /// Number of fixed holdings: the cost a fixed candidate's comparison adds
    /// to `ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1`, as before C021 (rule 5).
    pub(super) fn fixed_count(&self) -> usize {
        self.fixed_count
    }

    /// Entry indices of the holdings a fixed candidate's actual footprint
    /// conflicts with, in the order they were taken.
    pub(super) fn fixed_blockers(&self, footprint: &Footprint) -> Vec<u32> {
        let mut exact: Option<DeclaredEffectKeys> = None;
        self.held
            .iter()
            .filter_map(|(index, holding)| {
                let conflicts = match holding {
                    Holding::Fixed {
                        footprint: held, ..
                    } => crate::engine_impl::footprints_conflict(footprint, held),
                    Holding::Effect(keys) => {
                        keys.interferes_with(exact.get_or_insert_with(|| {
                            DeclaredEffectKeys::exact_of_footprint(footprint)
                        }))
                    }
                };
                conflicts.then_some(*index)
            })
            .collect()
    }

    /// Entry indices of the holdings an effect's declared keys interfere
    /// with, in the order they were taken. A non-empty result defers the
    /// effect under D3 (C021 rule 2).
    pub(super) fn effect_blockers(&self, keys: &DeclaredEffectKeys) -> Vec<u32> {
        self.held
            .iter()
            .filter_map(|(index, holding)| {
                let interferes = match holding {
                    Holding::Fixed {
                        footprint,
                        exact_keys,
                    } => keys.interferes_with(
                        exact_keys
                            .get_or_init(|| DeclaredEffectKeys::exact_of_footprint(footprint)),
                    ),
                    Holding::Effect(held) => keys.interferes_with(held),
                };
                interferes.then_some(*index)
            })
            .collect()
    }

    /// Records an accepted fixed operation's holding.
    pub(super) fn hold_fixed(&mut self, index: u32, footprint: Footprint) {
        self.fixed_count += 1;
        self.held.push((
            index,
            Holding::Fixed {
                footprint: Box::new(footprint),
                exact_keys: std::cell::OnceCell::new(),
            },
        ));
    }

    /// Records a selected effect's holding.
    pub(super) fn hold_effect(&mut self, index: u32, keys: DeclaredEffectKeys) {
        self.held.push((index, Holding::Effect(keys)));
    }
}

/// One candidate of a selection pass, in ingress order.
#[derive(Debug)]
pub(crate) enum SelectionInputV1<'a> {
    /// A prepared fixed operation: its actual footprint and its patch
    /// operation count.
    Fixed {
        /// The actual footprint.
        footprint: &'a Footprint,
        /// The patch's operation count.
        operations: usize,
    },
    /// An effect, by its selected keys (C019 rule 3).
    Effect(&'a DeclaredEffectKeys),
    /// A candidate already decided without selection (obstructed, a bounded
    /// read's terminal result, a violator): it holds nothing.
    Decided,
}

/// What one selection pass decided for one candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectionDecisionV1 {
    /// A fixed operation that holds its footprint and applies.
    FixedAccepted,
    /// A fixed operation in conflict with these earlier holdings.
    FixedConflict(Vec<u32>),
    /// A fixed operation refused by the Tick's composition budgets.
    FixedOverBudget,
    /// An effect that holds its keys and is evaluated (C021 rule 2).
    EffectSelected,
    /// An effect deferred under D3 by these earlier holdings: pending,
    /// not evaluated.
    EffectDeferred(Vec<u32>),
    /// A candidate decided without selection.
    Decided,
}

/// The decisions of one selection pass and the patch operations its
/// accepted fixed operations take (C021 rule 6: fixed operations first).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SelectionPlanV1 {
    pub(crate) decisions: Vec<SelectionDecisionV1>,
    pub(crate) fixed_operations: usize,
}

/// The one selection pass of an Action batch (ruling C021), in ingress
/// order. Pure: the coordinator runs it to choose which effects to
/// evaluate, and settlement runs it again to decide, so both decide alike.
/// Fixed operations keep their pre-C021 budgets: the comparison cost is the
/// number of fixed holdings, then the blocker evidence, then the operation
/// limit for an unblocked candidate.
pub(crate) fn plan_v1(
    inputs: &[SelectionInputV1<'_>],
    comparison_limit: usize,
    blocker_limit: usize,
    operation_limit: usize,
) -> SelectionPlanV1 {
    let mut reservations = ReservationSetV1::default();
    let mut comparisons = 0_usize;
    let mut blocker_evidence = 0_usize;
    let mut fixed_operations = 0_usize;
    let mut decisions = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        // The caller bounds the batch far below `u32::MAX`.
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let decision = match input {
            SelectionInputV1::Decided => SelectionDecisionV1::Decided,
            SelectionInputV1::Effect(keys) => {
                let blockers = reservations.effect_blockers(keys);
                if blockers.is_empty() {
                    reservations.hold_effect(index, (*keys).clone());
                    SelectionDecisionV1::EffectSelected
                } else {
                    SelectionDecisionV1::EffectDeferred(blockers)
                }
            }
            SelectionInputV1::Fixed {
                footprint,
                operations,
            } => {
                let cost = reservations.fixed_count();
                let comparison_exceeded = comparisons
                    .checked_add(cost)
                    .is_none_or(|total| total > comparison_limit);
                let blockers = if comparison_exceeded {
                    Vec::new()
                } else {
                    comparisons += cost;
                    reservations.fixed_blockers(footprint)
                };
                let blocker_exceeded = blocker_evidence
                    .checked_add(blockers.len())
                    .is_none_or(|total| total > blocker_limit);
                let operation_exceeded = blockers.is_empty()
                    && fixed_operations
                        .checked_add(*operations)
                        .is_none_or(|total| total > operation_limit);
                if comparison_exceeded || blocker_exceeded || operation_exceeded {
                    SelectionDecisionV1::FixedOverBudget
                } else if blockers.is_empty() {
                    reservations.hold_fixed(index, (*footprint).clone());
                    fixed_operations += operations;
                    SelectionDecisionV1::FixedAccepted
                } else {
                    blocker_evidence += blockers.len();
                    SelectionDecisionV1::FixedConflict(blockers)
                }
            }
        };
        decisions.push(decision);
    }
    SelectionPlanV1 {
        decisions,
        fixed_operations,
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "test code fails loudly"
)]
#[path = "selection_tests.rs"]
mod tests;
