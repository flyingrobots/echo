// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The fixed composition witness uses unchanged public compiler output.
use super::wal_recovery::wal_dir;
use super::*;

const ENTRY: &[u8] = include_bytes!("../../../tests/fixtures/edict-sequence/request.cbor");
const TOTAL: i128 = 586 + 1359 + 2110 + 5072 + 1071;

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
    components.map(|b| (hash(b"echo:operation-package:v1\0", b), b.to_vec()))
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
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, request).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .unwrap()
        .submission_id;
    host.tick_once().expect("one tick");
    let outcome = effect_outcome(&host, &submission);
    assert!(
        matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
        "{outcome:?}"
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
    stages[3] = stages[2].clone();
    let (installed, release) = install_under(&mut host, stages);
    let request = event(&host, head, &installed, release, TOTAL - 1071 + 5072);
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
fn all_five_programs_match_the_public_verifiers_accepted_reports() {
    let reports: [&[u8]; 5] = [
        include_bytes!("../../../tests/fixtures/edict-sequence/request-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/observe-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/decide-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/apply-report.cbor"),
        include_bytes!("../../../tests/fixtures/edict-sequence/settle-report.cbor"),
    ];
    let pins = [
        "d435414fcbd036ba68a229253e14cc2febdc688dbff0c4ef2cb5dfd851a29d34",
        "42aee2a0b66cb772274c0f033c5284acbd71e6b921ed8541bb9f08ef88e18317",
        "228ebfc9b2dd5cdec1ee306fab01c6633bd5dc3f4c36cdd25a71be8929319f6a",
        "b37aca121c58963448d04394ca6a9304899915fd2394f935345880508a21359a",
        "c9418a9e64bf5e7d46338a01e499e3546379e27a7897432ac25efdf11502b23c",
    ];
    let packages = std::iter::once(ENTRY.to_vec()).chain(components().map(|(_, bytes)| bytes));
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
