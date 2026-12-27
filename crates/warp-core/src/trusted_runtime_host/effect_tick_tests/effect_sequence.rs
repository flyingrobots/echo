// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The fixed composition witness uses unchanged public compiler output.
use super::wal_recovery::wal_dir;
use super::*;

const ENTRY: &[u8] = include_bytes!("../../../tests/fixtures/edict-sequence/request.cbor");
const TOTAL: i128 = 586 + 1359 + 2110 + 6111 + 1401;

fn policy() -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(
        hash(b"echo:operation-package:v1\0", ENTRY),
        "consumer.links.program@1.request",
        authority(),
        budget(),
    )
    .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
        MAX_RANGE_EDGES,
        NODE_TYPE,
        limits(),
    ))
}

fn components() -> [(Hash, Vec<u8>); 4] {
    let components: [&[u8]; 4] = [
        include_bytes!("../../../tests/fixtures/edict-sequence/observe.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/decide.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/apply.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/settle.cbor"),
    ];
    components.map(pinned)
}

fn install(host: &mut TrustedRuntimeHost) -> (InstalledEchoOperation, Hash) {
    install_under(host, components())
}

fn install_under(
    host: &mut TrustedRuntimeHost,
    pins: [(Hash, Vec<u8>); 4],
) -> (InstalledEchoOperation, Hash) {
    let policy = policy().with_effect_sequence(pins).unwrap();
    let admitted = host
        .admit_echo_operation_package(&policy, ENTRY.to_vec())
        .expect("verified entry");
    (
        host.install_admitted_echo_operation_package(admitted)
            .expect("installation"),
        policy.identity(),
    )
}

fn event(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    release: Hash,
    units: i128,
) -> Vec<u8> {
    let mut event = decode_canonical_cbor_v1(&input()).unwrap();
    insert(&mut event, "release", id(release));
    request_for(host, head, installed, event, units)
}

fn request_for(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    installed: &InstalledEchoOperation,
    event: Value,
    units: i128,
) -> Vec<u8> {
    let bytes = invocation_of(
        host,
        head,
        installed,
        16_384,
        &encode_canonical_cbor_v1(&event).unwrap(),
    );
    let mut action = decode_canonical_cbor_v1(&bytes).unwrap();
    *field(field(&mut action, "semantic_budget"), "units") = Value::Integer(units);
    encode_canonical_cbor_v1(&action).unwrap()
}

#[test]
fn one_tick_follows_the_observation_and_recovers_the_same_outcome() {
    let dir = wal_dir("effect-sequence");
    let wal = || Some(TrustedRuntimeWalConfig::filesystem(dir.path()));
    let (mut host, head) = bare_host(wal());
    let (installed, release) = install(&mut host);
    let request = event(&host, head, &installed, release, TOTAL);
    let expected_units = frame_total(&host, head, &request);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, request).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .unwrap()
        .submission_id;
    host.tick_once().expect("one tick");
    let outcome = effect_outcome(&host, &submission);
    assert_eq!(outcome.charge().tariff(), TARIFF);
    assert_eq!(
        outcome.charge().units(),
        Some(expected_units),
        "the receipt must charge all five frames"
    );
    assert!(
        matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
        "{outcome:?}"
    );
    let EchoOperationEffectArmV1::Committed {
        observation_digest, ..
    } = outcome.arm()
    else {
        panic!("expected commitment")
    };
    let view = encode_canonical_cbor_v1(&map(vec![("selected", id(TARGET.0))])).unwrap();
    assert_eq!(
        *observation_digest,
        hash(b"echo:effect-observation:v1\0", &view),
        "continuation must select the verified child destination"
    );
    let linked = |host: &TrustedRuntimeHost| {
        root_store(host, head)
            .edges_from(&FROM)
            .any(|edge| edge.id == new_edge() && edge.to == TARGET)
    };
    assert!(
        linked(&host),
        "the verified child must link to the observed destination"
    );
    drop(host);
    let (mut fresh, _) = bare_host(wal());
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    assert!(linked(&fresh));
    fresh.tick_once().unwrap();
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    assert_eq!(
        root_store(&fresh, head)
            .edges_from(&FROM)
            .filter(|edge| edge.id == new_edge())
            .count(),
        1
    );
}

