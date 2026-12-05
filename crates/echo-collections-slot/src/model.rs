// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Closed records of the slot artifact bodies.
//!
//! Every record here was produced by the decoder and passed validation; none
//! carries authority. Field names follow the wire contract.

use echo_edict_canonical::CanonicalValueV1;

/// A known collections feature, in canonical text order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Feature {
    /// Typed immutable content (`content`).
    Content,
    /// Witnessed slot get/add/remove/replace (`slot`).
    Slot,
    /// Bounded entry scans (`traversal`).
    Traversal,
}

/// `{id, digest: ["sha256", bytes32]}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceRef {
    /// Nonempty resource identifier.
    pub id: String,
    /// SHA-256 digest of the resource bytes.
    pub digest: [u8; 32],
}

/// Typed canonical data; never code or authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedValue {
    /// The digest-locked type of `value`.
    pub ty: ResourceRef,
    /// The canonical value itself.
    pub value: CanonicalValueV1,
}

/// `{targetProfile, world, root}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RootOccurrence {
    /// The target profile whose encoding the opaque bytes follow.
    pub target_profile: ResourceRef,
    /// Nonempty opaque world identifier.
    pub world: Vec<u8>,
    /// Nonempty opaque root identifier.
    pub root: Vec<u8>,
}

/// One step of a structural owner path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnerComponent {
    /// The owning field.
    pub field: String,
    /// The storage key within that field.
    pub key: TypedValue,
}

/// `{namespace, root, owner, field}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Collection {
    /// The digest-locked namespace resource.
    pub namespace: ResourceRef,
    /// The root occurrence the collection lives under.
    pub root: RootOccurrence,
    /// The owner path from the root, outermost first.
    pub owner: Vec<OwnerComponent>,
    /// The collection field.
    pub field: String,
}

impl Collection {
    /// The place that owns this collection, or `None` for a root collection.
    #[must_use]
    pub fn owner_place(&self) -> Option<Place> {
        let (last, prefix) = self.owner.split_last()?;
        Some(Place {
            collection: Self {
                namespace: self.namespace.clone(),
                root: self.root.clone(),
                owner: prefix.to_vec(),
                field: last.field.clone(),
            },
            key: last.key.clone(),
        })
    }
}

/// `{collection, key}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Place {
    /// The collection holding the slot.
    pub collection: Collection,
    /// The slot key.
    pub key: TypedValue,
}

/// `{sourceCore, intent}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Operation {
    /// The authenticated source Core.
    pub source_core: ResourceRef,
    /// The intent name.
    pub intent: String,
}

/// `{root, snapshot, evidence}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Basis {
    /// The selected root occurrence.
    pub root: RootOccurrence,
    /// Nonempty opaque snapshot identifier.
    pub snapshot: Vec<u8>,
    /// Target-typed basis evidence; unverified here.
    pub evidence: TypedValue,
}

/// The kind of a support fact, in contract order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SupportKind {
    /// The slot itself.
    Slot,
    /// The collection's key range.
    Range,
    /// The owning place.
    Owner,
    /// The place's children.
    Children,
}

/// A support subject: a collection for `range`, otherwise a place.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SupportSubject {
    /// Subject of `slot`, `owner` and `children`.
    Place(Place),
    /// Subject of `range`.
    Collection(Collection),
}

/// `{kind, subject}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupportKey {
    /// The support kind.
    pub kind: SupportKind,
    /// Its subject.
    pub subject: SupportSubject,
}

/// `{kind, subject, evidence}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupportFact {
    /// The support kind.
    pub kind: SupportKind,
    /// Its subject.
    pub subject: SupportSubject,
    /// Target-typed evidence; unverified here.
    pub evidence: TypedValue,
}

/// Limits declared by a description or candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Work units.
    pub work: u64,
    /// Scanned entries.
    pub scan: u64,
    /// Returned results.
    pub results: u64,
    /// Request nodes, groups included.
    pub requests: u64,
    /// Owner path length.
    pub owner_depth: u64,
    /// Group nesting depth.
    pub group_depth: u64,
    /// Content nodes.
    pub content_nodes: u64,
    /// Content links.
    pub content_links: u64,
}

/// A slot permit, in canonical text order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Permit {
    /// `add`.
    Add,
    /// `get`.
    Get,
    /// `remove`.
    Remove,
    /// `replace`.
    Replace,
}

/// `{focus: {kind: "slot", place}, permits, limits}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Description {
    /// The focused place.
    pub place: Place,
    /// Sorted unique permits.
    pub permits: Vec<Permit>,
    /// Declared limits.
    pub limits: Limits,
}

/// A failure or status subject.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Subject {
    /// The whole operation.
    Operation,
    /// One place.
    Place(Place),
    /// One collection.
    Collection(Collection),
    /// One support key.
    Support(SupportKey),
}

