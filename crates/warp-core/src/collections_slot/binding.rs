// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Binding decoded slot artifacts to the slot kernel (echo#1452).
//!
//! The host grants a binding (one namespace, one root occurrence, and the
//! collections the candidate may touch). The artifact supplies requests and
//! claims only, never authority (ruling B1). The mapping is structural
//! (ruling B4):
//! - a field is the canonical CBOR of its text;
//! - a key or value is the canonical CBOR of its typed value;
//! - owner components become nested owner places.
//!
//! Groups flatten in authored order (B5).

use std::collections::BTreeSet;

use echo_collections_slot::{
    Body, Collection, Place, Request, ResourceRef, RootOccurrence, SlotArtifact, SupportFact,
    SupportKind, SupportSubject, TypedValue,
};
use echo_edict_canonical::{
    digest_canonical_value_bytes_v1, encode_canonical_cbor_v1, CanonicalValueV1 as Value,
};

use super::{SlotCandidate, SlotClaim, SlotCollection, SlotPlace, SlotRequest, SupportKey};

/// Identifier of Echo's slot claim evidence type (ruling B3).
pub const SLOT_CLAIM_TYPE_ID: &str = "echo.dpo@2.collections-slot-claim/v1";

/// The schema of Echo's slot claim, which its type digest binds.
pub const SLOT_CLAIM_CDDL: &str = "slot-claim = { kind: \"present\", value: typed-value } \
/ { kind: \"absent\" } / { kind: \"members\", count: uint } / { kind: \"partial\" }";

/// Echo's slot claim evidence type: [`SLOT_CLAIM_TYPE_ID`] with the edict
/// digest of [`SLOT_CLAIM_CDDL`] under that id.
#[must_use]
pub fn slot_claim_type() -> ResourceRef {
    // Encoding one text value cannot fail; a zero digest would never match a
    // producer's claim, so a failure refuses every claim instead of panicking.
    let digest = digest_canonical_value_bytes_v1(
        SLOT_CLAIM_TYPE_ID,
        &Value::Text(SLOT_CLAIM_CDDL.to_owned()),
    )
    .unwrap_or([0; 32]);
    ResourceRef {
        id: SLOT_CLAIM_TYPE_ID.to_owned(),
        digest,
    }
}

/// Why a decoded artifact does not bind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotBindingError {
    /// The artifact is not a candidate.
    NotACandidate,
    /// A collection names another namespace.
    ForeignNamespace,
    /// The basis or a collection names another root occurrence.
    ForeignRoot,
    /// The basis snapshot is not eight big-endian bytes.
    Snapshot,
    /// A support fact's evidence is not an Echo slot claim.
    ClaimType,
    /// A claim's form does not fit its support kind.
    ClaimShape,
    /// A value does not encode canonically.
    Encoding,
}

/// What the host grants one candidate.
#[derive(Clone, Debug)]
pub struct SlotBinding {
    namespace: ResourceRef,
    root: RootOccurrence,
    pub(super) authority: BTreeSet<SlotCollection>,
}

fn encode(value: &Value) -> Result<Vec<u8>, SlotBindingError> {
    encode_canonical_cbor_v1(value).map_err(|_| SlotBindingError::Encoding)
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn resource(value: &ResourceRef) -> Value {
    Value::Map(vec![
        (text("id"), text(&value.id)),
        (
            text("digest"),
            Value::Array(vec![text("sha256"), Value::Bytes(value.digest.to_vec())]),
        ),
    ])
}

fn typed_bytes(value: &TypedValue) -> Result<Vec<u8>, SlotBindingError> {
    encode(&Value::Map(vec![
        (text("type"), resource(&value.ty)),
        (text("value"), value.value.clone()),
    ]))
}

fn lookup<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find(|(k, _)| matches!(k, Value::Text(t) if t == key))
        .map(|(_, v)| v)
}

/// The claim a support fact's evidence carries, if it fits the fact's kind.
fn claim(fact: &SupportFact) -> Result<SlotClaim, SlotBindingError> {
    if fact.evidence.ty != slot_claim_type() {
        return Err(SlotBindingError::ClaimType);
    }
    let value = &fact.evidence.value;
    let Value::Map(entries) = value else {
        return Err(SlotBindingError::ClaimShape);
    };
    let kind = match lookup(value, "kind") {
        Some(Value::Text(kind)) => kind.as_str(),
        _ => return Err(SlotBindingError::ClaimShape),
    };
    let value_kind = matches!(fact.kind, SupportKind::Slot | SupportKind::Owner);
    match (kind, entries.len()) {
        ("present", 2) if value_kind => {
            let typed = lookup(value, "value").ok_or(SlotBindingError::ClaimShape)?;
            let ty = lookup(typed, "type").ok_or(SlotBindingError::ClaimShape)?;
            let inner = lookup(typed, "value").ok_or(SlotBindingError::ClaimShape)?;
            if !matches!(typed, Value::Map(fields) if fields.len() == 2) {
                return Err(SlotBindingError::ClaimShape);
            }
            Ok(SlotClaim::Present(encode(&Value::Map(vec![
                (text("type"), ty.clone()),
                (text("value"), inner.clone()),
            ]))?))
        }
        ("absent", 1) if value_kind => Ok(SlotClaim::Absent),
        ("members", 2) if !value_kind => match lookup(value, "count") {
            Some(Value::Integer(count)) => u64::try_from(*count)
                .map(SlotClaim::Members)
                .map_err(|_| SlotBindingError::ClaimShape),
            _ => Err(SlotBindingError::ClaimShape),
        },
        ("partial", 1) => Ok(SlotClaim::Partial),
        _ => Err(SlotBindingError::ClaimShape),
    }
}

