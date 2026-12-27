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
//! Refusal precedence, first failure wins. Before any of it, a place whose
//! owner chain is deeper than [`MAX_OWNER_DEPTH`] refuses `modelBound`, so
//! no check recurses over a hostile chain:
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
//! [`binding::SlotBinding`] binds decoded artifacts. Under `trusted_runtime`,
//! the host stages the graph changes and publishes them after WAL commit.
//! The kernel operates over a committed-state port
//! ([`SlotState`]): [`MemoryState`] is the reference, and [`graph::GraphState`]
//! keeps the state in an Echo graph (echo#1677).

use std::collections::{BTreeMap, BTreeSet};

/// The deepest owner chain the kernel admits. A deeper place refuses
/// `modelBound` before any other check, in every state implementation.
pub const MAX_OWNER_DEPTH: usize = 64;

pub mod binding;
pub mod graph;
pub mod membership;
pub mod traversal;

#[cfg(test)]
#[path = "collections_slot/graph_tests.rs"]
mod graph_tests;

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

    /// The number of owners above this collection, counted without recursion.
    #[must_use]
    pub fn depth(&self) -> usize {
        let mut depth = 0;
        let mut owner = self.owner();
        while let Some(place) = owner {
            depth += 1;
            owner = place.collection.owner();
        }
        depth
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
    /// A model bound holds: the snapshot counter cannot advance past its
    /// bound, or a place's owner chain is deeper than [`MAX_OWNER_DEPTH`].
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
    // Reads have no write effect. The caller selects a snapshot or a private
    // overlay and probes children only when removing a present slot.
    fn checked_effect(
        &self,
        current: Option<&[u8]>,
        has_children: impl FnOnce() -> bool,
    ) -> Result<Option<SlotEffect>, Refusal> {
        let refuse = |failure| (failure, SlotSubject::Place(self.place().clone()));
        let effect = match (self, current) {
            (Self::Get(_), _) => return Ok(None),
            (Self::Add(..), Some(_)) => return Err(refuse(SlotFailure::AlreadyPresent)),
            (Self::Add(..), None) => SlotEffect::Inserted,
            (Self::Replace(..) | Self::Remove(_), None) => {
                return Err(refuse(SlotFailure::NotFound))
            }
            (Self::Replace(_, value), Some(old)) if value == old => SlotEffect::Unchanged,
            (Self::Replace(..), Some(_)) => SlotEffect::Replaced,
            (Self::Remove(_), Some(_)) if has_children() => {
                return Err(refuse(SlotFailure::NotEmpty))
            }
            (Self::Remove(_), Some(_)) => SlotEffect::Removed,
        };
        Ok(Some(effect))
    }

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
    pub(crate) fn authority_subject(&self) -> &SlotCollection {
        match self {
            Self::Slot(place) | Self::Owner(place) | Self::Children(place) => &place.collection,
            Self::Range(collection) => collection,
        }
    }
}

/// One admitted candidate's changes to committed state, applied together.
///
/// Every fact in `slots`, `ranges` and `children` changes at `snapshot`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotCommit {
    /// The snapshot this commit creates.
    pub snapshot: u64,
    /// Each changed place and its new value; `None` removes it.
    pub values: Vec<(SlotPlace, Option<Vec<u8>>)>,
    /// Places whose slot fact changed.
    pub slots: Vec<SlotPlace>,
    /// Collections whose key range changed.
    pub ranges: Vec<SlotCollection>,
    /// Owners whose children changed.
    pub children: Vec<SlotPlace>,
}

/// The committed-state port of the slot kernel (echo#1677).
///
/// The kernel reads and commits only through this port, so the same
/// admission runs over [`MemoryState`] and over Echo graph state.
pub trait SlotState {
    /// The current committed snapshot.
    fn snapshot(&self) -> u64;
    /// The value at `place`, if present.
    fn value(&self, place: &SlotPlace) -> Option<Vec<u8>>;
    /// The snapshot at which `key` last changed; zero if it never did.
    fn version(&self, key: &SupportKey) -> u64;
    /// The present places of `collection`.
    fn members(&self, collection: &SlotCollection) -> Vec<SlotPlace>;
    /// The present places whose owner is `owner`.
    fn children(&self, owner: &SlotPlace) -> Vec<SlotPlace>;
    /// Apply one commit.
    fn commit(&mut self, commit: &SlotCommit);
}

/// The in-memory reference state: values and the snapshot each fact last
/// changed at. A fact never changed has version zero, so every basis sees it.
#[derive(Clone, Debug, Default)]
pub struct MemoryState {
    snapshot: u64,
    values: BTreeMap<SlotPlace, Vec<u8>>,
    slot_changed: BTreeMap<SlotPlace, u64>,
    range_changed: BTreeMap<SlotCollection, u64>,
    children_changed: BTreeMap<SlotPlace, u64>,
}