/// A slot reading's status.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadingStatus {
    /// The slot holds this value.
    Present(TypedValue),
    /// The slot is empty, with owner and slot support.
    Absent,
    /// Observation authority or the owner is unavailable.
    Unavailable(Subject),
    /// Coverage ended early.
    Incomplete(Subject),
}

/// `{operation, basis, description, status, support, workUsed}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reading {
    /// The operation.
    pub operation: Operation,
    /// The selected basis.
    pub basis: Basis,
    /// What was read.
    pub description: Description,
    /// The observation result.
    pub status: ReadingStatus,
    /// Sorted unique support facts.
    pub support: Vec<SupportFact>,
    /// Work used.
    pub work_used: u64,
}

/// A candidate request, in authored order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    /// A group of requests.
    Group(Vec<Request>),
    /// Read one place.
    Get(Place),
    /// Insert into an empty place.
    Add(Place, TypedValue),
    /// Overwrite a present place.
    Replace(Place, TypedValue),
    /// Remove a present place.
    Remove(Place),
}

/// `{operation, basis, limits, requests, support, mutations, ensures: [], workUsed}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    /// The operation.
    pub operation: Operation,
    /// The selected basis.
    pub basis: Basis,
    /// Declared limits.
    pub limits: Limits,
    /// Requests in authored order.
    pub requests: Vec<Request>,
    /// Sorted unique support facts.
    pub support: Vec<SupportFact>,
    /// Exclusive requests in place order.
    pub mutations: Vec<Request>,
    /// Work used.
    pub work_used: u64,
}

/// A failure category of the closed v1 table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureCategory {
    /// `domain`.
    Domain,
    /// `conflict`.
    Conflict,
    /// `integrity`.
    Integrity,
    /// `resource`.
    Resource,
    /// `unavailable`.
    Unavailable,
    /// `contract`.
    Contract,
}

/// A refused outcome's failure, with its category implied by the code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    /// The code's category.
    pub category: FailureCategory,
    /// The code, exactly as the v1 table spells it.
    pub code: &'static str,
    /// The failing subject.
    pub subject: Subject,
}

/// An outcome's status.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OutcomeStatus {
    /// Admitted with a target-typed receipt, which still needs target verification.
    Admitted(TypedValue),
    /// Refused.
    Refused(Box<Failure>),
}

/// `{operation, basis, status, workUsed}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Outcome {
    /// The operation.
    pub operation: Operation,
    /// The selected basis.
    pub basis: Basis,
    /// Admitted or refused.
    pub status: OutcomeStatus,
    /// Work used.
    pub work_used: u64,
}

/// The artifact's `kind` discriminator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArtifactKind {
    /// `description`.
    Description,
    /// `reading`.
    Reading,
    /// `candidate`.
    Candidate,
    /// `outcome`.
    Outcome,
}

/// One decoded body; boxed because the records differ widely in size.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Body {
    /// A description.
    Description(Box<Description>),
    /// A reading.
    Reading(Box<Reading>),
    /// A candidate.
    Candidate(Box<Candidate>),
    /// An outcome.
    Outcome(Box<Outcome>),
}

/// The closed v1 failure table: code, then its only category.
pub(crate) const FAILURE_CODES: [(&str, FailureCategory); 26] = [
    ("capacity", FailureCategory::Domain),
    ("duplicateMutation", FailureCategory::Domain),
    ("notEmpty", FailureCategory::Domain),
    ("ownerMissing", FailureCategory::Domain),
    ("ownerSurvival", FailureCategory::Domain),
    ("alreadyPresent", FailureCategory::Domain),
    ("notFound", FailureCategory::Domain),
    ("contentMissing", FailureCategory::Domain),
    ("conflict", FailureCategory::Conflict),
    ("basisMismatch", FailureCategory::Integrity),
    ("contentIntegrity", FailureCategory::Integrity),
    ("contentType", FailureCategory::Integrity),
    ("contentCycle", FailureCategory::Integrity),
    ("modelBound", FailureCategory::Resource),
    ("workExhausted", FailureCategory::Resource),
    ("incomplete", FailureCategory::Resource),
    ("unavailable", FailureCategory::Unavailable),
    ("unsupportedVersion", FailureCategory::Contract),
    ("unknownSemantics", FailureCategory::Contract),
    ("invalidDigestLength", FailureCategory::Contract),
    ("tooManyFeatures", FailureCategory::Contract),
    ("unknownFeature", FailureCategory::Contract),
    ("nonCanonicalFeatures", FailureCategory::Contract),
    ("traversalNeedsSlot", FailureCategory::Contract),
    ("semanticsMismatch", FailureCategory::Contract),
    ("unsupportedFeature", FailureCategory::Contract),
];
