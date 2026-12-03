// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Settlement of the selected effects of one Action batch, after evaluation
//! (ruling C021 rule 6; ruling C019 rule 4; the M1 and M2 split of the
//! reconciliation's "Oversized and non-fitting proposals").
//!
//! The selection pass has already decided every fixed operation and taken
//! their operations from the Tick's allowance. Each selected effect is then
//! evaluated against the frozen parent, and its derived footprint and patch
//! are settled here in ingress order:
//!
//! 1. the derived footprint must lie under the effect's declared keys, else
//!    it is refused outside the keys (C019 rule 4), never as a conflict;
//! 2. a patch that cannot fit under the limit even alone is terminal
//!    `BudgetExceeded` (M1);
//! 3. a patch that fits alone but not in what earlier accepted work left is
//!    `DeferredCapacity` (M2): pending, with no evaluation retained (ruling
//!    R15: its Tick commits, so it is refused stale when next considered);
//! 4. otherwise it commits and takes its operations from the allowance.

#![cfg_attr(
    not(any(test, feature = "trusted_runtime")),
    allow(
        dead_code,
        reason = "the effect pass runs only in the trusted runtime's Tick"
    )
)]

#[cfg(test)]
use super::selection::{SelectionDecisionV1, SelectionPlanV1};
use crate::edict_effects::{DeclaredEffectKeys, EffectKeyCoverageError};
use crate::Footprint;

/// What evaluation and derivation produced for one selected effect, as
/// settlement needs it.
#[derive(Debug)]
pub(super) enum EvaluatedEffectV1<'a> {
    /// A derived proposal: its footprint and its patch-operation count.
    Derived {
        /// The derived footprint (recorded reads, validation reads and
        /// proposal targets).
        footprint: &'a Footprint,
        /// The patch's operation count.
        operations: usize,
    },
    /// The program completed with a language failure: nothing to settle
    /// (the unit-test model; the Tick types its refusals before settlement).
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "constructed by the test model only")
    )]
    Failed,
}

/// The settlement of one selected effect.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EffectSettlementV1 {
    /// The patch commits.
    Committed,
    /// The program failed in the language; it is terminal and commits nothing.
    Failed,
    /// The derived footprint left the declared keys (C019 rule 4).
    RefusedOutsideKeys(EffectKeyCoverageError),
    /// The patch cannot fit under the limit even alone (M1): terminal.
    BudgetExceeded,
    /// The patch fits alone but not in what is left (M2): pending.
    DeferredCapacity,
}

/// The Tick's patch-operation allowance as the effect pass sees it: the
/// limit and the operations every accepted fixed operation and every earlier
/// committed effect have taken.
#[derive(Debug)]
pub(super) struct OperationAllowanceV1 {
    limit: usize,
    used: usize,
}

impl OperationAllowanceV1 {
    /// The allowance left after the selection pass accepted `used` fixed
    /// operations' patch operations (C021 rule 6: fixed operations first).
    pub(super) const fn after_fixed(limit: usize, used: usize) -> Self {
        Self { limit, used }
    }

    /// Settles one selected effect, in ingress order.
    pub(super) fn settle(
        &mut self,
        keys: &DeclaredEffectKeys,
        evaluated: &EvaluatedEffectV1<'_>,
    ) -> EffectSettlementV1 {
        let EvaluatedEffectV1::Derived {
            footprint,
            operations,
        } = evaluated
        else {
            return EffectSettlementV1::Failed;
        };
        if let Err(uncovered) = keys.check_coverage(footprint) {
            return EffectSettlementV1::RefusedOutsideKeys(uncovered);
        }
        if *operations > self.limit {
            return EffectSettlementV1::BudgetExceeded;
        }
        match self.used.checked_add(*operations) {
            Some(total) if total <= self.limit => {
                self.used = total;
                EffectSettlementV1::Committed
            }
            _ => EffectSettlementV1::DeferredCapacity,
        }
    }
}

/// What the effect pass decided for one effect of the batch (the unit-test
/// model of settlement's effect arm).
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EffectPassOutcomeV1 {
    /// Deferred under D3 by these earlier holdings; never evaluated.
    Deferred(Vec<u32>),
    /// Selected, evaluated, and settled.
    Settled(EffectSettlementV1),
}

/// The coordinator's effect pass, between the selection pass and
/// settlement: evaluates exactly the effects `plan` selected, in ingress
/// order, and settles each against what the accepted fixed operations left
/// of `operation_limit`. `evaluate` returns the derived footprint and
/// operation count, or `None` for a language failure. Deferred effects are
/// never evaluated.
#[cfg(test)]
pub(crate) fn effect_pass_v1(
    plan: &SelectionPlanV1,
    keys: &[(u32, &DeclaredEffectKeys)],
    operation_limit: usize,
    mut evaluate: impl FnMut(u32) -> Option<(Footprint, usize)>,
) -> Vec<(u32, EffectPassOutcomeV1)> {
    let mut allowance = OperationAllowanceV1::after_fixed(operation_limit, plan.fixed_operations);
    keys.iter()
        .filter_map(|(index, keys)| {
            let decision = plan.decisions.get(usize::try_from(*index).ok()?)?;
            let outcome = match decision {
                SelectionDecisionV1::EffectDeferred(blockers) => {
                    EffectPassOutcomeV1::Deferred(blockers.clone())
                }
                SelectionDecisionV1::EffectSelected => {
                    let settled = match evaluate(*index) {
                        Some((footprint, operations)) => allowance.settle(
                            keys,
                            &EvaluatedEffectV1::Derived {
                                footprint: &footprint,
                                operations,
                            },
                        ),
                        None => allowance.settle(keys, &EvaluatedEffectV1::Failed),
                    };
                    EffectPassOutcomeV1::Settled(settled)
                }
                _ => return None,
            };
            Some((*index, outcome))
        })
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "test code fails loudly"
)]
#[path = "effects_tests.rs"]
mod tests;
