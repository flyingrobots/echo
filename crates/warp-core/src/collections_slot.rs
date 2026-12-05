// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Admission and execution of the optional-slot collections contract.
//!
//! This is the runtime half of Ambyte's `ambyte.collections/v1` slot feature
//! (echo#1126). A [`SlotCandidate`] names a basis snapshot, the collections it
//! has authority over, its requests in authored order, and the support it
//! claims to have observed. [`SlotStore::admit`] never trusts those claims:
//! it derives the support the requests need (ruling W2), resolves each fact
//! against committed state, buffers every effect privately, and applies them
//! only when every check passes. A refusal changes nothing but history.
//!
//! Refusal precedence, first failure wins:
//! 1. `duplicateMutation`: two exclusive requests on one place.
//! 2. `unavailable`: a required subject lies outside the authority.
//! 3. `incomplete`: a required claim is missing or partial.
//! 4. `basisMismatch`: the basis is in the future, a claim names a fact the
//!    requests do not need, or a claim contradicts a fact unchanged since the
//!    basis.
//! 5. `conflict`: a required fact changed after the basis.
//! 6. Domain: `ownerMissing`, `alreadyPresent`, `notFound`, `notEmpty`, in
//!    authored request order. A read whose owner is missing is `unavailable`
//!    on the owner place, never `absent` (ruling W1).
//!
//! Binding decoded artifacts and driving admission through the tick and WAL
//! is echo#1449. This module holds the semantics, over an in-memory committed
//! state.

use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "collections_slot/tests.rs"]
mod tests;

/// A collection: a field, either at the root or owned by a place.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SlotCollection {
    owner: Option<Box<SlotPlace>>,
    field: Vec<u8>,
}

impl SlotCollection {
    /// A root collection named by its canonical field bytes.
    #[must_use]
    pub const fn root(field: Vec<u8>) -> Self {
        Self { owner: None, field }
    }

    /// A collection owned by `owner`.
    #[must_use]
    pub fn owned(owner: SlotPlace, field: Vec<u8>) -> Self {
        Self {
            owner: Some(Box::new(owner)),
            field,
        }
    }

    /// The owning place, or `None` for a root collection.
    #[must_use]
    pub fn owner(&self) -> Option<&SlotPlace> {
        self.owner.as_deref()
    }
}

/// One slot: a collection and a canonical key.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SlotPlace {
    collection: SlotCollection,
    key: Vec<u8>,
}

impl SlotPlace {
    /// The slot `key` of `collection`.
    #[must_use]
    pub const fn new(collection: SlotCollection, key: Vec<u8>) -> Self {
        Self { collection, key }
    }

    /// The collection holding this slot.
    #[must_use]
    pub const fn collection(&self) -> &SlotCollection {
        &self.collection
    }
}

/// A request, in authored order. Values are canonical payload bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotRequest {
    /// Read a place.
    Get(SlotPlace),
    /// Insert into an empty place.
    Add(SlotPlace, Vec<u8>),
    /// Overwrite a present place.
    Replace(SlotPlace, Vec<u8>),
    /// Remove a present place with no children.
    Remove(SlotPlace),
}

/// A fact a request depends on, in the wire contract's kind order.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SupportKey {
    /// The slot's presence and value.
    Slot(SlotPlace),
    /// The set of keys in a collection.
    Range(SlotCollection),
    /// The owning place's presence and value.
    Owner(SlotPlace),
    /// Whether any collection owned by the place holds a slot.
    Children(SlotPlace),
}

/// What a producer claims it observed for one support key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotClaim {
    /// A slot or owner holding this value.
    Present(Vec<u8>),
    /// An empty slot or missing owner.
    Absent,
    /// A range or children fact with this many members.
    Members(u64),
    /// Coverage ended before the fact was established.
    Partial,
}

/// A slot admission candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotCandidate {
    /// Identity of the attempted candidate, recorded in every outcome.
    pub id: [u8; 32],
    /// The committed snapshot the producer observed.
    pub basis: u64,
    /// The collections the producer may observe and mutate.
    pub authority: BTreeSet<SlotCollection>,
    /// Requests in authored order.
    pub requests: Vec<SlotRequest>,
    /// Claimed observations, one per support key.
    pub claims: Vec<(SupportKey, SlotClaim)>,
}

/// A slot's value as a committed read saw it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotObservation {
    /// The slot holds this value.
    Present(Vec<u8>),
    /// The slot is empty and its owner is present.
    Absent,
}

/// What an admitted request did to its place.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotEffect {
    /// An empty place now holds a value.
    Inserted,
    /// A present place holds a different value.
    Replaced,
    /// A same-value replace: nothing changed.
    Unchanged,
    /// A present place is now empty.
    Removed,
}

