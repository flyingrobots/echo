// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A bounded read committed through the public tick (flyingrobots/echo#1047,
//! first test; C003 witness 1; C014 K5), in its final form.
//!
//! Every step is the production entry point: package admission and
//! installation, `echo_operation_action_envelope_v1`,
//! `submit_intent_with_runtime_wal_ack`, `tick_once`,
//! `echo_operation_action_outcome_v1` and the WAL's `recover_read_only`.
//! Invocation admission of the kind is not on this stack: it refuses a
//! well-formed bounded read with `ExecutionUnavailable` before evaluation.
//! `FRONTIER` names that stop and the task that removes it. The test passes
//! only while the pass stops exactly there; it fails if it stops anywhere
//! else, and it fails once admission accepts the read while `FRONTIER` still
//! names the stop, so that the commit assertions below it are then enabled.
//! The commit path behind admission is witnessed at the scheduler's
//! prepare-settle boundary by `echo_operation::bounded_read_tick_tests`.

use super::*;

/// Where the public route stops today: (stage, exact refusal, unblocking
/// task). `None` once admission accepts the kind.
const FRONTIER: Option<(&str, EchoOperationInvocationAdmissionErrorKind, &str)> = Some((
    "invocation admission",
    EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
    "flyingrobots/echo#1081",
));

fn document() -> warp_core::TypeId {
    make_type_id("document")
}

/// The golden invocation on the host's current basis, reading the root's
/// `document` atom and expecting `hello`, with the root as its aperture.
fn read_root_invocation(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    let root = fixture_root();
    let input = encode_canonical_cbor_v1(&Value::Map(vec![
        (
            text("address"),
            Value::Map(vec![
                (text("nodeId"), Value::Bytes(root.local_id.0.to_vec())),
                (text("typeId"), Value::Bytes(document().0.to_vec())),
                (text("warpId"), Value::Bytes(root.warp_id.0.to_vec())),
            ]),
        ),
        (text("expected"), Value::Bytes(b"hello".to_vec())),
    ]))
    .unwrap();
    let mut value = decode_canonical_cbor_v1(&current_basis_invocation(owner, head_key)).unwrap();
    // The application basis recovery derives for a bounded read: the
    // domain hash of its canonical input (flyingrobots/echo#1047).
    let basis_value = domain_hash(b"echo:operation-bounded-read-basis:v1\0", &input);
    let Value::Map(fields) = field_mut(&mut value, "evaluation_basis") else {
        panic!("the basis is a map");
    };
    for (key, field) in fields.iter_mut() {
        if *key == text("application_basis_value_identity") {
            *field = Value::Bytes(basis_value.to_vec());
        }
    }
    set(&mut value, "application_input_bytes", Value::Bytes(input));
    // Enough operational delegation to complete the read: the read runs
    // under the minimum of the installed ceilings and this budget.
    set(
        &mut value,
        "delegated_budget",
        Value::Map(vec![
            (text("steps"), Value::Integer(1_048_576.into())),
            (text("read_bytes"), Value::Integer(1_048_576.into())),
            (text("write_bytes"), Value::Integer(0.into())),
        ]),
    );
    set(
        &mut value,
        "read_aperture",
        Value::Array(vec![aperture_entry(root.warp_id.0, root.local_id.0)]),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

#[test]
#[allow(
    clippy::print_stderr,
    reason = "the frontier line is the conformance package's progress report"
)]
fn bounded_read_commits_read_only_action() {
    let (mut owner, head_key) = runtime_host_seeded(
        OPEN_HOST,
        Wal::InMemory,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(b"hello")),
        )),
    );
    let application_basis = EchoOperationApplicationBasisV1::new(
        profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1"),
        [0x22; 32],
    );
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the basis before the read");
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_root_invocation(&owner, head_key),
    )
    .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    let steps = owner.tick_once().expect("the pass runs");

    match (
        owner.echo_operation_action_admission_obstruction_v1(&submission_id),
        FRONTIER,
    ) {
        (Some(refusal), Some((stage, expected, task))) => {
            assert_eq!(refusal, expected, "the read stopped elsewhere than {stage}");
            // Nothing past the frontier happened: no step, no outcome and
            // no frontier advance. The refusal's detail, which is not
            // public, is pinned to the bounded-read guard (and not the
            // anchorless-Action fallback that shares its kind) by
            // `echo_operation::bounded_read_tick_tests::action_admission_frontier_is_the_bounded_read_refusal`.
            assert!(steps.is_empty(), "no step may run past {stage}");
            assert!(
                owner.echo_operation_action_outcome_v1(&submission_id).is_none(),
                "no outcome may settle past {stage}"
            );
            let unchanged = owner
                .echo_operation_evaluation_basis_v1(head_key, application_basis)
                .expect("Echo resolves the basis");
            assert_eq!(unchanged, before, "the frontier must not advance past {stage}");
            eprintln!("W9-FRONTIER bounded_read_commits_read_only_action: {stage} refuses {refusal:?}; unblocked by {task}");
            return;
        }
        (Some(refusal), None) => panic!("admission refused the read: {refusal:?}"),
        (None, Some((stage, _, task))) => panic!(
            "advanced past its frontier ({stage}, {task}): remove FRONTIER to enable the commit assertions"
        ),
        (None, None) => {}
    }

    let after = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .expect("Echo resolves the basis after the read");
    let Some(warp_core::EchoOperationActionOutcomeV1::Committed(receipt)) =
        owner.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!("the read commits");
    };
    // The state root is unchanged.
    assert_eq!(after.state_root(), before.state_root());
    assert_eq!(receipt.state_root_before(), before.state_root());
    assert_eq!(receipt.state_root_after(), before.state_root());
    // A new commit identity, and the frontier tick is one higher.
    assert_ne!(after.commit_id(), before.commit_id());
    assert_eq!(receipt.commit_id(), after.commit_id());
    assert_eq!(
        after.worldline_tick().as_u64(),
        before.worldline_tick().as_u64() + 1
    );
    assert_eq!(receipt.worldline_tick_after(), after.worldline_tick());
    assert_eq!(receipt.commit_global_tick(), after.commit_global_tick());
    // A receipt is written to the WAL.
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the WAL recovers");
    assert!(recovered
        .echo_operation_action_outcomes
        .iter()
        .any(|(submission, _, outcome)| *submission == submission_id
            && matches!(outcome, warp_core::EchoOperationActionOutcomeV1::Committed(recovered) if recovered == receipt)));
}

