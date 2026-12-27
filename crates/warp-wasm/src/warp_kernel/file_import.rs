// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! One occurrence per validated filesystem observation.

use super::WarpKernel;
use echo_file_aperture::{
    HostFileFingerprint, HostFileIdentity, HostFileMetadata, HostFileSnapshot,
};
use echo_wasm_abi::{
    kernel_port::{error_codes, AbiError, DispatchResponse, ImportSuffixRequest},
    pack_import_suffix_intent_v1,
};
use warp_core::{
    make_head_id, ForkStrandReceipt, ForkStrandRequest, HistoryError, InboxPolicy,
    IngressOccurrence, PlaybackMode, ProvenanceRef, RetentionPosture, StrandId, WorldlineId,
    WriterHead, WriterHeadKey,
};

/// Numbers physical reads in one host-issued epoch. Keep one adapter per
/// epoch and allocate a fresh epoch after restart. The host owns file I/O,
/// stable-read validation and the authority to observe the file.
pub struct FileImportAdapter {
    epoch: [u8; 32],
    sequence: u64,
}

/// An immutable observation bound to one canonical EINT import request.
/// Retain this proposal for retries. Forming one has no effect on history.
#[must_use]
#[derive(Clone)]
pub struct FileImportProposal {
    intent: Vec<u8>,
    occurrence: IngressOccurrence,
}

impl FileImportProposal {
    /// The read's stable key, independent of the observed content.
    #[must_use]
    pub fn occurrence_key(&self) -> [u8; 32] {
        self.occurrence.occurrence_key_digest()
    }
}

fn invalid(message: &str) -> AbiError {
    AbiError {
        code: error_codes::INVALID_INTENT,
        message: message.into(),
    }
}

impl FileImportAdapter {
    /// Start a sequence with a host-issued epoch unique across adapters.
    #[must_use]
    pub const fn new(epoch: [u8; 32]) -> Self {
        Self { epoch, sequence: 0 }
    }

    /// Bind a new stable read to the local observation's witnessed suffix.
    /// Call once per read, even if two reads returned identical bytes.
    /// Only digests travel with the import. The host retains the original
    /// evidence and supplies the suffix and receiving basis.
    ///
    /// # Errors
    ///
    /// Refuses inconsistent snapshot evidence, an unencodable import or an
    /// exhausted sequence. Dispatch checks the suffix against retained history.
    pub fn propose(
        &mut self,
        snapshot: HostFileSnapshot,
        request: &ImportSuffixRequest,
    ) -> Result<FileImportProposal, AbiError> {
        let bad = || invalid("invalid file observation");
        let identity = HostFileIdentity::new(
            snapshot.identity.path_evidence,
            snapshot.identity.platform_identity,
        )
        .map_err(|_| bad())?;
        let site = identity.site_id().map_err(|_| bad())?;
        let metadata = HostFileMetadata::for_bytes(&snapshot.bytes).map_err(|_| bad())?;
        let fingerprint = HostFileFingerprint::from_parts(&snapshot.bytes, metadata);
        if metadata != snapshot.metadata || fingerprint != snapshot.fingerprint {
            return Err(bad());
        }
        let intent =
            pack_import_suffix_intent_v1(request).map_err(|_| invalid("invalid import request"))?;
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| invalid("file observation sequence exhausted"))?;
        let key = blake3::Hasher::new_derive_key("echo.file-import.read.v1")
            .update(&self.epoch)
            .update(&self.sequence.to_le_bytes())
            .finalize();
        let applied = blake3::Hasher::new_derive_key("echo.file-import.applied.v1")
            .update(site.as_bytes())
            .update(fingerprint.content_digest.as_bytes())
            .update(&fingerprint.metadata_digest)
            .update(&intent)
            .finalize();
        Ok(FileImportProposal {
            intent,
            occurrence: IngressOccurrence::new(key.into(), applied.into()),
        })
    }
}

impl WarpKernel {
    /// Submit a filesystem proposal through normal import verification and
    /// scheduling. Only an admitted tick can change receiver history.
    ///
    /// # Errors
    ///
    /// Returns the import dispatch error for invalid transport, a stale
    /// receiver basis without a retained result or refused ingress.
    pub fn dispatch_file_import(
        &mut self,
        proposal: &FileImportProposal,
    ) -> Result<DispatchResponse, AbiError> {
        self.dispatch_with_occurrence(&proposal.intent, Some(proposal.occurrence))
    }
}

impl WarpKernel {
    /// Default lane receiving ordinary application intents.
    #[must_use]
    pub fn import_source(&self) -> WorldlineId {
        self.default_worldline
    }

    /// Read the last retained commit reference, or None before the first commit.
    ///
    /// # Errors
    ///
    /// Returns a history error for an unknown lane.
    pub fn import_tip(&self, lane: WorldlineId) -> Result<Option<ProvenanceRef>, HistoryError> {
        self.provenance.tip_ref(lane)
    }

    /// Fork a receiving strand at the exact committed default tip. The trusted
    /// native host supplies fresh identities and the retention posture. The
    /// receiver gets one default writer. No intent is dispatched or tick run.
    ///
    /// # Errors
    ///
    /// Refuses a mismatched source tip or a failed atomic runtime fork.
    pub fn fork_import_receiver(
        &mut self,
        base: ProvenanceRef,
        receiver: WorldlineId,
        strand: StrandId,
        posture: RetentionPosture,
    ) -> Result<ForkStrandReceipt, AbiError> {
        if !matches!(self.import_tip(self.default_worldline), Ok(Some(tip)) if tip == base) {
            return Err(AbiError {
                code: error_codes::INVALID_CONTROL,
                message: "fork requires the current default source tip".into(),
            });
        }
        let writer = WriterHead::with_routing(
            WriterHeadKey {
                worldline_id: receiver,
                head_id: make_head_id("default"),
            },
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            true,
        );
        let receipt = self
            .runtime
            .fork_strand(
                &mut self.provenance,
                ForkStrandRequest {
                    strand_id: strand,
                    source_lane_id: self.default_worldline,
                    fork_tick: base.worldline_tick,
                    child_worldline_id: receiver,
                    writer_heads: vec![writer],
                    retention_posture: posture,
                },
            )
            .map_err(|error| AbiError {
                code: error_codes::ENGINE_ERROR,
                message: error.to_string(),
            })?;
        self.refresh_scheduler_status();
        Ok(receipt)
    }
}
