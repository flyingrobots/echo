// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1321: a failing `require` whose reason carries a payload,
//! through one real `tick_once`, on both cost schedules.
//!
//! Ambyte `4805882c` built `link` with
//! `let n: U64 = 11u64; require n < 9u64 else fx.Traced({ at: n, k: 3u64 });`
//! after its edge write (`tests/fixtures/edict-effect-require-payload`), and
//! the same program with the payload-free reason `fx.SourceMissing`
//! (`edict-effect-require-reason`). Each has a `-shared` twin compiled under
//! `edict.core-cost/v2`. The guard always fails.
//!
//! The compiler's `effectBound` prices the payload on the failing path
//! (amblicit#446, TIR-TP-206): 2,674 for `link`, 13 for the `let`, 41 for the
//! `require`, so 2,728 without a payload, and 13 more for the payload's
//! `3u64` (`at: n` reads a local, 0), so 2,741.
//!
//! The issue asked for the receipt to equal the carried bound. It cannot: the
//! bound is one constant over every path, priced with the read at its
//! maximum, while a run reads the edges that exist, and above its edge
//! bound the read refuses first: the reason payload is never built, though
//! the tariff-only continuation still charges the `require` condition and
//! the guard event. Ruled on
//! flyingrobots/echo#1321 (without counsel; codex re-review queued): the test
//! checks what the cost standard requires of a run instead. The receipt
//! carries the frame's exact charge. That charge never exceeds the carried
//! bound on any edge count the read admits. The payload adds exactly its
//! static price, 13, to the charge of the same run without it.

use super::*;

/// The compiler's `effectBound` with the payload-free reason: 2,674 + 13 + 41.
const REASON_BOUND: u64 = 2_728;
/// The compiler's `effectBound` with the one-constant payload: 2,728 + 13.
const PAYLOAD_BOUND: u64 = 2_741;
/// The payload's price in the compiler's bound: the `3u64` constant, 5 + 8.
const PAYLOAD_PRICE: u64 = 13;
/// The payload run's charge on 0 to 5 source edges, the same on both
/// schedules. Pinned so a drift that moves both programs alike still shows.
const PAYLOAD_CHARGES: [u64; 6] = [2_485, 2_314, 2_378, 2_442, 2_506, 1_675];
/// The most `E` edges the read admits before it refuses with
/// `EdgeBoundExceeded`.
const ADMITTED_EDGES: u8 = 4;
/// The payload `{ at: 11, k: 3 }` in canonical CBOR (`k` sorts before `at`:
/// `a2 61 6b 03 62 61 74 0b`), as the refusal's detail renders it.
const PAYLOAD_DETAIL: &str = "payload: [162, 97, 107, 3, 98, 97, 116, 11]";

const COPYING_PAYLOAD: &str = include_str!(
    "../../../tests/fixtures/edict-effect-require-payload/require-payload-executable-operation-package.hex"
);
const SHARED_PAYLOAD: &str = include_str!(
    "../../../tests/fixtures/edict-effect-require-payload-shared/require-payload-shared-executable-operation-package.hex"
);
const COPYING_REASON: &str = include_str!(
    "../../../tests/fixtures/edict-effect-require-reason/require-reason-executable-operation-package.hex"
);
const SHARED_REASON: &str = include_str!(
    "../../../tests/fixtures/edict-effect-require-reason-shared/require-reason-shared-executable-operation-package.hex"
);

/// The retained bytes and their framed package identity.
fn package(hex_text: &str) -> (Vec<u8>, Hash) {
    let bytes = hex::decode(hex_text.trim()).expect("retained hex");
    let identity = hash(b"echo:operation-package:v1\0", &bytes);
    (bytes, identity)
}

