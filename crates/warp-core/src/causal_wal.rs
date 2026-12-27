// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo-owned causal write-ahead log primitives.
//!
//! This module implements the causal WAL primitives described in
//! `docs/topics/WAL.md`. Its core invariant is:
//!
//! ```text
//! Records are recorded.
//! Transactions are committed.
//! History begins at WalTransactionCommit.
//! ```
//!
//! Causal-anchor admission transaction construction is an admission-kernel
//! authority and is intentionally absent from the downstream API. The public
//! transaction builder carries no admission capability even when a caller
//! selects the observable admission enum labels:
//!
//! ```compile_fail
//! use warp_core::causal_wal::build_causal_anchor_admission_transaction;
//! ```
//!
//! Likewise, arbitrary recovery reports can only produce observation evidence;
//! sealing local recovered authority is reserved for the trusted runtime:
//!
//! ```compile_fail
//! use warp_core::causal_wal::recover_causal_anchor_admissions;
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use thiserror::Error;

use crate::attachment::{AtomPayload, AttachmentValue};
use crate::braid::{BraidEvent, BraidStatus};
use crate::braid_shell::BraidMemberRef;
#[cfg(any(test, feature = "trusted_runtime"))]
use crate::causal_anchor::{prepare_causal_anchor_admission, CausalAnchorClaim};
use crate::causal_anchor::{
    validate_causal_anchor_admission_evidence, CausalAnchorAdmissionReceipt, CausalAnchorError,
    CausalAnchorFact, CausalAnchorId, CausalFrontierRef,
};
use crate::clock::WorldlineTick;
use crate::contract_registry::{
    ContractEvidenceIdentity, ContractOperationKind, InstalledContractPackageId,
    InstalledInvocationEvidence,
};
use crate::graph::GraphStore;
use crate::head::{HeadId, WriterHeadKey};
use crate::ident::{EdgeId, Hash, NodeId};
use crate::provenance_codec::{
    decode_local_commit_v1, encode_local_commit_v1, RetainedProvenanceError,
};
use crate::provenance_store::ProvenanceEntry;
use crate::provider_contract::{
    InstalledProviderContractPackageIdV1, InstalledProviderDigestIdentityV1,
    ProviderContractEvidenceIdentityV1, ProviderPackageReferenceV1,
};
use crate::record::{EdgeRecord, NodeRecord};
use crate::revelation::{AuthorityDomainId, AuthorityDomainRef, OriginId};
use crate::strand::StrandId;
use crate::worldline::WorldlineId;
use crate::wsc::{validate_wsc, WscFile};
use crate::{CausalTickReceiptRef, CAUSAL_TICK_RECEIPT_REF_LEN};

mod log_directory;
mod segment_scan;
mod unfinished_pieces;

#[cfg(all(feature = "trusted_runtime", not(target_arch = "wasm32")))]
pub(crate) use log_directory::LockedImage;
use log_directory::{EntryKind, LogDirectory};
pub use segment_scan::WalSegmentDamage;
use segment_scan::{damaged, scan_segment, SegmentScan, DISK_RECORD_COMMIT, DISK_RECORD_FRAME};
pub use unfinished_pieces::{WalPieceContents, WalRemovedFiles, WalUnfinishedPiece};

const WAL_FRAME_DOMAIN: &[u8] = b"echo:causal_wal:frame:v1\0";
const WAL_PAYLOAD_DOMAIN: &[u8] = b"echo:causal_wal:payload:v1\0";
const WAL_WRITER_EPOCH_LEDGER_DOMAIN: &[u8] = b"echo:causal_wal:writer_epoch_ledger:v1\0";
const WAL_WRITER_EPOCH_LEDGER_MAGIC: &[u8; 8] = b"EWEP0001";
const WAL_WRITER_EPOCH_LEDGER_VERSION: u16 = 1;
const WAL_WRITER_EPOCH_RETAINED_CLOSED_LIMIT: usize = 1;
const WAL_TICK_RECEIPT_MAGIC_V2: &[u8; 8] = b"ETICK002";
const WAL_TICK_RECEIPT_BATCH_MAGIC_V3: &[u8; 8] = b"ETICK003";
const WAL_RECEIPT_CORRELATION_MAGIC_V2: &[u8; 8] = b"ERCOR002";
const LEGACY_TICK_RECEIPT_PAYLOAD_LEN: usize = 3 * core::mem::size_of::<Hash>() + 1;
const LEGACY_RECEIPT_CORRELATION_PREFIX_LEN: usize = 3 * core::mem::size_of::<Hash>();
const WAL_RECORDS_ROOT_DOMAIN: &[u8] = b"echo:causal_wal:records_root:v1\0";
const WAL_FRONTIERS_ROOT_DOMAIN: &[u8] = b"echo:causal_wal:frontiers_root:v1\0";
const WAL_COMMIT_DOMAIN: &[u8] = b"echo:causal_wal:commit:v1\0";
const WAL_RECOVERED_INDEX_ROOT_DOMAIN: &[u8] = b"echo:causal_wal:recovered_index_root:v1\0";
const WAL_HEADER_CHECKSUM_DOMAIN: &[u8] = b"echo:causal_wal:header_checksum:v1\0";
const WAL_FRAME_CHECKSUM_DOMAIN: &[u8] = b"echo:causal_wal:frame_checksum:v1\0";
const WAL_RUNTIME_STATE_DELTA_DOMAIN: &[u8] = b"echo:causal_wal:runtime_state_delta:v1\0";
const WAL_RUNTIME_STATE_DELTA_MAGIC_V1: &[u8; 8] = b"ERSD0001";
// This tagged family is intentionally extensible under the v1 state-delta
// envelope. Older decoders reject unknown tags instead of misinterpreting new
// evidence, while tags 0 and 1 retain their exact historical byte layouts.
const WAL_INVOCATION_EVIDENCE_NONE_TAG: u8 = 0;
const WAL_INVOCATION_EVIDENCE_LEGACY_CONTRACT_TAG: u8 = 1;
const WAL_INVOCATION_EVIDENCE_PROVIDER_V1_TAG: u8 = 2;
const WAL_DISK_RECORD_DOMAIN: &[u8] = b"echo:causal_wal:disk_record:v1\0";
const WAL_PROJECTION_ROOT_DOMAIN: &[u8] = b"echo:causal_wal:projection:root:v1\0";
const WAL_PROJECTION_WRITER_EPOCH_DOMAIN: &[u8] = b"echo:causal_wal:projection:writer_epoch:v1\0";
const WAL_PROJECTION_SEGMENT_DOMAIN: &[u8] = b"echo:causal_wal:projection:segment:v1\0";
const WAL_PROJECTION_COMMIT_ANCHOR_DOMAIN: &[u8] = b"echo:causal_wal:projection:commit_anchor:v1\0";
const WAL_PROJECTION_RECOVERY_CERTIFICATE_DOMAIN: &[u8] =
    b"echo:causal_wal:projection:recovery_certificate:v1\0";
const WAL_PROJECTION_GRAPH_NODE_DOMAIN: &[u8] = b"echo:causal_wal:projection_graph:node:v1\0";
const WAL_PROJECTION_GRAPH_EDGE_DOMAIN: &[u8] = b"echo:causal_wal:projection_graph:edge:v1\0";
const WAL_RECOVERY_CERTIFICATE_DOMAIN: &[u8] = b"echo:causal_wal:recovery_certificate:v1\0";
const WRITER_HEAD_KEY_PAYLOAD_LEN: usize = 64;
const CHECKPOINT_FILE_MAGIC: &[u8; 8] = b"ECWALCP1";
const WAL_SEGMENT_RECORD_MAGIC: &[u8; 8] = b"ECWALR1!";
const WAL_SEGMENTS_DIR: &str = "segments";
/// Where a log keeps its segments, and where logs of the first layout did.
const SEGMENT_DIRECTORIES: [&str; 2] = [WAL_SEGMENTS_DIR, ""];
const WAL_LOCK_FILE: &str = "writer-epoch.lock";
const WAL_MANIFEST_FILE: &str = "manifest.ecwal";
const WAL_WRITER_EPOCH_LEDGER_FILE: &str = "writer-epochs.ecwal";
/// The directory in which the holder of the lease prepares its files.
const WAL_LEASE_SCRATCH_DIR: &str = "writer-scratch";
/// Where earlier versions prepared the manifest and the epoch ledger.
const WAL_EARLIER_TEMPORARIES: [&str; 2] = [".manifest.ecwal.tmp", ".writer-epochs.ecwal.tmp"];
pub(crate) const TRUSTED_RUNTIME_WAL_DOMAIN: &[u8] = b"echo:trusted-runtime-wal:v1\0";

/// WSC schema label for materialized WAL projection graph facts.
pub const WAL_PROJECTION_GRAPH_SCHEMA: &str = "echo/wal-projection-graph/schema/v1";
/// WARP id label for materialized WAL projection graph facts.
pub const WAL_PROJECTION_GRAPH_WARP: &str = "echo/wal-projection-graph/warp/v1";
/// Node type for the materialized WAL projection root fact.
pub const WAL_PROJECTION_GRAPH_ROOT_NODE_TYPE: &str = "echo/wal-projection-graph/root-node/v1";
/// Node type for materialized WAL writer epoch facts.
pub const WAL_PROJECTION_GRAPH_WRITER_EPOCH_NODE_TYPE: &str =
    "echo/wal-projection-graph/writer-epoch-node/v1";
/// Node type for materialized WAL segment facts.
pub const WAL_PROJECTION_GRAPH_SEGMENT_NODE_TYPE: &str =
    "echo/wal-projection-graph/segment-node/v1";
/// Node type for materialized WAL commit-anchor facts.
pub const WAL_PROJECTION_GRAPH_COMMIT_ANCHOR_NODE_TYPE: &str =
    "echo/wal-projection-graph/commit-anchor-node/v1";
/// Node type for materialized recovery-certificate reference facts.
pub const WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_NODE_TYPE: &str =
    "echo/wal-projection-graph/recovery-certificate-node/v1";
/// Edge type from the WAL projection root to writer epoch facts.
pub const WAL_PROJECTION_GRAPH_WRITER_EPOCH_EDGE_TYPE: &str =
    "echo/wal-projection-graph/root-writer-epoch-edge/v1";
/// Edge type from the WAL projection root to segment facts.
pub const WAL_PROJECTION_GRAPH_SEGMENT_EDGE_TYPE: &str =
    "echo/wal-projection-graph/root-segment-edge/v1";
/// Edge type from the WAL projection root to commit-anchor facts.
pub const WAL_PROJECTION_GRAPH_ROOT_COMMIT_ANCHOR_EDGE_TYPE: &str =
    "echo/wal-projection-graph/root-commit-anchor-edge/v1";
/// Edge type from the WAL projection root to recovery-certificate facts.
pub const WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_EDGE_TYPE: &str =
    "echo/wal-projection-graph/root-recovery-certificate-edge/v1";
/// Edge type from a WAL segment fact to its commit-anchor facts.
pub const WAL_PROJECTION_GRAPH_SEGMENT_COMMIT_ANCHOR_EDGE_TYPE: &str =
    "echo/wal-projection-graph/segment-commit-anchor-edge/v1";
/// Attachment type for WAL projection root fact payloads.
pub const WAL_PROJECTION_GRAPH_ROOT_ATTACHMENT_TYPE: &str =
    "echo/wal-projection-graph/root-attachment/v1";
/// Attachment type for WAL writer epoch fact payloads.
pub const WAL_PROJECTION_GRAPH_WRITER_EPOCH_ATTACHMENT_TYPE: &str =
    "echo/wal-projection-graph/writer-epoch-attachment/v1";
/// Attachment type for WAL segment fact payloads.
pub const WAL_PROJECTION_GRAPH_SEGMENT_ATTACHMENT_TYPE: &str =
    "echo/wal-projection-graph/segment-attachment/v1";
/// Attachment type for WAL commit-anchor fact payloads.
pub const WAL_PROJECTION_GRAPH_COMMIT_ANCHOR_ATTACHMENT_TYPE: &str =
    "echo/wal-projection-graph/commit-anchor-attachment/v1";
/// Attachment type for recovery-certificate reference fact payloads.
pub const WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_ATTACHMENT_TYPE: &str =
    "echo/wal-projection-graph/recovery-certificate-attachment/v1";

/// Current in-memory causal WAL version.
pub const CAUSAL_WAL_VERSION: u16 = 1;

/// Logical sequence number assigned to a WAL frame.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lsn(u64);

impl Lsn {
    /// Builds an LSN from its raw value.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw LSN value.
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Returns the next LSN, or `None` on overflow.
    pub fn checked_next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Stable identifier for a WAL transaction.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WalTransactionId(Hash);

impl WalTransactionId {
    /// Builds a transaction id from a canonical digest.
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the canonical transaction id bytes.
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identifier for a writer epoch.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WriterEpochId(Hash);

impl WriterEpochId {
    /// Builds an epoch id from a canonical digest.
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the canonical epoch id bytes.
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identifier for a WAL segment.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WalSegmentId(u64);

impl WalSegmentId {
    /// Builds a segment id from its raw value.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw segment id.
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Position of a frame inside its transaction.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TransactionLocalIndex(u32);

impl TransactionLocalIndex {
    /// Builds a transaction-local frame index from its raw value.
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw transaction-local frame index.
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Returns the next local index, or `None` on overflow.
    pub fn checked_next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Configured durability mode for a WAL transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalDurabilityMode {
    /// File and directory sync semantics satisfy the ACK contract.
    StrictFilesystem,
    /// Object and manifest commit semantics satisfy the ACK contract.
    StrictObjectStore,
    /// Development or test mode only; not release durability.
    Buffered,
    /// Recover and inspect without appending or truncating.
    ReadOnlyRecovery,
    /// Process-local mode with no durable causal-history claim.
    Disabled,
}

impl WalDurabilityMode {
    fn code(self) -> u8 {
        match self {
            Self::StrictFilesystem => 1,
            Self::StrictObjectStore => 2,
            Self::Buffered => 3,
            Self::ReadOnlyRecovery => 4,
            Self::Disabled => 5,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::StrictFilesystem),
            2 => Ok(Self::StrictObjectStore),
            3 => Ok(Self::Buffered),
            4 => Ok(Self::ReadOnlyRecovery),
            5 => Ok(Self::Disabled),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalDurabilityMode",
                code,
            }),
        }
    }
}

/// Authority plane allowed to record a WAL fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalAppendAuthority {
    /// Echo submission-intake authority.
    SubmissionIntake,
    /// Trusted scheduler/runtime authority.
    TrustedScheduler,
    /// Trusted runtime-control authority.
    RuntimeControl,
    /// Echo admission-kernel authority.
    AdmissionKernel,
    /// Echo executable-operation interpreter and commit authority.
    ExecutionKernel,
    /// Echo external-action request and settlement coordinator authority.
    ExternalActionCoordinator,
    /// Recovery authority.
    Recovery,
}

/// First-cut transaction kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalTransactionKind {
    /// Submission intake acceptance.
    SubmissionIntake,
    /// Scheduler-owned tick transaction.
    SchedulerTick,
    /// Runtime posture or control transaction.
    RuntimePosture,
    /// Checkpoint publication evidence.
    Checkpoint,
    /// Side-effect outbox transaction.
    MaterializationOutbox,
    /// Topology-changing strand, braid, or suffix-import intent evidence.
    TopologyIntent,
    /// Echo-owned causal-anchor admission.
    CausalAnchorAdmission,
    /// Runtime-owner installation of admitted executable operation meaning.
    ExecutableOperationInstallation,
    /// Execution-kernel-owned commit of one executable operation consequence.
    ExecutableOperationTick,
    /// Echo-owned admission of one external-action request before execution.
    ExternalActionRequest,
    /// Echo-owned claim of one admitted external-action request.
    ExternalActionClaim,
    /// Echo-owned admission of one external-action settlement.
    ExternalActionSettlement,
}

impl WalTransactionKind {
    /// Returns the stable numeric code persisted in the WAL.
    #[must_use]
    pub const fn stable_code(self) -> u8 {
        match self {
            Self::SubmissionIntake => 1,
            Self::SchedulerTick => 2,
            Self::RuntimePosture => 3,
            Self::Checkpoint => 4,
            Self::MaterializationOutbox => 5,
            Self::TopologyIntent => 6,
            Self::CausalAnchorAdmission => 7,
            Self::ExecutableOperationInstallation => 8,
            Self::ExecutableOperationTick => 9,
            Self::ExternalActionRequest => 10,
            Self::ExternalActionClaim => 11,
            Self::ExternalActionSettlement => 12,
        }
    }

    fn code(self) -> u8 {
        self.stable_code()
    }

    fn required_authority(self) -> WalAppendAuthority {
        match self {
            Self::SubmissionIntake => WalAppendAuthority::SubmissionIntake,
            Self::SchedulerTick | Self::MaterializationOutbox | Self::TopologyIntent => {
                WalAppendAuthority::TrustedScheduler
            }
            Self::RuntimePosture | Self::ExecutableOperationInstallation => {
                WalAppendAuthority::RuntimeControl
            }
            Self::CausalAnchorAdmission => WalAppendAuthority::AdmissionKernel,
            Self::ExecutableOperationTick => WalAppendAuthority::ExecutionKernel,
            Self::ExternalActionRequest
            | Self::ExternalActionClaim
            | Self::ExternalActionSettlement => WalAppendAuthority::ExternalActionCoordinator,
            Self::Checkpoint => WalAppendAuthority::Recovery,
        }
    }

    pub(crate) const fn external_action_record_kind(self) -> Option<WalRecordKind> {
        match self {
            Self::ExternalActionRequest => Some(WalRecordKind::ExternalActionRequestRecorded),
            Self::ExternalActionClaim => Some(WalRecordKind::ExternalActionClaimRecorded),
            Self::ExternalActionSettlement => Some(WalRecordKind::ExternalActionSettlementRecorded),
            _ => None,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::SubmissionIntake),
            2 => Ok(Self::SchedulerTick),
            3 => Ok(Self::RuntimePosture),
            4 => Ok(Self::Checkpoint),
            5 => Ok(Self::MaterializationOutbox),
            6 => Ok(Self::TopologyIntent),
            7 => Ok(Self::CausalAnchorAdmission),
            8 => Ok(Self::ExecutableOperationInstallation),
            9 => Ok(Self::ExecutableOperationTick),
            10 => Ok(Self::ExternalActionRequest),
            11 => Ok(Self::ExternalActionClaim),
            12 => Ok(Self::ExternalActionSettlement),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalTransactionKind",
                code,
            }),
        }
    }
}

/// Causal WAL record kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WalRecordKind {
    /// Echo accepted a canonical submission into semantic ingress history.
    SubmissionAcceptedRecorded,
    /// Echo recorded submission acceptance evidence.
    SubmissionAcceptanceEvidenceRecorded,
    /// Echo retained the canonical submission envelope needed for replay.
    SubmissionEnvelopeRetained,
    /// Trusted runtime recorded a law witness.
    RuntimeLawWitnessRecorded,
    /// Trusted runtime issued runtime admission-ticket evidence.
    RuntimeAdmissionTicketIssued,
    /// Trusted runtime recorded ticketed runtime ingress.
    TicketedRuntimeIngressRecorded,
    /// Trusted scheduler recorded a tick receipt.
    TickReceiptRecorded,
    /// Trusted scheduler recorded a runtime state delta.
    RuntimeStateDeltaRecorded,
    /// Trusted scheduler recorded receipt-correlation index material.
    ReceiptCorrelationRecorded,
    /// Runtime recorded a retained reading envelope reference.
    ReadingEnvelopeRetained,
    /// Runtime recorded a durable retained-material reference.
    RetainedMaterialRefRecorded,
    /// Runtime recorded scoped scheduler-fault quarantine posture.
    SchedulerFaultQuarantined,
    /// Trusted runtime recorded runtime-control posture.
    TrustedRuntimeControlRecorded,
    /// Runtime recorded checkpoint publication evidence.
    CheckpointPublicationRecorded,
    /// Runtime recorded side-effect materialization intent.
    MaterializationIntentRecorded,
    /// Runtime recorded side-effect materialization observation.
    MaterializationEffectObserved,
    /// Runtime recorded recovery posture.
    RecoveryPostureRecorded,
    /// Runtime recorded accepted strand fork topology evidence.
    TopologyStrandForkRecorded,
    /// Runtime recorded accepted strand drop topology evidence.
    TopologyStrandDropRecorded,
    /// Runtime recorded accepted braid lifecycle event evidence.
    TopologyBraidEventRecorded,
    /// Runtime recorded retained braid-shell topology evidence.
    TopologyBraidShellRetained,
    /// Runtime recorded witnessed suffix import topology evidence.
    TopologySuffixImportRecorded,
    /// Echo admission kernel recorded an admitted causal-anchor fact.
    CausalAnchorFactRecorded,
    /// Echo admission kernel recorded the matching causal-anchor receipt.
    CausalAnchorAdmissionReceiptRecorded,
    /// Runtime owner retained one exact admitted executable operation package.
    ExecutableOperationPackageInstalled,
    /// Echo execution kernel retained one typed executable operation outcome.
    ExecutableOperationExecutionRecorded,
    /// Echo execution kernel retained the outcome's replayable state delta.
    ExecutableOperationStateDeltaRecorded,
    /// Trusted scheduler retained one typed executable-operation Action
    /// outcome inside a scheduler-owned Tick.
    ExecutableOperationActionOutcomeRecorded,
    /// Echo recorded a canonical external-action request before execution.
    ExternalActionRequestRecorded,
    /// Echo recorded one bounded external-action claim.
    ExternalActionClaimRecorded,
    /// Echo admitted one schema-bound external-action settlement.
    ExternalActionSettlementRecorded,
    /// Runtime retained an immutable operation observation or request binding,
    /// a bounded-read grant, or one change to one host session.
    ExecutableOperationContextRetained,
    /// Trusted scheduler recorded a settlement unit that made no application
    /// commit (`ActionAttemptRecorded`, ruling C016 N1): the only frame of its
    /// `SchedulerTick` transaction.
    ActionAttemptRecorded,
    /// One scheduler-owned slot decision and its bound candidate.
    SlotOutcomeRecorded,
    /// Echo recorded a static admission refusal (`EOACT004` tag 10, ruling
    /// C016 N2 rule 8): the only frame of its `SubmissionIntake`
    /// transaction.
    ActionAdmissionRefusalRecorded,
}

impl WalRecordKind {
    /// Returns the canonical record kind label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SubmissionAcceptedRecorded => "SubmissionAcceptedRecorded",
            Self::SubmissionAcceptanceEvidenceRecorded => "SubmissionAcceptanceEvidenceRecorded",
            Self::SubmissionEnvelopeRetained => "SubmissionEnvelopeRetained",
            Self::RuntimeLawWitnessRecorded => "RuntimeLawWitnessRecorded",
            Self::RuntimeAdmissionTicketIssued => "RuntimeAdmissionTicketIssued",
            Self::TicketedRuntimeIngressRecorded => "TicketedRuntimeIngressRecorded",
            Self::TickReceiptRecorded => "TickReceiptRecorded",
            Self::RuntimeStateDeltaRecorded => "RuntimeStateDeltaRecorded",
            Self::ReceiptCorrelationRecorded => "ReceiptCorrelationRecorded",
            Self::ReadingEnvelopeRetained => "ReadingEnvelopeRetained",
            Self::RetainedMaterialRefRecorded => "RetainedMaterialRefRecorded",
            Self::SchedulerFaultQuarantined => "SchedulerFaultQuarantined",
            Self::TrustedRuntimeControlRecorded => "TrustedRuntimeControlRecorded",
            Self::CheckpointPublicationRecorded => "CheckpointPublicationRecorded",
            Self::MaterializationIntentRecorded => "MaterializationIntentRecorded",
            Self::MaterializationEffectObserved => "MaterializationEffectObserved",
            Self::RecoveryPostureRecorded => "RecoveryPostureRecorded",
            Self::TopologyStrandForkRecorded => "TopologyStrandForkRecorded",
            Self::TopologyStrandDropRecorded => "TopologyStrandDropRecorded",
            Self::TopologyBraidEventRecorded => "TopologyBraidEventRecorded",
            Self::TopologyBraidShellRetained => "TopologyBraidShellRetained",
            Self::TopologySuffixImportRecorded => "TopologySuffixImportRecorded",
            Self::CausalAnchorFactRecorded => "CausalAnchorFactRecorded",
            Self::CausalAnchorAdmissionReceiptRecorded => "CausalAnchorAdmissionReceiptRecorded",
            Self::ExecutableOperationPackageInstalled => "ExecutableOperationPackageInstalled",
            Self::ExecutableOperationExecutionRecorded => "ExecutableOperationExecutionRecorded",
            Self::ExecutableOperationStateDeltaRecorded => "ExecutableOperationStateDeltaRecorded",
            Self::ExecutableOperationActionOutcomeRecorded => {
                "ExecutableOperationActionOutcomeRecorded"
            }
            Self::ExternalActionRequestRecorded => "ExternalActionRequestRecorded",
            Self::ExternalActionClaimRecorded => "ExternalActionClaimRecorded",
            Self::ExternalActionSettlementRecorded => "ExternalActionSettlementRecorded",
            Self::ExecutableOperationContextRetained => "ExecutableOperationContextRetained",
            Self::ActionAttemptRecorded => "ActionAttemptRecorded",
            Self::SlotOutcomeRecorded => "SlotOutcomeRecorded",
            Self::ActionAdmissionRefusalRecorded => "ActionAdmissionRefusalRecorded",
        }
    }

    /// Returns the append authority required for this record kind.
    pub const fn required_authority(self) -> WalAppendAuthority {
        match self {
            Self::SubmissionAcceptedRecorded
            | Self::SubmissionAcceptanceEvidenceRecorded
            | Self::SubmissionEnvelopeRetained
            | Self::ActionAdmissionRefusalRecorded => WalAppendAuthority::SubmissionIntake,
            Self::RuntimeLawWitnessRecorded
            | Self::RuntimeAdmissionTicketIssued
            | Self::TicketedRuntimeIngressRecorded
            | Self::TickReceiptRecorded
            | Self::RuntimeStateDeltaRecorded
            | Self::ReceiptCorrelationRecorded
            | Self::ExecutableOperationActionOutcomeRecorded
            | Self::ActionAttemptRecorded
            | Self::SlotOutcomeRecorded
            | Self::ReadingEnvelopeRetained
            | Self::RetainedMaterialRefRecorded
            | Self::MaterializationIntentRecorded
            | Self::MaterializationEffectObserved
            | Self::TopologyStrandForkRecorded
            | Self::TopologyStrandDropRecorded
            | Self::TopologyBraidEventRecorded
            | Self::TopologyBraidShellRetained
            | Self::TopologySuffixImportRecorded => WalAppendAuthority::TrustedScheduler,
            Self::SchedulerFaultQuarantined | Self::TrustedRuntimeControlRecorded => {
                WalAppendAuthority::RuntimeControl
            }
            Self::ExecutableOperationPackageInstalled
            | Self::ExecutableOperationContextRetained => WalAppendAuthority::RuntimeControl,
            Self::ExecutableOperationExecutionRecorded
            | Self::ExecutableOperationStateDeltaRecorded => WalAppendAuthority::ExecutionKernel,
            Self::CausalAnchorFactRecorded | Self::CausalAnchorAdmissionReceiptRecorded => {
                WalAppendAuthority::AdmissionKernel
            }
            Self::ExternalActionRequestRecorded
            | Self::ExternalActionClaimRecorded
            | Self::ExternalActionSettlementRecorded => {
                WalAppendAuthority::ExternalActionCoordinator
            }
            Self::CheckpointPublicationRecorded | Self::RecoveryPostureRecorded => {
                WalAppendAuthority::Recovery
            }
        }
    }

    /// Returns `true` when the label obeys the recorded-not-committed grammar.
    pub fn obeys_recorded_not_committed_grammar(self) -> bool {
        !self.label().contains("Committed")
    }

    fn code(self) -> u8 {
        self.stable_code()
    }

    /// Returns the stable numeric code persisted in the WAL.
    #[must_use]
    pub const fn stable_code(self) -> u8 {
        match self {
            Self::SubmissionAcceptedRecorded => 1,
            Self::SubmissionAcceptanceEvidenceRecorded => 2,
            Self::RuntimeLawWitnessRecorded => 3,
            Self::RuntimeAdmissionTicketIssued => 4,
            Self::TicketedRuntimeIngressRecorded => 5,
            Self::TickReceiptRecorded => 6,
            Self::RuntimeStateDeltaRecorded => 7,
            Self::ReceiptCorrelationRecorded => 8,
            Self::ReadingEnvelopeRetained => 9,
            Self::RetainedMaterialRefRecorded => 10,
            Self::SchedulerFaultQuarantined => 11,
            Self::TrustedRuntimeControlRecorded => 12,
            Self::CheckpointPublicationRecorded => 13,
            Self::MaterializationIntentRecorded => 14,
            Self::MaterializationEffectObserved => 15,
            Self::RecoveryPostureRecorded => 16,
            Self::TopologyStrandForkRecorded => 17,
            Self::TopologyStrandDropRecorded => 18,
            Self::TopologyBraidEventRecorded => 19,
            Self::TopologyBraidShellRetained => 20,
            Self::TopologySuffixImportRecorded => 21,
            Self::SubmissionEnvelopeRetained => 22,
            Self::CausalAnchorFactRecorded => 23,
            Self::CausalAnchorAdmissionReceiptRecorded => 24,
            Self::ExecutableOperationPackageInstalled => 25,
            Self::ExecutableOperationExecutionRecorded => 26,
            Self::ExecutableOperationStateDeltaRecorded => 27,
            Self::ExecutableOperationActionOutcomeRecorded => 28,
            Self::ExternalActionRequestRecorded => 29,
            Self::ExternalActionClaimRecorded => 30,
            Self::ExternalActionSettlementRecorded => 31,
            Self::ExecutableOperationContextRetained => 32,
            Self::ActionAttemptRecorded => 33,
            Self::ActionAdmissionRefusalRecorded => 34,
            Self::SlotOutcomeRecorded => 35,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::SubmissionAcceptedRecorded),
            2 => Ok(Self::SubmissionAcceptanceEvidenceRecorded),
            3 => Ok(Self::RuntimeLawWitnessRecorded),
            4 => Ok(Self::RuntimeAdmissionTicketIssued),
            5 => Ok(Self::TicketedRuntimeIngressRecorded),
            6 => Ok(Self::TickReceiptRecorded),
            7 => Ok(Self::RuntimeStateDeltaRecorded),
            8 => Ok(Self::ReceiptCorrelationRecorded),
            9 => Ok(Self::ReadingEnvelopeRetained),
            10 => Ok(Self::RetainedMaterialRefRecorded),
            11 => Ok(Self::SchedulerFaultQuarantined),
            12 => Ok(Self::TrustedRuntimeControlRecorded),
            13 => Ok(Self::CheckpointPublicationRecorded),
            14 => Ok(Self::MaterializationIntentRecorded),
            15 => Ok(Self::MaterializationEffectObserved),
            16 => Ok(Self::RecoveryPostureRecorded),
            17 => Ok(Self::TopologyStrandForkRecorded),
            18 => Ok(Self::TopologyStrandDropRecorded),
            19 => Ok(Self::TopologyBraidEventRecorded),
            20 => Ok(Self::TopologyBraidShellRetained),
            21 => Ok(Self::TopologySuffixImportRecorded),
            22 => Ok(Self::SubmissionEnvelopeRetained),
            23 => Ok(Self::CausalAnchorFactRecorded),
            24 => Ok(Self::CausalAnchorAdmissionReceiptRecorded),
            25 => Ok(Self::ExecutableOperationPackageInstalled),
            26 => Ok(Self::ExecutableOperationExecutionRecorded),
            27 => Ok(Self::ExecutableOperationStateDeltaRecorded),
            28 => Ok(Self::ExecutableOperationActionOutcomeRecorded),
            29 => Ok(Self::ExternalActionRequestRecorded),
            30 => Ok(Self::ExternalActionClaimRecorded),
            31 => Ok(Self::ExternalActionSettlementRecorded),
            32 => Ok(Self::ExecutableOperationContextRetained),
            33 => Ok(Self::ActionAttemptRecorded),
            34 => Ok(Self::ActionAdmissionRefusalRecorded),
            35 => Ok(Self::SlotOutcomeRecorded),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalRecordKind",
                code,
            }),
        }
    }
}

/// Identity of the canonical payload codec.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PayloadCodecId(Hash);

impl PayloadCodecId {
    /// Builds a codec id from a hash.
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the codec id bytes.
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Identity of the payload schema.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PayloadSchemaId(Hash);

impl PayloadSchemaId {
    /// Builds a schema id from a hash.
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the schema id bytes.
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// WAL payload compression posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalCompressionKind {
    /// Payload bytes are not compressed.
    None,
}

impl WalCompressionKind {
    fn code(self) -> u8 {
        match self {
            Self::None => 0,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            0 => Ok(Self::None),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalCompressionKind",
                code,
            }),
        }
    }
}

/// WAL payload revelation posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalRedactionPosture {
    /// Full payload bytes are present.
    Present,
    /// WAL carries digest-only evidence.
    DigestOnly,
    /// WAL carries retained-reference evidence.
    RetainedRef,
    /// Payload bytes are encrypted.
    Encrypted,
    /// Payload bytes are redacted by policy.
    RedactedByPolicy,
}

impl WalRedactionPosture {
    fn code(self) -> u8 {
        match self {
            Self::Present => 1,
            Self::DigestOnly => 2,
            Self::RetainedRef => 3,
            Self::Encrypted => 4,
            Self::RedactedByPolicy => 5,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::Present),
            2 => Ok(Self::DigestOnly),
            3 => Ok(Self::RetainedRef),
            4 => Ok(Self::Encrypted),
            5 => Ok(Self::RedactedByPolicy),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalRedactionPosture",
                code,
            }),
        }
    }
}

/// Runtime frontier family affected by a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AffectedFrontierKind {
    /// Submission queue frontier.
    SubmissionQueue,
    /// Runtime state frontier.
    RuntimeState,
    /// Receipt/correlation frontier.
    ReceiptIndex,
    /// Reading/index frontier.
    ReadingIndex,
    /// Runtime control posture frontier.
    RuntimeControl,
    /// Checkpoint/index frontier.
    CheckpointIndex,
    /// Topology recovery index frontier.
    TopologyIndex,
    /// Causal-anchor admission index frontier.
    CausalAnchorIndex,
    /// Installed executable-operation catalog frontier.
    ExecutableOperationCatalog,
    /// Typed executable-operation receipt frontier.
    ExecutableOperationReceiptIndex,
    /// Durable external-action lifecycle frontier.
    ExternalActionIndex,
    /// Recorded no-commit settlement units (ruling C016 N1).
    ActionAttemptIndex,
    /// Ordered slot decisions, including refusals.
    SlotOutcomes,
}

impl AffectedFrontierKind {
    /// Returns the stable numeric code committed into frontier roots.
    #[must_use]
    pub const fn stable_code(self) -> u8 {
        match self {
            Self::SubmissionQueue => 1,
            Self::RuntimeState => 2,
            Self::ReceiptIndex => 3,
            Self::ReadingIndex => 4,
            Self::RuntimeControl => 5,
            Self::CheckpointIndex => 6,
            Self::TopologyIndex => 7,
            Self::CausalAnchorIndex => 8,
            Self::ExecutableOperationCatalog => 9,
            Self::ExecutableOperationReceiptIndex => 10,
            Self::ExternalActionIndex => 11,
            Self::ActionAttemptIndex => 12,
            Self::SlotOutcomes => 13,
        }
    }

    fn code(self) -> u8 {
        self.stable_code()
    }
}

/// Digest transition for a frontier touched by a committed transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AffectedFrontier {
    /// Frontier kind.
    pub kind: AffectedFrontierKind,
    /// Digest before the transaction.
    pub before_digest: Hash,
    /// Digest after the transaction.
    pub after_digest: Hash,
}

/// Writer epoch metadata and storage fencing evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriterEpoch {
    /// Epoch id.
    pub epoch_id: WriterEpochId,
    /// Storage fencing token or lease token.
    pub storage_fencing_token: Hash,
    /// Process identity evidence.
    pub process_identity: Hash,
    /// Host identity evidence.
    pub host_identity: Hash,
    /// First LSN owned by the epoch.
    pub started_at_lsn: Lsn,
    /// Previous epoch id, if any.
    pub previous_epoch_id: Option<WriterEpochId>,
    /// Previous epoch final commit digest, if any.
    pub previous_epoch_final_commit_digest: Option<Hash>,
    /// Lease or lock evidence.
    pub lease_or_lock_evidence: Hash,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WriterEpochClosure {
    final_lsn: Option<Lsn>,
    final_commit_digest: Option<Hash>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WriterEpochLedger {
    active_epoch: Option<WriterEpoch>,
    closed_epochs: Vec<WriterEpoch>,
    epoch_closures: BTreeMap<WriterEpochId, WriterEpochClosure>,
}

impl WriterEpochLedger {
    fn records_end_of(&self, epoch_id: WriterEpochId) -> bool {
        self.epoch_closures
            .get(&epoch_id)
            .is_some_and(|closure| closure.final_lsn.is_some())
    }

    /// The start of the newest epoch, if nothing else in the ledger says where
    /// the history before that epoch ended.
    ///
    /// An epoch starts right behind the last commit that its opening found.
    /// The first epoch of a log found none. A recorded end says more than a
    /// start, which could be wrong.
    fn start_that_shows_the_end(&self) -> Option<Lsn> {
        let newest = self
            .active_epoch
            .as_ref()
            .or_else(|| self.closed_epochs.last())?;
        let previous = newest.previous_epoch_id?;
        let end_is_recorded = self.records_end_of(newest.epoch_id) || self.records_end_of(previous);
        (!end_is_recorded).then_some(newest.started_at_lsn)
    }
}

/// Canonical WAL record payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecordPayload {
    /// Record kind.
    pub kind: WalRecordKind,
    /// Payload schema version.
    pub schema_version: u16,
    /// Canonical payload bytes.
    pub canonical_bytes: Vec<u8>,
}

impl WalRecordPayload {
    /// Creates a canonical payload.
    pub fn new(kind: WalRecordKind, schema_version: u16, canonical_bytes: Vec<u8>) -> Self {
        Self {
            kind,
            schema_version,
            canonical_bytes,
        }
    }

    /// Computes the domain-separated payload digest.
    pub fn digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PAYLOAD_DOMAIN);
        h.update(self.kind.label().as_bytes());
        h.update(&self.schema_version.to_le_bytes());
        update_len_prefixed(&mut h, &self.canonical_bytes);
        h.finalize().into()
    }
}

/// WAL frame header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalFrameHeader {
    /// WAL version.
    pub wal_version: u16,
    /// Writer epoch.
    pub writer_epoch: WriterEpochId,
    /// Segment id.
    pub segment_id: WalSegmentId,
    /// Frame LSN.
    pub lsn: Lsn,
    /// Transaction id.
    pub transaction_id: WalTransactionId,
    /// Frame index inside the transaction.
    pub transaction_local_index: TransactionLocalIndex,
    /// Record kind.
    pub record_kind: WalRecordKind,
    /// Payload byte length.
    pub payload_len: u64,
    /// Payload digest.
    pub payload_digest: Hash,
    /// Payload codec id.
    pub payload_codec_id: PayloadCodecId,
    /// Payload schema id.
    pub payload_schema_id: PayloadSchemaId,
    /// Payload schema version.
    pub payload_schema_version: u16,
    /// Canonical encoding version.
    pub canonical_encoding_version: u16,
    /// Digest domain id.
    pub digest_domain: Hash,
    /// Compression kind.
    pub compression_kind: WalCompressionKind,
    /// Encryption or redaction posture.
    pub encryption_or_redaction_posture: WalRedactionPosture,
    /// Previous frame digest.
    pub previous_frame_digest: Hash,
    /// Header checksum.
    pub header_checksum: u32,
}

impl WalFrameHeader {
    fn checksum_input(&self, include_checksum: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.wal_version.to_le_bytes());
        out.extend_from_slice(&self.writer_epoch.as_hash());
        out.extend_from_slice(&self.segment_id.as_u64().to_le_bytes());
        out.extend_from_slice(&self.lsn.as_u64().to_le_bytes());
        out.extend_from_slice(&self.transaction_id.as_hash());
        out.extend_from_slice(&self.transaction_local_index.as_u32().to_le_bytes());
        out.extend_from_slice(self.record_kind.label().as_bytes());
        out.extend_from_slice(&self.payload_len.to_le_bytes());
        out.extend_from_slice(&self.payload_digest);
        out.extend_from_slice(&self.payload_codec_id.as_hash());
        out.extend_from_slice(&self.payload_schema_id.as_hash());
        out.extend_from_slice(&self.payload_schema_version.to_le_bytes());
        out.extend_from_slice(&self.canonical_encoding_version.to_le_bytes());
        out.extend_from_slice(&self.digest_domain);
        out.push(self.compression_kind.code());
        out.push(self.encryption_or_redaction_posture.code());
        out.extend_from_slice(&self.previous_frame_digest);
        if include_checksum {
            out.extend_from_slice(&self.header_checksum.to_le_bytes());
        }
        out
    }

    fn compute_checksum(&self) -> u32 {
        checksum32(WAL_HEADER_CHECKSUM_DOMAIN, &self.checksum_input(false))
    }

    /// The digest of the frame with this header.
    fn frame_digest(&self, payload_digest: &Hash, frame_checksum: u32) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_FRAME_DOMAIN);
        h.update(&self.checksum_input(true));
        h.update(payload_digest);
        h.update(&frame_checksum.to_le_bytes());
        h.finalize().into()
    }
}

/// WAL frame trailer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalFrameTrailer {
    /// Frame checksum over the header, payload, and payload digest.
    pub frame_checksum: u32,
}

/// WAL frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalFrame {
    /// Frame header.
    pub header: WalFrameHeader,
    /// Frame payload.
    pub payload: WalRecordPayload,
    /// Frame trailer.
    pub trailer: WalFrameTrailer,
}

impl WalFrame {
    /// Creates a frame and computes checksums.
    pub fn new(mut header: WalFrameHeader, payload: WalRecordPayload) -> Self {
        header.header_checksum = header.compute_checksum();
        let frame_checksum = compute_frame_checksum(&header, &payload);
        Self {
            header,
            payload,
            trailer: WalFrameTrailer { frame_checksum },
        }
    }

    /// Computes the frame digest.
    pub fn digest(&self) -> Hash {
        self.header
            .frame_digest(&self.payload.digest(), self.trailer.frame_checksum)
    }

    /// Validates checksums and payload/header alignment.
    pub fn validate_integrity(&self) -> Result<(), WalValidationError> {
        if self.payload.kind != self.header.record_kind {
            return Err(WalValidationError::RecordKindMismatch);
        }
        if self.payload.digest() != self.header.payload_digest {
            return Err(WalValidationError::PayloadDigestMismatch);
        }
        if self.header.compute_checksum() != self.header.header_checksum {
            return Err(WalValidationError::HeaderChecksumMismatch);
        }
        if compute_frame_checksum(&self.header, &self.payload) != self.trailer.frame_checksum {
            return Err(WalValidationError::FrameChecksumMismatch);
        }
        Ok(())
    }
}

/// WAL transaction commit marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalTransactionCommit {
    /// Writer epoch.
    pub writer_epoch: WriterEpochId,
    /// Transaction id.
    pub transaction_id: WalTransactionId,
    /// Transaction kind.
    pub transaction_kind: WalTransactionKind,
    /// First transaction frame LSN.
    pub first_lsn: Lsn,
    /// Last transaction frame LSN.
    pub last_lsn: Lsn,
    /// Number of records.
    pub record_count: u64,
    /// Root over transaction record frame digests.
    pub records_root: Hash,
    /// Root over affected frontier transitions.
    pub affected_frontiers_root: Hash,
    /// Previous committed transaction digest.
    pub previous_committed_transaction_digest: Hash,
    /// Durability mode.
    pub durability_mode: WalDurabilityMode,
    /// Commit schema version.
    pub schema_version: u16,
    /// Commit digest.
    pub commit_digest: Hash,
}

impl WalTransactionCommit {
    /// Computes the digest expected for the current commit fields.
    #[must_use]
    pub fn expected_digest(&self) -> Hash {
        self.compute_digest()
    }

    pub(crate) fn validate_frame_evidence(
        &self,
        frames: &[WalFrame],
    ) -> Result<(), WalValidationError> {
        validate_transaction_frames(frames, self)?;
        validate_transaction_semantics(frames, self.transaction_kind)
    }

    fn compute_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_COMMIT_DOMAIN);
        h.update(&self.writer_epoch.as_hash());
        h.update(&self.transaction_id.as_hash());
        h.update(&[self.transaction_kind.code()]);
        h.update(&self.first_lsn.as_u64().to_le_bytes());
        h.update(&self.last_lsn.as_u64().to_le_bytes());
        h.update(&self.record_count.to_le_bytes());
        h.update(&self.records_root);
        h.update(&self.affected_frontiers_root);
        h.update(&self.previous_committed_transaction_digest);
        h.update(&[self.durability_mode.code()]);
        h.update(&self.schema_version.to_le_bytes());
        h.finalize().into()
    }
}

/// Committed WAL transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalCommittedTransaction {
    /// Transaction frames.
    pub frames: Vec<WalFrame>,
    /// Affected frontiers.
    pub affected_frontiers: Vec<AffectedFrontier>,
    /// Commit marker.
    pub commit: WalTransactionCommit,
    admission_kernel_capability: Option<AdmissionKernelCapability>,
    external_action_coordinator_capability: Option<ExternalActionCoordinatorCapability>,
}

impl WalCommittedTransaction {
    /// Validates the transaction's structural and semantic commit invariants.
    pub fn validate(&self) -> Result<(), WalValidationError> {
        validate_admission_kernel_capability(
            self.commit.transaction_kind,
            self.admission_kernel_capability,
        )?;
        validate_external_action_coordinator_capability(
            self.commit.transaction_kind,
            self.external_action_coordinator_capability,
        )?;
        validate_transaction_frames(&self.frames, &self.commit)?;
        validate_transaction_semantics(&self.frames, self.commit.transaction_kind)?;
        validate_transaction_frontiers(&self.affected_frontiers, self.commit.transaction_kind)?;
        if affected_frontiers_root(&self.affected_frontiers) != self.commit.affected_frontiers_root
        {
            return Err(WalValidationError::AffectedFrontiersRootMismatch);
        }
        if self.commit.compute_digest() != self.commit.commit_digest {
            return Err(WalValidationError::CommitDigestMismatch);
        }
        Ok(())
    }

    pub(crate) const fn external_action_coordinator_capability(
        &self,
    ) -> Option<ExternalActionCoordinatorCapability> {
        self.external_action_coordinator_capability
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AdmissionKernelCapability;

/// Opaque authority required to flush an external-action lifecycle commit.
///
/// Only Echo's external-action coordinator can construct this value. WAL
/// stores receive it solely to distinguish coordinator-owned commits from raw
/// caller-authored commit markers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalActionCoordinatorCapability(());

impl ExternalActionCoordinatorCapability {
    const fn new() -> Self {
        Self(())
    }
}

fn validate_admission_kernel_capability(
    transaction_kind: WalTransactionKind,
    capability: Option<AdmissionKernelCapability>,
) -> Result<(), WalValidationError> {
    if transaction_kind == WalTransactionKind::CausalAnchorAdmission && capability.is_none() {
        return Err(WalValidationError::AdmissionKernelCapabilityRequired);
    }
    Ok(())
}

fn validate_external_action_coordinator_capability(
    transaction_kind: WalTransactionKind,
    capability: Option<ExternalActionCoordinatorCapability>,
) -> Result<(), WalValidationError> {
    if transaction_kind.external_action_record_kind().is_some() && capability.is_none() {
        return Err(WalValidationError::ExternalActionCoordinatorCapabilityRequired);
    }
    Ok(())
}

/// Builder for a contiguous WAL transaction.
#[derive(Clone, Debug)]
pub struct WalTransactionBuilder {
    writer_epoch: WriterEpochId,
    segment_id: WalSegmentId,
    transaction_id: WalTransactionId,
    transaction_kind: WalTransactionKind,
    authority: WalAppendAuthority,
    next_lsn: Lsn,
    next_local_index: TransactionLocalIndex,
    previous_frame_digest: Hash,
    previous_committed_transaction_digest: Hash,
    durability_mode: WalDurabilityMode,
    payload_codec_id: PayloadCodecId,
    payload_schema_id: PayloadSchemaId,
    payload_schema_version: u16,
    canonical_encoding_version: u16,
    digest_domain: Hash,
    frames: Vec<WalFrame>,
    closed: bool,
    admission_kernel_capability: Option<AdmissionKernelCapability>,
    external_action_coordinator_capability: Option<ExternalActionCoordinatorCapability>,
}

impl WalTransactionBuilder {
    /// Creates a transaction builder without Echo admission-kernel authority.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        writer_epoch: WriterEpochId,
        segment_id: WalSegmentId,
        transaction_id: WalTransactionId,
        transaction_kind: WalTransactionKind,
        authority: WalAppendAuthority,
        first_lsn: Lsn,
        previous_frame_digest: Hash,
        previous_committed_transaction_digest: Hash,
        durability_mode: WalDurabilityMode,
        payload_codec_id: PayloadCodecId,
        payload_schema_id: PayloadSchemaId,
        payload_schema_version: u16,
        canonical_encoding_version: u16,
        digest_domain: Hash,
    ) -> Self {
        Self::new_with_capabilities(
            writer_epoch,
            segment_id,
            transaction_id,
            transaction_kind,
            authority,
            first_lsn,
            previous_frame_digest,
            previous_committed_transaction_digest,
            durability_mode,
            payload_codec_id,
            payload_schema_id,
            payload_schema_version,
            canonical_encoding_version,
            digest_domain,
            None,
            None,
        )
    }

    /// Creates an admission-kernel-authorized causal-anchor transaction builder.
    #[cfg(any(test, feature = "trusted_runtime"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_causal_anchor_admission(
        writer_epoch: WriterEpochId,
        segment_id: WalSegmentId,
        transaction_id: WalTransactionId,
        first_lsn: Lsn,
        previous_frame_digest: Hash,
        previous_committed_transaction_digest: Hash,
        durability_mode: WalDurabilityMode,
        payload_codec_id: PayloadCodecId,
        payload_schema_id: PayloadSchemaId,
        payload_schema_version: u16,
        canonical_encoding_version: u16,
        digest_domain: Hash,
    ) -> Self {
        Self::new_with_capabilities(
            writer_epoch,
            segment_id,
            transaction_id,
            WalTransactionKind::CausalAnchorAdmission,
            WalAppendAuthority::AdmissionKernel,
            first_lsn,
            previous_frame_digest,
            previous_committed_transaction_digest,
            durability_mode,
            payload_codec_id,
            payload_schema_id,
            payload_schema_version,
            canonical_encoding_version,
            digest_domain,
            Some(AdmissionKernelCapability),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_capabilities(
        writer_epoch: WriterEpochId,
        segment_id: WalSegmentId,
        transaction_id: WalTransactionId,
        transaction_kind: WalTransactionKind,
        authority: WalAppendAuthority,
        first_lsn: Lsn,
        previous_frame_digest: Hash,
        previous_committed_transaction_digest: Hash,
        durability_mode: WalDurabilityMode,
        payload_codec_id: PayloadCodecId,
        payload_schema_id: PayloadSchemaId,
        payload_schema_version: u16,
        canonical_encoding_version: u16,
        digest_domain: Hash,
        admission_kernel_capability: Option<AdmissionKernelCapability>,
        external_action_coordinator_capability: Option<ExternalActionCoordinatorCapability>,
    ) -> Self {
        Self {
            writer_epoch,
            segment_id,
            transaction_id,
            transaction_kind,
            authority,
            next_lsn: first_lsn,
            next_local_index: TransactionLocalIndex::from_raw(0),
            previous_frame_digest,
            previous_committed_transaction_digest,
            durability_mode,
            payload_codec_id,
            payload_schema_id,
            payload_schema_version,
            canonical_encoding_version,
            digest_domain,
            frames: Vec::new(),
            closed: false,
            admission_kernel_capability,
            external_action_coordinator_capability,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_external_action(
        writer_epoch: WriterEpochId,
        segment_id: WalSegmentId,
        transaction_id: WalTransactionId,
        transaction_kind: WalTransactionKind,
        first_lsn: Lsn,
        previous_frame_digest: Hash,
        previous_committed_transaction_digest: Hash,
        durability_mode: WalDurabilityMode,
        payload_codec_id: PayloadCodecId,
        payload_schema_id: PayloadSchemaId,
        payload_schema_version: u16,
        canonical_encoding_version: u16,
        digest_domain: Hash,
    ) -> Self {
        debug_assert!(transaction_kind.external_action_record_kind().is_some());
        Self::new_with_capabilities(
            writer_epoch,
            segment_id,
            transaction_id,
            transaction_kind,
            WalAppendAuthority::ExternalActionCoordinator,
            first_lsn,
            previous_frame_digest,
            previous_committed_transaction_digest,
            durability_mode,
            payload_codec_id,
            payload_schema_id,
            payload_schema_version,
            canonical_encoding_version,
            digest_domain,
            None,
            Some(ExternalActionCoordinatorCapability::new()),
        )
    }

    /// Appends a record to the transaction.
    pub fn push_record(
        &mut self,
        kind: WalRecordKind,
        canonical_bytes: Vec<u8>,
    ) -> Result<(), WalBuildError> {
        if self.closed {
            return Err(WalBuildError::TransactionClosed);
        }
        if kind.required_authority() == WalAppendAuthority::AdmissionKernel
            && self.admission_kernel_capability.is_none()
        {
            return Err(WalBuildError::AdmissionKernelCapabilityRequired);
        }
        if kind.required_authority() == WalAppendAuthority::ExternalActionCoordinator
            && self.external_action_coordinator_capability.is_none()
        {
            return Err(WalBuildError::ExternalActionCoordinatorCapabilityRequired);
        }
        if kind.required_authority() != self.authority {
            return Err(WalBuildError::WrongAppendAuthority {
                record_kind: kind,
                required: kind.required_authority(),
                actual: self.authority,
            });
        }
        let payload = WalRecordPayload::new(kind, self.payload_schema_version, canonical_bytes);
        let payload_len = len_u64(payload.canonical_bytes.len());
        let header = WalFrameHeader {
            wal_version: CAUSAL_WAL_VERSION,
            writer_epoch: self.writer_epoch,
            segment_id: self.segment_id,
            lsn: self.next_lsn,
            transaction_id: self.transaction_id,
            transaction_local_index: self.next_local_index,
            record_kind: kind,
            payload_len,
            payload_digest: payload.digest(),
            payload_codec_id: self.payload_codec_id,
            payload_schema_id: self.payload_schema_id,
            payload_schema_version: self.payload_schema_version,
            canonical_encoding_version: self.canonical_encoding_version,
            digest_domain: self.digest_domain,
            compression_kind: WalCompressionKind::None,
            encryption_or_redaction_posture: WalRedactionPosture::Present,
            previous_frame_digest: self.previous_frame_digest,
            header_checksum: 0,
        };
        let frame = WalFrame::new(header, payload);
        self.previous_frame_digest = frame.digest();
        self.next_lsn = self
            .next_lsn
            .checked_next()
            .ok_or(WalBuildError::LsnOverflow)?;
        self.next_local_index = self
            .next_local_index
            .checked_next()
            .ok_or(WalBuildError::TransactionLocalIndexOverflow)?;
        self.frames.push(frame);
        Ok(())
    }

    /// Commits the transaction.
    pub fn commit(
        mut self,
        affected_frontiers: Vec<AffectedFrontier>,
    ) -> Result<WalCommittedTransaction, WalBuildError> {
        if self.frames.is_empty() {
            return Err(WalBuildError::EmptyTransaction);
        }
        self.closed = true;
        let first_lsn = self
            .frames
            .first()
            .map(|frame| frame.header.lsn)
            .ok_or(WalBuildError::EmptyTransaction)?;
        let last_lsn = self
            .frames
            .last()
            .map(|frame| frame.header.lsn)
            .ok_or(WalBuildError::EmptyTransaction)?;
        let record_count = len_u64(self.frames.len());
        let mut commit = WalTransactionCommit {
            writer_epoch: self.writer_epoch,
            transaction_id: self.transaction_id,
            transaction_kind: self.transaction_kind,
            first_lsn,
            last_lsn,
            record_count,
            records_root: records_root(&self.frames),
            affected_frontiers_root: affected_frontiers_root(&affected_frontiers),
            previous_committed_transaction_digest: self.previous_committed_transaction_digest,
            durability_mode: self.durability_mode,
            schema_version: CAUSAL_WAL_VERSION,
            commit_digest: [0; 32],
        };
        commit.commit_digest = commit.compute_digest();
        let transaction = WalCommittedTransaction {
            frames: self.frames,
            affected_frontiers,
            commit,
            admission_kernel_capability: self.admission_kernel_capability,
            external_action_coordinator_capability: self.external_action_coordinator_capability,
        };
        transaction.validate()?;
        Ok(transaction)
    }
}

/// WAL storage port.
pub trait WalStorePort {
    /// Acquires a writer epoch.
    ///
    /// An epoch that follows another starts at the position behind the last
    /// commit in the log. [`FilesystemWalStore`] refuses a later start with
    /// [`WalStoreError::WriterEpochStartsBehindLogEnd`], because its ledger
    /// would look like that of a log which lost its end. The first epoch of a
    /// log may state any start.
    fn acquire_writer_epoch(
        &mut self,
        request: WriterEpochRequest,
    ) -> Result<WriterEpoch, WalStoreError>;

    /// Appends a frame.
    fn append_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: WalFrame,
    ) -> Result<(), WalStoreError>;

    /// Flushes a transaction commit marker under the store's durability mode.
    ///
    /// Raw store callers cannot flush admission-kernel transaction kinds. Those
    /// commits require the private capability carried by a validated Echo
    /// transaction and must use the concrete store's transaction append path.
    fn flush_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
    ) -> Result<(), WalStoreError>;

    /// Flushes one Echo-coordinator-owned external-action commit marker.
    ///
    /// The opaque capability cannot be constructed by callers of the raw WAL
    /// surface.
    fn flush_external_action_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        capability: ExternalActionCoordinatorCapability,
    ) -> Result<(), WalStoreError>;

    /// Reads the recorded frames.
    fn read_frames(&self) -> Vec<WalFrame>;

    /// Reads the flushed commit markers.
    fn read_commits(&self) -> Vec<WalTransactionCommit>;

    /// Reads one fallible, causally coherent WAL snapshot.
    fn read_snapshot(&self) -> Result<WalStoreSnapshot, WalStoreError> {
        Ok(WalStoreSnapshot {
            frames: self.read_frames(),
            commits: self.read_commits(),
        })
    }

    /// Seals a segment.
    fn seal_segment(
        &mut self,
        epoch_id: WriterEpochId,
        segment_id: WalSegmentId,
    ) -> Result<WalSegmentSeal, WalStoreError>;

    /// Truncates the uncommitted tail after the given LSN.
    ///
    /// A store that shares its log refuses this without the writer lease.
    fn truncate_tail_after(&mut self, after_lsn: Lsn) -> Result<(), WalStoreError>;

    /// Publishes a manifest.
    fn publish_manifest(
        &mut self,
        epoch_id: WriterEpochId,
        manifest: WalManifest,
    ) -> Result<(), WalStoreError>;

    /// Closes the writer epoch.
    fn close_epoch(&mut self, epoch_id: WriterEpochId) -> Result<(), WalStoreError>;
}

/// One fallible WAL storage snapshot used for trusted local recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalStoreSnapshot {
    /// Recorded frames in storage order.
    pub frames: Vec<WalFrame>,
    /// Flushed commit markers in storage order.
    pub commits: Vec<WalTransactionCommit>,
}

/// Writer epoch acquisition request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriterEpochRequest {
    /// Epoch id.
    pub epoch_id: WriterEpochId,
    /// Storage fencing token.
    pub storage_fencing_token: Hash,
    /// Process identity.
    pub process_identity: Hash,
    /// Host identity.
    pub host_identity: Hash,
    /// Start LSN.
    pub started_at_lsn: Lsn,
    /// Previous epoch id.
    pub previous_epoch_id: Option<WriterEpochId>,
    /// Previous final commit digest.
    pub previous_epoch_final_commit_digest: Option<Hash>,
    /// Lease or lock evidence.
    pub lease_or_lock_evidence: Hash,
}

fn validate_writer_epoch_request(
    active_epoch: Option<&WriterEpoch>,
    closed_epochs: &[WriterEpoch],
    epoch_closures: &BTreeMap<WriterEpochId, WriterEpochClosure>,
    request: WriterEpochRequest,
) -> Result<WriterEpoch, WalStoreError> {
    if active_epoch.is_some() {
        return Err(WalStoreError::WriterEpochAlreadyActive);
    }
    if closed_epochs
        .iter()
        .any(|epoch| epoch.epoch_id == request.epoch_id)
    {
        return Err(WalStoreError::WriterEpochChainGap);
    }
    match request.previous_epoch_id {
        Some(previous_epoch_id) => {
            let previous_epoch = closed_epochs
                .last()
                .ok_or(WalStoreError::UnknownPreviousWriterEpoch)?;
            if previous_epoch.epoch_id != previous_epoch_id {
                return Err(WalStoreError::WriterEpochChainGap);
            }
            let previous_closure = epoch_closures
                .get(&previous_epoch_id)
                .copied()
                .unwrap_or_default();
            if request.previous_epoch_final_commit_digest != previous_closure.final_commit_digest {
                return Err(WalStoreError::WriterEpochFinalCommitDigestMismatch);
            }
            if let Some(final_lsn) = previous_closure.final_lsn {
                if request.started_at_lsn <= final_lsn {
                    return Err(WalStoreError::WriterEpochLsnRegression);
                }
            } else if request.started_at_lsn < previous_epoch.started_at_lsn {
                return Err(WalStoreError::WriterEpochLsnRegression);
            }
            if request.storage_fencing_token == previous_epoch.storage_fencing_token
                || request.lease_or_lock_evidence == previous_epoch.lease_or_lock_evidence
            {
                return Err(WalStoreError::WriterEpochFencingMismatch);
            }
        }
        None => {
            if !closed_epochs.is_empty() {
                return Err(WalStoreError::WriterEpochChainGap);
            }
        }
    }
    Ok(WriterEpoch {
        epoch_id: request.epoch_id,
        storage_fencing_token: request.storage_fencing_token,
        process_identity: request.process_identity,
        host_identity: request.host_identity,
        started_at_lsn: request.started_at_lsn,
        previous_epoch_id: request.previous_epoch_id,
        previous_epoch_final_commit_digest: request.previous_epoch_final_commit_digest,
        lease_or_lock_evidence: request.lease_or_lock_evidence,
    })
}

/// Segment seal result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalSegmentSeal {
    /// Sealed segment id.
    pub segment_id: WalSegmentId,
    /// Last sealed LSN.
    pub sealed_lsn: Option<Lsn>,
    /// Segment digest.
    pub segment_digest: Hash,
}

/// Segment placement family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalSegmentPlacementKind {
    /// Placement is derived from logical segment id.
    CausalSegmentId,
    /// Placement is derived from wall-clock bucketing.
    WallClockPartition,
}

/// Segment placement policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalSegmentPlacementPolicy {
    /// Placement family.
    pub kind: WalSegmentPlacementKind,
    /// `true` if placement participates in authoritative WAL identity.
    pub authoritative: bool,
}

/// Segment placement policy error.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalSegmentPlacementPolicyError {
    /// Wall-clock placement cannot define authoritative WAL identity.
    #[error("wall-clock WAL segment placement cannot be authoritative")]
    WallClockPlacementCannotBeAuthoritative,
}

/// Validates a segment placement policy.
pub fn validate_segment_placement_policy(
    policy: WalSegmentPlacementPolicy,
) -> Result<(), WalSegmentPlacementPolicyError> {
    if policy.kind == WalSegmentPlacementKind::WallClockPartition && policy.authoritative {
        return Err(WalSegmentPlacementPolicyError::WallClockPlacementCannotBeAuthoritative);
    }
    Ok(())
}

/// Segment id arithmetic error.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalSegmentIdError {
    /// Segment id overflowed.
    #[error("WAL segment id overflow")]
    Overflow,
}

/// Returns the next logical segment id.
pub fn next_segment_id(previous: Option<WalSegmentId>) -> Result<WalSegmentId, WalSegmentIdError> {
    let Some(previous) = previous else {
        return Ok(WalSegmentId::from_raw(1));
    };
    previous
        .as_u64()
        .checked_add(1)
        .map(WalSegmentId::from_raw)
        .ok_or(WalSegmentIdError::Overflow)
}

/// Segment manifest entry derived from logical identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalSegmentManifestEntry {
    /// Logical segment id.
    pub segment_id: WalSegmentId,
    /// Canonical relative path.
    pub relative_path: PathBuf,
    /// Segment digest.
    pub segment_digest: Hash,
    /// First LSN included in the segment.
    pub first_lsn: Option<Lsn>,
    /// Last LSN included in the segment.
    pub last_lsn: Option<Lsn>,
}

/// Filesystem manifest validation report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalManifestValidationReport {
    /// Manifest loaded from disk.
    pub manifest: WalManifest,
    /// Number of segment files observed.
    pub segment_count: u64,
    /// Last committed LSN observed in segments.
    pub last_committed_lsn: Option<Lsn>,
    /// Last commit digest observed in segments.
    pub last_commit_digest: Option<Hash>,
}

/// Builds a segment manifest entry from segment frames.
#[must_use]
pub fn segment_manifest_entry(
    segment_id: WalSegmentId,
    frames: &[WalFrame],
) -> WalSegmentManifestEntry {
    let frame_refs = frames.iter().collect::<Vec<_>>();
    WalSegmentManifestEntry {
        segment_id,
        relative_path: canonical_segment_relative_path(segment_id),
        segment_digest: segment_digest(segment_id, &frame_refs),
        first_lsn: frames.iter().map(|frame| frame.header.lsn).min(),
        last_lsn: frames.iter().map(|frame| frame.header.lsn).max(),
    }
}

/// Published WAL manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalManifest {
    /// Manifest digest.
    pub manifest_digest: Hash,
    /// Last committed LSN.
    pub last_committed_lsn: Option<Lsn>,
    /// Last commit digest.
    pub last_commit_digest: Option<Hash>,
    /// Number of segment files covered by the manifest.
    pub sealed_segment_count: u64,
}

/// Canonical crashpoint execution posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalCrashpointExecution {
    /// Crashpoint is simulated in-process by Rust fixtures.
    SimulatedInProcess,
    /// Crashpoint is exercised by killing a child process.
    ProcessKill,
    /// Crashpoint is reserved for a future process-kill runner.
    ProcessKillFuture,
}

/// Canonical WAL crashpoint boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalCrashpointBoundary {
    /// Submission intake boundary.
    Submission,
    /// Scheduler-owned tick boundary.
    Tick,
    /// Checkpoint publication boundary.
    Checkpoint,
    /// Retained material or side-effect materialization boundary.
    Material,
    /// Index publication boundary.
    Index,
    /// Future process-kill runner boundary.
    Process,
}

/// Canonical crashpoint descriptor used by tests and future CLI/BATS runners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalCrashpointDescriptor {
    /// Stable crashpoint name.
    pub name: &'static str,
    /// Boundary family.
    pub boundary: WalCrashpointBoundary,
    /// Execution posture.
    pub execution: WalCrashpointExecution,
}

const WAL_CRASHPOINT_MANIFEST: &[WalCrashpointDescriptor] = &[
    WalCrashpointDescriptor {
        name: "submission.before_commit",
        boundary: WalCrashpointBoundary::Submission,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "submission.after_commit_before_ack",
        boundary: WalCrashpointBoundary::Submission,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "tick.before_commit",
        boundary: WalCrashpointBoundary::Tick,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "tick.after_commit_before_publish",
        boundary: WalCrashpointBoundary::Tick,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "checkpoint.before_rename",
        boundary: WalCrashpointBoundary::Checkpoint,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "checkpoint.after_rename_before_publication",
        boundary: WalCrashpointBoundary::Checkpoint,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "material.before_wal_reference",
        boundary: WalCrashpointBoundary::Material,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "material.after_effect_before_observation",
        boundary: WalCrashpointBoundary::Material,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "index.before_publish",
        boundary: WalCrashpointBoundary::Index,
        execution: WalCrashpointExecution::SimulatedInProcess,
    },
    WalCrashpointDescriptor {
        name: "process.kill.after_wal_commit",
        boundary: WalCrashpointBoundary::Process,
        execution: WalCrashpointExecution::ProcessKill,
    },
];

/// Returns the canonical WAL crashpoint manifest.
#[must_use]
pub const fn wal_crashpoint_manifest() -> &'static [WalCrashpointDescriptor] {
    WAL_CRASHPOINT_MANIFEST
}

/// Filesystem sync boundary evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FilesystemSyncBoundary {
    /// WAL root directory was synced after creating the segment namespace.
    SegmentNamespaceDirectorySynced,
    /// Segment file was created and synced.
    SegmentFileCreated,
    /// Containing directory was synced after segment creation.
    SegmentDirectorySynced,
    /// Commit marker append synced the WAL segment file.
    CommitFileSynced,
    /// Manifest temp file was synced before rename.
    ManifestTempFileSynced,
    /// Containing directory was synced after manifest rename.
    ManifestRenamedDirectorySynced,
    /// Checkpoint temp file was synced before rename.
    CheckpointTempFileSynced,
    /// Containing directory was synced after checkpoint rename.
    CheckpointRenamedDirectorySynced,
}

/// Filesystem sync evidence emitted by strict filesystem helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilesystemSyncEvidence {
    /// Sync boundary.
    pub boundary: FilesystemSyncBoundary,
    /// Segment id, when the boundary is segment-scoped.
    pub segment_id: Option<WalSegmentId>,
    /// Transaction id, when the boundary is commit-scoped.
    pub transaction_id: Option<WalTransactionId>,
}

impl FilesystemSyncEvidence {
    const fn segment(boundary: FilesystemSyncBoundary, segment_id: WalSegmentId) -> Self {
        Self {
            boundary,
            segment_id: Some(segment_id),
            transaction_id: None,
        }
    }

    const fn transaction(
        boundary: FilesystemSyncBoundary,
        transaction_id: WalTransactionId,
    ) -> Self {
        Self {
            boundary,
            segment_id: None,
            transaction_id: Some(transaction_id),
        }
    }

    const fn unscoped(boundary: FilesystemSyncBoundary) -> Self {
        Self {
            boundary,
            segment_id: None,
            transaction_id: None,
        }
    }
}

/// Filesystem sync evidence validation error.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FilesystemSyncEvidenceError {
    /// Required sync evidence was missing.
    #[error("strict filesystem WAL missing sync evidence for {0:?}")]
    Missing(FilesystemSyncBoundary),
}

/// Validates strict filesystem sync evidence for required boundaries.
pub fn validate_filesystem_strict_sync_evidence(
    evidence: &[FilesystemSyncEvidence],
    required: &[FilesystemSyncBoundary],
) -> Result<(), FilesystemSyncEvidenceError> {
    let present = evidence
        .iter()
        .map(|entry| entry.boundary)
        .collect::<BTreeSet<_>>();
    for boundary in required {
        if !present.contains(boundary) {
            return Err(FilesystemSyncEvidenceError::Missing(*boundary));
        }
    }
    Ok(())
}

/// Deterministic in-memory WAL store.
#[derive(Clone, Debug, Default)]
pub struct InMemoryWalStore {
    active_epoch: Option<WriterEpoch>,
    closed_epochs: Vec<WriterEpoch>,
    epoch_closures: BTreeMap<WriterEpochId, WriterEpochClosure>,
    frames: Vec<WalFrame>,
    commits: Vec<WalTransactionCommit>,
    sealed_segments: Vec<WalSegmentSeal>,
    manifests: Vec<WalManifest>,
}

/// A point an in-memory WAL store can be rewound to.
///
/// Frames, commits, seals and manifests are only ever appended, so their
/// lengths are enough to remove what came after. Epoch bookkeeping is small
/// and is kept whole.
/// Used only by the trusted host and tests.
#[cfg(any(test, feature = "trusted_runtime"))]
#[derive(Clone, Debug)]
pub(crate) struct InMemoryWalStoreMark {
    frames: usize,
    commits: usize,
    /// The last frame and commit at the mark. A rewind checks that the store
    /// still holds them at the same positions, so a mark cannot cut a
    /// different log, or this log after it was rewound and grew again.
    last_frame: Option<WalFrame>,
    last_commit_digest: Option<Hash>,
    sealed_segments: usize,
    manifests: usize,
    active_epoch: Option<WriterEpoch>,
    closed_epochs: Vec<WriterEpoch>,
    epoch_closures: BTreeMap<WriterEpochId, WriterEpochClosure>,
}

impl InMemoryWalStore {
    /// Creates an empty in-memory WAL store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the current end of the store. Costs nothing in proportion to
    /// what the store holds, unlike a clone.
    #[cfg(any(test, feature = "trusted_runtime"))]
    #[must_use]
    pub(crate) fn mark(&self) -> InMemoryWalStoreMark {
        InMemoryWalStoreMark {
            frames: self.frames.len(),
            commits: self.commits.len(),
            last_frame: self.frames.last().cloned(),
            last_commit_digest: self.commits.last().map(|commit| commit.commit_digest),
            sealed_segments: self.sealed_segments.len(),
            manifests: self.manifests.len(),
            active_epoch: self.active_epoch.clone(),
            closed_epochs: self.closed_epochs.clone(),
            epoch_closures: self.epoch_closures.clone(),
        }
    }

    /// Removes everything appended after `mark` and restores the epoch
    /// bookkeeping it recorded.
    ///
    /// # Errors
    ///
    /// Returns [`WalStoreError::Io`] and changes nothing if the store does
    /// not still begin with the marked prefix: it is shorter than the mark,
    /// or the record at the end of the mark is not the one the mark saw.
    #[cfg(any(test, feature = "trusted_runtime"))]
    pub(crate) fn rewind_to(&mut self, mark: InMemoryWalStoreMark) -> Result<(), WalStoreError> {
        let frame_at_mark = mark
            .frames
            .checked_sub(1)
            .and_then(|index| self.frames.get(index));
        let commit_at_mark = mark
            .commits
            .checked_sub(1)
            .and_then(|index| self.commits.get(index))
            .map(|commit| commit.commit_digest);
        let holds_prefix = self.frames.len() >= mark.frames
            && self.commits.len() >= mark.commits
            && self.sealed_segments.len() >= mark.sealed_segments
            && self.manifests.len() >= mark.manifests
            && frame_at_mark == mark.last_frame.as_ref()
            && commit_at_mark == mark.last_commit_digest;
        if !holds_prefix {
            return Err(WalStoreError::Io(
                "in-memory WAL store does not hold the marked prefix".to_owned(),
            ));
        }
        self.frames.truncate(mark.frames);
        self.commits.truncate(mark.commits);
        self.sealed_segments.truncate(mark.sealed_segments);
        self.manifests.truncate(mark.manifests);
        self.active_epoch = mark.active_epoch;
        self.closed_epochs = mark.closed_epochs;
        self.epoch_closures = mark.epoch_closures;
        Ok(())
    }

    /// Appends and flushes a committed transaction.
    pub fn append_transaction(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<(), WalStoreError> {
        transaction.validate()?;
        let admission_kernel_capability = transaction.admission_kernel_capability;
        let external_action_coordinator_capability =
            transaction.external_action_coordinator_capability;
        let epoch_id = transaction.commit.writer_epoch;
        for frame in transaction.frames {
            self.append_frame(epoch_id, frame)?;
        }
        self.flush_commit_with_capabilities(
            epoch_id,
            transaction.commit,
            admission_kernel_capability,
            external_action_coordinator_capability,
        )
    }

    fn flush_commit_with_capabilities(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        admission_kernel_capability: Option<AdmissionKernelCapability>,
        external_action_coordinator_capability: Option<ExternalActionCoordinatorCapability>,
    ) -> Result<(), WalStoreError> {
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id || commit.writer_epoch != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        validate_admission_kernel_capability(commit.transaction_kind, admission_kernel_capability)?;
        validate_external_action_coordinator_capability(
            commit.transaction_kind,
            external_action_coordinator_capability,
        )?;
        self.epoch_closures.insert(
            epoch_id,
            WriterEpochClosure {
                final_lsn: Some(commit.last_lsn),
                final_commit_digest: Some(commit.commit_digest),
            },
        );
        self.commits.push(commit);
        Ok(())
    }

    /// Appends a frame without a commit marker to simulate an uncommitted tail.
    pub fn append_uncommitted_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: WalFrame,
    ) -> Result<(), WalStoreError> {
        self.append_frame(epoch_id, frame)
    }

    /// Returns published manifests.
    pub fn manifests(&self) -> &[WalManifest] {
        &self.manifests
    }

    /// Returns the number of durably flushed commit markers.
    #[must_use]
    pub const fn commit_count(&self) -> usize {
        self.commits.len()
    }
}

impl WalStorePort for InMemoryWalStore {
    fn acquire_writer_epoch(
        &mut self,
        request: WriterEpochRequest,
    ) -> Result<WriterEpoch, WalStoreError> {
        let epoch = validate_writer_epoch_request(
            self.active_epoch.as_ref(),
            &self.closed_epochs,
            &self.epoch_closures,
            request,
        )?;
        self.active_epoch = Some(epoch.clone());
        Ok(epoch)
    }

    fn append_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: WalFrame,
    ) -> Result<(), WalStoreError> {
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id || frame.header.writer_epoch != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        frame.validate_integrity()?;
        self.frames.push(frame);
        Ok(())
    }

    fn flush_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
    ) -> Result<(), WalStoreError> {
        self.flush_commit_with_capabilities(epoch_id, commit, None, None)
    }

    fn flush_external_action_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        capability: ExternalActionCoordinatorCapability,
    ) -> Result<(), WalStoreError> {
        self.flush_commit_with_capabilities(epoch_id, commit, None, Some(capability))
    }

    fn read_frames(&self) -> Vec<WalFrame> {
        self.frames.clone()
    }

    fn read_commits(&self) -> Vec<WalTransactionCommit> {
        self.commits.clone()
    }

    fn seal_segment(
        &mut self,
        epoch_id: WriterEpochId,
        segment_id: WalSegmentId,
    ) -> Result<WalSegmentSeal, WalStoreError> {
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        let segment_frames: Vec<&WalFrame> = self
            .frames
            .iter()
            .filter(|frame| frame.header.segment_id == segment_id)
            .collect();
        let sealed_lsn = segment_frames.iter().map(|frame| frame.header.lsn).max();
        let segment_digest = segment_digest(segment_id, &segment_frames);
        let seal = WalSegmentSeal {
            segment_id,
            sealed_lsn,
            segment_digest,
        };
        self.sealed_segments.push(seal.clone());
        Ok(seal)
    }

    fn truncate_tail_after(&mut self, after_lsn: Lsn) -> Result<(), WalStoreError> {
        self.frames.retain(|frame| frame.header.lsn <= after_lsn);
        Ok(())
    }

    fn publish_manifest(
        &mut self,
        epoch_id: WriterEpochId,
        manifest: WalManifest,
    ) -> Result<(), WalStoreError> {
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        self.manifests.push(manifest);
        Ok(())
    }

    fn close_epoch(&mut self, epoch_id: WriterEpochId) -> Result<(), WalStoreError> {
        let epoch = self
            .active_epoch
            .take()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if epoch.epoch_id != epoch_id {
            self.active_epoch = Some(epoch);
            return Err(WalStoreError::WriterEpochMismatch);
        }
        self.epoch_closures.entry(epoch_id).or_default();
        self.closed_epochs.push(epoch);
        Ok(())
    }
}

/// Recovery access mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryAccessMode {
    /// Writable recovery may truncate incomplete tails after validation.
    Writable,
    /// Read-only recovery reports incomplete tails without mutating storage.
    ReadOnly,
}

/// Recovery tail posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryTailPosture {
    /// No uncommitted tail was present.
    Clean,
    /// Writable recovery truncated every frame because no committed
    /// transaction was present.
    TruncatedAll,
    /// Writable recovery truncated after the given LSN.
    TruncatedAfter(Lsn),
    /// Read-only recovery would truncate every frame because no committed
    /// transaction was present.
    WouldTruncateAll,
    /// Read-only recovery would truncate after the given LSN.
    WouldTruncateAfter(Lsn),
}

/// Recovery scan report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryScanReport {
    /// Valid committed transactions.
    pub transactions: Vec<WalRecoveredTransaction>,
    /// Tail posture.
    pub tail_posture: RecoveryTailPosture,
}

impl RecoveryScanReport {
    /// Returns the first committed LSN in the scan.
    #[must_use]
    pub fn first_committed_lsn(&self) -> Option<Lsn> {
        self.transactions
            .iter()
            .map(|transaction| transaction.commit.first_lsn)
            .min()
    }

    /// Returns the last committed LSN in the scan.
    #[must_use]
    pub fn last_committed_lsn(&self) -> Option<Lsn> {
        self.transactions
            .iter()
            .map(|transaction| transaction.commit.last_lsn)
            .max()
    }

    /// Returns the last committed transaction digest in replay order.
    #[must_use]
    pub fn last_commit_digest(&self) -> Option<Hash> {
        self.transactions
            .last()
            .map(|transaction| transaction.commit.commit_digest)
    }
}

/// Recovered committed transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecoveredTransaction {
    /// Commit marker.
    pub commit: WalTransactionCommit,
    /// Transaction frames.
    pub frames: Vec<WalFrame>,
}

/// Recovery evidence decoded from embedded WAL segment bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalSegmentBytesRecovery {
    /// Logical segment id.
    pub segment_id: WalSegmentId,
    /// Digest computed from recovered segment frames.
    pub segment_digest: Hash,
    /// Recovery report built from segment frames and commit markers.
    pub report: RecoveryScanReport,
}

/// WAL submission acceptance record payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmissionAcceptanceRecord {
    /// Stable submission id.
    pub submission_id: Hash,
    /// Canonical envelope digest accepted by Echo.
    pub canonical_envelope_digest: Hash,
    /// Optional explicit idempotency/dedupe key.
    pub idempotency_key_digest: Option<Hash>,
    /// Acceptance evidence digest returned to the caller after durable commit.
    pub acceptance_evidence_digest: Hash,
}

impl SubmissionAcceptanceRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.submission_id);
        push_hash(&mut out, &self.canonical_envelope_digest);
        push_optional_hash(&mut out, self.idempotency_key_digest);
        push_hash(&mut out, &self.acceptance_evidence_digest);
        out
    }

    /// Decodes a deterministic submission acceptance payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let submission_id = cursor.read_hash()?;
        let canonical_envelope_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_optional_hash()?;
        let acceptance_evidence_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            submission_id,
            canonical_envelope_digest,
            idempotency_key_digest,
            acceptance_evidence_digest,
        })
    }
}

/// WAL record carrying canonical material for one witnessed submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalSubmissionEnvelopeRecord {
    /// Stable submission id associated with the retained envelope.
    pub submission_id: Hash,
    /// Canonical ingress digest committed by submission acceptance.
    pub canonical_envelope_digest: Hash,
    /// Echo-owned submission generation needed for deterministic ledger replay.
    pub submission_generation: u64,
    /// Resolved writer head against which the submission id was derived.
    pub head_key: WriterHeadKey,
    /// Versioned retained ingress envelope bytes.
    pub retained_envelope_bytes: Vec<u8>,
}

impl WalSubmissionEnvelopeRecord {
    /// Encodes the retained submission material deterministically.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.submission_id);
        push_hash(&mut out, &self.canonical_envelope_digest);
        out.extend_from_slice(&self.submission_generation.to_le_bytes());
        push_writer_head_key(&mut out, self.head_key);
        out.extend_from_slice(&len_u64(self.retained_envelope_bytes.len()).to_le_bytes());
        out.extend_from_slice(&self.retained_envelope_bytes);
        out
    }

    /// Decodes retained submission material with payload-bounded allocation.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let submission_id = cursor.read_hash()?;
        let canonical_envelope_digest = cursor.read_hash()?;
        let submission_generation = cursor.read_u64()?;
        let head_key = cursor.read_writer_head_key()?;
        let retained_envelope_bytes = cursor.read_vec()?;
        cursor.finish()?;
        Ok(Self {
            submission_id,
            canonical_envelope_digest,
            submission_generation,
            head_key,
            retained_envelope_bytes,
        })
    }
}

/// WAL record carrying one replayable scheduler-produced provenance entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRuntimeStateDeltaRecord {
    receipt_digest: Hash,
    contract: Option<InstalledInvocationEvidence>,
    entry: ProvenanceEntry,
}

impl WalRuntimeStateDeltaRecord {
    /// Validates and wraps one local-commit provenance entry for retention.
    ///
    /// # Errors
    ///
    /// Returns a codec error when the entry is not a canonical, replayable
    /// scheduler local commit.
    pub fn from_provenance_entry(
        receipt_digest: Hash,
        contract: Option<InstalledInvocationEvidence>,
        entry: ProvenanceEntry,
    ) -> Result<Self, RetainedProvenanceError> {
        encode_local_commit_v1(&entry)?;
        if entry
            .tick_receipt
            .as_ref()
            .is_none_or(|receipt| receipt.digest() != receipt_digest)
        {
            return Err(RetainedProvenanceError::Inconsistent("state-delta receipt"));
        }
        Ok(Self {
            receipt_digest,
            contract,
            entry,
        })
    }

    /// Returns the tick receipt that admitted this retained state transition.
    #[must_use]
    pub const fn receipt_digest(&self) -> Hash {
        self.receipt_digest
    }

    /// Returns the retained provenance entry.
    #[must_use]
    pub fn provenance_entry(&self) -> &ProvenanceEntry {
        &self.entry
    }

    /// Returns installed-contract evidence attached to the admitted transition.
    #[must_use]
    pub fn contract(&self) -> Option<&InstalledInvocationEvidence> {
        self.contract.as_ref()
    }

    /// Encodes the validated entry as canonical retained bytes.
    ///
    /// # Errors
    ///
    /// Returns a codec error if an invalid record was constructed internally.
    pub fn to_payload_bytes(&self) -> Result<Vec<u8>, RetainedProvenanceError> {
        let entry_bytes = encode_local_commit_v1(&self.entry)?;
        let mut out = Vec::new();
        out.extend_from_slice(WAL_RUNTIME_STATE_DELTA_MAGIC_V1);
        out.extend_from_slice(&self.receipt_digest);
        push_retained_contract_evidence(&mut out, self.contract.as_ref());
        out.extend_from_slice(&(entry_bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&entry_bytes);
        Ok(out)
    }

    /// Decodes replayable retained state-delta material without applying it.
    ///
    /// # Errors
    ///
    /// Returns a codec error for malformed, truncated, non-canonical, or
    /// commitment-inconsistent material.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, RetainedProvenanceError> {
        let magic = bytes
            .get(..WAL_RUNTIME_STATE_DELTA_MAGIC_V1.len())
            .ok_or(RetainedProvenanceError::UnexpectedEof)?;
        if magic != WAL_RUNTIME_STATE_DELTA_MAGIC_V1 {
            return Err(RetainedProvenanceError::InvalidMagic);
        }
        let receipt_start = WAL_RUNTIME_STATE_DELTA_MAGIC_V1.len();
        let receipt_end = receipt_start + core::mem::size_of::<Hash>();
        let receipt_digest = bytes
            .get(receipt_start..receipt_end)
            .ok_or(RetainedProvenanceError::UnexpectedEof)?
            .try_into()
            .map_err(|_| RetainedProvenanceError::UnexpectedEof)?;
        let mut cursor = RetainedStateDeltaCursor::new(bytes, receipt_end);
        let contract = cursor.read_contract_evidence()?;
        let entry_len = cursor.read_u64()?;
        let entry_len =
            usize::try_from(entry_len).map_err(|_| RetainedProvenanceError::LengthOverflow)?;
        let entry_bytes = cursor.read_exact(entry_len)?;
        cursor.finish()?;
        let entry = decode_local_commit_v1(entry_bytes)?;
        if entry
            .tick_receipt
            .as_ref()
            .is_none_or(|receipt| receipt.digest() != receipt_digest)
        {
            return Err(RetainedProvenanceError::Inconsistent("state-delta receipt"));
        }
        Ok(Self {
            receipt_digest,
            contract,
            entry,
        })
    }

    /// Returns a content digest for the retained state-delta record.
    ///
    /// # Errors
    ///
    /// Returns a codec error if an invalid record was constructed internally.
    pub fn digest(&self) -> Result<Hash, RetainedProvenanceError> {
        let bytes = self.to_payload_bytes()?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(WAL_RUNTIME_STATE_DELTA_DOMAIN);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
        Ok(hasher.finalize().into())
    }
}

fn push_retained_contract_evidence(
    out: &mut Vec<u8>,
    contract: Option<&InstalledInvocationEvidence>,
) {
    let Some(contract) = contract else {
        out.push(WAL_INVOCATION_EVIDENCE_NONE_TAG);
        return;
    };
    match contract {
        InstalledInvocationEvidence::LegacyContract(contract) => {
            out.push(WAL_INVOCATION_EVIDENCE_LEGACY_CONTRACT_TAG);
            out.extend_from_slice(contract.package_id.as_bytes());
            out.extend_from_slice(&contract.echo_abi_version.to_le_bytes());
            push_retained_string(out, &contract.package_name);
            push_retained_string(out, &contract.package_version);
            push_retained_string(out, &contract.artifact_hash_hex);
            push_retained_string(out, &contract.codec_id);
            out.extend_from_slice(&contract.registry_version.to_le_bytes());
            push_retained_string(out, &contract.wesley_generator_version);
            out.extend_from_slice(&contract.helper_api_version.to_le_bytes());
            push_retained_string(out, &contract.schema_sha256_hex);
            out.extend_from_slice(&contract.op_id.to_le_bytes());
            out.push(match contract.op_kind {
                ContractOperationKind::Mutation => 1,
                ContractOperationKind::Query => 2,
            });
        }
        InstalledInvocationEvidence::ProviderV1(contract) => {
            out.push(WAL_INVOCATION_EVIDENCE_PROVIDER_V1_TAG);
            out.extend_from_slice(contract.package_id().as_bytes());
            push_retained_string(out, contract.package_reference().coordinate());
            push_retained_string(out, contract.package_reference().digest());
            out.extend_from_slice(&contract.operation_id().to_le_bytes());
            push_retained_string(out, contract.operation_coordinate());
            push_retained_string(out, contract.target_ir().coordinate());
            push_retained_string(out, contract.target_ir().digest_domain());
            push_retained_string(out, contract.target_ir().digest());
            out.extend_from_slice(contract.rule_id());
        }
    }
}

fn push_retained_string(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u64).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
}

/// Appends the retained contract evidence encoding (`0` none, `1` legacy
/// contract, `2` provider), the encoding the Action outcome records reuse
/// (ruling C016 N2 rule 4).
pub(crate) fn retain_contract_evidence_v1(
    out: &mut Vec<u8>,
    contract: Option<&InstalledInvocationEvidence>,
) {
    push_retained_contract_evidence(out, contract);
}

/// Reads one retained contract evidence encoding at `offset`, advancing it.
pub(crate) fn recover_contract_evidence_v1(
    bytes: &[u8],
    offset: &mut usize,
) -> Result<Option<InstalledInvocationEvidence>, RetainedProvenanceError> {
    let mut cursor = RetainedStateDeltaCursor::new(bytes, *offset);
    let contract = cursor.read_contract_evidence()?;
    *offset = cursor.offset;
    Ok(contract)
}

struct RetainedStateDeltaCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> RetainedStateDeltaCursor<'a> {
    const fn new(bytes: &'a [u8], offset: usize) -> Self {
        Self { bytes, offset }
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], RetainedProvenanceError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(RetainedProvenanceError::LengthOverflow)?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(RetainedProvenanceError::UnexpectedEof)?;
        self.offset = end;
        Ok(value)
    }

    fn read_u8(&mut self) -> Result<u8, RetainedProvenanceError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, RetainedProvenanceError> {
        Ok(u32::from_le_bytes(
            self.read_exact(4)?
                .try_into()
                .map_err(|_| RetainedProvenanceError::UnexpectedEof)?,
        ))
    }

    fn read_u64(&mut self) -> Result<u64, RetainedProvenanceError> {
        Ok(u64::from_le_bytes(
            self.read_exact(8)?
                .try_into()
                .map_err(|_| RetainedProvenanceError::UnexpectedEof)?,
        ))
    }

    fn read_hash(&mut self) -> Result<Hash, RetainedProvenanceError> {
        self.read_exact(core::mem::size_of::<Hash>())?
            .try_into()
            .map_err(|_| RetainedProvenanceError::UnexpectedEof)
    }

    fn read_string(&mut self) -> Result<String, RetainedProvenanceError> {
        let len = usize::try_from(self.read_u64()?)
            .map_err(|_| RetainedProvenanceError::LengthOverflow)?;
        String::from_utf8(self.read_exact(len)?.to_vec())
            .map_err(|_| RetainedProvenanceError::InvalidUtf8)
    }

    fn read_contract_evidence(
        &mut self,
    ) -> Result<Option<InstalledInvocationEvidence>, RetainedProvenanceError> {
        match self.read_u8()? {
            WAL_INVOCATION_EVIDENCE_NONE_TAG => Ok(None),
            WAL_INVOCATION_EVIDENCE_LEGACY_CONTRACT_TAG => {
                let package_id = InstalledContractPackageId::from_bytes(self.read_hash()?);
                let echo_abi_version = self.read_u32()?;
                let package_name = self.read_string()?;
                let package_version = self.read_string()?;
                let artifact_hash_hex = self.read_string()?;
                let codec_id = self.read_string()?;
                let registry_version = self.read_u32()?;
                let wesley_generator_version = self.read_string()?;
                let helper_api_version = self.read_u32()?;
                let schema_sha256_hex = self.read_string()?;
                let op_id = self.read_u32()?;
                let op_kind = match self.read_u8()? {
                    1 => ContractOperationKind::Mutation,
                    2 => ContractOperationKind::Query,
                    tag => {
                        return Err(RetainedProvenanceError::UnknownTag {
                            family: "contract operation kind",
                            tag,
                        })
                    }
                };
                Ok(Some(InstalledInvocationEvidence::LegacyContract(
                    ContractEvidenceIdentity {
                        package_id,
                        echo_abi_version,
                        package_name,
                        package_version,
                        artifact_hash_hex,
                        codec_id,
                        registry_version,
                        wesley_generator_version,
                        helper_api_version,
                        schema_sha256_hex,
                        op_id,
                        op_kind,
                    },
                )))
            }
            WAL_INVOCATION_EVIDENCE_PROVIDER_V1_TAG => {
                let package_id =
                    InstalledProviderContractPackageIdV1::from_bytes(self.read_hash()?);
                let package_reference =
                    ProviderPackageReferenceV1::new(self.read_string()?, self.read_string()?);
                let operation_id = self.read_u32()?;
                let operation_coordinate = self.read_string()?;
                let target_ir = InstalledProviderDigestIdentityV1::from_owned_parts(
                    self.read_string()?,
                    self.read_string()?,
                    self.read_string()?,
                );
                let mutation_rule_id = self.read_hash()?;
                Ok(Some(InstalledInvocationEvidence::ProviderV1(
                    ProviderContractEvidenceIdentityV1::try_from_retained_parts(
                        package_id,
                        package_reference,
                        operation_id,
                        operation_coordinate,
                        target_ir,
                        mutation_rule_id,
                    )
                    .map_err(RetainedProvenanceError::Inconsistent)?,
                )))
            }
            tag => Err(RetainedProvenanceError::UnknownTag {
                family: "optional contract evidence",
                tag,
            }),
        }
    }

    fn finish(self) -> Result<(), RetainedProvenanceError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(RetainedProvenanceError::TrailingBytes)
        }
    }
}

/// Scheduler-owned tick decision captured by a WAL receipt record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalTickDecision {
    /// The scheduler applied the work.
    Applied,
    /// The scheduler lawfully rejected the work for a footprint conflict.
    RejectedFootprintConflict,
    /// The work is obstructed by retained material or runtime support posture.
    Obstructed,
    /// The scheduler committed the work, and no rule matched it (#873). Only
    /// a tick with an attribution section records this; older WALs never
    /// contain the code.
    NoMatchingRule,
}

impl WalTickDecision {
    fn code(self) -> u8 {
        match self {
            Self::Applied => 1,
            Self::RejectedFootprintConflict => 2,
            Self::Obstructed => 3,
            Self::NoMatchingRule => 4,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::Applied),
            2 => Ok(Self::RejectedFootprintConflict),
            3 => Ok(Self::Obstructed),
            4 => Ok(Self::NoMatchingRule),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "WalTickDecision",
                code,
            }),
        }
    }

    /// Returns `true` when this decision is a lawful rejection, not a fault.
    #[must_use]
    pub const fn is_lawful_rejection(self) -> bool {
        matches!(self, Self::RejectedFootprintConflict | Self::Obstructed)
    }
}

/// WAL tick receipt record payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickReceiptRecord {
    /// Exact causal coordinate of the admitted receipt event.
    pub receipt_ref: CausalTickReceiptRef,
    /// Scheduler decision.
    pub decision: WalTickDecision,
}

impl TickReceiptRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(WAL_TICK_RECEIPT_MAGIC_V2);
        out.extend_from_slice(&self.receipt_ref.to_canonical_bytes());
        out.push(self.decision.code());
        out
    }

    /// Decodes a deterministic tick receipt payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        if bytes.len() < WAL_TICK_RECEIPT_MAGIC_V2.len() {
            return Err(WalDecodeError::UnexpectedEof);
        }
        if &bytes[..WAL_TICK_RECEIPT_MAGIC_V2.len()] != WAL_TICK_RECEIPT_MAGIC_V2 {
            return if bytes.len() == LEGACY_TICK_RECEIPT_PAYLOAD_LEN {
                Err(WalDecodeError::LegacyCausalReceiptIdentityUnavailable {
                    record_kind: "tick-receipt",
                })
            } else {
                Err(WalDecodeError::InvalidRecordMagic {
                    record_kind: "tick-receipt",
                })
            };
        }
        let mut cursor = WalPayloadCursor::new(bytes);
        cursor.read_exact(WAL_TICK_RECEIPT_MAGIC_V2.len())?;
        let receipt_ref = CausalTickReceiptRef::from_canonical_bytes(
            cursor
                .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                .try_into()
                .map_err(|_| WalDecodeError::UnexpectedEof)?,
        );
        let decision = WalTickDecision::from_code(cursor.read_u8()?)?;
        cursor.finish()?;
        Ok(Self {
            receipt_ref,
            decision,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TickReceiptBatchRecord {
    members: Vec<TickReceiptRecord>,
}

impl TickReceiptBatchRecord {
    fn new(members: Vec<TickReceiptRecord>) -> Result<Self, WalBuildError> {
        let Some(first) = members.first() else {
            return Err(WalBuildError::TickBatchReceiptShapeMismatch);
        };
        if members
            .iter()
            .any(|member| !same_scheduler_tick(&first.receipt_ref, &member.receipt_ref))
        {
            return Err(WalBuildError::TickBatchReceiptShapeMismatch);
        }
        Ok(Self { members })
    }

    fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(WAL_TICK_RECEIPT_BATCH_MAGIC_V3);
        out.extend_from_slice(&len_u64(self.members.len()).to_le_bytes());
        for member in &self.members {
            out.extend_from_slice(&member.receipt_ref.to_canonical_bytes());
            out.push(member.decision.code());
        }
        out
    }

    fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        if cursor.read_exact(WAL_TICK_RECEIPT_BATCH_MAGIC_V3.len())?
            != WAL_TICK_RECEIPT_BATCH_MAGIC_V3
        {
            return Err(WalDecodeError::InvalidRecordMagic {
                record_kind: "tick-receipt-batch",
            });
        }
        let member_count = cursor.read_u64()?;
        let member_width = CAUSAL_TICK_RECEIPT_REF_LEN + 1;
        let maximum_encoded_members = u64::try_from(
            bytes
                .len()
                .saturating_sub(WAL_TICK_RECEIPT_BATCH_MAGIC_V3.len() + 8)
                / member_width,
        )
        .unwrap_or(u64::MAX);
        if member_count == 0 || member_count > maximum_encoded_members {
            return Err(WalDecodeError::InvalidEmbeddedFrame);
        }
        let member_count =
            usize::try_from(member_count).map_err(|_| WalDecodeError::UnexpectedEof)?;
        let mut members = Vec::with_capacity(member_count);
        for _ in 0..member_count {
            let receipt_ref = CausalTickReceiptRef::from_canonical_bytes(
                cursor
                    .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                    .try_into()
                    .map_err(|_| WalDecodeError::UnexpectedEof)?,
            );
            let decision = WalTickDecision::from_code(cursor.read_u8()?)?;
            members.push(TickReceiptRecord {
                receipt_ref,
                decision,
            });
        }
        cursor.finish()?;
        let first = &members[0].receipt_ref;
        if members
            .iter()
            .any(|member| !same_scheduler_tick(first, &member.receipt_ref))
        {
            return Err(WalDecodeError::InvalidEmbeddedFrame);
        }
        Ok(Self { members })
    }
}

pub(crate) fn decode_tick_receipt_records(
    bytes: &[u8],
) -> Result<Vec<TickReceiptRecord>, WalDecodeError> {
    if bytes.starts_with(WAL_TICK_RECEIPT_BATCH_MAGIC_V3) {
        TickReceiptBatchRecord::from_payload_bytes(bytes).map(|batch| batch.members)
    } else {
        TickReceiptRecord::from_payload_bytes(bytes).map(|receipt| vec![receipt])
    }
}

#[cfg(feature = "trusted_runtime")]
pub(crate) fn tick_receipt_payload_is_batch(bytes: &[u8]) -> bool {
    bytes.starts_with(WAL_TICK_RECEIPT_BATCH_MAGIC_V3)
}

fn same_scheduler_tick(left: &CausalTickReceiptRef, right: &CausalTickReceiptRef) -> bool {
    left.worldline_id == right.worldline_id
        && left.worldline_tick_after == right.worldline_tick_after
        && left.commit_global_tick == right.commit_global_tick
        && left.commit_hash == right.commit_hash
        && left.receipt_content_digest == right.receipt_content_digest
}

/// WAL receipt correlation record payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalReceiptCorrelationRecord {
    /// Exact causal coordinate of the child receipt event.
    pub receipt_ref: CausalTickReceiptRef,
    /// Canonical admitted tick receipts cited by this receipt's intent.
    pub causal_parent_receipts: Vec<CausalTickReceiptRef>,
}

impl WalReceiptCorrelationRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(WAL_RECEIPT_CORRELATION_MAGIC_V2);
        out.extend_from_slice(&self.receipt_ref.to_canonical_bytes());
        let mut causal_parent_receipts = self.causal_parent_receipts.clone();
        causal_parent_receipts.sort_unstable();
        causal_parent_receipts.dedup();
        if !causal_parent_receipts.is_empty() {
            out.extend_from_slice(&len_u64(causal_parent_receipts.len()).to_le_bytes());
            for parent in causal_parent_receipts {
                out.extend_from_slice(&parent.to_canonical_bytes());
            }
        }
        out
    }

    /// Decodes a deterministic receipt correlation payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        if bytes.len() < WAL_RECEIPT_CORRELATION_MAGIC_V2.len() {
            return Err(WalDecodeError::UnexpectedEof);
        }
        if &bytes[..WAL_RECEIPT_CORRELATION_MAGIC_V2.len()] != WAL_RECEIPT_CORRELATION_MAGIC_V2 {
            return if is_legacy_receipt_correlation_payload(bytes) {
                Err(WalDecodeError::LegacyCausalReceiptIdentityUnavailable {
                    record_kind: "receipt-correlation",
                })
            } else {
                Err(WalDecodeError::InvalidRecordMagic {
                    record_kind: "receipt-correlation",
                })
            };
        }
        let mut cursor = WalPayloadCursor::new(bytes);
        cursor.read_exact(WAL_RECEIPT_CORRELATION_MAGIC_V2.len())?;
        let receipt_ref = CausalTickReceiptRef::from_canonical_bytes(
            cursor
                .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                .try_into()
                .map_err(|_| WalDecodeError::UnexpectedEof)?,
        );
        let causal_parent_receipts = if cursor.remaining_len() == 0 {
            Vec::new()
        } else {
            let parent_count =
                usize::try_from(cursor.read_u64()?).map_err(|_| WalDecodeError::UnexpectedEof)?;
            if parent_count == 0 {
                return Err(WalDecodeError::NonCanonicalCausalParentReceipts {
                    record_kind: "receipt-correlation",
                });
            }
            if parent_count > cursor.remaining_len() / CAUSAL_TICK_RECEIPT_REF_LEN {
                return Err(WalDecodeError::UnexpectedEof);
            }
            let mut parents = Vec::with_capacity(parent_count);
            for _ in 0..parent_count {
                parents.push(CausalTickReceiptRef::from_canonical_bytes(
                    cursor
                        .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                        .try_into()
                        .map_err(|_| WalDecodeError::UnexpectedEof)?,
                ));
            }
            parents
        };
        cursor.finish()?;
        if !causal_parent_receipts
            .windows(2)
            .all(|parents| parents[0] < parents[1])
        {
            return Err(WalDecodeError::NonCanonicalCausalParentReceipts {
                record_kind: "receipt-correlation",
            });
        }
        Ok(Self {
            receipt_ref,
            causal_parent_receipts,
        })
    }
}

fn is_legacy_receipt_correlation_payload(bytes: &[u8]) -> bool {
    if bytes.len() == LEGACY_RECEIPT_CORRELATION_PREFIX_LEN {
        return true;
    }
    let Some(count_bytes) =
        bytes.get(LEGACY_RECEIPT_CORRELATION_PREFIX_LEN..LEGACY_RECEIPT_CORRELATION_PREFIX_LEN + 8)
    else {
        return false;
    };
    let mut count = [0; 8];
    count.copy_from_slice(count_bytes);
    let Ok(count) = usize::try_from(u64::from_le_bytes(count)) else {
        return false;
    };
    count
        .checked_mul(core::mem::size_of::<Hash>())
        .and_then(|parent_bytes| {
            LEGACY_RECEIPT_CORRELATION_PREFIX_LEN
                .checked_add(8)?
                .checked_add(parent_bytes)
        })
        == Some(bytes.len())
}

/// Retained material family referenced by committed WAL history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RetainedMaterialKind {
    /// Canonical submission payload material.
    SubmissionPayload,
    /// Tick receipt material.
    TickReceipt,
    /// Runtime state delta material.
    RuntimeStateDelta,
    /// Runtime control posture material.
    RuntimeControl,
    /// Reading payload material.
    ReadingPayload,
    /// Reading envelope material.
    ReadingEnvelope,
    /// Diagnostic-only material.
    Diagnostic,
}

impl RetainedMaterialKind {
    fn code(self) -> u8 {
        match self {
            Self::SubmissionPayload => 1,
            Self::TickReceipt => 2,
            Self::RuntimeStateDelta => 3,
            Self::RuntimeControl => 4,
            Self::ReadingPayload => 5,
            Self::ReadingEnvelope => 6,
            Self::Diagnostic => 7,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::SubmissionPayload),
            2 => Ok(Self::TickReceipt),
            3 => Ok(Self::RuntimeStateDelta),
            4 => Ok(Self::RuntimeControl),
            5 => Ok(Self::ReadingPayload),
            6 => Ok(Self::ReadingEnvelope),
            7 => Ok(Self::Diagnostic),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "RetainedMaterialKind",
                code,
            }),
        }
    }
}

/// Evidence posture for retained material and readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceMaterialPosture {
    /// Material is present.
    Present,
    /// Material is hidden by revelation policy.
    RedactedByPolicy,
    /// Material is encrypted and the key is unavailable.
    EncryptedKeyUnavailable,
    /// Material is missing.
    Missing,
    /// Material is corrupt.
    Corrupt,
    /// Material is obstructed by causal/runtime posture.
    Obstructed,
}

impl EvidenceMaterialPosture {
    fn code(self) -> u8 {
        match self {
            Self::Present => 1,
            Self::RedactedByPolicy => 2,
            Self::EncryptedKeyUnavailable => 3,
            Self::Missing => 4,
            Self::Corrupt => 5,
            Self::Obstructed => 6,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::Present),
            2 => Ok(Self::RedactedByPolicy),
            3 => Ok(Self::EncryptedKeyUnavailable),
            4 => Ok(Self::Missing),
            5 => Ok(Self::Corrupt),
            6 => Ok(Self::Obstructed),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "EvidenceMaterialPosture",
                code,
            }),
        }
    }
}

/// Inspector-facing material posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialInspectionPosture {
    /// Material is available.
    Present,
    /// Material is intentionally hidden by policy.
    PolicyHidden,
    /// Material is encrypted and the key is unavailable.
    EncryptedKeyUnavailable,
    /// Material is missing from storage.
    Missing,
    /// Material bytes are corrupt.
    Corrupt,
    /// Material is blocked by runtime or causal posture.
    Obstructed,
}

/// Converts retained material posture into an explicit inspector posture.
#[must_use]
pub const fn inspect_evidence_material_posture(
    posture: EvidenceMaterialPosture,
) -> MaterialInspectionPosture {
    match posture {
        EvidenceMaterialPosture::Present => MaterialInspectionPosture::Present,
        EvidenceMaterialPosture::RedactedByPolicy => MaterialInspectionPosture::PolicyHidden,
        EvidenceMaterialPosture::EncryptedKeyUnavailable => {
            MaterialInspectionPosture::EncryptedKeyUnavailable
        }
        EvidenceMaterialPosture::Missing => MaterialInspectionPosture::Missing,
        EvidenceMaterialPosture::Corrupt => MaterialInspectionPosture::Corrupt,
        EvidenceMaterialPosture::Obstructed => MaterialInspectionPosture::Obstructed,
    }
}

/// WAL retained material reference payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedMaterialRecord {
    /// Material digest.
    pub material_digest: Hash,
    /// Semantic coordinate digest naming why the material matters.
    pub semantic_coordinate_digest: Hash,
    /// Material family.
    pub kind: RetainedMaterialKind,
    /// Material posture.
    pub posture: EvidenceMaterialPosture,
}

impl RetainedMaterialRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.material_digest);
        push_hash(&mut out, &self.semantic_coordinate_digest);
        out.push(self.kind.code());
        out.push(self.posture.code());
        out
    }

    /// Decodes a deterministic retained material payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let material_digest = cursor.read_hash()?;
        let semantic_coordinate_digest = cursor.read_hash()?;
        let kind = RetainedMaterialKind::from_code(cursor.read_u8()?)?;
        let posture = EvidenceMaterialPosture::from_code(cursor.read_u8()?)?;
        cursor.finish()?;
        Ok(Self {
            material_digest,
            semantic_coordinate_digest,
            kind,
            posture,
        })
    }
}

/// WAL reading reference payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadingRefRecord {
    /// Reading identity digest.
    pub reading_id: Hash,
    /// Query or reading semantic coordinate digest.
    pub semantic_coordinate_digest: Hash,
    /// Retained payload digest.
    pub payload_digest: Hash,
    /// Retained envelope digest.
    pub envelope_digest: Hash,
    /// Reading evidence posture.
    pub posture: EvidenceMaterialPosture,
}

impl ReadingRefRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.reading_id);
        push_hash(&mut out, &self.semantic_coordinate_digest);
        push_hash(&mut out, &self.payload_digest);
        push_hash(&mut out, &self.envelope_digest);
        out.push(self.posture.code());
        out
    }

    /// Decodes a deterministic retained reading payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let reading_id = cursor.read_hash()?;
        let semantic_coordinate_digest = cursor.read_hash()?;
        let payload_digest = cursor.read_hash()?;
        let envelope_digest = cursor.read_hash()?;
        let posture = EvidenceMaterialPosture::from_code(cursor.read_u8()?)?;
        cursor.finish()?;
        Ok(Self {
            reading_id,
            semantic_coordinate_digest,
            payload_digest,
            envelope_digest,
            posture,
        })
    }
}

/// Scope of a retained-material recovery obstruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingMaterialScope {
    /// One recovered submission is obstructed.
    Submission,
    /// A receipt or ticket correlation is obstructed.
    ReceiptOrTicket,
    /// Runtime recovery must fault globally.
    RuntimeGlobal,
    /// A retained reading is obstructed.
    Reading,
    /// Diagnostic material loss does not block causal recovery.
    DiagnosticLoss,
}

/// Classifies the recovery scope for missing retained material.
#[must_use]
pub const fn missing_material_scope(kind: RetainedMaterialKind) -> MissingMaterialScope {
    match kind {
        RetainedMaterialKind::SubmissionPayload => MissingMaterialScope::Submission,
        RetainedMaterialKind::TickReceipt => MissingMaterialScope::ReceiptOrTicket,
        RetainedMaterialKind::RuntimeStateDelta | RetainedMaterialKind::RuntimeControl => {
            MissingMaterialScope::RuntimeGlobal
        }
        RetainedMaterialKind::ReadingPayload | RetainedMaterialKind::ReadingEnvelope => {
            MissingMaterialScope::Reading
        }
        RetainedMaterialKind::Diagnostic => MissingMaterialScope::DiagnosticLoss,
    }
}

/// Recovered submission posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveredSubmissionPosture {
    /// Submission was accepted and has no committed decision yet.
    AcceptedPending,
    /// Submission was decided as applied.
    DecidedApplied,
    /// Submission was lawfully rejected.
    DecidedRejected,
    /// Submission is obstructed.
    Obstructed,
    /// Submission was decided, and no rule matched it (#873).
    DecidedNoMatchingRule,
    /// Recovery found a fault for this submission.
    RecoveryFaulted,
}

/// Retry posture for a submitted id/envelope pair after recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmissionRetryPosture {
    /// No recovered acceptance exists for this submission id.
    NotAccepted,
    /// Same id and envelope recovered as accepted pending.
    AlreadyAcceptedPending,
    /// Same id and envelope recovered as decided applied.
    AlreadyDecidedApplied,
    /// Same id and envelope recovered as decided rejected.
    AlreadyDecidedRejected,
    /// Same id and envelope recovered as obstructed.
    AlreadyObstructed,
    /// Same id and envelope recovered as decided, with no rule matched (#873).
    AlreadyDecidedNoMatchingRule,
    /// Same id recovered with a different canonical envelope digest.
    ConflictSameIdDifferentEnvelope,
    /// New id with same envelope should be treated as a new submission unless
    /// an explicit dedupe policy says otherwise.
    NewSubmissionWithoutPolicyDedupe,
}

/// Recovered submission entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveredSubmissionEntry {
    /// Submission acceptance record.
    pub acceptance: SubmissionAcceptanceRecord,
    /// Current recovered posture.
    pub posture: RecoveredSubmissionPosture,
    /// Exact deciding receipt coordinate, if any.
    pub receipt_ref: Option<CausalTickReceiptRef>,
}

/// Recovered submission index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveredSubmissionIndex {
    submissions: BTreeMap<Hash, RecoveredSubmissionEntry>,
    envelope_to_submissions: BTreeMap<Hash, BTreeSet<Hash>>,
}

impl RecoveredSubmissionIndex {
    /// Builds a recovered index from accepted submission records.
    ///
    /// Every recovered record starts as accepted pending because no scheduler
    /// decision material is supplied by this constructor.
    ///
    /// # Errors
    ///
    /// Returns [`WalRecoveryIndexError::SubmissionEnvelopeConflict`] when one
    /// submission id is associated with conflicting canonical envelope digests.
    pub fn from_acceptance_records<I>(records: I) -> Result<Self, WalRecoveryIndexError>
    where
        I: IntoIterator<Item = SubmissionAcceptanceRecord>,
    {
        let mut index = Self::default();
        for record in records {
            index.insert_acceptance_record(record)?;
        }
        Ok(index)
    }

    /// Builds a recovered index from accepted submission and tick receipt records.
    ///
    /// Accepted submissions with no matching receipt remain accepted pending.
    /// Matching receipt records move accepted submissions to their decided or
    /// obstructed posture without inventing retries.
    ///
    /// # Errors
    ///
    /// Returns [`WalRecoveryIndexError::SubmissionEnvelopeConflict`] when one
    /// submission id is associated with conflicting canonical envelope digests.
    pub fn from_acceptance_and_receipt_records<I, J>(
        acceptances: I,
        receipts: J,
    ) -> Result<Self, WalRecoveryIndexError>
    where
        I: IntoIterator<Item = SubmissionAcceptanceRecord>,
        J: IntoIterator<Item = TickReceiptRecord>,
    {
        let mut index = Self::from_acceptance_records(acceptances)?;
        for receipt in receipts {
            index.apply_tick_receipt_record(receipt)?;
        }
        Ok(index)
    }

    fn insert_acceptance_record(
        &mut self,
        record: SubmissionAcceptanceRecord,
    ) -> Result<(), WalRecoveryIndexError> {
        if let Some(existing) = self.submissions.get(&record.submission_id) {
            if existing.acceptance.canonical_envelope_digest != record.canonical_envelope_digest {
                return Err(WalRecoveryIndexError::SubmissionEnvelopeConflict {
                    submission_id: record.submission_id,
                });
            }
        }
        self.envelope_to_submissions
            .entry(record.canonical_envelope_digest)
            .or_default()
            .insert(record.submission_id);
        self.submissions
            .entry(record.submission_id)
            .or_insert(RecoveredSubmissionEntry {
                acceptance: record,
                posture: RecoveredSubmissionPosture::AcceptedPending,
                receipt_ref: None,
            });
        Ok(())
    }

    fn apply_tick_receipt_record(
        &mut self,
        receipt: TickReceiptRecord,
    ) -> Result<(), WalRecoveryIndexError> {
        let posture = match receipt.decision {
            WalTickDecision::Applied => RecoveredSubmissionPosture::DecidedApplied,
            WalTickDecision::RejectedFootprintConflict => {
                RecoveredSubmissionPosture::DecidedRejected
            }
            WalTickDecision::Obstructed => RecoveredSubmissionPosture::Obstructed,
            WalTickDecision::NoMatchingRule => RecoveredSubmissionPosture::DecidedNoMatchingRule,
        };
        if let Some(entry) = self.submissions.get_mut(&receipt.receipt_ref.submission_id) {
            if let Some(existing) = entry.receipt_ref {
                if existing != receipt.receipt_ref {
                    return Err(WalRecoveryIndexError::ConflictingReceiptForSubmission {
                        submission_id: receipt.receipt_ref.submission_id,
                    });
                }
                if entry.posture != posture {
                    return Err(WalRecoveryIndexError::ConflictingReceiptDecision {
                        receipt_identity_digest: receipt.receipt_ref.identity_digest(),
                    });
                }
                return Ok(());
            }
            entry.posture = posture;
            entry.receipt_ref = Some(receipt.receipt_ref);
        }
        Ok(())
    }

    /// Returns a recovered submission entry.
    #[must_use]
    pub fn get(&self, submission_id: &Hash) -> Option<&RecoveredSubmissionEntry> {
        self.submissions.get(submission_id)
    }

    /// Iterates recovered submissions in deterministic submission-id order.
    pub fn entries(&self) -> impl Iterator<Item = (&Hash, &RecoveredSubmissionEntry)> {
        self.submissions.iter()
    }

    /// Returns the number of recovered submissions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.submissions.len()
    }

    /// Returns `true` when the index contains no submissions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.submissions.is_empty()
    }

    /// Classifies retry posture for a submission id and canonical envelope.
    #[must_use]
    pub fn retry_posture(
        &self,
        submission_id: Hash,
        canonical_envelope_digest: Hash,
    ) -> SubmissionRetryPosture {
        let Some(entry) = self.submissions.get(&submission_id) else {
            if self
                .envelope_to_submissions
                .get(&canonical_envelope_digest)
                .is_some_and(|ids| !ids.is_empty())
            {
                return SubmissionRetryPosture::NewSubmissionWithoutPolicyDedupe;
            }
            return SubmissionRetryPosture::NotAccepted;
        };
        if entry.acceptance.canonical_envelope_digest != canonical_envelope_digest {
            return SubmissionRetryPosture::ConflictSameIdDifferentEnvelope;
        }
        match entry.posture {
            RecoveredSubmissionPosture::AcceptedPending => {
                SubmissionRetryPosture::AlreadyAcceptedPending
            }
            RecoveredSubmissionPosture::DecidedApplied => {
                SubmissionRetryPosture::AlreadyDecidedApplied
            }
            RecoveredSubmissionPosture::DecidedRejected => {
                SubmissionRetryPosture::AlreadyDecidedRejected
            }
            RecoveredSubmissionPosture::DecidedNoMatchingRule => {
                SubmissionRetryPosture::AlreadyDecidedNoMatchingRule
            }
            RecoveredSubmissionPosture::Obstructed
            | RecoveredSubmissionPosture::RecoveryFaulted => {
                SubmissionRetryPosture::AlreadyObstructed
            }
        }
    }
}

/// Builds a stable root over recovered submission and receipt indexes.
#[must_use]
pub fn recovered_submission_receipt_index_root(
    submissions: &RecoveredSubmissionIndex,
    receipts: &RecoveredReceiptIndex,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_RECOVERED_INDEX_ROOT_DOMAIN);
    hasher.update(&len_u64(submissions.submissions.len()).to_le_bytes());
    for (submission_id, entry) in &submissions.submissions {
        hasher.update(b"submission");
        hasher.update(submission_id);
        hasher.update(&entry.acceptance.submission_id);
        hasher.update(&entry.acceptance.canonical_envelope_digest);
        match entry.acceptance.idempotency_key_digest {
            Some(digest) => {
                hasher.update(&[1]);
                hasher.update(&digest);
            }
            None => {
                hasher.update(&[0]);
            }
        }
        hasher.update(&entry.acceptance.acceptance_evidence_digest);
        hasher.update(&[recovered_submission_posture_code(entry.posture)]);
        match entry.receipt_ref {
            Some(receipt_ref) => {
                hasher.update(&[1]);
                hasher.update(&receipt_ref.to_canonical_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hasher.update(&len_u64(submissions.envelope_to_submissions.len()).to_le_bytes());
    for (envelope_digest, submission_ids) in &submissions.envelope_to_submissions {
        hasher.update(b"envelope");
        hasher.update(envelope_digest);
        hasher.update(&len_u64(submission_ids.len()).to_le_bytes());
        for submission_id in submission_ids {
            hasher.update(submission_id);
        }
    }
    hasher.update(&len_u64(receipts.receipt_by_submission.len()).to_le_bytes());
    for (submission_id, receipt_ref) in &receipts.receipt_by_submission {
        hasher.update(b"receipt-by-submission");
        hasher.update(submission_id);
        hasher.update(&receipt_ref.to_canonical_bytes());
    }
    hasher.update(&len_u64(receipts.receipt_by_ticket.len()).to_le_bytes());
    for (ticket_digest, receipt_ref) in &receipts.receipt_by_ticket {
        hasher.update(b"receipt-by-ticket");
        hasher.update(ticket_digest);
        hasher.update(&receipt_ref.to_canonical_bytes());
    }
    hasher.update(&len_u64(receipts.ticket_by_submission.len()).to_le_bytes());
    for (submission_id, ticket_digest) in &receipts.ticket_by_submission {
        hasher.update(b"ticket-by-submission");
        hasher.update(submission_id);
        hasher.update(ticket_digest);
    }
    hasher.update(&len_u64(receipts.decisions_by_receipt.len()).to_le_bytes());
    for (receipt_ref, decision) in &receipts.decisions_by_receipt {
        hasher.update(b"decision-by-receipt");
        hasher.update(&receipt_ref.to_canonical_bytes());
        hasher.update(&[decision.code()]);
    }
    let causal_parent_count = receipts
        .causal_parent_receipts_by_receipt
        .values()
        .filter(|parents| !parents.is_empty())
        .count();
    if causal_parent_count != 0 {
        hasher.update(b"causal-parents-by-receipt:v2\0");
        hasher.update(&len_u64(causal_parent_count).to_le_bytes());
        for (receipt_ref, parents) in receipts
            .causal_parent_receipts_by_receipt
            .iter()
            .filter(|(_, parents)| !parents.is_empty())
        {
            hasher.update(&receipt_ref.to_canonical_bytes());
            hasher.update(&len_u64(parents.len()).to_le_bytes());
            for parent in parents {
                hasher.update(&parent.to_canonical_bytes());
            }
        }
    }
    hasher.finalize().into()
}

fn recovered_submission_posture_code(posture: RecoveredSubmissionPosture) -> u8 {
    match posture {
        RecoveredSubmissionPosture::AcceptedPending => 1,
        RecoveredSubmissionPosture::DecidedApplied => 2,
        RecoveredSubmissionPosture::DecidedRejected => 3,
        RecoveredSubmissionPosture::Obstructed => 4,
        RecoveredSubmissionPosture::RecoveryFaulted => 5,
        RecoveredSubmissionPosture::DecidedNoMatchingRule => 6,
    }
}

/// Recovered receipt correlation index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveredReceiptIndex {
    /// Receipt by submission id.
    pub receipt_by_submission: BTreeMap<Hash, CausalTickReceiptRef>,
    /// Receipt by admission ticket digest.
    pub receipt_by_ticket: BTreeMap<Hash, CausalTickReceiptRef>,
    /// Ticket by submission id.
    pub ticket_by_submission: BTreeMap<Hash, Hash>,
    /// Decisions by exact causal receipt coordinate.
    pub decisions_by_receipt: BTreeMap<CausalTickReceiptRef, WalTickDecision>,
    /// Canonical causal parent receipt coordinates by child receipt.
    causal_parent_receipts_by_receipt: BTreeMap<CausalTickReceiptRef, Vec<CausalTickReceiptRef>>,
    /// Canonical child receipt coordinates by cited parent receipt coordinate.
    receipts_by_causal_parent: BTreeMap<CausalTickReceiptRef, Vec<CausalTickReceiptRef>>,
}

impl RecoveredReceiptIndex {
    /// Builds a recovered receipt index from receipt and correlation records.
    ///
    /// Tick receipt records carry decision posture. Correlation records can
    /// restore ticket/submission/receipt lookup handles when decision material
    /// is not present in the same source.
    pub fn from_receipt_correlation_records<I, J>(
        receipts: I,
        correlations: J,
    ) -> Result<Self, WalRecoveryIndexError>
    where
        I: IntoIterator<Item = TickReceiptRecord>,
        J: IntoIterator<Item = WalReceiptCorrelationRecord>,
    {
        let mut index = Self::default();
        for receipt in receipts {
            index.apply_tick_receipt_record(receipt)?;
        }
        for correlation in correlations {
            index.apply_correlation_record(correlation)?;
        }
        Ok(index)
    }

    fn apply_tick_receipt_record(
        &mut self,
        receipt: TickReceiptRecord,
    ) -> Result<(), WalRecoveryIndexError> {
        let receipt_ref = receipt.receipt_ref;
        if self
            .receipt_by_submission
            .get(&receipt_ref.submission_id)
            .is_some_and(|existing| *existing != receipt_ref)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptForSubmission {
                submission_id: receipt_ref.submission_id,
            });
        }
        if self
            .receipt_by_ticket
            .get(&receipt_ref.ticket_digest)
            .is_some_and(|existing| *existing != receipt_ref)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptForTicket {
                ticket_digest: receipt_ref.ticket_digest,
            });
        }
        if self
            .ticket_by_submission
            .get(&receipt_ref.submission_id)
            .is_some_and(|existing| *existing != receipt_ref.ticket_digest)
        {
            return Err(WalRecoveryIndexError::ConflictingTicketForSubmission {
                submission_id: receipt_ref.submission_id,
            });
        }
        if self
            .decisions_by_receipt
            .get(&receipt_ref)
            .is_some_and(|existing| *existing != receipt.decision)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptDecision {
                receipt_identity_digest: receipt_ref.identity_digest(),
            });
        }
        self.receipt_by_submission
            .entry(receipt_ref.submission_id)
            .or_insert(receipt_ref);
        self.receipt_by_ticket
            .entry(receipt_ref.ticket_digest)
            .or_insert(receipt_ref);
        self.ticket_by_submission
            .entry(receipt_ref.submission_id)
            .or_insert(receipt_ref.ticket_digest);
        self.decisions_by_receipt
            .entry(receipt_ref)
            .or_insert(receipt.decision);
        Ok(())
    }

    fn apply_correlation_record(
        &mut self,
        correlation: WalReceiptCorrelationRecord,
    ) -> Result<(), WalRecoveryIndexError> {
        let mut parents = correlation.causal_parent_receipts;
        parents.sort_unstable();
        parents.dedup();
        let receipt_ref = correlation.receipt_ref;
        if self
            .receipt_by_submission
            .get(&receipt_ref.submission_id)
            .is_some_and(|existing| *existing != receipt_ref)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptForSubmission {
                submission_id: receipt_ref.submission_id,
            });
        }
        if self
            .receipt_by_ticket
            .get(&receipt_ref.ticket_digest)
            .is_some_and(|existing| *existing != receipt_ref)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptForTicket {
                ticket_digest: receipt_ref.ticket_digest,
            });
        }
        if self
            .ticket_by_submission
            .get(&receipt_ref.submission_id)
            .is_some_and(|existing| *existing != receipt_ref.ticket_digest)
        {
            return Err(WalRecoveryIndexError::ConflictingTicketForSubmission {
                submission_id: receipt_ref.submission_id,
            });
        }
        if self
            .causal_parent_receipts_by_receipt
            .get(&receipt_ref)
            .is_some_and(|existing| *existing != parents)
        {
            return Err(WalRecoveryIndexError::ConflictingReceiptCausalParents {
                receipt_identity_digest: receipt_ref.identity_digest(),
            });
        }
        if self
            .causal_parent_receipts_by_receipt
            .contains_key(&receipt_ref)
        {
            return Ok(());
        }
        self.receipt_by_submission
            .entry(receipt_ref.submission_id)
            .or_insert(receipt_ref);
        self.receipt_by_ticket
            .entry(receipt_ref.ticket_digest)
            .or_insert(receipt_ref);
        self.ticket_by_submission
            .entry(receipt_ref.submission_id)
            .or_insert(receipt_ref.ticket_digest);
        self.causal_parent_receipts_by_receipt
            .insert(receipt_ref, parents.clone());
        for parent in parents {
            let children = self.receipts_by_causal_parent.entry(parent).or_default();
            children.push(receipt_ref);
            children.sort_unstable();
            children.dedup();
        }
        Ok(())
    }

    /// Returns canonical causal parent receipt coordinates cited by a receipt.
    #[must_use]
    pub fn causal_parent_receipts(
        &self,
        receipt_ref: &CausalTickReceiptRef,
    ) -> &[CausalTickReceiptRef] {
        self.causal_parent_receipts_by_receipt
            .get(receipt_ref)
            .map_or(&[], Vec::as_slice)
    }

    /// Returns canonical receipts whose intents cite the supplied receipt coordinate.
    #[must_use]
    pub fn receipts_citing(
        &self,
        parent_receipt_ref: &CausalTickReceiptRef,
    ) -> &[CausalTickReceiptRef] {
        self.receipts_by_causal_parent
            .get(parent_receipt_ref)
            .map_or(&[], Vec::as_slice)
    }
}

/// Recovered retained material and reading index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveredRetentionIndex {
    /// Retained material by digest.
    pub material_by_digest: BTreeMap<Hash, RetainedMaterialRecord>,
    /// Retained material by semantic coordinate.
    pub material_by_semantic_coordinate: BTreeMap<Hash, BTreeSet<Hash>>,
    /// Retained reading by reading id.
    pub reading_by_id: BTreeMap<Hash, ReadingRefRecord>,
    /// Reading ids by semantic coordinate.
    pub readings_by_semantic_coordinate: BTreeMap<Hash, BTreeSet<Hash>>,
}

/// Error returned while building a recovered retention index.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum RecoveredRetentionIndexError {
    /// A material digest mapped to conflicting retained material records.
    #[error("retained material digest maps to conflicting records")]
    ConflictingMaterialDigest {
        /// Conflicting retained material digest.
        material_digest: Hash,
    },
    /// A reading id mapped to conflicting reading reference records.
    #[error("retained reading id maps to conflicting records")]
    ConflictingReadingId {
        /// Conflicting reading id.
        reading_id: Hash,
    },
}

impl RecoveredRetentionIndex {
    /// Builds a recovered retention index from retained material and reading records.
    ///
    /// # Errors
    ///
    /// Returns an error when retained evidence records carry conflicting
    /// material digests or reading ids.
    pub fn from_retention_records<I, J>(
        materials: I,
        readings: J,
    ) -> Result<Self, RecoveredRetentionIndexError>
    where
        I: IntoIterator<Item = RetainedMaterialRecord>,
        J: IntoIterator<Item = ReadingRefRecord>,
    {
        let mut index = Self::default();
        for record in materials {
            if let Some(existing) = index.material_by_digest.get(&record.material_digest) {
                if existing != &record {
                    return Err(RecoveredRetentionIndexError::ConflictingMaterialDigest {
                        material_digest: record.material_digest,
                    });
                }
            } else {
                index
                    .material_by_digest
                    .insert(record.material_digest, record);
            }
            index
                .material_by_semantic_coordinate
                .entry(record.semantic_coordinate_digest)
                .or_default()
                .insert(record.material_digest);
        }
        for record in readings {
            if let Some(existing) = index.reading_by_id.get(&record.reading_id) {
                if existing != &record {
                    return Err(RecoveredRetentionIndexError::ConflictingReadingId {
                        reading_id: record.reading_id,
                    });
                }
            } else {
                index.reading_by_id.insert(record.reading_id, record);
            }
            index
                .readings_by_semantic_coordinate
                .entry(record.semantic_coordinate_digest)
                .or_default()
                .insert(record.reading_id);
        }
        Ok(index)
    }
}

/// Retained material obstruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedMaterialObstruction {
    /// Missing or obstructed material digest.
    pub material_digest: Hash,
    /// Material kind.
    pub kind: RetainedMaterialKind,
    /// Recovery scope.
    pub scope: MissingMaterialScope,
    /// Evidence posture.
    pub posture: EvidenceMaterialPosture,
}

/// WAL checkpoint record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckpointRecord {
    /// Stable checkpoint id.
    pub checkpoint_id: Hash,
    /// Last included LSN.
    pub last_included_lsn: Lsn,
    /// Last included commit digest.
    pub last_included_commit_digest: Hash,
    /// Runtime state root.
    pub state_root: Hash,
    /// Rebuilt index root.
    pub index_root: Hash,
    /// Retained material root.
    pub retained_material_root: Hash,
    /// Checkpoint schema version.
    pub schema_version: u16,
    /// Digest of the WAL chain used to create the checkpoint.
    pub created_from_wal_digest: Hash,
}

impl CheckpointRecord {
    /// Computes the checkpoint digest.
    #[must_use]
    pub fn checkpoint_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(b"echo:causal_wal:checkpoint:v1\0");
        h.update(&self.checkpoint_id);
        h.update(&self.last_included_lsn.as_u64().to_le_bytes());
        h.update(&self.last_included_commit_digest);
        h.update(&self.state_root);
        h.update(&self.index_root);
        h.update(&self.retained_material_root);
        h.update(&self.schema_version.to_le_bytes());
        h.update(&self.created_from_wal_digest);
        h.finalize().into()
    }

    /// Encodes the checkpoint as deterministic payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.checkpoint_id);
        out.extend_from_slice(&self.last_included_lsn.as_u64().to_le_bytes());
        push_hash(&mut out, &self.last_included_commit_digest);
        push_hash(&mut out, &self.state_root);
        push_hash(&mut out, &self.index_root);
        push_hash(&mut out, &self.retained_material_root);
        out.extend_from_slice(&self.schema_version.to_le_bytes());
        push_hash(&mut out, &self.created_from_wal_digest);
        out
    }

    /// Decodes a deterministic checkpoint payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let checkpoint_id = cursor.read_hash()?;
        let last_included_lsn = Lsn::from_raw(cursor.read_u64()?);
        let last_included_commit_digest = cursor.read_hash()?;
        let state_root = cursor.read_hash()?;
        let index_root = cursor.read_hash()?;
        let retained_material_root = cursor.read_hash()?;
        let schema_version = cursor.read_u16()?;
        let created_from_wal_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            checkpoint_id,
            last_included_lsn,
            last_included_commit_digest,
            state_root,
            index_root,
            retained_material_root,
            schema_version,
            created_from_wal_digest,
        })
    }
}

/// WAL checkpoint publication record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckpointPublicationRecord {
    /// Published checkpoint id.
    pub checkpoint_id: Hash,
    /// Published checkpoint digest.
    pub checkpoint_digest: Hash,
}

impl CheckpointPublicationRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.checkpoint_id);
        push_hash(&mut out, &self.checkpoint_digest);
        out
    }

    /// Decodes a deterministic checkpoint publication payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let checkpoint_id = cursor.read_hash()?;
        let checkpoint_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            checkpoint_id,
            checkpoint_digest,
        })
    }
}

/// Checkpoint validation posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointValidationPosture {
    /// Checkpoint validates and no publication record is required for use.
    UsableWithoutPublicationRecord,
    /// Checkpoint validates and publication evidence matches.
    PublishedAndUsable,
    /// Publication evidence exists but checkpoint material is missing.
    PublishedCheckpointMaterialMissing,
    /// Checkpoint does not validate against recovered WAL.
    Invalid,
}

/// Recovery certificate produced after WAL recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryCertificate {
    /// Checkpoint digest used as replay base, if any.
    pub checkpoint_used: Option<Hash>,
    /// First scanned committed LSN.
    pub first_lsn: Option<Lsn>,
    /// Last scanned committed LSN.
    pub last_lsn: Option<Lsn>,
    /// Number of committed transactions replayed.
    pub committed_transactions_replayed: u64,
    /// Tail posture.
    pub tail_posture: RecoveryTailPosture,
    /// Obstruction count.
    pub obstruction_count: u64,
    /// Final frontier root.
    pub recovered_frontier_root: Hash,
    /// Final index root.
    pub recovered_indexes_root: Hash,
}

/// Read-model projection of a WAL root.
///
/// This record is evidence about committed WAL history. It is not a
/// [`WalStorePort`], does not grant storage authority, and intentionally carries
/// only typed references suitable for graph projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRoot {
    /// Projection root digest.
    pub root_digest: Hash,
    /// Writer epochs covered by this projection root.
    pub writer_epochs: Vec<WalWriterEpoch>,
    /// Segment references covered by this projection root.
    pub segments: Vec<WalSegmentRef>,
    /// Recovery certificate reference, if recovery produced one.
    pub recovery_certificate: Option<RecoveryCertificateRef>,
}

impl WalRoot {
    /// Computes a stable read-model identity digest for the projected WAL root.
    ///
    /// Segment storage locators are excluded from this digest by delegating to
    /// [`WalSegmentRef::identity_digest`].
    #[must_use]
    pub fn identity_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PROJECTION_ROOT_DOMAIN);
        h.update(&self.root_digest);
        let mut writer_epoch_digests = self
            .writer_epochs
            .iter()
            .map(WalWriterEpoch::identity_digest)
            .collect::<Vec<_>>();
        writer_epoch_digests.sort_unstable();
        h.update(&len_u64(writer_epoch_digests.len()).to_le_bytes());
        for writer_epoch_digest in &writer_epoch_digests {
            h.update(writer_epoch_digest);
        }

        let mut segment_digests = self
            .segments
            .iter()
            .map(WalSegmentRef::identity_digest)
            .collect::<Vec<_>>();
        segment_digests.sort_unstable();
        h.update(&len_u64(segment_digests.len()).to_le_bytes());
        for segment_digest in &segment_digests {
            h.update(segment_digest);
        }
        update_optional_projection_digest(
            &mut h,
            self.recovery_certificate
                .as_ref()
                .map(RecoveryCertificateRef::identity_digest),
        );
        h.finalize().into()
    }
}

/// Read-model projection of WAL writer epoch metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalWriterEpoch {
    /// Epoch id.
    pub epoch_id: WriterEpochId,
    /// Storage fencing token or lease token.
    pub storage_fencing_token: Hash,
    /// Process identity evidence.
    pub process_identity: Hash,
    /// Host identity evidence.
    pub host_identity: Hash,
    /// First LSN owned by the epoch.
    pub started_at_lsn: Lsn,
    /// Previous epoch id, if any.
    pub previous_epoch_id: Option<WriterEpochId>,
    /// Previous epoch final commit digest, if any.
    pub previous_epoch_final_commit_digest: Option<Hash>,
    /// Lease or lock evidence.
    pub lease_or_lock_evidence: Hash,
}

impl WalWriterEpoch {
    /// Builds a projection record from writer-epoch evidence.
    #[must_use]
    pub fn from_writer_epoch(epoch: &WriterEpoch) -> Self {
        Self {
            epoch_id: epoch.epoch_id,
            storage_fencing_token: epoch.storage_fencing_token,
            process_identity: epoch.process_identity,
            host_identity: epoch.host_identity,
            started_at_lsn: epoch.started_at_lsn,
            previous_epoch_id: epoch.previous_epoch_id,
            previous_epoch_final_commit_digest: epoch.previous_epoch_final_commit_digest,
            lease_or_lock_evidence: epoch.lease_or_lock_evidence,
        }
    }

    /// Computes a stable read-model identity digest for this writer epoch.
    #[must_use]
    pub fn identity_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PROJECTION_WRITER_EPOCH_DOMAIN);
        h.update(&self.epoch_id.as_hash());
        h.update(&self.storage_fencing_token);
        h.update(&self.process_identity);
        h.update(&self.host_identity);
        h.update(&self.started_at_lsn.as_u64().to_le_bytes());
        update_optional_writer_epoch_id(&mut h, self.previous_epoch_id);
        update_optional_projection_digest(&mut h, self.previous_epoch_final_commit_digest);
        h.update(&self.lease_or_lock_evidence);
        h.finalize().into()
    }
}

/// Commit anchor retained by a WAL segment projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalCommitAnchor {
    /// Transaction id covered by the anchor.
    pub transaction_id: WalTransactionId,
    /// Commit digest covered by the anchor.
    pub commit_digest: Hash,
    /// First LSN covered by the committed transaction.
    pub first_lsn: Lsn,
    /// Last LSN covered by the committed transaction.
    pub last_lsn: Lsn,
    /// Number of records covered by the committed transaction.
    pub record_count: u64,
}

impl WalCommitAnchor {
    /// Builds a commit anchor from a committed transaction marker.
    #[must_use]
    pub fn from_commit(commit: &WalTransactionCommit) -> Self {
        Self {
            transaction_id: commit.transaction_id,
            commit_digest: commit.commit_digest,
            first_lsn: commit.first_lsn,
            last_lsn: commit.last_lsn,
            record_count: commit.record_count,
        }
    }

    /// Computes a stable identity digest for this commit anchor.
    #[must_use]
    pub fn identity_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PROJECTION_COMMIT_ANCHOR_DOMAIN);
        h.update(&self.transaction_id.as_hash());
        h.update(&self.commit_digest);
        h.update(&self.first_lsn.as_u64().to_le_bytes());
        h.update(&self.last_lsn.as_u64().to_le_bytes());
        h.update(&self.record_count.to_le_bytes());
        h.finalize().into()
    }
}

/// WAL segment sealing posture projected into the read model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalSegmentSealPosture {
    /// Segment remains open and must not be treated as sealed evidence.
    Open,
    /// Segment was sealed through WAL store evidence.
    Sealed {
        /// Last LSN included in the sealed segment, if any.
        sealed_lsn: Option<Lsn>,
    },
}

impl WalSegmentSealPosture {
    fn code(&self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Sealed { .. } => 1,
        }
    }
}

/// Storage locator metadata for a projected WAL segment.
///
/// Locators are transport and operator metadata. They are intentionally excluded
/// from [`WalSegmentRef::identity_digest`] so moving a segment between absolute
/// filesystem roots cannot alter causal projection identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalSegmentStorageLocator {
    /// Repository- or root-relative locator.
    RelativePath(PathBuf),
    /// Absolute local filesystem locator.
    AbsolutePath(PathBuf),
}

/// Read-model projection reference to one WAL segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalSegmentRef {
    /// Writer epoch that owns this segment.
    pub writer_epoch: WriterEpochId,
    /// Logical WAL segment id.
    pub segment_id: WalSegmentId,
    /// First LSN covered by the segment.
    pub first_lsn: Lsn,
    /// Last LSN covered by the segment.
    pub last_lsn: Lsn,
    /// Commit digest preceding the segment's committed chain.
    pub previous_commit_digest: Hash,
    /// Final commit digest observed for the segment.
    pub final_commit_digest: Hash,
    /// Digest of the segment contents.
    pub segment_digest: Hash,
    /// Commit anchors covered by the segment.
    pub commit_anchors: Vec<WalCommitAnchor>,
    /// Segment sealing posture.
    pub seal_posture: WalSegmentSealPosture,
    /// Optional storage locator metadata, excluded from identity.
    pub storage_locator: Option<WalSegmentStorageLocator>,
}

impl WalSegmentRef {
    /// Computes a stable read-model identity digest for the segment reference.
    ///
    /// The digest includes writer epoch, LSN range, commit-digest chain, segment
    /// digest, commit anchors, and sealing posture. It deliberately excludes
    /// [`Self::storage_locator`].
    #[must_use]
    pub fn identity_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PROJECTION_SEGMENT_DOMAIN);
        h.update(&self.writer_epoch.as_hash());
        h.update(&self.segment_id.as_u64().to_le_bytes());
        h.update(&self.first_lsn.as_u64().to_le_bytes());
        h.update(&self.last_lsn.as_u64().to_le_bytes());
        h.update(&self.previous_commit_digest);
        h.update(&self.final_commit_digest);
        h.update(&self.segment_digest);

        let mut anchors = self.commit_anchors.clone();
        anchors.sort_by_key(|anchor| {
            (
                anchor.first_lsn,
                anchor.last_lsn,
                anchor.transaction_id,
                anchor.commit_digest,
            )
        });
        h.update(&len_u64(anchors.len()).to_le_bytes());
        for anchor in &anchors {
            h.update(&anchor.identity_digest());
        }

        h.update(&[self.seal_posture.code()]);
        match &self.seal_posture {
            WalSegmentSealPosture::Open => {}
            WalSegmentSealPosture::Sealed { sealed_lsn } => {
                update_optional_lsn(&mut h, *sealed_lsn);
            }
        }
        h.finalize().into()
    }
}

/// Read-model projection reference to a recovery certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryCertificateRef {
    /// Recovery certificate digest.
    pub certificate_digest: Hash,
    /// Checkpoint digest used as replay base, if any.
    pub checkpoint_used: Option<Hash>,
    /// First scanned committed LSN.
    pub first_lsn: Option<Lsn>,
    /// Last scanned committed LSN.
    pub last_lsn: Option<Lsn>,
    /// Tail posture observed during recovery.
    pub tail_posture: RecoveryTailPosture,
    /// Final frontier root.
    pub recovered_frontier_root: Hash,
    /// Final index root.
    pub recovered_indexes_root: Hash,
}

impl RecoveryCertificateRef {
    /// Builds a projection reference from a recovery certificate.
    #[must_use]
    pub fn from_certificate(certificate: &RecoveryCertificate) -> Self {
        Self {
            certificate_digest: recovery_certificate_digest(certificate),
            checkpoint_used: certificate.checkpoint_used,
            first_lsn: certificate.first_lsn,
            last_lsn: certificate.last_lsn,
            tail_posture: certificate.tail_posture,
            recovered_frontier_root: certificate.recovered_frontier_root,
            recovered_indexes_root: certificate.recovered_indexes_root,
        }
    }

    /// Computes a stable identity digest for this recovery-certificate reference.
    #[must_use]
    pub fn identity_digest(&self) -> Hash {
        let mut h = blake3::Hasher::new();
        h.update(WAL_PROJECTION_RECOVERY_CERTIFICATE_DOMAIN);
        h.update(&self.certificate_digest);
        update_optional_projection_digest(&mut h, self.checkpoint_used);
        update_optional_lsn(&mut h, self.first_lsn);
        update_optional_lsn(&mut h, self.last_lsn);
        update_recovery_tail_posture(&mut h, self.tail_posture);
        h.update(&self.recovered_frontier_root);
        h.update(&self.recovered_indexes_root);
        h.finalize().into()
    }
}

/// Segment evidence available when projecting a recovered WAL into graph facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecoverySegmentEvidence {
    /// Logical WAL segment id.
    pub segment_id: WalSegmentId,
    /// Digest of the segment contents.
    pub segment_digest: Hash,
    /// Segment sealing posture.
    pub seal_posture: WalSegmentSealPosture,
    /// Segment locator metadata. Projection from recovery treats missing locators
    /// as an obstruction rather than fabricating storage evidence.
    pub storage_locator: Option<WalSegmentStorageLocator>,
}

/// WAL recovery projection posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalRecoveryProjectionPosture {
    /// No WAL evidence was present to project.
    Absent,
    /// A projection root was built from explicit recovery evidence.
    Present,
    /// Recovery evidence existed, but was insufficient or obstructed.
    Obstructed,
}

/// Typed reason a recovered WAL could not be projected into graph facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalRecoveryProjectionObstruction {
    /// Recovery saw a non-clean tail posture, so the projection cannot claim a
    /// sealed history root.
    TailPostureObstructed {
        /// Observed tail posture.
        posture: RecoveryTailPosture,
    },
    /// A published manifest was required but absent.
    MissingManifest,
    /// The manifest could not be validated from filesystem evidence.
    ManifestValidationUnavailable,
    /// Segment evidence could not be read from filesystem storage.
    SegmentEvidenceUnavailable,
    /// The manifest's last committed LSN did not match recovered commits.
    ManifestLastCommittedLsnMismatch {
        /// Last committed LSN from recovery.
        expected: Option<Lsn>,
        /// Last committed LSN from the manifest.
        actual: Option<Lsn>,
    },
    /// The manifest's last commit digest did not match recovered commits.
    ManifestLastCommitDigestMismatch {
        /// Last commit digest from recovery.
        expected: Option<Hash>,
        /// Last commit digest from the manifest.
        actual: Option<Hash>,
    },
    /// The manifest's sealed segment count did not match segment evidence.
    ManifestSegmentCountMismatch {
        /// Sealed segment count from the manifest.
        expected: u64,
        /// Segment evidence count supplied for projection.
        actual: u64,
    },
    /// Duplicate segment evidence was supplied for the same logical segment.
    DuplicateSegmentEvidence {
        /// Duplicated segment id.
        segment_id: WalSegmentId,
    },
    /// Writer epoch projection evidence was missing for a recovered commit.
    MissingWriterEpochEvidence {
        /// Missing writer epoch id.
        writer_epoch: WriterEpochId,
    },
    /// Segment evidence was missing for recovered committed frames.
    MissingSegmentEvidence {
        /// Missing segment id.
        segment_id: WalSegmentId,
    },
    /// Segment locator metadata was unavailable.
    SegmentLocatorUnavailable {
        /// Segment id with no locator.
        segment_id: WalSegmentId,
    },
    /// Segment evidence did not prove the segment sealed.
    SegmentNotSealed {
        /// Unsealed segment id.
        segment_id: WalSegmentId,
    },
    /// Segment seal evidence did not cover the recovered committed range.
    SegmentSealDoesNotCoverRecoveredCommit {
        /// Segment id.
        segment_id: WalSegmentId,
        /// Sealed LSN from segment evidence.
        sealed_lsn: Option<Lsn>,
        /// Last recovered committed LSN for this segment.
        recovered_last_lsn: Lsn,
    },
    /// Segment digest evidence did not match recovered frames.
    SegmentDigestMismatch {
        /// Segment id.
        segment_id: WalSegmentId,
        /// Digest recomputed from recovered segment frames.
        expected: Hash,
        /// Digest supplied as projection evidence.
        actual: Hash,
    },
    /// Recovery certificate scan fields did not match the recovery report.
    RecoveryCertificateScanMismatch {
        /// Expected first committed LSN from the recovery report.
        expected_first_lsn: Option<Lsn>,
        /// Certificate first committed LSN.
        actual_first_lsn: Option<Lsn>,
        /// Expected last committed LSN from the recovery report.
        expected_last_lsn: Option<Lsn>,
        /// Certificate last committed LSN.
        actual_last_lsn: Option<Lsn>,
        /// Expected committed transaction replay count.
        expected_committed_transactions_replayed: u64,
        /// Certificate committed transaction replay count.
        actual_committed_transactions_replayed: u64,
        /// Expected recovery tail posture.
        expected_tail_posture: RecoveryTailPosture,
        /// Certificate recovery tail posture.
        actual_tail_posture: RecoveryTailPosture,
    },
    /// Recovered frame evidence did not identify a transaction segment.
    TransactionSegmentEvidenceUnavailable {
        /// Transaction id.
        transaction_id: WalTransactionId,
    },
    /// A recovered transaction spans multiple segment ids and cannot be projected
    /// as a single segment anchor.
    TransactionSpansSegments {
        /// Transaction id.
        transaction_id: WalTransactionId,
    },
    /// A projected segment contains commits from multiple writer epochs.
    MixedWriterEpochSegment {
        /// Segment id.
        segment_id: WalSegmentId,
    },
}

/// Projection result for recovered WAL evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecoveryProjection {
    /// Projection posture.
    pub posture: WalRecoveryProjectionPosture,
    /// Projected WAL root, if evidence was complete.
    pub root: Option<WalRoot>,
    /// Typed obstructions that prevented projection.
    pub obstructions: Vec<WalRecoveryProjectionObstruction>,
}

impl WalRecoveryProjection {
    fn absent() -> Self {
        Self {
            posture: WalRecoveryProjectionPosture::Absent,
            root: None,
            obstructions: Vec::new(),
        }
    }

    fn present(root: WalRoot) -> Self {
        Self {
            posture: WalRecoveryProjectionPosture::Present,
            root: Some(root),
            obstructions: Vec::new(),
        }
    }

    fn obstructed(obstructions: Vec<WalRecoveryProjectionObstruction>) -> Self {
        Self {
            posture: WalRecoveryProjectionPosture::Obstructed,
            root: None,
            obstructions,
        }
    }
}

/// Bootstrap evidence used to start a recovery plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalRecoveryBootstrapSource {
    /// Recovery started from an already projected WAL root.
    WalRoot {
        /// Projection root digest.
        root_digest: Hash,
        /// Stable identity digest of the projected root.
        root_identity_digest: Hash,
    },
    /// Recovery started from storage manifest evidence.
    StorageManifest {
        /// Published manifest digest.
        manifest_digest: Hash,
    },
}

impl WalRecoveryBootstrapSource {
    /// Builds bootstrap evidence from a projected WAL root.
    #[must_use]
    pub fn from_wal_root(root: &WalRoot) -> Self {
        Self::WalRoot {
            root_digest: root.root_digest,
            root_identity_digest: root.identity_digest(),
        }
    }

    /// Builds bootstrap evidence from a storage manifest.
    #[must_use]
    pub fn from_manifest(manifest: &WalManifest) -> Self {
        Self::StorageManifest {
            manifest_digest: manifest.manifest_digest,
        }
    }
}

/// Checkpoint selection posture for a recovery plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalRecoveryCheckpointPosture {
    /// Recovery did not use a checkpoint base.
    NotSelected,
    /// Recovery selected a checkpoint and records its validation posture.
    Selected {
        /// Selected checkpoint digest.
        checkpoint_digest: Hash,
        /// Validation posture for the selected checkpoint.
        validation: CheckpointValidationPosture,
    },
}

/// Committed WAL suffix replayed by a recovery plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalRecoveryReplaySuffix {
    /// First committed LSN replayed.
    pub first_lsn: Option<Lsn>,
    /// Last committed LSN replayed.
    pub last_lsn: Option<Lsn>,
    /// Number of committed transactions replayed.
    pub committed_transactions: u64,
    /// Final committed transaction digest.
    pub final_commit_digest: Option<Hash>,
}

impl WalRecoveryReplaySuffix {
    /// Builds replay suffix evidence from a recovery scan report.
    #[must_use]
    pub fn from_report(report: &RecoveryScanReport) -> Self {
        Self {
            first_lsn: report.first_committed_lsn(),
            last_lsn: report.last_committed_lsn(),
            committed_transactions: len_u64(report.transactions.len()),
            final_commit_digest: report.last_commit_digest(),
        }
    }
}

/// Index roots produced by recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalRecoveryIndexRoots {
    /// Recovered frontier root.
    pub recovered_frontier_root: Hash,
    /// Recovered index root.
    pub recovered_indexes_root: Hash,
}

impl WalRecoveryIndexRoots {
    /// Builds index-root evidence from a recovery certificate.
    #[must_use]
    pub fn from_certificate(certificate: &RecoveryCertificate) -> Self {
        Self {
            recovered_frontier_root: certificate.recovered_frontier_root,
            recovered_indexes_root: certificate.recovered_indexes_root,
        }
    }
}

/// Retained-material availability posture for recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalRecoveryRetainedMaterialAvailability {
    /// All retained material required by the recovered index is available.
    Available,
    /// At least one retained material reference is missing, corrupt, or obstructed.
    Obstructed,
}

/// Retained-material posture recorded by a recovery plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalRecoveryRetainedMaterialPosture {
    /// Overall retained-material availability.
    pub availability: WalRecoveryRetainedMaterialAvailability,
    /// Number of recovered retained material references.
    pub material_count: u64,
    /// Number of recovered reading references.
    pub reading_count: u64,
    /// Number of retained-material obstructions.
    pub obstruction_count: u64,
}

impl WalRecoveryRetainedMaterialPosture {
    /// Builds retained-material posture from recovered retained evidence.
    #[must_use]
    pub fn from_retention_index(
        index: &RecoveredRetentionIndex,
        available_material: &BTreeSet<Hash>,
    ) -> Self {
        let obstruction_count =
            len_u64(retained_material_obstructions(index, available_material).len());
        Self {
            availability: if obstruction_count == 0 {
                WalRecoveryRetainedMaterialAvailability::Available
            } else {
                WalRecoveryRetainedMaterialAvailability::Obstructed
            },
            material_count: len_u64(index.material_by_digest.len()),
            reading_count: len_u64(index.reading_by_id.len()),
            obstruction_count,
        }
    }
}

/// Recovery plan/report shape tying bootstrap, replay, retention, and projection evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecoveryPlan {
    /// Evidence used to bootstrap the recovery plan.
    pub bootstrap_source: WalRecoveryBootstrapSource,
    /// Checkpoint selection and validation posture.
    pub checkpoint_posture: WalRecoveryCheckpointPosture,
    /// Committed suffix replayed after the bootstrap source.
    pub replay_suffix: WalRecoveryReplaySuffix,
    /// Tail posture observed during recovery.
    pub tail_posture: RecoveryTailPosture,
    /// Recovered frontier and index roots.
    pub index_roots: WalRecoveryIndexRoots,
    /// Retained-material availability posture.
    pub retained_material_posture: WalRecoveryRetainedMaterialPosture,
    /// Projection posture for graph-ready WAL evidence.
    pub projected_evidence_posture: WalRecoveryProjectionPosture,
    /// Number of typed projection obstructions.
    pub projected_evidence_obstruction_count: u64,
}

impl WalRecoveryPlan {
    /// Builds a recovery plan that bootstraps from a projected WAL root.
    #[must_use]
    pub fn from_wal_root(
        root: &WalRoot,
        report: &RecoveryScanReport,
        checkpoint_posture: WalRecoveryCheckpointPosture,
        certificate: &RecoveryCertificate,
        retained_material_posture: WalRecoveryRetainedMaterialPosture,
        projection: &WalRecoveryProjection,
    ) -> Self {
        Self::from_bootstrap_source(
            WalRecoveryBootstrapSource::from_wal_root(root),
            report,
            checkpoint_posture,
            certificate,
            retained_material_posture,
            projection,
        )
    }

    /// Builds a recovery plan that bootstraps from storage manifest evidence.
    #[must_use]
    pub fn from_manifest(
        manifest: &WalManifest,
        report: &RecoveryScanReport,
        checkpoint_posture: WalRecoveryCheckpointPosture,
        certificate: &RecoveryCertificate,
        retained_material_posture: WalRecoveryRetainedMaterialPosture,
        projection: &WalRecoveryProjection,
    ) -> Self {
        Self::from_bootstrap_source(
            WalRecoveryBootstrapSource::from_manifest(manifest),
            report,
            checkpoint_posture,
            certificate,
            retained_material_posture,
            projection,
        )
    }

    fn from_bootstrap_source(
        bootstrap_source: WalRecoveryBootstrapSource,
        report: &RecoveryScanReport,
        checkpoint_posture: WalRecoveryCheckpointPosture,
        certificate: &RecoveryCertificate,
        retained_material_posture: WalRecoveryRetainedMaterialPosture,
        projection: &WalRecoveryProjection,
    ) -> Self {
        Self {
            bootstrap_source,
            checkpoint_posture,
            replay_suffix: WalRecoveryReplaySuffix::from_report(report),
            tail_posture: report.tail_posture,
            index_roots: WalRecoveryIndexRoots::from_certificate(certificate),
            retained_material_posture,
            projected_evidence_posture: projection.posture,
            projected_evidence_obstruction_count: len_u64(projection.obstructions.len()),
        }
    }
}

/// Graph/WSC projection index rebuilt after WAL recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveredWalProjectionIndex {
    /// Projection posture rebuilt from recovered evidence.
    pub posture: WalRecoveryProjectionPosture,
    /// Identity digest for the projected WAL root when projection succeeded.
    pub root_identity_digest: Option<Hash>,
    /// Number of projected writer epochs.
    pub writer_epoch_count: u64,
    /// Number of projected WAL segments.
    pub segment_count: u64,
    /// Number of typed projection obstructions.
    pub obstruction_count: u64,
}

impl RecoveredWalProjectionIndex {
    /// Builds projection index posture from a WAL recovery projection.
    #[must_use]
    pub fn from_projection(projection: &WalRecoveryProjection) -> Self {
        let (root_identity_digest, writer_epoch_count, segment_count) =
            projection.root.as_ref().map_or((None, 0, 0), |root| {
                (
                    Some(root.identity_digest()),
                    len_u64(root.writer_epochs.len()),
                    len_u64(root.segments.len()),
                )
            });
        Self {
            posture: projection.posture,
            root_identity_digest,
            writer_epoch_count,
            segment_count,
            obstruction_count: len_u64(projection.obstructions.len()),
        }
    }
}

/// Durability indexes rebuilt from committed WAL recovery evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredDurabilityIndexes {
    /// Rebuilt submission posture index.
    pub submissions: RecoveredSubmissionIndex,
    /// Rebuilt receipt/correlation index.
    pub receipts: RecoveredReceiptIndex,
    /// Rebuilt retained-material and reading index.
    pub retention: RecoveredRetentionIndex,
    /// Rebuilt materialization outbox.
    pub materialization_outbox: BTreeMap<Hash, MaterializationOutboxEntry>,
    /// Rebuilt topology/graph index.
    pub topology: RecoveredTopologyIndex,
    /// Rebuilt graph/WSC projection posture.
    pub projection: RecoveredWalProjectionIndex,
    /// Stable root for submission and receipt indexes.
    pub submission_receipt_index_root: Hash,
    /// Stable root for topology indexes.
    pub topology_index_root: Hash,
}

/// Rebuilds all durability indexes from a recovered committed WAL scan.
///
/// This function only consumes [`RecoveryScanReport`] transactions and explicit
/// projection/materialization evidence supplied by the caller. It does not invoke
/// scheduler handlers, contract observers, wall-clock APIs, network APIs, or app
/// code.
///
/// # Errors
///
/// Returns [`WalRecoveryIndexError`] when any committed WAL payload cannot decode
/// or contains conflicting recovered index evidence.
pub fn rebuild_durability_indexes_after_recovery(
    report: &RecoveryScanReport,
    existing_artifacts: &BTreeMap<Hash, ExistingMaterializedArtifact>,
    projection: &WalRecoveryProjection,
) -> Result<RecoveredDurabilityIndexes, WalRecoveryIndexError> {
    let submissions = recover_submission_index(report)?;
    let receipts = recover_receipt_index(report)?;
    let retention = recover_retention_index(report)?;
    let materialization_outbox = recover_materialization_outbox(report, existing_artifacts)?;
    let topology = recover_topology_index(report)?;
    let submission_receipt_index_root =
        recovered_submission_receipt_index_root(&submissions, &receipts);
    let topology_index_root = recovered_topology_index_root(&topology);
    Ok(RecoveredDurabilityIndexes {
        submissions,
        receipts,
        retention,
        materialization_outbox,
        topology,
        projection: RecoveredWalProjectionIndex::from_projection(projection),
        submission_receipt_index_root,
        topology_index_root,
    })
}

/// Materialized WARP graph facts for a projected WAL root.
///
/// The graph is a read-only fact projection. It carries typed nodes, edges, and
/// atom attachments suitable for WSC serialization, but it is not a
/// [`WalStorePort`] and cannot append, truncate, recover, or publish WAL
/// storage material.
#[derive(Clone, Debug)]
pub struct WalProjectionGraph {
    /// Graph store containing materialized projection facts.
    pub store: GraphStore,
    /// Root node for the materialized WAL projection graph.
    pub root_node_id: NodeId,
}

/// Import posture for materialized WAL projection graph WSC bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalProjectionGraphObservationPosture {
    /// The import is observation evidence only and carries no WAL storage authority.
    ObservationOnly,
}

/// Observation evidence recovered from a materialized WAL projection graph WSC payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalProjectionGraphObservation {
    /// Import posture for this projection graph.
    pub posture: WalProjectionGraphObservationPosture,
    /// Observed WSC schema hash.
    pub schema_hash: Hash,
    /// Observed WARP id.
    pub warp_id: Hash,
    /// Observed projection root node id.
    pub root_node_id: NodeId,
    /// Number of observed graph fact nodes.
    pub node_count: u64,
    /// Number of observed graph fact edges.
    pub edge_count: u64,
    /// Number of observed node atom attachments.
    pub node_attachment_count: u64,
    /// Number of observed edge attachments.
    pub edge_attachment_count: u64,
    /// Observed WSC blob section byte length.
    pub blob_len: u64,
}

/// Error returned when observing materialized WAL projection graph WSC bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum WalProjectionGraphObservationError {
    /// The bytes are not valid WSC material.
    #[error("invalid WAL projection graph WSC payload")]
    InvalidWsc,
    /// The WSC payload uses a schema other than the WAL projection graph schema.
    #[error("WAL projection graph schema mismatch")]
    SchemaMismatch {
        /// Expected WAL projection graph schema hash.
        expected: Hash,
        /// Actual WSC schema hash.
        actual: Hash,
    },
}

/// Returns the WSC schema hash for materialized WAL projection graph facts.
#[must_use]
pub fn wal_projection_graph_schema_hash() -> Hash {
    crate::ident::make_type_id(WAL_PROJECTION_GRAPH_SCHEMA).0
}

/// Observes a materialized WAL projection graph WSC payload without recovering WAL authority.
///
/// This validates the generic WSC container and the WAL projection graph schema,
/// then returns graph-shape evidence only. It does not decode payloads into a
/// [`WalRoot`], does not validate WAL recovery, and does not expose a
/// [`WalStorePort`].
///
/// # Errors
///
/// Returns [`WalProjectionGraphObservationError::InvalidWsc`] for malformed WSC
/// bytes and [`WalProjectionGraphObservationError::SchemaMismatch`] when the
/// payload is valid WSC but not WAL projection graph material.
pub fn observe_wal_projection_graph_wsc(
    wsc_bytes: &[u8],
) -> Result<WalProjectionGraphObservation, WalProjectionGraphObservationError> {
    let file = WscFile::from_bytes(wsc_bytes.to_vec())
        .map_err(|_| WalProjectionGraphObservationError::InvalidWsc)?;
    validate_wsc(&file).map_err(|_| WalProjectionGraphObservationError::InvalidWsc)?;
    let expected = wal_projection_graph_schema_hash();
    let actual = *file.schema_hash();
    if actual != expected {
        return Err(WalProjectionGraphObservationError::SchemaMismatch { expected, actual });
    }
    let view = file
        .warp_view(0)
        .map_err(|_| WalProjectionGraphObservationError::InvalidWsc)?;
    let node_attachment_count = (0..view.nodes().len())
        .map(|index| view.node_attachments(index).len())
        .sum::<usize>();
    let edge_attachment_count = (0..view.edges().len())
        .map(|index| view.edge_attachments(index).len())
        .sum::<usize>();

    Ok(WalProjectionGraphObservation {
        posture: WalProjectionGraphObservationPosture::ObservationOnly,
        schema_hash: actual,
        warp_id: *view.warp_id(),
        root_node_id: NodeId(*view.root_node_id()),
        node_count: len_u64(view.nodes().len()),
        edge_count: len_u64(view.edges().len()),
        node_attachment_count: len_u64(node_attachment_count),
        edge_attachment_count: len_u64(edge_attachment_count),
        blob_len: len_u64(view.blobs().len()),
    })
}

/// Materializes a projected WAL root into a deterministic WARP graph.
///
/// The materialized graph uses one fact node for the WAL root, every writer
/// epoch, every segment, every commit anchor, and the optional recovery
/// certificate reference. Fact bytes are stored as typed atom attachments.
/// Segment storage locator metadata is deliberately omitted from the atom
/// payload because it is locator evidence, not graph identity or append
/// authority.
#[must_use]
pub fn materialize_wal_projection_graph(root: &WalRoot) -> WalProjectionGraph {
    let mut store = GraphStore::new(crate::ident::make_warp_id(WAL_PROJECTION_GRAPH_WARP));
    let root_node_id = wal_projection_node_id(b"root", root.identity_digest());
    insert_wal_projection_fact_node(
        &mut store,
        root_node_id,
        WAL_PROJECTION_GRAPH_ROOT_NODE_TYPE,
        WAL_PROJECTION_GRAPH_ROOT_ATTACHMENT_TYPE,
        wal_projection_root_payload(root),
    );

    let mut writer_epochs = root.writer_epochs.clone();
    writer_epochs.sort_by_key(WalWriterEpoch::identity_digest);
    for writer_epoch in &writer_epochs {
        let node_id = wal_projection_node_id(b"writer_epoch", writer_epoch.identity_digest());
        insert_wal_projection_fact_node(
            &mut store,
            node_id,
            WAL_PROJECTION_GRAPH_WRITER_EPOCH_NODE_TYPE,
            WAL_PROJECTION_GRAPH_WRITER_EPOCH_ATTACHMENT_TYPE,
            wal_projection_writer_epoch_payload(writer_epoch),
        );
        insert_wal_projection_edge(
            &mut store,
            root_node_id,
            node_id,
            b"root_writer_epoch",
            WAL_PROJECTION_GRAPH_WRITER_EPOCH_EDGE_TYPE,
        );
    }

    let mut segments = root.segments.clone();
    segments.sort_by_key(WalSegmentRef::identity_digest);
    for segment in &segments {
        let segment_node_id = wal_projection_node_id(b"segment", segment.identity_digest());
        insert_wal_projection_fact_node(
            &mut store,
            segment_node_id,
            WAL_PROJECTION_GRAPH_SEGMENT_NODE_TYPE,
            WAL_PROJECTION_GRAPH_SEGMENT_ATTACHMENT_TYPE,
            wal_projection_segment_payload(segment),
        );
        insert_wal_projection_edge(
            &mut store,
            root_node_id,
            segment_node_id,
            b"root_segment",
            WAL_PROJECTION_GRAPH_SEGMENT_EDGE_TYPE,
        );

        let mut commit_anchors = segment.commit_anchors.clone();
        commit_anchors.sort_by_key(WalCommitAnchor::identity_digest);
        for anchor in &commit_anchors {
            let anchor_node_id = wal_projection_node_id(b"commit_anchor", anchor.identity_digest());
            insert_wal_projection_fact_node(
                &mut store,
                anchor_node_id,
                WAL_PROJECTION_GRAPH_COMMIT_ANCHOR_NODE_TYPE,
                WAL_PROJECTION_GRAPH_COMMIT_ANCHOR_ATTACHMENT_TYPE,
                wal_projection_commit_anchor_payload(anchor),
            );
            insert_wal_projection_edge(
                &mut store,
                root_node_id,
                anchor_node_id,
                b"root_commit_anchor",
                WAL_PROJECTION_GRAPH_ROOT_COMMIT_ANCHOR_EDGE_TYPE,
            );
            insert_wal_projection_edge(
                &mut store,
                segment_node_id,
                anchor_node_id,
                b"segment_commit_anchor",
                WAL_PROJECTION_GRAPH_SEGMENT_COMMIT_ANCHOR_EDGE_TYPE,
            );
        }
    }

    if let Some(certificate) = &root.recovery_certificate {
        let node_id =
            wal_projection_node_id(b"recovery_certificate", certificate.identity_digest());
        insert_wal_projection_fact_node(
            &mut store,
            node_id,
            WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_NODE_TYPE,
            WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_ATTACHMENT_TYPE,
            wal_projection_recovery_certificate_payload(certificate),
        );
        insert_wal_projection_edge(
            &mut store,
            root_node_id,
            node_id,
            b"root_recovery_certificate",
            WAL_PROJECTION_GRAPH_RECOVERY_CERTIFICATE_EDGE_TYPE,
        );
    }

    WalProjectionGraph {
        store,
        root_node_id,
    }
}

/// Projects recovered WAL evidence into a graph-ready root record.
///
/// This function does not read or write storage. It only combines explicit
/// recovery, manifest, writer-epoch, segment, locator, seal, and certificate
/// evidence. Missing evidence produces typed obstructions instead of an empty
/// successful projection.
#[must_use]
pub fn project_wal_recovery(
    report: &RecoveryScanReport,
    manifest: Option<&WalManifest>,
    writer_epochs: &[WalWriterEpoch],
    segments: &[WalRecoverySegmentEvidence],
    recovery_certificate: Option<&RecoveryCertificate>,
) -> WalRecoveryProjection {
    let mut obstructions = Vec::new();
    if report.transactions.is_empty()
        && manifest.is_none()
        && writer_epochs.is_empty()
        && segments.is_empty()
        && recovery_certificate.is_none()
        && report.tail_posture == RecoveryTailPosture::Clean
    {
        return WalRecoveryProjection::absent();
    }
    if report.tail_posture != RecoveryTailPosture::Clean {
        obstructions.push(WalRecoveryProjectionObstruction::TailPostureObstructed {
            posture: report.tail_posture,
        });
    }

    let Some(manifest) = manifest else {
        obstructions.push(WalRecoveryProjectionObstruction::MissingManifest);
        return WalRecoveryProjection::obstructed(obstructions);
    };

    if manifest.last_committed_lsn != report.last_committed_lsn() {
        obstructions.push(
            WalRecoveryProjectionObstruction::ManifestLastCommittedLsnMismatch {
                expected: report.last_committed_lsn(),
                actual: manifest.last_committed_lsn,
            },
        );
    }
    if manifest.last_commit_digest != report.last_commit_digest() {
        obstructions.push(
            WalRecoveryProjectionObstruction::ManifestLastCommitDigestMismatch {
                expected: report.last_commit_digest(),
                actual: manifest.last_commit_digest,
            },
        );
    }
    if manifest.sealed_segment_count != len_u64(segments.len()) {
        obstructions.push(
            WalRecoveryProjectionObstruction::ManifestSegmentCountMismatch {
                expected: manifest.sealed_segment_count,
                actual: len_u64(segments.len()),
            },
        );
    }

    let mut seen_segments = BTreeSet::new();
    for segment in segments {
        if !seen_segments.insert(segment.segment_id) {
            obstructions.push(WalRecoveryProjectionObstruction::DuplicateSegmentEvidence {
                segment_id: segment.segment_id,
            });
        }
    }

    let writer_epoch_by_id = writer_epochs
        .iter()
        .map(|epoch| (epoch.epoch_id, epoch))
        .collect::<BTreeMap<_, _>>();
    let segment_by_id = segments
        .iter()
        .map(|segment| (segment.segment_id, segment))
        .collect::<BTreeMap<_, _>>();
    let mut transactions_by_segment: BTreeMap<WalSegmentId, Vec<&WalRecoveredTransaction>> =
        BTreeMap::new();
    let mut required_writer_epochs = BTreeSet::new();

    for transaction in &report.transactions {
        required_writer_epochs.insert(transaction.commit.writer_epoch);
        let frame_segments = transaction
            .frames
            .iter()
            .map(|frame| frame.header.segment_id)
            .collect::<BTreeSet<_>>();
        match frame_segments.len() {
            0 => obstructions.push(
                WalRecoveryProjectionObstruction::TransactionSegmentEvidenceUnavailable {
                    transaction_id: transaction.commit.transaction_id,
                },
            ),
            1 => {
                if let Some(segment_id) = frame_segments.iter().next().copied() {
                    transactions_by_segment
                        .entry(segment_id)
                        .or_default()
                        .push(transaction);
                } else {
                    obstructions.push(
                        WalRecoveryProjectionObstruction::TransactionSegmentEvidenceUnavailable {
                            transaction_id: transaction.commit.transaction_id,
                        },
                    );
                }
            }
            _ => obstructions.push(WalRecoveryProjectionObstruction::TransactionSpansSegments {
                transaction_id: transaction.commit.transaction_id,
            }),
        }
    }

    for writer_epoch in &required_writer_epochs {
        if !writer_epoch_by_id.contains_key(writer_epoch) {
            obstructions.push(
                WalRecoveryProjectionObstruction::MissingWriterEpochEvidence {
                    writer_epoch: *writer_epoch,
                },
            );
        }
    }

    for (segment_id, transactions) in &transactions_by_segment {
        let Some(segment) = segment_by_id.get(segment_id) else {
            obstructions.push(WalRecoveryProjectionObstruction::MissingSegmentEvidence {
                segment_id: *segment_id,
            });
            continue;
        };
        if segment.storage_locator.is_none() {
            obstructions.push(
                WalRecoveryProjectionObstruction::SegmentLocatorUnavailable {
                    segment_id: *segment_id,
                },
            );
        }
        if segment.seal_posture == WalSegmentSealPosture::Open {
            obstructions.push(WalRecoveryProjectionObstruction::SegmentNotSealed {
                segment_id: *segment_id,
            });
        }
        if let Some(recovered_last_lsn) = transactions
            .iter()
            .map(|transaction| transaction.commit.last_lsn)
            .max()
        {
            if let WalSegmentSealPosture::Sealed { sealed_lsn } = segment.seal_posture {
                if sealed_lsn.is_none_or(|lsn| lsn < recovered_last_lsn) {
                    obstructions.push(
                        WalRecoveryProjectionObstruction::SegmentSealDoesNotCoverRecoveredCommit {
                            segment_id: *segment_id,
                            sealed_lsn,
                            recovered_last_lsn,
                        },
                    );
                }
            }
        }
        let segment_frames = transactions
            .iter()
            .flat_map(|transaction| {
                transaction
                    .frames
                    .iter()
                    .filter(move |frame| frame.header.segment_id == *segment_id)
            })
            .collect::<Vec<_>>();
        let recovered_segment_digest = segment_digest(*segment_id, &segment_frames);
        if segment.segment_digest != recovered_segment_digest {
            obstructions.push(WalRecoveryProjectionObstruction::SegmentDigestMismatch {
                segment_id: *segment_id,
                expected: recovered_segment_digest,
                actual: segment.segment_digest,
            });
        }
        let segment_writer_epochs = transactions
            .iter()
            .map(|transaction| transaction.commit.writer_epoch)
            .collect::<BTreeSet<_>>();
        if segment_writer_epochs.len() > 1 {
            obstructions.push(WalRecoveryProjectionObstruction::MixedWriterEpochSegment {
                segment_id: *segment_id,
            });
        }
    }

    if let Some(certificate) = recovery_certificate {
        let committed_transactions_replayed = len_u64(report.transactions.len());
        if certificate.first_lsn != report.first_committed_lsn()
            || certificate.last_lsn != report.last_committed_lsn()
            || certificate.committed_transactions_replayed != committed_transactions_replayed
            || certificate.tail_posture != report.tail_posture
        {
            obstructions.push(
                WalRecoveryProjectionObstruction::RecoveryCertificateScanMismatch {
                    expected_first_lsn: report.first_committed_lsn(),
                    actual_first_lsn: certificate.first_lsn,
                    expected_last_lsn: report.last_committed_lsn(),
                    actual_last_lsn: certificate.last_lsn,
                    expected_committed_transactions_replayed: committed_transactions_replayed,
                    actual_committed_transactions_replayed: certificate
                        .committed_transactions_replayed,
                    expected_tail_posture: report.tail_posture,
                    actual_tail_posture: certificate.tail_posture,
                },
            );
        }
    }

    if !obstructions.is_empty() {
        return WalRecoveryProjection::obstructed(obstructions);
    }

    let projected_writer_epochs = required_writer_epochs
        .iter()
        .filter_map(|epoch_id| writer_epoch_by_id.get(epoch_id).copied())
        .cloned()
        .collect::<Vec<_>>();
    let projected_segments = transactions_by_segment
        .iter()
        .filter_map(|(segment_id, transactions)| {
            let segment = *segment_by_id.get(segment_id)?;
            let mut transactions = transactions.clone();
            transactions.sort_by_key(|transaction| transaction.commit.first_lsn);
            let first = transactions.first()?;
            let last = transactions.last()?;
            Some(WalSegmentRef {
                writer_epoch: first.commit.writer_epoch,
                segment_id: *segment_id,
                first_lsn: first.commit.first_lsn,
                last_lsn: last.commit.last_lsn,
                previous_commit_digest: first.commit.previous_committed_transaction_digest,
                final_commit_digest: last.commit.commit_digest,
                segment_digest: segment.segment_digest,
                commit_anchors: transactions
                    .iter()
                    .map(|transaction| WalCommitAnchor::from_commit(&transaction.commit))
                    .collect(),
                seal_posture: segment.seal_posture.clone(),
                storage_locator: segment.storage_locator.clone(),
            })
        })
        .collect::<Vec<_>>();
    let recovery_certificate = recovery_certificate.map(RecoveryCertificateRef::from_certificate);

    WalRecoveryProjection::present(WalRoot {
        root_digest: manifest.manifest_digest,
        writer_epochs: projected_writer_epochs,
        segments: projected_segments,
        recovery_certificate,
    })
}

/// Projects a filesystem WAL recovery scan using read-only filesystem evidence.
///
/// The adapter validates the published manifest and scans segment files, but does
/// not mutate WAL storage or graph storage.
#[must_use]
pub fn project_filesystem_wal_recovery(
    root: impl AsRef<Path>,
    report: &RecoveryScanReport,
    writer_epochs: &[WalWriterEpoch],
    recovery_certificate: Option<&RecoveryCertificate>,
) -> WalRecoveryProjection {
    let root = root.as_ref();
    let manifest = match validate_filesystem_manifest(root) {
        Ok(report) => report.manifest,
        Err(WalStoreError::MissingManifest) => {
            return project_wal_recovery(report, None, writer_epochs, &[], recovery_certificate);
        }
        Err(WalStoreError::ManifestLastCommittedLsnMismatch { expected, actual }) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::ManifestLastCommittedLsnMismatch {
                    expected,
                    actual,
                },
            ]);
        }
        Err(WalStoreError::ManifestLastCommitDigestMismatch { expected, actual }) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::ManifestLastCommitDigestMismatch {
                    expected,
                    actual,
                },
            ]);
        }
        Err(WalStoreError::ManifestSegmentCountMismatch { expected, actual }) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::ManifestSegmentCountMismatch {
                    expected: actual,
                    actual: expected,
                },
            ]);
        }
        Err(WalStoreError::ManifestCannotValidateUncommittedTail) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::TailPostureObstructed {
                    posture: report.tail_posture,
                },
            ]);
        }
        Err(_) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::ManifestValidationUnavailable,
            ]);
        }
    };
    let segments = match segment_evidence_at(root) {
        Ok(segments) => segments,
        Err(_) => {
            return WalRecoveryProjection::obstructed(vec![
                WalRecoveryProjectionObstruction::SegmentEvidenceUnavailable,
            ]);
        }
    };
    project_wal_recovery(
        report,
        Some(&manifest),
        writer_epochs,
        &segments,
        recovery_certificate,
    )
}

fn insert_wal_projection_fact_node(
    store: &mut GraphStore,
    node_id: NodeId,
    node_type: &str,
    attachment_type: &str,
    payload_bytes: Vec<u8>,
) {
    store.insert_node(
        node_id,
        NodeRecord {
            ty: crate::ident::make_type_id(node_type),
        },
    );
    store.set_node_attachment(
        node_id,
        Some(AttachmentValue::Atom(AtomPayload::new(
            crate::ident::make_type_id(attachment_type),
            Bytes::from(payload_bytes),
        ))),
    );
}

fn insert_wal_projection_edge(
    store: &mut GraphStore,
    from: NodeId,
    to: NodeId,
    role: &[u8],
    edge_type: &str,
) {
    store.insert_edge(
        from,
        EdgeRecord {
            id: wal_projection_edge_id(role, from, to),
            from,
            to,
            ty: crate::ident::make_type_id(edge_type),
        },
    );
}

fn wal_projection_node_id(role: &[u8], identity_digest: Hash) -> NodeId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_PROJECTION_GRAPH_NODE_DOMAIN);
    update_len_prefixed(&mut hasher, role);
    hasher.update(&identity_digest);
    NodeId(hasher.finalize().into())
}

fn wal_projection_edge_id(role: &[u8], from: NodeId, to: NodeId) -> EdgeId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_PROJECTION_GRAPH_EDGE_DOMAIN);
    update_len_prefixed(&mut hasher, role);
    hasher.update(&from.0);
    hasher.update(&to.0);
    EdgeId(hasher.finalize().into())
}

fn wal_projection_root_payload(root: &WalRoot) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &root.root_digest);

    let mut writer_epoch_digests = root
        .writer_epochs
        .iter()
        .map(WalWriterEpoch::identity_digest)
        .collect::<Vec<_>>();
    writer_epoch_digests.sort_unstable();
    out.extend_from_slice(&len_u64(writer_epoch_digests.len()).to_le_bytes());
    for digest in &writer_epoch_digests {
        push_hash(&mut out, digest);
    }

    let mut segment_digests = root
        .segments
        .iter()
        .map(WalSegmentRef::identity_digest)
        .collect::<Vec<_>>();
    segment_digests.sort_unstable();
    out.extend_from_slice(&len_u64(segment_digests.len()).to_le_bytes());
    for digest in &segment_digests {
        push_hash(&mut out, digest);
    }

    match &root.recovery_certificate {
        Some(certificate) => {
            out.push(1);
            push_hash(&mut out, &certificate.identity_digest());
        }
        None => out.push(0),
    }
    out
}

fn wal_projection_writer_epoch_payload(epoch: &WalWriterEpoch) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &epoch.epoch_id.as_hash());
    push_hash(&mut out, &epoch.storage_fencing_token);
    push_hash(&mut out, &epoch.process_identity);
    push_hash(&mut out, &epoch.host_identity);
    out.extend_from_slice(&epoch.started_at_lsn.as_u64().to_le_bytes());
    match epoch.previous_epoch_id {
        Some(previous_epoch_id) => {
            out.push(1);
            push_hash(&mut out, &previous_epoch_id.as_hash());
        }
        None => out.push(0),
    }
    push_optional_hash(&mut out, epoch.previous_epoch_final_commit_digest);
    push_hash(&mut out, &epoch.lease_or_lock_evidence);
    out
}

fn wal_projection_segment_payload(segment: &WalSegmentRef) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &segment.writer_epoch.as_hash());
    out.extend_from_slice(&segment.segment_id.as_u64().to_le_bytes());
    out.extend_from_slice(&segment.first_lsn.as_u64().to_le_bytes());
    out.extend_from_slice(&segment.last_lsn.as_u64().to_le_bytes());
    push_hash(&mut out, &segment.previous_commit_digest);
    push_hash(&mut out, &segment.final_commit_digest);
    push_hash(&mut out, &segment.segment_digest);

    let mut commit_anchor_digests = segment
        .commit_anchors
        .iter()
        .map(WalCommitAnchor::identity_digest)
        .collect::<Vec<_>>();
    commit_anchor_digests.sort_unstable();
    out.extend_from_slice(&len_u64(commit_anchor_digests.len()).to_le_bytes());
    for digest in &commit_anchor_digests {
        push_hash(&mut out, digest);
    }

    push_wal_segment_seal_posture(&mut out, &segment.seal_posture);
    out
}

fn wal_projection_commit_anchor_payload(anchor: &WalCommitAnchor) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &anchor.transaction_id.as_hash());
    push_hash(&mut out, &anchor.commit_digest);
    out.extend_from_slice(&anchor.first_lsn.as_u64().to_le_bytes());
    out.extend_from_slice(&anchor.last_lsn.as_u64().to_le_bytes());
    out.extend_from_slice(&anchor.record_count.to_le_bytes());
    out
}

fn wal_projection_recovery_certificate_payload(certificate: &RecoveryCertificateRef) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &certificate.certificate_digest);
    push_optional_hash(&mut out, certificate.checkpoint_used);
    push_optional_lsn(&mut out, certificate.first_lsn);
    push_optional_lsn(&mut out, certificate.last_lsn);
    push_recovery_tail_posture(&mut out, &certificate.tail_posture);
    push_hash(&mut out, &certificate.recovered_frontier_root);
    push_hash(&mut out, &certificate.recovered_indexes_root);
    out
}

fn push_wal_segment_seal_posture(out: &mut Vec<u8>, posture: &WalSegmentSealPosture) {
    match posture {
        WalSegmentSealPosture::Open => out.push(0),
        WalSegmentSealPosture::Sealed { sealed_lsn } => {
            out.push(1);
            push_optional_lsn(out, *sealed_lsn);
        }
    }
}

fn push_recovery_tail_posture(out: &mut Vec<u8>, posture: &RecoveryTailPosture) {
    match posture {
        RecoveryTailPosture::Clean => out.push(0),
        RecoveryTailPosture::TruncatedAll => out.push(1),
        RecoveryTailPosture::TruncatedAfter(lsn) => {
            out.push(2);
            out.extend_from_slice(&lsn.as_u64().to_le_bytes());
        }
        RecoveryTailPosture::WouldTruncateAll => out.push(3),
        RecoveryTailPosture::WouldTruncateAfter(lsn) => {
            out.push(4);
            out.extend_from_slice(&lsn.as_u64().to_le_bytes());
        }
    }
}

/// Read-only WAL doctor posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalDoctorPosture {
    /// WAL can be recovered from committed history.
    Recoverable,
    /// WAL is inspectable, but read-only mode detected a tail that would be
    /// truncated by writable recovery.
    RecoverableWithUncommittedTail,
    /// WAL has a recovery obstruction.
    Obstructed,
}

/// Read-only WAL doctor report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalDoctorReport {
    /// Doctor posture.
    pub posture: WalDoctorPosture,
    /// Recovery certificate.
    pub recovery_certificate: RecoveryCertificate,
    /// Tail posture.
    pub tail_posture: RecoveryTailPosture,
}

impl WalDoctorReport {
    /// Stable report field names for CLI/MCP adapters.
    #[must_use]
    pub const fn stable_field_names() -> &'static [&'static str] {
        &[
            "posture",
            "tail_posture",
            "committed_transactions_replayed",
            "obstruction_count",
            "recovered_frontier_root",
            "recovered_indexes_root",
        ]
    }
}

/// Filesystem WAL operation that may be faulted by host-test fixtures.
#[cfg(any(test, feature = "host_test"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesystemWalFaultTarget {
    /// Fail the next frame append before writing segment bytes.
    AppendFrame,
    /// Fail the next commit flush before writing the commit marker.
    FlushCommit,
    /// Fail after writing and syncing the next commit marker.
    CommitMarkerSynced,
    /// Write the next commit marker and then fail its storage sync. The
    /// marker is readable and is not known to be durable.
    CommitMarkerSync,
    /// Fail the next manifest publish before writing manifest material.
    PublishManifest,
    /// Fail the next storage sync that would make deferred commit records
    /// durable.
    DeferredCommitSync,
    /// Fail the next sync of existing segments by a writer that takes over a
    /// log.
    RecoveredSegmentSync,
}

/// Host-test-only filesystem WAL fault plan.
#[cfg(any(test, feature = "host_test"))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesystemWalFaultPlan {
    append_frame: u32,
    flush_commit: u32,
    commit_marker_synced: u32,
    commit_marker_sync: u32,
    publish_manifest: u32,
    deferred_commit_sync: u32,
    recovered_segment_sync: u32,
    /// Operations of the failing target to let through first.
    skip: u32,
}

#[cfg(any(test, feature = "host_test"))]
impl FilesystemWalFaultPlan {
    /// Lets `skipped` operations of the failing target succeed before the
    /// failure.
    #[must_use]
    pub const fn after(mut self, skipped: u32) -> Self {
        self.skip = skipped;
        self
    }

    /// Builds a plan that fails the next operation for `target`.
    #[must_use]
    pub const fn fail_next(target: FilesystemWalFaultTarget) -> Self {
        match target {
            FilesystemWalFaultTarget::AppendFrame => Self {
                append_frame: 1,
                flush_commit: 0,
                commit_marker_synced: 0,
                commit_marker_sync: 0,
                publish_manifest: 0,
                deferred_commit_sync: 0,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::FlushCommit => Self {
                append_frame: 0,
                flush_commit: 1,
                commit_marker_synced: 0,
                commit_marker_sync: 0,
                publish_manifest: 0,
                deferred_commit_sync: 0,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::CommitMarkerSynced => Self {
                append_frame: 0,
                flush_commit: 0,
                commit_marker_synced: 1,
                commit_marker_sync: 0,
                publish_manifest: 0,
                deferred_commit_sync: 0,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::CommitMarkerSync => Self {
                append_frame: 0,
                flush_commit: 0,
                commit_marker_synced: 0,
                commit_marker_sync: 1,
                publish_manifest: 0,
                deferred_commit_sync: 0,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::PublishManifest => Self {
                append_frame: 0,
                flush_commit: 0,
                commit_marker_synced: 0,
                commit_marker_sync: 0,
                publish_manifest: 1,
                deferred_commit_sync: 0,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::DeferredCommitSync => Self {
                append_frame: 0,
                flush_commit: 0,
                commit_marker_synced: 0,
                commit_marker_sync: 0,
                publish_manifest: 0,
                deferred_commit_sync: 1,
                recovered_segment_sync: 0,
                skip: 0,
            },
            FilesystemWalFaultTarget::RecoveredSegmentSync => Self {
                append_frame: 0,
                flush_commit: 0,
                commit_marker_synced: 0,
                commit_marker_sync: 0,
                publish_manifest: 0,
                deferred_commit_sync: 0,
                recovered_segment_sync: 1,
                skip: 0,
            },
        }
    }

    fn should_fail(&mut self, target: FilesystemWalFaultTarget) -> bool {
        let remaining = match target {
            FilesystemWalFaultTarget::AppendFrame => &mut self.append_frame,
            FilesystemWalFaultTarget::FlushCommit => &mut self.flush_commit,
            FilesystemWalFaultTarget::CommitMarkerSynced => &mut self.commit_marker_synced,
            FilesystemWalFaultTarget::CommitMarkerSync => &mut self.commit_marker_sync,
            FilesystemWalFaultTarget::PublishManifest => &mut self.publish_manifest,
            FilesystemWalFaultTarget::DeferredCommitSync => &mut self.deferred_commit_sync,
            FilesystemWalFaultTarget::RecoveredSegmentSync => &mut self.recovered_segment_sync,
        };
        if *remaining == 0 {
            return false;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return false;
        }
        *remaining -= 1;
        true
    }
}

/// Local filesystem WAL store backed by segment files.
#[derive(Debug)]
pub struct FilesystemWalStore {
    /// The path the store was opened with, only to name it.
    root: PathBuf,
    log: Arc<LogDirectory>,
    segment_id: WalSegmentId,
    active_epoch: Option<WriterEpoch>,
    closed_epochs: Vec<WriterEpoch>,
    epoch_closures: BTreeMap<WriterEpochId, WriterEpochClosure>,
    writer_lock: Option<FilesystemWriterLease>,
    /// The lease is held and no writer epoch has been admitted under it yet.
    /// A store in this state may recover the log; it may not append.
    lease_awaits_epoch: bool,
    manifests: Vec<WalManifest>,
    sync_evidence: Vec<FilesystemSyncEvidence>,
    /// Transactions whose commit records are appended and not yet synced.
    deferred_commits: Vec<WalTransactionId>,
    /// Set when a sync of deferred commit records fails. A later sync cannot
    /// vouch for records an earlier sync failed to write, so the store then
    /// refuses to append, sync, rotate or close until it is reopened.
    deferred_commit_sync_failed: bool,
    /// Number of storage syncs that made commit records durable.
    #[cfg(any(test, feature = "host_test"))]
    commit_sync_count: u64,
    recovered_segment_sync_count: u64,
    #[cfg(any(test, feature = "host_test"))]
    fault_plan: FilesystemWalFaultPlan,
    /// Recovery scans run through this store, for [`Self::recovery_work`].
    recovery_scans: std::sync::atomic::AtomicU64,
    /// Frames those scans decoded.
    recovery_frames: std::sync::atomic::AtomicU64,
}

impl FilesystemWalStore {
    /// Opens a filesystem WAL store rooted at `root`.
    ///
    /// A missing segment is created only as the next one behind a log that
    /// recovery reads without a tail. Everything else is refused before
    /// anything is written.
    ///
    /// Segment creation fsyncs the containing directory. Frame appends are
    /// written to the active segment; commit flushing syncs the file and is the
    /// durable ACK boundary for strict filesystem mode.
    pub fn open(root: impl AsRef<Path>, segment_id: WalSegmentId) -> Result<Self, WalStoreError> {
        let root = root.as_ref().to_path_buf();
        let log = if let Some(log) = LogDirectory::open(&root)? {
            log
        } else {
            ensure_segment_follows(None, segment_id)?;
            fs::create_dir_all(&root)?;
            LogDirectory::open(&root)?
                .ok_or_else(|| WalStoreError::Io("the WAL directory is gone".to_owned()))?
        };
        let log = Arc::new(log);
        let writer_epoch_ledger = read_reconciled_writer_epoch_ledger(&log)?;
        let segment = canonical_segment_relative_path(segment_id);
        let mut sync_evidence = Vec::new();
        if !log.exists(&segment)? {
            ensure_segment_is_next(&log, segment_id)?;
            let creation_lease = acquire_writer_epoch_lock(&log)?;
            // Another store can have started the segment since.
            if !log.exists(&segment)? {
                ensure_segment_is_next(&log, segment_id)?;
                start_segment(&creation_lease, segment_id, &mut sync_evidence)?;
            }
        }
        Ok(Self {
            root,
            log,
            segment_id,
            active_epoch: writer_epoch_ledger.active_epoch,
            closed_epochs: writer_epoch_ledger.closed_epochs,
            epoch_closures: writer_epoch_ledger.epoch_closures,
            writer_lock: None,
            lease_awaits_epoch: false,
            manifests: Vec::new(),
            sync_evidence,
            deferred_commits: Vec::new(),
            deferred_commit_sync_failed: false,
            #[cfg(any(test, feature = "host_test"))]
            commit_sync_count: 0,
            recovered_segment_sync_count: 0,
            #[cfg(any(test, feature = "host_test"))]
            fault_plan: FilesystemWalFaultPlan::default(),
            recovery_scans: std::sync::atomic::AtomicU64::new(0),
            recovery_frames: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Reads the committed transactions in this store's segments, counting the
    /// scan in [`Self::recovery_work`]. It changes nothing and needs no lease.
    /// [`HeldWriterLease::recover_writable`] also removes the tail.
    ///
    /// # Errors
    ///
    /// Returns a store error if the log is damaged, or lacks this store's
    /// segment.
    pub fn recover(&self) -> Result<RecoveryScanReport, WalRecoveryError> {
        self.recover_segments(None)
    }

    /// Reports what writable recoveries of this log cut off and kept, by file
    /// name. Nothing here was committed as far as the log shows, but a commit
    /// can have been lost: an operation named here may have been decided.
    ///
    /// The report is read from the log's `removed` directory now, so it covers
    /// earlier openings too. Nothing shows that somebody deleted a file there.
    ///
    /// # Errors
    ///
    /// Returns a store error if the directory cannot be listed. A file in it
    /// that cannot be read is in the report.
    pub fn removed_files(&self) -> Result<WalRemovedFiles, WalStoreError> {
        unfinished_pieces::read_removed_files(&self.log)
    }

    /// The writer lease this store holds, to recover the log writably with it.
    ///
    /// # Errors
    ///
    /// Returns [`WalStoreError::WriterEpochLeaseUnavailable`] if this store does
    /// not hold the lease, see [`Self::acquire_writer_lease`].
    pub fn held_writer_lease(&mut self) -> Result<HeldWriterLease<'_>, WalStoreError> {
        let store = &*self;
        let lease = store.writer_lease()?;
        Ok(HeldWriterLease { store, lease })
    }

    fn writer_lease(&self) -> Result<&FilesystemWriterLease, WalStoreError> {
        self.writer_lock
            .as_ref()
            .ok_or(WalStoreError::WriterEpochLeaseUnavailable)
    }

    fn recover_segments(
        &self,
        lease: Option<&FilesystemWriterLease>,
    ) -> Result<RecoveryScanReport, WalRecoveryError> {
        use std::sync::atomic::Ordering::Relaxed;
        self.recovery_scans.fetch_add(1, Relaxed);
        recover_filesystem_segments(
            &self.log,
            lease,
            Some(self.segment_id),
            &mut |frames| {
                self.recovery_frames.fetch_add(frames, Relaxed);
            },
            &mut |_| Ok(()),
        )
    }

    /// Returns the recovery scans this store has run and the frames they
    /// decoded.
    #[must_use]
    pub fn recovery_work(&self) -> FilesystemRecoveryWork {
        use std::sync::atomic::Ordering::Relaxed;
        FilesystemRecoveryWork {
            scans: self.recovery_scans.load(Relaxed),
            frames: self.recovery_frames.load(Relaxed),
        }
    }

    /// Opens a filesystem WAL store with an injected host-test fault plan.
    #[cfg(any(test, feature = "host_test"))]
    pub fn open_with_fault_plan_for_test(
        root: impl AsRef<Path>,
        segment_id: WalSegmentId,
        fault_plan: FilesystemWalFaultPlan,
    ) -> Result<Self, WalStoreError> {
        let mut store = Self::open(root, segment_id)?;
        store.fault_plan = fault_plan;
        Ok(store)
    }

    /// Replaces the host-test fault plan for this filesystem WAL store.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_fault_plan_for_test(&mut self, fault_plan: FilesystemWalFaultPlan) {
        self.fault_plan = fault_plan;
    }

    /// Returns the active segment path.
    #[must_use]
    pub fn segment_path(&self) -> PathBuf {
        canonical_segment_path(&self.root, self.segment_id)
    }

    /// Returns the active logical segment id.
    #[must_use]
    pub const fn active_segment_id(&self) -> WalSegmentId {
        self.segment_id
    }

    fn writer_epoch_ledger(&self) -> WriterEpochLedger {
        WriterEpochLedger {
            active_epoch: self.active_epoch.clone(),
            closed_epochs: self.closed_epochs.clone(),
            epoch_closures: self.epoch_closures.clone(),
        }
    }

    fn install_writer_epoch_ledger(&mut self, ledger: WriterEpochLedger) {
        self.active_epoch = ledger.active_epoch;
        self.closed_epochs = ledger.closed_epochs;
        self.epoch_closures = ledger.epoch_closures;
    }

    fn reload_writer_epoch_ledger(&mut self) -> Result<(), WalStoreError> {
        let ledger = read_reconciled_writer_epoch_ledger(&self.log)?;
        self.install_writer_epoch_ledger(ledger);
        Ok(())
    }

    /// Writes the ledger under the lease in `taken`, or the one this store
    /// holds already.
    fn persist_writer_epoch_ledger(
        &self,
        taken: Option<&FilesystemWriterLease>,
    ) -> Result<(), WalStoreError> {
        write_writer_epoch_ledger_atomic(
            taken.map_or_else(|| self.writer_lease(), Ok)?,
            self.active_epoch.as_ref(),
            &self.closed_epochs,
            &self.epoch_closures,
        )
    }

    fn retain_latest_closed_writer_epoch(&mut self) {
        if self.closed_epochs.len() <= WAL_WRITER_EPOCH_RETAINED_CLOSED_LIMIT {
            return;
        }
        let Some(latest) = self.closed_epochs.pop() else {
            return;
        };
        let latest_closure = self
            .epoch_closures
            .remove(&latest.epoch_id)
            .unwrap_or_default();
        self.closed_epochs.clear();
        self.epoch_closures.clear();
        self.epoch_closures.insert(latest.epoch_id, latest_closure);
        self.closed_epochs.push(latest);
    }

    fn ensure_writer_lock(&self) -> Result<(), WalStoreError> {
        if self.lease_awaits_epoch {
            return Err(WalStoreError::WriterEpochLeaseUnavailable);
        }
        self.writer_lease()?.ensure_exclusive()
    }

    /// Takes the writer lock of a log whose last segment is this store's.
    ///
    /// A record appended to an earlier segment would continue behind the
    /// start of the next one, and recovery takes such a log for a damaged
    /// one.
    fn lock_as_writer(&self) -> Result<FilesystemWriterLease, WalStoreError> {
        let writer_lock = acquire_writer_epoch_lock(&self.log)?;
        if let Some(last) = segment_paths(&self.log)?.last() {
            let last = parse_segment_id(last)?;
            if last > self.segment_id {
                return Err(WalStoreError::SegmentMismatch {
                    expected: last,
                    actual: self.segment_id,
                });
            }
        }
        Ok(writer_lock)
    }

    /// Acquires a fresh, durably linked writer epoch for a recovered host.
    ///
    /// The filesystem lease is acquired before the persisted epoch ledger is
    /// reread. An active epoch left by a terminated process is closed under
    /// that lease before the successor is derived and admitted. A concurrently
    /// live writer retains the lease and prevents takeover.
    /// Uncommitted or torn tails require writable recovery before takeover.
    /// An empty predecessor leaves its starting LSN unused.
    ///
    /// # Errors
    ///
    /// Returns [`WalStoreError::WriterEpochStartsBehindLogEnd`] if
    /// `minimum_started_at_lsn` lies behind the end of the log and the log had
    /// an epoch before. The ledger is unchanged then.
    pub fn acquire_fresh_writer_epoch(
        &mut self,
        minimum_started_at_lsn: Lsn,
    ) -> Result<WriterEpoch, WalStoreError> {
        if self.writer_lock.is_some() && !self.lease_awaits_epoch {
            return Err(WalStoreError::WriterEpochAlreadyActive);
        }
        if let Some(lease) = &self.writer_lock {
            lease.ensure_exclusive()?;
        }
        // A caller that took the lease first, to recover the log under it,
        // keeps that lease. Otherwise the lease is taken here.
        let writer_lock = if self.writer_lock.is_some() {
            None
        } else {
            Some(self.lock_as_writer()?)
        };
        self.reload_writer_epoch_ledger()?;
        // Make what the earlier writer left readable durable before it is
        // read as recovered history.
        self.sync_existing_segments()?;
        let recovery = self.recover().map_err(|error| match error {
            WalRecoveryError::Store(error) => error,
            WalRecoveryError::Validation(error) => WalStoreError::Validation(error),
            WalRecoveryError::Index(error) => WalStoreError::RecoveryIndex(error),
        })?;
        if !matches!(recovery.tail_posture, RecoveryTailPosture::Clean) {
            return Err(WalStoreError::SegmentHasUncommittedTail(self.segment_id));
        }

        // The start is judged before the predecessor is closed, so a refusal
        // leaves the ledger as it was.
        let newest = self
            .active_epoch
            .as_ref()
            .or_else(|| self.closed_epochs.last());
        let required_started_at_lsn = match newest {
            Some(epoch) => match self
                .epoch_closures
                .get(&epoch.epoch_id)
                .and_then(|closure| closure.final_lsn)
            {
                Some(final_lsn) => final_lsn
                    .checked_next()
                    .ok_or(WalStoreError::WriterEpochChainGap)?,
                None => epoch.started_at_lsn,
            },
            None => minimum_started_at_lsn,
        };
        let started_at_lsn = minimum_started_at_lsn.max(required_started_at_lsn);
        ensure_log_can_continue_at(&self.log, started_at_lsn)?;
        ensure_epoch_starts_in_log(
            newest.map(|epoch| epoch.epoch_id),
            started_at_lsn,
            recovery.last_committed_lsn(),
        )?;

        if self.active_epoch.is_some() {
            let previous_ledger = self.writer_epoch_ledger();
            let recovered_active_epoch = self
                .active_epoch
                .take()
                .ok_or(WalStoreError::NoActiveWriterEpoch)?;
            self.epoch_closures
                .entry(recovered_active_epoch.epoch_id)
                .or_default();
            self.closed_epochs.push(recovered_active_epoch);
            self.retain_latest_closed_writer_epoch();
            if let Err(error) = self.persist_writer_epoch_ledger(writer_lock.as_ref()) {
                self.install_writer_epoch_ledger(previous_ledger);
                return Err(error);
            }
        }

        let previous_epoch = self.closed_epochs.last();
        let previous_epoch_id = previous_epoch.map(|epoch| epoch.epoch_id);
        let previous_closure = previous_epoch
            .and_then(|epoch| self.epoch_closures.get(&epoch.epoch_id))
            .copied()
            .unwrap_or_default();
        let ordinal = u64::try_from(self.closed_epochs.len())
            .map_err(|_| WalStoreError::WriterEpochChainGap)?
            .checked_add(1)
            .ok_or(WalStoreError::WriterEpochChainGap)?;
        let previous_epoch_final_commit_digest = previous_closure.final_commit_digest;
        let epoch_id = WriterEpochId::from_hash(derive_filesystem_writer_epoch_evidence(
            "epoch",
            ordinal,
            started_at_lsn,
            previous_epoch_id,
            previous_epoch_final_commit_digest,
        ));
        let request = WriterEpochRequest {
            epoch_id,
            storage_fencing_token: derive_filesystem_writer_epoch_evidence(
                "fencing",
                ordinal,
                started_at_lsn,
                previous_epoch_id,
                previous_epoch_final_commit_digest,
            ),
            process_identity: derive_filesystem_writer_epoch_evidence(
                "process",
                ordinal,
                started_at_lsn,
                previous_epoch_id,
                previous_epoch_final_commit_digest,
            ),
            host_identity: derive_filesystem_writer_epoch_evidence(
                "host",
                ordinal,
                started_at_lsn,
                previous_epoch_id,
                previous_epoch_final_commit_digest,
            ),
            started_at_lsn,
            previous_epoch_id,
            previous_epoch_final_commit_digest,
            lease_or_lock_evidence: derive_filesystem_writer_epoch_evidence(
                "lease",
                ordinal,
                started_at_lsn,
                previous_epoch_id,
                previous_epoch_final_commit_digest,
            ),
        };
        let epoch = validate_writer_epoch_request(
            None,
            &self.closed_epochs,
            &self.epoch_closures,
            request,
        )?;
        let closed_ledger = self.writer_epoch_ledger();
        self.active_epoch = Some(epoch.clone());
        if let Err(error) = self.persist_writer_epoch_ledger(writer_lock.as_ref()) {
            self.install_writer_epoch_ledger(closed_ledger);
            return Err(error);
        }
        if let Some(writer_lock) = writer_lock {
            self.writer_lock = Some(writer_lock);
        }
        self.lease_awaits_epoch = false;
        Ok(epoch)
    }

    /// Takes the filesystem writer lease without admitting a writer epoch.
    ///
    /// Recovery that drops an uncommitted tail rewrites segment files. It is
    /// a write, so only the lease holder may run it. A host calls this before
    /// writable recovery and then admits its epoch with
    /// [`Self::acquire_fresh_writer_epoch`], which keeps the lease taken here.
    /// Until an epoch is admitted the store refuses to append.
    ///
    /// # Errors
    ///
    /// Returns [`WalStoreError::WriterEpochLeaseUnavailable`] when another
    /// writer holds the lease. Nothing in the log directory is modified or
    /// synced in that case. Returns a store error if the existing segments
    /// cannot be synced once the lease is held; the lease is released, so a
    /// retry syncs again.
    pub fn acquire_writer_lease(&mut self) -> Result<(), WalStoreError> {
        if self.writer_lock.is_some() {
            return Ok(());
        }
        let writer_lock = self.lock_as_writer()?;
        self.writer_lock = Some(writer_lock);
        self.lease_awaits_epoch = true;
        // An earlier writer may have stopped, or failed a sync, after
        // writing records. Make them durable before recovery reads them as
        // history. This is a change to the log, so it happens under the
        // lease and never for a contender that was refused.
        let prepared = self
            .reload_writer_epoch_ledger()
            .and_then(|()| self.sync_existing_segments());
        if let Err(error) = prepared {
            // The lease is only useful with a synced log behind it. Give it
            // up, so a later call takes it again and repeats the sync
            // instead of reporting a lease whose log was never synced.
            self.writer_lock = None;
            self.lease_awaits_epoch = false;
            return Err(error);
        }
        Ok(())
    }

    /// Whether this store holds the filesystem writer lease.
    #[must_use]
    pub fn holds_writer_lease(&self) -> bool {
        self.writer_lock.is_some()
    }

    /// Returns the path this store was opened with.
    ///
    /// The store stays with the directory that path led to then, also when the
    /// path leads somewhere else now.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns strict filesystem sync evidence observed by this store.
    #[must_use]
    pub fn sync_evidence(&self) -> &[FilesystemSyncEvidence] {
        &self.sync_evidence
    }

    /// Appends and flushes a committed transaction.
    pub fn append_transaction(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<(), WalStoreError> {
        self.append_transaction_with_commit_sync(transaction, true)
    }

    /// Appends a transaction without syncing its commit record.
    ///
    /// The transaction is not durable until [`Self::sync_deferred_commits`]
    /// or a later synced commit on the same segment succeeds. The caller must
    /// not report it as durable before then.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::append_transaction`].
    pub fn append_transaction_deferring_commit_sync(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<(), WalStoreError> {
        self.append_transaction_with_commit_sync(transaction, false)
    }

    fn append_transaction_with_commit_sync(
        &mut self,
        transaction: WalCommittedTransaction,
        sync_now: bool,
    ) -> Result<(), WalStoreError> {
        self.ensure_deferred_commit_sync_has_not_failed()?;
        transaction.validate()?;
        let admission_kernel_capability = transaction.admission_kernel_capability;
        let external_action_coordinator_capability =
            transaction.external_action_coordinator_capability;
        let epoch_id = transaction.commit.writer_epoch;
        for frame in transaction.frames {
            self.append_frame(epoch_id, frame)?;
        }
        self.flush_commit_with_capabilities(
            epoch_id,
            transaction.commit,
            admission_kernel_capability,
            external_action_coordinator_capability,
            sync_now,
        )
    }

    fn flush_commit_with_capabilities(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        admission_kernel_capability: Option<AdmissionKernelCapability>,
        external_action_coordinator_capability: Option<ExternalActionCoordinatorCapability>,
        sync_now: bool,
    ) -> Result<(), WalStoreError> {
        self.ensure_deferred_commit_sync_has_not_failed()?;
        self.ensure_writer_lock()?;
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id || commit.writer_epoch != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        validate_admission_kernel_capability(commit.transaction_kind, admission_kernel_capability)?;
        validate_external_action_coordinator_capability(
            commit.transaction_kind,
            external_action_coordinator_capability,
        )?;
        #[cfg(any(test, feature = "host_test"))]
        let injected = self
            .fault_plan
            .should_fail(FilesystemWalFaultTarget::FlushCommit);
        #[cfg(not(any(test, feature = "host_test")))]
        let injected = false;
        let transaction_id = commit.transaction_id;
        #[cfg(any(test, feature = "host_test"))]
        let sync_injected = !injected
            && sync_now
            && self
                .fault_plan
                .should_fail(FilesystemWalFaultTarget::CommitMarkerSync);
        #[cfg(not(any(test, feature = "host_test")))]
        let sync_injected = false;
        let flushed = if injected {
            Err(WalStoreError::Io(
                "injected filesystem WAL flush_commit failure".to_owned(),
            ))
        } else if sync_injected {
            // The marker reaches the file; only its sync fails.
            append_segment_record(
                &self.log,
                self.segment_id,
                DiskWalRecord::Commit(&commit),
                false,
            )
            .and_then(|()| {
                Err(WalStoreError::Io(
                    "injected filesystem WAL commit_marker_sync failure".to_owned(),
                ))
            })
        } else {
            append_segment_record(
                &self.log,
                self.segment_id,
                DiskWalRecord::Commit(&commit),
                sync_now,
            )
            .and_then(|()| {
                if sync_now {
                    self.ensure_still_exclusive_after_sync()
                } else {
                    Ok(())
                }
            })
        };
        if let Err(error) = flushed {
            // Any failure while the marker is written or synced can leave it
            // readable without being durable. A readable record is not a
            // durable one: nothing may read this log as committed history
            // until the store is reopened. The flush-commit fault fails
            // before anything is written, so it leaves no such marker; it
            // still fails closed when deferred records were waiting for this
            // commit's sync, because that sync will now never cover them.
            if !injected || (sync_now && !self.deferred_commits.is_empty()) {
                self.deferred_commit_sync_failed = true;
                self.deferred_commits.clear();
            }
            return Err(error);
        }
        self.epoch_closures.insert(
            epoch_id,
            WriterEpochClosure {
                final_lsn: Some(commit.last_lsn),
                final_commit_digest: Some(commit.commit_digest),
            },
        );
        self.deferred_commits.push(transaction_id);
        if sync_now {
            // One sync of the segment file covers this commit record and any
            // earlier record that was appended without its own sync.
            self.record_commit_records_synced();
        }
        // The marker-synced fault models a failure after this commit's own
        // sync. A deferred commit has no sync of its own to fail after.
        #[cfg(any(test, feature = "host_test"))]
        if sync_now
            && self
                .fault_plan
                .should_fail(FilesystemWalFaultTarget::CommitMarkerSynced)
        {
            return Err(WalStoreError::Io(
                "injected filesystem WAL commit_marker_synced failure".to_owned(),
            ));
        }
        Ok(())
    }

    fn record_commit_records_synced(&mut self) {
        #[cfg(any(test, feature = "host_test"))]
        {
            self.commit_sync_count += 1;
        }
        for transaction_id in self.deferred_commits.drain(..) {
            self.sync_evidence.push(FilesystemSyncEvidence::transaction(
                FilesystemSyncBoundary::CommitFileSynced,
                transaction_id,
            ));
        }
    }

    /// Makes every commit record that was appended without its own sync
    /// durable with one storage sync.
    ///
    /// # Errors
    ///
    /// Returns a store error if the segment cannot be synced. Nothing appended
    /// without a sync may be reported as durable after such an error.
    ///
    /// If the sync fails, the deferred records are never evidenced as synced
    /// and the store refuses further writes until it is reopened.
    pub fn sync_deferred_commits(&mut self) -> Result<(), WalStoreError> {
        self.ensure_deferred_commit_sync_has_not_failed()?;
        if self.deferred_commits.is_empty() {
            return Ok(());
        }
        #[cfg(any(test, feature = "host_test"))]
        let injected = self
            .fault_plan
            .should_fail(FilesystemWalFaultTarget::DeferredCommitSync);
        #[cfg(not(any(test, feature = "host_test")))]
        let injected = false;
        let synced = if injected {
            Err(WalStoreError::Io(
                "injected filesystem WAL deferred_commit_sync failure".to_owned(),
            ))
        } else {
            self.sync_segment()
                .and_then(|()| self.ensure_still_exclusive_after_sync())
        };
        if let Err(error) = synced {
            self.deferred_commit_sync_failed = true;
            self.deferred_commits.clear();
            return Err(error);
        }
        self.record_commit_records_synced();
        Ok(())
    }

    /// Syncs every segment file under the store root, and the directories
    /// that name them.
    ///
    /// An earlier writer may have stopped, or failed a sync, after writing
    /// records. They are readable and not yet durable. Call this before
    /// reading an existing log as recovered history; taking the writer lock
    /// does it as well.
    ///
    /// # Errors
    ///
    /// Returns the storage error if a segment or its directory cannot be
    /// synced. The log must then not be treated as recovered.
    pub fn sync_existing_segments(&mut self) -> Result<(), WalStoreError> {
        #[cfg(any(test, feature = "host_test"))]
        if self
            .fault_plan
            .should_fail(FilesystemWalFaultTarget::RecoveredSegmentSync)
        {
            return Err(WalStoreError::Io(
                "injected filesystem WAL recovered_segment_sync failure".to_owned(),
            ));
        }
        let mut synced = 0_u64;
        for directory in SEGMENT_DIRECTORIES {
            let mut paths = self.log.entries(Path::new(directory))?;
            paths.retain(|path| is_segment_path(path));
            if paths.is_empty() {
                continue;
            }
            paths.sort();
            for path in paths {
                self.log.append(&path)?.sync_all()?;
                synced += 1;
            }
            self.log.sync(Path::new(directory))?;
        }
        self.recovered_segment_sync_count += synced;
        Ok(())
    }

    /// Returns how many existing segment files this store synced when it took
    /// over the log.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn recovered_segment_sync_count_for_test(&self) -> u64 {
        self.recovered_segment_sync_count
    }

    /// The last step before a commit is acknowledged.
    ///
    /// Another writer that took a lease of its own beside this one replaced
    /// the lock file before it judged the log. If the lock file is still in
    /// place now, whoever judges the log from here on finds the commit in it.
    fn ensure_still_exclusive_after_sync(&self) -> Result<(), WalStoreError> {
        self.writer_lease()?.ensure_exclusive()
    }

    fn sync_segment(&self) -> Result<(), WalStoreError> {
        self.log
            .append(&canonical_segment_relative_path(self.segment_id))?
            .sync_all()?;
        Ok(())
    }

    /// Whether a commit record was written and its storage sync failed.
    ///
    /// After that, the log can hold a readable commit record that is not
    /// durable. The store refuses further writes, and a caller must not
    /// reconcile itself from the log; only reopening the store recovers.
    #[must_use]
    pub const fn commit_sync_failed(&self) -> bool {
        self.deferred_commit_sync_failed
    }

    fn ensure_deferred_commit_sync_has_not_failed(&self) -> Result<(), WalStoreError> {
        if self.deferred_commit_sync_failed {
            return Err(WalStoreError::Io(
                "a commit record sync failed; reopen the WAL store".to_owned(),
            ));
        }
        Ok(())
    }

    /// Returns how many storage syncs have made commit records durable.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn commit_sync_count_for_test(&self) -> u64 {
        self.commit_sync_count
    }

    /// Appends an uncommitted frame to simulate a torn transaction tail.
    pub fn append_uncommitted_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: WalFrame,
    ) -> Result<(), WalStoreError> {
        self.append_frame(epoch_id, frame)
    }

    /// Seals the active segment and starts the next canonical segment.
    pub fn rotate_segment(
        &mut self,
        epoch_id: WriterEpochId,
    ) -> Result<WalSegmentSeal, WalStoreError> {
        self.ensure_writer_lock()?;
        // A sealed segment must not hold a commit record that was never synced.
        self.sync_deferred_commits()?;
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        let current_segment_id = self.segment_id;
        ensure_segment_has_no_uncommitted_tail(&self.log, current_segment_id)?;
        let seal = self.seal_segment(epoch_id, current_segment_id)?;
        let next_segment_id = next_segment_id(Some(current_segment_id))
            .map_err(|_| WalStoreError::SegmentIdOverflow)?;
        if self
            .log
            .exists(&canonical_segment_relative_path(next_segment_id))?
        {
            return Err(WalStoreError::DuplicateSegment(next_segment_id));
        }
        let lease = self
            .writer_lock
            .as_ref()
            .ok_or(WalStoreError::WriterEpochLeaseUnavailable)?;
        start_segment(lease, next_segment_id, &mut self.sync_evidence)?;
        self.segment_id = next_segment_id;
        Ok(seal)
    }
}

impl WalStorePort for FilesystemWalStore {
    fn acquire_writer_epoch(
        &mut self,
        request: WriterEpochRequest,
    ) -> Result<WriterEpoch, WalStoreError> {
        let writer_lock = if let Some(lease) = &self.writer_lock {
            lease.ensure_exclusive()?;
            None
        } else {
            Some(self.lock_as_writer()?)
        };
        if writer_lock.is_some() || self.lease_awaits_epoch {
            self.reload_writer_epoch_ledger()?;
            // An earlier writer may have stopped, or failed a sync, after
            // writing records. They are readable. Make them durable before
            // this writer treats the readable log as recovered history.
            self.sync_existing_segments()?;
        }
        let epoch = validate_writer_epoch_request(
            self.active_epoch.as_ref(),
            &self.closed_epochs,
            &self.epoch_closures,
            request,
        )?;
        ensure_epoch_starts_in_log(
            epoch.previous_epoch_id,
            epoch.started_at_lsn,
            last_committed_lsn(&read_filesystem_segments(&self.log)?.1),
        )?;
        self.active_epoch = Some(epoch.clone());
        if let Err(error) = self.persist_writer_epoch_ledger(writer_lock.as_ref()) {
            self.active_epoch = None;
            return Err(error);
        }
        if let Some(writer_lock) = writer_lock {
            self.writer_lock = Some(writer_lock);
        }
        self.lease_awaits_epoch = false;
        Ok(epoch)
    }

    fn append_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: WalFrame,
    ) -> Result<(), WalStoreError> {
        self.ensure_deferred_commit_sync_has_not_failed()?;
        self.ensure_writer_lock()?;
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id || frame.header.writer_epoch != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        if frame.header.segment_id != self.segment_id {
            return Err(WalStoreError::SegmentMismatch {
                expected: self.segment_id,
                actual: frame.header.segment_id,
            });
        }
        frame.validate_integrity()?;
        #[cfg(any(test, feature = "host_test"))]
        if self
            .fault_plan
            .should_fail(FilesystemWalFaultTarget::AppendFrame)
        {
            return Err(WalStoreError::Io(
                "injected filesystem WAL append_frame failure".to_owned(),
            ));
        }
        // Every later frame continues a log that is read as a whole. The
        // first one decides where the log starts.
        if self
            .log
            .length(&canonical_segment_relative_path(self.segment_id))?
            == 0
        {
            ensure_log_can_continue_at(&self.log, frame.header.lsn)?;
        }
        append_segment_record(
            &self.log,
            self.segment_id,
            DiskWalRecord::Frame(&frame),
            false,
        )
    }

    fn flush_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
    ) -> Result<(), WalStoreError> {
        self.flush_commit_with_capabilities(epoch_id, commit, None, None, true)
    }

    fn flush_external_action_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        capability: ExternalActionCoordinatorCapability,
    ) -> Result<(), WalStoreError> {
        self.flush_commit_with_capabilities(epoch_id, commit, None, Some(capability), true)
    }

    fn read_frames(&self) -> Vec<WalFrame> {
        match read_filesystem_segments(&self.log) {
            Ok((frames, _, _)) => frames,
            Err(_) => Vec::new(),
        }
    }

    fn read_commits(&self) -> Vec<WalTransactionCommit> {
        match read_filesystem_segments(&self.log) {
            Ok((_, commits, _)) => commits,
            Err(_) => Vec::new(),
        }
    }

    fn read_snapshot(&self) -> Result<WalStoreSnapshot, WalStoreError> {
        let (frames, commits, _) = read_filesystem_segments(&self.log)?;
        Ok(WalStoreSnapshot { frames, commits })
    }

    fn seal_segment(
        &mut self,
        epoch_id: WriterEpochId,
        segment_id: WalSegmentId,
    ) -> Result<WalSegmentSeal, WalStoreError> {
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        // A seal names committed transactions. It must not exist before
        // their commit records are durable.
        self.sync_deferred_commits()?;
        let frames =
            read_segment_file(&self.log, &canonical_segment_relative_path(segment_id))?.frames;
        let frame_refs = frames.iter().collect::<Vec<_>>();
        let seal = WalSegmentSeal {
            segment_id,
            sealed_lsn: frames.iter().map(|frame| frame.header.lsn).max(),
            segment_digest: segment_digest(segment_id, &frame_refs),
        };
        Ok(seal)
    }

    fn truncate_tail_after(&mut self, after_lsn: Lsn) -> Result<(), WalStoreError> {
        let lease = self.writer_lease()?;
        self.ensure_deferred_commit_sync_has_not_failed()?;
        if !self.deferred_commits.is_empty() {
            // Truncation could remove a record whose sync is still owed, and
            // a later sync would then evidence a record the log no longer
            // holds.
            return Err(WalStoreError::Io(
                "deferred commit records must be synced before truncation".to_owned(),
            ));
        }
        // Only the last segment can end in an uncommitted tail. A cut through
        // committed history could leave an earlier one with a frame that lost
        // its commit, and every later opening would refuse that log.
        let (_, commits, _) = read_filesystem_segments(&self.log)?;
        if commits.iter().any(|commit| commit.last_lsn > after_lsn) {
            return Err(WalStoreError::Io(
                "truncation removes only the uncommitted tail".to_owned(),
            ));
        }
        truncate_filesystem_segments(lease, Some(after_lsn), Some(self.segment_id), &mut |_| {
            Ok(())
        })
    }

    fn publish_manifest(
        &mut self,
        epoch_id: WriterEpochId,
        manifest: WalManifest,
    ) -> Result<(), WalStoreError> {
        self.ensure_writer_lock()?;
        let active_epoch = self
            .active_epoch
            .as_ref()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if active_epoch.epoch_id != epoch_id {
            return Err(WalStoreError::WriterEpochMismatch);
        }
        // A manifest names committed records. It must not become durable
        // before they are.
        self.sync_deferred_commits()?;
        #[cfg(any(test, feature = "host_test"))]
        if self
            .fault_plan
            .should_fail(FilesystemWalFaultTarget::PublishManifest)
        {
            return Err(WalStoreError::Io(
                "injected filesystem WAL publish_manifest failure".to_owned(),
            ));
        }
        write_manifest_atomic(self.writer_lease()?, &manifest)?;
        self.sync_evidence.push(FilesystemSyncEvidence::unscoped(
            FilesystemSyncBoundary::ManifestTempFileSynced,
        ));
        self.sync_evidence.push(FilesystemSyncEvidence::unscoped(
            FilesystemSyncBoundary::ManifestRenamedDirectorySynced,
        ));
        self.manifests.push(manifest);
        Ok(())
    }

    fn close_epoch(&mut self, epoch_id: WriterEpochId) -> Result<(), WalStoreError> {
        self.ensure_writer_lock()?;
        // An epoch must not close over a commit record that was never synced.
        self.sync_deferred_commits()?;
        let previous_ledger = self.writer_epoch_ledger();
        let epoch = self
            .active_epoch
            .take()
            .ok_or(WalStoreError::NoActiveWriterEpoch)?;
        if epoch.epoch_id != epoch_id {
            self.active_epoch = Some(epoch);
            return Err(WalStoreError::WriterEpochMismatch);
        }
        self.epoch_closures.entry(epoch_id).or_default();
        self.closed_epochs.push(epoch);
        self.retain_latest_closed_writer_epoch();
        if let Err(error) = self.persist_writer_epoch_ledger(None) {
            self.install_writer_epoch_ledger(previous_ledger);
            return Err(error);
        }
        self.writer_lock = None;
        Ok(())
    }
}

/// Recovery scans one [`FilesystemWalStore`] has run, and the frames they
/// decoded.
///
/// Failed scans count as scans; frames count after segment decoding succeeds.
/// These are diagnostic work counters, not retained evidence or admission
/// authority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilesystemRecoveryWork {
    /// Recovery scans started.
    pub scans: u64,
    /// WAL frames decoded by those scans.
    pub frames: u64,
}

/// Reads the committed transactions in the filesystem WAL segments at `root`.
///
/// It changes nothing and needs no lease.
/// [`FilesystemWriterLease::recover_writable`] also removes the tail.
///
/// This free function counts no work. [`FilesystemWalStore::recover`] runs the
/// same scan and counts it on the store.
///
/// # Errors
///
/// Returns a store error if the log is damaged.
pub fn recover_filesystem_store(
    root: impl AsRef<Path>,
) -> Result<RecoveryScanReport, WalRecoveryError> {
    let Some(log) = LogDirectory::open(root.as_ref()).map_err(WalStoreError::from)? else {
        return recover_from_frames_and_commits(&[], &[], RecoveryAccessMode::ReadOnly);
    };
    recover_filesystem_segments(&log, None, None, &mut |_| {}, &mut |_| Ok(()))
}

/// The exclusive writer lease of one filesystem WAL, held until it is dropped.
///
/// The frames of a save that is under way look like the tail of a stopped
/// writer. Only this lease tells the two apart, so writable recovery exists
/// only as a method of a lease that is held.
///
/// The lease keeps the directory of the log open and works in that directory.
/// It stays with the log it locked when a path to it changes its meaning.
#[derive(Debug)]
pub struct FilesystemWriterLease {
    log: Arc<LogDirectory>,
    file: File,
    /// The directory in which this lease prepares what it puts in place. The
    /// next lease removes it, and then nothing can be made in it any more.
    scratch: LogDirectory,
}

impl FilesystemWriterLease {
    /// Takes the lease of the log at `root`, for a caller that opens no store.
    ///
    /// The log is read first, so a damaged one is refused before the lock file
    /// is made. Nothing is concluded from that reading.
    ///
    /// # Errors
    ///
    /// Returns a store error if the log is damaged or `root` does not exist,
    /// and [`WalStoreError::WriterEpochLeaseUnavailable`] while another writer
    /// holds the lease.
    pub fn acquire(root: impl AsRef<Path>) -> Result<Self, WalRecoveryError> {
        let log = LogDirectory::open(root.as_ref())
            .map_err(WalStoreError::from)?
            .ok_or_else(|| WalStoreError::Io("there is no WAL directory".to_owned()))?;
        read_log(&log)?;
        Ok(acquire_writer_epoch_lock(&Arc::new(log))?)
    }

    /// Refuses when another writer can hold a lease of its own, or held one
    /// since: the name of the lock file does not lead to the locked file any
    /// more, or the scratch directory is not the one of this lease. The second
    /// one stays so when the lock file is put back.
    fn ensure_exclusive(&self) -> Result<(), WalStoreError> {
        if self.log.leads_to(Path::new(WAL_LOCK_FILE), &self.file)?
            && self
                .log
                .leads_to_directory(Path::new(WAL_LEASE_SCRATCH_DIR), &self.scratch)?
        {
            Ok(())
        } else {
            Err(WalStoreError::WriterEpochLeaseUnavailable)
        }
    }

    /// Writes and syncs a scratch file of this lease. It fails when a later
    /// lease was taken.
    fn write_scratch(&self, name: &OsStr, bytes: &[u8]) -> Result<(), WalStoreError> {
        let written = self
            .scratch
            .create_or_replace(Path::new(name))
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            });
        self.or_taken_over(written)
    }

    /// Puts the scratch file `name` in the place of `path` in one step. It
    /// fails when a later lease was taken, at whatever moment.
    fn publish_scratch(&self, name: &OsStr, path: &Path) -> Result<(), WalStoreError> {
        let published = self.scratch.rename_to(Path::new(name), &self.log, path);
        self.or_taken_over(published)
    }

    /// Moves `path` into the scratch directory and removes it there. It fails
    /// when a later lease was taken, and `path` then stays.
    fn take_away(&self, name: &OsStr, path: &Path) -> Result<(), WalStoreError> {
        let taken = self.log.rename_to(path, &self.scratch, Path::new(name));
        self.or_taken_over(taken)
    }

    /// Answers a failure in the scratch directory with the loss of the lease,
    /// if that is the reason.
    fn or_taken_over(&self, result: std::io::Result<()>) -> Result<(), WalStoreError> {
        result.or_else(|error| {
            self.ensure_exclusive()?;
            Err(error.into())
        })
    }

    /// Recovers the committed transactions of the log this lease covers, and
    /// removes the tail behind them. The bytes it removes are kept beside the
    /// segments.
    ///
    /// # Errors
    ///
    /// Returns a store error if the log is damaged or cannot be written.
    pub fn recover_writable(&mut self) -> Result<RecoveryScanReport, WalRecoveryError> {
        self.recover_with_steps(&mut |_| Ok(()))
    }

    fn recover_with_steps(
        &self,
        on_step: &mut dyn FnMut(TruncationStep) -> Result<(), WalStoreError>,
    ) -> Result<RecoveryScanReport, WalRecoveryError> {
        recover_filesystem_segments(&self.log, Some(self), None, &mut |_| {}, on_step)
    }

    /// [`Self::recover_writable`], calling `at_step` at each point where
    /// another writer could get between two of its steps. The argument says
    /// whether the lease was checked just before, for a change to a segment.
    #[cfg(test)]
    pub(crate) fn recover_writable_with_steps_for_test(
        &self,
        at_step: &mut dyn FnMut(bool),
    ) -> Result<RecoveryScanReport, WalRecoveryError> {
        self.recover_with_steps(&mut |step| {
            at_step(step == TruncationStep::LeaseChecked);
            Ok(())
        })
    }
}

impl Drop for FilesystemWriterLease {
    fn drop(&mut self) {
        // A concurrent fork can retain the open file description until exec.
        // Best-effort explicit release must precede closing this descriptor.
        let _ = self.file.unlock();
    }
}

/// The writer lease that a [`FilesystemWalStore`] holds.
#[derive(Debug)]
pub struct HeldWriterLease<'store> {
    store: &'store FilesystemWalStore,
    lease: &'store FilesystemWriterLease,
}

impl HeldWriterLease<'_> {
    /// Recovers like [`FilesystemWalStore::recover`], and removes the tail. The
    /// store's own segment stays, also when nothing is left in it.
    ///
    /// # Errors
    ///
    /// Returns a store error if the log is damaged or cannot be written.
    pub fn recover_writable(&mut self) -> Result<RecoveryScanReport, WalRecoveryError> {
        self.store.recover_segments(Some(self.lease))
    }
}

/// Scans `log`, reporting the number of decoded frames through `decoded`
/// once segment decoding succeeds.
///
/// With a `lease` the recovery is writable: it removes the tail it finds.
/// Without one it only reads. `active` is the segment of the store that asks,
/// if one does: a truncation can empty it, and does not remove it.
fn recover_filesystem_segments(
    log: &LogDirectory,
    lease: Option<&FilesystemWriterLease>,
    active: Option<WalSegmentId>,
    decoded: &mut dyn FnMut(u64),
    on_step: &mut dyn FnMut(TruncationStep) -> Result<(), WalStoreError>,
) -> Result<RecoveryScanReport, WalRecoveryError> {
    let mode = if lease.is_some() {
        RecoveryAccessMode::Writable
    } else {
        RecoveryAccessMode::ReadOnly
    };
    let LogScan {
        frames,
        commits,
        torn_tail,
        ..
    } = read_log_in_steps(log, active, || ())?;
    decoded(frames.len() as u64);
    let mut report = recover_from_frames_and_commits(&frames, &commits, mode)?;
    if torn_tail && matches!(report.tail_posture, RecoveryTailPosture::Clean) {
        report.tail_posture = match mode {
            RecoveryAccessMode::Writable => {
                if let Some(lsn) = report.last_committed_lsn() {
                    RecoveryTailPosture::TruncatedAfter(lsn)
                } else {
                    RecoveryTailPosture::TruncatedAll
                }
            }
            RecoveryAccessMode::ReadOnly => {
                if let Some(lsn) = report.last_committed_lsn() {
                    RecoveryTailPosture::WouldTruncateAfter(lsn)
                } else {
                    RecoveryTailPosture::WouldTruncateAll
                }
            }
        };
    }
    match (lease, report.tail_posture) {
        (Some(lease), RecoveryTailPosture::TruncatedAfter(lsn)) => {
            truncate_filesystem_segments(lease, Some(lsn), active, on_step)?;
        }
        (Some(lease), RecoveryTailPosture::TruncatedAll) => {
            truncate_filesystem_segments(lease, None, active, on_step)?;
        }
        _ => {}
    }
    Ok(report)
}

/// Recovers committed transactions from embedded bytes for one WAL segment.
///
/// This validates the same disk record checksums, frame integrity, transaction
/// commit chain, and read-only tail posture used by filesystem WAL recovery,
/// but it does not require access to the original filesystem root.
pub fn recover_wal_segment_bytes(
    segment_id: WalSegmentId,
    bytes: &[u8],
    mode: RecoveryAccessMode,
) -> Result<WalSegmentBytesRecovery, WalRecoveryError> {
    let scan = scan_segment(segment_id, bytes)?;
    // Whether the log has a later segment is not known here.
    scan.check_place(segment_id, true)?;
    let torn_tail = scan.torn_at.is_some();
    let SegmentScan {
        frames, commits, ..
    } = scan;
    let frame_refs = frames.iter().collect::<Vec<_>>();
    let segment_digest = segment_digest(segment_id, &frame_refs);
    let mut report = recover_from_frames_and_commits(&frames, &commits, mode)?;
    if torn_tail && matches!(report.tail_posture, RecoveryTailPosture::Clean) {
        report.tail_posture = match mode {
            RecoveryAccessMode::Writable => report.last_committed_lsn().map_or(
                RecoveryTailPosture::TruncatedAll,
                RecoveryTailPosture::TruncatedAfter,
            ),
            RecoveryAccessMode::ReadOnly => report.last_committed_lsn().map_or(
                RecoveryTailPosture::WouldTruncateAll,
                RecoveryTailPosture::WouldTruncateAfter,
            ),
        };
    }
    Ok(WalSegmentBytesRecovery {
        segment_id,
        segment_digest,
        report,
    })
}

/// Runs a read-only WAL doctor over filesystem WAL segments.
pub fn doctor_filesystem_store(
    root: impl AsRef<Path>,
) -> Result<WalDoctorReport, WalRecoveryError> {
    let report = match recover_filesystem_store(root) {
        Ok(report) => report,
        Err(_) => return Ok(obstructed_doctor_report()),
    };
    Ok(doctor_report_from_scan(report, 0, [0; 32], [0; 32]))
}

/// Reads the published filesystem WAL manifest, if present.
pub fn read_filesystem_manifest(
    root: impl AsRef<Path>,
) -> Result<Option<WalManifest>, WalStoreError> {
    match LogDirectory::open(root.as_ref())? {
        Some(log) => read_manifest(&log),
        None => Ok(None),
    }
}

fn read_manifest(log: &LogDirectory) -> Result<Option<WalManifest>, WalStoreError> {
    let path = Path::new(WAL_MANIFEST_FILE);
    if !log.exists(path)? {
        return Ok(None);
    }
    decode_manifest(&log.read(path)?)
        .map(Some)
        .map_err(WalStoreError::Decode)
}

/// Validates the published filesystem WAL manifest against segment contents.
pub fn validate_filesystem_manifest(
    root: impl AsRef<Path>,
) -> Result<WalManifestValidationReport, WalStoreError> {
    let log = LogDirectory::open(root.as_ref())?.ok_or(WalStoreError::MissingManifest)?;
    let manifest = read_manifest(&log)?.ok_or(WalStoreError::MissingManifest)?;
    let segment_count = len_u64(segment_paths(&log)?.len());
    let LogScan {
        frames,
        commits,
        torn_tail,
        ..
    } = read_log(&log)?;
    if torn_tail {
        return Err(WalStoreError::ManifestCannotValidateUncommittedTail);
    }
    let last_committed_lsn = last_committed_lsn(&commits);
    if frames
        .iter()
        .any(|frame| last_committed_lsn.is_none_or(|lsn| frame.header.lsn > lsn))
    {
        return Err(WalStoreError::ManifestCannotValidateUncommittedTail);
    }
    let last_commit_digest = commits.last().map(|commit| commit.commit_digest);
    if manifest.sealed_segment_count != segment_count {
        return Err(WalStoreError::ManifestSegmentCountMismatch {
            expected: segment_count,
            actual: manifest.sealed_segment_count,
        });
    }
    if manifest.last_committed_lsn != last_committed_lsn {
        return Err(WalStoreError::ManifestLastCommittedLsnMismatch {
            expected: last_committed_lsn,
            actual: manifest.last_committed_lsn,
        });
    }
    if manifest.last_commit_digest != last_commit_digest {
        return Err(WalStoreError::ManifestLastCommitDigestMismatch {
            expected: last_commit_digest,
            actual: manifest.last_commit_digest,
        });
    }
    Ok(WalManifestValidationReport {
        manifest,
        segment_count,
        last_committed_lsn,
        last_commit_digest,
    })
}

fn segment_evidence_at(root: &Path) -> Result<Vec<WalRecoverySegmentEvidence>, WalStoreError> {
    let log = LogDirectory::open(root)?.ok_or(WalStoreError::MissingManifest)?;
    filesystem_wal_recovery_segment_evidence(&log)
}

fn filesystem_wal_recovery_segment_evidence(
    log: &LogDirectory,
) -> Result<Vec<WalRecoverySegmentEvidence>, WalStoreError> {
    let mut evidence = Vec::new();
    for path in segment_paths(log)? {
        let segment_id = parse_segment_id(&path)?;
        let SegmentScan {
            frames, torn_at, ..
        } = read_segment_file(log, &path)?;
        if torn_at.is_some() {
            return Err(WalStoreError::ManifestCannotValidateUncommittedTail);
        }
        let frame_refs = frames.iter().collect::<Vec<_>>();
        let storage_locator = WalSegmentStorageLocator::RelativePath(path);
        evidence.push(WalRecoverySegmentEvidence {
            segment_id,
            segment_digest: segment_digest(segment_id, &frame_refs),
            seal_posture: WalSegmentSealPosture::Sealed {
                sealed_lsn: frames.iter().map(|frame| frame.header.lsn).max(),
            },
            storage_locator: Some(storage_locator),
        });
    }
    Ok(evidence)
}

/// Object-store read-after-write posture required by strict object storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectStoreReadAfterWritePosture {
    /// The adapter proves read-after-write behavior for committed manifests.
    Verified,
    /// The adapter cannot prove read-after-write behavior.
    Unverified,
}

/// Capability evidence for a strict object-store WAL adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectStoreWalCapabilities {
    /// Content-addressed object writes are used for segment/checkpoint bodies.
    pub content_addressed_object_write: bool,
    /// Object version or ETag evidence is verified.
    pub verify_object_version: bool,
    /// Manifest publication is conditional/compare-and-swap.
    pub conditional_manifest_commit: bool,
    /// Read-after-write posture.
    pub read_after_write: ObjectStoreReadAfterWritePosture,
}

/// Object-store capability validation error.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ObjectStoreCapabilityError {
    /// Strict object stores must write content-addressed objects.
    #[error("strict object store requires content-addressed object writes")]
    MissingContentAddressedObjectWrite,
    /// Strict object stores must verify object version/ETag evidence.
    #[error("strict object store requires object version verification")]
    MissingObjectVersionVerification,
    /// Strict object stores must publish manifests conditionally.
    #[error("strict object store requires conditional manifest commit")]
    MissingConditionalManifestCommit,
    /// Strict object stores must prove read-after-write behavior.
    #[error("strict object store requires verified read-after-write posture")]
    MissingReadAfterWrite,
    /// Strict object stores must not overwrite manifests unconditionally.
    #[error("strict object store manifest commit must be conditional compare-and-swap")]
    UnconditionalManifestOverwrite,
}

#[cfg(any(test, feature = "host_test"))]
/// Validates strict object-store WAL adapter capabilities.
pub fn validate_strict_object_store_capabilities(
    capabilities: ObjectStoreWalCapabilities,
) -> Result<(), ObjectStoreCapabilityError> {
    if !capabilities.content_addressed_object_write {
        return Err(ObjectStoreCapabilityError::MissingContentAddressedObjectWrite);
    }
    if !capabilities.verify_object_version {
        return Err(ObjectStoreCapabilityError::MissingObjectVersionVerification);
    }
    if !capabilities.conditional_manifest_commit {
        return Err(ObjectStoreCapabilityError::MissingConditionalManifestCommit);
    }
    if capabilities.read_after_write != ObjectStoreReadAfterWritePosture::Verified {
        return Err(ObjectStoreCapabilityError::MissingReadAfterWrite);
    }
    Ok(())
}

/// Object-store manifest commit mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectStoreManifestCommitMode {
    /// Manifest publication uses compare-and-swap against an expected previous digest.
    ConditionalCompareAndSwap,
    /// Manifest publication overwrites without an expected previous digest.
    UnconditionalOverwrite,
}

/// Object-store manifest commit shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectStoreManifestCommitShape {
    /// Commit mode.
    pub mode: ObjectStoreManifestCommitMode,
    /// Expected previous manifest digest for compare-and-swap.
    pub expected_previous_manifest_digest: Option<Hash>,
    /// New manifest digest.
    pub new_manifest_digest: Hash,
}

#[cfg(any(test, feature = "host_test"))]
/// Validates the strict object-store manifest commit shape.
pub fn validate_strict_object_store_manifest_commit(
    shape: ObjectStoreManifestCommitShape,
) -> Result<(), ObjectStoreCapabilityError> {
    if shape.mode != ObjectStoreManifestCommitMode::ConditionalCompareAndSwap
        || shape.expected_previous_manifest_digest.is_none()
    {
        return Err(ObjectStoreCapabilityError::UnconditionalManifestOverwrite);
    }
    Ok(())
}

/// Side-effect materialization intent recorded after committed authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterializationIntentRecord {
    /// Stable effect id.
    pub effect_id: Hash,
    /// Expected external artifact digest.
    pub expected_artifact_digest: Hash,
    /// Materialization intent digest.
    pub materialization_intent_digest: Hash,
    /// Idempotency token for replay.
    pub idempotency_token: Hash,
    /// Target metadata digest.
    pub target_metadata_digest: Hash,
}

impl MaterializationIntentRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.effect_id);
        push_hash(&mut out, &self.expected_artifact_digest);
        push_hash(&mut out, &self.materialization_intent_digest);
        push_hash(&mut out, &self.idempotency_token);
        push_hash(&mut out, &self.target_metadata_digest);
        out
    }

    /// Decodes a deterministic materialization intent payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let effect_id = cursor.read_hash()?;
        let expected_artifact_digest = cursor.read_hash()?;
        let materialization_intent_digest = cursor.read_hash()?;
        let idempotency_token = cursor.read_hash()?;
        let target_metadata_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            effect_id,
            expected_artifact_digest,
            materialization_intent_digest,
            idempotency_token,
            target_metadata_digest,
        })
    }
}

/// Side-effect materialization observation recorded after external effect verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterializationObservationRecord {
    /// Stable effect id.
    pub effect_id: Hash,
    /// Observed external artifact digest.
    pub observed_artifact_digest: Hash,
    /// Observed metadata digest.
    pub observed_metadata_digest: Hash,
}

impl MaterializationObservationRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.effect_id);
        push_hash(&mut out, &self.observed_artifact_digest);
        push_hash(&mut out, &self.observed_metadata_digest);
        out
    }

    /// Decodes a deterministic materialization observation payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let effect_id = cursor.read_hash()?;
        let observed_artifact_digest = cursor.read_hash()?;
        let observed_metadata_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            effect_id,
            observed_artifact_digest,
            observed_metadata_digest,
        })
    }
}

/// Existing external artifact evidence used for idempotent outbox replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExistingMaterializedArtifact {
    /// Stable effect id.
    pub effect_id: Hash,
    /// Existing artifact digest.
    pub artifact_digest: Hash,
    /// Existing metadata digest.
    pub metadata_digest: Hash,
}

/// Materialization replay posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterializationReplayPosture {
    /// Effect is authorized but not observed.
    Pending,
    /// Effect has a committed observation.
    AlreadyObserved,
    /// External artifact already matches the authorized effect.
    ExistingArtifactMatches,
    /// External artifact exists but does not match authorization.
    Obstructed,
}

/// Typed materialization recovery posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterializationRecoveryPosture {
    /// Effect has a committed observation that matches authorization.
    AlreadyObserved {
        /// Observed artifact digest.
        observed_artifact_digest: Hash,
        /// Observed metadata digest.
        observed_metadata_digest: Hash,
    },
    /// External artifact already matches the authorized effect.
    ExistingArtifactMatches {
        /// Existing artifact digest.
        artifact_digest: Hash,
        /// Existing metadata digest.
        metadata_digest: Hash,
    },
    /// No committed observation or existing artifact evidence was available.
    MissingArtifact {
        /// Stable effect id.
        effect_id: Hash,
        /// Expected external artifact digest.
        expected_artifact_digest: Hash,
        /// Expected external metadata digest.
        expected_metadata_digest: Hash,
    },
    /// External artifact digest mismatched the authorized effect.
    ArtifactDigestMismatch {
        /// Expected external artifact digest.
        expected_artifact_digest: Hash,
        /// Actual external artifact digest.
        actual_artifact_digest: Hash,
    },
    /// External metadata digest mismatched the authorized effect.
    MetadataDigestMismatch {
        /// Expected external metadata digest.
        expected_metadata_digest: Hash,
        /// Actual external metadata digest.
        actual_metadata_digest: Hash,
    },
    /// External artifact and metadata digests both mismatched authorization.
    ArtifactAndMetadataDigestMismatch {
        /// Expected external artifact digest.
        expected_artifact_digest: Hash,
        /// Actual external artifact digest.
        actual_artifact_digest: Hash,
        /// Expected external metadata digest.
        expected_metadata_digest: Hash,
        /// Actual external metadata digest.
        actual_metadata_digest: Hash,
    },
    /// A committed observation conflicted with the authorized intent.
    ObservationDigestMismatch {
        /// Expected external artifact digest.
        expected_artifact_digest: Hash,
        /// Observed external artifact digest.
        observed_artifact_digest: Hash,
        /// Expected external metadata digest.
        expected_metadata_digest: Hash,
        /// Observed external metadata digest.
        observed_metadata_digest: Hash,
    },
    /// Retained material required to verify recovery was unavailable.
    RetainedMaterialUnavailable {
        /// Unavailable material digest.
        material_digest: Hash,
        /// Material kind.
        kind: RetainedMaterialKind,
        /// Recovery scope.
        scope: MissingMaterialScope,
        /// Evidence posture.
        posture: EvidenceMaterialPosture,
    },
}

impl MaterializationRecoveryPosture {
    /// Returns the coarse replay posture for compatibility with existing callers.
    #[must_use]
    pub const fn replay_posture(self) -> MaterializationReplayPosture {
        match self {
            Self::AlreadyObserved { .. } => MaterializationReplayPosture::AlreadyObserved,
            Self::ExistingArtifactMatches { .. } => {
                MaterializationReplayPosture::ExistingArtifactMatches
            }
            Self::MissingArtifact { .. } => MaterializationReplayPosture::Pending,
            Self::ArtifactDigestMismatch { .. }
            | Self::MetadataDigestMismatch { .. }
            | Self::ArtifactAndMetadataDigestMismatch { .. }
            | Self::ObservationDigestMismatch { .. }
            | Self::RetainedMaterialUnavailable { .. } => MaterializationReplayPosture::Obstructed,
        }
    }
}

/// Recovered materialization outbox entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterializationOutboxEntry {
    /// Intent record.
    pub intent: MaterializationIntentRecord,
    /// Observation record, if committed.
    pub observation: Option<MaterializationObservationRecord>,
    /// Replay posture.
    pub posture: MaterializationReplayPosture,
    /// Typed recovery posture.
    pub recovery_posture: MaterializationRecoveryPosture,
}

#[cfg(any(test, feature = "host_test"))]
/// Builds a side-effect outbox transaction.
pub fn build_materialization_outbox_transaction(
    mut builder: WalTransactionBuilder,
    intent: MaterializationIntentRecord,
    observation: Option<MaterializationObservationRecord>,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    builder.push_record(
        WalRecordKind::MaterializationIntentRecorded,
        intent.to_payload_bytes(),
    )?;
    if let Some(observation) = observation {
        builder.push_record(
            WalRecordKind::MaterializationEffectObserved,
            observation.to_payload_bytes(),
        )?;
    }
    builder.commit(affected_frontiers)
}

/// Recovers materialization outbox posture from committed WAL transactions.
pub fn recover_materialization_outbox(
    report: &RecoveryScanReport,
    existing_artifacts: &BTreeMap<Hash, ExistingMaterializedArtifact>,
) -> Result<BTreeMap<Hash, MaterializationOutboxEntry>, WalRecoveryIndexError> {
    recover_materialization_outbox_with_retained_material(
        report,
        existing_artifacts,
        &RecoveredRetentionIndex::default(),
        &BTreeSet::new(),
    )
}

/// Recovers materialization outbox posture with retained-material availability.
pub fn recover_materialization_outbox_with_retained_material(
    report: &RecoveryScanReport,
    existing_artifacts: &BTreeMap<Hash, ExistingMaterializedArtifact>,
    retention_index: &RecoveredRetentionIndex,
    available_material: &BTreeSet<Hash>,
) -> Result<BTreeMap<Hash, MaterializationOutboxEntry>, WalRecoveryIndexError> {
    let mut intents = BTreeMap::new();
    let mut observations = BTreeMap::new();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            match frame.header.record_kind {
                WalRecordKind::MaterializationIntentRecorded => {
                    let intent = MaterializationIntentRecord::from_payload_bytes(
                        &frame.payload.canonical_bytes,
                    )?;
                    intents.insert(intent.effect_id, intent);
                }
                WalRecordKind::MaterializationEffectObserved => {
                    let observation = MaterializationObservationRecord::from_payload_bytes(
                        &frame.payload.canonical_bytes,
                    )?;
                    observations.insert(observation.effect_id, observation);
                }
                _ => {}
            }
        }
    }
    let retained_obstructions: BTreeMap<_, _> =
        retained_material_obstructions(retention_index, available_material)
            .into_iter()
            .map(|obstruction| (obstruction.material_digest, obstruction))
            .collect();
    let mut outbox = BTreeMap::new();
    for (effect_id, intent) in intents {
        let observation = observations.get(&effect_id).copied();
        let recovery_posture = materialization_recovery_posture(
            intent,
            observation,
            existing_artifacts.get(&effect_id).copied(),
            retained_obstructions
                .get(&intent.expected_artifact_digest)
                .copied(),
        );
        let posture = recovery_posture.replay_posture();
        outbox.insert(
            effect_id,
            MaterializationOutboxEntry {
                intent,
                observation,
                posture,
                recovery_posture,
            },
        );
    }
    Ok(outbox)
}

fn materialization_recovery_posture(
    intent: MaterializationIntentRecord,
    observation: Option<MaterializationObservationRecord>,
    existing: Option<ExistingMaterializedArtifact>,
    retained_obstruction: Option<RetainedMaterialObstruction>,
) -> MaterializationRecoveryPosture {
    if let Some(observation) = observation {
        return if observation.observed_artifact_digest == intent.expected_artifact_digest
            && observation.observed_metadata_digest == intent.target_metadata_digest
        {
            MaterializationRecoveryPosture::AlreadyObserved {
                observed_artifact_digest: observation.observed_artifact_digest,
                observed_metadata_digest: observation.observed_metadata_digest,
            }
        } else {
            MaterializationRecoveryPosture::ObservationDigestMismatch {
                expected_artifact_digest: intent.expected_artifact_digest,
                observed_artifact_digest: observation.observed_artifact_digest,
                expected_metadata_digest: intent.target_metadata_digest,
                observed_metadata_digest: observation.observed_metadata_digest,
            }
        };
    }
    if let Some(obstruction) = retained_obstruction {
        return MaterializationRecoveryPosture::RetainedMaterialUnavailable {
            material_digest: obstruction.material_digest,
            kind: obstruction.kind,
            scope: obstruction.scope,
            posture: obstruction.posture,
        };
    }
    if let Some(existing) = existing {
        let artifact_matches = existing.artifact_digest == intent.expected_artifact_digest;
        let metadata_matches = existing.metadata_digest == intent.target_metadata_digest;
        return match (artifact_matches, metadata_matches) {
            (true, true) => MaterializationRecoveryPosture::ExistingArtifactMatches {
                artifact_digest: existing.artifact_digest,
                metadata_digest: existing.metadata_digest,
            },
            (false, true) => MaterializationRecoveryPosture::ArtifactDigestMismatch {
                expected_artifact_digest: intent.expected_artifact_digest,
                actual_artifact_digest: existing.artifact_digest,
            },
            (true, false) => MaterializationRecoveryPosture::MetadataDigestMismatch {
                expected_metadata_digest: intent.target_metadata_digest,
                actual_metadata_digest: existing.metadata_digest,
            },
            (false, false) => MaterializationRecoveryPosture::ArtifactAndMetadataDigestMismatch {
                expected_artifact_digest: intent.expected_artifact_digest,
                actual_artifact_digest: existing.artifact_digest,
                expected_metadata_digest: intent.target_metadata_digest,
                actual_metadata_digest: existing.metadata_digest,
            },
        };
    }
    MaterializationRecoveryPosture::MissingArtifact {
        effect_id: intent.effect_id,
        expected_artifact_digest: intent.expected_artifact_digest,
        expected_metadata_digest: intent.target_metadata_digest,
    }
}

/// Imported suffix admission outcome stored in topology recovery evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TopologyImportOutcomeKind {
    /// The import lowered to one derived result.
    Derived,
    /// The import retained lawful plurality.
    Plural,
    /// The import produced conflict residue.
    Conflict,
    /// The import was obstructed before admission completed.
    Obstruction,
}

impl TopologyImportOutcomeKind {
    fn code(self) -> u8 {
        match self {
            Self::Derived => 1,
            Self::Plural => 2,
            Self::Conflict => 3,
            Self::Obstruction => 4,
        }
    }

    fn from_code(code: u8) -> Result<Self, WalDecodeError> {
        match code {
            1 => Ok(Self::Derived),
            2 => Ok(Self::Plural),
            3 => Ok(Self::Conflict),
            4 => Ok(Self::Obstruction),
            _ => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "TopologyImportOutcomeKind",
                code,
            }),
        }
    }
}

/// WAL evidence that one strand fork intent was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrandForkRecord {
    /// Stable topology intent id.
    pub topology_intent_id: Hash,
    /// Forked strand identity.
    pub strand_id: StrandId,
    /// Source worldline the strand was forked from.
    pub source_worldline_id: WorldlineId,
    /// Last included source tick in the copied prefix.
    pub fork_tick: WorldlineTick,
    /// Source commit hash at `fork_tick`.
    pub source_commit_hash: Hash,
    /// Source boundary hash at `fork_tick`.
    pub source_boundary_hash: Hash,
    /// Child worldline created for the strand.
    pub child_worldline_id: WorldlineId,
    /// Writer heads created for the child worldline.
    pub writer_heads: Vec<WriterHeadKey>,
    /// Digest of the accepted retention-posture bundle.
    pub retention_posture_digest: Hash,
    /// Issuer or session evidence digest.
    pub issuer_evidence_digest: Hash,
    /// Optional idempotency key supplied with the fork intent.
    pub idempotency_key_digest: Option<Hash>,
}

impl StrandForkRecord {
    /// Returns a copy with writer heads in canonical `(worldline_id, head_id)` order.
    #[must_use]
    pub fn canonicalized(&self) -> Self {
        let mut record = self.clone();
        record.writer_heads = canonical_writer_heads(&record.writer_heads);
        record
    }

    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let writer_heads = canonical_writer_heads(&self.writer_heads);
        let mut out = Vec::new();
        push_hash(&mut out, &self.topology_intent_id);
        push_strand_id(&mut out, self.strand_id);
        push_worldline_id(&mut out, self.source_worldline_id);
        push_worldline_tick(&mut out, self.fork_tick);
        push_hash(&mut out, &self.source_commit_hash);
        push_hash(&mut out, &self.source_boundary_hash);
        push_worldline_id(&mut out, self.child_worldline_id);
        out.extend_from_slice(&len_u64(writer_heads.len()).to_le_bytes());
        for head in &writer_heads {
            push_writer_head_key(&mut out, *head);
        }
        push_hash(&mut out, &self.retention_posture_digest);
        push_hash(&mut out, &self.issuer_evidence_digest);
        push_optional_hash(&mut out, self.idempotency_key_digest);
        out
    }

    /// Decodes a deterministic strand fork payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let topology_intent_id = cursor.read_hash()?;
        let strand_id = cursor.read_strand_id()?;
        let source_worldline_id = cursor.read_worldline_id()?;
        let fork_tick = cursor.read_worldline_tick()?;
        let source_commit_hash = cursor.read_hash()?;
        let source_boundary_hash = cursor.read_hash()?;
        let child_worldline_id = cursor.read_worldline_id()?;
        let writer_count =
            usize::try_from(cursor.read_u64()?).map_err(|_| WalDecodeError::UnexpectedEof)?;
        let writer_bytes = writer_count
            .checked_mul(WRITER_HEAD_KEY_PAYLOAD_LEN)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        if writer_bytes > cursor.remaining_len() {
            return Err(WalDecodeError::UnexpectedEof);
        }
        let mut writer_heads = Vec::with_capacity(writer_count);
        for _ in 0..writer_count {
            writer_heads.push(cursor.read_writer_head_key()?);
        }
        let writer_heads = canonical_writer_heads(&writer_heads);
        let retention_posture_digest = cursor.read_hash()?;
        let issuer_evidence_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_optional_hash()?;
        cursor.finish()?;
        Ok(Self {
            topology_intent_id,
            strand_id,
            source_worldline_id,
            fork_tick,
            source_commit_hash,
            source_boundary_hash,
            child_worldline_id,
            writer_heads,
            retention_posture_digest,
            issuer_evidence_digest,
            idempotency_key_digest,
        })
    }
}

/// WAL evidence that one strand drop intent was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrandDropRecord {
    /// Stable topology intent id.
    pub topology_intent_id: Hash,
    /// Dropped strand identity.
    pub strand_id: StrandId,
    /// Child worldline removed from the live strand registry.
    pub child_worldline_id: WorldlineId,
    /// Final child-worldline tick at drop time.
    pub final_tick: WorldlineTick,
    /// Digest of the drop receipt returned after durable acceptance.
    pub drop_receipt_digest: Hash,
    /// Issuer or session evidence digest.
    pub issuer_evidence_digest: Hash,
    /// Optional idempotency key supplied with the drop intent.
    pub idempotency_key_digest: Option<Hash>,
}

impl StrandDropRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.topology_intent_id);
        push_strand_id(&mut out, self.strand_id);
        push_worldline_id(&mut out, self.child_worldline_id);
        push_worldline_tick(&mut out, self.final_tick);
        push_hash(&mut out, &self.drop_receipt_digest);
        push_hash(&mut out, &self.issuer_evidence_digest);
        push_optional_hash(&mut out, self.idempotency_key_digest);
        out
    }

    /// Decodes a deterministic strand drop payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let topology_intent_id = cursor.read_hash()?;
        let strand_id = cursor.read_strand_id()?;
        let child_worldline_id = cursor.read_worldline_id()?;
        let final_tick = cursor.read_worldline_tick()?;
        let drop_receipt_digest = cursor.read_hash()?;
        let issuer_evidence_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_optional_hash()?;
        cursor.finish()?;
        Ok(Self {
            topology_intent_id,
            strand_id,
            child_worldline_id,
            final_tick,
            drop_receipt_digest,
            issuer_evidence_digest,
            idempotency_key_digest,
        })
    }
}

/// WAL evidence that one braid lifecycle event was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopologyBraidEventRecord {
    /// Stable topology intent id.
    pub topology_intent_id: Hash,
    /// Braid whose event log accepted the event.
    pub braid_id: Hash,
    /// Sequence number in the durable braid event log.
    pub event_index: u64,
    /// Accepted braid event.
    pub event: BraidEvent,
    /// Folded braid status after accepting the event.
    pub status_after: BraidStatus,
    /// Digest of the accepted event payload.
    pub event_digest: Hash,
    /// Issuer or session evidence digest.
    pub issuer_evidence_digest: Hash,
    /// Optional idempotency key supplied with the braid event intent.
    pub idempotency_key_digest: Option<Hash>,
}

impl TopologyBraidEventRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.topology_intent_id);
        push_hash(&mut out, &self.braid_id);
        out.extend_from_slice(&self.event_index.to_le_bytes());
        push_braid_event(&mut out, &self.event);
        out.push(braid_status_code(self.status_after));
        push_hash(&mut out, &self.event_digest);
        push_hash(&mut out, &self.issuer_evidence_digest);
        push_optional_hash(&mut out, self.idempotency_key_digest);
        out
    }

    /// Decodes a deterministic braid event payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let topology_intent_id = cursor.read_hash()?;
        let braid_id = cursor.read_hash()?;
        let event_index = cursor.read_u64()?;
        let event = cursor.read_braid_event()?;
        let status_after = braid_status_from_code(cursor.read_u8()?)?;
        let event_digest = cursor.read_hash()?;
        let issuer_evidence_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_optional_hash()?;
        cursor.finish()?;
        Ok(Self {
            topology_intent_id,
            braid_id,
            event_index,
            event,
            status_after,
            event_digest,
            issuer_evidence_digest,
            idempotency_key_digest,
        })
    }
}

/// WAL evidence that a braid shell was retained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BraidShellRetentionRecord {
    /// Stable topology intent id.
    pub topology_intent_id: Hash,
    /// Braid associated with the shell.
    pub braid_id: Hash,
    /// Retained shell digest.
    pub shell_digest: Hash,
    /// Digest of retained shell material.
    pub material_digest: Hash,
    /// Digest of the shell coordinate or basis.
    pub basis_digest: Hash,
    /// Admission outcome family carried by the shell.
    pub outcome_kind: TopologyImportOutcomeKind,
    /// Retention posture digest for the shell material.
    pub retention_posture_digest: Hash,
    /// Witness digest binding the retained hologram.
    pub witness_digest: Hash,
    /// Optional idempotency key supplied with the retention intent.
    pub idempotency_key_digest: Option<Hash>,
}

impl BraidShellRetentionRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.topology_intent_id);
        push_hash(&mut out, &self.braid_id);
        push_hash(&mut out, &self.shell_digest);
        push_hash(&mut out, &self.material_digest);
        push_hash(&mut out, &self.basis_digest);
        out.push(self.outcome_kind.code());
        push_hash(&mut out, &self.retention_posture_digest);
        push_hash(&mut out, &self.witness_digest);
        push_optional_hash(&mut out, self.idempotency_key_digest);
        out
    }

    /// Decodes a deterministic retained braid-shell payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let topology_intent_id = cursor.read_hash()?;
        let braid_id = cursor.read_hash()?;
        let shell_digest = cursor.read_hash()?;
        let material_digest = cursor.read_hash()?;
        let basis_digest = cursor.read_hash()?;
        let outcome_kind = TopologyImportOutcomeKind::from_code(cursor.read_u8()?)?;
        let retention_posture_digest = cursor.read_hash()?;
        let witness_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_optional_hash()?;
        cursor.finish()?;
        Ok(Self {
            topology_intent_id,
            braid_id,
            shell_digest,
            material_digest,
            basis_digest,
            outcome_kind,
            retention_posture_digest,
            witness_digest,
            idempotency_key_digest,
        })
    }
}

/// WAL evidence that one remote suffix import intent was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuffixImportRecord {
    /// Stable import intent id.
    pub import_id: Hash,
    /// Digest naming the remote suffix family.
    pub remote_suffix_family_digest: Hash,
    /// Digest of remote authorship evidence.
    pub authorship_evidence_digest: Hash,
    /// Digest of comparable local/remote basis anchors.
    pub basis_anchor_digest: Hash,
    /// Digest of the transported causal suffix bundle.
    pub bundle_digest: Hash,
    /// Digest of the source suffix shell.
    pub source_shell_digest: Hash,
    /// Digest of the target basis used for judgment.
    pub target_basis_digest: Hash,
    /// Top-level import admission outcome.
    pub outcome_kind: TopologyImportOutcomeKind,
    /// Digest of the retained import shell or obstruction shell.
    pub import_shell_digest: Hash,
    /// Retention posture digest for import evidence.
    pub retention_posture_digest: Hash,
    /// Idempotency key for duplicate transport delivery.
    pub idempotency_key_digest: Hash,
}

impl SuffixImportRecord {
    /// Encodes the record as deterministic WAL payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_hash(&mut out, &self.import_id);
        push_hash(&mut out, &self.remote_suffix_family_digest);
        push_hash(&mut out, &self.authorship_evidence_digest);
        push_hash(&mut out, &self.basis_anchor_digest);
        push_hash(&mut out, &self.bundle_digest);
        push_hash(&mut out, &self.source_shell_digest);
        push_hash(&mut out, &self.target_basis_digest);
        out.push(self.outcome_kind.code());
        push_hash(&mut out, &self.import_shell_digest);
        push_hash(&mut out, &self.retention_posture_digest);
        push_hash(&mut out, &self.idempotency_key_digest);
        out
    }

    /// Decodes a deterministic suffix import payload.
    pub fn from_payload_bytes(bytes: &[u8]) -> Result<Self, WalDecodeError> {
        let mut cursor = WalPayloadCursor::new(bytes);
        let import_id = cursor.read_hash()?;
        let remote_suffix_family_digest = cursor.read_hash()?;
        let authorship_evidence_digest = cursor.read_hash()?;
        let basis_anchor_digest = cursor.read_hash()?;
        let bundle_digest = cursor.read_hash()?;
        let source_shell_digest = cursor.read_hash()?;
        let target_basis_digest = cursor.read_hash()?;
        let outcome_kind = TopologyImportOutcomeKind::from_code(cursor.read_u8()?)?;
        let import_shell_digest = cursor.read_hash()?;
        let retention_posture_digest = cursor.read_hash()?;
        let idempotency_key_digest = cursor.read_hash()?;
        cursor.finish()?;
        Ok(Self {
            import_id,
            remote_suffix_family_digest,
            authorship_evidence_digest,
            basis_anchor_digest,
            bundle_digest,
            source_shell_digest,
            target_basis_digest,
            outcome_kind,
            import_shell_digest,
            retention_posture_digest,
            idempotency_key_digest,
        })
    }
}

/// One topology evidence record carried by a topology-intent transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TopologyIntentRecord {
    /// Strand fork evidence.
    StrandFork(StrandForkRecord),
    /// Strand drop evidence.
    StrandDrop(StrandDropRecord),
    /// Braid event evidence.
    BraidEvent(TopologyBraidEventRecord),
    /// Braid shell retention evidence.
    BraidShell(BraidShellRetentionRecord),
    /// Replica suffix import evidence.
    SuffixImport(SuffixImportRecord),
}

impl TopologyIntentRecord {
    /// Returns the WAL record kind used by this topology evidence.
    #[must_use]
    pub const fn record_kind(&self) -> WalRecordKind {
        match self {
            Self::StrandFork(_) => WalRecordKind::TopologyStrandForkRecorded,
            Self::StrandDrop(_) => WalRecordKind::TopologyStrandDropRecorded,
            Self::BraidEvent(_) => WalRecordKind::TopologyBraidEventRecorded,
            Self::BraidShell(_) => WalRecordKind::TopologyBraidShellRetained,
            Self::SuffixImport(_) => WalRecordKind::TopologySuffixImportRecorded,
        }
    }

    /// Encodes this topology record to deterministic payload bytes.
    #[must_use]
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        match self {
            Self::StrandFork(record) => record.to_payload_bytes(),
            Self::StrandDrop(record) => record.to_payload_bytes(),
            Self::BraidEvent(record) => record.to_payload_bytes(),
            Self::BraidShell(record) => record.to_payload_bytes(),
            Self::SuffixImport(record) => record.to_payload_bytes(),
        }
    }
}

/// Recovered topology indexes rebuilt from committed WAL/WSC evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveredTopologyIndex {
    /// Accepted strand forks by strand id.
    pub strand_forks: BTreeMap<StrandId, StrandForkRecord>,
    /// Accepted strand drops by strand id.
    pub strand_drops: BTreeMap<StrandId, StrandDropRecord>,
    /// Child-worldline ancestry index.
    pub child_worldlines: BTreeMap<WorldlineId, StrandId>,
    /// Accepted braid event logs by braid id.
    pub braid_events: BTreeMap<Hash, Vec<TopologyBraidEventRecord>>,
    /// Retained braid-shell records by shell digest.
    pub braid_shells: BTreeMap<Hash, BraidShellRetentionRecord>,
    /// Suffix imports by explicit import id.
    pub suffix_imports: BTreeMap<Hash, SuffixImportRecord>,
    /// Suffix imports by transport idempotency key.
    pub suffix_imports_by_idempotency_key: BTreeMap<Hash, Hash>,
    /// Suffix imports by bundle digest.
    pub suffix_imports_by_bundle_digest: BTreeMap<Hash, Hash>,
}

impl RecoveredTopologyIndex {
    /// Builds topology indexes from recovered topology evidence.
    ///
    /// Duplicate identical evidence is idempotent. Duplicate identities with
    /// divergent material are recovery obstructions.
    pub fn from_topology_records<I>(records: I) -> Result<Self, WalRecoveryIndexError>
    where
        I: IntoIterator<Item = TopologyIntentRecord>,
    {
        let mut index = Self::default();
        let mut braid_event_maps: BTreeMap<Hash, BTreeMap<u64, TopologyBraidEventRecord>> =
            BTreeMap::new();

        for record in records {
            match record {
                TopologyIntentRecord::StrandFork(record) => {
                    let record = record.canonicalized();
                    if let Some(drop) = index.strand_drops.get(&record.strand_id) {
                        if drop.child_worldline_id != record.child_worldline_id {
                            return Err(WalRecoveryIndexError::ConflictingStrandFork {
                                strand_id: record.strand_id,
                            });
                        }
                    }
                    insert_unique(
                        &mut index.strand_forks,
                        record.strand_id,
                        record.clone(),
                        WalRecoveryIndexError::ConflictingStrandFork {
                            strand_id: record.strand_id,
                        },
                    )?;
                    insert_unique(
                        &mut index.child_worldlines,
                        record.child_worldline_id,
                        record.strand_id,
                        WalRecoveryIndexError::ConflictingChildWorldline {
                            child_worldline_id: record.child_worldline_id,
                        },
                    )?;
                }
                TopologyIntentRecord::StrandDrop(record) => {
                    if let Some(fork) = index.strand_forks.get(&record.strand_id) {
                        if fork.child_worldline_id != record.child_worldline_id {
                            return Err(WalRecoveryIndexError::ConflictingStrandDrop {
                                strand_id: record.strand_id,
                            });
                        }
                    }
                    insert_unique(
                        &mut index.strand_drops,
                        record.strand_id,
                        record.clone(),
                        WalRecoveryIndexError::ConflictingStrandDrop {
                            strand_id: record.strand_id,
                        },
                    )?;
                }
                TopologyIntentRecord::BraidEvent(record) => {
                    validate_topology_braid_event(&record)?;
                    let per_braid = braid_event_maps.entry(record.braid_id).or_default();
                    insert_unique(
                        per_braid,
                        record.event_index,
                        record.clone(),
                        WalRecoveryIndexError::ConflictingBraidEvent {
                            braid_id: record.braid_id,
                            event_index: record.event_index,
                        },
                    )?;
                }
                TopologyIntentRecord::BraidShell(record) => {
                    insert_unique(
                        &mut index.braid_shells,
                        record.shell_digest,
                        record.clone(),
                        WalRecoveryIndexError::ConflictingBraidShell {
                            shell_digest: record.shell_digest,
                        },
                    )?;
                }
                TopologyIntentRecord::SuffixImport(record) => {
                    insert_unique(
                        &mut index.suffix_imports,
                        record.import_id,
                        record.clone(),
                        WalRecoveryIndexError::ConflictingSuffixImport {
                            import_id: record.import_id,
                        },
                    )?;
                    insert_unique(
                        &mut index.suffix_imports_by_idempotency_key,
                        record.idempotency_key_digest,
                        record.import_id,
                        WalRecoveryIndexError::ConflictingSuffixImportIdempotency {
                            idempotency_key_digest: record.idempotency_key_digest,
                        },
                    )?;
                    insert_unique(
                        &mut index.suffix_imports_by_bundle_digest,
                        record.bundle_digest,
                        record.import_id,
                        WalRecoveryIndexError::ConflictingSuffixImportBundle {
                            bundle_digest: record.bundle_digest,
                        },
                    )?;
                }
            }
        }

        index.braid_events = braid_event_maps
            .into_iter()
            .map(|(braid_id, events)| (braid_id, events.into_values().collect()))
            .collect();
        Ok(index)
    }

    /// Returns the number of accepted topology evidence records in the index.
    #[must_use]
    pub fn len(&self) -> usize {
        self.strand_forks.len()
            + self.strand_drops.len()
            + self
                .braid_events
                .values()
                .map(std::vec::Vec::len)
                .sum::<usize>()
            + self.braid_shells.len()
            + self.suffix_imports.len()
    }

    /// Returns `true` when the topology index contains no recovered evidence.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Builds a stable root over recovered topology indexes.
#[must_use]
pub fn recovered_topology_index_root(index: &RecoveredTopologyIndex) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_RECOVERED_INDEX_ROOT_DOMAIN);
    hasher.update(b"topology");
    for (strand_id, record) in &index.strand_forks {
        hasher.update(b"strand-fork");
        hasher.update(strand_id.as_bytes());
        hasher.update(&record.to_payload_bytes());
    }
    for (strand_id, record) in &index.strand_drops {
        hasher.update(b"strand-drop");
        hasher.update(strand_id.as_bytes());
        hasher.update(&record.to_payload_bytes());
    }
    for (child_worldline_id, strand_id) in &index.child_worldlines {
        hasher.update(b"child-worldline");
        hasher.update(child_worldline_id.as_bytes());
        hasher.update(strand_id.as_bytes());
    }
    for (braid_id, events) in &index.braid_events {
        hasher.update(b"braid-events");
        hasher.update(braid_id);
        for event in events {
            hasher.update(&event.to_payload_bytes());
        }
    }
    for (shell_digest, record) in &index.braid_shells {
        hasher.update(b"braid-shell");
        hasher.update(shell_digest);
        hasher.update(&record.to_payload_bytes());
    }
    for (import_id, record) in &index.suffix_imports {
        hasher.update(b"suffix-import");
        hasher.update(import_id);
        hasher.update(&record.to_payload_bytes());
    }
    hasher.finalize().into()
}

/// Causal commit evidence source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CausalCommitEvidenceSource {
    /// Evidence comes from Echo's WAL.
    EchoWal,
    /// Evidence comes from a validated Echo checkpoint.
    EchoCheckpoint,
    /// Evidence comes from an Echo recovery certificate.
    EchoRecoveryCertificate,
}

/// Causal commit evidence posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CausalCommitEvidencePosture {
    /// Commit evidence is present.
    Present,
    /// Commit evidence is unavailable.
    Absent,
    /// Commit evidence is obstructed.
    Obstructed,
}

/// Host-neutral causal commit evidence projected for debuggers and operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CausalCommitEvidence {
    /// Stable evidence id.
    pub evidence_id: Hash,
    /// Evidence posture.
    pub posture: CausalCommitEvidencePosture,
    /// Evidence source.
    pub source: CausalCommitEvidenceSource,
    /// Durability mode.
    pub durability_mode: WalDurabilityMode,
    /// Writer epoch.
    pub writer_epoch: WriterEpochId,
    /// Last LSN for the committed transaction.
    pub lsn: Lsn,
    /// Transaction id.
    pub transaction_id: WalTransactionId,
    /// Commit digest.
    pub commit_digest: Hash,
    /// Checkpoint digest, if one anchors the evidence.
    pub checkpoint_digest: Option<Hash>,
    /// Recovery certificate digest, if one anchors the evidence.
    pub recovery_certificate_digest: Option<Hash>,
    /// Obstruction digest, if obstructed.
    pub obstruction_digest: Option<Hash>,
}

/// Projects host-neutral causal commit evidence from recovered WAL history.
#[must_use]
pub fn project_causal_commit_evidence(report: &RecoveryScanReport) -> Vec<CausalCommitEvidence> {
    report
        .transactions
        .iter()
        .map(|transaction| {
            let evidence_id = causal_commit_evidence_id(&transaction.commit);
            CausalCommitEvidence {
                evidence_id,
                posture: CausalCommitEvidencePosture::Present,
                source: CausalCommitEvidenceSource::EchoWal,
                durability_mode: transaction.commit.durability_mode,
                writer_epoch: transaction.commit.writer_epoch,
                lsn: transaction.commit.last_lsn,
                transaction_id: transaction.commit.transaction_id,
                commit_digest: transaction.commit.commit_digest,
                checkpoint_digest: None,
                recovery_certificate_digest: None,
                obstruction_digest: None,
            }
        })
        .collect()
}

/// Projects explicit absent causal commit evidence.
#[must_use]
pub fn project_absent_causal_commit_evidence(
    evidence_id: Hash,
    durability_mode: WalDurabilityMode,
) -> CausalCommitEvidence {
    CausalCommitEvidence {
        evidence_id,
        posture: CausalCommitEvidencePosture::Absent,
        source: CausalCommitEvidenceSource::EchoWal,
        durability_mode,
        writer_epoch: WriterEpochId::from_hash([0; 32]),
        lsn: Lsn::from_raw(0),
        transaction_id: WalTransactionId::from_hash([0; 32]),
        commit_digest: [0; 32],
        checkpoint_digest: None,
        recovery_certificate_digest: None,
        obstruction_digest: None,
    }
}

/// Projects obstructed causal commit evidence for a known commit anchor.
#[must_use]
pub fn project_obstructed_causal_commit_evidence(
    commit: &WalTransactionCommit,
    obstruction_digest: Hash,
) -> CausalCommitEvidence {
    CausalCommitEvidence {
        evidence_id: causal_commit_evidence_id(commit),
        posture: CausalCommitEvidencePosture::Obstructed,
        source: CausalCommitEvidenceSource::EchoWal,
        durability_mode: commit.durability_mode,
        writer_epoch: commit.writer_epoch,
        lsn: commit.last_lsn,
        transaction_id: commit.transaction_id,
        commit_digest: commit.commit_digest,
        checkpoint_digest: None,
        recovery_certificate_digest: None,
        obstruction_digest: Some(obstruction_digest),
    }
}

/// Shadow replay mismatch classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowReplayMismatch {
    /// Applied transaction count differs.
    AppliedTransactionCount {
        /// Live applied transaction count.
        live: usize,
        /// Replayed applied transaction count.
        replayed: usize,
    },
    /// Applied transaction id differs at the first mismatching index.
    AppliedTransaction {
        /// First mismatching index.
        index: usize,
        /// Live transaction id.
        live: WalTransactionId,
        /// Replayed transaction id.
        replayed: WalTransactionId,
    },
    /// Live state is missing a frontier present in replay.
    MissingLiveFrontier {
        /// Frontier kind.
        kind: AffectedFrontierKind,
    },
    /// Replay state is missing a frontier present in live state.
    MissingReplayedFrontier {
        /// Frontier kind.
        kind: AffectedFrontierKind,
    },
    /// Frontier digest differs.
    FrontierDigest {
        /// Frontier kind.
        kind: AffectedFrontierKind,
        /// Live frontier digest.
        live: Hash,
        /// Replayed frontier digest.
        replayed: Hash,
    },
}

/// Shadow replay comparison report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShadowReplayReport {
    /// `true` when live and replayed state match exactly.
    pub matches: bool,
    /// First mismatch, when present.
    pub first_mismatch: Option<ShadowReplayMismatch>,
    /// Replayed state produced from committed transactions.
    pub replayed_state: RecoveredState,
}

/// Checks that live state and WAL replay produce the same recovered state.
pub fn shadow_replay_matches(
    live_state: &RecoveredState,
    transactions: &[WalCommittedTransaction],
) -> Result<bool, WalReplayError> {
    Ok(shadow_replay_report(live_state, transactions)?.matches)
}

/// Reports whether live state and WAL replay produce the same recovered state.
pub fn shadow_replay_report(
    live_state: &RecoveredState,
    transactions: &[WalCommittedTransaction],
) -> Result<ShadowReplayReport, WalReplayError> {
    let mut replayed = RecoveredState::default();
    for transaction in transactions {
        replayed = apply_committed_transaction(replayed, transaction)?;
    }
    let first_mismatch = first_shadow_replay_mismatch(live_state, &replayed);
    Ok(ShadowReplayReport {
        matches: first_mismatch.is_none(),
        first_mismatch,
        replayed_state: replayed,
    })
}

fn first_shadow_replay_mismatch(
    live_state: &RecoveredState,
    replayed_state: &RecoveredState,
) -> Option<ShadowReplayMismatch> {
    if live_state.applied_transactions.len() != replayed_state.applied_transactions.len() {
        return Some(ShadowReplayMismatch::AppliedTransactionCount {
            live: live_state.applied_transactions.len(),
            replayed: replayed_state.applied_transactions.len(),
        });
    }
    for (index, (live, replayed)) in live_state
        .applied_transactions
        .iter()
        .zip(&replayed_state.applied_transactions)
        .enumerate()
    {
        if live != replayed {
            return Some(ShadowReplayMismatch::AppliedTransaction {
                index,
                live: *live,
                replayed: *replayed,
            });
        }
    }
    let frontier_kinds = live_state
        .frontiers
        .keys()
        .chain(replayed_state.frontiers.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    for kind in frontier_kinds {
        match (
            live_state.frontiers.get(&kind),
            replayed_state.frontiers.get(&kind),
        ) {
            (Some(live), Some(replayed)) if live != replayed => {
                return Some(ShadowReplayMismatch::FrontierDigest {
                    kind,
                    live: *live,
                    replayed: *replayed,
                });
            }
            (None, Some(_)) => return Some(ShadowReplayMismatch::MissingLiveFrontier { kind }),
            (Some(_), None) => return Some(ShadowReplayMismatch::MissingReplayedFrontier { kind }),
            _ => {}
        }
    }
    None
}

enum DiskWalRecord<'a> {
    Frame(&'a WalFrame),
    Commit(&'a WalTransactionCommit),
}

/// Makes an empty segment, durable with its name. The caller holds the lease
/// and has seen that the segment is the next one.
///
/// The file is made in the scratch directory of the lease and renamed. So a
/// holder whose lease was taken over makes none, at whatever moment.
fn start_segment(
    lease: &FilesystemWriterLease,
    segment_id: WalSegmentId,
    evidence: &mut Vec<FilesystemSyncEvidence>,
) -> Result<(), WalStoreError> {
    start_segment_in_steps(lease, segment_id, evidence, || ())
}

/// [`start_segment`], calling `before_change` between the last check and the
/// change.
fn start_segment_in_steps(
    lease: &FilesystemWriterLease,
    segment_id: WalSegmentId,
    evidence: &mut Vec<FilesystemSyncEvidence>,
    before_change: impl FnOnce(),
) -> Result<(), WalStoreError> {
    let log = &*lease.log;
    lease.ensure_exclusive()?;
    let directory = Path::new(WAL_SEGMENTS_DIR);
    if !log.exists(directory)? {
        log.create_directory(directory)?;
        log.sync(Path::new(""))?;
        evidence.push(FilesystemSyncEvidence::unscoped(
            FilesystemSyncBoundary::SegmentNamespaceDirectorySynced,
        ));
    }
    let path = canonical_segment_relative_path(segment_id);
    if log.entry_kind(&path)?.is_some() {
        return Err(WalStoreError::DuplicateSegment(segment_id));
    }
    let scratch = scratch_name(&path);
    before_change();
    lease.write_scratch(scratch, &[])?;
    lease.publish_scratch(scratch, &path)?;
    evidence.push(FilesystemSyncEvidence::segment(
        FilesystemSyncBoundary::SegmentFileCreated,
        segment_id,
    ));
    log.sync(directory)?;
    evidence.push(FilesystemSyncEvidence::segment(
        FilesystemSyncBoundary::SegmentDirectorySynced,
        segment_id,
    ));
    Ok(())
}

fn append_segment_record(
    log: &LogDirectory,
    segment_id: WalSegmentId,
    record: DiskWalRecord<'_>,
    sync: bool,
) -> Result<(), WalStoreError> {
    // The segment was created, and its directory synced, before a writer got
    // it. If it is missing, it was lost, and a new one would hide that.
    let mut file = log.append(&canonical_segment_relative_path(segment_id))?;
    let (kind, payload) = match record {
        DiskWalRecord::Frame(frame) => (DISK_RECORD_FRAME, encode_frame(frame)),
        DiskWalRecord::Commit(commit) => (DISK_RECORD_COMMIT, encode_commit(commit)),
    };
    let digest = disk_record_digest(kind, &payload);
    file.write_all(WAL_SEGMENT_RECORD_MAGIC)?;
    file.write_all(&[kind])?;
    file.write_all(&len_u64(payload.len()).to_le_bytes())?;
    file.write_all(&payload)?;
    file.write_all(&digest)?;
    if sync {
        file.sync_all()?;
    }
    Ok(())
}

fn read_filesystem_segments(
    log: &LogDirectory,
) -> Result<(Vec<WalFrame>, Vec<WalTransactionCommit>, bool), WalStoreError> {
    read_segments_with(log, None)
}

/// [`read_filesystem_segments`], refusing a log in which the reading does not
/// find the segment `active`.
fn read_segments_with(
    log: &LogDirectory,
    active: Option<WalSegmentId>,
) -> Result<(Vec<WalFrame>, Vec<WalTransactionCommit>, bool), WalStoreError> {
    let active_path = active.map(canonical_segment_relative_path);
    let mut active_found = false;
    let mut all_frames = Vec::new();
    let mut all_commits = Vec::new();
    let mut torn_tail = false;
    visit_filesystem_segments(log, &mut |path, scan, _| {
        active_found |= active_path.as_ref() == Some(&path);
        all_frames.extend(scan.frames);
        all_commits.extend(scan.commits);
        torn_tail |= scan.torn_at.is_some();
    })?;
    if let Some(active) = active.filter(|_| !active_found) {
        return Err(WalStoreError::SegmentMissing(active));
    }
    all_frames.sort_by_key(|frame| frame.header.lsn);
    all_commits.sort_by_key(|commit| commit.last_lsn);
    Ok((all_frames, all_commits, torn_tail))
}

/// Reads the segments of a log in order, and refuses a log one of them, or
/// the step from one to the next, shows to be damaged. Changes nothing.
///
/// `visit` gets each segment's path, records and bytes. It can have seen
/// earlier segments when a later one is refused.
fn visit_filesystem_segments(
    log: &LogDirectory,
    visit: &mut dyn FnMut(PathBuf, SegmentScan, &[u8]),
) -> Result<(), WalStoreError> {
    let paths = segment_paths(log)?;
    let count = paths.len();
    let mut previous: Option<(WalSegmentId, usize)> = None;
    let mut next_lsn = Some(Lsn::from_raw(0));
    for (index, path) in paths.into_iter().enumerate() {
        let segment_id = parse_segment_id(&path)?;
        let bytes = log.read(&path)?;
        let scan = scan_segment(segment_id, &bytes)?;
        scan.check_place(segment_id, index + 1 == count)?;
        if let Some((first, last)) = scan.lsn_bounds() {
            // A log starts at its first position, and a segment is followed
            // by another only between two transactions. So each one continues
            // at the next position. A segment that lost its end, or
            // everything, leaves a gap here.
            if let Some(expected) = next_lsn.filter(|&expected| first != expected) {
                let actual = first;
                return Err(match previous {
                    Some((earlier, end)) => {
                        let damage =
                            WalSegmentDamage::NextSegmentDoesNotFollow { expected, actual };
                        damaged(earlier, end, damage)
                    }
                    None => damaged(
                        segment_id,
                        0,
                        WalSegmentDamage::FirstRecordsMissing { actual },
                    ),
                });
            }
            next_lsn = last.checked_next();
        } else if let Some(offset) = scan
            .torn_at
            .filter(|_| next_lsn.is_some_and(|lsn| !scan.torn_frame_can_have(lsn)))
        {
            let damage = WalSegmentDamage::IncompleteRecordDoesNotFollow;
            return Err(damaged(segment_id, offset, damage));
        }
        previous = Some((segment_id, scan.len));
        visit(path, scan, &bytes);
    }
    Ok(())
}

/// The records of a log, and its writer epoch ledger as it is stored.
struct LogScan {
    ledger: WriterEpochLedger,
    frames: Vec<WalFrame>,
    commits: Vec<WalTransactionCommit>,
    torn_tail: bool,
}

/// Reads a log and its ledger, and refuses a log that lost committed history
/// which the ledger shows. Changes nothing.
///
/// The ledger is read first. A writer beside this reader makes the log longer
/// before it writes a ledger that knows the new commits.
fn read_log(log: &LogDirectory) -> Result<LogScan, WalStoreError> {
    read_log_in_steps(log, None, || ())
}

/// [`read_log`] for a store that writes to the segment `active`, calling
/// `between` after the ledger and before the log.
///
/// Opening a store makes its segment. Without it, what is there is not the
/// whole log and may look like an empty one. A recovery through the store's own
/// lease keeps the segment, see [`HeldWriterLease::recover_writable`]. One
/// through [`FilesystemWriterLease::recover_writable`] knows no store. It
/// removes a last segment that keeps nothing, also under a store that is open
/// without a lease, and that store then gets [`WalStoreError::SegmentMissing`].
///
/// The segments that were read answer this, and not a look of its own, so none
/// can vanish between a look and the reading.
fn read_log_in_steps(
    log: &LogDirectory,
    active: Option<WalSegmentId>,
    between: impl FnOnce(),
) -> Result<LogScan, WalStoreError> {
    let ledger = read_writer_epoch_ledger(log)?;
    between();
    let (frames, commits, torn_tail) = read_segments_with(log, active)?;
    ensure_log_reaches_ledger(&ledger, &commits)?;
    Ok(LogScan {
        ledger,
        frames,
        commits,
        torn_tail,
    })
}

/// What a store with the segment `active` reads of its log, running `step`
/// between the two readings. Returns the number of commits it read.
#[cfg(test)]
pub(crate) fn read_log_with_step_for_test(
    root: &Path,
    active: WalSegmentId,
    step: impl FnOnce(),
) -> Result<usize, WalStoreError> {
    let log = LogDirectory::open(root)?.ok_or(WalStoreError::NoActiveWriterEpoch)?;
    read_log_in_steps(&log, Some(active), step).map(|scan| scan.commits.len())
}

/// Refuses a log that lacks a commit the stored ledger knows.
///
/// This compares what the ledger itself says, so it comes before the ledger is
/// brought up to the log. Every ledger is written after a sync of the commits
/// that it knows. So a crash leaves such a log only if that sync reported a
/// success it did not have. A loss behind the start of the newest epoch does not
/// show in the ledger.
fn ensure_log_reaches_ledger(
    ledger: &WriterEpochLedger,
    commits: &[WalTransactionCommit],
) -> Result<(), WalStoreError> {
    let last_committed = last_committed_lsn(commits);
    for closure in ledger.epoch_closures.values() {
        let (Some(lsn), Some(recorded)) = (closure.final_lsn, closure.final_commit_digest) else {
            continue;
        };
        if last_committed.is_none_or(|last| last < lsn) {
            return Err(WalStoreError::LogEndsBeforeRecordedCommit {
                recorded: lsn,
                last_committed,
            });
        }
        let found = commits
            .iter()
            .find(|commit| commit.last_lsn == lsn)
            .map(|commit| commit.commit_digest);
        if found != Some(recorded) {
            return Err(WalStoreError::LogHoldsAnotherCommit {
                lsn,
                recorded,
                found,
            });
        }
    }
    if let Some(started_at) = ledger.start_that_shows_the_end() {
        if started_at > log_end(last_committed)? {
            return Err(WalStoreError::LogEndsBeforeEpochStart {
                started_at,
                last_committed,
            });
        }
    }
    Ok(())
}

fn last_committed_lsn(commits: &[WalTransactionCommit]) -> Option<Lsn> {
    commits.iter().map(|commit| commit.last_lsn).max()
}

/// The position behind the last commit.
fn log_end(last_committed: Option<Lsn>) -> Result<Lsn, WalStoreError> {
    last_committed.map_or(Ok(Lsn::from_raw(0)), |last| {
        last.checked_next()
            .ok_or(WalStoreError::WriterEpochChainGap)
    })
}

/// Refuses an epoch that follows another and starts behind the end of the log.
///
/// The next opening could not tell its ledger from that of a log which lost
/// its end, see [`ensure_log_reaches_ledger`].
fn ensure_epoch_starts_in_log(
    previous: Option<WriterEpochId>,
    started_at: Lsn,
    last_committed: Option<Lsn>,
) -> Result<(), WalStoreError> {
    let log_end = log_end(last_committed)?;
    if previous.is_some() && started_at > log_end {
        return Err(WalStoreError::WriterEpochStartsBehindLogEnd {
            started_at,
            log_end,
        });
    }
    Ok(())
}

fn read_segment_file(log: &LogDirectory, path: &Path) -> Result<SegmentScan, WalStoreError> {
    scan_segment(parse_segment_id(path)?, &log.read(path)?)
}

/// Refuses to start an empty log behind its first LSN.
///
/// Recovery takes a log that starts later for one that lost its beginning.
fn ensure_log_can_continue_at(log: &LogDirectory, lsn: Lsn) -> Result<(), WalStoreError> {
    if lsn != Lsn::from_raw(0) && read_filesystem_segments(log)?.0.is_empty() {
        return Err(WalStoreError::EmptyLogStartsAtFirstLsn(lsn));
    }
    Ok(())
}

/// Refuses to start `segment_id` anywhere but behind the last segment of the
/// log, or behind one that ends in an uncommitted tail. A later segment would
/// make that tail damage.
fn ensure_segment_is_next(
    log: &LogDirectory,
    segment_id: WalSegmentId,
) -> Result<(), WalStoreError> {
    let last = segment_paths(log)?
        .last()
        .map(|path| parse_segment_id(path))
        .transpose()?;
    ensure_segment_follows(last, segment_id)?;
    last.map_or(Ok(()), |last| {
        ensure_segment_has_no_uncommitted_tail(log, last)
    })
}

fn ensure_segment_follows(
    last: Option<WalSegmentId>,
    segment_id: WalSegmentId,
) -> Result<(), WalStoreError> {
    let expected = next_segment_id(last).map_err(|_| WalStoreError::SegmentIdOverflow)?;
    if segment_id != expected {
        return Err(WalStoreError::SegmentGap {
            expected,
            actual: segment_id,
        });
    }
    Ok(())
}

fn ensure_segment_has_no_uncommitted_tail(
    log: &LogDirectory,
    segment_id: WalSegmentId,
) -> Result<(), WalStoreError> {
    let scan = read_segment_file(log, &canonical_segment_relative_path(segment_id))?;
    let last_committed_lsn = last_committed_lsn(&scan.commits);
    if scan.torn_at.is_some()
        || scan
            .frames
            .iter()
            .any(|frame| last_committed_lsn.is_none_or(|lsn| frame.header.lsn > lsn))
    {
        return Err(WalStoreError::SegmentHasUncommittedTail(segment_id));
    }
    Ok(())
}

/// Runs a truncation and fails it at the `fail_at`-th step boundary.
///
/// Returns the number of step boundaries the truncation passed. A test stops
/// the truncation at each boundary in turn and then recovers the log, which
/// is what a crash at that boundary would leave for recovery to read.
#[cfg(test)]
pub(crate) fn truncate_filesystem_segments_failing_at_for_test(
    root: &Path,
    keep_through: Option<Lsn>,
    fail_at: usize,
) -> (usize, Result<(), WalStoreError>) {
    let mut steps = 0usize;
    let lease = match FilesystemWriterLease::acquire(root) {
        Ok(lease) => lease,
        Err(error) => return (steps, Err(WalStoreError::Io(error.to_string()))),
    };
    let result = truncate_filesystem_segments(&lease, keep_through, None, &mut |_| {
        steps += 1;
        if steps == fail_at {
            return Err(WalStoreError::Io("injected truncation fault".to_owned()));
        }
        Ok(())
    });
    (steps, result)
}

/// A point in a truncation where a crash can interrupt it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TruncationStep {
    /// The bytes a segment loses are in a synced scratch file.
    RemovedBytesWritten,
    /// The scratch file has the name the removed bytes keep.
    RemovedBytesNamed,
    /// A segment's kept records are in a synced scratch file beside it.
    ScratchWritten,
    /// The lease was checked for the change to a segment that comes next.
    LeaseChecked,
    /// The scratch file has replaced the segment.
    SegmentReplaced,
    /// A segment that kept no record has been removed.
    SegmentRemoved,
    /// The directory entry changes above are synced.
    DirectorySynced,
}

const WAL_SEGMENT_REWRITE_SUFFIX: &str = "rewrite-tmp";
/// The directory beside the segments that holds what truncations removed.
const WAL_REMOVED_DIR: &str = "removed";

/// What one segment keeps and loses in a truncation.
struct SegmentTruncationPlan {
    path: PathBuf,
    /// The bytes of the records that stay, in their order.
    kept: Vec<u8>,
    /// The bytes of the records that go and of a torn last one, in their
    /// order.
    removed: Vec<u8>,
    /// Where the first removed byte was in the segment.
    removed_at: usize,
}

impl SegmentTruncationPlan {
    // The log accepts more spellings than the next lease may safely remove.
    // Keep the original path for the rename and normalize only the scratch key.
    fn scratch_key(&self) -> Result<std::ffi::OsString, WalStoreError> {
        Ok(segment_file_name(parse_segment_id(&self.path)?).into())
    }

    fn new(path: PathBuf, scan: &SegmentScan, bytes: &[u8], keep_through: Option<Lsn>) -> Self {
        let keeps = |lsn: Lsn| keep_through.is_some_and(|through| lsn <= through);
        let frames = scan.frames.iter().map(|frame| keeps(frame.header.lsn));
        let commits = scan.commits.iter().map(|commit| keeps(commit.last_lsn));
        let mut records = scan
            .frame_records
            .iter()
            .zip(frames)
            .chain(scan.commit_records.iter().zip(commits))
            .map(|(record, kept)| (record.clone(), kept))
            .collect::<Vec<_>>();
        records.extend(scan.torn_at.map(|at| (at..bytes.len(), false)));
        records.sort_by_key(|(record, _)| record.start);
        let mut plan = Self {
            path,
            kept: Vec::new(),
            removed: Vec::new(),
            removed_at: 0,
        };
        for (record, kept) in records {
            if kept {
                plan.kept.extend_from_slice(&bytes[record]);
            } else {
                if plan.removed.is_empty() {
                    plan.removed_at = record.start;
                }
                plan.removed.extend_from_slice(&bytes[record]);
            }
        }
        plan
    }
}

/// Drops every record after `keep_through`, or every record when it is
/// `None`, without ever removing a committed record first.
///
/// The whole log is read before anything changes, so a damaged one is refused
/// as it is. Then every byte that will go is kept beside the segments, see
/// [`keep_removed_bytes`]. Only when all of them are durable is a segment
/// changed.
///
/// Each segment is handled on its own. A segment with nothing to drop is not
/// touched. A segment that loses records is rebuilt in a scratch file beside
/// it, the scratch file is synced, and a rename replaces the segment in one
/// step, so a crash leaves either the old segment or the new one. A trailing
/// segment that keeps nothing is removed, highest first, so a crash never
/// leaves a gap in the segment sequence; rotation refuses a next segment that
/// already exists, so an emptied one cannot stay. The `active` segment of a
/// live store stays and is emptied, as a rotation leaves it: the store goes on
/// with it. If that segment is missing it was lost, and the truncation refuses
/// instead of making a new one. Records stay in the segment they were written
/// to, and their bytes and order stay as they were.
///
/// Only the writer lease tells a tail from the save of a live writer, so the
/// truncation takes it as an argument, and cuts the log that it covers. The
/// caller decides on `keep_through` while it holds the same lease.
///
/// A crash at any step leaves a log that recovery reads as the same committed
/// history, possibly with the tail still present. Running the truncation
/// again finishes it.
///
/// The lease is checked again before every change to a segment. The change
/// itself is one rename out of the scratch directory of the lease, or into it.
/// Whoever takes a lease removes that directory first, see
/// [`acquire_writer_epoch_lock`]. So the rename fails if another writer took a
/// lease, before the check or after it, and it cannot take a save of that
/// writer along.
fn truncate_filesystem_segments(
    lease: &FilesystemWriterLease,
    keep_through: Option<Lsn>,
    active: Option<WalSegmentId>,
    on_step: &mut dyn FnMut(TruncationStep) -> Result<(), WalStoreError>,
) -> Result<(), WalStoreError> {
    let log = &*lease.log;
    lease.ensure_exclusive()?;
    let mut plans = Vec::new();
    visit_filesystem_segments(log, &mut |path, scan, bytes| {
        plans.push(SegmentTruncationPlan::new(path, &scan, bytes, keep_through));
    })?;
    if let Some(active) = active {
        let mut found = false;
        for plan in &plans {
            found |= parse_segment_id(&plan.path)? == active;
        }
        if !found {
            return Err(WalStoreError::Io(format!(
                "WAL segment {} is missing",
                active.as_u64()
            )));
        }
    }

    keep_removed_bytes(lease, &plans, on_step)?;

    // The first segment always stays, and so does the active one. Later
    // segments that keep nothing are removed only as a suffix of the sequence.
    let mut first_removed = plans.len();
    while first_removed > 1 {
        let last = &plans[first_removed - 1];
        if !last.kept.is_empty() || active == Some(parse_segment_id(&last.path)?) {
            break;
        }
        first_removed -= 1;
    }

    for plan in &plans[..first_removed] {
        if plan.removed.is_empty() {
            continue;
        }
        let scratch = plan.scratch_key()?;
        lease.write_scratch(&scratch, &plan.kept)?;
        on_step(TruncationStep::ScratchWritten)?;
        lease.ensure_exclusive()?;
        on_step(TruncationStep::LeaseChecked)?;
        lease.publish_scratch(&scratch, &plan.path)?;
        on_step(TruncationStep::SegmentReplaced)?;
        sync_containing_directory(log, &plan.path)?;
        on_step(TruncationStep::DirectorySynced)?;
    }

    for plan in plans[first_removed..].iter().rev() {
        // Not a plain removal, which would take whatever is there by then.
        // The segment moves into the scratch directory, and that is gone if
        // somebody took a lease after the check.
        let scratch = plan.scratch_key()?;
        lease.ensure_exclusive()?;
        on_step(TruncationStep::LeaseChecked)?;
        lease.take_away(&scratch, &plan.path)?;
        on_step(TruncationStep::SegmentRemoved)?;
        lease.scratch.remove_file(Path::new(&scratch))?;
        sync_containing_directory(log, &plan.path)?;
        on_step(TruncationStep::DirectorySynced)?;
    }
    Ok(())
}

/// Makes the bytes a truncation is about to remove durable in the log's
/// `removed` directory, one file for each segment that loses any.
///
/// Recovery never deletes from that directory, and what is in it changes no
/// decision. [`FilesystemWalStore::removed_files`] reports it. The file's
/// name holds the segment, the offset the bytes were at and their BLAKE3
/// digest. So a later tail at the same offset gets a file of its own, and a
/// truncation that is repeated after a crash writes the same file again. The
/// name appears by a rename of a synced file, so it never names a part.
fn keep_removed_bytes(
    lease: &FilesystemWriterLease,
    plans: &[SegmentTruncationPlan],
    on_step: &mut dyn FnMut(TruncationStep) -> Result<(), WalStoreError>,
) -> Result<(), WalStoreError> {
    if plans.iter().all(|plan| plan.removed.is_empty()) {
        return Ok(());
    }
    let log = &*lease.log;
    let directory = Path::new(WAL_REMOVED_DIR);
    log.create_directory(directory)?;
    log.sync(Path::new(""))?;
    for plan in plans.iter().filter(|plan| !plan.removed.is_empty()) {
        let kept = directory.join(unfinished_pieces::piece_name(
            parse_segment_id(&plan.path)?,
            plan.removed_at,
            blake3::hash(&plan.removed),
        ));
        let scratch = scratch_name(&kept);
        lease.write_scratch(scratch, &plan.removed)?;
        on_step(TruncationStep::RemovedBytesWritten)?;
        lease.publish_scratch(scratch, &kept)?;
        on_step(TruncationStep::RemovedBytesNamed)?;
    }
    log.sync(directory)?;
    on_step(TruncationStep::DirectorySynced)
}

fn scratch_name(path: &Path) -> &OsStr {
    path.file_name().unwrap_or_default()
}

/// Check every legacy location before retiring the current lease. Repeat
/// validation at removal so an earlier inspection never authorizes a new entry.
fn earlier_scratch(log: &LogDirectory, remove: bool) -> Result<(), WalStoreError> {
    for directory in SEGMENT_DIRECTORIES {
        let directory = Path::new(directory);
        let mut changed = false;
        for path in log.entries(directory)? {
            if path.extension() != Some(OsStr::new(WAL_SEGMENT_REWRITE_SUFFIX)) {
                continue;
            }
            if !scratch_segment(&path.with_extension("")) {
                return Err(foreign_scratch(&path, "unknown segment name"));
            }
            match log.entry_kind(&path)? {
                Some(EntryKind::Directory) => {
                    inspect_scratch_directory(
                        log,
                        &path,
                        remove,
                        LogDirectory::is_one_file_system_with,
                        || (),
                    )?;
                }
                Some(EntryKind::File) => {
                    if remove {
                        log.remove_file(&path)?;
                    }
                }
                _ => return Err(foreign_scratch(&path, "expected rewrite scratch")),
            }
            changed = true;
        }
        if changed && remove {
            log.sync(directory)?;
        }
    }
    for temporary in WAL_EARLIER_TEMPORARIES {
        let path = Path::new(temporary);
        match log.entry_kind(path)? {
            None => {}
            Some(EntryKind::File) => {
                if remove {
                    log.remove_file(path)?;
                }
            }
            Some(_) => return Err(foreign_scratch(path, "expected a temporary file")),
        }
    }
    Ok(())
}

fn scratch_segment(path: &Path) -> bool {
    parse_segment_id(path).is_ok_and(|id| {
        let name = scratch_name(path);
        name == OsStr::new(&segment_file_name(id))
            || name == OsStr::new(&format!("segment-{}.ecwal", id.as_u64()))
    })
}

const SCRATCH_MARKER: &str = ".echo-wal-writer-scratch";

fn writer_scratch_name(path: &Path) -> bool {
    path.to_str().is_some_and(|name| {
        matches!(name, WAL_MANIFEST_FILE | WAL_WRITER_EPOCH_LEDGER_FILE)
            || scratch_segment(path)
            || unfinished_pieces::place_in(name).is_some()
    })
}

/// The legacy directory held only a segment renamed to `removed`. The
/// current directory must carry the marker installed before publication.
fn inspect_scratch_directory(
    log: &LogDirectory,
    path: &Path,
    remove: bool,
    same_mount: impl FnOnce(&LogDirectory, &Path) -> std::io::Result<bool>,
    once_open: impl FnOnce(),
) -> Result<(), WalStoreError> {
    let failed = |error: std::io::Error| in_scratch(path, &error);
    let directory = log.open_directory(path).map_err(failed)?;
    once_open();
    if !log.leads_to_directory(path, &directory).map_err(failed)? {
        return Err(WalStoreError::WriterEpochLeaseUnavailable);
    }
    if !same_mount(log, path).map_err(failed)? {
        return Err(foreign_scratch(path, "separate mount"));
    }
    let writer = path == Path::new(WAL_LEASE_SCRATCH_DIR);
    let marker = Path::new(SCRATCH_MARKER);
    let entries = directory.entries(Path::new("")).map_err(failed)?;
    if writer
        && (directory.entry_kind(marker).map_err(failed)? != Some(EntryKind::File)
            || directory.length(marker).map_err(failed)? != 0)
    {
        return Err(foreign_scratch(path, "missing or invalid ownership marker"));
    }
    for entry in &entries {
        let known = if writer {
            entry == marker || writer_scratch_name(entry)
        } else {
            entry == Path::new(WAL_REMOVED_DIR)
        };
        if !known || directory.entry_kind(entry).map_err(failed)? != Some(EntryKind::File) {
            return Err(foreign_scratch(path, "unrecognized scratch entry"));
        }
    }
    if !remove {
        return Ok(());
    }
    for entry in &entries {
        if entry != marker {
            directory.remove_file(entry).map_err(failed)?;
        }
    }
    if writer {
        directory.remove_file(marker).map_err(failed)?;
    }
    log.remove_directory(path).map_err(failed)?;
    // Nothing can be made in a removed directory. If something can, another
    // one was removed, and an earlier holder can still work in this one.
    let probe = Path::new("moved");
    if directory.create_new(probe).is_ok() {
        directory.remove_file(probe).map_err(failed)?;
        return Err(WalStoreError::Io(format!(
            "the scratch `{}` in the WAL directory was moved while this writer removed it; the files in it are deleted and it is still there under another name, so move it out of the WAL directory",
            path.display()
        )));
    }
    Ok(())
}

fn foreign_scratch(path: &Path, why: &str) -> WalStoreError {
    WalStoreError::Io(format!(
        "`{}` in the WAL directory is not what a writer left there: {why}; it was left as it is, so look at it and move it away",
        path.display()
    ))
}

fn in_scratch(path: &Path, error: &std::io::Error) -> WalStoreError {
    WalStoreError::Io(format!(
        "the scratch `{}` in the WAL directory could not be replaced: {error}",
        path.display()
    ))
}

/// Syncs the directory that holds `path`, so a rename, create or remove of
/// that entry is durable.
fn sync_containing_directory(log: &LogDirectory, path: &Path) -> Result<(), WalStoreError> {
    log.sync(path.parent().unwrap_or_else(|| Path::new("")))?;
    Ok(())
}

fn is_segment_path(path: &Path) -> bool {
    path.file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("segment-"))
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ecwal"))
}

/// The segments of a log in order, by their paths in its directory.
fn segment_paths(log: &LogDirectory) -> Result<Vec<PathBuf>, WalStoreError> {
    let mut paths = Vec::new();
    for directory in SEGMENT_DIRECTORIES {
        for path in log.entries(Path::new(directory))? {
            if is_segment_path(&path) {
                paths.push((parse_segment_id(&path)?, path));
            }
        }
    }
    paths.sort_by_key(|(segment_id, path)| (*segment_id, path.clone()));
    if let Some((first_segment_id, _)) = paths.first() {
        let first_expected = WalSegmentId::from_raw(1);
        if *first_segment_id != first_expected {
            return Err(WalStoreError::SegmentGap {
                expected: first_expected,
                actual: *first_segment_id,
            });
        }
    }
    let mut previous_segment_id: Option<WalSegmentId> = None;
    for (segment_id, _) in &paths {
        if let Some(previous) = previous_segment_id {
            let expected = WalSegmentId::from_raw(previous.as_u64() + 1);
            if *segment_id == previous {
                return Err(WalStoreError::DuplicateSegment(*segment_id));
            }
            if *segment_id != expected {
                return Err(WalStoreError::SegmentGap {
                    expected,
                    actual: *segment_id,
                });
            }
        }
        previous_segment_id = Some(*segment_id);
    }
    Ok(paths.into_iter().map(|(_, path)| path).collect())
}

/// Returns the canonical segment path relative to the WAL root.
#[must_use]
pub fn canonical_segment_relative_path(segment_id: WalSegmentId) -> PathBuf {
    PathBuf::from(WAL_SEGMENTS_DIR).join(segment_file_name(segment_id))
}

/// Returns the canonical segment path for a WAL root.
#[must_use]
pub fn canonical_segment_path(root: impl AsRef<Path>, segment_id: WalSegmentId) -> PathBuf {
    root.as_ref()
        .join(canonical_segment_relative_path(segment_id))
}

fn segment_file_name(segment_id: WalSegmentId) -> String {
    format!("segment-{:020}.ecwal", segment_id.as_u64())
}

fn parse_segment_id(path: &Path) -> Result<WalSegmentId, WalStoreError> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| WalStoreError::InvalidSegmentFileName(path.display().to_string()))?;
    let Some(after_prefix) = name.strip_prefix("segment-") else {
        return Err(WalStoreError::InvalidSegmentFileName(name.to_string()));
    };
    let digits = after_prefix
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    if digits.is_empty() {
        return Err(WalStoreError::InvalidSegmentFileName(name.to_string()));
    }
    let raw = digits
        .parse::<u64>()
        .map_err(|_| WalStoreError::InvalidSegmentFileName(name.to_string()))?;
    Ok(WalSegmentId::from_raw(raw))
}

fn encode_manifest(manifest: &WalManifest) -> Vec<u8> {
    let mut bytes = Vec::new();
    push_hash(&mut bytes, &manifest.manifest_digest);
    push_optional_lsn(&mut bytes, manifest.last_committed_lsn);
    push_optional_hash(&mut bytes, manifest.last_commit_digest);
    bytes.extend_from_slice(&manifest.sealed_segment_count.to_le_bytes());
    bytes
}

fn decode_manifest(bytes: &[u8]) -> Result<WalManifest, WalDecodeError> {
    let mut cursor = WalPayloadCursor::new(bytes);
    let manifest_digest = cursor.read_hash()?;
    let last_committed_lsn = cursor.read_optional_lsn()?;
    let last_commit_digest = cursor.read_optional_hash()?;
    let sealed_segment_count = cursor.read_u64()?;
    cursor.finish()?;
    Ok(WalManifest {
        manifest_digest,
        last_committed_lsn,
        last_commit_digest,
        sealed_segment_count,
    })
}

fn write_manifest_atomic(
    lease: &FilesystemWriterLease,
    manifest: &WalManifest,
) -> Result<(), WalStoreError> {
    replace_file(
        lease,
        Path::new(WAL_MANIFEST_FILE),
        &encode_manifest(manifest),
    )
}

/// Writes a file beside the segments in one step, by way of the scratch
/// directory of the lease.
///
/// Like a change to a segment, the rename fails if another writer took a lease,
/// before the check or after it.
fn replace_file(
    lease: &FilesystemWriterLease,
    path: &Path,
    bytes: &[u8],
) -> Result<(), WalStoreError> {
    lease.ensure_exclusive()?;
    let scratch = scratch_name(path);
    lease.write_scratch(scratch, bytes)?;
    lease.ensure_exclusive()?;
    lease.publish_scratch(scratch, path)?;
    lease.log.sync(Path::new(""))?;
    Ok(())
}

fn writer_epoch_request_from_epoch(epoch: &WriterEpoch) -> WriterEpochRequest {
    WriterEpochRequest {
        epoch_id: epoch.epoch_id,
        storage_fencing_token: epoch.storage_fencing_token,
        process_identity: epoch.process_identity,
        host_identity: epoch.host_identity,
        started_at_lsn: epoch.started_at_lsn,
        previous_epoch_id: epoch.previous_epoch_id,
        previous_epoch_final_commit_digest: epoch.previous_epoch_final_commit_digest,
        lease_or_lock_evidence: epoch.lease_or_lock_evidence,
    }
}

fn push_writer_epoch(bytes: &mut Vec<u8>, epoch: &WriterEpoch) {
    push_hash(bytes, &epoch.epoch_id.as_hash());
    push_hash(bytes, &epoch.storage_fencing_token);
    push_hash(bytes, &epoch.process_identity);
    push_hash(bytes, &epoch.host_identity);
    bytes.extend_from_slice(&epoch.started_at_lsn.as_u64().to_le_bytes());
    push_optional_hash(bytes, epoch.previous_epoch_id.map(WriterEpochId::as_hash));
    push_optional_hash(bytes, epoch.previous_epoch_final_commit_digest);
    push_hash(bytes, &epoch.lease_or_lock_evidence);
}

fn read_writer_epoch(cursor: &mut WalPayloadCursor<'_>) -> Result<WriterEpoch, WalDecodeError> {
    Ok(WriterEpoch {
        epoch_id: WriterEpochId::from_hash(cursor.read_hash()?),
        storage_fencing_token: cursor.read_hash()?,
        process_identity: cursor.read_hash()?,
        host_identity: cursor.read_hash()?,
        started_at_lsn: Lsn::from_raw(cursor.read_u64()?),
        previous_epoch_id: cursor.read_optional_hash()?.map(WriterEpochId::from_hash),
        previous_epoch_final_commit_digest: cursor.read_optional_hash()?,
        lease_or_lock_evidence: cursor.read_hash()?,
    })
}

fn push_writer_epoch_closure(bytes: &mut Vec<u8>, closure: WriterEpochClosure) {
    push_optional_lsn(bytes, closure.final_lsn);
    push_optional_hash(bytes, closure.final_commit_digest);
}

fn read_writer_epoch_closure(
    cursor: &mut WalPayloadCursor<'_>,
) -> Result<WriterEpochClosure, WalDecodeError> {
    Ok(WriterEpochClosure {
        final_lsn: cursor.read_optional_lsn()?,
        final_commit_digest: cursor.read_optional_hash()?,
    })
}

fn validate_writer_epoch_closure(closure: WriterEpochClosure) -> Result<(), WalStoreError> {
    if closure.final_lsn.is_some() != closure.final_commit_digest.is_some() {
        return Err(WalStoreError::WriterEpochFinalCommitDigestMismatch);
    }
    Ok(())
}

fn encode_writer_epoch_ledger(
    active_epoch: Option<&WriterEpoch>,
    closed_epochs: &[WriterEpoch],
    epoch_closures: &BTreeMap<WriterEpochId, WriterEpochClosure>,
) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&WAL_WRITER_EPOCH_LEDGER_VERSION.to_le_bytes());
    payload.extend_from_slice(&len_u64(closed_epochs.len()).to_le_bytes());
    for epoch in closed_epochs {
        push_writer_epoch(&mut payload, epoch);
        push_writer_epoch_closure(
            &mut payload,
            epoch_closures
                .get(&epoch.epoch_id)
                .copied()
                .unwrap_or_default(),
        );
    }
    match active_epoch {
        Some(epoch) => {
            payload.push(1);
            push_writer_epoch(&mut payload, epoch);
            push_writer_epoch_closure(
                &mut payload,
                epoch_closures
                    .get(&epoch.epoch_id)
                    .copied()
                    .unwrap_or_default(),
            );
        }
        None => payload.push(0),
    }
    payload
}

fn decode_writer_epoch_ledger(payload: &[u8]) -> Result<WriterEpochLedger, WalStoreError> {
    let mut cursor = WalPayloadCursor::new(payload);
    if cursor.read_u16()? != WAL_WRITER_EPOCH_LEDGER_VERSION {
        return Err(WalDecodeError::InvalidRecordMagic {
            record_kind: "writer epoch ledger",
        }
        .into());
    }
    let closed_len =
        usize::try_from(cursor.read_u64()?).map_err(|_| WalDecodeError::UnexpectedEof)?;
    if closed_len > WAL_WRITER_EPOCH_RETAINED_CLOSED_LIMIT {
        return Err(WalStoreError::WriterEpochChainGap);
    }
    let mut ledger = WriterEpochLedger::default();
    for retained_index in 0..closed_len {
        let epoch = read_writer_epoch(&mut cursor)?;
        let closure = read_writer_epoch_closure(&mut cursor)?;
        validate_writer_epoch_closure(closure)?;
        if retained_index > 0 {
            let validated = validate_writer_epoch_request(
                None,
                &ledger.closed_epochs,
                &ledger.epoch_closures,
                writer_epoch_request_from_epoch(&epoch),
            )?;
            if validated != epoch {
                return Err(WalStoreError::WriterEpochChainGap);
            }
        }
        ledger.epoch_closures.insert(epoch.epoch_id, closure);
        ledger.closed_epochs.push(epoch);
    }
    match cursor.read_u8()? {
        0 => {}
        1 => {
            let epoch = read_writer_epoch(&mut cursor)?;
            let closure = read_writer_epoch_closure(&mut cursor)?;
            validate_writer_epoch_closure(closure)?;
            let validated = validate_writer_epoch_request(
                None,
                &ledger.closed_epochs,
                &ledger.epoch_closures,
                writer_epoch_request_from_epoch(&epoch),
            )?;
            if validated != epoch {
                return Err(WalStoreError::WriterEpochChainGap);
            }
            ledger.epoch_closures.insert(epoch.epoch_id, closure);
            ledger.active_epoch = Some(epoch);
        }
        code => {
            return Err(WalDecodeError::UnknownEnumCode {
                enum_name: "Option<WriterEpoch>",
                code,
            }
            .into());
        }
    }
    cursor.finish()?;
    Ok(ledger)
}

fn writer_epoch_ledger_digest(payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_WRITER_EPOCH_LEDGER_DOMAIN);
    update_len_prefixed(&mut hasher, payload);
    hasher.finalize().into()
}

fn derive_filesystem_writer_epoch_evidence(
    label: &str,
    ordinal: u64,
    started_at_lsn: Lsn,
    previous_epoch_id: Option<WriterEpochId>,
    previous_epoch_final_commit_digest: Option<Hash>,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(WAL_WRITER_EPOCH_LEDGER_DOMAIN);
    update_len_prefixed(&mut hasher, label.as_bytes());
    hasher.update(&ordinal.to_le_bytes());
    hasher.update(&started_at_lsn.as_u64().to_le_bytes());
    match previous_epoch_id {
        Some(epoch_id) => {
            hasher.update(&[1]);
            hasher.update(&epoch_id.as_hash());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    match previous_epoch_final_commit_digest {
        Some(digest) => {
            hasher.update(&[1]);
            hasher.update(&digest);
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.finalize().into()
}

fn writer_epoch_ledger_file_bytes(
    active_epoch: Option<&WriterEpoch>,
    closed_epochs: &[WriterEpoch],
    epoch_closures: &BTreeMap<WriterEpochId, WriterEpochClosure>,
) -> Vec<u8> {
    let payload = encode_writer_epoch_ledger(active_epoch, closed_epochs, epoch_closures);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(WAL_WRITER_EPOCH_LEDGER_MAGIC);
    bytes.extend_from_slice(&len_u64(payload.len()).to_le_bytes());
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(&writer_epoch_ledger_digest(&payload));
    bytes
}

fn read_writer_epoch_ledger(log: &LogDirectory) -> Result<WriterEpochLedger, WalStoreError> {
    let path = Path::new(WAL_WRITER_EPOCH_LEDGER_FILE);
    if !log.exists(path)? {
        return Ok(WriterEpochLedger::default());
    }
    let bytes = log.read(path)?;
    let mut cursor = WalPayloadCursor::new(&bytes);
    if cursor.read_exact(WAL_WRITER_EPOCH_LEDGER_MAGIC.len())? != WAL_WRITER_EPOCH_LEDGER_MAGIC {
        return Err(WalDecodeError::InvalidRecordMagic {
            record_kind: "writer epoch ledger",
        }
        .into());
    }
    let payload_len =
        usize::try_from(cursor.read_u64()?).map_err(|_| WalDecodeError::UnexpectedEof)?;
    let payload = cursor.read_exact(payload_len)?;
    let stored_digest = cursor.read_hash()?;
    cursor.finish()?;
    if stored_digest != writer_epoch_ledger_digest(payload) {
        return Err(WalStoreError::WriterEpochLedgerDigestMismatch);
    }
    decode_writer_epoch_ledger(payload)
}

fn write_writer_epoch_ledger_atomic(
    lease: &FilesystemWriterLease,
    active_epoch: Option<&WriterEpoch>,
    closed_epochs: &[WriterEpoch],
    epoch_closures: &BTreeMap<WriterEpochId, WriterEpochClosure>,
) -> Result<(), WalStoreError> {
    replace_file(
        lease,
        Path::new(WAL_WRITER_EPOCH_LEDGER_FILE),
        &writer_epoch_ledger_file_bytes(active_epoch, closed_epochs, epoch_closures),
    )
}

/// Gives the newest epoch in the ledger of the log at `root` another start, as
/// a caller could before such a start was refused.
#[cfg(test)]
pub(crate) fn set_newest_epoch_start_for_test(
    root: &Path,
    started_at_lsn: Lsn,
) -> Result<(), WalStoreError> {
    let log = LogDirectory::open(root)?.ok_or(WalStoreError::NoActiveWriterEpoch)?;
    let lease = acquire_writer_epoch_lock(&Arc::new(log))?;
    let mut ledger = read_writer_epoch_ledger(&lease.log)?;
    let epoch = ledger
        .active_epoch
        .as_mut()
        .or_else(|| ledger.closed_epochs.last_mut())
        .ok_or(WalStoreError::NoActiveWriterEpoch)?;
    epoch.started_at_lsn = started_at_lsn;
    write_writer_epoch_ledger_atomic(
        &lease,
        ledger.active_epoch.as_ref(),
        &ledger.closed_epochs,
        &ledger.epoch_closures,
    )
}

/// Reads the writer epoch ledger and brings it up to the commits in the log.
///
/// The whole log is read and judged first, and nothing is written here.
fn read_reconciled_writer_epoch_ledger(
    log: &LogDirectory,
) -> Result<WriterEpochLedger, WalStoreError> {
    let LogScan {
        mut ledger,
        commits,
        ..
    } = read_log(log)?;
    reconcile_writer_epoch_closures(&mut ledger, &commits)?;
    Ok(ledger)
}

fn reconcile_writer_epoch_closures(
    ledger: &mut WriterEpochLedger,
    commits: &[WalTransactionCommit],
) -> Result<(), WalStoreError> {
    if ledger.active_epoch.is_none() && ledger.closed_epochs.is_empty() && !commits.is_empty() {
        return Err(WalStoreError::MissingWriterEpochLedger);
    }
    let retained_start_lsn = ledger
        .closed_epochs
        .first()
        .map(|epoch| epoch.started_at_lsn)
        .or_else(|| {
            ledger
                .active_epoch
                .as_ref()
                .map(|epoch| epoch.started_at_lsn)
        });
    for commit in commits {
        let known_epoch = ledger
            .active_epoch
            .as_ref()
            .is_some_and(|epoch| epoch.epoch_id == commit.writer_epoch)
            || ledger
                .closed_epochs
                .iter()
                .any(|epoch| epoch.epoch_id == commit.writer_epoch);
        if !known_epoch {
            if retained_start_lsn.is_some_and(|start_lsn| commit.last_lsn < start_lsn) {
                continue;
            }
            return Err(WalStoreError::UnknownPreviousWriterEpoch);
        }
        let closure = ledger
            .epoch_closures
            .entry(commit.writer_epoch)
            .or_default();
        if closure
            .final_lsn
            .is_none_or(|final_lsn| commit.last_lsn > final_lsn)
        {
            closure.final_lsn = Some(commit.last_lsn);
            closure.final_commit_digest = Some(commit.commit_digest);
        }
    }
    Ok(())
}

fn acquire_writer_epoch_lock(
    log: &Arc<LogDirectory>,
) -> Result<FilesystemWriterLease, WalStoreError> {
    ensure_log_is_one_file_system(log)?;
    let file = log.open_lock(Path::new(WAL_LOCK_FILE))?;
    if let Err(error) = file.try_lock() {
        return match error {
            std::fs::TryLockError::WouldBlock => Err(WalStoreError::WriterEpochLeaseUnavailable),
            std::fs::TryLockError::Error(error) => Err(error.into()),
        };
    }
    earlier_scratch(log, false)?;
    if !log.leads_to(Path::new(WAL_LOCK_FILE), &file)? {
        return Err(WalStoreError::WriterEpochLeaseUnavailable);
    }
    let lease = FilesystemWriterLease {
        log: Arc::clone(log),
        file,
        scratch: replace_lease_scratch(log)?,
    };
    // Another writer can have taken a lease beside this one since.
    lease.ensure_exclusive()?;
    earlier_scratch(log, true)?;
    lease.ensure_exclusive()?;
    Ok(lease)
}

/// Refuses a log with a directory that is a mount of its own.
///
/// A writer puts files in place by a rename out of its scratch directory, and
/// no rename leads from one mount to another. Without this, such a log could
/// be written, and not be recovered after a torn write.
fn ensure_log_is_one_file_system(log: &LogDirectory) -> Result<(), WalStoreError> {
    for directory in [WAL_SEGMENTS_DIR, WAL_REMOVED_DIR, WAL_LEASE_SCRATCH_DIR] {
        let path = Path::new(directory);
        let failed = |error| {
            WalStoreError::Io(format!(
                "cannot establish the mount of WAL directory `{directory}`: {error}"
            ))
        };
        if log.entry_kind(path).map_err(failed)?.is_none() {
            continue;
        }
        if !log.is_one_file_system_with(path).map_err(failed)? {
            return Err(WalStoreError::Io(format!(
                "`{directory}` in the WAL directory is a mount of its own; a writer renames files between it and the rest, so the whole WAL directory has to be on one mount"
            )));
        }
    }
    Ok(())
}

/// Removes the scratch directory of earlier leases and makes a new one.
///
/// This is what takes the lease away from an earlier holder whose lock file was
/// moved, and not only tidiness. That holder has its directory open and works
/// in it, not in whatever has its name. In a removed directory nothing can be
/// made, and nothing is left to put in place. So the earlier holder can change
/// a file by a rename only before this is done, and this writer reads the log
/// after it. The names of the scratch files do not matter for that.
///
/// The new directory is made under a name that was free, opened, and then
/// renamed. No writer removes such a name, and it is made only once. So what
/// is opened is what was made, and no two leases hold one directory. A stop in
/// between leaves at most the ownership marker in the numbered directory.
fn replace_lease_scratch(log: &LogDirectory) -> Result<LogDirectory, WalStoreError> {
    replace_lease_scratch_opening_with(log, LogDirectory::open_directory)
}

/// [`replace_lease_scratch`], opening the new directory with `open`.
fn replace_lease_scratch_opening_with(
    log: &LogDirectory,
    open: impl FnOnce(&LogDirectory, &Path) -> std::io::Result<LogDirectory>,
) -> Result<LogDirectory, WalStoreError> {
    let path = Path::new(WAL_LEASE_SCRATCH_DIR);
    let failed = |error: std::io::Error| in_scratch(path, &error);
    match log.entry_kind(path).map_err(failed)? {
        None => {}
        Some(EntryKind::Directory) => inspect_scratch_directory(
            log,
            path,
            true,
            LogDirectory::is_one_file_system_with,
            || (),
        )?,
        Some(_) => return Err(foreign_scratch(path, "it is no directory")),
    }
    let mut ordinal = 0_u64;
    let made = loop {
        let name = PathBuf::from(format!("{WAL_LEASE_SCRATCH_DIR}-{ordinal}"));
        match log.create_new_directory(&name) {
            Ok(()) => break name,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => ordinal += 1,
            Err(error) => return Err(failed(error)),
        }
    };
    let ready = open(log, &made).and_then(|scratch| {
        scratch.create_new(Path::new(SCRATCH_MARKER))?;
        if let Err(error) = log.rename_to(&made, log, path) {
            let _ = scratch.remove_file(Path::new(SCRATCH_MARKER));
            return Err(error);
        }
        Ok(scratch)
    });
    ready.map_err(|error| {
        // The name is still this lease's, also if another was taken meanwhile.
        // The first error says what is wrong.
        let _ = log.remove_directory(&made);
        failed(error)
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod writer_lease_tests {
    use super::*;

    impl FilesystemWriterLease {
        pub(crate) fn replace_during_test(
            &self,
            name: &str,
            bytes: &[u8],
            before_publish: impl FnOnce(),
        ) -> Result<(), WalStoreError> {
            self.write_scratch(OsStr::new(name), bytes)?;
            before_publish();
            self.publish_scratch(OsStr::new(name), Path::new(name))
        }
    }

    #[cfg(unix)]
    #[test]
    fn indeterminate_mount_preflight_preserves_the_log() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        std::os::unix::fs::symlink(WAL_REMOVED_DIR, root.join(WAL_REMOVED_DIR)).expect("loop");
        assert!(ensure_log_is_one_file_system(&log).is_err());
        fs::remove_dir_all(root).expect("fixture");
    }

    #[test]
    fn a_mounted_legacy_rewrite_is_never_emptied() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        let path = Path::new("segment-1.ecwal.rewrite-tmp");
        log.create_new_directory(path).expect("legacy scratch");
        let file = path.join(WAL_REMOVED_DIR);
        fs::write(root.join(&file), b"segment").expect("removed segment");
        let result = inspect_scratch_directory(
            &log,
            path,
            true,
            |_, _| LogDirectory::classify_mount(Ok(1), Ok(2)),
            || (),
        );
        assert!(result
            .expect_err("mount")
            .to_string()
            .contains("separate mount"));
        assert_eq!(log.read(&file).expect("preserved"), b"segment");
        for kind in [
            std::io::ErrorKind::InvalidFilename,
            std::io::ErrorKind::PermissionDenied,
            std::io::ErrorKind::Other,
        ] {
            let result = inspect_scratch_directory(
                &log,
                path,
                true,
                |_, _| LogDirectory::classify_mount(Ok(1), Err(kind.into())),
                || (),
            );
            assert_eq!(
                log.read(&file)
                    .expect("indeterminate mount must preserve removed"),
                b"segment"
            );
            assert!(result.is_err(), "{kind:?}");
        }
        for info in ["pos:\t0\n", "mnt_id:\tunknown\n"] {
            let result = inspect_scratch_directory(
                &log,
                path,
                true,
                |_, _| LogDirectory::classify_mount(LogDirectory::parse_mount_id(info), Ok(1)),
                || (),
            );
            assert!(result.is_err());
            assert_eq!(log.read(&file).expect("preserved"), b"segment");
        }
        assert_eq!(
            LogDirectory::parse_mount_id("pos:\t0\nmnt_id:\t42\nino:\t7\n").expect("mount"),
            42
        );
        earlier_scratch(&log, true).expect("same mount");
        assert!(!log.exists(path).expect("cleaned"));
        fs::remove_dir_all(root).expect("fixture");
    }

    #[test]
    fn a_manifest_name_alone_does_not_authorize_cleanup() {
        let root = scratch_root();
        let directory = root.join(WAL_LEASE_SCRATCH_DIR);
        fs::create_dir(&directory).expect("unmarked");
        let file = directory.join(WAL_MANIFEST_FILE);
        fs::write(&file, b"foreign").expect("fixture");
        assert!(FilesystemWriterLease::acquire(&root).is_err());
        assert_eq!(fs::read(file).expect("preserved"), b"foreign");
        fs::remove_dir_all(root).expect("fixture");
    }

    fn scratch_root() -> PathBuf {
        const MAX_DIRECTORY_ATTEMPTS: usize = 1_024;
        let parent = PathBuf::from("target/warp-core-test-tmp");
        fs::create_dir_all(&parent).expect("scratch parent");
        for ordinal in 0..MAX_DIRECTORY_ATTEMPTS {
            let root = parent.join(format!("retained-writer-lease-{ordinal}"));
            match fs::create_dir(&root) {
                Ok(()) => return root,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("scratch directory: {error}"),
            }
        }
        panic!("no unclaimed scratch directory");
    }

    #[test]
    fn flat_foreign_files_survive_lease_acquisition() {
        for name in [WAL_LEASE_SCRATCH_DIR, "segment-1.ecwal.rewrite-tmp"] {
            let root = scratch_root();
            let log = Arc::new(LogDirectory::open(&root).expect("open").expect("present"));
            let lease = acquire_writer_epoch_lock(&log).expect("first writer");
            lease
                .write_scratch(OsStr::new(WAL_MANIFEST_FILE), b"partial")
                .expect("scratch");
            drop(lease);
            let directory = root.join(name);
            fs::create_dir_all(&directory).expect("fixture");
            let note = directory.join("note.txt");
            fs::write(&note, b"keep").expect("note");
            let answer = acquire_writer_epoch_lock(&log);
            assert_eq!(fs::read(&note).expect("foreign note must survive"), b"keep");
            assert!(answer.is_err(), "{name}");
            assert_eq!(
                fs::read(root.join(WAL_LEASE_SCRATCH_DIR).join(WAL_MANIFEST_FILE))
                    .expect("no partial cleanup"),
                b"partial"
            );
            fs::remove_dir_all(root).expect("fixture");
        }
    }

    #[test]
    fn a_lease_whose_lock_file_moved_writes_no_file_and_the_next_one_clears_scratch() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        let log = Arc::new(log);
        let lease = acquire_writer_epoch_lock(&log).expect("first writer");
        log.rename_to(Path::new(WAL_LOCK_FILE), &log, Path::new("moved.lock"))
            .expect("move the lock file");
        let unavailable = Err(WalStoreError::WriterEpochLeaseUnavailable);
        let target = Path::new("target");
        assert_eq!(replace_file(&lease, target, b"late"), unavailable);
        assert_eq!(
            start_segment(&lease, WalSegmentId::from_raw(1), &mut Vec::new()),
            unavailable
        );
        assert!(!log.exists(target).expect("look"));
        assert!(!log.exists(Path::new(WAL_SEGMENTS_DIR)).expect("look"));

        lease
            .write_scratch(OsStr::new(WAL_MANIFEST_FILE), b"scratch")
            .expect("own scratch");
        let scratch = [
            WAL_EARLIER_TEMPORARIES[0],
            WAL_EARLIER_TEMPORARIES[1],
            "segment-1.ecwal.rewrite-tmp",
        ];
        for path in scratch {
            log.create_new(Path::new(path)).expect("earlier scratch");
        }
        let _next = acquire_writer_epoch_lock(&log).expect("next writer");
        for path in scratch {
            assert!(!log.exists(Path::new(path)).expect("look"), "{path}");
        }
        let left = log.entries(Path::new(WAL_LEASE_SCRATCH_DIR));
        assert_eq!(
            left.expect("entries"),
            [Path::new(WAL_LEASE_SCRATCH_DIR).join(SCRATCH_MARKER)]
        );
        fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
    }

    /// An earlier holder uses the same names as the later one. It has its
    /// scratch file ready before the later lease, or writes it after.
    #[test]
    fn an_earlier_holder_puts_no_scratch_file_over_a_newer_file() {
        let segment = canonical_segment_relative_path(WalSegmentId::from_raw(1));
        let manifest = Path::new(WAL_MANIFEST_FILE);
        let ledger = Path::new(WAL_WRITER_EPOCH_LEDGER_FILE);
        for path in [manifest, ledger, &segment] {
            for back in [false, true] {
                let root = scratch_root();
                let log = LogDirectory::open(&root).expect("open").expect("present");
                let log = Arc::new(log);
                log.create_directory(Path::new(WAL_SEGMENTS_DIR))
                    .expect("segments");
                let (lock, moved) = (Path::new(WAL_LOCK_FILE), Path::new("moved.lock"));
                let name = scratch_name(path);
                let taken_over = Err(WalStoreError::WriterEpochLeaseUnavailable);

                let earlier = acquire_writer_epoch_lock(&log).expect("earlier writer");
                earlier.write_scratch(name, b"older").expect("own scratch");
                log.rename_to(lock, &log, moved).expect("move the lock");
                let later = acquire_writer_epoch_lock(&log).expect("later writer");
                assert_eq!(earlier.publish_scratch(name, path), taken_over);

                later.write_scratch(name, b"newer").expect("own scratch");
                if back {
                    log.rename_to(moved, &log, lock).expect("put it back");
                }
                assert_eq!(earlier.write_scratch(name, b"older"), taken_over);
                assert_eq!(earlier.publish_scratch(name, path), taken_over);
                later.publish_scratch(name, path).expect("publish");
                assert_eq!(earlier.publish_scratch(name, path), taken_over);
                assert_eq!(earlier.take_away(name, path), taken_over);
                assert_eq!(log.read(path).expect("read"), b"newer");
                fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
            }
        }
    }

    /// The later writer has frames without a commit in the first segment when
    /// the earlier one goes on. A second segment would make them damage.
    #[test]
    fn an_earlier_holder_starts_no_segment_after_its_last_check() {
        let segment = WalSegmentId::from_raw(2);
        let path = canonical_segment_relative_path(segment);
        for back in [false, true] {
            let root = scratch_root();
            let log = LogDirectory::open(&root).expect("open").expect("present");
            let log = Arc::new(log);
            let (lock, moved) = (Path::new(WAL_LOCK_FILE), Path::new("moved.lock"));
            let earlier = acquire_writer_epoch_lock(&log).expect("earlier writer");
            let mut later = None;
            let answer = start_segment_in_steps(&earlier, segment, &mut Vec::new(), || {
                log.rename_to(lock, &log, moved).expect("move the lock");
                later = Some(acquire_writer_epoch_lock(&log).expect("later writer"));
                if back {
                    log.rename_to(moved, &log, lock).expect("put it back");
                }
            });
            assert!(later.is_some(), "the later writer has its lease");
            assert_eq!(answer, Err(WalStoreError::WriterEpochLeaseUnavailable));
            assert!(!log.exists(&path).expect("look"));
            fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
        }
    }

    /// Another lease is taken between the making of the scratch directory and
    /// its opening. At most one of the two can put a file in place.
    #[test]
    fn two_leases_do_not_open_one_scratch_directory() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        let log = Arc::new(log);
        let mut later = None;
        let earlier = replace_lease_scratch_opening_with(&log, |directory, made| {
            later = Some(acquire_writer_epoch_lock(&log).expect("later writer"));
            directory.open_directory(made)
        });
        let later = later.expect("taken");
        let makes = |scratch: &LogDirectory, name| scratch.create_new(Path::new(name)).is_ok();
        let earlier = earlier.is_ok_and(|scratch| makes(&scratch, "one"));
        let later = makes(&later.scratch, "two");
        assert!(!(earlier && later), "both can write");
        assert!(earlier || later, "nobody can write");
        fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
    }

    /// The new directory cannot be opened. It does not stay, so that a lease
    /// that is tried again and again leaves nothing.
    #[test]
    fn a_scratch_directory_that_cannot_be_opened_is_removed() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        for _ in 0..2 {
            let answer = replace_lease_scratch_opening_with(&log, |log, made| {
                assert!(log.exists(made)?, "it was made");
                Err(std::io::ErrorKind::PermissionDenied.into())
            });
            let error = answer.map(|_| ()).expect_err("opened").to_string();
            assert!(error.contains(WAL_LEASE_SCRATCH_DIR), "{error}");
            let left = log.entries(Path::new("")).expect("entries");
            assert_eq!(left, Vec::<PathBuf>::new());
        }
        replace_lease_scratch(&log).expect("the next lease");
        fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
    }

    /// The new directory permits nothing. macOS does not open it for a user
    /// other than root. Linux opens it for every user, because the handle only
    /// names the directory (`O_PATH`). No numbered directory stays either way,
    /// and what was opened is the scratch directory of the lease.
    #[cfg(unix)]
    #[test]
    fn a_scratch_directory_without_permissions_leaves_no_numbered_one() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch_root();
        let scratch_path = Path::new(WAL_LEASE_SCRATCH_DIR);
        let set_mode = |path: &Path, mode| {
            fs::set_permissions(root.join(path), fs::Permissions::from_mode(mode)).expect("mode");
        };
        let log = LogDirectory::open(&root).expect("open").expect("present");
        for _ in 0..2 {
            let answer = replace_lease_scratch_opening_with(&log, |log, made| {
                set_mode(made, 0o000);
                log.open_directory(made)
            });
            let left = log.entries(Path::new("")).expect("entries");
            match answer {
                Ok(scratch) => {
                    assert_eq!(left, [scratch_path.to_path_buf()]);
                    set_mode(scratch_path, 0o700);
                    scratch
                        .create_new(Path::new(WAL_MANIFEST_FILE))
                        .expect("make");
                    assert!(log
                        .exists(&scratch_path.join(WAL_MANIFEST_FILE))
                        .expect("look"));
                }
                Err(error) => {
                    assert!(error.to_string().contains(WAL_LEASE_SCRATCH_DIR), "{error}");
                    assert_eq!(left, Vec::<PathBuf>::new());
                }
            }
        }
        fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
    }

    /// The entry changes between its opening and its removal. The files of
    /// what has its name by then stay, and the change does not go unnoticed.
    #[test]
    fn a_scratch_directory_that_is_exchanged_costs_nothing_and_gives_no_lease() {
        let (path, moved) = (Path::new(WAL_LEASE_SCRATCH_DIR), Path::new("moved"));
        for with_file in [false, true] {
            let root = scratch_root();
            let log = LogDirectory::open(&root).expect("open").expect("present");
            log.create_new_directory(path).expect("scratch");
            let file = path.join("file");
            log.create_new(&file).expect("its file");
            let answer = inspect_scratch_directory(
                &log,
                path,
                true,
                LogDirectory::is_one_file_system_with,
                || {
                    log.rename_to(path, &log, moved).expect("move it away");
                    log.create_new_directory(path).expect("another");
                    if with_file {
                        log.create_new(&file).expect("a file");
                    }
                },
            );
            assert_eq!(answer, Err(WalStoreError::WriterEpochLeaseUnavailable));
            assert!(log.exists(&moved.join("file")).expect("original preserved"));
            assert!(log.exists(path).expect("replacement preserved"));
            assert_eq!(log.exists(&file).expect("look"), with_file);
            fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
        }
    }

    #[test]
    fn owner_drop_releases_retained_descriptor_without_releasing_successor() {
        let root = scratch_root();
        let log = LogDirectory::open(&root).expect("open").expect("present");
        let log = Arc::new(log);
        let lease = acquire_writer_epoch_lock(&log).expect("first writer");
        // Model the open-file-description lifetime retained across fork before
        // exec closes inherited descriptors, without relying on race timing.
        let retained = lease.file.try_clone().expect("retained descriptor");
        assert!(matches!(
            acquire_writer_epoch_lock(&log),
            Err(WalStoreError::WriterEpochLeaseUnavailable)
        ));
        drop(lease);
        let successor = acquire_writer_epoch_lock(&log).expect("successor after owner drops");
        assert!(matches!(
            acquire_writer_epoch_lock(&log),
            Err(WalStoreError::WriterEpochLeaseUnavailable)
        ));
        drop(retained);
        assert!(matches!(
            acquire_writer_epoch_lock(&log),
            Err(WalStoreError::WriterEpochLeaseUnavailable)
        ));
        drop(successor);
        drop(acquire_writer_epoch_lock(&log).expect("next successor"));
        fs::remove_dir_all(root).expect("remove only this invocation's scratch directory");
    }
}

/// Scans an in-memory store for recoverable transactions.
pub fn recover_in_memory_store(
    store: &mut InMemoryWalStore,
    mode: RecoveryAccessMode,
) -> Result<RecoveryScanReport, WalRecoveryError> {
    let frames = store.read_frames();
    let commits = store.read_commits();
    let report = recover_from_frames_and_commits(&frames, &commits, mode)?;
    if let (RecoveryAccessMode::Writable, RecoveryTailPosture::TruncatedAfter(lsn)) =
        (mode, report.tail_posture)
    {
        store.truncate_tail_after(lsn)?;
    }
    if (mode, report.tail_posture)
        == (
            RecoveryAccessMode::Writable,
            RecoveryTailPosture::TruncatedAll,
        )
    {
        store.frames.clear();
    }
    Ok(report)
}

/// Recovers committed transactions from frames and commit markers.
pub fn recover_from_frames_and_commits(
    frames: &[WalFrame],
    commits: &[WalTransactionCommit],
    mode: RecoveryAccessMode,
) -> Result<RecoveryScanReport, WalRecoveryError> {
    validate_recovery_frame_order(frames)?;
    let mut recovered = Vec::new();
    let mut last_committed_lsn = None;
    for commit in commits {
        let tx_frames: Vec<WalFrame> = frames
            .iter()
            .filter(|frame| {
                frame.header.transaction_id == commit.transaction_id
                    && frame.header.lsn >= commit.first_lsn
                    && frame.header.lsn <= commit.last_lsn
            })
            .cloned()
            .collect();
        validate_transaction_frames(&tx_frames, commit)?;
        recovered.push(WalRecoveredTransaction {
            commit: commit.clone(),
            frames: tx_frames,
        });
        last_committed_lsn = Some(commit.last_lsn);
    }
    let tail_exists = frames
        .iter()
        .any(|frame| last_committed_lsn.is_none_or(|lsn| frame.header.lsn > lsn));
    let tail_posture = match (tail_exists, mode, last_committed_lsn) {
        (false, _, _) => RecoveryTailPosture::Clean,
        (true, RecoveryAccessMode::Writable, Some(lsn)) => RecoveryTailPosture::TruncatedAfter(lsn),
        (true, RecoveryAccessMode::ReadOnly, Some(lsn)) => {
            RecoveryTailPosture::WouldTruncateAfter(lsn)
        }
        (true, RecoveryAccessMode::Writable, None) => RecoveryTailPosture::TruncatedAll,
        (true, RecoveryAccessMode::ReadOnly, None) => RecoveryTailPosture::WouldTruncateAll,
    };
    Ok(RecoveryScanReport {
        transactions: recovered,
        tail_posture,
    })
}

fn validate_recovery_frame_order(frames: &[WalFrame]) -> Result<(), WalValidationError> {
    let mut sorted = frames.iter().collect::<Vec<_>>();
    sorted.sort_by_key(|frame| frame.header.lsn);
    let mut previous_lsn: Option<Lsn> = None;
    for frame in sorted {
        frame.validate_integrity()?;
        if let Some(previous) = previous_lsn {
            let expected = previous
                .checked_next()
                .ok_or(WalValidationError::LsnContinuityMismatch)?;
            if frame.header.lsn != expected {
                return Err(WalValidationError::LsnContinuityMismatch);
            }
        }
        previous_lsn = Some(frame.header.lsn);
    }
    Ok(())
}

/// Builds a submission acceptance transaction.
pub fn build_submission_acceptance_transaction(
    mut builder: WalTransactionBuilder,
    record: SubmissionAcceptanceRecord,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    push_submission_acceptance_records(&mut builder, record)?;
    builder.commit(affected_frontiers)
}

fn push_submission_acceptance_records(
    builder: &mut WalTransactionBuilder,
    record: SubmissionAcceptanceRecord,
) -> Result<(), WalBuildError> {
    builder.push_record(
        WalRecordKind::SubmissionAcceptedRecorded,
        record.to_payload_bytes(),
    )?;
    builder.push_record(
        WalRecordKind::SubmissionAcceptanceEvidenceRecorded,
        record.acceptance_evidence_digest.to_vec(),
    )?;
    Ok(())
}

/// Builds a submission acceptance transaction with replayable envelope material.
pub fn build_submission_acceptance_with_material_transaction(
    mut builder: WalTransactionBuilder,
    record: SubmissionAcceptanceRecord,
    material: WalSubmissionEnvelopeRecord,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    if record.submission_id != material.submission_id
        || record.canonical_envelope_digest != material.canonical_envelope_digest
    {
        return Err(WalBuildError::SubmissionMaterialMismatch);
    }
    push_submission_acceptance_records(&mut builder, record)?;
    builder.push_record(
        WalRecordKind::SubmissionEnvelopeRetained,
        material.to_payload_bytes(),
    )?;
    builder.commit(affected_frontiers)
}

/// Builds a scheduler-owned tick transaction.
pub fn build_tick_transaction(
    mut builder: WalTransactionBuilder,
    receipt: TickReceiptRecord,
    correlation: WalReceiptCorrelationRecord,
    state_delta_digest: Hash,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    push_tick_receipt_records(&mut builder, receipt, &correlation)?;
    builder.push_record(
        WalRecordKind::RuntimeStateDeltaRecorded,
        state_delta_digest.to_vec(),
    )?;
    builder.commit(affected_frontiers)
}

/// Builds a scheduler-owned tick transaction with replayable state-delta material.
pub fn build_replayable_tick_transaction(
    builder: WalTransactionBuilder,
    receipt: TickReceiptRecord,
    correlation: WalReceiptCorrelationRecord,
    retained_state_delta_bytes: Vec<u8>,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    build_replayable_tick_batch_transaction(
        builder,
        vec![(receipt, correlation, None)],
        retained_state_delta_bytes,
        affected_frontiers,
    )
}

/// Builds one scheduler-owned Tick transaction with one or more per-Action
/// receipt correlations and exactly one replayable state consequence.
pub(crate) fn build_replayable_tick_batch_transaction(
    mut builder: WalTransactionBuilder,
    receipts: Vec<(
        TickReceiptRecord,
        WalReceiptCorrelationRecord,
        Option<Vec<u8>>,
    )>,
    retained_state_delta_bytes: Vec<u8>,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    let action_outcome_count = receipts
        .iter()
        .filter(|(_, _, action_outcome)| action_outcome.is_some())
        .count();
    if action_outcome_count != 0 && action_outcome_count != receipts.len() {
        return Err(WalBuildError::TickBatchActionOutcomeShapeMismatch);
    }
    let state_delta = WalRuntimeStateDeltaRecord::from_payload_bytes(&retained_state_delta_bytes)
        .map_err(|_| WalBuildError::RuntimeStateDeltaInvalid)?;
    if receipts.is_empty()
        || receipts.iter().any(|(receipt, correlation, _)| {
            state_delta.receipt_digest() != receipt.receipt_ref.receipt_content_digest
                || receipt.receipt_ref != correlation.receipt_ref
        })
    {
        return Err(WalBuildError::RuntimeStateDeltaReceiptMismatch);
    }
    if action_outcome_count == receipts.len() {
        let receipt_batch =
            TickReceiptBatchRecord::new(receipts.iter().map(|(receipt, _, _)| *receipt).collect())?;
        builder.push_record(
            WalRecordKind::TickReceiptRecorded,
            receipt_batch.to_payload_bytes(),
        )?;
        for (receipt, correlation, action_outcome) in receipts {
            if receipt.receipt_ref != correlation.receipt_ref {
                return Err(WalBuildError::ReceiptCorrelationMismatch);
            }
            builder.push_record(
                WalRecordKind::ReceiptCorrelationRecorded,
                correlation.to_payload_bytes(),
            )?;
            let action_outcome =
                action_outcome.ok_or(WalBuildError::TickBatchActionOutcomeShapeMismatch)?;
            builder.push_record(
                WalRecordKind::ExecutableOperationActionOutcomeRecorded,
                action_outcome,
            )?;
        }
    } else {
        for (receipt, correlation, _) in receipts {
            push_tick_receipt_records(&mut builder, receipt, &correlation)?;
        }
    }
    builder.push_record(
        WalRecordKind::RuntimeStateDeltaRecorded,
        retained_state_delta_bytes,
    )?;
    builder.commit(affected_frontiers)
}

/// Builds one attempt transaction (ruling C016 N1 rule 1): a `SchedulerTick`
/// whose only frame is `ActionAttemptRecorded`, advancing only the
/// `ActionAttemptIndex` frontier.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn build_action_attempt_transaction(
    mut builder: WalTransactionBuilder,
    attempt_payload: Vec<u8>,
    affected_frontier: AffectedFrontier,
) -> Result<WalCommittedTransaction, WalBuildError> {
    builder.push_record(WalRecordKind::ActionAttemptRecorded, attempt_payload)?;
    builder.commit(vec![affected_frontier])
}

/// Builds one admission refusal transaction (ruling C016 N2 rule 8): a
/// `SubmissionIntake` whose only frame is `ActionAdmissionRefusalRecorded`,
/// advancing only the `SubmissionQueue` frontier.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn build_action_admission_refusal_transaction(
    mut builder: WalTransactionBuilder,
    refusal_payload: Vec<u8>,
    affected_frontier: AffectedFrontier,
) -> Result<WalCommittedTransaction, WalBuildError> {
    builder.push_record(
        WalRecordKind::ActionAdmissionRefusalRecorded,
        refusal_payload,
    )?;
    builder.commit(vec![affected_frontier])
}

/// Builds one runtime-owner installation transaction for exact executable meaning.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn build_executable_operation_installation_transaction(
    mut builder: WalTransactionBuilder,
    retained_installation_bytes: Vec<u8>,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    builder.push_record(
        WalRecordKind::ExecutableOperationPackageInstalled,
        retained_installation_bytes,
    )?;
    builder.commit(affected_frontiers)
}

/// Builds one execution-kernel-owned executable-operation commit transaction.
///
/// This transaction is separate from the legacy scheduler-tick record shape.
/// Its execution-kernel-owned state-delta record remains the replayable
/// provenance carrier; the operation record carries the additional typed
/// executable-semantics receipt.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn build_executable_operation_tick_transaction(
    mut builder: WalTransactionBuilder,
    retained_execution_bytes: Vec<u8>,
    retained_state_delta_bytes: Vec<u8>,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    WalRuntimeStateDeltaRecord::from_payload_bytes(&retained_state_delta_bytes)
        .map_err(|_| WalBuildError::RuntimeStateDeltaInvalid)?;
    builder.push_record(
        WalRecordKind::ExecutableOperationExecutionRecorded,
        retained_execution_bytes,
    )?;
    builder.push_record(
        WalRecordKind::ExecutableOperationStateDeltaRecorded,
        retained_state_delta_bytes,
    )?;
    builder.commit(affected_frontiers)
}

fn push_tick_receipt_records(
    builder: &mut WalTransactionBuilder,
    receipt: TickReceiptRecord,
    correlation: &WalReceiptCorrelationRecord,
) -> Result<(), WalBuildError> {
    if receipt.receipt_ref != correlation.receipt_ref {
        return Err(WalBuildError::ReceiptCorrelationMismatch);
    }
    builder.push_record(
        WalRecordKind::TickReceiptRecorded,
        receipt.to_payload_bytes(),
    )?;
    builder.push_record(
        WalRecordKind::ReceiptCorrelationRecorded,
        correlation.to_payload_bytes(),
    )?;
    Ok(())
}

/// Builds one atomic Echo-owned causal-anchor admission transaction.
#[cfg(any(test, feature = "trusted_runtime"))]
pub(crate) fn build_causal_anchor_admission_transaction(
    mut builder: WalTransactionBuilder,
    claim: CausalAnchorClaim,
    support_policy_digest: Hash,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    if !builder.frames.is_empty() {
        return Err(WalBuildError::CausalAnchorAdmissionRequiresEmptyTransaction);
    }
    if affected_frontiers.len() != 1
        || affected_frontiers[0].kind != AffectedFrontierKind::CausalAnchorIndex
    {
        return Err(WalBuildError::CausalAnchorAdmissionFrontierMismatch);
    }
    let (fact, receipt) = prepare_causal_anchor_admission(
        claim,
        support_policy_digest,
        builder.writer_epoch.as_hash(),
        builder.transaction_id.as_hash(),
        builder.next_lsn.as_u64(),
    );
    builder.push_record(
        WalRecordKind::CausalAnchorFactRecorded,
        fact.to_payload_bytes(),
    )?;
    builder.push_record(
        WalRecordKind::CausalAnchorAdmissionReceiptRecorded,
        receipt.to_payload_bytes(),
    )?;
    builder.commit(affected_frontiers)
}

/// Builds a retained reading transaction.
pub fn build_retained_reading_transaction(
    mut builder: WalTransactionBuilder,
    material: &[RetainedMaterialRecord],
    reading: ReadingRefRecord,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    for record in material {
        builder.push_record(
            WalRecordKind::RetainedMaterialRefRecorded,
            record.to_payload_bytes(),
        )?;
    }
    builder.push_record(
        WalRecordKind::ReadingEnvelopeRetained,
        reading.to_payload_bytes(),
    )?;
    builder.commit(affected_frontiers)
}

#[cfg(any(test, feature = "host_test"))]
/// Builds a topology-intent transaction from typed topology evidence records.
pub fn build_topology_intent_transaction(
    mut builder: WalTransactionBuilder,
    records: &[TopologyIntentRecord],
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    for record in records {
        builder.push_record(record.record_kind(), record.to_payload_bytes())?;
    }
    builder.commit(affected_frontiers)
}

#[cfg(any(test, feature = "host_test"))]
/// Builds a checkpoint publication transaction.
pub fn build_checkpoint_publication_transaction(
    mut builder: WalTransactionBuilder,
    publication: CheckpointPublicationRecord,
    affected_frontiers: Vec<AffectedFrontier>,
) -> Result<WalCommittedTransaction, WalBuildError> {
    builder.push_record(
        WalRecordKind::CheckpointPublicationRecorded,
        publication.to_payload_bytes(),
    )?;
    builder.commit(affected_frontiers)
}

/// Writes a checkpoint file through an atomic temp-file + rename protocol.
///
/// This is a local filesystem helper for checkpoint material, not causal
/// history authority. A checkpoint remains a replay accelerator and must still
/// validate against committed WAL history before recovery uses it.
pub fn write_checkpoint_record_atomic(
    path: impl AsRef<Path>,
    checkpoint: &CheckpointRecord,
) -> Result<(), WalCheckpointIoError> {
    write_checkpoint_record_atomic_with_evidence(path, checkpoint).map(|_| ())
}

/// Writes a checkpoint file and returns strict filesystem sync evidence.
pub fn write_checkpoint_record_atomic_with_evidence(
    path: impl AsRef<Path>,
    checkpoint: &CheckpointRecord,
) -> Result<Vec<FilesystemSyncEvidence>, WalCheckpointIoError> {
    let path = path.as_ref();
    let parent = path
        .parent()
        .ok_or(WalCheckpointIoError::MissingParentDirectory)?;
    fs::create_dir_all(parent)?;
    let temp_path = checkpoint_temp_path(path)?;
    let bytes = checkpoint_file_bytes(checkpoint);
    {
        let mut file = File::create(&temp_path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    fs::rename(&temp_path, path)?;
    sync_directory(parent)?;
    Ok(vec![
        FilesystemSyncEvidence::unscoped(FilesystemSyncBoundary::CheckpointTempFileSynced),
        FilesystemSyncEvidence::unscoped(FilesystemSyncBoundary::CheckpointRenamedDirectorySynced),
    ])
}

/// Reads a checkpoint file written by [`write_checkpoint_record_atomic`].
pub fn read_checkpoint_record(
    path: impl AsRef<Path>,
) -> Result<CheckpointRecord, WalCheckpointIoError> {
    let mut bytes = Vec::new();
    File::open(path.as_ref())?.read_to_end(&mut bytes)?;
    parse_checkpoint_file_bytes(&bytes)
}

/// One causal-anchor admission observed in a structurally valid WAL report.
///
/// This type preserves fact, receipt, and remote WAL coordinates without
/// conferring local Echo admission authority. Arbitrary recovery reports and
/// imported segment material can produce observations, never sealed local
/// admissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedCausalAnchorAdmission {
    fact: CausalAnchorFact,
    receipt: CausalAnchorAdmissionReceipt,
    transaction_id: WalTransactionId,
    committed_lsn: Lsn,
    commit_digest: Hash,
}

impl ObservedCausalAnchorAdmission {
    pub(crate) const fn from_validated_wal_evidence(
        fact: CausalAnchorFact,
        receipt: CausalAnchorAdmissionReceipt,
        transaction_id: WalTransactionId,
        committed_lsn: Lsn,
        commit_digest: Hash,
    ) -> Self {
        Self {
            fact,
            receipt,
            transaction_id,
            committed_lsn,
            commit_digest,
        }
    }

    /// Returns the observed causal-anchor fact.
    #[must_use]
    pub const fn fact(&self) -> &CausalAnchorFact {
        &self.fact
    }

    /// Returns the observed admission receipt.
    #[must_use]
    pub const fn receipt(&self) -> &CausalAnchorAdmissionReceipt {
        &self.receipt
    }

    /// Returns the observed WAL transaction identity.
    #[must_use]
    pub const fn transaction_id(&self) -> WalTransactionId {
        self.transaction_id
    }

    /// Returns the observed committed LSN.
    #[must_use]
    pub const fn committed_lsn(&self) -> Lsn {
        self.committed_lsn
    }

    /// Returns the observed commit-marker digest.
    #[must_use]
    pub const fn commit_digest(&self) -> &Hash {
        &self.commit_digest
    }
}

/// One causal-anchor admission reconstructed from trusted local WAL authority.
///
/// Committed coordinates are read-only evidence. External code cannot rebuild
/// this type with substituted WAL coordinates:
///
/// ```compile_fail
/// use warp_core::{
///     causal_wal::{Lsn, WalTransactionId},
///     RecoveredCausalAnchorAdmission,
/// };
///
/// fn substitute_coordinates(
///     genuine: RecoveredCausalAnchorAdmission,
/// ) -> RecoveredCausalAnchorAdmission {
///     RecoveredCausalAnchorAdmission {
///         fact: genuine.fact,
///         receipt: genuine.receipt,
///         transaction_id: WalTransactionId::from_hash([0; 32]),
///         committed_lsn: Lsn::from_raw(0),
///         commit_digest: [0; 32],
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredCausalAnchorAdmission {
    observation: ObservedCausalAnchorAdmission,
}

impl RecoveredCausalAnchorAdmission {
    #[cfg(feature = "trusted_runtime")]
    pub(crate) const fn from_committed_wal_evidence(
        fact: CausalAnchorFact,
        receipt: CausalAnchorAdmissionReceipt,
        transaction_id: WalTransactionId,
        committed_lsn: Lsn,
        commit_digest: Hash,
    ) -> Self {
        Self {
            observation: ObservedCausalAnchorAdmission::from_validated_wal_evidence(
                fact,
                receipt,
                transaction_id,
                committed_lsn,
                commit_digest,
            ),
        }
    }

    #[cfg(any(test, feature = "trusted_runtime"))]
    pub(crate) const fn from_observation(observation: ObservedCausalAnchorAdmission) -> Self {
        Self { observation }
    }

    /// Returns this trusted admission as observation-only evidence.
    #[must_use]
    pub const fn observation(&self) -> &ObservedCausalAnchorAdmission {
        &self.observation
    }

    /// Returns the Echo-admitted causal-anchor fact.
    #[must_use]
    pub const fn fact(&self) -> &CausalAnchorFact {
        self.observation.fact()
    }

    /// Returns the admission receipt committed atomically with the fact.
    #[must_use]
    pub const fn receipt(&self) -> &CausalAnchorAdmissionReceipt {
        self.observation.receipt()
    }

    /// Returns the WAL transaction that ordered the admission.
    #[must_use]
    pub const fn transaction_id(&self) -> WalTransactionId {
        self.observation.transaction_id()
    }

    /// Returns the last committed LSN of the admission transaction.
    #[must_use]
    pub const fn committed_lsn(&self) -> Lsn {
        self.observation.committed_lsn()
    }

    /// Returns the admission transaction's commit-marker digest.
    #[must_use]
    pub const fn commit_digest(&self) -> &Hash {
        self.observation.commit_digest()
    }
}

impl From<&RecoveredCausalAnchorAdmission> for ObservedCausalAnchorAdmission {
    fn from(admission: &RecoveredCausalAnchorAdmission) -> Self {
        admission.observation.clone()
    }
}

/// Observes fully committed and internally consistent causal-anchor evidence.
///
/// The returned values do not confer local Echo admission authority. Trusted
/// local WAL recovery seals the same validated evidence through a private path.
pub fn observe_causal_anchor_admissions(
    report: &RecoveryScanReport,
) -> Result<Vec<ObservedCausalAnchorAdmission>, WalRecoveryIndexError> {
    let mut admissions = Vec::new();
    for transaction in &report.transactions {
        if transaction.commit.transaction_kind != WalTransactionKind::CausalAnchorAdmission {
            continue;
        }
        let fact_frame = unique_causal_anchor_frame(
            transaction,
            WalRecordKind::CausalAnchorFactRecorded,
            CausalAnchorFrameRole::Fact,
        )?;
        let receipt_frame = unique_causal_anchor_frame(
            transaction,
            WalRecordKind::CausalAnchorAdmissionReceiptRecorded,
            CausalAnchorFrameRole::Receipt,
        )?;
        if transaction.frames.len() != 2
            || transaction.frames[0].header.record_kind != WalRecordKind::CausalAnchorFactRecorded
            || transaction.frames[1].header.record_kind
                != WalRecordKind::CausalAnchorAdmissionReceiptRecorded
        {
            return Err(
                WalRecoveryIndexError::NonCanonicalCausalAnchorAdmissionFrameOrder {
                    transaction_id: transaction.commit.transaction_id,
                },
            );
        }
        let fact = CausalAnchorFact::from_payload_bytes(&fact_frame.payload.canonical_bytes)?;
        let receipt = CausalAnchorAdmissionReceipt::from_payload_bytes(
            &receipt_frame.payload.canonical_bytes,
        )?;
        validate_causal_anchor_admission_evidence(&fact, &receipt)?;
        if receipt.writer_epoch_id() != &transaction.commit.writer_epoch.as_hash()
            || receipt.wal_transaction_id() != &transaction.commit.transaction_id.as_hash()
            || receipt.wal_first_lsn() != transaction.commit.first_lsn.as_u64()
        {
            return Err(WalRecoveryIndexError::CausalAnchorPayload(
                CausalAnchorError::AdmissionEvidenceMismatch,
            ));
        }
        admissions.push(ObservedCausalAnchorAdmission::from_validated_wal_evidence(
            fact,
            receipt,
            transaction.commit.transaction_id,
            transaction.commit.last_lsn,
            transaction.commit.commit_digest,
        ));
    }
    Ok(admissions)
}

/// Observation-only anchor evidence after validating its exact WAL history.
///
/// This traversal does not confer local admission authority. It centralizes the
/// basis, frontier, and identity checks shared by trusted recovery and WSC
/// import validation.
#[derive(Clone, Debug)]
pub(crate) struct ValidatedCausalAnchorHistory {
    pub(crate) admissions: Vec<(ObservedCausalAnchorAdmission, usize)>,
    #[cfg(feature = "trusted_runtime")]
    pub(crate) causal_history_frontiers: Vec<CausalFrontierRef>,
    #[cfg(feature = "trusted_runtime")]
    pub(crate) causal_anchor_frontier_digest: Hash,
}

pub(crate) fn validate_recovered_causal_anchor_history(
    report: &RecoveryScanReport,
) -> Result<ValidatedCausalAnchorHistory, WalRecoveryIndexError> {
    let recovered = observe_causal_anchor_admissions(report)?;
    let mut by_transaction = recovered
        .into_iter()
        .map(|admission| (admission.transaction_id(), admission))
        .collect::<BTreeMap<_, _>>();
    let mut seen_anchor_ids = BTreeSet::new();
    let mut admissions = Vec::new();
    let mut current_frontier = causal_history_genesis_frontier_digest();
    let mut current_causal_anchor_frontier = causal_anchor_genesis_frontier_digest();
    #[cfg(feature = "trusted_runtime")]
    let mut frontiers = vec![CausalFrontierRef::from_digest(current_frontier)];

    for (index, transaction) in report.transactions.iter().enumerate() {
        let basis_before = CausalFrontierRef::from_digest(current_frontier);
        let next_frontier = logical_causal_history_frontier_digest(
            current_frontier,
            transaction.commit.transaction_kind,
            &transaction.frames,
        );
        #[cfg(feature = "trusted_runtime")]
        let basis_after = CausalFrontierRef::from_digest(next_frontier);
        if transaction.commit.transaction_kind == WalTransactionKind::CausalAnchorAdmission {
            let admission = by_transaction
                .remove(&transaction.commit.transaction_id)
                .ok_or(WalRecoveryIndexError::CausalAnchorAdmissionMissing {
                    transaction_id: transaction.commit.transaction_id,
                })?;
            let claimed_basis = admission.fact().claim().basis_frontier();
            if claimed_basis != &basis_before {
                return Err(WalRecoveryIndexError::CausalAnchorBasisMismatch {
                    transaction_id: transaction.commit.transaction_id,
                    claimed: claimed_basis.frontier_digest,
                    recovered: basis_before.frontier_digest,
                });
            }
            let next_causal_anchor_frontier = causal_anchor_frontier_digest_from_evidence(
                current_causal_anchor_frontier,
                admission.fact(),
                admission.receipt(),
            );
            let expected_frontiers_root = affected_frontiers_root(&[AffectedFrontier {
                kind: AffectedFrontierKind::CausalAnchorIndex,
                before_digest: current_causal_anchor_frontier,
                after_digest: next_causal_anchor_frontier,
            }]);
            if transaction.commit.affected_frontiers_root != expected_frontiers_root {
                return Err(WalRecoveryIndexError::CausalAnchorFrontierMismatch {
                    transaction_id: transaction.commit.transaction_id,
                    expected: expected_frontiers_root,
                    actual: transaction.commit.affected_frontiers_root,
                });
            }
            current_causal_anchor_frontier = next_causal_anchor_frontier;
            let anchor_id = *admission.fact().anchor_id();
            if !seen_anchor_ids.insert(anchor_id) {
                return Err(WalRecoveryIndexError::CausalAnchorIdConflict { anchor_id });
            }
            admissions.push((admission, index));
        }
        current_frontier = next_frontier;
        #[cfg(feature = "trusted_runtime")]
        frontiers.push(basis_after);
    }

    Ok(ValidatedCausalAnchorHistory {
        admissions,
        #[cfg(feature = "trusted_runtime")]
        causal_history_frontiers: frontiers,
        #[cfg(feature = "trusted_runtime")]
        causal_anchor_frontier_digest: current_causal_anchor_frontier,
    })
}

pub(crate) fn trusted_runtime_wal_digest(label: &str) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(label.as_bytes());
    hasher.finalize().into()
}

pub(crate) fn causal_history_genesis_frontier_digest() -> Hash {
    trusted_runtime_wal_digest("causal-history-frontier:genesis")
}

pub(crate) fn causal_anchor_genesis_frontier_digest() -> Hash {
    trusted_runtime_wal_digest("causal-anchor-frontier:genesis")
}

pub(crate) fn logical_causal_history_frontier_digest(
    previous: Hash,
    transaction_kind: WalTransactionKind,
    frames: &[WalFrame],
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime:causal-history-frontier:v1\0");
    hasher.update(&previous);
    hasher.update(&[transaction_kind.stable_code()]);
    hasher.update(&(frames.len() as u64).to_le_bytes());
    for frame in frames {
        hasher.update(&frame.header.payload_schema_id.as_hash());
        hasher.update(&frame.header.payload_schema_version.to_le_bytes());
        hasher.update(&frame.header.canonical_encoding_version.to_le_bytes());
        hasher.update(&frame.header.digest_domain);
        hasher.update(&frame.payload.digest());
    }
    hasher.finalize().into()
}

pub(crate) fn causal_anchor_frontier_digest_from_evidence(
    previous: Hash,
    fact: &CausalAnchorFact,
    receipt: &CausalAnchorAdmissionReceipt,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime:causal-anchor-frontier:v1\0");
    hasher.update(&previous);
    hasher.update(fact.anchor_digest());
    hasher.update(receipt.receipt_id().as_bytes());
    hasher.finalize().into()
}

#[cfg(test)]
pub(crate) fn recover_causal_anchor_admissions(
    report: &RecoveryScanReport,
) -> Result<Vec<RecoveredCausalAnchorAdmission>, WalRecoveryIndexError> {
    Ok(observe_causal_anchor_admissions(report)?
        .into_iter()
        .map(RecoveredCausalAnchorAdmission::from_observation)
        .collect())
}

#[derive(Clone, Copy)]
enum CausalAnchorFrameRole {
    Fact,
    Receipt,
}

fn unique_causal_anchor_frame(
    transaction: &WalRecoveredTransaction,
    record_kind: WalRecordKind,
    role: CausalAnchorFrameRole,
) -> Result<&WalFrame, WalRecoveryIndexError> {
    let mut matching = transaction
        .frames
        .iter()
        .filter(|frame| frame.header.record_kind == record_kind);
    let Some(frame) = matching.next() else {
        return Err(match role {
            CausalAnchorFrameRole::Fact => WalRecoveryIndexError::MissingCausalAnchorFactFrame {
                transaction_id: transaction.commit.transaction_id,
            },
            CausalAnchorFrameRole::Receipt => {
                WalRecoveryIndexError::MissingCausalAnchorAdmissionReceiptFrame {
                    transaction_id: transaction.commit.transaction_id,
                }
            }
        });
    };
    if matching.next().is_some() {
        return Err(match role {
            CausalAnchorFrameRole::Fact => WalRecoveryIndexError::DuplicateCausalAnchorFactFrame {
                transaction_id: transaction.commit.transaction_id,
            },
            CausalAnchorFrameRole::Receipt => {
                WalRecoveryIndexError::DuplicateCausalAnchorAdmissionReceiptFrame {
                    transaction_id: transaction.commit.transaction_id,
                }
            }
        });
    }
    Ok(frame)
}

/// Recovers submission posture from committed WAL transactions.
pub fn recover_submission_index(
    report: &RecoveryScanReport,
) -> Result<RecoveredSubmissionIndex, WalRecoveryIndexError> {
    let mut index = RecoveredSubmissionIndex::default();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            match frame.header.record_kind {
                WalRecordKind::SubmissionAcceptedRecorded => {
                    let record = SubmissionAcceptanceRecord::from_payload_bytes(
                        &frame.payload.canonical_bytes,
                    )?;
                    index.insert_acceptance_record(record)?;
                }
                WalRecordKind::TickReceiptRecorded => {
                    for receipt in decode_tick_receipt_records(&frame.payload.canonical_bytes)? {
                        index.apply_tick_receipt_record(receipt)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(index)
}

/// Recovers receipt correlations from committed WAL transactions.
pub fn recover_receipt_index(
    report: &RecoveryScanReport,
) -> Result<RecoveredReceiptIndex, WalRecoveryIndexError> {
    let mut index = RecoveredReceiptIndex::default();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            match frame.header.record_kind {
                WalRecordKind::TickReceiptRecorded => {
                    for receipt in decode_tick_receipt_records(&frame.payload.canonical_bytes)? {
                        index.apply_tick_receipt_record(receipt)?;
                    }
                }
                WalRecordKind::ReceiptCorrelationRecorded => {
                    let correlation = WalReceiptCorrelationRecord::from_payload_bytes(
                        &frame.payload.canonical_bytes,
                    )?;
                    index.apply_correlation_record(correlation)?;
                }
                _ => {}
            }
        }
    }
    Ok(index)
}

/// Recovers retained material and reading indexes from committed WAL transactions.
pub fn recover_retention_index(
    report: &RecoveryScanReport,
) -> Result<RecoveredRetentionIndex, WalRecoveryIndexError> {
    let mut index = RecoveredRetentionIndex::default();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            match frame.header.record_kind {
                WalRecordKind::RetainedMaterialRefRecorded => {
                    let record =
                        RetainedMaterialRecord::from_payload_bytes(&frame.payload.canonical_bytes)?;
                    index
                        .material_by_semantic_coordinate
                        .entry(record.semantic_coordinate_digest)
                        .or_default()
                        .insert(record.material_digest);
                    index
                        .material_by_digest
                        .insert(record.material_digest, record);
                }
                WalRecordKind::ReadingEnvelopeRetained => {
                    let record =
                        ReadingRefRecord::from_payload_bytes(&frame.payload.canonical_bytes)?;
                    index
                        .readings_by_semantic_coordinate
                        .entry(record.semantic_coordinate_digest)
                        .or_default()
                        .insert(record.reading_id);
                    index.reading_by_id.insert(record.reading_id, record);
                }
                _ => {}
            }
        }
    }
    Ok(index)
}

/// Recovers topology indexes from committed WAL transactions.
pub fn recover_topology_index(
    report: &RecoveryScanReport,
) -> Result<RecoveredTopologyIndex, WalRecoveryIndexError> {
    let mut records = Vec::new();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            match frame.header.record_kind {
                WalRecordKind::TopologyStrandForkRecorded => {
                    records.push(TopologyIntentRecord::StrandFork(
                        StrandForkRecord::from_payload_bytes(&frame.payload.canonical_bytes)?,
                    ));
                }
                WalRecordKind::TopologyStrandDropRecorded => {
                    records.push(TopologyIntentRecord::StrandDrop(
                        StrandDropRecord::from_payload_bytes(&frame.payload.canonical_bytes)?,
                    ));
                }
                WalRecordKind::TopologyBraidEventRecorded => {
                    records.push(TopologyIntentRecord::BraidEvent(
                        TopologyBraidEventRecord::from_payload_bytes(
                            &frame.payload.canonical_bytes,
                        )?,
                    ));
                }
                WalRecordKind::TopologyBraidShellRetained => {
                    records.push(TopologyIntentRecord::BraidShell(
                        BraidShellRetentionRecord::from_payload_bytes(
                            &frame.payload.canonical_bytes,
                        )?,
                    ));
                }
                WalRecordKind::TopologySuffixImportRecorded => {
                    records.push(TopologyIntentRecord::SuffixImport(
                        SuffixImportRecord::from_payload_bytes(&frame.payload.canonical_bytes)?,
                    ));
                }
                _ => {}
            }
        }
    }
    RecoveredTopologyIndex::from_topology_records(records)
}

/// Validates retained material references against an available material set.
#[must_use]
pub fn retained_material_obstructions(
    index: &RecoveredRetentionIndex,
    available_material: &BTreeSet<Hash>,
) -> Vec<RetainedMaterialObstruction> {
    let mut obstructions = Vec::new();
    for record in index.material_by_digest.values() {
        if record.posture != EvidenceMaterialPosture::Present
            || !available_material.contains(&record.material_digest)
        {
            let posture = if record.posture == EvidenceMaterialPosture::Present {
                EvidenceMaterialPosture::Missing
            } else {
                record.posture
            };
            obstructions.push(RetainedMaterialObstruction {
                material_digest: record.material_digest,
                kind: record.kind,
                scope: missing_material_scope(record.kind),
                posture,
            });
        }
    }
    obstructions
}

/// Recovers checkpoint publication records from committed WAL transactions.
pub fn recover_checkpoint_publications(
    report: &RecoveryScanReport,
) -> Result<Vec<CheckpointPublicationRecord>, WalRecoveryIndexError> {
    let mut publications = Vec::new();
    for transaction in &report.transactions {
        for frame in &transaction.frames {
            if frame.header.record_kind == WalRecordKind::CheckpointPublicationRecorded {
                publications.push(CheckpointPublicationRecord::from_payload_bytes(
                    &frame.payload.canonical_bytes,
                )?);
            }
        }
    }
    Ok(publications)
}

/// Evaluates whether a checkpoint may be used as a replay accelerator.
#[must_use]
pub fn validate_checkpoint_record(
    checkpoint: &CheckpointRecord,
    report: &RecoveryScanReport,
    publications: &[CheckpointPublicationRecord],
) -> CheckpointValidationPosture {
    let Some(last_lsn) = report.last_committed_lsn() else {
        return CheckpointValidationPosture::Invalid;
    };
    let Some(last_commit_digest) = report.last_commit_digest() else {
        return CheckpointValidationPosture::Invalid;
    };
    if checkpoint.last_included_lsn > last_lsn
        || checkpoint.last_included_commit_digest != last_commit_digest
    {
        return CheckpointValidationPosture::Invalid;
    }
    let checkpoint_digest = checkpoint.checkpoint_digest();
    if publications.iter().any(|publication| {
        publication.checkpoint_id == checkpoint.checkpoint_id
            && publication.checkpoint_digest == checkpoint_digest
    }) {
        CheckpointValidationPosture::PublishedAndUsable
    } else {
        CheckpointValidationPosture::UsableWithoutPublicationRecord
    }
}

/// Evaluates checkpoint publication evidence when checkpoint material may be absent.
#[must_use]
pub fn evaluate_checkpoint_publication(
    publication: &CheckpointPublicationRecord,
    checkpoint: Option<&CheckpointRecord>,
    report: &RecoveryScanReport,
) -> CheckpointValidationPosture {
    let Some(checkpoint) = checkpoint else {
        return CheckpointValidationPosture::PublishedCheckpointMaterialMissing;
    };
    validate_checkpoint_record(checkpoint, report, &[*publication])
}

/// Builds a recovery certificate from recovered committed history.
#[must_use]
pub fn build_recovery_certificate(
    report: &RecoveryScanReport,
    checkpoint_used: Option<Hash>,
    obstruction_count: u64,
    recovered_frontier_root: Hash,
    recovered_indexes_root: Hash,
) -> RecoveryCertificate {
    RecoveryCertificate {
        checkpoint_used,
        first_lsn: report.first_committed_lsn(),
        last_lsn: report.last_committed_lsn(),
        committed_transactions_replayed: len_u64(report.transactions.len()),
        tail_posture: report.tail_posture,
        obstruction_count,
        recovered_frontier_root,
        recovered_indexes_root,
    }
}

/// Computes the stable digest for a recovery certificate.
#[must_use]
pub fn recovery_certificate_digest(certificate: &RecoveryCertificate) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(WAL_RECOVERY_CERTIFICATE_DOMAIN);
    update_optional_projection_digest(&mut h, certificate.checkpoint_used);
    update_optional_lsn(&mut h, certificate.first_lsn);
    update_optional_lsn(&mut h, certificate.last_lsn);
    h.update(&certificate.committed_transactions_replayed.to_le_bytes());
    update_recovery_tail_posture(&mut h, certificate.tail_posture);
    h.update(&certificate.obstruction_count.to_le_bytes());
    h.update(&certificate.recovered_frontier_root);
    h.update(&certificate.recovered_indexes_root);
    h.finalize().into()
}

/// Runs a read-only WAL doctor over an in-memory store.
pub fn doctor_in_memory_store(
    store: &InMemoryWalStore,
) -> Result<WalDoctorReport, WalRecoveryError> {
    let frames = store.read_frames();
    let commits = store.read_commits();
    let report =
        match recover_from_frames_and_commits(&frames, &commits, RecoveryAccessMode::ReadOnly) {
            Ok(report) => report,
            Err(_) => return Ok(obstructed_doctor_report()),
        };
    Ok(doctor_report_from_scan(report, 0, [0; 32], [0; 32]))
}

/// Runs a read-only WAL doctor over an in-memory store and available material set.
pub fn doctor_in_memory_store_with_materials(
    store: &InMemoryWalStore,
    available_material: &BTreeSet<Hash>,
) -> Result<WalDoctorReport, WalRecoveryError> {
    let frames = store.read_frames();
    let commits = store.read_commits();
    let report =
        match recover_from_frames_and_commits(&frames, &commits, RecoveryAccessMode::ReadOnly) {
            Ok(report) => report,
            Err(_) => return Ok(obstructed_doctor_report()),
        };
    let retention = recover_retention_index(&report)?;
    let obstruction_count = retained_material_obstructions(&retention, available_material)
        .into_iter()
        .filter(|obstruction| obstruction.scope != MissingMaterialScope::DiagnosticLoss)
        .count();
    Ok(doctor_report_from_scan(
        report,
        len_u64(obstruction_count),
        [0; 32],
        [0; 32],
    ))
}

fn obstructed_doctor_report() -> WalDoctorReport {
    WalDoctorReport {
        posture: WalDoctorPosture::Obstructed,
        recovery_certificate: RecoveryCertificate {
            checkpoint_used: None,
            first_lsn: None,
            last_lsn: None,
            committed_transactions_replayed: 0,
            tail_posture: RecoveryTailPosture::Clean,
            obstruction_count: 1,
            recovered_frontier_root: [0; 32],
            recovered_indexes_root: [0; 32],
        },
        tail_posture: RecoveryTailPosture::Clean,
    }
}

fn doctor_report_from_scan(
    report: RecoveryScanReport,
    obstruction_count: u64,
    recovered_frontier_root: Hash,
    recovered_indexes_root: Hash,
) -> WalDoctorReport {
    let posture = if obstruction_count > 0 {
        WalDoctorPosture::Obstructed
    } else {
        match report.tail_posture {
            RecoveryTailPosture::Clean => WalDoctorPosture::Recoverable,
            RecoveryTailPosture::WouldTruncateAll | RecoveryTailPosture::WouldTruncateAfter(_) => {
                WalDoctorPosture::RecoverableWithUncommittedTail
            }
            RecoveryTailPosture::TruncatedAll | RecoveryTailPosture::TruncatedAfter(_) => {
                WalDoctorPosture::Obstructed
            }
        }
    };
    let tail_posture = report.tail_posture;
    WalDoctorReport {
        posture,
        recovery_certificate: build_recovery_certificate(
            &report,
            None,
            obstruction_count,
            recovered_frontier_root,
            recovered_indexes_root,
        ),
        tail_posture,
    }
}

/// Minimal recovered state used by the pure replay reducer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveredState {
    /// Applied transaction ids in replay order.
    pub applied_transactions: Vec<WalTransactionId>,
    /// Current frontier digests by frontier kind.
    pub frontiers: BTreeMap<AffectedFrontierKind, Hash>,
}

/// Applies a validated committed transaction to a recovered state.
pub fn apply_committed_transaction(
    mut before: RecoveredState,
    transaction: &WalCommittedTransaction,
) -> Result<RecoveredState, WalReplayError> {
    transaction.validate()?;
    for frontier in &transaction.affected_frontiers {
        if let Some(current) = before.frontiers.get(&frontier.kind) {
            if current != &frontier.before_digest {
                return Err(WalReplayError::FrontierMismatch {
                    kind: frontier.kind,
                    expected: *current,
                    actual: frontier.before_digest,
                });
            }
        }
        before
            .frontiers
            .insert(frontier.kind, frontier.after_digest);
    }
    before
        .applied_transactions
        .push(transaction.commit.transaction_id);
    Ok(before)
}

/// Lints proposed WAL schema terms for app nouns and authority leaks.
pub fn lint_wal_schema_terms<'a>(
    terms: impl IntoIterator<Item = &'a str>,
    forbidden_app_terms: &[&str],
) -> Result<(), WalSchemaLintError> {
    for term in terms {
        for forbidden in forbidden_app_terms {
            if term.contains(forbidden) {
                return Err(WalSchemaLintError::ForbiddenAppNoun {
                    term: term.to_owned(),
                    forbidden: (*forbidden).to_owned(),
                });
            }
        }
        for forbidden in AUTHORITY_LEAK_TERMS {
            if term.contains(forbidden) {
                return Err(WalSchemaLintError::ForbiddenAuthorityLeak {
                    term: term.to_owned(),
                    forbidden: (*forbidden).to_owned(),
                });
            }
        }
        if term.contains("Committed") && term != "WalTransactionCommit" {
            return Err(WalSchemaLintError::RecordNameImpliesCommit {
                term: term.to_owned(),
            });
        }
    }
    Ok(())
}

const AUTHORITY_LEAK_TERMS: &[&str] = &[
    "AppTick",
    "ApplicationReceipt",
    "ClientRuntimeControl",
    "DocumentStateDelta",
];

/// WAL build errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalBuildError {
    /// Transaction already closed.
    #[error("WAL transaction is already closed")]
    TransactionClosed,
    /// Public builders do not carry Echo's causal-anchor admission capability.
    #[error("Echo admission-kernel capability is required")]
    AdmissionKernelCapabilityRequired,
    /// Public builders do not carry Echo's external-action coordinator capability.
    #[error("Echo external-action coordinator capability is required")]
    ExternalActionCoordinatorCapabilityRequired,
    /// Record requires a different append authority.
    #[error(
        "wrong append authority for {record_kind:?}: required {required:?}, actual {actual:?}"
    )]
    WrongAppendAuthority {
        /// Record kind.
        record_kind: WalRecordKind,
        /// Required authority.
        required: WalAppendAuthority,
        /// Actual authority.
        actual: WalAppendAuthority,
    },
    /// LSN overflow.
    #[error("WAL LSN overflow")]
    LsnOverflow,
    /// Transaction-local index overflow.
    #[error("WAL transaction-local index overflow")]
    TransactionLocalIndexOverflow,
    /// Empty transaction.
    #[error("WAL transaction has no records")]
    EmptyTransaction,
    /// Causal-anchor admission must own the entire WAL transaction.
    #[error("causal-anchor admission requires an empty WAL transaction builder")]
    CausalAnchorAdmissionRequiresEmptyTransaction,
    /// Causal-anchor admission must advance exactly one anchor-index frontier.
    #[error("causal-anchor admission requires exactly one causal-anchor index frontier")]
    CausalAnchorAdmissionFrontierMismatch,
    /// Submission acceptance and retained material name different evidence.
    #[error("WAL submission acceptance does not match retained material")]
    SubmissionMaterialMismatch,
    /// Tick receipt and correlation name different causal receipt events.
    #[error("WAL tick receipt does not match its receipt correlation")]
    ReceiptCorrelationMismatch,
    /// Replayable runtime state-delta bytes are not a valid retained record.
    #[error("WAL replayable runtime state delta is invalid")]
    RuntimeStateDeltaInvalid,
    /// Replayable runtime state delta names a different receipt commitment.
    #[error("WAL replayable runtime state delta does not match the tick receipt")]
    RuntimeStateDeltaReceiptMismatch,
    /// A scheduler Tick batch mixes Action and non-Action receipt members.
    #[error("WAL scheduler Tick batch has inconsistent Action outcome framing")]
    TickBatchActionOutcomeShapeMismatch,
    /// A scheduler Tick batch contains no receipt members or spans Ticks.
    #[error("WAL scheduler Tick batch receipt shape is inconsistent")]
    TickBatchReceiptShapeMismatch,
    /// Validation failed.
    #[error(transparent)]
    Validation(#[from] WalValidationError),
}

/// WAL validation errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalValidationError {
    /// A causal-anchor transaction lacks Echo's private admission capability.
    #[error("WAL causal-anchor transaction lacks Echo admission-kernel capability")]
    AdmissionKernelCapabilityRequired,
    /// An external-action transaction lacks Echo's private coordinator capability.
    #[error("WAL external-action transaction lacks Echo coordinator capability")]
    ExternalActionCoordinatorCapabilityRequired,
    /// Frame payload kind does not match header kind.
    #[error("WAL frame record kind mismatch")]
    RecordKindMismatch,
    /// Payload digest mismatch.
    #[error("WAL payload digest mismatch")]
    PayloadDigestMismatch,
    /// Header checksum mismatch.
    #[error("WAL header checksum mismatch")]
    HeaderChecksumMismatch,
    /// Frame checksum mismatch.
    #[error("WAL frame checksum mismatch")]
    FrameChecksumMismatch,
    /// Record kind does not match transaction kind authority.
    #[error("WAL record kind authority does not match transaction kind")]
    RecordAuthorityMismatch,
    /// Causal-anchor admission does not contain exactly one fact followed by one receipt.
    #[error("WAL causal-anchor admission frame shape is invalid")]
    CausalAnchorAdmissionFrameShapeMismatch,
    /// Executable-operation installation does not contain exactly one package record.
    #[error("WAL executable-operation installation frame shape is invalid")]
    ExecutableOperationInstallationFrameShapeMismatch,
    /// Executable-operation commit does not contain one receipt followed by one state delta.
    #[error("WAL executable-operation tick frame shape is invalid")]
    ExecutableOperationTickFrameShapeMismatch,
    /// External-action transitions do not contain their one canonical record.
    #[error("WAL external-action frame shape is invalid")]
    ExternalActionFrameShapeMismatch,
    /// Executable-operation installation does not advance exactly its catalog frontier.
    #[error("WAL executable-operation installation frontier shape is invalid")]
    ExecutableOperationInstallationFrontierShapeMismatch,
    /// Executable-operation commit does not advance its receipt and runtime frontiers in order.
    #[error("WAL executable-operation tick frontier shape is invalid")]
    ExecutableOperationTickFrontierShapeMismatch,
    /// External-action transitions do not advance exactly their lifecycle frontier.
    #[error("WAL external-action frontier shape is invalid")]
    ExternalActionFrontierShapeMismatch,
    /// Transaction contains no frames.
    #[error("WAL transaction contains no frames")]
    EmptyTransaction,
    /// Frame transaction id mismatch.
    #[error("WAL frame transaction id mismatch")]
    TransactionIdMismatch,
    /// Frame writer epoch mismatch.
    #[error("WAL frame writer epoch mismatch")]
    WriterEpochMismatch,
    /// Transaction local index mismatch.
    #[error("WAL transaction local index mismatch")]
    TransactionLocalIndexMismatch,
    /// Transaction LSN continuity mismatch.
    #[error("WAL transaction LSN continuity mismatch")]
    LsnContinuityMismatch,
    /// First LSN mismatch.
    #[error("WAL transaction first LSN mismatch")]
    FirstLsnMismatch,
    /// Last LSN mismatch.
    #[error("WAL transaction last LSN mismatch")]
    LastLsnMismatch,
    /// Record count mismatch.
    #[error("WAL transaction record count mismatch")]
    RecordCountMismatch,
    /// Records root mismatch.
    #[error("WAL transaction records root mismatch")]
    RecordsRootMismatch,
    /// Affected frontiers root mismatch.
    #[error("WAL transaction affected frontiers root mismatch")]
    AffectedFrontiersRootMismatch,
    /// Commit digest mismatch.
    #[error("WAL transaction commit digest mismatch")]
    CommitDigestMismatch,
    /// Affected frontier kind does not match transaction kind.
    #[error("WAL transaction affected frontier kind mismatch")]
    FrontierTransitionKindMismatch,
}

/// Says where the committed part of a log ends, for an error.
fn last_commit_text(last_committed: Option<Lsn>) -> String {
    last_committed.map_or_else(
        || "holds no commit".to_owned(),
        |lsn| format!("holds its last commit at LSN {}", lsn.as_u64()),
    )
}

/// WAL store errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalStoreError {
    /// Validated recovery indexes could not be reconstructed before takeover.
    #[error(transparent)]
    RecoveryIndex(#[from] WalRecoveryIndexError),
    /// A writer epoch is already active.
    #[error("WAL writer epoch already active")]
    WriterEpochAlreadyActive,
    /// No writer epoch is active.
    #[error("no active WAL writer epoch")]
    NoActiveWriterEpoch,
    /// Writer epoch mismatch.
    #[error("WAL writer epoch mismatch")]
    WriterEpochMismatch,
    /// Previous writer epoch is unknown.
    #[error("unknown previous WAL writer epoch")]
    UnknownPreviousWriterEpoch,
    /// A new epoch omitted the previous closed epoch.
    #[error("WAL writer epoch chain gap")]
    WriterEpochChainGap,
    /// Previous epoch final commit digest does not match the closed epoch.
    #[error("WAL writer epoch final commit digest mismatch")]
    WriterEpochFinalCommitDigestMismatch,
    /// New epoch reuses or mismatches storage fencing evidence.
    #[error("WAL writer epoch fencing mismatch")]
    WriterEpochFencingMismatch,
    /// New epoch starts at or before the previous closed epoch final LSN.
    #[error("WAL writer epoch LSN regression")]
    WriterEpochLsnRegression,
    /// Another filesystem WAL writer holds the storage lease.
    #[error("filesystem WAL writer epoch lease is unavailable")]
    WriterEpochLeaseUnavailable,
    /// Filesystem WAL commits exist without their writer-epoch ledger.
    #[error("filesystem WAL writer epoch ledger is missing")]
    MissingWriterEpochLedger,
    /// Filesystem WAL writer-epoch ledger digest does not match its payload.
    #[error("filesystem WAL writer epoch ledger digest mismatch")]
    WriterEpochLedgerDigestMismatch,
    /// Validation failed.
    #[error(transparent)]
    Validation(#[from] WalValidationError),
    /// Payload decode failed.
    #[error(transparent)]
    Decode(#[from] WalDecodeError),
    /// Filesystem I/O failed.
    #[error("WAL filesystem I/O failed: {0}")]
    Io(String),
    /// A segment holds something no writer and no torn write leaves there.
    /// Nothing was changed.
    #[error(
        "WAL segment {} is damaged at byte {offset}: {damage}; the log was left as it is, so keep a copy of its directory and restore the segment from a good one",
        .segment_id.as_u64()
    )]
    DamagedSegment {
        /// The damaged segment.
        segment_id: WalSegmentId,
        /// Where in the segment the record starts that shows the damage.
        offset: u64,
        /// What contradicts an intact or a torn record.
        damage: WalSegmentDamage,
    },
    /// The writer epoch ledger records a commit that the log does not reach, so
    /// committed history is missing from the log.
    #[error(
        "the writer epoch ledger records a commit that ends at LSN {}, and the WAL {}: committed history is missing",
        .recorded.as_u64(),
        last_commit_text(*.last_committed)
    )]
    LogEndsBeforeRecordedCommit {
        /// Last LSN of the commit that the ledger records.
        recorded: Lsn,
        /// Last LSN that the log holds a commit for.
        last_committed: Option<Lsn>,
    },
    /// The log reaches a commit that the writer epoch ledger records, and does
    /// not hold that commit.
    #[error(
        "the writer epoch ledger records another commit at LSN {} than the WAL holds",
        .lsn.as_u64()
    )]
    LogHoldsAnotherCommit {
        /// Last LSN of the commit that the ledger records.
        lsn: Lsn,
        /// Digest of the commit that the ledger records.
        recorded: Hash,
        /// Digest of the commit that ends there in the log, if one does.
        found: Option<Hash>,
    },
    /// The log ends before the start of the newest writer epoch, and the
    /// ledger does not record where the history before that epoch ended.
    #[error(
        "the newest writer epoch started at LSN {}, and the WAL {}: either committed history is missing, or the epoch was admitted with a wrong start",
        .started_at.as_u64(),
        last_commit_text(*.last_committed)
    )]
    LogEndsBeforeEpochStart {
        /// Start of the newest epoch in the ledger.
        started_at: Lsn,
        /// Last LSN that the log holds a commit for.
        last_committed: Option<Lsn>,
    },
    /// A writer epoch that follows another asked to start behind the end of
    /// the log.
    #[error(
        "a writer epoch cannot start at LSN {}: the committed log goes on at LSN {}",
        .started_at.as_u64(),
        .log_end.as_u64()
    )]
    WriterEpochStartsBehindLogEnd {
        /// The start that was asked for.
        started_at: Lsn,
        /// The position behind the last commit in the log.
        log_end: Lsn,
    },
    /// A writer asked to start an empty log at a later LSN than its first.
    /// Recovery would take that log for one that lost its beginning.
    #[error("an empty WAL starts at LSN 0, and not at {}", .0.as_u64())]
    EmptyLogStartsAtFirstLsn(Lsn),
    /// Segment filename could not be parsed.
    #[error("invalid WAL segment filename {0}")]
    InvalidSegmentFileName(String),
    /// Segment ids are not contiguous.
    #[error("WAL segment gap: expected {expected:?}, found {actual:?}")]
    SegmentGap {
        /// Expected segment id.
        expected: WalSegmentId,
        /// Actual segment id.
        actual: WalSegmentId,
    },
    /// The segment of an open store is not in the log. It was moved or deleted,
    /// with whatever it held. Or the store has no lease, and somebody recovered
    /// the log through a [`FilesystemWriterLease`], which removes a last segment
    /// that keeps nothing.
    #[error("WAL segment {} is missing", .0.as_u64())]
    SegmentMissing(WalSegmentId),
    /// Multiple segment files claim the same segment id.
    #[error("duplicate WAL segment id {0:?}")]
    DuplicateSegment(WalSegmentId),
    /// Frame segment id does not match the active segment.
    #[error("WAL segment mismatch: expected {expected:?}, found {actual:?}")]
    SegmentMismatch {
        /// Expected active segment id.
        expected: WalSegmentId,
        /// Actual frame segment id.
        actual: WalSegmentId,
    },
    /// Segment rotation would overflow logical segment identity.
    #[error("WAL segment id overflow")]
    SegmentIdOverflow,
    /// Segment contains an uncommitted tail and cannot be sealed.
    #[error("WAL segment {0:?} has an uncommitted tail")]
    SegmentHasUncommittedTail(WalSegmentId),
    /// Published filesystem manifest is missing.
    #[error("filesystem WAL manifest is missing")]
    MissingManifest,
    /// Published filesystem manifest segment count does not match segments.
    #[error("filesystem WAL manifest segment count mismatch: expected {expected}, found {actual}")]
    ManifestSegmentCountMismatch {
        /// Expected scanned segment count.
        expected: u64,
        /// Actual manifest segment count.
        actual: u64,
    },
    /// Published filesystem manifest last committed LSN does not match segments.
    #[error("filesystem WAL manifest last committed LSN mismatch")]
    ManifestLastCommittedLsnMismatch {
        /// Expected scanned last committed LSN.
        expected: Option<Lsn>,
        /// Actual manifest last committed LSN.
        actual: Option<Lsn>,
    },
    /// Published filesystem manifest last commit digest does not match segments.
    #[error("filesystem WAL manifest last commit digest mismatch")]
    ManifestLastCommitDigestMismatch {
        /// Expected scanned last commit digest.
        expected: Option<Hash>,
        /// Actual manifest last commit digest.
        actual: Option<Hash>,
    },
    /// Manifest cannot validate while segments contain an uncommitted tail.
    #[error("filesystem WAL manifest cannot validate an uncommitted tail")]
    ManifestCannotValidateUncommittedTail,
}

impl From<std::io::Error> for WalStoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// WAL recovery errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalRecoveryError {
    /// Validation failed.
    #[error(transparent)]
    Validation(#[from] WalValidationError),
    /// Store operation failed.
    #[error(transparent)]
    Store(#[from] WalStoreError),
    /// Recovered index construction failed.
    #[error(transparent)]
    Index(#[from] WalRecoveryIndexError),
}

/// WAL replay errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalReplayError {
    /// Validation failed.
    #[error(transparent)]
    Validation(#[from] WalValidationError),
    /// Frontier mismatch.
    #[error("WAL replay frontier mismatch for {kind:?}")]
    FrontierMismatch {
        /// Frontier kind.
        kind: AffectedFrontierKind,
        /// Expected digest.
        expected: Hash,
        /// Actual digest.
        actual: Hash,
    },
}

/// WAL payload decode errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalDecodeError {
    /// Payload ended before the expected field could be decoded.
    #[error("WAL payload ended early")]
    UnexpectedEof,
    /// Payload contained trailing bytes.
    #[error("WAL payload contained trailing bytes")]
    TrailingBytes,
    /// Payload contained an unknown enum code.
    #[error("unknown WAL enum code {code} for {enum_name}")]
    UnknownEnumCode {
        /// Enum name.
        enum_name: &'static str,
        /// Unknown code.
        code: u8,
    },
    /// Encoded frame failed embedded integrity validation.
    #[error("encoded WAL frame failed embedded integrity validation")]
    InvalidEmbeddedFrame,
    /// Versioned causal receipt material did not carry the required magic.
    #[error("invalid {record_kind} WAL payload magic")]
    InvalidRecordMagic {
        /// Retained record family whose version marker is malformed.
        record_kind: &'static str,
    },
    /// Legacy receipt material names content but not one admitted event.
    #[error("legacy {record_kind} payload lacks an exact causal receipt identity")]
    LegacyCausalReceiptIdentityUnavailable {
        /// Retained record family that cannot be upgraded without ambiguity.
        record_kind: &'static str,
    },
    /// Causal parent receipts were duplicated or not in canonical order.
    #[error("non-canonical causal parent receipts in {record_kind} WAL payload")]
    NonCanonicalCausalParentReceipts {
        /// Retained record family whose parent set was not canonical.
        record_kind: &'static str,
    },
}

/// WAL recovered index errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalRecoveryIndexError {
    /// Payload decode failed.
    #[error(transparent)]
    Decode(#[from] WalDecodeError),
    /// Causal-anchor fact or receipt payload failed validation.
    #[error(transparent)]
    CausalAnchorPayload(#[from] CausalAnchorError),
    /// Recovery omitted canonical evidence for an anchor transaction.
    #[error("causal-anchor admission transaction {transaction_id:?} omitted recovered evidence")]
    CausalAnchorAdmissionMissing {
        /// Transaction whose canonical anchor evidence was unavailable.
        transaction_id: WalTransactionId,
    },
    /// A recovered anchor claim named a basis other than its transaction basis.
    #[error(
        "causal-anchor basis mismatched transaction {transaction_id:?}: claimed {claimed:?}, recovered {recovered:?}"
    )]
    CausalAnchorBasisMismatch {
        /// Transaction carrying the inconsistent anchor admission.
        transaction_id: WalTransactionId,
        /// Basis encoded in the recovered anchor claim and receipt.
        claimed: Hash,
        /// Logical causal-history frontier immediately before the transaction.
        recovered: Hash,
    },
    /// Recovered anchor evidence was not bound to its exact frontier transition.
    #[error(
        "causal-anchor frontier mismatched transaction {transaction_id:?}: expected {expected:?}, actual {actual:?}"
    )]
    CausalAnchorFrontierMismatch {
        /// Transaction carrying the unattested anchor-index transition.
        transaction_id: WalTransactionId,
        /// Root of the exact reconstructed causal-anchor frontier transition.
        expected: Hash,
        /// Affected-frontier root carried by the recovered commit marker.
        actual: Hash,
    },
    /// Distinct recovered admissions claimed the same stable anchor identity.
    #[error("recovered duplicate causal-anchor id {anchor_id:?}")]
    CausalAnchorIdConflict {
        /// Anchor identity claimed by more than one admission.
        anchor_id: CausalAnchorId,
    },
    /// A causal-anchor admission transaction omitted its required fact frame.
    #[error("causal-anchor admission transaction {transaction_id:?} omitted its fact frame")]
    MissingCausalAnchorFactFrame {
        /// Transaction missing the required frame.
        transaction_id: WalTransactionId,
    },
    /// A causal-anchor admission transaction omitted its required receipt frame.
    #[error("causal-anchor admission transaction {transaction_id:?} omitted its receipt frame")]
    MissingCausalAnchorAdmissionReceiptFrame {
        /// Transaction missing the required frame.
        transaction_id: WalTransactionId,
    },
    /// A causal-anchor admission transaction contained duplicate fact frames.
    #[error("causal-anchor admission transaction {transaction_id:?} duplicated its fact frame")]
    DuplicateCausalAnchorFactFrame {
        /// Transaction containing duplicate frames.
        transaction_id: WalTransactionId,
    },
    /// A causal-anchor admission transaction contained duplicate receipt frames.
    #[error("causal-anchor admission transaction {transaction_id:?} duplicated its receipt frame")]
    DuplicateCausalAnchorAdmissionReceiptFrame {
        /// Transaction containing duplicate frames.
        transaction_id: WalTransactionId,
    },
    /// A causal-anchor admission transaction did not encode fact then receipt.
    #[error(
        "causal-anchor admission transaction {transaction_id:?} used noncanonical frame order"
    )]
    NonCanonicalCausalAnchorAdmissionFrameOrder {
        /// Transaction whose required frames were out of order.
        transaction_id: WalTransactionId,
    },
    /// Submission id was reused with a different canonical envelope digest.
    #[error("submission id was reused with a different canonical envelope digest")]
    SubmissionEnvelopeConflict {
        /// Conflicting submission id.
        submission_id: Hash,
    },
    /// One submission id mapped to conflicting exact receipt coordinates.
    #[error("submission id mapped to conflicting causal receipt coordinates")]
    ConflictingReceiptForSubmission {
        /// Submission whose recovered receipt evidence conflicted.
        submission_id: Hash,
    },
    /// One admission ticket mapped to conflicting exact receipt coordinates.
    #[error("admission ticket mapped to conflicting causal receipt coordinates")]
    ConflictingReceiptForTicket {
        /// Ticket whose recovered receipt evidence conflicted.
        ticket_digest: Hash,
    },
    /// One submission id mapped to conflicting admission tickets.
    #[error("submission id mapped to conflicting admission tickets")]
    ConflictingTicketForSubmission {
        /// Submission whose recovered ticket evidence conflicted.
        submission_id: Hash,
    },
    /// One exact receipt coordinate carried conflicting decisions.
    #[error("causal receipt coordinate carried conflicting decisions")]
    ConflictingReceiptDecision {
        /// Identity digest of the receipt coordinate whose decision conflicted.
        receipt_identity_digest: Hash,
    },
    /// One exact receipt coordinate carried conflicting causal parent sets.
    #[error("causal receipt coordinate carried conflicting causal parent sets")]
    ConflictingReceiptCausalParents {
        /// Identity digest of the receipt coordinate whose parents conflicted.
        receipt_identity_digest: Hash,
    },
    /// Strand fork evidence conflicted for one strand id.
    #[error("strand fork evidence conflicted for strand {strand_id:?}")]
    ConflictingStrandFork {
        /// Conflicting strand id.
        strand_id: StrandId,
    },
    /// Strand drop evidence conflicted for one strand id.
    #[error("strand drop evidence conflicted for strand {strand_id:?}")]
    ConflictingStrandDrop {
        /// Conflicting strand id.
        strand_id: StrandId,
    },
    /// Child-worldline ancestry conflicted.
    #[error("child worldline evidence conflicted for {child_worldline_id:?}")]
    ConflictingChildWorldline {
        /// Conflicting child worldline id.
        child_worldline_id: WorldlineId,
    },
    /// Braid event evidence conflicted at one event index.
    #[error("braid event evidence conflicted for braid {braid_id:?} at event {event_index}")]
    ConflictingBraidEvent {
        /// Conflicting braid id.
        braid_id: Hash,
        /// Conflicting event index.
        event_index: u64,
    },
    /// Braid shell retention evidence conflicted for one digest.
    #[error("braid shell retention evidence conflicted for shell {shell_digest:?}")]
    ConflictingBraidShell {
        /// Conflicting shell digest.
        shell_digest: Hash,
    },
    /// Suffix import evidence conflicted for one import id.
    #[error("suffix import evidence conflicted for import {import_id:?}")]
    ConflictingSuffixImport {
        /// Conflicting import id.
        import_id: Hash,
    },
    /// Suffix import idempotency key mapped to conflicting imports.
    #[error("suffix import idempotency key conflicted for {idempotency_key_digest:?}")]
    ConflictingSuffixImportIdempotency {
        /// Conflicting idempotency key digest.
        idempotency_key_digest: Hash,
    },
    /// Suffix import bundle digest mapped to conflicting imports.
    #[error("suffix import bundle digest conflicted for {bundle_digest:?}")]
    ConflictingSuffixImportBundle {
        /// Conflicting bundle digest.
        bundle_digest: Hash,
    },
}

/// Checkpoint file I/O errors.
#[derive(Debug, Error)]
pub enum WalCheckpointIoError {
    /// Checkpoint path has no parent directory.
    #[error("checkpoint path has no parent directory")]
    MissingParentDirectory,
    /// Checkpoint file magic is invalid.
    #[error("invalid checkpoint file magic")]
    InvalidMagic,
    /// Checkpoint file digest does not match the checkpoint payload.
    #[error("checkpoint file digest mismatch")]
    DigestMismatch,
    /// Checkpoint payload decode failed.
    #[error(transparent)]
    Decode(#[from] WalDecodeError),
    /// Filesystem I/O failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// WAL schema lint errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalSchemaLintError {
    /// Forbidden app noun.
    #[error("WAL schema term {term:?} contains forbidden app noun {forbidden:?}")]
    ForbiddenAppNoun {
        /// Schema term.
        term: String,
        /// Forbidden noun.
        forbidden: String,
    },
    /// Forbidden authority leak.
    #[error("WAL schema term {term:?} contains forbidden authority leak {forbidden:?}")]
    ForbiddenAuthorityLeak {
        /// Schema term.
        term: String,
        /// Forbidden authority leak term.
        forbidden: String,
    },
    /// Record kind name implies commit before transaction commit.
    #[error("WAL schema term {term:?} implies commit outside WalTransactionCommit")]
    RecordNameImpliesCommit {
        /// Schema term.
        term: String,
    },
}

fn validate_transaction_frames(
    frames: &[WalFrame],
    commit: &WalTransactionCommit,
) -> Result<(), WalValidationError> {
    if frames.is_empty() {
        return Err(WalValidationError::EmptyTransaction);
    }
    let first = frames.first().ok_or(WalValidationError::EmptyTransaction)?;
    let last = frames.last().ok_or(WalValidationError::EmptyTransaction)?;
    if first.header.lsn != commit.first_lsn {
        return Err(WalValidationError::FirstLsnMismatch);
    }
    if last.header.lsn != commit.last_lsn {
        return Err(WalValidationError::LastLsnMismatch);
    }
    if len_u64(frames.len()) != commit.record_count {
        return Err(WalValidationError::RecordCountMismatch);
    }
    for (expected_index, frame) in frames.iter().enumerate() {
        frame.validate_integrity()?;
        if frame.header.transaction_id != commit.transaction_id {
            return Err(WalValidationError::TransactionIdMismatch);
        }
        if frame.header.writer_epoch != commit.writer_epoch {
            return Err(WalValidationError::WriterEpochMismatch);
        }
        if frame.header.transaction_local_index.as_u32() != len_u32(expected_index) {
            return Err(WalValidationError::TransactionLocalIndexMismatch);
        }
        let expected_lsn = commit
            .first_lsn
            .as_u64()
            .checked_add(len_u64(expected_index))
            .map(Lsn::from_raw)
            .ok_or(WalValidationError::LsnContinuityMismatch)?;
        if frame.header.lsn != expected_lsn {
            return Err(WalValidationError::LsnContinuityMismatch);
        }
    }
    if records_root(frames) != commit.records_root {
        return Err(WalValidationError::RecordsRootMismatch);
    }
    if commit.compute_digest() != commit.commit_digest {
        return Err(WalValidationError::CommitDigestMismatch);
    }
    Ok(())
}

fn validate_transaction_semantics(
    frames: &[WalFrame],
    transaction_kind: WalTransactionKind,
) -> Result<(), WalValidationError> {
    let expected_authority = transaction_kind.required_authority();
    for frame in frames {
        if frame.header.record_kind.required_authority() != expected_authority {
            return Err(WalValidationError::RecordAuthorityMismatch);
        }
    }
    if transaction_kind == WalTransactionKind::CausalAnchorAdmission
        && (frames.len() != 2
            || frames[0].header.record_kind != WalRecordKind::CausalAnchorFactRecorded
            || frames[1].header.record_kind != WalRecordKind::CausalAnchorAdmissionReceiptRecorded)
    {
        return Err(WalValidationError::CausalAnchorAdmissionFrameShapeMismatch);
    }
    if transaction_kind == WalTransactionKind::ExecutableOperationInstallation
        && (frames.len() != 1
            || frames[0].header.record_kind != WalRecordKind::ExecutableOperationPackageInstalled)
    {
        return Err(WalValidationError::ExecutableOperationInstallationFrameShapeMismatch);
    }
    if transaction_kind == WalTransactionKind::ExecutableOperationTick
        && (frames.len() != 2
            || frames[0].header.record_kind != WalRecordKind::ExecutableOperationExecutionRecorded
            || frames[1].header.record_kind != WalRecordKind::ExecutableOperationStateDeltaRecorded)
    {
        return Err(WalValidationError::ExecutableOperationTickFrameShapeMismatch);
    }
    if transaction_kind
        .external_action_record_kind()
        .is_some_and(|record_kind| frames.len() != 1 || frames[0].header.record_kind != record_kind)
    {
        return Err(WalValidationError::ExternalActionFrameShapeMismatch);
    }
    Ok(())
}

fn validate_transaction_frontiers(
    frontiers: &[AffectedFrontier],
    transaction_kind: WalTransactionKind,
) -> Result<(), WalValidationError> {
    if transaction_kind == WalTransactionKind::ExecutableOperationInstallation
        && (frontiers.len() != 1
            || frontiers[0].kind != AffectedFrontierKind::ExecutableOperationCatalog)
    {
        return Err(WalValidationError::ExecutableOperationInstallationFrontierShapeMismatch);
    }
    if transaction_kind == WalTransactionKind::ExecutableOperationTick
        && (frontiers.len() != 2
            || frontiers[0].kind != AffectedFrontierKind::ExecutableOperationReceiptIndex
            || frontiers[1].kind != AffectedFrontierKind::RuntimeState)
    {
        return Err(WalValidationError::ExecutableOperationTickFrontierShapeMismatch);
    }
    if matches!(
        transaction_kind,
        WalTransactionKind::ExternalActionRequest
            | WalTransactionKind::ExternalActionClaim
            | WalTransactionKind::ExternalActionSettlement
    ) && (frontiers.len() != 1 || frontiers[0].kind != AffectedFrontierKind::ExternalActionIndex)
    {
        return Err(WalValidationError::ExternalActionFrontierShapeMismatch);
    }
    for frontier in frontiers {
        if !frontier_kind_allowed_for_transaction(transaction_kind, frontier.kind) {
            return Err(WalValidationError::FrontierTransitionKindMismatch);
        }
    }
    Ok(())
}

fn frontier_kind_allowed_for_transaction(
    transaction_kind: WalTransactionKind,
    frontier_kind: AffectedFrontierKind,
) -> bool {
    match transaction_kind {
        WalTransactionKind::SubmissionIntake => {
            matches!(frontier_kind, AffectedFrontierKind::SubmissionQueue)
        }
        WalTransactionKind::SchedulerTick => matches!(
            frontier_kind,
            AffectedFrontierKind::RuntimeState
                | AffectedFrontierKind::ReceiptIndex
                | AffectedFrontierKind::ReadingIndex
                | AffectedFrontierKind::ActionAttemptIndex
                | AffectedFrontierKind::SlotOutcomes
        ),
        WalTransactionKind::RuntimePosture => {
            matches!(frontier_kind, AffectedFrontierKind::RuntimeControl)
        }
        WalTransactionKind::Checkpoint => {
            matches!(frontier_kind, AffectedFrontierKind::CheckpointIndex)
        }
        WalTransactionKind::MaterializationOutbox => {
            matches!(frontier_kind, AffectedFrontierKind::ReceiptIndex)
        }
        WalTransactionKind::TopologyIntent => {
            matches!(frontier_kind, AffectedFrontierKind::TopologyIndex)
        }
        WalTransactionKind::CausalAnchorAdmission => {
            matches!(frontier_kind, AffectedFrontierKind::CausalAnchorIndex)
        }
        WalTransactionKind::ExecutableOperationInstallation => matches!(
            frontier_kind,
            AffectedFrontierKind::ExecutableOperationCatalog
        ),
        WalTransactionKind::ExecutableOperationTick => matches!(
            frontier_kind,
            AffectedFrontierKind::RuntimeState
                | AffectedFrontierKind::ExecutableOperationReceiptIndex
        ),
        WalTransactionKind::ExternalActionRequest
        | WalTransactionKind::ExternalActionClaim
        | WalTransactionKind::ExternalActionSettlement => {
            matches!(frontier_kind, AffectedFrontierKind::ExternalActionIndex)
        }
    }
}

fn records_root(frames: &[WalFrame]) -> Hash {
    records_root_of(frames.iter().map(WalFrame::digest))
}

/// The records root over the digests of a transaction's frames.
fn records_root_of(frame_digests: impl ExactSizeIterator<Item = Hash>) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(WAL_RECORDS_ROOT_DOMAIN);
    h.update(&len_u64(frame_digests.len()).to_le_bytes());
    for digest in frame_digests {
        h.update(&digest);
    }
    h.finalize().into()
}

pub(crate) fn affected_frontiers_root(frontiers: &[AffectedFrontier]) -> Hash {
    let mut sorted = frontiers.to_vec();
    sorted.sort_by_key(|frontier| frontier.kind);
    let mut h = blake3::Hasher::new();
    h.update(WAL_FRONTIERS_ROOT_DOMAIN);
    h.update(&len_u64(sorted.len()).to_le_bytes());
    for frontier in &sorted {
        h.update(&[frontier.kind.code()]);
        h.update(&frontier.before_digest);
        h.update(&frontier.after_digest);
    }
    h.finalize().into()
}

fn compute_frame_checksum(header: &WalFrameHeader, payload: &WalRecordPayload) -> u32 {
    let mut input = header.checksum_input(true);
    input.extend_from_slice(&payload.digest());
    input.extend_from_slice(&len_u64(payload.canonical_bytes.len()).to_le_bytes());
    input.extend_from_slice(&payload.canonical_bytes);
    checksum32(WAL_FRAME_CHECKSUM_DOMAIN, &input)
}

fn segment_digest(segment_id: WalSegmentId, frames: &[&WalFrame]) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(b"echo:causal_wal:segment:v1\0");
    h.update(&segment_id.as_u64().to_le_bytes());
    h.update(&len_u64(frames.len()).to_le_bytes());
    for frame in frames {
        h.update(&frame.digest());
    }
    h.finalize().into()
}

fn checksum32(domain: &[u8], bytes: &[u8]) -> u32 {
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(bytes);
    let digest = h.finalize();
    let mut out = [0; 4];
    out.copy_from_slice(&digest.as_bytes()[..4]);
    u32::from_le_bytes(out)
}

fn update_len_prefixed(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&len_u64(bytes.len()).to_le_bytes());
    hasher.update(bytes);
}

fn update_optional_projection_digest(hasher: &mut blake3::Hasher, digest: Option<Hash>) {
    match digest {
        Some(digest) => {
            hasher.update(&[1]);
            hasher.update(&digest);
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_optional_writer_epoch_id(hasher: &mut blake3::Hasher, epoch_id: Option<WriterEpochId>) {
    match epoch_id {
        Some(epoch_id) => {
            hasher.update(&[1]);
            hasher.update(&epoch_id.as_hash());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_optional_lsn(hasher: &mut blake3::Hasher, lsn: Option<Lsn>) {
    match lsn {
        Some(lsn) => {
            hasher.update(&[1]);
            hasher.update(&lsn.as_u64().to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_recovery_tail_posture(hasher: &mut blake3::Hasher, posture: RecoveryTailPosture) {
    match posture {
        RecoveryTailPosture::Clean => {
            hasher.update(&[0]);
        }
        RecoveryTailPosture::TruncatedAll => {
            hasher.update(&[1]);
        }
        RecoveryTailPosture::TruncatedAfter(lsn) => {
            hasher.update(&[2]);
            hasher.update(&lsn.as_u64().to_le_bytes());
        }
        RecoveryTailPosture::WouldTruncateAll => {
            hasher.update(&[3]);
        }
        RecoveryTailPosture::WouldTruncateAfter(lsn) => {
            hasher.update(&[4]);
            hasher.update(&lsn.as_u64().to_le_bytes());
        }
    }
}

fn push_hash(out: &mut Vec<u8>, hash: &Hash) {
    out.extend_from_slice(hash);
}

fn push_optional_hash(out: &mut Vec<u8>, hash: Option<Hash>) {
    match hash {
        Some(hash) => {
            out.push(1);
            push_hash(out, &hash);
        }
        None => out.push(0),
    }
}

fn push_optional_lsn(out: &mut Vec<u8>, lsn: Option<Lsn>) {
    match lsn {
        Some(lsn) => {
            out.push(1);
            out.extend_from_slice(&lsn.as_u64().to_le_bytes());
        }
        None => out.push(0),
    }
}

fn push_worldline_id(out: &mut Vec<u8>, worldline_id: WorldlineId) {
    out.extend_from_slice(worldline_id.as_bytes());
}

fn push_worldline_tick(out: &mut Vec<u8>, tick: WorldlineTick) {
    out.extend_from_slice(&tick.as_u64().to_le_bytes());
}

fn push_strand_id(out: &mut Vec<u8>, strand_id: StrandId) {
    out.extend_from_slice(strand_id.as_bytes());
}

fn push_writer_head_key(out: &mut Vec<u8>, head: WriterHeadKey) {
    out.extend_from_slice(head.worldline_id.as_bytes());
    out.extend_from_slice(head.head_id.as_bytes());
}

fn push_authority_domain_ref(out: &mut Vec<u8>, authority: AuthorityDomainRef) {
    out.extend_from_slice(authority.origin_id.as_bytes());
    out.extend_from_slice(authority.domain_id.as_bytes());
}

fn push_braid_member_ref(out: &mut Vec<u8>, member_ref: BraidMemberRef) {
    match member_ref {
        BraidMemberRef::Revealed(strand_id) => {
            out.push(1);
            push_strand_id(out, strand_id);
        }
        BraidMemberRef::Sealed {
            blinded_commitment,
            authority,
        } => {
            out.push(2);
            push_hash(out, &blinded_commitment);
            push_authority_domain_ref(out, authority);
        }
    }
}

fn push_braid_event(out: &mut Vec<u8>, event: &BraidEvent) {
    match event {
        BraidEvent::BraidCreated {
            braid_id,
            creator_domain,
        } => {
            out.push(1);
            push_hash(out, braid_id);
            push_authority_domain_ref(out, *creator_domain);
        }
        BraidEvent::MemberWoven {
            member_ref,
            sequence_num,
        } => {
            out.push(2);
            push_braid_member_ref(out, *member_ref);
            out.extend_from_slice(&sequence_num.to_le_bytes());
        }
        BraidEvent::SettlementFinalized { settlement_digest } => {
            out.push(3);
            push_hash(out, settlement_digest);
        }
        BraidEvent::BraidCollapsed {
            collapse_witness,
            outcome_digest,
        } => {
            out.push(4);
            push_hash(out, collapse_witness);
            push_hash(out, outcome_digest);
        }
    }
}

fn braid_status_code(status: BraidStatus) -> u8 {
    match status {
        BraidStatus::Active => 1,
        BraidStatus::Finalized => 2,
        BraidStatus::Collapsed => 3,
    }
}

fn braid_status_from_code(code: u8) -> Result<BraidStatus, WalDecodeError> {
    match code {
        1 => Ok(BraidStatus::Active),
        2 => Ok(BraidStatus::Finalized),
        3 => Ok(BraidStatus::Collapsed),
        _ => Err(WalDecodeError::UnknownEnumCode {
            enum_name: "BraidStatus",
            code,
        }),
    }
}

fn canonical_writer_heads(heads: &[WriterHeadKey]) -> Vec<WriterHeadKey> {
    let mut sorted = heads.to_vec();
    sorted.sort_by(|left, right| {
        left.worldline_id
            .as_bytes()
            .cmp(right.worldline_id.as_bytes())
            .then_with(|| left.head_id.as_bytes().cmp(right.head_id.as_bytes()))
    });
    sorted
}

fn validate_topology_braid_event(
    record: &TopologyBraidEventRecord,
) -> Result<(), WalRecoveryIndexError> {
    if let BraidEvent::BraidCreated { braid_id, .. } = &record.event {
        if braid_id != &record.braid_id {
            return Err(WalRecoveryIndexError::ConflictingBraidEvent {
                braid_id: record.braid_id,
                event_index: record.event_index,
            });
        }
    }
    let expected_status = match &record.event {
        BraidEvent::BraidCreated { .. } | BraidEvent::MemberWoven { .. } => BraidStatus::Active,
        BraidEvent::SettlementFinalized { .. } => BraidStatus::Finalized,
        BraidEvent::BraidCollapsed { .. } => BraidStatus::Collapsed,
    };
    if record.status_after != expected_status {
        return Err(WalRecoveryIndexError::ConflictingBraidEvent {
            braid_id: record.braid_id,
            event_index: record.event_index,
        });
    }
    Ok(())
}

fn insert_unique<K, V>(
    map: &mut BTreeMap<K, V>,
    key: K,
    value: V,
    error: WalRecoveryIndexError,
) -> Result<(), WalRecoveryIndexError>
where
    K: Ord,
    V: PartialEq,
{
    if let Some(existing) = map.get(&key) {
        if existing != &value {
            return Err(error);
        }
        return Ok(());
    }
    map.insert(key, value);
    Ok(())
}

fn encode_frame(frame: &WalFrame) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&frame.header.wal_version.to_le_bytes());
    push_hash(&mut out, &frame.header.writer_epoch.as_hash());
    out.extend_from_slice(&frame.header.segment_id.as_u64().to_le_bytes());
    out.extend_from_slice(&frame.header.lsn.as_u64().to_le_bytes());
    push_hash(&mut out, &frame.header.transaction_id.as_hash());
    out.extend_from_slice(&frame.header.transaction_local_index.as_u32().to_le_bytes());
    out.push(frame.header.record_kind.code());
    out.extend_from_slice(&frame.header.payload_len.to_le_bytes());
    push_hash(&mut out, &frame.header.payload_digest);
    push_hash(&mut out, &frame.header.payload_codec_id.as_hash());
    push_hash(&mut out, &frame.header.payload_schema_id.as_hash());
    out.extend_from_slice(&frame.header.payload_schema_version.to_le_bytes());
    out.extend_from_slice(&frame.header.canonical_encoding_version.to_le_bytes());
    push_hash(&mut out, &frame.header.digest_domain);
    out.push(frame.header.compression_kind.code());
    out.push(frame.header.encryption_or_redaction_posture.code());
    push_hash(&mut out, &frame.header.previous_frame_digest);
    out.extend_from_slice(&frame.header.header_checksum.to_le_bytes());
    out.extend_from_slice(&frame.payload.schema_version.to_le_bytes());
    out.extend_from_slice(&len_u64(frame.payload.canonical_bytes.len()).to_le_bytes());
    out.extend_from_slice(&frame.payload.canonical_bytes);
    out.extend_from_slice(&frame.trailer.frame_checksum.to_le_bytes());
    out
}

fn decode_frame_header(
    cursor: &mut WalPayloadCursor<'_>,
) -> Result<WalFrameHeader, WalDecodeError> {
    let wal_version = cursor.read_u16()?;
    let writer_epoch = WriterEpochId::from_hash(cursor.read_hash()?);
    let segment_id = WalSegmentId::from_raw(cursor.read_u64()?);
    let lsn = Lsn::from_raw(cursor.read_u64()?);
    let transaction_id = WalTransactionId::from_hash(cursor.read_hash()?);
    let transaction_local_index = TransactionLocalIndex::from_raw(cursor.read_u32()?);
    let record_kind = WalRecordKind::from_code(cursor.read_u8()?)?;
    let payload_len = cursor.read_u64()?;
    let payload_digest = cursor.read_hash()?;
    let payload_codec_id = PayloadCodecId::from_hash(cursor.read_hash()?);
    let payload_schema_id = PayloadSchemaId::from_hash(cursor.read_hash()?);
    let payload_schema_version = cursor.read_u16()?;
    let canonical_encoding_version = cursor.read_u16()?;
    let digest_domain = cursor.read_hash()?;
    let compression_kind = WalCompressionKind::from_code(cursor.read_u8()?)?;
    let encryption_or_redaction_posture = WalRedactionPosture::from_code(cursor.read_u8()?)?;
    let previous_frame_digest = cursor.read_hash()?;
    let header_checksum = cursor.read_u32()?;
    Ok(WalFrameHeader {
        wal_version,
        writer_epoch,
        segment_id,
        lsn,
        transaction_id,
        transaction_local_index,
        record_kind,
        payload_len,
        payload_digest,
        payload_codec_id,
        payload_schema_id,
        payload_schema_version,
        canonical_encoding_version,
        digest_domain,
        compression_kind,
        encryption_or_redaction_posture,
        previous_frame_digest,
        header_checksum,
    })
}

fn decode_frame(bytes: &[u8]) -> Result<WalFrame, WalDecodeError> {
    let mut cursor = WalPayloadCursor::new(bytes);
    let header = decode_frame_header(&mut cursor)?;
    let payload_schema_version_recorded = cursor.read_u16()?;
    let canonical_bytes = cursor.read_vec()?;
    let frame_checksum = cursor.read_u32()?;
    cursor.finish()?;
    let frame = WalFrame {
        payload: WalRecordPayload::new(
            header.record_kind,
            payload_schema_version_recorded,
            canonical_bytes,
        ),
        header,
        trailer: WalFrameTrailer { frame_checksum },
    };
    frame
        .validate_integrity()
        .map_err(|_| WalDecodeError::InvalidEmbeddedFrame)?;
    Ok(frame)
}

fn encode_commit(commit: &WalTransactionCommit) -> Vec<u8> {
    let mut out = Vec::new();
    push_hash(&mut out, &commit.writer_epoch.as_hash());
    push_hash(&mut out, &commit.transaction_id.as_hash());
    out.push(commit.transaction_kind.code());
    out.extend_from_slice(&commit.first_lsn.as_u64().to_le_bytes());
    out.extend_from_slice(&commit.last_lsn.as_u64().to_le_bytes());
    out.extend_from_slice(&commit.record_count.to_le_bytes());
    push_hash(&mut out, &commit.records_root);
    push_hash(&mut out, &commit.affected_frontiers_root);
    push_hash(&mut out, &commit.previous_committed_transaction_digest);
    out.push(commit.durability_mode.code());
    out.extend_from_slice(&commit.schema_version.to_le_bytes());
    push_hash(&mut out, &commit.commit_digest);
    out
}

fn decode_commit(bytes: &[u8]) -> Result<WalTransactionCommit, WalDecodeError> {
    let mut cursor = WalPayloadCursor::new(bytes);
    let writer_epoch = WriterEpochId::from_hash(cursor.read_hash()?);
    let transaction_id = WalTransactionId::from_hash(cursor.read_hash()?);
    let transaction_kind = WalTransactionKind::from_code(cursor.read_u8()?)?;
    let first_lsn = Lsn::from_raw(cursor.read_u64()?);
    let last_lsn = Lsn::from_raw(cursor.read_u64()?);
    let record_count = cursor.read_u64()?;
    let records_root = cursor.read_hash()?;
    let affected_frontiers_root = cursor.read_hash()?;
    let previous_committed_transaction_digest = cursor.read_hash()?;
    let durability_mode = WalDurabilityMode::from_code(cursor.read_u8()?)?;
    let schema_version = cursor.read_u16()?;
    let commit_digest = cursor.read_hash()?;
    cursor.finish()?;
    Ok(WalTransactionCommit {
        writer_epoch,
        transaction_id,
        transaction_kind,
        first_lsn,
        last_lsn,
        record_count,
        records_root,
        affected_frontiers_root,
        previous_committed_transaction_digest,
        durability_mode,
        schema_version,
        commit_digest,
    })
}

fn disk_record_digest(kind: u8, payload: &[u8]) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(WAL_DISK_RECORD_DOMAIN);
    h.update(&[kind]);
    h.update(&len_u64(payload.len()).to_le_bytes());
    h.update(payload);
    h.finalize().into()
}

fn causal_commit_evidence_id(commit: &WalTransactionCommit) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(b"echo:causal_wal:commit_evidence:v1\0");
    h.update(&commit.transaction_id.as_hash());
    h.update(&commit.commit_digest);
    h.finalize().into()
}

struct WalPayloadCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> WalPayloadCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining_len(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], WalDecodeError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let bytes = self
            .bytes
            .get(self.offset..end)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        self.offset = end;
        Ok(bytes)
    }

    fn read_u8(&mut self) -> Result<u8, WalDecodeError> {
        let Some(value) = self.bytes.get(self.offset).copied() else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        self.offset += 1;
        Ok(value)
    }

    fn read_u16(&mut self) -> Result<u16, WalDecodeError> {
        let end = self
            .offset
            .checked_add(2)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let Some(bytes) = self.bytes.get(self.offset..end) else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        let mut out = [0; 2];
        out.copy_from_slice(bytes);
        self.offset = end;
        Ok(u16::from_le_bytes(out))
    }

    fn read_u32(&mut self) -> Result<u32, WalDecodeError> {
        let end = self
            .offset
            .checked_add(4)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let Some(bytes) = self.bytes.get(self.offset..end) else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        let mut out = [0; 4];
        out.copy_from_slice(bytes);
        self.offset = end;
        Ok(u32::from_le_bytes(out))
    }

    fn read_u64(&mut self) -> Result<u64, WalDecodeError> {
        let end = self
            .offset
            .checked_add(8)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let Some(bytes) = self.bytes.get(self.offset..end) else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        let mut out = [0; 8];
        out.copy_from_slice(bytes);
        self.offset = end;
        Ok(u64::from_le_bytes(out))
    }

    fn read_hash(&mut self) -> Result<Hash, WalDecodeError> {
        let end = self
            .offset
            .checked_add(32)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let Some(bytes) = self.bytes.get(self.offset..end) else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        let mut out = [0; 32];
        out.copy_from_slice(bytes);
        self.offset = end;
        Ok(out)
    }

    fn read_optional_hash(&mut self) -> Result<Option<Hash>, WalDecodeError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => self.read_hash().map(Some),
            code => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "Option<Hash>",
                code,
            }),
        }
    }

    fn read_optional_lsn(&mut self) -> Result<Option<Lsn>, WalDecodeError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => self.read_u64().map(|raw| Some(Lsn::from_raw(raw))),
            code => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "Option<Lsn>",
                code,
            }),
        }
    }

    fn read_worldline_id(&mut self) -> Result<WorldlineId, WalDecodeError> {
        self.read_hash().map(WorldlineId::from_bytes)
    }

    fn read_worldline_tick(&mut self) -> Result<WorldlineTick, WalDecodeError> {
        self.read_u64().map(WorldlineTick::from_raw)
    }

    fn read_strand_id(&mut self) -> Result<StrandId, WalDecodeError> {
        self.read_hash().map(StrandId::from_bytes)
    }

    fn read_writer_head_key(&mut self) -> Result<WriterHeadKey, WalDecodeError> {
        let worldline_id = self.read_worldline_id()?;
        let head_id = HeadId::from_bytes(self.read_hash()?);
        Ok(WriterHeadKey {
            worldline_id,
            head_id,
        })
    }

    fn read_authority_domain_ref(&mut self) -> Result<AuthorityDomainRef, WalDecodeError> {
        let origin_id = OriginId::from_bytes(self.read_hash()?);
        let domain_id = AuthorityDomainId::from_bytes(self.read_hash()?);
        Ok(AuthorityDomainRef::new(origin_id, domain_id))
    }

    fn read_braid_member_ref(&mut self) -> Result<BraidMemberRef, WalDecodeError> {
        match self.read_u8()? {
            1 => self.read_strand_id().map(BraidMemberRef::Revealed),
            2 => {
                let blinded_commitment = self.read_hash()?;
                let authority = self.read_authority_domain_ref()?;
                Ok(BraidMemberRef::Sealed {
                    blinded_commitment,
                    authority,
                })
            }
            code => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "BraidMemberRef",
                code,
            }),
        }
    }

    fn read_braid_event(&mut self) -> Result<BraidEvent, WalDecodeError> {
        match self.read_u8()? {
            1 => {
                let braid_id = self.read_hash()?;
                let creator_domain = self.read_authority_domain_ref()?;
                Ok(BraidEvent::BraidCreated {
                    braid_id,
                    creator_domain,
                })
            }
            2 => {
                let member_ref = self.read_braid_member_ref()?;
                let sequence_num = self.read_u64()?;
                Ok(BraidEvent::MemberWoven {
                    member_ref,
                    sequence_num,
                })
            }
            3 => {
                let settlement_digest = self.read_hash()?;
                Ok(BraidEvent::SettlementFinalized { settlement_digest })
            }
            4 => {
                let collapse_witness = self.read_hash()?;
                let outcome_digest = self.read_hash()?;
                Ok(BraidEvent::BraidCollapsed {
                    collapse_witness,
                    outcome_digest,
                })
            }
            code => Err(WalDecodeError::UnknownEnumCode {
                enum_name: "BraidEvent",
                code,
            }),
        }
    }

    fn read_vec(&mut self) -> Result<Vec<u8>, WalDecodeError> {
        let len = usize::try_from(self.read_u64()?).map_err(|_| WalDecodeError::UnexpectedEof)?;
        let end = self
            .offset
            .checked_add(len)
            .ok_or(WalDecodeError::UnexpectedEof)?;
        let Some(bytes) = self.bytes.get(self.offset..end) else {
            return Err(WalDecodeError::UnexpectedEof);
        };
        self.offset = end;
        Ok(bytes.to_vec())
    }

    fn finish(&self) -> Result<(), WalDecodeError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(WalDecodeError::TrailingBytes)
        }
    }
}

fn checkpoint_temp_path(path: &Path) -> Result<PathBuf, WalCheckpointIoError> {
    let file_name = path
        .file_name()
        .ok_or(WalCheckpointIoError::MissingParentDirectory)?;
    let temp_name = format!(".{}.tmp", file_name.to_string_lossy());
    Ok(path.with_file_name(temp_name))
}

fn checkpoint_file_bytes(checkpoint: &CheckpointRecord) -> Vec<u8> {
    let payload = checkpoint.to_payload_bytes();
    let digest = checkpoint.checkpoint_digest();
    let mut out = Vec::new();
    out.extend_from_slice(CHECKPOINT_FILE_MAGIC);
    out.extend_from_slice(&len_u64(payload.len()).to_le_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&digest);
    out
}

fn parse_checkpoint_file_bytes(bytes: &[u8]) -> Result<CheckpointRecord, WalCheckpointIoError> {
    if bytes.get(..CHECKPOINT_FILE_MAGIC.len()) != Some(CHECKPOINT_FILE_MAGIC.as_slice()) {
        return Err(WalCheckpointIoError::InvalidMagic);
    }
    let mut offset = CHECKPOINT_FILE_MAGIC.len();
    let len_end = offset.checked_add(8).ok_or(WalDecodeError::UnexpectedEof)?;
    let Some(len_bytes) = bytes.get(offset..len_end) else {
        return Err(WalCheckpointIoError::Decode(WalDecodeError::UnexpectedEof));
    };
    let mut payload_len = [0; 8];
    payload_len.copy_from_slice(len_bytes);
    offset = len_end;
    let payload_len = usize::try_from(u64::from_le_bytes(payload_len))
        .map_err(|_| WalDecodeError::UnexpectedEof)?;
    let payload_end = offset
        .checked_add(payload_len)
        .ok_or(WalDecodeError::UnexpectedEof)?;
    let Some(payload) = bytes.get(offset..payload_end) else {
        return Err(WalCheckpointIoError::Decode(WalDecodeError::UnexpectedEof));
    };
    let digest_end = payload_end
        .checked_add(32)
        .ok_or(WalDecodeError::UnexpectedEof)?;
    let Some(digest_bytes) = bytes.get(payload_end..digest_end) else {
        return Err(WalCheckpointIoError::Decode(WalDecodeError::UnexpectedEof));
    };
    if digest_end != bytes.len() {
        return Err(WalCheckpointIoError::Decode(WalDecodeError::TrailingBytes));
    }
    let checkpoint = CheckpointRecord::from_payload_bytes(payload)?;
    if digest_bytes != checkpoint.checkpoint_digest() {
        return Err(WalCheckpointIoError::DigestMismatch);
    }
    Ok(checkpoint)
}

fn sync_directory(path: &Path) -> Result<(), WalCheckpointIoError> {
    File::open(path)?.sync_all()?;
    Ok(())
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}
