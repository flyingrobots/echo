// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::wal_recovery::wal_dir;
use super::*;

const MEASURE_NODE_TYPE: TypeId = TypeId([0x5b; 32]);
/// The retained measure fixture predates effect carriage. Installation
/// recomputes this static bound from its certificate.
const MEASURE_BOUND: u64 = 1_461;
/// Golden tariff/3 charge for distance(11, 9) selecting Underflow and
/// mapping it to RangeInverted with the input start as its payload.
const FAILURE_UNITS: u64 = 1_431;
const PACKAGE_HEX: &str = include_str!("../../../tests/fixtures/edict-effect-v2-admission/payload-attempt-executable-operation-package.hex");

#[test]
fn inverted_range_charges_attempt_failure_across_recovery() {
    let dir = wal_dir("attempt-payload");
    let open = || bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let (mut host, head) = open();
    let installed = install_measure(&mut host);
    let input = inverted_range();
    // Price the same parent outside the scheduler before the tick advances it.
    let program = installed.program().as_effect_program().unwrap().clone();
    let parent = host
        .echo_operation_evaluation_basis_v1(head, basis_for(&input))
        .unwrap();
    {
        let mut frame = host
            .effect_evaluation_frame_v1(parent, &[], MAX_RANGE_EDGES, budget(), limits())
            .unwrap()
            .with_footprint_law(program.footprint_law().clone())
            .unwrap();
        assert!(
            matches!(frame.evaluate_effect(&program, &input, &[]), Err(crate::edict_effects::EffectFrameError::AuthoredObstruction { reason_kind, .. }) if reason_kind == "fx.RangeInverted")
        );
        assert_eq!(frame.tariff_charge(), Some(FAILURE_UNITS));
    }
    let invocation = invocation_of(&host, head, &installed, 4096, &input);
    let mut value = decode_canonical_cbor_v1(&invocation).unwrap();
    *field(field(&mut value, "semantic_budget"), "units") =
        Value::Integer(i128::from(MEASURE_BOUND));
    let invocation = encode_canonical_cbor_v1(&value).unwrap();
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, invocation)
            .unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .unwrap()
        .submission_id;
    host.tick_once().unwrap();
    let live = effect_outcome(&host, &submission);
    let EchoOperationEffectArmV1::EvaluationRefused(refusal) = live.arm() else {
        panic!("{live:?}")
    };
    assert!(refusal.detail().contains("fx.RangeInverted"), "{refusal:?}");
    assert_eq!(live.charge().tariff(), TARIFF);
    assert_eq!(live.charge().units(), Some(FAILURE_UNITS));
    // Canonical CBOR for { at: 11 } distinguishes this arm from a bare refusal.
    assert!(
        refusal.detail().contains("payload: [161, 98, 97, 116, 11]"),
        "{refusal:?}"
    );
    assert!(matches!(
        live.coordinate(),
        Some(EchoOperationActionCoordinateV1::Commit(_))
    ));
    let before = encoded_arm(&live);
    drop(host);

    let (fresh, _) = open();
    let recovered = effect_outcome(&fresh, &submission);
    let after = encoded_arm(&recovered);
    assert_eq!(after, before);
    assert_eq!(after.first(), Some(&12), "terminal effect tag");
    let mut charge = (TARIFF.len() as u64).to_le_bytes().to_vec();
    charge.extend_from_slice(TARIFF.as_bytes());
    charge.push(0); // Exact units follow the tariff.
    charge.extend_from_slice(&FAILURE_UNITS.to_le_bytes());
    assert!(after.ends_with(&charge), "recovered charge encoding");
}

fn install_measure(host: &mut TrustedRuntimeHost) -> InstalledEchoOperation {
    let keys = encode_canonical_cbor_v1(&map(vec![(
        "keys",
        Value::Array(vec![map(vec![
            ("mode", Value::Integer(1)),
            ("warp", input_path(&["node", "warpId"])),
        ])]),
    )]))
    .unwrap();
    let (bytes, identity) = profiled_package_with(
        PACKAGE_HEX,
        keys,
        Some(authority()),
        "target_ir_artifact",
        MEASURE_BOUND,
    );

    let policy = EchoOperationAdmissionPolicy::exact(
        identity,
        "consumer.typedfail.program@1.measure",
        authority(),
        budget(),
    )
    .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
        MAX_RANGE_EDGES,
        MEASURE_NODE_TYPE,
        limits(),
    ))
    .with_maximum_effect_units(MEASURE_BOUND);
    let admitted = host.admit_echo_operation_package(&policy, bytes).unwrap();
    host.install_admitted_echo_operation_package(admitted)
        .unwrap()
}

fn inverted_range() -> Vec<u8> {
    encode_canonical_cbor_v1(&map(vec![
        ("anchor", id([0x40; 32])),
        ("start", Value::Integer(11)),
        ("end", Value::Integer(9)),
        (
            "node",
            map(vec![
                ("warpId", id(ROOT_WARP.0)),
                ("nodeId", id([0x41; 32])),
                ("nodeType", id(MEASURE_NODE_TYPE.0)),
                ("atomType", id([0x5c; 32])),
                ("atomBytes", id([1; 64])),
            ]),
        ),
    ]))
    .unwrap()
}

fn encoded_arm(result: &crate::EchoOperationEffectResultV1) -> Vec<u8> {
    let mut bytes = Vec::new();
    crate::echo_operation::action_record::push_effect_arm(&mut bytes, result).unwrap();
    bytes
}