/// The constant bound the compiler carried in the envelope's
/// `effect_profile`.
fn carried_bound(hex_text: &str) -> u64 {
    let (bytes, _) = package(hex_text);
    let mut package = decode_canonical_cbor_v1(&bytes).expect("canonical package");
    let Value::Bytes(envelope) = field(&mut package, "program").clone() else {
        panic!("the program envelope is bytes");
    };
    let mut envelope = decode_canonical_cbor_v1(&envelope).expect("canonical envelope");
    let profile = field(&mut envelope, "effect_profile");
    assert_eq!(field(profile, "tariff"), &t(TARIFF));
    let bound = field(profile, "bound");
    assert_eq!(field(bound, "form"), &t("constant"));
    let Value::Integer(units) = *field(bound, "units") else {
        panic!("the bound's units are an integer");
    };
    u64::try_from(units).expect("a u64 bound")
}

/// `SOURCE` with `edges` `E` edges to `TARGET`, and `FROM` to link from.
fn state_with(edges: u8) -> WorldlineState {
    let mut store = GraphStore::new(ROOT_WARP);
    store.insert_node(ROOT, NodeRecord { ty: PORTAL_TYPE });
    for node in [SOURCE, TARGET, FROM] {
        store.insert_node(node, NodeRecord { ty: NODE_TYPE });
    }
    for index in 0..edges {
        store.insert_edge(
            SOURCE,
            EdgeRecord {
                id: EdgeId([0x70 + index; 32]),
                from: SOURCE,
                to: TARGET,
                ty: EDGE_TYPE,
            },
        );
    }
    WorldlineState::from_root_store(store, ROOT).expect("root state")
}

/// The package installed unchanged on `edges` source edges, with `B = U`.
fn installed_on(
    hex_text: &str,
    edges: u8,
) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    let (mut host, head) = try_bare_host_on(None, state_with(edges)).expect("host");
    let (bytes, identity) = package(hex_text);
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ))
        .with_maximum_effect_units(carried_bound(hex_text));
    let admitted = host
        .admit_echo_operation_package(&policy, bytes)
        .expect("the compiler-built package is admitted unchanged");
    let installed = host
        .install_admitted_echo_operation_package(admitted)
        .expect("installation recomputes the compiler's U");
    (host, head, installed)
}

/// The link invocation with its semantic budget set to `units`.
fn invocation_with_budget(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    units: u64,
) -> Vec<u8> {
    let mut value =
        decode_canonical_cbor_v1(&invocation(host, head, installed)).expect("canonical invocation");
    *field(&mut value, "semantic_budget") = map(vec![
        ("tariff", t(TARIFF)),
        ("units", Value::Integer(i128::from(units))),
    ]);
    encode_canonical_cbor_v1(&value).unwrap()
}

/// The charge the host's own evaluation frame reports for the same run, on
/// the same parent, before any Tick.
fn frame_charge(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
) -> u64 {
    let program = installed
        .program()
        .as_effect_program()
        .expect("an effect program")
        .clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    let mut frame = host
        .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
        .expect("frame")
        .with_footprint_law(program.footprint_law().clone())
        .expect("law");
    let refused = frame.evaluate_effect(
        &program,
        &input(),
        &[TypedNodeRead {
            node: NodeKey {
                warp_id: ROOT_WARP,
                local_id: SOURCE,
            },
            absent_node_type: NODE_TYPE,
        }],
    );
    assert!(refused.is_err(), "the guard fails in the frame too");
    frame.tariff_charge().expect("no overflow")
}

/// One real Tick of `hex_text` on `edges` source edges. Checks that the
/// refusal carries `reason`, its receipt entry is an obstruction, nothing is
/// published, and the receipt's charge is the frame's. Returns that charge.
fn refused_charge(hex_text: &str, edges: u8, reason: &str) -> u64 {
    refused_charge_with(hex_text, edges, &[reason])
}

