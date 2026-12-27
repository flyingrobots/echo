// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Reconstruct the two canonical Ambyte traversal records from independent inputs.
//! No compiler code, candidate-supplied predicate or mutable runtime view participates.
use super::{
    basis, collection, digest, operation, place, record, support_kind_name, text, typed, Value,
};
use crate::judgment::{
    budget, hex32, ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID, ECHO_SLOT_CEILINGS,
};
use crate::{
    Basis, Collection, Limits, Operation, Place, ResourceRef, SupportKind, TypedValue,
    COLLECTIONS_ARTIFACT_API_VERSION, COLLECTIONS_SEMANTICS_ID,
};
use echo_edict_canonical::encode_canonical_cbor_v1;

/// Ambyte #573 traversal lawpack, distinct from the slot-only offer.
pub const MANIFEST: [u8; 32] =
    hex32("c1323952a5bf8c45a19cf53e91d93bcc5503395e3e6186296919791587b8e1b4");

/// Authored operation after independent source resolution.
#[derive(Clone, Debug)]
pub enum Mode {
    /// Iterate every member.
    All,
    /// Select by payload.
    Equal(Vec<u8>),
    /// Remove by storage key after payload selection.
    RemoveEqual(Vec<u8>),
}
/// Trusted source and target bindings, independent of both wire records.
#[derive(Clone, Debug)]
pub struct Source {
    /// Authenticated Core identity and intent.
    pub operation: Operation,
    /// Basis resolved from the input anchor.
    pub basis: Basis,
    /// Resolved literal field and owner path.
    pub collection: Collection,
    /// Target budget.
    pub limits: Limits,
    /// Source predicate and effect.
    pub mode: Mode,
}
/// Independent fixed-basis inspection.
#[derive(Debug)]
pub struct Snapshot {
    /// Full basis of the observation.
    pub basis: Basis,
    /// Observed focus.
    pub collection: Collection,
    /// Coverage at this focus.
    pub observation: Observation,
}
/// Partial evidence cannot establish an empty result.
#[derive(Debug)]
pub enum Observation {
    /// No observation authority.
    Unavailable,
    /// The immediate owner was missing.
    OwnerMissing,
    /// Partial coverage.
    Incomplete,
    /// Independently corroborated facts in contract order.
    Complete {
        /// Entire ordered range.
        membership: Vec<Vec<u8>>,
        /// Original storage keys and payloads.
        inspected: Vec<(Vec<u8>, Vec<u8>)>,
        /// Slot evidence in membership order, range, optional owner, then removed keys' children.
        evidence: Vec<TypedValue>,
    },
}
/// First failed obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Foreign snapshot.
    Basis,
    /// Wrong profile, namespace or focus.
    Focus,
    /// No observation authority.
    Unavailable,
    /// Owner absent.
    OwnerMissing,
    /// Partial scan.
    Incomplete,
    /// Invalid membership or evidence.
    Evidence,
    /// Physical or declared limit crossed.
    Bound,
    /// Reading differs from the canonical projection.
    Reading,
    /// Candidate differs from the canonical projection.
    Candidate,
}

fn component(name: &str, bytes: &[u8]) -> TypedValue {
    TypedValue {
        ty: ResourceRef {
            id: format!("ambyte.collections@1.{name}"),
            digest: MANIFEST,
        },
        value: Value::Bytes(bytes.to_vec()),
    }
}
fn uint(n: u64) -> Value {
    Value::Integer(i128::from(n))
}
fn limits(l: &Limits) -> Value {
    record(vec![
        ("work", uint(l.work)),
        ("scan", uint(l.scan)),
        ("results", uint(l.results)),
        ("requests", uint(l.requests)),
        ("ownerDepth", uint(l.owner_depth)),
        ("groupDepth", uint(l.group_depth)),
        ("contentNodes", uint(l.content_nodes)),
        ("contentLinks", uint(l.content_links)),
    ])
}
fn matches_wire(bytes: &[u8], kind: &str, body: Value) -> bool {
    let envelope = record(vec![
        ("apiVersion", text(COLLECTIONS_ARTIFACT_API_VERSION)),
        (
            "semantics",
            record(vec![
                ("id", text(COLLECTIONS_SEMANTICS_ID)),
                ("digest", digest(MANIFEST)),
            ]),
        ),
        (
            "features",
            Value::Array(vec![text("slot"), text("traversal")]),
        ),
        ("kind", text(kind)),
        ("body", body),
    ]);
    encode_canonical_cbor_v1(&envelope).is_ok_and(|expected| expected == bytes)
}

fn check_focus(s: &Source, snap: &Snapshot) -> Result<(), Refusal> {
    let c = &s.collection;
    let root = &s.basis.root;
    if snap.basis != s.basis {
        return Err(Refusal::Basis);
    }
    if c.owner.len() > 4 || c.owner.len() as u64 > s.limits.owner_depth {
        return Err(Refusal::Bound);
    }
    if snap.collection != *c
        || c.root != *root
        || root.target_profile.id != ECHO_DPO_2_PROFILE_ID
        || root.target_profile.digest != ECHO_DPO_2_PROFILE_DIGEST
        || root.world.is_empty()
        || root.root.is_empty()
        || s.basis.snapshot.is_empty()
        || s.basis.evidence.ty.id.is_empty()
        || !matches!(&s.basis.evidence.value,Value::Bytes(b) if b.len()==32)
        || s.operation.intent.is_empty()
        || s.operation.source_core.id.is_empty()
        || c.namespace.id != "ambyte.collections@1"
        || c.namespace.digest != MANIFEST
        || c.field.is_empty()
        || c.field.len() > 64 || c.owner.iter().any(|o| {
        o.field.is_empty()
            || o.field.len() > 64
            || !matches!(&o.key.value,Value::Bytes(k) if k.len()<=32 && o.key==component("Key",k))
    }) {
        return Err(Refusal::Focus);
    }
    budget(&s.limits, &ECHO_SLOT_CEILINGS).map_err(|_| Refusal::Bound)
}

