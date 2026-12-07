// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Logical order of places, collections and support keys.
//!
//! Order compares the complete namespace resource first, then the root, the
//! owner path (prefix first), the field and the key, each by its canonical
//! encoded bytes. Ruling W4 puts owner and field text under the same rule.

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as Value};

use crate::error::SlotArtifactError;
use crate::model::{
    Collection, Place, ResourceRef, RootOccurrence, SupportKind, SupportSubject, TypedValue,
};

type Bytes = Vec<u8>;

/// Sort key of a collection: namespace, root, owner path, field.
pub(crate) type CollectionKey = (Bytes, Bytes, Vec<(Bytes, Bytes)>, Bytes);

/// Sort key of a place: its collection, then its key.
pub(crate) type PlaceKey = (CollectionKey, Bytes);

/// Sort key of a support key: kind first, then subject.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum SubjectKey {
    Place(PlaceKey),
    Collection(CollectionKey),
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

fn root(value: &RootOccurrence) -> Value {
    Value::Map(vec![
        (text("targetProfile"), resource(&value.target_profile)),
        (text("world"), Value::Bytes(value.world.clone())),
        (text("root"), Value::Bytes(value.root.clone())),
    ])
}

fn typed(value: &TypedValue) -> Value {
    Value::Map(vec![
        (text("type"), resource(&value.ty)),
        (text("value"), value.value.clone()),
    ])
}

fn bytes(value: &Value) -> Result<Bytes, SlotArtifactError> {
    Ok(encode_canonical_cbor_v1(value)?)
}

pub(crate) fn collection_key(value: &Collection) -> Result<CollectionKey, SlotArtifactError> {
    let owner = value
        .owner
        .iter()
        .map(|component| {
            Ok((
                bytes(&text(&component.field))?,
                bytes(&typed(&component.key))?,
            ))
        })
        .collect::<Result<_, SlotArtifactError>>()?;
    Ok((
        bytes(&resource(&value.namespace))?,
        bytes(&root(&value.root))?,
        owner,
        bytes(&text(&value.field))?,
    ))
}

pub(crate) fn place_key(value: &Place) -> Result<PlaceKey, SlotArtifactError> {
    Ok((
        collection_key(&value.collection)?,
        bytes(&typed(&value.key))?,
    ))
}

pub(crate) fn support_key(
    kind: SupportKind,
    subject: &SupportSubject,
) -> Result<(SupportKind, SubjectKey), SlotArtifactError> {
    Ok((
        kind,
        match subject {
            SupportSubject::Place(place) => SubjectKey::Place(place_key(place)?),
            SupportSubject::Collection(c) => SubjectKey::Collection(collection_key(c)?),
        },
    ))
}
