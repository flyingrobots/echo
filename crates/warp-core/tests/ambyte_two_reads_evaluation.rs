// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The standalone read evaluator over the retained two-read package
//! (flyingrobots/amblicit#411: two typed reads of distinct atoms, each
//! compared and guarded). The package is Echo's lowerer's output for the
//! compiler's request; its test in `echo-edict-provider-lowerer` ties the
//! bytes to both.
#![cfg(feature = "trusted_runtime")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use echo_edict_canonical::{
    digest_canonical_value_bytes_v1 as digest, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use warp_core::edict_pure::EvaluationLimits;
use warp_core::edict_read::{
    evaluate, ReadBasis, ReadError, ReadLimits, ReadObstruction, ReadResult, ReadView,
};
use warp_core::{
    make_node_id, make_type_id, AtomPayload, AttachmentValue, GraphStore, NodeKey, NodeRecord,
    WorldlineFrontier, WorldlineId, WorldlineState,
};

const PACKAGE_HEX: &str =
    include_str!("fixtures/ambyte-two-reads/executable-operation-package.hex");

fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Value::Text(key.into()), value))
            .collect(),
    )
}

/// The host limits of the retained single-read evaluator run
/// (`ambyte-node-atom-read/MANIFEST.json`), with room for two reads.
fn limits() -> ReadLimits {
    ReadLimits {
        evaluation: EvaluationLimits {
            max_package_bytes: 65_536,
            max_input_bytes: 2_097_152,
            max_steps: 4_194_304,
            max_allocated_bytes: 16_777_216,
            max_output_bytes: 8_388_608,
        },
        max_reads: 64,
        max_read_bytes: 2_097_152,
    }
}

/// A store holding a `document` atom at `first` and, when given, at `second`.
fn frontier(first: &[u8], second: Option<&[u8]>) -> (WorldlineFrontier, [NodeKey; 2]) {
    let mut store = GraphStore::default();
    let root = make_node_id("first");
    for (name, payload) in [("first", Some(first)), ("second", second)] {
        let Some(payload) = payload else { continue };
        let id = make_node_id(name);
        store.insert_node(
            id,
            NodeRecord {
                ty: make_type_id("node"),
            },
        );
        store.set_node_attachment(
            id,
            Some(AttachmentValue::Atom(AtomPayload {
                type_id: make_type_id("document"),
                bytes: payload.to_vec().into(),
            })),
        );
    }
    let warp_id = store.warp_id();
    let key = |name: &str| NodeKey {
        warp_id,
        local_id: make_node_id(name),
    };
    let keys = [key("first"), key("second")];
    let state = WorldlineState::from_root_store(store, root).unwrap();
    (
        WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
        keys,
    )
}

fn run(
    stored: (&[u8], Option<&[u8]>),
    expected: (&[u8], &[u8]),
    limits: ReadLimits,
) -> Result<ReadResult, ReadError> {
    let (frontier, keys) = frontier(stored.0, stored.1);
    let mut aperture = keys.to_vec();
    aperture.sort();
    let view = ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
    let address = |key: &NodeKey| {
        record([
            ("warpId", Value::Bytes(key.warp_id.0.to_vec())),
            ("nodeId", Value::Bytes(key.local_id.0.to_vec())),
            ("typeId", Value::Bytes(make_type_id("document").0.to_vec())),
        ])
    };
    let input = encode(&record([
        ("first", address(&keys[0])),
        ("firstExpected", Value::Bytes(expected.0.to_vec())),
        ("second", address(&keys[1])),
        ("secondExpected", Value::Bytes(expected.1.to_vec())),
    ]))
    .unwrap();
    let package = hex::decode(PACKAGE_HEX.trim()).unwrap();
    let value = echo_edict_canonical::decode_canonical_cbor_v1(&package).unwrap();
    let pin = digest("echo.operation-package/v1", &value).unwrap();
    evaluate(&package, pin, &input, &view, limits)
}

#[test]
fn two_reads_succeed_and_return_the_second_atom() {
    let result = run((b"alpha", Some(b"abc")), (b"alpha", b"abc"), limits()).unwrap();
    assert_eq!(result.reads, 2);
    assert_eq!(result.read_bytes, 8);
    let output = echo_edict_canonical::decode_canonical_cbor_v1(&result.output).unwrap();
    assert_eq!(output, Value::Bytes(b"abc".to_vec()));
}

#[test]
fn two_empty_atoms_succeed() {
    let result = run((b"", Some(b"")), (b"", b""), limits()).unwrap();
    assert_eq!((result.reads, result.read_bytes), (2, 0));
}

#[test]
fn a_missing_second_atom_obstructs_after_two_attempts() {
    let error = run((b"alpha", None), (b"alpha", b"abc"), limits()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Obstructed { coordinate, cause: ReadObstruction::Missing }
            if coordinate == "text.FactMissing"),
        "{error:?}"
    );
}

#[test]
fn a_failed_first_guard_never_reads_the_second_atom() {
    // The second node is absent: were it read first the error would be
    // `Missing`; the guard's obstruction names the first comparison.
    let error = run((b"alpha", None), (b"bravo", b"abc"), limits()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Obstructed { coordinate, cause: ReadObstruction::Guard }
            if coordinate == "text.BasisNotCanonical"),
        "{error:?}"
    );
}

#[test]
fn the_read_ceiling_counts_both_reads() {
    let mut one = limits();
    one.max_reads = 1;
    let error = run((b"alpha", Some(b"abc")), (b"alpha", b"abc"), one).unwrap_err();
    assert!(matches!(error, ReadError::ReadCountExceeded), "{error:?}");
    let mut two = limits();
    two.max_reads = 2;
    assert!(run((b"alpha", Some(b"abc")), (b"alpha", b"abc"), two).is_ok());
}