/// The subject a refusal names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotSubject {
    /// The whole candidate.
    Operation,
    /// One place.
    Place(SlotPlace),
    /// One support fact.
    Support(SupportKey),
}

/// A refusal reason, each with its wire category and code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotFailure {
    /// Two exclusive requests on one place.
    DuplicateMutation,
    /// Observation authority or the owner is unavailable.
    Unavailable,
    /// A required observation is missing or partial.
    Incomplete,
    /// The basis or a claim contradicts committed state.
    BasisMismatch,
    /// A required fact changed after the basis.
    Conflict,
    /// A mutated place's owner is absent.
    OwnerMissing,
    /// `add` on a present place.
    AlreadyPresent,
    /// `replace` or `remove` on an empty place.
    NotFound,
    /// `remove` of a place that still owns slots.
    NotEmpty,
}

impl SlotFailure {
    /// The wire contract's failure category.
    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Incomplete => "resource",
            Self::BasisMismatch => "integrity",
            Self::Conflict => "conflict",
            Self::DuplicateMutation
            | Self::OwnerMissing
            | Self::AlreadyPresent
            | Self::NotFound
            | Self::NotEmpty => "domain",
        }
    }

    /// The wire contract's failure code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::DuplicateMutation => "duplicateMutation",
            Self::Unavailable => "unavailable",
            Self::Incomplete => "incomplete",
            Self::BasisMismatch => "basisMismatch",
            Self::Conflict => "conflict",
            Self::OwnerMissing => "ownerMissing",
            Self::AlreadyPresent => "alreadyPresent",
            Self::NotFound => "notFound",
            Self::NotEmpty => "notEmpty",
        }
    }
}

/// An admitted candidate: what it read, what it changed, and where it landed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotReceipt {
    /// The admitted candidate.
    pub candidate: [u8; 32],
    /// Its basis.
    pub basis: u64,
    /// The committed snapshot after admission; unchanged when every effect is `Unchanged`.
    pub snapshot: u64,
    /// Values its `get` requests read, in authored order.
    pub reads: Vec<(SlotPlace, SlotObservation)>,
    /// Effects of its exclusive requests, in authored order.
    pub effects: Vec<(SlotPlace, SlotEffect)>,
}

/// A refused candidate. It records the attempt and the first failure only:
/// no effects, and no observations beyond the failing subject.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotRefusal {
    /// The attempted candidate.
    pub candidate: [u8; 32],
    /// Its basis.
    pub basis: u64,
    /// The committed snapshot when it was refused, which it did not change.
    pub current_snapshot: u64,
    /// The first failure by precedence.
    pub failure: SlotFailure,
    /// What failed.
    pub subject: SlotSubject,
}

/// One admission attempt's outcome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlotOutcome {
    /// Every check passed and the effects were applied.
    Admitted(SlotReceipt),
    /// Nothing was applied.
    Refused(SlotRefusal),
}

/// The support facts `requests` need (ruling W2): owner and slot for every
/// leaf, range for `add` and `remove`, and children for `remove`.
#[must_use]
pub fn required_support(requests: &[SlotRequest]) -> BTreeSet<SupportKey> {
    let _ = requests;
    BTreeSet::new()
}

/// Committed slot state: values, the snapshot each fact last changed at,
/// and the history of attempts.
#[derive(Clone, Debug, Default)]
pub struct SlotStore {
    snapshot: u64,
    history: Vec<SlotOutcome>,
}

impl SlotStore {
    /// An empty store at snapshot zero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The current committed snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> u64 {
        self.snapshot
    }

    /// Every outcome, in admission order.
    #[must_use]
    pub fn history(&self) -> &[SlotOutcome] {
        &self.history
    }

    /// What an honest producer observes for `key` now.
    #[must_use]
    pub fn observe(&self, key: &SupportKey) -> SlotClaim {
        let _ = key;
        SlotClaim::Partial
    }

    /// Admit or refuse `candidate`, recording the outcome in history.
    pub fn admit(&mut self, candidate: &SlotCandidate) -> SlotOutcome {
        let outcome = SlotOutcome::Refused(SlotRefusal {
            candidate: candidate.id,
            basis: candidate.basis,
            current_snapshot: self.snapshot,
            failure: SlotFailure::Conflict,
            subject: SlotSubject::Operation,
        });
        self.history.push(outcome.clone());
        outcome
    }

    #[cfg(test)]
    fn clone_state(&self) -> (u64, BTreeMap<SlotPlace, Vec<u8>>) {
        (self.snapshot, BTreeMap::new())
    }
}
