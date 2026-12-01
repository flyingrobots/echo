// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the hidden direct commit seam (census C11, route R3) and
//! the witness its single-commit function requires, until gate G6 removes
//! the seam (O9).
//!
//! It is a leaf: it declares no child module. `DirectSeamWitness` has a
//! private field and a constructor private to this module, so only code in
//! this file can make one; Rust gives that access to a module and its
//! descendants, and this module has none. `authority_scan_tests` pins the
//! one construction to the seam's body and keeps the module a leaf.

use super::{
    not_committed_basis_changed, not_committed_evaluation_authority_mismatch,
    not_committed_installation_unavailable, retain_committed_execution_v1,
    EchoOperationExecutionEvidenceV1, PreparedEchoOperationV1, ProvenanceEntry, RuntimeError,
    TrustedRuntimeHost, TrustedRuntimeHostError, TrustedRuntimeWalError,
    WalRuntimeStateDeltaRecord,
};
use crate::echo_operation::settlement::commit_direct_seam_prepared_until_g6;
use crate::ProvenanceStore as _;

/// Permission to use the direct seam's single-commit function
/// (`settlement::commit_direct_seam_prepared_until_g6`). Only this module
/// can construct it.
pub(crate) struct DirectSeamWitness {
    _private: (),
}

impl DirectSeamWitness {
    fn issue() -> Self {
        Self { _private: () }
    }
}

impl TrustedRuntimeHost {
    /// Transitional host-only seam for directly committing one privately
    /// prepared consequence against its exact evaluation basis.
    ///
    /// Application execution must use scheduler-owned executable-operation
    /// Actions. This direct seam remains hidden for compatibility and focused
    /// tests while that older lifecycle is retired.
    #[doc(hidden)]
    pub fn commit_prepared_echo_operation_v1(
        &mut self,
        prepared: Box<PreparedEchoOperationV1>,
    ) -> Result<EchoOperationExecutionEvidenceV1, TrustedRuntimeHostError> {
        let prepared = *prepared;
        let current_basis = self.echo_operation_evaluation_basis_v1(
            prepared.evaluation_basis().writer_head(),
            prepared.evaluation_basis().application_basis(),
        )?;
        if &current_basis != prepared.evaluation_basis() {
            let frontier = self
                .runtime
                .worldlines()
                .get(&current_basis.writer_head().worldline_id)
                .ok_or_else(|| {
                    RuntimeError::UnknownWorldline(current_basis.writer_head().worldline_id)
                })?;
            return Ok(not_committed_basis_changed(
                &prepared,
                frontier.state().state_root(),
                frontier.frontier_tick(),
            ));
        }
        if self
            .engine
            .installed_echo_operation_package(prepared.package_id())
            .is_none_or(|installed| {
                installed.installed_operation_id() != prepared.installed_operation_id()
            })
        {
            return Ok(not_committed_installation_unavailable(
                &prepared,
                current_basis.state_root(),
                current_basis.worldline_tick(),
            ));
        }
        if !prepared.is_owned_by(&self.echo_operation_evaluation_authority) {
            return Ok(not_committed_evaluation_authority_mismatch(
                &prepared,
                current_basis.state_root(),
                current_basis.worldline_tick(),
            ));
        }

        let mut next_runtime = self.runtime.clone();
        let mut next_provenance = self.provenance.clone();
        let commit_global_tick = next_runtime.advance_global_tick()?;
        let worldline_id = current_basis.writer_head().worldline_id;
        let parents = next_provenance.tip_ref(worldline_id)?.into_iter().collect();
        let worldline_tick = current_basis.worldline_tick();
        let (material, provenance_entry) = {
            let frontier = next_runtime.frontier_mut(&worldline_id)?;
            let material = commit_direct_seam_prepared_until_g6(
                DirectSeamWitness::issue(),
                &prepared,
                frontier.state_mut(),
                commit_global_tick,
            )?;
            let worldline_patch = crate::WorldlineTickPatchV1 {
                header: crate::WorldlineTickHeaderV1 {
                    commit_global_tick,
                    policy_id: material.patch.policy_id(),
                    rule_pack_id: material.patch.rule_pack_id(),
                    plan_digest: material.snapshot.plan_digest,
                    decision_digest: material.snapshot.decision_digest,
                    rewrites_digest: material.snapshot.rewrites_digest,
                },
                warp_id: material.snapshot.root.warp_id,
                ops: material.patch.ops().to_vec(),
                in_slots: material.patch.in_slots().to_vec(),
                out_slots: material.patch.out_slots().to_vec(),
                patch_digest: material.patch.digest(),
            };
            let entry = ProvenanceEntry::local_commit(
                worldline_id,
                worldline_tick,
                commit_global_tick,
                current_basis.writer_head(),
                parents,
                crate::HashTriplet {
                    state_root: material.snapshot.state_root,
                    patch_digest: material.snapshot.patch_digest,
                    commit_hash: material.snapshot.hash,
                },
                worldline_patch,
                Vec::new(),
                Vec::new(),
            )
            .with_tick_receipt(material.tick_receipt.clone());
            next_provenance.append_local_commit(entry.clone())?;
            frontier
                .advance_tick()
                .ok_or(RuntimeError::FrontierTickOverflow(worldline_id))?;
            (material, entry)
        };

        let installed = self
            .engine
            .installed_echo_operation_package(prepared.package_id());
        if let Some(runtime_wal) = self.runtime_wal.as_mut() {
            let installed =
                installed.ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                    detail: "committed operation installation is unavailable for WAL validation",
                })?;
            let state_delta = WalRuntimeStateDeltaRecord::from_provenance_entry(
                material.tick_receipt.digest(),
                None,
                provenance_entry,
            )
            .map_err(TrustedRuntimeWalError::from)?;
            let state_delta_digest = state_delta.digest().map_err(TrustedRuntimeWalError::from)?;
            let retained_execution = retain_committed_execution_v1(&material.evidence)?;
            if let Err(error) = runtime_wal.record_executable_operation_tick(
                material.evidence.receipt(),
                retained_execution,
                &state_delta,
                state_delta_digest,
                installed,
            ) {
                if !runtime_wal.recover_filesystem_executable_operation_tick_after_error(
                    material.evidence.receipt().digest(),
                ) {
                    return Err(error.into());
                }
            }
        }

        self.runtime = next_runtime;
        self.provenance = next_provenance;
        Ok(material.evidence)
    }
}
