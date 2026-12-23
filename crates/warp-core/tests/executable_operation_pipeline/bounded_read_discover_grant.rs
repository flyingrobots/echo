// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! An authored bounded read under a grant that carries `Discover`
//! (flyingrobots/echo#1794; the owner's amendment of ruling C009). The label
//! changes nothing for it: with `ReadAtoms` beside it the read commits as
//! under `ReadAtoms` alone, and without `ReadAtoms` it is the violation it is
//! under a grant that holds nothing. It runs in CI's `host_test` lane of this
//! target, with the module it takes its fixtures from.

#![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]

use super::bounded_read_abort::{install_grant, violation_of};
use super::bounded_read_reopen::{
    application_basis, naming, read_root_invocation, runtime_host, submit, worldline,
};
use warp_core::{
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantV1,
    EchoBoundedReadObservationLookupV1, EchoOperationActionOutcomeV1, EchoOperationReceiptV1,
    EchoOperationViolationCapabilityV1, EchoOperationViolationV1, TrustedRuntimeHost,
};

const DISCOVER: EchoBoundedReadCapabilityV1 = EchoBoundedReadCapabilityV1::Discover;
const READ_ATOMS: EchoBoundedReadCapabilityV1 = EchoBoundedReadCapabilityV1::ReadAtoms;

/// The retained read of the root's atom, submitted and settled by one Tick
/// under a grant of `capabilities` for the whole worldline.
fn read_under(capabilities: &[EchoBoundedReadCapabilityV1]) -> (TrustedRuntimeHost, [u8; 32]) {
    let (mut owner, head_key) = runtime_host();
    let whole = EchoBoundedReadAuthorizationV1::WholeWorldline {
        worldline_id: worldline(),
    };
    let grant = EchoBoundedReadGrantV1::new(capabilities.to_vec(), vec![whole]).unwrap();
    install_grant(&mut owner, &grant);
    let read = naming(&read_root_invocation(&owner, head_key), grant.identity());
    let read = submit(&mut owner, head_key, read);
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap();
    let steps = owner.tick_once().expect("the pass runs");
    let after = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap();
    assert_eq!(steps.is_empty(), after == before, "only a commit advances");
    (owner, read)
}

fn receipt(owner: &TrustedRuntimeHost, read: &[u8; 32]) -> EchoOperationReceiptV1 {
    match owner.echo_operation_action_outcome_v1(read) {
        Some(EchoOperationActionOutcomeV1::Committed(receipt)) => (**receipt).clone(),
        other => panic!("the read commits: {other:?}"),
    }
}

/// The log holds the grant, and recovery decodes it and attests the read.
fn recovers(owner: &TrustedRuntimeHost, read: &[u8; 32]) {
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("recovery replays the read under its grant");
    let found = recovered
        .echo_operation_action_outcomes
        .iter()
        .find(|(submission, _, _)| submission == read)
        .map(|(_, _, outcome)| outcome);
    assert_eq!(found, owner.echo_operation_action_outcome_v1(read));
}

#[test]
fn an_authored_read_commits_as_before_when_its_grant_also_carries_discover() {
    let (alone, alone_read) = read_under(&[READ_ATOMS]);
    let (both, both_read) = read_under(&[DISCOVER, READ_ATOMS]);
    recovers(&both, &both_read);
    let observed = |owner: &TrustedRuntimeHost, read| match owner
        .echo_operation_bounded_read_observation_v1(read)
    {
        Some(EchoBoundedReadObservationLookupV1::Retained(observation)) => (
            hex::encode(observation.encode()),
            observation.digest(),
            observation.charge(),
        ),
        other => panic!("the observation is retained: {other:?}"),
    };
    assert_eq!(observed(&both, &both_read), observed(&alone, &alone_read));
    let (alone, both) = (receipt(&alone, &alone_read), receipt(&both, &both_read));
    assert_eq!(both.consumed_budget(), alone.consumed_budget());
    assert_eq!(both.evaluation_basis(), alone.evaluation_basis());
    assert_eq!(both.state_root_after(), alone.state_root_after());
    assert_eq!(both.terminal_posture(), alone.terminal_posture());
    assert_eq!(
        both.actual_footprint_digest(),
        alone.actual_footprint_digest()
    );
    assert_eq!(
        both.committed_application_result(),
        alone.committed_application_result()
    );
}

#[test]
fn discover_does_not_stand_in_for_read_atoms_in_an_authored_read() {
    let (nothing, powerless_read) = read_under(&[]);
    let (discover, read) = read_under(&[DISCOVER]);
    let missing = EchoOperationViolationV1::CapabilityNotGranted {
        capability: EchoOperationViolationCapabilityV1::ReadAtoms,
    };
    assert_eq!(violation_of(&discover, &read), missing);
    assert_eq!(violation_of(&nothing, &powerless_read), missing);
    let recovered = discover.runtime_wal().unwrap().recover_read_only().unwrap();
    assert_eq!(recovered.action_attempt_member_arms_for_test(0), ["9"]);
    recovered
        .validate_action_attempts_for_test(&discover)
        .expect("recovery attests the violation under a grant with Discover alone");
}
