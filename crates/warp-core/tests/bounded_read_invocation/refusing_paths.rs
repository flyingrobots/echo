// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Refusing paths: every entry point a decoded bounded-read invocation can
//! reach, and the check that stops it there.

use super::*;

/// Boundary: public invocation decoding through submission. The golden is
/// decoded, and static admission refuses it at the operational check: it
/// delegates one step, below `R`'s 67 (C016 N7 code 2, `StepsShortfall`).
#[test]
fn bounded_read_invocation_golden_decodes() {
    assert_eq!(
        submit_as_action(OPEN_HOST, golden()),
        Some(
            EchoOperationInvocationAdmissionErrorKind::OperationalRequirementExceeded {
                reason: EchoOperationOperationalRequirementReasonV1::StepsShortfall,
            }
        )
    );
}

/// Issue comment on echo#1074: the budget comparison uses the installed
/// operation's effective budget, never the package's declared values.
#[test]
fn budget_above_the_lowered_host_ceiling_is_refused() {
    assert_eq!(
        submit_as_action(LOWERED_HOST, with_steps(101)),
        Some(EchoOperationInvocationAdmissionErrorKind::BudgetExceeded)
    );
}

/// At the lowered host ceiling the budget check passes and the operational
/// check decides: 100 steps cover `R`'s 67, and the golden's one delegated
/// read byte is below `M` (C016 N7 code 6, `ReadBytesShortfall`).
#[test]
fn budget_at_the_lowered_host_ceiling_reaches_the_operational_check() {
    assert_eq!(
        submit_as_action(LOWERED_HOST, with_steps(100)),
        Some(
            EchoOperationInvocationAdmissionErrorKind::OperationalRequirementExceeded {
                reason: EchoOperationOperationalRequirementReasonV1::ReadBytesShortfall,
            }
        )
    );
}

/// `EchoOperationInvocation::prepare` sees only a package, which carries the
/// declared budget and not the effective one, so it refuses the kind.
#[test]
fn prepare_against_a_package_refuses_a_bounded_read() {
    let package =
        ExecutableOperationPackage::prepare(&fixture_bytes(), fixture_package_id()).unwrap();
    let error = EchoOperationInvocation::prepare(&golden(), &package).unwrap_err();
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

/// The decoder refuses an observation wrapper around an anchorless
/// invocation, so the encoder must refuse to emit one.
#[test]
fn observed_bounded_read_invocation_does_not_encode() {
    let (_, observation) = observed_host();
    let observed = EchoOperationInvocation::from_canonical_bytes(&golden())
        .unwrap()
        .with_observation(observation);
    let error = observed
        .to_canonical_bytes()
        .expect_err("no wrapper is emitted");
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
}

/// Request binding refuses before it retains anything, so a retry under the
/// same request identity is refused again rather than returning stored bytes.
#[test]
fn bounded_read_request_binding_is_refused() {
    let (mut owner, _) = observed_host();
    let invocation = EchoOperationInvocation::from_canonical_bytes(&golden()).unwrap();
    for _ in 0..2 {
        owner
            .bind_echo_operation_request_v1("request-1", "attempt-1", invocation.clone())
            .expect_err("a bounded-read request is not bound");
    }
}

/// Every bounded-read value a caller can construct comes from decoding,
/// optionally followed by `with_observation`. Each decoded value re-encodes
/// to its bytes and decodes to itself; with an observation, encoding refuses.
#[test]
fn every_constructible_bounded_read_value_round_trips_or_refuses() {
    let (_, observation) = observed_host();
    let well_formed = [
        golden(),
        with_budget(|b| set(b, "units", Value::Integer(0))),
        with_budget(|b| set(b, "units", Value::Integer(u64::MAX.into()))),
        with_aperture(vec![]),
        with_aperture(vec![aperture_entry([0x31; 32], [0x41; 32])]),
        with_steps(100),
    ];
    for bytes in well_formed {
        let decoded = EchoOperationInvocation::from_canonical_bytes(&bytes).unwrap();
        let encoded = decoded.to_canonical_bytes().unwrap();
        assert_eq!(hex(&encoded), hex(&bytes), "encode(decode(x)) == x");
        assert_eq!(
            EchoOperationInvocation::from_canonical_bytes(&encoded).unwrap(),
            decoded
        );
        assert!(decoded
            .with_observation(observation.clone())
            .to_canonical_bytes()
            .is_err());
    }
}

/// The public direct route admits a well-formed read under the installed
/// grant (flyingrobots/echo#1081), with the grant's canonical bytes and
/// digest in its evidence (C009 "Admission"; C016 Table 65). With no
/// installed grant matching the policy it cannot leave the read pending,
/// so it refuses it as `ExecutionUnavailable`.
#[test]
fn direct_route_admits_a_well_formed_read_under_the_grant() {
    let (owner, head_key) = runtime_host_seeded(
        OPEN_HOST,
        Wal::Off,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(
                super::tick::document(),
                bytes::Bytes::from_static(b"hello"),
            ),
        )),
    );
    let bytes = super::tick::read_root_invocation(&owner, head_key);
    let grant = fixture_grant();
    let admitted = owner
        .admit_echo_operation_invocation(&policy_for_grant(grant.identity()), &bytes)
        .expect("the direct route admits the read");
    assert_eq!(
        admitted.bounded_read_grant_bytes(),
        Some(grant.to_canonical_bytes())
    );
    assert_eq!(admitted.bounded_read_grant_digest(), Some(grant.identity()));

    let error = owner
        .admit_echo_operation_invocation(&invocation_policy(), &naming_grant(&bytes, [0x11; 32]))
        .expect_err("no installed grant matches this policy");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable
    );
}

