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

pub mod binding;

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
    /// The snapshot counter cannot advance past its bound.
    ModelBound,
}

impl SlotFailure {
    /// The wire contract's failure category.
    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Incomplete | Self::ModelBound => "resource",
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
            Self::ModelBound => "modelBound",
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
    let mut keys = BTreeSet::new();
    for request in requests {
        let place = request.place();
        if let Some(owner) = place.collection.owner() {
            keys.insert(SupportKey::Owner(owner.clone()));
        }
        keys.insert(SupportKey::Slot(place.clone()));
        if matches!(request, SlotRequest::Add(..) | SlotRequest::Remove(_)) {
            keys.insert(SupportKey::Range(place.collection.clone()));
        }
        if let SlotRequest::Remove(place) = request {
            keys.insert(SupportKey::Children(place.clone()));
        }
    }
    keys
}

impl SlotRequest {
    /// The place the request names.
    #[must_use]
    pub const fn place(&self) -> &SlotPlace {
        match self {
            Self::Get(place)
            | Self::Add(place, _)
            | Self::Replace(place, _)
            | Self::Remove(place) => place,
        }
    }
}

impl SupportKey {
    /// The collection whose authority observing this fact needs.
    fn authority_subject(&self) -> &SlotCollection {
        match self {
            Self::Slot(place) | Self::Owner(place) | Self::Children(place) => &place.collection,
            Self::Range(collection) => collection,
        }
    }
}

/// Committed slot state: values, the snapshot each fact last changed at,
/// and the history of attempts.
///
/// A fact never changed has version zero, so every basis sees it.
#[derive(Clone, Debug, Default)]
pub struct SlotStore {
    snapshot: u64,
    values: BTreeMap<SlotPlace, Vec<u8>>,
    slot_changed: BTreeMap<SlotPlace, u64>,
    range_changed: BTreeMap<SlotCollection, u64>,
    children_changed: BTreeMap<SlotPlace, u64>,
    history: Vec<SlotOutcome>,
}

/// A refusal before it is recorded.
type Refusal = (SlotFailure, SlotSubject);

