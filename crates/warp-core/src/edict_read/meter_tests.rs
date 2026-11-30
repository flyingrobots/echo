// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bounded-read kind's meter at the read core's component boundary
//! (ruling C011): what it removes from the shared meter, and how the read core
//! restores the caller's selection.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{decode, evaluate, ReadBasis, ReadError, ReadLimits, ReadView};
use crate::edict_pure::evaluate::{ByteStepMeter, Meter};
use crate::edict_pure::EvaluationLimits;
use crate::{
    make_node_id, make_type_id, AtomPayload, AttachmentValue, GraphStore, NodeKey, NodeRecord,
    WorldlineFrontier, WorldlineId, WorldlineState,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

const PACKAGE_HEX: &str =
    include_str!("../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
/// The retained package's domain-framed digest (`MANIFEST.json`).
const PIN: &str = "a2ae35d39ae74a26da916544464529bc6c7af32a76b6e6f354ef79c5063ab109";

fn limits() -> ReadLimits {
    ReadLimits {
        evaluation: EvaluationLimits {
            max_package_bytes: 65536,
            max_input_bytes: 2_097_152,
            max_steps: 4_194_304,
            max_allocated_bytes: 16_777_216,
            max_output_bytes: 8_388_608,
        },
        max_reads: 64,
        max_read_bytes: 1_048_576,
    }
}

fn program() -> super::model::Program {
    let pin = hex::decode(PIN).unwrap().try_into().unwrap();
    decode::package(&hex::decode(PACKAGE_HEX.trim()).unwrap(), pin, limits()).unwrap()
}

/// One `document` atom of `payload` at node `first`.
fn frontier(payload: &[u8]) -> (WorldlineFrontier, NodeKey) {
    let mut store = GraphStore::default();
    let id = make_node_id("first");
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
    let key = NodeKey {
        warp_id: store.warp_id(),
        local_id: id,
    };
    let state = WorldlineState::from_root_store(store, id).unwrap();
    (
        WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
        key,
    )
}

fn input(key: NodeKey, expected: &[u8]) -> Value {
    let text = |name: &str| Value::Text(name.into());
    Value::Map(vec![
        (
            text("address"),
            Value::Map(vec![
                (text("warpId"), Value::Bytes(key.warp_id.0.to_vec())),
                (text("nodeId"), Value::Bytes(key.local_id.0.to_vec())),
                (
                    text("typeId"),
                    Value::Bytes(make_type_id("document").0.to_vec()),
                ),
            ]),
        ),
        (text("expected"), Value::Bytes(expected.to_vec())),
    ])
}

/// Runs the retained program on an `n`-byte payload, with an equal expected
/// value, through the read core's body under the meter as given (no kind
/// selection) and through its component under this kind's meter.
fn steps_under_both_meters(n: usize) -> (u64, u64, u64, u64) {
    let program = program();
    let payload = vec![b'a'; n];
    let (frontier, key) = frontier(&payload);
    let aperture = [key];
    let mut view = &ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
    let mut shared = Meter::new(program.limits.evaluation);
    let shared_result =
        evaluate::run_body(&program, input(key, &payload), &mut view, &mut shared).unwrap();
    let mut bounded = Meter::new(program.limits.evaluation);
    let bounded_result =
        evaluate::run_component(&program, input(key, &payload), &mut view, &mut bounded).unwrap();
    (
        shared_result.steps,
        bounded_result.steps,
        shared_result.allocated_bytes,
        bounded_result.allocated_bytes,
    )
}

/// Every step charge other than read delivery and bytes equality is the
/// shared meter's. The retained program passes two per-byte step sites under
/// the shared meter: node-atom delivery (`edict_read/evaluate.rs`,
/// `charge_delivered_bytes`, `n` steps) and its one bytes equality
/// (`edict_pure/evaluate.rs`, the `Comparison::Equal` bytes arm, `max(n, n) =
/// n` steps). So the shared count exceeds this kind's by exactly `2n`, and
/// every other site (instruction and expression steps, value charges,
/// validation, result encoding) contributes the same to both.
#[test]
fn bounded_read_meter_keeps_non_byte_charges() {
    for n in [0_usize, 1, 5, 64, 4096] {
        let (shared, bounded, shared_allocated, bounded_allocated) = steps_under_both_meters(n);
        let removed = 2 * u64::try_from(n).unwrap();
        assert_eq!(
            shared - bounded,
            removed,
            "n = {n}: shared {shared}, bounded-read {bounded}"
        );
        assert_eq!(
            shared_allocated, bounded_allocated,
            "n = {n}: allocation is unchanged"
        );
    }
}

/// Runs the retained program as one read component of `meter`, as the
/// effect-frame read does.
fn component(meter: &mut Meter, payload: &[u8], expected: &[u8]) -> Result<u64, ReadError> {
    let program = program();
    let (frontier, key) = frontier(payload);
    let aperture = [key];
    let mut view = &ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
    evaluate::run_with_meter(&program, input(key, expected), &mut view, meter)
        .map(|_| meter.usage().0)
}

fn frame_meter() -> Meter {
    let mut meter = Meter::new_atomic(EvaluationLimits {
        max_steps: 1_000_000,
        max_allocated_bytes: 10_000_000,
        ..limits().evaluation
    });
    meter.charge_steps(7).unwrap();
    meter.allocate(100).unwrap();
    meter
}

#[test]
fn read_meter_selection_restored_after_success() {
    let mut meter = frame_meter();
    let ceilings = meter.ceilings();
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared);
    let steps = component(&mut meter, b"alpha", b"alpha").unwrap();
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared, "prior selection");
    assert_eq!(meter.ceilings(), ceilings, "effective limits restored");
    assert!(steps > 7, "accumulated steps kept and grown: {steps}");
    assert!(
        meter.usage().1 > 100,
        "accumulated allocation kept and grown"
    );
}

#[test]
fn read_meter_selection_restored_after_error() {
    let mut meter = frame_meter();
    let ceilings = meter.ceilings();
    let before = meter.usage();
    // The guard fails: `expected` differs from the payload.
    let error = component(&mut meter, b"alpha", b"alphX").unwrap_err();
    assert!(
        matches!(error, ReadError::Obstructed { .. }),
        "the guard obstructs: {error:?}"
    );
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared, "prior selection");
    assert_eq!(meter.ceilings(), ceilings, "effective limits restored");
    let after = meter.usage();
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "usage kept: {after:?}"
    );
}

#[test]
fn read_meter_selection_already_bounded_read_is_kept() {
    let mut meter = frame_meter();
    let ceilings = meter.ceilings();
    meter
        .with_bounded_read(|meter| {
            component(meter, b"alpha", b"alpha").unwrap();
            assert_eq!(
                meter.byte_steps(),
                ByteStepMeter::BoundedRead,
                "after success"
            );
            component(meter, b"alpha", b"alphX").unwrap_err();
            assert_eq!(
                meter.byte_steps(),
                ByteStepMeter::BoundedRead,
                "after error"
            );
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared);
    assert_eq!(meter.ceilings(), ceilings);
}