#[test]
fn every_component_is_pinned_in_its_role() {
    let expected = policy()
        .with_effect_sequence(components())
        .unwrap()
        .identity();
    for i in 0..4 {
        let mut substituted = components();
        substituted[i].1 = ENTRY.to_vec();
        assert!(policy().with_effect_sequence(substituted).is_err());
        let mut reordered = components();
        reordered.swap(i, (i + 1) % 4);
        assert_ne!(
            policy().with_effect_sequence(reordered).unwrap().identity(),
            expected
        );
    }
}

#[test]
fn release_budget_and_caller_patch_are_checked_before_evaluation() {
    use crate::EchoOperationInvocationAdmissionErrorKind as Kind;
    let (mut host, head) = bare_host(None);
    let (installed, release) = install(&mut host);
    let refuse = |bytes: &[u8]| {
        host.admit_echo_operation_invocation(&invocation_policy(), bytes)
            .unwrap_err()
            .kind()
    };
    let request = |id, units| event(&host, head, &installed, id, units);
    assert_eq!(
        refuse(&request([0; 32], TOTAL)),
        Kind::EffectKeysUnavailable
    );
    assert_eq!(
        refuse(&request(release, TOTAL - 1)),
        Kind::SemanticBudgetExceeded
    );
    let mut bad = decode_canonical_cbor_v1(&request(release, TOTAL)).unwrap();
    insert(&mut bad, "patch", Value::Bytes(vec![0]));
    assert_eq!(
        refuse(&encode_canonical_cbor_v1(&bad).unwrap()),
        Kind::MalformedInvocation
    );
}

#[test]
fn a_continuation_that_repeats_the_child_write_discards_both() {
    let dir = wal_dir("sequence-refusal");
    let wal = || Some(TrustedRuntimeWalConfig::filesystem(dir.path()));
    let (mut host, head) = bare_host(wal());
    let mut stages = components();
    stages[3] = pinned(REPEAT);
    let (installed, release) = install_under(&mut host, stages);
    let request = event(&host, head, &installed, release, TOTAL - 1401 + 6111);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, request).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .unwrap()
        .submission_id;
    host.tick_once().unwrap();
    let outcome = effect_outcome(&host, &submission);
    assert!(
        matches!(outcome.arm(),EchoOperationEffectArmV1::EvaluationRefused(error) if error.detail.contains("overlapping writes")),
        "{outcome:?}"
    );
    assert!(!root_store(&host, head)
        .edges_from(&FROM)
        .any(|edge| edge.id == new_edge()));
    drop(host);
    let (fresh, _) = bare_host(wal());
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
}

#[test]
fn all_programs_match_the_public_verifiers_accepted_reports() {
    let reports: [&[u8]; 9] = [
        include_bytes!("../../../tests/fixtures/edict-sequence/request-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/observe-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/decide-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/apply-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/settle-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/repeatWrite-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/writingObservation-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/missingDestination-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/resolve-report.cbor"),
    ];
    let pins = [
        "d435414fcbd036ba68a229253e14cc2febdc688dbff0c4ef2cb5dfd851a29d34",
        "42aee2a0b66cb772274c0f033c5284acbd71e6b921ed8541bb9f08ef88e18317",
        "228ebfc9b2dd5cdec1ee306fab01c6633bd5dc3f4c36cdd25a71be8929319f6a",
        "42a427ad57bc0e209d0f1586581d54b7b896a239f215f946fa61acbb637ba537",
        "07f31156a79f0e740baaf1bd55f9ff79318696303d5e50a37fa9761e2197027f",
        "4ed31e84c582c3026d57a3be266669d3108b222ae52ec33780f6a7203fc5885b",
        "ae303762c529d801542a85a64e11f74141cab94a8cb8f18bfae2f59f62cf1aab",
        "498d9f8669775ba54255a1a2fe242ff37c27eb4f2b0c1b1ff078084302b6f959",
        "e5d484447e001d2aea90474507843e81aae3525aa9fb8efdf36796ab5c180f19",
    ];
    let packages = std::iter::once(ENTRY.to_vec())
        .chain(components().map(|(_, bytes)| bytes))
        .chain([
            REPEAT.to_vec(),
            WRITING_READ.to_vec(),
            MISSING.to_vec(),
            RESOLVE.to_vec(),
        ]);
    for ((package, report), pin) in packages.zip(reports).zip(pins) {
        let value = decode_canonical_cbor_v1(&package).unwrap();
        let digest = echo_edict_canonical::digest_canonical_value_bytes_v1(
            "echo.operation-package/v1",
            &value,
        )
        .unwrap();
        assert_eq!(hex::encode(digest), pin);
        let mut report = decode_canonical_cbor_v1(report).unwrap();
        assert_eq!(*field(&mut report, "outcome"), t("accepted"));
        assert_eq!(
            *field(field(&mut report, "package"), "digest"),
            Value::Array(vec![t("sha256"), id(digest)])
        );
    }
}