impl SlotState for MemoryState {
    fn snapshot(&self) -> u64 {
        self.snapshot
    }

    fn value(&self, place: &SlotPlace) -> Option<Vec<u8>> {
        self.values.get(place).cloned()
    }

    fn version(&self, key: &SupportKey) -> u64 {
        let version = match key {
            SupportKey::Slot(place) | SupportKey::Owner(place) => self.slot_changed.get(place),
            SupportKey::Range(collection) => self.range_changed.get(collection),
            SupportKey::Children(owner) => self.children_changed.get(owner),
        };
        version.copied().unwrap_or(0)
    }

    fn members(&self, collection: &SlotCollection) -> Vec<SlotPlace> {
        self.values
            .keys()
            .filter(|place| &place.collection == collection)
            .cloned()
            .collect()
    }

    fn children(&self, owner: &SlotPlace) -> Vec<SlotPlace> {
        self.values
            .keys()
            .filter(|place| place.collection.owner() == Some(owner))
            .cloned()
            .collect()
    }

    fn commit(&mut self, commit: &SlotCommit) {
        self.snapshot = commit.snapshot;
        for place in &commit.slots {
            self.slot_changed.insert(place.clone(), commit.snapshot);
        }
        for collection in &commit.ranges {
            self.range_changed
                .insert(collection.clone(), commit.snapshot);
        }
        for owner in &commit.children {
            self.children_changed.insert(owner.clone(), commit.snapshot);
        }
        for (place, value) in &commit.values {
            match value {
                Some(value) => self.values.insert(place.clone(), value.clone()),
                None => self.values.remove(place),
            };
        }
    }
}

/// The slot kernel over committed state `S`, with the history of attempts.
#[derive(Clone, Debug, Default)]
pub struct SlotStore<S = MemoryState> {
    state: S,
    history: Vec<SlotOutcome>,
    #[cfg(test)]
    buffered_bytes: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
}

/// A refusal before it is recorded.
type Refusal = (SlotFailure, SlotSubject);

/// A candidate's private buffer: `None` marks a buffered removal.
type Overlay = BTreeMap<SlotPlace, Option<Vec<u8>>>;

impl SlotStore<MemoryState> {
    /// An empty in-memory store at snapshot zero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl<S: SlotState> SlotStore<S> {
    /// A store over `state`, with empty history.
    #[must_use]
    pub const fn with_state(state: S) -> Self {
        Self {
            state,
            history: Vec::new(),
            #[cfg(test)]
            buffered_bytes: None,
        }
    }

    /// The committed state.
    #[must_use]
    pub const fn state(&self) -> &S {
        &self.state
    }

