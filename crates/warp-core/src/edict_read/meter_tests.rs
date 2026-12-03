// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bounded-read kind's meter at the read core's component boundary
//! (ruling C011): what it removes from the shared meter, and how the read core
//! restores the caller's selection.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{decode, evaluate, ReadBasis, ReadError, ReadLimits, ReadView};
use crate::edict_pure::evaluate::{ByteStepMeter, Meter};
use crate::edict_pure::{EvaluationError, EvaluationLimits};
use crate::{
    make_node_id, make_type_id, AtomPayload, AttachmentValue, GraphStore, NodeKey, NodeRecord,
    WorldlineFrontier, WorldlineId, WorldlineState,
};
use echo_edict_canonical::CanonicalValueV1 as Value;

const PACKAGE_HEX: &str =
    include_str!("../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
/// The retained package's domain-framed digest (`MANIFEST.json`).
const PIN: &str = "8daf204e17c3dfd695043d009f15222aea2b3063164f867b9b5a22003ad7e4ed";

pub(super) fn limits() -> ReadLimits {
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

pub(super) fn program() -> super::model::Program {
    let pin = hex::decode(PIN).unwrap().try_into().unwrap();
    decode::package(&hex::decode(PACKAGE_HEX.trim()).unwrap(), pin, limits()).unwrap()
}

/// One `document` atom of `payload` at node `first`.
pub(super) fn frontier(payload: &[u8]) -> (WorldlineFrontier, NodeKey) {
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

pub(super) fn input(key: NodeKey, expected: &[u8]) -> Value {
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
        // Absolute anchors, so a charge lost from both meters alike is caught:
        // 67 steps under this kind's meter (the charge-site derivation above
        // `SUCCESS_STEPS`), and allocation 3588 + 8n: 11 cells of 64 bytes, 96
        // id bytes, 33 key bytes and n expected bytes per recursive input
        // charge, four such charges, delivery and the left Local giving
        // 3460 + 6n, plus 128 + 2n for the two result charges.
        let width = u64::try_from(n).unwrap();
        assert_eq!(bounded, SUCCESS_STEPS, "n = {n}: absolute steps");
        assert_eq!(
            bounded_allocated,
            3588 + 8 * width,
            "n = {n}: absolute allocation"
        );
    }
}

/// Runs the retained program as one read component of `meter`, as the
/// effect-frame read does, with the component's step and allocation limits
/// lowered by the host to `steps` and `allocation`.
fn component(
    meter: &mut Meter,
    expected: &[u8],
    steps: u64,
    allocation: u64,
) -> Result<(), ReadError> {
    let pin = hex::decode(PIN).unwrap().try_into().unwrap();
    let mut host = limits();
    host.evaluation.max_steps = steps;
    host.evaluation.max_allocated_bytes = allocation;
    let program = decode::package(&hex::decode(PACKAGE_HEX.trim()).unwrap(), pin, host).unwrap();
    let (frontier, key) = frontier(b"alpha");
    let aperture = [key];
    let mut view = &ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
    evaluate::run_with_meter(&program, input(key, expected), &mut view, meter).map(|_| ())
}

/// Outer limits, strictly above every component's, and 7 steps and 100 bytes
/// of prior usage.
const OUTER: (u64, u64) = (1_000_000, 10_000_000);
const PRIOR: (u64, u64) = (7, 100);
/// Component limits, strictly below the outer limits.
const COMPONENT: (u64, u64) = (500, 8_000);

fn frame_meter() -> Meter {
    let mut meter = Meter::new_atomic(EvaluationLimits {
        max_steps: OUTER.0,
        max_allocated_bytes: OUTER.1,
        ..limits().evaluation
    });
    meter.charge_steps(PRIOR.0).unwrap();
    meter.allocate(PRIOR.1).unwrap();
    meter
}

/// Steps of the retained program on payload `alpha`, derived by hand from the
/// charge sites under this kind's meter: input validation 6
/// (`edict_pure/evaluate.rs` `validate`: root, address, three ids, expected),
/// input charge 11 (`Meter::charge`, keys included), application basis 14
/// (two `Field`s, `Local`, recursive copy), read instruction 1
/// (`edict_read/evaluate.rs` instruction loop), address 13 (`Field`, `Local`,
/// copy), delivery 0, validation of the delivered bytes 1, `require` and its
/// comparison 2, left `Local` 2, right `Field` of `Local` 13: 63 when the guard
/// fails; on success, result `Local`, copy, validation and encoding charge add
/// 4: 67.
const GUARD_FAILURE_STEPS: u64 = 63;
const SUCCESS_STEPS: u64 = 67;
/// Allocation of the same runs, from the retained manifest's independently
/// recorded counters (`success` row of 5 bytes: 3628; guard row `alphX`:
/// least ceiling 3490). A hand derivation of every value cell is not given.
const SUCCESS_ALLOCATION: u64 = 3628;
const GUARD_FAILURE_ALLOCATION: u64 = 3490;

#[test]
fn read_meter_selection_restored_after_success() {
    let mut meter = frame_meter();
    assert_eq!(meter.ceilings(), OUTER);
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared);
    // One step below the program's need inside the component: refused, though
    // the outer limit allows it, so the component's limit was in force.
    let refused = component(&mut meter, b"alpha", SUCCESS_STEPS - 1, COMPONENT.1);
    assert_eq!(
        refused,
        Err(ReadError::Evaluation(EvaluationError::StepBudgetExceeded))
    );
    assert_eq!(meter.ceilings(), OUTER, "limits restored after the refusal");
    let mut meter = frame_meter();
    component(&mut meter, b"alpha", COMPONENT.0, COMPONENT.1).unwrap();
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared, "prior selection");
    assert_eq!(meter.ceilings(), OUTER, "effective limits restored");
    assert_eq!(
        meter.usage(),
        (PRIOR.0 + SUCCESS_STEPS, PRIOR.1 + SUCCESS_ALLOCATION),
        "prior usage kept and the component's added"
    );
}

#[test]
fn read_meter_selection_restored_after_error() {
    let mut meter = frame_meter();
    // The guard fails: `expected` differs from the payload.
    let error = component(&mut meter, b"alphX", COMPONENT.0, COMPONENT.1).unwrap_err();
    assert!(
        matches!(error, ReadError::Obstructed { .. }),
        "the guard obstructs: {error:?}"
    );
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared, "prior selection");
    assert_eq!(meter.ceilings(), OUTER, "effective limits restored");
    assert_eq!(
        meter.usage(),
        (
            PRIOR.0 + GUARD_FAILURE_STEPS,
            PRIOR.1 + GUARD_FAILURE_ALLOCATION
        ),
        "prior usage kept and the failed component's added"
    );
}

#[test]
fn read_meter_selection_already_bounded_read_is_kept() {
    let mut meter = frame_meter();
    meter
        .with_bounded_read(|meter| {
            component(meter, b"alpha", COMPONENT.0, COMPONENT.1).unwrap();
            assert_eq!(
                meter.byte_steps(),
                ByteStepMeter::BoundedRead,
                "after success"
            );
            component(meter, b"alphX", COMPONENT.0, COMPONENT.1).unwrap_err();
            assert_eq!(
                meter.byte_steps(),
                ByteStepMeter::BoundedRead,
                "after error"
            );
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(meter.byte_steps(), ByteStepMeter::Shared);
    assert_eq!(meter.ceilings(), OUTER);
}
