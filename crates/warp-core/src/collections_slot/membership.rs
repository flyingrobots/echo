// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Fixed-basis validation of one membership proposal.

use super::{
    count, Refusal, SlotCandidate, SlotCollection, SlotEffect, SlotFailure, SlotObservation,
    SlotPlace, SlotRequest, SlotState, SlotStore, SlotSubject,
};
use std::collections::{BTreeMap, BTreeSet};

/// A refusal of the whole proposal. No partial plan escapes.
#[derive(Debug, Eq, PartialEq)]
pub enum MembershipError {
    /// A support, presence or domain check failed.
    Slot(SlotFailure, SlotSubject),
    /// Final cardinality exceeds the host limit.
    Capacity(SlotCollection),
    /// A new member would lose its owner.
    OwnerSurvival(SlotPlace),
}

impl From<Refusal> for MembershipError {
    fn from((failure, subject): Refusal) -> Self {
        Self::Slot(failure, subject)
    }
}

/// A cardinality obligation for a collection whose membership changes.
#[derive(Debug, Eq, PartialEq)]
pub struct Aggregate {
    /// The affected collection.
    pub collection: SlotCollection,
    /// Membership at the checked basis.
    pub before: u64,
    /// Departures from that basis.
    pub removed: u64,
    /// New places.
    pub added: u64,
    /// Final membership.
    pub after: u64,
    /// Host-supplied upper bound.
    pub capacity: u64,
}

/// Evidence of successful validation. This grants no authority to commit.
#[derive(Debug, Eq, PartialEq)]
pub struct MembershipPlan {
    /// The checked candidate identity.
    pub candidate: [u8; 32],
    /// The snapshot checked by the validator.
    pub snapshot: u64,
    /// Snapshot observations in authored order.
    pub reads: Vec<(SlotPlace, SlotObservation)>,
    /// Exclusive writes in canonical order, including same-value replacements.
    pub effects: Vec<(SlotPlace, SlotEffect)>,
    /// One final count per collection with an add or removal.
    pub aggregates: Vec<Aggregate>,
}

// Within one bound namespace and root, compare the owner path prefix first,
// then field and key. Binding already encoded each component canonically.
type CollectionKey<'a> = (Vec<(&'a [u8], &'a [u8])>, &'a [u8]);

fn collection_key(collection: &SlotCollection) -> CollectionKey<'_> {
    let mut path = Vec::new();
    let mut owner = collection.owner();
    while let Some(place) = owner {
        path.push((place.collection.field.as_slice(), place.key.as_slice()));
        owner = place.collection.owner();
    }
    path.reverse();
    (path, &collection.field)
}

impl<S: SlotState> SlotStore<S> {
    /// Validate all bound point requests of a membership operation together.
    ///
    /// Supply flattened requests from one binding and the independent host
    /// capacity for every accessed collection. Payloads are opaque values.
    /// Only the bound place supplies a key or an ownership path.
    ///
    /// # Errors
    /// Refuses invalid support, missing owners or limits, competing writes,
    /// domain violations, lost owners and overfull destinations atomically.
    pub fn validate_membership(
        &self,
        candidate: &SlotCandidate,
        capacities: &BTreeMap<SlotCollection, u64>,
    ) -> Result<MembershipPlan, MembershipError> {
        Self::check_depth(candidate)?;
        let mut mutations: Vec<_> = candidate
            .requests
            .iter()
            .filter(|r| !matches!(r, SlotRequest::Get(_)))
            .collect();
        mutations.sort_by_cached_key(|r| (collection_key(&r.place().collection), &r.place().key));
        for pair in mutations.windows(2) {
            if let [a, b] = pair {
                if a.place() == b.place() {
                    return Err((
                        SlotFailure::DuplicateMutation,
                        SlotSubject::Place(a.place().clone()),
                    )
                        .into());
                }
            }
        }
        self.check_support(candidate)?;
        // A missing owner obstructs both reads and writes. Choose its
        // canonical place independently of authored request order.
        if let Some(owner) = candidate
            .requests
            .iter()
            .filter_map(|request| request.place().collection.owner())
            .filter(|owner| self.state.value(owner).is_none())
            .min_by_key(|owner| (collection_key(&owner.collection), &owner.key))
        {
            return Err((SlotFailure::Unavailable, SlotSubject::Place(owner.clone())).into());
        }
        let mut reads = Vec::new();
        for request in &candidate.requests {
            let place = request.place();
            if !capacities.contains_key(&place.collection) {
                return Err((SlotFailure::Unavailable, SlotSubject::Place(place.clone())).into());
            }
            if matches!(request, SlotRequest::Get(_)) {
                reads.push((
                    place.clone(),
                    self.state
                        .value(place)
                        .map_or(SlotObservation::Absent, SlotObservation::Present),
                ));
            }
        }
        let mut effects = Vec::with_capacity(mutations.len());
        let mut removed = BTreeSet::new();
        let mut counts = BTreeMap::new();
        for request in mutations {
            let place = request.place();
            let current = self.state.value(place);
            if let Some(effect) = request.checked_effect(current.as_deref(), || {
                !self.state.children(place).is_empty()
            })? {
                effects.push((place.clone(), effect));
            }
            if matches!(request, SlotRequest::Replace(..)) {
                continue;
            }
            let collection = place.collection();
            let (_, adds, removes) = counts
                .entry(collection_key(collection))
                .or_insert((collection, 0u64, 0u64));
            if matches!(request, SlotRequest::Remove(_)) {
                removed.insert(place);
                *removes += 1;
            } else {
                *adds += 1;
            }
        }
        for (place, effect) in &effects {
            if *effect == SlotEffect::Inserted
                && place
                    .collection
                    .owner()
                    .is_some_and(|p| removed.contains(p))
            {
                return Err(MembershipError::OwnerSurvival(place.clone()));
            }
        }
        let mut aggregates = Vec::new();
        for (collection, added, removed) in counts.into_values() {
            let before = count(self.state.members(collection).iter());
            let after = before
                .checked_sub(removed)
                .and_then(|n| n.checked_add(added))
                .ok_or((SlotFailure::ModelBound, SlotSubject::Operation))?;
            let capacity = capacities
                .get(collection)
                .copied()
                .ok_or((SlotFailure::Unavailable, SlotSubject::Operation))?;
            if after > capacity {
                return Err(MembershipError::Capacity(collection.clone()));
            }
            aggregates.push(Aggregate {
                collection: collection.clone(),
                before,
                added,
                removed,
                after,
                capacity,
            });
        }
        Ok(MembershipPlan {
            candidate: candidate.id,
            snapshot: self.snapshot(),
            reads,
            effects,
            aggregates,
        })
    }
}