const MISSING: &[u8] =
    include_bytes!("../../../tests/fixtures/edict-sequence/missingDestination.cbor");
const REPEAT: &[u8] = include_bytes!("../../../tests/fixtures/edict-sequence/repeatWrite.cbor");
const WRITING_READ: &[u8] =
    include_bytes!("../../../tests/fixtures/edict-sequence/writingObservation.cbor");
fn pinned(b: &[u8]) -> (Hash, Vec<u8>) {
    (hash(b"echo:operation-package:v1\0", b), b.to_vec())
}

#[test]
fn observing_cannot_stage_a_write_even_if_the_edge_already_exists() {
    for existing in [false, true] {
        let mut store = state().store(&ROOT_WARP).unwrap().clone();
        if existing {
            store.insert_edge(
                FROM,
                EdgeRecord {
                    id: new_edge(),
                    from: FROM,
                    to: TARGET,
                    ty: EDGE_TYPE,
                },
            );
        }
        let initial = WorldlineState::from_root_store(store, ROOT).unwrap();
        let (mut host, head) = try_bare_host_on(None, initial).unwrap();
        let mut stages = components();
        stages[0] = pinned(WRITING_READ);
        let (installed, release) = install_under(&mut host, stages);
        let request = event(&host, head, &installed, release, TOTAL - 1359 + 3127);
        let submission = submit(&mut host, head, request);
        host.tick_once().unwrap();
        let outcome = effect_outcome(&host, &submission);
        assert!(
            matches!(outcome.arm(),EchoOperationEffectArmV1::EvaluationRefused(error) if error.detail().contains("read-only")),
            "existing={existing}, {outcome:?}"
        );
        assert_eq!(
            root_store(&host, head)
                .edges_from(&FROM)
                .any(|edge| edge.id == new_edge()),
            existing
        );
    }
}

/// Evaluate each package separately through the host's frame API. The
/// sequence scheduler, its aggregate budget and its receipt stay out of
/// this calculation.
fn frame_total(host: &TrustedRuntimeHost, head: WriterHeadKey, request: &[u8]) -> u64 {
    let mut action = decode_canonical_cbor_v1(request).unwrap();
    let Value::Bytes(mut input) = field(&mut action, "application_input_bytes").clone() else {
        panic!("missing input")
    };
    let stages = std::iter::once(pinned(ENTRY)).chain(components());
    let mut total = 0u64;
    for ((pin, bytes), name) in stages.zip(["request", "observe", "decide", "apply", "settle"]) {
        let policy = EchoOperationAdmissionPolicy::exact(
            pin,
            format!("consumer.links.program@1.{name}"),
            authority(),
            budget(),
        );
        let package = host.admit_echo_operation_package(&policy, bytes).unwrap();
        let program = package.package().program().as_effect_program().unwrap();
        let parent = host
            .echo_operation_evaluation_basis_v1(head, basis_for(&input))
            .unwrap();
        let mut frame = host
            .effect_evaluation_frame_v1(parent, &[EDGE_TYPE], MAX_RANGE_EDGES, budget(), limits())
            .unwrap()
            .with_footprint_law(program.footprint_law().clone())
            .unwrap();
        input = frame
            .evaluate_effect(
                program,
                &input,
                &[TypedNodeRead {
                    node: NodeKey {
                        warp_id: ROOT_WARP,
                        local_id: SOURCE,
                    },
                    absent_node_type: NODE_TYPE,
                }],
            )
            .unwrap()
            .to_vec();
        total = total.checked_add(frame.tariff_charge().unwrap()).unwrap();
    }
    total
}