/// A candidate's private buffer: `None` marks a buffered removal.
type Overlay = BTreeMap<SlotPlace, Option<Vec<u8>>>;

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
        match key {
            SupportKey::Slot(place) | SupportKey::Owner(place) => self
                .values
                .get(place)
                .map_or(SlotClaim::Absent, |value| SlotClaim::Present(value.clone())),
            SupportKey::Range(collection) => SlotClaim::Members(count(
                self.values
                    .keys()
                    .filter(|place| &place.collection == collection),
            )),
            SupportKey::Children(owner) => SlotClaim::Members(count(
                self.values
                    .keys()
                    .filter(|place| place.collection.owner() == Some(owner)),
            )),
        }
    }

    /// The snapshot at which `key` last changed.
    fn version(&self, key: &SupportKey) -> u64 {
        let version = match key {
            SupportKey::Slot(place) | SupportKey::Owner(place) => self.slot_changed.get(place),
            SupportKey::Range(collection) => self.range_changed.get(collection),
            SupportKey::Children(owner) => self.children_changed.get(owner),
        };
        version.copied().unwrap_or(0)
    }

    /// Admit or refuse `candidate`, recording the outcome in history.
    pub fn admit(&mut self, candidate: &SlotCandidate) -> SlotOutcome {
        let outcome = match self.judge(candidate) {
            Ok((reads, effects, overlay)) => {
                SlotOutcome::Admitted(self.apply(candidate, reads, effects, overlay))
            }
            Err((failure, subject)) => SlotOutcome::Refused(SlotRefusal {
                candidate: candidate.id,
                basis: candidate.basis,
                current_snapshot: self.snapshot,
                failure,
                subject,
            }),
        };
        self.history.push(outcome.clone());
        outcome
    }

    /// Every check, in precedence order, without changing committed state.
    #[allow(clippy::type_complexity, reason = "private result of one judgment")]
    fn judge(
        &self,
        candidate: &SlotCandidate,
    ) -> Result<
        (
            Vec<(SlotPlace, SlotObservation)>,
            Vec<(SlotPlace, SlotEffect)>,
            Overlay,
        ),
        Refusal,
    > {
        let mut exclusive = BTreeSet::new();
        for request in &candidate.requests {
            if !matches!(request, SlotRequest::Get(_)) && !exclusive.insert(request.place()) {
                return Err((
                    SlotFailure::DuplicateMutation,
                    SlotSubject::Place(request.place().clone()),
                ));
            }
        }
        let required = required_support(&candidate.requests);
        if let Some(key) = required
            .iter()
            .find(|key| !candidate.authority.contains(key.authority_subject()))
        {
            return Err((SlotFailure::Unavailable, SlotSubject::Support(key.clone())));
        }
        let claims = Self::claims(candidate, &required)?;
        if candidate.basis > self.snapshot {
            return Err((SlotFailure::BasisMismatch, SlotSubject::Operation));
        }
        // A fact unchanged since the basis must read exactly as claimed: the
        // producer's claim is checked, never used in place of the read.
        for key in &required {
            if self.version(key) <= candidate.basis
                && claims.get(key).copied() != Some(&self.observe(key))
            {
                return Err((
                    SlotFailure::BasisMismatch,
                    SlotSubject::Support(key.clone()),
                ));
            }
        }
        if let Some(key) = required
            .iter()
            .find(|key| self.version(key) > candidate.basis)
        {
            return Err((SlotFailure::Conflict, SlotSubject::Support(key.clone())));
        }
        let judged = self.execute(&candidate.requests)?;
        if !judged.2.is_empty() && self.snapshot == u64::MAX {
            return Err((SlotFailure::ModelBound, SlotSubject::Operation));
        }
        Ok(judged)
    }

    /// The claims, one per required key, none extra and none partial.
    ///
    /// A missing or partial required claim refuses `incomplete` before an
    /// extra or duplicate claim refuses `basisMismatch` (#1126's order).
    fn claims<'a>(
        candidate: &'a SlotCandidate,
        required: &BTreeSet<SupportKey>,
    ) -> Result<BTreeMap<&'a SupportKey, &'a SlotClaim>, Refusal> {
        let mut claims = BTreeMap::new();
        let mut malformed = false;
        for (key, claim) in &candidate.claims {
            if !required.contains(key) || claims.contains_key(key) {
                malformed = true;
            } else {
                claims.insert(key, claim);
            }
        }
        if let Some(key) = required
            .iter()
            .find(|key| !matches!(claims.get(key), Some(claim) if **claim != SlotClaim::Partial))
        {
            return Err((SlotFailure::Incomplete, SlotSubject::Support(key.clone())));
        }
        if malformed {
            return Err((SlotFailure::BasisMismatch, SlotSubject::Operation));
        }
        Ok(claims)
    }

    /// The value of `place` with the candidate's buffered effects applied.
    fn current<'a>(&'a self, overlay: &'a Overlay, place: &SlotPlace) -> Option<&'a Vec<u8>> {
        match overlay.get(place) {
            Some(buffered) => buffered.as_ref(),
            None => self.values.get(place),
        }
    }

    fn has_children(&self, overlay: &Overlay, owner: &SlotPlace) -> bool {
        let owned = |place: &&SlotPlace| place.collection.owner() == Some(owner);
        self.values
            .keys()
            .chain(overlay.keys())
            .filter(owned)
            .any(|place| self.current(overlay, place).is_some())
    }

    /// Domain checks in authored order, buffering effects privately.
    #[allow(clippy::type_complexity, reason = "private result of one judgment")]
    fn execute(
        &self,
        requests: &[SlotRequest],
    ) -> Result<
        (
            Vec<(SlotPlace, SlotObservation)>,
            Vec<(SlotPlace, SlotEffect)>,
            Overlay,
        ),
        Refusal,
    > {
        let mut overlay = Overlay::new();
        let mut reads = Vec::new();
        let mut effects = Vec::new();
        for request in requests {
            let place = request.place();
            let owner_missing = place
                .collection
                .owner()
                .filter(|owner| self.current(&overlay, owner).is_none());
            let refuse = |failure| Err((failure, SlotSubject::Place(place.clone())));
            if let SlotRequest::Get(_) = request {
                if let Some(owner) = owner_missing {
                    return Err((SlotFailure::Unavailable, SlotSubject::Place(owner.clone())));
                }
                let observation = self
                    .current(&overlay, place)
                    .map_or(SlotObservation::Absent, |value| {
                        SlotObservation::Present(value.clone())
                    });
                reads.push((place.clone(), observation));
                continue;
            }
            if owner_missing.is_some() {
                return refuse(SlotFailure::OwnerMissing);
            }
            let present = self.current(&overlay, place);
            let (effect, buffered) = match (request, present) {
                (SlotRequest::Add(..), Some(_)) => return refuse(SlotFailure::AlreadyPresent),
                (SlotRequest::Add(_, value), None) => (SlotEffect::Inserted, Some(value.clone())),
                (SlotRequest::Replace(..) | SlotRequest::Remove(_), None) => {
                    return refuse(SlotFailure::NotFound)
                }
                (SlotRequest::Replace(_, value), Some(old)) if value == old => {
                    (SlotEffect::Unchanged, Some(value.clone()))
                }
                (SlotRequest::Replace(_, value), Some(_)) => {
                    (SlotEffect::Replaced, Some(value.clone()))
                }
                (SlotRequest::Remove(_), Some(_)) if self.has_children(&overlay, place) => {
                    return refuse(SlotFailure::NotEmpty)
                }
                (SlotRequest::Remove(_) | SlotRequest::Get(_), Some(_)) => {
                    (SlotEffect::Removed, None)
                }
                (SlotRequest::Get(_), None) => (SlotEffect::Unchanged, None),
            };
            effects.push((place.clone(), effect));
            if effect != SlotEffect::Unchanged {
                overlay.insert(place.clone(), buffered);
            }
        }
        Ok((reads, effects, overlay))
    }

    /// Apply a judged candidate's buffer and bump every fact it changed.
    fn apply(
        &mut self,
        candidate: &SlotCandidate,
        reads: Vec<(SlotPlace, SlotObservation)>,
        effects: Vec<(SlotPlace, SlotEffect)>,
        overlay: Overlay,
    ) -> SlotReceipt {
        if !overlay.is_empty() {
            // `judge` refused a change at `u64::MAX`, so this cannot wrap.
            self.snapshot = self.snapshot.saturating_add(1);
            let version = self.snapshot;
            for (place, effect) in &effects {
                if *effect == SlotEffect::Unchanged {
                    continue;
                }
                self.slot_changed.insert(place.clone(), version);
                if matches!(effect, SlotEffect::Inserted | SlotEffect::Removed) {
                    self.range_changed.insert(place.collection.clone(), version);
                    if let Some(owner) = place.collection.owner() {
                        self.children_changed.insert(owner.clone(), version);
                    }
                }
            }
            for (place, buffered) in overlay {
                match buffered {
                    Some(value) => self.values.insert(place, value),
                    None => self.values.remove(&place),
                };
            }
        }
        SlotReceipt {
            candidate: candidate.id,
            basis: candidate.basis,
            snapshot: self.snapshot,
            reads,
            effects,
        }
    }

    #[cfg(test)]
    fn set_snapshot_for_test(&mut self, snapshot: u64) {
        self.snapshot = snapshot;
    }

    #[cfg(test)]
    #[allow(clippy::type_complexity, reason = "test-only state comparison")]
    fn clone_state(
        &self,
    ) -> (
        u64,
        BTreeMap<SlotPlace, Vec<u8>>,
        BTreeMap<SlotPlace, u64>,
        BTreeMap<SlotCollection, u64>,
        BTreeMap<SlotPlace, u64>,
    ) {
        (
            self.snapshot,
            self.values.clone(),
            self.slot_changed.clone(),
            self.range_changed.clone(),
            self.children_changed.clone(),
        )
    }
}

fn count<T>(items: impl Iterator<Item = T>) -> u64 {
    u64::try_from(items.count()).unwrap_or(u64::MAX)
}
