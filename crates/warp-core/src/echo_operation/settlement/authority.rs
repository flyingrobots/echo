// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This leaf module owns the two commit authorizations and the only
//! functions that mint them. Its field and constructor are private to this file, which
//! declares no child module, so nothing else in the crate can construct one.
//! The whole file is pinned by `authority_scan_tests`.

#[cfg(any(test, feature = "trusted_runtime"))]
use super::{commit_prepared_to_state, EchoOperationCommitMaterialV1, PreparedEchoOperationV1};
use super::{
    commit_scheduler_action_batch_to_state_v1, EchoOperationActionBatchSettlementV1,
    EchoOperationCommitErrorV1, GlobalTick, Hash, SchedulerEchoOperationCandidateV1,
    WorldlineState, WriterHeadKey,
};

/// Permission to commit one Action batch, minted only by
/// `settle_action_batch_v1` and accepted only by the batch commit.
pub(super) struct BatchCommitAuthorization {
    _private: (),
}

impl BatchCommitAuthorization {
    fn mint() -> Self {
        Self { _private: () }
    }
}

/// Permission to commit one prepared consequence through the direct seam,
/// minted only by `commit_direct_seam_prepared_until_g6` (and the test
/// adapter) and accepted only by the single commit. A batch authorization
/// cannot stand in for it.
pub(super) struct DirectSeamCommitAuthorization {
    _private: (),
}

impl DirectSeamCommitAuthorization {
    fn mint() -> Self {
        Self { _private: () }
    }
}

/// Settles one head's Action batch in one scheduler pass: decides each
/// candidate in ingress order and commits the accepted subset's patch to
/// `state`. This is the only commit authority for Action batches.
#[expect(
    clippy::too_many_arguments,
    reason = "the batch inputs plus whether its unit holds a bounded read (C016 N6-b)"
)]
pub(crate) fn settle_action_batch_v1(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
    writer_head: WriterHeadKey,
    state: &mut WorldlineState,
    journal: &mut crate::tick_patch::StateJournal,
    state_root_before: Hash,
    commit_global_tick: GlobalTick,
    policy_id: u32,
    unit_holds_bounded_read: bool,
) -> Result<EchoOperationActionBatchSettlementV1, EchoOperationCommitErrorV1> {
    commit_scheduler_action_batch_to_state_v1(
        BatchCommitAuthorization::mint(),
        candidates,
        writer_head,
        state,
        journal,
        state_root_before,
        commit_global_tick,
        policy_id,
        unit_holds_bounded_read,
    )
}

/// Commits one prepared consequence for the hidden direct seam
/// `TrustedRuntimeHost::commit_prepared_echo_operation_v1` only. Not an
/// Action-batch authority: it exists until gate G6 removes that seam (O9).
/// It requires a `DirectSeamWitness`, which only the trusted runtime host
/// module can construct, so privacy confines its callers to that module;
/// `authority_scan_tests` confines the witness to the seam itself.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn commit_direct_seam_prepared_until_g6(
    _witness: crate::trusted_runtime_host::direct_seam::DirectSeamWitness,
    prepared: &PreparedEchoOperationV1,
    state: &mut WorldlineState,
    commit_global_tick: GlobalTick,
) -> Result<EchoOperationCommitMaterialV1, EchoOperationCommitErrorV1> {
    commit_prepared_to_state(
        DirectSeamCommitAuthorization::mint(),
        prepared,
        state,
        commit_global_tick,
    )
}

/// Test adapter for unit tests that commit one prepared consequence.
#[cfg(test)]
pub(crate) fn commit_prepared_for_test(
    prepared: &PreparedEchoOperationV1,
    state: &mut WorldlineState,
    commit_global_tick: GlobalTick,
) -> Result<EchoOperationCommitMaterialV1, EchoOperationCommitErrorV1> {
    commit_prepared_to_state(
        DirectSeamCommitAuthorization::mint(),
        prepared,
        state,
        commit_global_tick,
    )
}
