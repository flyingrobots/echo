// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use echo_collections_slot::{Body, ResourceRef, SlotArtifact};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1 as V,
};
use warp_core::collections_slot::binding::{slot_claim_type, SlotBinding};
const VECTORS: &str =
    include_str!("../../../echo-collections-slot/tests/fixtures/slot-artifact-vectors.txt");

pub(super) fn golden(name: &str) -> V {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap_or_else(|| panic!("missing vector is present"));
    let bytes = hex::decode(
        line.split(' ')
            .nth(1)
            .unwrap_or_else(|| panic!("missing bytes")),
    )
    .unwrap_or_else(|err| panic!("hex: {err:?}"));
    decode_canonical_cbor_v1(&bytes).unwrap_or_else(|err| panic!("canonical: {err:?}"))
}

pub(super) fn text(value: &str) -> V {
    V::Text(value.to_owned())
}

pub(super) fn field<'a>(value: &'a mut V, key: &str) -> &'a mut V {
    let V::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter_mut()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

pub(super) fn items(value: &mut V) -> &mut Vec<V> {
    let V::Array(items) = value else {
        panic!("expected an array");
    };
    items
}

pub(super) fn resource_value(resource: &ResourceRef) -> V {
    V::Map(vec![
        (text("id"), text(&resource.id)),
        (
            text("digest"),
            V::Array(vec![text("sha256"), V::Bytes(resource.digest.to_vec())]),
        ),
    ])
}

/// An Echo slot claim as typed evidence.
pub(super) fn claim(form: V) -> V {
    V::Map(vec![
        (text("type"), resource_value(&slot_claim_type())),
        (text("value"), form),
    ])
}

pub(super) fn form(kind: &str, extra: Option<(&str, V)>) -> V {
    let mut entries = vec![(text("kind"), text(kind))];
    entries.extend(extra.map(|(k, v)| (text(k), v)));
    V::Map(entries)
}

pub(super) fn get<'a>(value: &'a V, key: &str) -> &'a V {
    let V::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

/// The owner `docs/1`'s key as Ambyte's golden types it, reused as its value.
pub(super) fn owner_value() -> V {
    let candidate = golden("candidate");
    let V::Array(support) = get(get(&candidate, "body"), "support") else {
        panic!("support is an array");
    };
    let owner = support
        .iter()
        .find(|fact| *get(fact, "kind") == text("owner"))
        .unwrap_or_else(|| panic!("missing owner fact"));
    get(get(owner, "subject"), "key").clone()
}

/// The golden candidate, made Echo-profile: an 8-byte snapshot `basis`,
/// and claims an honest producer would make when `docs/1` holds the owner
/// value and `lines/3` is empty.
pub(super) fn echo_candidate(basis: u64) -> V {
    let mut value = golden("candidate");
    let body = field(&mut value, "body");
    *field(field(body, "basis"), "snapshot") = V::Bytes(basis.to_be_bytes().to_vec());
    for fact in items(field(body, "support")) {
        let kind = field(fact, "kind").clone();
        let evidence = if kind == text("slot") {
            claim(form("absent", None))
        } else if kind == text("range") {
            claim(form("members", Some(("count", V::Integer(0)))))
        } else {
            claim(form("present", Some(("value", owner_value()))))
        };
        *field(fact, "evidence") = evidence;
    }
    value
}

pub(super) fn decode(value: &V) -> SlotArtifact {
    let bytes = encode_canonical_cbor_v1(value).unwrap_or_else(|err| panic!("encodes: {err:?}"));
    SlotArtifact::decode(&bytes, bytes.len())
        .unwrap_or_else(|err| panic!("valid slot artifact: {err:?}"))
}

pub(super) fn wire_candidate(artifact: &SlotArtifact) -> &echo_collections_slot::Candidate {
    let Body::Candidate(candidate) = artifact.body() else {
        panic!("expected a candidate");
    };
    candidate
}

/// A binding to the golden's namespace and root, granting every collection
/// the golden candidate touches.
pub(super) fn binding(artifact: &SlotArtifact) -> SlotBinding {
    let candidate = wire_candidate(artifact);
    let place = match &candidate.requests[0] {
        echo_collections_slot::Request::Add(place, _) => place,
        other => panic!("expected the golden add, got {other:?}"),
    };
    let mut binding = SlotBinding::new(
        place.collection.namespace.clone(),
        candidate.basis.root.clone(),
    );
    let lines = binding
        .collection(&place.collection)
        .unwrap_or_else(|err| panic!("lines binds: {err:?}"));
    let docs = lines
        .owner()
        .unwrap_or_else(|| panic!("missing owned"))
        .collection()
        .clone();
    binding.grant(lines);
    binding.grant(docs);
    binding
}
