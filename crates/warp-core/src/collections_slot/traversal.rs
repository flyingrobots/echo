// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Bounded traversal over the committed slot graph.
use echo_collections_slot::judgment::{ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID};
#[cfg(test)]
mod tests;

use super::{
    graph::GraphState, SlotClaim, SlotCollection, SlotEffect, SlotPlace, SlotState, SlotStore,
    SupportKey,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as V,
};

/// The three straight-line traversal forms accepted by Ambyte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Select the entire bounded collection.
    All,
    /// Select matching original payloads.
    Equal(Vec<u8>),
    /// Remove matching original payloads after checking the entire scan.
    RemoveEqual(Vec<u8>),
}

/// Independent host ceilings for one complete observation.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Inspected members, including exclusions.
    pub scan: u64,
    /// Compiler work units.
    pub work: u64,
    /// Selected entries.
    pub results: u64,
    /// Maximum owner depth.
    pub depth: u64,
    /// Iteration plus mutations.
    pub requests: u64,
    /// Physical edge visits shared across the scan and all child probes.
    pub physical: u64,
}

/// A refused traversal never yields a partial selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Failure {
    /// The host ran out of physical capacity. No absence can be inferred.
    LocalFence,
    /// Incomplete or inconsistent storage evidence.
    Incomplete,
    /// Missing observation authority.
    Unavailable,
    /// Missing owner.
    OwnerMissing,
    /// Stale observation.
    Conflict,
    /// Scan bound exceeded.
    Scan,
    /// Work bound exceeded.
    Work,
    /// Result limit exceeded.
    Results,
    /// Request limit exceeded.
    Requests,
    /// Owner path too deep.
    Depth,
    /// Artifact disagrees with source or observation.
    Mismatch,
    /// Removal would orphan a child.
    NotEmpty,
}

/// A fixed-basis selection, including observations that yielded no results.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Reading {
    /// Committed basis used throughout the scan.
    pub basis: u64,
    /// Original keys and payloads in canonical order.
    pub entries: Vec<(Vec<u8>, Vec<u8>)>,
    /// Complete range, inspected places, owner and removal dependencies.
    pub support: Vec<(SupportKey, SlotClaim)>,
    /// Canonical work including preparation.
    pub work: u64,
    selection_work: u64,
    removals: Vec<SlotPlace>,
}

fn text(s: &str) -> V {
    V::Text(s.into())
}
fn encode(value: &V) -> Result<Vec<u8>, Failure> {
    encode_canonical_cbor_v1(value).map_err(|_| Failure::Mismatch)
}
fn record(items: Vec<(&str, V)>) -> V {
    V::Map(items.into_iter().map(|(k, v)| (text(k), v)).collect())
}
const MANIFEST: [u8; 32] = [
    0xc1, 0x32, 0x39, 0x52, 0xa5, 0xbf, 0x8c, 0x45, 0xa1, 0x9c, 0xf5, 0x3e, 0x91, 0xd9, 0x3b, 0xcc,
    0x55, 0x03, 0x39, 0x5e, 0x3e, 0x61, 0x86, 0x29, 0x69, 0x19, 0x79, 0x15, 0x87, 0xb8, 0xe1, 0xb4,
];
fn resource(id: &str, digest: &[u8; 32]) -> V {
    record(vec![
        ("id", text(id)),
        (
            "digest",
            V::Array(vec![text("sha256"), V::Bytes(digest.to_vec())]),
        ),
    ])
}
fn typed(name: &str, bytes: &[u8]) -> V {
    record(vec![
        (
            "type",
            resource(&format!("ambyte.collections@1.{name}"), &MANIFEST),
        ),
        ("value", V::Bytes(bytes.to_vec())),
    ])
}
fn component(name: &str, bytes: &[u8]) -> Result<Vec<u8>, Failure> {
    encode(&typed(name, bytes))
}
fn unpack(name: &str, encoded: &[u8], max: usize) -> Result<Vec<u8>, Failure> {
    let V::Map(map) = decode_canonical_cbor_v1(encoded).map_err(|_| Failure::Incomplete)? else {
        return Err(Failure::Incomplete);
    };
    let Some((_, V::Bytes(raw))) = map.iter().find(|(k, _)| k == &text("value")) else {
        return Err(Failure::Incomplete);
    };
    if raw.len() > max || component(name, raw)? != encoded {
        return Err(Failure::Incomplete);
    }
    Ok(raw.clone())
}

impl Reading {
    fn validate(&self, store: &SlotStore<GraphState>) -> Result<(), Failure> {
        if self.basis != store.snapshot() {
            return Err(Failure::Conflict);
        }
        Ok(())
    }
}

