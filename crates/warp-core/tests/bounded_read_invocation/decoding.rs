// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Decoding: the golden, the malformed table, well-formed edges and the
//! other kinds' unchanged invocations.

use super::*;

#[test]
fn golden_package_id_is_the_fixture_package_id() {
    let golden = golden();
    assert_eq!(golden.len(), 926, "hand-encoded golden length");
    assert_eq!(
        hex(&golden[GOLDEN_PACKAGE_ID_OFFSET..GOLDEN_PACKAGE_ID_OFFSET + 32]),
        hex(&fixture_package_id()),
        "the golden names the retained package"
    );
}

/// Every field of the golden, as the doc comment of [`GOLDEN_HEX`] lists it.
#[test]
fn golden_decodes_to_every_field() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    assert_eq!(invocation.kind(), "compiler-produced-bounded-read/v1");
    assert_eq!(invocation.package_id().as_hash(), fixture_package_id());
    assert_eq!(invocation.operation_coordinate(), COORDINATE);
    assert_eq!(invocation.authority_grant_identity(), [0x11; 32]);
    assert_eq!(
        invocation.delegated_budget(),
        EchoOperationBudgetV1::new(1, 1, 0)
    );
    let basis = invocation.evaluation_basis();
    assert_eq!(basis.application_basis().schema_identity(), [0x21; 32]);
    assert_eq!(basis.application_basis().value_identity(), [0x22; 32]);
    assert_eq!(basis.commit_global_tick(), None);
    assert_eq!(basis.commit_id(), [0x23; 32]);
    assert_eq!(*basis.writer_head().head_id.as_bytes(), [0x24; 32]);
    assert_eq!(basis.state_root(), [0x25; 32]);
    assert_eq!(*basis.writer_head().worldline_id.as_bytes(), [0x26; 32]);
    assert_eq!(basis.worldline_tick().as_u64(), 0);
    assert_eq!(invocation.application_input_bytes(), Some(&[0xa0][..]));
    let budget = invocation.semantic_budget().expect("a bounded read has B");
    assert_eq!(budget.tariff(), "ambyte-tariff/2");
    assert_eq!(budget.units(), 1_048_584);
    assert_eq!(
        invocation
            .read_aperture()
            .expect("a bounded read has an aperture")
            .entries(),
        &[aperture_key(0x31, 0x41), aperture_key(0x31, 0x42)]
    );
    assert_eq!(invocation.anchor_node(), None, "C006: no node anchor");
}

/// Identity is the domain hash of the exact bytes under
/// `echo:operation-invocation:v1\0` (C006, receipt scope), and the encoder
/// reproduces the hand-encoded bytes.
#[test]
fn golden_reencodes_exactly_and_has_the_recipe_identity() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    assert_eq!(
        hex(&invocation.to_canonical_bytes().unwrap()),
        hex(&golden())
    );
    assert_eq!(
        invocation.identity().unwrap().as_hash(),
        domain_hash(b"echo:operation-invocation:v1\0", &golden())
    );
}

/// Ruling C022: an effect invocation under the Ambyte profile carries its
/// semantic budget `B`, so decoding keeps it instead of refusing it as C005
/// once did.
#[test]
fn effect_invocation_with_semantic_budget_decodes() {
    let bytes = other_kind_with(effect_invocation(), "semantic_budget");
    EchoOperationInvocation::from_canonical_bytes(&bytes)
        .expect("an effect invocation carries its semantic budget (C022)");
}