/// As [`refused_charge`], checking that the refusal's detail carries every
/// one of `details` (the reason, and the payload when there is one).
fn refused_charge_with(hex_text: &str, edges: u8, details: &[&str]) -> u64 {
    let (mut host, head, installed) = installed_on(hex_text, edges);
    let expected = frame_charge(&host, head, &installed);
    let invocation = invocation_with_budget(&host, head, &installed, carried_bound(hex_text));
    let submission = submit(&mut host, head, invocation);
    host.tick_once().expect("the Tick runs");

    let outcome = effect_outcome(&host, &submission);
    let EchoOperationEffectArmV1::EvaluationRefused(refusal) = outcome.arm() else {
        panic!("the failing guard refuses: {outcome:?}");
    };
    assert_eq!(
        refusal.stage(),
        crate::EchoOperationEffectEvaluationStageV1::Evaluation
    );
    for detail in details {
        assert!(
            refusal.detail().contains(detail),
            "the refusal carries {detail}: {refusal:?}"
        );
    }
    assert_eq!(outcome.charge().tariff(), TARIFF);
    assert_eq!(
        outcome.charge().units(),
        Some(expected),
        "the receipt carries the frame's exact charge"
    );
    let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) = outcome.coordinate() else {
        panic!("the refusal is decided in the Tick: {outcome:?}");
    };
    let receipt = crate::ProvenanceStore::entry(
        host.provenance(),
        head.worldline_id,
        crate::WorldlineTick::ZERO,
    )
    .expect("the Tick is retained")
    .tick_receipt
    .expect("a scheduler Tick retains its receipt");
    assert_eq!(
        receipt.entries()[coordinate.member_index() as usize].disposition,
        crate::TickReceiptDisposition::Rejected(
            crate::TickReceiptRejection::ExecutableOperationObstruction
        ),
        "the refusal's entry is an obstruction"
    );
    assert!(
        root_store(&host, head)
            .edges_from(&FROM)
            .all(|edge| edge.id != new_edge()),
        "the staged link is not published"
    );
    expected
}

/// The schedule's two packages: their carried bounds are the compiler's,
/// and on every edge count the read admits, the payload run's receipt
/// charge is at most its bound and exceeds the payload-free run's by
/// exactly the payload's price; above the edge bound both refuse within
/// their bounds.
/// Returns the payload run's charge on 0 to 5 edges.
fn payload_charges_its_price(payload: &str, reason: &str) -> Vec<u64> {
    assert_eq!(carried_bound(reason), REASON_BOUND);
    assert_eq!(carried_bound(payload), PAYLOAD_BOUND);
    let mut charges = Vec::new();
    for edges in 0..=ADMITTED_EDGES {
        let with_payload = refused_charge_with(payload, edges, &["fx.Traced", PAYLOAD_DETAIL]);
        let without = refused_charge(reason, edges, "fx.SourceMissing");
        assert!(
            with_payload <= PAYLOAD_BOUND,
            "{edges} edges: {with_payload} within the carried bound"
        );
        assert_eq!(
            with_payload - without,
            PAYLOAD_PRICE,
            "{edges} edges: the payload adds exactly its static price"
        );
        charges.push(with_payload);
    }
    // One edge more and the read refuses first: the guard's reason payload
    // is never built. The tariff-only continuation still charges the guard's
    // condition and guard event. Both packages refuse within their bounds.
    let refused = refused_charge(payload, ADMITTED_EDGES + 1, "fx.EdgeBoundExceeded");
    assert!(
        refused <= PAYLOAD_BOUND,
        "{refused} within the carried bound"
    );
    let refused_without = refused_charge(reason, ADMITTED_EDGES + 1, "fx.EdgeBoundExceeded");
    assert!(
        refused_without <= REASON_BOUND,
        "{refused_without} within the payload-free carried bound"
    );
    charges.push(refused);
    charges
}

/// The copying schedule (`edict.core-cost/v1`).
#[test]
fn a_failing_require_charges_its_payload_at_its_price_when_copying() {
    assert_eq!(
        payload_charges_its_price(COPYING_PAYLOAD, COPYING_REASON),
        PAYLOAD_CHARGES
    );
}

/// The shared-read schedule (`edict.core-cost/v2`). Its packages differ from
/// the copying ones.
#[test]
fn a_failing_require_charges_its_payload_at_its_price_on_shared_reads() {
    assert_ne!(SHARED_PAYLOAD, COPYING_PAYLOAD);
    assert_ne!(SHARED_REASON, COPYING_REASON);
    assert_eq!(
        payload_charges_its_price(SHARED_PAYLOAD, SHARED_REASON),
        PAYLOAD_CHARGES
    );
}
