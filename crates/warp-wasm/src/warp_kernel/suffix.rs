// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Resolve both sides of an import before it enters the receiver's inbox.

use super::{
    error_codes, make_type_id, AbiError, DispatchResponse, IngressEnvelope, KernelPort, WarpKernel,
};
use echo_wasm_abi::kernel_port as abi;
use warp_core::{
    ExportSuffixRequest, ImportSuffixRequest, NodeId, ProvenanceRef, ProvenanceService,
    ProvenanceStore, WitnessedSuffixExportContext, WorldlineId, WorldlineTick,
};

struct RetainedSource<'a>(&'a ProvenanceService);

impl WitnessedSuffixExportContext for RetainedSource<'_> {
    fn source_entries(&self, request: &ExportSuffixRequest) -> Option<Vec<ProvenanceRef>> {
        let source = request.source_worldline_id;
        let base = request.base_frontier;
        if self
            .0
            .commit_summary(source, base.worldline_tick)
            .ok()?
            .commit
            != base
        {
            return None;
        }
        let end = request.target_frontier?.worldline_tick.as_u64();
        if end >= self.0.len(source).ok()? {
            return None;
        }
        (base.worldline_tick.as_u64()..end)
            .map(|index| {
                Some(
                    self.0
                        .commit_summary(source, WorldlineTick::from_raw(index.checked_add(1)?))
                        .ok()?
                        .commit,
                )
            })
            .collect()
    }

    fn boundary_witness(&self, request: &ExportSuffixRequest) -> Option<ProvenanceRef> {
        Some(request.base_frontier)
    }
}

fn invalid(message: &str) -> AbiError {
    AbiError {
        code: error_codes::INVALID_INTENT,
        message: message.into(),
    }
}

impl WarpKernel {
    // A staging tick advances the receiver past the requested basis. Only
    // exact, already committed ingress with a matching local result may
    // bypass fresh admission. Do not resubmit the envelope on this path.
    pub(super) fn retained_import(
        &self,
        request: &abi::ImportSuffixRequest,
        envelope: &IngressEnvelope,
    ) -> Result<Option<DispatchResponse>, AbiError> {
        let Some(record) = self.runtime.committed_submission_for_envelope(envelope) else {
            return Ok(None);
        };
        let missing = || invalid("missing or inconsistent retained import witness");
        let state = self
            .runtime
            .worldlines()
            .get(&record.head_key.worldline_id)
            .ok_or_else(missing)?
            .state();
        let graph = state.store(&state.root().warp_id).ok_or_else(missing)?;
        let result = warp_core::import_suffix_result_node_id(&NodeId(record.ingress_id));
        let Some(warp_core::AttachmentValue::Atom(atom)) = graph.node_attachment(&result) else {
            return Err(missing());
        };
        let witness: abi::ImportSuffixResult =
            echo_wasm_abi::decode_cbor(&atom.bytes).map_err(|_| missing())?;
        if atom.type_id != make_type_id(warp_core::IMPORT_SUFFIX_RESULT_ATTACHMENT_TYPE)
            || witness.bundle_digest != request.bundle.bundle_digest
            || witness.admission.source_shell_digest != request.bundle.source_suffix.witness_digest
            || witness.admission.target_basis != request.target_basis
        {
            return Err(missing());
        }
        Ok(Some(DispatchResponse {
            accepted: false,
            intent_id: record.ingress_id.to_vec(),
            submission_id: Some(record.submission_id.to_vec()),
            submission_generation: Some(record.submission_generation.as_u64()),
            scheduler_status: self.scheduler_status()?,
        }))
    }

    pub(super) fn verify_import(
        &self,
        request: &abi::ImportSuffixRequest,
        receiver: WorldlineId,
    ) -> Result<(), AbiError> {
        let basis_error = || invalid("invalid or stale import target basis");
        let basis = Self::to_core_provenance_ref(request.target_basis.clone())
            .map_err(|_| basis_error())?;
        let tip = self
            .provenance
            .tip_ref(receiver)
            .map_err(|_| basis_error())?;
        if basis.worldline_id != receiver || tip != Some(basis) {
            return Err(basis_error());
        }

        let bundle = &request.bundle;
        let source = Self::to_core_worldline_id(&bundle.source_suffix.source_worldline_id);
        let unverified = || invalid("unverified suffix transport");
        if source == receiver {
            return Err(unverified());
        }
        let history = RetainedSource(&self.provenance);
        let decode_ref =
            |reference| Self::to_core_provenance_ref(reference).map_err(|_| unverified());
        let base = decode_ref(bundle.base_frontier.clone())?;
        let end = decode_ref(bundle.target_frontier.clone())?;
        let shell = &bundle.source_suffix;
        // Bound the retained-history read by the supplied evidence.
        if end
            .worldline_tick
            .as_u64()
            .checked_sub(base.worldline_tick.as_u64())
            != u64::try_from(shell.source_entries.len()).ok()
        {
            return Err(unverified());
        }
        let material = warp_core::WitnessedSuffixShell {
            source_worldline_id: source,
            source_suffix_start_tick: WorldlineTick::from_raw(shell.source_suffix_start_tick.0),
            source_suffix_end_tick: shell
                .source_suffix_end_tick
                .map(|tick| WorldlineTick::from_raw(tick.0)),
            source_entries: shell
                .source_entries
                .iter()
                .cloned()
                .map(decode_ref)
                .collect::<Result<_, _>>()?,
            boundary_witness: shell.boundary_witness.clone().map(decode_ref).transpose()?,
            witness_digest: [0; 32],
            basis_report: None,
        };
        // Only plain staging is supported. Compare the complete wire request,
        // including both digests and any unsolicited settlement reports.
        let canonical = ImportSuffixRequest {
            bundle: warp_core::CausalSuffixBundle::new(base, end, material),
            target_worldline_id: receiver,
            target_basis: basis,
            basis_report: None,
        };
        if &canonical.to_abi() != request {
            return Err(unverified());
        }
        canonical
            .verify_transport(&history, tip)
            .ok_or_else(unverified)?;
        Ok(())
    }
}
