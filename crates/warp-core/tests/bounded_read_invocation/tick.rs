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

/// `read_root_invocation` delegated a single step: the read is void at its
/// first operational limit (C005 Table 27 row 3; C014 K3 step 4).
#[cfg(feature = "host_test")]
fn void_read_invocation(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&read_root_invocation(owner, head_key)).unwrap();
    set(
        &mut value,
        "delegated_budget",
        Value::Map(vec![
            (text("steps"), Value::Integer(1.into())),
            (text("read_bytes"), Value::Integer(1.into())),
            (text("write_bytes"), Value::Integer(0.into())),
        ]),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

/// A host holding one void bounded read. Bounded-read admission is not on
/// this stack (flyingrobots/echo#1081), so the test seam admits the read;
/// evaluation, preparation and the scheduler are production.
#[cfg(feature = "host_test")]
fn host_with_void_read() -> (TrustedRuntimeHost, WriterHeadKey, warp_core::Hash) {
    let (mut owner, head_key) = runtime_host_seeded(
        OPEN_HOST,
        Wal::Off,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(b"hello")),
        )),
    );
    owner.admit_bounded_read_actions_for_test();
    let read = echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        void_read_invocation(&owner, head_key),
    )
    .expect("public invocation decoding accepts the read");
    let read = owner
        .app()
        .submit_intent(read)
        .expect("the read is submitted")
        .submission_id;
    (owner, head_key, read)
}

/// Puts ordinary non-Action work in `head_key`'s inbox.
#[cfg(feature = "host_test")]
fn with_neighbour(owner: TrustedRuntimeHost, head_key: WriterHeadKey) -> TrustedRuntimeHost {
    let mut parts = owner.into_parts();
    parts
        .runtime_mut()
        .ingest(warp_core::IngressEnvelope::local_intent(
            IngressTarget::ExactHead { key: head_key },
            warp_core::make_intent_kind("bounded-read-neighbour"),
            b"ordinary work".to_vec(),
        ))
        .expect("the neighbour enters the inbox");
    let mut owner = TrustedRuntimeHost::from_parts(parts);
    owner.admit_bounded_read_actions_for_test();
    owner
}

#[cfg(feature = "host_test")]
fn inbox_len(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Option<usize> {
    owner
        .runtime()
        .heads()
        .iter()
        .find(|(key, _)| **key == head_key)
        .map(|(_, head)| head.inbox().pending_count())
}

/// C014 K3 step 6: a void-only pass makes no step and leaves the read
/// pending. Once the read is admitted, such a pass changes no Action posture
/// either. `run_until_idle` must not stop there while the head's other
/// partition still holds eligible work.
#[cfg(feature = "host_test")]
#[test]
fn void_only_pass_does_not_end_run_until_idle_early() {
    let (owner, head_key, read) = host_with_void_read();
    let mut owner = owner;
    // Two void passes: the read is admitted, stays pending, and the next
    // pass's parity selects the Action partition again.
    for _ in 0..2 {
        assert!(owner.tick_once().expect("a void pass runs").is_empty());
    }
    assert!(owner.echo_operation_action_outcome_v1(&read).is_none());
    let mut owner = with_neighbour(owner, head_key);
    assert_eq!(inbox_len(&owner, head_key), Some(2));
    let report = owner
        .run_until_idle(8)
        .expect("the loop reaches idle within its pass limit");
    assert!(
        report.committed_steps >= 1,
        "run_until_idle returned with the neighbour still in the inbox: {report:?}, inbox {:?}",
        inbox_len(&owner, head_key)
    );
}

/// Termination: a read that is void on every pass, alone, ends the loop on
/// the first pass that makes no step, changes no Action posture and defers
/// no partition. The pass limit is not reached.
#[cfg(feature = "host_test")]
#[test]
fn a_read_that_stays_void_lets_run_until_idle_terminate() {
    let (mut owner, head_key, read) = host_with_void_read();
    let report = owner
        .run_until_idle(8)
        .expect("a permanently void read does not spin to the pass limit");
    assert_eq!(report.committed_steps, 0);
    assert_eq!(
        report.scheduler_passes, 2,
        "admit and void, then void and idle"
    );
    assert!(owner.echo_operation_action_outcome_v1(&read).is_none());
    assert_eq!(
        inbox_len(&owner, head_key),
        Some(1),
        "the read stays pending"
    );
}
