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
//!    `DeferredCapacity` (M2): pending, with its observation retained;
//! 4. otherwise it commits and takes its operations from the allowance.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the effect pass reaches the Tick with effect candidates (flyingrobots/echo#1258)"
    )
)]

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
    /// The program completed with a language failure: nothing to settle.
    Failed,
}

/// The settlement of one selected effect.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum EffectSettlementV1 {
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

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "test code fails loudly"
)]
#[path = "effects_tests.rs"]
mod tests;
