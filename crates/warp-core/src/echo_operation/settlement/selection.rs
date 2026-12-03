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
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "effect selection reaches the Tick in flyingrobots/echo#1250"
        )
    )]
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
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "effect selection reaches the Tick in flyingrobots/echo#1250"
        )
    )]
    pub(super) fn hold_effect(&mut self, index: u32, keys: DeclaredEffectKeys) {
        self.held.push((index, Holding::Effect(keys)));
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
