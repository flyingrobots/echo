// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Resolve both sides of an import before it enters the receiver's inbox.

use super::{error_codes, AbiError, WarpKernel};
use echo_wasm_abi::kernel_port as abi;
use warp_core::{
    ExportSuffixRequest, ImportSuffixRequest, ProvenanceRef, ProvenanceService, ProvenanceStore,
    WitnessedSuffixExportContext, WorldlineId, WorldlineTick,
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
    pub(super) fn import_receiver(
        &self,
        request: &abi::ImportSuffixRequest,
    ) -> Result<WorldlineId, AbiError> {
        let receiver = Self::to_core_worldline_id(&request.target_worldline_id);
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
        let mapping = canonical
            .verify_transport(&history, tip)
            .ok_or_else(unverified)?;
        Ok(mapping.target_frontier().worldline_id)
    }
}
