// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Reference trusted runtime host loop.
//!
//! This module names the local host role for the v0.1.0 contract path. It is a
//! convenience wrapper around existing Echo runtime pieces; it does not create a
//! daemon, does not make wall-clock cadence semantic, and does not give
//! application code tick authority.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use thiserror::Error;

pub(crate) mod direct_seam;
#[cfg(test)]
mod effect_tick_tests;
mod granted_read;
#[cfg(test)]
mod granted_read_tests;
#[cfg(test)]
mod host_session_tests;
mod host_sessions;
mod observation_cache;
mod observed_context;
mod retained_strands;
mod slot_tick;
pub use slot_tick::SlotReceiptEntry;
mod unfinished_work;

pub use granted_read::{
    GrantedAtomRead, GrantedAtomReadError, GrantedDiscoveryError, GrantedNodeDiscovery,
    GrantedNodePresence, MAX_GRANTED_ATOM_READ_BYTES,
};
pub use host_sessions::{
    HostSessionError, HostSessionId, HostSessionState, MAX_LIVE_HOST_SESSIONS,
};
use observation_cache::ObservationStore;
pub use observation_cache::{
    EchoBoundedReadObservationFactsV1, EchoBoundedReadObservationLookupV1,
    EchoBoundedReadObservationOutcomeKindV1, DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1,
};
pub use observed_context::EchoOperationContextErrorV1;
pub use unfinished_work::{LateGrantRefusal, UnfinishedWork};

use crate::causal_anchor::prepare_causal_anchor_admission;
#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
use crate::contract_host::{decode_canonical_eint, encode_canonical_eint};
use crate::coordinator::{SuperTickUndo, TicketedIngressStagingRollback};
use crate::effect_package_host::{EffectPackageHostError, EffectPackageRoute};
#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
use crate::provider_contract::admit_provider_contract_package_v1;

use crate::{
    causal_wal::{
        affected_frontiers_root, build_causal_anchor_admission_transaction,
        build_executable_operation_installation_transaction,
        build_executable_operation_tick_transaction, build_recovery_certificate,
        build_replayable_tick_batch_transaction, build_replayable_tick_transaction,
        build_submission_acceptance_with_material_transaction,
        causal_anchor_frontier_digest_from_evidence, causal_anchor_genesis_frontier_digest,
        causal_history_genesis_frontier_digest, decode_tick_receipt_records,
        established_store_identity, logical_causal_history_frontier_digest,
        read_filesystem_store_identity, recover_from_frames_and_commits, recover_receipt_index,
        recover_submission_index, recovered_submission_receipt_index_root,
        tick_receipt_payload_is_batch, trusted_runtime_wal_digest,
        validate_recovered_causal_anchor_history, AffectedFrontier, AffectedFrontierKind,
        ExternalActionCoordinatorCapability, FilesystemWalStore, InMemoryWalStore, Lsn,
        PayloadCodecId, PayloadSchemaId, RecoveredCausalAnchorAdmission, RecoveredReceiptIndex,
        RecoveredSubmissionIndex, RecoveryAccessMode, RecoveryCertificate, RecoveryScanReport,
        SubmissionAcceptanceRecord, TickReceiptRecord, WalAppendAuthority, WalBuildError,
        WalCommittedTransaction, WalDecodeError, WalDurabilityMode, WalReceiptCorrelationRecord,
        WalRecordKind, WalRecoveryError, WalRecoveryIndexError, WalRuntimeStateDeltaRecord,
        WalSegmentId, WalStoreError, WalStoreIdentity, WalStorePort, WalStoreSnapshot,
        WalSubmissionEnvelopeRecord, WalTickDecision, WalTransactionBuilder, WalTransactionCommit,
        WalTransactionId, WalTransactionKind, WriterEpochId, WriterEpochRequest,
        TRUSTED_RUNTIME_WAL_DOMAIN,
    },
    echo_operation::{
        action_admission_evidence_matches_v1, action_application_basis_matches_state_v1,
        action_batch_composition_digest_from_receipts_v1, action_batch_patch_from_preparations_v1,
        action_preparation_identity_matches_v1, admit_action_invocation_v1,
        admit_operation_package, decode_invocation_route_v1,
        echo_operation_action_invocation_bytes_v1, inspect_action_invocation_v1,
        installed_from_admitted, not_committed_basis_changed,
        not_committed_evaluation_authority_mismatch, not_committed_installation_unavailable,
        operation_descent_stack, prepare_operation_v1, reconstruct_action_evaluation_v1,
        reconstruct_action_preparation_v1, recover_action_outcome_v1,
        recover_committed_execution_receipt_v1, recover_operation_installation,
        restore_operation_catalog_entry, retain_action_outcome_v1, retain_committed_execution_v1,
        retain_operation_installation, settlement::settle_action_batch_v1,
        validate_receipt_application_result_v1, validate_receipt_installation_v1,
        BoundedReadAdmissionAuthorityV1, EchoBoundedReadGrantV1, EchoOperationActionAdmissionV1,
        EchoOperationEvaluationAuthorityV1, SchedulerEchoOperationCandidateV1,
    },
    AdmittedEchoOperationInvocation, AdmittedExecutableOperationPackage,
    CausalAnchorAdmissionRequest, CausalAnchorClaim, CausalAnchorError, CausalAnchorId,
    CausalAnchorRootSupportPolicy, CausalAnchorSupportError, CausalFrontierRef,
    CausalReceiptHistoryObstruction, CausalReceiptHistoryPage, CausalReceiptHistoryRequest,
    ContractInverseDerivation, ContractInverseHistoryObstruction, ContractInverseObstruction,
    ContractObstruction, ContractObstructionKind, ContractObstructionSubject,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionError, EchoOperationAdmissionPolicy,
    EchoOperationApplicationBasisV1, EchoOperationArtifactErrorV1, EchoOperationCommitErrorV1,
    EchoOperationEvaluationBasisV1, EchoOperationExecutionEvidenceV1,
    EchoOperationInstallationErrorV1, EchoOperationInvocationAdmissionError,
    EchoOperationInvocationAdmissionErrorKind, EchoOperationInvocationAdmissionPolicy,
    EchoOperationPreparationV1, EchoOperationReceiptV1, EchoOperationTerminalPostureV1, Engine,
    IngressEnvelope, IngressEnvelopeDecodeError, IngressSubmissionGeneration,
    InstalledEchoOperation, IntentOutcome, IntentOutcomeDecision, IntentOutcomeObservation,
    IntentSubmissionHandle, IntentSubmissionRecord, ObservationArtifact, ObservationAt,
    ObservationCoordinate, ObservationError, ObservationRequest, ObservationService,
    PreparedEchoOperationV1, ProvenanceEntry, ProvenanceService, ProvenanceStore,
    ReceiptCorrelationPersistenceRecord, ReceiptCorrelationRecord, RetainedProvenanceError,
    RuntimeError, SchedulerCoordinator, StepRecord, StorageObservation, TickReceiptDisposition,
    TickReceiptRejection, TicketedRuntimeIngressAuthority, WitnessedSubmissionPersistenceRecord,
    WitnessedSubmissionPersistenceSnapshot, WorldlineRuntime,
};
#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
use crate::{
    AdmittedProviderContractPackageV1, ContractInverseAdmissionRequest, ContractInverseContext,
    ContractOperationKind, IngressCausalParent, IngressPayload, InstalledContractPackage,
    InstalledContractPackageError, InstalledContractPackageRecord,
    InstalledProviderContractPackageRecordV1, OpticAdmissionTicket, ProviderContractAdmissionError,
    ProviderContractAdmissionPolicyV1, ProviderContractInstallationError,
    ProviderContractPackageInstallerV1, ProviderContractPackageProposalV1,
    ProviderPackageReferenceV1, TicketedRuntimeIngressDisposition,
};
use crate::{Hash, HistoryError};

#[cfg(any(test, feature = "host_test"))]
use crate::causal_wal::FilesystemWalFaultPlan;

#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
const INSTALLED_CONTRACT_HOST_ADMISSION_DIGEST_DOMAIN: &[u8] =
    b"echo:trusted-host-installed-contract-admission:v1\0";
#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
const PROVIDER_CONTRACT_HOST_ADMISSION_DIGEST_DOMAIN: &[u8] =
    b"echo:trusted-host-provider-contract-admission:v1\0";
const ECHO_OPERATION_ACTION_ADMISSION_DIGEST_DOMAIN: &[u8] =
    b"echo:trusted-host-executable-operation-action-admission:v1\0";

/// Error returned by the reference trusted host loop.
#[derive(Debug, Error)]
pub enum TrustedRuntimeHostError {
    /// A private effect frame could not bind its parent or resource limits.
    #[error("trusted runtime host effect frame setup error: {0}")]
    EffectFrameSetup(#[from] crate::edict_effects::EffectFrameSetupError),
    /// Provenance initialization failed.
    #[error("trusted runtime host provenance error: {0}")]
    Provenance(#[from] HistoryError),
    /// Scheduler/runtime work failed.
    #[error("trusted runtime host runtime error: {0}")]
    Runtime(Box<RuntimeError>),
    /// The host's attempt sequence is exhausted: the next no-commit unit is
    /// refused as a scheduler fault with nothing changed (ruling C016 N1
    /// rule 5).
    #[error("trusted runtime host action attempt sequence is exhausted")]
    ActionAttemptSequenceExhausted,
    /// The app used the WAL-backed ACK path before a runtime WAL was configured.
    #[error("trusted runtime host runtime WAL is unavailable")]
    RuntimeWalUnavailable,
    /// No host-owned generic root-support policy is installed for anchor admission.
    #[error("trusted runtime host causal-anchor support policy is unavailable")]
    CausalAnchorSupportPolicyUnavailable,
    /// The application supplied a malformed causal-anchor claim.
    #[error("trusted runtime host causal-anchor claim error: {0}")]
    CausalAnchorClaim(#[from] CausalAnchorError),
    /// The host-owned generic root-support policy refused the anchor claim.
    #[error("trusted runtime host causal-anchor support error: {0}")]
    CausalAnchorSupport(#[from] CausalAnchorSupportError),
    /// The requested anchor basis is not the current durable causal frontier.
    #[error("trusted runtime host causal-anchor basis is stale")]
    CausalAnchorBasisStale {
        /// Basis named by the application request.
        requested: Hash,
        /// Current logical frontier derived from durable runtime history.
        current: Hash,
    },
    /// Contract-defined inverse resolution was causally obstructed.
    #[error("trusted runtime host contract inverse obstruction: {0}")]
    ContractInverse(#[from] ContractInverseObstruction),
    /// Runtime WAL append or build failed.
    #[error("trusted runtime host WAL error: {0}")]
    Wal(#[from] TrustedRuntimeWalError),
    /// The host reached its caller-supplied scheduler-pass bound before idling.
    #[error("trusted runtime host exceeded scheduler pass limit: {max_scheduler_passes}")]
    SchedulerPassLimitExceeded {
        /// Maximum scheduler passes the caller allowed.
        max_scheduler_passes: u64,
    },
    /// A privately evaluated operation could not produce complete commit material.
    #[error("trusted runtime host executable-operation commit error: {0}")]
    EchoOperationCommit(#[from] EchoOperationCommitErrorV1),
    /// Exact executable-operation retained material was malformed.
    #[error("trusted runtime host executable-operation artifact error: {0}")]
    EchoOperationArtifact(#[from] EchoOperationArtifactErrorV1),
    /// Runtime-owned Action admission policy is not installed.
    #[error("trusted runtime host executable-operation Action admission policy is unavailable")]
    EchoOperationActionAdmissionPolicyUnavailable,
    /// Runtime-owned admission refused a durably accepted executable Action.
    #[error("trusted runtime host executable-operation Action admission error: {0}")]
    EchoOperationActionAdmission(#[from] EchoOperationInvocationAdmissionError),
    /// Executable-operation installation conflicted with installed authority.
    #[error("trusted runtime host executable-operation installation error: {0}")]
    EchoOperationInstallation(#[from] EchoOperationInstallationErrorV1),
}

impl From<RuntimeError> for TrustedRuntimeHostError {
    fn from(error: RuntimeError) -> Self {
        Self::Runtime(Box::new(error))
    }
}

impl From<EffectPackageHostError> for TrustedRuntimeHostError {
    fn from(error: EffectPackageHostError) -> Self {
        match error {
            EffectPackageHostError::Provenance(error) => Self::Provenance(error),
            EffectPackageHostError::Runtime(error) => Self::Runtime(error),
            EffectPackageHostError::EffectFrameSetup(error) => Self::EffectFrameSetup(error),
            EffectPackageHostError::EchoOperationInstallation(error) => {
                Self::EchoOperationInstallation(error)
            }
        }
    }
}

/// Error returned by the trusted runtime WAL adapter.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TrustedRuntimeWalError {
    /// The slot request, authority or recovered decision was inconsistent.
    #[error("invalid or inconsistent slot transaction")]
    InvalidSlotTransaction,
    /// Retained operation contexts could not be validated.
    #[error("trusted runtime WAL context error: {0}")]
    OperationContext(#[from] EchoOperationContextErrorV1),
    /// An earlier append must be reconciled before another can reach storage.
    #[error("trusted runtime WAL writer prefix requires reconciliation")]
    UncertainWriterPrefix,
    /// Storage failed while commit syncs were deferred. Records written before
    /// the failure are not known to be durable, so this adapter refuses
    /// further work until the host reopens the WAL and recovers from what
    /// storage actually holds.
    #[error("trusted runtime WAL storage failed; reopen the WAL to recover")]
    StorageFailed,
    /// The log was read, and does not hold the last commit this host knows to
    /// be in it. It was moved away, cut or replaced. What was read is not the
    /// log, so it shows nothing about a record that is missing there.
    #[error("the trusted runtime WAL lacks the last commit this host knows")]
    KnownEndMissing,
    /// WAL transaction construction failed before storage append.
    #[error("trusted runtime WAL transaction build error: {0}")]
    Build(#[from] WalBuildError),
    /// WAL storage failed before durable acknowledgement.
    #[error("trusted runtime WAL store error: {0}")]
    Store(#[from] WalStoreError),
    /// WAL recovery failed while rebuilding runtime evidence.
    #[error("trusted runtime WAL recovery error: {0}")]
    Recovery(#[from] WalRecoveryError),
    /// A retained submission envelope could not be decoded.
    #[error("trusted runtime WAL retained envelope decode failed for submission {submission_id:?}: {error}")]
    SubmissionEnvelopeDecode {
        /// Submission whose retained envelope was malformed.
        submission_id: Hash,
        /// Typed retained-envelope codec error.
        error: IngressEnvelopeDecodeError,
    },
    /// Retained submission material disagreed with acceptance evidence.
    #[error("trusted runtime WAL retained envelope mismatched submission {submission_id:?}")]
    SubmissionEnvelopeMismatch {
        /// Submission whose retained material was inconsistent.
        submission_id: Hash,
    },
    /// Multiple retained records disagreed for one submission.
    #[error("trusted runtime WAL retained envelope conflicted for submission {submission_id:?}")]
    SubmissionEnvelopeConflict {
        /// Submission whose retained records conflicted.
        submission_id: Hash,
    },
    /// Recovered history attributes decisions to submissions the recovered
    /// acceptance log does not cover, so admission coverage cannot be
    /// established for that worldline.
    #[error("trusted runtime WAL recovery cannot establish admission coverage for worldline {worldline_id:?}")]
    AdmissionCoverageUnestablished {
        /// Worldline whose restored history is not covered.
        worldline_id: crate::WorldlineId,
    },
    /// Recovery cannot restore an accepted submission without envelope material.
    #[error("trusted runtime WAL is missing retained envelope material for submission {submission_id:?}")]
    SubmissionEnvelopeMissing {
        /// Accepted submission whose canonical envelope was unavailable.
        submission_id: Hash,
    },
    /// Receipt correlation parents disagreed with the retained ingress envelope.
    #[error(
        "trusted runtime WAL causal parents mismatched submission {submission_id:?} receipt {receipt_ref_digest:?}"
    )]
    ReceiptCorrelationCausalParentsMismatch {
        /// Submission whose retained causal-parent claims disagreed.
        submission_id: Hash,
        /// Identity digest of the receipt carrying the conflicting correlation.
        receipt_ref_digest: Hash,
    },
    /// A replayable runtime state delta could not be encoded or decoded.
    #[error("trusted runtime WAL retained state-delta codec error: {0}")]
    RuntimeStateDeltaCodec(#[from] RetainedProvenanceError),
    /// Recovery cannot restore a decided receipt without replayable state material.
    #[error(
        "trusted runtime WAL is missing replayable state material for receipt {receipt_digest:?}"
    )]
    RuntimeStateDeltaMissing {
        /// Receipt whose committed state transition lacks replayable material.
        receipt_digest: Hash,
    },
    /// Two retained state deltas disagreed at one worldline tick.
    #[error("trusted runtime WAL retained state delta conflicted for worldline {worldline_id:?} tick {worldline_tick:?}")]
    RuntimeStateDeltaConflict {
        /// Worldline whose retained transition conflicted.
        worldline_id: crate::WorldlineId,
        /// Tick whose retained transition conflicted.
        worldline_tick: crate::WorldlineTick,
    },
    /// Retained executable-operation material failed canonical self-validation.
    #[error("trusted runtime WAL executable-operation artifact error: {0}")]
    EchoOperationArtifact(#[from] EchoOperationArtifactErrorV1),
    /// Recovered executable-operation installations conflicted.
    #[error("trusted runtime WAL executable-operation installation error: {0}")]
    EchoOperationInstallation(#[from] EchoOperationInstallationErrorV1),
    /// More than one committed transaction retained the same typed operation receipt.
    #[error(
        "trusted runtime WAL recovered duplicate executable-operation receipt {receipt_digest:?}"
    )]
    EchoOperationReceiptConflict {
        /// Content identity claimed by more than one operation-tick transaction.
        receipt_digest: Hash,
    },
    /// A committed operation receipt disagreed with its retained state transition.
    #[error("trusted runtime WAL executable-operation receipt/state mismatch: {detail}")]
    EchoOperationExecutionMismatch {
        /// Stable explanation of the mismatched commitments.
        detail: &'static str,
    },
    /// A committed operation transaction carried the wrong exact frontier transition.
    #[error(
        "trusted runtime WAL executable-operation frontier mismatched transaction {transaction_id:?}: expected {expected:?}, actual {actual:?}"
    )]
    EchoOperationFrontierMismatch {
        /// Operation transaction whose frontier commitment was inconsistent.
        transaction_id: Hash,
        /// Root recomputed from the exact retained operation material.
        expected: Hash,
        /// Affected-frontier root carried by the committed transaction.
        actual: Hash,
    },
    /// Causal-anchor recovery omitted evidence for an anchor transaction.
    #[error("trusted runtime WAL omitted recovered causal-anchor admission for transaction {transaction_id:?}")]
    CausalAnchorAdmissionMissing {
        /// Transaction whose canonical anchor evidence was unavailable.
        transaction_id: Hash,
    },
    /// A recovered anchor claim named a basis other than its transaction basis.
    #[error(
        "trusted runtime WAL causal-anchor basis mismatched transaction {transaction_id:?}: claimed {claimed:?}, recovered {recovered:?}"
    )]
    CausalAnchorBasisMismatch {
        /// Transaction carrying the inconsistent anchor admission.
        transaction_id: Hash,
        /// Basis encoded in the recovered anchor claim and receipt.
        claimed: Hash,
        /// Logical causal-history frontier immediately before the transaction.
        recovered: Hash,
    },
    /// Recovered anchor evidence was not bound to its exact frontier transition.
    #[error(
        "trusted runtime WAL causal-anchor frontier mismatched transaction {transaction_id:?}: expected {expected:?}, actual {actual:?}"
    )]
    CausalAnchorFrontierMismatch {
        /// Transaction carrying the unattested anchor-index transition.
        transaction_id: Hash,
        /// Root of the exact reconstructed causal-anchor frontier transition.
        expected: Hash,
        /// Affected-frontier root carried by the recovered commit marker.
        actual: Hash,
    },
    /// Distinct recovered admissions claimed the same stable anchor identity.
    #[error("trusted runtime WAL recovered duplicate causal-anchor id {anchor_id:?}")]
    CausalAnchorIdConflict {
        /// Anchor identity claimed by more than one admission.
        anchor_id: CausalAnchorId,
    },
    /// More than one recovered admission matched one canonical claim digest.
    #[error("trusted runtime WAL recovered ambiguous causal-anchor claim {claim_digest:?}")]
    CausalAnchorClaimConflict {
        /// Canonical claim digest with ambiguous recovered evidence.
        claim_digest: Hash,
    },
    /// A basis-pinned observation named a frontier outside recovered history.
    #[error("trusted runtime WAL causal-history basis is unavailable: {requested:?}")]
    CausalHistoryBasisUnavailable {
        /// Requested logical causal-history frontier digest.
        requested: Hash,
    },
    /// Live runtime authority contains state absent from the recovered WAL.
    #[error("trusted runtime WAL activation would forget process-only {gap:?} authority")]
    RuntimeAuthorityNotDurable {
        /// Category of live authority missing from durable recovery evidence.
        gap: RuntimeWalActivationGap,
    },
    /// Evidence catalog operations failed.
    #[error("trusted runtime evidence catalog error: {0}")]
    EvidenceCatalog(#[from] crate::evidence::EvidenceCatalogError),
    /// Runtime outcome evidence could not be matched to the receipt correlation.
    #[error(
        "trusted runtime WAL tick outcome unavailable for submission {submission_id:?} receipt {receipt_digest:?}"
    )]
    TickOutcomeUnavailable {
        /// Submission whose scheduler tick outcome should have been decided.
        submission_id: Hash,
        /// Receipt digest expected by the new correlation.
        receipt_digest: Hash,
    },
    /// A recovered WAL tick record asserts a decision the retained receipt
    /// does not yield for that submission (#873).
    #[error(
        "trusted runtime WAL tick decision for submission {submission_id:?} is recorded as {recorded:?} but the retained receipt yields {retained:?}"
    )]
    TickDecisionMismatch {
        /// Submission whose recorded decision disagrees.
        submission_id: Hash,
        /// Decision the WAL tick record asserts.
        recorded: WalTickDecision,
        /// Decision derived from the retained receipt.
        retained: WalTickDecision,
    },
    /// Runtime outcome evidence did not match the receipt correlation.
    #[error(
        "trusted runtime WAL receipt digest mismatch: expected {expected_receipt_digest:?}, observed {observed_receipt_digest:?}"
    )]
    TickReceiptDigestMismatch {
        /// Receipt digest expected by the new correlation.
        expected_receipt_digest: Hash,
        /// Receipt digest observed through the outcome surface.
        observed_receipt_digest: Hash,
    },
    /// Filesystem WAL cannot safely roll back multiple durable tick commits as
    /// separate transactions.
    #[error(
        "trusted runtime WAL filesystem adapter cannot atomically commit {transaction_count} {transaction_kind:?} transactions"
    )]
    FilesystemAtomicBatchUnsupported {
        /// Transaction kind that would require atomic multi-transaction append.
        transaction_kind: WalTransactionKind,
        /// Number of transactions in the attempted durable batch.
        transaction_count: usize,
    },
    /// The in-memory WAL rollback snapshot was unexpectedly unavailable.
    #[error("trusted runtime in-memory WAL rollback snapshot is unavailable")]
    InMemoryRollbackSnapshotUnavailable,
    /// Per-Action receipt records do not describe one exact scheduler Tick.
    #[error("trusted runtime WAL scheduler Tick batch is internally inconsistent")]
    SchedulerTickBatchMismatch,
}

/// Live runtime authority category that a WAL activation cannot safely recover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeWalActivationGap {
    /// A witnessed submission has no durable acceptance and envelope evidence.
    WitnessedSubmission,
    /// A staged ticketed ingress has no durable decision correlation.
    TicketedIngress,
    /// A receipt correlation has no durable tick transaction.
    ReceiptCorrelation,
    /// A provenance entry has no replayable durable state delta.
    Provenance,
    /// A writer-head inbox contains pending process-only ingress.
    PendingIngress,
    /// The runtime cycle has advanced beyond durable tick evidence.
    GlobalTick,
    /// A live worldline frontier differs from its retained provenance history.
    WorldlineState,
    /// Installed executable meaning has no exact durable installation record.
    ExecutableOperationInstallation,
    /// The log in use issued sessions that the new log does not hold exactly,
    /// or it cannot say how its sessions stand.
    HostSessions,
}

/// Summary returned after a trusted host runs the scheduler until idle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrustedRuntimeHostRunReport {
    /// Scheduler passes attempted, including the final idle pass.
    pub scheduler_passes: u64,
    /// Scheduler-owned step records committed across non-idle passes.
    pub committed_steps: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct EchoOperationActionSchedulerPostureV1 {
    pending: usize,
    admitted: usize,
    admission_obstructions: usize,
}

/// One Echo causal-anchor admission observed in committed control history.
///
/// The enclosed fact and receipt are the semantic evidence. WAL coordinates on
/// the recovered admission prove how that transition was made durable, while
/// the before/after bases place it in Echo's ordered causal history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WitnessedCausalAnchorAdmission {
    admission: RecoveredCausalAnchorAdmission,
    basis_before: CausalFrontierRef,
    basis_after: CausalFrontierRef,
    transition_ordinal: usize,
}

impl WitnessedCausalAnchorAdmission {
    fn new(
        admission: RecoveredCausalAnchorAdmission,
        basis_before: CausalFrontierRef,
        basis_after: CausalFrontierRef,
        transition_ordinal: usize,
    ) -> Self {
        Self {
            admission,
            basis_before,
            basis_after,
            transition_ordinal,
        }
    }

    /// Returns the admitted fact, receipt, and durable carrier evidence.
    #[must_use]
    pub const fn admission(&self) -> &RecoveredCausalAnchorAdmission {
        &self.admission
    }

    /// Returns the causal frontier immediately before admission.
    #[must_use]
    pub const fn basis_before(&self) -> &CausalFrontierRef {
        &self.basis_before
    }

    /// Returns the causal frontier produced by admission.
    #[must_use]
    pub const fn basis_after(&self) -> &CausalFrontierRef {
        &self.basis_after
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RecoveredEchoOperationActionInstallationOrder {
    package_ordinals: BTreeMap<crate::EchoOperationPackageIdV1, usize>,
    installation_count_before_tick: BTreeMap<Hash, usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RecoveredEchoOperationActionOutcomeValidationMetrics {
    #[cfg(any(test, feature = "host_test"))]
    indexed_package_lookups: usize,
    #[cfg(any(test, feature = "host_test"))]
    installation_order_lookups: usize,
}

/// Read-only runtime WAL recovery report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedRuntimeWalRecovery {
    /// Recovery certificate summarizing committed history replay.
    pub certificate: RecoveryCertificate,
    /// Rebuilt submission posture index.
    pub submissions: RecoveredSubmissionIndex,
    /// Rebuilt receipt/correlation index.
    pub receipts: RecoveredReceiptIndex,
    /// Replayable witnessed submission ledger reconstructed from retained envelopes.
    pub witnessed_submissions: WitnessedSubmissionPersistenceSnapshot,
    /// Accepted submissions whose canonical envelope material was unavailable.
    pub missing_submission_envelopes: Vec<Hash>,
    /// Replayable scheduler local commits reconstructed from retained state deltas.
    pub provenance_entries: Vec<ProvenanceEntry>,
    /// Decided receipts whose legacy state-delta record retained only a digest.
    pub missing_runtime_state_deltas: Vec<Hash>,
    /// Receipt correlations reconstructed from atomic tick transactions.
    pub receipt_correlations: Vec<ReceiptCorrelationPersistenceRecord>,
    /// Ordered Echo control history for committed causal-anchor admissions.
    pub causal_anchor_history: Vec<WitnessedCausalAnchorAdmission>,
    /// Exact executable meaning reconstructed from retained installation records.
    pub installed_echo_operations: Vec<InstalledEchoOperation>,
    /// Typed receipts reconstructed from executable-operation tick records.
    pub echo_operation_receipts: Vec<EchoOperationReceiptV1>,
    /// Typed executable-operation Action outcomes reconstructed from
    /// scheduler-owned Tick records, keyed by witnessed submission.
    pub echo_operation_action_outcomes: Vec<(Hash, Hash, EchoOperationActionOutcomeV1)>,
    echo_operation_action_decisions: BTreeMap<Hash, WalTickDecision>,
    echo_operation_action_installation_order: RecoveredEchoOperationActionInstallationOrder,
    causal_history_frontiers: Vec<CausalFrontierRef>,
    /// Bounded-read grants from the log's durable grant records, by grant
    /// identity, with their transaction ordinals (C009 "Recovery"; C016 V8).
    bounded_read_grants: BTreeMap<Hash, (usize, EchoBoundedReadGrantV1)>,
    /// The ordinal of the scheduler Tick transaction that records each
    /// Action submission's attempt.
    echo_operation_action_positions: BTreeMap<Hash, usize>,
    /// Recorded units that made no application commit (ruling C016 N1), in
    /// log order: each one's transaction ordinal, payload and record.
    action_attempts: Vec<RecoveredActionAttemptV1>,
    /// Durable static admission refusals (C016 N2 rule 8), in log order.
    admission_refusals: Vec<RecoveredAdmissionRefusalV1>,
    /// The transaction ordinal of each submission's durable acceptance.
    submission_positions: BTreeMap<Hash, usize>,
    /// The transaction ordinal of each package's first installation, so an
    /// attempt is checked against the packages installed before it, as the
    /// Tick outcome path is (#1289).
    installation_positions: BTreeMap<crate::EchoOperationPackageIdV1, usize>,
    /// The ordinal and coordinate of every scheduler commit, in log order,
    /// so an attempt's parent is resolved at its position (C016 N1 rule 7); a
    /// direct-seam commit is one too.
    scheduler_commit_positions: Vec<(
        usize,
        crate::WorldlineId,
        crate::WorldlineTick,
        Hash,
        crate::GlobalTick,
    )>,
}

/// The transaction ordinal of each submission's durable acceptance.
fn recover_submission_positions(
    report: &RecoveryScanReport,
) -> Result<BTreeMap<Hash, usize>, TrustedRuntimeWalError> {
    let mut positions = BTreeMap::new();
    for (position, transaction) in report.transactions.iter().enumerate() {
        if transaction.commit.transaction_kind == WalTransactionKind::SubmissionIntake
            && !is_admission_refusal_transaction(transaction)
        {
            let record = submission_acceptance_record_from_transaction(transaction)?;
            positions.entry(record.submission_id).or_insert(position);
        }
    }
    Ok(positions)
}

/// The terminal obstructions of a reopened host: each durable refusal, bound
/// to the submission's retained envelope (C016 N2 rule 7, Identity). A
/// submission that is refused and also decided elsewhere is an error, since
/// a submission is terminal in one place only (C016 N4 rule 4).
fn restore_admission_refusals_v1(
    runtime: &WorldlineRuntime,
    outcomes: &BTreeMap<Hash, EchoOperationActionOutcomeV1>,
    refusals: &[RecoveredAdmissionRefusalV1],
    installations: &[InstalledEchoOperation],
    installation_positions: &BTreeMap<crate::EchoOperationPackageIdV1, usize>,
) -> Result<BTreeMap<Hash, AdmissionObstructionV1>, TrustedRuntimeWalError> {
    let mismatch = |detail| TrustedRuntimeWalError::EchoOperationExecutionMismatch { detail };
    let mut restored = BTreeMap::new();
    for refusal in refusals {
        let record = &refusal.record;
        let submission = runtime
            .witnessed_submission(&record.submission_id)
            .ok_or_else(|| mismatch("an admission refusal names no recovered submission"))?;
        if submission.ingress_id != record.ingress_id {
            return Err(mismatch("an admission refusal names another ingress"));
        }
        let envelope = runtime
            .witnessed_submission_envelope(&record.submission_id)
            .ok_or_else(|| mismatch("an admission refusal has no retained envelope"))?;
        let invocation_bytes = echo_operation_action_invocation_bytes_v1(envelope)
            .ok_or_else(|| mismatch("an admission refusal names no Action envelope"))?;
        if !crate::echo_operation::admission_refusal_identity_matches_v1(
            record,
            invocation_bytes,
            &envelope.to_retained_bytes(),
        ) {
            return Err(mismatch(
                "an admission refusal's identity differs from its envelope",
            ));
        }
        if outcomes.contains_key(&record.submission_id) {
            return Err(mismatch("a refused submission also has an outcome"));
        }
        // Re-evaluation by code (C016 Table 71): against the installation
        // the invocation names, if it was installed before the record.
        let installed = decode_invocation_route_v1(invocation_bytes)
            .ok()
            .filter(|(package_id, _)| {
                installation_positions
                    .get(package_id)
                    .is_some_and(|installed_at| *installed_at < refusal.position)
            })
            .and_then(|(package_id, _)| {
                installations
                    .iter()
                    .find(|installed| installed.package_id() == package_id)
            });
        crate::echo_operation::admission_refusal_recovers_v1(record, installed, invocation_bytes)
            .map_err(mismatch)?;
        let kind = crate::echo_operation::admission_refusal_kind_v1(record)
            .ok_or_else(|| mismatch("an admission refusal names no admission error"))?;
        restored.insert(
            record.submission_id,
            AdmissionObstructionV1 {
                kind,
                terminal: true,
            },
        );
    }
    Ok(restored)
}

/// One recovered admission refusal transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RecoveredAdmissionRefusalV1 {
    position: usize,
    payload: Vec<u8>,
    record: crate::echo_operation::AdmissionRefusalRecordV1,
}

/// The admission refusal records of a log, in order (C016 N2 rule 8). Each
/// names a submission durably accepted earlier in the log, at most once.
fn recover_admission_refusals(
    report: &RecoveryScanReport,
    submission_positions: &BTreeMap<Hash, usize>,
) -> Result<Vec<RecoveredAdmissionRefusalV1>, TrustedRuntimeWalError> {
    let mut refusals: Vec<RecoveredAdmissionRefusalV1> = Vec::new();
    for (position, transaction) in report.transactions.iter().enumerate() {
        if transaction.commit.transaction_kind != WalTransactionKind::SubmissionIntake
            || !is_admission_refusal_transaction(transaction)
        {
            continue;
        }
        if transaction.frames.len() != 1 {
            return Err(decode_trusted_runtime_wal_payload(
                WalDecodeError::InvalidEmbeddedFrame,
            ));
        }
        let payload = transaction.frames[0].payload.canonical_bytes.clone();
        let record =
            crate::echo_operation::decode_admission_refusal_record(&payload).map_err(|error| {
                TrustedRuntimeWalError::EchoOperationExecutionMismatch { detail: error.0 }
            })?;
        let accepted_before = submission_positions
            .get(&record.submission_id)
            .is_some_and(|accepted| *accepted < position);
        if !accepted_before {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "an admission refusal names no earlier durable acceptance",
            });
        }
        if refusals
            .iter()
            .any(|refusal| refusal.record.submission_id == record.submission_id)
        {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "a submission is refused at admission twice",
            });
        }
        refusals.push(RecoveredAdmissionRefusalV1 {
            position,
            payload,
            record,
        });
    }
    Ok(refusals)
}

/// One recovered attempt transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RecoveredActionAttemptV1 {
    position: usize,
    payload: Vec<u8>,
    record: crate::echo_operation::AttemptRecordV1,
}

/// The attempt records and the scheduler commits of a log, in order.
#[allow(clippy::type_complexity)]
fn recover_action_attempts(
    report: &RecoveryScanReport,
) -> Result<
    (
        Vec<RecoveredActionAttemptV1>,
        Vec<(
            usize,
            crate::WorldlineId,
            crate::WorldlineTick,
            Hash,
            crate::GlobalTick,
        )>,
    ),
    TrustedRuntimeWalError,
> {
    let mut attempts = Vec::new();
    let mut commits = Vec::new();
    for (position, transaction) in report.transactions.iter().enumerate() {
        // A direct-seam commit advances the frontier too: it is the parent
        // of any attempt after it (C016 N1 rule 7).
        if transaction.commit.transaction_kind == WalTransactionKind::ExecutableOperationTick {
            let (_, state_delta, _) = operation_tick_records_from_transaction(transaction)?;
            let entry = state_delta.provenance_entry();
            commits.push((
                position,
                entry.worldline_id,
                entry
                    .worldline_tick
                    .checked_add(1)
                    .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?,
                entry.expected.commit_hash,
                entry.commit_global_tick,
            ));
            continue;
        }
        if transaction.commit.transaction_kind != WalTransactionKind::SchedulerTick {
            continue;
        }
        if slot_tick::is_slot(transaction) {
            continue;
        }
        if let Some(record) = action_attempt_from_transaction(transaction)? {
            attempts.push(RecoveredActionAttemptV1 {
                position,
                payload: transaction.frames[0].payload.canonical_bytes.clone(),
                record,
            });
            continue;
        }
        let (records, _, _) = tick_record_batch_from_transaction(transaction)?;
        if let Some((_, correlation, _)) = records.first() {
            let receipt_ref = correlation.receipt_ref;
            commits.push((
                position,
                receipt_ref.worldline_id,
                receipt_ref.worldline_tick_after,
                receipt_ref.commit_hash,
                receipt_ref.commit_global_tick,
            ));
        }
    }
    Ok((attempts, commits))
}

impl TrustedRuntimeWalRecovery {
    /// Re-runs executable Action/Tick correspondence checks after a targeted
    /// test mutates recovered evidence.
    #[cfg(any(test, feature = "host_test"))]
    pub fn validate_echo_operation_action_outcomes_for_test(
        &self,
    ) -> Result<(), TrustedRuntimeWalError> {
        validate_recovered_echo_operation_action_outcomes(
            &self.witnessed_submissions,
            &self.receipt_correlations,
            &self.provenance_entries,
            &self.installed_echo_operations,
            &self.echo_operation_action_outcomes,
            &self.echo_operation_action_decisions,
            &self.echo_operation_action_installation_order,
            RecordedGrantIndex {
                grants: &self.bounded_read_grants,
                positions: &self.echo_operation_action_positions,
            },
        )
        .map(|_| ())
    }

    /// Returns the indexed package and installation-order lookup counts used
    /// while validating recovered Action outcomes.
    #[cfg(any(test, feature = "host_test"))]
    pub fn echo_operation_action_installation_lookup_counts_for_test(
        &self,
    ) -> Result<(usize, usize), TrustedRuntimeWalError> {
        validate_recovered_echo_operation_action_outcomes(
            &self.witnessed_submissions,
            &self.receipt_correlations,
            &self.provenance_entries,
            &self.installed_echo_operations,
            &self.echo_operation_action_outcomes,
            &self.echo_operation_action_decisions,
            &self.echo_operation_action_installation_order,
            RecordedGrantIndex {
                grants: &self.bounded_read_grants,
                positions: &self.echo_operation_action_positions,
            },
        )
        .map(|metrics| {
            (
                metrics.indexed_package_lookups,
                metrics.installation_order_lookups,
            )
        })
    }

    /// Replaces one recovered scheduler decision for adversarial recovery tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_decision_for_test(
        &mut self,
        submission_id: Hash,
        decision: WalTickDecision,
    ) {
        self.echo_operation_action_decisions
            .insert(submission_id, decision);
    }

    /// Rewrites one Action's tick receipt entry scope by `forge`, with its
    /// scope hash recomputed, and rebinds every digest that names that tick
    /// receipt (the provenance entry, the Tick's correlations and committed
    /// receipts), so that only the scope's correspondence to the retained
    /// invocation is wrong.
    #[cfg(any(test, feature = "host_test"))]
    pub fn forge_echo_operation_action_scope_for_test(
        &mut self,
        submission_id: Hash,
        forge: impl FnOnce(crate::NodeKey) -> crate::NodeKey,
    ) {
        let Some(old_digest) = self
            .receipt_correlations
            .iter()
            .find(|correlation| correlation.submission_id == submission_id)
            .map(|correlation| correlation.tick_receipt_digest)
        else {
            return;
        };
        let Some(entry) = self.provenance_entries.iter_mut().find(|entry| {
            entry
                .tick_receipt
                .as_ref()
                .is_some_and(|receipt| receipt.digest() == old_digest)
        }) else {
            return;
        };
        let Some(old) = entry.tick_receipt.take() else {
            return;
        };
        let position = old
            .attribution()
            .and_then(|records| {
                records.iter().find_map(|record| match &record.decision {
                    crate::TickSubmissionDecision::ReceiptEntries(entries)
                        if record.submission_id == submission_id =>
                    {
                        entries.first().copied()
                    }
                    _ => None,
                })
            })
            .unwrap_or(0) as usize;
        let mut entries = old.entries().to_vec();
        let scope = forge(entries[position].scope);
        entries[position].scope = scope;
        entries[position].scope_hash = crate::scope_hash(&entries[position].rule_id, &scope);
        let blocked_by = (0..entries.len())
            .map(|index| old.blocked_by(index).to_vec())
            .collect();
        let Ok(forged) = crate::TickReceipt::new(old.tx(), entries, blocked_by)
            .with_bound_attribution(old.attribution().unwrap_or_default().to_vec())
        else {
            entry.tick_receipt = Some(old);
            return;
        };
        let new_digest = forged.digest();
        entry.tick_receipt = Some(forged);
        for correlation in &mut self.receipt_correlations {
            if correlation.tick_receipt_digest == old_digest {
                correlation.tick_receipt_digest = new_digest;
            }
        }
        for (_, _, outcome) in &mut self.echo_operation_action_outcomes {
            if let EchoOperationActionOutcomeV1::Committed(receipt) = outcome {
                if receipt.tick_receipt_digest() == old_digest {
                    crate::echo_operation::rebind_receipt_tick_receipt_digest_for_test(
                        receipt, new_digest,
                    );
                }
            }
        }
    }

    /// Removes the installation-order witness for one Action in adversarial tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn clear_echo_operation_action_installations_before_tick_for_test(
        &mut self,
        submission_id: Hash,
    ) {
        self.echo_operation_action_installation_order
            .installation_count_before_tick
            .remove(&submission_id);
    }

    /// Replaces one retained obstruction kind for adversarial recovery tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_obstruction_kind_for_test(
        &mut self,
        submission_id: Hash,
        kind: crate::EchoOperationObstructionKindV1,
    ) {
        if let Some((_, _, outcome)) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(candidate, _, _)| *candidate == submission_id)
        {
            outcome.replace_obstruction_kind_for_test(kind);
        }
    }

    /// Changes one fixed-evidence identity of one retained obstruction (FE,
    /// tags 2 and 4): the installed operation id, or else the invocation id
    /// (C016 Required outcomes; flyingrobots/echo#1372).
    #[cfg(any(test, feature = "host_test"))]
    pub fn change_echo_operation_action_fixed_evidence_identity_for_test(
        &mut self,
        submission_id: Hash,
        installed_operation: bool,
    ) {
        if let Some((_, _, crate::EchoOperationActionOutcomeV1::Obstructed(obstruction))) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(candidate, _, _)| *candidate == submission_id)
        {
            obstruction.change_evidence_identity_for_test(installed_operation);
        }
    }

    /// Replaces one rejected preparation identity for adversarial tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_conflict_preparation_for_test(
        &mut self,
        submission_id: Hash,
        digest: Hash,
    ) {
        if let Some((_, _, outcome)) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(candidate, _, _)| *candidate == submission_id)
        {
            outcome.replace_conflict_preparation_id_for_test(digest);
        }
    }

    /// Replaces one retained conflict's invocation identity for adversarial
    /// recovery tests (V3's binding; flyingrobots/echo#1372).
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_conflict_invocation_for_test(
        &mut self,
        submission_id: Hash,
        digest: Hash,
    ) {
        if let Some((_, _, outcome)) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(candidate, _, _)| *candidate == submission_id)
        {
            outcome.replace_conflict_invocation_id_for_test(digest);
        }
    }

    /// Replaces one retained conflict's blockers for adversarial recovery tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_conflict_blockers_for_test(
        &mut self,
        submission_id: Hash,
        replacement: Vec<u32>,
    ) {
        if let Some((_, _, outcome)) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(retained_submission_id, _, _)| *retained_submission_id == submission_id)
        {
            outcome.replace_conflict_blockers_for_test(replacement);
        }
    }

    /// Replaces one Action outcome's deciding member index for
    /// adversarial recovery tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_echo_operation_action_decision_member_index_for_test(
        &mut self,
        submission_id: Hash,
        replacement: u32,
    ) {
        if let Some((_, _, outcome)) = self
            .echo_operation_action_outcomes
            .iter_mut()
            .find(|(retained_submission_id, _, _)| *retained_submission_id == submission_id)
        {
            outcome.replace_decision_member_index_for_test(replacement);
        }
    }

    /// Re-runs activation-time Action parent-state checks for adversarial tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn validate_echo_operation_parent_states_for_test(
        &self,
        runtime: &WorldlineRuntime,
        provenance: &ProvenanceService,
    ) -> Result<(), TrustedRuntimeWalError> {
        validate_recovered_echo_operation_parent_states(
            runtime,
            provenance,
            self,
            DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1,
        )
        .map(|_| ())
    }

    /// Returns the number of causal-state reconstructions used by Action
    /// parent-state validation.
    #[cfg(any(test, feature = "host_test"))]
    pub fn echo_operation_parent_state_replay_count_for_test(
        &self,
        runtime: &WorldlineRuntime,
        provenance: &ProvenanceService,
    ) -> Result<usize, TrustedRuntimeWalError> {
        validate_recovered_echo_operation_parent_states(
            runtime,
            provenance,
            self,
            DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1,
        )
        .map(|work| work.replay_count)
    }

    /// Measures actual replay applications and peak private retained data for tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn echo_operation_parent_state_work_for_test(
        &self,
        runtime: &WorldlineRuntime,
        provenance: &ProvenanceService,
    ) -> Result<EchoOperationParentStateWorkForTest, TrustedRuntimeWalError> {
        validate_recovered_echo_operation_parent_states(
            runtime,
            provenance,
            self,
            DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1,
        )
        .map(|work| EchoOperationParentStateWorkForTest {
            replay_count: work.replay_count,
            replayed_patches: work.replayed_patches,
            ..work.retained
        })
    }

    /// Recomputes the certificate's canonical index root from recovered evidence.
    ///
    /// # Errors
    ///
    /// Returns a retained-provenance codec error when a recovered local commit
    /// cannot be canonically encoded.
    pub fn recomputed_indexes_root(&self) -> Result<Hash, TrustedRuntimeWalError> {
        recovered_runtime_wal_indexes_root(&RecoveredRuntimeWalIndexEvidence {
            submissions: &self.submissions,
            receipts: &self.receipts,
            witnessed_submissions: &self.witnessed_submissions,
            missing_submission_envelopes: &self.missing_submission_envelopes,
            provenance_entries: &self.provenance_entries,
            missing_runtime_state_deltas: &self.missing_runtime_state_deltas,
            causal_anchor_history: &self.causal_anchor_history,
            installed_echo_operations: &self.installed_echo_operations,
            echo_operation_receipts: &self.echo_operation_receipts,
            echo_operation_action_outcomes: &self.echo_operation_action_outcomes,
        })
    }

    /// Returns one recovered causal-anchor admission by stable anchor identity.
    #[must_use]
    pub fn causal_anchor_by_id(
        &self,
        anchor_id: &CausalAnchorId,
    ) -> Option<&RecoveredCausalAnchorAdmission> {
        self.causal_anchor_history
            .iter()
            .find(|entry| entry.admission().fact().anchor_id() == anchor_id)
            .map(WitnessedCausalAnchorAdmission::admission)
    }

    /// Observes one anchor at an exact committed causal-history basis.
    ///
    /// # Errors
    ///
    /// Returns a typed error when the requested basis is not part of the
    /// recovered history represented by this report.
    pub fn causal_anchor_by_id_at_basis(
        &self,
        anchor_id: &CausalAnchorId,
        basis: &CausalFrontierRef,
    ) -> Result<Option<&RecoveredCausalAnchorAdmission>, TrustedRuntimeWalError> {
        let basis_ordinal = self
            .causal_history_frontiers
            .iter()
            .position(|candidate| candidate == basis)
            .ok_or(TrustedRuntimeWalError::CausalHistoryBasisUnavailable {
                requested: basis.frontier_digest,
            })?;
        Ok(self
            .causal_anchor_history
            .iter()
            .find(|entry| {
                entry.transition_ordinal <= basis_ordinal
                    && entry.admission().fact().anchor_id() == anchor_id
            })
            .map(WitnessedCausalAnchorAdmission::admission))
    }
}

/// Store kind configured for the trusted runtime WAL adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrustedRuntimeWalStoreKind {
    /// Deterministic process-local store used by fast tests.
    InMemory,
    /// Strict filesystem store rooted in host-owned storage.
    Filesystem,
}

/// Host-owned runtime WAL adapter configuration.
#[derive(Clone, Debug)]
pub struct TrustedRuntimeWalConfig {
    store: TrustedRuntimeWalStoreConfig,
    next_lsn: Lsn,
    expected_identity: Option<WalStoreIdentity>,
}

impl TrustedRuntimeWalConfig {
    /// Builds the deterministic in-memory runtime WAL configuration.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            store: TrustedRuntimeWalStoreConfig::InMemory,
            next_lsn: Lsn::from_raw(0),
            expected_identity: None,
        }
    }

    /// Builds a filesystem-backed runtime WAL configuration rooted at `root`.
    ///
    /// The configured root is host-owned authority. Application code receives
    /// only submission handles and observations through [`TrustedRuntimeApp`].
    #[must_use]
    pub fn filesystem(root: impl AsRef<Path>) -> Self {
        Self {
            store: TrustedRuntimeWalStoreConfig::Filesystem {
                root: root.as_ref().to_path_buf(),
                segment_id: WalSegmentId::from_raw(1),
                #[cfg(any(test, feature = "host_test"))]
                fault_plan: None,
            },
            next_lsn: Lsn::from_raw(0),
            expected_identity: None,
        }
    }

    /// Builds a filesystem-backed runtime WAL configuration with a host-test
    /// fault plan.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn filesystem_with_fault_plan_for_test(
        root: impl AsRef<Path>,
        fault_plan: FilesystemWalFaultPlan,
    ) -> Self {
        Self {
            store: TrustedRuntimeWalStoreConfig::Filesystem {
                root: root.as_ref().to_path_buf(),
                segment_id: WalSegmentId::from_raw(1),
                fault_plan: Some(fault_plan),
            },
            next_lsn: Lsn::from_raw(0),
            expected_identity: None,
        }
    }

    /// Returns the configured store kind as read-only evidence.
    #[must_use]
    pub fn store_kind(&self) -> TrustedRuntimeWalStoreKind {
        self.store.kind()
    }

    /// Returns this configuration for the filesystem log named `identity`. A
    /// log with another name is refused and stays as it is. One without a name
    /// opens and gets none here: see [`TrustedRuntimeHost::name_runtime_wal`].
    /// A log in memory has no name, and nothing is checked for it.
    #[must_use]
    pub fn expecting_store_identity(mut self, identity: WalStoreIdentity) -> Self {
        self.expected_identity = Some(identity);
        self
    }

    /// Returns this configuration with a caller-supplied next LSN.
    #[must_use]
    pub fn with_next_lsn(mut self, next_lsn: Lsn) -> Self {
        self.next_lsn = next_lsn;
        self
    }
}

#[derive(Clone, Debug)]
enum TrustedRuntimeWalStoreConfig {
    InMemory,
    Filesystem {
        root: PathBuf,
        segment_id: WalSegmentId,
        #[cfg(any(test, feature = "host_test"))]
        fault_plan: Option<FilesystemWalFaultPlan>,
    },
}

impl TrustedRuntimeWalStoreConfig {
    fn kind(&self) -> TrustedRuntimeWalStoreKind {
        match self {
            Self::InMemory => TrustedRuntimeWalStoreKind::InMemory,
            Self::Filesystem { .. } => TrustedRuntimeWalStoreKind::Filesystem,
        }
    }
}

/// Local trusted runtime host for the app-safe contract-host path.
///
/// Application code should receive [`TrustedRuntimeApp`], not this type. This
/// host owns package registration, ticketed runtime ingress, scheduler passes,
/// and read-only observation service access.
pub struct TrustedRuntimeHost {
    runtime: WorldlineRuntime,
    provenance: ProvenanceService,
    engine: Engine,
    runtime_wal: Option<TrustedRuntimeWal>,
    causal_anchor_support_policy: Option<CausalAnchorRootSupportPolicy>,
    echo_operation_evaluation_authority: EchoOperationEvaluationAuthorityV1,
    echo_operation_action_admission_policy: Option<EchoOperationInvocationAdmissionPolicy>,
    echo_operation_bounded_read_grant: Option<EchoBoundedReadGrantV1>,
    echo_operation_action_outcomes: BTreeMap<Hash, EchoOperationActionOutcomeV1>,
    echo_operation_bounded_read_observations: std::cell::RefCell<ObservationStore>,
    pending_echo_operation_actions: BTreeSet<Hash>,
    admitted_echo_operation_actions: BTreeMap<Hash, AdmittedEchoOperationInvocation>,
    echo_operation_action_admission_obstructions: BTreeMap<Hash, AdmissionObstructionV1>,
    /// Bounded reads skipped because no installed grant matched, each with
    /// the identity of the policy under which Step A passed. A wait holds
    /// only under that policy.
    echo_operation_actions_awaiting_bounded_read_grant: BTreeMap<Hash, Hash>,
    /// The next attempt sequence: host-held, outside `RuntimeCheckpoint`, and
    /// never restored by undoing a pass (ruling C016 N1 rule 5).
    next_action_attempt_sequence: u64,
}

/// One Action refused at admission: its kind, and whether the refusal is
/// terminal because its record is durable (ruling C007 M5). A refusal that
/// is not terminal is quarantined and requeued by a later installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AdmissionObstructionV1 {
    kind: EchoOperationInvocationAdmissionErrorKind,
    terminal: bool,
}

/// The paired installer refused a bounded-read grant whose identity differs
/// from its policy's grant identity; neither was installed (C009).
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("bounded-read grant identity differs from the policy's grant identity")]
pub struct EchoBoundedReadAdmissionPairMismatchV1;

/// Owned decomposition of a [`TrustedRuntimeHost`].
///
/// Besides the runtime, provenance service, and engine, this value retains
/// host-owned WAL, authority, policy, pending-admission, and typed Action
/// outcome state. Passing it back to [`TrustedRuntimeHost::from_parts`] is an
/// identity-preserving host lifecycle operation.
pub struct TrustedRuntimeHostParts {
    runtime: WorldlineRuntime,
    provenance: ProvenanceService,
    engine: Engine,
    runtime_wal: Option<TrustedRuntimeWal>,
    causal_anchor_support_policy: Option<CausalAnchorRootSupportPolicy>,
    echo_operation_evaluation_authority: EchoOperationEvaluationAuthorityV1,
    echo_operation_action_admission_policy: Option<EchoOperationInvocationAdmissionPolicy>,
    echo_operation_bounded_read_grant: Option<EchoBoundedReadGrantV1>,
    echo_operation_action_outcomes: BTreeMap<Hash, EchoOperationActionOutcomeV1>,
    echo_operation_bounded_read_observations: std::cell::RefCell<ObservationStore>,
    pending_echo_operation_actions: BTreeSet<Hash>,
    admitted_echo_operation_actions: BTreeMap<Hash, AdmittedEchoOperationInvocation>,
    echo_operation_action_admission_obstructions: BTreeMap<Hash, AdmissionObstructionV1>,
    /// Bounded reads skipped because no installed grant matched, each with
    /// the identity of the policy under which Step A passed. A wait holds
    /// only under that policy.
    echo_operation_actions_awaiting_bounded_read_grant: BTreeMap<Hash, Hash>,
    /// The next attempt sequence: host-held, outside `RuntimeCheckpoint`, and
    /// never restored by undoing a pass (ruling C016 N1 rule 5).
    next_action_attempt_sequence: u64,
}

impl TrustedRuntimeHostParts {
    /// Returns the owned runtime as read-only evidence.
    #[must_use]
    pub const fn runtime(&self) -> &WorldlineRuntime {
        &self.runtime
    }

    /// Returns the owned runtime for host-level reconfiguration.
    pub const fn runtime_mut(&mut self) -> &mut WorldlineRuntime {
        &mut self.runtime
    }

    /// Returns the owned provenance service as read-only evidence.
    #[must_use]
    pub const fn provenance(&self) -> &ProvenanceService {
        &self.provenance
    }

    /// Returns the owned provenance service for host-level reconfiguration.
    pub const fn provenance_mut(&mut self) -> &mut ProvenanceService {
        &mut self.provenance
    }

    /// Returns the owned execution engine as read-only evidence.
    #[must_use]
    pub const fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Returns the owned execution engine for host-level reconfiguration.
    pub const fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

fn pending_echo_operation_action_ids_v1(
    runtime: &WorldlineRuntime,
    decided: &BTreeMap<Hash, EchoOperationActionOutcomeV1>,
) -> BTreeSet<Hash> {
    runtime
        .pending_witnessed_submissions()
        .filter_map(|submission| {
            let submission_id = submission.submission_id;
            (!decided.contains_key(&submission_id)
                && runtime
                    .witnessed_submission_envelope(&submission_id)
                    .is_some_and(|envelope| {
                        echo_operation_action_invocation_bytes_v1(envelope).is_some()
                    }))
            .then_some(submission_id)
        })
        .collect()
}

impl TrustedRuntimeHost {
    /// Builds a trusted host and initializes provenance from registered runtime
    /// worldlines.
    ///
    /// # Errors
    ///
    /// Returns a provenance error if any runtime worldline cannot be registered.
    pub fn new(runtime: WorldlineRuntime, engine: Engine) -> Result<Self, TrustedRuntimeHostError> {
        let provenance = provenance_from_runtime(&runtime)?;
        let pending_echo_operation_actions =
            pending_echo_operation_action_ids_v1(&runtime, &BTreeMap::new());
        Ok(Self {
            runtime,
            provenance,
            engine,
            runtime_wal: None,
            causal_anchor_support_policy: None,
            echo_operation_evaluation_authority: EchoOperationEvaluationAuthorityV1::new(),
            echo_operation_action_admission_policy: None,
            echo_operation_bounded_read_grant: None,
            echo_operation_action_outcomes: BTreeMap::new(),
            echo_operation_bounded_read_observations: std::cell::RefCell::default(),
            pending_echo_operation_actions,
            admitted_echo_operation_actions: BTreeMap::new(),
            echo_operation_action_admission_obstructions: BTreeMap::new(),
            echo_operation_actions_awaiting_bounded_read_grant: BTreeMap::new(),
            next_action_attempt_sequence: 0,
        })
    }

    /// Rebuilds a trusted host from its identity-preserving owned parts.
    #[must_use]
    pub fn from_parts(parts: TrustedRuntimeHostParts) -> Self {
        let TrustedRuntimeHostParts {
            runtime,
            provenance,
            engine,
            runtime_wal,
            causal_anchor_support_policy,
            echo_operation_evaluation_authority,
            echo_operation_action_admission_policy,
            echo_operation_bounded_read_grant,
            echo_operation_action_outcomes,
            echo_operation_bounded_read_observations,
            pending_echo_operation_actions,
            admitted_echo_operation_actions,
            echo_operation_action_admission_obstructions,
            echo_operation_actions_awaiting_bounded_read_grant,
            next_action_attempt_sequence,
        } = parts;
        Self {
            runtime,
            provenance,
            engine,
            runtime_wal,
            causal_anchor_support_policy,
            echo_operation_evaluation_authority,
            echo_operation_action_admission_policy,
            echo_operation_bounded_read_grant,
            echo_operation_action_outcomes,
            echo_operation_bounded_read_observations,
            pending_echo_operation_actions,
            admitted_echo_operation_actions,
            echo_operation_action_admission_obstructions,
            echo_operation_actions_awaiting_bounded_read_grant,
            next_action_attempt_sequence,
        }
    }

    /// Consumes the host and returns owned runtime parts.
    #[must_use]
    pub fn into_parts(self) -> TrustedRuntimeHostParts {
        TrustedRuntimeHostParts {
            runtime: self.runtime,
            provenance: self.provenance,
            engine: self.engine,
            runtime_wal: self.runtime_wal,
            causal_anchor_support_policy: self.causal_anchor_support_policy,
            echo_operation_evaluation_authority: self.echo_operation_evaluation_authority,
            echo_operation_action_admission_policy: self.echo_operation_action_admission_policy,
            echo_operation_bounded_read_grant: self.echo_operation_bounded_read_grant,
            echo_operation_action_outcomes: self.echo_operation_action_outcomes,
            echo_operation_bounded_read_observations: self.echo_operation_bounded_read_observations,
            pending_echo_operation_actions: self.pending_echo_operation_actions,
            admitted_echo_operation_actions: self.admitted_echo_operation_actions,
            echo_operation_action_admission_obstructions: self
                .echo_operation_action_admission_obstructions,
            echo_operation_actions_awaiting_bounded_read_grant: self
                .echo_operation_actions_awaiting_bounded_read_grant,
            next_action_attempt_sequence: self.next_action_attempt_sequence,
        }
    }

    /// Runs recovery's tick-decision check over `receipts` against this host's
    /// runtime, for tests that tamper with recovered decisions.
    ///
    /// # Errors
    ///
    /// The same as full WAL recovery's decision check.
    #[cfg(feature = "host_test")]
    pub fn check_recovered_tick_decisions_for_test(
        &self,
        receipts: &RecoveredReceiptIndex,
    ) -> Result<(), TrustedRuntimeWalError> {
        validate_recovered_tick_decisions(&self.runtime, receipts)
    }

    /// Forgets one submission's receipt correlation, as lost correlation
    /// material would, for tests that history reports the loss.
    #[cfg(feature = "host_test")]
    pub fn forget_receipt_correlation_for_test(&mut self, submission_id: &Hash) -> bool {
        self.runtime
            .forget_receipt_correlation_for_test(submission_id)
    }

    /// Borrows the state the shared effect-package route reads.
    fn effect_package_route(&self) -> EffectPackageRoute<'_> {
        EffectPackageRoute {
            runtime: &self.runtime,
            provenance: &self.provenance,
            engine: &self.engine,
            authority: &self.echo_operation_evaluation_authority,
            bounded_read_grant: self.echo_operation_bounded_read_grant.as_ref(),
        }
    }

    /// Returns the host-owned runtime as read-only evidence.
    #[must_use]
    pub fn runtime(&self) -> &WorldlineRuntime {
        &self.runtime
    }

    /// Returns the host-owned provenance service as read-only evidence.
    #[must_use]
    pub fn provenance(&self) -> &ProvenanceService {
        &self.provenance
    }

    /// Returns the host-owned engine as read-only evidence.
    #[must_use]
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Installs the runtime-owned policy used to admit durably accepted
    /// executable-operation Actions before scheduler selection.
    ///
    /// An installed bounded-read grant whose identity differs from the new
    /// policy's grant identity is removed (C009, "Installation, consistency
    /// and revocation"), so the host never holds a grant that disagrees with
    /// its policy.
    pub fn install_echo_operation_action_admission_policy_v1(
        &mut self,
        policy: EchoOperationInvocationAdmissionPolicy,
    ) {
        if self
            .echo_operation_bounded_read_grant
            .as_ref()
            .is_some_and(|grant| grant.identity() != policy.authority_grant_identity())
        {
            self.echo_operation_bounded_read_grant = None;
        }
        // An aborted unit can leave an edit ticketed at the same parent.
        // Withdraw its ticket so the next Tick admits the pending submission
        // under the new policy. C009 reads retain their admitted grant.
        if self.echo_operation_action_admission_policy != Some(policy) {
            self.admitted_echo_operation_actions.retain(|id, admitted| {
                if admitted.is_edict_effect() {
                    self.runtime.withdraw_pending_ticketed_ingress(id);
                    return false;
                }
                true
            });
        }
        self.echo_operation_action_admission_policy = Some(policy);
        // A wait holds only under the policy Step A passed under.
        self.echo_operation_actions_awaiting_bounded_read_grant
            .clear();
        self.requeue_obstructed_echo_operation_actions_v1();
    }

    /// Installs a bounded-read grant and its invocation policy in one
    /// operation (C009, "Installation, consistency and revocation").
    ///
    /// # Errors
    ///
    /// Refuses the pair, installing neither and leaving the host unchanged,
    /// unless `policy`'s grant identity equals `grant.identity()`.
    pub fn install_bounded_read_admission_v1(
        &mut self,
        policy: EchoOperationInvocationAdmissionPolicy,
        grant: EchoBoundedReadGrantV1,
    ) -> Result<(), EchoBoundedReadAdmissionPairMismatchV1> {
        if grant.identity() != policy.authority_grant_identity() {
            return Err(EchoBoundedReadAdmissionPairMismatchV1);
        }
        self.echo_operation_bounded_read_grant = Some(grant);
        self.install_echo_operation_action_admission_policy_v1(policy);
        Ok(())
    }

    /// The per-submission diagnostic of C009 ("A host without a matching
    /// grant"): whether this pending Action is a bounded read skipped at
    /// its last admission pass because no installed grant matches the
    /// installed policy. A skipped submission has no admission evidence and
    /// no outcome.
    #[must_use]
    pub fn echo_operation_action_awaits_bounded_read_grant_v1(&self, submission_id: &Hash) -> bool {
        self.echo_operation_action_admission_policy
            .is_some_and(|policy| {
                self.echo_operation_actions_awaiting_bounded_read_grant
                    .get(submission_id)
                    == Some(&policy.identity())
            })
    }

    /// Returns the typed scheduler-owned outcome for one executable-operation
    /// Action submission.
    #[must_use]
    pub fn echo_operation_action_outcome_v1(
        &self,
        submission_id: &Hash,
    ) -> Option<&EchoOperationActionOutcomeV1> {
        self.echo_operation_action_outcomes.get(submission_id)
    }

    /// Returns what the host holds of an evaluated bounded read's Ambyte
    /// observation, by its submission: a committed read's, or a `Failed` or
    /// `RefusedOutsideKeys` read's (ruling C016 Table 66 tags 6 and 7). Each keeps its
    /// digest, charge and outcome kind; the full observation is kept in a
    /// cache bounded by [`Self::set_echo_operation_bounded_read_observation_cache_ceiling_v1`]
    /// and returned on a hit as
    /// [`EchoBoundedReadObservationLookupV1::Retained`]: the observation the
    /// committing run produced or, after reopening, the one recovery's
    /// replay from the read's reconstructed parent produced (ruling C016 N4).
    /// Its `encode()` is the canonical observation bytes, `digest()` their
    /// SHA-256 and `charge()` the semantic charge. On a miss the result is
    /// [`EchoBoundedReadObservationLookupV1::ObservationBytesNotRetained`]
    /// with the digest and charge; nothing is recomputed. `None` for any
    /// other submission.
    #[must_use]
    pub fn echo_operation_bounded_read_observation_v1(
        &self,
        submission_id: &Hash,
    ) -> Option<EchoBoundedReadObservationLookupV1> {
        self.echo_operation_bounded_read_observations
            .borrow_mut()
            .lookup(submission_id)
    }

    /// As [`Self::echo_operation_bounded_read_observation_v1`], for the
    /// committed bounded read whose receipt equals `receipt`.
    #[must_use]
    pub fn echo_operation_bounded_read_observation_by_receipt_v1(
        &self,
        receipt: &EchoOperationReceiptV1,
    ) -> Option<EchoBoundedReadObservationLookupV1> {
        let submission_id = self
            .echo_operation_action_outcomes
            .iter()
            .find(|(_, outcome)| {
                matches!(outcome, EchoOperationActionOutcomeV1::Committed(committed) if **committed == *receipt)
            })
            .map(|(submission_id, _)| *submission_id)?;
        self.echo_operation_bounded_read_observation_v1(&submission_id)
    }

    /// Sets the byte ceiling of the bounded-read observation cache (default
    /// [`DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1`]), evicting the
    /// least recently used observations above it. Reopening a WAL keeps the
    /// most recent observations within the ceiling in force when
    /// [`Self::enable_runtime_wal`] runs.
    pub fn set_echo_operation_bounded_read_observation_cache_ceiling_v1(&mut self, bytes: u64) {
        self.echo_operation_bounded_read_observations
            .get_mut()
            .set_ceiling(bytes);
    }

    /// The canonical observation bytes the cache holds now, at most its
    /// ceiling.
    #[must_use]
    pub fn echo_operation_bounded_read_observation_cache_bytes_v1(&self) -> u64 {
        self.echo_operation_bounded_read_observations
            .borrow()
            .retained_bytes()
    }

    /// Returns the typed pending posture for an executable-operation Action
    /// which runtime-owned admission cannot currently authorize.
    #[must_use]
    pub fn echo_operation_action_admission_obstruction_v1(
        &self,
        submission_id: &Hash,
    ) -> Option<EchoOperationInvocationAdmissionErrorKind> {
        self.echo_operation_action_admission_obstructions
            .get(submission_id)
            .map(|obstruction| obstruction.kind)
    }

    /// Whether an Action's admission refusal is terminal: its record is
    /// durable in the runtime WAL, so a later installation or recovery does
    /// not admit it again (ruling C007 M5). A host without a WAL never makes
    /// a refusal terminal.
    #[must_use]
    pub fn echo_operation_action_admission_refusal_is_terminal_v1(
        &self,
        submission_id: &Hash,
    ) -> bool {
        self.echo_operation_action_admission_obstructions
            .get(submission_id)
            .is_some_and(|obstruction| obstruction.terminal)
    }

    /// Admits exact executable-operation package bytes under independent policy.
    ///
    /// A successful result is an opaque admission token. It does not install
    /// the package and the program digest inside the package does not confer an
    /// operation coordinate, invocability, or authority.
    /// Application handles cannot admit executable packages:
    ///
    /// ```compile_fail,E0599
    /// use warp_core::{TrustedRuntimeApp, EchoOperationAdmissionPolicy};
    /// fn application_cannot_admit(app: &TrustedRuntimeApp<'_>, policy: &EchoOperationAdmissionPolicy, bytes: Vec<u8>) {
    ///     app.admit_echo_operation_package(policy, bytes);
    /// }
    /// ```
    pub fn admit_echo_operation_package(
        &self,
        policy: &EchoOperationAdmissionPolicy,
        canonical_package_bytes: Vec<u8>,
    ) -> Result<AdmittedExecutableOperationPackage, EchoOperationAdmissionError> {
        admit_operation_package(policy, canonical_package_bytes)
    }

    /// Installs exact executable meaning carried by an admitted operation package.
    ///
    /// Installation stores no native callback and still does not authorize an
    /// invocation. Application-facing [`TrustedRuntimeApp`] handles cannot call
    /// this runtime-owner method.
    ///
    /// ```compile_fail,E0599
    /// use warp_core::{TrustedRuntimeApp, AdmittedExecutableOperationPackage};
    /// fn application_cannot_install(app: &mut TrustedRuntimeApp<'_>, admitted: AdmittedExecutableOperationPackage) {
    ///     app.install_admitted_echo_operation_package(admitted);
    /// }
    /// ```
    pub fn install_admitted_echo_operation_package(
        &mut self,
        admitted: AdmittedExecutableOperationPackage,
    ) -> Result<InstalledEchoOperation, TrustedRuntimeHostError> {
        let installed = installed_from_admitted(admitted);
        self.engine
            .preflight_recovered_echo_operation_packages(core::slice::from_ref(&installed))?;
        if self
            .engine
            .installed_echo_operation_package(installed.package_id())
            == Some(&installed)
        {
            return Ok(installed);
        }

        if let Some(runtime_wal) = self.runtime_wal.as_mut() {
            let retained = retain_operation_installation(&installed)?;
            if let Err(error) = runtime_wal.record_executable_operation_installation(&retained) {
                if !runtime_wal
                    .recover_filesystem_executable_operation_installation_after_error(&installed)
                {
                    return Err(error.into());
                }
            }
        }
        self.engine
            .restore_recovered_echo_operation_packages(core::slice::from_ref(&installed))?;
        self.requeue_obstructed_echo_operation_actions_v1();
        Ok(installed)
    }

    /// Resolves the exact current parent basis for an operation invocation.
    ///
    /// The returned basis binds Echo's writer head, worldline tick, committing
    /// global tick when one exists, graph state root, commit identity, and the
    /// separately typed application basis proposition.
    pub fn echo_operation_evaluation_basis_v1(
        &self,
        writer_head: crate::WriterHeadKey,
        application_basis: EchoOperationApplicationBasisV1,
    ) -> Result<EchoOperationEvaluationBasisV1, TrustedRuntimeHostError> {
        self.effect_package_route()
            .evaluation_basis(writer_head, application_basis)
            .map_err(TrustedRuntimeHostError::from)
    }

    /// Starts a private computation/read frame at an exact current parent.
    ///
    /// The runtime resolves the writer, ticks, root and commit identity itself
    /// and borrows its own frontier. It never accepts caller-supplied storage.
    /// The immutable host borrow prevents a scheduler tick during this frame.
    /// Policy and limits are trusted-host inputs, not application authority.
    /// The typed application basis remains a proposition; this constructor does
    /// not validate it against application input. This is not package admission,
    /// installed dispatch or a mutation path.
    ///
    /// # Errors
    ///
    /// Refuses an unknown writer, a stale or substituted full parent, or invalid
    /// resource declarations before creating a frame or recording a read.
    pub fn effect_evaluation_frame_v1(
        &self,
        expected: EchoOperationEvaluationBasisV1,
        allowed_range_types: &[crate::TypeId],
        max_range_edges: u64,
        budget: crate::EchoOperationBudgetV1,
        limits: crate::edict_pure::EvaluationLimits,
    ) -> Result<crate::edict_effects::EffectEvaluationFrame<'_>, TrustedRuntimeHostError> {
        Ok(self.effect_package_route().evaluation_frame(
            expected,
            allowed_range_types,
            max_range_edges,
            budget,
            limits,
        )?)
    }

    /// Privately derives a patch from completed authored work without applying it.
    /// # Errors
    /// Refuses mismatched authority/origin and invalid mutation proposals.
    pub fn derive_echo_operation_effects(
        &self,
        admitted: &crate::AdmittedEchoOperationInvocation,
        completed: crate::edict_effects::CompletedEffectEvaluation,
    ) -> Result<crate::edict_effects::DerivedEffectPatch, crate::edict_effects::EffectDerivationError>
    {
        self.effect_package_route()
            .derive_effects(admitted, completed)
    }

    /// Independently admits a canonical installed-operation invocation.
    ///
    /// Admission checks exact installed package identity, public operation
    /// coordinate, authority profile and grant, delegated budget, and current
    /// parent basis. It does not evaluate or mutate the graph.
    pub fn admit_echo_operation_invocation(
        &self,
        policy: &EchoOperationInvocationAdmissionPolicy,
        canonical_invocation_bytes: &[u8],
    ) -> Result<AdmittedEchoOperationInvocation, EchoOperationInvocationAdmissionError> {
        self.effect_package_route()
            .admit_invocation(policy, canonical_invocation_bytes)
    }

    /// Rechecks a host-admitted Edict effect and runs one scheduler Tick.
    ///
    /// Returns `None` before ingress if the admission belongs to another host,
    /// is not an edit, or no longer matches the installed policy, operation
    /// and exact parent. No replacement head is disclosed.
    ///
    /// A submission ID acknowledges dispatch. Check
    /// [`Self::echo_operation_action_outcome_v1`] for a committed effect.
    /// The Tick may also service other pending work.
    ///
    /// # Errors
    ///
    /// Returns encoding, submission or Tick errors. After submission a Tick
    /// error may leave a durable intent pending.
    pub fn dispatch_admitted_effect_v1(
        &mut self,
        admitted: AdmittedEchoOperationInvocation,
    ) -> Result<Option<Hash>, TrustedRuntimeHostError> {
        let Some(policy) = self.echo_operation_action_admission_policy else {
            return Ok(None);
        };
        if !admitted.is_edict_effect()
            || !admitted.is_owned_by(&self.echo_operation_evaluation_authority)
        {
            return Ok(None);
        }
        let bytes = admitted.invocation().to_canonical_bytes()?;
        let Ok(current) = self.admit_echo_operation_invocation(&policy, &bytes) else {
            return Ok(None);
        };
        if current.admission_id() != admitted.admission_id() {
            return Ok(None);
        }
        let key = current.evaluation_basis().writer_head();
        let envelope = crate::echo_operation::echo_operation_action_envelope_v1(
            crate::IngressTarget::ExactHead { key },
            bytes,
        )?;
        let submission = self.app().submit_intent_with_runtime_wal_ack(envelope)?;
        self.tick_once()?;
        Ok(Some(submission.submission_id))
    }

    /// Transitional host-only seam for evaluating one admitted operation
    /// without mutating the parent state.
    ///
    /// Application execution must submit an executable-operation Action and
    /// let the scheduler invoke private evaluation while constructing a Tick.
    /// This direct seam remains hidden for compatibility and focused tests.
    #[must_use]
    #[doc(hidden)]
    pub fn prepare_echo_operation_v1(
        &self,
        admitted: AdmittedEchoOperationInvocation,
    ) -> EchoOperationPreparationV1 {
        if let Some(refused) = crate::echo_operation::direct_seam_preparation_refused(&admitted) {
            return refused;
        }
        let current_basis = self.echo_operation_evaluation_basis_v1(
            admitted.evaluation_basis().writer_head(),
            admitted.evaluation_basis().application_basis(),
        );
        let Ok(current_basis) = current_basis else {
            return crate::echo_operation::runtime_basis_obstruction(admitted);
        };
        let state = self
            .runtime
            .worldlines()
            .get(&current_basis.writer_head().worldline_id)
            .map(crate::WorldlineFrontier::state);
        let Some(state) = state else {
            return crate::echo_operation::runtime_basis_obstruction(admitted);
        };
        prepare_operation_v1(
            self.engine
                .installed_echo_operation_package(admitted.package_id()),
            admitted,
            current_basis,
            state,
            self.engine.echo_operation_policy_id(),
            &self.echo_operation_evaluation_authority,
            // The direct seam keeps the whole-frontier rule.
            false,
        )
    }

    /// Detaches the runtime WAL adapter, so a test can activate a WAL over a
    /// runtime that already holds state.
    #[cfg(any(test, feature = "host_test"))]
    pub fn detach_runtime_wal_for_test(&mut self) -> Option<TrustedRuntimeWal> {
        self.runtime_wal.take()
    }

    /// Enables the in-memory WAL adapter used by the reference host tests.
    ///
    /// This adapter proves the ACK ordering contract and recovery indexes. It
    /// is not a strict filesystem durability adapter.
    ///
    /// # Errors
    ///
    /// Returns a WAL error when the writer epoch cannot be acquired.
    pub fn enable_in_memory_runtime_wal(&mut self) -> Result<(), TrustedRuntimeHostError> {
        self.enable_runtime_wal(TrustedRuntimeWalConfig::in_memory())
    }

    /// Enables a host-owned runtime WAL adapter configuration.
    ///
    /// # Errors
    ///
    /// Returns a WAL error when the configured store cannot acquire the runtime
    /// writer epoch, and [`TrustedRuntimeWalError::RuntimeAuthorityNotDurable`]
    /// when the host holds something the new log does not. For host sessions
    /// that is when the log in use issued any, unless the new log holds exactly
    /// the same ones, and whenever the log in use cannot say how they stand. A
    /// host that is refused keeps the log it has.
    pub fn enable_runtime_wal(
        &mut self,
        config: TrustedRuntimeWalConfig,
    ) -> Result<(), TrustedRuntimeHostError> {
        let issued_sessions = self.issued_host_sessions()?;
        let runtime_wal = TrustedRuntimeWal::from_config(config)?;
        let mut recovery = runtime_wal.recover_read_only()?;
        if let Some(issued) = issued_sessions {
            runtime_wal.ensure_holds_host_sessions(&issued)?;
        }
        if let Some(submission_id) = recovery.missing_submission_envelopes.first().copied() {
            return Err(TrustedRuntimeWalError::SubmissionEnvelopeMissing { submission_id }.into());
        }
        if let Some(receipt_digest) = recovery.missing_runtime_state_deltas.first().copied() {
            return Err(TrustedRuntimeWalError::RuntimeStateDeltaMissing { receipt_digest }.into());
        }
        let (forked_runtime, forked_provenance) = retained_strands::restore(
            &self.runtime,
            &self.provenance,
            &runtime_wal,
            &mut recovery,
        )?;
        let recovered_refusals = std::mem::take(&mut recovery.admission_refusals);
        let (recovered_observations, recovered_attempts) = ensure_runtime_authority_is_durable(
            &forked_runtime,
            &forked_provenance,
            &self.engine,
            &recovery,
            self.echo_operation_bounded_read_observations
                .get_mut()
                .ceiling(),
        )?;
        self.engine
            .preflight_recovered_echo_operation_packages(&recovery.installed_echo_operations)?;

        let mut restored_runtime = forked_runtime;
        let mut restored_provenance = forked_provenance;
        restored_runtime
            .restore_witnessed_submission_persistence(recovery.witnessed_submissions)?;
        restore_provenance_entries(&mut restored_provenance, &recovery.provenance_entries)?;
        restored_runtime.restore_causal_runtime_history(
            &restored_provenance,
            &recovery.provenance_entries,
            &recovery.receipt_correlations,
        )?;
        // C016 N1 rule 6: the recovered global tick is the maximum over
        // commits and attempts.
        if let Some(attempt_tick) = recovery
            .action_attempts
            .iter()
            .map(|attempt| attempt.record.pass_global_tick)
            .max()
        {
            restored_runtime.restore_global_tick_at_least(attempt_tick);
        }
        // Recovery restored every acceptance the WAL holds, refused missing
        // envelope material, and restored a correlation for every decision the
        // WAL records, so the acceptance and decision logs are complete.
        restored_runtime.attest_complete_witnessed_submissions();
        if let Some(worldline_id) = restored_runtime.admission_coverage_unestablished().first() {
            return Err(TrustedRuntimeWalError::AdmissionCoverageUnestablished {
                worldline_id: *worldline_id,
            }
            .into());
        }
        validate_recovered_tick_decisions(&restored_runtime, &recovery.receipts)?;
        // A submission is terminal in one place only (C016 N4 rule 4): a
        // receipt-bearing outcome, or a validated member of an attempt.
        let recovered_outcomes: BTreeMap<Hash, EchoOperationActionOutcomeV1> = recovery
            .echo_operation_action_outcomes
            .iter()
            .chain(recovered_attempts.outcomes.iter())
            .map(|(submission_id, _, outcome)| (*submission_id, outcome.clone()))
            .collect();
        // A durable refusal is terminal (C007 M5): it is restored as refused
        // and never admitted again. It is validated before the host changes,
        // so a rejected record leaves the host as it was. Each record's code
        // is re-evaluated (C016 Table 71).
        let restored_obstructions = restore_admission_refusals_v1(
            &restored_runtime,
            &recovered_outcomes,
            &recovered_refusals,
            &recovery.installed_echo_operations,
            &recovery.installation_positions,
        )?;

        self.engine
            .restore_recovered_echo_operation_packages(&recovery.installed_echo_operations)?;
        self.echo_operation_action_outcomes = recovered_outcomes;
        self.echo_operation_bounded_read_observations =
            std::cell::RefCell::new(recovered_observations);
        self.next_action_attempt_sequence = recovered_attempts.next_sequence;
        self.runtime = restored_runtime;
        self.provenance = restored_provenance;
        // A pending ticket is re-anchored by re-admission (C016 N4 rule 2):
        // its ticket and envelope are withdrawn, and admission stages it
        // again under the context current now.
        let pending_tickets = self
            .runtime
            .ticketed_runtime_ingress_records()
            .map(|ticketed| ticketed.submission_id)
            .filter(|submission_id| {
                !self
                    .echo_operation_action_outcomes
                    .contains_key(submission_id)
                    && self
                        .runtime
                        .receipt_correlations()
                        .all(|correlation| correlation.submission_id != *submission_id)
            })
            .collect::<Vec<_>>();
        for submission_id in &pending_tickets {
            self.runtime
                .withdraw_pending_ticketed_ingress(submission_id);
        }
        self.pending_echo_operation_actions = pending_echo_operation_action_ids_v1(
            &self.runtime,
            &self.echo_operation_action_outcomes,
        );
        self.admitted_echo_operation_actions.clear();
        self.echo_operation_action_admission_obstructions = restored_obstructions;
        for submission_id in self.echo_operation_action_admission_obstructions.keys() {
            self.pending_echo_operation_actions.remove(submission_id);
        }
        self.runtime_wal = Some(runtime_wal);
        Ok(())
    }

    /// Gives the filesystem log in use its name, once and for good. A log that
    /// has this name already keeps it.
    ///
    /// Call it after everything that can refuse the log, also the host's own
    /// checks, and before the host is used. A name given to a log of somebody
    /// else keeps that one from opening it.
    ///
    /// # Errors
    ///
    /// Returns [`TrustedRuntimeHostError::RuntimeWalUnavailable`] if the host
    /// has no log on a filesystem, [`TrustedRuntimeWalError::StorageFailed`]
    /// after a storage failure, and otherwise the errors of
    /// [`FilesystemWalStore::name_store`].
    pub fn name_runtime_wal(
        &mut self,
        identity: WalStoreIdentity,
    ) -> Result<(), TrustedRuntimeHostError> {
        let wal = self.runtime_wal.as_mut();
        let wal = wal.ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        if wal.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed.into());
        }
        let TrustedRuntimeWalStore::Filesystem(store) = &mut wal.store else {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        };
        store
            .name_store(identity)
            .map_err(|error| TrustedRuntimeWalError::from(error).into())
    }

    /// Returns the configured runtime WAL adapter, if any, as read-only
    /// evidence.
    #[must_use]
    pub fn runtime_wal(&self) -> Option<&TrustedRuntimeWal> {
        self.runtime_wal.as_ref()
    }

    /// Installs the host-owned generic root-support policy used for causal anchors.
    ///
    /// Application-facing handles cannot install or replace this policy.
    pub fn install_causal_anchor_root_support_policy(
        &mut self,
        policy: CausalAnchorRootSupportPolicy,
    ) {
        self.causal_anchor_support_policy = Some(policy);
    }

    /// Replaces the runtime WAL adapter for targeted host tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_runtime_wal_for_test(&mut self, runtime_wal: TrustedRuntimeWal) {
        self.runtime_wal = Some(runtime_wal);
    }

    /// Refuses one runtime WAL append before it reaches storage, after letting
    /// `appends_let_through` appends succeed.
    #[cfg(any(test, feature = "host_test"))]
    pub fn refuse_runtime_wal_append_before_storage_for_test(
        &mut self,
        appends_let_through: u32,
    ) -> Result<(), TrustedRuntimeHostError> {
        self.runtime_wal
            .as_mut()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?
            .refuse_append_before_storage_for_test(appends_let_through);
        Ok(())
    }

    /// Appends one `OperationUnavailable` admission refusal record for
    /// `submission_id` with the given flag 1 `identity`, so a test can write
    /// a record whose identity differs from its envelope.
    #[cfg(any(test, feature = "host_test"))]
    pub fn append_admission_refusal_record_for_test(
        &mut self,
        submission_id: Hash,
        ingress_id: Hash,
        identity: Hash,
    ) -> Result<(), TrustedRuntimeHostError> {
        let payload = crate::echo_operation::encode_admission_refusal_record(
            &crate::echo_operation::AdmissionRefusalRecordV1 {
                submission_id,
                ingress_id,
                code: 2,
                cause: None,
                aperture_digest: None,
                detail: String::new(),
                admission_policy_id: [0; 32],
                identity_flag: 1,
                identity,
            },
        );
        self.runtime_wal
            .as_mut()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?
            .record_admission_refusal(&payload)?;
        Ok(())
    }

    /// Replaces the filesystem WAL fault plan for targeted host tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn inject_runtime_wal_filesystem_fault_for_test(
        &mut self,
        fault_plan: FilesystemWalFaultPlan,
    ) -> Result<(), TrustedRuntimeHostError> {
        let runtime_wal = self
            .runtime_wal
            .as_mut()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        runtime_wal.replace_filesystem_fault_plan_for_test(fault_plan)?;
        Ok(())
    }

    /// Injects one candidate-local infrastructure interruption: the next
    /// bounded read's evaluator reports the shared core's
    /// `HostAllocationFailed`, so it is void with the infrastructure cause
    /// and stays pending (C007 M7; C014 K3). A real allocation failure
    /// cannot be provoked from outside, so the failure is injected where the
    /// evaluator would report it; classification, preparation, settlement and
    /// recording run as in production.
    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    pub fn inject_bounded_read_void_for_test(&mut self) {
        self.runtime.inject_bounded_read_void_for_test();
    }

    /// Injects one scheduler Action Tick construction failure for a targeted
    /// rollback test.
    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    pub fn inject_echo_operation_action_tick_construction_failure_for_test(&mut self) {
        self.runtime
            .inject_echo_operation_action_tick_construction_failure_for_test();
    }

    /// Returns the app-facing surface. This surface can submit and observe, but
    /// it cannot tick, stage ticketed ingress, register packages, or recover
    /// scheduler faults.
    pub fn app(&mut self) -> TrustedRuntimeApp<'_> {
        TrustedRuntimeApp { host: self }
    }

    /// Admits an exact provider proposal under independently pinned host policy.
    ///
    /// This crossing retains an opaque admitted token only. It does not install
    /// handlers, mutate the engine registry, schedule work, or invoke callbacks.
    ///
    /// # Errors
    ///
    /// Returns a structured admission error when any package occurrence or
    /// provider-registry proposition differs from policy.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn admit_provider_contract_package_v1<'a>(
        &self,
        policy: &ProviderContractAdmissionPolicyV1<'_>,
        proposal: ProviderContractPackageProposalV1<'a>,
    ) -> Result<AdmittedProviderContractPackageV1<'a>, ProviderContractAdmissionError> {
        admit_provider_contract_package_v1(policy, proposal)
    }

    /// Installs an admitted provider package under a trusted caller's package-root claim.
    ///
    /// This is a runtime-owner lower primitive. It requires a nonempty
    /// caller-asserted coordinate and verifies strict digest rendering and
    /// equality with the admitted occurrence hash before performing atomic
    /// Engine registration. It does not authenticate or compare the provider
    /// coordinate, inspect, load, or hash package bytes, so calling it alone is
    /// not package-byte admission evidence. The normal path is the
    /// proof-consuming `echo-wesley-gen` adapter.
    ///
    /// Application-facing [`TrustedRuntimeApp`] handles cannot call this method.
    ///
    /// # Errors
    ///
    /// Returns a structured provider installation failure when the claim is
    /// malformed or conflicts with admitted or already installed state.
    #[doc(hidden)]
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn install_admitted_provider_contract_package_v1_trusted(
        &mut self,
        package_reference: ProviderPackageReferenceV1,
        admitted: AdmittedProviderContractPackageV1<'_>,
    ) -> Result<InstalledProviderContractPackageRecordV1, ProviderContractInstallationError> {
        self.engine
            .install_admitted_provider_contract_package_v1_trusted(package_reference, admitted)
    }

    /// Registers a generated contract package through the trusted host boundary.
    ///
    /// # Errors
    ///
    /// Returns an installed-package error when registry verification fails or
    /// any handler/observer conflicts with existing runtime state.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn register_contract_package<'a>(
        &mut self,
        package: InstalledContractPackage<'a>,
    ) -> Result<InstalledContractPackageRecord, InstalledContractPackageError<'a>> {
        self.engine.register_contract_package(package)
    }

    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    fn resolve_contract_inverse_envelope(
        &self,
        request: &ContractInverseAdmissionRequest,
    ) -> Result<IngressEnvelope, ContractInverseObstruction> {
        let correlation = self
            .runtime
            .receipt_correlation_for_receipt_ref(&request.target_receipt_ref)
            .ok_or_else(|| ContractInverseObstruction::TargetReceiptUnavailable {
                target_receipt_ref: Box::new(request.target_receipt_ref),
            })?;
        if !matches!(
            self.runtime
                .observe_app_intent_outcome(&correlation.submission_id),
            IntentOutcome::Applied { receipt, .. }
                if receipt.causal_receipt_ref == request.target_receipt_ref
        ) {
            return Err(ContractInverseObstruction::TargetReceiptNotApplied {
                target_receipt_ref: Box::new(request.target_receipt_ref),
            });
        }
        let target_envelope = self
            .runtime
            .witnessed_submission_envelope(&correlation.submission_id)
            .ok_or(ContractInverseObstruction::TargetSubmissionUnavailable {
                submission_id: correlation.submission_id,
            })?;
        let IngressPayload::LocalIntent {
            intent_kind,
            intent_bytes,
        } = target_envelope.payload();
        let (target_op_id, target_vars_bytes) = decode_canonical_eint(intent_bytes).ok_or(
            ContractInverseObstruction::TargetIntentMalformed {
                submission_id: correlation.submission_id,
            },
        )?;
        let target_evidence = correlation.contract.as_ref().ok_or_else(|| {
            ContractInverseObstruction::TargetContractEvidenceUnavailable {
                target_receipt_ref: Box::new(request.target_receipt_ref),
            }
        })?;
        let crate::InstalledInvocationEvidence::LegacyContract(target_contract) = target_evidence
        else {
            return Err(ContractInverseObstruction::ProviderTargetUnsupported {
                target_receipt_ref: Box::new(request.target_receipt_ref),
            });
        };
        if target_contract.op_kind != ContractOperationKind::Mutation {
            return Err(ContractInverseObstruction::TargetOperationKindMismatch {
                actual: target_contract.op_kind,
            });
        }
        if target_contract.op_id != target_op_id {
            return Err(ContractInverseObstruction::TargetOperationMismatch {
                retained_op_id: target_contract.op_id,
                envelope_op_id: target_op_id,
            });
        }

        let installed_contract = self
            .engine
            .installed_contract_mutation_evidence(target_op_id)
            .ok_or(ContractInverseObstruction::InstalledContractUnavailable { target_op_id })?;
        if installed_contract != *target_contract {
            return Err(ContractInverseObstruction::ContractVersionMismatch {
                retained_package_id: target_contract.package_id,
                installed_package_id: installed_contract.package_id,
            });
        }
        let inverse_handler = self
            .engine
            .installed_contract_inverse_handler(target_op_id)
            .cloned()
            .ok_or(ContractInverseObstruction::InverseHandlerUnavailable { target_op_id })?;

        let current_worldline_id = request.current_target.worldline_id();
        let current_frontier_tick = self
            .runtime
            .worldlines()
            .get(&current_worldline_id)
            .ok_or(ContractInverseObstruction::CurrentWorldlineUnavailable {
                worldline_id: current_worldline_id,
            })?
            .frontier_tick();
        if current_frontier_tick != request.expected_current_frontier_tick {
            return Err(ContractInverseObstruction::CurrentBasisMismatch {
                expected: request.expected_current_frontier_tick,
                observed: current_frontier_tick,
            });
        }
        let mut current_basis_receipt_refs = Vec::new();
        if current_frontier_tick != crate::WorldlineTick::ZERO {
            let current_tip = self
                .provenance
                .tip_ref(current_worldline_id)
                .ok()
                .flatten()
                .filter(|tip| tip.worldline_tick.checked_increment() == Some(current_frontier_tick))
                .ok_or(
                    ContractInverseObstruction::CurrentBasisProvenanceUnavailable {
                        worldline_id: current_worldline_id,
                        frontier_tick: current_frontier_tick,
                    },
                )?;
            current_basis_receipt_refs.extend(
                self.runtime
                    .receipt_correlations_for_current_basis(
                        current_worldline_id,
                        current_frontier_tick,
                        current_tip.commit_hash,
                    )
                    .map(|candidate| candidate.causal_receipt_ref),
            );
            current_basis_receipt_refs.sort_unstable();
            current_basis_receipt_refs.dedup();
            if current_basis_receipt_refs.is_empty() {
                return Err(ContractInverseObstruction::CurrentBasisReceiptUnavailable {
                    worldline_id: current_worldline_id,
                    frontier_tick: current_frontier_tick,
                    commit_hash: current_tip.commit_hash,
                });
            }
        }

        let inverse = (inverse_handler.resolve)(ContractInverseContext {
            target_receipt_ref: request.target_receipt_ref,
            target_submission_id: correlation.submission_id,
            target_contract,
            target_intent_kind: *intent_kind,
            target_op_id,
            target_vars_bytes,
            target_ingress_target: target_envelope.target(),
            current_target: &request.current_target,
            current_frontier_tick,
            current_basis_receipt_refs: &current_basis_receipt_refs,
            policy_bytes: &request.policy_bytes,
            runtime: &self.runtime,
            provenance: &self.provenance,
        })?;
        let emitted_package_id = self
            .engine
            .installed_contract_mutation_package_id(inverse.op_id)
            .copied()
            .ok_or(ContractInverseObstruction::ProducedMutationUnavailable {
                op_id: inverse.op_id,
            })?;
        if emitted_package_id != target_contract.package_id {
            return Err(
                ContractInverseObstruction::ProducedMutationContractMismatch {
                    op_id: inverse.op_id,
                    target_package_id: target_contract.package_id,
                    emitted_package_id,
                },
            );
        }
        let intent_bytes = encode_canonical_eint(inverse.op_id, &inverse.vars_bytes).ok_or(
            ContractInverseObstruction::ProducedIntentEncodingFailed {
                op_id: inverse.op_id,
            },
        )?;
        let mut causal_parents = current_basis_receipt_refs
            .into_iter()
            .map(|receipt_ref| IngressCausalParent::TickReceipt { receipt_ref })
            .collect::<Vec<_>>();
        causal_parents.push(IngressCausalParent::ContractInverseTarget {
            receipt_ref: request.target_receipt_ref,
        });
        Ok(IngressEnvelope::local_intent_with_causal_parents(
            request.current_target.clone(),
            *intent_kind,
            intent_bytes,
            causal_parents,
        ))
    }

    #[cfg(feature = "trusted_runtime")]
    fn contract_inverse_derivation(
        &self,
        inverse_receipt_ref: &crate::CausalTickReceiptRef,
    ) -> Result<Option<ContractInverseDerivation>, ContractInverseHistoryObstruction> {
        crate::contract_inverse::recover_contract_inverse_derivation(
            &self.runtime,
            inverse_receipt_ref,
        )
    }

    /// Stages one witnessed installed-contract submission into runtime ingress.
    ///
    /// The host uses retained canonical envelope material and a supplied
    /// admission ticket. This method does not tick or execute.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the submission is unknown, unsupported by an
    /// installed package, or rejected by the ticketed ingress boundary.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn stage_installed_contract_submission(
        &mut self,
        submission_id: Hash,
        ticket: &OpticAdmissionTicket,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let envelope = self
            .runtime
            .witnessed_submission_envelope(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        self.runtime.ingest_installed_contract_invocation(
            &TicketedRuntimeIngressAuthority::assume_runtime_owner(),
            &self.engine,
            submission_id,
            ticket,
            envelope,
        )
    }

    /// Stages one witnessed provider-native submission with a supplied ticket.
    ///
    /// This boundary retains provider-native installed-operation evidence and
    /// does not tick or execute the operation.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the submission is unknown, malformed,
    /// unsupported by an installed provider package, or rejected by ingress.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn stage_provider_contract_submission_v1(
        &mut self,
        submission_id: Hash,
        ticket: &OpticAdmissionTicket,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let envelope = self
            .runtime
            .witnessed_submission_envelope(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        self.runtime.ingest_provider_contract_invocation_v1(
            &TicketedRuntimeIngressAuthority::assume_runtime_owner(),
            &self.engine,
            submission_id,
            ticket,
            envelope,
        )
    }

    /// Admits and stages one witnessed generated-contract submission under
    /// trusted-host policy.
    ///
    /// Echo derives the admission digest from its witnessed submission record
    /// and verified installed-package evidence. Application code neither
    /// supplies nor observes an authority-bearing admission ticket. This method
    /// does not tick or execute the installed operation.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the submission is unknown, malformed, not
    /// backed by an installed mutation package, or rejected by runtime ingress.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn admit_installed_contract_submission(
        &mut self,
        submission_id: Hash,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let submission = self
            .runtime
            .witnessed_submission(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        let envelope = self
            .runtime
            .witnessed_submission_envelope(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        let op_id = crate::coordinator::installed_contract_mutation_op_id(&envelope)?;
        let contract = self
            .engine
            .installed_contract_mutation_evidence(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledContractMutation { op_id })?;
        let admission_digest = installed_contract_host_admission_digest(&submission, &contract);

        self.runtime
            .ingest_host_admitted_installed_contract_invocation(
                &TicketedRuntimeIngressAuthority::assume_runtime_owner(),
                &self.engine,
                submission_id,
                admission_digest,
                envelope,
            )
    }

    /// Admits and stages one witnessed provider-native mutation under host policy.
    ///
    /// Echo derives the admission digest from its witnessed submission and the
    /// exact installed provider evidence. Application code supplies no ticket.
    /// This method does not itself tick or execute the operation.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the submission is unknown, malformed, not
    /// backed by an installed provider mutation, or rejected by ingress.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn admit_provider_contract_submission_v1(
        &mut self,
        submission_id: Hash,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let submission = self
            .runtime
            .witnessed_submission(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        let envelope = self
            .runtime
            .witnessed_submission_envelope(&submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
        let op_id = crate::coordinator::installed_contract_mutation_op_id(&envelope)?;
        let contract = self
            .engine
            .installed_provider_contract_mutation_evidence_v1(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledProviderContractMutation { op_id })?;
        let admission_digest = provider_contract_host_admission_digest(&submission, &contract);

        self.runtime
            .ingest_host_admitted_provider_contract_invocation_v1(
                &TicketedRuntimeIngressAuthority::assume_runtime_owner(),
                &self.engine,
                submission_id,
                admission_digest,
                envelope,
            )
    }

    fn track_pending_echo_operation_action_v1(
        &mut self,
        submission_id: Hash,
        is_echo_operation_action: bool,
    ) {
        // A terminal refusal is decided too (C007 M5): resending its envelope
        // does not make it pending again.
        if is_echo_operation_action
            && !self
                .echo_operation_action_outcomes
                .contains_key(&submission_id)
            && !self.echo_operation_action_admission_refusal_is_terminal_v1(&submission_id)
        {
            self.pending_echo_operation_actions.insert(submission_id);
        }
    }

    fn echo_operation_action_scheduler_posture_v1(&self) -> EchoOperationActionSchedulerPostureV1 {
        EchoOperationActionSchedulerPostureV1 {
            pending: self.pending_echo_operation_actions.len(),
            admitted: self.admitted_echo_operation_actions.len(),
            admission_obstructions: self.echo_operation_action_admission_obstructions.len(),
        }
    }

    /// Requeues every quarantined Action. A terminal refusal stays refused:
    /// installing its package later does not revive it (C007 M5, item 4).
    fn requeue_obstructed_echo_operation_actions_v1(&mut self) {
        let obstructions = std::mem::take(&mut self.echo_operation_action_admission_obstructions);
        for (submission_id, obstruction) in obstructions {
            if obstruction.terminal {
                self.echo_operation_action_admission_obstructions
                    .insert(submission_id, obstruction);
            } else {
                self.pending_echo_operation_actions.insert(submission_id);
            }
        }
    }

    /// Records one static admission refusal. On a host with a runtime WAL a
    /// refusal tag 10 encodes is written as its own `SubmissionIntake`
    /// transaction and becomes terminal only once that record is durable
    /// (C007 "Publishing an admission refusal"). If the write fails and the
    /// store cannot show the record durable, nothing is published: the
    /// Action stays pending and the pass returns the error. Without a WAL,
    /// or for a refusal tag 10 does not encode, the Action is quarantined as
    /// before and a later installation requeues it.
    fn refuse_echo_operation_action_v1(
        &mut self,
        submission: &IntentSubmissionRecord,
        error: &crate::echo_operation::EchoOperationInvocationAdmissionError,
        admission_policy_id: Hash,
        invocation_bytes: &[u8],
        retained_envelope_bytes: &[u8],
    ) -> Result<(), TrustedRuntimeHostError> {
        let record = crate::echo_operation::admission_refusal_record_v1(
            submission.submission_id,
            submission.ingress_id,
            error,
            admission_policy_id,
            invocation_bytes,
            retained_envelope_bytes,
        );
        let terminal = match (self.runtime_wal.as_mut(), record) {
            (Some(runtime_wal), Some(record)) => {
                let payload = crate::echo_operation::encode_admission_refusal_record(&record);
                if let Err(error) = runtime_wal.record_admission_refusal(&payload) {
                    if !runtime_wal.recover_filesystem_admission_refusal_after_error(&payload) {
                        return Err(error.into());
                    }
                }
                true
            }
            _ => false,
        };
        self.echo_operation_action_admission_obstructions.insert(
            submission.submission_id,
            AdmissionObstructionV1 {
                kind: error.kind(),
                terminal,
            },
        );
        self.pending_echo_operation_actions
            .remove(&submission.submission_id);
        Ok(())
    }

    fn admit_pending_echo_operation_actions_v1(
        &mut self,
        staging: &mut TicketedIngressStagingRollback,
    ) -> Result<BTreeMap<Hash, AdmittedEchoOperationInvocation>, TrustedRuntimeHostError> {
        if self.pending_echo_operation_actions.is_empty() {
            return Ok(self.admitted_echo_operation_actions.clone());
        }
        let Some(policy) = self.echo_operation_action_admission_policy else {
            return Ok(self.admitted_echo_operation_actions.clone());
        };
        let matching_grant = self
            .echo_operation_bounded_read_grant
            .clone()
            .filter(|grant| grant.identity() == policy.authority_grant_identity());
        let mut available_by_head = SchedulerCoordinator::peek_order(&self.runtime)
            .into_iter()
            .map(|head_key| {
                (
                    head_key,
                    crate::echo_operation::ACTION_BATCH_CANDIDATE_LIMIT_V1,
                )
            })
            .collect::<BTreeMap<_, _>>();
        for submission_id in self.admitted_echo_operation_actions.keys() {
            let submission = self
                .runtime
                .witnessed_submission(submission_id)
                .ok_or(RuntimeError::UnknownIntentSubmission(*submission_id))?;
            if let Some(available) = available_by_head.get_mut(&submission.head_key) {
                *available = available.saturating_sub(1);
            }
        }
        let mut pending = self
            .pending_echo_operation_actions
            .iter()
            .filter(|submission_id| {
                !self
                    .admitted_echo_operation_actions
                    .contains_key(*submission_id)
            })
            .map(|submission_id| {
                let submission = self
                    .runtime
                    .witnessed_submission(submission_id)
                    .ok_or(RuntimeError::UnknownIntentSubmission(*submission_id))?;
                Ok((submission.ingress_id, *submission_id, submission.head_key))
            })
            .collect::<Result<Vec<_>, RuntimeError>>()?;
        pending.sort_unstable();
        // The candidate window counts only admitted submissions: a read that
        // awaits a grant takes no slot, so it cannot hold back an eligible
        // Action behind it. Work stays bounded: each head runs at most
        // `ACTION_BATCH_CANDIDATE_LIMIT_V1` admission calls per pass, and a
        // read already known to await a grant is skipped without an
        // admission call while no installed grant matches the policy, since
        // its result cannot change until one does.
        let mut attempts_by_head = available_by_head
            .keys()
            .map(|head_key| {
                (
                    *head_key,
                    crate::echo_operation::ACTION_BATCH_CANDIDATE_LIMIT_V1,
                )
            })
            .collect::<BTreeMap<_, _>>();
        for (_, submission_id, head_key) in pending {
            if matching_grant.is_none()
                && self
                    .echo_operation_actions_awaiting_bounded_read_grant
                    .get(&submission_id)
                    == Some(&policy.identity())
            {
                continue;
            }
            let (Some(available), Some(attempts)) = (
                available_by_head.get(&head_key).copied(),
                attempts_by_head.get_mut(&head_key),
            ) else {
                continue;
            };
            if available == 0 || *attempts == 0 {
                continue;
            }
            *attempts -= 1;
            let submission = self
                .runtime
                .witnessed_submission(&submission_id)
                .cloned()
                .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
            let envelope = self
                .runtime
                .witnessed_submission_envelope(&submission_id)
                .cloned()
                .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?;
            let invocation_bytes = echo_operation_action_invocation_bytes_v1(&envelope)
                .ok_or(RuntimeError::UnknownIntentSubmission(submission_id))?
                .to_vec();
            if let Some(runtime_wal) = self.runtime_wal.as_ref() {
                let durably_accepted = runtime_wal
                    .has_submission_acceptance(submission.submission_id, submission.ingress_id);
                if !durably_accepted {
                    continue;
                }
            }
            let package_id = match decode_invocation_route_v1(&invocation_bytes) {
                Ok((package_id, _)) => package_id,
                Err(error) => {
                    self.refuse_echo_operation_action_v1(
                        &submission,
                        &error,
                        policy.identity(),
                        &invocation_bytes,
                        &envelope.to_retained_bytes(),
                    )?;
                    continue;
                }
            };
            let admission = admit_action_invocation_v1(
                self.engine.installed_echo_operation_package(package_id),
                policy,
                &invocation_bytes,
                self.echo_operation_evaluation_authority.clone(),
                Some(BoundedReadAdmissionAuthorityV1 {
                    grant: matching_grant.as_ref(),
                    worldline: submission.head_key.worldline_id,
                }),
            );
            self.echo_operation_actions_awaiting_bounded_read_grant
                .remove(&submission.submission_id);
            let admitted = match admission {
                Ok(EchoOperationActionAdmissionV1::Admitted(admitted)) => *admitted,
                Ok(EchoOperationActionAdmissionV1::AwaitingGrant) => {
                    self.echo_operation_actions_awaiting_bounded_read_grant
                        .insert(submission.submission_id, policy.identity());
                    continue;
                }
                // An interrupted admission is void: the Action stays pending
                // and nothing terminal is recorded (ruling C016).
                Err(error) if error.is_void() => continue,
                Err(error) => {
                    self.refuse_echo_operation_action_v1(
                        &submission,
                        &error,
                        policy.identity(),
                        &invocation_bytes,
                        &envelope.to_retained_bytes(),
                    )?;
                    continue;
                }
            };
            // The grant a bounded read was admitted under is durable before
            // its admission is (C009 "Recovery"; C016 V8).
            if let (Some(runtime_wal), Some(grant)) =
                (self.runtime_wal.as_mut(), admitted.bounded_read_grant())
            {
                runtime_wal
                    .retain_bounded_read_grant(grant)
                    .map_err(TrustedRuntimeWalError::from)?;
            }
            let admission_digest = echo_operation_action_admission_digest(&submission, &admitted);
            self.runtime.ingest_echo_operation_action_with_rollback_v1(
                &TicketedRuntimeIngressAuthority::assume_runtime_owner(),
                submission.submission_id,
                admission_digest,
                envelope,
                staging,
            )?;
            self.echo_operation_action_admission_obstructions
                .remove(&submission.submission_id);
            if let Some(available) = available_by_head.get_mut(&head_key) {
                *available = available.saturating_sub(1);
            }
            self.admitted_echo_operation_actions
                .insert(submission.submission_id, admitted);
        }
        Ok(self.admitted_echo_operation_actions.clone())
    }

    /// Runs one scheduler-owned pass.
    /// A pending slot candidate takes this pass exclusively. Its decision is
    /// available through [`Self::slot_result`] and produces no worldline steps.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the scheduler pass fails.
    pub fn tick_once(&mut self) -> Result<Vec<StepRecord>, TrustedRuntimeHostError> {
        if let Some(wal) = self.runtime_wal.as_mut() {
            if wal.commit_pending_slot()? {
                return Ok(Vec::new());
            }
        }
        // Rollback uses markers and journals: the admitted-Action map is bounded
        // by pending work, and nothing here copies committed history.
        let admitted_actions_before = self.admitted_echo_operation_actions.clone();
        let mut action_staging = TicketedIngressStagingRollback::default();
        let admitted_actions =
            match self.admit_pending_echo_operation_actions_v1(&mut action_staging) {
                Ok(admitted) => admitted,
                Err(error) => {
                    self.runtime
                        .rollback_ticketed_ingress_staging(action_staging);
                    self.admitted_echo_operation_actions = admitted_actions_before;
                    return Err(error);
                }
            };
        // A coordinator error restores its own checkpoint; the host restores
        // this pass's admission staging and admitted-Action map, as its
        // other error exits do (flyingrobots/echo#1072).
        let (records, action_outcomes, new_correlations, tick_undo, action_attempts) =
            match SchedulerCoordinator::super_tick_with_echo_operation_actions_v1(
                &mut self.runtime,
                &mut self.provenance,
                &mut self.engine,
                &admitted_actions,
                &self.echo_operation_evaluation_authority,
            ) {
                Ok(pass) => pass,
                Err(error) => {
                    self.runtime
                        .rollback_ticketed_ingress_staging(action_staging);
                    self.admitted_echo_operation_actions = admitted_actions_before;
                    return Err(error.into());
                }
            };
        // Ruling C016 N1: each unit that made no commit becomes one attempt
        // record under the host's next sequence, which advances before the
        // WAL write in every host mode and is never undone (rule 5).
        let mut attempt_writes = Vec::with_capacity(action_attempts.len());
        let mut next_sequence = self.next_action_attempt_sequence;
        for attempt in action_attempts {
            let commits_before = attempt.commits_before();
            let written = if next_sequence == u64::MAX {
                Err(TrustedRuntimeHostError::ActionAttemptSequenceExhausted)
            } else {
                attempt
                    .into_record(next_sequence)
                    .and_then(|(record, outcomes)| Ok((record.encode()?, outcomes)))
                    .map_err(|error| {
                        TrustedRuntimeHostError::from(TrustedRuntimeWalError::from(error))
                    })
            };
            match written {
                Ok((payload, outcomes)) => attempt_writes.push((commits_before, payload, outcomes)),
                Err(error) => {
                    undo_host_tick_v1(
                        &mut self.runtime,
                        &mut self.provenance,
                        tick_undo,
                        action_staging,
                    );
                    self.admitted_echo_operation_actions = admitted_actions_before;
                    return Err(error);
                }
            }
            next_sequence += 1;
        }
        self.next_action_attempt_sequence = next_sequence;
        let mut tick_wal_records = Vec::new();
        // Every correlation of one commit retains the same state delta. Build
        // and digest it once per commit, not once per admitted Action.
        let mut shared_state_delta = None;
        if self.runtime_wal.is_some() {
            for correlation in new_correlations {
                let decision = match wal_tick_decision_from_observation(
                    self.runtime
                        .observe_intent_outcome(&correlation.submission_id),
                    correlation.tick_receipt_digest,
                ) {
                    Ok(decision) => decision,
                    Err(error) => {
                        undo_host_tick_v1(
                            &mut self.runtime,
                            &mut self.provenance,
                            tick_undo,
                            action_staging,
                        );
                        self.admitted_echo_operation_actions = admitted_actions_before;
                        return Err(error.into());
                    }
                };
                let state_delta_key = (
                    correlation.head_key,
                    correlation.worldline_tick_after,
                    correlation.commit_global_tick,
                    correlation.commit_hash,
                    correlation.tick_receipt_digest,
                    correlation.contract.clone(),
                );
                let (state_delta, state_delta_digest) = match &shared_state_delta {
                    Some((key, state_delta, digest)) if *key == state_delta_key => {
                        (Rc::clone(state_delta), *digest)
                    }
                    _ => match retained_state_delta_for_correlation(&self.provenance, &correlation)
                    {
                        Ok((state_delta, digest)) => {
                            let state_delta = Rc::new(state_delta);
                            shared_state_delta =
                                Some((state_delta_key, Rc::clone(&state_delta), digest));
                            (state_delta, digest)
                        }
                        Err(error) => {
                            undo_host_tick_v1(
                                &mut self.runtime,
                                &mut self.provenance,
                                tick_undo,
                                action_staging,
                            );
                            self.admitted_echo_operation_actions = admitted_actions_before;
                            return Err(error);
                        }
                    },
                };
                tick_wal_records.push((correlation, decision, state_delta, state_delta_digest));
            }
        }
        let action_outcomes_by_submission = action_outcomes
            .iter()
            .map(|(submission_id, outcome, _)| (*submission_id, outcome))
            .collect::<BTreeMap<_, _>>();
        let mut tick_wal_groups = BTreeMap::new();
        for (correlation, decision, state_delta, state_delta_digest) in tick_wal_records {
            let key = (
                correlation.commit_hash,
                correlation.tick_receipt_digest,
                state_delta_digest,
            );
            tick_wal_groups.entry(key).or_insert_with(Vec::new).push((
                correlation,
                decision,
                state_delta,
                state_delta_digest,
            ));
        }
        if let Some(runtime_wal) = self.runtime_wal.as_mut() {
            // A commit plus an attempt counts as two transactions (C016 N1
            // rule 9).
            if runtime_wal.uses_filesystem_store()
                && tick_wal_groups.len() + attempt_writes.len() > 1
            {
                undo_host_tick_v1(
                    &mut self.runtime,
                    &mut self.provenance,
                    tick_undo,
                    action_staging,
                );
                self.admitted_echo_operation_actions = admitted_actions_before;
                return Err(TrustedRuntimeWalError::FilesystemAtomicBatchUnsupported {
                    transaction_kind: WalTransactionKind::SchedulerTick,
                    transaction_count: tick_wal_groups.len() + attempt_writes.len(),
                }
                .into());
            }
            // An in-memory log is rewound to this mark if the tick fails. A
            // mark costs nothing in proportion to the log; a full copy of the
            // log here made every tick slower as the log grew (#838).
            let runtime_wal_mark = runtime_wal.in_memory_tick_mark();
            // C016 N1 rule 9: the units are written in scheduler order, so
            // each attempt names the parent current at its log position. An
            // attempt follows the commits that preceded its unit.
            let commit_rank = |hash: Hash| {
                records
                    .iter()
                    .position(|record| record.commit_hash == hash)
                    .unwrap_or(usize::MAX)
            };
            let mut units = tick_wal_groups
                .values()
                .map(|group| {
                    let rank = group.first().map_or(usize::MAX, |(correlation, _, _, _)| {
                        commit_rank(correlation.commit_hash)
                    });
                    (rank, 1_u8, Some(group), None)
                })
                .chain(attempt_writes.iter().map(|(commits_before, payload, _)| {
                    (*commits_before, 0_u8, None, Some(payload))
                }))
                .collect::<Vec<_>>();
            units.sort_by_key(|(rank, kind, _, _)| (*rank, *kind));
            for (_, _, group, payload) in units {
                if let Some(group) = group {
                    let Some((first_correlation, _, state_delta, state_delta_digest)) =
                        group.first()
                    else {
                        continue;
                    };
                    let group_has_action_outcomes = group.iter().any(|(correlation, _, _, _)| {
                        action_outcomes_by_submission.contains_key(&correlation.submission_id)
                    });
                    let result = if group.len() == 1 && !group_has_action_outcomes {
                        runtime_wal.record_tick_receipt(
                            first_correlation,
                            group[0].1,
                            state_delta,
                            *state_delta_digest,
                        )
                    } else {
                        let correlations = group
                            .iter()
                            .map(|(correlation, decision, _, _)| (correlation.clone(), *decision))
                            .collect::<Vec<_>>();
                        runtime_wal.record_tick_receipt_batch(
                            &correlations,
                            &action_outcomes_by_submission,
                            state_delta,
                            *state_delta_digest,
                        )
                    };
                    if let Err(error) = result {
                        if matches!(
                            runtime_wal
                                .recover_filesystem_tick_commit_after_error(first_correlation),
                            StorageObservation::Present(())
                        ) {
                            continue;
                        }
                        // After an indeterminate look the storage counts as
                        // failed, so nothing is built on this rollback.
                        let rollback_error = if runtime_wal.uses_filesystem_store() {
                            None
                        } else if let Some(mark) = runtime_wal_mark {
                            runtime_wal.rewind_in_memory_to(mark).err().map(|_| {
                                TrustedRuntimeWalError::InMemoryRollbackSnapshotUnavailable
                            })
                        } else {
                            Some(TrustedRuntimeWalError::InMemoryRollbackSnapshotUnavailable)
                        };
                        undo_host_tick_v1(
                            &mut self.runtime,
                            &mut self.provenance,
                            tick_undo,
                            action_staging,
                        );
                        self.admitted_echo_operation_actions = admitted_actions_before;
                        if let Some(rollback_error) = rollback_error {
                            return Err(rollback_error.into());
                        }
                        return Err(error.into());
                    }
                } else if let Some(payload) = payload {
                    if let Err(error) = runtime_wal.record_action_attempt(payload) {
                        if runtime_wal.recover_filesystem_attempt_after_error(payload) {
                            continue;
                        }
                        let rollback_error = if runtime_wal.uses_filesystem_store() {
                            None
                        } else if let Some(mark) = runtime_wal_mark {
                            runtime_wal.rewind_in_memory_to(mark).err().map(|_| {
                                TrustedRuntimeWalError::InMemoryRollbackSnapshotUnavailable
                            })
                        } else {
                            Some(TrustedRuntimeWalError::InMemoryRollbackSnapshotUnavailable)
                        };
                        undo_host_tick_v1(
                            &mut self.runtime,
                            &mut self.provenance,
                            tick_undo,
                            action_staging,
                        );
                        self.admitted_echo_operation_actions = admitted_actions_before;
                        if let Some(rollback_error) = rollback_error {
                            return Err(rollback_error.into());
                        }
                        return Err(error.into());
                    }
                }
            }
        }
        let attempt_outcomes = attempt_writes
            .into_iter()
            .flat_map(|(_, _, outcomes)| outcomes);
        for (submission_id, outcome, observation) in
            action_outcomes.into_iter().chain(attempt_outcomes)
        {
            if let Some(observation) = observation {
                self.echo_operation_bounded_read_observations
                    .get_mut()
                    .insert_live(submission_id, observation);
            }
            self.pending_echo_operation_actions.remove(&submission_id);
            self.admitted_echo_operation_actions.remove(&submission_id);
            self.echo_operation_action_admission_obstructions
                .remove(&submission_id);
            self.echo_operation_action_outcomes
                .insert(submission_id, outcome);
        }
        Ok(records)
    }

    /// Runs scheduler-owned passes until one pass commits no steps and makes
    /// no executable-Action admission progress.
    ///
    /// # Errors
    ///
    /// Returns an error if the scheduler fails or if the caller-supplied pass
    /// limit is reached before an idle pass.
    pub fn run_until_idle(
        &mut self,
        max_scheduler_passes: u64,
    ) -> Result<TrustedRuntimeHostRunReport, TrustedRuntimeHostError> {
        if max_scheduler_passes == 0 {
            return Err(TrustedRuntimeHostError::SchedulerPassLimitExceeded {
                max_scheduler_passes,
            });
        }

        let mut report = TrustedRuntimeHostRunReport::default();
        loop {
            if report.scheduler_passes == max_scheduler_passes {
                return Err(TrustedRuntimeHostError::SchedulerPassLimitExceeded {
                    max_scheduler_passes,
                });
            }
            // A successful slot pass consumes the entire pass without emitting
            // a worldline step. Ordinary inbox work has not been visited yet.
            let slot_pass = self
                .runtime_wal
                .as_ref()
                .is_some_and(|wal| wal.slots.pending_pass());
            let action_posture_before = self.echo_operation_action_scheduler_posture_v1();
            let steps = self.tick_once()?;
            let action_admission_progressed =
                self.echo_operation_action_scheduler_posture_v1() != action_posture_before;
            report.scheduler_passes += 1;
            // A pass admits one partition per head and defers the other
            // (`HeadInbox::admit_partitioned`). A pass that made no step, for
            // instance one whose Actions were all void and stay pending
            // (C014 K3 step 6), is idle only if no head deferred work.
            let partition_deferred = self.runtime.heads().iter().any(|(_, head)| {
                head.inbox().defers_a_partition(
                    crate::echo_operation::echo_operation_action_intent_kind_v1(),
                )
            });
            if !slot_pass && steps.is_empty() && !action_admission_progressed && !partition_deferred
            {
                return Ok(report);
            }
            report.committed_steps += steps.len();
        }
    }
}

#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
impl crate::provider_contract::SealedProviderContractPackageInstallerV1 for TrustedRuntimeHost {}

#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
impl ProviderContractPackageInstallerV1 for TrustedRuntimeHost {
    fn install_admitted_provider_contract_package_v1_trusted(
        &mut self,
        package_reference: ProviderPackageReferenceV1,
        admitted: AdmittedProviderContractPackageV1<'_>,
    ) -> Result<InstalledProviderContractPackageRecordV1, ProviderContractInstallationError> {
        TrustedRuntimeHost::install_admitted_provider_contract_package_v1_trusted(
            self,
            package_reference,
            admitted,
        )
    }
}

/// Restores the runtime and provenance to their state before one host tick:
/// the completed scheduler pass first, then the Action staging that preceded it.
fn undo_host_tick_v1(
    runtime: &mut WorldlineRuntime,
    provenance: &mut ProvenanceService,
    tick_undo: SuperTickUndo,
    action_staging: TicketedIngressStagingRollback,
) {
    SchedulerCoordinator::undo_super_tick(runtime, provenance, tick_undo);
    runtime.rollback_ticketed_ingress_staging(action_staging);
}

fn ensure_runtime_authority_is_durable(
    runtime: &WorldlineRuntime,
    provenance: &ProvenanceService,
    engine: &Engine,
    recovery: &TrustedRuntimeWalRecovery,
    observation_ceiling: u64,
) -> Result<(ObservationStore, RecoveredActionAttemptOutcomesV1), TrustedRuntimeWalError> {
    let recovered_operations = recovery
        .installed_echo_operations
        .iter()
        .map(|installed| (installed.package_id(), installed))
        .collect::<BTreeMap<_, _>>();
    if engine.installed_echo_operation_packages().any(|installed| {
        recovered_operations
            .get(&installed.package_id())
            .is_none_or(|recovered| **recovered != *installed)
    }) {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::ExecutableOperationInstallation,
        });
    }

    let mut recovered_provenance = provenance.clone();
    restore_provenance_entries(&mut recovered_provenance, &recovery.provenance_entries).map_err(
        |_| TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::Provenance,
        },
    )?;
    // Attempt replay streams its re-derived observations into the same
    // bounded store as receipt-bearing replay; the store stays local until
    // every check below has passed.
    let mut observations = validate_recovered_echo_operation_parent_states(
        runtime,
        &recovered_provenance,
        recovery,
        observation_ceiling,
    )?
    .observations;
    let attempts = validate_recovered_action_attempts(
        runtime,
        &recovered_provenance,
        recovery,
        engine.echo_operation_policy_id(),
        &mut observations,
    )?;

    let recovered_submissions = recovery
        .witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, record))
        .collect::<BTreeMap<_, _>>();
    if runtime.witnessed_submissions().any(|submission| {
        recovered_submissions
            .get(&submission.submission_id)
            .is_none_or(|record| record.submission != *submission)
    }) {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::WitnessedSubmission,
        });
    }

    let recovered_correlations = recovery
        .receipt_correlations
        .iter()
        .map(|correlation| (correlation.submission_id, correlation))
        .collect::<BTreeMap<_, _>>();
    if runtime.receipt_correlations().any(|correlation| {
        let persisted = ReceiptCorrelationPersistenceRecord::from(correlation);
        recovered_correlations
            .get(&persisted.submission_id)
            .is_none_or(|recovered| **recovered != persisted)
    }) {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::ReceiptCorrelation,
        });
    }

    // C016 N4 rule 2: every ticketed or inboxed submission shows exactly one
    // custody: receipt-bearing (a correlation, compared as before),
    // terminal by attempt (a validated attempt member whose ticket and head
    // match), or pending (a durable acceptance with that ingress, no
    // terminal outcome, its envelope in its head's inbox).
    let attempt_terminal = recovery
        .action_attempts
        .iter()
        .flat_map(|attempt| {
            attempt
                .record
                .members
                .iter()
                .filter_map(move |member| match &member.arm {
                    crate::echo_operation::AttemptArmV1::Terminal { ticket_digest, .. } => Some((
                        member.submission_id,
                        (*ticket_digest, attempt.record.writer_head),
                    )),
                    _ => None,
                })
        })
        .filter(|(submission_id, _)| {
            attempts
                .outcomes
                .iter()
                .any(|(validated, _, _)| validated == submission_id)
        })
        .collect::<BTreeMap<_, _>>();
    let terminal = |submission_id: &Hash| {
        recovered_correlations.contains_key(submission_id)
            || attempt_terminal.contains_key(submission_id)
            || recovery
                .echo_operation_action_outcomes
                .iter()
                .any(|(recorded, _, _)| recorded == submission_id)
    };
    let in_inbox = |head_key: &crate::WriterHeadKey, ingress_id: &Hash| {
        runtime.heads().iter().any(|(key, head)| {
            key == head_key
                && head
                    .inbox()
                    .pending_ingress_ids()
                    .any(|id| id == ingress_id)
        })
    };
    let ticketed_ingress_held = runtime.ticketed_runtime_ingress_records().all(|ticketed| {
        let Some(submission) = recovered_submissions.get(&ticketed.submission_id) else {
            return false;
        };
        if submission.submission.ingress_id != ticketed.ingress_id {
            return false;
        }
        if let Some(correlation) = recovered_correlations.get(&ticketed.submission_id) {
            return correlation.ticket_digest == ticketed.ticket_digest
                && correlation.head_key == ticketed.head_key
                && correlation.contract == ticketed.contract;
        }
        if let Some((ticket_digest, head_key)) = attempt_terminal.get(&ticketed.submission_id) {
            return *ticket_digest == ticketed.ticket_digest
                && *head_key == ticketed.head_key
                && ticketed.contract.is_none();
        }
        submission.submission.head_key == ticketed.head_key
            && in_inbox(&ticketed.head_key, &ticketed.ingress_id)
    });
    if !ticketed_ingress_held {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::TicketedIngress,
        });
    }
    let accepted_by_ingress = recovered_submissions
        .values()
        .map(|record| {
            (
                (record.submission.head_key, record.submission.ingress_id),
                record.submission.submission_id,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let pending_held = runtime.heads().iter().all(|(head_key, head)| {
        head.inbox().pending_ingress_ids().all(|ingress_id| {
            accepted_by_ingress
                .get(&(*head_key, *ingress_id))
                .is_some_and(|submission_id| !terminal(submission_id))
        })
    });
    if !pending_held {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::PendingIngress,
        });
    }

    let recovered_entries = recovery
        .provenance_entries
        .iter()
        .map(|entry| ((entry.worldline_id, entry.worldline_tick), entry))
        .collect::<BTreeMap<_, _>>();
    for (worldline_id, frontier) in runtime.worldlines().iter() {
        let retained_len = provenance.len(*worldline_id).map_err(|_| {
            TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::Provenance,
            }
        })?;
        for raw_tick in 0..retained_len {
            let tick = crate::WorldlineTick::from_raw(raw_tick);
            let current = provenance.entry(*worldline_id, tick).map_err(|_| {
                TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                    gap: RuntimeWalActivationGap::Provenance,
                }
            })?;
            if recovered_entries
                .get(&(*worldline_id, tick))
                .is_none_or(|recovered| **recovered != current)
            {
                return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                    gap: RuntimeWalActivationGap::Provenance,
                });
            }
        }

        let replayed = provenance
            .replay_worldline_state(*worldline_id, frontier.state())
            .map_err(|_| TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::WorldlineState,
            })?;
        if frontier.frontier_tick().as_u64() != retained_len
            || replayed.state_root() != frontier.state().state_root()
        {
            return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::WorldlineState,
            });
        }
    }

    let recovered_global_tick = recovery
        .provenance_entries
        .iter()
        .map(|entry| entry.commit_global_tick)
        .chain(
            recovery
                .receipt_correlations
                .iter()
                .map(|correlation| correlation.commit_global_tick),
        )
        // C016 N1 rule 6: the maximum over commits and attempts.
        .chain(
            recovery
                .action_attempts
                .iter()
                .map(|attempt| attempt.record.pass_global_tick),
        )
        .max()
        .unwrap_or_default();
    if runtime.global_tick() > recovered_global_tick {
        return Err(TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
            gap: RuntimeWalActivationGap::GlobalTick,
        });
    }

    Ok((observations, attempts))
}

/// Represents the live cache posture of the derived evidence catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceCatalogPosture {
    /// The live catalog is synchronized with committed history.
    Fresh,
    /// The live catalog failed to update and requires recovery rebuild.
    NeedsRebuild {
        /// A digest indicating the reason for the rebuild.
        reason: Hash,
        /// The last transaction digest where the catalog was known to be fresh.
        last_good_commit: Hash,
    },
}

/// Disposable claim lookup rebuilt from witnessed causal-anchor history.
#[derive(Clone, Debug, Default)]
struct CausalAnchorClaimProjection {
    admissions_by_claim: BTreeMap<Hash, Vec<RecoveredCausalAnchorAdmission>>,
}

impl CausalAnchorClaimProjection {
    fn from_history(history: &[WitnessedCausalAnchorAdmission]) -> Self {
        let mut projection = Self::default();
        for entry in history {
            projection.insert(entry.admission().clone());
        }
        projection
    }

    fn insert(&mut self, admission: RecoveredCausalAnchorAdmission) {
        self.admissions_by_claim
            .entry(*admission.fact().claim().claim_digest())
            .or_default()
            .push(admission);
    }

    fn find(
        &self,
        claim_digest: &Hash,
        support_policy_digest: Option<&Hash>,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeWalError> {
        let Some(admissions) = self.admissions_by_claim.get(claim_digest) else {
            return Ok(None);
        };
        let mut matching = admissions.iter().filter(|admission| {
            support_policy_digest
                .is_none_or(|digest| admission.receipt().support_policy_digest() == digest)
        });
        let first = matching.next().cloned();
        if matching.next().is_some() {
            return Err(TrustedRuntimeWalError::CausalAnchorClaimConflict {
                claim_digest: *claim_digest,
            });
        }
        Ok(first)
    }
}

/// The adapter's position in its log. Each field is a single value, so it is
/// kept as it was rather than derived again: an empty log does not determine
/// its next LSN, which comes from the writer epoch.
#[derive(Clone, Copy, Debug)]
struct InMemoryCursorMark {
    next_lsn: Lsn,
    previous_frame_digest: Hash,
    previous_committed_transaction_digest: Hash,
    submission_frontier_digest: Hash,
    receipt_frontier_digest: Hash,
    runtime_state_frontier_digest: Hash,
    executable_operation_catalog_frontier_digest: Hash,
    executable_operation_receipt_frontier_digest: Hash,
    action_attempt_frontier_digest: Hash,
    causal_anchor_frontier_digest: Hash,
    causal_history_frontier_digest: Hash,
}

/// A catalog that is not a function of the log, kept whole for a rewind.
#[derive(Debug)]
struct StaleEvidenceCatalog(Option<crate::evidence::CausalSegmentCatalog>);

/// What a failed tick needs to rewind an in-memory log.
#[derive(Debug)]
struct InMemoryTickMark {
    store: crate::causal_wal::InMemoryWalStoreMark,
    cursor: InMemoryCursorMark,
    /// The catalog as it was, kept only when it was not fresh.
    stale_evidence_catalog: Option<StaleEvidenceCatalog>,
    evidence_catalog_posture: EvidenceCatalogPosture,
    #[cfg(any(test, feature = "host_test"))]
    fail_next_evidence_catalog_update: bool,
    #[cfg(any(test, feature = "host_test"))]
    refuse_append_before_storage_after: Option<u32>,
    #[cfg(any(test, feature = "host_test"))]
    recover_read_only_call_count: usize,
    /// Debug builds also keep a full copy and check the rewind against it.
    #[cfg(debug_assertions)]
    debug_copy: Box<Option<TrustedRuntimeWal>>,
}

/// Minimal trusted-runtime WAL adapter for ACK-boundary integration tests.
#[derive(Debug)]
pub struct TrustedRuntimeWal {
    slots: slot_tick::Slots,
    // Derived from a validated committed prefix; None after any uncertain append.
    operation_context_index: Option<(Hash, observed_context::Contexts)>,
    store: TrustedRuntimeWalStore,
    evidence_catalog: Option<crate::evidence::CausalSegmentCatalog>,
    evidence_catalog_posture: EvidenceCatalogPosture,
    #[cfg(any(test, feature = "host_test"))]
    fail_next_evidence_catalog_update: bool,
    /// Refuses one append before it reaches storage, after letting this many
    /// appends through.
    #[cfg(any(test, feature = "host_test"))]
    refuse_append_before_storage_after: Option<u32>,
    #[cfg(any(test, feature = "host_test"))]
    recover_read_only_call_count: std::cell::Cell<usize>,
    #[cfg(any(test, feature = "host_test"))]
    fail_next_read_only_recovery: std::cell::Cell<bool>,
    writer_epoch: WriterEpochId,
    segment_id: WalSegmentId,
    next_lsn: Lsn,
    previous_frame_digest: Hash,
    previous_committed_transaction_digest: Hash,
    durability_mode: WalDurabilityMode,
    payload_codec_id: PayloadCodecId,
    payload_schema_id: PayloadSchemaId,
    digest_domain: Hash,
    submission_frontier_digest: Hash,
    receipt_frontier_digest: Hash,
    runtime_state_frontier_digest: Hash,
    executable_operation_catalog_frontier_digest: Hash,
    executable_operation_receipt_frontier_digest: Hash,
    action_attempt_frontier_digest: Hash,
    causal_anchor_frontier_digest: Hash,
    causal_history_frontier_digest: Hash,
    causal_anchor_claim_projection: CausalAnchorClaimProjection,
    durable_submission_acceptances: BTreeMap<Hash, Hash>,
    /// Acceptances whose commit records are appended and not yet synced. They
    /// stop a second append of the same submission and are never treated as
    /// durable.
    unsynced_submission_acceptances: BTreeMap<Hash, Hash>,
    /// Set when storage fails while commit syncs are deferred; see
    /// [`TrustedRuntimeWalError::StorageFailed`].
    storage_failed: bool,
    /// Digest of the last commit that a successful sync is known to cover.
    last_synced_commit_digest: Hash,
}

/// Whether an appended commit record is synced before the append returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitSync {
    /// Sync the commit record now. The transaction is durable on return.
    Now,
    /// Leave the commit record unsynced for a later shared sync.
    Deferred,
}

impl TrustedRuntimeWal {
    /// Builds a WAL adapter backed by an in-memory store.
    pub fn new_in_memory() -> Result<Self, TrustedRuntimeWalError> {
        Self::from_config(TrustedRuntimeWalConfig::in_memory())
    }

    #[cfg(any(test, feature = "host_test"))]
    fn new_in_memory_at_lsn(next_lsn: Lsn) -> Result<Self, TrustedRuntimeWalError> {
        Self::from_config(TrustedRuntimeWalConfig::in_memory().with_next_lsn(next_lsn))
    }

    /// Builds a WAL adapter from host-owned configuration.
    pub fn from_config(config: TrustedRuntimeWalConfig) -> Result<Self, TrustedRuntimeWalError> {
        let TrustedRuntimeWalConfig {
            store,
            next_lsn,
            expected_identity,
        } = config;
        // The name is judged before the lock file is made, so a refused log
        // stays as it is. It is judged again under the lease.
        if let TrustedRuntimeWalStoreConfig::Filesystem { root, .. } = &store {
            let found = read_filesystem_store_identity(root);
            established_store_identity(found, expected_identity)?;
        }
        let mut store = TrustedRuntimeWalStore::open(store)?;
        // Writable recovery can drop an uncommitted tail, which rewrites
        // segment files. Hold the writer lease first, so a second host that
        // opens a live log is refused before it can touch that log.
        store.acquire_writer_lease()?;
        if let TrustedRuntimeWalStore::Filesystem(store) = &store {
            established_store_identity(store.store_identity(), expected_identity)?;
        }
        let recovery_report = store.recover_for_writer()?;
        let recovered_cursor = TrustedRuntimeWalCursor::from_recovery(&recovery_report)?;
        let contexts = observed_context::Contexts::from_recovery(&recovery_report)?;
        let durable_submission_acceptances = recover_submission_index(&recovery_report)
            .map_err(WalRecoveryError::from)?
            .entries()
            .map(|(submission_id, entry)| {
                (*submission_id, entry.acceptance.canonical_envelope_digest)
            })
            .collect();
        let evidence_catalog =
            crate::evidence::CausalSegmentCatalog::from_recovery_scan(&recovery_report)?;
        let next_lsn = if recovered_cursor.has_committed_history {
            recovered_cursor.next_lsn
        } else {
            next_lsn
        };
        let writer_epoch = store.acquire_runtime_writer_epoch(next_lsn)?;
        let next_lsn = writer_epoch.started_at_lsn;
        let writer_epoch = writer_epoch.epoch_id;
        let durability_mode = store.durability_mode();
        Ok(Self {
            slots: slot_tick::Slots::recover(&recovery_report)?,
            operation_context_index: Some((
                recovered_cursor.previous_committed_transaction_digest,
                contexts,
            )),
            store,
            writer_epoch,
            segment_id: WalSegmentId::from_raw(1),
            next_lsn,
            previous_frame_digest: recovered_cursor.previous_frame_digest,
            previous_committed_transaction_digest: recovered_cursor
                .previous_committed_transaction_digest,
            durability_mode,
            payload_codec_id: PayloadCodecId::from_hash(trusted_runtime_wal_digest(
                "payload-codec",
            )),
            payload_schema_id: PayloadSchemaId::from_hash(trusted_runtime_wal_digest(
                "payload-schema",
            )),
            digest_domain: trusted_runtime_wal_digest("digest-domain"),
            submission_frontier_digest: recovered_cursor.submission_frontier_digest,
            receipt_frontier_digest: recovered_cursor.receipt_frontier_digest,
            runtime_state_frontier_digest: recovered_cursor.runtime_state_frontier_digest,
            executable_operation_catalog_frontier_digest: recovered_cursor
                .executable_operation_catalog_frontier_digest,
            executable_operation_receipt_frontier_digest: recovered_cursor
                .executable_operation_receipt_frontier_digest,
            action_attempt_frontier_digest: recovered_cursor.action_attempt_frontier_digest,
            causal_anchor_frontier_digest: recovered_cursor.causal_anchor_frontier_digest,
            causal_history_frontier_digest: recovered_cursor.causal_history_frontier_digest,
            causal_anchor_claim_projection: recovered_cursor.causal_anchor_claim_projection,
            durable_submission_acceptances,
            unsynced_submission_acceptances: BTreeMap::new(),
            storage_failed: false,
            // Opening the store synced the log, so the recovered prefix is
            // durable.
            last_synced_commit_digest: recovered_cursor.previous_committed_transaction_digest,
            evidence_catalog: Some(evidence_catalog),
            evidence_catalog_posture: EvidenceCatalogPosture::Fresh,
            #[cfg(any(test, feature = "host_test"))]
            fail_next_evidence_catalog_update: false,
            #[cfg(any(test, feature = "host_test"))]
            refuse_append_before_storage_after: None,
            #[cfg(any(test, feature = "host_test"))]
            recover_read_only_call_count: std::cell::Cell::new(0),
            #[cfg(any(test, feature = "host_test"))]
            fail_next_read_only_recovery: std::cell::Cell::new(false),
        })
    }

    /// Returns the configured store kind as read-only evidence.
    #[must_use]
    pub fn store_kind(&self) -> TrustedRuntimeWalStoreKind {
        self.store.kind()
    }

    /// Returns committed WAL markers recorded by the adapter.
    ///
    /// This is what the log holds, not what is durable: it includes a commit
    /// record whose sync is still deferred or has failed.
    #[must_use]
    pub fn commits(&self) -> Vec<WalTransactionCommit> {
        self.store.read_commits()
    }

    /// Returns WAL frames recorded by the adapter.
    #[must_use]
    pub fn frames(&self) -> Vec<crate::causal_wal::WalFrame> {
        self.store.read_frames()
    }

    /// Returns a clone of the underlying in-memory store for recovery tests,
    /// if this adapter is backed by the in-memory store kind.
    #[must_use]
    pub fn cloned_store(&self) -> Option<InMemoryWalStore> {
        self.store.cloned_in_memory_store()
    }

    /// Marks an in-memory log so a failed tick can rewind it.
    ///
    /// The log and everything derived from it are rebuilt from the rewound
    /// log, so the mark keeps only what is not derived from the log.
    fn in_memory_tick_mark(&self) -> Option<InMemoryTickMark> {
        let TrustedRuntimeWalStore::InMemory(store) = &self.store else {
            return None;
        };
        Some(InMemoryTickMark {
            store: store.mark(),
            cursor: InMemoryCursorMark {
                next_lsn: self.next_lsn,
                previous_frame_digest: self.previous_frame_digest,
                previous_committed_transaction_digest: self.previous_committed_transaction_digest,
                submission_frontier_digest: self.submission_frontier_digest,
                receipt_frontier_digest: self.receipt_frontier_digest,
                runtime_state_frontier_digest: self.runtime_state_frontier_digest,
                executable_operation_catalog_frontier_digest: self
                    .executable_operation_catalog_frontier_digest,
                executable_operation_receipt_frontier_digest: self
                    .executable_operation_receipt_frontier_digest,
                action_attempt_frontier_digest: self.action_attempt_frontier_digest,
                causal_anchor_frontier_digest: self.causal_anchor_frontier_digest,
                causal_history_frontier_digest: self.causal_history_frontier_digest,
            },
            // A catalog that is not fresh is not a function of the log, so
            // only then is it kept whole.
            stale_evidence_catalog: match self.evidence_catalog_posture {
                EvidenceCatalogPosture::Fresh => None,
                EvidenceCatalogPosture::NeedsRebuild { .. } => {
                    Some(StaleEvidenceCatalog(self.evidence_catalog.clone()))
                }
            },
            evidence_catalog_posture: self.evidence_catalog_posture.clone(),
            #[cfg(any(test, feature = "host_test"))]
            fail_next_evidence_catalog_update: self.fail_next_evidence_catalog_update,
            #[cfg(any(test, feature = "host_test"))]
            refuse_append_before_storage_after: self.refuse_append_before_storage_after,
            #[cfg(any(test, feature = "host_test"))]
            recover_read_only_call_count: self.recover_read_only_call_count.get(),
            #[cfg(debug_assertions)]
            debug_copy: Box::new(self.in_memory_rollback_snapshot()),
        })
    }

    /// Rewinds an in-memory log to `mark` and rebuilds the adapter state that
    /// is derived from the log.
    fn rewind_in_memory_to(
        &mut self,
        mark: InMemoryTickMark,
    ) -> Result<(), TrustedRuntimeWalError> {
        let TrustedRuntimeWalStore::InMemory(store) = &mut self.store else {
            return Err(TrustedRuntimeWalError::InMemoryRollbackSnapshotUnavailable);
        };
        store.rewind_to(mark.store)?;
        // Rebuild what is derived from the log, then put the cursor back as
        // it was.
        self.refresh_cursor_from_store_for_writer()?;
        let cursor = mark.cursor;
        self.next_lsn = cursor.next_lsn;
        self.previous_frame_digest = cursor.previous_frame_digest;
        self.previous_committed_transaction_digest = cursor.previous_committed_transaction_digest;
        self.submission_frontier_digest = cursor.submission_frontier_digest;
        self.receipt_frontier_digest = cursor.receipt_frontier_digest;
        self.runtime_state_frontier_digest = cursor.runtime_state_frontier_digest;
        self.executable_operation_catalog_frontier_digest =
            cursor.executable_operation_catalog_frontier_digest;
        self.executable_operation_receipt_frontier_digest =
            cursor.executable_operation_receipt_frontier_digest;
        self.action_attempt_frontier_digest = cursor.action_attempt_frontier_digest;
        self.causal_anchor_frontier_digest = cursor.causal_anchor_frontier_digest;
        self.causal_history_frontier_digest = cursor.causal_history_frontier_digest;

        if let Some(StaleEvidenceCatalog(catalog)) = mark.stale_evidence_catalog {
            self.evidence_catalog = catalog;
        }
        self.evidence_catalog_posture = mark.evidence_catalog_posture;
        #[cfg(any(test, feature = "host_test"))]
        {
            self.fail_next_evidence_catalog_update = mark.fail_next_evidence_catalog_update;
            self.refuse_append_before_storage_after = mark.refuse_append_before_storage_after;
            self.recover_read_only_call_count
                .set(mark.recover_read_only_call_count);
        }
        #[cfg(debug_assertions)]
        if let Some(expected) = mark.debug_copy.as_ref() {
            let differing = self
                .in_memory_rewind_witness()
                .into_iter()
                .zip(expected.in_memory_rewind_witness())
                .filter(|(actual, expected)| actual.1 != expected.1)
                .map(|(actual, expected)| {
                    format!(
                        "{}:\n  rewound: {}\n  copy:    {}",
                        actual.0, actual.1, expected.1
                    )
                })
                .collect::<Vec<_>>();
            debug_assert!(
                differing.is_empty(),
                "rewinding the in-memory log must restore what a full copy restores:\n{}",
                differing.join("\n")
            );
        }
        Ok(())
    }

    /// The parts of an in-memory adapter that a rewind must restore, by
    /// name, for the debug cross-check against a full copy.
    #[cfg(debug_assertions)]
    fn in_memory_rewind_witness(&self) -> Vec<(&'static str, String)> {
        let (frames, commits) = match &self.store {
            TrustedRuntimeWalStore::InMemory(store) => (
                format!("{:?}", store.read_frames()),
                format!("{:?}", store.read_commits()),
            ),
            TrustedRuntimeWalStore::Filesystem(_) => (String::new(), String::new()),
        };
        vec![
            ("frames", frames),
            ("commits", commits),
            ("next_lsn", format!("{:?}", self.next_lsn)),
            (
                "previous_frame_digest",
                format!("{:?}", self.previous_frame_digest),
            ),
            (
                "previous_committed_transaction_digest",
                format!("{:?}", self.previous_committed_transaction_digest),
            ),
            (
                "submission_frontier_digest",
                format!("{:?}", self.submission_frontier_digest),
            ),
            (
                "receipt_frontier_digest",
                format!("{:?}", self.receipt_frontier_digest),
            ),
            (
                "runtime_state_frontier_digest",
                format!("{:?}", self.runtime_state_frontier_digest),
            ),
            (
                "executable_operation_catalog_frontier_digest",
                format!("{:?}", self.executable_operation_catalog_frontier_digest),
            ),
            (
                "executable_operation_receipt_frontier_digest",
                format!("{:?}", self.executable_operation_receipt_frontier_digest),
            ),
            (
                "action_attempt_frontier_digest",
                format!("{:?}", self.action_attempt_frontier_digest),
            ),
            (
                "causal_anchor_frontier_digest",
                format!("{:?}", self.causal_anchor_frontier_digest),
            ),
            (
                "causal_history_frontier_digest",
                format!("{:?}", self.causal_history_frontier_digest),
            ),
            (
                "causal_anchor_claim_projection",
                format!("{:?}", self.causal_anchor_claim_projection),
            ),
            (
                "durable_submission_acceptances",
                format!("{:?}", self.durable_submission_acceptances),
            ),
            (
                "unsynced_submission_acceptances",
                format!("{:?}", self.unsynced_submission_acceptances),
            ),
            (
                "evidence_catalog_posture",
                format!("{:?}", self.evidence_catalog_posture),
            ),
            ("evidence_catalog", format!("{:?}", self.evidence_catalog)),
        ]
    }

    /// A full copy of an in-memory adapter. Debug builds use it to check
    /// every rewind; host tests use it directly.
    #[cfg(any(debug_assertions, test, feature = "host_test"))]
    fn in_memory_rollback_snapshot(&self) -> Option<Self> {
        Some(Self {
            store: TrustedRuntimeWalStore::InMemory(self.store.cloned_in_memory_store()?),
            slots: self.slots.clone(),
            operation_context_index: self.operation_context_index.clone(),
            evidence_catalog: self.evidence_catalog.clone(),
            evidence_catalog_posture: self.evidence_catalog_posture.clone(),
            #[cfg(any(test, feature = "host_test"))]
            fail_next_evidence_catalog_update: self.fail_next_evidence_catalog_update,
            #[cfg(any(test, feature = "host_test"))]
            refuse_append_before_storage_after: self.refuse_append_before_storage_after,
            #[cfg(any(test, feature = "host_test"))]
            recover_read_only_call_count: std::cell::Cell::new(
                self.recover_read_only_call_count.get(),
            ),
            #[cfg(any(test, feature = "host_test"))]
            fail_next_read_only_recovery: self.fail_next_read_only_recovery.clone(),
            writer_epoch: self.writer_epoch,
            segment_id: self.segment_id,
            next_lsn: self.next_lsn,
            previous_frame_digest: self.previous_frame_digest,
            previous_committed_transaction_digest: self.previous_committed_transaction_digest,
            durability_mode: self.durability_mode,
            payload_codec_id: self.payload_codec_id,
            payload_schema_id: self.payload_schema_id,
            digest_domain: self.digest_domain,
            submission_frontier_digest: self.submission_frontier_digest,
            receipt_frontier_digest: self.receipt_frontier_digest,
            runtime_state_frontier_digest: self.runtime_state_frontier_digest,
            executable_operation_catalog_frontier_digest: self
                .executable_operation_catalog_frontier_digest,
            executable_operation_receipt_frontier_digest: self
                .executable_operation_receipt_frontier_digest,
            action_attempt_frontier_digest: self.action_attempt_frontier_digest,
            causal_anchor_frontier_digest: self.causal_anchor_frontier_digest,
            causal_history_frontier_digest: self.causal_history_frontier_digest,
            causal_anchor_claim_projection: self.causal_anchor_claim_projection.clone(),
            durable_submission_acceptances: self.durable_submission_acceptances.clone(),
            unsynced_submission_acceptances: self.unsynced_submission_acceptances.clone(),
            storage_failed: self.storage_failed,
            last_synced_commit_digest: self.last_synced_commit_digest,
        })
    }

    /// Returns an in-memory-only copy for host rollback tests.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn cloned_in_memory_for_test(&self) -> Option<Self> {
        self.in_memory_rollback_snapshot()
    }

    /// Re-runs state-delta recovery after repeating the last scheduler
    /// transaction, for adversarial transaction-atomicity tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn recover_with_repeated_scheduler_tick_for_test(
        &self,
    ) -> Result<(), TrustedRuntimeWalError> {
        let mut report = self.store.recover_read_only()?;
        let repeated = report
            .transactions
            .iter()
            .rev()
            .find(|transaction| {
                transaction.commit.transaction_kind == WalTransactionKind::SchedulerTick
            })
            .cloned()
            .ok_or_else(missing_trusted_runtime_record)?;
        report.transactions.push(repeated);
        recover_runtime_state_delta_material(&report).map(|_| ())
    }

    /// Recovers submission and receipt indexes from committed WAL transactions
    /// without scheduler callbacks.
    pub fn recover_read_only(&self) -> Result<TrustedRuntimeWalRecovery, TrustedRuntimeWalError> {
        // After a storage failure the log may hold records that are readable
        // and not durable. This adapter does not report them as recovered.
        if self.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        #[cfg(any(test, feature = "host_test"))]
        self.recover_read_only_call_count
            .set(self.recover_read_only_call_count.get() + 1);
        #[cfg(any(test, feature = "host_test"))]
        if self.fail_next_read_only_recovery.take() {
            return Err(WalStoreError::Io("injected read failure".to_owned()).into());
        }
        let report = self.read_log()?;
        slot_tick::Slots::recover(&report)?;
        let bounded_read_grants =
            observed_context::Contexts::from_recovery(&report)?.bounded_read_grants();
        let echo_operation_action_positions = recover_echo_operation_action_positions(&report)?;
        let (action_attempts, scheduler_commit_positions) = recover_action_attempts(&report)?;
        let submission_positions = recover_submission_positions(&report)?;
        let admission_refusals = recover_admission_refusals(&report, &submission_positions)?;
        let submissions = recover_submission_index(&report).map_err(WalRecoveryError::from)?;
        let receipts = recover_receipt_index(&report).map_err(WalRecoveryError::from)?;
        let (causal_anchor_history, causal_history_frontiers) =
            recover_witnessed_causal_anchor_history(&report)?;
        let (witnessed_submissions, missing_submission_envelopes) =
            recover_witnessed_submission_material(&report, &submissions)?;
        let runtime_state = recover_runtime_state_delta_material(&report)?;
        let operation_material =
            recover_echo_operation_material(&report, &runtime_state.provenance_entries)?;
        let provenance_entries = runtime_state.provenance_entries;
        let receipt_correlations = runtime_state.receipt_correlations;
        let echo_operation_action_outcomes = runtime_state.echo_operation_action_outcomes;
        let echo_operation_action_decisions = runtime_state.echo_operation_action_decisions;
        let echo_operation_action_installation_order =
            runtime_state.echo_operation_action_installation_order;
        let missing_runtime_state_deltas = runtime_state.missing_runtime_state_deltas;
        let installed_echo_operations = operation_material.installations;
        let installation_positions = operation_material.installation_positions;
        let echo_operation_receipts = operation_material.receipts;
        validate_recovered_causal_parent_evidence(&witnessed_submissions, &receipt_correlations)?;
        validate_recovered_echo_operation_action_outcomes(
            &witnessed_submissions,
            &receipt_correlations,
            &provenance_entries,
            &installed_echo_operations,
            &echo_operation_action_outcomes,
            &echo_operation_action_decisions,
            &echo_operation_action_installation_order,
            RecordedGrantIndex {
                grants: &bounded_read_grants,
                positions: &echo_operation_action_positions,
            },
        )?;
        let certificate = runtime_wal_recovery_certificate(
            &report,
            &RecoveredRuntimeWalIndexEvidence {
                submissions: &submissions,
                receipts: &receipts,
                witnessed_submissions: &witnessed_submissions,
                missing_submission_envelopes: &missing_submission_envelopes,
                provenance_entries: &provenance_entries,
                missing_runtime_state_deltas: &missing_runtime_state_deltas,
                causal_anchor_history: &causal_anchor_history,
                installed_echo_operations: &installed_echo_operations,
                echo_operation_receipts: &echo_operation_receipts,
                echo_operation_action_outcomes: &echo_operation_action_outcomes,
            },
        )?;
        Ok(TrustedRuntimeWalRecovery {
            certificate,
            submissions,
            receipts,
            witnessed_submissions,
            missing_submission_envelopes,
            provenance_entries,
            missing_runtime_state_deltas,
            receipt_correlations,
            causal_anchor_history,
            installed_echo_operations,
            echo_operation_receipts,
            echo_operation_action_outcomes,
            echo_operation_action_decisions,
            echo_operation_action_installation_order,
            causal_history_frontiers,
            bounded_read_grants,
            echo_operation_action_positions,
            action_attempts,
            admission_refusals,
            submission_positions,
            installation_positions,
            scheduler_commit_positions,
        })
    }

    /// Reads the committed log, and refuses one that is not this host's.
    fn read_log(&self) -> Result<RecoveryScanReport, TrustedRuntimeWalError> {
        let report = self.store.recover_read_only()?;
        self.ensure_holds_known_end(&report)?;
        Ok(report)
    }

    /// Refuses a filesystem log without the last commit this host knows: the
    /// one it found when it opened the log, appended, or read again after a
    /// failed write. The log only grows, so without that commit it was moved,
    /// cut or replaced, and an absence in it shows nothing.
    ///
    /// A host that knows no commit relies on the store, which refuses a log
    /// without its segment. An in-memory log is rewound on purpose.
    fn ensure_holds_known_end(
        &self,
        report: &RecoveryScanReport,
    ) -> Result<(), TrustedRuntimeWalError> {
        let known = self.previous_committed_transaction_digest;
        let genesis = TrustedRuntimeWalCursor::genesis().previous_committed_transaction_digest;
        let holds_it = || {
            let mut commits = report.transactions.iter().rev();
            commits.any(|transaction| transaction.commit.commit_digest == known)
        };
        if !self.uses_filesystem_store() || known == genesis || holds_it() {
            Ok(())
        } else {
            Err(TrustedRuntimeWalError::KnownEndMissing)
        }
    }

    /// Fails the next full read-only WAL recovery, as a log that can be read
    /// once and not a second time.
    #[cfg(any(test, feature = "host_test"))]
    pub fn fail_next_read_only_recovery_for_test(&self) {
        self.fail_next_read_only_recovery.set(true);
    }

    /// Resets test instrumentation for full read-only WAL recovery.
    #[cfg(any(test, feature = "host_test"))]
    pub fn reset_recover_read_only_call_count_for_test(&self) {
        self.recover_read_only_call_count.set(0);
    }

    /// Returns the number of full read-only WAL recoveries since the last
    /// instrumentation reset.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn recover_read_only_call_count_for_test(&self) -> usize {
        self.recover_read_only_call_count.get()
    }

    /// Recovers the causal segment catalog from committed WAL transactions.
    pub fn recover_evidence_catalog_read_only(
        &self,
    ) -> Result<crate::evidence::CausalSegmentCatalog, TrustedRuntimeWalError> {
        if self.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        let report = self.read_log()?;
        crate::evidence::CausalSegmentCatalog::from_recovery_scan(&report)
            .map_err(TrustedRuntimeWalError::EvidenceCatalog)
    }

    /// Returns the live evidence catalog if it exists.
    #[must_use]
    pub fn evidence_catalog(&self) -> Option<&crate::evidence::CausalSegmentCatalog> {
        self.evidence_catalog.as_ref()
    }

    /// Returns the current posture of the live evidence catalog cache.
    #[must_use]
    pub fn evidence_catalog_posture(&self) -> &EvidenceCatalogPosture {
        &self.evidence_catalog_posture
    }

    /// Returns the number of committed submission-intake transactions.
    #[must_use]
    ///
    /// An admission refusal is a `SubmissionIntake` transaction too, and is
    /// not counted.
    pub fn submission_acceptance_count(&self) -> usize {
        self.store.recover_read_only().map_or(0, |report| {
            report
                .transactions
                .iter()
                .filter(|transaction| {
                    transaction.commit.transaction_kind == WalTransactionKind::SubmissionIntake
                        && !is_admission_refusal_transaction(transaction)
                })
                .count()
        })
    }

    /// Returns the number of committed scheduler-tick transactions.
    #[must_use]
    pub fn scheduler_tick_count(&self) -> usize {
        self.store
            .read_commits()
            .into_iter()
            .filter(|commit| commit.transaction_kind == WalTransactionKind::SchedulerTick)
            .count()
    }

    fn current_causal_anchor_basis(&self) -> CausalFrontierRef {
        CausalFrontierRef::from_digest(self.causal_history_frontier_digest)
    }

    fn causal_anchor_by_id(
        &self,
        anchor_id: &CausalAnchorId,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeWalError> {
        Ok(self
            .recover_read_only()?
            .causal_anchor_by_id(anchor_id)
            .cloned())
    }

    fn causal_anchor_by_id_at_basis(
        &self,
        anchor_id: &CausalAnchorId,
        basis: &CausalFrontierRef,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeWalError> {
        Ok(self
            .recover_read_only()?
            .causal_anchor_by_id_at_basis(anchor_id, basis)?
            .cloned())
    }

    fn causal_anchor_by_claim(
        &self,
        claim_digest: &Hash,
        support_policy_digest: Option<&Hash>,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeWalError> {
        self.causal_anchor_claim_projection
            .find(claim_digest, support_policy_digest)
    }

    fn has_submission_acceptance(
        &self,
        submission_id: Hash,
        canonical_envelope_digest: Hash,
    ) -> bool {
        self.durable_submission_acceptances.get(&submission_id) == Some(&canonical_envelope_digest)
    }

    fn uses_filesystem_store(&self) -> bool {
        self.store.is_filesystem()
    }

    /// Returns `true` when an acceptance for this submission is in the log,
    /// whether or not its commit record has been synced. Use this only to
    /// avoid appending the same acceptance twice.
    fn has_recorded_submission_acceptance(
        &self,
        submission_id: Hash,
        canonical_envelope_digest: Hash,
    ) -> bool {
        self.has_submission_acceptance(submission_id, canonical_envelope_digest)
            || self.unsynced_submission_acceptances.get(&submission_id)
                == Some(&canonical_envelope_digest)
    }

    /// Makes every transaction appended with [`CommitSync::Deferred`] durable
    /// with one storage sync, and only then counts its acceptances as durable.
    fn sync_deferred_commits(&mut self) -> Result<(), TrustedRuntimeWalError> {
        if self.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        if let TrustedRuntimeWalStore::Filesystem(store) = &mut self.store {
            if let Err(error) = store.sync_deferred_commits() {
                self.fail_storage();
                return Err(error.into());
            }
        }
        self.promote_synced_submission_acceptances();
        Ok(())
    }

    /// Records that storage failed while commit syncs were deferred.
    ///
    /// No unsynced acceptance can become durable after this, and the adapter
    /// does not reconcile itself from the log: a record that is readable is
    /// not thereby durable.
    fn fail_storage(&mut self) {
        self.storage_failed = true;
        self.unsynced_submission_acceptances.clear();
        // The live catalog may describe records that are not durable. It is
        // dropped, and the posture names the last commit known to be synced.
        self.evidence_catalog = None;
        self.evidence_catalog_posture = EvidenceCatalogPosture::NeedsRebuild {
            reason: *blake3::hash(b"storage_failed").as_bytes(),
            last_good_commit: self.last_synced_commit_digest,
        };
    }

    /// Whether the log can hold what this host does not know to be durable.
    /// Some writes do not ask the log after a failure, so the store can be the
    /// only one to know that a sync failed.
    fn storage_failed(&self) -> bool {
        self.storage_failed || self.store.commit_sync_failed()
    }

    /// Rebuilds the writer cursor after an append that was refused before it
    /// reached storage. Unsynced acceptances stay unsynced.
    fn restore_cursor_after_refused_append(&mut self) -> Result<(), TrustedRuntimeWalError> {
        self.refresh_cursor_from_store_for_writer()
    }

    /// Records that a successful sync covers every record appended so far.
    fn promote_synced_submission_acceptances(&mut self) {
        let synced = std::mem::take(&mut self.unsynced_submission_acceptances);
        self.durable_submission_acceptances.extend(synced);
        self.last_synced_commit_digest = self.previous_committed_transaction_digest;
    }

    /// Returns the recovery scans and decoded frames of the filesystem store
    /// behind this adapter, or `None` for an in-memory store. Diagnostic only.
    #[must_use]
    pub fn filesystem_recovery_work(&self) -> Option<crate::causal_wal::FilesystemRecoveryWork> {
        match &self.store {
            TrustedRuntimeWalStore::Filesystem(store) => Some(store.recovery_work()),
            TrustedRuntimeWalStore::InMemory(_) => None,
        }
    }

    /// Returns how many storage syncs have made commit records durable, when
    /// the adapter is backed by the filesystem store.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn filesystem_commit_sync_count_for_test(&self) -> Option<u64> {
        match &self.store {
            TrustedRuntimeWalStore::Filesystem(store) => Some(store.commit_sync_count_for_test()),
            TrustedRuntimeWalStore::InMemory(_) => None,
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    fn replace_filesystem_fault_plan_for_test(
        &mut self,
        fault_plan: FilesystemWalFaultPlan,
    ) -> Result<(), TrustedRuntimeWalError> {
        self.store
            .replace_filesystem_fault_plan_for_test(fault_plan)?;
        Ok(())
    }

    fn refresh_cursor_from_store_for_writer(&mut self) -> Result<(), TrustedRuntimeWalError> {
        // After a failed storage sync a readable record is not a durable one,
        // so the live adapter must not reconcile itself from the log. Only
        // reopening the WAL recovers. The store knows when a commit record
        // was written and its sync failed; that is the case in which the log
        // would show the record as committed.
        if self.storage_failed() {
            self.fail_storage();
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        self.operation_context_index = None;
        let report = self.store.recover_for_writer()?;
        self.ensure_holds_known_end(&report)?;
        let contexts = observed_context::Contexts::from_recovery(&report)?;
        let cursor = TrustedRuntimeWalCursor::from_recovery(&report)?;
        let durable_submission_acceptances = recover_submission_index(&report)
            .map_err(WalRecoveryError::from)?
            .entries()
            .map(|(submission_id, entry)| {
                (*submission_id, entry.acceptance.canonical_envelope_digest)
            })
            .collect();
        match crate::evidence::CausalSegmentCatalog::from_recovery_scan(&report) {
            Ok(catalog) => {
                self.evidence_catalog = Some(catalog);
                self.evidence_catalog_posture = EvidenceCatalogPosture::Fresh;
            }
            Err(_) => {
                self.evidence_catalog_posture = EvidenceCatalogPosture::NeedsRebuild {
                    reason: *blake3::hash(b"catalog_recovery_rebuild_error").as_bytes(),
                    last_good_commit: self.previous_committed_transaction_digest,
                };
            }
        }
        self.next_lsn = cursor.next_lsn;
        self.previous_frame_digest = cursor.previous_frame_digest;
        self.previous_committed_transaction_digest = cursor.previous_committed_transaction_digest;
        self.submission_frontier_digest = cursor.submission_frontier_digest;
        self.receipt_frontier_digest = cursor.receipt_frontier_digest;
        self.runtime_state_frontier_digest = cursor.runtime_state_frontier_digest;
        self.executable_operation_catalog_frontier_digest =
            cursor.executable_operation_catalog_frontier_digest;
        self.executable_operation_receipt_frontier_digest =
            cursor.executable_operation_receipt_frontier_digest;
        self.action_attempt_frontier_digest = cursor.action_attempt_frontier_digest;
        self.causal_anchor_frontier_digest = cursor.causal_anchor_frontier_digest;
        self.causal_history_frontier_digest = cursor.causal_history_frontier_digest;
        self.causal_anchor_claim_projection = cursor.causal_anchor_claim_projection;
        self.durable_submission_acceptances = durable_submission_acceptances;
        // The log is read as written, not as synced. An acceptance whose sync
        // is still owed stays unsynced however readable its record is.
        for submission_id in self.unsynced_submission_acceptances.keys() {
            self.durable_submission_acceptances.remove(submission_id);
        }
        self.operation_context_index = Some((self.previous_committed_transaction_digest, contexts));
        Ok(())
    }

    /// Reads the filesystem log again after a failed write. If that fails too,
    /// or finds a log without the last commit this host knows, nobody knows
    /// whether the record is there, and the storage counts as failed.
    fn reread_after_failed_write(&mut self) -> Result<(), TrustedRuntimeWalError> {
        let read = self.refresh_cursor_from_store_for_writer();
        if read.is_err() {
            self.fail_storage();
        }
        read
    }

    /// [`Self::reread_after_failed_write`], with what the log holds then.
    fn recovery_after_failed_write(
        &mut self,
    ) -> Result<TrustedRuntimeWalRecovery, TrustedRuntimeWalError> {
        self.reread_after_failed_write()?;
        let recovery = self.recover_read_only();
        if recovery.is_err() {
            self.fail_storage();
        }
        recovery
    }

    /// Whether the acceptance is in the log after an append of it failed. An
    /// in-memory log does not take a record whose append failed.
    fn recover_filesystem_submission_acceptance_after_error(
        &mut self,
        submission_id: Hash,
        canonical_envelope_digest: Hash,
    ) -> StorageObservation<()> {
        if !self.uses_filesystem_store() {
            return StorageObservation::Absent;
        }
        match self.reread_after_failed_write() {
            Err(error) => {
                StorageObservation::Indeterminate(unfinished_work::not_established(&error))
            }
            Ok(()) if self.has_submission_acceptance(submission_id, canonical_envelope_digest) => {
                StorageObservation::Present(())
            }
            Ok(()) => StorageObservation::Absent,
        }
    }

    /// Whether the Tick is in the log after an append of it failed. The caller
    /// rewinds an in-memory log.
    fn recover_filesystem_tick_commit_after_error(
        &mut self,
        correlation: &ReceiptCorrelationRecord,
    ) -> StorageObservation<()> {
        if !self.uses_filesystem_store() {
            return StorageObservation::Absent;
        }
        let recovery = match self.recovery_after_failed_write() {
            Ok(recovery) => recovery,
            Err(error) => {
                return StorageObservation::Indeterminate(unfinished_work::not_established(&error))
            }
        };
        let recorded = recovery
            .receipts
            .receipt_by_submission
            .get(&correlation.submission_id);
        if recorded == Some(&correlation.causal_receipt_ref) {
            StorageObservation::Present(())
        } else {
            StorageObservation::Absent
        }
    }

    /// Writes one attempt transaction (ruling C016 N1 rule 1).
    fn record_action_attempt(
        &mut self,
        payload: &[u8],
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let after = action_attempt_frontier_digest(self.action_attempt_frontier_digest, payload);
        let transaction = crate::causal_wal::build_action_attempt_transaction(
            self.builder(
                WalTransactionKind::SchedulerTick,
                WalAppendAuthority::TrustedScheduler,
                WalTransactionId::from_hash(action_attempt_transaction_digest(
                    self.action_attempt_frontier_digest,
                    payload,
                )),
            ),
            payload.to_vec(),
            AffectedFrontier {
                kind: AffectedFrontierKind::ActionAttemptIndex,
                before_digest: self.action_attempt_frontier_digest,
                after_digest: after,
            },
        )?;
        let commit = self.append_transaction(transaction)?;
        self.action_attempt_frontier_digest = after;
        Ok(commit)
    }

    /// Writes one admission refusal transaction (ruling C016 N2 rule 8): a
    /// `SubmissionIntake` whose only frame is the tag 10 record.
    fn record_admission_refusal(
        &mut self,
        payload: &[u8],
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let after = admission_refusal_frontier_digest(self.submission_frontier_digest, payload);
        let transaction = crate::causal_wal::build_action_admission_refusal_transaction(
            self.builder(
                WalTransactionKind::SubmissionIntake,
                WalAppendAuthority::SubmissionIntake,
                WalTransactionId::from_hash(admission_refusal_transaction_digest(
                    self.submission_frontier_digest,
                    payload,
                )),
            ),
            payload.to_vec(),
            AffectedFrontier {
                kind: AffectedFrontierKind::SubmissionQueue,
                before_digest: self.submission_frontier_digest,
                after_digest: after,
            },
        )?;
        let commit = self.append_transaction(transaction)?;
        self.submission_frontier_digest = after;
        Ok(commit)
    }

    /// After an uncertain write, whether the refusal payload the live writer
    /// tried to append is durable: the recovered payload must equal it byte
    /// for byte (C007 "Publishing an admission refusal", item 3).
    fn recover_filesystem_admission_refusal_after_error(&mut self, payload: &[u8]) -> bool {
        if !self.uses_filesystem_store() {
            return false;
        }
        let Ok(recovery) = self.recovery_after_failed_write() else {
            return false;
        };
        recovery
            .admission_refusals
            .iter()
            .any(|refusal| refusal.payload == payload)
    }

    /// After an uncertain write, whether the attempt payload the live writer
    /// tried to append is durable: the recovered payload must equal it byte
    /// for byte (ruling C016 N1 rule 8).
    fn recover_filesystem_attempt_after_error(&mut self, payload: &[u8]) -> bool {
        if !self.uses_filesystem_store() {
            return false;
        }
        let Ok(recovery) = self.recovery_after_failed_write() else {
            return false;
        };
        recovery
            .action_attempts
            .iter()
            .any(|attempt| attempt.payload == payload)
    }

    fn recover_filesystem_causal_anchor_after_error(
        &mut self,
        claim_digest: &Hash,
        support_policy_digest: &Hash,
    ) -> Option<RecoveredCausalAnchorAdmission> {
        if !self.uses_filesystem_store() {
            return None;
        }
        if self.reread_after_failed_write().is_err() {
            return None;
        }
        self.causal_anchor_by_claim(claim_digest, Some(support_policy_digest))
            .ok()
            .flatten()
    }

    fn recover_filesystem_executable_operation_installation_after_error(
        &mut self,
        expected: &InstalledEchoOperation,
    ) -> bool {
        if !self.uses_filesystem_store() {
            return false;
        }
        self.recovery_after_failed_write().is_ok_and(|recovery| {
            recovery
                .installed_echo_operations
                .iter()
                .any(|installed| installed == expected)
        })
    }

    fn recover_filesystem_executable_operation_tick_after_error(
        &mut self,
        receipt_digest: Hash,
    ) -> bool {
        if !self.uses_filesystem_store() {
            return false;
        }
        self.recovery_after_failed_write().is_ok_and(|recovery| {
            recovery
                .echo_operation_receipts
                .iter()
                .any(|receipt| receipt.digest() == receipt_digest)
        })
    }

    fn record_submission_acceptance(
        &mut self,
        envelope: &IngressEnvelope,
        handle: IntentSubmissionHandle,
        sync: CommitSync,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let record = SubmissionAcceptanceRecord {
            submission_id: handle.submission_id,
            canonical_envelope_digest: envelope.ingress_id(),
            idempotency_key_digest: None,
            acceptance_evidence_digest: acceptance_evidence_digest(handle),
        };
        let next_submission_frontier =
            submission_frontier_digest(self.submission_frontier_digest, record);
        let transaction = build_submission_acceptance_with_material_transaction(
            self.builder(
                WalTransactionKind::SubmissionIntake,
                WalAppendAuthority::SubmissionIntake,
                WalTransactionId::from_hash(submission_transaction_digest(handle, record)),
            ),
            record,
            submission_envelope_record(envelope, handle),
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::SubmissionQueue,
                before_digest: self.submission_frontier_digest,
                after_digest: next_submission_frontier,
            }],
        )?;
        let commit = self.append_transaction_with(transaction, sync)?;
        self.submission_frontier_digest = next_submission_frontier;
        match sync {
            CommitSync::Now => {
                self.durable_submission_acceptances
                    .insert(record.submission_id, record.canonical_envelope_digest);
            }
            CommitSync::Deferred => {
                self.unsynced_submission_acceptances
                    .insert(record.submission_id, record.canonical_envelope_digest);
            }
        }
        Ok(commit)
    }

    fn record_tick_receipt(
        &mut self,
        correlation: &ReceiptCorrelationRecord,
        decision: WalTickDecision,
        state_delta: &WalRuntimeStateDeltaRecord,
        state_delta_digest: Hash,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let receipt = TickReceiptRecord {
            receipt_ref: correlation.causal_receipt_ref,
            decision,
        };
        let wal_correlation = WalReceiptCorrelationRecord {
            receipt_ref: correlation.causal_receipt_ref,
            causal_parent_receipts: correlation.causal_parent_receipts.clone(),
        };
        let next_receipt_frontier =
            receipt_frontier_digest(self.receipt_frontier_digest, receipt, &wal_correlation);
        let next_runtime_frontier = runtime_state_frontier_digest(
            self.runtime_state_frontier_digest,
            correlation,
            state_delta_digest,
        );
        let transaction = build_replayable_tick_transaction(
            self.builder(
                WalTransactionKind::SchedulerTick,
                WalAppendAuthority::TrustedScheduler,
                WalTransactionId::from_hash(tick_transaction_digest(
                    correlation,
                    decision,
                    state_delta_digest,
                )),
            ),
            receipt,
            wal_correlation,
            state_delta.to_payload_bytes()?,
            vec![
                AffectedFrontier {
                    kind: AffectedFrontierKind::ReceiptIndex,
                    before_digest: self.receipt_frontier_digest,
                    after_digest: next_receipt_frontier,
                },
                AffectedFrontier {
                    kind: AffectedFrontierKind::RuntimeState,
                    before_digest: self.runtime_state_frontier_digest,
                    after_digest: next_runtime_frontier,
                },
            ],
        )?;
        let commit = self.append_transaction(transaction)?;
        self.receipt_frontier_digest = next_receipt_frontier;
        self.runtime_state_frontier_digest = next_runtime_frontier;
        Ok(commit)
    }

    fn record_tick_receipt_batch(
        &mut self,
        correlations: &[(ReceiptCorrelationRecord, WalTickDecision)],
        action_outcomes_by_submission: &BTreeMap<Hash, &EchoOperationActionOutcomeV1>,
        state_delta: &WalRuntimeStateDeltaRecord,
        state_delta_digest: Hash,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let mut correlations = correlations.to_vec();
        correlations.sort_by_key(|(correlation, _)| correlation.ingress_id);
        let Some((first_correlation, _)) = correlations.first() else {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        };
        if correlations
            .windows(2)
            .any(|pair| pair[0].0.ingress_id == pair[1].0.ingress_id)
        {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        let same_tick = correlations.iter().all(|(correlation, _)| {
            correlation.head_key == first_correlation.head_key
                && correlation.commit_global_tick == first_correlation.commit_global_tick
                && correlation.worldline_tick_after == first_correlation.worldline_tick_after
                && correlation.tick_receipt_digest == first_correlation.tick_receipt_digest
                && correlation.commit_hash == first_correlation.commit_hash
        });
        if !same_tick {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        let first_has_action_outcome =
            action_outcomes_by_submission.contains_key(&first_correlation.submission_id);
        if correlations.iter().any(|(correlation, _)| {
            action_outcomes_by_submission.contains_key(&correlation.submission_id)
                != first_has_action_outcome
        }) {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }

        let mut next_receipt_frontier = self.receipt_frontier_digest;
        let mut records = Vec::with_capacity(correlations.len());
        for (member_index, (correlation, decision)) in correlations.iter().enumerate() {
            let receipt = TickReceiptRecord {
                receipt_ref: correlation.causal_receipt_ref,
                decision: *decision,
            };
            let wal_correlation = WalReceiptCorrelationRecord {
                receipt_ref: correlation.causal_receipt_ref,
                causal_parent_receipts: correlation.causal_parent_receipts.clone(),
            };
            next_receipt_frontier =
                receipt_frontier_digest(next_receipt_frontier, receipt, &wal_correlation);
            let action_outcome = action_outcomes_by_submission
                .get(&correlation.submission_id)
                .map(|outcome| {
                    if wal_tick_decision_for_action_outcome(outcome) != *decision {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                    // The members are in canonical ingress order, the order
                    // settlement decided them in (C016 N2 rule 3).
                    retain_action_outcome_v1(
                        correlation.submission_id,
                        correlation.ingress_id,
                        outcome,
                        u32::try_from(member_index).ok(),
                    )
                    .map_err(TrustedRuntimeWalError::from)
                })
                .transpose()?;
            records.push((receipt, wal_correlation, action_outcome));
        }
        let next_runtime_frontier = runtime_state_frontier_digest(
            self.runtime_state_frontier_digest,
            first_correlation,
            state_delta_digest,
        );
        let transaction = build_replayable_tick_batch_transaction(
            self.builder(
                WalTransactionKind::SchedulerTick,
                WalAppendAuthority::TrustedScheduler,
                WalTransactionId::from_hash(tick_batch_transaction_digest(
                    &correlations,
                    state_delta_digest,
                )),
            ),
            records,
            state_delta.to_payload_bytes()?,
            vec![
                AffectedFrontier {
                    kind: AffectedFrontierKind::ReceiptIndex,
                    before_digest: self.receipt_frontier_digest,
                    after_digest: next_receipt_frontier,
                },
                AffectedFrontier {
                    kind: AffectedFrontierKind::RuntimeState,
                    before_digest: self.runtime_state_frontier_digest,
                    after_digest: next_runtime_frontier,
                },
            ],
        )?;
        let commit = self.append_transaction(transaction)?;
        self.receipt_frontier_digest = next_receipt_frontier;
        self.runtime_state_frontier_digest = next_runtime_frontier;
        Ok(commit)
    }

    fn record_executable_operation_installation(
        &mut self,
        retained_installation_bytes: &[u8],
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let installed = recover_operation_installation(retained_installation_bytes)?;
        let next_catalog_frontier = executable_operation_catalog_frontier_digest(
            self.executable_operation_catalog_frontier_digest,
            installed.package_identity(),
            retained_installation_bytes,
        );
        let transaction = build_executable_operation_installation_transaction(
            self.builder(
                WalTransactionKind::ExecutableOperationInstallation,
                WalAppendAuthority::RuntimeControl,
                WalTransactionId::from_hash(executable_operation_installation_transaction_digest(
                    self.executable_operation_catalog_frontier_digest,
                    installed.package_identity(),
                    retained_installation_bytes,
                )),
            ),
            retained_installation_bytes.to_vec(),
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::ExecutableOperationCatalog,
                before_digest: self.executable_operation_catalog_frontier_digest,
                after_digest: next_catalog_frontier,
            }],
        )?;
        let commit = self.append_transaction(transaction)?;
        self.executable_operation_catalog_frontier_digest = next_catalog_frontier;
        Ok(commit)
    }

    fn record_executable_operation_tick(
        &mut self,
        receipt: &EchoOperationReceiptV1,
        retained_execution_bytes: Vec<u8>,
        state_delta: &WalRuntimeStateDeltaRecord,
        state_delta_digest: Hash,
        installed: &InstalledEchoOperation,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        let retained_receipt = recover_committed_execution_receipt_v1(&retained_execution_bytes)?;
        if &retained_receipt != receipt || state_delta.digest()? != state_delta_digest {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "live operation material disagrees with retained bytes",
            });
        }
        validate_receipt_installation_v1(receipt, installed)?;
        validate_operation_receipt_state_delta(receipt, state_delta, installed)?;
        let next_receipt_frontier = executable_operation_receipt_frontier_digest(
            self.executable_operation_receipt_frontier_digest,
            receipt.digest(),
        );
        let entry = state_delta.provenance_entry();
        let worldline_tick_after = entry
            .worldline_tick
            .checked_add(1)
            .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?;
        let next_runtime_frontier = runtime_state_frontier_digest_from_fields(
            self.runtime_state_frontier_digest,
            entry.expected.commit_hash,
            state_delta_digest,
            entry.commit_global_tick,
            worldline_tick_after,
        );
        let transaction = build_executable_operation_tick_transaction(
            self.builder(
                WalTransactionKind::ExecutableOperationTick,
                WalAppendAuthority::ExecutionKernel,
                WalTransactionId::from_hash(executable_operation_tick_transaction_digest(
                    self.executable_operation_receipt_frontier_digest,
                    self.runtime_state_frontier_digest,
                    receipt.digest(),
                    state_delta_digest,
                )),
            ),
            retained_execution_bytes,
            state_delta.to_payload_bytes()?,
            vec![
                AffectedFrontier {
                    kind: AffectedFrontierKind::ExecutableOperationReceiptIndex,
                    before_digest: self.executable_operation_receipt_frontier_digest,
                    after_digest: next_receipt_frontier,
                },
                AffectedFrontier {
                    kind: AffectedFrontierKind::RuntimeState,
                    before_digest: self.runtime_state_frontier_digest,
                    after_digest: next_runtime_frontier,
                },
            ],
        )?;
        let commit = self.append_transaction(transaction)?;
        self.executable_operation_receipt_frontier_digest = next_receipt_frontier;
        self.runtime_state_frontier_digest = next_runtime_frontier;
        Ok(commit)
    }

    fn record_causal_anchor_admission(
        &mut self,
        claim: CausalAnchorClaim,
        support_policy_digest: Hash,
    ) -> Result<RecoveredCausalAnchorAdmission, TrustedRuntimeWalError> {
        let transaction_id = WalTransactionId::from_hash(causal_anchor_transaction_digest(
            self.causal_anchor_frontier_digest,
            claim.claim_digest(),
            &support_policy_digest,
        ));
        let (fact, receipt) = prepare_causal_anchor_admission(
            claim.clone(),
            support_policy_digest,
            self.writer_epoch.as_hash(),
            transaction_id.as_hash(),
            self.next_lsn.as_u64(),
        );
        let next_causal_anchor_frontier = causal_anchor_frontier_digest_from_evidence(
            self.causal_anchor_frontier_digest,
            &fact,
            &receipt,
        );
        let transaction = build_causal_anchor_admission_transaction(
            self.causal_anchor_builder(transaction_id),
            claim,
            support_policy_digest,
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::CausalAnchorIndex,
                before_digest: self.causal_anchor_frontier_digest,
                after_digest: next_causal_anchor_frontier,
            }],
        )?;
        let commit = self.append_transaction(transaction)?;
        self.causal_anchor_frontier_digest = next_causal_anchor_frontier;
        let admission = RecoveredCausalAnchorAdmission::from_committed_wal_evidence(
            fact,
            receipt,
            commit.transaction_id,
            commit.last_lsn,
            commit.commit_digest,
        );
        self.causal_anchor_claim_projection
            .insert(admission.clone());
        Ok(admission)
    }

    fn append_transaction(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        self.append_transaction_with(transaction, CommitSync::Now)
    }

    fn append_transaction_with(
        &mut self,
        transaction: WalCommittedTransaction,
        sync: CommitSync,
    ) -> Result<WalTransactionCommit, TrustedRuntimeWalError> {
        if self.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        let next_causal_history_frontier = logical_causal_history_frontier_digest(
            self.causal_history_frontier_digest,
            transaction.commit.transaction_kind,
            &transaction.frames,
        );
        let last_frame_digest = transaction.frames.last().map_or(
            self.previous_frame_digest,
            crate::causal_wal::WalFrame::digest,
        );
        let next_lsn = transaction
            .commit
            .last_lsn
            .checked_next()
            .ok_or(WalBuildError::LsnOverflow)?;
        let last_good_commit = self.previous_committed_transaction_digest;
        let commit = transaction.commit.clone();
        let frames = transaction.frames.clone();
        // Take the candidate out of circulation before storage can fail. Apply
        // only the new records, then publish it after durable acknowledgement.
        // A transaction built from an uncertain cursor never reaches storage.
        let (prefix, mut contexts) = self
            .operation_context_index
            .take()
            .ok_or(TrustedRuntimeWalError::UncertainWriterPrefix)?;
        if prefix != self.previous_committed_transaction_digest {
            return Err(TrustedRuntimeWalError::UncertainWriterPrefix);
        }
        #[cfg(any(test, feature = "host_test"))]
        match self.refuse_append_before_storage_after {
            Some(0) => {
                self.refuse_append_before_storage_after = None;
                return Err(TrustedRuntimeWalError::UncertainWriterPrefix);
            }
            Some(remaining) => self.refuse_append_before_storage_after = Some(remaining - 1),
            None => {}
        }
        contexts.apply_frames(&frames)?;
        match sync {
            CommitSync::Now => self.store.append_transaction(transaction)?,
            CommitSync::Deferred => self
                .store
                .append_transaction_deferring_commit_sync(transaction)?,
        }
        self.operation_context_index = Some((commit.commit_digest, contexts));
        self.next_lsn = next_lsn;
        self.previous_frame_digest = last_frame_digest;
        self.previous_committed_transaction_digest = commit.commit_digest;
        self.causal_history_frontier_digest = next_causal_history_frontier;
        if matches!(sync, CommitSync::Now) {
            // A synced commit covers every earlier record in the segment.
            self.promote_synced_submission_acceptances();
        }
        self.try_update_evidence_catalog_after_commit(&commit, &frames, last_good_commit);
        Ok(commit)
    }

    fn try_update_evidence_catalog_after_commit(
        &mut self,
        commit: &WalTransactionCommit,
        frames: &[crate::causal_wal::WalFrame],
        last_good_commit: Hash,
    ) {
        use crate::evidence::CommittedWalObserver;
        #[cfg(any(test, feature = "host_test"))]
        if self.fail_next_evidence_catalog_update {
            self.fail_next_evidence_catalog_update = false;
            self.evidence_catalog_posture = EvidenceCatalogPosture::NeedsRebuild {
                reason: *blake3::hash(b"catalog_update_error").as_bytes(),
                last_good_commit,
            };
            return;
        }
        if let Some(catalog) = self.evidence_catalog.as_mut() {
            let view = crate::evidence::CommittedWalView { commit, frames };
            if catalog.observe_committed_wal(view).is_err() {
                self.evidence_catalog_posture = EvidenceCatalogPosture::NeedsRebuild {
                    reason: *blake3::hash(b"catalog_update_error").as_bytes(),
                    last_good_commit,
                };
            }
        }
    }

    fn builder(
        &self,
        kind: WalTransactionKind,
        authority: WalAppendAuthority,
        transaction_id: WalTransactionId,
    ) -> WalTransactionBuilder {
        WalTransactionBuilder::new(
            self.writer_epoch,
            self.segment_id,
            transaction_id,
            kind,
            authority,
            self.next_lsn,
            self.previous_frame_digest,
            self.previous_committed_transaction_digest,
            self.durability_mode,
            self.payload_codec_id,
            self.payload_schema_id,
            1,
            1,
            self.digest_domain,
        )
    }

    fn causal_anchor_builder(&self, transaction_id: WalTransactionId) -> WalTransactionBuilder {
        WalTransactionBuilder::new_causal_anchor_admission(
            self.writer_epoch,
            self.segment_id,
            transaction_id,
            self.next_lsn,
            self.previous_frame_digest,
            self.previous_committed_transaction_digest,
            self.durability_mode,
            self.payload_codec_id,
            self.payload_schema_id,
            1,
            1,
            self.digest_domain,
        )
    }
}

#[derive(Debug)]
enum TrustedRuntimeWalStore {
    InMemory(InMemoryWalStore),
    Filesystem(FilesystemWalStore),
}

impl TrustedRuntimeWalStore {
    fn open(config: TrustedRuntimeWalStoreConfig) -> Result<Self, TrustedRuntimeWalError> {
        match config {
            TrustedRuntimeWalStoreConfig::InMemory => Ok(Self::InMemory(InMemoryWalStore::new())),
            TrustedRuntimeWalStoreConfig::Filesystem {
                root,
                segment_id,
                #[cfg(any(test, feature = "host_test"))]
                fault_plan,
            } => {
                #[cfg(any(test, feature = "host_test"))]
                let store = match fault_plan {
                    Some(plan) => {
                        FilesystemWalStore::open_with_fault_plan_for_test(root, segment_id, plan)?
                    }
                    None => FilesystemWalStore::open(root, segment_id)?,
                };
                #[cfg(not(any(test, feature = "host_test")))]
                let store = FilesystemWalStore::open(root, segment_id)?;
                // Nothing is synced here. Syncing another writer's segments
                // changes what is durable in its log, so it waits for the
                // writer lease; see `acquire_writer_lease`.
                Ok(Self::Filesystem(store))
            }
        }
    }

    fn kind(&self) -> TrustedRuntimeWalStoreKind {
        match self {
            Self::InMemory(_) => TrustedRuntimeWalStoreKind::InMemory,
            Self::Filesystem(_) => TrustedRuntimeWalStoreKind::Filesystem,
        }
    }

    fn is_filesystem(&self) -> bool {
        matches!(self, Self::Filesystem(_))
    }

    fn durability_mode(&self) -> WalDurabilityMode {
        match self {
            Self::InMemory(_) => WalDurabilityMode::Buffered,
            Self::Filesystem(_) => WalDurabilityMode::StrictFilesystem,
        }
    }

    fn acquire_runtime_writer_epoch(
        &mut self,
        next_lsn: Lsn,
    ) -> Result<crate::causal_wal::WriterEpoch, WalStoreError> {
        match self {
            Self::InMemory(store) => store.acquire_writer_epoch(WriterEpochRequest {
                epoch_id: WriterEpochId::from_hash(trusted_runtime_wal_digest("writer-epoch")),
                storage_fencing_token: trusted_runtime_wal_digest("fencing-token"),
                process_identity: trusted_runtime_wal_digest("process"),
                host_identity: trusted_runtime_wal_digest("host"),
                started_at_lsn: next_lsn,
                previous_epoch_id: None,
                previous_epoch_final_commit_digest: None,
                lease_or_lock_evidence: trusted_runtime_wal_digest("lease"),
            }),
            Self::Filesystem(store) => store.acquire_fresh_writer_epoch(next_lsn),
        }
    }

    /// Whether a filesystem commit record was written and its sync failed.
    /// An in-memory store has no storage sync to fail.
    fn commit_sync_failed(&self) -> bool {
        match self {
            Self::InMemory(_) => false,
            Self::Filesystem(store) => store.commit_sync_failed(),
        }
    }

    /// Takes the writer lease of a filesystem store. An in-memory store has
    /// one owner and no lease.
    fn acquire_writer_lease(&mut self) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(_) => Ok(()),
            Self::Filesystem(store) => store.acquire_writer_lease(),
        }
    }

    fn recover_for_writer(&mut self) -> Result<RecoveryScanReport, WalRecoveryError> {
        match self {
            Self::InMemory(store) => recover_runtime_wal_store_read_only(store),
            Self::Filesystem(store) => store.held_writer_lease()?.recover_writable(),
        }
    }

    fn recover_read_only(&self) -> Result<RecoveryScanReport, WalRecoveryError> {
        match self {
            Self::InMemory(store) => recover_runtime_wal_store_read_only(store),
            Self::Filesystem(store) => store.recover(),
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    fn replace_filesystem_fault_plan_for_test(
        &mut self,
        fault_plan: FilesystemWalFaultPlan,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(_) => Err(WalStoreError::Io(
                "cannot inject filesystem WAL fault plan into in-memory store".to_owned(),
            )),
            Self::Filesystem(store) => {
                store.replace_fault_plan_for_test(fault_plan);
                Ok(())
            }
        }
    }

    fn append_transaction(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.append_transaction(transaction),
            Self::Filesystem(store) => store.append_transaction(transaction),
        }
    }

    /// Appends without syncing the commit record. The in-memory store has no
    /// sync, so it appends as usual.
    fn append_transaction_deferring_commit_sync(
        &mut self,
        transaction: WalCommittedTransaction,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.append_transaction(transaction),
            Self::Filesystem(store) => store.append_transaction_deferring_commit_sync(transaction),
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    fn append_uncommitted_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: crate::causal_wal::WalFrame,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.append_uncommitted_frame(epoch_id, frame),
            Self::Filesystem(store) => store.append_uncommitted_frame(epoch_id, frame),
        }
    }

    fn cloned_in_memory_store(&self) -> Option<InMemoryWalStore> {
        match self {
            Self::InMemory(store) => Some(store.clone()),
            Self::Filesystem(_) => None,
        }
    }
}

impl WalStorePort for TrustedRuntimeWalStore {
    fn acquire_writer_epoch(
        &mut self,
        request: WriterEpochRequest,
    ) -> Result<crate::causal_wal::WriterEpoch, WalStoreError> {
        match self {
            Self::InMemory(store) => store.acquire_writer_epoch(request),
            Self::Filesystem(store) => store.acquire_writer_epoch(request),
        }
    }

    fn append_frame(
        &mut self,
        epoch_id: WriterEpochId,
        frame: crate::causal_wal::WalFrame,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.append_frame(epoch_id, frame),
            Self::Filesystem(store) => store.append_frame(epoch_id, frame),
        }
    }

    fn flush_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.flush_commit(epoch_id, commit),
            Self::Filesystem(store) => store.flush_commit(epoch_id, commit),
        }
    }

    fn flush_external_action_commit(
        &mut self,
        epoch_id: WriterEpochId,
        commit: WalTransactionCommit,
        capability: ExternalActionCoordinatorCapability,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => {
                store.flush_external_action_commit(epoch_id, commit, capability)
            }
            Self::Filesystem(store) => {
                store.flush_external_action_commit(epoch_id, commit, capability)
            }
        }
    }

    fn read_frames(&self) -> Vec<crate::causal_wal::WalFrame> {
        match self {
            Self::InMemory(store) => store.read_frames(),
            Self::Filesystem(store) => store.read_frames(),
        }
    }

    fn read_commits(&self) -> Vec<WalTransactionCommit> {
        match self {
            Self::InMemory(store) => store.read_commits(),
            Self::Filesystem(store) => store.read_commits(),
        }
    }

    fn read_snapshot(&self) -> Result<WalStoreSnapshot, WalStoreError> {
        match self {
            Self::InMemory(store) => store.read_snapshot(),
            Self::Filesystem(store) => store.read_snapshot(),
        }
    }

    fn seal_segment(
        &mut self,
        epoch_id: WriterEpochId,
        segment_id: WalSegmentId,
    ) -> Result<crate::causal_wal::WalSegmentSeal, WalStoreError> {
        match self {
            Self::InMemory(store) => store.seal_segment(epoch_id, segment_id),
            Self::Filesystem(store) => store.seal_segment(epoch_id, segment_id),
        }
    }

    fn truncate_tail_after(&mut self, after_lsn: Lsn) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.truncate_tail_after(after_lsn),
            Self::Filesystem(store) => store.truncate_tail_after(after_lsn),
        }
    }

    fn publish_manifest(
        &mut self,
        epoch_id: WriterEpochId,
        manifest: crate::causal_wal::WalManifest,
    ) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.publish_manifest(epoch_id, manifest),
            Self::Filesystem(store) => store.publish_manifest(epoch_id, manifest),
        }
    }

    fn close_epoch(&mut self, epoch_id: WriterEpochId) -> Result<(), WalStoreError> {
        match self {
            Self::InMemory(store) => store.close_epoch(epoch_id),
            Self::Filesystem(store) => store.close_epoch(epoch_id),
        }
    }
}

#[derive(Clone, Debug)]
struct TrustedRuntimeWalCursor {
    has_committed_history: bool,
    next_lsn: Lsn,
    previous_frame_digest: Hash,
    previous_committed_transaction_digest: Hash,
    submission_frontier_digest: Hash,
    receipt_frontier_digest: Hash,
    runtime_state_frontier_digest: Hash,
    executable_operation_catalog_frontier_digest: Hash,
    executable_operation_receipt_frontier_digest: Hash,
    action_attempt_frontier_digest: Hash,
    causal_anchor_frontier_digest: Hash,
    causal_history_frontier_digest: Hash,
    causal_anchor_claim_projection: CausalAnchorClaimProjection,
}

struct RecoveredCausalAnchorTraversal {
    history: Vec<WitnessedCausalAnchorAdmission>,
    causal_history_frontiers: Vec<CausalFrontierRef>,
    causal_anchor_frontier_digest: Hash,
}

impl TrustedRuntimeWalCursor {
    fn genesis() -> Self {
        Self {
            has_committed_history: false,
            next_lsn: Lsn::from_raw(0),
            previous_frame_digest: trusted_runtime_wal_digest("previous-frame:genesis"),
            previous_committed_transaction_digest: trusted_runtime_wal_digest(
                "previous-commit:genesis",
            ),
            submission_frontier_digest: trusted_runtime_wal_digest("submission-frontier:genesis"),
            receipt_frontier_digest: trusted_runtime_wal_digest("receipt-frontier:genesis"),
            runtime_state_frontier_digest: trusted_runtime_wal_digest("runtime-frontier:genesis"),
            executable_operation_catalog_frontier_digest: trusted_runtime_wal_digest(
                "executable-operation-catalog-frontier:genesis",
            ),
            executable_operation_receipt_frontier_digest: trusted_runtime_wal_digest(
                "executable-operation-receipt-frontier:genesis",
            ),
            action_attempt_frontier_digest: trusted_runtime_wal_digest(
                "action-attempt-frontier:genesis",
            ),
            causal_anchor_frontier_digest: causal_anchor_genesis_frontier_digest(),
            causal_history_frontier_digest: causal_history_genesis_frontier_digest(),
            causal_anchor_claim_projection: CausalAnchorClaimProjection::default(),
        }
    }

    fn from_recovery(report: &RecoveryScanReport) -> Result<Self, TrustedRuntimeWalError> {
        let causal_anchor_traversal = traverse_recovered_causal_anchors(report)?;
        let mut cursor = Self::genesis();
        for (index, transaction) in report.transactions.iter().enumerate() {
            cursor.has_committed_history = true;
            cursor.causal_history_frontier_digest =
                causal_anchor_traversal.causal_history_frontiers[index + 1].frontier_digest;
            cursor.next_lsn = transaction
                .commit
                .last_lsn
                .checked_next()
                .ok_or(WalBuildError::LsnOverflow)?;
            cursor.previous_committed_transaction_digest = transaction.commit.commit_digest;
            if let Some(frame) = transaction.frames.last() {
                cursor.previous_frame_digest = frame.digest();
            }
            match transaction.commit.transaction_kind {
                WalTransactionKind::SubmissionIntake
                    if is_admission_refusal_transaction(transaction) =>
                {
                    let payload = &transaction.frames[0].payload.canonical_bytes;
                    let after = admission_refusal_frontier_digest(
                        cursor.submission_frontier_digest,
                        payload,
                    );
                    validate_echo_operation_frontier_root(
                        transaction,
                        &[AffectedFrontier {
                            kind: AffectedFrontierKind::SubmissionQueue,
                            before_digest: cursor.submission_frontier_digest,
                            after_digest: after,
                        }],
                    )?;
                    cursor.submission_frontier_digest = after;
                }
                WalTransactionKind::SubmissionIntake => {
                    let record = submission_acceptance_record_from_transaction(transaction)?;
                    cursor.submission_frontier_digest =
                        submission_frontier_digest(cursor.submission_frontier_digest, record);
                }
                WalTransactionKind::SchedulerTick if slot_tick::is_slot(transaction) => {}
                WalTransactionKind::SchedulerTick if is_action_attempt_transaction(transaction) => {
                    let payload = &transaction.frames[0].payload.canonical_bytes;
                    let after = action_attempt_frontier_digest(
                        cursor.action_attempt_frontier_digest,
                        payload,
                    );
                    validate_echo_operation_frontier_root(
                        transaction,
                        &[AffectedFrontier {
                            kind: AffectedFrontierKind::ActionAttemptIndex,
                            before_digest: cursor.action_attempt_frontier_digest,
                            after_digest: after,
                        }],
                    )?;
                    cursor.action_attempt_frontier_digest = after;
                }
                WalTransactionKind::SchedulerTick => {
                    let (records, state_delta_digest, provenance_entry) =
                        tick_record_batch_from_transaction(transaction)?;
                    let Some((_, first_correlation, _)) = records.first() else {
                        return Err(decode_trusted_runtime_wal_payload(
                            WalDecodeError::InvalidEmbeddedFrame,
                        ));
                    };
                    for (receipt, correlation, _) in &records {
                        cursor.receipt_frontier_digest = receipt_frontier_digest(
                            cursor.receipt_frontier_digest,
                            *receipt,
                            correlation,
                        );
                    }
                    cursor.runtime_state_frontier_digest = match provenance_entry {
                        Some(entry) => runtime_state_frontier_digest_from_fields(
                            cursor.runtime_state_frontier_digest,
                            entry.expected.commit_hash,
                            state_delta_digest,
                            entry.commit_global_tick,
                            entry
                                .worldline_tick
                                .checked_add(1)
                                .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?,
                        ),
                        None => recovered_legacy_runtime_state_frontier_digest(
                            cursor.runtime_state_frontier_digest,
                            first_correlation.clone(),
                            state_delta_digest,
                        ),
                    };
                }
                WalTransactionKind::ExecutableOperationInstallation => {
                    let (installed, retained_bytes) =
                        operation_installation_from_transaction(transaction)?;
                    let catalog_before = cursor.executable_operation_catalog_frontier_digest;
                    let catalog_after = executable_operation_catalog_frontier_digest(
                        catalog_before,
                        installed.package_identity(),
                        &retained_bytes,
                    );
                    validate_echo_operation_frontier_root(
                        transaction,
                        &[AffectedFrontier {
                            kind: AffectedFrontierKind::ExecutableOperationCatalog,
                            before_digest: catalog_before,
                            after_digest: catalog_after,
                        }],
                    )?;
                    cursor.executable_operation_catalog_frontier_digest = catalog_after;
                }
                WalTransactionKind::ExecutableOperationTick => {
                    let (receipt, state_delta, state_delta_digest) =
                        operation_tick_records_from_transaction(transaction)?;
                    let receipt_before = cursor.executable_operation_receipt_frontier_digest;
                    let receipt_after = executable_operation_receipt_frontier_digest(
                        receipt_before,
                        receipt.digest(),
                    );
                    let entry = state_delta.provenance_entry();
                    let runtime_before = cursor.runtime_state_frontier_digest;
                    let runtime_after = runtime_state_frontier_digest_from_fields(
                        runtime_before,
                        entry.expected.commit_hash,
                        state_delta_digest,
                        entry.commit_global_tick,
                        entry
                            .worldline_tick
                            .checked_add(1)
                            .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?,
                    );
                    validate_echo_operation_frontier_root(
                        transaction,
                        &[
                            AffectedFrontier {
                                kind: AffectedFrontierKind::ExecutableOperationReceiptIndex,
                                before_digest: receipt_before,
                                after_digest: receipt_after,
                            },
                            AffectedFrontier {
                                kind: AffectedFrontierKind::RuntimeState,
                                before_digest: runtime_before,
                                after_digest: runtime_after,
                            },
                        ],
                    )?;
                    cursor.executable_operation_receipt_frontier_digest = receipt_after;
                    cursor.runtime_state_frontier_digest = runtime_after;
                }
                _ => {}
            }
        }
        cursor.causal_anchor_frontier_digest =
            causal_anchor_traversal.causal_anchor_frontier_digest;
        cursor.causal_anchor_claim_projection =
            CausalAnchorClaimProjection::from_history(&causal_anchor_traversal.history);
        Ok(cursor)
    }
}

fn recover_witnessed_causal_anchor_history(
    report: &RecoveryScanReport,
) -> Result<(Vec<WitnessedCausalAnchorAdmission>, Vec<CausalFrontierRef>), TrustedRuntimeWalError> {
    let traversal = traverse_recovered_causal_anchors(report)?;
    Ok((traversal.history, traversal.causal_history_frontiers))
}

fn traverse_recovered_causal_anchors(
    report: &RecoveryScanReport,
) -> Result<RecoveredCausalAnchorTraversal, TrustedRuntimeWalError> {
    let validated = validate_recovered_causal_anchor_history(report)
        .map_err(trusted_runtime_causal_anchor_recovery_error)?;
    let frontiers = validated.causal_history_frontiers;
    let history = validated
        .admissions
        .into_iter()
        .map(|(admission, transaction_index)| {
            WitnessedCausalAnchorAdmission::new(
                RecoveredCausalAnchorAdmission::from_observation(admission),
                frontiers[transaction_index],
                frontiers[transaction_index + 1],
                transaction_index + 1,
            )
        })
        .collect();

    Ok(RecoveredCausalAnchorTraversal {
        history,
        causal_history_frontiers: frontiers,
        causal_anchor_frontier_digest: validated.causal_anchor_frontier_digest,
    })
}

fn trusted_runtime_causal_anchor_recovery_error(
    error: WalRecoveryIndexError,
) -> TrustedRuntimeWalError {
    match error {
        WalRecoveryIndexError::CausalAnchorAdmissionMissing { transaction_id } => {
            TrustedRuntimeWalError::CausalAnchorAdmissionMissing {
                transaction_id: transaction_id.as_hash(),
            }
        }
        WalRecoveryIndexError::CausalAnchorBasisMismatch {
            transaction_id,
            claimed,
            recovered,
        } => TrustedRuntimeWalError::CausalAnchorBasisMismatch {
            transaction_id: transaction_id.as_hash(),
            claimed,
            recovered,
        },
        WalRecoveryIndexError::CausalAnchorFrontierMismatch {
            transaction_id,
            expected,
            actual,
        } => TrustedRuntimeWalError::CausalAnchorFrontierMismatch {
            transaction_id: transaction_id.as_hash(),
            expected,
            actual,
        },
        WalRecoveryIndexError::CausalAnchorIdConflict { anchor_id } => {
            TrustedRuntimeWalError::CausalAnchorIdConflict { anchor_id }
        }
        error => TrustedRuntimeWalError::Recovery(WalRecoveryError::from(error)),
    }
}

fn submission_acceptance_record_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<SubmissionAcceptanceRecord, TrustedRuntimeWalError> {
    let frame =
        required_unique_transaction_frame(transaction, WalRecordKind::SubmissionAcceptedRecorded)?;
    SubmissionAcceptanceRecord::from_payload_bytes(&frame.payload.canonical_bytes)
        .map_err(decode_trusted_runtime_wal_payload)
}

fn recover_witnessed_submission_material(
    report: &RecoveryScanReport,
    submissions: &RecoveredSubmissionIndex,
) -> Result<(WitnessedSubmissionPersistenceSnapshot, Vec<Hash>), TrustedRuntimeWalError> {
    let mut material_by_submission = BTreeMap::new();
    for transaction in &report.transactions {
        if let Some(frame) =
            unique_transaction_frame(transaction, WalRecordKind::SubmissionEnvelopeRetained)?
        {
            let material =
                WalSubmissionEnvelopeRecord::from_payload_bytes(&frame.payload.canonical_bytes)
                    .map_err(decode_trusted_runtime_wal_payload)?;
            if material_by_submission
                .get(&material.submission_id)
                .is_some_and(|existing| existing != &material)
            {
                return Err(TrustedRuntimeWalError::SubmissionEnvelopeConflict {
                    submission_id: material.submission_id,
                });
            }
            material_by_submission.insert(material.submission_id, material);
        }
    }

    let mut records = Vec::new();
    let mut missing = Vec::new();
    for (submission_id, entry) in submissions.entries() {
        let Some(material) = material_by_submission.remove(submission_id) else {
            missing.push(*submission_id);
            continue;
        };
        if material.canonical_envelope_digest != entry.acceptance.canonical_envelope_digest
            || material.submission_generation == 0
        {
            return Err(TrustedRuntimeWalError::SubmissionEnvelopeMismatch {
                submission_id: *submission_id,
            });
        }
        let envelope = IngressEnvelope::from_retained_bytes(&material.retained_envelope_bytes)
            .map_err(|error| TrustedRuntimeWalError::SubmissionEnvelopeDecode {
                submission_id: *submission_id,
                error,
            })?;
        if envelope.ingress_id() != entry.acceptance.canonical_envelope_digest {
            return Err(TrustedRuntimeWalError::SubmissionEnvelopeMismatch {
                submission_id: *submission_id,
            });
        }
        records.push(WitnessedSubmissionPersistenceRecord {
            submission: IntentSubmissionRecord {
                submission_id: *submission_id,
                ingress_id: entry.acceptance.canonical_envelope_digest,
                head_key: material.head_key,
                submission_generation: IngressSubmissionGeneration::from_raw(
                    material.submission_generation,
                ),
            },
            envelope,
        });
    }
    if let Some((submission_id, _)) = material_by_submission.first_key_value() {
        return Err(TrustedRuntimeWalError::SubmissionEnvelopeMismatch {
            submission_id: *submission_id,
        });
    }
    Ok((
        WitnessedSubmissionPersistenceSnapshot::new(records),
        missing,
    ))
}

fn restore_provenance_entries(
    provenance: &mut ProvenanceService,
    entries: &[ProvenanceEntry],
) -> Result<(), TrustedRuntimeHostError> {
    for entry in entries {
        let retained_len = provenance.len(entry.worldline_id)?;
        if entry.worldline_tick.as_u64() < retained_len {
            let existing = provenance.entry(entry.worldline_id, entry.worldline_tick)?;
            if existing != *entry {
                return Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict {
                    worldline_id: entry.worldline_id,
                    worldline_tick: entry.worldline_tick,
                }
                .into());
            }
            continue;
        }
        provenance.append_local_commit(entry.clone())?;
    }
    Ok(())
}

struct RecoveredEchoOperationMaterial {
    installations: Vec<InstalledEchoOperation>,
    /// The transaction ordinal of each package's first installation.
    installation_positions: BTreeMap<crate::EchoOperationPackageIdV1, usize>,
    receipts: Vec<EchoOperationReceiptV1>,
}

fn recover_echo_operation_material(
    report: &RecoveryScanReport,
    provenance_entries: &[ProvenanceEntry],
) -> Result<RecoveredEchoOperationMaterial, TrustedRuntimeWalError> {
    let mut installations = BTreeMap::new();
    let mut operations = BTreeMap::new();
    let mut receipts_by_digest = BTreeMap::new();
    let mut receipts = Vec::new();
    let mut installation_positions = BTreeMap::new();
    let provenance_by_coordinate = provenance_entries
        .iter()
        .map(|entry| ((entry.worldline_id, entry.worldline_tick), entry))
        .collect::<BTreeMap<_, _>>();

    for (position, transaction) in report.transactions.iter().enumerate() {
        match transaction.commit.transaction_kind {
            WalTransactionKind::ExecutableOperationInstallation => {
                let (installed, _) = operation_installation_from_transaction(transaction)?;
                installation_positions
                    .entry(installed.package_id())
                    .or_insert(position);
                restore_operation_catalog_entry(&mut installations, &mut operations, installed)?;
            }
            WalTransactionKind::ExecutableOperationTick => {
                let (receipt, state_delta, _) =
                    operation_tick_records_from_transaction(transaction)?;
                let installed = installations.get(&receipt.package_id()).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "operation receipt precedes its exact package installation",
                    },
                )?;
                validate_receipt_installation_v1(&receipt, installed)?;
                validate_operation_receipt_state_delta(&receipt, &state_delta, installed)?;
                validate_operation_receipt_parent_material(
                    receipt.evaluation_basis(),
                    state_delta.provenance_entry(),
                    &provenance_by_coordinate,
                )?;
                if receipts_by_digest
                    .insert(receipt.digest(), transaction.commit.transaction_id)
                    .is_some()
                {
                    return Err(TrustedRuntimeWalError::EchoOperationReceiptConflict {
                        receipt_digest: receipt.digest(),
                    });
                }
                receipts.push(receipt);
            }
            _ => {}
        }
    }

    Ok(RecoveredEchoOperationMaterial {
        installations: installations.into_values().collect(),
        installation_positions,
        receipts,
    })
}

/// Recognizes only the canonical patch consequence selected by the exact
/// installed program. Update and create-if-absent are separate executable
/// programs; recovery must not infer meaning from an arbitrary patch that
/// merely resembles one program's operation and slot silhouette.
///
/// `patch.warp_id` is the parent worldline root, while a scoped operation may
/// target a node in a descended WARP instance. The exact `NodeKey` carried by
/// the operation and slots therefore owns operation scope; root validation is
/// performed independently by the surrounding provenance checks.
fn operation_patch_scope_v1(
    patch: &crate::WorldlineTickPatchV1,
    program: &crate::EchoOperationProgram,
) -> Option<crate::NodeKey> {
    match program {
        // A bounded read commits nothing, so no patch is its consequence.
        crate::EchoOperationProgram::EdictEffect(_)
        | crate::EchoOperationProgram::BoundedRead(_) => None,
        crate::EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet {
            required_attachment_type,
            max_replacement_bytes,
            ..
        } => match patch.ops.as_slice() {
            [crate::WarpOp::SetAttachment {
                key,
                value: Some(crate::AttachmentValue::Atom(atom)),
            }] => {
                let crate::AttachmentOwner::Node(node) = key.owner else {
                    return None;
                };
                let attachment_slot = crate::AttachmentKey::node_alpha(node);
                if *key != attachment_slot
                    || atom.type_id != *required_attachment_type
                    || u64::try_from(atom.bytes.len())
                        .map_or(true, |len| len > *max_replacement_bytes)
                    || !operation_patch_inputs_match_v1(patch, node, attachment_slot)
                    || patch.out_slots.as_slice() != [crate::SlotId::Attachment(attachment_slot)]
                {
                    return None;
                }
                Some(node)
            }
            // The replacement equalled the value, so nothing was written and
            // the reads alone name the target.
            [] if patch.out_slots.is_empty() => {
                let node = patch.in_slots.iter().find_map(|slot| match slot {
                    crate::SlotId::Node(node) => Some(*node),
                    _ => None,
                })?;
                operation_patch_inputs_match_v1(patch, node, crate::AttachmentKey::node_alpha(node))
                    .then_some(node)
            }
            _ => None,
        },
        crate::EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        } => match patch.ops.as_slice() {
            [crate::WarpOp::UpsertNode { node, record }, crate::WarpOp::SetAttachment {
                key,
                value: Some(crate::AttachmentValue::Atom(atom)),
            }] => {
                let node = *node;
                let crate::AttachmentOwner::Node(attachment_node) = key.owner else {
                    return None;
                };
                let attachment_slot = crate::AttachmentKey::node_alpha(node);
                if attachment_node != node
                    || *key != attachment_slot
                    || record.ty != *required_node_type
                    || atom.type_id != *required_attachment_type
                    || u64::try_from(atom.bytes.len())
                        .map_or(true, |len| len > *max_replacement_bytes)
                    || !operation_patch_inputs_match_v1(patch, node, attachment_slot)
                    || patch.out_slots.as_slice()
                        != [
                            crate::SlotId::Node(node),
                            crate::SlotId::Attachment(attachment_slot),
                        ]
                {
                    return None;
                }
                Some(node)
            }
            _ => None,
        },
    }
}

fn operation_patch_inputs_match_v1(
    patch: &crate::WorldlineTickPatchV1,
    node: crate::NodeKey,
    attachment_slot: crate::AttachmentKey,
) -> bool {
    let mut has_node = false;
    let mut has_attachment = false;
    let mut seen_portals = std::collections::BTreeSet::new();
    let mut has_root_portal = false;

    for slot in &patch.in_slots {
        match *slot {
            crate::SlotId::Node(candidate) if candidate == node && !has_node => {
                has_node = true;
            }
            crate::SlotId::Attachment(candidate)
                if candidate == attachment_slot && !has_attachment =>
            {
                has_attachment = true;
            }
            crate::SlotId::Attachment(portal)
                if operation_attachment_owner_warp_v1(portal) != node.warp_id =>
            {
                if !seen_portals.insert(portal) {
                    return false;
                }
                has_root_portal |= operation_attachment_owner_warp_v1(portal) == patch.warp_id;
            }
            _ => return false,
        }
    }

    has_node
        && has_attachment
        && if node.warp_id == patch.warp_id {
            seen_portals.is_empty()
        } else {
            !seen_portals.is_empty() && has_root_portal
        }
}

fn operation_patch_scope_in_parent_state_v1(
    patch: &crate::WorldlineTickPatchV1,
    program: &crate::EchoOperationProgram,
    parent_state: &crate::WorldlineState,
) -> Option<crate::NodeKey> {
    let node = operation_patch_scope_v1(patch, program)?;
    if patch.warp_id != parent_state.root().warp_id {
        return None;
    }
    let descent_stack = operation_descent_stack(parent_state, node.warp_id)?;
    if matches!(
        program,
        crate::EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent { .. }
    ) {
        let store = parent_state.store(&node.warp_id)?;
        if store.node(&node.local_id).is_some() || store.node_attachment(&node.local_id).is_some() {
            return None;
        }
    }
    let attachment_slot = crate::AttachmentKey::node_alpha(node);
    let expected_inputs = std::iter::once(crate::SlotId::Node(node))
        .chain(std::iter::once(crate::SlotId::Attachment(attachment_slot)))
        .chain(descent_stack.into_iter().map(crate::SlotId::Attachment))
        .collect::<BTreeSet<_>>();
    let actual_inputs = patch.in_slots.iter().copied().collect::<BTreeSet<_>>();
    (patch.in_slots.len() == expected_inputs.len() && actual_inputs == expected_inputs)
        .then_some(node)
}

fn operation_attachment_owner_warp_v1(key: crate::AttachmentKey) -> crate::WarpId {
    match key.owner {
        crate::AttachmentOwner::Node(node) => node.warp_id,
        crate::AttachmentOwner::Edge(edge) => edge.warp_id,
    }
}

fn operation_tick_binds_patch_v1(
    tick_receipt: &crate::TickReceipt,
    patch: &crate::WorldlineTickPatchV1,
    expected_rule_id: Hash,
    program: &crate::EchoOperationProgram,
) -> bool {
    let Some(expected_scope) = operation_patch_scope_v1(patch, program) else {
        return false;
    };
    matches!(
        tick_receipt.entries(),
        [tick_entry]
            if patch.rule_pack_id() == expected_rule_id
                && tick_entry.rule_id == expected_rule_id
                && tick_entry.scope == expected_scope
                && tick_entry.scope_hash == crate::scope_hash(&expected_rule_id, &expected_scope)
                && tick_entry.disposition == crate::TickReceiptDisposition::Applied
                && tick_receipt.blocked_by(0).is_empty()
    )
}

fn operation_tick_scope_in_parent_state_v1(
    tick_receipt: &crate::TickReceipt,
    patch: &crate::WorldlineTickPatchV1,
    expected_rule_id: Hash,
    program: &crate::EchoOperationProgram,
    parent_state: &crate::WorldlineState,
) -> Option<crate::NodeKey> {
    let expected_scope = operation_patch_scope_in_parent_state_v1(patch, program, parent_state)?;
    matches!(
        tick_receipt.entries(),
        [tick_entry]
            if patch.rule_pack_id() == expected_rule_id
                && tick_entry.rule_id == expected_rule_id
                && tick_entry.scope == expected_scope
                && tick_entry.scope_hash == crate::scope_hash(&expected_rule_id, &expected_scope)
                && tick_entry.disposition == crate::TickReceiptDisposition::Applied
                && tick_receipt.blocked_by(0).is_empty()
    )
    .then_some(expected_scope)
}

/// Whether the parent state has what the operation's receipt says it was
/// prepared on.
///
/// A compare-and-set names the value it replaced, so the parent has to hold
/// a node and an atom of the program's types with that value. The patch has
/// no operation exactly when the replacement equalled it. Replaying an empty
/// patch would show none of this.
fn operation_application_basis_matches_scope_v1(
    program: &crate::EchoOperationProgram,
    node: crate::NodeKey,
    application_basis: EchoOperationApplicationBasisV1,
    patch: &crate::WorldlineTickPatchV1,
    parent_state: &crate::WorldlineState,
) -> bool {
    match program {
        crate::EchoOperationProgram::EdictEffect(_)
        | crate::EchoOperationProgram::BoundedRead(_) => false,
        crate::EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet {
            required_node_type,
            required_attachment_type,
            ..
        } => {
            let Some(store) = parent_state.store(&node.warp_id) else {
                return false;
            };
            let held = store.node_attachment(&node.local_id);
            let Some(crate::AttachmentValue::Atom(atom)) = held else {
                return false;
            };
            let writes_the_held_value = patch.ops.iter().any(|op| {
                matches!(op, crate::WarpOp::SetAttachment { value, .. } if value.as_ref() == held)
            });
            store
                .node(&node.local_id)
                .is_some_and(|record| record.ty == *required_node_type)
                && atom.type_id == *required_attachment_type
                && application_basis
                    == crate::echo_operation_anchored_node_application_basis_v1(
                        node,
                        atom.type_id,
                        &atom.bytes,
                    )
                && !writes_the_held_value
        }
        crate::EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent { .. } => {
            application_basis
                == crate::echo_operation_anchored_node_absent_application_basis_v1(node)
        }
    }
}

/// Test-only work and retained-data counters for one Action parent-state validation.
#[cfg(any(test, feature = "host_test"))]
#[derive(Clone, Debug, Default)]
pub struct EchoOperationParentStateWorkForTest {
    /// Complete prefix initializations, preserving the legacy replay-count meaning.
    pub replay_count: usize,
    /// Successfully applied and verified provenance replay patches.
    pub replayed_patches: usize,
    /// Peak private replay states, including one transient Tick simulation.
    pub peak_retained_states: usize,
    /// Peak retained graph node records across those states.
    pub peak_retained_node_records: usize,
    /// Peak retained Tick-history records across those states.
    pub peak_retained_tick_records: usize,
    /// Peak logical atom bytes across those states, not a process-RSS measurement.
    pub peak_retained_atom_bytes: usize,
}

#[derive(Default)]
struct ParentStateValidationWork {
    /// The observation of each committed bounded read, re-derived by
    /// replaying its Tick from the reconstructed parent (C016 N4): facts for
    /// every read, full bytes for the most recent within the ceiling.
    observations: ObservationStore,
    replay_count: usize,
    replayed_patches: usize,
    #[cfg(any(test, feature = "host_test"))]
    retained: EchoOperationParentStateWorkForTest,
}

impl ParentStateValidationWork {
    #[cfg(any(test, feature = "host_test"))]
    fn note_states<'a>(&mut self, states: impl Iterator<Item = &'a crate::WorldlineState>) {
        #[cfg(any(test, feature = "host_test"))]
        {
            let mut state_count = 0;
            let mut nodes = 0;
            let mut ticks = 0;
            let mut atom_bytes = 0;
            for state in states {
                state_count += 1;
                ticks += state.tick_history().len();
                for store in state.warp_state().stores.values() {
                    nodes += store.nodes.len();
                    for attachment in store
                        .node_attachments
                        .values()
                        .chain(store.edge_attachments.values())
                    {
                        if let crate::AttachmentValue::Atom(atom) = attachment {
                            atom_bytes += atom.bytes.len();
                        }
                    }
                }
            }
            self.retained.peak_retained_states =
                self.retained.peak_retained_states.max(state_count);
            self.retained.peak_retained_node_records =
                self.retained.peak_retained_node_records.max(nodes);
            self.retained.peak_retained_tick_records =
                self.retained.peak_retained_tick_records.max(ticks);
            self.retained.peak_retained_atom_bytes =
                self.retained.peak_retained_atom_bytes.max(atom_bytes);
        }
    }
}

/// Slots written over a range of entries, or `None` when some entry's writes
/// are unknown.
type WrittenSlots = Option<BTreeSet<crate::tick_patch::SlotId>>;

fn recovered_worldline_state_at<'a>(
    cache: &'a mut BTreeMap<crate::WorldlineId, (crate::WorldlineTick, crate::WorldlineState)>,
    recovered_provenance: &ProvenanceService,
    worldline_id: crate::WorldlineId,
    frontier_state: &crate::WorldlineState,
    worldline_tick: crate::WorldlineTick,
    failure_detail: &'static str,
    work: &mut ParentStateValidationWork,
) -> Result<&'a crate::WorldlineState, TrustedRuntimeWalError> {
    let initialize = cache
        .get(&worldline_id)
        .is_none_or(|(tick, _)| *tick > worldline_tick);
    if initialize {
        // Drop the old cursor before constructing a replacement prefix.
        drop(cache.remove(&worldline_id));
        let (state, applied) = crate::provenance_store::replay_worldline_state_at_with_work(
            recovered_provenance,
            worldline_id,
            frontier_state,
            worldline_tick,
        )
        .map_err(|_| TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: failure_detail,
        })?;
        cache.insert(worldline_id, (worldline_tick, state));
        work.replay_count += 1;
        work.replayed_patches += applied;
    } else {
        let (tick, state) = cache.get_mut(&worldline_id).ok_or(
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: failure_detail,
            },
        )?;
        let applied = crate::provenance_store::advance_replay_state(
            recovered_provenance,
            worldline_id,
            state,
            *tick,
            worldline_tick,
        )
        .map_err(|_| TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: failure_detail,
        })?;
        *tick = worldline_tick;
        work.replayed_patches += applied;
    }
    #[cfg(any(test, feature = "host_test"))]
    work.note_states(cache.values().map(|(_, state)| state));
    cache.get(&worldline_id).map(|(_, state)| state).ok_or(
        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: failure_detail,
        },
    )
}

fn validate_recovered_echo_operation_parent_states(
    runtime: &WorldlineRuntime,
    recovered_provenance: &ProvenanceService,
    recovery: &TrustedRuntimeWalRecovery,
    observation_ceiling: u64,
) -> Result<ParentStateValidationWork, TrustedRuntimeWalError> {
    #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
    enum BasisObligation {
        Receipt(usize),
        Action(usize),
    }
    let mut recovered_states = BTreeMap::new();
    let mut work = ParentStateValidationWork {
        observations: ObservationStore::with_ceiling(observation_ceiling),
        ..ParentStateValidationWork::default()
    };
    let installations = recovery
        .installed_echo_operations
        .iter()
        .map(|installed| (installed.package_id(), installed))
        .collect::<BTreeMap<_, _>>();
    let entries = recovery
        .provenance_entries
        .iter()
        .map(|entry| ((entry.worldline_id, entry.worldline_tick), entry))
        .collect::<BTreeMap<_, _>>();

    let submissions = recovery
        .witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, record))
        .collect::<BTreeMap<_, _>>();
    let correlations = recovery
        .receipt_correlations
        .iter()
        .map(|correlation| (correlation.submission_id, correlation))
        .collect::<BTreeMap<_, _>>();
    let outcomes = recovery
        .echo_operation_action_outcomes
        .iter()
        .map(|(submission_id, _, outcome)| (*submission_id, outcome))
        .collect::<BTreeMap<_, _>>();
    let mut reconstructed_preparations = BTreeMap::new();
    let mut reconstructed_evaluations = BTreeMap::new();
    let mut bounded_read_rule_ids = BTreeMap::new();
    let mut effect_rule_ids = BTreeMap::new();
    let mut action_scopes = BTreeMap::new();
    let mut bounded_read_members = BTreeSet::new();
    let mut action_tick_members = BTreeMap::<
        (
            crate::WriterHeadKey,
            crate::WorldlineTick,
            crate::GlobalTick,
            Hash,
        ),
        Vec<(Hash, Hash)>,
    >::new();
    let mut basis_obligations = Vec::new();
    for (index, receipt) in recovery.echo_operation_receipts.iter().enumerate() {
        let basis = receipt.evaluation_basis();
        basis_obligations.push((
            basis.writer_head().worldline_id,
            basis.worldline_tick(),
            BasisObligation::Receipt(index),
        ));
    }
    let mut action_invocations = Vec::with_capacity(recovery.echo_operation_action_outcomes.len());
    for (index, (submission_id, _, _)) in recovery.echo_operation_action_outcomes.iter().enumerate()
    {
        let submission = submissions.get(submission_id).ok_or(
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action outcome has no retained submission",
            },
        )?;
        let bytes = echo_operation_action_invocation_bytes_v1(&submission.envelope).ok_or(
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action outcome has no canonical invocation",
            },
        )?;
        let invocation = inspect_action_invocation_v1(bytes).map_err(|_| {
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action outcome invocation cannot be inspected",
            }
        })?;
        // An Action is checked at the parent of the Tick that decided it,
        // which is later than its basis when dependency-scoped validity
        // (#837) let it commit after its origin. Ordering by that parent
        // keeps the replay cursor moving forward.
        let basis = invocation.evaluation_basis;
        let (worldline_id, worldline_tick) = correlations
            .get(submission_id)
            .and_then(|correlation| {
                correlation
                    .worldline_tick_after
                    .as_u64()
                    .checked_sub(1)
                    .map(|tick| {
                        (
                            correlation.head_key.worldline_id,
                            crate::WorldlineTick::from_raw(tick),
                        )
                    })
            })
            .unwrap_or_else(|| (basis.writer_head().worldline_id, basis.worldline_tick()));
        basis_obligations.push((worldline_id, worldline_tick, BasisObligation::Action(index)));
        if invocation.kind == crate::echo_operation::EchoOperationInvocationKind::BoundedRead {
            bounded_read_members.insert(*submission_id);
        }
        action_invocations.push((bytes, invocation));
    }
    // Sort verification references; retained WAL/decision order remains unchanged.
    basis_obligations.sort_unstable();
    // The most recent stale origin state. Actions that spill into later Ticks
    // usually share one origin, so it is replayed once, not once per Action.
    let mut transient_origin: Option<(
        (crate::WorldlineId, crate::WorldlineTick),
        crate::WorldlineState,
    )> = None;
    // Slots written since each stale origin, extended forward as parent ticks
    // advance, so corroborating a queue of Actions from one origin is linear.
    let mut written_since: BTreeMap<
        (crate::WorldlineId, crate::WorldlineTick),
        (crate::WorldlineTick, WrittenSlots),
    > = BTreeMap::new();
    for (_, _, obligation) in basis_obligations {
        match obligation {
            BasisObligation::Receipt(index) => {
                let receipt = &recovery.echo_operation_receipts[index];
                let basis = receipt.evaluation_basis();
                let worldline_id = basis.writer_head().worldline_id;
                let frontier = runtime.worldlines().get(&worldline_id).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "operation receipt names an unavailable recovery worldline",
                    },
                )?;
                let parent_state = recovered_worldline_state_at(
                    &mut recovered_states,
                    recovered_provenance,
                    worldline_id,
                    frontier.state(),
                    basis.worldline_tick(),
                    "operation receipt parent state cannot be reconstructed",
                    &mut work,
                )?;
                let entry = entries.get(&(worldline_id, basis.worldline_tick())).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "operation receipt has no recovered state transition",
                    },
                )?;
                let installed = installations.get(&receipt.package_id()).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "operation receipt has no recovered installation",
                    },
                )?;
                let exact_parent_state_binding = entry
                    .patch
                    .as_ref()
                    .zip(entry.tick_receipt.as_ref())
                    .is_some_and(|(patch, tick_receipt)| {
                        let exact_scope = operation_tick_scope_in_parent_state_v1(
                            tick_receipt,
                            patch,
                            receipt.installed_operation_id().as_hash(),
                            installed.program(),
                            parent_state,
                        );
                        let application_basis_matches = exact_scope.is_some_and(|node| {
                            operation_application_basis_matches_scope_v1(
                                installed.program(),
                                node,
                                basis.application_basis(),
                                patch,
                                parent_state,
                            )
                        });
                        parent_state.state_root() == basis.state_root() && application_basis_matches
                    });
                if !exact_parent_state_binding {
                    return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail:
                            "operation receipt patch disagrees with its reconstructed parent state",
                    });
                }
            }
            BasisObligation::Action(index) => {
                let (submission_id, ingress_id, outcome) =
                    &recovery.echo_operation_action_outcomes[index];
                let correlation = correlations.get(submission_id).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome has no retained receipt correlation",
                    },
                )?;
                let (invocation_bytes, invocation) = &action_invocations[index];
                let installed = installations.get(&invocation.package_id).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome has no recovered installation",
                    },
                )?;
                let basis = invocation.evaluation_basis;
                let basis_worldline_id = basis.writer_head().worldline_id;
                let tick_before = correlation
                    .worldline_tick_after
                    .as_u64()
                    .checked_sub(1)
                    .map(crate::WorldlineTick::from_raw)
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome has an impossible Tick coordinate",
                    })?;
                // Every Action of a Tick was evaluated against the deciding
                // head's parent state, so its preparation is reconstructed
                // there. The cursor only moves forward through that worldline.
                let parent_worldline_id = correlation.head_key.worldline_id;
                let parent_frontier = runtime.worldlines().get(&parent_worldline_id).ok_or(
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome names an unavailable recovery worldline",
                    },
                )?;
                // The scope live settlement derived, from the retained
                // invocation and the deciding head's worldline root (C006).
                action_scopes.insert(
                    *submission_id,
                    invocation
                        .scope(parent_frontier.state().root().warp_id)
                        .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action outcome invocation has no scope",
                        })?,
                );
                let parent_state = recovered_worldline_state_at(
                    &mut recovered_states,
                    recovered_provenance,
                    parent_worldline_id,
                    parent_frontier.state(),
                    tick_before,
                    "Action parent state cannot be reconstructed",
                    &mut work,
                )?;
                // The parent's own basis, as the writer's Tick had it.
                let deciding_basis = parent_evaluation_basis_v1(
                    correlation.head_key,
                    tick_before,
                    parent_state.state_root(),
                    &entries,
                    basis.application_basis(),
                );
                // A commit rests on what its basis claims, so the claimed
                // origin must be a state the log holds and the claimed value
                // one that state holds. A refusal rests on the parent alone.
                // The writer records it with the claim as it was made, also
                // when no state ever held it, so a false claim is no fault of
                // the record (flyingrobots/echo#1829). Whether the refusal
                // was lawful is decided below: its basis posture here, its
                // kind and evidence by re-evaluation at the parent.
                let commits = match outcome {
                    EchoOperationActionOutcomeV1::Committed(_) => true,
                    EchoOperationActionOutcomeV1::Effect(result) => {
                        matches!(
                            result.arm(),
                            crate::EchoOperationEffectArmV1::Committed { .. }
                        )
                    }
                    EchoOperationActionOutcomeV1::Obstructed(_)
                    | EchoOperationActionOutcomeV1::RejectedFootprintConflict(_)
                    | EchoOperationActionOutcomeV1::BoundedRead(_)
                    | EchoOperationActionOutcomeV1::Violated(_) => false,
                };
                if commits {
                    let frontier = runtime.worldlines().get(&basis_worldline_id).ok_or(
                        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action basis names an unavailable recovery worldline",
                        },
                    )?;
                    // The origin basis is the parent unless the Action was
                    // decided after its origin, or on another worldline. Then
                    // the origin state is a transient replay, so that a stale
                    // basis never rewinds the cursor (#837).
                    let basis_state = if basis_worldline_id == parent_worldline_id
                        && basis.worldline_tick() == tick_before
                    {
                        parent_state
                    } else {
                        let key = (basis_worldline_id, basis.worldline_tick());
                        if transient_origin
                            .as_ref()
                            .is_none_or(|(cached, _)| *cached != key)
                        {
                            let (state, applied) =
                                crate::provenance_store::replay_worldline_state_at_with_work(
                                    recovered_provenance,
                                    basis_worldline_id,
                                    frontier.state(),
                                    basis.worldline_tick(),
                                )
                                .map_err(|_| {
                                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                        detail: "Action basis state cannot be reconstructed",
                                    }
                                })?;
                            work.replay_count += 1;
                            work.replayed_patches += applied;
                            transient_origin = Some((key, state));
                        }
                        let (_, state) = transient_origin.as_ref().ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "Action basis state cannot be reconstructed",
                            },
                        )?;
                        #[cfg(any(test, feature = "host_test"))]
                        work.note_states([parent_state, state].into_iter());
                        state
                    };
                    let basis_selection = action_application_basis_matches_state_v1(
                        installed,
                        invocation_bytes,
                        basis_state,
                    );
                    if basis_selection.as_ref().is_err_and(
                        crate::echo_operation::EchoOperationInvocationAdmissionError::is_void,
                    ) {
                        // An interrupted selection decides nothing about the
                        // record (ruling C016); recovery cannot proceed.
                        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action basis selection was interrupted",
                        });
                    }
                    if basis_state.state_root() != basis.state_root()
                        || !basis_selection.unwrap_or(false)
                        || !evaluation_basis_matches_recovered_coordinate(basis, &entries)
                    {
                        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action basis disagrees with reconstructed causal state",
                        });
                    }
                }
                let basis_changed = matches!(
                    outcome,
                    EchoOperationActionOutcomeV1::Obstructed(obstruction)
                        if obstruction.kind() == crate::EchoOperationObstructionKindV1::BasisChanged
                ) || matches!(
                    outcome,
                    EchoOperationActionOutcomeV1::BoundedRead(result)
                        if matches!(result.arm(), crate::EchoOperationBoundedReadArmV1::RefusedStale { .. })
                ) || matches!(
                    outcome,
                    EchoOperationActionOutcomeV1::Effect(result)
                        if matches!(result.arm(), crate::EchoOperationEffectArmV1::RefusedStale { .. })
                );
                // The writer's rule (`action_basis_validity_v1`): a basis
                // holds when it is the parent's in every coordinate, or, for
                // a fixed operation decided after its origin tick, under
                // dependency-scoped validity (#837). Recovery recomputes that
                // rule at the reconstructed parent state; it does not trust
                // the recorded outcome, and an Action is recorded as stale
                // exactly when its basis does not hold.
                let scoped = basis != deciding_basis
                    && basis.writer_head() == correlation.head_key
                    && basis.worldline_tick() < tick_before
                    && {
                        let (scanned_to, written) = written_since
                            .entry((basis_worldline_id, basis.worldline_tick()))
                            .or_insert_with(|| (basis.worldline_tick(), Some(BTreeSet::new())));
                        if *scanned_to > tick_before {
                            *scanned_to = basis.worldline_tick();
                            *written = Some(BTreeSet::new());
                        }
                        crate::echo_operation::extend_echo_operation_written_slots_v1(
                            recovered_provenance,
                            basis_worldline_id,
                            written,
                            *scanned_to,
                            tick_before,
                        );
                        *scanned_to = tick_before;
                        crate::echo_operation::recovered_origin_corroborated_v1(
                            recovered_provenance,
                            invocation_bytes,
                            written.as_ref(),
                        )
                    }
                    && crate::echo_operation::scoped_action_basis_holds_for_bytes_v1(
                        installed,
                        invocation_bytes,
                        correlation.head_key,
                        tick_before,
                        parent_state,
                    );
                if basis_changed == (basis == deciding_basis || scoped) {
                    return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action basis posture disagrees with the scheduler Tick parent",
                    });
                }
                let transition = entries
                    .get(&(correlation.head_key.worldline_id, tick_before))
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome has no recovered scheduler transition",
                    })?;
                let policy_id = transition
                    .patch
                    .as_ref()
                    .map(crate::WorldlineTickPatchV1::policy_id)
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action outcome scheduler transition has no retained patch",
                    })?;
                let reconstructed = match outcome {
                    // flyingrobots/echo#1227: re-derived at the commit's
                    // parent by the function the writer's Tick calls, then
                    // settled with the Tick's other members below; a record
                    // that differs is refused. A stale refusal is re-derived
                    // from the basis posture above. A recorded
                    // `PackageChanged` contradicts the log, which shows the
                    // package installed before this Tick, so it is refused.
                    EchoOperationActionOutcomeV1::Effect(result) => {
                        let refused = match result.arm() {
                            crate::EchoOperationEffectArmV1::RefusedStale {
                                evaluation_basis_id,
                            } => {
                                if *evaluation_basis_id != basis.identity().as_hash() {
                                    return Err(
                                        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                            detail: "stale effect names another basis",
                                        },
                                    );
                                }
                                Some(crate::echo_operation::EffectTickResultV1::stale(
                                    *evaluation_basis_id,
                                ))
                            }
                            crate::EchoOperationEffectArmV1::PackageChanged => {
                                return Err(
                                    TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                        detail: "a recorded PackageChanged contradicts the installation log",
                                    },
                                );
                            }
                            crate::EchoOperationEffectArmV1::Committed { .. }
                            | crate::EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
                            | crate::EchoOperationEffectArmV1::EvaluationRefused(_)
                            | crate::EchoOperationEffectArmV1::DerivationRefused(_)
                            | crate::EchoOperationEffectArmV1::BudgetExceeded { .. }
                            | crate::EchoOperationEffectArmV1::Violated(_) => None,
                        };
                        let mut frontier = crate::WorldlineFrontier::new(
                            correlation.head_key.worldline_id,
                            parent_state.clone(),
                        );
                        frontier.frontier_tick = tick_before;
                        let preparation = crate::echo_operation::rederive_effect_v1(
                            installed,
                            invocation_bytes,
                            basis,
                            &frontier,
                            policy_id,
                            result.admission,
                            RecordedGrantIndex {
                                grants: &recovery.bounded_read_grants,
                                positions: &recovery.echo_operation_action_positions,
                            }
                            .at(submission_id, correlation.head_key.worldline_id),
                            refused,
                        )
                        .ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "effect cannot be re-derived at its parent",
                            },
                        )?;
                        effect_rule_ids
                            .insert(*submission_id, installed.installed_operation_id().as_hash());
                        reconstructed_evaluations.insert(
                            *submission_id,
                            EchoOperationPreparationV1::Effect(Box::new(preparation)),
                        );
                        None
                    }
                    // C016 N4 rule 1: re-derived at the commit's parent by
                    // the function the writer calls; a record that differs
                    // is refused.
                    EchoOperationActionOutcomeV1::BoundedRead(result) => {
                        let evaluation = crate::echo_operation::rederive_bounded_read_v1(
                            installed,
                            invocation_bytes,
                            deciding_basis,
                            parent_state,
                            policy_id,
                            RecordedGrantIndex {
                                grants: &recovery.bounded_read_grants,
                                positions: &recovery.echo_operation_action_positions,
                            }
                            .at(submission_id, correlation.head_key.worldline_id),
                        )
                        .ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "bounded read cannot be re-derived at its parent",
                            },
                        )?;
                        if !matches!(
                            &evaluation,
                            EchoOperationPreparationV1::BoundedRead(prepared)
                                if prepared.arm() == result.arm()
                        ) {
                            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "bounded-read record differs from its re-derivation",
                            });
                        }
                        bounded_read_rule_ids
                            .insert(*submission_id, installed.installed_operation_id().as_hash());
                        reconstructed_evaluations.insert(*submission_id, evaluation);
                        None
                    }
                    EchoOperationActionOutcomeV1::Committed(receipt) => {
                        let prepared = reconstruct_action_preparation_v1(
                            installed,
                            invocation_bytes,
                            receipt.retained_invocation_admission_maximum_budget(),
                            receipt.retained_invocation_admission_policy_id(),
                            receipt.invocation_admission_id(),
                            parent_state,
                            policy_id,
                            RecordedGrantIndex {
                                grants: &recovery.bounded_read_grants,
                                positions: &recovery.echo_operation_action_positions,
                            }
                            .at(submission_id, correlation.head_key.worldline_id),
                        )
                        .ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "committed Action preparation cannot be reconstructed",
                            },
                        )?;
                        if prepared.package_id() != receipt.package_id()
                            || prepared.installed_operation_id() != receipt.installed_operation_id()
                            || prepared.invocation_id() != receipt.invocation_id()
                            || prepared.evaluation_basis().identity()
                                != receipt.evaluation_basis_id()
                            || prepared.private_evaluation_id() != receipt.private_evaluation_id()
                            || prepared.prepared_patch_digest() != receipt.prepared_patch_digest()
                            || prepared.result_id() != receipt.prepared_result_id()
                            || prepared.actual_footprint_digest()
                                != receipt.actual_footprint_digest()
                            || prepared.preparation_id() != receipt.preparation_id()
                        {
                            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail:
                            "committed Action evidence disagrees with reconstructed preparation",
                    });
                        }
                        reconstructed_evaluations.insert(
                            *submission_id,
                            EchoOperationPreparationV1::Prepared(prepared.clone()),
                        );
                        Some(prepared)
                    }
                    EchoOperationActionOutcomeV1::Violated(_) => {
                        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "a violation never commits",
                        })
                    }
                    EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                        let prepared = reconstruct_action_preparation_v1(
                            installed,
                            invocation_bytes,
                            conflict.invocation_admission_maximum_budget,
                            conflict.invocation_admission_policy_id,
                            conflict.invocation_admission_id,
                            parent_state,
                            policy_id,
                            RecordedGrantIndex {
                                grants: &recovery.bounded_read_grants,
                                positions: &recovery.echo_operation_action_positions,
                            }
                            .at(submission_id, correlation.head_key.worldline_id),
                        )
                        .ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "conflicting Action preparation cannot be reconstructed",
                            },
                        )?;
                        if prepared.package_id() != conflict.package_id
                            || prepared.installed_operation_id() != conflict.installed_operation_id
                            || prepared.invocation_id() != conflict.invocation_id
                            || prepared.evaluation_basis().identity()
                                != conflict.evaluation_basis_id
                            || prepared.private_evaluation_id() != conflict.private_evaluation_id
                            || prepared.prepared_patch_digest() != conflict.prepared_patch_digest
                            || prepared.result_id() != conflict.prepared_result_id
                            || prepared.actual_footprint_digest()
                                != conflict.actual_footprint_digest
                            || prepared.preparation_id() != conflict.preparation_id
                        {
                            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail:
                                    "conflict evidence disagrees with reconstructed preparation",
                            });
                        }
                        reconstructed_evaluations.insert(
                            *submission_id,
                            EchoOperationPreparationV1::Prepared(prepared.clone()),
                        );
                        Some(prepared)
                    }
                    EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                        if basis_changed {
                            // A stale record was lawfully admitted too: it is
                            // re-admitted like every other branch, against the
                            // grant as of its attempt (C016 V8).
                            if crate::echo_operation::readmit_recorded_action_v1(
                                installed,
                                invocation_bytes,
                                obstruction.invocation_admission_maximum_budget(),
                                obstruction.invocation_admission_policy_id(),
                                obstruction.invocation_admission_id(),
                                RecordedGrantIndex {
                                    grants: &recovery.bounded_read_grants,
                                    positions: &recovery.echo_operation_action_positions,
                                }
                                .at(submission_id, correlation.head_key.worldline_id),
                            )
                            .is_none()
                            {
                                return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "basis obstruction has invalid invocation-admission evidence",
                        });
                            }
                            reconstructed_evaluations.insert(
                                *submission_id,
                                EchoOperationPreparationV1::Obstructed(obstruction.clone()),
                            );
                            None
                        } else {
                            let evaluation = reconstruct_action_evaluation_v1(
                                installed,
                                invocation_bytes,
                                obstruction.invocation_admission_maximum_budget(),
                                obstruction.invocation_admission_policy_id(),
                                obstruction.invocation_admission_id(),
                                parent_state,
                                policy_id,
                                RecordedGrantIndex {
                                    grants: &recovery.bounded_read_grants,
                                    positions: &recovery.echo_operation_action_positions,
                                }
                                .at(submission_id, correlation.head_key.worldline_id),
                            )
                            .ok_or(
                                TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                    detail: "obstructed Action evaluation cannot be reconstructed",
                                },
                            )?;
                            match &evaluation {
                        EchoOperationPreparationV1::Obstructed(reconstructed)
                            if reconstructed.has_same_predecision_evidence(obstruction) => {}
                        // C016 rule 5a: a fixed-only unit settles an
                        // invariant cause as its obstruction. The replay
                        // below refuses it in a unit that would have aborted.
                        EchoOperationPreparationV1::Violated(violator)
                            if violator
                                .obstruction
                                .has_same_predecision_evidence(obstruction) => {}
                        EchoOperationPreparationV1::Prepared(_)
                            if obstruction.kind()
                                == crate::EchoOperationObstructionKindV1::BudgetExceeded => {}
                        _ => {
                            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail:
                                    "obstruction evidence disagrees with reconstructed evaluation",
                            })
                        }
                    }
                            let prepared =
                                match &evaluation {
                                    EchoOperationPreparationV1::Effect(_) => return Err(
                                        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                            detail:
                                                "a fixed obstruction never re-derives as an effect",
                                        },
                                    ),
                                    EchoOperationPreparationV1::Prepared(prepared) => {
                                        Some(prepared.clone())
                                    }
                                    EchoOperationPreparationV1::Obstructed(_)
                                    | EchoOperationPreparationV1::Violated(_)
                                    | EchoOperationPreparationV1::BoundedRead(_)
                                    | EchoOperationPreparationV1::Void(_) => None,
                                };
                            reconstructed_evaluations.insert(*submission_id, evaluation);
                            prepared
                        }
                    }
                };
                if let Some(prepared) = reconstructed {
                    reconstructed_preparations.insert(*submission_id, prepared);
                }
                action_tick_members
                    .entry((
                        correlation.head_key,
                        correlation.worldline_tick_after,
                        correlation.commit_global_tick,
                        correlation.commit_hash,
                    ))
                    .or_default()
                    .push((*ingress_id, *submission_id));
            }
        }
    }
    let mut ordered_ticks = action_tick_members.into_iter().collect::<Vec<_>>();
    ordered_ticks.sort_by_key(|((head, tick, _, _), _)| (head.worldline_id, *tick, head.head_id));
    for ((head_key, worldline_tick_after, commit_global_tick, _), mut members) in ordered_ticks {
        members.sort_by_key(|(ingress_id, _)| *ingress_id);
        let tick_before = worldline_tick_after
            .as_u64()
            .checked_sub(1)
            .map(crate::WorldlineTick::from_raw)
            .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick has an impossible parent coordinate",
            })?;
        let transition = entries.get(&(head_key.worldline_id, tick_before)).ok_or(
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick has no recovered state transition",
            },
        )?;
        let policy_id = transition
            .patch
            .as_ref()
            .map(crate::WorldlineTickPatchV1::policy_id)
            .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick has no retained replay patch",
            })?;
        let frontier = runtime.worldlines().get(&head_key.worldline_id).ok_or(
            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick names an unavailable recovery worldline",
            },
        )?;
        let mut reconstructed_state = recovered_worldline_state_at(
            &mut recovered_states,
            recovered_provenance,
            head_key.worldline_id,
            frontier.state(),
            tick_before,
            "Action Tick parent state cannot be reconstructed",
            &mut work,
        )?
        .clone();
        #[cfg(any(test, feature = "host_test"))]
        work.note_states(
            recovered_states
                .values()
                .map(|(_, state)| state)
                .chain(std::iter::once(&reconstructed_state)),
        );
        let candidates = members
            .iter()
            .map(
                |(ingress_id, submission_id)| -> Result<_, TrustedRuntimeWalError> {
                    let outcome = outcomes.get(submission_id).ok_or(
                        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action Tick member has no recovered outcome",
                        },
                    )?;
                    let rule_id = match outcome {
                        EchoOperationActionOutcomeV1::Effect(_) => *effect_rule_ids
                            .get(submission_id)
                            .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "Action Tick member has no reconstructed evaluation",
                            })?,
                        EchoOperationActionOutcomeV1::Committed(receipt) => {
                            receipt.installed_operation_id().as_hash()
                        }
                        EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                            obstruction.installed_operation_id().as_hash()
                        }
                        EchoOperationActionOutcomeV1::Violated(_) => {
                            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "a violation never commits",
                            })
                        }
                        EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                            conflict.installed_operation_id.as_hash()
                        }
                        EchoOperationActionOutcomeV1::BoundedRead(_) => *bounded_read_rule_ids
                            .get(submission_id)
                            .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "Action Tick member has no reconstructed evaluation",
                            })?,
                    };
                    Ok(SchedulerEchoOperationCandidateV1 {
                        submission_id: *submission_id,
                        ingress_id: *ingress_id,
                        scope: *action_scopes.get(submission_id).ok_or(
                            TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "Action Tick member has no reconstructed scope",
                            },
                        )?,
                        rule_id,
                        preparation: reconstructed_evaluations
                            .get(submission_id)
                            .cloned()
                            .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                                detail: "Action Tick member has no reconstructed evaluation",
                            })?,
                    })
                },
            )
            .collect::<Result<Vec<_>, _>>()?;
        let state_root_before = reconstructed_state.state_root();
        // A recorded commit is replayed as a commit: whether its unit holds
        // a bounded read does not change a unit that committed. A violator
        // is the exception: beside a bounded read it aborts the unit (C016
        // N6-b), so such a commit is no record of the writer's.
        let violated = candidates.iter().any(|candidate| {
            matches!(
                candidate.preparation,
                EchoOperationPreparationV1::Violated(_)
            )
        });
        let violated_beside_a_bounded_read = violated
            && members
                .iter()
                .any(|(_, submission_id)| bounded_read_members.contains(submission_id));
        let crate::echo_operation::EchoOperationActionBatchSettlementV1::Commit(
            reconstructed_batch,
        ) = settle_action_batch_v1(
            candidates,
            head_key,
            &mut reconstructed_state,
            &mut crate::tick_patch::StateJournal::default(),
            state_root_before,
            commit_global_tick,
            policy_id,
            violated_beside_a_bounded_read,
        )
        .map_err(|_| TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "Action Tick composition cannot be reconstructed",
        })?
        else {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick composition cannot be reconstructed",
            });
        };
        #[cfg(any(test, feature = "host_test"))]
        work.note_states(
            recovered_states
                .values()
                .map(|(_, state)| state)
                .chain(std::iter::once(&reconstructed_state)),
        );
        let replayed_patch_digest = reconstructed_batch.patch.digest();
        let member_positions = reconstructed_batch
            .outcomes
            .iter()
            .enumerate()
            .map(|(position, (submission_id, _))| {
                (*submission_id, u64::try_from(position).unwrap_or(u64::MAX))
            })
            .collect::<BTreeMap<_, _>>();
        for (submission_id, observation) in reconstructed_batch.observations {
            work.observations.insert_recovered(
                submission_id,
                observation,
                commit_global_tick.as_u64(),
                member_positions.get(&submission_id).copied().unwrap_or(0),
            );
        }
        let reconstructed_outcomes = reconstructed_batch
            .outcomes
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        if members.iter().any(|(_, submission_id)| {
            reconstructed_outcomes.get(submission_id) != outcomes.get(submission_id).copied()
        }) {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action outcome disagrees with reconstructed Tick composition",
            });
        }
        let ordered_rule_ids = members
            .iter()
            .map(|(_, submission_id)| match outcomes.get(submission_id) {
                Some(EchoOperationActionOutcomeV1::Effect(_)) => effect_rule_ids
                    .get(submission_id)
                    .copied()
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action Tick member has no reconstructed evaluation",
                    }),
                Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                    Ok(receipt.installed_operation_id().as_hash())
                }
                Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) => {
                    Ok(obstruction.installed_operation_id().as_hash())
                }
                Some(EchoOperationActionOutcomeV1::Violated(_)) => {
                    Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "a violation never commits",
                    })
                }
                Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) => {
                    Ok(conflict.installed_operation_id.as_hash())
                }
                Some(EchoOperationActionOutcomeV1::BoundedRead(_)) => bounded_read_rule_ids
                    .get(submission_id)
                    .copied()
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "Action Tick member has no reconstructed evaluation",
                    }),
                None => Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                    detail: "Action Tick member has no recovered outcome",
                }),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let applied_preparations = members
            .iter()
            .filter_map(|(_, submission_id)| {
                if matches!(
                    outcomes.get(submission_id),
                    Some(EchoOperationActionOutcomeV1::Committed(_))
                ) {
                    reconstructed_preparations
                        .get(submission_id)
                        .map(Box::as_ref)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let reconstructed_patch = action_batch_patch_from_preparations_v1(
            policy_id,
            &ordered_rule_ids,
            &applied_preparations,
        );
        // A Tick holding an effect is checked against the composite patch
        // its replayed settlement produced, which composes effect patches
        // too (flyingrobots/echo#1227).
        let holds_effect = members.iter().any(|(_, submission_id)| {
            matches!(
                outcomes.get(submission_id),
                Some(EchoOperationActionOutcomeV1::Effect(_))
            )
        });
        let reconstructed_digest = if holds_effect {
            replayed_patch_digest
        } else {
            reconstructed_patch.digest()
        };
        if reconstructed_digest != transition.expected.patch_digest {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "Action Tick patch omits or alters a reconstructed applied member",
            });
        }
        // A Tick holding an effect has had every blocker checked already:
        // the replayed settlement above reserves effect keys too, and its
        // outcomes, blockers included, equal the recorded ones (#1279).
        // This recomputation knows only fixed footprints.
        for (index, (_, submission_id)) in members.iter().enumerate().filter(|_| !holds_effect) {
            let Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) =
                outcomes.get(submission_id)
            else {
                continue;
            };
            let candidate = reconstructed_preparations.get(submission_id).ok_or(
                TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                    detail: "conflicting Action has no reconstructed preparation",
                },
            )?;
            let mut expected_blockers = Vec::new();
            for (earlier_index, (_, earlier_submission_id)) in members[..index].iter().enumerate() {
                if !matches!(
                    outcomes.get(earlier_submission_id),
                    Some(EchoOperationActionOutcomeV1::Committed(_))
                ) {
                    continue;
                }
                let earlier = reconstructed_preparations
                    .get(earlier_submission_id)
                    .ok_or(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                        detail: "committed Action has no reconstructed preparation",
                    })?;
                if crate::engine_impl::footprints_conflict(
                    candidate.actual_footprint(),
                    earlier.actual_footprint(),
                ) {
                    expected_blockers.push(u32::try_from(earlier_index).map_err(|_| {
                        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                            detail: "Action Tick has too many members to index",
                        }
                    })?);
                }
            }
            if !conflict_blockers_agree_v1(&expected_blockers, &conflict.blocked_by) {
                return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                    detail: "conflicting Action blockers disagree with reconstructed footprints",
                });
            }
        }
    }
    Ok(work)
}

fn evaluation_basis_matches_recovered_coordinate(
    basis: EchoOperationEvaluationBasisV1,
    entries: &BTreeMap<(crate::WorldlineId, crate::WorldlineTick), &ProvenanceEntry>,
) -> bool {
    if basis.worldline_tick() == crate::WorldlineTick::ZERO {
        return basis.commit_global_tick().is_none()
            && basis.commit_id()
                == crate::echo_operation::genesis_commit_id(
                    basis.writer_head(),
                    basis.state_root(),
                );
    }
    let Some(parent_tick) = basis.worldline_tick().as_u64().checked_sub(1) else {
        return false;
    };
    entries
        .get(&(
            basis.writer_head().worldline_id,
            crate::WorldlineTick::from_raw(parent_tick),
        ))
        .is_some_and(|parent| {
            // A native fork preserves the source writer's head in its copied
            // prefix. The next writer need not have authored the parent commit.
            parent.worldline_id == basis.writer_head().worldline_id
                && parent.expected.state_root == basis.state_root()
                && parent.expected.commit_hash == basis.commit_id()
                && basis.commit_global_tick() == Some(parent.commit_global_tick)
        })
}

fn validate_operation_receipt_state_delta(
    receipt: &EchoOperationReceiptV1,
    state_delta: &WalRuntimeStateDeltaRecord,
    installed: &InstalledEchoOperation,
) -> Result<(), TrustedRuntimeWalError> {
    let entry = state_delta.provenance_entry();
    let basis = receipt.evaluation_basis();
    let expected_rule_id = receipt.installed_operation_id().as_hash();
    let patch_binds_installation = entry.patch.as_ref().is_some_and(|patch| {
        patch.rule_pack_id() == expected_rule_id
            && receipt.committed_patch_digest() == Some(patch.patch_digest)
    });
    let tick_binds_installation = entry
        .patch
        .as_ref()
        .zip(entry.tick_receipt.as_ref())
        .is_some_and(|(patch, tick_receipt)| {
            operation_tick_binds_patch_v1(
                tick_receipt,
                patch,
                expected_rule_id,
                installed.program(),
            )
        });
    let worldline_tick_after = entry
        .worldline_tick
        .checked_add(1)
        .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?;
    if state_delta.contract().is_some()
        || entry.event_kind != crate::ProvenanceEventKind::LocalCommit
        || entry.worldline_id != basis.writer_head().worldline_id
        || entry.head_key != Some(basis.writer_head())
        || entry.worldline_tick != basis.worldline_tick()
        || receipt.tick_receipt_digest() != state_delta.receipt_digest()
        || entry
            .tick_receipt
            .as_ref()
            .is_none_or(|tick_receipt| tick_receipt.digest() != state_delta.receipt_digest())
        || !patch_binds_installation
        || !tick_binds_installation
        || receipt.commit_id() != entry.expected.commit_hash
        || receipt.state_root_after() != entry.expected.state_root
        || receipt.committed_patch_digest() != Some(entry.expected.patch_digest)
        || receipt.commit_global_tick() != Some(entry.commit_global_tick)
        || receipt.worldline_tick_after() != worldline_tick_after
    {
        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "typed operation receipt disagrees with replayable provenance",
        });
    }
    let parent_matches_basis = if basis.worldline_tick() == crate::WorldlineTick::ZERO {
        entry.parents.is_empty()
            && basis.commit_global_tick().is_none()
            && basis.commit_id()
                == crate::echo_operation::genesis_commit_id(basis.writer_head(), basis.state_root())
    } else {
        let Some(parent_tick) = basis.worldline_tick().as_u64().checked_sub(1) else {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "operation receipt has an impossible non-genesis basis tick",
            });
        };
        matches!(
            entry.parents.as_slice(),
            [parent]
                if parent.worldline_id == basis.writer_head().worldline_id
                    && parent.worldline_tick == crate::WorldlineTick::from_raw(parent_tick)
                    && parent.commit_hash == basis.commit_id()
        )
    };
    if !parent_matches_basis {
        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "typed operation receipt basis disagrees with provenance parents",
        });
    }
    Ok(())
}

fn validate_operation_receipt_parent_material(
    basis: EchoOperationEvaluationBasisV1,
    entry: &ProvenanceEntry,
    provenance_by_coordinate: &BTreeMap<
        (crate::WorldlineId, crate::WorldlineTick),
        &ProvenanceEntry,
    >,
) -> Result<(), TrustedRuntimeWalError> {
    if basis.worldline_tick() == crate::WorldlineTick::ZERO {
        return Ok(());
    }
    let parent_tick = basis.worldline_tick().as_u64().checked_sub(1).ok_or(
        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "operation receipt has an impossible non-genesis basis tick",
        },
    )?;
    let parent_coordinate = (
        basis.writer_head().worldline_id,
        crate::WorldlineTick::from_raw(parent_tick),
    );
    let parent = provenance_by_coordinate.get(&parent_coordinate).ok_or(
        TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "operation receipt basis has no retained parent provenance",
        },
    )?;
    let parent_matches_basis = entry.parents.as_slice() == [parent.as_ref()]
        && parent.expected.state_root == basis.state_root()
        && parent.expected.commit_hash == basis.commit_id()
        && basis.commit_global_tick() == Some(parent.commit_global_tick);
    if !parent_matches_basis {
        return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
            detail: "operation receipt basis disagrees with retained parent provenance",
        });
    }
    Ok(())
}

struct RecoveredRuntimeStateMaterial {
    provenance_entries: Vec<ProvenanceEntry>,
    receipt_correlations: Vec<ReceiptCorrelationPersistenceRecord>,
    echo_operation_action_outcomes: Vec<(Hash, Hash, EchoOperationActionOutcomeV1)>,
    echo_operation_action_decisions: BTreeMap<Hash, WalTickDecision>,
    echo_operation_action_installation_order: RecoveredEchoOperationActionInstallationOrder,
    missing_runtime_state_deltas: Vec<Hash>,
}

fn recover_runtime_state_delta_material(
    report: &RecoveryScanReport,
) -> Result<RecoveredRuntimeStateMaterial, TrustedRuntimeWalError> {
    let mut entries_by_coordinate = BTreeMap::new();
    let mut correlations_by_submission = BTreeMap::new();
    let mut action_outcomes_by_submission = BTreeMap::new();
    let mut action_decisions_by_submission = BTreeMap::new();
    let mut action_installation_count_before_tick = BTreeMap::new();
    let mut installation_ordinals = BTreeMap::new();
    let mut submission_by_ticket = BTreeMap::new();
    let mut missing = Vec::new();
    for transaction in &report.transactions {
        if transaction.commit.transaction_kind
            == WalTransactionKind::ExecutableOperationInstallation
        {
            let (installed, _) = operation_installation_from_transaction(transaction)?;
            let next_ordinal = installation_ordinals.len();
            installation_ordinals
                .entry(installed.package_id())
                .or_insert(next_ordinal);
            continue;
        }
        if transaction.commit.transaction_kind == WalTransactionKind::ExecutableOperationTick {
            let (_, state_delta, _) = operation_tick_records_from_transaction(transaction)?;
            let entry = state_delta.provenance_entry().clone();
            let coordinate = (entry.worldline_id, entry.worldline_tick);
            if entries_by_coordinate.contains_key(&coordinate) {
                return Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict {
                    worldline_id: entry.worldline_id,
                    worldline_tick: entry.worldline_tick,
                });
            }
            entries_by_coordinate.insert(coordinate, entry);
            continue;
        }
        if transaction.commit.transaction_kind != WalTransactionKind::SchedulerTick
            || is_action_attempt_transaction(transaction)
            || slot_tick::is_slot(transaction)
        {
            continue;
        }
        let (records, _, _) = tick_record_batch_from_transaction(transaction)?;
        let state_delta_frame = required_unique_transaction_frame(
            transaction,
            WalRecordKind::RuntimeStateDeltaRecorded,
        )?;
        if state_delta_frame.payload.canonical_bytes.len() == core::mem::size_of::<Hash>() {
            missing.extend(
                records
                    .iter()
                    .map(|(receipt, _, _)| receipt.receipt_ref.identity_digest()),
            );
            continue;
        }
        let state_delta = WalRuntimeStateDeltaRecord::from_payload_bytes(
            &state_delta_frame.payload.canonical_bytes,
        )?;
        if records.iter().any(|(receipt, _, _)| {
            state_delta.receipt_digest() != receipt.receipt_ref.receipt_content_digest
        }) {
            return Err(RetainedProvenanceError::Inconsistent("state-delta receipt").into());
        }
        let entry = state_delta.provenance_entry().clone();
        let head_key = entry
            .head_key
            .ok_or(RetainedProvenanceError::MissingHeadKey)?;
        let coordinate = (entry.worldline_id, entry.worldline_tick);
        if entries_by_coordinate.contains_key(&coordinate) {
            return Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict {
                worldline_id: entry.worldline_id,
                worldline_tick: entry.worldline_tick,
            });
        }
        for (receipt, wal_correlation, action_outcome) in records {
            let expected_receipt_ref = crate::CausalTickReceiptRef {
                worldline_id: entry.worldline_id,
                worldline_tick_after: entry
                    .worldline_tick
                    .checked_add(1)
                    .ok_or(RetainedProvenanceError::Inconsistent("worldline tick"))?,
                commit_global_tick: entry.commit_global_tick,
                commit_hash: entry.expected.commit_hash,
                submission_id: receipt.receipt_ref.submission_id,
                ticket_digest: receipt.receipt_ref.ticket_digest,
                receipt_content_digest: state_delta.receipt_digest(),
            };
            if receipt.receipt_ref != expected_receipt_ref {
                return Err(RetainedProvenanceError::Inconsistent("causal receipt ref").into());
            }
            let persistence = ReceiptCorrelationPersistenceRecord {
                submission_id: receipt.receipt_ref.submission_id,
                ticket_digest: receipt.receipt_ref.ticket_digest,
                causal_receipt_ref: receipt.receipt_ref,
                head_key,
                commit_global_tick: entry.commit_global_tick,
                worldline_tick_after: receipt.receipt_ref.worldline_tick_after,
                tick_receipt_digest: receipt.receipt_ref.receipt_content_digest,
                commit_hash: entry.expected.commit_hash,
                contract: state_delta.contract().cloned(),
                causal_parent_receipts: wal_correlation.causal_parent_receipts,
            };
            if correlations_by_submission
                .get(&receipt.receipt_ref.submission_id)
                .is_some_and(|existing| existing != &persistence)
            {
                return Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict {
                    worldline_id: entry.worldline_id,
                    worldline_tick: entry.worldline_tick,
                });
            }
            if submission_by_ticket
                .insert(
                    receipt.receipt_ref.ticket_digest,
                    receipt.receipt_ref.submission_id,
                )
                .is_some_and(|existing| existing != receipt.receipt_ref.submission_id)
            {
                return Err(TrustedRuntimeWalError::RuntimeStateDeltaConflict {
                    worldline_id: entry.worldline_id,
                    worldline_tick: entry.worldline_tick,
                });
            }
            correlations_by_submission.insert(receipt.receipt_ref.submission_id, persistence);
            if let Some((submission_id, ingress_id, outcome)) = action_outcome {
                let decision_conflicts = action_decisions_by_submission
                    .get(&submission_id)
                    .is_some_and(|existing| *existing != receipt.decision);
                if submission_id != receipt.receipt_ref.submission_id
                    || action_outcomes_by_submission
                        .get(&submission_id)
                        .is_some_and(|existing| existing != &(ingress_id, outcome.clone()))
                    || decision_conflicts
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
                action_decisions_by_submission.insert(submission_id, receipt.decision);
                action_outcomes_by_submission.insert(submission_id, (ingress_id, outcome));
                action_installation_count_before_tick
                    .insert(submission_id, installation_ordinals.len());
            }
        }
        entries_by_coordinate.insert(coordinate, entry);
    }
    let mut entries = entries_by_coordinate.into_values().collect::<Vec<_>>();
    entries.sort_by_key(|entry| {
        (
            entry.commit_global_tick,
            entry.worldline_id,
            entry.worldline_tick,
        )
    });
    let mut correlations = correlations_by_submission.into_values().collect::<Vec<_>>();
    correlations.sort_by_key(|correlation| {
        (
            correlation.commit_global_tick,
            correlation.head_key,
            correlation.worldline_tick_after,
            correlation.submission_id,
        )
    });
    missing.sort_unstable();
    missing.dedup();
    let mut echo_operation_action_outcomes = action_outcomes_by_submission
        .into_iter()
        .map(|(submission_id, (ingress_id, outcome))| (submission_id, ingress_id, outcome))
        .collect::<Vec<_>>();
    echo_operation_action_outcomes.sort_by_key(|(_, ingress_id, _)| *ingress_id);
    Ok(RecoveredRuntimeStateMaterial {
        provenance_entries: entries,
        receipt_correlations: correlations,
        echo_operation_action_outcomes,
        echo_operation_action_decisions: action_decisions_by_submission,
        echo_operation_action_installation_order: RecoveredEchoOperationActionInstallationOrder {
            package_ordinals: installation_ordinals,
            installation_count_before_tick: action_installation_count_before_tick,
        },
        missing_runtime_state_deltas: missing,
    })
}

fn validate_recovered_causal_parent_evidence(
    witnessed_submissions: &WitnessedSubmissionPersistenceSnapshot,
    receipt_correlations: &[ReceiptCorrelationPersistenceRecord],
) -> Result<(), TrustedRuntimeWalError> {
    let envelopes_by_submission = witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, &record.envelope))
        .collect::<BTreeMap<_, _>>();
    for correlation in receipt_correlations {
        let Some(envelope) = envelopes_by_submission.get(&correlation.submission_id) else {
            continue;
        };
        if correlation.causal_parent_receipts != envelope.canonical_causal_parent_receipt_refs() {
            return Err(
                TrustedRuntimeWalError::ReceiptCorrelationCausalParentsMismatch {
                    submission_id: correlation.submission_id,
                    receipt_ref_digest: correlation.causal_receipt_ref.identity_digest(),
                },
            );
        }
    }
    Ok(())
}

/// The log's durable grant records and the position of each Action's
/// attempt record, which every recovery path re-admits a bounded read
/// against (C016 V8).
#[derive(Clone, Copy)]
struct RecordedGrantIndex<'a> {
    grants: &'a BTreeMap<Hash, (usize, EchoBoundedReadGrantV1)>,
    positions: &'a BTreeMap<Hash, usize>,
}

impl<'a> RecordedGrantIndex<'a> {
    fn at(
        self,
        submission_id: &Hash,
        worldline: crate::WorldlineId,
    ) -> crate::echo_operation::RecordedBoundedReadGrantsV1<'a> {
        crate::echo_operation::RecordedBoundedReadGrantsV1 {
            grants: self.grants,
            attempt_position: self.positions.get(submission_id).copied().unwrap_or(0),
            worldline,
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the log-only check reads every recovered index it cross-checks"
)]
fn validate_recovered_echo_operation_action_outcomes(
    witnessed_submissions: &WitnessedSubmissionPersistenceSnapshot,
    receipt_correlations: &[ReceiptCorrelationPersistenceRecord],
    provenance_entries: &[ProvenanceEntry],
    installed_echo_operations: &[InstalledEchoOperation],
    outcomes: &[(Hash, Hash, EchoOperationActionOutcomeV1)],
    decisions: &BTreeMap<Hash, WalTickDecision>,
    installation_order: &RecoveredEchoOperationActionInstallationOrder,
    recorded_grants: RecordedGrantIndex<'_>,
) -> Result<RecoveredEchoOperationActionOutcomeValidationMetrics, TrustedRuntimeWalError> {
    #[allow(unused_mut)]
    let mut metrics = RecoveredEchoOperationActionOutcomeValidationMetrics::default();
    let envelopes = witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, &record.envelope))
        .collect::<BTreeMap<_, _>>();
    let submissions = witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, &record.submission))
        .collect::<BTreeMap<_, _>>();
    let correlations = receipt_correlations
        .iter()
        .map(|correlation| (correlation.submission_id, correlation))
        .collect::<BTreeMap<_, _>>();
    let provenance = provenance_entries
        .iter()
        .filter_map(|entry| {
            Some((
                (
                    entry.head_key?,
                    entry.worldline_tick.checked_add(1)?,
                    entry.commit_global_tick,
                    entry.expected.commit_hash,
                ),
                entry,
            ))
        })
        .collect::<BTreeMap<_, _>>();
    let installed_by_package = installed_echo_operations
        .iter()
        .map(|installed| (installed.package_id(), installed))
        .collect::<BTreeMap<_, _>>();
    let mut outcomes_by_tick = BTreeMap::<
        (
            crate::WriterHeadKey,
            crate::WorldlineTick,
            crate::GlobalTick,
            Hash,
        ),
        Vec<(
            Hash,
            &EchoOperationActionOutcomeV1,
            &ReceiptCorrelationPersistenceRecord,
            crate::echo_operation::EchoOperationActionInvocationEvidenceV1,
        )>,
    >::new();
    for (submission_id, ingress_id, outcome) in outcomes {
        if decisions.get(submission_id) != Some(&wal_tick_decision_for_action_outcome(outcome)) {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        let envelope = envelopes
            .get(submission_id)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        let submission = submissions
            .get(submission_id)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        let correlation = correlations
            .get(submission_id)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        let invocation_bytes = echo_operation_action_invocation_bytes_v1(envelope)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        let invocation = inspect_action_invocation_v1(invocation_bytes)
            .map_err(|_| TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        #[cfg(any(test, feature = "host_test"))]
        {
            metrics.indexed_package_lookups += 1;
        }
        let installed = installed_by_package
            .get(&invocation.package_id)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        #[cfg(any(test, feature = "host_test"))]
        {
            metrics.installation_order_lookups += 2;
        }
        let installed_before_tick = installation_order
            .installation_count_before_tick
            .get(submission_id)
            .zip(
                installation_order
                    .package_ordinals
                    .get(&invocation.package_id),
            )
            .is_some_and(|(count, ordinal)| ordinal < count);
        if !installed_before_tick {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        if envelope.ingress_id() != *ingress_id {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        if !commit_can_hold_v1(invocation.kind, outcome) {
            return Err(TrustedRuntimeWalError::EchoOperationExecutionMismatch {
                detail: "an Action outcome is not one that its kind of member can have",
            });
        }
        let invocation_admission_id = match outcome {
            EchoOperationActionOutcomeV1::Committed(receipt) => {
                Some(receipt.invocation_admission_id())
            }
            EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                Some(obstruction.invocation_admission_id())
            }
            EchoOperationActionOutcomeV1::Violated(_) => {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            }
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                Some(conflict.invocation_admission_id)
            }
            // An effect's outcome retains its admission evidence, which
            // parent-state validation re-admits (#1279 Baker Street F-6).
            EchoOperationActionOutcomeV1::Effect(result) => Some(result.invocation_admission_id()),
            // A bounded read's non-committing arm carries no admission
            // evidence (C016 Table 66); the ticket is the correlation's,
            // and parent-state validation re-derives the outcome.
            EchoOperationActionOutcomeV1::BoundedRead(_) => None,
        };
        if correlation.ticket_digest != correlation.causal_receipt_ref.ticket_digest
            || invocation_admission_id.is_some_and(|admission_id| {
                correlation.ticket_digest
                    != echo_operation_action_admission_digest_from_parts(
                        submission,
                        invocation.package_id,
                        installed.installed_operation_id(),
                        admission_id,
                    )
            })
        {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        match outcome {
            EchoOperationActionOutcomeV1::Committed(receipt) => {
                if validate_receipt_installation_v1(receipt, installed).is_err()
                    || validate_receipt_application_result_v1(receipt, installed, invocation_bytes)
                        .is_err()
                    || receipt.tick_receipt_digest() != correlation.tick_receipt_digest
                    || receipt.commit_id() != correlation.commit_hash
                    || receipt.commit_global_tick() != Some(correlation.commit_global_tick)
                    || receipt.worldline_tick_after() != correlation.worldline_tick_after
                    || receipt.evaluation_basis().writer_head() != correlation.head_key
                    || receipt.package_id() != invocation.package_id
                    || receipt.invocation_id() != invocation.invocation_id
                    || receipt.invocation_bytes_digest() != invocation.invocation_bytes_digest
                    || receipt.evaluation_basis() != invocation.evaluation_basis
                    || receipt.terminal_posture() != EchoOperationTerminalPostureV1::Committed
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
            }
            EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                if obstruction.installed_operation_id() != installed.installed_operation_id()
                    || obstruction.package_id() != invocation.package_id
                    || !action_admission_evidence_matches_v1(
                        installed,
                        invocation_bytes,
                        obstruction.invocation_admission_maximum_budget(),
                        obstruction.invocation_admission_policy_id(),
                        obstruction.invocation_admission_id(),
                    )
                    || obstruction.invocation_id() != invocation.invocation_id
                    || obstruction.evaluation_basis_id() != invocation.evaluation_basis.identity()
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
            }
            EchoOperationActionOutcomeV1::Violated(_) => {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
            }
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                if conflict.package_id != invocation.package_id
                    || conflict.installed_operation_id != installed.installed_operation_id()
                    || !action_admission_evidence_matches_v1(
                        installed,
                        invocation_bytes,
                        conflict.invocation_admission_maximum_budget,
                        conflict.invocation_admission_policy_id,
                        conflict.invocation_admission_id,
                    )
                    || conflict.evaluation_basis_id != invocation.evaluation_basis.identity()
                    // V3: the preparation and invocation identities are
                    // bound to the member's retained invocation.
                    || (v3_enforced()
                        && (!action_preparation_identity_matches_v1(
                            conflict.private_evaluation_id,
                            conflict.prepared_patch_digest,
                            conflict.prepared_result_id,
                            conflict.preparation_id,
                        ) || conflict.invocation_id != invocation.invocation_id))
                    || !conflict_blockers_are_ordered_v1(&conflict.blocked_by)
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
            }
            // C016 Table 69: the arm's invocation and basis are the retained
            // invocation's, and it was decided in this commit. Its result is
            // re-derived at the commit's parent (parent-state validation).
            EchoOperationActionOutcomeV1::BoundedRead(result) => {
                if !bounded_read_arm_binds_invocation_v1(result.arm(), &invocation)
                    || !matches!(
                        result.coordinate(),
                        Some(crate::EchoOperationActionCoordinateV1::Commit(_))
                    )
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
            }
            // An effect's outcome binds its invocation and was decided in
            // this commit; its arm is re-derived at the commit's parent
            // (parent-state validation, flyingrobots/echo#1227).
            EchoOperationActionOutcomeV1::Effect(result) => {
                if result.invocation_id() != invocation.invocation_id.as_hash()
                    || !matches!(
                        result.coordinate(),
                        Some(crate::EchoOperationActionCoordinateV1::Commit(_))
                    )
                {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                }
            }
        }
        // The log alone attests that a bounded read was lawfully admitted:
        // it is re-admitted against the grant recorded before its attempt
        // (C016 V8), whatever its outcome.
        if invocation.kind == crate::echo_operation::EchoOperationInvocationKind::BoundedRead {
            let (maximum, policy_id, admission_id) = match outcome {
                EchoOperationActionOutcomeV1::Committed(receipt) => (
                    receipt.retained_invocation_admission_maximum_budget(),
                    receipt.retained_invocation_admission_policy_id(),
                    receipt.invocation_admission_id(),
                ),
                EchoOperationActionOutcomeV1::Obstructed(obstruction) => (
                    obstruction.invocation_admission_maximum_budget(),
                    obstruction.invocation_admission_policy_id(),
                    obstruction.invocation_admission_id(),
                ),
                EchoOperationActionOutcomeV1::Violated(_)
                | EchoOperationActionOutcomeV1::Effect(_) => {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
                }
                EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => (
                    conflict.invocation_admission_maximum_budget,
                    conflict.invocation_admission_policy_id,
                    conflict.invocation_admission_id,
                ),
                // Re-derived at the parent under the grant resolved at its
                // position, which fails closed (parent-state validation).
                EchoOperationActionOutcomeV1::BoundedRead(_) => {
                    outcomes_by_tick
                        .entry((
                            correlation.head_key,
                            correlation.worldline_tick_after,
                            correlation.commit_global_tick,
                            correlation.commit_hash,
                        ))
                        .or_default()
                        .push((*ingress_id, outcome, correlation, invocation));
                    continue;
                }
            };
            if crate::echo_operation::readmit_recorded_action_v1(
                installed,
                invocation_bytes,
                maximum,
                policy_id,
                admission_id,
                recorded_grants.at(submission_id, correlation.head_key.worldline_id),
            )
            .is_none()
            {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
            }
        }
        outcomes_by_tick
            .entry((
                correlation.head_key,
                correlation.worldline_tick_after,
                correlation.commit_global_tick,
                correlation.commit_hash,
            ))
            .or_default()
            .push((*ingress_id, outcome, correlation, invocation));
    }
    for (tick_coordinate, mut group) in outcomes_by_tick {
        let entry = provenance
            .get(&tick_coordinate)
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        let tick_receipt = entry
            .tick_receipt
            .as_ref()
            .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
        group.sort_by_key(|(ingress_id, _, _, _)| *ingress_id);
        if group.len() != tick_receipt.entries().len() {
            return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
        }
        let committed_receipts = group
            .iter()
            .filter_map(|(_, outcome, _, _)| match outcome {
                EchoOperationActionOutcomeV1::Committed(receipt) => Some(receipt.as_ref()),
                EchoOperationActionOutcomeV1::Obstructed(_)
                | EchoOperationActionOutcomeV1::BoundedRead(_)
                | EchoOperationActionOutcomeV1::RejectedFootprintConflict(_)
                | EchoOperationActionOutcomeV1::Violated(_)
                | EchoOperationActionOutcomeV1::Effect(_) => None,
            })
            .collect::<Vec<_>>();
        if !committed_receipts.is_empty() {
            let expected_composition_digest = action_batch_composition_digest_from_receipts_v1(
                &committed_receipts,
                entry.expected.patch_digest,
            );
            if committed_receipts
                .iter()
                .any(|receipt| receipt.composition_digest() != Some(expected_composition_digest))
            {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
            }
        }
        for (index, (_, outcome, correlation, invocation)) in group.into_iter().enumerate() {
            if entry.commit_global_tick != correlation.commit_global_tick
                || entry.head_key != Some(correlation.head_key)
                || entry.worldline_id != correlation.head_key.worldline_id
                || tick_receipt.digest() != correlation.tick_receipt_digest
            {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
            }
            let tick_entry = tick_receipt
                .entries()
                .get(index)
                .ok_or(TrustedRuntimeWalError::SchedulerTickBatchMismatch)?;
            let blockers = tick_receipt.blocked_by(index);
            // This log-only check has no worldline state, so it cannot know
            // a bounded read's root warp `R`: it checks the scope the shared
            // derivation gives on the recorded warp, which binds `NodeId(I)`
            // to the retained invocation. Parent-state reconstruction checks
            // `R` against the deciding head's worldline (C006).
            if !crate::echo_operation::log_action_scope_attested_v1(&invocation, tick_entry) {
                return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
            }
            match outcome {
                EchoOperationActionOutcomeV1::Committed(receipt) => {
                    if tick_entry.disposition != TickReceiptDisposition::Applied
                        || !blockers.is_empty()
                        || tick_entry.rule_id != receipt.installed_operation_id().as_hash()
                        || receipt.state_root_after() != entry.expected.state_root
                        || receipt.committed_patch_digest() != Some(entry.expected.patch_digest)
                        || !receipt.decision_coordinate().is_some_and(|coordinate| {
                            action_decision_coordinate_matches_correlation_v1(
                                coordinate,
                                correlation,
                                index,
                            )
                        })
                    {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                }
                EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
                    let decision_coordinate_matches =
                        obstruction.decision_coordinate().is_some_and(|coordinate| {
                            action_decision_coordinate_matches_correlation_v1(
                                coordinate,
                                correlation,
                                index,
                            )
                        });
                    if tick_entry.disposition
                        != TickReceiptDisposition::Rejected(
                            TickReceiptRejection::ExecutableOperationObstruction,
                        )
                        || !blockers.is_empty()
                        || tick_entry.rule_id != obstruction.installed_operation_id().as_hash()
                        || !decision_coordinate_matches
                    {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                }
                EchoOperationActionOutcomeV1::Violated(_) => {
                    return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
                }
                EchoOperationActionOutcomeV1::Effect(result) => {
                    let decision_coordinate_matches = match result.coordinate() {
                        Some(crate::EchoOperationActionCoordinateV1::Commit(coordinate)) => {
                            action_decision_coordinate_matches_correlation_v1(
                                coordinate,
                                correlation,
                                index,
                            )
                        }
                        _ => false,
                    };
                    let expected = if matches!(
                        result.arm(),
                        crate::EchoOperationEffectArmV1::Committed { .. }
                    ) {
                        TickReceiptDisposition::Applied
                    } else {
                        TickReceiptDisposition::Rejected(
                            TickReceiptRejection::ExecutableOperationObstruction,
                        )
                    };
                    if tick_entry.disposition != expected
                        || !blockers.is_empty()
                        || !decision_coordinate_matches
                    {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                }
                EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
                    let decision_coordinate_matches =
                        conflict.decision_coordinate().is_some_and(|coordinate| {
                            action_decision_coordinate_matches_correlation_v1(
                                coordinate,
                                correlation,
                                index,
                            )
                        });
                    if tick_entry.disposition
                        != TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict)
                        || tick_entry.rule_id != conflict.installed_operation_id.as_hash()
                        || !conflict_blockers_agree_v1(blockers, &conflict.blocked_by)
                        || !decision_coordinate_matches
                    {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                }
                EchoOperationActionOutcomeV1::BoundedRead(result) => {
                    let decision_coordinate_matches = match result.coordinate() {
                        Some(crate::EchoOperationActionCoordinateV1::Commit(coordinate)) => {
                            action_decision_coordinate_matches_correlation_v1(
                                coordinate,
                                correlation,
                                index,
                            )
                        }
                        _ => false,
                    };
                    if tick_entry.disposition
                        != TickReceiptDisposition::Rejected(
                            TickReceiptRejection::ExecutableOperationObstruction,
                        )
                        || !blockers.is_empty()
                        || !decision_coordinate_matches
                    {
                        return Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch);
                    }
                }
            }
        }
    }
    Ok(metrics)
}

/// C016 Table 69: a bounded-read arm's invocation (tags 5 to 8) and basis
/// (tags 5 and 8) are those of the member's retained invocation.
fn bounded_read_arm_binds_invocation_v1(
    arm: &crate::EchoOperationBoundedReadArmV1,
    invocation: &crate::echo_operation::EchoOperationActionInvocationEvidenceV1,
) -> bool {
    arm.invocation_id() == invocation.invocation_id
        && match arm {
            crate::EchoOperationBoundedReadArmV1::RefusedStale {
                evaluation_basis_id,
                ..
            }
            | crate::EchoOperationBoundedReadArmV1::ReadOutsideAperture {
                evaluation_basis_id,
                ..
            } => *evaluation_basis_id == invocation.evaluation_basis.identity(),
            crate::EchoOperationBoundedReadArmV1::Failed { .. }
            | crate::EchoOperationBoundedReadArmV1::RefusedOutsideKeys { .. } => true,
        }
}

/// What recovery publishes for the attempt records it accepts: each
/// terminal member's outcome, the observation of each evaluated arm, and
/// the next attempt sequence (ruling C016 N1 rule 5).
#[derive(Default)]
struct RecoveredActionAttemptOutcomesV1 {
    outcomes: Vec<(Hash, Hash, EchoOperationActionOutcomeV1)>,
    next_sequence: u64,
}

/// Validates every attempt record at its log position and returns what it
/// publishes (ruling C016 N1 rule 7 and N4).
///
/// Re-derived (N4 rule 1): a bounded read's `Failed` and
/// `RefusedOutsideKeys` arms with their observation and coverage evidence,
/// the address of an aperture stop, and a fixed language-class result, each
/// by the function the writer calls, at the frozen parent. Attested by the
/// log, with its bindings and predicates validated (Table 70): stale refusals
/// (V4), aperture stops (V5, V7), fixed host refusals (V1, V2's basis
/// comparison), the void members, and each member's admission, grant and
/// ticket. An abort record has no writer until flyingrobots/echo#1087, so no
/// production writer emits one and recovery refuses it (N4 rule 6, general
/// rule).
#[allow(clippy::too_many_lines)]
fn validate_recovered_action_attempts(
    runtime: &WorldlineRuntime,
    recovered_provenance: &ProvenanceService,
    recovery: &TrustedRuntimeWalRecovery,
    engine_policy_id: u32,
    observations: &mut ObservationStore,
) -> Result<RecoveredActionAttemptOutcomesV1, TrustedRuntimeWalError> {
    use crate::echo_operation::action_record as arm;
    let policy_id = engine_policy_id;
    let refuse =
        |detail: &'static str| TrustedRuntimeWalError::EchoOperationExecutionMismatch { detail };
    let mut published = RecoveredActionAttemptOutcomesV1::default();
    if recovery.action_attempts.is_empty() {
        return Ok(published);
    }
    let submissions = recovery
        .witnessed_submissions
        .records()
        .iter()
        .map(|record| (record.submission.submission_id, record))
        .collect::<BTreeMap<_, _>>();
    let installations = recovery
        .installed_echo_operations
        .iter()
        .map(|installed| (installed.package_id(), installed))
        .collect::<BTreeMap<_, _>>();
    let entries = recovery
        .provenance_entries
        .iter()
        .map(|entry| ((entry.worldline_id, entry.worldline_tick), entry))
        .collect::<BTreeMap<_, _>>();
    // N1 rule 6: the pass global tick never decreases across commits and
    // attempts, in log order.
    let mut global_ticks = recovery
        .scheduler_commit_positions
        .iter()
        .map(|(position, _, _, _, tick)| (*position, *tick))
        .chain(
            recovery
                .action_attempts
                .iter()
                .map(|attempt| (attempt.position, attempt.record.pass_global_tick)),
        )
        .collect::<Vec<_>>();
    global_ticks.sort_by_key(|(position, _)| *position);
    if global_ticks.windows(2).any(|pair| pair[1].1 < pair[0].1) {
        return Err(refuse("an attempt's pass global tick decreases"));
    }
    let mut last_sequence: Option<u64> = None;
    let mut terminal_submissions = recovery
        .echo_operation_action_outcomes
        .iter()
        .map(|(submission_id, _, _)| *submission_id)
        .collect::<BTreeSet<_>>();
    for attempt in &recovery.action_attempts {
        let record = &attempt.record;
        // N1 rule 5: strictly increasing within one log.
        if last_sequence.is_some_and(|last| record.attempt_sequence <= last) {
            return Err(refuse("attempt sequences strictly increase"));
        }
        last_sequence = Some(record.attempt_sequence);
        let head = record.writer_head;
        // N1 rule 7: each member's durable acceptance precedes the attempt
        // and was accepted for the record's writer head.
        for member in &record.members {
            let retained = submissions
                .get(&member.submission_id)
                .ok_or_else(|| refuse("an attempt member has no durable acceptance"))?;
            if recovery
                .submission_positions
                .get(&member.submission_id)
                .is_none_or(|accepted| *accepted >= attempt.position)
            {
                return Err(refuse(
                    "an attempt member's acceptance does not precede its attempt",
                ));
            }
            if retained.submission.head_key != head {
                return Err(refuse("an attempt member was accepted for another head"));
            }
        }
        // N6-b: only a unit that holds a bounded read aborts, or one that
        // holds an effect (ruling C021 rule 7), whatever member is the
        // violator: a fixed violator aborts an effect-bearing unit too.
        if record.aborts()
            && !record.members.iter().any(|member| {
                submissions
                    .get(&member.submission_id)
                    .and_then(|retained| {
                        echo_operation_action_invocation_bytes_v1(&retained.envelope)
                    })
                    .and_then(|bytes| inspect_action_invocation_v1(bytes).ok())
                    .is_some_and(|invocation| {
                        matches!(
                            invocation.kind,
                            crate::echo_operation::EchoOperationInvocationKind::BoundedRead
                                | crate::echo_operation::EchoOperationInvocationKind::EdictEffect
                        )
                    })
            })
        {
            return Err(refuse("an abort unit holds no bounded read or effect"));
        }
        // N1 rules 4 and 7: the parent is what the frontier resolver gives
        // at the record's position, genesis included.
        if runtime.heads().get(&head).is_none() {
            return Err(refuse("an attempt names an unregistered head"));
        }
        let frontier = runtime
            .worldlines()
            .get(&head.worldline_id)
            .ok_or_else(|| refuse("an attempt names an unknown worldline"))?;
        let resolved_tick = recovery
            .scheduler_commit_positions
            .iter()
            .filter(|(position, worldline, _, _, _)| {
                *position < attempt.position && *worldline == head.worldline_id
            })
            .map(|(_, _, tick_after, commit, _)| (*tick_after, *commit))
            .max_by_key(|(tick_after, _)| *tick_after);
        let (parent_state, _) = crate::provenance_store::replay_worldline_state_at_with_work(
            recovered_provenance,
            head.worldline_id,
            frontier.state(),
            record.parent_frontier_tick,
        )
        .map_err(|_| refuse("an attempt's parent state cannot be reconstructed"))?;
        let expected_parent = match resolved_tick {
            Some((tick_after, commit)) => (tick_after, commit),
            None => (
                crate::WorldlineTick::from_raw(0),
                crate::echo_operation::genesis_commit_id(head, parent_state.state_root()),
            ),
        };
        if (record.parent_frontier_tick, record.parent_commit_id) != expected_parent {
            return Err(refuse(
                "an attempt's parent is not the frontier at its position",
            ));
        }
        let mut replay = Vec::with_capacity(record.members.len());
        let unit_holds_effect = record.members.iter().any(|member| {
            submissions
                .get(&member.submission_id)
                .and_then(|retained| echo_operation_action_invocation_bytes_v1(&retained.envelope))
                .and_then(|bytes| inspect_action_invocation_v1(bytes).ok())
                .is_some_and(|invocation| {
                    invocation.kind
                        == crate::echo_operation::EchoOperationInvocationKind::EdictEffect
                })
        });
        for (index, member) in record.members.iter().enumerate() {
            let retained = submissions
                .get(&member.submission_id)
                .ok_or_else(|| refuse("an attempt member has no durable acceptance"))?;
            if retained.envelope.ingress_id() != member.ingress_id {
                return Err(refuse(
                    "an attempt member's ingress is not its acceptance's",
                ));
            }
            let invocation_bytes = echo_operation_action_invocation_bytes_v1(&retained.envelope)
                .ok_or_else(|| refuse("an attempt member is not an Action"))?;
            let invocation = inspect_action_invocation_v1(invocation_bytes)
                .map_err(|_| refuse("an attempt member's invocation cannot be inspected"))?;
            let installed = installations
                .get(&invocation.package_id)
                .ok_or_else(|| refuse("an attempt member names no installation"))?;
            // As on the Tick outcome path: the writer admits an Action only
            // under a package installed before its Tick (#1289 review).
            if recovery
                .installation_positions
                .get(&invocation.package_id)
                .is_none_or(|installed_at| *installed_at >= attempt.position)
            {
                return Err(refuse(
                    "an attempt member's package is not installed before its attempt",
                ));
            }
            if member.evaluation_basis_id != invocation.evaluation_basis.identity().as_hash() {
                return Err(refuse("an attempt member's basis is not its invocation's"));
            }
            let is_bounded_read =
                invocation.kind == crate::echo_operation::EchoOperationInvocationKind::BoundedRead;
            let grants = RecordedGrantIndex {
                grants: &recovery.bounded_read_grants,
                positions: &recovery.echo_operation_action_positions,
            }
            .at(&member.submission_id, head.worldline_id);
            // Table 69: the all-zero grant digest exactly for a kind that
            // takes no grant; a bounded read's resolves to a grant record
            // before the attempt, failing closed (V8's resolution).
            if is_bounded_read {
                if member.grant_digest == [0; 32] || grants.resolve(&member.grant_digest).is_none()
                {
                    return Err(refuse(
                        "a bounded read's grant does not resolve at its attempt",
                    ));
                }
            } else if member.grant_digest != [0; 32] {
                return Err(refuse("a fixed member names a grant"));
            }
            let deciding_basis = parent_evaluation_basis_v1(
                head,
                record.parent_frontier_tick,
                parent_state.state_root(),
                &entries,
                invocation.evaluation_basis.application_basis(),
            );
            let read_member = crate::echo_operation::violation_record::RecordedReadMember {
                installed,
                invocation_bytes,
                grant_digest: member.grant_digest,
                deciding_basis,
                state: &parent_state,
                policy_id,
                grants,
                // The writer's rule (#837): a stale origin is corroborated
                // by the history between it and the parent, which recovery
                // reads from the reconstructed provenance.
                origin_corroborated: invocation.evaluation_basis != deciding_basis
                    && crate::echo_operation::recovered_origin_corroborated_v1(
                        recovered_provenance,
                        invocation_bytes,
                        crate::echo_operation::echo_operation_written_slots_v1(
                            recovered_provenance,
                            head.worldline_id,
                            invocation.evaluation_basis.worldline_tick(),
                            record.parent_frontier_tick,
                        )
                        .as_ref(),
                    ),
            };
            if is_bounded_read && !read_member.digest_is_the_invocations() {
                return Err(refuse(
                    "a bounded read's grant digest is not the one its invocation names",
                ));
            }
            replay.push(ReplayMemberV1 {
                recorded: member,
                kind: invocation.kind,
                installed,
                invocation_bytes,
                grants,
                deciding_basis,
                origin_corroborated: read_member.origin_corroborated,
            });
            let crate::echo_operation::AttemptArmV1::Terminal {
                arm: terminal,
                ticket_digest,
                contract,
            } = &member.arm
            else {
                // V20: the tag 0 cause fits the member's kind and context.
                // Whether a key deferral happened is decided by the unit's
                // replay below (#1289).
                if let crate::echo_operation::AttemptArmV1::NoArm(cause) = &member.arm {
                    let kind = if is_bounded_read {
                        NoArmMemberV1::BoundedRead
                    } else if invocation.kind
                        == crate::echo_operation::EchoOperationInvocationKind::EdictEffect
                    {
                        NoArmMemberV1::Effect
                    } else {
                        NoArmMemberV1::Fixed
                    };
                    no_arm_cause_fits_member_v1(*cause, kind, record.aborts(), unit_holds_effect)
                        .map_err(refuse)?;
                }
                // A member with no arm (tag 0) stays pending, and so does an
                // evaluated peer of an aborted unit, whose evidence is
                // history, never a current result (N3).
                if let crate::echo_operation::AttemptArmV1::Pending(pending) = &member.arm {
                    validate_pending_member_v1(
                        head,
                        pending,
                        is_bounded_read,
                        &invocation,
                        member.admission_id,
                        &read_member,
                    )
                    .map_err(|error| refuse(error.0))?;
                }
                continue;
            };
            // N4 rule 2: ticket custody of a terminal member.
            if *ticket_digest
                != echo_operation_action_admission_digest_from_parts(
                    &retained.submission,
                    invocation.package_id,
                    installed.installed_operation_id(),
                    crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                        member.admission_id,
                    ),
                )
            {
                return Err(refuse("an attempt member's ticket is not its admission's"));
            }
            // The Action route stages its ticket with no contract evidence.
            if contract.is_some() {
                return Err(refuse("an attempt member's contract is not its ticket's"));
            }
            // A submission is terminal in one place only (N4 rule 4).
            if !terminal_submissions.insert(member.submission_id) {
                return Err(refuse("a submission is terminal more than once"));
            }
            let index = u32::try_from(index).map_err(|_| refuse("attempt index overflows"))?;
            let coordinate =
                crate::EchoOperationActionCoordinateV1::Attempt(record.coordinate(index));
            let outcome = match terminal {
                // flyingrobots/echo#1227: an effect is terminal in an attempt
                // record under an abort, as the violator or a host refusal
                // kept there (C021 rule 7), or in a unit that makes no
                // commit and does not abort, as settlement decided it
                // (#1279). Either way it is re-derived at the parent by the
                // writer's function, charge included; a stale refusal names
                // the member's basis, which is not the parent's. A recorded
                // `PackageChanged` contradicts the log, which shows the
                // package installed (Baker Street F-1).
                crate::echo_operation::TerminalArmV1::Effect(recorded) => {
                    if invocation.kind
                        != crate::echo_operation::EchoOperationInvocationKind::EdictEffect
                        || recorded.invocation_id() != invocation.invocation_id.as_hash()
                        || (record.aborts() && !recorded.arm().is_kept_under_abort())
                    {
                        return Err(refuse("an effect arm is not bound to its invocation"));
                    }
                    // #1279 Baker Street F-6: the retained admission is the
                    // member's, and re-admits the invocation, whatever arm.
                    if recorded.invocation_admission_id().as_hash() != member.admission_id
                        || crate::echo_operation::readmit_recorded_action_v1(
                            installed,
                            invocation_bytes,
                            recorded.admission.maximum_budget,
                            recorded.admission.policy_id,
                            recorded.admission.admission_id,
                            read_member.grants,
                        )
                        .is_none()
                    {
                        return Err(refuse("an effect's admission evidence is not its member's"));
                    }
                    match recorded.arm() {
                        crate::EchoOperationEffectArmV1::RefusedStale {
                            evaluation_basis_id,
                        } => {
                            if *evaluation_basis_id != member.evaluation_basis_id
                                || invocation.evaluation_basis == deciding_basis
                            {
                                return Err(refuse("a stale effect's basis is the parent's"));
                            }
                        }
                        crate::EchoOperationEffectArmV1::PackageChanged
                        | crate::EchoOperationEffectArmV1::Committed { .. } => {
                            return Err(refuse(
                                "an attempt record keeps no such effect arm, or one that contradicts the installation log",
                            ));
                        }
                        // Evaluated arms: the writer compares the basis
                        // first, so an effect whose basis is not the
                        // parent's is stale and never evaluated. Arm and
                        // charge are decided by the unit's replay below.
                        crate::EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
                        | crate::EchoOperationEffectArmV1::EvaluationRefused(_)
                        | crate::EchoOperationEffectArmV1::DerivationRefused(_)
                        | crate::EchoOperationEffectArmV1::BudgetExceeded { .. }
                        | crate::EchoOperationEffectArmV1::Violated(_) => {
                            if invocation.evaluation_basis != deciding_basis {
                                return Err(refuse(
                                    "an evaluated effect's basis is not its parent's",
                                ));
                            }
                        }
                    }
                    let mut result = (**recorded).clone();
                    result.coordinate = Some(coordinate);
                    EchoOperationActionOutcomeV1::Effect(Box::new(result))
                }
                crate::echo_operation::TerminalArmV1::BoundedRead(recorded) => {
                    if !is_bounded_read
                        || !bounded_read_arm_binds_invocation_v1(recorded, &invocation)
                    {
                        return Err(refuse("a bounded-read arm is not bound to its invocation"));
                    }
                    if let Some(observation) = arm::validate_bounded_read_arm(
                        recorded,
                        installed,
                        invocation_bytes,
                        deciding_basis,
                        &parent_state,
                        policy_id,
                        grants,
                    )
                    .map_err(|error| refuse(error.0))?
                    {
                        observations.insert_recovered(
                            member.submission_id,
                            observation,
                            record.pass_global_tick.as_u64(),
                            u64::from(index),
                        );
                    }
                    EchoOperationActionOutcomeV1::BoundedRead(Box::new(
                        crate::EchoOperationBoundedReadResultV1::new(recorded.clone(), coordinate),
                    ))
                }
                crate::echo_operation::TerminalArmV1::Fixed(obstruction) => {
                    if is_bounded_read
                        || !fixed_evidence_binds_member_v1(
                            obstruction,
                            &invocation,
                            installed,
                            member.admission_id,
                            invocation_bytes,
                            grants,
                        )
                    {
                        return Err(refuse("a fixed arm's evidence is not bound to its member"));
                    }
                    arm::validate_fixed_arm(
                        obstruction,
                        installed,
                        invocation_bytes,
                        deciding_basis,
                        &parent_state,
                        policy_id,
                        grants,
                        read_member.origin_corroborated,
                    )
                    .map_err(|error| refuse(error.0))?;
                    let mut obstruction = obstruction.clone();
                    obstruction.decision_coordinate = Some(Box::new(coordinate));
                    EchoOperationActionOutcomeV1::Obstructed(obstruction)
                }
                crate::echo_operation::TerminalArmV1::Violation {
                    invocation_id,
                    violation,
                } => {
                    if *invocation_id != invocation.invocation_id.as_hash() {
                        return Err(refuse("a violation is not bound to its invocation"));
                    }
                    match violation {
                        crate::EchoOperationViolationV1::FixedInvariant(obstruction) => {
                            if is_bounded_read
                                || !fixed_evidence_binds_member_v1(
                                    obstruction,
                                    &invocation,
                                    installed,
                                    member.admission_id,
                                    invocation_bytes,
                                    grants,
                                )
                            {
                                return Err(refuse(
                                    "a fixed violation's evidence is not bound to its member",
                                ));
                            }
                        }
                        _ if is_bounded_read => {
                            crate::echo_operation::violation_record::validate_bounded_read_violation(
                                violation,
                                &read_member,
                            )
                            .map_err(|error| refuse(error.0))?;
                        }
                        _ => return Err(refuse("a fixed member records a read violation")),
                    }
                    EchoOperationActionOutcomeV1::Violated(Box::new(
                        crate::EchoOperationViolationResultV1 {
                            invocation_id: invocation.invocation_id,
                            violation: violation.clone(),
                            coordinate: record.coordinate(index),
                        },
                    ))
                }
            };
            published
                .outcomes
                .push((member.submission_id, member.ingress_id, outcome));
        }
        // flyingrobots/echo#1289: the unit as a whole, replayed in the
        // writer's order by the writer's functions, must give this record.
        replay_attempt_unit_v1(
            record,
            &replay,
            &parent_state,
            |package_id| installations.get(&package_id).copied(),
            |application_basis| {
                parent_evaluation_basis_v1(
                    head,
                    record.parent_frontier_tick,
                    parent_state.state_root(),
                    &entries,
                    application_basis,
                )
            },
            policy_id,
        )
        .map_err(refuse)?;
    }
    published.next_sequence = last_sequence.map_or(0, |last| last.saturating_add(1));
    Ok(published)
}

/// Whether V3 of C016 Table 70 is checked: always, outside a mutation test
/// (flyingrobots/echo#1372).
fn v3_enforced() -> bool {
    crate::echo_operation::reader_predicate::enforced(
        crate::echo_operation::reader_predicate::ReaderPredicateV1::V3,
    )
}

/// V3: a conflict's blocker list is nonempty and strictly increasing.
fn conflict_blockers_are_ordered_v1(blocked_by: &[u32]) -> bool {
    !v3_enforced()
        || (!blocked_by.is_empty() && blocked_by.windows(2).all(|pair| pair[0] < pair[1]))
}

/// V3: a conflict's recorded blockers equal the expected ones, whether
/// recomputed from the reconstructed footprints or read from the commit's
/// receipt.
fn conflict_blockers_agree_v1(expected: &[u32], recorded: &[u32]) -> bool {
    !v3_enforced() || expected == recorded
}

/// The kind of a member with no arm (tag 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoArmMemberV1 {
    BoundedRead,
    Effect,
    Fixed,
}

/// V20 (C016 Table 70, as amended by the council ruling of 2026-12-05 on
/// flyingrobots/echo#1372): a member with no arm (tag 0) carries a cause
/// that fits its kind. Causes 1 to 3 (a void attempt, an aperture stop) are
/// a bounded read's only; V19 checks cause 3's abort separately. Cause 4, a
/// key deferral, is an effect's in any record, and a fixed member's only in
/// a record that does not abort and whose unit holds an effect; never a
/// bounded read's. Whether the deferral happened is the unit replay's
/// (#1289).
fn no_arm_cause_fits_member_v1(
    cause: u8,
    member: NoArmMemberV1,
    aborts: bool,
    unit_holds_effect: bool,
) -> Result<(), &'static str> {
    if !crate::echo_operation::reader_predicate::enforced(
        crate::echo_operation::reader_predicate::ReaderPredicateV1::V20,
    ) {
        return Ok(());
    }
    let key_deferral = cause == crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL;
    match member {
        NoArmMemberV1::BoundedRead if key_deferral => {
            Err("V20: a bounded-read member records a tag 0 key deferral")
        }
        // The writer never voids an effect: a host fault while evaluating
        // one fails the Tick (#1279 review).
        NoArmMemberV1::Effect if !key_deferral => {
            Err("V20: an effect member records a tag 0 cause other than a key deferral")
        }
        NoArmMemberV1::Fixed if !key_deferral => {
            Err("V20: a fixed member records a tag 0 cause other than a key deferral")
        }
        NoArmMemberV1::Fixed if aborts => {
            Err("V20: a fixed member records a tag 0 key deferral in an aborting unit")
        }
        NoArmMemberV1::Fixed if !unit_holds_effect => {
            Err("V20: a fixed member records a tag 0 key deferral in a unit without an effect")
        }
        NoArmMemberV1::BoundedRead | NoArmMemberV1::Effect | NoArmMemberV1::Fixed => Ok(()),
    }
}

/// Whether a fixed arm's evidence (FE) is bound to its member: the
/// invocation and basis of the retained invocation, the installation it
/// names, and the member's admission (C016 Table 69).
fn fixed_evidence_binds_member_v1(
    obstruction: &crate::EchoOperationObstructionV1,
    invocation: &crate::echo_operation::EchoOperationActionInvocationEvidenceV1,
    installed: &InstalledEchoOperation,
    admission_id: Hash,
    invocation_bytes: &[u8],
    grants: crate::echo_operation::RecordedBoundedReadGrantsV1<'_>,
) -> bool {
    obstruction.invocation_id() == invocation.invocation_id
        && obstruction.evaluation_basis_id() == invocation.evaluation_basis.identity()
        && obstruction.package_id() == invocation.package_id
        && obstruction.installed_operation_id() == installed.installed_operation_id()
        && obstruction.invocation_admission_id().as_hash() == admission_id
        // The full admission evidence, re-admitted by the writer's own
        // function: the identity alone does not bind the policy or the
        // budget the member was admitted under.
        && crate::echo_operation::readmit_recorded_action_v1(
            installed,
            invocation_bytes,
            obstruction.invocation_admission_maximum_budget(),
            obstruction.invocation_admission_policy_id(),
            obstruction.invocation_admission_id(),
            grants,
        )
        .is_some()
}

/// One member of an attempt record, bound and resolved, as the unit's
/// replay needs it (flyingrobots/echo#1289).
struct ReplayMemberV1<'a> {
    recorded: &'a crate::echo_operation::action_record::AttemptMemberV1,
    kind: crate::echo_operation::EchoOperationInvocationKind,
    installed: &'a InstalledEchoOperation,
    invocation_bytes: &'a [u8],
    grants: crate::echo_operation::RecordedBoundedReadGrantsV1<'a>,
    deciding_basis: crate::EchoOperationEvaluationBasisV1,
    origin_corroborated: bool,
}

/// Replays a unit that made no commit as the writer's Tick ran it, and
/// refuses its record unless the replay gives that record exactly
/// (flyingrobots/echo#1289). In the writer's order: each member is admitted
/// again (against the admission evidence its arm keeps, or, for an arm that
/// keeps none, under its delegated budget); a fixed operation or bounded
/// read is prepared at the parent by `prepare_operation_v1`, and a void
/// member is carried forward; then the effect pass (`effect_pass_v1`)
/// compares each effect's basis with the parent, runs `plan_v1` over the
/// whole unit in ingress order and evaluates exactly the selected effects;
/// then `settle_action_batch_v1` settles the unit, and the attempt record
/// is assembled from its decisions as the writer assembles it.
///
/// Attested, not re-derived: a void member's cause (a host fault), and a
/// fixed invariant violator's evidence (an evaluation-authority mismatch
/// depends on the writer's engine authority); their bindings are checked
/// by the member loop.
fn replay_attempt_unit_v1<'i>(
    record: &crate::echo_operation::AttemptRecordV1,
    members: &[ReplayMemberV1<'_>],
    parent_state: &crate::WorldlineState,
    installed: impl Fn(crate::EchoOperationPackageIdV1) -> Option<&'i InstalledEchoOperation>,
    parent_basis: impl Fn(
        crate::EchoOperationApplicationBasisV1,
    ) -> crate::EchoOperationEvaluationBasisV1,
    policy_id: u32,
) -> Result<(), &'static str> {
    use crate::echo_operation::action_record::{
        PendingArmV1, NO_ARM_VOID_INFRASTRUCTURE, NO_ARM_VOID_LIMIT,
    };
    use crate::echo_operation::{
        AttemptArmV1, EchoOperationInvocationKind, EchoOperationPreparationV1,
        EchoOperationVoidCauseV1, TerminalArmV1,
    };
    let head = record.writer_head;
    let warp_id = parent_state.root().warp_id;
    let mut void_causes = BTreeMap::new();
    let mut candidates = Vec::with_capacity(members.len());
    let mut effects = Vec::new();
    let mut unit_holds_bounded_read = false;
    for member in members {
        let recorded = member.recorded;
        let is_bounded_read = member.kind == EchoOperationInvocationKind::BoundedRead;
        unit_holds_bounded_read |= is_bounded_read;
        match recorded.arm {
            AttemptArmV1::NoArm(NO_ARM_VOID_LIMIT) => {
                void_causes.insert(
                    recorded.ingress_id,
                    EchoOperationVoidCauseV1::OperationalLimit,
                );
                continue;
            }
            AttemptArmV1::NoArm(NO_ARM_VOID_INFRASTRUCTURE) => {
                void_causes.insert(
                    recorded.ingress_id,
                    EchoOperationVoidCauseV1::Infrastructure,
                );
                continue;
            }
            _ => {}
        }
        let fixed_evidence = |obstruction: &crate::EchoOperationObstructionV1| {
            (
                obstruction.invocation_admission_maximum_budget(),
                obstruction.invocation_admission_policy_id(),
                obstruction.invocation_admission_id(),
            )
        };
        let evidence = match &recorded.arm {
            AttemptArmV1::Terminal {
                arm: TerminalArmV1::Effect(result),
                ..
            } => Some((
                result.admission.maximum_budget,
                result.admission.policy_id,
                result.admission.admission_id,
            )),
            AttemptArmV1::Pending(PendingArmV1::AbortedEffect { admission, .. }) => Some((
                admission.maximum_budget,
                admission.policy_id,
                admission.admission_id,
            )),
            AttemptArmV1::Terminal {
                arm: TerminalArmV1::Fixed(obstruction),
                ..
            } => Some(fixed_evidence(obstruction)),
            AttemptArmV1::Terminal {
                arm:
                    TerminalArmV1::Violation {
                        violation: crate::EchoOperationViolationV1::FixedInvariant(obstruction),
                        ..
                    },
                ..
            } => Some(fixed_evidence(obstruction)),
            AttemptArmV1::Pending(
                PendingArmV1::AbortedWouldCommit { evidence, .. }
                | PendingArmV1::AbortedFixedLanguage { evidence, .. },
            ) => Some((
                evidence.maximum_budget,
                evidence.admission_policy_id,
                crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                    evidence.admission_id,
                ),
            )),
            _ => None,
        };
        let admitted = match evidence {
            _ if is_bounded_read => crate::echo_operation::readmit_bounded_read_v1(
                member.installed,
                member.invocation_bytes,
                member.grants,
            )
            .map(|admitted| *admitted),
            Some((maximum_budget, admission_policy_id, admission_id)) => {
                crate::echo_operation::readmit_recorded_action_v1(
                    member.installed,
                    member.invocation_bytes,
                    maximum_budget,
                    admission_policy_id,
                    admission_id,
                    member.grants,
                )
            }
            None => crate::echo_operation::readmit_under_delegated_budget_v1(
                member.installed,
                member.invocation_bytes,
                member.grants,
            )
            .map(|admitted| *admitted),
        }
        .ok_or("the unit's replay cannot admit a member again")?;
        let scope = admitted
            .settlement_scope(warp_id)
            .ok_or("the unit's replay finds no settlement scope for a member")?;
        if member.kind == EchoOperationInvocationKind::EdictEffect {
            effects.push((recorded.submission_id, recorded.ingress_id, scope, admitted));
            continue;
        }
        let rule_id = admitted.installed_operation_id().as_hash();
        let preparation = match &recorded.arm {
            AttemptArmV1::Terminal {
                arm:
                    TerminalArmV1::Violation {
                        violation: crate::EchoOperationViolationV1::FixedInvariant(obstruction),
                        ..
                    },
                ..
            } if !is_bounded_read => {
                let mut refused = (**obstruction).clone();
                refused.decision_coordinate = None;
                EchoOperationPreparationV1::Violated(Box::new(
                    crate::echo_operation::EchoOperationViolatorV1 {
                        violation: crate::EchoOperationViolationV1::FixedInvariant(
                            obstruction.clone(),
                        ),
                        obstruction: refused,
                    },
                ))
            }
            _ => {
                let authority = admitted.admitted_evaluation_authority().clone();
                crate::echo_operation::prepare_operation_v1(
                    Some(member.installed),
                    admitted,
                    member.deciding_basis,
                    parent_state,
                    policy_id,
                    &authority,
                    member.origin_corroborated,
                )
            }
        };
        candidates.push(crate::echo_operation::SchedulerEchoOperationCandidateV1 {
            submission_id: recorded.submission_id,
            ingress_id: recorded.ingress_id,
            scope,
            rule_id,
            preparation,
        });
    }
    let (mut candidates, carried) =
        crate::echo_operation::settlement::carry_void_forward_v1(candidates);
    void_causes.extend(carried);
    if !effects.is_empty() {
        let mut frontier = crate::WorldlineFrontier::new(head.worldline_id, parent_state.clone());
        frontier.frontier_tick = record.parent_frontier_tick;
        let effects = effects
            .iter()
            .map(|(submission_id, ingress_id, scope, admitted)| {
                crate::echo_operation::TickEffectMemberV1 {
                    submission_id: *submission_id,
                    ingress_id: *ingress_id,
                    scope: *scope,
                    admitted,
                    keys: crate::echo_operation::tick_effect_keys_v1(
                        installed(admitted.package_id()),
                        admitted,
                    ),
                }
            })
            .collect();
        let evaluated = crate::echo_operation::effect_pass_v1(
            &installed,
            policy_id,
            &frontier,
            &parent_basis,
            &candidates,
            effects,
        )
        .map_err(|_| "the unit's replay cannot run its effect pass")?;
        candidates.extend(evaluated);
    }
    if candidates.is_empty() {
        return Err("the unit's replay is all void, which the writer never records");
    }
    let mut state = parent_state.clone();
    let state_root_before = state.state_root();
    let crate::echo_operation::EchoOperationActionBatchSettlementV1::NoCommit(decided) =
        settle_action_batch_v1(
            candidates,
            head,
            &mut state,
            &mut crate::tick_patch::StateJournal::default(),
            state_root_before,
            record.pass_global_tick,
            policy_id,
            unit_holds_bounded_read,
        )
        .map_err(|_| "the unit's replay cannot settle it")?
    else {
        return Err("the unit's replay commits, but its record is an attempt");
    };
    let bound = members
        .iter()
        .map(|member| {
            (
                member.recorded.ingress_id,
                crate::echo_operation::SchedulerActionAttemptMemberV1::recorded(member.recorded),
            )
        })
        .collect();
    let (replayed, _) = crate::echo_operation::SchedulerActionAttemptV1::assemble(
        0,
        head,
        record.parent_commit_id,
        record.parent_frontier_tick,
        record.pass_global_tick,
        bound,
        decided,
        &void_causes,
    )
    .map_err(|_| "the unit's replay decides members the record does not hold")?
    .into_record(record.attempt_sequence)
    .map_err(|_| "the unit's replay decides a member terminal that its record does not")?;
    // Compared as the record's canonical encoding, which is what the log
    // holds: an embedded arm carries no coordinate, its position gives it.
    if replayed.encode().ok()
        != Some(
            record
                .encode()
                .map_err(|_| "an attempt record cannot be encoded")?,
        )
    {
        return Err("an attempt record differs from the writer's replay of its unit");
    }
    Ok(())
}

/// Re-derives a recorded effect member at its attempt's parent by the
/// writer's function (flyingrobots/echo#1227).
fn rederive_effect_at_v1(
    member: &crate::echo_operation::violation_record::RecordedReadMember<'_>,
    head: crate::WriterHeadKey,
    admission: crate::echo_operation::EchoOperationEffectAdmissionV1,
    refused: Option<crate::echo_operation::EffectTickResultV1>,
) -> Option<crate::echo_operation::EchoOperationEffectPreparationV1> {
    let mut frontier = crate::WorldlineFrontier::new(head.worldline_id, member.state.clone());
    frontier.frontier_tick = member.deciding_basis.worldline_tick();
    crate::echo_operation::rederive_effect_v1(
        member.installed,
        member.invocation_bytes,
        member.deciding_basis,
        &frontier,
        member.policy_id,
        admission,
        member.grants,
        refused,
    )
}

/// Validates a pending member of an abort record (C016 N3, N4 rule 1): an
/// Ambyte observation (128) is bound to its invocation and re-derived at the
/// parent; a fixed peer's evidence (129) is bound to its member, and its
/// language-class result is re-derived as tag 4 is.
fn validate_pending_member_v1(
    head: crate::WriterHeadKey,
    pending: &crate::echo_operation::action_record::PendingArmV1,
    is_bounded_read: bool,
    invocation: &crate::echo_operation::EchoOperationActionInvocationEvidenceV1,
    admission_id: Hash,
    member: &crate::echo_operation::violation_record::RecordedReadMember<'_>,
) -> Result<(), crate::echo_operation::action_record::RecordError> {
    use crate::echo_operation::action_record::{PendingArmV1, RecordError};
    let fixed_bound = |evidence: &crate::echo_operation::action_record::FixedEvidenceV1| {
        let obstruction = evidence.into_obstruction(
            crate::EchoOperationObstructionKindV1::OperationUnavailable,
            crate::echo_operation::action_record::ObstructionCauseV1::NONE,
            None,
        );
        !is_bounded_read
            && fixed_evidence_binds_member_v1(
                &obstruction,
                invocation,
                member.installed,
                admission_id,
                member.invocation_bytes,
                member.grants,
            )
    };
    match pending {
        // An evaluated effect peer of an aborted unit: its output is
        // history, never a current result (N3), bound to its invocation and
        // re-derived at the parent (flyingrobots/echo#1227).
        PendingArmV1::AbortedEffect {
            invocation_id,
            admission: recorded_admission,
            output,
        } => {
            if invocation.kind != crate::echo_operation::EchoOperationInvocationKind::EdictEffect
                || *invocation_id != invocation.invocation_id.as_hash()
                || recorded_admission.admission_id.as_hash() != admission_id
            {
                return Err(RecordError(
                    "a pending effect is not bound to its invocation",
                ));
            }
            // The writer compares the basis before it evaluates: an effect
            // whose basis is not the parent's is refused stale, terminal,
            // and never evaluated, so it is never a pending peer (#1279).
            if invocation.evaluation_basis != member.deciding_basis {
                return Err(RecordError("a pending effect's basis is not its parent's"));
            }
            let rederived = rederive_effect_at_v1(member, head, *recorded_admission, None)
                .ok_or(RecordError("a pending effect cannot be re-derived"))?;
            // A refusal kept under an abort (a violation) is terminal there,
            // never a pending peer (`abort::effect_under_abort`, #1279).
            match &rederived.result {
                crate::echo_operation::EffectTickResultV1::Derived {
                    output: rederived, ..
                } if rederived == output => Ok(()),
                crate::echo_operation::EffectTickResultV1::Refused {
                    output: rederived,
                    arm,
                    ..
                } if rederived == output && !arm.is_kept_under_abort() => Ok(()),
                _ => Err(RecordError(
                    "a pending effect's output differs from its re-derivation",
                )),
            }
        }
        PendingArmV1::AbortedAmbyte {
            invocation_id,
            observation,
            coverage,
        } => {
            if !is_bounded_read || *invocation_id != invocation.invocation_id.as_hash() {
                return Err(RecordError(
                    "a pending observation is not bound to its invocation",
                ));
            }
            crate::echo_operation::violation_record::validate_pending_observation(
                observation,
                coverage,
                member,
            )
        }
        PendingArmV1::AbortedWouldCommit { evidence, .. } => {
            if fixed_bound(evidence) {
                Ok(())
            } else {
                Err(RecordError(
                    "a pending fixed peer is not bound to its member",
                ))
            }
        }
        PendingArmV1::AbortedFixedLanguage {
            code,
            cause,
            evidence,
        } => {
            if !fixed_bound(evidence) {
                return Err(RecordError(
                    "a pending fixed peer is not bound to its member",
                ));
            }
            let kind = crate::echo_operation::obstruction_kind_from_code(*code)
                .map_err(|_| RecordError("unknown obstruction code"))?;
            crate::echo_operation::action_record::validate_fixed_arm(
                &evidence.into_obstruction(kind, *cause, None),
                member.installed,
                member.invocation_bytes,
                member.deciding_basis,
                member.state,
                member.policy_id,
                member.grants,
                member.origin_corroborated,
            )
        }
    }
}

/// The evaluation basis of the parent at `tick` on `head`'s worldline, with
/// `application_basis`: the commit the frontier resolver gives there, or
/// the genesis commit at tick 0 (ruling C016 N1 rule 4).
fn parent_evaluation_basis_v1(
    head: crate::WriterHeadKey,
    tick: crate::WorldlineTick,
    state_root: Hash,
    entries: &BTreeMap<(crate::WorldlineId, crate::WorldlineTick), &ProvenanceEntry>,
    application_basis: crate::EchoOperationApplicationBasisV1,
) -> crate::EchoOperationEvaluationBasisV1 {
    let tip = tick
        .as_u64()
        .checked_sub(1)
        .and_then(|raw| entries.get(&(head.worldline_id, crate::WorldlineTick::from_raw(raw))));
    let (commit_id, commit_global_tick) = tip.map_or_else(
        || {
            (
                crate::echo_operation::genesis_commit_id(head, state_root),
                None,
            )
        },
        |entry| (entry.expected.commit_hash, Some(entry.commit_global_tick)),
    );
    crate::EchoOperationEvaluationBasisV1::new(
        head,
        tick,
        commit_global_tick,
        state_root,
        commit_id,
        application_basis,
    )
}

fn action_decision_coordinate_matches_correlation_v1(
    coordinate: crate::EchoOperationActionDecisionCoordinateV1,
    correlation: &ReceiptCorrelationPersistenceRecord,
    member_index: usize,
) -> bool {
    u32::try_from(member_index).is_ok_and(|member_index| {
        coordinate.writer_head() == correlation.head_key
            && coordinate.worldline_tick_after() == correlation.worldline_tick_after
            && coordinate.commit_global_tick() == correlation.commit_global_tick
            && coordinate.commit_id() == correlation.commit_hash
            && coordinate.tick_receipt_digest() == correlation.tick_receipt_digest
            && coordinate.member_index() == member_index
    })
}

/// Whether the writer can record `outcome` in a commit for a member of
/// `kind` (flyingrobots/echo#1829). Each kind of member has its own way
/// through preparation and settlement, so the label alone can show that the
/// writer did not make a record. The matches name every variant: a new kind,
/// outcome or obstruction kind does not compile until it has its place.
///
/// A record that passes is one of a lawful form, and no more than that. The
/// parent decides whether it is right (parent-state validation).
const fn commit_can_hold_v1(
    kind: crate::echo_operation::EchoOperationInvocationKind,
    outcome: &EchoOperationActionOutcomeV1,
) -> bool {
    use crate::echo_operation::EchoOperationInvocationKind as Member;
    use crate::EchoOperationObstructionKindV1 as Obstruction;
    use EchoOperationActionOutcomeV1 as Outcome;
    match (kind, outcome) {
        // A violation aborts its unit, or a unit of fixed operations settles
        // it as an obstruction. No commit holds one.
        (
            Member::AnchoredNodeAttachmentCompareAndSet { .. }
            | Member::AnchoredNodeAttachmentCreateIfAbsent
            | Member::BoundedRead
            | Member::EdictEffect,
            Outcome::Violated(_),
        )
        // A fixed operation has no arms of its own.
        | (
            Member::AnchoredNodeAttachmentCompareAndSet { .. }
            | Member::AnchoredNodeAttachmentCreateIfAbsent,
            Outcome::BoundedRead(_) | Outcome::Effect(_),
        )
        | (Member::BoundedRead, Outcome::Effect(_))
        // Everything an effect can come to, its commit included, is an arm
        // of its own (flyingrobots/echo#1258).
        | (
            Member::EdictEffect,
            Outcome::Committed(_)
            | Outcome::RejectedFootprintConflict(_)
            | Outcome::Obstructed(_)
            | Outcome::BoundedRead(_),
        ) => false,
        (
            Member::AnchoredNodeAttachmentCompareAndSet { .. }
            | Member::AnchoredNodeAttachmentCreateIfAbsent,
            Outcome::Committed(_)
            | Outcome::RejectedFootprintConflict(_)
            | Outcome::Obstructed(_),
        )
        | (
            Member::BoundedRead,
            Outcome::Committed(_)
            | Outcome::RejectedFootprintConflict(_)
            | Outcome::BoundedRead(_),
        )
        | (Member::EdictEffect, Outcome::Effect(_)) => true,
        (Member::BoundedRead, Outcome::Obstructed(obstruction)) => match obstruction.kind() {
            // A read that was prepared, in a Tick too large to compose.
            Obstruction::BudgetExceeded => true,
            // A read whose package left after admission. The log shows that
            // the package is installed.
            Obstruction::OperationUnavailable
            // A stale read is `RefusedStale`, and one that its evaluation
            // stops is `Failed` (ruling C016 N2).
            | Obstruction::BasisChanged
            | Obstruction::NodeMissing
            | Obstruction::NodeTypeMismatch
            | Obstruction::AttachmentMissing
            | Obstruction::AttachmentNotAtom
            | Obstruction::AttachmentTypeMismatch
            | Obstruction::PreconditionMismatch
            | Obstruction::ReplacementTooLarge
            | Obstruction::ObservationChanged
            | Obstruction::ObservationUnavailable
            // A violator beside a read aborts the unit (O10).
            | Obstruction::EvaluationAuthorityMismatch
            | Obstruction::FootprintViolation
            | Obstruction::ResultProjectionInvalid => false,
        },
    }
}

fn wal_tick_decision_for_action_outcome(outcome: &EchoOperationActionOutcomeV1) -> WalTickDecision {
    match outcome {
        EchoOperationActionOutcomeV1::Effect(result)
            if matches!(
                result.arm(),
                crate::EchoOperationEffectArmV1::Committed { .. }
            ) =>
        {
            WalTickDecision::Applied
        }
        EchoOperationActionOutcomeV1::Committed(_) => WalTickDecision::Applied,
        EchoOperationActionOutcomeV1::Obstructed(_)
        | EchoOperationActionOutcomeV1::BoundedRead(_)
        | EchoOperationActionOutcomeV1::Violated(_)
        | EchoOperationActionOutcomeV1::Effect(_) => WalTickDecision::Obstructed,
        EchoOperationActionOutcomeV1::RejectedFootprintConflict(_) => {
            WalTickDecision::RejectedFootprintConflict
        }
    }
}

fn operation_installation_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<(InstalledEchoOperation, Vec<u8>), TrustedRuntimeWalError> {
    let frame = required_unique_transaction_frame(
        transaction,
        WalRecordKind::ExecutableOperationPackageInstalled,
    )?;
    let retained_bytes = frame.payload.canonical_bytes.clone();
    let installed = recover_operation_installation(&retained_bytes)?;
    Ok((installed, retained_bytes))
}

fn validate_echo_operation_frontier_root(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
    expected_frontiers: &[AffectedFrontier],
) -> Result<(), TrustedRuntimeWalError> {
    let expected = affected_frontiers_root(expected_frontiers);
    let actual = transaction.commit.affected_frontiers_root;
    if actual != expected {
        return Err(TrustedRuntimeWalError::EchoOperationFrontierMismatch {
            transaction_id: transaction.commit.transaction_id.as_hash(),
            expected,
            actual,
        });
    }
    Ok(())
}

fn operation_tick_records_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<(EchoOperationReceiptV1, WalRuntimeStateDeltaRecord, Hash), TrustedRuntimeWalError> {
    let receipt_frame = required_unique_transaction_frame(
        transaction,
        WalRecordKind::ExecutableOperationExecutionRecorded,
    )?;
    let receipt = recover_committed_execution_receipt_v1(&receipt_frame.payload.canonical_bytes)?;
    let state_delta_frame = required_unique_transaction_frame(
        transaction,
        WalRecordKind::ExecutableOperationStateDeltaRecorded,
    )?;
    let state_delta =
        WalRuntimeStateDeltaRecord::from_payload_bytes(&state_delta_frame.payload.canonical_bytes)?;
    let state_delta_digest = state_delta.digest()?;
    Ok((receipt, state_delta, state_delta_digest))
}

#[cfg(test)]
fn tick_records_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<
    (
        TickReceiptRecord,
        WalReceiptCorrelationRecord,
        Hash,
        Option<ProvenanceEntry>,
    ),
    TrustedRuntimeWalError,
> {
    let (mut records, state_delta_digest, provenance_entry) =
        tick_record_batch_from_transaction(transaction)?;
    if records.len() != 1 {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    let (receipt, correlation, action_outcome) = records.remove(0);
    if action_outcome.is_some() {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    Ok((receipt, correlation, state_delta_digest, provenance_entry))
}

type RecoveredSchedulerTickMember = (
    TickReceiptRecord,
    WalReceiptCorrelationRecord,
    Option<(Hash, Hash, EchoOperationActionOutcomeV1)>,
);
type RecoveredSchedulerTickBatch = (
    Vec<RecoveredSchedulerTickMember>,
    Hash,
    Option<ProvenanceEntry>,
);

/// The ordinal of the scheduler Tick transaction recording each Action
/// submission's attempt, in log order.
fn recover_echo_operation_action_positions(
    report: &RecoveryScanReport,
) -> Result<BTreeMap<Hash, usize>, TrustedRuntimeWalError> {
    let mut positions = BTreeMap::new();
    for (position, transaction) in report.transactions.iter().enumerate() {
        if transaction.commit.transaction_kind != WalTransactionKind::SchedulerTick {
            continue;
        }
        if slot_tick::is_slot(transaction) {
            continue;
        }
        if let Some(record) = action_attempt_from_transaction(transaction)? {
            for member in &record.members {
                positions.entry(member.submission_id).or_insert(position);
            }
            continue;
        }
        let (records, _, _) = tick_record_batch_from_transaction(transaction)?;
        for (receipt, _, outcome) in &records {
            if outcome.is_some() {
                positions
                    .entry(receipt.receipt_ref.submission_id)
                    .or_insert(position);
            }
        }
    }
    Ok(positions)
}

/// One change to a recovered attempt record, for the rejection vectors of
/// ruling C016 (Required outcomes): each violates one condition alone.
#[cfg(any(test, feature = "host_test"))]
#[derive(Clone, Copy, Debug)]
pub enum ActionAttemptTamperForTest {
    /// Replaces the first terminal arm's invocation identity (tags 5 to 9).
    InvocationId,
    /// Flips one byte of a re-derived observation (tags 6 and 7).
    Observation,
    /// Replaces the parent commit.
    ParentCommit,
    /// Advances the parent frontier tick.
    ParentFrontierTick,
    /// Lowers the pass global tick below an earlier record's.
    PassGlobalTick(u64),
    /// Sets the attempt sequence.
    Sequence(u64),
    /// Zeroes the first member's grant digest.
    GrantDigestZero,
    /// Replaces a tag 8 input digest (V7).
    InputDigest,
    /// Moves a tag 8 address to this node of its warp, one the retained
    /// aperture holds (V5).
    AddressInsideAperture([u8; 32]),
    /// Moves a tag 8 address to this node of its warp, outside the aperture
    /// and off the plan's read (V6).
    AddressUnrelatedToRead([u8; 32]),
    /// Replaces a terminal member's ticket digest.
    TicketDigest,
    /// Places the first member's acceptance after its attempt record.
    AcceptanceAfterAttempt,
    /// Names this head of the same worldline as the record's writer head.
    WriterHead([u8; 32]),
    /// Gives the first terminal member a contract its ticket does not have.
    Contract,
    /// Appends a second attempt record, later in the log, that makes the
    /// same submission terminal again.
    DuplicateTerminal,
    /// Replaces the first violation's capability with this code (1 to 3);
    /// V8 refuses a capability that is not the first the grant lacks.
    ViolationCapability(u8),
    /// Replaces the first violation with an adapter breach at this plan
    /// site, with this maximum, on this node; it
    /// delivers one byte more than the maximum (V9). V10 accepts it only
    /// for a read step of the retained plan inside the aperture.
    ViolationAdapterBreach {
        /// The Ambyte plan site.
        site: u64,
        /// The read's maximum.
        maximum: u64,
        /// The warp of the node the read took.
        warp: [u8; 32],
        /// The node the read took.
        node: [u8; 32],
    },
    /// Replaces the first violation with `ChargeExceedsBound` (V12 needs
    /// `charge > bound`); V13 accepts it only when `bound` is the admitted
    /// bound.
    ViolationChargeExceedsBound {
        /// The completed charge.
        charge: u64,
        /// The bound.
        bound: u64,
    },
    /// Replaces the first violation with `Unpriced` of this primitive (1 to
    /// 12, not `Arith`); V14 needs a primitive the plan uses and the tariff
    /// does not price.
    ViolationUnpriced(u8),
    /// Sets the first member's grant digest.
    GrantDigest([u8; 32]),
    /// Makes the first violator's member the retained submission
    /// `submission` (its ingress, basis and a valid ticket), carrying
    /// `grant_digest`: every custody check holds, and only the binding of the
    /// digest to the invocation's grant can refuse it.
    AdoptInvocation {
        /// The submission whose retained invocation the member takes.
        submission: [u8; 32],
        /// The grant digest the member carries.
        grant_digest: [u8; 32],
    },
    /// Alters one field of a fixed peer's admission evidence and keeps its
    /// `admission_id`: the policy identity, or the maximum budget. The peer
    /// is the first one that would have committed (129/1), or with
    /// `invariant` the first language-class one (129/2) made a class-4 fixed
    /// violator beside the bounded-read violator, with its own valid ticket.
    AlterPeerAdmission {
        /// Make the language-class peer a class-4 fixed violator.
        invariant: bool,
        /// Alter the maximum budget; otherwise the policy identity.
        budget: bool,
    },
    /// Makes the first language-class fixed peer (129/2) a class-4 fixed
    /// violator, code 7 `EvaluationAuthorityMismatch`, beside the
    /// bounded-read violator, with its own valid ticket and its evidence
    /// unaltered.
    PeerAuthorityMismatch,
    /// Makes the first pending fixed peer a terminal host refusal
    /// `BasisChanged` (tag 2) with its own valid ticket: recovery accepts it
    /// only when the writer's basis predicate also fails at the parent.
    PeerBasisChanged,
    /// Gives the first pending fixed peer no arm (tag 0) with this cause,
    /// which the writer emits for a bounded read only.
    PeerNoArm(u8),
    /// Reduces the record to its first fixed peer made a class-4 fixed
    /// violator: an abort whose unit holds no bounded read (N6-b).
    FixedOnlyAbort,
    /// Flips one byte of the first pending would-commit peer's (129/1)
    /// prepared patch digest. The member list and every other field keep
    /// their values, so only the unit's replay can refuse the record.
    PeerPreparedPatchDigest,
}

/// The violation a violation tamper puts in place of the recorded one.
#[cfg(any(test, feature = "host_test"))]
fn violation_tamper_for_test(
    tamper: ActionAttemptTamperForTest,
) -> Option<crate::EchoOperationViolationV1> {
    use crate::{EchoOperationViolationCapabilityV1 as Capability, EchoOperationViolationV1 as V};
    match tamper {
        ActionAttemptTamperForTest::ViolationCapability(code) => Some(V::CapabilityNotGranted {
            capability: match code {
                1 => Capability::ReadSlots,
                2 => Capability::WriteSlots,
                _ => Capability::ReadAtoms,
            },
        }),
        ActionAttemptTamperForTest::ViolationAdapterBreach {
            site,
            maximum,
            warp,
            node,
        } => Some(V::AdapterExceededBound {
            site,
            maximum,
            address: crate::NodeKey {
                warp_id: crate::WarpId(warp),
                local_id: crate::NodeId(node),
            },
            delivered: maximum.saturating_add(1),
            breach_hash: [0x77; 32],
        }),
        ActionAttemptTamperForTest::ViolationChargeExceedsBound { charge, bound } => {
            Some(V::ChargeExceedsBound { charge, bound })
        }
        ActionAttemptTamperForTest::ViolationUnpriced(primitive) => Some(V::Unpriced {
            primitive,
            integer_type: 0,
        }),
        _ => None,
    }
}

#[cfg(any(test, feature = "host_test"))]
impl TrustedRuntimeWalRecovery {
    /// The ticket digest of a fixed member's own admission (C016 N4 rule 2).
    fn fixed_member_ticket_for_test(
        &self,
        submission_id: Hash,
        evidence: &crate::echo_operation::action_record::FixedEvidenceV1,
        admission_id: Hash,
    ) -> Hash {
        self.witnessed_submissions
            .records()
            .iter()
            .find(|retained| retained.submission.submission_id == submission_id)
            .zip(
                self.installed_echo_operations
                    .iter()
                    .find(|installed| installed.package_id().as_hash() == evidence.package_id),
            )
            .map_or([0; 32], |(retained, installed)| {
                echo_operation_action_admission_digest_from_parts(
                    &retained.submission,
                    installed.package_id(),
                    installed.installed_operation_id(),
                    crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                        admission_id,
                    ),
                )
            })
    }

    /// How each member of attempt record `index` is recorded, in order: its
    /// tag (`"9"`, `"128"`, `"129/1"`, `"129/2"`, `"5"` to `"8"`, `"2"`,
    /// `"4"`) or `"0/<cause>"` for a member with no arm.
    #[must_use]
    pub fn action_attempt_member_arms_for_test(&self, index: usize) -> Vec<String> {
        use crate::echo_operation::action_record::PendingArmV1;
        use crate::echo_operation::{AttemptArmV1, TerminalArmV1};
        use crate::EchoOperationBoundedReadArmV1 as Arm;
        self.action_attempts[index]
            .record
            .members
            .iter()
            .map(|member| match &member.arm {
                AttemptArmV1::Pending(PendingArmV1::AbortedEffect { .. }) => "130".to_owned(),
                AttemptArmV1::NoArm(cause) => format!("0/{cause}"),
                AttemptArmV1::Pending(PendingArmV1::AbortedAmbyte { .. }) => "128".to_owned(),
                AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit { .. }) => {
                    "129/1".to_owned()
                }
                AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage { .. }) => {
                    "129/2".to_owned()
                }
                AttemptArmV1::Terminal { arm, .. } => match arm {
                    TerminalArmV1::Effect(_) => "11".to_owned(),
                    TerminalArmV1::Violation { .. } => "9".to_owned(),
                    TerminalArmV1::BoundedRead(Arm::RefusedStale { .. }) => "5".to_owned(),
                    TerminalArmV1::BoundedRead(Arm::Failed { .. }) => "6".to_owned(),
                    TerminalArmV1::BoundedRead(Arm::RefusedOutsideKeys { .. }) => "7".to_owned(),
                    TerminalArmV1::BoundedRead(Arm::ReadOutsideAperture { .. }) => "8".to_owned(),
                    TerminalArmV1::Fixed(obstruction) => {
                        crate::echo_operation::action_record::fixed_terminal_tag(obstruction)
                            .to_string()
                    }
                },
            })
            .collect()
    }

    /// The observation bytes of member `member` of attempt record `index`
    /// when it is an evaluated peer held pending (tag 128).
    #[must_use]
    pub fn action_attempt_pending_observation_for_test(
        &self,
        index: usize,
        member: usize,
    ) -> Option<Vec<u8>> {
        use crate::echo_operation::action_record::PendingArmV1;
        use crate::echo_operation::AttemptArmV1;
        match &self.action_attempts[index].record.members.get(member)?.arm {
            AttemptArmV1::Pending(PendingArmV1::AbortedAmbyte { observation, .. }) => {
                Some(observation.clone())
            }
            _ => None,
        }
    }

    /// The number of recovered attempt records.
    #[must_use]
    pub fn action_attempt_count_for_test(&self) -> usize {
        self.action_attempts.len()
    }

    /// Applies `tamper` to the recovered attempt record `index`, keeping its
    /// grammar and digest valid, so that only the condition the change
    /// names is false.
    pub fn tamper_action_attempt_for_test(
        &mut self,
        index: usize,
        tamper: ActionAttemptTamperForTest,
    ) {
        use crate::echo_operation::{AttemptArmV1, TerminalArmV1};
        use crate::EchoOperationBoundedReadArmV1 as Arm;
        match tamper {
            ActionAttemptTamperForTest::AcceptanceAfterAttempt => {
                let attempt = &self.action_attempts[index];
                let submission = attempt.record.members[0].submission_id;
                self.submission_positions
                    .insert(submission, attempt.position + 1);
                return;
            }
            ActionAttemptTamperForTest::DuplicateTerminal => {
                let mut again = self.action_attempts[index].clone();
                again.position = self
                    .action_attempts
                    .iter()
                    .map(|attempt| attempt.position)
                    .max()
                    .unwrap_or(0)
                    + 1;
                again.record.attempt_sequence += 1;
                self.action_attempts.push(again);
                return;
            }
            _ => {}
        }
        let record = &mut self.action_attempts[index].record;
        if matches!(tamper, ActionAttemptTamperForTest::PeerPreparedPatchDigest) {
            use crate::echo_operation::action_record::PendingArmV1;
            if let Some(AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit {
                prepared_patch_digest,
                ..
            })) = record
                .members
                .iter_mut()
                .map(|member| &mut member.arm)
                .find(|arm| {
                    matches!(
                        arm,
                        AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit { .. })
                    )
                })
            {
                prepared_patch_digest[0] ^= 1;
            }
            return;
        }
        let alteration = match tamper {
            ActionAttemptTamperForTest::AlterPeerAdmission { invariant, budget } => {
                Some((invariant, Some(budget)))
            }
            ActionAttemptTamperForTest::PeerAuthorityMismatch => Some((true, None)),
            _ => None,
        };
        if let Some((invariant, budget)) = alteration {
            use crate::echo_operation::action_record::PendingArmV1;
            let alter = |evidence: &mut crate::echo_operation::action_record::FixedEvidenceV1| {
                let Some(budget) = budget else {
                    return;
                };
                if budget {
                    let budget = evidence.maximum_budget;
                    evidence.maximum_budget = crate::EchoOperationBudgetV1::new(
                        budget.steps().wrapping_sub(1),
                        budget.read_bytes(),
                        budget.write_bytes(),
                    );
                } else {
                    evidence.admission_policy_id[0] ^= 1;
                }
            };
            let position = self.action_attempts[index]
                .record
                .members
                .iter()
                .position(|member| {
                    matches!(
                        (&member.arm, invariant),
                        (
                            AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage { .. }),
                            true
                        ) | (
                            AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit { .. }),
                            false
                        )
                    )
                });
            let Some(position) = position else {
                return;
            };
            let member = self.action_attempts[index].record.members[position].clone();
            match member.arm {
                AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit {
                    preparation_id,
                    private_evaluation_id,
                    prepared_result_id,
                    prepared_patch_digest,
                    mut evidence,
                }) => {
                    alter(&mut evidence);
                    self.action_attempts[index].record.members[position].arm =
                        AttemptArmV1::Pending(PendingArmV1::AbortedWouldCommit {
                            preparation_id,
                            private_evaluation_id,
                            prepared_result_id,
                            prepared_patch_digest,
                            evidence,
                        });
                }
                AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage { evidence, .. }) => {
                    let ticket = self.fixed_member_ticket_for_test(
                        member.submission_id,
                        &evidence,
                        member.admission_id,
                    );
                    let mut altered = evidence;
                    alter(&mut altered);
                    let obstruction = altered.into_obstruction(
                        crate::EchoOperationObstructionKindV1::EvaluationAuthorityMismatch,
                        crate::echo_operation::action_record::ObstructionCauseV1::NONE,
                        None,
                    );
                    self.action_attempts[index].record.members[position].arm =
                        AttemptArmV1::Terminal {
                            arm: TerminalArmV1::Violation {
                                invocation_id: altered.invocation_id,
                                violation: crate::EchoOperationViolationV1::FixedInvariant(
                                    Box::new(obstruction),
                                ),
                            },
                            ticket_digest: ticket,
                            contract: None,
                        };
                }
                _ => {}
            }
            return;
        }
        if matches!(
            tamper,
            ActionAttemptTamperForTest::PeerBasisChanged | ActionAttemptTamperForTest::PeerNoArm(_)
        ) {
            use crate::echo_operation::action_record::PendingArmV1;
            let peer = self.action_attempts[index]
                .record
                .members
                .iter()
                .position(|member| {
                    matches!(
                        member.arm,
                        AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage { .. })
                    )
                });
            let Some(position) = peer else {
                return;
            };
            let member = self.action_attempts[index].record.members[position].clone();
            let AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage { evidence, .. }) =
                &member.arm
            else {
                return;
            };
            let arm = match tamper {
                ActionAttemptTamperForTest::PeerNoArm(cause) => AttemptArmV1::NoArm(cause),
                _ => AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Fixed(evidence.into_obstruction(
                        crate::EchoOperationObstructionKindV1::BasisChanged,
                        crate::echo_operation::action_record::ObstructionCauseV1::NONE,
                        None,
                    )),
                    ticket_digest: self.fixed_member_ticket_for_test(
                        member.submission_id,
                        evidence,
                        member.admission_id,
                    ),
                    contract: None,
                },
            };
            self.action_attempts[index].record.members[position].arm = arm;
            return;
        }
        if matches!(tamper, ActionAttemptTamperForTest::FixedOnlyAbort) {
            use crate::echo_operation::action_record::PendingArmV1;
            let fixed = self.action_attempts[index]
                .record
                .members
                .iter()
                .find_map(|member| match &member.arm {
                    AttemptArmV1::Pending(PendingArmV1::AbortedFixedLanguage {
                        evidence, ..
                    }) => Some((member.clone(), *evidence)),
                    _ => None,
                });
            if let Some((mut member, evidence)) = fixed {
                // Custody holds: the ticket is the member's own admission's.
                let ticket = self
                    .witnessed_submissions
                    .records()
                    .iter()
                    .find(|retained| retained.submission.submission_id == member.submission_id)
                    .zip(
                        self.installed_echo_operations
                            .iter()
                            .find(|installed| installed.package_id().as_hash() == evidence.package_id),
                    )
                    .map_or([0; 32], |(retained, installed)| {
                        echo_operation_action_admission_digest_from_parts(
                            &retained.submission,
                            installed.package_id(),
                            installed.installed_operation_id(),
                            crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                                member.admission_id,
                            ),
                        )
                    });
                let obstruction = evidence.into_obstruction(
                    crate::EchoOperationObstructionKindV1::EvaluationAuthorityMismatch,
                    crate::echo_operation::action_record::ObstructionCauseV1::NONE,
                    None,
                );
                member.arm = AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Violation {
                        invocation_id: evidence.invocation_id,
                        violation: crate::EchoOperationViolationV1::FixedInvariant(Box::new(
                            obstruction,
                        )),
                    },
                    ticket_digest: ticket,
                    contract: None,
                };
                self.action_attempts[index].record.members = vec![member];
            }
            return;
        }
        if let ActionAttemptTamperForTest::AdoptInvocation {
            submission,
            grant_digest,
        } = tamper
        {
            let adopted = self
                .witnessed_submissions
                .records()
                .iter()
                .find(|retained| retained.submission.submission_id == submission)
                .and_then(|retained| {
                    let bytes = echo_operation_action_invocation_bytes_v1(&retained.envelope)?;
                    let invocation = inspect_action_invocation_v1(bytes).ok()?;
                    let installed = self
                        .installed_echo_operations
                        .iter()
                        .find(|installed| installed.package_id() == invocation.package_id)?;
                    Some((
                        retained.envelope.ingress_id(),
                        invocation.evaluation_basis.identity().as_hash(),
                        invocation.invocation_id.as_hash(),
                        invocation.package_id,
                        installed.installed_operation_id(),
                        retained.submission.clone(),
                    ))
                });
            let position = self.action_attempts[index].position;
            if adopted.is_some() {
                // The adopted submission is decided where the member was.
                self.echo_operation_action_positions
                    .insert(submission, position);
            }
            let record = &mut self.action_attempts[index].record;
            if let Some((ingress, basis_id, invocation_id, package_id, operation_id, accepted)) =
                adopted
            {
                for member in &mut record.members {
                    let admission = member.admission_id;
                    if let AttemptArmV1::Terminal {
                        arm:
                            TerminalArmV1::Violation {
                                invocation_id: recorded,
                                ..
                            },
                        ticket_digest,
                        ..
                    } = &mut member.arm
                    {
                        member.submission_id = submission;
                        member.ingress_id = ingress;
                        member.evaluation_basis_id = basis_id;
                        member.grant_digest = grant_digest;
                        *recorded = invocation_id;
                        *ticket_digest = echo_operation_action_admission_digest_from_parts(
                            &accepted,
                            package_id,
                            operation_id,
                            crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                                admission,
                            ),
                        );
                        return;
                    }
                }
            }
            return;
        }
        if let ActionAttemptTamperForTest::GrantDigest(digest) = tamper {
            record.members[0].grant_digest = digest;
            return;
        }
        if let Some(replacement) = violation_tamper_for_test(tamper) {
            for member in &mut record.members {
                if let AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Violation { violation, .. },
                    ..
                } = &mut member.arm
                {
                    *violation = replacement;
                    return;
                }
            }
            return;
        }
        let first_terminal = record
            .members
            .iter_mut()
            .find(|member| matches!(member.arm, AttemptArmV1::Terminal { .. }));
        match tamper {
            ActionAttemptTamperForTest::ParentCommit => record.parent_commit_id[0] ^= 1,
            ActionAttemptTamperForTest::ParentFrontierTick => {
                record.parent_frontier_tick =
                    crate::WorldlineTick::from_raw(record.parent_frontier_tick.as_u64() + 1);
            }
            ActionAttemptTamperForTest::PassGlobalTick(tick) => {
                record.pass_global_tick = crate::GlobalTick::from_raw(tick);
            }
            ActionAttemptTamperForTest::Sequence(sequence) => record.attempt_sequence = sequence,
            ActionAttemptTamperForTest::GrantDigestZero => record.members[0].grant_digest = [0; 32],
            ActionAttemptTamperForTest::WriterHead(head) => {
                record.writer_head.head_id = crate::HeadId::from_bytes(head);
            }
            other => {
                let Some(member) = first_terminal else {
                    return;
                };
                let AttemptArmV1::Terminal {
                    arm, ticket_digest, ..
                } = &mut member.arm
                else {
                    return;
                };
                match (other, arm) {
                    (ActionAttemptTamperForTest::TicketDigest, _) => ticket_digest[0] ^= 1,
                    (ActionAttemptTamperForTest::Contract, _) => {
                        if let AttemptArmV1::Terminal { contract, .. } = &mut member.arm {
                            *contract = Some(crate::InstalledInvocationEvidence::LegacyContract(
                                crate::ContractEvidenceIdentity {
                                    package_id: crate::InstalledContractPackageId::from_bytes(
                                        [0x5c; 32],
                                    ),
                                    echo_abi_version: 1,
                                    package_name: "substituted".to_owned(),
                                    package_version: "1".to_owned(),
                                    artifact_hash_hex: String::new(),
                                    codec_id: String::new(),
                                    registry_version: 1,
                                    wesley_generator_version: String::new(),
                                    helper_api_version: 1,
                                    schema_sha256_hex: String::new(),
                                    op_id: 1,
                                    op_kind: crate::ContractOperationKind::Mutation,
                                },
                            ));
                        }
                    }
                    (
                        ActionAttemptTamperForTest::InvocationId,
                        TerminalArmV1::BoundedRead(
                            Arm::RefusedStale { invocation_id, .. }
                            | Arm::Failed { invocation_id, .. }
                            | Arm::RefusedOutsideKeys { invocation_id, .. }
                            | Arm::ReadOutsideAperture { invocation_id, .. },
                        ),
                    ) => {
                        let mut bytes = invocation_id.as_hash();
                        bytes[0] ^= 1;
                        *invocation_id = crate::EchoOperationInvocationIdV1::from_recorded(bytes);
                    }
                    (
                        ActionAttemptTamperForTest::InvocationId,
                        TerminalArmV1::Violation { invocation_id, .. },
                    ) => invocation_id[0] ^= 1,
                    (
                        ActionAttemptTamperForTest::Observation,
                        TerminalArmV1::BoundedRead(
                            Arm::Failed { observation, .. }
                            | Arm::RefusedOutsideKeys { observation, .. },
                        ),
                    ) => {
                        if let Some(last) = observation.last_mut() {
                            *last ^= 1;
                        }
                    }
                    (
                        ActionAttemptTamperForTest::InputDigest,
                        TerminalArmV1::BoundedRead(Arm::ReadOutsideAperture {
                            input_digest, ..
                        }),
                    ) => input_digest[0] ^= 1,
                    (
                        ActionAttemptTamperForTest::AddressInsideAperture(node)
                        | ActionAttemptTamperForTest::AddressUnrelatedToRead(node),
                        TerminalArmV1::BoundedRead(Arm::ReadOutsideAperture { address, .. }),
                    ) => {
                        address.local_id = crate::NodeId(node);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Replays the attempt records against `owner`'s runtime into a bounded
    /// recovery store with a ceiling of zero and returns the store's peak
    /// retained observation bytes.
    pub fn action_attempt_observation_peak_for_test(
        &self,
        owner: &TrustedRuntimeHost,
    ) -> Result<usize, TrustedRuntimeWalError> {
        let mut provenance = owner.provenance.clone();
        restore_provenance_entries(&mut provenance, &self.provenance_entries).map_err(|_| {
            TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::Provenance,
            }
        })?;
        let mut store = ObservationStore::with_ceiling(0);
        validate_recovered_action_attempts(
            &owner.runtime,
            &provenance,
            self,
            owner.engine.echo_operation_policy_id(),
            &mut store,
        )?;
        Ok(usize::try_from(store.peak_retained_bytes()).unwrap_or(usize::MAX))
    }

    /// Re-runs activation's attempt-record checks against `owner`'s runtime
    /// and the recovered provenance.
    pub fn validate_action_attempts_for_test(
        &self,
        owner: &TrustedRuntimeHost,
    ) -> Result<(), TrustedRuntimeWalError> {
        let mut provenance = owner.provenance.clone();
        restore_provenance_entries(&mut provenance, &self.provenance_entries).map_err(|_| {
            TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
                gap: RuntimeWalActivationGap::Provenance,
            }
        })?;
        validate_recovered_action_attempts(
            &owner.runtime,
            &provenance,
            self,
            owner.engine.echo_operation_policy_id(),
            &mut ObservationStore::default(),
        )
        .map(|_| ())
    }

    /// Removes the recovered grant record `identity`, so a test can show that
    /// recovery refuses a bounded read whose grant the log does not hold.
    pub fn remove_bounded_read_grant_for_test(&mut self, identity: Hash) {
        self.bounded_read_grants.remove(&identity);
    }

    /// Places the recovered grant record `identity` just after the Tick
    /// transaction that records `after_submission`'s attempt.
    pub fn place_bounded_read_grant_for_test(&mut self, identity: Hash, after_submission: Hash) {
        let attempt = self
            .echo_operation_action_positions
            .get(&after_submission)
            .copied()
            .unwrap_or(0);
        if let Some((position, _)) = self.bounded_read_grants.get_mut(&identity) {
            *position = attempt + 1;
        }
    }
}

fn tick_record_batch_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<RecoveredSchedulerTickBatch, TrustedRuntimeWalError> {
    let state_delta_index = transaction
        .frames
        .iter()
        .position(|frame| frame.header.record_kind == WalRecordKind::RuntimeStateDeltaRecorded)
        .ok_or_else(missing_trusted_runtime_record)?;
    if state_delta_index == 0 || state_delta_index + 1 != transaction.frames.len() {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    let mut records = Vec::new();
    let first_frame = &transaction.frames[0];
    if first_frame.header.record_kind != WalRecordKind::TickReceiptRecorded {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    if tick_receipt_payload_is_batch(&first_frame.payload.canonical_bytes) {
        let receipts = decode_tick_receipt_records(&first_frame.payload.canonical_bytes)
            .map_err(decode_trusted_runtime_wal_payload)?;
        let mut index = 1;
        for receipt in receipts {
            let Some(correlation_frame) = transaction.frames.get(index) else {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            };
            let Some(outcome_frame) = transaction.frames.get(index + 1) else {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            };
            if correlation_frame.header.record_kind != WalRecordKind::ReceiptCorrelationRecorded
                || outcome_frame.header.record_kind
                    != WalRecordKind::ExecutableOperationActionOutcomeRecorded
            {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            let correlation = WalReceiptCorrelationRecord::from_payload_bytes(
                &correlation_frame.payload.canonical_bytes,
            )
            .map_err(decode_trusted_runtime_wal_payload)?;
            let (submission_id, ingress_id, outcome, committed_member_index) =
                recover_action_outcome_v1(&outcome_frame.payload.canonical_bytes)?;
            // A committed outcome's Commit coordinate names its position.
            if committed_member_index
                .is_some_and(|member_index| member_index as usize != records.len())
            {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            let action_outcome = (submission_id, ingress_id, outcome);
            if correlation.receipt_ref != receipt.receipt_ref
                || action_outcome.0 != receipt.receipt_ref.submission_id
            {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            records.push((receipt, correlation, Some(action_outcome)));
            index += 2;
        }
        if index != state_delta_index {
            return Err(decode_trusted_runtime_wal_payload(
                WalDecodeError::InvalidEmbeddedFrame,
            ));
        }
    } else {
        let mut index = 0;
        while index < state_delta_index {
            let Some(receipt_frame) = transaction.frames.get(index) else {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            };
            let Some(correlation_frame) = transaction.frames.get(index + 1) else {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            };
            if receipt_frame.header.record_kind != WalRecordKind::TickReceiptRecorded
                || correlation_frame.header.record_kind != WalRecordKind::ReceiptCorrelationRecorded
            {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            let receipt =
                TickReceiptRecord::from_payload_bytes(&receipt_frame.payload.canonical_bytes)
                    .map_err(decode_trusted_runtime_wal_payload)?;
            let correlation = WalReceiptCorrelationRecord::from_payload_bytes(
                &correlation_frame.payload.canonical_bytes,
            )
            .map_err(decode_trusted_runtime_wal_payload)?;
            if correlation.receipt_ref != receipt.receipt_ref {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            index += 2;
            if transaction.frames.get(index).is_some_and(|frame| {
                frame.header.record_kind == WalRecordKind::ExecutableOperationActionOutcomeRecorded
            }) {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            records.push((receipt, correlation, None));
        }
    }
    let action_outcome_count = records
        .iter()
        .filter(|(_, _, action_outcome)| action_outcome.is_some())
        .count();
    if action_outcome_count != 0 && action_outcome_count != records.len() {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    if action_outcome_count != 0 {
        let mut previous_ingress_id = None;
        for (_, _, action_outcome) in &records {
            let (_, ingress_id, _) = action_outcome.as_ref().ok_or_else(|| {
                decode_trusted_runtime_wal_payload(WalDecodeError::InvalidEmbeddedFrame)
            })?;
            if previous_ingress_id.is_some_and(|previous| previous >= *ingress_id) {
                return Err(decode_trusted_runtime_wal_payload(
                    WalDecodeError::InvalidEmbeddedFrame,
                ));
            }
            previous_ingress_id = Some(*ingress_id);
        }
    }
    let state_delta_frame = &transaction.frames[state_delta_index];
    let (state_delta_digest, provenance_entry) = if state_delta_frame.payload.canonical_bytes.len()
        == core::mem::size_of::<Hash>()
    {
        (
            state_delta_frame
                .payload
                .canonical_bytes
                .as_slice()
                .try_into()
                .map_err(|_| decode_trusted_runtime_wal_payload(WalDecodeError::UnexpectedEof))?,
            None,
        )
    } else {
        let state_delta = WalRuntimeStateDeltaRecord::from_payload_bytes(
            &state_delta_frame.payload.canonical_bytes,
        )?;
        if records.iter().any(|(receipt, _, _)| {
            state_delta.receipt_digest() != receipt.receipt_ref.receipt_content_digest
        }) {
            return Err(RetainedProvenanceError::Inconsistent("state-delta receipt").into());
        }
        (
            state_delta.digest()?,
            Some(state_delta.provenance_entry().clone()),
        )
    };
    Ok((records, state_delta_digest, provenance_entry))
}

fn required_unique_transaction_frame(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
    record_kind: WalRecordKind,
) -> Result<&crate::causal_wal::WalFrame, TrustedRuntimeWalError> {
    unique_transaction_frame(transaction, record_kind)?.ok_or_else(missing_trusted_runtime_record)
}

fn unique_transaction_frame(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
    record_kind: WalRecordKind,
) -> Result<Option<&crate::causal_wal::WalFrame>, TrustedRuntimeWalError> {
    let mut matching = transaction
        .frames
        .iter()
        .filter(|frame| frame.header.record_kind == record_kind);
    let record = matching.next();
    if matching.next().is_some() {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    Ok(record)
}

fn missing_trusted_runtime_record() -> TrustedRuntimeWalError {
    decode_trusted_runtime_wal_payload(WalDecodeError::UnexpectedEof)
}

fn decode_trusted_runtime_wal_payload(error: WalDecodeError) -> TrustedRuntimeWalError {
    TrustedRuntimeWalError::Recovery(WalRecoveryError::Index(WalRecoveryIndexError::Decode(
        error,
    )))
}

fn recover_runtime_wal_store_read_only(
    store: &impl WalStorePort,
) -> Result<RecoveryScanReport, WalRecoveryError> {
    let frames = store.read_frames();
    let commits = store.read_commits();
    recover_from_frames_and_commits(&frames, &commits, RecoveryAccessMode::ReadOnly)
}

#[cfg(any(test, feature = "host_test"))]
impl TrustedRuntimeWal {
    /// Builds an in-memory WAL at a caller-supplied LSN for overflow tests.
    pub fn new_in_memory_at_lsn_for_test(next_lsn: Lsn) -> Result<Self, TrustedRuntimeWalError> {
        Self::new_in_memory_at_lsn(next_lsn)
    }

    /// Appends submission acceptance frames without a transaction commit marker.
    pub fn append_uncommitted_submission_acceptance_for_test(
        &mut self,
        envelope: &IngressEnvelope,
        handle: IntentSubmissionHandle,
    ) -> Result<(), TrustedRuntimeWalError> {
        let record = SubmissionAcceptanceRecord {
            submission_id: handle.submission_id,
            canonical_envelope_digest: envelope.ingress_id(),
            idempotency_key_digest: None,
            acceptance_evidence_digest: acceptance_evidence_digest(handle),
        };
        let next_submission_frontier =
            submission_frontier_digest(self.submission_frontier_digest, record);
        let transaction = build_submission_acceptance_with_material_transaction(
            self.builder(
                WalTransactionKind::SubmissionIntake,
                WalAppendAuthority::SubmissionIntake,
                WalTransactionId::from_hash(submission_transaction_digest(handle, record)),
            ),
            record,
            submission_envelope_record(envelope, handle),
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::SubmissionQueue,
                before_digest: self.submission_frontier_digest,
                after_digest: next_submission_frontier,
            }],
        )?;
        let last_frame_digest = transaction.frames.last().map_or(
            self.previous_frame_digest,
            crate::causal_wal::WalFrame::digest,
        );
        let next_lsn = transaction
            .commit
            .last_lsn
            .checked_next()
            .ok_or(WalBuildError::LsnOverflow)?;
        for frame in transaction.frames {
            self.store
                .append_uncommitted_frame(self.writer_epoch, frame)?;
        }
        self.next_lsn = next_lsn;
        self.previous_frame_digest = last_frame_digest;
        Ok(())
    }

    /// Forces the next live evidence catalog update to fail after WAL commit.
    pub fn fail_next_evidence_catalog_update_for_test(&mut self) {
        self.fail_next_evidence_catalog_update = true;
    }

    /// Refuses one append before it reaches storage, after letting
    /// `appends_let_through` appends succeed.
    pub fn refuse_append_before_storage_for_test(&mut self, appends_let_through: u32) {
        self.refuse_append_before_storage_after = Some(appends_let_through);
    }
}

/// App-facing handle for a trusted local runtime host.
///
/// This type intentionally exposes no scheduler control, package registration,
/// ticketed ingress staging, or fault recovery authority.
pub struct TrustedRuntimeApp<'a> {
    host: &'a mut TrustedRuntimeHost,
}

#[derive(Clone, Copy)]
enum AppIntentAdmission {
    Ordinary,
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    ContractInverse,
}

impl TrustedRuntimeApp<'_> {
    /// Returns the current logical causal frontier derived from durable runtime history.
    ///
    /// Applications place this explicit basis in a causal-anchor admission request.
    ///
    /// # Errors
    ///
    /// Returns [`TrustedRuntimeHostError::RuntimeWalUnavailable`] when the trusted
    /// host has no durable runtime WAL authority configured.
    pub fn current_causal_anchor_basis(
        &self,
    ) -> Result<CausalFrontierRef, TrustedRuntimeHostError> {
        let runtime_wal = self
            .host
            .runtime_wal
            .as_ref()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        // After a storage failure the cached frontier may name records that
        // are not durable. It is not a basis.
        if runtime_wal.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed.into());
        }
        Ok(runtime_wal.current_causal_anchor_basis())
    }

    /// Requests Echo-owned admission of one application causal-anchor claim.
    ///
    /// The trusted host canonicalizes the claim, requires its exact current
    /// durable basis, applies the host-installed generic root-support policy,
    /// and returns fact/receipt evidence only after WAL commit. The application
    /// cannot supply receipt identity or install support through this handle.
    ///
    /// # Errors
    ///
    /// Returns a typed host error for missing WAL or support policy, malformed
    /// claims, stale bases, unsupported roots, and failed durable append.
    pub fn admit_causal_anchor(
        &mut self,
        request: CausalAnchorAdmissionRequest,
    ) -> Result<RecoveredCausalAnchorAdmission, TrustedRuntimeHostError> {
        if self.host.runtime_wal.is_none() {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        }
        let claim = CausalAnchorClaim::from_admission_request(request)?;
        if let Some(existing) = self
            .host
            .runtime_wal
            .as_ref()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?
            .causal_anchor_by_claim(claim.claim_digest(), None)?
        {
            return Ok(existing);
        }
        let policy = self
            .host
            .causal_anchor_support_policy
            .clone()
            .ok_or(TrustedRuntimeHostError::CausalAnchorSupportPolicyUnavailable)?;
        let runtime_wal = self
            .host
            .runtime_wal
            .as_mut()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        let current_basis = runtime_wal.current_causal_anchor_basis();
        if claim.basis_frontier() != &current_basis {
            return Err(TrustedRuntimeHostError::CausalAnchorBasisStale {
                requested: claim.basis_frontier().frontier_digest,
                current: current_basis.frontier_digest,
            });
        }
        policy.validate_claim(&claim)?;
        let support_policy_digest = *policy.policy_digest();
        match runtime_wal.record_causal_anchor_admission(claim.clone(), support_policy_digest) {
            Ok(admission) => Ok(admission),
            Err(error) => {
                if let Some(admission) = runtime_wal.recover_filesystem_causal_anchor_after_error(
                    claim.claim_digest(),
                    &support_policy_digest,
                ) {
                    return Ok(admission);
                }
                Err(error.into())
            }
        }
    }

    /// Finds one Echo-admitted causal anchor by stable identity after recovery.
    ///
    /// # Errors
    ///
    /// Returns a typed host error when no runtime WAL is configured or recovery
    /// evidence is malformed.
    pub fn causal_anchor_by_id(
        &self,
        anchor_id: &CausalAnchorId,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeHostError> {
        let runtime_wal = self
            .host
            .runtime_wal
            .as_ref()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        runtime_wal
            .causal_anchor_by_id(anchor_id)
            .map_err(TrustedRuntimeHostError::from)
    }

    /// Observes one Echo-admitted causal anchor at an exact historical basis.
    ///
    /// This is a bounded point reading over witnessed control history. The WAL
    /// adapter reconstructs that history, but neither its transient lookup nor
    /// the returned projection becomes a second source of authority.
    ///
    /// # Errors
    ///
    /// Returns a typed host error when no runtime WAL is configured, recovery
    /// evidence is malformed, or the requested basis is not in local history.
    pub fn causal_anchor_by_id_at_basis(
        &self,
        anchor_id: &CausalAnchorId,
        basis: &CausalFrontierRef,
    ) -> Result<Option<RecoveredCausalAnchorAdmission>, TrustedRuntimeHostError> {
        let runtime_wal = self
            .host
            .runtime_wal
            .as_ref()
            .ok_or(TrustedRuntimeHostError::RuntimeWalUnavailable)?;
        runtime_wal
            .causal_anchor_by_id_at_basis(anchor_id, basis)
            .map_err(TrustedRuntimeHostError::from)
    }

    /// Submits canonical intent material as witnessed ingress history.
    ///
    /// # Errors
    ///
    /// Returns a runtime error if the target cannot accept the submission, and
    /// [`RuntimeError::RuntimeWalStorageFailed`] after a storage failure: the
    /// log can hold another submission of the same occurrence.
    pub fn submit_intent(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IntentSubmissionHandle, RuntimeError> {
        let is_echo_operation_action =
            echo_operation_action_invocation_bytes_v1(&envelope).is_some();
        if is_echo_operation_action && self.host.runtime_wal.is_some() {
            return Err(RuntimeError::EchoOperationActionRequiresRuntimeWalAck);
        }
        if self.storage_failed() {
            return Err(RuntimeError::RuntimeWalStorageFailed);
        }
        let handle = self.host.runtime.submit_app_intent(envelope)?;
        if self.host.runtime_wal.is_none() && handle.inherited_through.is_none() {
            self.host.track_pending_echo_operation_action_v1(
                handle.submission_id,
                is_echo_operation_action,
            );
        }
        Ok(handle)
    }

    /// Submits canonical intent material and returns only after the configured
    /// runtime WAL has committed the acceptance transaction.
    ///
    /// This is the ACK-boundary path for hosts that have configured a runtime
    /// WAL. It does not tick, stage ticketed ingress, register packages, or
    /// expose WAL append authority to the application.
    ///
    /// # Errors
    ///
    /// Returns an explicit host error if no WAL is configured, if runtime intake
    /// rejects the submission, or if WAL commit fails. On WAL failure, the
    /// in-memory runtime intake mutation is rolled back before the error is
    /// returned.
    pub fn submit_intent_with_runtime_wal_ack(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IntentSubmissionHandle, TrustedRuntimeHostError> {
        self.submit_intent_with_runtime_wal_ack_inner(
            envelope,
            AppIntentAdmission::Ordinary,
            CommitSync::Now,
        )
    }

    /// Submits several canonical intents and returns only after one storage
    /// sync has made all of their acceptance transactions durable.
    ///
    /// Each envelope is accepted exactly as
    /// [`Self::submit_intent_with_runtime_wal_ack`] accepts it, in order, and
    /// writes the same acceptance transaction. Only the sync is shared. No
    /// acceptance of the batch counts as durable, and none can be scheduled,
    /// before that sync succeeds.
    ///
    /// # Errors
    ///
    /// No handle is returned on error, so no submission of the batch is
    /// acknowledged.
    ///
    /// - If the runtime refuses an envelope before anything is written for it,
    ///   the envelopes before it are still synced. They stay accepted and
    ///   durable, as they would after a process loss between commit and
    ///   acknowledgement; submitting the same envelope again returns its
    ///   existing submission. The error of the refused envelope is returned.
    ///   The same holds if the WAL refuses an append before it reaches
    ///   storage.
    /// - If storage fails during an append or the sync, the in-memory intake
    ///   of every submission this call accepted is rolled back, the storage
    ///   error is returned, and the WAL refuses further work with
    ///   [`TrustedRuntimeWalError::StorageFailed`] until the host reopens
    ///   it. Storage may still hold some of the records; reopening recovers
    ///   whatever it holds.
    pub fn submit_intents_with_runtime_wal_ack(
        &mut self,
        envelopes: Vec<IngressEnvelope>,
    ) -> Result<Vec<IntentSubmissionHandle>, TrustedRuntimeHostError> {
        if self.host.runtime_wal.is_none() {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        }
        let mut handles = Vec::with_capacity(envelopes.len());
        let mut accepted = Vec::new();
        let mut failure = None;
        for envelope in envelopes {
            let marker = self.host.runtime.intent_submission_rollback_marker();
            match self.submit_intent_with_runtime_wal_ack_inner(
                envelope,
                AppIntentAdmission::Ordinary,
                CommitSync::Deferred,
            ) {
                Ok(handle) => {
                    if !handle.duplicate {
                        accepted.push((marker, handle));
                    }
                    handles.push(handle);
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        let Some(runtime_wal) = self.host.runtime_wal.as_mut() else {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        };
        let storage_error = if runtime_wal.storage_failed() {
            // An append failed. Its error is the one to report.
            failure.take()
        } else {
            // Sync whatever was appended: those records are in the log
            // whether or not the batch is acknowledged.
            runtime_wal.sync_deferred_commits().err().map(Into::into)
        };
        if let Some(error) = storage_error {
            // Nothing this call appended is known to be durable. Do not leave
            // it visible as accepted intake.
            for (marker, handle) in accepted.into_iter().rev() {
                self.host
                    .pending_echo_operation_actions
                    .remove(&handle.submission_id);
                self.host
                    .runtime
                    .rollback_intent_submission(marker, &handle);
            }
            return Err(error);
        }
        if let Some(error) = failure {
            return Err(error);
        }
        Ok(handles)
    }

    fn submit_intent_with_runtime_wal_ack_inner(
        &mut self,
        envelope: IngressEnvelope,
        admission: AppIntentAdmission,
        sync: CommitSync,
    ) -> Result<IntentSubmissionHandle, TrustedRuntimeHostError> {
        if self.host.runtime_wal.is_none() {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        }

        let is_echo_operation_action =
            echo_operation_action_invocation_bytes_v1(&envelope).is_some();
        let submission_rollback = self.host.runtime.intent_submission_rollback_marker();
        let handle = match admission {
            AppIntentAdmission::Ordinary => {
                self.host.runtime.submit_app_intent(envelope.clone())?
            }
            #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
            AppIntentAdmission::ContractInverse => self
                .host
                .runtime
                .submit_contract_inverse_intent(envelope.clone())?,
        };
        let Some(runtime_wal) = self.host.runtime_wal.as_mut() else {
            self.host
                .runtime
                .rollback_intent_submission(submission_rollback, &handle);
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        };
        // An occurrence already in inherited history admits nothing here, so
        // there is no acceptance to record.
        if handle.inherited_through.is_some() {
            return Ok(handle);
        }
        if handle.duplicate
            && runtime_wal
                .has_recorded_submission_acceptance(handle.submission_id, handle.ingress_id)
        {
            self.host.track_pending_echo_operation_action_v1(
                handle.submission_id,
                is_echo_operation_action,
            );
            return Ok(handle);
        }
        // A resend that resolved to a submission accepted under the original
        // identity recipe is recorded with that submission's retained
        // envelope, so the WAL's identity matches the handle on recovery.
        let envelope = if handle.ingress_id == envelope.ingress_id() {
            envelope
        } else {
            match self
                .host
                .runtime
                .witnessed_submission_envelope(&handle.submission_id)
                .cloned()
            {
                Some(retained) => retained,
                None => {
                    return Err(RuntimeError::WitnessedSubmissionEnvelopeUnavailable(
                        handle.submission_id,
                    )
                    .into())
                }
            }
        };
        if let Err(error) = runtime_wal.record_submission_acceptance(&envelope, handle, sync) {
            if matches!(sync, CommitSync::Deferred) {
                // Earlier records of this batch are appended and not synced.
                // A storage error may have left part of this one in the log
                // as well, and nothing readable there is durable: fail
                // closed. An append refused before it reached storage wrote
                // nothing, so only the writer cursor needs rebuilding.
                if matches!(error, TrustedRuntimeWalError::Store(_))
                    || runtime_wal.restore_cursor_after_refused_append().is_err()
                {
                    runtime_wal.fail_storage();
                }
                self.host
                    .runtime
                    .rollback_intent_submission(submission_rollback, &handle);
                return Err(error.into());
            }
            if matches!(
                runtime_wal.recover_filesystem_submission_acceptance_after_error(
                    handle.submission_id,
                    envelope.ingress_id(),
                ),
                StorageObservation::Present(())
            ) {
                self.host.track_pending_echo_operation_action_v1(
                    handle.submission_id,
                    is_echo_operation_action,
                );
                return Ok(handle);
            }
            self.host
                .runtime
                .rollback_intent_submission(submission_rollback, &handle);
            return Err(error.into());
        }
        self.host
            .track_pending_echo_operation_action_v1(handle.submission_id, is_echo_operation_action);
        Ok(handle)
    }

    /// Resolves one installed contract inverse from durable causal evidence and
    /// submits it through the normal WAL-backed ingress boundary.
    ///
    /// The installed contract defines inverse semantics. Echo validates the
    /// target receipt, canonical submission, exact contract artifact, and
    /// current frontier before admitting the produced intent with the target
    /// receipt and current frontier receipts as causal parents. This method does
    /// not stage or tick.
    ///
    /// # Errors
    ///
    /// Returns a typed inverse obstruction when required causal evidence or the
    /// matching contract law is unavailable. Returns the usual trusted-host
    /// error when WAL-backed submission cannot be durably acknowledged.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn submit_contract_inverse_with_runtime_wal_ack(
        &mut self,
        request: ContractInverseAdmissionRequest,
    ) -> Result<IntentSubmissionHandle, TrustedRuntimeHostError> {
        if self.host.runtime_wal.is_none() {
            return Err(TrustedRuntimeHostError::RuntimeWalUnavailable);
        }
        let envelope = self.host.resolve_contract_inverse_envelope(&request)?;
        self.submit_intent_with_runtime_wal_ack_inner(
            envelope,
            AppIntentAdmission::ContractInverse,
            CommitSync::Now,
        )
    }

    /// Recovers the typed causal derivation for one admitted inverse receipt.
    ///
    /// Ordinary non-inverse receipts return `Ok(None)`. The returned derivation
    /// is reconstructed from retained receipt correlation and witnessed ingress
    /// material, so callers do not need process-local request maps.
    ///
    /// # Errors
    ///
    /// Returns a typed obstruction when the requested receipt, its witnessed
    /// submission, inverse target, or current-basis receipt evidence is missing
    /// or internally ambiguous.
    pub fn contract_inverse_derivation(
        &self,
        inverse_receipt_ref: &crate::CausalTickReceiptRef,
    ) -> Result<Option<ContractInverseDerivation>, ContractInverseHistoryObstruction> {
        self.host.contract_inverse_derivation(inverse_receipt_ref)
    }

    /// Reads one bounded page of retained causal receipt history at an explicit basis.
    ///
    /// The page is reconstructed from recovered receipt correlations, witnessed
    /// submissions, retained provenance, and typed inverse-parent roles. It does
    /// not tick, stage ingress, mutate application state, or grant WAL authority.
    ///
    /// # Errors
    ///
    /// Returns a typed obstruction when the request is out of bounds, its
    /// continuation cursor does not match, or required retained evidence is
    /// missing or inconsistent.
    pub fn causal_receipt_history(
        &self,
        request: CausalReceiptHistoryRequest,
    ) -> Result<CausalReceiptHistoryPage, CausalReceiptHistoryObstruction> {
        crate::causal_receipt_history::causal_receipt_history(
            &self.host.runtime,
            &self.host.provenance,
            request,
        )
    }

    /// Observes the product-facing outcome for one witnessed submission.
    ///
    /// After a storage failure the log can hold a submission or a decision
    /// that this host does not know. So it does not answer
    /// [`IntentOutcome::Unknown`] or [`IntentOutcome::Pending`] then, but
    /// [`IntentOutcome::Obstructed`] by a runtime fault.
    #[must_use]
    pub fn observe_intent_outcome(&self, submission_id: &Hash) -> IntentOutcome {
        let outcome = self.host.runtime.observe_app_intent_outcome(submission_id);
        let undecided = matches!(
            outcome,
            IntentOutcome::Unknown { .. } | IntentOutcome::Pending { .. }
        );
        if undecided && self.storage_failed() {
            let submission_id = *submission_id;
            return IntentOutcome::Obstructed {
                submission_id,
                obstruction: ContractObstruction::new(
                    ContractObstructionKind::RuntimeFault,
                    ContractObstructionSubject::Submission { submission_id },
                ),
            };
        }
        outcome
    }

    fn storage_failed(&self) -> bool {
        self.host
            .runtime_wal
            .as_ref()
            .is_some_and(TrustedRuntimeWal::storage_failed)
    }

    /// Runs a read-only observation through the current installed-query path.
    ///
    /// # Errors
    ///
    /// Returns an observation error when the query is unsupported, malformed, or
    /// obstructed by the requested basis/aperture/budget. After a storage
    /// failure the latest state is [`ObservationError::ObservationUnavailable`]:
    /// the log can hold a later one.
    pub fn observe(
        &self,
        request: ObservationRequest,
    ) -> Result<ObservationArtifact, ObservationError> {
        let ObservationCoordinate { worldline_id, at } = request.coordinate;
        if at == ObservationAt::Frontier && self.storage_failed() {
            return Err(ObservationError::ObservationUnavailable { worldline_id, at });
        }
        ObservationService::observe(
            &self.host.runtime,
            &self.host.provenance,
            &self.host.engine,
            request,
        )
    }
}

fn provenance_from_runtime(
    runtime: &WorldlineRuntime,
) -> Result<ProvenanceService, TrustedRuntimeHostError> {
    Ok(crate::effect_package_host::provenance_from_runtime(
        runtime,
    )?)
}

fn retained_state_delta_for_correlation(
    provenance: &ProvenanceService,
    correlation: &ReceiptCorrelationRecord,
) -> Result<(WalRuntimeStateDeltaRecord, Hash), TrustedRuntimeHostError> {
    let provenance_tick = correlation
        .worldline_tick_after
        .checked_sub(1)
        .ok_or(RetainedProvenanceError::Inconsistent(
            "worldline tick after",
        ))
        .map_err(TrustedRuntimeWalError::from)?;
    let entry = provenance.entry(correlation.head_key.worldline_id, provenance_tick)?;
    if entry.head_key != Some(correlation.head_key)
        || entry.commit_global_tick != correlation.commit_global_tick
        || entry.expected.commit_hash != correlation.commit_hash
    {
        return Err(
            TrustedRuntimeWalError::from(RetainedProvenanceError::Inconsistent(
                "receipt-correlated provenance",
            ))
            .into(),
        );
    }
    let state_delta = WalRuntimeStateDeltaRecord::from_provenance_entry(
        correlation.tick_receipt_digest,
        correlation.contract.clone(),
        entry,
    )
    .map_err(TrustedRuntimeWalError::from)?;
    let digest = state_delta.digest().map_err(TrustedRuntimeWalError::from)?;
    Ok((state_delta, digest))
}

fn causal_anchor_transaction_digest(
    causal_anchor_frontier: Hash,
    claim_digest: &Hash,
    support_policy_digest: &Hash,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime:causal-anchor-transaction:v1\0");
    hasher.update(&causal_anchor_frontier);
    hasher.update(claim_digest);
    hasher.update(support_policy_digest);
    hasher.finalize().into()
}

fn acceptance_evidence_digest(handle: IntentSubmissionHandle) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"acceptance-evidence");
    hasher.update(&handle.ingress_id);
    hasher.update(handle.head_key.worldline_id.as_bytes());
    hasher.update(handle.head_key.head_id.as_bytes());
    hasher.update(&handle.submission_id);
    hasher.update(&handle.submission_generation.as_u64().to_le_bytes());
    hasher.update(&[u8::from(handle.duplicate)]);
    hasher.finalize().into()
}

fn submission_envelope_record(
    envelope: &IngressEnvelope,
    handle: IntentSubmissionHandle,
) -> WalSubmissionEnvelopeRecord {
    WalSubmissionEnvelopeRecord {
        submission_id: handle.submission_id,
        canonical_envelope_digest: envelope.ingress_id(),
        submission_generation: handle.submission_generation.as_u64(),
        head_key: handle.head_key,
        retained_envelope_bytes: envelope.to_retained_bytes(),
    }
}

fn submission_transaction_digest(
    handle: IntentSubmissionHandle,
    record: SubmissionAcceptanceRecord,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"submission-transaction");
    hasher.update(&handle.submission_id);
    hasher.update(&handle.ingress_id);
    hasher.update(&handle.submission_generation.as_u64().to_le_bytes());
    hasher.update(&record.canonical_envelope_digest);
    hasher.update(&record.acceptance_evidence_digest);
    hasher.finalize().into()
}

#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
fn installed_contract_host_admission_digest(
    submission: &IntentSubmissionRecord,
    contract: &crate::ContractEvidenceIdentity,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(INSTALLED_CONTRACT_HOST_ADMISSION_DIGEST_DOMAIN);
    hasher.update(&submission.submission_id);
    hasher.update(&submission.ingress_id);
    hasher.update(submission.head_key.worldline_id.as_bytes());
    hasher.update(submission.head_key.head_id.as_bytes());
    hasher.update(contract.package_id.as_bytes());
    hasher.update(&contract.op_id.to_le_bytes());
    hasher.finalize().into()
}

#[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
fn provider_contract_host_admission_digest(
    submission: &IntentSubmissionRecord,
    contract: &crate::ProviderContractEvidenceIdentityV1,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PROVIDER_CONTRACT_HOST_ADMISSION_DIGEST_DOMAIN);
    hasher.update(&submission.submission_id);
    hasher.update(&submission.ingress_id);
    hasher.update(submission.head_key.worldline_id.as_bytes());
    hasher.update(submission.head_key.head_id.as_bytes());
    hasher.update(contract.package_id().as_bytes());
    hasher.update(&(contract.package_reference().coordinate().len() as u64).to_le_bytes());
    hasher.update(contract.package_reference().coordinate().as_bytes());
    hasher.update(&(contract.package_reference().digest().len() as u64).to_le_bytes());
    hasher.update(contract.package_reference().digest().as_bytes());
    hasher.update(&contract.operation_id().to_le_bytes());
    hasher.update(contract.rule_id());
    hasher.finalize().into()
}

fn echo_operation_action_admission_digest(
    submission: &IntentSubmissionRecord,
    admitted: &AdmittedEchoOperationInvocation,
) -> Hash {
    echo_operation_action_admission_digest_from_parts(
        submission,
        admitted.package_id(),
        admitted.installed_operation_id(),
        admitted.admission_id(),
    )
}

fn echo_operation_action_admission_digest_from_parts(
    submission: &IntentSubmissionRecord,
    package_id: crate::EchoOperationPackageIdV1,
    installed_operation_id: crate::InstalledEchoOperationIdV1,
    invocation_admission_id: crate::EchoOperationInvocationAdmissionIdV1,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(ECHO_OPERATION_ACTION_ADMISSION_DIGEST_DOMAIN);
    hasher.update(&submission.submission_id);
    hasher.update(&submission.ingress_id);
    hasher.update(submission.head_key.worldline_id.as_bytes());
    hasher.update(submission.head_key.head_id.as_bytes());
    hasher.update(&package_id.as_hash());
    hasher.update(&installed_operation_id.as_hash());
    hasher.update(&invocation_admission_id.as_hash());
    hasher.finalize().into()
}

fn submission_frontier_digest(previous: Hash, record: SubmissionAcceptanceRecord) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"submission-frontier");
    hasher.update(&previous);
    hasher.update(&record.submission_id);
    hasher.update(&record.canonical_envelope_digest);
    hasher.update(&record.acceptance_evidence_digest);
    hasher.finalize().into()
}

/// Requires every recovered WAL tick decision to be the decision the restored
/// runtime derives from the retained receipt (#873).
///
/// A checksum-valid record cannot assert, for example, `NoMatchingRule` for a
/// submission the sealed attribution decided through receipt entries: the log
/// and the receipt would then give two contradictory decisions.
fn validate_recovered_tick_decisions(
    runtime: &WorldlineRuntime,
    receipts: &RecoveredReceiptIndex,
) -> Result<(), TrustedRuntimeWalError> {
    for (receipt_ref, recorded) in &receipts.decisions_by_receipt {
        let retained = wal_tick_decision_from_observation(
            runtime.observe_intent_outcome(&receipt_ref.submission_id),
            receipt_ref.receipt_content_digest,
        )?;
        if retained != *recorded {
            return Err(TrustedRuntimeWalError::TickDecisionMismatch {
                submission_id: receipt_ref.submission_id,
                recorded: *recorded,
                retained,
            });
        }
    }
    Ok(())
}

fn wal_tick_decision_from_observation(
    observation: IntentOutcomeObservation,
    expected_receipt_digest: Hash,
) -> Result<WalTickDecision, TrustedRuntimeWalError> {
    let (correlation, decision) = match observation {
        IntentOutcomeObservation::Decided {
            correlation,
            decision,
        } => (correlation, decision),
        IntentOutcomeObservation::UnknownSubmission { submission_id }
        | IntentOutcomeObservation::Pending { submission_id, .. } => {
            return Err(TrustedRuntimeWalError::TickOutcomeUnavailable {
                submission_id,
                receipt_digest: expected_receipt_digest,
            });
        }
    };
    if correlation.tick_receipt_digest != expected_receipt_digest {
        return Err(TrustedRuntimeWalError::TickReceiptDigestMismatch {
            expected_receipt_digest,
            observed_receipt_digest: correlation.tick_receipt_digest,
        });
    }
    Ok(match decision {
        IntentOutcomeDecision::Applied { .. } => WalTickDecision::Applied,
        IntentOutcomeDecision::Rejected {
            reason: TickReceiptRejection::FootprintConflict,
            ..
        } => WalTickDecision::RejectedFootprintConflict,
        IntentOutcomeDecision::Rejected {
            reason: TickReceiptRejection::ExecutableOperationObstruction,
            ..
        } => WalTickDecision::Obstructed,
        // A committed "no rule matched" decision is recordable (#873); a
        // receipt that yields no decision for the submission is not.
        IntentOutcomeDecision::NoMatchingRule => WalTickDecision::NoMatchingRule,
        IntentOutcomeDecision::NoMatchingReceiptEntry { .. } => {
            return Err(TrustedRuntimeWalError::TickOutcomeUnavailable {
                submission_id: correlation.submission_id,
                receipt_digest: expected_receipt_digest,
            });
        }
    })
}

#[cfg(test)]
// Production items follow this module. Moving it to the end of the file is a
// 1,300-line relocation that belongs with the split of this file (#821).
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::items_after_test_module
)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        CausalTickReceiptRef, GlobalTick, IngressSubmissionGeneration, IngressTarget, WorldlineId,
        WorldlineTick, WriterHeadKey,
    };
    use bytes::Bytes;

    /// The reader-predicate gate for V3's blocker checks at their helpers
    /// (flyingrobots/echo#1372): an empty list, a list out of order, and a
    /// list that differs from the expected one are refused, and accepted
    /// with only V3 removed.
    #[test]
    pub(crate) fn conflict_blocker_predicate_is_proved_by_a_mutation() {
        use crate::echo_operation::reader_predicate::{
            disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
        };
        assert!(conflict_blockers_are_ordered_v1(&[0, 2]));
        assert!(conflict_blockers_agree_v1(&[0, 2], &[0, 2]));
        let ordered: [&[u32]; 3] = [&[], &[1, 0], &[0, 0]];
        for blocked_by in ordered {
            assert!(
                !conflict_blockers_are_ordered_v1(blocked_by),
                "{blocked_by:?}"
            );
            let _off = disable_reader_predicate_for_test(Pred::V3);
            assert!(
                conflict_blockers_are_ordered_v1(blocked_by),
                "{blocked_by:?}"
            );
        }
        assert!(!conflict_blockers_agree_v1(&[0], &[1]));
        let _off = disable_reader_predicate_for_test(Pred::V3);
        assert!(conflict_blockers_agree_v1(&[0], &[1]));
    }

    /// The reader-predicate gate for V20 at the member-kind check, the
    /// narrowest boundary where it fails alone (flyingrobots/echo#1372; C016
    /// N4 rule 6; council ruling on V20, 2026-12-05). Every tag 0 cause
    /// against every member kind and context: causes 1 to 3 only for a
    /// bounded read; cause 4 for an effect in any record, for a fixed member
    /// only in a record that does not abort and whose unit holds an effect,
    /// and never for a bounded read. Each refusal names its case, and is
    /// accepted with only V20 removed. At the host, the unit replay of
    /// flyingrobots/echo#1289 also refuses the cause-4 vectors.
    #[test]
    pub(crate) fn key_deferral_predicate_is_proved_by_a_mutation() {
        use crate::echo_operation::reader_predicate::{
            disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
        };
        use NoArmMemberV1::{BoundedRead, Effect, Fixed};
        let other_cause_fixed =
            "V20: a fixed member records a tag 0 cause other than a key deferral";
        let other_cause_effect =
            "V20: an effect member records a tag 0 cause other than a key deferral";
        let fixed_abort = "V20: a fixed member records a tag 0 key deferral in an aborting unit";
        let fixed_no_effect =
            "V20: a fixed member records a tag 0 key deferral in a unit without an effect";
        let read_deferral = "V20: a bounded-read member records a tag 0 key deferral";
        for cause in 1..=4_u8 {
            for member in [BoundedRead, Effect, Fixed] {
                for aborts in [false, true] {
                    for unit_holds_effect in [false, true] {
                        let expected = match (member, cause) {
                            (BoundedRead, 1..=3) | (Effect, 4) => Ok(()),
                            (BoundedRead, _) => Err(read_deferral),
                            (Effect, _) => Err(other_cause_effect),
                            (Fixed, 4) if aborts => Err(fixed_abort),
                            (Fixed, 4) if !unit_holds_effect => Err(fixed_no_effect),
                            (Fixed, 4) => Ok(()),
                            (Fixed, _) => Err(other_cause_fixed),
                        };
                        let check = || {
                            no_arm_cause_fits_member_v1(cause, member, aborts, unit_holds_effect)
                        };
                        let case = (cause, member, aborts, unit_holds_effect);
                        assert_eq!(check(), expected, "{case:?}");
                        let _off = disable_reader_predicate_for_test(Pred::V20);
                        assert_eq!(check(), Ok(()), "V20 is the only check: {case:?}");
                    }
                }
            }
        }
    }

    type BorrowedActionOutcomeBatchWriter =
        for<'a> fn(
            &mut TrustedRuntimeWal,
            &[(ReceiptCorrelationRecord, WalTickDecision)],
            &BTreeMap<Hash, &'a EchoOperationActionOutcomeV1>,
            &WalRuntimeStateDeltaRecord,
            Hash,
        ) -> Result<WalTransactionCommit, TrustedRuntimeWalError>;

    #[test]
    fn tick_receipt_batch_accepts_borrowed_action_outcomes() {
        let writer: BorrowedActionOutcomeBatchWriter = TrustedRuntimeWal::record_tick_receipt_batch;
        assert!(std::ptr::fn_addr_eq(
            writer,
            TrustedRuntimeWal::record_tick_receipt_batch as BorrowedActionOutcomeBatchWriter
        ));
    }

    fn test_head_key() -> WriterHeadKey {
        WriterHeadKey {
            worldline_id: WorldlineId::from_bytes([9; 32]),
            head_id: crate::make_head_id("runtime-wal-test"),
        }
    }

    fn creation_scope_patch(node: crate::NodeKey) -> crate::WorldlineTickPatchV1 {
        let attachment = crate::AttachmentKey::node_alpha(node);
        let parent_warp = crate::make_warp_id("operation-wal-parent-root");
        let portal = crate::AttachmentKey::node_alpha(crate::NodeKey {
            warp_id: parent_warp,
            local_id: crate::make_node_id("operation-wal-parent-portal"),
        });
        let middle_warp = crate::make_warp_id("operation-wal-middle");
        let middle_portal = crate::AttachmentKey::node_alpha(crate::NodeKey {
            warp_id: middle_warp,
            local_id: crate::make_node_id("operation-wal-middle-portal"),
        });
        crate::WorldlineTickPatchV1 {
            header: crate::WorldlineTickHeaderV1 {
                commit_global_tick: GlobalTick::from_raw(1),
                policy_id: 7,
                rule_pack_id: [3; 32],
                plan_digest: [4; 32],
                decision_digest: [5; 32],
                rewrites_digest: [6; 32],
            },
            // The parent worldline root is intentionally different from the
            // descendant node's WARP id.
            warp_id: parent_warp,
            ops: vec![
                crate::WarpOp::UpsertNode {
                    node,
                    record: crate::NodeRecord {
                        ty: crate::make_type_id("operation-wal-created-node"),
                    },
                },
                crate::WarpOp::SetAttachment {
                    key: attachment,
                    value: Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
                        crate::make_type_id("operation-wal-created-attachment"),
                        Bytes::from_static(b"created"),
                    ))),
                },
            ],
            in_slots: vec![
                crate::SlotId::Node(node),
                crate::SlotId::Attachment(attachment),
                crate::SlotId::Attachment(portal),
                crate::SlotId::Attachment(middle_portal),
            ],
            out_slots: vec![
                crate::SlotId::Node(node),
                crate::SlotId::Attachment(attachment),
            ],
            patch_digest: [7; 32],
        }
    }

    fn creation_scope_parent_state(node: crate::NodeKey) -> crate::WorldlineState {
        let parent_warp = crate::make_warp_id("operation-wal-parent-root");
        let parent_node = crate::make_node_id("operation-wal-parent-portal");
        let portal = crate::AttachmentKey::node_alpha(crate::NodeKey {
            warp_id: parent_warp,
            local_id: parent_node,
        });
        let middle_warp = crate::make_warp_id("operation-wal-middle");
        let middle_node = crate::make_node_id("operation-wal-middle-portal");
        let middle_portal = crate::AttachmentKey::node_alpha(crate::NodeKey {
            warp_id: middle_warp,
            local_id: middle_node,
        });
        let child_root = crate::make_node_id("operation-wal-descendant-root");

        let mut parent_store = crate::GraphStore::new(parent_warp);
        parent_store.insert_node(
            parent_node,
            crate::NodeRecord {
                ty: crate::make_type_id("operation-wal-parent-node"),
            },
        );
        parent_store.set_node_attachment(
            parent_node,
            Some(crate::AttachmentValue::Descend(middle_warp)),
        );
        let mut middle_store = crate::GraphStore::new(middle_warp);
        middle_store.insert_node(
            middle_node,
            crate::NodeRecord {
                ty: crate::make_type_id("operation-wal-middle-node"),
            },
        );
        middle_store.set_node_attachment(
            middle_node,
            Some(crate::AttachmentValue::Descend(node.warp_id)),
        );
        let mut child_store = crate::GraphStore::new(node.warp_id);
        child_store.insert_node(
            child_root,
            crate::NodeRecord {
                ty: crate::make_type_id("operation-wal-descendant-root-node"),
            },
        );

        let mut warp_state = crate::WarpState::new();
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: parent_warp,
                root_node: parent_node,
                parent: None,
            },
            parent_store,
        );
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: middle_warp,
                root_node: middle_node,
                parent: Some(portal),
            },
            middle_store,
        );
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: node.warp_id,
                root_node: child_root,
                parent: Some(middle_portal),
            },
            child_store,
        );
        crate::WorldlineState::new(
            warp_state,
            crate::NodeKey {
                warp_id: parent_warp,
                local_id: parent_node,
            },
        )
        .expect("the recovery parent-state fixture is lawful")
    }

    fn recovery_index_installation(operation_coordinate: &str) -> InstalledEchoOperation {
        let authority_profile_identity = [0x17; 32];
        let budget = crate::EchoOperationBudgetV1::new(7, 1_024, 1_024);
        let package = crate::ExecutableOperationPackage::new(
            operation_coordinate,
            "echo.test.RecoveryIndex.Obstruction.v1",
            crate::EchoOperationSemanticClosure::new(
                [0x10; 32],
                [0x11; 32],
                [0x12; 32],
                [0x13; 32],
                "echo.test.recovery-index-schema/v1",
                [0x14; 32],
                "echo.test.recovery-index-lawpack/v1",
                [0x15; 32],
            ),
            crate::echo_operation_target_profile_identity_v1(),
            authority_profile_identity,
            budget,
            crate::EchoOperationProgram::anchored_node_attachment_compare_and_set(
                crate::make_type_id("recovery-index-node"),
                crate::make_type_id("recovery-index-attachment"),
                128,
            ),
        );
        let package_bytes = package
            .to_canonical_bytes()
            .expect("the recovery-index package is canonical");
        let package_id = crate::echo_operation_package_id_v1(&package_bytes);
        let admitted = admit_operation_package(
            &crate::EchoOperationAdmissionPolicy::exact(
                package_id.as_hash(),
                operation_coordinate,
                authority_profile_identity,
                budget,
            ),
            package_bytes,
        )
        .expect("the recovery-index package is admitted");
        installed_from_admitted(admitted)
    }

    #[test]
    fn operation_index_uses_one_current_recipe_even_without_action_outcomes() {
        let base = [0x20; 32];
        let installed = recovery_index_installation("echo.test.RecoveryIndex.a");
        let bytes = retain_operation_installation(&installed).expect("retained installation");
        let mut expected = blake3::Hasher::new();
        expected.update(b"echo:trusted-runtime-wal:executable-operation-index:v3\0");
        expected.update(&base);
        expected.update(&1u64.to_le_bytes());
        expected.update(&(bytes.len() as u64).to_le_bytes());
        expected.update(&bytes);
        expected.update(&0u64.to_le_bytes()); // No execution receipts.
        expected.update(&0u64.to_le_bytes()); // No Action outcomes.
        assert_eq!(
            recovered_echo_operation_index_root(base, &[installed], &[], &[],)
                .expect("current index"),
            *expected.finalize().as_bytes(),
        );
    }

    #[test]
    fn operation_index_canonicalizes_installation_order_without_a_second_catalog() {
        let a = recovery_index_installation("echo.test.RecoveryIndex.a");
        let b = recovery_index_installation("echo.test.RecoveryIndex.b");
        let forward =
            recovered_echo_operation_index_root([0x20; 32], &[a.clone(), b.clone()], &[], &[])
                .expect("forward catalog");
        let reversed = recovered_echo_operation_index_root([0x20; 32], &[b, a], &[], &[])
            .expect("reversed catalog");
        assert_eq!(forward, reversed);
    }

    #[test]
    fn operation_index_commits_empty_sections_under_the_same_current_domain() {
        let base = [0x20; 32];
        let mut expected = blake3::Hasher::new();
        expected.update(b"echo:trusted-runtime-wal:executable-operation-index:v3\0");
        expected.update(&base);
        for _ in 0..3 {
            expected.update(&0u64.to_le_bytes());
        }
        let root =
            recovered_echo_operation_index_root(base, &[], &[], &[]).expect("empty current index");
        assert_eq!(root, *expected.finalize().as_bytes());
        assert_ne!(root, base);
    }

    #[test]
    fn creation_wal_scope_accepts_descendants_and_rejects_mutated_shapes() {
        let node = crate::NodeKey {
            warp_id: crate::make_warp_id("operation-wal-descendant"),
            local_id: crate::make_node_id("operation-wal-created-node"),
        };
        let installed_program =
            crate::EchoOperationProgram::anchored_node_attachment_create_if_absent(
                crate::make_type_id("operation-wal-created-node"),
                crate::make_type_id("operation-wal-created-attachment"),
                7,
            );
        let update_program = crate::EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id("operation-wal-created-node"),
            crate::make_type_id("operation-wal-created-attachment"),
            7,
        );
        let patch = creation_scope_patch(node);
        let parent_state = creation_scope_parent_state(node);
        assert_eq!(
            operation_patch_scope_v1(&patch, &installed_program),
            Some(node),
            "the parent worldline root must not erase descendant operation scope"
        );
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(&patch, &installed_program, &parent_state),
            Some(node),
            "activation recovery must corroborate the exact retained portal chain"
        );
        assert!(operation_application_basis_matches_scope_v1(
            &installed_program,
            node,
            crate::echo_operation_anchored_node_absent_application_basis_v1(node),
            &patch,
            &parent_state,
        ));
        assert!(
            !operation_application_basis_matches_scope_v1(
                &installed_program,
                node,
                EchoOperationApplicationBasisV1::new([0x91; 32], [0x92; 32]),
                &patch,
                &parent_state,
            ),
            "creation recovery must bind the receipt to the canonical absence proposition"
        );

        let mut node_occupied_parent = parent_state.clone();
        node_occupied_parent
            .warp_state_mut()
            .store_mut(&node.warp_id)
            .expect("the fixture retains its descendant store")
            .insert_node(
                node.local_id,
                crate::NodeRecord {
                    ty: crate::make_type_id("operation-wal-existing-node"),
                },
            );
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(
                &patch,
                &installed_program,
                &node_occupied_parent
            ),
            None,
            "creation recovery must reject an occupied node even when its attachment is absent"
        );

        let mut attachment_occupied_parent = parent_state.clone();
        attachment_occupied_parent
            .warp_state_mut()
            .store_mut(&node.warp_id)
            .expect("the fixture retains its descendant store")
            .set_node_attachment(
                node.local_id,
                Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
                    crate::make_type_id("operation-wal-existing-attachment"),
                    Bytes::from_static(b"occupied"),
                ))),
            );
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(
                &patch,
                &installed_program,
                &attachment_occupied_parent
            ),
            None,
            "creation recovery must reject an orphan attachment even when its node is absent"
        );

        let mut fully_occupied_parent = node_occupied_parent;
        fully_occupied_parent
            .warp_state_mut()
            .store_mut(&node.warp_id)
            .expect("the fixture retains its descendant store")
            .set_node_attachment(
                node.local_id,
                Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
                    crate::make_type_id("operation-wal-existing-attachment"),
                    Bytes::from_static(b"occupied"),
                ))),
            );
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(
                &patch,
                &installed_program,
                &fully_occupied_parent
            ),
            None,
            "creation recovery must reject a fully occupied target"
        );

        assert_eq!(
            operation_patch_scope_v1(&patch, &update_program),
            None,
            "the update profile must reject the creation program's two-op patch"
        );

        let mut missing_portal_read = patch.clone();
        missing_portal_read.in_slots.retain(|slot| {
            matches!(
                slot,
                crate::SlotId::Node(candidate) if candidate == &node
            ) || matches!(
                slot,
                crate::SlotId::Attachment(candidate)
                    if candidate == &crate::AttachmentKey::node_alpha(node)
            )
        });
        assert_eq!(
            operation_patch_scope_v1(&missing_portal_read, &installed_program),
            None,
            "a descendant operation must retain the root portal dependency"
        );

        let mut duplicate_portal_read = patch.clone();
        duplicate_portal_read
            .in_slots
            .push(duplicate_portal_read.in_slots[2]);
        assert_eq!(
            operation_patch_scope_v1(&duplicate_portal_read, &installed_program),
            None,
            "a descendant operation must reject duplicate portal dependencies"
        );

        let mut substituted_root_portal = patch.clone();
        substituted_root_portal.in_slots[2] =
            crate::SlotId::Attachment(crate::AttachmentKey::node_alpha(crate::NodeKey {
                warp_id: substituted_root_portal.warp_id,
                local_id: crate::make_node_id("operation-wal-unrelated-root-portal"),
            }));
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(
                &substituted_root_portal,
                &installed_program,
                &parent_state
            ),
            None,
            "recovery must reject an unrelated root-owned portal substituted for the exact descent chain"
        );

        let mut missing_middle_portal = patch.clone();
        missing_middle_portal.in_slots.remove(3);
        assert_eq!(
            operation_patch_scope_v1(&missing_middle_portal, &installed_program),
            Some(node),
            "the byte-shape layer alone cannot infer a portal's Descend target"
        );
        assert_eq!(
            operation_patch_scope_in_parent_state_v1(
                &missing_middle_portal,
                &installed_program,
                &parent_state
            ),
            None,
            "activation recovery must reject a patch that omits an intermediate portal"
        );

        let mut reversed = patch.clone();
        reversed.ops.reverse();
        assert_eq!(
            operation_patch_scope_v1(&reversed, &installed_program),
            None
        );

        let mut missing_node_write = patch.clone();
        missing_node_write.ops.remove(0);
        assert_eq!(
            operation_patch_scope_v1(&missing_node_write, &installed_program),
            None
        );

        let mut attachment_only_output = patch.clone();
        attachment_only_output.out_slots.remove(0);
        assert_eq!(
            operation_patch_scope_v1(&attachment_only_output, &installed_program),
            None
        );

        let mut mismatched_attachment = patch;
        let other_node = crate::NodeKey {
            warp_id: node.warp_id,
            local_id: crate::make_node_id("operation-wal-other-node"),
        };
        let crate::WarpOp::SetAttachment { key, .. } = &mut mismatched_attachment.ops[1] else {
            panic!("fixture has the canonical attachment operation");
        };
        *key = crate::AttachmentKey::node_alpha(other_node);
        assert_eq!(
            operation_patch_scope_v1(&mismatched_attachment, &installed_program),
            None
        );

        let mut wrong_node_type = creation_scope_patch(node);
        let crate::WarpOp::UpsertNode { record, .. } = &mut wrong_node_type.ops[0] else {
            panic!("fixture has the canonical node operation");
        };
        record.ty = crate::make_type_id("operation-wal-wrong-node-type");
        assert_eq!(
            operation_patch_scope_v1(&wrong_node_type, &installed_program),
            None,
            "recovery must reject a node type the installed program cannot emit"
        );

        let mut wrong_attachment_type = creation_scope_patch(node);
        let crate::WarpOp::SetAttachment { value, .. } = &mut wrong_attachment_type.ops[1] else {
            panic!("fixture has the canonical attachment operation");
        };
        *value = Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
            crate::make_type_id("operation-wal-wrong-attachment-type"),
            Bytes::from_static(b"created"),
        )));
        assert_eq!(
            operation_patch_scope_v1(&wrong_attachment_type, &installed_program),
            None,
            "recovery must reject an attachment type the installed program cannot emit"
        );

        let mut descended_attachment = creation_scope_patch(node);
        let crate::WarpOp::SetAttachment { value, .. } = &mut descended_attachment.ops[1] else {
            panic!("fixture has the canonical attachment operation");
        };
        *value = Some(crate::AttachmentValue::Descend(crate::make_warp_id(
            "operation-wal-hidden-descendant",
        )));
        assert_eq!(
            operation_patch_scope_v1(&descended_attachment, &installed_program),
            None,
            "recovery must reject attachment algebras the installed program cannot emit"
        );

        let mut oversized_attachment = creation_scope_patch(node);
        let crate::WarpOp::SetAttachment { value, .. } = &mut oversized_attachment.ops[1] else {
            panic!("fixture has the canonical attachment operation");
        };
        *value = Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
            crate::make_type_id("operation-wal-created-attachment"),
            Bytes::from_static(b"too-long"),
        )));
        assert_eq!(
            operation_patch_scope_v1(&oversized_attachment, &installed_program),
            None,
            "recovery must enforce the installed program's replacement bound"
        );
    }

    #[test]
    fn operation_recovery_rejects_uncorroborated_frontier_root() {
        let expected_frontiers = [AffectedFrontier {
            kind: AffectedFrontierKind::ExecutableOperationCatalog,
            before_digest: [1; 32],
            after_digest: [2; 32],
        }];
        let expected = affected_frontiers_root(&expected_frontiers);
        let actual = [3; 32];
        let transaction_id = WalTransactionId::from_hash([4; 32]);
        let transaction = crate::causal_wal::WalRecoveredTransaction {
            commit: WalTransactionCommit {
                writer_epoch: WriterEpochId::from_hash([5; 32]),
                transaction_id,
                transaction_kind: WalTransactionKind::ExecutableOperationInstallation,
                first_lsn: Lsn::from_raw(0),
                last_lsn: Lsn::from_raw(0),
                record_count: 1,
                records_root: [6; 32],
                affected_frontiers_root: actual,
                previous_committed_transaction_digest: [7; 32],
                durability_mode: WalDurabilityMode::StrictFilesystem,
                schema_version: 1,
                commit_digest: [8; 32],
            },
            frames: Vec::new(),
        };

        assert_eq!(
            validate_echo_operation_frontier_root(&transaction, &expected_frontiers),
            Err(TrustedRuntimeWalError::EchoOperationFrontierMismatch {
                transaction_id: transaction_id.as_hash(),
                expected,
                actual,
            })
        );
    }

    /// A compare-and-set has one patch for each outcome: empty when the
    /// replacement equalled the value, and a write of another value when it
    /// did not.
    #[test]
    fn operation_recovery_refuses_a_write_of_the_value_already_held() {
        let warp_id = crate::make_warp_id("operation-recovery-held");
        let root = crate::make_node_id("operation-recovery-held-root");
        let node = crate::NodeKey {
            warp_id,
            local_id: root,
        };
        let node_type = crate::make_type_id("operation-recovery-node");
        let atom_type = crate::make_type_id("operation-recovery-attachment");
        let atom = |bytes: &'static [u8]| {
            crate::AttachmentValue::Atom(crate::AtomPayload::new(
                atom_type,
                Bytes::from_static(bytes),
            ))
        };
        let mut store = crate::GraphStore::new(warp_id);
        store.insert_node(root, crate::NodeRecord { ty: node_type });
        store.set_node_attachment(root, Some(atom(b"held")));
        let parent = crate::WorldlineState::from_root_store(store, root)
            .expect("the fixture state has one lawful root");
        let slot = crate::AttachmentKey::node_alpha(node);
        let accepts = |ops: Vec<crate::WarpOp>| {
            let patch = crate::WorldlineTickPatchV1 {
                header: crate::WorldlineTickHeaderV1 {
                    commit_global_tick: GlobalTick::from_raw(1),
                    policy_id: 7,
                    rule_pack_id: [21; 32],
                    plan_digest: [22; 32],
                    decision_digest: [23; 32],
                    rewrites_digest: [24; 32],
                },
                warp_id,
                ops,
                in_slots: vec![crate::SlotId::Node(node), crate::SlotId::Attachment(slot)],
                out_slots: Vec::new(),
                patch_digest: [25; 32],
            };
            operation_application_basis_matches_scope_v1(
                &crate::EchoOperationProgram::anchored_node_attachment_compare_and_set(
                    node_type, atom_type, 7,
                ),
                node,
                crate::echo_operation_anchored_node_application_basis_v1(node, atom_type, b"held"),
                &patch,
                &parent,
            )
        };
        let write = |bytes| {
            vec![crate::WarpOp::SetAttachment {
                key: slot,
                value: Some(atom(bytes)),
            }]
        };
        assert!(accepts(Vec::new()));
        assert!(accepts(write(b"other")));
        assert!(!accepts(write(b"held")));
    }

    #[test]
    fn operation_recovery_requires_tick_scope_to_bind_the_patch_target() {
        let node = crate::NodeKey {
            warp_id: crate::make_warp_id("operation-recovery-scope"),
            local_id: crate::make_node_id("operation-recovery-target"),
        };
        let attachment_slot = crate::AttachmentKey::node_alpha(node);
        let rule_id = [21; 32];
        let attachment_type = crate::make_type_id("operation-recovery-attachment");
        let program = crate::EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id("operation-recovery-node"),
            attachment_type,
            7,
        );
        let runtime_patch = crate::WarpTickPatchV1::new(
            7,
            rule_id,
            crate::TickCommitStatus::Committed,
            vec![
                crate::SlotId::Node(node),
                crate::SlotId::Attachment(attachment_slot),
            ],
            vec![crate::SlotId::Attachment(attachment_slot)],
            vec![crate::WarpOp::SetAttachment {
                key: attachment_slot,
                value: Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
                    attachment_type,
                    Bytes::from_static(b"updated"),
                ))),
            }],
        );
        let patch = crate::WorldlineTickPatchV1 {
            header: crate::WorldlineTickHeaderV1 {
                commit_global_tick: GlobalTick::from_raw(1),
                policy_id: runtime_patch.policy_id(),
                rule_pack_id: runtime_patch.rule_pack_id(),
                plan_digest: [22; 32],
                decision_digest: [23; 32],
                rewrites_digest: [24; 32],
            },
            warp_id: node.warp_id,
            ops: runtime_patch.ops().to_vec(),
            in_slots: runtime_patch.in_slots().to_vec(),
            out_slots: runtime_patch.out_slots().to_vec(),
            patch_digest: runtime_patch.digest(),
        };
        let receipt = |scope, scope_hash| {
            crate::TickReceipt::new(
                crate::TxId::from_raw(1),
                vec![crate::TickReceiptEntry {
                    rule_id,
                    scope_hash,
                    scope,
                    disposition: crate::TickReceiptDisposition::Applied,
                }],
                vec![Vec::new()],
            )
        };
        let valid = receipt(node, crate::scope_hash(&rule_id, &node));
        assert!(operation_tick_binds_patch_v1(
            &valid, &patch, rule_id, &program,
        ));

        let wrong_scope = crate::NodeKey {
            warp_id: node.warp_id,
            local_id: crate::make_node_id("operation-recovery-wrong-scope"),
        };
        let self_consistent_wrong_scope =
            receipt(wrong_scope, crate::scope_hash(&rule_id, &wrong_scope));
        assert!(!operation_tick_binds_patch_v1(
            &self_consistent_wrong_scope,
            &patch,
            rule_id,
            &program,
        ));

        let forged_scope_hash = receipt(node, [25; 32]);
        assert!(!operation_tick_binds_patch_v1(
            &forged_scope_hash,
            &patch,
            rule_id,
            &program,
        ));

        // A replacement that equalled the value wrote nothing. Its reads
        // name the target, and the Tick's scope still has to be that one.
        let mut unchanged = patch;
        unchanged.ops.clear();
        assert!(
            !operation_tick_binds_patch_v1(&valid, &unchanged, rule_id, &program),
            "a patch cannot declare a write it does not make"
        );
        unchanged.out_slots.clear();
        assert!(operation_tick_binds_patch_v1(
            &valid, &unchanged, rule_id, &program,
        ));
        assert!(!operation_tick_binds_patch_v1(
            &self_consistent_wrong_scope,
            &unchanged,
            rule_id,
            &program,
        ));
        let mut without_its_value = unchanged.clone();
        without_its_value
            .in_slots
            .retain(|slot| matches!(slot, crate::SlotId::Node(_)));
        assert!(!operation_tick_binds_patch_v1(
            &valid,
            &without_its_value,
            rule_id,
            &program,
        ));
        let creation = crate::EchoOperationProgram::anchored_node_attachment_create_if_absent(
            crate::make_type_id("operation-recovery-node"),
            attachment_type,
            7,
        );
        assert!(
            !operation_tick_binds_patch_v1(&valid, &unchanged, rule_id, &creation),
            "a creation always writes"
        );
    }

    #[test]
    fn operation_recovery_corroborates_non_genesis_parent_basis_material() {
        let head_key = test_head_key();
        let parent_state_root = [31; 32];
        let parent_commit = [32; 32];
        let parent_global_tick = GlobalTick::from_raw(7);
        let parent = ProvenanceEntry {
            worldline_id: head_key.worldline_id,
            worldline_tick: WorldlineTick::ZERO,
            commit_global_tick: parent_global_tick,
            head_key: Some(head_key),
            parents: Vec::new(),
            event_kind: crate::ProvenanceEventKind::LocalCommit,
            expected: crate::HashTriplet {
                state_root: parent_state_root,
                patch_digest: [33; 32],
                commit_hash: parent_commit,
            },
            patch: None,
            tick_receipt: None,
            outputs: Vec::new(),
            atom_writes: Vec::new(),
        };
        let child = ProvenanceEntry {
            worldline_id: head_key.worldline_id,
            worldline_tick: WorldlineTick::from_raw(1),
            commit_global_tick: GlobalTick::from_raw(8),
            head_key: Some(head_key),
            parents: vec![parent.as_ref()],
            event_kind: crate::ProvenanceEventKind::LocalCommit,
            expected: crate::HashTriplet {
                state_root: [34; 32],
                patch_digest: [35; 32],
                commit_hash: [36; 32],
            },
            patch: None,
            tick_receipt: None,
            outputs: Vec::new(),
            atom_writes: Vec::new(),
        };
        let basis = EchoOperationEvaluationBasisV1::new(
            head_key,
            WorldlineTick::from_raw(1),
            Some(parent_global_tick),
            parent_state_root,
            parent_commit,
            EchoOperationApplicationBasisV1::new([37; 32], [38; 32]),
        );
        let parent_coordinate = (parent.worldline_id, parent.worldline_tick);
        assert!(
            validate_operation_receipt_parent_material(basis, &child, &BTreeMap::new()).is_err()
        );
        let provenance = BTreeMap::from([(parent_coordinate, &parent)]);
        validate_operation_receipt_parent_material(basis, &child, &provenance)
            .expect("the exact retained parent corroborates every causal basis field");
        assert!(evaluation_basis_matches_recovered_coordinate(
            basis,
            &provenance
        ));

        let mut wrong_root = parent.clone();
        let mut other_writer = parent.clone();
        other_writer.head_key = Some(crate::WriterHeadKey {
            worldline_id: parent.worldline_id,
            head_id: crate::make_head_id("original-fork-writer"),
        });
        assert!(evaluation_basis_matches_recovered_coordinate(
            basis,
            &BTreeMap::from([(parent_coordinate, &other_writer)])
        ));
        wrong_root.expected.state_root = [39; 32];
        let provenance = BTreeMap::from([(parent_coordinate, &wrong_root)]);
        assert!(validate_operation_receipt_parent_material(basis, &child, &provenance).is_err());
        assert!(!evaluation_basis_matches_recovered_coordinate(
            basis,
            &provenance
        ));

        let mut wrong_global_tick = parent.clone();
        wrong_global_tick.commit_global_tick = GlobalTick::from_raw(9);
        let provenance = BTreeMap::from([(parent_coordinate, &wrong_global_tick)]);
        assert!(validate_operation_receipt_parent_material(basis, &child, &provenance).is_err());
        assert!(!evaluation_basis_matches_recovered_coordinate(
            basis,
            &provenance
        ));
    }

    fn test_correlation(receipt_digest: Hash) -> ReceiptCorrelationRecord {
        let head_key = test_head_key();
        ReceiptCorrelationRecord {
            ticketed_ingress_id: [1; 32],
            submission_id: [2; 32],
            ticket_digest: [3; 32],
            ingress_id: [4; 32],
            head_key,
            contract: None,
            commit_global_tick: GlobalTick::from_raw(1),
            worldline_tick_after: WorldlineTick::from_raw(1),
            tick_receipt_digest: receipt_digest,
            commit_hash: [5; 32],
            causal_receipt_ref: CausalTickReceiptRef {
                worldline_id: head_key.worldline_id,
                worldline_tick_after: WorldlineTick::from_raw(1),
                commit_global_tick: GlobalTick::from_raw(1),
                commit_hash: [5; 32],
                submission_id: [2; 32],
                ticket_digest: [3; 32],
                receipt_content_digest: receipt_digest,
            },
            causal_parent_receipts: Vec::new(),
        }
    }

    fn test_causal_anchor_claim(basis_frontier: CausalFrontierRef) -> CausalAnchorClaim {
        CausalAnchorClaim::from_admission_request(CausalAnchorAdmissionRequest {
            schema_version: crate::CAUSAL_ANCHOR_SCHEMA_VERSION,
            subject: crate::CausalAnchorSubject::new(
                "jedit",
                "BufferWorldline",
                "worldline:recovery-basis",
            ),
            basis_frontier,
            retained_roots: vec![crate::CausalAnchorRoot::AppSubjectRoot {
                app_id: "jedit".to_owned(),
                subject_kind: "RopeHead".to_owned(),
                id: "head:recovery-basis".to_owned(),
                role: crate::CausalAnchorAppRootRole::Authority,
            }],
            materialization_roots: Vec::new(),
            purpose: crate::CausalAnchorPurpose::Recovery,
        })
        .expect("test causal-anchor claim should be valid")
    }

    #[test]
    fn runtime_wal_recovery_rejects_anchor_claimed_at_unrelated_basis() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let recovered_basis = wal.current_causal_anchor_basis();
        let claimed_basis = CausalFrontierRef::from_digest([0x5a; 32]);
        assert_ne!(claimed_basis, recovered_basis);
        wal.record_causal_anchor_admission(test_causal_anchor_claim(claimed_basis), [0x6b; 32])
            .expect("internal test setup should append malformed historical evidence");

        let report = wal
            .store
            .recover_read_only()
            .expect("malformed committed transaction should remain physically readable");
        let cursor_error = TrustedRuntimeWalCursor::from_recovery(&report)
            .expect_err("writer recovery must reject the unrelated anchor basis");
        assert!(matches!(
            cursor_error,
            TrustedRuntimeWalError::CausalAnchorBasisMismatch {
                claimed,
                recovered,
                ..
            } if claimed == claimed_basis.frontier_digest
                && recovered == recovered_basis.frontier_digest
        ));

        let reading_error = wal
            .recover_read_only()
            .expect_err("recovery must reject an anchor claim at an unrelated basis");
        assert!(matches!(
            reading_error,
            TrustedRuntimeWalError::CausalAnchorBasisMismatch {
                claimed,
                recovered,
                ..
            } if claimed == claimed_basis.frontier_digest
                && recovered == recovered_basis.frontier_digest
        ));
    }

    #[test]
    fn runtime_wal_recovery_rejects_unattested_anchor_frontier_transition() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let claim = test_causal_anchor_claim(wal.current_causal_anchor_basis());
        let support_policy_digest = [0x7c; 32];
        let transaction_id = WalTransactionId::from_hash(causal_anchor_transaction_digest(
            wal.causal_anchor_frontier_digest,
            claim.claim_digest(),
            &support_policy_digest,
        ));
        let transaction = build_causal_anchor_admission_transaction(
            wal.causal_anchor_builder(transaction_id),
            claim,
            support_policy_digest,
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::CausalAnchorIndex,
                before_digest: [0x8d; 32],
                after_digest: [0x9e; 32],
            }],
        )
        .expect("internal test setup should build malformed frontier evidence");
        wal.append_transaction(transaction)
            .expect("malformed historical evidence should remain physically appendable");

        let report = wal
            .store
            .recover_read_only()
            .expect("malformed committed transaction should remain physically readable");
        let cursor_error = TrustedRuntimeWalCursor::from_recovery(&report)
            .expect_err("writer recovery must reject an unattested anchor frontier transition");
        assert!(matches!(
            cursor_error,
            TrustedRuntimeWalError::CausalAnchorFrontierMismatch { .. }
        ));

        let reading_error = wal
            .recover_read_only()
            .expect_err("read-only recovery must reject an unattested anchor frontier transition");
        assert!(matches!(
            reading_error,
            TrustedRuntimeWalError::CausalAnchorFrontierMismatch { .. }
        ));
    }

    #[test]
    fn causal_anchor_recovery_traversal_drives_cursor_and_witnessed_history() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let claim = test_causal_anchor_claim(wal.current_causal_anchor_basis());
        wal.record_causal_anchor_admission(claim, [0x4f; 32])
            .expect("test causal-anchor admission should commit");
        let report = wal
            .store
            .recover_read_only()
            .expect("committed causal-anchor admission should recover");

        let traversal = traverse_recovered_causal_anchors(&report)
            .expect("shared causal-anchor traversal should validate recovery");
        let cursor = TrustedRuntimeWalCursor::from_recovery(&report)
            .expect("writer cursor should consume the shared traversal");
        let (history, frontiers) = recover_witnessed_causal_anchor_history(&report)
            .expect("read-only history should consume the shared traversal");

        assert_eq!(history.len(), 1);
        assert_eq!(history.len(), traversal.history.len());
        assert_eq!(frontiers, traversal.causal_history_frontiers);
        assert_eq!(
            cursor.causal_history_frontier_digest,
            traversal
                .causal_history_frontiers
                .last()
                .expect("traversal must retain its terminal frontier")
                .frontier_digest
        );
        assert_eq!(
            cursor.causal_anchor_frontier_digest,
            traversal.causal_anchor_frontier_digest
        );
    }

    #[test]
    fn causal_anchor_claim_lookup_uses_projection_without_wal_replay() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let claim = test_causal_anchor_claim(wal.current_causal_anchor_basis());
        let claim_digest = *claim.claim_digest();
        let admitted = wal
            .record_causal_anchor_admission(claim, [0x5f; 32])
            .expect("test causal-anchor admission should commit");
        wal.recover_read_only_call_count.set(0);

        let recovered = wal
            .causal_anchor_by_claim(&claim_digest, None)
            .expect("claim lookup should use a validated projection");

        assert_eq!(recovered, Some(admitted));
        assert_eq!(
            wal.recover_read_only_call_count.get(),
            0,
            "idempotency lookup must not replay committed WAL history"
        );
    }

    #[test]
    fn runtime_wal_tick_decision_rejects_pending_observation_as_invariant() {
        let err = wal_tick_decision_from_observation(
            IntentOutcomeObservation::Pending {
                submission_id: [2; 32],
                submission_generation: IngressSubmissionGeneration::from_raw(1),
                ticketed_ingress_id: Some([6; 32]),
            },
            [7; 32],
        )
        .expect_err("pending outcome cannot produce scheduler tick WAL evidence");

        assert!(matches!(
            err,
            TrustedRuntimeWalError::TickOutcomeUnavailable {
                submission_id,
                receipt_digest,
            } if submission_id == [2; 32] && receipt_digest == [7; 32]
        ));
    }

    #[test]
    fn runtime_wal_tick_decision_rejects_receipt_digest_mismatch_as_invariant() {
        let err = wal_tick_decision_from_observation(
            IntentOutcomeObservation::Decided {
                correlation: Box::new(test_correlation([8; 32])),
                decision: IntentOutcomeDecision::Applied {
                    receipt_entry_index: 0,
                    rule_id: [9; 32],
                },
            },
            [7; 32],
        )
        .expect_err("mismatched receipt digest cannot produce scheduler tick WAL evidence");

        assert!(matches!(
            err,
            TrustedRuntimeWalError::TickReceiptDigestMismatch {
                expected_receipt_digest,
                observed_receipt_digest,
            } if expected_receipt_digest == [7; 32] && observed_receipt_digest == [8; 32]
        ));
    }

    #[test]
    fn runtime_wal_tick_decision_rejects_missing_receipt_entry_as_invariant() {
        let err = wal_tick_decision_from_observation(
            IntentOutcomeObservation::Decided {
                correlation: Box::new(test_correlation([7; 32])),
                decision: IntentOutcomeDecision::NoMatchingReceiptEntry {
                    tick_receipt_digest: [7; 32],
                },
            },
            [7; 32],
        )
        .expect_err("missing receipt entries cannot produce scheduler tick WAL evidence");

        assert!(matches!(
            err,
            TrustedRuntimeWalError::TickOutcomeUnavailable {
                submission_id,
                receipt_digest,
            } if submission_id == [2; 32] && receipt_digest == [7; 32]
        ));
    }

    #[test]
    fn runtime_wal_tick_decision_maps_matching_outcome() {
        let decision = wal_tick_decision_from_observation(
            IntentOutcomeObservation::Decided {
                correlation: Box::new(test_correlation([7; 32])),
                decision: IntentOutcomeDecision::Applied {
                    receipt_entry_index: 0,
                    rule_id: [9; 32],
                },
            },
            [7; 32],
        )
        .expect("matching outcome should map to a WAL tick decision");

        assert_eq!(decision, WalTickDecision::Applied);
    }

    #[test]
    fn runtime_wal_recovery_marks_legacy_acceptance_without_envelope_material() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let handle = IntentSubmissionHandle {
            ingress_id: [11; 32],
            head_key: test_head_key(),
            submission_id: [12; 32],
            submission_generation: IngressSubmissionGeneration::from_raw(1),
            duplicate: false,
            inherited_through: None,
        };
        let record = SubmissionAcceptanceRecord {
            submission_id: handle.submission_id,
            canonical_envelope_digest: handle.ingress_id,
            idempotency_key_digest: None,
            acceptance_evidence_digest: acceptance_evidence_digest(handle),
        };
        let transaction = crate::causal_wal::build_submission_acceptance_transaction(
            wal.builder(
                WalTransactionKind::SubmissionIntake,
                WalAppendAuthority::SubmissionIntake,
                WalTransactionId::from_hash(submission_transaction_digest(handle, record)),
            ),
            record,
            vec![AffectedFrontier {
                kind: AffectedFrontierKind::SubmissionQueue,
                before_digest: wal.submission_frontier_digest,
                after_digest: submission_frontier_digest(wal.submission_frontier_digest, record),
            }],
        )
        .expect("legacy acceptance transaction should build");
        wal.append_transaction(transaction)
            .expect("legacy acceptance transaction should commit");

        let recovery = wal
            .recover_read_only()
            .expect("legacy acceptance should remain inspectable");

        assert!(recovery.witnessed_submissions.is_empty());
        assert_eq!(
            recovery.missing_submission_envelopes,
            vec![handle.submission_id]
        );
        assert_eq!(recovery.certificate.obstruction_count, 1);
    }

    #[test]
    fn runtime_wal_recovery_marks_legacy_tick_without_replayable_state_material() {
        let mut wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let receipt = TickReceiptRecord {
            receipt_ref: CausalTickReceiptRef {
                worldline_id: WorldlineId::from_bytes([20; 32]),
                worldline_tick_after: WorldlineTick::from_raw(1),
                commit_global_tick: GlobalTick::from_raw(1),
                commit_hash: [26; 32],
                submission_id: [21; 32],
                ticket_digest: [22; 32],
                receipt_content_digest: [23; 32],
            },
            decision: WalTickDecision::Applied,
        };
        let correlation = WalReceiptCorrelationRecord {
            receipt_ref: receipt.receipt_ref,
            causal_parent_receipts: Vec::new(),
        };
        let legacy_state_delta_digest = [24; 32];
        let transaction = crate::causal_wal::build_tick_transaction(
            wal.builder(
                WalTransactionKind::SchedulerTick,
                WalAppendAuthority::TrustedScheduler,
                WalTransactionId::from_hash([25; 32]),
            ),
            receipt,
            correlation.clone(),
            legacy_state_delta_digest,
            vec![
                AffectedFrontier {
                    kind: AffectedFrontierKind::ReceiptIndex,
                    before_digest: wal.receipt_frontier_digest,
                    after_digest: receipt_frontier_digest(
                        wal.receipt_frontier_digest,
                        receipt,
                        &correlation,
                    ),
                },
                AffectedFrontier {
                    kind: AffectedFrontierKind::RuntimeState,
                    before_digest: wal.runtime_state_frontier_digest,
                    after_digest: trusted_runtime_wal_digest("legacy-runtime-frontier"),
                },
            ],
        )
        .expect("legacy tick transaction should build");
        wal.append_transaction(transaction)
            .expect("legacy tick transaction should commit");

        let recovery = wal
            .recover_read_only()
            .expect("legacy tick should remain inspectable");

        assert!(recovery.provenance_entries.is_empty());
        assert_eq!(
            recovery.missing_runtime_state_deltas,
            vec![receipt.receipt_ref.identity_digest()]
        );
        assert_eq!(recovery.certificate.obstruction_count, 1);
    }

    #[test]
    fn runtime_wal_submission_record_selection_rejects_duplicate_singular_evidence() {
        let wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let head_key = test_head_key();
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::ExactHead { key: head_key },
            crate::make_intent_kind("runtime-wal-duplicate-submission-record"),
            b"duplicate-submission-record".to_vec(),
        );
        let handle = IntentSubmissionHandle {
            ingress_id: envelope.ingress_id(),
            head_key,
            submission_id: [21; 32],
            submission_generation: IngressSubmissionGeneration::from_raw(1),
            duplicate: false,
            inherited_through: None,
        };
        let acceptance = SubmissionAcceptanceRecord {
            submission_id: handle.submission_id,
            canonical_envelope_digest: handle.ingress_id,
            idempotency_key_digest: None,
            acceptance_evidence_digest: acceptance_evidence_digest(handle),
        };
        let retained_envelope = submission_envelope_record(&envelope, handle);

        for (index, duplicate_kind) in [
            WalRecordKind::SubmissionAcceptedRecorded,
            WalRecordKind::SubmissionEnvelopeRetained,
        ]
        .into_iter()
        .enumerate()
        {
            let mut transaction_id = [22; 32];
            transaction_id[0] = u8::try_from(index).expect("fixture index must fit in u8");
            let mut builder = wal.builder(
                WalTransactionKind::SubmissionIntake,
                WalAppendAuthority::SubmissionIntake,
                WalTransactionId::from_hash(transaction_id),
            );
            builder
                .push_record(
                    WalRecordKind::SubmissionAcceptedRecorded,
                    acceptance.to_payload_bytes(),
                )
                .expect("fixture acceptance must append");
            if duplicate_kind == WalRecordKind::SubmissionAcceptedRecorded {
                builder
                    .push_record(
                        WalRecordKind::SubmissionAcceptedRecorded,
                        acceptance.to_payload_bytes(),
                    )
                    .expect("duplicate acceptance must append");
            }
            builder
                .push_record(
                    WalRecordKind::SubmissionEnvelopeRetained,
                    retained_envelope.to_payload_bytes(),
                )
                .expect("fixture retained envelope must append");
            if duplicate_kind == WalRecordKind::SubmissionEnvelopeRetained {
                builder
                    .push_record(
                        WalRecordKind::SubmissionEnvelopeRetained,
                        retained_envelope.to_payload_bytes(),
                    )
                    .expect("duplicate retained envelope must append");
            }
            let transaction = builder
                .commit(Vec::new())
                .expect("duplicate-kind transaction must commit structurally");
            transaction
                .validate()
                .expect("duplicate-kind transaction must remain structurally valid");
            let recovered = crate::causal_wal::WalRecoveredTransaction {
                commit: transaction.commit,
                frames: transaction.frames,
            };

            let result = if duplicate_kind == WalRecordKind::SubmissionAcceptedRecorded {
                submission_acceptance_record_from_transaction(&recovered).map(|_| ())
            } else {
                let report = RecoveryScanReport {
                    transactions: vec![recovered],
                    tail_posture: crate::causal_wal::RecoveryTailPosture::Clean,
                };
                let submissions =
                    recover_submission_index(&report).expect("canonical acceptance should recover");
                recover_witnessed_submission_material(&report, &submissions).map(|_| ())
            };

            assert!(matches!(
                result,
                Err(TrustedRuntimeWalError::Recovery(WalRecoveryError::Index(
                    WalRecoveryIndexError::Decode(WalDecodeError::InvalidEmbeddedFrame)
                )))
            ));
        }
    }

    #[test]
    fn runtime_wal_tick_record_selection_rejects_duplicate_singular_evidence() {
        let wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let receipt = TickReceiptRecord {
            receipt_ref: CausalTickReceiptRef {
                worldline_id: WorldlineId::from_bytes([30; 32]),
                worldline_tick_after: WorldlineTick::from_raw(1),
                commit_global_tick: GlobalTick::from_raw(1),
                commit_hash: [31; 32],
                submission_id: [32; 32],
                ticket_digest: [33; 32],
                receipt_content_digest: [34; 32],
            },
            decision: WalTickDecision::Applied,
        };
        let correlation = WalReceiptCorrelationRecord {
            receipt_ref: receipt.receipt_ref,
            causal_parent_receipts: Vec::new(),
        };
        let receipt_bytes = receipt.to_payload_bytes();
        let correlation_bytes = correlation.to_payload_bytes();

        for (index, duplicate_kind) in [
            WalRecordKind::TickReceiptRecorded,
            WalRecordKind::ReceiptCorrelationRecorded,
            WalRecordKind::RuntimeStateDeltaRecorded,
        ]
        .into_iter()
        .enumerate()
        {
            let mut transaction_id = [35; 32];
            transaction_id[0] = u8::try_from(index).expect("fixture index must fit in u8");
            let mut builder = wal.builder(
                WalTransactionKind::SchedulerTick,
                WalAppendAuthority::TrustedScheduler,
                WalTransactionId::from_hash(transaction_id),
            );
            builder
                .push_record(WalRecordKind::TickReceiptRecorded, receipt_bytes.clone())
                .expect("fixture tick receipt must append");
            if duplicate_kind == WalRecordKind::TickReceiptRecorded {
                builder
                    .push_record(WalRecordKind::TickReceiptRecorded, receipt_bytes.clone())
                    .expect("duplicate tick receipt must append");
            }
            builder
                .push_record(
                    WalRecordKind::ReceiptCorrelationRecorded,
                    correlation_bytes.clone(),
                )
                .expect("fixture correlation must append");
            if duplicate_kind == WalRecordKind::ReceiptCorrelationRecorded {
                builder
                    .push_record(
                        WalRecordKind::ReceiptCorrelationRecorded,
                        correlation_bytes.clone(),
                    )
                    .expect("duplicate correlation must append");
            }
            builder
                .push_record(WalRecordKind::RuntimeStateDeltaRecorded, [36; 32].to_vec())
                .expect("fixture state delta must append");
            if duplicate_kind == WalRecordKind::RuntimeStateDeltaRecorded {
                builder
                    .push_record(WalRecordKind::RuntimeStateDeltaRecorded, [36; 32].to_vec())
                    .expect("duplicate state delta must append");
            }
            let transaction = builder
                .commit(Vec::new())
                .expect("duplicate-kind transaction must commit structurally");
            transaction
                .validate()
                .expect("duplicate-kind transaction must remain structurally valid");
            let recovered = crate::causal_wal::WalRecoveredTransaction {
                commit: transaction.commit,
                frames: transaction.frames,
            };

            assert!(matches!(
                tick_records_from_transaction(&recovered),
                Err(TrustedRuntimeWalError::Recovery(WalRecoveryError::Index(
                    WalRecoveryIndexError::Decode(WalDecodeError::InvalidEmbeddedFrame)
                )))
            ));
        }
    }

    #[test]
    fn runtime_wal_legacy_tick_rejects_action_outcome_frame() {
        let wal = TrustedRuntimeWal::new_in_memory().expect("test WAL should initialize");
        let receipt = TickReceiptRecord {
            receipt_ref: CausalTickReceiptRef {
                worldline_id: WorldlineId::from_bytes([40; 32]),
                worldline_tick_after: WorldlineTick::from_raw(1),
                commit_global_tick: GlobalTick::from_raw(1),
                commit_hash: [41; 32],
                submission_id: [42; 32],
                ticket_digest: [43; 32],
                receipt_content_digest: [44; 32],
            },
            decision: WalTickDecision::Obstructed,
        };
        let correlation = WalReceiptCorrelationRecord {
            receipt_ref: receipt.receipt_ref,
            causal_parent_receipts: Vec::new(),
        };
        let action_outcome = vec![0xa5];

        let mut builder = wal.builder(
            WalTransactionKind::SchedulerTick,
            WalAppendAuthority::TrustedScheduler,
            WalTransactionId::from_hash([51; 32]),
        );
        builder
            .push_record(
                WalRecordKind::TickReceiptRecorded,
                receipt.to_payload_bytes(),
            )
            .expect("fixture legacy receipt must append");
        builder
            .push_record(
                WalRecordKind::ReceiptCorrelationRecorded,
                correlation.to_payload_bytes(),
            )
            .expect("fixture legacy correlation must append");
        builder
            .push_record(
                WalRecordKind::ExecutableOperationActionOutcomeRecorded,
                action_outcome,
            )
            .expect("adversarial Action outcome must append structurally");
        builder
            .push_record(WalRecordKind::RuntimeStateDeltaRecorded, [52; 32].to_vec())
            .expect("fixture state delta must append");
        let transaction = builder
            .commit(Vec::new())
            .expect("adversarial legacy transaction must commit structurally");
        let recovered = crate::causal_wal::WalRecoveredTransaction {
            commit: transaction.commit,
            frames: transaction.frames,
        };

        assert!(matches!(
            tick_record_batch_from_transaction(&recovered),
            Err(TrustedRuntimeWalError::Recovery(WalRecoveryError::Index(
                WalRecoveryIndexError::Decode(WalDecodeError::InvalidEmbeddedFrame)
            )))
        ));
    }

    #[test]
    fn recovered_correlation_rejects_parents_not_bound_by_envelope() {
        let head_key = test_head_key();
        let envelope_parent = CausalTickReceiptRef {
            worldline_id: head_key.worldline_id,
            worldline_tick_after: WorldlineTick::from_raw(2),
            commit_global_tick: GlobalTick::from_raw(2),
            commit_hash: [31; 32],
            submission_id: [32; 32],
            ticket_digest: [33; 32],
            receipt_content_digest: [34; 32],
        };
        let envelope = IngressEnvelope::local_intent_with_causal_parents(
            IngressTarget::ExactHead { key: head_key },
            crate::make_intent_kind("runtime-wal-parent-validation"),
            b"parent-validation".to_vec(),
            vec![IngressCausalParent::TickReceipt {
                receipt_ref: envelope_parent,
            }],
        );
        let witnessed = WitnessedSubmissionPersistenceSnapshot::new(vec![
            WitnessedSubmissionPersistenceRecord {
                submission: IntentSubmissionRecord {
                    submission_id: [2; 32],
                    ingress_id: envelope.ingress_id(),
                    head_key,
                    submission_generation: IngressSubmissionGeneration::from_raw(1),
                },
                envelope,
            },
        ]);
        let mut correlation = ReceiptCorrelationPersistenceRecord::from(&test_correlation([7; 32]));
        correlation.causal_parent_receipts = vec![CausalTickReceiptRef {
            ticket_digest: [35; 32],
            ..envelope_parent
        }];

        assert_eq!(
            validate_recovered_causal_parent_evidence(&witnessed, &[correlation.clone()]),
            Err(
                TrustedRuntimeWalError::ReceiptCorrelationCausalParentsMismatch {
                    submission_id: correlation.submission_id,
                    receipt_ref_digest: correlation.causal_receipt_ref.identity_digest(),
                }
            )
        );
    }
}

fn tick_transaction_digest(
    correlation: &ReceiptCorrelationRecord,
    decision: WalTickDecision,
    state_delta_digest: Hash,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"tick-transaction");
    hasher.update(&correlation.ticketed_ingress_id);
    hasher.update(&correlation.causal_receipt_ref.to_canonical_bytes());
    hasher.update(&correlation.ingress_id);
    hash_causal_parent_receipts(&mut hasher, &correlation.causal_parent_receipts);
    hasher.update(&[wal_tick_decision_code(decision)]);
    hasher.update(&state_delta_digest);
    hasher.finalize().into()
}

fn tick_batch_transaction_digest(
    correlations: &[(ReceiptCorrelationRecord, WalTickDecision)],
    state_delta_digest: Hash,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"tick-batch-transaction:v1\0");
    hasher.update(&(correlations.len() as u64).to_le_bytes());
    for (correlation, decision) in correlations {
        hasher.update(&correlation.ticketed_ingress_id);
        hasher.update(&correlation.causal_receipt_ref.to_canonical_bytes());
        hasher.update(&correlation.ingress_id);
        hash_causal_parent_receipts(&mut hasher, &correlation.causal_parent_receipts);
        hasher.update(&[wal_tick_decision_code(*decision)]);
    }
    hasher.update(&state_delta_digest);
    hasher.finalize().into()
}

fn receipt_frontier_digest(
    previous: Hash,
    receipt: TickReceiptRecord,
    correlation: &WalReceiptCorrelationRecord,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"receipt-frontier");
    hasher.update(&previous);
    hasher.update(&receipt.receipt_ref.to_canonical_bytes());
    hasher.update(&[wal_tick_decision_code(receipt.decision)]);
    hasher.update(&correlation.receipt_ref.to_canonical_bytes());
    hash_causal_parent_receipts(&mut hasher, &correlation.causal_parent_receipts);
    hasher.finalize().into()
}

fn hash_causal_parent_receipts(
    hasher: &mut blake3::Hasher,
    parents: &[crate::CausalTickReceiptRef],
) {
    if parents.is_empty() {
        return;
    }
    hasher.update(b"causal-parent-tick-receipts:v2\0");
    hasher.update(&(parents.len() as u64).to_le_bytes());
    for parent in parents {
        hasher.update(&parent.to_canonical_bytes());
    }
}

fn wal_tick_decision_code(decision: WalTickDecision) -> u8 {
    match decision {
        WalTickDecision::Applied => 1,
        WalTickDecision::RejectedFootprintConflict => 2,
        WalTickDecision::Obstructed => 3,
        WalTickDecision::NoMatchingRule => 4,
    }
}

fn executable_operation_catalog_frontier_digest(
    previous: Hash,
    package_id: Hash,
    retained_installation_bytes: &[u8],
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"executable-operation-catalog-frontier");
    hasher.update(&previous);
    hasher.update(&package_id);
    hasher.update(&(retained_installation_bytes.len() as u64).to_le_bytes());
    hasher.update(retained_installation_bytes);
    hasher.finalize().into()
}

/// The `ActionAttemptIndex` frontier after one attempt record (ruling C016
/// N1 rule 1).
fn action_attempt_frontier_digest(previous: Hash, payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"action-attempt-frontier");
    hasher.update(&previous);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

/// The identity of one attempt transaction.
fn action_attempt_transaction_digest(frontier: Hash, payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"action-attempt-transaction");
    hasher.update(&frontier);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

/// The `SubmissionQueue` frontier after one admission refusal record (ruling
/// C016 N2 rule 8).
fn admission_refusal_frontier_digest(previous: Hash, payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"admission-refusal-frontier");
    hasher.update(&previous);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

/// The identity of one admission refusal transaction.
fn admission_refusal_transaction_digest(frontier: Hash, payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"admission-refusal-transaction");
    hasher.update(&frontier);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

/// Whether a `SubmissionIntake` transaction records an admission refusal:
/// the recovery reader dispatches on its first frame's kind.
fn is_admission_refusal_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> bool {
    transaction.frames.first().is_some_and(|frame| {
        frame.header.record_kind == WalRecordKind::ActionAdmissionRefusalRecorded
    })
}

/// Whether a `SchedulerTick` transaction records an attempt: the recovery
/// reader dispatches on its first frame's kind (C016 N1 rule 1).
fn is_action_attempt_transaction(transaction: &crate::causal_wal::WalRecoveredTransaction) -> bool {
    transaction
        .frames
        .first()
        .is_some_and(|frame| frame.header.record_kind == WalRecordKind::ActionAttemptRecorded)
}

/// The attempt record of an attempt transaction, whose only frame it is.
fn action_attempt_from_transaction(
    transaction: &crate::causal_wal::WalRecoveredTransaction,
) -> Result<Option<crate::echo_operation::AttemptRecordV1>, TrustedRuntimeWalError> {
    if !is_action_attempt_transaction(transaction) {
        return Ok(None);
    }
    if transaction.frames.len() != 1 {
        return Err(decode_trusted_runtime_wal_payload(
            WalDecodeError::InvalidEmbeddedFrame,
        ));
    }
    crate::echo_operation::AttemptRecordV1::decode(&transaction.frames[0].payload.canonical_bytes)
        .map(Some)
        .map_err(|error| TrustedRuntimeWalError::EchoOperationExecutionMismatch { detail: error.0 })
}

fn executable_operation_receipt_frontier_digest(previous: Hash, receipt_digest: Hash) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"executable-operation-receipt-frontier");
    hasher.update(&previous);
    hasher.update(&receipt_digest);
    hasher.finalize().into()
}

fn executable_operation_installation_transaction_digest(
    catalog_frontier: Hash,
    package_id: Hash,
    retained_installation_bytes: &[u8],
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime:executable-operation-installation-transaction:v1\0");
    hasher.update(&catalog_frontier);
    hasher.update(&package_id);
    hasher.update(&(retained_installation_bytes.len() as u64).to_le_bytes());
    hasher.update(retained_installation_bytes);
    hasher.finalize().into()
}

fn executable_operation_tick_transaction_digest(
    receipt_frontier: Hash,
    runtime_state_frontier: Hash,
    receipt_digest: Hash,
    state_delta_digest: Hash,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime:executable-operation-tick-transaction:v1\0");
    hasher.update(&receipt_frontier);
    hasher.update(&runtime_state_frontier);
    hasher.update(&receipt_digest);
    hasher.update(&state_delta_digest);
    hasher.finalize().into()
}

fn runtime_state_frontier_digest(
    previous: Hash,
    correlation: &ReceiptCorrelationRecord,
    state_delta_digest: Hash,
) -> Hash {
    runtime_state_frontier_digest_from_fields(
        previous,
        correlation.commit_hash,
        state_delta_digest,
        correlation.commit_global_tick,
        correlation.worldline_tick_after,
    )
}

fn runtime_state_frontier_digest_from_fields(
    previous: Hash,
    commit_hash: Hash,
    state_delta_digest: Hash,
    commit_global_tick: crate::GlobalTick,
    worldline_tick_after: crate::WorldlineTick,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"runtime-state-frontier");
    hasher.update(&previous);
    hasher.update(&commit_hash);
    hasher.update(&state_delta_digest);
    hasher.update(&commit_global_tick.as_u64().to_le_bytes());
    hasher.update(&worldline_tick_after.as_u64().to_le_bytes());
    hasher.finalize().into()
}

fn recovered_legacy_runtime_state_frontier_digest(
    previous: Hash,
    correlation: WalReceiptCorrelationRecord,
    state_delta_digest: Hash,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TRUSTED_RUNTIME_WAL_DOMAIN);
    hasher.update(b"runtime-state-frontier:recovered");
    hasher.update(&previous);
    hasher.update(&correlation.receipt_ref.to_canonical_bytes());
    hasher.update(&state_delta_digest);
    hasher.finalize().into()
}

struct RecoveredRuntimeWalIndexEvidence<'a> {
    submissions: &'a RecoveredSubmissionIndex,
    receipts: &'a RecoveredReceiptIndex,
    witnessed_submissions: &'a WitnessedSubmissionPersistenceSnapshot,
    missing_submission_envelopes: &'a [Hash],
    provenance_entries: &'a [ProvenanceEntry],
    missing_runtime_state_deltas: &'a [Hash],
    causal_anchor_history: &'a [WitnessedCausalAnchorAdmission],
    installed_echo_operations: &'a [InstalledEchoOperation],
    echo_operation_receipts: &'a [EchoOperationReceiptV1],
    echo_operation_action_outcomes: &'a [(Hash, Hash, EchoOperationActionOutcomeV1)],
}

fn runtime_wal_recovery_certificate(
    report: &RecoveryScanReport,
    indexes: &RecoveredRuntimeWalIndexEvidence<'_>,
) -> Result<RecoveryCertificate, TrustedRuntimeWalError> {
    let recovered_frontier_root = report
        .last_commit_digest()
        .unwrap_or_else(|| trusted_runtime_wal_digest("recovery-frontier:empty"));
    let recovered_indexes_root = recovered_runtime_wal_indexes_root(indexes)?;
    Ok(build_recovery_certificate(
        report,
        None,
        (indexes.missing_submission_envelopes.len() + indexes.missing_runtime_state_deltas.len())
            as u64,
        recovered_frontier_root,
        recovered_indexes_root,
    ))
}

fn recovered_runtime_wal_indexes_root(
    indexes: &RecoveredRuntimeWalIndexEvidence<'_>,
) -> Result<Hash, TrustedRuntimeWalError> {
    let recovered_indexes_root = recovered_submission_material_index_root(
        recovered_submission_receipt_index_root(indexes.submissions, indexes.receipts),
        indexes.witnessed_submissions,
        indexes.missing_submission_envelopes,
    );
    let runtime_root = recovered_runtime_state_delta_index_root(
        recovered_indexes_root,
        indexes.provenance_entries,
        indexes.missing_runtime_state_deltas,
    )?;
    let causal_anchor_root =
        recovered_causal_anchor_index_root(runtime_root, indexes.causal_anchor_history);
    recovered_echo_operation_index_root(
        causal_anchor_root,
        indexes.installed_echo_operations,
        indexes.echo_operation_receipts,
        indexes.echo_operation_action_outcomes,
    )
}

fn recovered_echo_operation_index_root(
    base_root: Hash,
    installations: &[InstalledEchoOperation],
    receipts: &[EchoOperationReceiptV1],
    action_outcomes: &[(Hash, Hash, EchoOperationActionOutcomeV1)],
) -> Result<Hash, TrustedRuntimeWalError> {
    let mut catalog = installations
        .iter()
        .map(|installed| {
            Ok((
                installed.package_id().as_hash(),
                retain_operation_installation(installed)?,
            ))
        })
        .collect::<Result<Vec<_>, TrustedRuntimeWalError>>()?;
    catalog.sort_unstable();

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime-wal:executable-operation-index:v3\0");
    hasher.update(&base_root);
    hasher.update(&(catalog.len() as u64).to_le_bytes());
    for (_, bytes) in catalog {
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    hasher.update(&(receipts.len() as u64).to_le_bytes());
    for receipt in receipts {
        let bytes = receipt.to_canonical_bytes()?;
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    hasher.update(&(action_outcomes.len() as u64).to_le_bytes());
    // Recovered outcomes are in log order, each Tick's members in canonical
    // ingress order, so a committed outcome's member index is its position
    // among the outcomes its commit decided.
    let mut members_by_commit = BTreeMap::<Hash, u32>::new();
    for (submission_id, ingress_id, outcome) in action_outcomes {
        let commit_id = match outcome {
            EchoOperationActionOutcomeV1::Effect(result) => match result.coordinate() {
                Some(crate::EchoOperationActionCoordinateV1::Commit(coordinate)) => {
                    Some(coordinate.commit_id())
                }
                _ => None,
            },
            EchoOperationActionOutcomeV1::Committed(receipt) => Some(receipt.commit_id()),
            EchoOperationActionOutcomeV1::Obstructed(obstruction) => obstruction
                .decision_coordinate()
                .map(crate::EchoOperationActionDecisionCoordinateV1::commit_id),
            EchoOperationActionOutcomeV1::Violated(_) => None,
            EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => conflict
                .decision_coordinate()
                .map(crate::EchoOperationActionDecisionCoordinateV1::commit_id),
            EchoOperationActionOutcomeV1::BoundedRead(result) => match result.coordinate() {
                Some(crate::EchoOperationActionCoordinateV1::Commit(coordinate)) => {
                    Some(coordinate.commit_id())
                }
                _ => None,
            },
        };
        let member_index = commit_id.map(|commit_id| {
            let next = members_by_commit.entry(commit_id).or_insert(0);
            let index = *next;
            *next += 1;
            index
        });
        let bytes = retain_action_outcome_v1(*submission_id, *ingress_id, outcome, member_index)?;
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    Ok(hasher.finalize().into())
}

fn recovered_causal_anchor_index_root(
    base_root: Hash,
    causal_anchor_history: &[WitnessedCausalAnchorAdmission],
) -> Hash {
    if causal_anchor_history.is_empty() {
        return base_root;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime-wal:causal-anchor-history-index:v1\0");
    hasher.update(&base_root);
    hasher.update(&(causal_anchor_history.len() as u64).to_le_bytes());
    for entry in causal_anchor_history {
        let admission = entry.admission();
        hasher.update(admission.fact().anchor_id().as_bytes());
        hasher.update(&entry.basis_before().frontier_digest);
        hasher.update(&entry.basis_after().frontier_digest);
        let fact_bytes = admission.fact().to_payload_bytes();
        hasher.update(&(fact_bytes.len() as u64).to_le_bytes());
        hasher.update(&fact_bytes);
        let receipt_bytes = admission.receipt().to_payload_bytes();
        hasher.update(&(receipt_bytes.len() as u64).to_le_bytes());
        hasher.update(&receipt_bytes);
        hasher.update(&admission.transaction_id().as_hash());
        hasher.update(&admission.committed_lsn().as_u64().to_le_bytes());
        hasher.update(admission.commit_digest());
    }
    hasher.finalize().into()
}

fn recovered_submission_material_index_root(
    base_root: Hash,
    witnessed_submissions: &WitnessedSubmissionPersistenceSnapshot,
    missing_submission_envelopes: &[Hash],
) -> Hash {
    if witnessed_submissions.is_empty() && missing_submission_envelopes.is_empty() {
        return base_root;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime-wal:submission-material-index:v1\0");
    hasher.update(&base_root);
    hasher.update(&(witnessed_submissions.len() as u64).to_le_bytes());
    for record in witnessed_submissions.records() {
        hasher.update(&record.submission.submission_id);
        hasher.update(&record.submission.ingress_id);
        hasher.update(record.submission.head_key.worldline_id.as_bytes());
        hasher.update(record.submission.head_key.head_id.as_bytes());
        hasher.update(
            &record
                .submission
                .submission_generation
                .as_u64()
                .to_le_bytes(),
        );
        let retained_bytes = record.envelope.to_retained_bytes();
        hasher.update(&(retained_bytes.len() as u64).to_le_bytes());
        hasher.update(&retained_bytes);
    }
    hasher.update(&(missing_submission_envelopes.len() as u64).to_le_bytes());
    for submission_id in missing_submission_envelopes {
        hasher.update(submission_id);
    }
    hasher.finalize().into()
}

fn recovered_runtime_state_delta_index_root(
    base_root: Hash,
    provenance_entries: &[ProvenanceEntry],
    missing_runtime_state_deltas: &[Hash],
) -> Result<Hash, TrustedRuntimeWalError> {
    if provenance_entries.is_empty() && missing_runtime_state_deltas.is_empty() {
        return Ok(base_root);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:trusted-runtime-wal:runtime-state-delta-index:v1\0");
    hasher.update(&base_root);
    hasher.update(&(provenance_entries.len() as u64).to_le_bytes());
    for entry in provenance_entries {
        let retained_bytes = crate::provenance_codec::encode_local_commit_v1(entry)?;
        hasher.update(&(retained_bytes.len() as u64).to_le_bytes());
        hasher.update(&retained_bytes);
    }
    hasher.update(&(missing_runtime_state_deltas.len() as u64).to_le_bytes());
    for receipt_digest in missing_runtime_state_deltas {
        hasher.update(receipt_digest);
    }
    Ok(hasher.finalize().into())
}
