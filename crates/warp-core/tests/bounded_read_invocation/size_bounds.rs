// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Size bounds of the bounded-read fields, checked on the encoded bytes
//! before the canonical decoder copies any value (review of #1104).
//!
//! Each test asserts the pre-decode refusal's own detail. The pre-decode scan
//! reads only CBOR heads (major type and length); it never copies a value.
//! The post-decode checks produce different details, so a matching detail
//! shows the refusal happened before the canonical decoder materialised the
//! oversized value.

use super::*;

const MIB: usize = 1024 * 1024;

fn refusal_detail(bytes: &[u8]) -> String {
    let error = EchoOperationInvocation::from_canonical_bytes(bytes).expect_err("refused");
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
    error.to_string()
}

/// An 8 MiB `node_id`: refused from its byte-string header.
#[test]
fn oversized_aperture_node_id_is_refused_before_decoding() {
    let bytes = with_aperture(vec![Value::Map(vec![
        (text("node_id"), Value::Bytes(vec![0x41; 8 * MIB])),
        (text("warp_id"), Value::Bytes(vec![0x31; 32])),
    ])]);
    let detail = refusal_detail(&bytes);
    assert!(
        detail.contains("read aperture identifier header is not 32 bytes"),
        "{detail}"
    );
}

/// A 1 MiB tariff identifier: refused from its text header (at most
/// `MAX_TARIFF_IDENTIFIER_BYTES`).
#[test]
fn oversized_tariff_identifier_is_refused_before_decoding() {
    let bytes = with_budget(|b| set(b, "tariff", text(&"t".repeat(MIB))));
    let detail = refusal_detail(&bytes);
    assert!(
        detail.contains("semantic budget tariff header exceeds"),
        "{detail}"
    );
}

/// 65,537 entries: refused from the array header, before any entry is built.
#[test]
fn over_cardinality_aperture_is_refused_before_decoding() {
    let bytes = with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES + 1));
    let detail = refusal_detail(&bytes);
    assert!(
        detail.contains("read aperture header declares more than 65,536 entries"),
        "{detail}"
    );
}

/// A tariff at the limit still decodes.
#[test]
fn tariff_identifier_at_the_limit_decodes() {
    let tariff = "t".repeat(warp_core::MAX_TARIFF_IDENTIFIER_BYTES);
    let bytes = with_budget(|b| set(b, "tariff", text(&tariff)));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(invocation.semantic_budget().unwrap().tariff(), tariff);
}
