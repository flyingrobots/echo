// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Refusing paths: every entry point a decoded bounded-read invocation can
//! reach, and the check that stops it there.

use super::*;

/// Boundary: public invocation decoding through submission. The golden is
/// decoded, and the next stage refuses it with `ExecutionUnavailable`
/// (`admit_action_invocation_v1`), as it refuses every anchorless Action
/// until flyingrobots/echo#1055 admits the kind.
#[test]
fn bounded_read_invocation_golden_decodes() {
    assert_eq!(
        submit_as_action(OPEN_HOST, golden()),
        Some(EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable)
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

#[test]
fn budget_at_the_lowered_host_ceiling_stops_at_execution_unavailable() {
    assert_eq!(
        submit_as_action(LOWERED_HOST, with_steps(100)),
        Some(EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable)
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

/// The public direct route: every earlier check passes on a real basis,
/// and the bounded-read refusal of `current_application_basis` answers.
#[test]
fn direct_route_refuses_a_well_formed_invocation_as_execution_unavailable() {
    let (owner, head_key) = runtime_host(OPEN_HOST);
    let bytes = current_basis_invocation(&owner, head_key);
    let error = owner
        .admit_echo_operation_invocation(&invocation_policy(), &bytes)
        .expect_err("no bounded-read invocation is admitted");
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
