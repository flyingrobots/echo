// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Encoding outcome artifacts (echo#1676).
//!
//! The inverse of `decode` for the outcome body: each record is built with
//! exactly the fields the decoder's closed shapes require, and canonical CBOR
//! sorts the maps. A failure whose category is not its code's is refused
//! here, as the decoder would refuse it.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};

use crate::error::{SlotArtifactError, SlotArtifactErrorKind as Kind};
use crate::model::{
    Basis, Collection, Failure, FailureCategory, Operation, Outcome, OutcomeStatus, Place,
    ResourceRef, RootOccurrence, Subject, SupportKey, SupportKind, SupportSubject, TypedValue,
    FAILURE_CODES,
};
use crate::{COLLECTIONS_ARTIFACT_API_VERSION, COLLECTIONS_SEMANTICS_ID};

type Result<T> = std::result::Result<T, SlotArtifactError>;

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(fields.into_iter().map(|(k, v)| (text(k), v)).collect())
}

fn digest(bytes: [u8; 32]) -> Value {
    Value::Array(vec![text("sha256"), Value::Bytes(bytes.to_vec())])
}

fn resource(value: &ResourceRef) -> Value {
    record(vec![
        ("id", text(&value.id)),
        ("digest", digest(value.digest)),
    ])
}

fn typed(value: &TypedValue) -> Value {
    record(vec![
        ("type", resource(&value.ty)),
        ("value", value.value.clone()),
    ])
}

fn root(value: &RootOccurrence) -> Value {
    record(vec![
        ("targetProfile", resource(&value.target_profile)),
        ("world", Value::Bytes(value.world.clone())),
        ("root", Value::Bytes(value.root.clone())),
    ])
}

fn collection(value: &Collection) -> Value {
    let owner = value
        .owner
        .iter()
        .map(|c| record(vec![("field", text(&c.field)), ("key", typed(&c.key))]))
        .collect();
    record(vec![
        ("namespace", resource(&value.namespace)),
        ("root", root(&value.root)),
        ("owner", Value::Array(owner)),
        ("field", text(&value.field)),
    ])
}

fn place(value: &Place) -> Value {
    record(vec![
        ("collection", collection(&value.collection)),
        ("key", typed(&value.key)),
    ])
}

const fn support_kind_name(kind: SupportKind) -> &'static str {
    match kind {
        SupportKind::Slot => "slot",
        SupportKind::Range => "range",
        SupportKind::Owner => "owner",
        SupportKind::Children => "children",
    }
}

fn support_key(value: &SupportKey) -> Value {
    let subject = match &value.subject {
        SupportSubject::Place(p) => place(p),
        SupportSubject::Collection(c) => collection(c),
    };
    record(vec![
        ("kind", text(support_kind_name(value.kind))),
        ("subject", subject),
    ])
}

fn subject(value: &Subject) -> Value {
    match value {
        Subject::Operation => record(vec![("kind", text("operation"))]),
        Subject::Place(p) => record(vec![("kind", text("place")), ("place", place(p))]),
        Subject::Collection(c) => record(vec![
            ("kind", text("collection")),
            ("collection", collection(c)),
        ]),
        Subject::Support(k) => record(vec![
            ("kind", text("support")),
            ("supportKey", support_key(k)),
        ]),
    }
}

const fn category_name(category: FailureCategory) -> &'static str {
    match category {
        FailureCategory::Domain => "domain",
        FailureCategory::Conflict => "conflict",
        FailureCategory::Integrity => "integrity",
        FailureCategory::Resource => "resource",
        FailureCategory::Unavailable => "unavailable",
        FailureCategory::Contract => "contract",
    }
}

fn failure(value: &Failure) -> Result<Value> {
    let (_, category) = FAILURE_CODES
        .iter()
        .find(|(code, _)| *code == value.code)
        .ok_or_else(|| SlotArtifactError::new(Kind::UnknownFailureCode, "unknown failure code"))?;
    if *category != value.category {
        return Err(SlotArtifactError::new(
            Kind::FailureCategoryMismatch,
            "failure category does not match its code",
        ));
    }
    Ok(record(vec![
        ("category", text(category_name(value.category))),
        ("code", text(value.code)),
        ("subject", subject(&value.subject)),
    ]))
}

fn operation(value: &Operation) -> Value {
    record(vec![
        ("sourceCore", resource(&value.source_core)),
        ("intent", text(&value.intent)),
    ])
}

fn basis(value: &Basis) -> Value {
    record(vec![
        ("root", root(&value.root)),
        ("snapshot", Value::Bytes(value.snapshot.clone())),
        ("evidence", typed(&value.evidence)),
    ])
}

fn status(value: &OutcomeStatus) -> Result<Value> {
    Ok(match value {
        OutcomeStatus::Admitted(receipt) => record(vec![
            ("kind", text("admitted")),
            ("receipt", typed(receipt)),
        ]),
        OutcomeStatus::Refused(f) => {
            record(vec![("kind", text("refused")), ("failure", failure(f)?)])
        }
    })
}

/// Canonical bytes of an outcome artifact with no declared features.
pub(crate) fn outcome_artifact(semantics_digest: [u8; 32], value: &Outcome) -> Result<Vec<u8>> {
    let body = record(vec![
        ("operation", operation(&value.operation)),
        ("basis", basis(&value.basis)),
        ("status", status(&value.status)?),
        ("workUsed", Value::Integer(i128::from(value.work_used))),
    ]);
    let artifact = record(vec![
        ("apiVersion", text(COLLECTIONS_ARTIFACT_API_VERSION)),
        (
            "semantics",
            record(vec![
                ("id", text(COLLECTIONS_SEMANTICS_ID)),
                ("digest", digest(semantics_digest)),
            ]),
        ),
        ("features", Value::Array(Vec::new())),
        ("kind", text("outcome")),
        ("body", body),
    ]);
    Ok(encode_canonical_cbor_v1(&artifact)?)
}

pub mod traversal;
