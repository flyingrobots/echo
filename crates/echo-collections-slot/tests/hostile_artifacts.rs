// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Each refusal kind is reached by one hostile edit of a valid golden vector.
//!
//! Every case starts from an Ambyte vector that decodes, changes one thing,
//! re-encodes canonically, and expects one stable kind. The expected kind is
//! the one `docs/design/collections-wire-v1.md` (ambyte) assigns that defect.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use echo_collections_slot::{SlotArtifact, SlotArtifactErrorKind as Kind};
use echo_edict_canonical::{decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1};

const VECTORS: &str = include_str!("fixtures/slot-artifact-vectors.txt");

fn golden_bytes(name: &str) -> Vec<u8> {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("vector is present");
    hex::decode(line.split(' ').nth(1).expect("bytes field")).expect("hex bytes")
}

fn text(value: &str) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.to_owned())
}

/// The map entry under `key`, so a case can replace or inspect it.
fn field<'a>(value: &'a mut CanonicalValueV1, key: &str) -> &'a mut CanonicalValueV1 {
    let CanonicalValueV1::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter_mut()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

fn items(value: &mut CanonicalValueV1) -> &mut Vec<CanonicalValueV1> {
    let CanonicalValueV1::Array(items) = value else {
        panic!("expected an array");
    };
    items
}

fn path<'a>(value: &'a mut CanonicalValueV1, keys: &[&str]) -> &'a mut CanonicalValueV1 {
    keys.iter().fold(value, |inner, key| field(inner, key))
}

fn refusal(name: &str, edit: impl FnOnce(&mut CanonicalValueV1)) -> Kind {
    let mut value = decode_canonical_cbor_v1(&golden_bytes(name)).expect("golden is canonical");
    edit(&mut value);
    let bytes = encode_canonical_cbor_v1(&value).expect("edited value encodes");
    SlotArtifact::decode(&bytes, bytes.len())
        .expect_err("hostile artifact must refuse")
        .kind()
}

#[test]
fn bytes_over_the_limit_refuse_before_decoding() {
    let bytes = golden_bytes("outcome");
    let error = SlotArtifact::decode(&bytes, bytes.len() - 1).expect_err("over the limit");
    assert_eq!(error.kind(), Kind::TooLarge);
}

#[test]
fn trailing_bytes_refuse_as_noncanonical() {
    let mut bytes = golden_bytes("outcome");
    bytes.push(0);
    let error = SlotArtifact::decode(&bytes, bytes.len()).expect_err("trailing byte");
    assert_eq!(error.kind(), Kind::Canonical);
}

#[test]
fn another_api_version_refuses() {
    let kind = refusal("outcome", |v| {
        *field(v, "apiVersion") = text("ambyte.collections.artifact/v2");
    });
    assert_eq!(kind, Kind::UnsupportedVersion);
}

#[test]
fn another_semantic_coordinate_refuses() {
    let kind = refusal("outcome", |v| {
        *path(v, &["semantics", "id"]) = text("ambyte.collections/v2");
    });
    assert_eq!(kind, Kind::UnknownSemantics);
}

#[test]
fn a_short_semantic_digest_refuses() {
    let kind = refusal("outcome", |v| {
        items(path(v, &["semantics", "digest"]))[1] = CanonicalValueV1::Bytes(vec![0x5a; 31]);
    });
    assert_eq!(kind, Kind::InvalidDigestLength);
}

#[test]
fn four_features_refuse() {
    let kind = refusal("outcome", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![
            text("content"),
            text("slot"),
            text("traversal"),
            text("zeta"),
        ]);
    });
    assert_eq!(kind, Kind::TooManyFeatures);
}

#[test]
fn an_unknown_feature_refuses() {
    let kind = refusal("outcome", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("slots")]);
    });
    assert_eq!(kind, Kind::UnknownFeature);
}

#[test]
fn repeated_features_refuse() {
    let kind = refusal("outcome", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("slot"), text("slot")]);
    });
    assert_eq!(kind, Kind::NonCanonicalFeatures);
}

#[test]
fn traversal_without_slot_refuses() {
    let kind = refusal("outcome", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("traversal")]);
    });
    assert_eq!(kind, Kind::TraversalNeedsSlot);
}

#[test]
fn the_content_feature_is_unsupported() {
    let kind = refusal("candidate", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("content"), text("slot")]);
    });
    assert_eq!(kind, Kind::UnsupportedFeature);
}

#[test]
fn an_iter_request_is_unsupported() {
    let kind = refusal("candidate", |v| {
        let request = &mut items(path(v, &["body", "requests"]))[0];
        *field(request, "kind") = text("iter");
    });
    assert_eq!(kind, Kind::UnsupportedFeature);
}

#[test]
fn a_reading_without_the_slot_feature_refuses() {
    let kind = refusal("reading", |v| {
        *field(v, "features") = CanonicalValueV1::Array(Vec::new());
    });
    assert_eq!(kind, Kind::UndeclaredFeature);
}

#[test]
fn an_unknown_kind_refuses() {
    let kind = refusal("outcome", |v| {
        *field(v, "kind") = text("receipt");
    });
    assert_eq!(kind, Kind::UnknownKind);
}

#[test]
fn an_unknown_body_field_refuses() {
    let kind = refusal("outcome", |v| {
        let CanonicalValueV1::Map(entries) = field(v, "body") else {
            panic!("body is a map");
        };
        entries.push((text("extra"), CanonicalValueV1::Null));
    });
    assert_eq!(kind, Kind::Shape);
}

#[test]
fn unsorted_reading_support_refuses() {
    let kind = refusal("reading", |v| {
        items(path(v, &["body", "support"])).reverse();
    });
    assert_eq!(kind, Kind::Unordered);
}

#[test]
fn two_exclusive_requests_on_one_place_refuse() {
    let kind = refusal("candidate", |v| {
        let requests = items(path(v, &["body", "requests"]));
        let copy = requests[0].clone();
        requests.push(copy);
    });
    assert_eq!(kind, Kind::DuplicateMutation);
}

#[test]
fn mutations_that_drop_a_request_refuse() {
    let kind = refusal("candidate", |v| {
        items(path(v, &["body", "mutations"])).clear();
    });
    assert_eq!(kind, Kind::MutationsMismatch);
}

#[test]
fn candidate_support_missing_a_fact_refuses() {
    let kind = refusal("candidate", |v| {
        items(path(v, &["body", "support"])).pop();
    });
    assert_eq!(kind, Kind::SupportMismatch);
}

#[test]
fn a_place_outside_the_basis_root_refuses() {
    let kind = refusal("candidate", |v| {
        *path(v, &["body", "basis", "root", "world"]) = CanonicalValueV1::Bytes(b"other".to_vec());
    });
    assert_eq!(kind, Kind::ForeignRoot);
}

#[test]
fn work_over_the_declared_limit_refuses() {
    let kind = refusal("candidate", |v| {
        *path(v, &["body", "limits", "work"]) = CanonicalValueV1::Integer(0);
    });
    assert_eq!(kind, Kind::BoundExceeded);
}

#[test]
fn an_unknown_failure_code_refuses() {
    let kind = refusal("outcome", |v| {
        *path(v, &["body", "status", "failure", "code"]) = text("nope");
    });
    assert_eq!(kind, Kind::UnknownFailureCode);
}

#[test]
fn a_code_under_another_category_refuses() {
    let kind = refusal("outcome", |v| {
        *path(v, &["body", "status", "failure", "category"]) = text("conflict");
    });
    assert_eq!(kind, Kind::FailureCategoryMismatch);
}
