// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Characterization tests: they pin how oversized bounded-read fields are
//! treated TODAY. They claim no protection. In every case the outer
//! canonical decode has already materialized the whole value before any
//! check runs: decoding bounds no field's byte length before the outer
//! decode. flyingrobots/echo#1092 owns that bound, for every artifact kind.

use super::*;

const MIB: usize = 1024 * 1024;

fn decode_detail(bytes: &[u8]) -> String {
    let error = EchoOperationInvocation::from_canonical_bytes(bytes).expect_err("refused");
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
    error.to_string()
}

/// An 8 MiB `node_id` is refused by the 32-byte check after decoding.
#[test]
fn characterization_oversized_aperture_node_id_is_refused_after_decoding() {
    let bytes = with_aperture(vec![Value::Map(vec![
        (text("node_id"), Value::Bytes(vec![0x41; 8 * MIB])),
        (text("warp_id"), Value::Bytes(vec![0x31; 32])),
    ])]);
    let detail = decode_detail(&bytes);
    assert!(
        detail.contains("field node_id must be exactly 32 bytes"),
        "{detail}"
    );
}

/// A 1 MiB tariff identifier decodes: C005 sets no length, and no current
/// check refuses an unsupported tariff (tariff support belongs to invocation
/// admission, flyingrobots/echo#1055, out of scope for #1074).
#[test]
fn characterization_oversized_tariff_identifier_decodes() {
    let tariff = "t".repeat(MIB);
    let bytes = with_budget(|b| set(b, "tariff", text(&tariff)));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(invocation.semantic_budget().unwrap().tariff().len(), MIB);
}

/// 65,537 entries are refused by the count check after decoding.
#[test]
fn characterization_over_cardinality_aperture_is_refused_after_decoding() {
    let bytes = with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES + 1));
    let detail = decode_detail(&bytes);
    assert!(
        detail.contains("read aperture exceeds 65,536 entries"),
        "{detail}"
    );
}