#[test]
fn an_event_in_place_of_a_reading_refuses_before_the_child_writes() {
    let (mut host, head) = bare_host(None);
    let mut stages = components();
    stages[0] = pinned(ENTRY);
    let (installed, release) = install_under(&mut host, stages);
    let before = root_store(&host, head).canonical_state_hash();
    let request = event(&host, head, &installed, release, TOTAL - 1359 + 586);
    let submission = submit(&mut host, head, request);
    host.tick_once().unwrap();
    let outcome = effect_outcome(&host, &submission);
    assert!(
        matches!(outcome.arm(),EchoOperationEffectArmV1::EvaluationRefused(error)
        if error.stage()==crate::EchoOperationEffectEvaluationStageV1::Completion
        && error.detail().contains("invalid stage input")),
        "{outcome:?}"
    );
    assert_eq!(root_store(&host, head).canonical_state_hash(), before);
}

#[test]
fn native_callbacks_cannot_enter_a_sequence_invocation() {
    let (mut host, head) = bare_host(None);
    let (installed, release) = install(&mut host);
    let request = event(&host, head, &installed, release, TOTAL);
    let mut bad = decode_canonical_cbor_v1(&request).unwrap();
    insert(&mut bad, "native_callback", t("external-handler"));
    let error = host
        .admit_echo_operation_invocation(
            &invocation_policy(),
            &encode_canonical_cbor_v1(&bad).unwrap(),
        )
        .unwrap_err();
    assert_eq!(
        error.kind(),
        crate::EchoOperationInvocationAdmissionErrorKind::MalformedInvocation
    );
}

fn check_aborted_continuation(program: &[u8], bound: i128, destination: NodeId) {
    let mut expected = Vec::new();
    let recovered = super::wal_recovery_mixed::recovered_pending_output(|host, head| {
        let mut stages = components();
        stages[3] = pinned(program);
        let (installed, release) = install_under(host, stages);
        let mut request = decode_canonical_cbor_v1(&input()).unwrap();
        insert(&mut request, "release", id(release));
        expected = encode_canonical_cbor_v1(&map(vec![
            ("event", request),
            ("destination", id(destination.0)),
        ]))
        .unwrap();
        event(host, head, &installed, release, TOTAL - 1401 + bound)
    });
    assert_eq!(recovered, expected, "tag 130 must retain completed output");
}

#[test]
fn abort_after_overlapping_writes_retains_continuation_output() {
    check_aborted_continuation(REPEAT, 6111, TARGET);
}

#[test]
fn abort_after_derivation_refusal_retains_continuation_output() {
    check_aborted_continuation(MISSING, 7017, FROM);
}

#[test]
fn abort_after_child_derivation_refusal_keeps_intermediate_output_private() {
    let recovered = super::wal_recovery_mixed::recovered_pending_output(|host, head| {
        let (installed, release) = install(host);
        let mut request = decode_canonical_cbor_v1(&input()).unwrap();
        insert(&mut request, "release", id(release));
        let absent = NodeId([0x5a; 32]);
        *field(&mut request, "fromId") = id(absent.0);
        *field(&mut request, "edgeId") =
            id(crate::content_address_v1::slot_edge_id(ROOT_WARP, absent, EDGE_TYPE).0);
        request_for(host, head, &installed, request, TOTAL)
    });
    assert!(recovered.is_empty());
}

const RESOLVE: &[u8] = include_bytes!("../../../tests/fixtures/edict-sequence/resolve.cbor");

#[cfg(not(target_arch = "wasm32"))]
#[path = "fenced_realm.rs"]
mod fenced_realm;