/// A host that commits a bounded read reopens it (flyingrobots/echo#1047).
/// The host-test seam admits the read as a durably admitted record; every
/// other step is production: `tick_once` settles it through
/// `settle_action_batch_v1` and its WAL writers record the Tick; the log
/// scan (`recover_read_only`) and the writer's parent-state validation,
/// which replays the Tick from the reconstructed parent, both accept it and
/// reach the same receipt.
#[cfg(feature = "host_test")]
#[test]
fn committed_read_reopens() {
    let (mut owner, head_key) = runtime_host_seeded(
        OPEN_HOST,
        Wal::InMemory,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(b"hello")),
        )),
    );
    owner.open_bounded_read_admission_for_test();
    let envelope = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        read_root_invocation(&owner, head_key),
    )
    .expect("public invocation decoding accepts the read");
    let submission_id = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id;
    owner.tick_once().expect("the pass runs");
    let Some(warp_core::EchoOperationActionOutcomeV1::Committed(receipt)) =
        owner.echo_operation_action_outcome_v1(&submission_id)
    else {
        panic!(
            "the read commits: {:?}",
            owner.echo_operation_action_admission_obstruction_v1(&submission_id)
        );
    };
    let receipt = receipt.clone();
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the log scan accepts the committed read");
    assert!(recovered
        .echo_operation_action_outcomes
        .iter()
        .any(|(submission, _, outcome)| *submission == submission_id
            && matches!(outcome, warp_core::EchoOperationActionOutcomeV1::Committed(recovered) if **recovered == *receipt)));
    recovered
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("the writer's parent-state validation replays the committed read");

    // A scope on another root warp, with a recomputed hash and every digest
    // rebound: the log scan accepts it (C006 as clarified), parent-state
    // validation refuses it.
    let mut other_root = recovered;
    other_root.forge_echo_operation_action_scope_for_test(submission_id, |scope| {
        warp_core::NodeKey {
            warp_id: make_warp_id("not-the-root"),
            local_id: scope.local_id,
        }
    });
    other_root
        .validate_echo_operation_action_outcomes_for_test()
        .expect("the log scan does not attest the root warp");
    assert!(other_root
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .is_err());
}