impl SlotStore<GraphState> {
    fn scan(
        &self,
        c: &SlotCollection,
        mode: &Mode,
        mut limits: Budget,
    ) -> Result<Reading, Failure> {
        let depth = u64::try_from(c.depth()).map_err(|_| Failure::Depth)?;
        if depth > limits.depth.min(4) {
            return Err(Failure::Depth);
        }
        if limits.requests == 0 {
            return Err(Failure::Requests);
        }
        let owned = u64::from(c.owner().is_some());
        let mut work = 2 + owned;
        if work > limits.work {
            return Err(Failure::Work);
        }
        let mut keys = Vec::new();
        self.state.scan_edges(c, |member| {
            limits.physical = limits.physical.checked_sub(1).ok_or(Failure::LocalFence)?;
            if let Some(place) = member {
                if keys.len() >= 8
                    || u64::try_from(keys.len()).map_err(|_| Failure::Scan)? >= limits.scan
                {
                    return Err(Failure::Scan);
                }
                work += 2;
                if work > limits.work {
                    return Err(Failure::Work);
                }
                keys.push((unpack("Key", &place.key, 32)?, place));
            }
            Ok(())
        })?;
        keys.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        if keys.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err(Failure::Incomplete);
        }
        let count = u64::try_from(keys.len()).map_err(|_| Failure::Scan)?;
        let mut entries = Vec::new();
        let mut removals = Vec::new();
        let mut support = Vec::new();
        for (key, place) in keys {
            let value = self.state.value(&place).ok_or(Failure::Incomplete)?;
            let payload = unpack("Payload", &value, 256)?;
            support.push((SupportKey::Slot(place.clone()), SlotClaim::Present(value)));
            if matches!(mode,Mode::Equal(v)|Mode::RemoveEqual(v) if v!=&payload) {
                continue;
            }
            work += 1;
            if work > limits.work {
                return Err(Failure::Work);
            }
            entries.push((key, payload));
            if u64::try_from(entries.len()).map_err(|_| Failure::Results)? > limits.results {
                return Err(Failure::Results);
            }
            if matches!(mode, Mode::RemoveEqual(_)) {
                removals.push(place);
            }
        }
        support.push((SupportKey::Range(c.clone()), SlotClaim::Members(count)));
        if let Some(owner) = c.owner() {
            let value = self.state.value(owner).ok_or(Failure::OwnerMissing)?;
            support.push((SupportKey::Owner(owner.clone()), SlotClaim::Present(value)));
        }
        let selection_work = work;
        if u64::try_from(removals.len()).map_err(|_| Failure::Requests)? >= limits.requests {
            return Err(Failure::Requests);
        }
        for place in &removals {
            work += 5 + owned;
            if work > limits.work {
                return Err(Failure::Work);
            }
            let n = self.state.count_children(place, &mut limits.physical)?;
            if n != 0 {
                return Err(Failure::NotEmpty);
            }
            support.push((SupportKey::Children(place.clone()), SlotClaim::Members(n)));
        }
        Ok(Reading {
            basis: self.snapshot(),
            entries,
            support,
            work,
            selection_work,
            removals,
        })
    }
}

mod wire;
use super::binding::SlotBinding;
use echo_collections_slot::{Basis, Collection, Limits, Operation};

/// Trusted interpretation of one compiler operation, supplied independently
/// of the two untrusted wire artifacts. The host resolves the opaque basis
/// to an Echo snapshot and grants the focus separately.
pub struct Source<'a> {
    /// Operation selected from the admitted Core.
    pub operation: &'a Operation,
    /// Original bound basis and evidence.
    pub basis: &'a Basis,
    /// Local coordinate for that basis.
    pub snapshot: u64,
    /// Literal field and bound owner path.
    pub collection: &'a Collection,
    /// Original predicate and effect.
    pub mode: Mode,
    /// Authored limits, tightened by host budget at execution.
    pub limits: Limits,
}

// The authored declarations themselves travel on the wire. Tightening the
// execution budget cannot make an over-ceiling declaration admissible.
fn within_ceilings(declared: Limits) -> bool {
    let cap = echo_collections_slot::judgment::ECHO_SLOT_CEILINGS;
    declared.work <= cap.work
        && declared.scan <= cap.scan
        && declared.results <= cap.results
        && declared.requests <= cap.requests
        && declared.owner_depth <= cap.owner_depth
        && declared.group_depth <= cap.group_depth
        && declared.content_nodes <= cap.content_nodes
        && declared.content_links <= cap.content_links
}