/// A hand-encoded observation wrapper around the golden, with observation
/// `null`, which the decoder never reads.
fn observation_wrapper() -> Vec<u8> {
    encode_canonical_cbor_v1(&Value::Map(vec![
        (
            text("schema"),
            text("echo.operation-invocation.observed/v1"),
        ),
        (text("invocation"), Value::Bytes(golden())),
        (text("observation"), Value::Null),
    ]))
    .unwrap()
}

/// The artifact decoder refuses the wrapper with its own bounded-read
/// diagnostic, and the public direct route reports `MalformedInvocation`.
#[test]
fn hand_encoded_bounded_read_observation_wrapper_is_refused() {
    let wrapper = observation_wrapper();
    let error = EchoOperationInvocation::from_canonical_bytes(&wrapper).unwrap_err();
    assert_eq!(
        error.kind(),
        EchoOperationArtifactErrorKindV1::InvalidStructure
    );
    assert!(
        error
            .to_string()
            .contains("a bounded-read invocation carries no observation"),
        "{error}"
    );
    let admission = host()
        .admit_echo_operation_invocation(&invocation_policy(), &wrapper)
        .unwrap_err();
    assert_eq!(
        admission.kind(),
        EchoOperationInvocationAdmissionErrorKind::MalformedInvocation
    );
}

/// The Action route: the wrapper enters host intake as a raw Action envelope
/// (the public envelope helper would refuse it first), and the host's routing
/// decoder records `MalformedInvocation` with no step and no outcome.
/// Inside that decoder three independent guards refuse this wrapper (the
/// bounded-read check, the anchorless check, and the `null` observation),
/// so the assertion is calibrated at the routing boundary: mapping the
/// routing decoder's refusal to another kind fails it.
#[test]
fn hand_encoded_bounded_read_observation_wrapper_is_refused_as_an_action() {
    let (mut owner, head_key) = runtime_host(OPEN_HOST);
    let envelope = warp_core::IngressEnvelope::local_intent(
        IngressTarget::ExactHead { key: head_key },
        warp_core::echo_operation_action_intent_kind_v1(),
        observation_wrapper(),
    );
    let submission_id = owner
        .app()
        .submit_intent(envelope)
        .expect("the Action is submitted")
        .submission_id;
    assert!(owner
        .tick_once()
        .expect("the admission pass runs")
        .is_empty());
    assert!(owner
        .echo_operation_action_outcome_v1(&submission_id)
        .is_none());
    assert_eq!(
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        Some(EchoOperationInvocationAdmissionErrorKind::MalformedInvocation)
    );
}

/// Review of #1211, P2: only the scheduler commits a bounded read. The
/// direct route admits it, and the direct seam's preparation refuses the
/// kind with the existing `OperationUnavailable` obstruction, so nothing
/// reaches the direct commit, with and without a WAL.
#[test]
fn direct_seam_does_not_prepare_a_bounded_read() {
    for wal in [Wal::Off, Wal::InMemory] {
        let (owner, head_key) = runtime_host_seeded(
            OPEN_HOST,
            wal,
            Some(warp_core::AttachmentValue::Atom(
                warp_core::AtomPayload::new(
                    super::tick::document(),
                    bytes::Bytes::from_static(b"hello"),
                ),
            )),
        );
        let grant = fixture_grant();
        let admitted = owner
            .admit_echo_operation_invocation(
                &policy_for_grant(grant.identity()),
                &super::tick::read_root_invocation(&owner, head_key),
            )
            .expect("the direct route admits the read");
        match owner.prepare_echo_operation_v1(admitted) {
            warp_core::EchoOperationPreparationV1::Obstructed(obstruction) => assert_eq!(
                obstruction.kind(),
                warp_core::EchoOperationObstructionKindV1::OperationUnavailable
            ),
            warp_core::EchoOperationPreparationV1::Prepared(prepared) => {
                panic!("the direct seam must not prepare a bounded read: {prepared:?}")
            }
        }
    }
}
