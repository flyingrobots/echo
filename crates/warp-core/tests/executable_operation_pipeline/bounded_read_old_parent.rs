// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! C003 witness 4 through the public tick (flyingrobots/echo#1047): after a
//! bounded read commits, an exact-basis read naming the old parent is
//! refused stale, while a `FixedOperation` built on the same old parent,
//! with corroborated origin evidence and untouched dependencies, stays
//! eligible under dependency-scoped validity (#837).

#![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]

use super::bounded_read_abort::fixed_invocation;
use super::bounded_read_reopen::{
    bare_host, grant, install_fixed_on_root, install_package, read_root_invocation,
    read_root_invocation_under, submit, unhex, PACKAGE_HEX,
};
use warp_core::{EchoOperationActionOutcomeV1, EchoOperationBoundedReadArmV1};

#[test]
fn intent_on_old_parent_is_stale_after_read_commit() {
    let (mut owner, head_key) = bare_host(b"hello");
    owner
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::in_memory())
        .expect("the in-memory WAL opens");
    install_package(&mut owner);
    let fixed = install_fixed_on_root(&mut owner);
    // Both intents are built on the origin parent, before any commit.
    // One unit above the first read's budget, so it is not an ingress
    // duplicate of it.
    let stale_read = read_root_invocation_under(&owner, head_key, 1_048_585, &unhex(PACKAGE_HEX));
    let fixed_peer = fixed_invocation(&owner, &fixed, head_key, grant().identity(), b"hello");
    // A bounded read commits: the parent moves, the state root does not.
    let first_read = read_root_invocation(&owner, head_key);
    let first = submit(&mut owner, head_key, first_read);
    owner.tick_once().expect("the first pass runs");
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&first),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));

    // A second, distinct read naming the old parent: refused stale (tag 5),
    // with no observation.
    let stale = submit(&mut owner, head_key, stale_read);
    let peer = submit(&mut owner, head_key, fixed_peer);
    owner.tick_once().expect("the second pass runs");
    let Some(EchoOperationActionOutcomeV1::BoundedRead(result)) =
        owner.echo_operation_action_outcome_v1(&stale)
    else {
        panic!(
            "the old-parent read settles as a bounded-read record: {:?}",
            owner.echo_operation_action_outcome_v1(&stale)
        );
    };
    assert!(matches!(
        result.arm(),
        EchoOperationBoundedReadArmV1::RefusedStale { .. }
    ));
    assert!(owner
        .echo_operation_bounded_read_observation_v1(&stale)
        .is_none());

    // The fixed operation on the same old parent is eligible: admitted, not
    // refused stale, and decided (its precondition holds, so it commits).
    let obstruction = owner.echo_operation_action_admission_obstruction_v1(&peer);
    assert!(obstruction.is_none(), "{obstruction:?}");
    assert!(
        matches!(
            owner.echo_operation_action_outcome_v1(&peer),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ),
        "the dependency-scoped fixed operation is eligible: {:?}",
        owner.echo_operation_action_outcome_v1(&peer)
    );
}