/// A checked traversal and its actual selection support.
#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    /// Domain-separated identity of both canonical artifacts.
    pub digest: [u8; 32],
    /// Observation before any removals.
    pub reading: Reading,
    /// Snapshot after admission.
    pub snapshot: u64,
}

impl SlotStore<GraphState> {
    /// Execute a paired Ambyte traversal under the supplied source and grant.
    /// Every comparison completes before mutation. Any intervening graph
    /// commit invalidates the original scan, including an empty selection.
    ///
    /// # Errors
    /// Returns a typed refusal on a stale basis, invalid proof, insufficient
    /// authority, exhausted budget or invalid removal.
    pub fn admit_traversal(
        &mut self,
        grant: &SlotBinding,
        source: &Source<'_>,
        limits: Budget,
        reading: &[u8],
        candidate: &[u8],
    ) -> Result<Receipt, Failure> {
        if source.snapshot != self.snapshot() {
            return Err(Failure::Conflict);
        }
        let focus = source.collection;
        let root = &source.basis.root;
        if root.target_profile.id != ECHO_DPO_2_PROFILE_ID
            || root.target_profile.digest != ECHO_DPO_2_PROFILE_DIGEST
            || root.world.is_empty()
            || root.root.is_empty()
            || source.basis.evidence.ty.id.is_empty()
            || !matches!(&source.basis.evidence.value, V::Bytes(anchor) if anchor.len() == 32)
            || !within_ceilings(source.limits)
            || source.operation.source_core.id.is_empty()
            || source.operation.intent.is_empty()
            || reading.len() > 1 << 20
            || candidate.len() > 1 << 20
        {
            return Err(Failure::Mismatch);
        }
        if focus.owner.len() > 4 {
            return Err(Failure::Depth);
        }
        if focus.namespace.id != "ambyte.collections@1"
            || focus.namespace.digest != MANIFEST
            || focus.root != source.basis.root
            || source.basis.snapshot.is_empty()
            || focus.field.is_empty()
            || focus.field.len() > 64
            || matches!(&source.mode,Mode::Equal(v)|Mode::RemoveEqual(v) if v.len()>256)
        {
            return Err(Failure::Mismatch);
        }
        for step in &focus.owner {
            if step.field.is_empty()
                || step.field.len() > 64
                || step.key.ty.id != "ambyte.collections@1.Key"
                || step.key.ty.digest != MANIFEST
                || !matches!(&step.key.value,V::Bytes(bytes) if bytes.len()<=32)
            {
                return Err(Failure::Mismatch);
            }
        }
        let collection = grant.collection(focus).map_err(|_| Failure::Unavailable)?;
        if !grant.authority.contains(&collection)
            || collection
                .owner()
                .is_some_and(|p| !grant.authority.contains(p.collection()))
        {
            return Err(Failure::Unavailable);
        }
        let l = source.limits;
        let budget = Budget {
            work: limits.work.min(l.work),
            scan: limits.scan.min(l.scan),
            results: limits.results.min(l.results),
            depth: limits.depth.min(l.owner_depth),
            requests: limits.requests.min(l.requests),
            physical: limits.physical,
        };
        let observed = self.scan(&collection, &source.mode, budget)?;
        let pair = wire::project(source, &observed)?;
        if pair.0 != reading || pair.1 != candidate {
            return Err(Failure::Mismatch);
        }
        let mut hash = blake3::Hasher::new_derive_key("echo.collections.traversal.pair");
        hash.update(reading);
        hash.update(candidate);
        let digest = hash.finalize().into();
        observed.validate(self)?;
        if !observed.removals.is_empty() {
            // The exclusive borrow spans grant checks, scan, byte comparison
            // and publication. The scan already proved unique present slots,
            // owner liveness and empty children at this exact snapshot. Do
            // not repeat range or child walks via ordinary slot preparation.
            if observed.basis == u64::MAX {
                return Err(Failure::Incomplete);
            }
            let mut effects = Vec::with_capacity(observed.removals.len());
            let mut overlay = super::Overlay::new();
            for place in &observed.removals {
                effects.push((place.clone(), SlotEffect::Removed));
                overlay.insert(place.clone(), None);
            }
            let (decision, commit) =
                self.plan(digest, observed.basis, Vec::new(), effects, overlay);
            self.state.commit(&commit.ok_or(Failure::Incomplete)?);
            self.history.push(decision);
        }
        Ok(Receipt {
            digest,
            reading: observed,
            snapshot: self.snapshot(),
        })
    }
}