impl SlotBinding {
    /// A binding with no authority yet.
    #[must_use]
    pub const fn new(namespace: ResourceRef, root: RootOccurrence) -> Self {
        Self {
            namespace,
            root,
            authority: BTreeSet::new(),
        }
    }

    /// The bound namespace.
    #[must_use]
    pub const fn namespace(&self) -> &ResourceRef {
        &self.namespace
    }

    /// The bound root occurrence.
    #[must_use]
    pub const fn root(&self) -> &RootOccurrence {
        &self.root
    }

    /// Grant authority over `collection`.
    pub fn grant(&mut self, collection: SlotCollection) {
        self.authority.insert(collection);
    }

    /// Bind a wire collection, refusing another namespace or root.
    pub fn collection(&self, collection: &Collection) -> Result<SlotCollection, SlotBindingError> {
        if collection.namespace != self.namespace {
            return Err(SlotBindingError::ForeignNamespace);
        }
        if collection.root != self.root {
            return Err(SlotBindingError::ForeignRoot);
        }
        let field = encode(&text(&collection.field))?;
        let mut owner: Option<SlotPlace> = None;
        for component in &collection.owner {
            let component_field = encode(&text(&component.field))?;
            let parent = match owner.take() {
                Some(parent) => SlotCollection::owned(parent, component_field),
                None => SlotCollection::root(component_field),
            };
            owner = Some(SlotPlace::new(parent, typed_bytes(&component.key)?));
        }
        Ok(match owner {
            Some(parent) => SlotCollection::owned(parent, field),
            None => SlotCollection::root(field),
        })
    }

    fn place(&self, place: &Place) -> Result<SlotPlace, SlotBindingError> {
        Ok(SlotPlace::new(
            self.collection(&place.collection)?,
            typed_bytes(&place.key)?,
        ))
    }

    fn requests(
        &self,
        requests: &[Request],
        out: &mut Vec<SlotRequest>,
    ) -> Result<(), SlotBindingError> {
        for request in requests {
            out.push(match request {
                Request::Group(children) => {
                    self.requests(children, out)?;
                    continue;
                }
                Request::Get(place) => SlotRequest::Get(self.place(place)?),
                Request::Add(place, value) => {
                    SlotRequest::Add(self.place(place)?, typed_bytes(value)?)
                }
                Request::Replace(place, value) => {
                    SlotRequest::Replace(self.place(place)?, typed_bytes(value)?)
                }
                Request::Remove(place) => SlotRequest::Remove(self.place(place)?),
            });
        }
        Ok(())
    }

    fn support_key(&self, fact: &SupportFact) -> Result<SupportKey, SlotBindingError> {
        Ok(match (&fact.kind, &fact.subject) {
            (SupportKind::Range, SupportSubject::Collection(c)) => {
                SupportKey::Range(self.collection(c)?)
            }
            (SupportKind::Slot, SupportSubject::Place(p)) => SupportKey::Slot(self.place(p)?),
            (SupportKind::Owner, SupportSubject::Place(p)) => SupportKey::Owner(self.place(p)?),
            (SupportKind::Children, SupportSubject::Place(p)) => {
                SupportKey::Children(self.place(p)?)
            }
            // The decoder pairs range with a collection and the rest with a
            // place, so this arm only guards the type.
            _ => return Err(SlotBindingError::ClaimShape),
        })
    }

    /// Bind a decoded candidate under this binding's authority.
    pub fn candidate(&self, artifact: &SlotArtifact) -> Result<SlotCandidate, SlotBindingError> {
        let Body::Candidate(candidate) = artifact.body() else {
            return Err(SlotBindingError::NotACandidate);
        };
        if candidate.basis.root != self.root {
            return Err(SlotBindingError::ForeignRoot);
        }
        let basis = <[u8; 8]>::try_from(candidate.basis.snapshot.as_slice())
            .map(u64::from_be_bytes)
            .map_err(|_| SlotBindingError::Snapshot)?;
        let mut requests = Vec::new();
        self.requests(&candidate.requests, &mut requests)?;
        let claims = candidate
            .support
            .iter()
            .map(|fact| Ok((self.support_key(fact)?, claim(fact)?)))
            .collect::<Result<_, SlotBindingError>>()?;
        Ok(SlotCandidate {
            id: *artifact.digest(),
            basis,
            authority: self.authority.clone(),
            requests,
            claims,
        })
    }
}