malformed! {
    // C006: exactly ten fields; each missing one is refused.
    missing_schema: mutated(|v| remove(v, "schema")) => InvalidStructure, "C006 ten fields";
    missing_kind: mutated(|v| remove(v, "kind")) => InvalidStructure, "C006 ten fields";
    missing_authority_grant_identity: mutated(|v| remove(v, "authority_grant_identity")) => InvalidStructure, "C006 ten fields";
    missing_delegated_budget: mutated(|v| remove(v, "delegated_budget")) => InvalidStructure, "C006 ten fields";
    missing_evaluation_basis: mutated(|v| remove(v, "evaluation_basis")) => InvalidStructure, "C006 ten fields";
    missing_operation_coordinate: mutated(|v| remove(v, "operation_coordinate")) => InvalidStructure, "C006 ten fields";
    missing_package_id: mutated(|v| remove(v, "package_id")) => InvalidStructure, "C006 ten fields";
    missing_application_input_bytes: mutated(|v| remove(v, "application_input_bytes")) => InvalidStructure, "C006 application_input_bytes required";
    missing_semantic_budget: mutated(|v| remove(v, "semantic_budget")) => InvalidStructure, "C005 Ambyte-profile invocation without semantic_budget";
    missing_read_aperture: mutated(|v| remove(v, "read_aperture")) => InvalidStructure, "C006 read_aperture required";

    // C006: any other field set is refused.
    eleventh_unknown_field: mutated(|v| insert(v, text("unknown_field"), Value::Integer(0))) => InvalidStructure, "C006 exact field set";
    bounded_read_invocation_with_node_id_is_refused: mutated(|v| insert(v, text("node_id"), Value::Bytes(vec![0x41; 32]))) => InvalidStructure, "C006 node_id must never appear";
    with_warp_id: mutated(|v| insert(v, text("warp_id"), Value::Bytes(vec![0x31; 32]))) => InvalidStructure, "C006 warp_id must never appear";
    with_replacement_bytes: mutated(|v| insert(v, text("replacement_bytes"), Value::Bytes(vec![]))) => InvalidStructure, "C006 replacement_bytes must never appear";

    // Each field with the wrong CBOR type.
    schema_not_text: mutated(|v| set(v, "schema", Value::Integer(1))) => InvalidStructure, "schema is text";
    kind_not_text: mutated(|v| set(v, "kind", Value::Integer(1))) => InvalidStructure, "kind is text";
    authority_grant_identity_not_bytes: mutated(|v| set(v, "authority_grant_identity", text("grant"))) => InvalidStructure, "32 bytes";
    delegated_budget_not_map: mutated(|v| set(v, "delegated_budget", Value::Bytes(vec![]))) => InvalidStructure, "budget map";
    evaluation_basis_not_map: mutated(|v| set(v, "evaluation_basis", Value::Array(vec![]))) => InvalidStructure, "basis map";
    operation_coordinate_not_text: mutated(|v| set(v, "operation_coordinate", Value::Bytes(vec![1]))) => InvalidStructure, "coordinate text";
    package_id_not_bytes: mutated(|v| set(v, "package_id", text("package"))) => InvalidStructure, "32 bytes";
    application_input_bytes_not_bytes: mutated(|v| set(v, "application_input_bytes", text("input"))) => InvalidStructure, "C006 input bytes";
    semantic_budget_not_map: mutated(|v| set(v, "semantic_budget", Value::Integer(1))) => InvalidStructure, "C005 Table 25 map";
    read_aperture_not_array: mutated(|v| set(v, "read_aperture", Value::Map(vec![]))) => InvalidStructure, "C006 aperture array";

    // C005: a missing, extra or mistyped key; an empty tariff; units out of range.
    semantic_budget_without_tariff: with_budget(|b| remove(b, "tariff")) => InvalidStructure, "C005 missing key";
    semantic_budget_without_units: with_budget(|b| remove(b, "units")) => InvalidStructure, "C005 missing key";
    semantic_budget_with_extra_key: with_budget(|b| insert(b, text("extra"), Value::Integer(0))) => InvalidStructure, "C005 extra key";
    semantic_budget_tariff_not_text: with_budget(|b| set(b, "tariff", Value::Integer(2))) => InvalidStructure, "C005 mistyped key";
    semantic_budget_units_not_integer: with_budget(|b| set(b, "units", text("1048584"))) => InvalidStructure, "C005 mistyped key";
    semantic_budget_key_not_text: with_budget(|b| { remove(b, "units"); insert(b, Value::Bytes(b"units".to_vec()), Value::Integer(1)); }) => InvalidStructure, "C005 mistyped key";
    semantic_budget_empty_tariff: with_budget(|b| set(b, "tariff", text(""))) => InvalidStructure, "C005 empty tariff";
    semantic_budget_negative_units: with_budget(|b| set(b, "units", Value::Integer(-1))) => InvalidStructure, "C005 units negative";
    // 2^64 is not a CBOR major-0 integer; the only encoding is a bignum tag,
    // which the canonical profile does not support (`UnsupportedCbor`).
    semantic_budget_units_above_u64: edited("65756e6974731a00100008", "65756e697473c249010000000000000000") => MalformedCanonicalBytes, "C005 units above 2^64 - 1; Table 30 UnsupportedCbor";

    // C006: strictly ascending NodeKey order (warp, then node), at most 65,536.
    aperture_out_of_order: with_aperture(vec![aperture_entry([0x31; 32], [0x42; 32]), aperture_entry([0x31; 32], [0x41; 32])]) => InvalidStructure, "C006 strictly ascending";
    aperture_out_of_order_by_warp: with_aperture(vec![aperture_entry([0x32; 32], [0x41; 32]), aperture_entry([0x31; 32], [0x42; 32])]) => InvalidStructure, "C006 warp first";
    aperture_duplicate: with_aperture(vec![aperture_entry([0x31; 32], [0x41; 32]), aperture_entry([0x31; 32], [0x41; 32])]) => InvalidStructure, "C006 strictly ascending";
    aperture_above_65536_entries: with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES + 1)) => InvalidStructure, "C006 at most 65,536";
    aperture_entry_without_warp_id: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 32]))])]) => InvalidStructure, "C006 {node_id, warp_id}";
    aperture_entry_with_extra_key: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 32])), (text("warp_id"), Value::Bytes(vec![0x31; 32])), (text("type_id"), Value::Bytes(vec![0; 32]))])]) => InvalidStructure, "C006 {node_id, warp_id}";
    aperture_entry_short_node_id: with_aperture(vec![Value::Map(vec![(text("node_id"), Value::Bytes(vec![0x41; 31])), (text("warp_id"), Value::Bytes(vec![0x31; 32]))])]) => InvalidStructure, "C006 32 bytes";
    aperture_entry_not_map: with_aperture(vec![Value::Bytes(vec![0x41; 32])]) => InvalidStructure, "C006 maps";

    // Non-canonical encodings (Table 30 as amended).
    non_minimal_integer: edited("65756e6974731a00100008", "65756e6974731b0000000000100008") => NonCanonical, "Table 30: NonCanonical";
    indefinite_length_array: indefinite_aperture() => MalformedCanonicalBytes, "Table 30: UnsupportedCbor";
    unsorted_map_keys: edited(&format!("aa{KIND_ENTRY}{SCHEMA_ENTRY}"), &format!("aa{SCHEMA_ENTRY}{KIND_ENTRY}")) => NonCanonical, "Table 30: NonCanonical";
    duplicate_map_keys: edited(&format!("aa{KIND_ENTRY}"), &format!("ab{KIND_ENTRY}{KIND_ENTRY}")) => MalformedCanonicalBytes, "Table 30: DuplicateMapKey";
}