    /// The current committed snapshot.
    #[must_use]
    pub fn snapshot(&self) -> u64 {
        self.state.snapshot()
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
                .state
                .value(place)
                .map_or(SlotClaim::Absent, SlotClaim::Present),
            SupportKey::Range(collection) => {
                SlotClaim::Members(count(self.state.members(collection).iter()))
            }
            SupportKey::Children(owner) => {
                SlotClaim::Members(count(self.state.children(owner).iter()))
            }
        }
    }

    /// The snapshot at which `key` last changed.
    fn version(&self, key: &SupportKey) -> u64 {
        self.state.version(key)
    }

    /// Admit or refuse `candidate`, recording the outcome in history.
    pub fn admit(&mut self, candidate: &SlotCandidate) -> SlotOutcome {
        let (outcome, commit) = self.prepare(candidate);
        if let Some(commit) = commit {
            self.state.commit(&commit);
        }
        self.history.push(outcome.clone());
        outcome
    }

    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn publish(&mut self, commit: &SlotCommit) {
        self.state.commit(commit);
    }

    pub(crate) fn prepare(&self, candidate: &SlotCandidate) -> (SlotOutcome, Option<SlotCommit>) {
        match self.judge(candidate) {
            Ok((reads, effects, overlay)) => {
                self.plan(candidate.id, candidate.basis, reads, effects, overlay)
            }
            Err((failure, subject)) => (
                SlotOutcome::Refused(SlotRefusal {
                    candidate: candidate.id,
                    basis: candidate.basis,
                    current_snapshot: self.state.snapshot(),
                    failure,
                    subject,
                }),
                None,
            ),
        }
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
        Self::check_depth(candidate)?;
        let mut exclusive = BTreeSet::new();
        for request in &candidate.requests {
            if !matches!(request, SlotRequest::Get(_)) && !exclusive.insert(request.place()) {
                return Err((
                    SlotFailure::DuplicateMutation,
                    SlotSubject::Place(request.place().clone()),
                ));
            }
        }
        self.check_support(candidate)?;
        let judged = self.execute(&candidate.requests)?;
        if !judged.2.is_empty() && self.state.snapshot() == u64::MAX {
            return Err((SlotFailure::ModelBound, SlotSubject::Operation));
        }
        Ok(judged)
    }

    fn check_depth(candidate: &SlotCandidate) -> Result<(), Refusal> {
        if let Some(request) = candidate
            .requests
            .iter()
            .find(|request| request.place().collection.depth() > MAX_OWNER_DEPTH)
        {
            return Err((
                SlotFailure::ModelBound,
                SlotSubject::Place(request.place().clone()),
            ));
        }
        Ok(())
    }

    fn check_support(&self, candidate: &SlotCandidate) -> Result<(), Refusal> {
        let required = required_support(&candidate.requests);
        if let Some(key) = required
            .iter()
            .find(|key| !candidate.authority.contains(key.authority_subject()))
        {
            return Err((SlotFailure::Unavailable, SlotSubject::Support(key.clone())));
        }
        let claims = Self::claims(candidate, &required)?;
        if candidate.basis > self.state.snapshot() {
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
        Ok(())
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
    fn current(&self, overlay: &Overlay, place: &SlotPlace) -> Option<Vec<u8>> {
        match overlay.get(place) {
            Some(buffered) => buffered.clone(),
            None => self.state.value(place),
        }
    }

    fn has_children(&self, overlay: &Overlay, owner: &SlotPlace) -> bool {
        let owned = |place: &SlotPlace| place.collection.owner() == Some(owner);
        self.state
            .children(owner)
            .iter()
            .chain(overlay.keys().filter(|place| owned(place)))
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
                    .map_or(SlotObservation::Absent, SlotObservation::Present);
                reads.push((place.clone(), observation));
                continue;
            }
            if owner_missing.is_some() {
                return refuse(SlotFailure::OwnerMissing);
            }
            let current = self.current(&overlay, place);
            if let Some(effect) =
                request.checked_effect(current.as_deref(), || self.has_children(&overlay, place))?
            {
                effects.push((place.clone(), effect));
                if effect != SlotEffect::Unchanged {
                    let buffered = match request {
                        SlotRequest::Add(_, value) | SlotRequest::Replace(_, value) => {
                            #[cfg(test)]
                            if let Some(bytes) = &self.buffered_bytes {
                                bytes.fetch_add(value.len(), std::sync::atomic::Ordering::Relaxed);
                            }
                            Some(value.clone())
                        }
                        SlotRequest::Remove(_) | SlotRequest::Get(_) => None,
                    };
                    overlay.insert(place.clone(), buffered);
                }
            }
        }
        Ok((reads, effects, overlay))
    }

    /// Plan a judged candidate's buffer and bump every fact it changed.
    fn plan(
        &self,
        candidate: [u8; 32],
        basis: u64,
        reads: Vec<(SlotPlace, SlotObservation)>,
        effects: Vec<(SlotPlace, SlotEffect)>,
        overlay: Overlay,
    ) -> (SlotOutcome, Option<SlotCommit>) {
        let planned = if overlay.is_empty() {
            None
        } else {
            // Both admission paths refuse a change at `u64::MAX`.
            let snapshot = self.state.snapshot().saturating_add(1);
            let mut commit = SlotCommit {
                snapshot,
                values: overlay.into_iter().collect(),
                slots: Vec::new(),
                ranges: Vec::new(),
                children: Vec::new(),
            };
            for (place, effect) in &effects {
                if *effect == SlotEffect::Unchanged {
                    continue;
                }
                commit.slots.push(place.clone());
                if matches!(effect, SlotEffect::Inserted | SlotEffect::Removed) {
                    commit.ranges.push(place.collection.clone());
                    if let Some(owner) = place.collection.owner() {
                        commit.children.push(owner.clone());
                    }
                }
            }
            Some(commit)
        };
        (
            SlotOutcome::Admitted(SlotReceipt {
                candidate,
                basis,
                snapshot: planned
                    .as_ref()
                    .map_or_else(|| self.state.snapshot(), |c| c.snapshot),
                reads,
                effects,
            }),
            planned,
        )
    }
}

impl SlotStore<MemoryState> {
    #[cfg(test)]
    fn set_snapshot_for_test(&mut self, snapshot: u64) {
        self.state.snapshot = snapshot;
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
            self.state.snapshot,
            self.state.values.clone(),
            self.state.slot_changed.clone(),
            self.state.range_changed.clone(),
            self.state.children_changed.clone(),
        )
    }
}

fn count<T>(items: impl Iterator<Item = T>) -> u64 {
    u64::try_from(items.count()).unwrap_or(u64::MAX)
}
