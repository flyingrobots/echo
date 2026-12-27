// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Independent native judgment of the resolved Ambyte membership plan.
use crate::judgment::{
    budget, ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID, ECHO_SLOT_CEILINGS,
};
use crate::order::{collection_key, place_key, support_key, PlaceKey, SubjectKey};
use crate::{
    judgment::{hex32, ContractHeader},
    Basis, Collection, Limits, Operation, Request, SupportFact,
};
use crate::{
    Place, ResourceRef, SupportKind as Kind, SupportSubject as Subject, TypedValue,
    COLLECTIONS_ARTIFACT_API_VERSION, COLLECTIONS_SEMANTICS_ID,
};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};
use std::collections::BTreeMap;

/// Ambyte #575 membership lawpack identity.
pub const MANIFEST: [u8; 32] =
    hex32("09504d9d3752cb64c9544677868fa996421fb2f42b98fe2a4ff35d308edededb");

/// One resolved leaf in authored order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A single get, add, remove or replace.
    Point(Box<Request>),
    /// Complete enumeration, including an empty range.
    Iter(Box<Collection>),
}
/// Independently resolved source bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Core and intent.
    pub operation: Operation,
    /// Whole-program capabilities.
    pub requirement: ContractHeader,
    /// Shared operation basis.
    pub basis: Basis,
    /// Declared operation bounds.
    pub limits: Limits,
    /// Actions resolved from authenticated source.
    pub requests: Vec<Action>,
    /// Identity of the authored commit obstruction map.
    pub commit_failures_digest: [u8; 32],
}
/// Original key and payload.
pub type Entry = (Vec<u8>, Vec<u8>);
/// Complete observation of one field.
#[derive(Clone, Debug)]
pub struct Extent {
    /// Field identity.
    pub collection: Collection,
    /// Final cardinality ceiling.
    pub capacity: u64,
    /// All members in canonical order.
    pub entries: Vec<Entry>,
}
/// Independent observations, including every nonempty child collection.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// Observed basis.
    pub basis: Basis,
    /// Empty accessed fields must be explicit.
    pub extents: Vec<Extent>,
    /// Independently witnessed facts for this operation in canonical order.
    pub evidence: Vec<SupportFact>,
}
/// Fixed-basis result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Present payload or proved absence.
    Get(Option<Vec<u8>>),
    /// Complete original membership.
    Iter(Vec<Entry>),
}
/// Count obligation for a field affected by adds or removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aggregate {
    /// Affected field.
    pub collection: Collection,
    /// Original count.
    pub before: u64,
    /// Insertions.
    pub added: u64,
    /// Deletions.
    pub removed: u64,
    /// Proposed count.
    pub after: u64,
    /// Observed bound.
    pub capacity: u64,
}
/// Untrusted compiler proposal.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Claimed bindings and requests.
    pub source: Source,
    /// Results in read order.
    pub readings: Vec<Reading>,
    /// Coalesced facts.
    pub support: Vec<SupportFact>,
    /// Canonical exclusive writes.
    pub mutations: Vec<Request>,
    /// Canonical cardinality obligations.
    pub aggregates: Vec<Aggregate>,
    /// Cost before coalescing.
    pub work_used: u64,
}
/// First failed obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Foreign source or basis.
    Binding,
    /// Resource budget exceeded.
    Bound,
    /// Absent, inconsistent or unordered snapshot data.
    Observation,
    /// Owner missing or removed.
    Ownership,
    /// Conflicting or invalid slot writes.
    Mutation,
    /// Unsatisfied count or wrong aggregate.
    Capacity,
    /// Missing or altered evidence.
    Support,
    /// Incorrect snapshot result.
    Reading,
    /// Incorrect cost.
    Work,
}

fn bindings(s: &Source, w: &Snapshot) -> Result<(), Refusal> {
    let h = &s.requirement;
    let root = &s.basis.root;
    if h.api_version != COLLECTIONS_ARTIFACT_API_VERSION
        || h.semantics_id != COLLECTIONS_SEMANTICS_ID
        || h.semantics_digest != MANIFEST
        || !(h.features == ["membership", "slot", "traversal"]
            || h.features == ["membership", "slot"]
                && !s.requests.iter().any(|a| matches!(a, Action::Iter(_))))
        || s.basis != w.basis
        || s.operation.source_core.id.is_empty()
        || s.operation.intent.is_empty()
        || root.target_profile.id != ECHO_DPO_2_PROFILE_ID
        || root.target_profile.digest != ECHO_DPO_2_PROFILE_DIGEST
        || root.world.is_empty()
        || root.root.is_empty()
        || s.basis.snapshot.is_empty()
        || s.basis.evidence.ty.id.is_empty()
        || !matches!(&s.basis.evidence.value,Value::Bytes(v) if v.len()==32)
    {
        return Err(Refusal::Binding);
    }
    budget(&s.limits, &ECHO_SLOT_CEILINGS).map_err(|_| Refusal::Bound)?;
    if s.requests.is_empty() || s.requests.len() as u64 > s.limits.requests || w.extents.len() > 64
    {
        return Err(Refusal::Bound);
    }
    Ok(())
}