#[test]
fn units_zero_decodes() {
    let bytes = with_budget(|b| set(b, "units", Value::Integer(0)));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.semantic_budget().unwrap().units(),
        0,
        "C005: units = 0 is well formed"
    );
}

#[test]
fn units_max_decodes() {
    let bytes = with_budget(|b| set(b, "units", Value::Integer(u64::MAX.into())));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.semantic_budget().unwrap().units(),
        u64::MAX,
        "C005: 0 ..= 2^64 - 1"
    );
}

#[test]
fn empty_aperture_decodes() {
    let invocation = EchoOperationInvocation::from_canonical_bytes(&with_aperture(vec![])).unwrap();
    assert!(
        invocation.read_aperture().unwrap().entries().is_empty(),
        "C006: possibly empty"
    );
}

#[test]
fn aperture_of_65536_entries_decodes() {
    let bytes = with_aperture(ascending_aperture(MAX_READ_APERTURE_ENTRIES));
    let invocation = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
    assert_eq!(
        invocation.read_aperture().unwrap().entries().len(),
        65_536,
        "C006: at most 65,536"
    );
}

#[test]
fn compare_and_set_invocation_is_unchanged() {
    assert_unchanged(
        &unhex(COMPARE_AND_SET_HEX),
        "anchored-node-attachment-compare-and-set/v1",
    );
}

#[test]
fn create_if_absent_invocation_is_unchanged() {
    assert_unchanged(
        &unhex(CREATE_IF_ABSENT_HEX),
        "anchored-node-attachment-create-if-absent/v1",
    );
}

#[test]
fn effect_invocation_is_unchanged() {
    assert_unchanged(&effect_invocation(), "edict-effect-program/v1");
}

malformed! {
    // C005: an invocation under any other profile with `semantic_budget`
    // (an effect invocation carries it under C022; see below);
    // C006: any other field set is refused.
    compare_and_set_with_semantic_budget: other_kind_with(unhex(COMPARE_AND_SET_HEX), "semantic_budget") => InvalidStructure, "C005 other kind";
    compare_and_set_with_read_aperture: other_kind_with(unhex(COMPARE_AND_SET_HEX), "read_aperture") => InvalidStructure, "C006 other kind";
    create_if_absent_with_semantic_budget: other_kind_with(unhex(CREATE_IF_ABSENT_HEX), "semantic_budget") => InvalidStructure, "C005 other kind";
    create_if_absent_with_read_aperture: other_kind_with(unhex(CREATE_IF_ABSENT_HEX), "read_aperture") => InvalidStructure, "C006 other kind";
    effect_with_read_aperture: other_kind_with(effect_invocation(), "read_aperture") => InvalidStructure, "C006 other kind";
}

/// Issue Test Plan, "mutated-golden run finds no panic": every truncation
/// of the golden and every single-byte change by XOR with `01`, `80` and
/// `ff` decodes to a value or a typed refusal. Exhaustive and deterministic.
#[test]
fn mutated_golden_never_panics() {
    let golden = golden();
    for length in 0..golden.len() {
        assert!(
            EchoOperationInvocation::from_canonical_bytes(&golden[..length]).is_err(),
            "truncation to {length} bytes is refused"
        );
    }
    for offset in 0..golden.len() {
        for mask in [0x01_u8, 0x80, 0xff] {
            let mut bytes = golden.clone();
            bytes[offset] ^= mask;
            // Decodes to a value or a typed refusal; neither panics.
            let _ = EchoOperationInvocation::from_canonical_bytes(&bytes);
        }
    }
}