/// Compare both canonical records to the same original observation.
/// Callers supply authenticated source bindings and corroborated evidence.
/// Success grants no authority to execute or publish.
///
/// # Errors
/// Returns the first failed focus, coverage, budget or wire obligation.
pub fn judge(s: &Source, snap: &Snapshot, reading: &[u8], candidate: &[u8]) -> Result<(), Refusal> {
    use SupportKind::{Children, Owner, Range, Slot};
    check_focus(s, snap)?;
    let (keys, rows, proofs) = match &snap.observation {
        Observation::Incomplete => return Err(Refusal::Incomplete),
        Observation::Unavailable => return Err(Refusal::Unavailable),
        Observation::OwnerMissing => return Err(Refusal::OwnerMissing),
        Observation::Complete {
            membership,
            inspected,
            evidence,
        } => (membership, inspected, evidence),
    };
    let l = &s.limits;
    if reading.len() > 1 << 20
        || candidate.len() > 1 << 20
        || rows.len() > 8
        || rows.len() as u64 > l.scan
    {
        return Err(Refusal::Bound);
    }
    if keys.len() != rows.len()
        || keys
            .windows(2)
            .any(|w| (w[0].len(), &w[0]) >= (w[1].len(), &w[1]))
        || keys
            .iter()
            .zip(rows)
            .any(|(k, (key, v))| k != key || k.len() > 32 || v.len() > 256)
    {
        return Err(Refusal::Evidence);
    }
    let needle = match &s.mode {
        Mode::All => None,
        Mode::Equal(v) | Mode::RemoveEqual(v) if v.len() <= 256 => Some(v),
        _ => return Err(Refusal::Bound),
    };
    let mut facts = Vec::new();
    let mut entries = Vec::new();
    let mut removals = Vec::new();
    let mut subjects = Vec::new();
    for (key, value) in rows {
        let key = component("Key", key);
        let p = place(&Place {
            collection: s.collection.clone(),
            key: key.clone(),
        });
        subjects.push((Slot, p.clone()));
        if needle.is_none_or(|v| v == value) {
            entries.push(record(vec![
                ("key", typed(&key)),
                ("value", typed(&component("Payload", value))),
            ]));
            if matches!(s.mode, Mode::RemoveEqual(_)) {
                removals.push(p);
            }
        }
    }
    let focus = collection(&s.collection);
    subjects.push((Range, focus.clone()));
    let owner = s.collection.owner_place();
    let depth_cost = u64::from(owner.is_some());
    if let Some(p) = owner {
        subjects.push((Owner, place(&p)));
    }
    let read_count = subjects.len();
    subjects.extend(removals.iter().cloned().map(|p| (Children, p)));
    if subjects.len() != proofs.len() {
        return Err(Refusal::Evidence);
    }
    for ((kind, subject), proof) in subjects.into_iter().zip(proofs) {
        if proof.ty.id.is_empty() {
            return Err(Refusal::Evidence);
        }
        facts.push(record(vec![
            ("kind", text(support_kind_name(kind))),
            ("subject", subject),
            ("evidence", typed(proof)),
        ]));
    }
    let read_work = 2 + depth_cost + 2 * rows.len() as u64 + entries.len() as u64;
    let work = read_work + (5 + depth_cost) * removals.len() as u64;
    if work > l.work || entries.len() as u64 > l.results || removals.len() as u64 >= l.requests {
        return Err(Refusal::Bound);
    }
    let description = record(vec![
        (
            "focus",
            record(vec![
                ("kind", text("entries")),
                ("collection", focus.clone()),
            ]),
        ),
        ("permits", Value::Array(vec![text("iter")])),
        ("limits", limits(l)),
    ]);
    let status = record(vec![
        ("kind", text("entries")),
        ("entries", Value::Array(entries)),
    ]);
    let read = record(vec![
        ("operation", operation(&s.operation)),
        ("basis", basis(&s.basis)),
        ("description", description),
        ("status", status),
        ("support", Value::Array(facts[..read_count].to_vec())),
        ("workUsed", uint(read_work)),
    ]);
    if !matches_wire(reading, "reading", read) {
        return Err(Refusal::Reading);
    }
    let predicate = needle.map_or_else(
        || record(vec![("kind", text("all"))]),
        |v| {
            record(vec![
                ("kind", text("equal")),
                ("value", typed(&component("Payload", v))),
            ])
        },
    );
    let mut requests = vec![record(vec![
        ("kind", text("iter")),
        ("collection", focus),
        ("predicate", predicate),
    ])];
    let mutations: Vec<_> = removals
        .into_iter()
        .map(|p| record(vec![("kind", text("remove")), ("place", p)]))
        .collect();
    requests.extend_from_slice(&mutations);
    let proposed = record(vec![
        ("operation", operation(&s.operation)),
        ("basis", basis(&s.basis)),
        ("limits", limits(l)),
        ("requests", Value::Array(requests)),
        ("support", Value::Array(facts)),
        ("mutations", Value::Array(mutations)),
        ("ensures", Value::Array(vec![])),
        ("workUsed", uint(work)),
    ]);
    if !matches_wire(candidate, "candidate", proposed) {
        return Err(Refusal::Candidate);
    }
    Ok(())
}