fn valid(value: &TypedValue, id: &str, max: usize) -> bool {
    value.ty.id == id
        && value.ty.digest == MANIFEST
        && matches!(&value.value,Value::Bytes(bytes) if bytes.len()<=max)
}

impl Snapshot {
    fn extent(&self, c: &Collection) -> Result<&Extent, Refusal> {
        self.extents
            .iter()
            .find(|e| e.collection == *c)
            .ok_or(Refusal::Observation)
    }
    fn lookup(&self, p: &Place) -> Result<Option<&Vec<u8>>, Refusal> {
        let Value::Bytes(key) = &p.key.value else {
            return Err(Refusal::Binding);
        };
        Ok(self
            .extent(&p.collection)?
            .entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v))
    }
    fn inspect(&self, limits: Limits) -> Result<usize, Refusal> {
        let mut members = 0;
        for (i, e) in self.extents.iter().enumerate() {
            let c = &e.collection;
            if c.owner.len() as u64 > limits.owner_depth || e.capacity > 8 || e.entries.len() > 8 {
                return Err(Refusal::Bound);
            }
            if c.namespace.id != "ambyte.collections@1"
                || c.namespace.digest != MANIFEST
                || c.root != self.basis.root
                || c.field.is_empty()
                || c.field.len() > 64
                || c.owner.iter().any(|o| {
                    o.field.is_empty()
                        || o.field.len() > 64
                        || !valid(&o.key, "ambyte.collections@1.Key", 32)
                })
                || self.extents[..i].iter().any(|other| other.collection == *c)
                || e.entries.len() as u64 > e.capacity
                || e.entries.iter().any(|(k, v)| k.len() > 32 || v.len() > 256)
                || e.entries.windows(2).any(|pair| {
                    let (a, b) = (&pair[0].0, &pair[1].0);
                    (a.len(), a) >= (b.len(), b)
                })
            {
                return Err(Refusal::Observation);
            }
            members += e.entries.len();
        }
        if members > 64 {
            return Err(Refusal::Bound);
        }
        for e in self.extents.iter().filter(|e| !e.entries.is_empty()) {
            if let Some(owner) = e.collection.owner_place() {
                if self.lookup(&owner)?.is_none() {
                    return Err(Refusal::Ownership);
                }
            }
        }
        Ok(members)
    }
}
#[derive(Default)]
struct Check<'a> {
    work: u64,
    scan: u64,
    facts: BTreeMap<(Kind, SubjectKey), Subject>,
    writes: BTreeMap<PlaceKey, (&'a Place, &'a Request)>,
    readings: Vec<Reading>,
}
impl<'a> Check<'a> {
    fn require(&mut self, kind: Kind, subject: Subject) -> Result<(), Refusal> {
        // Charge observations before coalescing repeated support keys.
        self.work += 1;
        self.facts.insert(
            support_key(kind, &subject).map_err(|_| Refusal::Binding)?,
            subject,
        );
        Ok(())
    }

    fn observe(&mut self, c: &Collection, w: &Snapshot) -> Result<(), Refusal> {
        if let Some(owner) = c.owner_place() {
            if w.lookup(&owner)?.is_none() {
                return Err(Refusal::Ownership);
            }
            self.require(Kind::Owner, Subject::Place(owner))?;
        }
        Ok(())
    }

    fn point(&mut self, r: &'a Request, w: &Snapshot) -> Result<(), Refusal> {
        let p = match r {
            Request::Group(_) => return Err(Refusal::Binding),
            Request::Get(p) | Request::Remove(p) => p,
            Request::Add(p, v) | Request::Replace(p, v) => {
                if !valid(v, "ambyte.collections@1.Payload", 256) {
                    return Err(Refusal::Binding);
                }
                p
            }
        };
        if !valid(&p.key, "ambyte.collections@1.Key", 32) {
            return Err(Refusal::Binding);
        }
        let old = w.lookup(p)?;
        self.observe(&p.collection, w)?;
        self.require(Kind::Slot, Subject::Place(p.clone()))?;
        if matches!(r, Request::Get(_)) {
            self.work += u64::from(old.is_some());
            self.readings.push(Reading::Get(old.cloned()));
            return Ok(());
        }
        if matches!(r, Request::Add(..) | Request::Remove(_)) {
            self.require(Kind::Range, Subject::Collection(p.collection.clone()))?;
        }
        if matches!(r, Request::Remove(_)) {
            self.require(Kind::Children, Subject::Place(p.clone()))?;
        }
        self.work += 1;
        if self
            .writes
            .insert(place_key(p).map_err(|_| Refusal::Binding)?, (p, r))
            .is_some()
        {
            return Err(Refusal::Mutation);
        }
        Ok(())
    }

    fn iterate(&mut self, c: &Collection, w: &Snapshot, limits: Limits) -> Result<(), Refusal> {
        let extent = w.extent(c)?;
        self.observe(c, w)?;
        self.require(Kind::Range, Subject::Collection(c.clone()))?;
        for (key, _) in &extent.entries {
            self.scan += 1;
            if self.scan > limits.scan.min(limits.results) {
                return Err(Refusal::Bound);
            }
            self.work += 2;
            self.require(
                Kind::Slot,
                Subject::Place(Place {
                    collection: c.clone(),
                    key: TypedValue {
                        ty: ResourceRef {
                            id: "ambyte.collections@1.Key".into(),
                            digest: MANIFEST,
                        },
                        value: Value::Bytes(key.clone()),
                    },
                }),
            )?;
        }
        self.readings.push(Reading::Iter(extent.entries.clone()));
        Ok(())
    }

    fn counts(&self, w: &Snapshot, mut members: usize) -> Result<Vec<Aggregate>, Refusal> {
        let mut counts = BTreeMap::new();
        for &(place, request) in self.writes.values() {
            let add = matches!(request, Request::Add(..));
            if add == w.lookup(place)?.is_some() {
                return Err(Refusal::Mutation);
            }
            if matches!(request, Request::Replace(..)) {
                continue;
            }
            let c = &place.collection;
            let extent = w.extent(c)?;
            if !add
                && w.extents.iter().any(|e| {
                    !e.entries.is_empty() && e.collection.owner_place().as_ref() == Some(place)
                })
            {
                return Err(Refusal::Ownership);
            }
            let before = extent.entries.len() as u64;
            let count = counts
                .entry(collection_key(c).map_err(|_| Refusal::Binding)?)
                .or_insert_with(|| Aggregate {
                    collection: c.clone(),
                    before,
                    added: 0,
                    removed: 0,
                    after: before,
                    capacity: extent.capacity,
                });
            if add {
                count.added += 1;
                count.after += 1;
                members += 1;
            } else {
                // Each removal addresses a different present key in the original extent.
                count.removed += 1;
                count.after -= 1;
                members -= 1;
            }
        }
        if members > 64 {
            return Err(Refusal::Bound);
        }
        for &(p, r) in self.writes.values() {
            if matches!(r, Request::Add(..)) {
                if let Some(owner) = p.collection.owner_place() {
                    if matches!(
                        self.writes
                            .get(&place_key(&owner).map_err(|_| Refusal::Binding)?),
                        Some((_, Request::Remove(_)))
                    ) {
                        return Err(Refusal::Ownership);
                    }
                }
            }
        }
        if counts.values().any(|a| a.after > a.capacity) {
            return Err(Refusal::Capacity);
        }
        Ok(counts.into_values().collect())
    }

    fn verify(&self, w: &Snapshot, p: &Plan, members: usize) -> Result<(), Refusal> {
        if self.counts(w, members)? != p.aggregates {
            return Err(Refusal::Capacity);
        }
        if self.writes.values().map(|(_, r)| *r).ne(&p.mutations) {
            return Err(Refusal::Mutation);
        }
        if self.readings != p.readings {
            return Err(Refusal::Reading);
        }
        if self.facts.len() != w.evidence.len()
            || self
                .facts
                .iter()
                .zip(&w.evidence)
                .any(|(((kind, _), subject), fact)| {
                    *kind != fact.kind
                        || *subject != fact.subject
                        || fact.evidence.ty.id.is_empty()
                        || encode_canonical_cbor_v1(&fact.evidence.value).is_err()
                })
            || w.evidence != p.support
        {
            return Err(Refusal::Support);
        }
        if self.work != p.work_used {
            return Err(Refusal::Work);
        }
        Ok(())
    }
}

/// Check a proposal against independently resolved source and complete observations.
/// Success grants no runtime authority.
///
/// # Errors
/// Returns the first unsatisfied binding, snapshot or lowering obligation.
pub fn judge(source: &Source, snapshot: &Snapshot, plan: &Plan) -> Result<(), Refusal> {
    bindings(source, snapshot)?;
    let members = snapshot.inspect(source.limits)?;
    if source != &plan.source {
        return Err(Refusal::Binding);
    }
    let mut check = Check::default();
    for action in &source.requests {
        check.work += 1;
        match action {
            Action::Point(r) => check.point(r, snapshot)?,
            Action::Iter(c) => check.iterate(c, snapshot, source.limits)?,
        }
        if check.work > source.limits.work {
            return Err(Refusal::Bound);
        }
    }
    check.verify(snapshot, plan, members)
}
