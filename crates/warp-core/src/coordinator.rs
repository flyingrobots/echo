// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Worldline-aware runtime coordinator and deterministic ingress routing.
//!
//! The [`WorldlineRuntime`] owns the live ingress path for ADR-0008 Phase 3:
//! per-head inboxes, deterministic routing, and canonical SuperTick stepping.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use thiserror::Error;

use crate::clock::{GlobalTick, WorldlineTick};
#[cfg(feature = "trusted_runtime")]
use crate::echo_operation::{
    AdmittedEchoOperationInvocation, EchoOperationActionOutcomeV1, EchoOperationCommitErrorV1,
    EchoOperationEvaluationAuthorityV1, SchedulerEchoOperationCandidateV1,
};
#[cfg(feature = "trusted_runtime")]
use crate::echo_operation::{EchoOperationApplicationBasisV1, EchoOperationEvaluationBasisV1};
use crate::engine_impl::{CommitOutcome, Engine, EngineError};
use crate::head::{
    HeadEligibility, PlaybackHeadRegistry, RunnableWriterSet, WriterHead, WriterHeadKey,
};
#[cfg(feature = "native_rule_bootstrap")]
use crate::head_inbox::IngressPayload;
use crate::head_inbox::{
    InboxAddress, InboxIngestResult, IngressCausalParent, IngressEnvelope, IngressTarget,
    IntentKind,
};
use crate::ident::{Hash, NodeId};
use crate::optic_artifact::OpticAdmissionTicket;
use crate::provenance_store::{
    HistoryError, ProvenanceCheckpoint, ProvenanceEntry, ProvenanceEventKind, ProvenanceRef,
    ProvenanceService, ProvenanceStore, ReplayError,
};
use crate::receipt::{TickReceiptDisposition, TickReceiptRejection};
use crate::revelation::{
    AuthorityDomainRef, CausalPosture, OriginId, PostureDerivation, PostureObstruction,
    RetentionPosture, SessionContext, SourceDisclosurePolicy,
};
use crate::strand::{ForkBasisRef, Strand, StrandError, StrandId, StrandRegistry, SupportPin};
use crate::worldline::{ApplyError, WorldlineId};
use crate::worldline_registry::WorldlineRegistry;
#[cfg(any(test, feature = "host_test"))]
use crate::worldline_state::TestCallCount;
use crate::worldline_state::{WorldlineFrontier, WorldlineFrontierRollback, WorldlineState};
use crate::CausalTickReceiptRef;

#[cfg(feature = "native_rule_bootstrap")]
const INSTALLED_CONTRACT_EINT_INTENT_KIND_LABEL: &str = "echo.intent/eint-v1";
/// A settled Action: its submission, its outcome and, for a committed
/// bounded read, the Ambyte observation of the run that committed.
#[cfg(feature = "trusted_runtime")]
type SchedulerOperationOutcomeV1 = (
    Hash,
    EchoOperationActionOutcomeV1,
    Option<crate::AmbyteObservationV1>,
);
#[cfg(feature = "trusted_runtime")]
type SchedulerOperationOutcomesV1 = Vec<SchedulerOperationOutcomeV1>;
#[cfg(not(feature = "trusted_runtime"))]
type SchedulerOperationOutcomeV1 = ();
#[cfg(not(feature = "trusted_runtime"))]
type SchedulerOperationOutcomesV1 = Vec<SchedulerOperationOutcomeV1>;
/// The units of a pass that made no application commit (ruling C016 N1).
#[cfg(feature = "trusted_runtime")]
pub(crate) type SchedulerActionAttemptsV1 = Vec<crate::echo_operation::SchedulerActionAttemptV1>;
#[cfg(not(feature = "trusted_runtime"))]
pub(crate) type SchedulerActionAttemptsV1 = Vec<()>;
/// One scheduler pass's results: its steps, its settled Action outcomes, its
/// receipt correlations, its undo handle and its no-commit units.
type SuperTickResultV1 = (
    Vec<StepRecord>,
    SchedulerOperationOutcomesV1,
    Vec<ReceiptCorrelationRecord>,
    SuperTickUndo,
    SchedulerActionAttemptsV1,
);

#[cfg(feature = "trusted_runtime")]
pub(crate) fn resolve_echo_operation_evaluation_basis_v1(
    runtime: &WorldlineRuntime,
    provenance: &ProvenanceService,
    writer_head: WriterHeadKey,
    application_basis: EchoOperationApplicationBasisV1,
) -> Result<EchoOperationEvaluationBasisV1, RuntimeError> {
    Ok(
        resolve_echo_operation_frontier_basis_v1(runtime, provenance, writer_head)?
            .evaluation_basis(application_basis),
    )
}

/// The part of an evaluation basis that a writer head's frontier fixes.
///
/// It does not depend on the invocation. Resolving it hashes the whole
/// reachable state, so a caller that evaluates several invocations against one
/// unchanged frontier resolves it once.
#[cfg(feature = "trusted_runtime")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct EchoOperationFrontierBasisV1 {
    writer_head: WriterHeadKey,
    worldline_tick: WorldlineTick,
    commit_global_tick: Option<GlobalTick>,
    state_root: Hash,
    commit_id: Hash,
}

#[cfg(feature = "trusted_runtime")]
impl EchoOperationFrontierBasisV1 {
    /// Returns the state root of the frontier this basis was resolved from.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn state_root(self) -> Hash {
        self.state_root
    }

    /// Returns the frontier's commit: the provenance tip's, or the genesis
    /// commit id of a head with no tip (ruling C016 N1 rule 4).
    pub(crate) fn commit_id(self) -> Hash {
        self.commit_id
    }

    /// Returns the frontier tick.
    pub(crate) fn worldline_tick(self) -> WorldlineTick {
        self.worldline_tick
    }

    /// Binds this frontier to one invocation's application basis.
    pub(crate) fn evaluation_basis(
        self,
        application_basis: EchoOperationApplicationBasisV1,
    ) -> EchoOperationEvaluationBasisV1 {
        EchoOperationEvaluationBasisV1::new(
            self.writer_head,
            self.worldline_tick,
            self.commit_global_tick,
            self.state_root,
            self.commit_id,
            application_basis,
        )
    }
}

#[cfg(feature = "trusted_runtime")]
pub(crate) fn resolve_echo_operation_frontier_basis_v1(
    runtime: &WorldlineRuntime,
    provenance: &ProvenanceService,
    writer_head: WriterHeadKey,
) -> Result<EchoOperationFrontierBasisV1, RuntimeError> {
    if runtime.heads().get(&writer_head).is_none() {
        return Err(RuntimeError::UnknownHead(writer_head));
    }
    let frontier = runtime
        .worldlines()
        .get(&writer_head.worldline_id)
        .ok_or(RuntimeError::UnknownWorldline(writer_head.worldline_id))?;
    #[cfg(any(test, feature = "host_test"))]
    runtime.frontier_basis_resolution_count.increment();
    let state_root = frontier.state().state_root();
    let (commit_global_tick, commit_id) = match provenance.tip_ref(writer_head.worldline_id)? {
        Some(tip) => {
            let entry = provenance.entry(tip.worldline_id, tip.worldline_tick)?;
            (Some(entry.commit_global_tick), entry.expected.commit_hash)
        }
        None => (
            None,
            crate::echo_operation::genesis_commit_id(writer_head, state_root),
        ),
    };
    Ok(EchoOperationFrontierBasisV1 {
        writer_head,
        worldline_tick: frontier.frontier_tick(),
        commit_global_tick,
        state_root,
        commit_id,
    })
}

// =============================================================================
// Runtime Errors and Ingress Disposition
// =============================================================================

/// Runtime-level errors for worldline registration, routing, and stepping.
#[derive(Debug, Error)]
pub enum RuntimeError {
    /// Attempted to register a worldline twice.
    #[error("worldline already registered: {0:?}")]
    DuplicateWorldline(WorldlineId),
    /// Attempted to register a writer head twice.
    #[error("writer head already registered: {0:?}")]
    DuplicateHead(WriterHeadKey),
    /// Attempted to use a worldline that is not registered.
    #[error("unknown worldline: {0:?}")]
    UnknownWorldline(WorldlineId),
    /// Attempted to route to a head that is not registered.
    #[error("unknown writer head: {0:?}")]
    UnknownHead(WriterHeadKey),
    /// Attempted to register more than one default writer for a worldline.
    #[error("duplicate default writer for worldline: {0:?}")]
    DuplicateDefaultWriter(WorldlineId),
    /// Attempted to reuse a public inbox address within the same worldline.
    #[error("duplicate public inbox {inbox:?} for worldline {worldline_id:?}")]
    DuplicateInboxAddress {
        /// The worldline with the conflicting address.
        worldline_id: WorldlineId,
        /// The conflicting public inbox address.
        inbox: InboxAddress,
    },
    /// No default writer has been registered for the target worldline.
    #[error("no default writer registered for worldline: {0:?}")]
    MissingDefaultWriter(WorldlineId),
    /// No named inbox route exists for the target worldline.
    #[error("no public inbox {inbox:?} registered for worldline {worldline_id:?}")]
    MissingInboxAddress {
        /// The worldline that was targeted.
        worldline_id: WorldlineId,
        /// The missing inbox address.
        inbox: InboxAddress,
    },
    /// The resolved head rejected the envelope under its inbox policy.
    #[error("writer head rejected ingress by policy: {0:?}")]
    RejectedByPolicy(WriterHeadKey),
    /// Ordinary submission attempted to claim the contract-inverse target role.
    #[error("contract inverse target parent requires contract inverse admission")]
    ContractInverseTargetRequiresContractAdmission,
    /// A WAL-enabled host received an executable-operation Action through the
    /// non-durable app submission method.
    #[cfg(feature = "trusted_runtime")]
    #[error(
        "executable-operation Actions on a WAL-enabled host require submit_intent_with_runtime_wal_ack"
    )]
    EchoOperationActionRequiresRuntimeWalAck,
    /// The storage of the runtime log failed. The log can hold what the host
    /// does not know, so it takes no new submission until the log is opened
    /// again.
    #[cfg(feature = "trusted_runtime")]
    #[error("trusted runtime WAL storage failed; reopen the WAL to submit")]
    RuntimeWalStorageFailed,
    /// A commit against a worldline frontier failed.
    #[error(transparent)]
    Engine(#[from] EngineError),
    /// A scheduler-owned executable-operation Action batch could not be
    /// constructed.
    #[cfg(feature = "trusted_runtime")]
    #[error(transparent)]
    EchoOperationCommit(#[from] EchoOperationCommitErrorV1),
    /// The scheduler selected a reserved executable Action without the
    /// runtime-owned admission token that authorizes evaluation.
    #[cfg(feature = "trusted_runtime")]
    #[error("executable-operation Action admission is unavailable for ingress {0:?}")]
    EchoOperationActionAdmissionMissing(Hash),
    /// Provenance append or lookup failed during a runtime step.
    #[error(transparent)]
    Provenance(#[from] HistoryError),
    /// Historical replay or materialization failed.
    #[error(transparent)]
    Replay(#[from] ReplayError),
    /// Strand registry or support-pin operation failed.
    #[error(transparent)]
    Strand(#[from] StrandError),
    /// Attempted to advance a frontier tick past `u64::MAX`.
    #[error("frontier tick overflow for worldline: {0:?}")]
    FrontierTickOverflow(WorldlineId),
    /// Attempted to advance the global tick past `u64::MAX`.
    #[error("global tick overflow")]
    GlobalTickOverflow,
    /// Attempted to allocate more witnessed intent submission generations than
    /// the runtime counter can represent.
    #[error("intent submission generation overflow")]
    IntentSubmissionGenerationOverflow,
    /// Replayed witnessed submission material did not match its derived identity
    /// or conflicted with an existing witnessed submission.
    #[error("witnessed intent submission replay mismatch: {0:?}")]
    IntentSubmissionReplayMismatch(Hash),
    /// Persisted receipt correlation disagreed with submission or provenance evidence.
    #[error("receipt correlation replay mismatch: {0:?}")]
    ReceiptCorrelationReplayMismatch(Hash),
    /// A witnessed submission exists without the canonical envelope material
    /// required to build a full persistence snapshot.
    #[error("witnessed intent submission envelope unavailable: {0:?}")]
    WitnessedSubmissionEnvelopeUnavailable(Hash),
    /// An occurrence already admitted to this worldline was presented again
    /// bound to different content, applied intent, or writer head.
    ///
    /// The binding law makes the same occurrence key with different bound
    /// content an occurrence conflict. Echo refuses it and keeps the
    /// existing submission unchanged.
    #[error(
        "occurrence {occurrence_key_digest:?} on worldline {worldline_id:?} is already bound to submission {existing_submission_id:?}"
    )]
    OccurrenceConflict {
        /// Worldline whose admitted history already holds the occurrence.
        worldline_id: WorldlineId,
        /// Occurrence key digest.
        occurrence_key_digest: Hash,
        /// Submission the occurrence is already bound to.
        existing_submission_id: Hash,
    },
    /// Echo cannot apply the occurrence binding law on this worldline
    /// because a witnessed submission there lacks its retained envelope.
    ///
    /// Record-only replay restores submissions without envelope material, so
    /// Echo cannot tell which occurrences they admitted. Unknown coverage is
    /// not an unused occurrence key: occurrence admission stays obstructed
    /// until the envelopes are restored.
    #[error(
        "occurrence coverage unavailable on worldline {worldline_id:?}: submission {submission_id:?} has no retained envelope"
    )]
    OccurrenceCoverageUnavailable {
        /// Worldline whose occurrence coverage is incomplete.
        worldline_id: WorldlineId,
        /// A witnessed submission on it without retained envelope material.
        submission_id: Hash,
    },
    /// Committed history of this worldline was restored, but Echo has not yet
    /// established which submissions that history accounts for.
    ///
    /// Restoring history alone keeps inspection and audit working. Admission
    /// stays obstructed until a complete witnessed-submission restore covers
    /// every submission the restored ticks attribute; until then Echo cannot
    /// tell a resent request from a new one.
    #[error(
        "admission coverage is not established on worldline {worldline_id:?} through restored tick {basis_tick:?}"
    )]
    AdmissionCoverageUnestablished {
        /// Worldline whose history was restored.
        worldline_id: WorldlineId,
        /// Frontier tick of the restored basis.
        basis_tick: WorldlineTick,
    },
    /// A causal request exists both as a submission identified by the
    /// original recipe and as one identified by the separated recipe.
    ///
    /// Echo does not choose between them silently.
    #[error(
        "causal request has two submissions: {original_submission_id:?} (original identity) and {separated_submission_id:?} (separated identity)"
    )]
    IngressIdentityAmbiguous {
        /// Submission identified by the original recipe.
        original_submission_id: Hash,
        /// Submission identified by the separated causal recipe.
        separated_submission_id: Hash,
    },
    /// A request accepted under the original identity recipe may exist, but
    /// Echo lacks the retained material to tell whether this is its resend.
    ///
    /// Absence of evidence never authorizes a second act.
    #[error(
        "cannot verify whether {head_key:?} already accepted this request under original ingress id {original_ingress_id:?}"
    )]
    OriginalIngressIdentityUnverifiable {
        /// Resolved writer head.
        head_key: WriterHeadKey,
        /// Ingress id the request has under the original recipe.
        original_ingress_id: Hash,
    },
    /// The presented request has the ingress id of a retained submission that
    /// states a different request: an alias under the original causal recipe.
    ///
    /// Echo neither treats it as a retry nor overwrites the retained request.
    #[error(
        "request aliases retained submission {submission_id:?} but states a different request"
    )]
    IngressIdentityAlias {
        /// Retained submission whose ingress id the request shares.
        submission_id: Hash,
    },
    /// A causal request identified by the original recipe can only name an
    /// existing submission; new causal requests use the separated recipe.
    #[error(
        "causal request {ingress_id:?} on {head_key:?} uses the original identity recipe and names no existing submission"
    )]
    OriginalCausalIdentityNotAdmissible {
        /// Resolved writer head.
        head_key: WriterHeadKey,
        /// Original-recipe ingress id that was presented.
        ingress_id: Hash,
    },
    /// Ticketed runtime ingress referenced a submission Echo has not witnessed.
    #[error("unknown intent submission: {0:?}")]
    UnknownIntentSubmission(Hash),
    /// Ticketed runtime ingress envelope did not match the witnessed submission.
    #[error("ticketed runtime ingress does not match witnessed submission: {0:?}")]
    TicketedIngressSubmissionMismatch(Hash),
    /// A different admission ticket already staged this witnessed submission.
    #[error("witnessed submission already has ticketed runtime ingress: {0:?}")]
    TicketedIngressAlreadyStaged(Hash),
    /// Installed contract runtime ingress received malformed canonical intent bytes.
    #[error("installed contract invocation is not a canonical EINT intent")]
    MalformedInstalledContractIntent,
    /// Installed-contract ingress carried canonical EINT bytes under another
    /// intent-kind domain.
    #[error("installed contract invocation uses an unsupported intent kind")]
    InstalledContractIntentKindMismatch {
        /// Required stable EINT v1 intent kind.
        expected: IntentKind,
        /// Intent kind carried by the witnessed envelope.
        actual: IntentKind,
    },
    /// Installed contract runtime ingress named a mutation operation id that no
    /// installed package supports.
    #[error("unsupported installed contract mutation op id: {op_id}")]
    UnsupportedInstalledContractMutation {
        /// The unsupported canonical EINT mutation operation id.
        op_id: u32,
    },
    /// Provider-native ingress named a mutation operation id that no installed
    /// provider package supports.
    #[error("unsupported installed provider contract mutation op id: {op_id}")]
    UnsupportedInstalledProviderContractMutation {
        /// The unsupported canonical EINT mutation operation id.
        op_id: u32,
    },
    /// Ticketed runtime ingress attempted to claim an envelope that was already
    /// pending or committed through another ingress path.
    #[error("ticketed runtime ingress cannot claim duplicate runtime ingress {ingress_id:?} for head {head_key:?}")]
    TicketedIngressDuplicateRuntimeIngress {
        /// The resolved writer head containing the duplicate ingress.
        head_key: WriterHeadKey,
        /// The content-addressed ingress id that was already known to runtime.
        ingress_id: Hash,
    },
    /// Scheduler work is blocked by an active runtime-wide fault.
    #[error("scheduler runtime fault is active: {0:?}")]
    SchedulerRuntimeFaultActive(SchedulerFaultId),
    /// Attempted to resolve a scheduler fault that is not recorded.
    #[error("unknown scheduler fault: {0:?}")]
    UnknownSchedulerFault(SchedulerFaultId),
    /// Attempted to resolve a scheduler fault that is no longer active.
    #[error("scheduler fault is already resolved: {0:?}")]
    SchedulerFaultAlreadyResolved(SchedulerFaultId),
    /// Attempted to allocate more scheduler fault generations than the runtime
    /// counter can represent.
    #[error("scheduler fault generation overflow")]
    SchedulerFaultGenerationOverflow,
}

/// Echo-owned intake/correlation generation for witnessed intent submissions.
///
/// This is audit metadata for accepted ingress history. It is not scheduler
/// order, not worldline tick identity, and not wall-clock time.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IngressSubmissionGeneration(u64);

impl IngressSubmissionGeneration {
    /// Zero value used when Echo can derive a duplicate submission identity but
    /// no local generation record is present.
    pub const ZERO: Self = Self(0);
    /// Largest representable submission generation.
    pub const MAX: Self = Self(u64::MAX);

    /// Builds a submission generation from its raw value.
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw logical value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Increments by one, returning `None` on overflow.
    #[must_use]
    pub fn checked_increment(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Witnessed Echo ingress submission accepted by the runtime.
///
/// This record says Echo accepted a canonical ingress claim into its witnessed
/// ingress history. It is not execution, not application state mutation, and not
/// a scheduler-owned tick decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentSubmissionRecord {
    /// Content-addressed submission event id.
    pub submission_id: Hash,
    /// Content-addressed canonical intent ingress id.
    pub ingress_id: Hash,
    /// Resolved semantic writer-head target.
    pub head_key: WriterHeadKey,
    /// Echo-owned intake/correlation generation.
    pub submission_generation: IngressSubmissionGeneration,
}

/// Persistable witnessed submission material.
///
/// The submission record is Echo semantic ingress history. The envelope is the
/// canonical material a trusted host can later use for ticketed runtime ingress.
/// Restoring this material does not enter scheduler-visible inboxes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WitnessedSubmissionPersistenceRecord {
    /// Witnessed Echo submission record.
    pub submission: IntentSubmissionRecord,
    /// Canonical ingress envelope accepted by Echo.
    pub envelope: IngressEnvelope,
}

/// Deterministic local persistence image for witnessed submissions.
///
/// Hosts may write this image to durable storage. Importing it restores
/// accepted submission identity and envelope material only; it does not tick,
/// dispatch, stage ticketed ingress, or mutate application state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WitnessedSubmissionPersistenceSnapshot {
    records: Vec<WitnessedSubmissionPersistenceRecord>,
}

impl WitnessedSubmissionPersistenceSnapshot {
    /// Builds a snapshot from persistence records, sorted into replay order.
    #[must_use]
    pub fn new(mut records: Vec<WitnessedSubmissionPersistenceRecord>) -> Self {
        records.sort_by_key(|record| {
            (
                record.submission.submission_generation,
                record.submission.submission_id,
            )
        });
        Self { records }
    }

    /// Returns the snapshot records in deterministic replay order.
    #[must_use]
    pub fn records(&self) -> &[WitnessedSubmissionPersistenceRecord] {
        &self.records
    }

    /// Consumes the snapshot and returns records in deterministic replay order.
    #[must_use]
    pub fn into_records(self) -> Vec<WitnessedSubmissionPersistenceRecord> {
        self.records
    }

    /// Returns `true` when the snapshot carries no submission material.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Returns the number of persisted witnessed submissions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }
}

/// Explicit authority token for staging ticketed runtime ingress.
///
/// Application-facing code should not hold this token. An admission ticket is
/// evidence, but ticketed runtime ingress is an Echo runtime-owner action:
/// handing this token to application/plugin/browser code would let that code
/// choose which witnessed submissions enter scheduler-visible runtime ingress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TicketedRuntimeIngressAuthority {
    _private: (),
}

impl TicketedRuntimeIngressAuthority {
    /// Assumes trusted runtime-owner authority for staging ticketed ingress.
    ///
    /// The caller must prove it is executing inside Echo's trusted runtime
    /// owner, test harness, or equivalent host-controlled boundary.
    #[cfg(any(test, feature = "host_test", feature = "trusted_runtime"))]
    #[doc(hidden)]
    #[must_use]
    pub fn assume_runtime_owner() -> Self {
        Self { _private: () }
    }
}

/// Content-addressed identifier for a scheduler run attempt.
///
/// A run id names a scheduler-owned attempt. It is not a global tick, not a
/// worldline tick, and not wall-clock time.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchedulerRunId(Hash);

impl SchedulerRunId {
    /// Builds a scheduler run id from canonical bytes.
    #[must_use]
    pub const fn from_bytes(bytes: Hash) -> Self {
        Self(bytes)
    }

    /// Returns the raw scheduler run id bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &Hash {
        &self.0
    }
}

/// Echo-owned generation assigned to scheduler fault records.
///
/// This keeps repeated, same-cause faults distinct when a trusted runtime owner
/// resolves a fault and the same head or runtime fails again before any tick
/// advances.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchedulerFaultGeneration(u64);

impl SchedulerFaultGeneration {
    /// Zero value used before any scheduler fault has been recorded.
    pub const ZERO: Self = Self(0);
    /// Largest representable scheduler fault generation.
    pub const MAX: Self = Self(u64::MAX);

    /// Builds a scheduler fault generation from its raw value.
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw logical value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Increments by one, returning `None` on overflow.
    #[must_use]
    pub fn checked_increment(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Content-addressed identifier for scheduler fault evidence.
///
/// Fault ids name runtime safety evidence. They are not application intent ids,
/// admission tickets, or tick receipts.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchedulerFaultId(Hash);

impl SchedulerFaultId {
    /// Builds a scheduler fault id from canonical bytes.
    #[must_use]
    pub const fn from_bytes(bytes: Hash) -> Self {
        Self(bytes)
    }

    /// Returns the raw scheduler fault id bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &Hash {
        &self.0
    }
}

/// Scope quarantined by scheduler fault evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulerFaultScope {
    /// One writer head is the scoped fault culprit.
    Head(WriterHeadKey),
    /// The scheduler/runtime as a whole is unsafe to advance.
    Runtime,
}

/// Lifecycle status for scheduler fault evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulerFaultStatus {
    /// The fault is actively blocking its scope.
    Active,
    /// Trusted runtime recovery resolved the fault.
    Resolved {
        /// Runtime-owner recovery event or control digest.
        recovery_id: Hash,
    },
}

/// Runtime-local safety evidence recorded after an internal scheduler fault.
///
/// This is control-plane posture. It is not application history, not an undo,
/// not a tick receipt, not a lawful domain rejection, and not yet published as
/// durable provenance/control-plane history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchedulerFaultRecord {
    /// Content-addressed fault id.
    pub fault_id: SchedulerFaultId,
    /// Echo-owned generation assigned when the fault evidence was recorded.
    pub fault_generation: SchedulerFaultGeneration,
    /// Scheduler-owned run attempt that produced the fault.
    pub run_id: SchedulerRunId,
    /// Minimal safely isolated fault scope.
    pub scope: SchedulerFaultScope,
    /// Deterministic digest of the internal fault cause.
    pub cause_digest: Hash,
    /// Active/resolved fault lifecycle posture.
    pub status: SchedulerFaultStatus,
}

/// Trusted authority token for resolving scheduler fault quarantine.
///
/// Application-facing code should not hold this token. Fault recovery is a
/// runtime-owner action because it changes scheduler safety posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulerFaultRecoveryAuthority {
    _private: (),
}

impl SchedulerFaultRecoveryAuthority {
    /// Assumes trusted runtime-owner authority for resolving scheduler faults.
    ///
    /// The caller must prove it is executing inside Echo's trusted runtime
    /// owner, test harness, or equivalent host-controlled boundary.
    #[cfg(any(test, feature = "host_test", feature = "trusted_runtime"))]
    #[doc(hidden)]
    #[must_use]
    pub fn assume_runtime_owner() -> Self {
        Self { _private: () }
    }
}

/// Result of accepting an intent into witnessed ingress history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentSubmissionDisposition {
    /// Echo recorded a new witnessed submission without entering runtime ingress.
    Accepted {
        /// Content-addressed ingress id.
        ingress_id: Hash,
        /// Resolved semantic writer-head target.
        head_key: WriterHeadKey,
        /// Witnessed submission event id.
        submission_id: Hash,
        /// Echo-owned intake/correlation generation.
        submission_generation: IngressSubmissionGeneration,
    },
    /// Echo had already witnessed this semantic submission.
    Duplicate {
        /// Content-addressed ingress id.
        ingress_id: Hash,
        /// Resolved semantic writer-head target.
        head_key: WriterHeadKey,
        /// Existing witnessed submission event id.
        submission_id: Hash,
        /// Existing submission generation, or zero when only the duplicate
        /// identity can be derived from replayed committed state.
        submission_generation: IngressSubmissionGeneration,
    },
    /// The occurrence is already present in the causal past this
    /// worldline inherited at its fork basis.
    ///
    /// This is an idempotency result, not an admission: no submission is
    /// created on this worldline and nothing is written. `inherited` names the
    /// original submission and the evidence for where the act already exists.
    AlreadyPresentInInheritedHistory {
        /// Content-addressed ingress id that was presented.
        ingress_id: Hash,
        /// Resolved writer head on the inheriting worldline.
        head_key: WriterHeadKey,
        /// The original submission and its inheritance evidence.
        inherited: Box<InheritedSubmission>,
    },
}

/// Decision evidence in a strand's copied prefix.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InheritedPrefix {
    /// Submissions the prefix's attributed ticks decided.
    attributed: BTreeSet<Hash>,
    /// Whether the prefix has ticks older than attribution, so it cannot
    /// enumerate everything it decided.
    unattributed_ticks: bool,
}

impl InheritedPrefix {
    /// Whether the prefix proves `submission_id` was decided in it.
    ///
    /// An attributed tick names its decisions. A tick older than attribution
    /// does not, so for those the evidence is the submission's receipt
    /// correlation, whose coordinate must lie on `ancestor_id` at or before
    /// `cap`, the last tick of that ancestor the child inherits. The ancestor's
    /// own coverage gate guarantees its decision log is complete, so a
    /// submission without a correlation was not decided. Final graph state is
    /// never treated as evidence.
    fn proves_decided(
        &self,
        runtime: &WorldlineRuntime,
        submission_id: Hash,
        ancestor_id: WorldlineId,
        cap: WorldlineTick,
    ) -> bool {
        if self.attributed.contains(&submission_id) {
            return true;
        }
        self.unattributed_ticks
            && runtime
                .receipt_correlation_for_submission(&submission_id)
                .is_some_and(|correlation| {
                    correlation.causal_receipt_ref.worldline_id == ancestor_id
                        && correlation.causal_receipt_ref.worldline_tick_after.as_u64()
                            <= cap.as_u64().saturating_add(1)
                })
    }
}

/// An occurrence's original submission, found in a worldline's inherited past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InheritedSubmission {
    /// Original witnessed submission that admitted the occurrence.
    pub submission_id: Hash,
    /// Writer head the original submission belongs to.
    pub origin_head_key: WriterHeadKey,
    /// Generation of the original submission.
    pub submission_generation: IngressSubmissionGeneration,
    /// Fork basis of the inheriting worldline, through which the original
    /// decision is part of its causal past.
    pub fork_basis_ref: crate::ForkBasisRef,
    /// Receipt of the original decision, when it was ticketed.
    pub causal_receipt_ref: Option<CausalTickReceiptRef>,
}

/// App-facing submission handle returned after Echo accepts or recognizes an
/// intent submission.
///
/// This is not execution evidence and not a tick receipt. It is a stable handle
/// for polling the scheduler-owned outcome later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntentSubmissionHandle {
    /// Content-addressed canonical ingress id.
    pub ingress_id: Hash,
    /// Resolved semantic writer-head target.
    pub head_key: WriterHeadKey,
    /// Witnessed Echo submission id.
    pub submission_id: Hash,
    /// Echo-owned intake/correlation generation.
    pub submission_generation: IngressSubmissionGeneration,
    /// `true` when Echo had already witnessed this semantic submission,
    /// including when it is present in inherited history.
    pub duplicate: bool,
    /// Fork basis through which the submission is inherited, when the
    /// occurrence was found in the worldline's inherited past. `head_key` and
    /// `submission_id` then name the original submission.
    pub inherited_through: Option<InheritedThrough>,
}

/// Compact identity of the fork basis an inherited submission is reached
/// through: the source worldline, the last copied tick and its commit hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InheritedThrough {
    /// Source worldline of the fork.
    pub source_lane_id: WorldlineId,
    /// Last tick of the copied prefix.
    pub fork_tick: WorldlineTick,
    /// Commit hash at `fork_tick`.
    pub commit_hash: Hash,
}

impl From<crate::ForkBasisRef> for InheritedThrough {
    fn from(basis: crate::ForkBasisRef) -> Self {
        Self {
            source_lane_id: basis.source_lane_id,
            fork_tick: basis.fork_tick,
            commit_hash: basis.commit_hash,
        }
    }
}

impl From<IntentSubmissionDisposition> for IntentSubmissionHandle {
    fn from(disposition: IntentSubmissionDisposition) -> Self {
        match disposition {
            IntentSubmissionDisposition::Accepted {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
            } => Self {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
                duplicate: false,
                inherited_through: None,
            },
            IntentSubmissionDisposition::Duplicate {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
            } => Self {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
                duplicate: true,
                inherited_through: None,
            },
            IntentSubmissionDisposition::AlreadyPresentInInheritedHistory {
                ingress_id,
                inherited,
                ..
            } => Self {
                ingress_id,
                head_key: inherited.origin_head_key,
                submission_id: inherited.submission_id,
                submission_generation: inherited.submission_generation,
                duplicate: true,
                inherited_through: Some(inherited.fork_basis_ref.into()),
            },
        }
    }
}

/// Result of ingesting an envelope into the runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngressDisposition {
    /// The envelope was admitted to the resolved head inbox.
    Accepted {
        /// Content-addressed ingress id.
        ingress_id: Hash,
        /// The head that accepted the ingress.
        head_key: WriterHeadKey,
        /// Witnessed submission event id.
        submission_id: Hash,
        /// Echo-owned intake/correlation generation.
        submission_generation: IngressSubmissionGeneration,
    },
    /// The envelope was already pending or already committed.
    Duplicate {
        /// Content-addressed ingress id.
        ingress_id: Hash,
        /// The head that owns the duplicate route target.
        head_key: WriterHeadKey,
        /// Existing or deterministically derived witnessed submission event id.
        submission_id: Hash,
        /// Existing submission generation, or zero when only the duplicate
        /// identity can be derived from replayed committed state.
        submission_generation: IngressSubmissionGeneration,
    },
    /// The occurrence is already present in the causal past this
    /// worldline inherited at its fork basis.
    ///
    /// This is an idempotency result, not an admission: no submission is
    /// created on this worldline and nothing is written. `inherited` names the
    /// original submission and the evidence for where the act already exists.
    AlreadyPresentInInheritedHistory {
        /// Content-addressed ingress id that was presented.
        ingress_id: Hash,
        /// Resolved writer head on the inheriting worldline.
        head_key: WriterHeadKey,
        /// The original submission and its inheritance evidence.
        inherited: Box<InheritedSubmission>,
    },
}

/// Runtime ingress staged from a witnessed submission and admission ticket.
///
/// This record is correlation material only. It is not a tick receipt, not
/// handler dispatch, and not execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TicketedRuntimeIngressRecord {
    /// Content-addressed ticketed-ingress event id.
    pub ticketed_ingress_id: Hash,
    /// Witnessed Echo submission being staged.
    pub submission_id: Hash,
    /// Admission ticket digest that authorizes runtime ingress.
    pub ticket_digest: Hash,
    /// Content-addressed canonical ingress id.
    pub ingress_id: Hash,
    /// Resolved semantic writer-head target.
    pub head_key: WriterHeadKey,
    /// Installed contract package evidence for generated contract work.
    pub contract: Option<crate::InstalledInvocationEvidence>,
}

/// Result of staging a ticketed invocation into runtime ingress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TicketedRuntimeIngressDisposition {
    /// The ticketed invocation entered the runtime inbox.
    Staged {
        /// Ticketed ingress correlation record.
        record: TicketedRuntimeIngressRecord,
        /// Underlying inbox disposition.
        ingress: IngressDisposition,
    },
    /// The same ticketed invocation had already been staged.
    Duplicate {
        /// Existing ticketed ingress correlation record.
        record: TicketedRuntimeIngressRecord,
    },
}

/// Correlation between a ticketed runtime ingress record and a scheduler tick receipt.
///
/// This is an observation/correlation index only. It does not interpret the
/// receipt into an application outcome and does not dispatch handlers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptCorrelationRecord {
    /// Ticketed runtime ingress event that reached scheduler-owned execution.
    pub ticketed_ingress_id: Hash,
    /// Witnessed Echo submission that produced the runtime ingress.
    pub submission_id: Hash,
    /// Admission ticket digest bound to the runtime ingress.
    pub ticket_digest: Hash,
    /// Exact causal coordinate of the admitted tick receipt.
    pub causal_receipt_ref: CausalTickReceiptRef,
    /// Content-addressed canonical ingress id decided by the tick.
    pub ingress_id: Hash,
    /// Writer head that committed the ingress batch.
    pub head_key: WriterHeadKey,
    /// Installed contract package evidence for generated contract work.
    pub contract: Option<crate::InstalledInvocationEvidence>,
    /// Runtime cycle stamp that produced the receipt.
    pub commit_global_tick: GlobalTick,
    /// Worldline frontier tick after the scheduler-owned commit.
    pub worldline_tick_after: WorldlineTick,
    /// Digest of the scheduler-owned tick receipt.
    pub tick_receipt_digest: Hash,
    /// Commit hash emitted by the scheduler-owned tick.
    pub commit_hash: Hash,
    /// Canonical admitted tick receipts cited by the admitted intent.
    ///
    /// Echo preserves these links without interpreting application-defined
    /// inverse or compensation semantics.
    pub causal_parent_receipts: Vec<CausalTickReceiptRef>,
}

/// Persisted receipt-correlation fields sufficient for causal runtime replay.
///
/// Submission and ingress material remain authoritative in the witnessed
/// submission ledger. Tick state and receipt material remain authoritative in
/// provenance. This record joins those facts without retaining an independent
/// mutable runtime snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptCorrelationPersistenceRecord {
    /// Witnessed submission decided by the retained tick.
    pub submission_id: Hash,
    /// Admission ticket digest bound to runtime ingress.
    pub ticket_digest: Hash,
    /// Exact causal coordinate of the admitted tick receipt.
    pub causal_receipt_ref: CausalTickReceiptRef,
    /// Writer head that committed the ingress.
    pub head_key: WriterHeadKey,
    /// Runtime cycle stamp that produced the receipt.
    pub commit_global_tick: GlobalTick,
    /// Worldline frontier tick after the commit.
    pub worldline_tick_after: WorldlineTick,
    /// Scheduler-owned tick receipt digest.
    pub tick_receipt_digest: Hash,
    /// Commit hash emitted by the scheduler-owned tick.
    pub commit_hash: Hash,
    /// Installed contract evidence attached to the admitted transition.
    pub contract: Option<crate::InstalledInvocationEvidence>,
    /// Canonical admitted tick receipts cited by the admitted intent.
    pub causal_parent_receipts: Vec<CausalTickReceiptRef>,
}

impl From<&ReceiptCorrelationRecord> for ReceiptCorrelationPersistenceRecord {
    fn from(correlation: &ReceiptCorrelationRecord) -> Self {
        Self {
            submission_id: correlation.submission_id,
            ticket_digest: correlation.ticket_digest,
            causal_receipt_ref: correlation.causal_receipt_ref,
            head_key: correlation.head_key,
            commit_global_tick: correlation.commit_global_tick,
            worldline_tick_after: correlation.worldline_tick_after,
            tick_receipt_digest: correlation.tick_receipt_digest,
            commit_hash: correlation.commit_hash,
            contract: correlation.contract.clone(),
            causal_parent_receipts: correlation.causal_parent_receipts.clone(),
        }
    }
}

/// Scheduler-owned decision observed for a witnessed intent submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentOutcomeDecision {
    /// The correlated receipt entry applied during the scheduler-owned tick.
    Applied {
        /// Entry index inside the correlated tick receipt.
        receipt_entry_index: u32,
        /// Scheduler rule that produced the entry.
        rule_id: Hash,
    },
    /// The correlated receipt entry was rejected during the scheduler-owned tick.
    Rejected {
        /// Entry index inside the correlated tick receipt.
        receipt_entry_index: u32,
        /// Scheduler rule that produced the entry.
        rule_id: Hash,
        /// Deterministic rejection reason emitted by the tick receipt.
        reason: TickReceiptRejection,
        /// Receipt entry indices that blocked this candidate.
        blocked_by: Vec<u32>,
    },
    /// Echo has a receipt correlation, but the retained receipt no longer yields
    /// a matching entry for this ingress id.
    NoMatchingReceiptEntry {
        /// Digest recorded by the correlation index.
        tick_receipt_digest: Hash,
    },
    /// The tick committed this submission, and its attribution records that no
    /// rule matched it (#873). This is a decision, not missing evidence.
    NoMatchingRule,
}

/// Polling observation for a witnessed intent submission.
///
/// This is a read-only outcome surface. Echo reports whether the submission is
/// unknown, still pending, or decided by a scheduler-owned tick receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentOutcomeObservation {
    /// Echo has no witnessed submission for the supplied id.
    UnknownSubmission {
        /// Submission id the caller asked about.
        submission_id: Hash,
    },
    /// Echo has witnessed the submission, but no receipt correlation exists yet.
    Pending {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Echo-owned intake/correlation generation.
        submission_generation: IngressSubmissionGeneration,
        /// Ticketed runtime ingress id, if the submission has reached runtime ingress.
        ticketed_ingress_id: Option<Hash>,
    },
    /// Echo has correlated the submission to a scheduler-owned tick receipt.
    Decided {
        /// Scheduler-owned receipt correlation.
        correlation: Box<ReceiptCorrelationRecord>,
        /// Applied/rejected decision derived from the retained receipt entry.
        decision: IntentOutcomeDecision,
    },
}

/// Receipt evidence attached to app-facing applied or rejected outcomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentOutcomeReceipt {
    /// Ticketed ingress correlation event.
    pub ticketed_ingress_id: Hash,
    /// Admission ticket digest bound to runtime ingress.
    pub ticket_digest: Hash,
    /// Exact causal coordinate that later intents must cite.
    pub causal_receipt_ref: CausalTickReceiptRef,
    /// Canonical ingress id decided by the tick.
    pub ingress_id: Hash,
    /// Writer head that committed the tick.
    pub head_key: WriterHeadKey,
    /// Installed contract evidence, when the work came from a generated package.
    pub contract: Option<crate::InstalledInvocationEvidence>,
    /// Runtime cycle stamp that produced the receipt.
    pub commit_global_tick: GlobalTick,
    /// Worldline tick after the commit.
    pub worldline_tick_after: WorldlineTick,
    /// Scheduler-owned tick receipt digest.
    pub tick_receipt_digest: Hash,
    /// Commit hash emitted by the scheduler-owned tick.
    pub commit_hash: Hash,
    /// Canonical admitted tick receipts cited by the admitted intent.
    pub causal_parent_receipts: Vec<CausalTickReceiptRef>,
    /// Entry index inside the correlated tick receipt.
    pub receipt_entry_index: u32,
    /// Scheduler rule that produced the receipt entry.
    pub rule_id: Hash,
    /// Retained receipt evidence posture for generated contract work.
    ///
    /// This is empty for non-contract work. Legacy contract work reports its
    /// semantic receipt coordinate honestly even if no retained descriptor has
    /// been written yet. Provider-native evidence remains empty until Echo owns
    /// a provider-native retained-coordinate contract; it never fabricates a
    /// legacy coordinate.
    pub retained_evidence: Vec<crate::RetainedEvidencePosture>,
}

impl IntentOutcomeReceipt {
    fn from_correlation(
        correlation: &ReceiptCorrelationRecord,
        receipt_entry_index: u32,
        rule_id: Hash,
    ) -> Self {
        Self {
            ticketed_ingress_id: correlation.ticketed_ingress_id,
            ticket_digest: correlation.ticket_digest,
            causal_receipt_ref: correlation.causal_receipt_ref,
            ingress_id: correlation.ingress_id,
            head_key: correlation.head_key,
            contract: correlation.contract.clone(),
            commit_global_tick: correlation.commit_global_tick,
            worldline_tick_after: correlation.worldline_tick_after,
            tick_receipt_digest: correlation.tick_receipt_digest,
            commit_hash: correlation.commit_hash,
            causal_parent_receipts: correlation.causal_parent_receipts.clone(),
            receipt_entry_index,
            rule_id,
            retained_evidence: retained_contract_receipt_evidence(correlation),
        }
    }
}

fn contract_receipt_coordinate(
    correlation: &ReceiptCorrelationRecord,
) -> Option<crate::RetainedEvidenceCoordinate> {
    let crate::InstalledInvocationEvidence::LegacyContract(contract) =
        correlation.contract.as_ref()?
    else {
        return None;
    };
    Some(crate::RetainedEvidenceCoordinate::new(
        contract.clone(),
        crate::RetainedEvidenceRole::ContractReceipt,
        correlation.tick_receipt_digest,
    ))
}

fn retained_contract_receipt_evidence(
    correlation: &ReceiptCorrelationRecord,
) -> Vec<crate::RetainedEvidencePosture> {
    contract_receipt_coordinate(correlation)
        .map(|coordinate| {
            vec![crate::RetainedEvidencePosture::missing_coordinate(
                &coordinate,
            )]
        })
        .unwrap_or_default()
}

/// App-facing outcome posture for a witnessed intent submission.
///
/// This is a read-only polling shape. It does not tick, dispatch handlers,
/// subscribe to streams, or retry failed work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentOutcome {
    /// Echo has no witnessed submission for the supplied id.
    Unknown {
        /// Submission id the caller asked about.
        submission_id: Hash,
    },
    /// Echo has witnessed the submission, but no tick receipt has decided it.
    Pending {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Echo-owned intake/correlation generation.
        submission_generation: IngressSubmissionGeneration,
        /// Ticketed runtime ingress id, if admission has staged runtime ingress.
        ticketed_ingress_id: Option<Hash>,
    },
    /// The scheduler-owned tick applied this intent.
    Applied {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Receipt evidence for the applied decision.
        receipt: Box<IntentOutcomeReceipt>,
    },
    /// The scheduler-owned tick rejected this intent as a lawful outcome.
    Rejected {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Receipt evidence for the rejected decision.
        receipt: Box<IntentOutcomeReceipt>,
        /// Deterministic rejection reason emitted by the tick receipt.
        reason: TickReceiptRejection,
        /// Receipt entry indices that blocked this candidate.
        blocked_by: Vec<u32>,
    },
    /// Echo could not honestly interpret the outcome evidence.
    Obstructed {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Typed contract-host obstruction.
        obstruction: crate::ContractObstruction,
    },
    /// A scheduler-owned tick committed this intent, and no rule matched it,
    /// so the tick changed nothing on its behalf (#873).
    NoMatchingRule {
        /// Witnessed Echo submission id.
        submission_id: Hash,
        /// Exact receipt coordinate of the deciding tick.
        causal_receipt_ref: CausalTickReceiptRef,
    },
}

impl IntentOutcome {
    /// Converts the internal scheduler observation into the app-facing outcome
    /// shape.
    #[must_use]
    pub fn from_observation(observation: IntentOutcomeObservation) -> Self {
        match observation {
            IntentOutcomeObservation::UnknownSubmission { submission_id } => {
                Self::Unknown { submission_id }
            }
            IntentOutcomeObservation::Pending {
                submission_id,
                submission_generation,
                ticketed_ingress_id,
            } => Self::Pending {
                submission_id,
                submission_generation,
                ticketed_ingress_id,
            },
            IntentOutcomeObservation::Decided {
                correlation,
                decision:
                    IntentOutcomeDecision::Applied {
                        receipt_entry_index,
                        rule_id,
                    },
            } => Self::Applied {
                submission_id: correlation.submission_id,
                receipt: Box::new(IntentOutcomeReceipt::from_correlation(
                    &correlation,
                    receipt_entry_index,
                    rule_id,
                )),
            },
            IntentOutcomeObservation::Decided {
                correlation,
                decision:
                    IntentOutcomeDecision::Rejected {
                        receipt_entry_index,
                        rule_id,
                        reason,
                        blocked_by,
                    },
            } => Self::Rejected {
                submission_id: correlation.submission_id,
                receipt: Box::new(IntentOutcomeReceipt::from_correlation(
                    &correlation,
                    receipt_entry_index,
                    rule_id,
                )),
                reason,
                blocked_by,
            },
            IntentOutcomeObservation::Decided {
                correlation,
                decision:
                    IntentOutcomeDecision::NoMatchingReceiptEntry {
                        tick_receipt_digest,
                    },
            } => {
                let obstruction = correlation
                    .contract
                    .as_ref()
                    .and_then(crate::InstalledInvocationEvidence::provider_v1)
                    .map_or_else(
                        || {
                            contract_receipt_coordinate(&correlation).map_or_else(
                                || {
                                    crate::ContractObstruction::missing_retention(
                                        tick_receipt_digest,
                                    )
                                },
                                |coordinate| coordinate.missing_retention_obstruction(),
                            )
                        },
                        |provider| {
                            crate::ContractObstruction::runtime_fault(
                                crate::ContractObstructionSubject::Operation {
                                    op_id: provider.operation_id(),
                                },
                            )
                        },
                    );
                Self::Obstructed {
                    submission_id: correlation.submission_id,
                    obstruction,
                }
            }
            IntentOutcomeObservation::Decided {
                correlation,
                decision: IntentOutcomeDecision::NoMatchingRule,
            } => match correlation
                .contract
                .as_ref()
                .and_then(crate::InstalledInvocationEvidence::provider_v1)
            {
                // An installed provider's matcher refusing its own operation
                // is a runtime fault, never an ordinary non-match.
                Some(provider) => Self::Obstructed {
                    submission_id: correlation.submission_id,
                    obstruction: crate::ContractObstruction::runtime_fault(
                        crate::ContractObstructionSubject::Operation {
                            op_id: provider.operation_id(),
                        },
                    ),
                },
                None => Self::NoMatchingRule {
                    submission_id: correlation.submission_id,
                    causal_receipt_ref: correlation.causal_receipt_ref,
                },
            },
        }
    }
}

/// Request to fork a strand from one precise source-lane coordinate.
#[derive(Clone, Debug)]
pub struct ForkStrandRequest {
    /// Stable strand identity to register.
    pub strand_id: StrandId,
    /// Source lane carrying the fork basis in v1.
    pub source_lane_id: WorldlineId,
    /// Last included tick in the copied prefix.
    pub fork_tick: WorldlineTick,
    /// Child worldline that will carry the speculative frontier.
    pub child_worldline_id: WorldlineId,
    /// Writer heads to register for the child worldline.
    pub writer_heads: Vec<WriterHead>,
    /// Explicit posture, authority, admission scope, and retention contract.
    pub retention_posture: RetentionPosture,
}

impl ForkStrandRequest {
    /// Builds a fork request that inherits the session's default posture.
    ///
    /// # Errors
    ///
    /// Returns a posture obstruction if the session default cannot produce a
    /// valid retained-work posture.
    pub fn from_session_default(
        strand_id: StrandId,
        source_lane_id: WorldlineId,
        fork_tick: WorldlineTick,
        child_worldline_id: WorldlineId,
        writer_heads: Vec<WriterHead>,
        session: &SessionContext,
    ) -> Result<Self, PostureObstruction> {
        Ok(Self {
            strand_id,
            source_lane_id,
            fork_tick,
            child_worldline_id,
            writer_heads,
            retention_posture: session.retention_posture()?,
        })
    }

    /// Builds a debugger fork request under the session authority.
    ///
    /// Debugger-created strands are never silently admitted into shared
    /// history, even when the session default posture is `Shared`.
    ///
    /// # Errors
    ///
    /// Returns a posture obstruction if the session authority context cannot
    /// produce a valid debugger posture.
    pub fn debugger_default(
        strand_id: StrandId,
        source_lane_id: WorldlineId,
        fork_tick: WorldlineTick,
        child_worldline_id: WorldlineId,
        writer_heads: Vec<WriterHead>,
        session: &SessionContext,
    ) -> Result<Self, PostureObstruction> {
        Ok(Self {
            strand_id,
            source_lane_id,
            fork_tick,
            child_worldline_id,
            writer_heads,
            retention_posture: session.debugger_retention_posture()?,
        })
    }
}

/// Receipt returned after a strand fork succeeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkStrandReceipt {
    /// Stable strand identity.
    pub strand_id: StrandId,
    /// Immutable fork basis recorded for the new strand.
    pub fork_basis_ref: ForkBasisRef,
    /// Child worldline carrying the strand's live state.
    pub child_worldline_id: WorldlineId,
    /// Writer heads authorized for the child worldline.
    pub writer_heads: Vec<WriterHeadKey>,
    /// Retention posture registered on the created strand.
    pub retention_posture: RetentionPosture,
}

/// What must hold before admission resumes on a worldline whose committed
/// history was restored.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AdmissionCoverageRequirement {
    /// Frontier tick of the restored basis.
    basis_tick: WorldlineTick,
    /// Submissions the restored ticks attribute; each needs retained material.
    attributed_submissions: BTreeSet<Hash>,
}

// =============================================================================
// WorldlineRuntime
// =============================================================================

/// Top-level runtime state for the worldline model.
///
/// Bundles worldline frontiers, writer heads, routing tables, and the global
/// SuperTick counter into a single deterministic runtime object.
#[derive(Clone, Debug, Default)]
pub struct WorldlineRuntime {
    /// Registry of all worldline frontiers.
    worldlines: WorldlineRegistry,
    /// Registry of all writer heads.
    heads: PlaybackHeadRegistry,
    /// Ordered set of currently runnable (non-paused) writer heads.
    runnable: RunnableWriterSet,
    /// Counts the passes that recorded a commit or an attempt, and the commits
    /// made outside a pass. It is not a per-worldline identity.
    global_tick: GlobalTick,
    /// Deterministic route table for default writers.
    default_writers: BTreeMap<WorldlineId, WriterHeadKey>,
    /// Deterministic route table for named public inboxes.
    public_inboxes: BTreeMap<WorldlineId, BTreeMap<InboxAddress, WriterHeadKey>>,
    /// Next Echo-owned submission generation to assign.
    next_submission_generation: IngressSubmissionGeneration,
    /// Witnessed submission records keyed by content-addressed submission id.
    witnessed_submissions: BTreeMap<Hash, IntentSubmissionRecord>,
    /// Undecided witnessed submission ids.
    ///
    /// This is a derived, recovery-rebuilt scheduler index. It keeps pending
    /// admission proportional to outstanding work instead of retained history.
    pending_witnessed_submission_ids: BTreeSet<Hash>,
    /// Canonical envelope material for witnessed submissions.
    witnessed_submission_envelopes: BTreeMap<Hash, IngressEnvelope>,
    /// Deterministic lookup from resolved semantic target and ingress id to
    /// witnessed submission id.
    submission_by_target: BTreeMap<(WriterHeadKey, Hash), Hash>,
    /// Admission mapping from an occurrence, scoped to its target
    /// worldline, to the one witnessed submission that admits it.
    ///
    /// Derived from retained envelope material and rebuilt when submissions
    /// are restored. Submissions without an occurrence have no entry.
    occurrence_bindings: BTreeMap<(WorldlineId, Hash), Hash>,
    /// Witnessed submissions, by worldline, whose envelope material is absent,
    /// so the occurrence mapping cannot be known complete on that worldline.
    submissions_without_envelope: BTreeSet<(WorldlineId, Hash)>,
    /// What each strand child worldline's copied prefix proves was decided in
    /// its causal past at its fork basis.
    ///
    /// Computed from the child's provenance when the strand forks, live or
    /// during recovery. Undecided submissions at the basis are not included.
    inherited_prefixes: BTreeMap<WorldlineId, InheritedPrefix>,
    /// Worldlines whose committed history was restored before admission
    /// coverage was established through the restored basis.
    admission_coverage_pending: BTreeMap<WorldlineId, AdmissionCoverageRequirement>,
    /// Ticketed runtime ingress records keyed by deterministic event id.
    ticketed_runtime_ingress: BTreeMap<Hash, TicketedRuntimeIngressRecord>,
    /// Deterministic lookup from witnessed submission id to ticketed ingress.
    ticketed_runtime_ingress_by_submission: BTreeMap<Hash, Hash>,
    /// Deterministic lookup from resolved semantic target and ingress id to
    /// ticketed ingress id.
    ticketed_runtime_ingress_by_target: BTreeMap<(WriterHeadKey, Hash), Hash>,
    /// Receipt correlations keyed by ticketed ingress id.
    receipt_correlations_by_ticketed_ingress: BTreeMap<Hash, ReceiptCorrelationRecord>,
    /// Deterministic lookup from witnessed submission id to receipt correlation.
    receipt_correlation_by_submission: BTreeMap<Hash, Hash>,
    /// Deterministic lookup from admission ticket digest to receipt correlation.
    receipt_correlation_by_ticket: BTreeMap<Hash, Hash>,
    /// Deterministic lookup from an exact causal receipt coordinate to its correlation.
    receipt_correlation_by_receipt_ref: BTreeMap<CausalTickReceiptRef, Hash>,
    /// Deterministic lookup from a committed worldline basis to all correlations
    /// admitted by that commit.
    receipt_correlations_by_current_basis:
        BTreeMap<(WorldlineId, WorldlineTick, Hash), BTreeSet<Hash>>,
    #[cfg(any(test, feature = "host_test"))]
    receipt_correlation_full_scan_count: std::cell::Cell<usize>,
    #[cfg(any(test, feature = "host_test"))]
    frontier_basis_resolution_count: TestCallCount,
    /// Scheduler fault evidence keyed by content-addressed fault id.
    scheduler_faults: BTreeMap<SchedulerFaultId, SchedulerFaultRecord>,
    /// Active scoped scheduler faults by writer head.
    faulted_heads: BTreeMap<WriterHeadKey, SchedulerFaultId>,
    /// Active runtime-wide scheduler fault, if the scheduler cannot safely
    /// isolate the fault to one head.
    runtime_fault: Option<SchedulerFaultId>,
    /// Next Echo-owned scheduler fault generation to assign.
    next_scheduler_fault_generation: SchedulerFaultGeneration,
    /// Registry of live speculative strands attached to the runtime.
    strands: StrandRegistry,
    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    fail_next_echo_operation_action_tick_construction: bool,
    /// Fault injection: how many of the next bounded reads meet a
    /// candidate-local infrastructure interruption at their preparation and
    /// are void (C007 M7).
    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    void_next_bounded_reads: usize,
}

#[derive(Clone, Debug)]
struct RuntimeCheckpoint {
    global_tick: GlobalTick,
    heads: BTreeMap<WriterHeadKey, WriterHead>,
    frontiers: BTreeMap<WorldlineId, WorldlineFrontierRollback>,
}

/// Undo handle for one completed SuperTick.
///
/// A host that commits a tick before making it durable keeps this handle until
/// durability is established. Applying it restores heads, frontiers,
/// provenance, and receipt correlations to their pre-SuperTick state. It holds
/// markers and journals, never a copy of committed history.
#[derive(Debug)]
#[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
pub(crate) struct SuperTickUndo {
    runtime_before: RuntimeCheckpoint,
    provenance_before: ProvenanceCheckpoint,
    receipt_correlations: ReceiptCorrelationRollback,
    attempted_ingress: AttemptedIngress,
}

/// Ingress ids an attempt inserted into frontier ledgers, grouped by worldline
/// so rollback visits each id once.
type AttemptedIngress = BTreeMap<WorldlineId, Vec<(WriterHeadKey, Hash)>>;

/// Journal of executable-Action staging performed before one scheduler pass.
#[cfg(feature = "trusted_runtime")]
#[derive(Debug, Default)]
pub(crate) struct TicketedIngressStagingRollback {
    heads: BTreeMap<WriterHeadKey, WriterHead>,
    staged: Vec<(Hash, Hash, (WriterHeadKey, Hash))>,
}

/// Rollback marker for one witnessed-submission attempt.
#[cfg(feature = "trusted_runtime")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct IntentSubmissionRollback {
    next_submission_generation: IngressSubmissionGeneration,
}

impl RuntimeCheckpoint {
    /// Returns the journal that records graph mutations of `worldline_id`
    /// made after this checkpoint.
    fn state_journal_mut(
        &mut self,
        worldline_id: WorldlineId,
    ) -> Result<&mut crate::tick_patch::StateJournal, RuntimeError> {
        self.frontiers
            .get_mut(&worldline_id)
            .map(WorldlineFrontierRollback::state_journal_mut)
            .ok_or(RuntimeError::UnknownWorldline(worldline_id))
    }
}

#[cfg(test)]
impl RuntimeCheckpoint {
    /// Counts append-only history elements held by this checkpoint.
    fn retained_history_entries(&self) -> usize {
        self.frontiers
            .values()
            .map(WorldlineFrontierRollback::retained_history_entries)
            .sum()
    }
}

#[derive(Clone, Debug)]
struct ReceiptCorrelationRollbackEntry {
    ticketed_ingress_id: Hash,
    previous_record: Option<ReceiptCorrelationRecord>,
    submission_id: Hash,
    previous_submission_ticketed_ingress: Option<Hash>,
    ticket_digest: Hash,
    previous_ticket_ticketed_ingress: Option<Hash>,
    causal_receipt_ref: CausalTickReceiptRef,
    previous_receipt_ref_ticketed_ingress: Option<Hash>,
    current_basis: (WorldlineId, WorldlineTick, Hash),
    previous_current_basis_ticketed_ingresses: Option<BTreeSet<Hash>>,
    previous_pending_submission: bool,
}

#[derive(Clone, Debug, Default)]
struct ReceiptCorrelationRollback {
    entries: Vec<ReceiptCorrelationRollbackEntry>,
}

#[derive(Clone, Copy, Debug)]
struct ReceiptCorrelationCommitContext {
    head_key: WriterHeadKey,
    commit_global_tick: GlobalTick,
    worldline_tick_after: WorldlineTick,
    tick_receipt_digest: Hash,
    commit_hash: Hash,
}

impl WorldlineRuntime {
    /// Creates an empty runtime.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuilds the runnable set from the current head registry.
    pub fn refresh_runnable(&mut self) {
        self.runnable.rebuild(&self.heads);
        if self.runtime_fault.is_some() {
            self.runnable.clear();
        } else {
            self.runnable
                .retain(|key| !self.faulted_heads.contains_key(key));
        }
    }

    fn checkpoint_for(&self, keys: &[WriterHeadKey]) -> Result<RuntimeCheckpoint, RuntimeError> {
        let mut heads = BTreeMap::new();
        let mut frontiers = BTreeMap::new();

        for key in keys {
            let head = self.heads.get(key).ok_or(RuntimeError::UnknownHead(*key))?;
            heads.insert(*key, head.clone());
            if let std::collections::btree_map::Entry::Vacant(slot) =
                frontiers.entry(key.worldline_id)
            {
                let frontier = self
                    .worldlines
                    .get(&key.worldline_id)
                    .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                slot.insert(frontier.rollback_marker());
            }
        }

        Ok(RuntimeCheckpoint {
            global_tick: self.global_tick,
            heads,
            frontiers,
        })
    }

    /// Restores the heads and frontiers captured by `checkpoint`.
    ///
    /// `attempted_ingress` is the abandoned attempt's journal of ingress ids it
    /// inserted into frontier ledgers after the checkpoint.
    fn restore(&mut self, checkpoint: RuntimeCheckpoint, attempted_ingress: &AttemptedIngress) {
        self.global_tick = checkpoint.global_tick;
        for head in checkpoint.heads.into_values() {
            self.heads.insert(head);
        }
        for (worldline_id, marker) in checkpoint.frontiers {
            // A SuperTick never unregisters a worldline, so the live frontier
            // that still owns the append-only history is always present.
            if let Some(frontier) = self.worldlines.frontier_mut(&worldline_id) {
                frontier.restore_rollback_marker(
                    marker,
                    attempted_ingress
                        .get(&worldline_id)
                        .into_iter()
                        .flatten()
                        .copied(),
                );
            }
        }
        self.refresh_runnable();
    }

    /// Stages one runtime-admitted executable-operation Action and journals
    /// the staging so an abandoned scheduler pass can retract it exactly.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn ingest_echo_operation_action_with_rollback_v1(
        &mut self,
        authority: &TicketedRuntimeIngressAuthority,
        submission_id: Hash,
        admission_digest: Hash,
        envelope: IngressEnvelope,
        rollback: &mut TicketedIngressStagingRollback,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let head_key = self.resolve_target(envelope.target())?;
        if let Some(head) = self.heads.get(&head_key) {
            rollback
                .heads
                .entry(head_key)
                .or_insert_with(|| head.clone());
        }
        let disposition = self.ingest_echo_operation_action_v1(
            authority,
            submission_id,
            admission_digest,
            envelope,
        )?;
        if let TicketedRuntimeIngressDisposition::Staged { record, .. } = &disposition {
            rollback.staged.push((
                record.ticketed_ingress_id,
                record.submission_id,
                (record.head_key, record.ingress_id),
            ));
        }
        Ok(disposition)
    }

    /// Retracts every staging recorded in `rollback` and restores the inboxes
    /// it touched.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn rollback_ticketed_ingress_staging(
        &mut self,
        rollback: TicketedIngressStagingRollback,
    ) {
        for (ticketed_ingress_id, submission_id, target) in rollback.staged.into_iter().rev() {
            self.ticketed_runtime_ingress.remove(&ticketed_ingress_id);
            self.ticketed_runtime_ingress_by_submission
                .remove(&submission_id);
            self.ticketed_runtime_ingress_by_target.remove(&target);
        }
        for head in rollback.heads.into_values() {
            self.heads.insert(head);
        }
        self.refresh_runnable();
    }

    /// Captures the marker needed to retract one witnessed-submission attempt.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn intent_submission_rollback_marker(&self) -> IntentSubmissionRollback {
        IntentSubmissionRollback {
            next_submission_generation: self.next_submission_generation,
        }
    }

    /// Retracts the submission `handle` witnessed after `marker` was captured.
    ///
    /// A duplicate handle names a submission witnessed before the marker, so
    /// nothing is retracted for it.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn rollback_intent_submission(
        &mut self,
        marker: IntentSubmissionRollback,
        handle: &IntentSubmissionHandle,
    ) {
        if handle.duplicate {
            return;
        }
        if let Some(record) = self.witnessed_submissions.remove(&handle.submission_id) {
            self.submission_by_target
                .remove(&(record.head_key, record.ingress_id));
        }
        self.pending_witnessed_submission_ids
            .remove(&handle.submission_id);
        self.submissions_without_envelope
            .remove(&(handle.head_key.worldline_id, handle.submission_id));
        if let Some(occurrence) = self
            .witnessed_submission_envelopes
            .remove(&handle.submission_id)
            .and_then(|envelope| envelope.occurrence())
        {
            let key = (
                handle.head_key.worldline_id,
                occurrence.occurrence_key_digest(),
            );
            if self.occurrence_bindings.get(&key) == Some(&handle.submission_id) {
                self.occurrence_bindings.remove(&key);
            }
        }
        self.next_submission_generation = marker.next_submission_generation;
    }

    fn rollback_receipt_correlations(&mut self, rollback: &mut ReceiptCorrelationRollback) {
        for entry in rollback.entries.drain(..).rev() {
            match entry.previous_record {
                Some(previous) => {
                    self.receipt_correlations_by_ticketed_ingress
                        .insert(entry.ticketed_ingress_id, previous);
                }
                None => {
                    self.receipt_correlations_by_ticketed_ingress
                        .remove(&entry.ticketed_ingress_id);
                }
            }
            match entry.previous_submission_ticketed_ingress {
                Some(previous) => {
                    self.receipt_correlation_by_submission
                        .insert(entry.submission_id, previous);
                }
                None => {
                    self.receipt_correlation_by_submission
                        .remove(&entry.submission_id);
                }
            }
            match entry.previous_ticket_ticketed_ingress {
                Some(previous) => {
                    self.receipt_correlation_by_ticket
                        .insert(entry.ticket_digest, previous);
                }
                None => {
                    self.receipt_correlation_by_ticket
                        .remove(&entry.ticket_digest);
                }
            }
            match entry.previous_receipt_ref_ticketed_ingress {
                Some(previous) => {
                    self.receipt_correlation_by_receipt_ref
                        .insert(entry.causal_receipt_ref, previous);
                }
                None => {
                    self.receipt_correlation_by_receipt_ref
                        .remove(&entry.causal_receipt_ref);
                }
            }
            match entry.previous_current_basis_ticketed_ingresses {
                Some(previous) => {
                    self.receipt_correlations_by_current_basis
                        .insert(entry.current_basis, previous);
                }
                None => {
                    self.receipt_correlations_by_current_basis
                        .remove(&entry.current_basis);
                }
            }
            if entry.previous_pending_submission {
                self.pending_witnessed_submission_ids
                    .insert(entry.submission_id);
            } else {
                self.pending_witnessed_submission_ids
                    .remove(&entry.submission_id);
            }
        }
    }

    /// Returns the registered worldline frontiers.
    #[must_use]
    pub fn worldlines(&self) -> &WorldlineRegistry {
        &self.worldlines
    }

    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    pub(crate) fn inject_echo_operation_action_tick_construction_failure_for_test(&mut self) {
        self.fail_next_echo_operation_action_tick_construction = true;
    }

    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    pub(crate) fn inject_bounded_read_voids_for_test(&mut self, count: usize) {
        self.void_next_bounded_reads = count;
    }

    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    pub(crate) const fn bounded_read_voids_left_for_test(&self) -> usize {
        self.void_next_bounded_reads
    }

    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    fn take_bounded_read_void_for_test(&mut self) -> bool {
        let injected = self.void_next_bounded_reads > 0;
        self.void_next_bounded_reads = self.void_next_bounded_reads.saturating_sub(1);
        injected
    }

    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    fn take_echo_operation_action_tick_construction_failure_for_test(&mut self) -> bool {
        std::mem::take(&mut self.fail_next_echo_operation_action_tick_construction)
    }

    /// Returns the registered writer heads.
    #[must_use]
    pub fn heads(&self) -> &PlaybackHeadRegistry {
        &self.heads
    }

    /// Returns a witnessed submission by content-addressed submission id.
    #[must_use]
    pub fn witnessed_submission(&self, submission_id: &Hash) -> Option<&IntentSubmissionRecord> {
        self.witnessed_submissions.get(submission_id)
    }

    /// Returns retained canonical envelope material for a witnessed submission.
    ///
    /// This is not scheduler admission. The envelope can be used later by a
    /// trusted host together with an admission ticket to stage ticketed runtime
    /// ingress.
    #[must_use]
    pub fn witnessed_submission_envelope(&self, submission_id: &Hash) -> Option<&IngressEnvelope> {
        self.witnessed_submission_envelopes.get(submission_id)
    }

    /// Returns the submission that admitted an occurrence on `worldline_id`,
    /// or `None` when no submission on that worldline admitted it.
    ///
    /// The runtime drops no submission it accepted, and recovery rebuilds
    /// this mapping from the log. `None` therefore shows that the occurrence
    /// was never admitted there, for a runtime whose host has recovered its
    /// log and has had no storage failure since. A host takes a submission
    /// back when the sync of its record fails, although the record can still
    /// be in the log, and a later recovery then admits it. This lookup does
    /// not know the state of the log. The host does, and refuses the next
    /// submission after such a failure.
    ///
    /// `None` says nothing about a worldline this one was forked from;
    /// admission itself looks that up.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::OccurrenceCoverageUnavailable`] when the
    /// occurrence has no entry and a submission on the worldline lacks its
    /// envelope, or [`RuntimeError::AdmissionCoverageUnestablished`] when
    /// restored history is not accounted for. Either could hold it.
    pub fn occurrence_submission(
        &self,
        worldline_id: WorldlineId,
        occurrence_key_digest: Hash,
    ) -> Result<Option<Hash>, RuntimeError> {
        self.check_admission_coverage(worldline_id)?;
        let bound = self
            .occurrence_bindings
            .get(&(worldline_id, occurrence_key_digest))
            .copied();
        if bound.is_none() {
            self.check_occurrence_coverage(worldline_id)?;
        }
        Ok(bound)
    }

    /// Iterates witnessed submissions in deterministic submission-id order.
    pub fn witnessed_submissions(&self) -> impl Iterator<Item = &IntentSubmissionRecord> {
        self.witnessed_submissions.values()
    }

    /// Iterates only undecided witnessed submissions in deterministic id order.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn pending_witnessed_submissions(
        &self,
    ) -> impl Iterator<Item = &IntentSubmissionRecord> {
        self.pending_witnessed_submission_ids
            .iter()
            .filter_map(|submission_id| self.witnessed_submissions.get(submission_id))
    }

    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn witnessed_submission_id_for_target(
        &self,
        head_key: WriterHeadKey,
        ingress_id: Hash,
    ) -> Option<Hash> {
        self.submission_by_target
            .get(&(head_key, ingress_id))
            .copied()
    }

    /// Returns the number of witnessed submissions without a receipt decision.
    #[must_use]
    pub fn pending_witnessed_submission_count(&self) -> usize {
        self.pending_witnessed_submission_ids.len()
    }

    /// Returns witnessed submissions in deterministic replay order.
    ///
    /// Replay order follows Echo-owned submission generation, then submission id
    /// as a stable tie-breaker. These records are ingress-history evidence only;
    /// importing them does not stage runtime ingress, tick, dispatch handlers, or
    /// mutate application state.
    #[must_use]
    pub fn witnessed_submission_replay_records(&self) -> Vec<IntentSubmissionRecord> {
        let mut records = self
            .witnessed_submissions
            .values()
            .cloned()
            .collect::<Vec<_>>();
        records.sort_by_key(|record| (record.submission_generation, record.submission_id));
        records
    }

    /// Returns a deterministic local persistence snapshot for witnessed
    /// submissions with retained envelope material.
    ///
    /// The snapshot is host-persistable semantic ingress material. Restoring it
    /// does not make application code tick and does not stage scheduler-visible
    /// runtime ingress.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::WitnessedSubmissionEnvelopeUnavailable`] when a
    /// witnessed submission lacks the canonical envelope material required for
    /// a complete persistence snapshot.
    pub fn witnessed_submission_persistence_snapshot(
        &self,
    ) -> Result<WitnessedSubmissionPersistenceSnapshot, RuntimeError> {
        let mut records = Vec::new();
        for submission in self.witnessed_submission_replay_records() {
            let envelope = self
                .witnessed_submission_envelopes
                .get(&submission.submission_id)
                .cloned()
                .ok_or(RuntimeError::WitnessedSubmissionEnvelopeUnavailable(
                    submission.submission_id,
                ))?;
            records.push(WitnessedSubmissionPersistenceRecord {
                submission,
                envelope,
            });
        }
        Ok(WitnessedSubmissionPersistenceSnapshot::new(records))
    }

    /// Returns the number of witnessed submission records.
    #[must_use]
    pub fn witnessed_submission_count(&self) -> usize {
        self.witnessed_submissions.len()
    }

    /// Returns a ticketed runtime ingress record by deterministic event id.
    #[must_use]
    pub fn ticketed_runtime_ingress(
        &self,
        ticketed_ingress_id: &Hash,
    ) -> Option<&TicketedRuntimeIngressRecord> {
        self.ticketed_runtime_ingress.get(ticketed_ingress_id)
    }

    /// Iterates ticketed runtime ingress records in deterministic id order.
    pub fn ticketed_runtime_ingress_records(
        &self,
    ) -> impl Iterator<Item = &TicketedRuntimeIngressRecord> {
        self.ticketed_runtime_ingress.values()
    }

    /// Returns the number of staged ticketed runtime ingress records.
    #[must_use]
    pub fn ticketed_runtime_ingress_count(&self) -> usize {
        self.ticketed_runtime_ingress.len()
    }

    /// Returns a receipt correlation by ticketed runtime ingress id.
    #[must_use]
    pub fn receipt_correlation_for_ticketed_ingress(
        &self,
        ticketed_ingress_id: &Hash,
    ) -> Option<&ReceiptCorrelationRecord> {
        self.receipt_correlations_by_ticketed_ingress
            .get(ticketed_ingress_id)
    }

    /// Returns a receipt correlation by witnessed submission id.
    #[must_use]
    pub fn receipt_correlation_for_submission(
        &self,
        submission_id: &Hash,
    ) -> Option<&ReceiptCorrelationRecord> {
        self.receipt_correlation_by_submission
            .get(submission_id)
            .and_then(|ticketed_ingress_id| {
                self.receipt_correlations_by_ticketed_ingress
                    .get(ticketed_ingress_id)
            })
    }

    /// Returns a receipt correlation by admission ticket digest.
    #[must_use]
    pub fn receipt_correlation_for_ticket(
        &self,
        ticket_digest: &Hash,
    ) -> Option<&ReceiptCorrelationRecord> {
        self.receipt_correlation_by_ticket
            .get(ticket_digest)
            .and_then(|ticketed_ingress_id| {
                self.receipt_correlations_by_ticketed_ingress
                    .get(ticketed_ingress_id)
            })
    }

    /// The first and last receipt-reference index keys for one transition of
    /// `worldline_id`, or `None` when nothing is indexed for it.
    ///
    /// Keys sort by tick, then global tick and commit, so when both ends name
    /// one commit, every key between them does too.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn receipt_ref_ends_at_tick(
        &self,
        worldline_id: WorldlineId,
        worldline_tick_after: WorldlineTick,
    ) -> Option<(CausalTickReceiptRef, CausalTickReceiptRef)> {
        let bound = |fill: u8, global: GlobalTick| CausalTickReceiptRef {
            worldline_id,
            worldline_tick_after,
            commit_global_tick: global,
            commit_hash: [fill; 32],
            submission_id: [fill; 32],
            ticket_digest: [fill; 32],
            receipt_content_digest: [fill; 32],
        };
        let mut keys = self
            .receipt_correlation_by_receipt_ref
            .range(bound(0, GlobalTick::ZERO)..=bound(0xff, GlobalTick::MAX))
            .map(|(receipt_ref, _)| *receipt_ref);
        let first = keys.next()?;
        Some((first, keys.next_back().unwrap_or(first)))
    }

    /// Index entries for `submission_id` within one commit of one transition.
    /// Well-formed state has at most one.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn receipt_correlations_of_submission(
        &self,
        commit: &CausalTickReceiptRef,
        submission_id: Hash,
    ) -> impl Iterator<Item = (CausalTickReceiptRef, Option<&ReceiptCorrelationRecord>)> + '_ {
        let key = |fill: u8| CausalTickReceiptRef {
            submission_id,
            ticket_digest: [fill; 32],
            receipt_content_digest: [fill; 32],
            ..*commit
        };
        self.receipt_correlation_by_receipt_ref
            .range(key(0)..=key(0xff))
            .map(|(receipt_ref, ticketed_ingress_id)| {
                (
                    *receipt_ref,
                    self.receipt_correlations_by_ticketed_ingress
                        .get(ticketed_ingress_id),
                )
            })
    }

    /// Receipt correlations indexed for one commit of one transition, in
    /// submission order (reversed when `newest_first`), starting strictly after
    /// `after` when given. An index entry whose correlation record is missing
    /// yields `None`. Iteration is lazy, so a caller pays only for the entries
    /// it reads.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn receipt_correlations_in_commit(
        &self,
        commit: &CausalTickReceiptRef,
        after: Option<Hash>,
        newest_first: bool,
    ) -> Box<dyn Iterator<Item = (CausalTickReceiptRef, Option<&ReceiptCorrelationRecord>)> + '_>
    {
        use std::ops::Bound;

        let key = |submission_id: Hash, fill: u8| CausalTickReceiptRef {
            submission_id,
            ticket_digest: [fill; 32],
            receipt_content_digest: [fill; 32],
            ..*commit
        };
        let lower = key([0; 32], 0);
        let upper = key([0xff; 32], 0xff);
        let range = match (after, newest_first) {
            (None, _) => (Bound::Included(lower), Bound::Included(upper)),
            (Some(after), false) => (Bound::Excluded(key(after, 0xff)), Bound::Included(upper)),
            (Some(after), true) => (Bound::Included(lower), Bound::Excluded(key(after, 0))),
        };
        let resolve = move |(receipt_ref, ticketed_ingress_id): (&CausalTickReceiptRef, &Hash)| {
            (
                *receipt_ref,
                self.receipt_correlations_by_ticketed_ingress
                    .get(ticketed_ingress_id),
            )
        };
        let entries = self.receipt_correlation_by_receipt_ref.range(range);
        if newest_first {
            Box::new(entries.rev().map(resolve))
        } else {
            Box::new(entries.map(resolve))
        }
    }

    /// Whether `submission_id` was ever staged as ticketed runtime ingress,
    /// and so should have a receipt correlation once a tick decides it.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn submission_was_ticketed(&self, submission_id: &Hash) -> bool {
        self.ticketed_runtime_ingress_by_submission
            .contains_key(submission_id)
    }

    /// Plants a receipt correlation directly in the runtime's indexes, for
    /// tests of the evidence checks that guard against corrupt state. Either
    /// index can be skipped to fabricate a missing record or a shadowed one.
    #[cfg(all(test, feature = "trusted_runtime"))]
    pub(crate) fn plant_receipt_correlation_for_test(
        &mut self,
        record: ReceiptCorrelationRecord,
        index_by_receipt_ref: bool,
        index_by_ticketed_ingress: bool,
    ) {
        if index_by_receipt_ref {
            self.receipt_correlation_by_receipt_ref
                .insert(record.causal_receipt_ref, record.ticketed_ingress_id);
        }
        if index_by_ticketed_ingress {
            self.receipt_correlation_by_submission
                .insert(record.submission_id, record.ticketed_ingress_id);
            self.receipt_correlations_by_ticketed_ingress
                .insert(record.ticketed_ingress_id, record);
        }
    }

    /// Points `submission_id`'s submission-index entry at another
    /// correlation, for tests of history over a damaged index.
    #[cfg(all(test, feature = "trusted_runtime"))]
    pub(crate) fn misdirect_submission_index_for_test(
        &mut self,
        submission_id: Hash,
        ticketed_ingress_id: Hash,
    ) {
        self.receipt_correlation_by_submission
            .insert(submission_id, ticketed_ingress_id);
    }

    /// Records that `submission_id` was staged as ticketed runtime ingress,
    /// for tests of history over submissions whose correlation is missing.
    #[cfg(all(test, feature = "trusted_runtime"))]
    pub(crate) fn mark_submission_ticketed_for_test(&mut self, submission_id: Hash) {
        self.ticketed_runtime_ingress_by_submission
            .insert(submission_id, submission_id);
    }

    /// Advances `worldline_id`'s frontier, for tests that pair a runtime with
    /// hand-built provenance.
    #[cfg(all(test, feature = "trusted_runtime"))]
    pub(crate) fn advance_frontier_for_test(&mut self, worldline_id: WorldlineId, ticks: u64) {
        if let Some(frontier) = self.worldlines.frontier_mut(&worldline_id) {
            for _ in 0..ticks {
                let _ = frontier.advance_tick();
            }
        }
    }

    /// Whether more receipt correlations exist than receipt-reference index
    /// entries. Each correlation indexes its own receipt, so a surplus means
    /// two correlations claim one receipt and one of them is shadowed. (A
    /// surplus of index entries is the opposite fault, an index entry with no
    /// correlation, which a history scan reports where it meets it.) This is
    /// an O(1) count comparison, so a coincident duplicate and dangling entry
    /// can cancel; the scan still reports the dangling entry if it is on the
    /// page. It backs up, and does not replace, the write-time invariant: live
    /// commit and WAL replay both refuse to index a receipt that is already
    /// indexed to another correlation.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn receipt_correlation_index_has_shadowed_records(&self) -> bool {
        self.receipt_correlations_by_ticketed_ingress.len()
            > self.receipt_correlation_by_receipt_ref.len()
    }

    /// Returns a receipt correlation by its exact retained causal coordinate.
    ///
    /// The correlation set is rebuilt from durable receipt, submission, and
    /// provenance evidence during recovery. This lookup does not make the live
    /// index authoritative over that retained history.
    #[must_use]
    pub fn receipt_correlation_for_receipt_ref(
        &self,
        receipt_ref: &CausalTickReceiptRef,
    ) -> Option<&ReceiptCorrelationRecord> {
        self.receipt_correlation_by_receipt_ref
            .get(receipt_ref)
            .and_then(|ticketed_ingress_id| {
                self.receipt_correlations_by_ticketed_ingress
                    .get(ticketed_ingress_id)
            })
    }

    /// Iterates receipt correlations admitted at one exact current-worldline basis.
    ///
    /// Results are ordered by deterministic ticketed-ingress identity. A commit
    /// can admit more than one correlated submission, so this lookup is
    /// intentionally one-to-many.
    #[cfg(any(
        test,
        all(feature = "native_rule_bootstrap", feature = "trusted_runtime")
    ))]
    pub(crate) fn receipt_correlations_for_current_basis(
        &self,
        worldline_id: WorldlineId,
        worldline_tick_after: WorldlineTick,
        commit_hash: Hash,
    ) -> impl Iterator<Item = &ReceiptCorrelationRecord> {
        self.receipt_correlations_by_current_basis
            .get(&(worldline_id, worldline_tick_after, commit_hash))
            .into_iter()
            .flat_map(|ticketed_ingress_ids| ticketed_ingress_ids.iter())
            .filter_map(|ticketed_ingress_id| {
                self.receipt_correlations_by_ticketed_ingress
                    .get(ticketed_ingress_id)
            })
    }

    /// Iterates receipt correlations in deterministic ticketed-ingress id order.
    pub fn receipt_correlations(&self) -> impl Iterator<Item = &ReceiptCorrelationRecord> {
        #[cfg(any(test, feature = "host_test"))]
        self.receipt_correlation_full_scan_count.set(
            self.receipt_correlation_full_scan_count
                .get()
                .saturating_add(1),
        );
        self.receipt_correlations_by_ticketed_ingress.values()
    }

    /// Forgets the receipt correlation of `submission_id` from every
    /// correlation index, as lost correlation material would, for tests that
    /// history reports the loss instead of hiding it. Returns whether one
    /// existed.
    #[cfg(any(test, feature = "host_test"))]
    pub fn forget_receipt_correlation_for_test(&mut self, submission_id: &Hash) -> bool {
        let Some(ticketed_ingress_id) =
            self.receipt_correlation_by_submission.remove(submission_id)
        else {
            return false;
        };
        let Some(record) = self
            .receipt_correlations_by_ticketed_ingress
            .remove(&ticketed_ingress_id)
        else {
            return false;
        };
        self.receipt_correlation_by_ticket
            .remove(&record.ticket_digest);
        self.receipt_correlation_by_receipt_ref
            .remove(&record.causal_receipt_ref);
        for ticketed in self.receipt_correlations_by_current_basis.values_mut() {
            ticketed.remove(&ticketed_ingress_id);
        }
        true
    }

    /// Resets test instrumentation for frontier basis resolutions.
    #[cfg(any(test, feature = "host_test"))]
    pub fn reset_frontier_basis_resolution_count_for_test(&self) {
        self.frontier_basis_resolution_count.reset();
    }

    /// Returns the number of frontier basis resolutions since the last
    /// instrumentation reset. Each one hashes the whole reachable state.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn frontier_basis_resolution_count_for_test(&self) -> usize {
        self.frontier_basis_resolution_count.get()
    }

    /// Resets test instrumentation for full receipt-correlation scans.
    #[cfg(any(test, feature = "host_test"))]
    pub fn reset_receipt_correlation_full_scan_count_for_test(&self) {
        self.receipt_correlation_full_scan_count.set(0);
    }

    /// Returns the number of full receipt-correlation scans since the last
    /// instrumentation reset.
    #[cfg(any(test, feature = "host_test"))]
    #[must_use]
    pub fn receipt_correlation_full_scan_count_for_test(&self) -> usize {
        self.receipt_correlation_full_scan_count.get()
    }

    /// Returns the number of scheduler-owned receipt correlations.
    #[must_use]
    pub fn receipt_correlation_count(&self) -> usize {
        self.receipt_correlations_by_ticketed_ingress.len()
    }

    /// App-facing submission helper.
    ///
    /// This records witnessed ingress history only. It does not enter runtime
    /// ingress, tick, dispatch handlers, or mutate application state.
    pub fn submit_app_intent(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IntentSubmissionHandle, RuntimeError> {
        self.submit_intent(envelope).map(Into::into)
    }

    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub(crate) fn submit_contract_inverse_intent(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IntentSubmissionHandle, RuntimeError> {
        self.submit_intent_inner(envelope, true).map(Into::into)
    }

    /// Returns scheduler fault evidence by fault id.
    #[must_use]
    pub fn scheduler_fault(&self, fault_id: &SchedulerFaultId) -> Option<&SchedulerFaultRecord> {
        self.scheduler_faults.get(fault_id)
    }

    /// Returns active scheduler fault evidence for a writer head.
    #[must_use]
    pub fn scheduler_fault_for_head(
        &self,
        head_key: &WriterHeadKey,
    ) -> Option<&SchedulerFaultRecord> {
        self.faulted_heads
            .get(head_key)
            .and_then(|fault_id| self.scheduler_faults.get(fault_id))
    }

    /// Returns the active runtime-wide scheduler fault, if one exists.
    #[must_use]
    pub fn scheduler_runtime_fault(&self) -> Option<&SchedulerFaultRecord> {
        self.runtime_fault
            .as_ref()
            .and_then(|fault_id| self.scheduler_faults.get(fault_id))
    }

    /// Iterates scheduler fault evidence in deterministic fault-id order.
    pub fn scheduler_faults(&self) -> impl Iterator<Item = &SchedulerFaultRecord> {
        self.scheduler_faults.values()
    }

    /// Returns the number of scheduler fault evidence records.
    #[must_use]
    pub fn scheduler_fault_count(&self) -> usize {
        self.scheduler_faults.len()
    }

    /// Returns `true` when a writer head is actively fault-quarantined.
    #[must_use]
    pub fn is_head_faulted(&self, head_key: &WriterHeadKey) -> bool {
        self.faulted_heads.contains_key(head_key)
    }

    /// Returns `true` when the runtime is globally faulted.
    #[must_use]
    pub fn is_runtime_faulted(&self) -> bool {
        self.runtime_fault.is_some()
    }

    /// Resolves active scheduler fault quarantine through trusted runtime authority.
    ///
    /// Generic head eligibility changes do not clear fault quarantine. Recovery
    /// must cite the fault being resolved and pass through this runtime-owner
    /// boundary.
    ///
    /// # Errors
    ///
    /// Returns an error when the fault id is unknown or already resolved.
    pub fn resolve_scheduler_fault(
        &mut self,
        _authority: &SchedulerFaultRecoveryAuthority,
        fault_id: SchedulerFaultId,
        recovery_id: Hash,
    ) -> Result<(), RuntimeError> {
        let record = self
            .scheduler_faults
            .get_mut(&fault_id)
            .ok_or(RuntimeError::UnknownSchedulerFault(fault_id))?;
        if !matches!(record.status, SchedulerFaultStatus::Active) {
            return Err(RuntimeError::SchedulerFaultAlreadyResolved(fault_id));
        }

        match record.scope {
            SchedulerFaultScope::Head(head_key) => {
                if self.faulted_heads.get(&head_key) == Some(&fault_id) {
                    self.faulted_heads.remove(&head_key);
                }
            }
            SchedulerFaultScope::Runtime => {
                if self.runtime_fault == Some(fault_id) {
                    self.runtime_fault = None;
                }
            }
        }
        record.status = SchedulerFaultStatus::Resolved { recovery_id };
        self.refresh_runnable();
        Ok(())
    }

    /// Observes the current scheduler-owned outcome posture for a submission.
    ///
    /// This is a zero-write polling surface. It does not tick, dispatch
    /// handlers, or subscribe to streams.
    #[must_use]
    pub fn observe_intent_outcome(&self, submission_id: &Hash) -> IntentOutcomeObservation {
        let Some(submission) = self.witnessed_submissions.get(submission_id) else {
            return IntentOutcomeObservation::UnknownSubmission {
                submission_id: *submission_id,
            };
        };
        if let Some(correlation) = self.receipt_correlation_for_submission(submission_id) {
            return IntentOutcomeObservation::Decided {
                correlation: Box::new(correlation.clone()),
                decision: self.intent_outcome_decision(correlation),
            };
        }
        IntentOutcomeObservation::Pending {
            submission_id: *submission_id,
            submission_generation: submission.submission_generation,
            ticketed_ingress_id: self
                .ticketed_runtime_ingress_by_submission
                .get(submission_id)
                .copied(),
        }
    }

    /// App-facing read-only outcome observation.
    ///
    /// This wraps the internal scheduler observation in product-facing states
    /// and uses the contract obstruction taxonomy for missing outcome evidence.
    #[must_use]
    pub fn observe_app_intent_outcome(&self, submission_id: &Hash) -> IntentOutcome {
        IntentOutcome::from_observation(self.observe_intent_outcome(submission_id))
    }

    fn intent_outcome_decision(
        &self,
        correlation: &ReceiptCorrelationRecord,
    ) -> IntentOutcomeDecision {
        let no_match = || IntentOutcomeDecision::NoMatchingReceiptEntry {
            tick_receipt_digest: correlation.tick_receipt_digest,
        };
        let Some(tick_index) = correlation.worldline_tick_after.as_u64().checked_sub(1) else {
            return no_match();
        };
        let Ok(tick_index) = usize::try_from(tick_index) else {
            return no_match();
        };
        let Some(frontier) = self.worldlines.get(&correlation.head_key.worldline_id) else {
            return no_match();
        };
        let Some((_snapshot, receipt, _patch)) = frontier.state().tick_history().get(tick_index)
        else {
            return no_match();
        };
        if receipt.digest() != correlation.tick_receipt_digest {
            return no_match();
        }

        if let Some(attribution) = receipt.attribution() {
            return attributed_outcome_decision(receipt, attribution, correlation)
                .unwrap_or_else(no_match);
        }

        // Legacy receipts (no attribution section) name a plain submission's
        // entries by request-node scope and an Action's only by position.
        let ingress_node = NodeId(correlation.ingress_id);
        let mut candidates = receipt
            .entries()
            .iter()
            .enumerate()
            .filter(|(_idx, entry)| entry.scope.local_id == ingress_node);
        let positional_candidate = || {
            let current_basis = receipt_correlation_current_basis(correlation);
            let ticketed_ingress_ids = self
                .receipt_correlations_by_current_basis
                .get(&current_basis)?;
            let mut same_tick = ticketed_ingress_ids
                .iter()
                .filter_map(|ticketed_ingress_id| {
                    self.receipt_correlations_by_ticketed_ingress
                        .get(ticketed_ingress_id)
                })
                .collect::<Vec<_>>();
            same_tick.sort_by_key(|candidate| candidate.ingress_id);
            if same_tick.len() != receipt.entries().len()
                || same_tick
                    .windows(2)
                    .any(|pair| pair[0].ingress_id >= pair[1].ingress_id)
            {
                return None;
            }
            let index = same_tick.iter().position(|candidate| {
                candidate.ticketed_ingress_id == correlation.ticketed_ingress_id
            })?;
            receipt.entries().get(index).map(|entry| (index, entry))
        };
        #[cfg(feature = "trusted_runtime")]
        let is_echo_operation_action = self
            .witnessed_submission_envelopes
            .get(&correlation.submission_id)
            .is_some_and(|envelope| {
                crate::echo_operation::echo_operation_action_invocation_bytes_v1(envelope).is_some()
            });
        #[cfg(not(feature = "trusted_runtime"))]
        let is_echo_operation_action = false;
        let candidate = if let Some(provider) = correlation
            .contract
            .as_ref()
            .and_then(crate::InstalledInvocationEvidence::provider_v1)
        {
            let mut provider_candidates = candidates
                .by_ref()
                .filter(|(_idx, entry)| entry.rule_id == *provider.rule_id());
            let Some(candidate) = provider_candidates.next() else {
                return no_match();
            };
            if provider_candidates.next().is_some() {
                return no_match();
            }
            candidate
        } else if is_echo_operation_action {
            let Some(candidate) = positional_candidate() else {
                return no_match();
            };
            candidate
        } else if let Some(candidate) = candidates.next() {
            if candidates.next().is_some() {
                return no_match();
            }
            candidate
        } else {
            return no_match();
        };
        let (idx, entry) = candidate;
        let Ok(receipt_entry_index) = u32::try_from(idx) else {
            return no_match();
        };
        match entry.disposition {
            TickReceiptDisposition::Applied => IntentOutcomeDecision::Applied {
                receipt_entry_index,
                rule_id: entry.rule_id,
            },
            TickReceiptDisposition::Rejected(reason) => IntentOutcomeDecision::Rejected {
                receipt_entry_index,
                rule_id: entry.rule_id,
                reason,
                blocked_by: receipt.blocked_by(idx).to_vec(),
            },
        }
    }

    /// Returns the current correlation tick. A pass that records neither a
    /// commit nor an attempt leaves it where it was.
    #[must_use]
    pub fn global_tick(&self) -> GlobalTick {
        self.global_tick
    }

    pub(crate) fn advance_global_tick(&mut self) -> Result<GlobalTick, RuntimeError> {
        self.global_tick = self
            .global_tick
            .checked_increment()
            .ok_or(RuntimeError::GlobalTickOverflow)?;
        Ok(self.global_tick)
    }

    /// Returns the live strand registry.
    #[must_use]
    pub fn strands(&self) -> &StrandRegistry {
        &self.strands
    }

    pub(crate) fn frontier_mut(
        &mut self,
        worldline_id: &WorldlineId,
    ) -> Result<&mut WorldlineFrontier, RuntimeError> {
        self.worldlines
            .frontier_mut(worldline_id)
            .ok_or(RuntimeError::UnknownWorldline(*worldline_id))
    }

    #[cfg(test)]
    pub(crate) fn strands_mut_for_tests(&mut self) -> &mut StrandRegistry {
        &mut self.strands
    }

    /// Registers a worldline frontier with the runtime.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::DuplicateWorldline`] if the worldline already exists.
    pub fn register_worldline(
        &mut self,
        worldline_id: WorldlineId,
        state: WorldlineState,
    ) -> Result<(), RuntimeError> {
        self.worldlines
            .register(worldline_id, state)
            .map_err(|_| RuntimeError::DuplicateWorldline(worldline_id))
    }

    /// Registers a strand whose worldlines and heads are already live in the runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the strand references missing worldlines/heads or
    /// violates strand-registry invariants.
    pub fn register_strand(&mut self, strand: Strand) -> Result<(), RuntimeError> {
        if !self
            .worldlines
            .contains(&strand.fork_basis_ref.source_lane_id)
        {
            return Err(RuntimeError::UnknownWorldline(
                strand.fork_basis_ref.source_lane_id,
            ));
        }
        if !self.worldlines.contains(&strand.child_worldline_id) {
            return Err(RuntimeError::UnknownWorldline(strand.child_worldline_id));
        }
        for head_key in &strand.writer_heads {
            if self.heads.get(head_key).is_none() {
                return Err(RuntimeError::UnknownHead(*head_key));
            }
        }
        self.strands.insert(strand).map_err(RuntimeError::Strand)
    }

    /// Forks a new strand from one precise source-lane coordinate.
    ///
    /// This copies provenance history, materializes the child frontier at the
    /// requested fork basis, registers the child worldline and writer heads,
    /// then inserts the strand relation object.
    ///
    /// On failure, both runtime and provenance are restored to their pre-fork
    /// state so forking does not leave partial truth behind.
    ///
    /// # Errors
    ///
    /// Returns an error if the source lane is missing, provenance cannot fork
    /// or replay the child history, writer-head registration fails, or strand
    /// invariants are violated.
    pub fn fork_strand(
        &mut self,
        provenance: &mut ProvenanceService,
        request: ForkStrandRequest,
    ) -> Result<ForkStrandReceipt, RuntimeError> {
        let runtime_before = self.clone();
        let provenance_before = provenance.clone();

        let outcome =
            (|| {
                let source_state = self
                    .worldlines
                    .get(&request.source_lane_id)
                    .ok_or(RuntimeError::UnknownWorldline(request.source_lane_id))?
                    .state()
                    .clone();
                let historical_source_state = provenance.replay_worldline_state_at(
                    request.source_lane_id,
                    &source_state,
                    request.fork_tick,
                )?;

                provenance.fork(
                    request.source_lane_id,
                    request.fork_tick,
                    request.child_worldline_id,
                )?;
                // The child's causal past is exactly its copied prefix; its
                // decided submissions are those that prefix attributes.
                let mut inherited = InheritedPrefix::default();
                for tick in 0..provenance.len(request.child_worldline_id)? {
                    let entry = provenance
                        .entry(request.child_worldline_id, WorldlineTick::from_raw(tick))?;
                    if let Some(attribution) = entry
                        .tick_receipt
                        .as_ref()
                        .and_then(crate::TickReceipt::attribution)
                    {
                        inherited
                            .attributed
                            .extend(attribution.iter().map(|record| record.submission_id));
                    } else {
                        inherited.unattributed_ticks = true;
                    }
                }
                self.inherited_prefixes
                    .insert(request.child_worldline_id, inherited);

                let child_target_tick = request.fork_tick.checked_increment().ok_or(
                    RuntimeError::FrontierTickOverflow(request.child_worldline_id),
                )?;
                let child_state = provenance.replay_worldline_state_at(
                    request.child_worldline_id,
                    &historical_source_state,
                    child_target_tick,
                )?;

                let source_entry = provenance.entry(request.source_lane_id, request.fork_tick)?;
                let fork_basis_ref = ForkBasisRef {
                    source_lane_id: request.source_lane_id,
                    fork_tick: request.fork_tick,
                    commit_hash: source_entry.expected.commit_hash,
                    boundary_hash: source_entry.expected.state_root,
                    provenance_ref: source_entry.as_ref(),
                };
                let writer_heads = request
                    .writer_heads
                    .iter()
                    .map(|head| *head.key())
                    .collect::<Vec<_>>();
                let retention_posture = request.retention_posture;
                let strand = Strand::new(
                    request.strand_id,
                    fork_basis_ref,
                    request.child_worldline_id,
                    writer_heads.clone(),
                    Vec::new(),
                    retention_posture,
                )?;

                self.register_worldline(request.child_worldline_id, child_state)?;
                for head in request.writer_heads {
                    self.register_writer_head(head)?;
                }
                self.register_strand(strand)?;

                Ok(ForkStrandReceipt {
                    strand_id: request.strand_id,
                    fork_basis_ref,
                    child_worldline_id: request.child_worldline_id,
                    writer_heads,
                    retention_posture,
                })
            })();

        match outcome {
            Ok(receipt) => Ok(receipt),
            Err(err) => {
                *self = runtime_before;
                *provenance = provenance_before;
                Err(err)
            }
        }
    }

    /// Adds a validated support pin between two live strands.
    ///
    /// # Errors
    ///
    /// Returns an error if the pin would violate strand invariants or if the
    /// pinned coordinate is not available in provenance.
    pub fn pin_support(
        &mut self,
        provenance: &ProvenanceService,
        strand_id: StrandId,
        support_strand_id: StrandId,
        pinned_tick: WorldlineTick,
    ) -> Result<SupportPin, RuntimeError> {
        self.strands
            .pin_support(provenance, strand_id, support_strand_id, pinned_tick)
            .map_err(RuntimeError::Strand)
    }

    /// Removes one support pin from a live strand.
    ///
    /// # Errors
    ///
    /// Returns an error if the owner strand or support target is not found.
    pub fn unpin_support(
        &mut self,
        strand_id: StrandId,
        support_strand_id: StrandId,
    ) -> Result<SupportPin, RuntimeError> {
        self.strands
            .unpin_support(strand_id, support_strand_id)
            .map_err(RuntimeError::Strand)
    }

    /// Registers a writer head and its routing metadata with the runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the worldline is missing, if the head key already
    /// exists, if a default writer already exists for the worldline, or if a
    /// public inbox address is reused within the worldline.
    pub fn register_writer_head(&mut self, head: WriterHead) -> Result<(), RuntimeError> {
        let key = *head.key();
        if !self.worldlines.contains(&key.worldline_id) {
            return Err(RuntimeError::UnknownWorldline(key.worldline_id));
        }
        if self.heads.get(&key).is_some() {
            return Err(RuntimeError::DuplicateHead(key));
        }
        if head.is_default_writer() && self.default_writers.contains_key(&key.worldline_id) {
            return Err(RuntimeError::DuplicateDefaultWriter(key.worldline_id));
        }
        if let Some(inbox) = head.public_inbox() {
            if self
                .public_inboxes
                .get(&key.worldline_id)
                .is_some_and(|routes| routes.contains_key(inbox))
            {
                return Err(RuntimeError::DuplicateInboxAddress {
                    worldline_id: key.worldline_id,
                    inbox: inbox.clone(),
                });
            }
        }

        if head.is_default_writer() {
            self.default_writers.insert(key.worldline_id, key);
        }
        if let Some(inbox) = head.public_inbox().cloned() {
            self.public_inboxes
                .entry(key.worldline_id)
                .or_default()
                .insert(inbox, key);
        }
        self.heads.insert(head);
        self.refresh_runnable();
        Ok(())
    }

    /// Sets declarative scheduler eligibility for a specific head.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::UnknownHead`] if the head is not registered.
    pub fn set_head_eligibility(
        &mut self,
        key: WriterHeadKey,
        eligibility: HeadEligibility,
    ) -> Result<(), RuntimeError> {
        self.heads
            .get_mut(&key)
            .ok_or(RuntimeError::UnknownHead(key))?
            .set_eligibility(eligibility);
        self.refresh_runnable();
        Ok(())
    }

    /// Imports witnessed submission records as replayed ingress history.
    ///
    /// This restores Echo's semantic submission ledger only. It does not enter
    /// envelopes into head inboxes, stage ticketed runtime ingress, advance
    /// ticks, dispatch handlers, or execute contracts.
    ///
    /// # Errors
    ///
    /// Returns an error when a replay record names an unknown writer head, its
    /// submission id does not match the canonical head/ingress-derived identity,
    /// it conflicts with already-replayed submission material, or the replayed
    /// generation conflicts with existing replay posture.
    pub fn replay_witnessed_submissions<I>(&mut self, records: I) -> Result<(), RuntimeError>
    where
        I: IntoIterator<Item = IntentSubmissionRecord>,
    {
        let mut records = records.into_iter().collect::<Vec<_>>();
        records.sort_by_key(|record| (record.submission_generation, record.submission_id));
        let mut staged_submission_by_target = BTreeMap::new();
        let mut staged_witnessed_submissions = BTreeMap::new();
        let existing_generation_by_submission = self
            .witnessed_submissions
            .values()
            .map(|record| (record.submission_generation, record.submission_id))
            .collect::<BTreeMap<_, _>>();
        let mut staged_generation_by_submission = BTreeMap::new();
        let mut next_submission_generation = self.next_submission_generation;

        for record in records {
            if self.heads.get(&record.head_key).is_none() {
                return Err(RuntimeError::UnknownHead(record.head_key));
            }
            let expected_submission_id =
                derive_intent_submission_id(record.head_key, record.ingress_id);
            if record.submission_id != expected_submission_id {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission_id,
                ));
            }
            if self
                .witnessed_submissions
                .get(&record.submission_id)
                .is_some_and(|existing| existing != &record)
                || staged_witnessed_submissions
                    .get(&record.submission_id)
                    .is_some_and(|existing| existing != &record)
            {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission_id,
                ));
            }
            if self
                .submission_by_target
                .get(&(record.head_key, record.ingress_id))
                .is_some_and(|submission_id| *submission_id != record.submission_id)
                || staged_submission_by_target
                    .get(&(record.head_key, record.ingress_id))
                    .is_some_and(|submission_id| *submission_id != record.submission_id)
            {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission_id,
                ));
            }
            if record.submission_generation == IngressSubmissionGeneration::ZERO
                || existing_generation_by_submission
                    .get(&record.submission_generation)
                    .is_some_and(|submission_id| *submission_id != record.submission_id)
                || staged_generation_by_submission
                    .get(&record.submission_generation)
                    .is_some_and(|submission_id| *submission_id != record.submission_id)
            {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission_id,
                ));
            }
            if record.submission_generation > next_submission_generation {
                next_submission_generation = record.submission_generation;
            }
            staged_submission_by_target
                .insert((record.head_key, record.ingress_id), record.submission_id);
            staged_generation_by_submission
                .insert(record.submission_generation, record.submission_id);
            staged_witnessed_submissions.insert(record.submission_id, record);
        }

        self.next_submission_generation = next_submission_generation;
        self.submission_by_target
            .extend(staged_submission_by_target);
        self.pending_witnessed_submission_ids.extend(
            staged_witnessed_submissions
                .keys()
                .filter(|submission_id| {
                    !self
                        .receipt_correlation_by_submission
                        .contains_key(*submission_id)
                })
                .copied(),
        );
        self.submissions_without_envelope.extend(
            staged_witnessed_submissions
                .values()
                .filter(|record| {
                    !self
                        .witnessed_submission_envelopes
                        .contains_key(&record.submission_id)
                })
                .map(|record| (record.head_key.worldline_id, record.submission_id)),
        );
        self.witnessed_submissions
            .extend(staged_witnessed_submissions);
        Ok(())
    }

    /// Restores persisted witnessed submission records and canonical envelopes.
    ///
    /// This restores semantic ingress history and host-retained envelope
    /// material only. It does not enter the envelopes into head inboxes, stage
    /// ticketed runtime ingress, advance ticks, dispatch handlers, or execute
    /// contracts.
    ///
    /// # Errors
    ///
    /// Returns an error when any snapshot record does not match its canonical
    /// envelope, targets an unknown head, violates the target inbox policy, or
    /// conflicts with existing witnessed submission history.
    pub fn restore_witnessed_submission_persistence(
        &mut self,
        snapshot: WitnessedSubmissionPersistenceSnapshot,
    ) -> Result<(), RuntimeError> {
        let records = snapshot.into_records();
        let mut staged_envelopes = BTreeMap::new();
        let mut staged_occurrences = BTreeMap::new();

        for record in &records {
            if record.envelope.ingress_id() != record.submission.ingress_id {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission.submission_id,
                ));
            }
            let head_key = self.resolve_target(record.envelope.target())?;
            if head_key != record.submission.head_key {
                return Err(RuntimeError::IntentSubmissionReplayMismatch(
                    record.submission.submission_id,
                ));
            }
            let head = self
                .heads
                .get(&head_key)
                .ok_or(RuntimeError::UnknownHead(head_key))?;
            if !head.inbox().would_accept(&record.envelope) {
                return Err(RuntimeError::RejectedByPolicy(head_key));
            }
            // The applied digest is not part of the ingress id, so the same
            // submission id can arrive with different occurrence material.
            // Retained material for a submission is immutable.
            if let Some(retained) = self
                .witnessed_submission_envelopes
                .get(&record.submission.submission_id)
                .or_else(|| staged_envelopes.get(&record.submission.submission_id))
            {
                if retained != &record.envelope {
                    return Err(
                        match retained
                            .occurrence()
                            .or_else(|| record.envelope.occurrence())
                        {
                            Some(occurrence) => RuntimeError::OccurrenceConflict {
                                worldline_id: head_key.worldline_id,
                                occurrence_key_digest: occurrence.occurrence_key_digest(),
                                existing_submission_id: record.submission.submission_id,
                            },
                            None => RuntimeError::IntentSubmissionReplayMismatch(
                                record.submission.submission_id,
                            ),
                        },
                    );
                }
            }
            if let Some(occurrence) = record.envelope.occurrence() {
                let key = (head_key.worldline_id, occurrence.occurrence_key_digest());
                let bound = self
                    .occurrence_bindings
                    .get(&key)
                    .or_else(|| staged_occurrences.get(&key))
                    .copied();
                if let Some(existing_submission_id) = bound {
                    if existing_submission_id != record.submission.submission_id {
                        return Err(RuntimeError::OccurrenceConflict {
                            worldline_id: head_key.worldline_id,
                            occurrence_key_digest: occurrence.occurrence_key_digest(),
                            existing_submission_id,
                        });
                    }
                }
                staged_occurrences.insert(key, record.submission.submission_id);
            }
            staged_envelopes.insert(record.submission.submission_id, record.envelope.clone());
        }

        self.replay_witnessed_submissions(records.into_iter().map(|record| record.submission))?;
        for submission_id in staged_envelopes.keys() {
            if let Some(record) = self.witnessed_submissions.get(submission_id) {
                self.submissions_without_envelope
                    .remove(&(record.head_key.worldline_id, *submission_id));
            }
        }
        self.witnessed_submission_envelopes.extend(staged_envelopes);
        self.occurrence_bindings.extend(staged_occurrences);
        Ok(())
    }

    /// Rehydrates committed runtime state and receipt indexes from causal history.
    ///
    /// Replay applies retained provenance patches to the registered deterministic
    /// worldline bases. It never runs the scheduler, engine, or contract handlers.
    /// The operation is atomic: any mismatch leaves this runtime unchanged.
    /// Witnessed submissions must be restored before their receipt correlations.
    ///
    /// # Errors
    ///
    /// Returns an error when retained provenance does not match the registered
    /// worldline bases, a receipt does not match replayed tick evidence, or a
    /// correlation disagrees with witnessed submission identity.
    pub fn restore_causal_runtime_history(
        &mut self,
        provenance: &ProvenanceService,
        entries: &[ProvenanceEntry],
        correlations: &[ReceiptCorrelationPersistenceRecord],
    ) -> Result<(), RuntimeError> {
        let mut restored = self.clone();
        let mut touched_worldlines = BTreeSet::new();
        let mut recovered_global_tick = restored.global_tick;

        for entry in entries {
            let stored = provenance.entry(entry.worldline_id, entry.worldline_tick)?;
            if stored != *entry {
                return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                    entry.expected.commit_hash,
                ));
            }
            touched_worldlines.insert(entry.worldline_id);
            recovered_global_tick = recovered_global_tick.max(entry.commit_global_tick);
        }

        for worldline_id in touched_worldlines.iter().copied() {
            let base_state = restored
                .worldlines
                .get(&worldline_id)
                .ok_or(RuntimeError::UnknownWorldline(worldline_id))?
                .state()
                .clone();
            let state = provenance.replay_worldline_state(worldline_id, &base_state)?;
            let frontier_tick = WorldlineTick::from_raw(provenance.len(worldline_id)?);
            restored
                .worldlines
                .replace_frontier(WorldlineFrontier::at_tick(
                    worldline_id,
                    state,
                    frontier_tick,
                ));
        }
        restored.global_tick = recovered_global_tick;

        for worldline_id in &touched_worldlines {
            let basis_len = provenance.len(*worldline_id)?;
            let mut attributed_submissions = BTreeSet::new();
            for tick in 0..basis_len {
                let entry = provenance.entry(*worldline_id, WorldlineTick::from_raw(tick))?;
                if let Some(attribution) = entry
                    .tick_receipt
                    .as_ref()
                    .and_then(crate::TickReceipt::attribution)
                {
                    attributed_submissions
                        .extend(attribution.iter().map(|record| record.submission_id));
                }
            }
            restored.admission_coverage_pending.insert(
                *worldline_id,
                AdmissionCoverageRequirement {
                    basis_tick: WorldlineTick::from_raw(basis_len),
                    attributed_submissions,
                },
            );
        }

        for persisted in correlations {
            restored.restore_receipt_correlation(persisted)?;
        }
        restored.refresh_runnable();
        *self = restored;
        Ok(())
    }

    fn restore_receipt_correlation(
        &mut self,
        persisted: &ReceiptCorrelationPersistenceRecord,
    ) -> Result<(), RuntimeError> {
        let submission = self
            .witnessed_submissions
            .get(&persisted.submission_id)
            .cloned()
            .ok_or(RuntimeError::UnknownIntentSubmission(
                persisted.submission_id,
            ))?;
        if submission.head_key != persisted.head_key {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ));
        }
        let envelope = self
            .witnessed_submission_envelopes
            .get(&persisted.submission_id)
            .ok_or(RuntimeError::WitnessedSubmissionEnvelopeUnavailable(
                persisted.submission_id,
            ))?;
        if envelope.ingress_id() != submission.ingress_id {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ));
        }
        if persisted.causal_parent_receipts != envelope.canonical_causal_parent_receipt_refs() {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.causal_receipt_ref.identity_digest(),
            ));
        }
        let tick_index = persisted
            .worldline_tick_after
            .as_u64()
            .checked_sub(1)
            .and_then(|tick| usize::try_from(tick).ok())
            .ok_or(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ))?;
        let frontier = self
            .worldlines
            .get(&persisted.head_key.worldline_id)
            .ok_or(RuntimeError::UnknownWorldline(
                persisted.head_key.worldline_id,
            ))?;
        let Some((snapshot, receipt, _patch)) = frontier.state().tick_history().get(tick_index)
        else {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ));
        };
        if receipt.digest() != persisted.tick_receipt_digest
            || snapshot.hash != persisted.commit_hash
        {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ));
        }
        // An attributed tick names the submissions it decided, including ones
        // no rule matched (#873). A legacy tick can only be checked by the
        // request-node scope of its entries.
        let ingress_node = NodeId(submission.ingress_id);
        let attributed_elsewhere = receipt.attribution().map(|attribution| {
            attribution
                .binary_search_by_key(&persisted.submission_id, |record| record.submission_id)
                .is_err()
        });
        let legacy_unscoped = attributed_elsewhere.is_none()
            && !receipt.entries().is_empty()
            && !receipt
                .entries()
                .iter()
                .any(|entry| entry.scope.local_id == ingress_node)
            && crate::echo_operation::echo_operation_action_invocation_bytes_v1(envelope).is_none();
        if attributed_elsewhere == Some(true) || legacy_unscoped {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.causal_receipt_ref.identity_digest(),
            ));
        }
        let expected_receipt_ref = CausalTickReceiptRef {
            worldline_id: persisted.head_key.worldline_id,
            worldline_tick_after: persisted.worldline_tick_after,
            commit_global_tick: persisted.commit_global_tick,
            commit_hash: persisted.commit_hash,
            submission_id: persisted.submission_id,
            ticket_digest: persisted.ticket_digest,
            receipt_content_digest: persisted.tick_receipt_digest,
        };
        if persisted.causal_receipt_ref != expected_receipt_ref {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.causal_receipt_ref.identity_digest(),
            ));
        }

        let ticketed_ingress_id = derive_ticketed_runtime_ingress_id(
            persisted.submission_id,
            persisted.ticket_digest,
            submission.ingress_id,
            persisted.head_key,
        );
        let ticketed = TicketedRuntimeIngressRecord {
            ticketed_ingress_id,
            submission_id: persisted.submission_id,
            ticket_digest: persisted.ticket_digest,
            ingress_id: submission.ingress_id,
            head_key: persisted.head_key,
            contract: persisted.contract.clone(),
        };
        let correlation = ReceiptCorrelationRecord {
            ticketed_ingress_id,
            submission_id: persisted.submission_id,
            ticket_digest: persisted.ticket_digest,
            causal_receipt_ref: persisted.causal_receipt_ref,
            ingress_id: submission.ingress_id,
            head_key: persisted.head_key,
            contract: persisted.contract.clone(),
            commit_global_tick: persisted.commit_global_tick,
            worldline_tick_after: persisted.worldline_tick_after,
            tick_receipt_digest: persisted.tick_receipt_digest,
            commit_hash: persisted.commit_hash,
            causal_parent_receipts: persisted.causal_parent_receipts.clone(),
        };
        let correlation_already_present = self
            .receipt_correlations_by_ticketed_ingress
            .contains_key(&ticketed_ingress_id);
        let current_basis = receipt_correlation_current_basis(&correlation);
        if self
            .ticketed_runtime_ingress
            .get(&ticketed_ingress_id)
            .is_some_and(|existing| existing != &ticketed)
            || self
                .ticketed_runtime_ingress_by_submission
                .get(&persisted.submission_id)
                .is_some_and(|existing| *existing != ticketed_ingress_id)
            || self
                .ticketed_runtime_ingress_by_target
                .get(&(persisted.head_key, submission.ingress_id))
                .is_some_and(|existing| *existing != ticketed_ingress_id)
            || self
                .receipt_correlations_by_ticketed_ingress
                .get(&ticketed_ingress_id)
                .is_some_and(|existing| existing != &correlation)
            || self
                .receipt_correlation_by_submission
                .get(&persisted.submission_id)
                .is_some_and(|existing| *existing != ticketed_ingress_id)
            || self
                .receipt_correlation_by_ticket
                .get(&persisted.ticket_digest)
                .is_some_and(|existing| *existing != ticketed_ingress_id)
            || self
                .receipt_correlation_by_receipt_ref
                .get(&persisted.causal_receipt_ref)
                .is_some_and(|existing| {
                    *existing != ticketed_ingress_id || !correlation_already_present
                })
            || self
                .receipt_correlations_by_current_basis
                .get(&current_basis)
                .is_some_and(|existing| {
                    existing.contains(&ticketed_ingress_id) && !correlation_already_present
                })
        {
            return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                persisted.tick_receipt_digest,
            ));
        }
        self.ticketed_runtime_ingress
            .insert(ticketed_ingress_id, ticketed);
        self.ticketed_runtime_ingress_by_submission
            .insert(persisted.submission_id, ticketed_ingress_id);
        self.ticketed_runtime_ingress_by_target.insert(
            (persisted.head_key, submission.ingress_id),
            ticketed_ingress_id,
        );
        self.receipt_correlations_by_ticketed_ingress
            .insert(ticketed_ingress_id, correlation);
        self.receipt_correlation_by_submission
            .insert(persisted.submission_id, ticketed_ingress_id);
        self.receipt_correlation_by_ticket
            .insert(persisted.ticket_digest, ticketed_ingress_id);
        self.receipt_correlation_by_receipt_ref
            .insert(persisted.causal_receipt_ref, ticketed_ingress_id);
        self.receipt_correlations_by_current_basis
            .entry(current_basis)
            .or_default()
            .insert(ticketed_ingress_id);
        self.pending_witnessed_submission_ids
            .remove(&persisted.submission_id);
        self.worldlines
            .frontier_mut(&persisted.head_key.worldline_id)
            .ok_or(RuntimeError::UnknownWorldline(
                persisted.head_key.worldline_id,
            ))?
            .state_mut()
            .record_committed_ingress(persisted.head_key, [submission.ingress_id]);
        Ok(())
    }

    /// Records an accepted intent submission without entering runtime ingress.
    ///
    /// This is witnessed Echo ingress history only. It does not store the
    /// envelope in a head inbox, does not advance ticks, and does not dispatch
    /// handlers. A later ticketed runtime ingress step must stage the envelope
    /// before scheduler-owned execution can consider it.
    ///
    /// # Errors
    ///
    /// Returns an error if the routing target does not resolve or if the target
    /// head would reject the envelope under its inbox policy.
    pub fn submit_intent(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IntentSubmissionDisposition, RuntimeError> {
        self.submit_intent_inner(envelope, false)
    }

    fn submit_intent_inner(
        &mut self,
        envelope: IngressEnvelope,
        allow_contract_inverse_target: bool,
    ) -> Result<IntentSubmissionDisposition, RuntimeError> {
        if !allow_contract_inverse_target
            && envelope
                .causal_parents()
                .iter()
                .any(|parent| matches!(parent, IngressCausalParent::ContractInverseTarget { .. }))
        {
            return Err(RuntimeError::ContractInverseTargetRequiresContractAdmission);
        }
        let ingress_id = envelope.ingress_id();
        let retained_envelope = envelope.clone();
        let head_key = self.resolve_target(envelope.target())?;
        self.check_admission_coverage(head_key.worldline_id)?;
        if let Some(record) = self.original_identity_submission(head_key, &envelope)? {
            return Ok(IntentSubmissionDisposition::Duplicate {
                ingress_id: record.ingress_id,
                head_key,
                submission_id: record.submission_id,
                submission_generation: record.submission_generation,
            });
        }
        self.check_occurrence_binding(head_key, &envelope)?;
        self.refuse_retained_alias(head_key, &envelope)?;
        if let Some(inherited) = self.inherited_occurrence(head_key, &envelope)? {
            return Ok(
                IntentSubmissionDisposition::AlreadyPresentInInheritedHistory {
                    ingress_id,
                    head_key,
                    inherited,
                },
            );
        }

        if self
            .worldlines
            .get(&head_key.worldline_id)
            .is_some_and(|frontier| {
                frontier
                    .state()
                    .contains_committed_ingress(&head_key, &ingress_id)
            })
        {
            let record = self.duplicate_submission_record(head_key, ingress_id);
            return Ok(IntentSubmissionDisposition::Duplicate {
                ingress_id,
                head_key,
                submission_id: record.submission_id,
                submission_generation: record.submission_generation,
            });
        }

        let head = self
            .heads
            .get(&head_key)
            .ok_or(RuntimeError::UnknownHead(head_key))?;
        if !head.inbox().would_accept(&envelope) {
            return Err(RuntimeError::RejectedByPolicy(head_key));
        }

        if let Some(record) = self
            .submission_by_target
            .get(&(head_key, ingress_id))
            .and_then(|submission_id| self.witnessed_submissions.get(submission_id))
        {
            return Ok(IntentSubmissionDisposition::Duplicate {
                ingress_id,
                head_key,
                submission_id: record.submission_id,
                submission_generation: record.submission_generation,
            });
        }

        refuse_new_original_causal_identity(head_key, &retained_envelope)?;
        let record = self.record_witnessed_submission(head_key, ingress_id)?;
        self.bind_occurrence(&record, &retained_envelope);
        self.witnessed_submission_envelopes
            .insert(record.submission_id, retained_envelope);
        Ok(IntentSubmissionDisposition::Accepted {
            ingress_id,
            head_key,
            submission_id: record.submission_id,
            submission_generation: record.submission_generation,
        })
    }

    /// Stages a witnessed submission into runtime ingress using an admission ticket.
    ///
    /// The ticket opens the runtime ingress boundary only. This method does not
    /// tick, dispatch handlers, execute contracts, correlate receipts, or
    /// observe outcomes.
    ///
    /// # Errors
    ///
    /// Returns an error when the submission is unknown, the envelope does not
    /// match the witnessed submission, the target rejects the envelope, the
    /// runtime ingress already exists through another path, or a different
    /// ticket has already staged the same submission.
    pub fn ingest_ticketed_invocation(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        submission_id: Hash,
        ticket: &OpticAdmissionTicket,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        self.ingest_ticketed_invocation_inner(submission_id, ticket.ticket_digest, envelope, None)
    }

    /// Stages one runtime-admitted executable-operation Action into the normal
    /// head inbox.
    ///
    /// The opaque admission digest is derived by the trusted runtime owner from
    /// exact installed meaning and invocation-admission evidence. No contract
    /// callback evidence is attached to this ingress category.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn ingest_echo_operation_action_v1(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        submission_id: Hash,
        admission_digest: Hash,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        self.ingest_ticketed_invocation_inner(submission_id, admission_digest, envelope, None)
    }

    fn ingest_ticketed_invocation_inner(
        &mut self,
        submission_id: Hash,
        admission_digest: Hash,
        envelope: IngressEnvelope,
        contract: Option<crate::InstalledInvocationEvidence>,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let head_key = self.resolve_target(envelope.target())?;
        // Missing restored evidence must not read as an unknown submission.
        self.check_admission_coverage(head_key.worldline_id)?;
        let Some(submission) = self.witnessed_submissions.get(&submission_id) else {
            return Err(RuntimeError::UnknownIntentSubmission(submission_id));
        };
        // A submission accepted under the original recipe is staged with its
        // retained envelope, never with a separated form whose identity
        // differs from the submission's.
        let envelope = match (
            self.witnessed_submission_envelopes.get(&submission_id),
            envelope.original_identity_form(),
        ) {
            (Some(retained), Some(original))
                if retained.ingress_id() == submission.ingress_id
                    && retained.same_request_as(&original) =>
            {
                retained.clone()
            }
            _ => envelope,
        };
        let ingress_id = envelope.ingress_id();
        if submission.ingress_id != ingress_id || submission.head_key != head_key {
            return Err(RuntimeError::TicketedIngressSubmissionMismatch(
                submission_id,
            ));
        }
        // The applied digest is not part of the ingress id, so occurrence
        // material must be checked here, before the staged-duplicate return.
        self.check_occurrence_binding(head_key, &envelope)?;

        let ticketed_ingress_id = derive_ticketed_runtime_ingress_id(
            submission_id,
            admission_digest,
            ingress_id,
            head_key,
        );
        if let Some(existing_id) = self
            .ticketed_runtime_ingress_by_submission
            .get(&submission_id)
            .copied()
        {
            let Some(record) = self.ticketed_runtime_ingress.get(&existing_id).cloned() else {
                return Err(RuntimeError::TicketedIngressAlreadyStaged(submission_id));
            };
            if existing_id == ticketed_ingress_id {
                return Ok(TicketedRuntimeIngressDisposition::Duplicate { record });
            }
            return Err(RuntimeError::TicketedIngressAlreadyStaged(submission_id));
        }

        let ingress = self.ingest(envelope)?;
        if !matches!(ingress, IngressDisposition::Accepted { .. }) {
            return Err(RuntimeError::TicketedIngressDuplicateRuntimeIngress {
                head_key,
                ingress_id,
            });
        }
        let record = TicketedRuntimeIngressRecord {
            ticketed_ingress_id,
            submission_id,
            ticket_digest: admission_digest,
            ingress_id,
            head_key,
            contract,
        };
        self.ticketed_runtime_ingress
            .insert(ticketed_ingress_id, record.clone());
        self.ticketed_runtime_ingress_by_submission
            .insert(submission_id, ticketed_ingress_id);
        self.ticketed_runtime_ingress_by_target
            .insert((head_key, ingress_id), ticketed_ingress_id);
        Ok(TicketedRuntimeIngressDisposition::Staged { record, ingress })
    }

    /// Stages a witnessed installed-contract mutation invocation into runtime ingress.
    ///
    /// This is the package boundary between lawful admission evidence and the
    /// scheduler-owned runtime path. It verifies that the canonical EINT mutation
    /// operation id is supported by an installed contract package before the work
    /// becomes runtime-visible. The method does not tick, dispatch handlers, or
    /// execute contracts.
    ///
    /// # Errors
    ///
    /// Returns an error when the envelope is not a canonical EINT local intent,
    /// no installed contract package supports its mutation operation id, or the
    /// underlying ticketed ingress boundary rejects the submission.
    #[cfg(feature = "native_rule_bootstrap")]
    pub fn ingest_installed_contract_invocation(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        engine: &Engine,
        submission_id: Hash,
        ticket: &OpticAdmissionTicket,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let op_id = installed_contract_mutation_op_id(&envelope)?;
        let contract = engine
            .installed_contract_mutation_evidence(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledContractMutation { op_id })?;

        self.ingest_ticketed_invocation_inner(
            submission_id,
            ticket.ticket_digest,
            envelope,
            Some(contract.into()),
        )
    }

    /// Stages a witnessed provider-native mutation invocation into runtime ingress.
    ///
    /// This verifies canonical EINT bytes and provider-owned installed-operation
    /// evidence before runtime visibility. It does not tick or execute work.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed EINT, unsupported provider mutations, or
    /// rejection by the shared ticketed-ingress boundary.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub fn ingest_provider_contract_invocation_v1(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        engine: &Engine,
        submission_id: Hash,
        ticket: &OpticAdmissionTicket,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let op_id = installed_contract_mutation_op_id(&envelope)?;
        let contract = engine
            .installed_provider_contract_mutation_evidence_v1(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledProviderContractMutation { op_id })?;

        self.ingest_ticketed_invocation_inner(
            submission_id,
            ticket.ticket_digest,
            envelope,
            Some(crate::InstalledInvocationEvidence::ProviderV1(contract)),
        )
    }

    /// Stages a witnessed installed-contract mutation using an admission digest
    /// derived by the trusted runtime host.
    ///
    /// This crate-private seam prevents application adapters from manufacturing
    /// Echo admission authority while preserving the installed-package evidence
    /// checks performed by the normal generated-contract path.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub(crate) fn ingest_host_admitted_installed_contract_invocation(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        engine: &Engine,
        submission_id: Hash,
        admission_digest: Hash,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let op_id = installed_contract_mutation_op_id(&envelope)?;
        let contract = engine
            .installed_contract_mutation_evidence(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledContractMutation { op_id })?;

        self.ingest_ticketed_invocation_inner(
            submission_id,
            admission_digest,
            envelope,
            Some(contract.into()),
        )
    }

    /// Stages provider-native work using trusted-host-derived admission evidence.
    #[cfg(all(feature = "native_rule_bootstrap", feature = "trusted_runtime"))]
    pub(crate) fn ingest_host_admitted_provider_contract_invocation_v1(
        &mut self,
        _authority: &TicketedRuntimeIngressAuthority,
        engine: &Engine,
        submission_id: Hash,
        admission_digest: Hash,
        envelope: IngressEnvelope,
    ) -> Result<TicketedRuntimeIngressDisposition, RuntimeError> {
        let op_id = installed_contract_mutation_op_id(&envelope)?;
        let contract = engine
            .installed_provider_contract_mutation_evidence_v1(op_id)
            .ok_or(RuntimeError::UnsupportedInstalledProviderContractMutation { op_id })?;

        self.ingest_ticketed_invocation_inner(
            submission_id,
            admission_digest,
            envelope,
            Some(crate::InstalledInvocationEvidence::ProviderV1(contract)),
        )
    }

    /// Resolves an ingress envelope to a specific writer head and stores it in that inbox.
    ///
    /// # Errors
    ///
    /// Returns an error if the routing target does not resolve or if the target
    /// head rejects the envelope under its inbox policy.
    pub fn ingest(
        &mut self,
        envelope: IngressEnvelope,
    ) -> Result<IngressDisposition, RuntimeError> {
        let ingress_id = envelope.ingress_id();
        let head_key = self.resolve_target(envelope.target())?;
        self.check_admission_coverage(head_key.worldline_id)?;
        // A resend of a request accepted under the original recipe continues
        // as that submission, with its retained envelope and identity.
        let (envelope, ingress_id) = match self.original_identity_submission(head_key, &envelope)? {
            Some(record) => (
                self.witnessed_submission_envelopes
                    .get(&record.submission_id)
                    .cloned()
                    .ok_or(RuntimeError::WitnessedSubmissionEnvelopeUnavailable(
                        record.submission_id,
                    ))?,
                record.ingress_id,
            ),
            None => (envelope, ingress_id),
        };
        let retained_envelope = envelope.clone();
        self.check_occurrence_binding(head_key, &envelope)?;
        self.refuse_retained_alias(head_key, &envelope)?;
        if let Some(inherited) = self.inherited_occurrence(head_key, &envelope)? {
            return Ok(IngressDisposition::AlreadyPresentInInheritedHistory {
                ingress_id,
                head_key,
                inherited,
            });
        }

        if self
            .worldlines
            .get(&head_key.worldline_id)
            .is_some_and(|frontier| {
                frontier
                    .state()
                    .contains_committed_ingress(&head_key, &ingress_id)
            })
        {
            let record = self.duplicate_submission_record(head_key, ingress_id);
            return Ok(IngressDisposition::Duplicate {
                ingress_id,
                head_key,
                submission_id: record.submission_id,
                submission_generation: record.submission_generation,
            });
        }

        if !self
            .submission_by_target
            .contains_key(&(head_key, ingress_id))
        {
            refuse_new_original_causal_identity(head_key, &envelope)?;
        }
        let outcome = self
            .heads
            .inbox_mut(&head_key)
            .ok_or(RuntimeError::UnknownHead(head_key))?
            .ingest(envelope);

        match outcome {
            InboxIngestResult::Accepted => {
                let record = self.record_witnessed_submission(head_key, ingress_id)?;
                self.bind_occurrence(&record, &retained_envelope);
                self.witnessed_submission_envelopes
                    .insert(record.submission_id, retained_envelope);
                Ok(IngressDisposition::Accepted {
                    ingress_id,
                    head_key,
                    submission_id: record.submission_id,
                    submission_generation: record.submission_generation,
                })
            }
            InboxIngestResult::Duplicate => {
                let record = self.duplicate_submission_record(head_key, ingress_id);
                Ok(IngressDisposition::Duplicate {
                    ingress_id,
                    head_key,
                    submission_id: record.submission_id,
                    submission_generation: record.submission_generation,
                })
            }
            InboxIngestResult::Rejected => Err(RuntimeError::RejectedByPolicy(head_key)),
        }
    }

    /// Records a trusted host's attestation that what it restored is its
    /// complete record, and releases the coverage requirements pending now
    /// that this establishes.
    ///
    /// The attestation states two facts no snapshot can prove about itself:
    /// the restored witnessed submissions are the complete acceptance log, and
    /// the restored receipt correlations are the complete decision log. A
    /// snapshot can omit an accepted request still undecided at the basis
    /// (for example an occurrence whose key would then be reusable),
    /// and a tick older than attribution cannot say what it decided; final
    /// graph state is no evidence of either. The trusted host can vouch: its
    /// WAL holds every acceptance and a recorded decision for every decided
    /// submission, and recovery refuses missing material. Correlations restore
    /// committed ingress for the submissions they name; every other witnessed
    /// submission is undecided.
    ///
    /// The attestation covers only requirements pending when it is made;
    /// history restored later needs its own. A requirement is released only
    /// when every submission its ticks attribute has retained material, and
    /// releasing it records committed ingress for those submissions, which
    /// replayed state does not carry.
    #[cfg(any(test, feature = "trusted_runtime"))]
    pub(crate) fn attest_complete_witnessed_submissions(&mut self) {
        let established = self
            .admission_coverage_pending
            .iter()
            .filter(|(_, requirement)| {
                requirement
                    .attributed_submissions
                    .iter()
                    .all(|submission_id| {
                        self.witnessed_submission_envelopes
                            .contains_key(submission_id)
                    })
            })
            .map(|(worldline_id, _)| *worldline_id)
            .collect::<Vec<_>>();
        for worldline_id in established {
            let Some(requirement) = self.admission_coverage_pending.remove(&worldline_id) else {
                continue;
            };
            let attributed = requirement
                .attributed_submissions
                .iter()
                .filter_map(|submission_id| self.witnessed_submissions.get(submission_id))
                .map(|record| (record.head_key, record.ingress_id))
                .collect::<Vec<_>>();
            for (head_key, ingress_id) in attributed {
                if let Some(frontier) = self.worldlines.frontier_mut(&head_key.worldline_id) {
                    frontier
                        .state_mut()
                        .record_committed_ingress(head_key, [ingress_id]);
                }
            }
        }
    }

    /// Worldlines whose restored history admission coverage does not yet
    /// cover, in worldline order.
    #[must_use]
    pub fn admission_coverage_unestablished(&self) -> Vec<WorldlineId> {
        self.admission_coverage_pending.keys().copied().collect()
    }

    /// Refuses admission on a worldline whose restored history is not yet
    /// covered by restored witnessed submissions.
    fn check_admission_coverage(&self, worldline_id: WorldlineId) -> Result<(), RuntimeError> {
        match self.admission_coverage_pending.get(&worldline_id) {
            Some(requirement) => Err(RuntimeError::AdmissionCoverageUnestablished {
                worldline_id,
                basis_tick: requirement.basis_tick,
            }),
            None => Ok(()),
        }
    }

    /// Finds an occurrence in the causal past a strand child inherited.
    ///
    /// Only consulted when this worldline has no binding of its own. Walks the
    /// fork ancestry: an ancestor's binding counts only when its submission
    /// was decided within the child's inherited prefix, so an occurrence
    /// pending at the fork basis, or admitted after it, is not inherited.
    /// Missing knowledge about an ancestor obstructs instead of admitting.
    fn inherited_occurrence(
        &self,
        head_key: WriterHeadKey,
        envelope: &IngressEnvelope,
    ) -> Result<Option<Box<InheritedSubmission>>, RuntimeError> {
        let Some(occurrence) = envelope.occurrence() else {
            return Ok(None);
        };
        let key = occurrence.occurrence_key_digest();
        if self
            .occurrence_bindings
            .contains_key(&(head_key.worldline_id, key))
        {
            return Ok(None);
        }
        let Some(strand) = self.strands.find_by_child_worldline(&head_key.worldline_id) else {
            return Ok(None);
        };
        let fork_basis_ref = strand.fork_basis_ref;
        // A strand registered without forking has no recorded prefix
        // evidence; an unknown causal past is not an empty one.
        let Some(inherited) = self.inherited_prefixes.get(&head_key.worldline_id) else {
            return Err(RuntimeError::AdmissionCoverageUnestablished {
                worldline_id: head_key.worldline_id,
                basis_tick: fork_basis_ref
                    .fork_tick
                    .checked_increment()
                    .unwrap_or(fork_basis_ref.fork_tick),
            });
        };
        // Every strand relation in the ancestry must be backed by recorded
        // prefix evidence (a fork, not a bare registration) before any
        // ancestor's binding is trusted or followed.
        let mut lineage = fork_basis_ref.source_lane_id;
        for _ in 0..=self.strands.len() {
            let Some(strand) = self.strands.find_by_child_worldline(&lineage) else {
                break;
            };
            if !self.inherited_prefixes.contains_key(&lineage) {
                return Err(RuntimeError::AdmissionCoverageUnestablished {
                    worldline_id: lineage,
                    basis_tick: strand
                        .fork_basis_ref
                        .fork_tick
                        .checked_increment()
                        .unwrap_or(strand.fork_basis_ref.fork_tick),
                });
            }
            lineage = strand.fork_basis_ref.source_lane_id;
        }
        let mut ancestor = Some(fork_basis_ref.source_lane_id);
        // The last tick of the current ancestor that the child inherits.
        let mut cap = fork_basis_ref.fork_tick;
        // Strands form a tree; the bound only guards against a malformed one.
        for _ in 0..=self.strands.len() {
            let Some(ancestor_id) = ancestor else {
                break;
            };
            self.check_admission_coverage(ancestor_id)?;
            match self.occurrence_bindings.get(&(ancestor_id, key)).copied() {
                Some(submission_id)
                    if inherited.proves_decided(self, submission_id, ancestor_id, cap) =>
                {
                    let same_binding = self
                        .witnessed_submissions
                        .get(&submission_id)
                        .zip(self.witnessed_submission_envelopes.get(&submission_id))
                        .filter(|(_, existing)| is_same_request(existing, envelope))
                        .map(|(record, _)| record.clone());
                    let Some(record) = same_binding else {
                        return Err(RuntimeError::OccurrenceConflict {
                            worldline_id: head_key.worldline_id,
                            occurrence_key_digest: key,
                            existing_submission_id: submission_id,
                        });
                    };
                    return Ok(Some(Box::new(InheritedSubmission {
                        submission_id,
                        origin_head_key: record.head_key,
                        submission_generation: record.submission_generation,
                        fork_basis_ref,
                        causal_receipt_ref: self
                            .receipt_correlation_for_submission(&submission_id)
                            .map(|correlation| correlation.causal_receipt_ref),
                    })));
                }
                Some(_) => {}
                None => {
                    if let Some((_, submission_id)) = self
                        .submissions_without_envelope
                        .range((ancestor_id, [0; 32])..=(ancestor_id, [0xff; 32]))
                        .next()
                    {
                        return Err(RuntimeError::OccurrenceCoverageUnavailable {
                            worldline_id: ancestor_id,
                            submission_id: *submission_id,
                        });
                    }
                }
            }
            let next = self.strands.find_by_child_worldline(&ancestor_id);
            if let Some(strand) = next {
                if strand.fork_basis_ref.fork_tick.as_u64() < cap.as_u64() {
                    cap = strand.fork_basis_ref.fork_tick;
                }
            }
            ancestor = next.map(|strand| strand.fork_basis_ref.source_lane_id);
        }
        Ok(None)
    }

    /// Finds the submission of a causal request accepted under the original
    /// identity recipe, when `envelope` is that request's separated form.
    ///
    /// Exact legacy matches take precedence over a new separated submission,
    /// so a resend does not become a second act. The retained request must
    /// state the same kind, bytes, parents, occurrence and head: the original
    /// recipe can be aliased by a plain intent, and an alias is not a match.
    /// Missing retained material obstructs instead of admitting. When both a
    /// legacy and a separated submission exist, the request is ambiguous.
    fn original_identity_submission(
        &self,
        head_key: WriterHeadKey,
        envelope: &IngressEnvelope,
    ) -> Result<Option<IntentSubmissionRecord>, RuntimeError> {
        let Some(original) = envelope.original_identity_form() else {
            return Ok(None);
        };
        let original_ingress_id = original.ingress_id();
        let committed = self
            .worldlines
            .get(&head_key.worldline_id)
            .is_some_and(|frontier| {
                frontier
                    .state()
                    .contains_committed_ingress(&head_key, &original_ingress_id)
            });
        let Some(record) = self
            .submission_by_target
            .get(&(head_key, original_ingress_id))
            .and_then(|submission_id| self.witnessed_submissions.get(submission_id))
        else {
            if committed {
                return Err(RuntimeError::OriginalIngressIdentityUnverifiable {
                    head_key,
                    original_ingress_id,
                });
            }
            return Ok(None);
        };
        let Some(retained) = self
            .witnessed_submission_envelopes
            .get(&record.submission_id)
        else {
            return Err(RuntimeError::OriginalIngressIdentityUnverifiable {
                head_key,
                original_ingress_id,
            });
        };
        if !retained.same_request_as(&original)
            || self.resolve_target(retained.target()).ok() != Some(head_key)
        {
            return Ok(None);
        }
        let separated_ingress_id = envelope.ingress_id();
        if let Some(separated_submission_id) = self
            .submission_by_target
            .get(&(head_key, separated_ingress_id))
            .copied()
            .or_else(|| {
                self.worldlines
                    .get(&head_key.worldline_id)
                    .is_some_and(|frontier| {
                        frontier
                            .state()
                            .contains_committed_ingress(&head_key, &separated_ingress_id)
                    })
                    .then(|| derive_intent_submission_id(head_key, separated_ingress_id))
            })
        {
            return Err(RuntimeError::IngressIdentityAmbiguous {
                original_submission_id: record.submission_id,
                separated_submission_id,
            });
        }
        Ok(Some(record.clone()))
    }

    /// Refuses a request whose ingress id names a retained submission that
    /// states a different request. Only the original causal recipe can alias
    /// (#885); an alias is neither a retry nor a reason to overwrite the
    /// retained request.
    fn refuse_retained_alias(
        &self,
        head_key: WriterHeadKey,
        envelope: &IngressEnvelope,
    ) -> Result<(), RuntimeError> {
        let Some(submission_id) = self
            .submission_by_target
            .get(&(head_key, envelope.ingress_id()))
            .copied()
        else {
            return Ok(());
        };
        match self.witnessed_submission_envelopes.get(&submission_id) {
            Some(retained) if !retained.same_request_as(envelope) => {
                Err(RuntimeError::IngressIdentityAlias { submission_id })
            }
            _ => Ok(()),
        }
    }

    /// Refuses when a submission on `worldline_id` lacks the envelope that
    /// would say which occurrence it admitted. An absent occurrence is an
    /// unused key only when every submission there has one.
    fn check_occurrence_coverage(&self, worldline_id: WorldlineId) -> Result<(), RuntimeError> {
        self.submissions_without_envelope
            .range((worldline_id, [0; 32])..=(worldline_id, [0xff; 32]))
            .next()
            .map_or(Ok(()), |(_, submission_id)| {
                Err(RuntimeError::OccurrenceCoverageUnavailable {
                    worldline_id,
                    submission_id: *submission_id,
                })
            })
    }

    /// Applies the occurrence binding law at admission.
    ///
    /// An envelope without an occurrence, or with an occurrence this worldline
    /// has not admitted, passes. Redelivering an admitted occurrence with the
    /// same content, applied intent and writer head also passes: its ingress
    /// id is unchanged, so the ordinary duplicate path returns the existing
    /// submission. Any other reuse of the occurrence key is a conflict.
    fn check_occurrence_binding(
        &self,
        head_key: WriterHeadKey,
        envelope: &IngressEnvelope,
    ) -> Result<(), RuntimeError> {
        let Some(occurrence) = envelope.occurrence() else {
            return Ok(());
        };
        let Some(existing_submission_id) = self
            .occurrence_bindings
            .get(&(head_key.worldline_id, occurrence.occurrence_key_digest()))
            .copied()
        else {
            return self.check_occurrence_coverage(head_key.worldline_id);
        };
        let retry = self
            .witnessed_submissions
            .get(&existing_submission_id)
            .zip(
                self.witnessed_submission_envelopes
                    .get(&existing_submission_id),
            )
            .is_some_and(|(record, existing)| {
                record.head_key == head_key && is_same_request(existing, envelope)
            });
        if retry {
            Ok(())
        } else {
            Err(RuntimeError::OccurrenceConflict {
                worldline_id: head_key.worldline_id,
                occurrence_key_digest: occurrence.occurrence_key_digest(),
                existing_submission_id,
            })
        }
    }

    fn bind_occurrence(&mut self, record: &IntentSubmissionRecord, envelope: &IngressEnvelope) {
        if let Some(occurrence) = envelope.occurrence() {
            self.occurrence_bindings.insert(
                (
                    record.head_key.worldline_id,
                    occurrence.occurrence_key_digest(),
                ),
                record.submission_id,
            );
        }
    }

    fn record_witnessed_submission(
        &mut self,
        head_key: WriterHeadKey,
        ingress_id: Hash,
    ) -> Result<IntentSubmissionRecord, RuntimeError> {
        if let Some(record) = self
            .submission_by_target
            .get(&(head_key, ingress_id))
            .and_then(|submission_id| self.witnessed_submissions.get(submission_id))
        {
            return Ok(record.clone());
        }

        let generation = self
            .next_submission_generation
            .checked_increment()
            .ok_or(RuntimeError::IntentSubmissionGenerationOverflow)?;
        let submission_id = derive_intent_submission_id(head_key, ingress_id);
        let record = IntentSubmissionRecord {
            submission_id,
            ingress_id,
            head_key,
            submission_generation: generation,
        };
        self.next_submission_generation = generation;
        self.submission_by_target
            .insert((head_key, ingress_id), submission_id);
        self.witnessed_submissions
            .insert(submission_id, record.clone());
        self.pending_witnessed_submission_ids.insert(submission_id);
        Ok(record)
    }

    fn duplicate_submission_record(
        &self,
        head_key: WriterHeadKey,
        ingress_id: Hash,
    ) -> IntentSubmissionRecord {
        if let Some(record) = self
            .submission_by_target
            .get(&(head_key, ingress_id))
            .and_then(|submission_id| self.witnessed_submissions.get(submission_id))
        {
            return record.clone();
        }

        IntentSubmissionRecord {
            submission_id: derive_intent_submission_id(head_key, ingress_id),
            ingress_id,
            head_key,
            submission_generation: IngressSubmissionGeneration::ZERO,
        }
    }

    fn record_scheduler_head_fault(
        &mut self,
        run_id: SchedulerRunId,
        head_key: WriterHeadKey,
        cause_digest: Hash,
    ) -> Result<SchedulerFaultId, RuntimeError> {
        if let Some(existing) = self.faulted_heads.get(&head_key).copied() {
            return Ok(existing);
        }
        let scope = SchedulerFaultScope::Head(head_key);
        let (fault_generation, fault_id) =
            self.allocate_scheduler_fault_identity(run_id, scope, cause_digest)?;
        let record = SchedulerFaultRecord {
            fault_id,
            fault_generation,
            run_id,
            scope,
            cause_digest,
            status: SchedulerFaultStatus::Active,
        };
        self.scheduler_faults.insert(fault_id, record);
        self.faulted_heads.insert(head_key, fault_id);
        self.refresh_runnable();
        Ok(fault_id)
    }

    fn record_scheduler_runtime_fault(
        &mut self,
        run_id: SchedulerRunId,
        cause_digest: Hash,
    ) -> Result<SchedulerFaultId, RuntimeError> {
        if let Some(existing) = self.runtime_fault {
            return Ok(existing);
        }
        let scope = SchedulerFaultScope::Runtime;
        let (fault_generation, fault_id) =
            self.allocate_scheduler_fault_identity(run_id, scope, cause_digest)?;
        let record = SchedulerFaultRecord {
            fault_id,
            fault_generation,
            run_id,
            scope,
            cause_digest,
            status: SchedulerFaultStatus::Active,
        };
        self.scheduler_faults.insert(fault_id, record);
        self.runtime_fault = Some(fault_id);
        self.refresh_runnable();
        Ok(fault_id)
    }

    fn allocate_scheduler_fault_identity(
        &mut self,
        run_id: SchedulerRunId,
        scope: SchedulerFaultScope,
        cause_digest: Hash,
    ) -> Result<(SchedulerFaultGeneration, SchedulerFaultId), RuntimeError> {
        loop {
            let fault_generation = self
                .next_scheduler_fault_generation
                .checked_increment()
                .ok_or(RuntimeError::SchedulerFaultGenerationOverflow)?;
            self.next_scheduler_fault_generation = fault_generation;
            let fault_id = derive_scheduler_fault_id(fault_generation, run_id, scope, cause_digest);
            if !self.scheduler_faults.contains_key(&fault_id) {
                return Ok((fault_generation, fault_id));
            }
        }
    }

    /// Withdraws a pending submission's ticket and its inbox envelope, so
    /// that admission stages it again under the current context: a pending
    /// ticket is re-anchored by re-admission (ruling C016 N4 rule 2).
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn withdraw_pending_ticketed_ingress(&mut self, submission_id: &Hash) {
        let Some(ticketed_ingress_id) = self
            .ticketed_runtime_ingress_by_submission
            .remove(submission_id)
        else {
            return;
        };
        if let Some(record) = self.ticketed_runtime_ingress.remove(&ticketed_ingress_id) {
            self.ticketed_runtime_ingress_by_target
                .remove(&(record.head_key, record.ingress_id));
            if let Some(inbox) = self.heads.inbox_mut(&record.head_key) {
                inbox.remove_pending(&record.ingress_id);
            }
        }
        self.refresh_runnable();
    }

    /// Raises the global tick to `tick` when it is lower: recovery restores
    /// the maximum durable pass tick over commits and attempts (ruling C016
    /// N1 rule 6).
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn restore_global_tick_at_least(&mut self, tick: GlobalTick) {
        if tick > self.global_tick {
            self.global_tick = tick;
        }
    }

    /// The ticketed ingress of `ingress_id` on `head_key`, if staged.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn ticketed_runtime_ingress_for_target(
        &self,
        head_key: WriterHeadKey,
        ingress_id: Hash,
    ) -> Option<&TicketedRuntimeIngressRecord> {
        self.ticketed_runtime_ingress_by_target
            .get(&(head_key, ingress_id))
            .and_then(|id| self.ticketed_runtime_ingress.get(id))
    }

    fn record_receipt_correlations(
        &mut self,
        admitted: &[IngressEnvelope],
        context: ReceiptCorrelationCommitContext,
        rollback: &mut ReceiptCorrelationRollback,
    ) -> Result<Vec<ReceiptCorrelationRecord>, RuntimeError> {
        let mut committed = Vec::new();
        for envelope in admitted {
            let ingress_id = envelope.ingress_id();
            let Some(ticketed_ingress_id) = self
                .ticketed_runtime_ingress_by_target
                .get(&(context.head_key, ingress_id))
                .copied()
            else {
                continue;
            };
            if self
                .receipt_correlations_by_ticketed_ingress
                .contains_key(&ticketed_ingress_id)
            {
                continue;
            }
            let Some(ticketed_ingress) = self
                .ticketed_runtime_ingress
                .get(&ticketed_ingress_id)
                .cloned()
            else {
                continue;
            };
            let causal_receipt_ref = CausalTickReceiptRef {
                worldline_id: context.head_key.worldline_id,
                worldline_tick_after: context.worldline_tick_after,
                commit_global_tick: context.commit_global_tick,
                commit_hash: context.commit_hash,
                submission_id: ticketed_ingress.submission_id,
                ticket_digest: ticketed_ingress.ticket_digest,
                receipt_content_digest: context.tick_receipt_digest,
            };
            let record = ReceiptCorrelationRecord {
                ticketed_ingress_id,
                submission_id: ticketed_ingress.submission_id,
                ticket_digest: ticketed_ingress.ticket_digest,
                causal_receipt_ref,
                ingress_id,
                head_key: context.head_key,
                contract: ticketed_ingress.contract.clone(),
                commit_global_tick: context.commit_global_tick,
                worldline_tick_after: context.worldline_tick_after,
                tick_receipt_digest: context.tick_receipt_digest,
                commit_hash: context.commit_hash,
                causal_parent_receipts: envelope.canonical_causal_parent_receipt_refs(),
            };
            let current_basis = receipt_correlation_current_basis(&record);
            if self
                .receipt_correlation_by_submission
                .contains_key(&ticketed_ingress.submission_id)
                || self
                    .receipt_correlation_by_ticket
                    .contains_key(&ticketed_ingress.ticket_digest)
                || self
                    .receipt_correlation_by_receipt_ref
                    .contains_key(&causal_receipt_ref)
                || self
                    .receipt_correlations_by_current_basis
                    .get(&current_basis)
                    .is_some_and(|existing| existing.contains(&ticketed_ingress_id))
            {
                return Err(RuntimeError::ReceiptCorrelationReplayMismatch(
                    causal_receipt_ref.identity_digest(),
                ));
            }
            rollback.entries.push(ReceiptCorrelationRollbackEntry {
                ticketed_ingress_id,
                previous_record: self
                    .receipt_correlations_by_ticketed_ingress
                    .get(&ticketed_ingress_id)
                    .cloned(),
                submission_id: ticketed_ingress.submission_id,
                previous_submission_ticketed_ingress: self
                    .receipt_correlation_by_submission
                    .get(&ticketed_ingress.submission_id)
                    .copied(),
                ticket_digest: ticketed_ingress.ticket_digest,
                previous_ticket_ticketed_ingress: self
                    .receipt_correlation_by_ticket
                    .get(&ticketed_ingress.ticket_digest)
                    .copied(),
                causal_receipt_ref,
                previous_receipt_ref_ticketed_ingress: self
                    .receipt_correlation_by_receipt_ref
                    .get(&causal_receipt_ref)
                    .copied(),
                current_basis,
                previous_current_basis_ticketed_ingresses: self
                    .receipt_correlations_by_current_basis
                    .get(&current_basis)
                    .cloned(),
                previous_pending_submission: self
                    .pending_witnessed_submission_ids
                    .contains(&ticketed_ingress.submission_id),
            });
            committed.push(record.clone());
            self.receipt_correlations_by_ticketed_ingress
                .insert(ticketed_ingress_id, record);
            self.receipt_correlation_by_submission
                .insert(ticketed_ingress.submission_id, ticketed_ingress_id);
            self.receipt_correlation_by_ticket
                .insert(ticketed_ingress.ticket_digest, ticketed_ingress_id);
            self.receipt_correlation_by_receipt_ref
                .insert(causal_receipt_ref, ticketed_ingress_id);
            self.receipt_correlations_by_current_basis
                .entry(current_basis)
                .or_default()
                .insert(ticketed_ingress_id);
            self.pending_witnessed_submission_ids
                .remove(&ticketed_ingress.submission_id);
        }
        Ok(committed)
    }

    fn resolve_target(&self, target: &IngressTarget) -> Result<WriterHeadKey, RuntimeError> {
        match target {
            IngressTarget::DefaultWriter { worldline_id } => self
                .default_writers
                .get(worldline_id)
                .copied()
                .ok_or(RuntimeError::MissingDefaultWriter(*worldline_id)),
            IngressTarget::InboxAddress {
                worldline_id,
                inbox,
            } => self
                .public_inboxes
                .get(worldline_id)
                .and_then(|routes| routes.get(inbox))
                .copied()
                .ok_or_else(|| RuntimeError::MissingInboxAddress {
                    worldline_id: *worldline_id,
                    inbox: inbox.clone(),
                }),
            IngressTarget::ExactHead { key } => self
                .heads
                .get(key)
                .map(|_| *key)
                .ok_or(RuntimeError::UnknownHead(*key)),
        }
    }
}

fn receipt_correlation_current_basis(
    correlation: &ReceiptCorrelationRecord,
) -> (WorldlineId, WorldlineTick, Hash) {
    (
        correlation.causal_receipt_ref.worldline_id,
        correlation.causal_receipt_ref.worldline_tick_after,
        correlation.causal_receipt_ref.commit_hash,
    )
}

/// The accepted submission behind each admitted envelope of `head_key`'s
/// batch, in batch order. Submission identity is derived, not looked up, so
/// the tick's attribution does not depend on any correlation index (#873).
fn admitted_submission_ids(head_key: WriterHeadKey, admitted: &[IngressEnvelope]) -> Vec<Hash> {
    admitted
        .iter()
        .map(|envelope| derive_intent_submission_id(head_key, envelope.ingress_id()))
        .collect()
}

/// The outcome a tick's committed attribution records for `correlation`'s
/// submission (#873), or `None` when the attribution does not name it or names
/// no single deciding entry.
///
/// Unlike the legacy positional rule, this reads only the receipt itself, so
/// it does not depend on other correlations of the same tick surviving.
fn attributed_outcome_decision(
    receipt: &crate::TickReceipt,
    attribution: &[crate::TickSubmissionAttribution],
    correlation: &ReceiptCorrelationRecord,
) -> Option<IntentOutcomeDecision> {
    // The correlation must name the submission its own head and ingress
    // derive to; otherwise its fields disagree and it names no decision.
    if derive_intent_submission_id(correlation.head_key, correlation.ingress_id)
        != correlation.submission_id
    {
        return None;
    }
    let record = attribution
        .binary_search_by_key(&correlation.submission_id, |record| record.submission_id)
        .ok()
        .map(|index| &attribution[index])?;
    let entries = match &record.decision {
        crate::TickSubmissionDecision::NoMatchingRule => {
            return Some(IntentOutcomeDecision::NoMatchingRule)
        }
        crate::TickSubmissionDecision::ReceiptEntries(entries) => entries,
    };
    let provider_rule = correlation
        .contract
        .as_ref()
        .and_then(crate::InstalledInvocationEvidence::provider_v1)
        .map(|provider| *provider.rule_id());
    let mut deciding = entries.iter().copied().filter(|&index| {
        provider_rule.is_none_or(|rule_id| {
            receipt
                .entries()
                .get(index as usize)
                .is_some_and(|entry| entry.rule_id == rule_id)
        })
    });
    let index = deciding.next()?;
    if deciding.next().is_some() {
        return None;
    }
    let entry = receipt.entries().get(index as usize)?;
    Some(match entry.disposition {
        TickReceiptDisposition::Applied => IntentOutcomeDecision::Applied {
            receipt_entry_index: index,
            rule_id: entry.rule_id,
        },
        TickReceiptDisposition::Rejected(reason) => IntentOutcomeDecision::Rejected {
            receipt_entry_index: index,
            rule_id: entry.rule_id,
            reason,
            blocked_by: receipt.blocked_by(index as usize).to_vec(),
        },
    })
}

/// Refuses to create a submission for a causal request identified by the
/// original recipe: only resends of retained requests may use it.
fn refuse_new_original_causal_identity(
    head_key: WriterHeadKey,
    envelope: &IngressEnvelope,
) -> Result<(), RuntimeError> {
    if envelope.identity_version() == crate::IngressIdentityVersion::Original
        && !envelope.causal_parents().is_empty()
    {
        return Err(RuntimeError::OriginalCausalIdentityNotAdmissible {
            head_key,
            ingress_id: envelope.ingress_id(),
        });
    }
    Ok(())
}

/// Whether `presented` restates the retained request `existing`, directly or
/// as the separated form of a request retained under the original recipe.
fn is_same_request(existing: &IngressEnvelope, presented: &IngressEnvelope) -> bool {
    existing.same_request_as(presented)
        || presented
            .original_identity_form()
            .is_some_and(|original| existing.same_request_as(&original))
}

fn derive_intent_submission_id(head_key: WriterHeadKey, ingress_id: Hash) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.intent-submission.v0");
    hasher.update(head_key.worldline_id.as_bytes());
    hasher.update(head_key.head_id.as_bytes());
    hasher.update(&ingress_id);
    hasher.finalize().into()
}

fn derive_ticketed_runtime_ingress_id(
    submission_id: Hash,
    ticket_digest: Hash,
    ingress_id: Hash,
    head_key: WriterHeadKey,
) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.ticketed-runtime-ingress");
    hasher.update(&submission_id);
    hasher.update(&ticket_digest);
    hasher.update(head_key.worldline_id.as_bytes());
    hasher.update(head_key.head_id.as_bytes());
    hasher.update(&ingress_id);
    hasher.finalize().into()
}

#[cfg(feature = "native_rule_bootstrap")]
pub(crate) fn installed_contract_mutation_op_id(
    envelope: &IngressEnvelope,
) -> Result<u32, RuntimeError> {
    let IngressPayload::LocalIntent {
        intent_kind,
        intent_bytes,
    } = envelope.payload();
    let expected = crate::head_inbox::make_intent_kind(INSTALLED_CONTRACT_EINT_INTENT_KIND_LABEL);
    if *intent_kind != expected {
        return Err(RuntimeError::InstalledContractIntentKindMismatch {
            expected,
            actual: *intent_kind,
        });
    }
    echo_wasm_abi::unpack_intent_v1(intent_bytes)
        .map(|(op_id, _vars)| op_id)
        .map_err(|_error| RuntimeError::MalformedInstalledContractIntent)
}

fn derive_scheduler_run_id(next_global_tick: GlobalTick, keys: &[WriterHeadKey]) -> SchedulerRunId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.scheduler-run");
    hasher.update(&next_global_tick.as_u64().to_le_bytes());
    hasher.update(&(keys.len() as u64).to_le_bytes());
    for key in keys {
        hasher.update(key.worldline_id.as_bytes());
        hasher.update(key.head_id.as_bytes());
    }
    SchedulerRunId::from_bytes(hasher.finalize().into())
}

fn derive_scheduler_fault_id(
    fault_generation: SchedulerFaultGeneration,
    run_id: SchedulerRunId,
    scope: SchedulerFaultScope,
    cause_digest: Hash,
) -> SchedulerFaultId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.scheduler-fault");
    hasher.update(&fault_generation.as_u64().to_le_bytes());
    hasher.update(run_id.as_bytes());
    match scope {
        SchedulerFaultScope::Head(head_key) => {
            hasher.update(b"head");
            hasher.update(head_key.worldline_id.as_bytes());
            hasher.update(head_key.head_id.as_bytes());
        }
        SchedulerFaultScope::Runtime => {
            hasher.update(b"runtime");
        }
    }
    hasher.update(&cause_digest);
    SchedulerFaultId::from_bytes(hasher.finalize().into())
}

fn scheduler_fault_scope_for_error(
    head_key: WriterHeadKey,
    err: &RuntimeError,
) -> SchedulerFaultScope {
    match err {
        RuntimeError::Engine(_) | RuntimeError::FrontierTickOverflow(_) => {
            SchedulerFaultScope::Head(head_key)
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::EchoOperationCommit(_) => SchedulerFaultScope::Head(head_key),
        RuntimeError::Provenance(_)
        | RuntimeError::UnknownHead(_)
        | RuntimeError::UnknownWorldline(_)
        | RuntimeError::GlobalTickOverflow
        | RuntimeError::SchedulerRuntimeFaultActive(_)
        | RuntimeError::UnknownSchedulerFault(_)
        | RuntimeError::SchedulerFaultAlreadyResolved(_)
        | RuntimeError::SchedulerFaultGenerationOverflow => SchedulerFaultScope::Runtime,
        RuntimeError::DuplicateWorldline(_)
        | RuntimeError::DuplicateHead(_)
        | RuntimeError::DuplicateDefaultWriter(_)
        | RuntimeError::DuplicateInboxAddress { .. }
        | RuntimeError::MissingDefaultWriter(_)
        | RuntimeError::MissingInboxAddress { .. }
        | RuntimeError::RejectedByPolicy(_)
        | RuntimeError::ContractInverseTargetRequiresContractAdmission
        | RuntimeError::Replay(_)
        | RuntimeError::Strand(_)
        | RuntimeError::IntentSubmissionGenerationOverflow
        | RuntimeError::IntentSubmissionReplayMismatch(_)
        | RuntimeError::ReceiptCorrelationReplayMismatch(_)
        | RuntimeError::WitnessedSubmissionEnvelopeUnavailable(_)
        | RuntimeError::OccurrenceConflict { .. }
        | RuntimeError::OccurrenceCoverageUnavailable { .. }
        | RuntimeError::AdmissionCoverageUnestablished { .. }
        | RuntimeError::IngressIdentityAmbiguous { .. }
        | RuntimeError::OriginalIngressIdentityUnverifiable { .. }
        | RuntimeError::OriginalCausalIdentityNotAdmissible { .. }
        | RuntimeError::IngressIdentityAlias { .. }
        | RuntimeError::UnknownIntentSubmission(_)
        | RuntimeError::TicketedIngressSubmissionMismatch(_)
        | RuntimeError::TicketedIngressAlreadyStaged(_)
        | RuntimeError::MalformedInstalledContractIntent
        | RuntimeError::InstalledContractIntentKindMismatch { .. }
        | RuntimeError::UnsupportedInstalledContractMutation { .. }
        | RuntimeError::UnsupportedInstalledProviderContractMutation { .. }
        | RuntimeError::TicketedIngressDuplicateRuntimeIngress { .. } => {
            SchedulerFaultScope::Runtime
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::EchoOperationActionAdmissionMissing(_)
        | RuntimeError::EchoOperationActionRequiresRuntimeWalAck
        | RuntimeError::RuntimeWalStorageFailed => SchedulerFaultScope::Runtime,
    }
}

fn hash_worldline_tick(hasher: &mut blake3::Hasher, tick: WorldlineTick) {
    hasher.update(&tick.as_u64().to_le_bytes());
}

fn hash_worldline_id(hasher: &mut blake3::Hasher, worldline_id: &WorldlineId) {
    hasher.update(worldline_id.as_bytes());
}

fn hash_writer_head_key(hasher: &mut blake3::Hasher, head_key: &WriterHeadKey) {
    hasher.update(head_key.worldline_id.as_bytes());
    hasher.update(head_key.head_id.as_bytes());
}

fn hash_node_key(hasher: &mut blake3::Hasher, node: &crate::NodeKey) {
    hasher.update(node.warp_id.as_bytes());
    hasher.update(node.local_id.as_bytes());
}

fn hash_edge_key(hasher: &mut blake3::Hasher, edge: &crate::EdgeKey) {
    hasher.update(edge.warp_id.as_bytes());
    hasher.update(edge.local_id.as_bytes());
}

fn hash_provenance_ref(hasher: &mut blake3::Hasher, reference: &ProvenanceRef) {
    hash_worldline_id(hasher, &reference.worldline_id);
    hash_worldline_tick(hasher, reference.worldline_tick);
    hasher.update(&reference.commit_hash);
}

/// Canonical event-kind encoding shared by commit hashing and the retained
/// boundary shell family, so the enum has exactly one digest scheme.
pub(crate) fn hash_provenance_event_kind(
    hasher: &mut blake3::Hasher,
    event_kind: &ProvenanceEventKind,
) {
    match event_kind {
        ProvenanceEventKind::LocalCommit => {
            hasher.update(b"local-commit");
        }
        ProvenanceEventKind::CrossWorldlineMessage {
            source_worldline,
            source_worldline_tick,
            message_id,
        } => {
            hasher.update(b"cross-worldline-message");
            hash_worldline_id(hasher, source_worldline);
            hash_worldline_tick(hasher, *source_worldline_tick);
            hasher.update(message_id);
        }
        ProvenanceEventKind::MergeImport {
            source_worldline,
            source_worldline_tick,
            op_id,
        } => {
            hasher.update(b"merge-import");
            hash_worldline_id(hasher, source_worldline);
            hash_worldline_tick(hasher, *source_worldline_tick);
            hasher.update(op_id);
        }
        ProvenanceEventKind::ConflictArtifact { artifact_id } => {
            hasher.update(b"conflict-artifact");
            hasher.update(artifact_id);
        }
        ProvenanceEventKind::PluralArtifact { plural_id, posture } => {
            hasher.update(b"plural-artifact");
            hasher.update(plural_id);
            hasher.update(&[posture.canonical_tag()]);
        }
    }
}

fn hash_history_error(hasher: &mut blake3::Hasher, err: &HistoryError) {
    match err {
        HistoryError::HistoryUnavailable { tick } => {
            hasher.update(b"history-unavailable");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::WorldlineNotFound(worldline_id) => {
            hasher.update(b"worldline-not-found");
            hash_worldline_id(hasher, worldline_id);
        }
        HistoryError::WorldlineAlreadyExists(worldline_id) => {
            hasher.update(b"worldline-already-exists");
            hash_worldline_id(hasher, worldline_id);
        }
        HistoryError::TickGap { expected, got } => {
            hasher.update(b"tick-gap");
            hash_worldline_tick(hasher, *expected);
            hash_worldline_tick(hasher, *got);
        }
        HistoryError::EntryWorldlineMismatch { expected, got } => {
            hasher.update(b"entry-worldline-mismatch");
            hash_worldline_id(hasher, expected);
            hash_worldline_id(hasher, got);
        }
        HistoryError::LocalCommitMissingHeadKey { tick } => {
            hasher.update(b"local-commit-missing-head-key");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::LocalCommitMissingPatch { tick } => {
            hasher.update(b"local-commit-missing-patch");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::LocalCommitReceiptTxMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"local-commit-receipt-tx-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(&expected.to_le_bytes());
            hasher.update(&actual.to_le_bytes());
        }
        HistoryError::LocalCommitReceiptDigestMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"local-commit-receipt-digest-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        HistoryError::HeadWorldlineMismatch {
            entry_worldline,
            head_key,
        } => {
            hasher.update(b"head-worldline-mismatch");
            hash_worldline_id(hasher, entry_worldline);
            hash_writer_head_key(hasher, head_key);
        }
        HistoryError::InvalidLocalCommitEventKind { tick, got } => {
            hasher.update(b"invalid-local-commit-event-kind");
            hash_worldline_tick(hasher, *tick);
            hash_provenance_event_kind(hasher, got);
        }
        HistoryError::RecordedEventUnexpectedHeadKey { tick } => {
            hasher.update(b"recorded-event-unexpected-head-key");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::RecordedEventUnexpectedTickReceipt { tick } => {
            hasher.update(b"recorded-event-unexpected-tick-receipt");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::RecordedEventMissingPatch { tick } => {
            hasher.update(b"recorded-event-missing-patch");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::InvalidRecordedEventKind { tick, got } => {
            hasher.update(b"invalid-recorded-event-kind");
            hash_worldline_tick(hasher, *tick);
            hash_provenance_event_kind(hasher, got);
        }
        HistoryError::NonCanonicalParents { tick } => {
            hasher.update(b"non-canonical-parents");
            hash_worldline_tick(hasher, *tick);
        }
        HistoryError::MissingParentRef { tick, parent } => {
            hasher.update(b"missing-parent-ref");
            hash_worldline_tick(hasher, *tick);
            hash_provenance_ref(hasher, parent);
        }
        HistoryError::ParentCommitHashMismatch {
            tick,
            parent,
            stored_commit_hash,
        } => {
            hasher.update(b"parent-commit-hash-mismatch");
            hash_worldline_tick(hasher, *tick);
            hash_provenance_ref(hasher, parent);
            hasher.update(stored_commit_hash);
        }
        HistoryError::CheckpointRootWarpMismatch {
            worldline_id,
            expected,
            actual,
        } => {
            hasher.update(b"checkpoint-root-warp-mismatch");
            hash_worldline_id(hasher, worldline_id);
            hasher.update(expected.as_bytes());
            hasher.update(actual.as_bytes());
        }
        HistoryError::CheckpointInitialBoundaryHashMismatch {
            worldline_id,
            expected,
            actual,
        } => {
            hasher.update(b"checkpoint-initial-boundary-hash-mismatch");
            hash_worldline_id(hasher, worldline_id);
            hasher.update(expected);
            hasher.update(actual);
        }
        HistoryError::CheckpointStateRootMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"checkpoint-state-root-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        HistoryError::CheckpointReplayMetadataMismatch { tick, field } => {
            hasher.update(b"checkpoint-replay-metadata-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(field.as_bytes());
        }
    }
}

fn hash_attachment_key(hasher: &mut blake3::Hasher, key: &crate::attachment::AttachmentKey) {
    match key.owner {
        crate::attachment::AttachmentOwner::Node(node) => {
            hasher.update(b"node");
            hash_node_key(hasher, &node);
        }
        crate::attachment::AttachmentOwner::Edge(edge) => {
            hasher.update(b"edge");
            hash_edge_key(hasher, &edge);
        }
    }
    match key.plane {
        crate::attachment::AttachmentPlane::Alpha => hasher.update(b"alpha"),
        crate::attachment::AttachmentPlane::Beta => hasher.update(b"beta"),
    };
}

fn hash_tick_patch_error(hasher: &mut blake3::Hasher, err: &crate::tick_patch::TickPatchError) {
    match err {
        crate::tick_patch::TickPatchError::MissingWarp(warp_id) => {
            hasher.update(b"missing-warp");
            hasher.update(warp_id.as_bytes());
        }
        crate::tick_patch::TickPatchError::MissingNode(node) => {
            hasher.update(b"missing-node");
            hash_node_key(hasher, node);
        }
        crate::tick_patch::TickPatchError::MissingEdge(edge) => {
            hasher.update(b"missing-edge");
            hash_edge_key(hasher, edge);
        }
        crate::tick_patch::TickPatchError::NodeNotIsolated(node) => {
            hasher.update(b"node-not-isolated");
            hash_node_key(hasher, node);
        }
        crate::tick_patch::TickPatchError::InvalidAttachmentKey(key) => {
            hasher.update(b"invalid-attachment-key");
            hash_attachment_key(hasher, key);
        }
        crate::tick_patch::TickPatchError::PortalInitRequired => {
            hasher.update(b"portal-init-required");
        }
        crate::tick_patch::TickPatchError::PortalInvariantViolation => {
            hasher.update(b"portal-invariant-violation");
        }
        crate::tick_patch::TickPatchError::DigestMismatch => {
            hasher.update(b"digest-mismatch");
        }
    }
}

fn hash_apply_error(hasher: &mut blake3::Hasher, err: &ApplyError) {
    match err {
        ApplyError::MissingNode(node) => {
            hasher.update(b"missing-node");
            hash_node_key(hasher, node);
        }
        ApplyError::MissingEdge(edge) => {
            hasher.update(b"missing-edge");
            hash_edge_key(hasher, edge);
        }
        ApplyError::WarpMismatch { expected, actual } => {
            hasher.update(b"warp-mismatch");
            hasher.update(expected.as_bytes());
            hasher.update(actual.as_bytes());
        }
        ApplyError::InvalidAttachmentKey => {
            hasher.update(b"invalid-attachment-key");
        }
        ApplyError::NodeNotIsolated(node) => {
            hasher.update(b"node-not-isolated");
            hash_node_key(hasher, node);
        }
        ApplyError::TickPatch(err) => {
            hasher.update(b"tick-patch");
            hash_tick_patch_error(hasher, err);
        }
    }
}

fn hash_replay_error(hasher: &mut blake3::Hasher, err: &ReplayError) {
    match err {
        ReplayError::History(err) => {
            hasher.update(b"history");
            hash_history_error(hasher, err);
        }
        ReplayError::Apply { tick, source } => {
            hasher.update(b"apply");
            hash_worldline_tick(hasher, *tick);
            hash_apply_error(hasher, source);
        }
        ReplayError::CheckpointStateRootMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"checkpoint-state-root-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        ReplayError::ReplayBaseWarpMismatch { expected, actual } => {
            hasher.update(b"replay-base-warp-mismatch");
            hasher.update(expected.as_bytes());
            hasher.update(actual.as_bytes());
        }
        ReplayError::InitialBoundaryHashMismatch { expected, actual } => {
            hasher.update(b"initial-boundary-hash-mismatch");
            hasher.update(expected);
            hasher.update(actual);
        }
        ReplayError::MissingPatch { tick } => {
            hasher.update(b"missing-patch");
            hash_worldline_tick(hasher, *tick);
        }
        ReplayError::TickOverflow { tick } => {
            hasher.update(b"tick-overflow");
            hash_worldline_tick(hasher, *tick);
        }
        ReplayError::PatchDigestMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"patch-digest-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        ReplayError::ReceiptTxMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"receipt-tx-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(&expected.to_le_bytes());
            hasher.update(&actual.to_le_bytes());
        }
        ReplayError::ReceiptDigestMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"receipt-digest-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        ReplayError::StateRootMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"state-root-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
        ReplayError::CommitHashMismatch {
            tick,
            expected,
            actual,
        } => {
            hasher.update(b"commit-hash-mismatch");
            hash_worldline_tick(hasher, *tick);
            hasher.update(expected);
            hasher.update(actual);
        }
    }
}

fn hash_strand_error(hasher: &mut blake3::Hasher, err: &StrandError) {
    match err {
        StrandError::AlreadyExists(strand_id) => {
            hasher.update(b"already-exists");
            hasher.update(strand_id.as_bytes());
        }
        StrandError::ChildWorldlineAlreadyRelated { child, existing } => {
            hasher.update(b"child-worldline-already-related");
            hash_worldline_id(hasher, child);
            hasher.update(existing.as_bytes());
        }
        StrandError::NotFound(strand_id) => {
            hasher.update(b"not-found");
            hasher.update(strand_id.as_bytes());
        }
        StrandError::ForkTickUnavailable { worldline, tick } => {
            hasher.update(b"fork-tick-unavailable");
            hash_worldline_id(hasher, worldline);
            hash_worldline_tick(hasher, *tick);
        }
        StrandError::SourceWorldlineNotFound(worldline_id) => {
            hasher.update(b"source-worldline-not-found");
            hash_worldline_id(hasher, worldline_id);
        }
        StrandError::Provenance(message) => {
            hasher.update(b"provenance");
            hasher.update(message.as_bytes());
        }
        StrandError::ForkTickOverflow(strand_id) => {
            hasher.update(b"fork-tick-overflow");
            hasher.update(strand_id.as_bytes());
        }
        StrandError::MissingSupportTarget(strand_id) => {
            hasher.update(b"missing-support-target");
            hasher.update(strand_id.as_bytes());
        }
        StrandError::SupportWorldlineMismatch {
            target,
            expected,
            got,
        } => {
            hasher.update(b"support-worldline-mismatch");
            hasher.update(target.as_bytes());
            hash_worldline_id(hasher, expected);
            hash_worldline_id(hasher, got);
        }
        StrandError::SelfSupportPin(strand_id) => {
            hasher.update(b"self-support-pin");
            hasher.update(strand_id.as_bytes());
        }
        StrandError::Posture(obstruction) => {
            hasher.update(b"posture");
            hash_posture_obstruction(hasher, obstruction);
        }
        StrandError::DuplicateSupportTarget { owner, target } => {
            hasher.update(b"duplicate-support-target");
            hasher.update(owner.as_bytes());
            hasher.update(target.as_bytes());
        }
        StrandError::SupportPinUnavailable { target, tick } => {
            hasher.update(b"support-pin-unavailable");
            hasher.update(target.as_bytes());
            hash_worldline_tick(hasher, *tick);
        }
        StrandError::PinnedByLiveStrand { strand, pinned_by } => {
            hasher.update(b"pinned-by-live-strand");
            hasher.update(strand.as_bytes());
            hasher.update(pinned_by.as_bytes());
        }
        StrandError::InvariantViolation(message) => {
            hasher.update(b"invariant-violation");
            hasher.update(message.as_bytes());
        }
    }
}

fn hash_causal_posture(hasher: &mut blake3::Hasher, posture: CausalPosture) {
    hasher.update(&[posture.canonical_tag()]);
}

fn hash_posture_derivation(hasher: &mut blake3::Hasher, derivation: PostureDerivation) {
    let tag = match derivation {
        PostureDerivation::ExplicitIntent => b"explicit-intent".as_slice(),
        PostureDerivation::SessionDefault => b"session-default",
        PostureDerivation::DebuggerDefault => b"debugger-default",
        PostureDerivation::CounterfactualDefault => b"counterfactual-default",
        PostureDerivation::LegacyDurableAssumedShared => b"legacy-durable-assumed-shared",
        PostureDerivation::LegacyEphemeralAssumedScratch => b"legacy-ephemeral-assumed-scratch",
        PostureDerivation::ImportedManifest => b"imported-manifest",
    };
    hasher.update(tag);
}

fn hash_source_disclosure_policy(
    hasher: &mut blake3::Hasher,
    source_disclosure: SourceDisclosurePolicy,
) {
    let tag = match source_disclosure {
        SourceDisclosurePolicy::RevealNone => b"reveal-none".as_slice(),
        SourceDisclosurePolicy::RevealStub => b"reveal-stub",
        SourceDisclosurePolicy::RevealRedacted => b"reveal-redacted",
        SourceDisclosurePolicy::RevealFull => b"reveal-full",
        SourceDisclosurePolicy::RevealByAuthorityOnly => b"reveal-by-authority-only",
    };
    hasher.update(tag);
}

fn hash_origin_id(hasher: &mut blake3::Hasher, origin_id: &OriginId) {
    hasher.update(origin_id.as_bytes());
}

fn hash_authority_domain_ref(hasher: &mut blake3::Hasher, authority: &AuthorityDomainRef) {
    hash_origin_id(hasher, &authority.origin_id);
    hasher.update(authority.domain_id.as_bytes());
}

fn hash_posture_obstruction(hasher: &mut blake3::Hasher, obstruction: &PostureObstruction) {
    match obstruction {
        PostureObstruction::NarrowingRefused { from, requested } => {
            hasher.update(b"narrowing-refused");
            hash_causal_posture(hasher, *from);
            hash_causal_posture(hasher, *requested);
        }
        PostureObstruction::AlreadyAtPosture { posture } => {
            hasher.update(b"already-at-posture");
            hash_causal_posture(hasher, *posture);
        }
        PostureObstruction::ExceedsLeastRevealedMember {
            shell,
            least_revealed_member,
        } => {
            hasher.update(b"exceeds-least-revealed-member");
            hash_causal_posture(hasher, *shell);
            hash_causal_posture(hasher, *least_revealed_member);
        }
        PostureObstruction::EmptyWitness => {
            hasher.update(b"empty-witness");
        }
        PostureObstruction::MissingAdmissionScope { posture } => {
            hasher.update(b"missing-admission-scope");
            hash_causal_posture(hasher, *posture);
        }
        PostureObstruction::UnexpectedAdmissionScope { posture } => {
            hasher.update(b"unexpected-admission-scope");
            hash_causal_posture(hasher, *posture);
        }
        PostureObstruction::UnexpectedSourceDisclosure {
            posture,
            source_disclosure,
        } => {
            hasher.update(b"unexpected-source-disclosure");
            hash_causal_posture(hasher, *posture);
            hash_source_disclosure_policy(hasher, *source_disclosure);
        }
        PostureObstruction::InvalidMaterializationTransition { from, to } => {
            hasher.update(b"invalid-materialization-transition");
            hash_causal_posture(hasher, *from);
            hash_causal_posture(hasher, *to);
        }
        PostureObstruction::PromotionRequiresSharedTarget { to } => {
            hasher.update(b"promotion-requires-shared-target");
            hash_causal_posture(hasher, *to);
        }
        PostureObstruction::SharedAdmissionRequiresIntent => {
            hasher.update(b"shared-admission-requires-intent");
        }
        PostureObstruction::AuthorityProofMismatch { authorized_by } => {
            hasher.update(b"authority-proof-mismatch");
            hash_authority_domain_ref(hasher, authorized_by);
        }
        PostureObstruction::AuthorityOriginMismatch {
            origin_id,
            authority_origin,
        } => {
            hasher.update(b"authority-origin-mismatch");
            hash_origin_id(hasher, origin_id);
            hash_origin_id(hasher, authority_origin);
        }
        PostureObstruction::AuthorityBindingOriginMismatch {
            origin_id,
            binding_origin,
        } => {
            hasher.update(b"authority-binding-origin-mismatch");
            hash_origin_id(hasher, origin_id);
            hash_origin_id(hasher, binding_origin);
        }
        PostureObstruction::AuthorityBindingDomainMismatch { author_domain } => {
            hasher.update(b"authority-binding-domain-mismatch");
            hash_authority_domain_ref(hasher, author_domain);
        }
        PostureObstruction::PostureDerivationMismatch {
            posture,
            derivation,
        } => {
            hasher.update(b"posture-derivation-mismatch");
            hash_causal_posture(hasher, *posture);
            hash_posture_derivation(hasher, *derivation);
        }
        PostureObstruction::LegacyAuthorityCannotAuthorizeNewAdmission => {
            hasher.update(b"legacy-authority-cannot-authorize-new-admission");
        }
        PostureObstruction::WitnessIsNotAuthorityCapability => {
            hasher.update(b"witness-is-not-authority-capability");
        }
        PostureObstruction::PostureMismatch { actual, expected } => {
            hasher.update(b"posture-mismatch");
            hash_causal_posture(hasher, *actual);
            hash_causal_posture(hasher, *expected);
        }
    }
}

fn scheduler_error_cause_digest(err: &RuntimeError) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.scheduler-fault-cause.error");
    match err {
        RuntimeError::Engine(engine_err) => {
            hasher.update(b"engine");
            match engine_err {
                EngineError::UnknownTx => {
                    hasher.update(b"unknown-tx");
                }
                EngineError::UnknownRule(rule) => {
                    hasher.update(b"unknown-rule");
                    hasher.update(rule.as_bytes());
                }
                EngineError::DuplicateRuleName(rule) => {
                    hasher.update(b"duplicate-rule-name");
                    hasher.update(rule.as_bytes());
                }
                EngineError::DuplicateRuleId(rule_id) => {
                    hasher.update(b"duplicate-rule-id");
                    hasher.update(rule_id);
                }
                EngineError::DuplicateContractQueryObserver(query_id) => {
                    hasher.update(b"duplicate-contract-query-observer");
                    hasher.update(&query_id.to_le_bytes());
                }
                EngineError::ProviderOperationConflict(operation_id) => {
                    hasher.update(b"provider-operation-conflict");
                    hasher.update(&operation_id.to_le_bytes());
                }
                EngineError::MissingJoinFn => {
                    hasher.update(b"missing-join-fn");
                }
                EngineError::InternalCorruption(message) => {
                    hasher.update(b"internal-corruption");
                    hasher.update(message.as_bytes());
                }
                EngineError::UnknownWarp(warp_id) => {
                    hasher.update(b"unknown-warp");
                    hasher.update(&warp_id.0);
                }
                EngineError::InvalidTickIndex(index, len) => {
                    hasher.update(b"invalid-tick-index");
                    hasher.update(&(*index as u64).to_le_bytes());
                    hasher.update(&(*len as u64).to_le_bytes());
                }
                EngineError::TickAttributionMismatch(message) => {
                    hasher.update(b"tick-attribution-mismatch");
                    hasher.update(message.as_bytes());
                }
                EngineError::InvalidTickAttribution(error) => {
                    hasher.update(b"invalid-tick-attribution");
                    hasher.update(error.to_string().as_bytes());
                }
            }
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::EchoOperationCommit(error) => {
            hasher.update(b"echo-operation-commit");
            hasher.update(error.to_string().as_bytes());
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::EchoOperationActionAdmissionMissing(ingress_id) => {
            hasher.update(b"echo-operation-action-admission-missing");
            hasher.update(ingress_id);
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::EchoOperationActionRequiresRuntimeWalAck => {
            hasher.update(b"echo-operation-action-requires-runtime-wal-ack");
        }
        #[cfg(feature = "trusted_runtime")]
        RuntimeError::RuntimeWalStorageFailed => {
            hasher.update(b"runtime-wal-storage-failed");
        }
        RuntimeError::FrontierTickOverflow(worldline_id) => {
            hasher.update(b"frontier-tick-overflow");
            hasher.update(worldline_id.as_bytes());
        }
        RuntimeError::GlobalTickOverflow => {
            hasher.update(b"global-tick-overflow");
        }
        RuntimeError::DuplicateWorldline(worldline_id) => {
            hasher.update(b"duplicate-worldline");
            hash_worldline_id(&mut hasher, worldline_id);
        }
        RuntimeError::DuplicateHead(head_key) => {
            hasher.update(b"duplicate-head");
            hash_writer_head_key(&mut hasher, head_key);
        }
        RuntimeError::UnknownWorldline(worldline_id) => {
            hasher.update(b"unknown-worldline");
            hash_worldline_id(&mut hasher, worldline_id);
        }
        RuntimeError::UnknownHead(head_key) => {
            hasher.update(b"unknown-head");
            hash_writer_head_key(&mut hasher, head_key);
        }
        RuntimeError::DuplicateDefaultWriter(worldline_id) => {
            hasher.update(b"duplicate-default-writer");
            hash_worldline_id(&mut hasher, worldline_id);
        }
        RuntimeError::DuplicateInboxAddress {
            worldline_id,
            inbox,
        } => {
            hasher.update(b"duplicate-inbox-address");
            hash_worldline_id(&mut hasher, worldline_id);
            hasher.update(inbox.0.as_bytes());
        }
        RuntimeError::MissingDefaultWriter(worldline_id) => {
            hasher.update(b"missing-default-writer");
            hash_worldline_id(&mut hasher, worldline_id);
        }
        RuntimeError::MissingInboxAddress {
            worldline_id,
            inbox,
        } => {
            hasher.update(b"missing-inbox-address");
            hash_worldline_id(&mut hasher, worldline_id);
            hasher.update(inbox.0.as_bytes());
        }
        RuntimeError::RejectedByPolicy(head_key) => {
            hasher.update(b"rejected-by-policy");
            hash_writer_head_key(&mut hasher, head_key);
        }
        RuntimeError::ContractInverseTargetRequiresContractAdmission => {
            hasher.update(b"contract-inverse-target-requires-contract-admission");
        }
        RuntimeError::Provenance(err) => {
            hasher.update(b"provenance");
            hash_history_error(&mut hasher, err);
        }
        RuntimeError::Replay(err) => {
            hasher.update(b"replay");
            hash_replay_error(&mut hasher, err);
        }
        RuntimeError::Strand(err) => {
            hasher.update(b"strand");
            hash_strand_error(&mut hasher, err);
        }
        RuntimeError::IntentSubmissionGenerationOverflow => {
            hasher.update(b"intent-submission-generation-overflow");
        }
        RuntimeError::IntentSubmissionReplayMismatch(submission_id) => {
            hasher.update(b"intent-submission-replay-mismatch");
            hasher.update(submission_id);
        }
        RuntimeError::ReceiptCorrelationReplayMismatch(receipt_digest) => {
            hasher.update(b"receipt-correlation-replay-mismatch");
            hasher.update(receipt_digest);
        }
        RuntimeError::WitnessedSubmissionEnvelopeUnavailable(submission_id) => {
            hasher.update(b"witnessed-submission-envelope-unavailable");
            hasher.update(submission_id);
        }
        RuntimeError::OccurrenceConflict {
            worldline_id,
            occurrence_key_digest,
            existing_submission_id,
        } => {
            hasher.update(b"continuum-occurrence-conflict");
            hasher.update(worldline_id.as_bytes());
            hasher.update(occurrence_key_digest);
            hasher.update(existing_submission_id);
        }
        RuntimeError::OccurrenceCoverageUnavailable {
            worldline_id,
            submission_id,
        } => {
            hasher.update(b"continuum-occurrence-coverage-unavailable");
            hasher.update(worldline_id.as_bytes());
            hasher.update(submission_id);
        }
        RuntimeError::AdmissionCoverageUnestablished {
            worldline_id,
            basis_tick,
        } => {
            hasher.update(b"admission-coverage-unestablished");
            hasher.update(worldline_id.as_bytes());
            hash_worldline_tick(&mut hasher, *basis_tick);
        }
        RuntimeError::IngressIdentityAmbiguous {
            original_submission_id,
            separated_submission_id,
        } => {
            hasher.update(b"ingress-identity-ambiguous");
            hasher.update(original_submission_id);
            hasher.update(separated_submission_id);
        }
        RuntimeError::OriginalIngressIdentityUnverifiable {
            head_key,
            original_ingress_id,
        } => {
            hasher.update(b"original-ingress-identity-unverifiable");
            hasher.update(head_key.worldline_id.as_bytes());
            hasher.update(head_key.head_id.as_bytes());
            hasher.update(original_ingress_id);
        }
        RuntimeError::IngressIdentityAlias { submission_id } => {
            hasher.update(b"ingress-identity-alias");
            hasher.update(submission_id);
        }
        RuntimeError::OriginalCausalIdentityNotAdmissible {
            head_key,
            ingress_id,
        } => {
            hasher.update(b"original-causal-identity-not-admissible");
            hasher.update(head_key.worldline_id.as_bytes());
            hasher.update(head_key.head_id.as_bytes());
            hasher.update(ingress_id);
        }
        RuntimeError::UnknownIntentSubmission(submission_id) => {
            hasher.update(b"unknown-intent-submission");
            hasher.update(submission_id);
        }
        RuntimeError::TicketedIngressSubmissionMismatch(submission_id) => {
            hasher.update(b"ticketed-ingress-submission-mismatch");
            hasher.update(submission_id);
        }
        RuntimeError::TicketedIngressAlreadyStaged(submission_id) => {
            hasher.update(b"ticketed-ingress-already-staged");
            hasher.update(submission_id);
        }
        RuntimeError::MalformedInstalledContractIntent => {
            hasher.update(b"malformed-installed-contract-intent");
        }
        RuntimeError::InstalledContractIntentKindMismatch { expected, actual } => {
            hasher.update(b"installed-contract-intent-kind-mismatch");
            hasher.update(expected.as_hash());
            hasher.update(actual.as_hash());
        }
        RuntimeError::UnsupportedInstalledContractMutation { op_id } => {
            hasher.update(b"unsupported-installed-contract-mutation");
            hasher.update(&op_id.to_le_bytes());
        }
        RuntimeError::UnsupportedInstalledProviderContractMutation { op_id } => {
            hasher.update(b"unsupported-installed-provider-contract-mutation");
            hasher.update(&op_id.to_le_bytes());
        }
        RuntimeError::TicketedIngressDuplicateRuntimeIngress {
            head_key,
            ingress_id,
        } => {
            hasher.update(b"ticketed-ingress-duplicate-runtime-ingress");
            hash_writer_head_key(&mut hasher, head_key);
            hasher.update(ingress_id);
        }
        RuntimeError::SchedulerRuntimeFaultActive(fault_id) => {
            hasher.update(b"scheduler-runtime-fault-active");
            hasher.update(fault_id.as_bytes());
        }
        RuntimeError::UnknownSchedulerFault(fault_id) => {
            hasher.update(b"unknown-scheduler-fault");
            hasher.update(fault_id.as_bytes());
        }
        RuntimeError::SchedulerFaultAlreadyResolved(fault_id) => {
            hasher.update(b"scheduler-fault-already-resolved");
            hasher.update(fault_id.as_bytes());
        }
        RuntimeError::SchedulerFaultGenerationOverflow => {
            hasher.update(b"scheduler-fault-generation-overflow");
        }
    }
    hasher.finalize().into()
}

fn scheduler_panic_cause_digest(payload: &(dyn std::any::Any + Send)) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.scheduler-fault-cause.panic");
    if let Some(message) = payload.downcast_ref::<&str>() {
        hasher.update(b"str");
        hasher.update(message.as_bytes());
    } else if let Some(message) = payload.downcast_ref::<String>() {
        hasher.update(b"string");
        hasher.update(message.as_bytes());
    } else {
        hasher.update(b"opaque");
    }
    hasher.finalize().into()
}

// =============================================================================
// StepRecord
// =============================================================================

/// Record of a single head commit during a SuperTick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRecord {
    /// The head that was stepped.
    pub head_key: WriterHeadKey,
    /// Number of ingress envelopes admitted for this commit.
    pub admitted_count: usize,
    /// The worldline tick after this step.
    pub worldline_tick_after: WorldlineTick,
    /// Runtime cycle stamp that produced this commit.
    pub commit_global_tick: GlobalTick,
    /// Resulting graph state root after the commit.
    pub state_root: Hash,
    /// Resulting commit hash after the commit.
    pub commit_hash: Hash,
}

// =============================================================================
// SchedulerCoordinator
// =============================================================================

/// What one turn of a pass offers a head.
#[derive(Clone, Copy)]
enum HeadTurn {
    /// The work of the category whose turn it is.
    First,
    /// The Actions behind `last`, after a turn whose `evaluated` Actions were
    /// all void.
    #[cfg(feature = "trusted_runtime")]
    BehindVoid { last: Hash, evaluated: usize },
    /// The work that is not an Action, after turns whose Actions were all void.
    #[cfg(feature = "trusted_runtime")]
    OtherWork,
}

/// Coordinator for worldline-aware serial canonical scheduling.
pub struct SchedulerCoordinator;

impl SchedulerCoordinator {
    /// Executes one SuperTick: admits inbox work in canonical head order and
    /// commits each non-empty head against its worldline frontier.
    ///
    /// In the admission-law vocabulary, `super_tick()` is the single place
    /// where Echo judges ingress claims at bounded sites under engine-defined
    /// deterministic policy. The current runtime still derives bounded sites
    /// from rule footprints and commits policy identity through the emitted
    /// patch/shell family, but it does not introduce a second execution model.
    ///
    /// The SuperTick is failure-atomic with respect to runtime state: if any
    /// head commit fails, all prior runtime and provenance mutations from this
    /// pass are discarded and both subsystems are restored to their
    /// pre-SuperTick state.
    ///
    /// # Panics
    ///
    /// Re-raises any panic from rule execution after restoring the runtime to
    /// its pre-SuperTick state.
    pub fn super_tick(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        engine: &mut Engine,
    ) -> Result<Vec<StepRecord>, RuntimeError> {
        Self::super_tick_inner(runtime, provenance, engine, None)
            .map(|(records, _operation_outcomes, _correlations, _undo, _attempts)| records)
    }

    /// Restores the runtime and provenance to their state before a completed
    /// SuperTick.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn undo_super_tick(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        mut undo: SuperTickUndo,
    ) {
        runtime.rollback_receipt_correlations(&mut undo.receipt_correlations);
        runtime.restore(undo.runtime_before, &undo.attempted_ingress);
        provenance.restore(&undo.provenance_before);
    }

    /// Executes one scheduler pass with runtime-admitted executable-operation
    /// Actions available to Tick construction. The returned undo handle
    /// retracts the pass if the caller cannot make it durable.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn super_tick_with_echo_operation_actions_v1(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        engine: &mut Engine,
        operation_actions: &BTreeMap<Hash, AdmittedEchoOperationInvocation>,
        evaluation_authority: &EchoOperationEvaluationAuthorityV1,
    ) -> Result<SuperTickResultV1, RuntimeError> {
        Self::super_tick_inner(
            runtime,
            provenance,
            engine,
            Some((operation_actions, evaluation_authority)),
        )
    }

    fn super_tick_inner(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        engine: &mut Engine,
        #[cfg(feature = "trusted_runtime")] operation_actions: Option<(
            &BTreeMap<Hash, AdmittedEchoOperationInvocation>,
            &EchoOperationEvaluationAuthorityV1,
        )>,
        #[cfg(not(feature = "trusted_runtime"))] _operation_actions: Option<()>,
    ) -> Result<SuperTickResultV1, RuntimeError> {
        if let Some(fault_id) = runtime.runtime_fault {
            return Err(RuntimeError::SchedulerRuntimeFaultActive(fault_id));
        }
        runtime.refresh_runnable();

        let mut records = Vec::new();
        #[cfg(feature = "trusted_runtime")]
        let mut operation_outcomes = Vec::new();
        #[cfg(not(feature = "trusted_runtime"))]
        let operation_outcomes = Vec::new();
        #[cfg(feature = "trusted_runtime")]
        let mut action_attempts = Vec::new();
        #[cfg(not(feature = "trusted_runtime"))]
        let action_attempts = Vec::new();
        let mut committed_correlations = Vec::new();
        let keys: Vec<WriterHeadKey> = runtime.runnable.iter().copied().collect();
        let next_global_tick = if let Some(next) = runtime.global_tick.checked_increment() {
            next
        } else {
            let run_id = derive_scheduler_run_id(runtime.global_tick, &keys);
            let cause_digest = scheduler_error_cause_digest(&RuntimeError::GlobalTickOverflow);
            runtime.record_scheduler_runtime_fault(run_id, cause_digest)?;
            return Err(RuntimeError::GlobalTickOverflow);
        };
        let run_id = derive_scheduler_run_id(next_global_tick, &keys);

        for key in &keys {
            let head = runtime
                .heads
                .get(key)
                .ok_or(RuntimeError::UnknownHead(*key))?;
            if !head.inbox().can_admit() {
                continue;
            }

            let frontier = runtime
                .worldlines
                .get(&key.worldline_id)
                .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
            if frontier.frontier_tick() == WorldlineTick::MAX {
                let err = RuntimeError::FrontierTickOverflow(key.worldline_id);
                let cause_digest = scheduler_error_cause_digest(&err);
                runtime.record_scheduler_head_fault(run_id, *key, cause_digest)?;
                return Err(err);
            }
        }

        let mut runtime_before = runtime.checkpoint_for(&keys)?;
        let mut attempted_ingress = AttemptedIngress::new();
        let mut receipt_correlation_rollback = ReceiptCorrelationRollback::default();
        let provenance_before: ProvenanceCheckpoint =
            provenance.checkpoint_for(keys.iter().map(|key| key.worldline_id))?;

        // One turn for each head. A turn whose Actions are all void records
        // nothing. If the whole pass records nothing, the parity of the global
        // tick stays, and void work would keep the other work of these heads
        // waiting. So each of them goes on, first with the Actions behind the
        // void ones and then with that work, until one records. If the pass has
        // a record, the tick moves and the parity serves the other work next. A
        // second record here would make a filesystem log undo the pass, and each
        // one after it.
        let mut heads = keys.iter();
        let mut late_turns: VecDeque<(&WriterHeadKey, HeadTurn)> = VecDeque::new();
        loop {
            let (key, turn) = if let Some(key) = heads.next() {
                (key, HeadTurn::First)
            } else {
                let recorded = !records.is_empty() || !action_attempts.is_empty();
                match late_turns.pop_front() {
                    Some(late) if !recorded => late,
                    _ => break,
                }
            };
            // Only a turn of Actions can be void.
            #[cfg(not(feature = "trusted_runtime"))]
            let HeadTurn::First = turn;
            #[cfg(feature = "trusted_runtime")]
            let partition_parent_global_tick = runtime.global_tick;
            let inbox = runtime
                .heads
                .inbox_mut(key)
                .ok_or(RuntimeError::UnknownHead(*key))?;
            #[cfg(feature = "trusted_runtime")]
            let mut admitted = match turn {
                HeadTurn::First if operation_actions.is_some() => inbox.admit_partitioned(
                    crate::echo_operation::echo_operation_action_intent_kind_v1(),
                    crate::echo_operation::ACTION_BATCH_CANDIDATE_LIMIT_V1,
                    partition_parent_global_tick,
                ),
                HeadTurn::First => inbox.admit(),
                HeadTurn::BehindVoid { last, evaluated } => inbox.admit_partition_after(
                    crate::echo_operation::echo_operation_action_intent_kind_v1(),
                    &last,
                    crate::echo_operation::ACTION_BATCH_CANDIDATE_LIMIT_V1
                        .saturating_sub(evaluated),
                ),
                HeadTurn::OtherWork => inbox.admit_outside_partition(
                    crate::echo_operation::echo_operation_action_intent_kind_v1(),
                ),
            };
            #[cfg(not(feature = "trusted_runtime"))]
            let admitted = inbox.admit();

            if admitted.is_empty() {
                #[cfg(feature = "trusted_runtime")]
                if let HeadTurn::BehindVoid { .. } = turn {
                    late_turns.push_front((key, HeadTurn::OtherWork));
                }
                continue;
            }
            // The units this pass committed before this one: an attempt is
            // written after them and before later ones (C016 N1 rule 9).
            #[cfg(feature = "trusted_runtime")]
            let commits_before = records.len();
            #[cfg(feature = "trusted_runtime")]
            let attempts_before = action_attempts.len();

            let outcome = catch_unwind(AssertUnwindSafe(
                || -> Result<Option<StepRecord>, RuntimeError> {
                    // Void attempts of this head's batch: carried forward unsettled
                    // and returned to the inbox, so they stay pending (C014 K3
                    // step 6; C003 Table 22, "Void only").
                    #[cfg(feature = "trusted_runtime")]
                    let mut void_ingress: Vec<Hash> = Vec::new();
                    let worldline_tick = runtime
                        .worldlines
                        .get(&key.worldline_id)
                        .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?
                        .frontier_tick();
                    let parents = provenance.tip_ref(key.worldline_id)?.into_iter().collect();

                    #[cfg(feature = "trusted_runtime")]
                    // `HeadInbox::admit_partitioned` guarantees that one admitted
                    // batch contains either executable-operation Actions or
                    // non-Action work, never both. Inspecting the first member is
                    // therefore a batch classification, not a positional guess.
                    let executable_action_batch = admitted.first().is_some_and(|envelope| {
                        crate::echo_operation::echo_operation_action_invocation_bytes_v1(envelope)
                            .is_some()
                    });
                    #[cfg(feature = "trusted_runtime")]
                    let (snapshot, patch, receipt) = if executable_action_batch {
                        #[cfg(any(test, feature = "host_test"))]
                        if runtime.take_echo_operation_action_tick_construction_failure_for_test() {
                            return Err(RuntimeError::EchoOperationCommit(
                                EchoOperationCommitErrorV1::InjectedTickConstructionFailure,
                            ));
                        }
                        let Some((admitted_actions, evaluation_authority)) = operation_actions
                        else {
                            return Err(RuntimeError::EchoOperationActionAdmissionMissing(
                                admitted[0].ingress_id(),
                            ));
                        };
                        let mut candidates = Vec::with_capacity(admitted.len());
                        // Nothing in this loop changes the frontier, so its basis
                        // is resolved once, at the first Action that needs it.
                        let mut frontier_basis = None;
                        // Slots written since each stale origin, computed once per
                        // origin in this Tick and shared by its Actions (#837).
                        let mut written_since = BTreeMap::new();
                        // C016 N6-b: whether the frozen admitted unit holds a
                        // bounded read, decided before evaluation; and each
                        // member's binding fields for an attempt record (N1).
                        let mut unit_holds_bounded_read = false;
                        let mut unit_members = BTreeMap::new();
                        // Admitted effects with their selected keys (#1258).
                        let mut effects = Vec::new();
                        // A void member does not use up the budget: a later id joins
                        // the unit in its place, so the batch is read by index. The
                        // unit is then one that a larger budget admits, and one pass
                        // never evaluates more than a batch (flyingrobots/echo#1834).
                        // A first turn whose members are all void does not grow: the
                        // unit would add a record to a pass that may get one from
                        // another head. It goes on in a late turn.
                        let evaluated_before = match turn {
                            HeadTurn::BehindVoid { evaluated, .. } => evaluated,
                            HeadTurn::First | HeadTurn::OtherWork => 0,
                        };
                        let (mut next_member, mut void_members, mut replaced) = (0, 0, 0);
                        loop {
                            if next_member == admitted.len()
                                && replaced < void_members
                                && (void_members < next_member || evaluated_before > 0)
                                && evaluated_before + next_member
                                    < crate::echo_operation::ACTION_BATCH_CANDIDATE_LIMIT_V1
                            {
                                replaced += 1;
                                if let Some(last) = admitted.last().map(IngressEnvelope::ingress_id)
                                {
                                    let next = runtime
                                        .heads
                                        .inbox_mut(key)
                                        .ok_or(RuntimeError::UnknownHead(*key))?
                                        .admit_partition_after(
                                            crate::echo_operation::echo_operation_action_intent_kind_v1(),
                                            &last,
                                            1,
                                        );
                                    admitted.extend(next);
                                }
                            }
                            let Some(envelope) = admitted.get(next_member) else {
                                break;
                            };
                            next_member += 1;
                            let ingress_id = envelope.ingress_id();
                            let submission_id = runtime
                                .witnessed_submission_id_for_target(*key, ingress_id)
                                .ok_or(RuntimeError::EchoOperationActionAdmissionMissing(
                                    ingress_id,
                                ))?;
                            let admitted_action = admitted_actions.get(&submission_id).ok_or(
                                RuntimeError::EchoOperationActionAdmissionMissing(ingress_id),
                            )?;
                            unit_holds_bounded_read |= admitted_action.is_bounded_read();
                            let member_binding =
                                crate::echo_operation::SchedulerActionAttemptMemberV1::bind(
                                    submission_id,
                                    ingress_id,
                                    admitted_action,
                                    runtime.ticketed_runtime_ingress_for_target(*key, ingress_id),
                                );
                            // An effect is not prepared here: the selection
                            // pass below decides whether it is evaluated. Its
                            // keys were selected at admission; a package that
                            // changed since yields no keys, and the effect is
                            // refused alone as `PackageChanged` (#1258).
                            if admitted_action.is_edict_effect() {
                                unit_members.insert(ingress_id, member_binding);
                                effects.push(crate::echo_operation::TickEffectMemberV1 {
                                    submission_id,
                                    ingress_id,
                                    scope: admitted_action
                                        .settlement_scope(
                                            runtime
                                                .worldlines
                                                .get(&key.worldline_id)
                                                .ok_or(RuntimeError::UnknownWorldline(
                                                    key.worldline_id,
                                                ))?
                                                .state()
                                                .root()
                                                .warp_id,
                                        )
                                        .ok_or(RuntimeError::Strand(
                                            StrandError::InvariantViolation(
                                                "an effect settles under its synthetic scope",
                                            ),
                                        ))?,
                                    admitted: admitted_action,
                                    keys: crate::echo_operation::tick_effect_keys_v1(
                                        engine.installed_echo_operation_package(
                                            admitted_action.package_id(),
                                        ),
                                        admitted_action,
                                    ),
                                });
                                continue;
                            }
                            #[cfg(any(test, feature = "host_test"))]
                            let injected_void = admitted_action.is_bounded_read()
                                && runtime.take_bounded_read_void_for_test();
                            unit_members.insert(ingress_id, member_binding);
                            let frontier_basis = match frontier_basis {
                                Some(frontier_basis) => frontier_basis,
                                None => *frontier_basis.insert(
                                    resolve_echo_operation_frontier_basis_v1(
                                        runtime, provenance, *key,
                                    )?,
                                ),
                            };
                            let current_basis = frontier_basis.evaluation_basis(
                                admitted_action.evaluation_basis().application_basis(),
                            );
                            let state = runtime
                                .worldlines
                                .get(&key.worldline_id)
                                .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?
                                .state();
                            let preparation = crate::echo_operation::prepare_operation_v1(
                            engine.installed_echo_operation_package(admitted_action.package_id()),
                            admitted_action.clone(),
                            current_basis,
                            state,
                            engine.echo_operation_policy_id(),
                            evaluation_authority,
                            // Only a stale Action needs its origin corroborated.
                            admitted_action.evaluation_basis() != current_basis
                                && crate::echo_operation::admitted_origin_corroborated_v1(
                                    provenance,
                                    admitted_action,
                                    written_since
                                        .entry(admitted_action.evaluation_basis().worldline_tick())
                                        .or_insert_with_key(|origin| {
                                            crate::echo_operation::echo_operation_written_slots_v1(
                                                provenance,
                                                key.worldline_id,
                                                *origin,
                                                current_basis.worldline_tick(),
                                            )
                                        })
                                        .as_ref(),
                                ),
                        );
                            #[cfg(any(test, feature = "host_test"))]
                            let preparation = if injected_void {
                                crate::echo_operation::prepare_operation_with_host_allocation_failure_v1(
                                    engine.installed_echo_operation_package(
                                        admitted_action.package_id(),
                                    ),
                                    admitted_action.clone(),
                                    current_basis,
                                    state,
                                    engine.echo_operation_policy_id(),
                                    evaluation_authority,
                                )
                            } else {
                                preparation
                            };

                            if let crate::echo_operation::EchoOperationPreparationV1::Void(_) =
                                preparation
                            {
                                void_members += 1;
                            }
                            candidates.push(SchedulerEchoOperationCandidateV1 {
                                submission_id,
                                ingress_id,
                                scope: admitted_action
                                    .settlement_scope(state.root().warp_id)
                                    .ok_or(RuntimeError::Strand(
                                        StrandError::InvariantViolation(
                                            "admitted fixed Action lacks its anchor",
                                        ),
                                    ))?,
                                rule_id: admitted_action.installed_operation_id().as_hash(),
                                preparation,
                            });
                        }
                        let (candidates, carried) =
                            crate::echo_operation::settlement::carry_void_forward_v1(candidates);
                        void_ingress = carried.iter().map(|(ingress, _)| *ingress).collect();
                        let void_causes = carried.into_iter().collect::<BTreeMap<_, _>>();
                        // Ruling C021 (#1258): the selection pass over the
                        // fixed candidates and the effects, then the
                        // evaluation of exactly the selected effects on the
                        // frozen parent. Settlement decides each effect.
                        let mut candidates = candidates;
                        if !effects.is_empty() {
                            let frontier = runtime
                                .worldlines
                                .get(&key.worldline_id)
                                .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                            let parent = match frontier_basis {
                                Some(parent) => parent,
                                None => resolve_echo_operation_frontier_basis_v1(
                                    runtime, provenance, *key,
                                )?,
                            };
                            frontier_basis = Some(parent);
                            let effect_candidates = crate::echo_operation::run_tick_effect_pass_v1(
                                engine,
                                frontier,
                                &parent,
                                &candidates,
                                effects,
                            )?;
                            candidates.extend(effect_candidates);
                        }
                        // C003: a unit in which nothing is settled is not a commit:
                        // no patch, and neither the parent nor the frontier
                        // position advances. Its void attempts stay pending, and
                        // an all-void unit records nothing (C016 N6-b).
                        if candidates.is_empty() {
                            let inbox = runtime
                                .heads
                                .inbox_mut(key)
                                .ok_or(RuntimeError::UnknownHead(*key))?;
                            for envelope in &admitted {
                                inbox.ingest(envelope.clone());
                            }
                            return Ok(None);
                        }
                        let settlement = {
                            let frontier = runtime
                                .worldlines
                                .frontier_mut(&key.worldline_id)
                                .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                            // The frontier is as it was when its basis was
                            // resolved, so that root is the root before commit.
                            let state_root_before = frontier_basis.map_or_else(
                                || frontier.state().state_root(),
                                EchoOperationFrontierBasisV1::state_root,
                            );
                            crate::echo_operation::settlement::settle_action_batch_v1(
                                candidates,
                                *key,
                                frontier.state_mut(),
                                runtime_before.state_journal_mut(key.worldline_id)?,
                                state_root_before,
                                next_global_tick,
                                engine.echo_operation_policy_id(),
                                unit_holds_bounded_read,
                            )?
                        };
                        let material = match settlement {
                            crate::echo_operation::EchoOperationActionBatchSettlementV1::Commit(
                                material,
                            ) => material,
                            // C016 N6-b and N1: no commit. The parent and the
                            // frontier stay; the unit's members are recorded
                            // in one attempt record, which the host sequences,
                            // writes and publishes. Void members stay pending.
                            crate::echo_operation::EchoOperationActionBatchSettlementV1::NoCommit(
                                decided,
                            ) => {
                                let parent = frontier_basis.ok_or(RuntimeError::Strand(
                                    StrandError::InvariantViolation(
                                        "a decided Action unit resolved its frontier basis",
                                    ),
                                ))?;
                                // An aborted unit's pending members return to
                                // the inbox with its void ones; the next
                                // eligible Tick evaluates them again (C016 N3).
                                void_ingress.extend(
                                    decided
                                        .iter()
                                        .filter(|(_, _, decision)| decision.is_pending())
                                        .map(|(_, ingress_id, _)| *ingress_id),
                                );
                                action_attempts.push(
                                    crate::echo_operation::SchedulerActionAttemptV1::assemble(
                                        commits_before,
                                        *key,
                                        parent.commit_id(),
                                        parent.worldline_tick(),
                                        next_global_tick,
                                        unit_members,
                                        decided,
                                        &void_causes,
                                    )
                                    .map_err(RuntimeError::EchoOperationCommit)?,
                                );
                                let inbox = runtime
                                    .heads
                                    .inbox_mut(key)
                                    .ok_or(RuntimeError::UnknownHead(*key))?;
                                for envelope in &admitted {
                                    if void_ingress.contains(&envelope.ingress_id()) {
                                        inbox.ingest(envelope.clone());
                                    }
                                }
                                return Ok(None);
                            }
                        };
                        // Effects deferred in a committing unit stay pending.
                        void_ingress.extend(material.pending.iter().copied());
                        let mut observations = material.observations;
                        operation_outcomes.extend(material.outcomes.into_iter().map(
                            |(submission_id, outcome)| {
                                let observation = observations.remove(&submission_id);
                                (submission_id, outcome, observation)
                            },
                        ));
                        (material.snapshot, material.patch, material.tick_receipt)
                    } else {
                        let CommitOutcome {
                            snapshot,
                            patch,
                            receipt,
                        } = {
                            let frontier = runtime
                                .worldlines
                                .frontier_mut(&key.worldline_id)
                                .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                            // The engine rewrites the graph outside the journal.
                            // The commit's touch log is its undo record, handed to
                            // the journal once the commit stands.
                            #[cfg(feature = "application_root_shadow")]
                            let application_root_was_current =
                                frontier.state().application_root_is_current();
                            let (outcome, touches) = engine
                                .commit_attributed_with_state(
                                    frontier.state_mut(),
                                    &admitted,
                                    &admitted_submission_ids(*key, &admitted),
                                )
                                .map_err(RuntimeError::from)?;
                            // An application-profile commit already advanced the trie.
                            #[cfg(feature = "application_root_shadow")]
                            if !frontier.state().application_root_is_current() {
                                frontier.state_mut().advance_application_root(
                                    application_root_was_current,
                                    outcome.patch.ops(),
                                    outcome.patch.out_slots(),
                                );
                            }
                            runtime_before
                                .state_journal_mut(key.worldline_id)?
                                .push_touches(touches);
                            outcome
                        };
                        (snapshot, patch, receipt)
                    };
                    #[cfg(not(feature = "trusted_runtime"))]
                    let CommitOutcome {
                        snapshot,
                        patch,
                        receipt,
                    } = {
                        let frontier = runtime
                            .worldlines
                            .frontier_mut(&key.worldline_id)
                            .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                        // The engine rewrites the graph outside the journal.
                        // The commit's touch log is its undo record, handed to
                        // the journal once the commit stands.
                        #[cfg(feature = "application_root_shadow")]
                        let application_root_was_current =
                            frontier.state().application_root_is_current();
                        let (outcome, touches) = engine
                            .commit_attributed_with_state(
                                frontier.state_mut(),
                                &admitted,
                                &admitted_submission_ids(*key, &admitted),
                            )
                            .map_err(RuntimeError::from)?;
                        // An application-profile commit already advanced the trie.
                        #[cfg(feature = "application_root_shadow")]
                        if !frontier.state().application_root_is_current() {
                            frontier.state_mut().advance_application_root(
                                application_root_was_current,
                                outcome.patch.ops(),
                                outcome.patch.out_slots(),
                            );
                        }
                        runtime_before
                            .state_journal_mut(key.worldline_id)?
                            .push_touches(touches);
                        outcome
                    };
                    let tick_receipt_digest = receipt.digest();
                    // The envelopes this unit settles; a void attempt is neither
                    // committed ingress nor correlated with the commit.
                    #[cfg(feature = "trusted_runtime")]
                    let (admitted, void_envelopes): (
                        Vec<IngressEnvelope>,
                        Vec<IngressEnvelope>,
                    ) = admitted
                        .iter()
                        .cloned()
                        .partition(|envelope| !void_ingress.contains(&envelope.ingress_id()));

                    let (state_root, worldline_tick_after) = {
                        let frontier = runtime
                            .worldlines
                            .frontier_mut(&key.worldline_id)
                            .ok_or(RuntimeError::UnknownWorldline(key.worldline_id))?;
                        let outputs = frontier
                            .state()
                            .last_materialization()
                            .iter()
                            .map(|channel| (channel.channel, channel.data.clone()))
                            .collect();
                        let worldline_patch = crate::worldline::WorldlineTickPatchV1 {
                            header: crate::worldline::WorldlineTickHeaderV1 {
                                commit_global_tick: next_global_tick,
                                policy_id: patch.policy_id(),
                                rule_pack_id: patch.rule_pack_id(),
                                plan_digest: snapshot.plan_digest,
                                decision_digest: snapshot.decision_digest,
                                rewrites_digest: snapshot.rewrites_digest,
                            },
                            warp_id: snapshot.root.warp_id,
                            ops: patch.ops().to_vec(),
                            in_slots: patch.in_slots().to_vec(),
                            out_slots: patch.out_slots().to_vec(),
                            patch_digest: patch.digest(),
                        };
                        let entry = ProvenanceEntry::local_commit(
                            key.worldline_id,
                            worldline_tick,
                            next_global_tick,
                            *key,
                            parents,
                            crate::worldline::HashTriplet {
                                state_root: snapshot.state_root,
                                patch_digest: snapshot.patch_digest,
                                commit_hash: snapshot.hash,
                            },
                            worldline_patch,
                            outputs,
                            Vec::new(),
                        )
                        .with_tick_receipt(receipt);
                        provenance.append_local_commit(entry)?;
                        let newly_committed_ingress: Vec<Hash> = admitted
                            .iter()
                            .map(IngressEnvelope::ingress_id)
                            .filter(|ingress_id| {
                                !frontier.state().contains_committed_ingress(key, ingress_id)
                            })
                            .collect();
                        // Journal before inserting: an unwind between the two steps
                        // can then name only ids that were absent at the checkpoint.
                        attempted_ingress
                            .entry(key.worldline_id)
                            .or_default()
                            .extend(
                                newly_committed_ingress
                                    .iter()
                                    .map(|ingress_id| (*key, *ingress_id)),
                            );
                        frontier
                            .state_mut()
                            .record_committed_ingress(*key, newly_committed_ingress);
                        let worldline_tick_after = frontier
                            .advance_tick()
                            .ok_or(RuntimeError::FrontierTickOverflow(key.worldline_id))?;
                        (snapshot.state_root, worldline_tick_after)
                    };
                    committed_correlations.extend(runtime.record_receipt_correlations(
                        &admitted,
                        ReceiptCorrelationCommitContext {
                            head_key: *key,
                            commit_global_tick: next_global_tick,
                            worldline_tick_after,
                            tick_receipt_digest,
                            commit_hash: snapshot.hash,
                        },
                        &mut receipt_correlation_rollback,
                    )?);

                    #[cfg(feature = "trusted_runtime")]
                    if !void_envelopes.is_empty() {
                        let inbox = runtime
                            .heads
                            .inbox_mut(key)
                            .ok_or(RuntimeError::UnknownHead(*key))?;
                        for envelope in void_envelopes {
                            inbox.ingest(envelope);
                        }
                    }

                    Ok(Some(StepRecord {
                        head_key: *key,
                        admitted_count: admitted.len(),
                        worldline_tick_after,
                        commit_global_tick: next_global_tick,
                        state_root,
                        commit_hash: snapshot.hash,
                    }))
                },
            ));

            let record = match outcome {
                Ok(Ok(Some(record))) => record,
                Ok(Ok(None)) => {
                    #[cfg(feature = "trusted_runtime")]
                    if action_attempts.len() == attempts_before {
                        match (turn, admitted.last()) {
                            (HeadTurn::First, Some(last)) => late_turns.push_back((
                                key,
                                HeadTurn::BehindVoid {
                                    last: last.ingress_id(),
                                    evaluated: admitted.len(),
                                },
                            )),
                            (HeadTurn::BehindVoid { .. }, _) => {
                                late_turns.push_front((key, HeadTurn::OtherWork));
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                Ok(Err(err)) => {
                    let scope = scheduler_fault_scope_for_error(*key, &err);
                    let cause_digest = scheduler_error_cause_digest(&err);
                    runtime.rollback_receipt_correlations(&mut receipt_correlation_rollback);
                    runtime.restore(runtime_before, &attempted_ingress);
                    provenance.restore(&provenance_before);
                    match scope {
                        SchedulerFaultScope::Head(head_key) => {
                            runtime.record_scheduler_head_fault(run_id, head_key, cause_digest)?;
                        }
                        SchedulerFaultScope::Runtime => {
                            runtime.record_scheduler_runtime_fault(run_id, cause_digest)?;
                        }
                    }
                    return Err(err);
                }
                Err(payload) => {
                    let cause_digest = scheduler_panic_cause_digest(payload.as_ref());
                    runtime.rollback_receipt_correlations(&mut receipt_correlation_rollback);
                    runtime.restore(runtime_before, &attempted_ingress);
                    provenance.restore(&provenance_before);
                    let _ = runtime.record_scheduler_runtime_fault(run_id, cause_digest);
                    resume_unwind(payload);
                }
            };

            records.push(record);
        }

        // The tick counts passes that recorded something. The log then holds
        // every value it takes, and a pass without a record changes nothing
        // that a later decision reads (flyingrobots/echo#1206).
        if !records.is_empty() || !action_attempts.is_empty() {
            runtime.global_tick = next_global_tick;
        }
        Ok((
            records,
            operation_outcomes,
            committed_correlations,
            SuperTickUndo {
                runtime_before,
                provenance_before,
                receipt_correlations: receipt_correlation_rollback,
                attempted_ingress,
            },
            action_attempts,
        ))
    }

    /// Returns the canonical ordering of runnable heads without mutating state.
    #[must_use]
    pub fn peek_order(runtime: &WorldlineRuntime) -> Vec<WriterHeadKey> {
        runtime
            .heads
            .iter()
            .filter_map(|(key, head)| {
                (head.is_admitted()
                    && !head.is_paused()
                    && !runtime.is_runtime_faulted()
                    && !runtime.is_head_faulted(key))
                .then_some(*key)
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::head::{make_head_id, WriterHead};
    use crate::head_inbox::{make_intent_kind, InboxPolicy};
    use crate::playback::{PlaybackMode, SessionId};
    use crate::revelation::{
        ActorId, AdmissionScopeId, AuthorityBinding, AuthorityDomainId, AuthorityDomainRef,
        CausalPosture, OriginId, PostureDerivation, RetentionContractId, RetentionPosture,
        SealStrength, SessionContext,
    };
    use crate::rule::{ConflictPolicy, PatternGraph, RewriteRule};
    use crate::strand::make_strand_id;
    use crate::worldline::WorldlineId;
    use crate::{
        make_node_id, make_type_id, EngineBuilder, GraphStore, GraphView, NodeId, NodeRecord,
    };

    fn wl(n: u8) -> WorldlineId {
        WorldlineId::from_bytes([n; 32])
    }

    fn wt(raw: u64) -> WorldlineTick {
        WorldlineTick::from_raw(raw)
    }

    fn gt(raw: u64) -> GlobalTick {
        GlobalTick::from_raw(raw)
    }

    fn hash(n: u8) -> Hash {
        [n; 32]
    }

    fn test_session_context(
        n: u8,
        default_posture: CausalPosture,
        default_admission_scope: Option<AdmissionScopeId>,
    ) -> SessionContext {
        let origin_id = OriginId::from_bytes([0x40u8.wrapping_add(n); 32]);
        let author_domain = AuthorityDomainRef::new(
            origin_id,
            AuthorityDomainId::from_bytes([0x50u8.wrapping_add(n); 32]),
        );
        SessionContext::new(
            SessionId([0x60u8.wrapping_add(n); 32]),
            origin_id,
            ActorId::from_bytes([0x70u8.wrapping_add(n); 32]),
            author_domain,
            AuthorityBinding::LocalUnbound { origin: origin_id },
            SealStrength::Advisory,
            default_posture,
            default_admission_scope,
            RetentionContractId::from_bytes([0x80u8.wrapping_add(n); 32]),
        )
        .unwrap()
    }

    fn test_retention_posture(n: u8) -> RetentionPosture {
        test_session_context(n, CausalPosture::AuthorOnly, None)
            .retention_posture()
            .unwrap()
    }

    fn empty_engine() -> Engine {
        let mut store = GraphStore::default();
        let root = make_node_id("root");
        store.insert_node(
            root,
            NodeRecord {
                ty: make_type_id("world"),
            },
        );
        EngineBuilder::new(store, root).build()
    }

    fn register_head(
        runtime: &mut WorldlineRuntime,
        worldline_id: WorldlineId,
        label: &str,
        public_inbox: Option<&str>,
        is_default_writer: bool,
        policy: InboxPolicy,
    ) -> WriterHeadKey {
        let key = WriterHeadKey {
            worldline_id,
            head_id: make_head_id(label),
        };
        runtime
            .register_writer_head(WriterHead::with_routing(
                key,
                PlaybackMode::Play,
                policy,
                public_inbox.map(|name| InboxAddress(name.to_owned())),
                is_default_writer,
            ))
            .unwrap();
        key
    }

    fn runtime_store(runtime: &WorldlineRuntime, worldline_id: WorldlineId) -> &crate::GraphStore {
        let frontier = runtime.worldlines.get(&worldline_id).unwrap();
        frontier
            .state()
            .warp_state()
            .store(&frontier.state().root().warp_id)
            .unwrap()
    }

    fn mirrored_provenance(runtime: &WorldlineRuntime) -> ProvenanceService {
        let mut provenance = ProvenanceService::new();
        for (worldline_id, frontier) in runtime.worldlines().iter() {
            provenance
                .register_worldline(*worldline_id, frontier.state())
                .unwrap();
        }
        provenance
    }

    fn commit_one_tick(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        engine: &mut Engine,
        worldline_id: WorldlineId,
        label: &str,
    ) {
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind(label),
                label.as_bytes().to_vec(),
            ))
            .unwrap();
        SchedulerCoordinator::super_tick(runtime, provenance, engine).unwrap();
    }

    fn stage_ticketed_envelope(
        runtime: &mut WorldlineRuntime,
        head_key: WriterHeadKey,
        envelope: IngressEnvelope,
        ticket_digest: Hash,
    ) -> Hash {
        let ingress_id = envelope.ingress_id();
        let submission_id = match runtime.ingest(envelope).unwrap() {
            IngressDisposition::Accepted { submission_id, .. } => submission_id,
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("test envelope must be a new submission")
            }
        };
        let ticketed_ingress_id =
            derive_ticketed_runtime_ingress_id(submission_id, ticket_digest, ingress_id, head_key);
        runtime.ticketed_runtime_ingress.insert(
            ticketed_ingress_id,
            TicketedRuntimeIngressRecord {
                ticketed_ingress_id,
                submission_id,
                ticket_digest,
                ingress_id,
                head_key,
                contract: None,
            },
        );
        runtime
            .ticketed_runtime_ingress_by_submission
            .insert(submission_id, ticketed_ingress_id);
        runtime
            .ticketed_runtime_ingress_by_target
            .insert((head_key, ingress_id), ticketed_ingress_id);
        ticketed_ingress_id
    }

    fn commit_ticketed_envelope(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        engine: &mut Engine,
        head_key: WriterHeadKey,
        envelope: IngressEnvelope,
        ticket_digest: Hash,
    ) -> ReceiptCorrelationRecord {
        let ticketed_ingress_id =
            stage_ticketed_envelope(runtime, head_key, envelope, ticket_digest);

        SchedulerCoordinator::super_tick(runtime, provenance, engine).unwrap();
        runtime
            .receipt_correlation_for_ticketed_ingress(&ticketed_ingress_id)
            .expect("successful ticketed tick must record a receipt correlation")
            .clone()
    }

    #[test]
    fn receipt_correlation_indexes_resolve_exact_refs_and_complete_current_basis() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(12);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let ticketed_a = stage_ticketed_envelope(
            &mut runtime,
            head_key,
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"basis-a".to_vec(),
            ),
            hash(81),
        );
        let ticketed_b = stage_ticketed_envelope(
            &mut runtime,
            head_key,
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"basis-b".to_vec(),
            ),
            hash(82),
        );
        let mut provenance = mirrored_provenance(&runtime);

        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        let correlation_a = runtime
            .receipt_correlation_for_ticketed_ingress(&ticketed_a)
            .unwrap()
            .clone();
        let correlation_b = runtime
            .receipt_correlation_for_ticketed_ingress(&ticketed_b)
            .unwrap()
            .clone();
        assert_eq!(
            (
                correlation_a.causal_receipt_ref.worldline_id,
                correlation_a.worldline_tick_after,
                correlation_a.commit_hash,
            ),
            (
                correlation_b.causal_receipt_ref.worldline_id,
                correlation_b.worldline_tick_after,
                correlation_b.commit_hash,
            )
        );

        let mut basis_refs = runtime
            .receipt_correlations_for_current_basis(
                worldline_id,
                correlation_a.worldline_tick_after,
                correlation_a.commit_hash,
            )
            .map(|correlation| correlation.causal_receipt_ref)
            .collect::<Vec<_>>();
        basis_refs.sort_unstable();
        let mut expected_refs = vec![
            correlation_a.causal_receipt_ref,
            correlation_b.causal_receipt_ref,
        ];
        expected_refs.sort_unstable();
        assert_eq!(basis_refs, expected_refs);
        assert_eq!(
            runtime
                .receipt_correlation_for_receipt_ref(&correlation_a.causal_receipt_ref)
                .map(|correlation| correlation.ticketed_ingress_id),
            Some(ticketed_a)
        );
        assert_eq!(
            runtime
                .receipt_correlation_for_receipt_ref(&correlation_b.causal_receipt_ref)
                .map(|correlation| correlation.ticketed_ingress_id),
            Some(ticketed_b)
        );
        assert!(runtime
            .receipt_correlations_for_current_basis(
                worldline_id,
                correlation_a.worldline_tick_after,
                hash(83),
            )
            .next()
            .is_none());
    }

    #[test]
    fn receipt_correlation_admission_rejects_conflicting_index_occupancy() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(13);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"index-conflict".to_vec(),
        );
        let ticketed_ingress_id =
            stage_ticketed_envelope(&mut runtime, head_key, envelope.clone(), hash(91));
        let ticketed = runtime
            .ticketed_runtime_ingress(&ticketed_ingress_id)
            .unwrap();
        let context = ReceiptCorrelationCommitContext {
            head_key,
            commit_global_tick: gt(1),
            worldline_tick_after: wt(1),
            tick_receipt_digest: hash(92),
            commit_hash: hash(93),
        };
        let causal_receipt_ref = CausalTickReceiptRef {
            worldline_id,
            worldline_tick_after: context.worldline_tick_after,
            commit_global_tick: context.commit_global_tick,
            commit_hash: context.commit_hash,
            submission_id: ticketed.submission_id,
            ticket_digest: ticketed.ticket_digest,
            receipt_content_digest: context.tick_receipt_digest,
        };
        let current_basis = (
            worldline_id,
            context.worldline_tick_after,
            context.commit_hash,
        );
        let mut rollback = ReceiptCorrelationRollback::default();

        runtime
            .receipt_correlation_by_receipt_ref
            .insert(causal_receipt_ref, hash(94));
        assert!(matches!(
            runtime.record_receipt_correlations(
                std::slice::from_ref(&envelope),
                context,
                &mut rollback,
            ),
            Err(RuntimeError::ReceiptCorrelationReplayMismatch(digest))
                if digest == causal_receipt_ref.identity_digest()
        ));

        runtime.receipt_correlation_by_receipt_ref.clear();
        runtime
            .receipt_correlations_by_current_basis
            .entry(current_basis)
            .or_default()
            .insert(ticketed_ingress_id);
        assert!(matches!(
            runtime.record_receipt_correlations(
                std::slice::from_ref(&envelope),
                context,
                &mut rollback,
            ),
            Err(RuntimeError::ReceiptCorrelationReplayMismatch(digest))
                if digest == causal_receipt_ref.identity_digest()
        ));
        assert!(rollback.entries.is_empty());
        assert_eq!(runtime.receipt_correlation_count(), 0);
    }

    fn runtime_marker_matches(view: GraphView<'_>, scope: &NodeId) -> bool {
        matches!(
            view.node_attachment(scope),
            Some(crate::AttachmentValue::Atom(payload)) if payload.bytes.as_ref() == b"commit-a"
        )
    }

    fn runtime_panic_matches(view: GraphView<'_>, scope: &NodeId) -> bool {
        matches!(
            view.node_attachment(scope),
            Some(crate::AttachmentValue::Atom(payload)) if payload.bytes.as_ref() == b"panic-b"
        )
    }

    const TOY_INCREMENT_OP_ID: u32 = 1001;
    const TOY_INCREMENT_VARS: &[u8] = b"amount=42";
    const TOY_INCREMENT_RESULT_BYTES: &[u8] = b"value=42";
    const TOY_INCREMENT_RESULT_TYPE: &str = "test/toy-counter/increment-result";
    const TOY_INCREMENT_RESULT_EDGE_TYPE: &str = "test/toy-counter/increment-result-edge";

    fn toy_increment_result_node_id(scope: &NodeId) -> NodeId {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"test.toy-counter.increment.result.node");
        hasher.update(scope.as_bytes());
        NodeId(hasher.finalize().into())
    }

    fn toy_increment_result_edge_id(scope: &NodeId, result: &NodeId) -> crate::EdgeId {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"test.toy-counter.increment.result.edge");
        hasher.update(scope.as_bytes());
        hasher.update(result.as_bytes());
        crate::EdgeId(hasher.finalize().into())
    }

    fn toy_increment_matches(view: GraphView<'_>, scope: &NodeId) -> bool {
        crate::contract_host::eint_vars_for_op(view, scope, TOY_INCREMENT_OP_ID)
            == Some(TOY_INCREMENT_VARS)
    }

    fn toy_increment_executor(
        view: &mut crate::ExecutionGraphView<'_, '_>,
        scope: &NodeId,
        delta: &mut crate::TickDelta,
    ) {
        let Some(vars) =
            crate::contract_host::observed_eint_vars_for_op(view, scope, TOY_INCREMENT_OP_ID)
        else {
            return;
        };
        if vars != TOY_INCREMENT_VARS {
            return;
        }

        let warp_id = view.warp_id();
        let result = toy_increment_result_node_id(scope);
        let result_edge = toy_increment_result_edge_id(scope, &result);
        delta.push(crate::tick_patch::WarpOp::UpsertNode {
            node: crate::NodeKey {
                warp_id,
                local_id: result,
            },
            record: NodeRecord {
                ty: make_type_id(TOY_INCREMENT_RESULT_TYPE),
            },
        });
        delta.push(crate::tick_patch::WarpOp::UpsertEdge {
            warp_id,
            record: crate::record::EdgeRecord {
                id: result_edge,
                from: *scope,
                to: result,
                ty: make_type_id(TOY_INCREMENT_RESULT_EDGE_TYPE),
            },
        });
        delta.push(crate::tick_patch::WarpOp::SetAttachment {
            key: crate::AttachmentKey::node_alpha(crate::NodeKey {
                warp_id,
                local_id: result,
            }),
            value: Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
                make_type_id(TOY_INCREMENT_RESULT_TYPE),
                bytes::Bytes::copy_from_slice(TOY_INCREMENT_RESULT_BYTES),
            ))),
        });
    }

    fn toy_increment_footprint(view: GraphView<'_>, scope: &NodeId) -> crate::Footprint {
        let mut footprint = crate::contract_host::runtime_ingress_eint_read_footprint(view, scope);
        let warp_id = view.warp_id();
        let result = toy_increment_result_node_id(scope);
        let result_edge = toy_increment_result_edge_id(scope, &result);
        footprint.n_write.insert_with_warp(warp_id, *scope);
        footprint.n_write.insert_with_warp(warp_id, result);
        footprint.e_write.insert_with_warp(warp_id, result_edge);
        footprint
            .a_write
            .insert(crate::AttachmentKey::node_alpha(crate::NodeKey {
                warp_id,
                local_id: result,
            }));
        footprint
    }

    fn toy_increment_contract_rule() -> RewriteRule {
        RewriteRule {
            id: make_type_id("rule:cmd/contract/toy-counter/increment").0,
            name: "cmd/contract/toy-counter/increment",
            left: PatternGraph { nodes: vec![] },
            matcher: toy_increment_matches,
            executor: crate::RuleExecutor::observed(toy_increment_executor),
            compute_footprint: toy_increment_footprint,
            factor_mask: 0,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    fn toy_increment_intent(vars: &[u8]) -> Vec<u8> {
        echo_wasm_abi::pack_intent_v1(TOY_INCREMENT_OP_ID, vars).unwrap()
    }

    fn toy_contract_runtime() -> (WorldlineRuntime, Engine, WorldlineId) {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        engine.register_rule(toy_increment_contract_rule()).unwrap();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        (runtime, engine, worldline_id)
    }

    fn retained_receipt(
        provenance: &ProvenanceService,
        worldline_id: WorldlineId,
        tick: u64,
    ) -> crate::TickReceipt {
        provenance
            .entry(worldline_id, WorldlineTick::from_raw(tick))
            .unwrap()
            .tick_receipt
            .unwrap()
    }

    fn accepted_submission(disposition: IngressDisposition) -> Hash {
        match disposition {
            IngressDisposition::Accepted { submission_id, .. } => submission_id,
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("expected a new submission, got a duplicate")
            }
        }
    }

    #[test]
    fn a_plain_tick_attributes_each_submission_to_its_receipt_entries() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        let event_id = NodeId(envelope.ingress_id());
        let submission_id = accepted_submission(runtime.ingest(envelope).unwrap());
        let mut provenance = mirrored_provenance(&runtime);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        let receipt = retained_receipt(&provenance, worldline_id, 0);
        let scoped = receipt
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.scope.local_id == event_id)
            .map(|(index, _)| u32::try_from(index).unwrap())
            .collect::<Vec<_>>();
        assert!(
            !scoped.is_empty(),
            "the command rule ran on the request node"
        );
        assert_eq!(
            receipt.attribution(),
            Some(
                &[crate::TickSubmissionAttribution {
                    submission_id,
                    decision: crate::TickSubmissionDecision::ReceiptEntries(scoped),
                }][..]
            )
        );
        // The retained patch header names the digest that covers the section.
        assert_eq!(
            provenance
                .entry(worldline_id, WorldlineTick::ZERO)
                .unwrap()
                .patch
                .unwrap()
                .header
                .decision_digest,
            receipt.digest()
        );
    }

    #[test]
    fn a_plain_tick_records_a_submission_no_rule_matched() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let submission_id = accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    make_intent_kind("echo.intent/unmatched"),
                    b"no rule handles this".to_vec(),
                ))
                .unwrap(),
        );
        let mut provenance = mirrored_provenance(&runtime);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        let receipt = retained_receipt(&provenance, worldline_id, 0);
        assert!(receipt.entries().is_empty());
        assert_eq!(
            receipt.attribution(),
            Some(
                &[crate::TickSubmissionAttribution {
                    submission_id,
                    decision: crate::TickSubmissionDecision::NoMatchingRule,
                }][..]
            ),
            "a decided submission with no receipt entry is recorded, not dropped"
        );
    }

    #[test]
    fn an_idempotent_retry_adds_no_history_item_and_an_intentional_repeat_does() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let kind = make_intent_kind("echo.intent/eint-v1");
        let bytes = toy_increment_intent(TOY_INCREMENT_VARS);
        let first = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            bytes.clone(),
        );
        let first_submission = accepted_submission(runtime.ingest(first.clone()).unwrap());
        let mut provenance = mirrored_provenance(&runtime);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        // Retrying the same content on the same head names the existing
        // submission and gives the scheduler nothing new to decide.
        match runtime.ingest(first).unwrap() {
            IngressDisposition::Duplicate { submission_id, .. } => {
                assert_eq!(submission_id, first_submission);
            }
            IngressDisposition::Accepted { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("a retry must be a duplicate")
            }
        }
        let retry_steps =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert!(retry_steps.is_empty(), "a retry commits no Tick");
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);

        // Content identity is the law: the same bytes with a causal parent are
        // different content, so citing earlier history makes a deliberate
        // repeat a new ingress.
        let cited = IngressEnvelope::local_intent_with_causal_parents(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            bytes.clone(),
            vec![crate::IngressCausalParent::TickReceipt {
                receipt_ref: crate::CausalTickReceiptRef {
                    worldline_id,
                    worldline_tick_after: WorldlineTick::from_raw(1),
                    commit_global_tick: GlobalTick::from_raw(1),
                    commit_hash: [1; 32],
                    submission_id: first_submission,
                    ticket_digest: [2; 32],
                    receipt_content_digest: [3; 32],
                },
            }],
        );
        assert_ne!(
            cited.ingress_id(),
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                kind,
                bytes.clone(),
            )
            .ingress_id()
        );

        // A deliberate repeat with distinguishing bytes is a new submission,
        // decided and attributed in its own tick.
        let mut repeat_bytes = bytes;
        repeat_bytes.extend_from_slice(b";again");
        let repeat_submission = accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    kind,
                    repeat_bytes,
                ))
                .unwrap(),
        );
        assert_ne!(repeat_submission, first_submission);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(provenance.len(worldline_id).unwrap(), 2);
        let attributed = retained_receipt(&provenance, worldline_id, 1)
            .attribution()
            .unwrap()
            .iter()
            .map(|record| record.submission_id)
            .collect::<Vec<_>>();
        assert_eq!(attributed, vec![repeat_submission]);
    }

    /// A submission retracted after a failed WAL commit was never admitted, so
    /// its occurrence must not stay bound to it.
    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn a_rolled_back_submission_releases_its_occurrence() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let occurred = |bytes: &[u8]| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                bytes.to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([1; 32], [0xa1; 32]),
            )
        };
        let marker = runtime.intent_submission_rollback_marker();
        let handle =
            IntentSubmissionHandle::from(runtime.submit_intent(occurred(b"lost")).unwrap());
        assert_eq!(
            runtime
                .occurrence_submission(worldline_id, [1; 32])
                .unwrap(),
            Some(handle.submission_id)
        );
        runtime.rollback_intent_submission(marker, &handle);
        assert_eq!(
            runtime
                .occurrence_submission(worldline_id, [1; 32])
                .unwrap(),
            None
        );

        let kept = accepted_intent(runtime.submit_intent(occurred(b"kept")).unwrap());
        assert_eq!(
            runtime
                .occurrence_submission(worldline_id, [1; 32])
                .unwrap(),
            Some(kept)
        );
        let elsewhere = WorldlineId::from_bytes([0xee; 32]);
        assert_eq!(
            runtime.occurrence_submission(elsewhere, [1; 32]).unwrap(),
            None,
            "an occurrence is bound on one worldline"
        );
    }

    fn occurrence_envelope(
        worldline_id: WorldlineId,
        bytes: &[u8],
        applied: Hash,
    ) -> IngressEnvelope {
        IngressEnvelope::occurred_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            bytes.to_vec(),
            Vec::new(),
            crate::IngressOccurrence::new([1; 32], applied),
        )
    }

    fn accepted_intent(disposition: IntentSubmissionDisposition) -> Hash {
        match disposition {
            IntentSubmissionDisposition::Accepted { submission_id, .. } => submission_id,
            IntentSubmissionDisposition::Duplicate { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("expected a new submission, got a duplicate")
            }
        }
    }

    fn assert_retry_of(runtime: &mut WorldlineRuntime, envelope: IngressEnvelope, original: Hash) {
        match runtime.submit_intent(envelope).unwrap() {
            IntentSubmissionDisposition::Duplicate { submission_id, .. } => {
                assert_eq!(submission_id, original, "redelivery names the submission");
            }
            IntentSubmissionDisposition::Accepted { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("redelivery must be a retry")
            }
        }
    }

    /// PR #884 review: the applied digest is not part of the ingress id, so a
    /// restored record with the same submission id can carry a different
    /// applied digest. Restore must refuse it, whether the original is already
    /// in the runtime or earlier in the same snapshot, and change nothing.
    #[test]
    fn restoring_changed_occurrence_material_is_refused_atomically() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let original_envelope = occurrence_envelope(worldline_id, b"content", [0xa1; 32]);
        let altered_envelope = occurrence_envelope(worldline_id, b"content", [0xb2; 32]);
        assert_eq!(
            original_envelope.ingress_id(),
            altered_envelope.ingress_id()
        );
        let original = accepted_intent(runtime.submit_intent(original_envelope.clone()).unwrap());
        let snapshot = runtime.witnessed_submission_persistence_snapshot().unwrap();
        let original_record = snapshot.records()[0].clone();
        let altered_record = WitnessedSubmissionPersistenceRecord {
            submission: original_record.submission.clone(),
            envelope: altered_envelope,
        };
        let is_refusal = |result: Result<(), RuntimeError>| {
            matches!(
                result,
                Err(RuntimeError::OccurrenceConflict {
                    existing_submission_id,
                    ..
                }) if existing_submission_id == original
            )
        };

        // Into a populated runtime.
        assert!(is_refusal(
            runtime.restore_witnessed_submission_persistence(
                WitnessedSubmissionPersistenceSnapshot::new(vec![altered_record.clone()])
            )
        ));
        assert_eq!(
            runtime
                .witnessed_submission_envelope(&original)
                .and_then(IngressEnvelope::occurrence),
            original_envelope.occurrence(),
            "the retained binding is unchanged"
        );
        assert_retry_of(&mut runtime, original_envelope.clone(), original);

        // Within one snapshot, in either order.
        for records in [
            vec![original_record.clone(), altered_record.clone()],
            vec![altered_record, original_record.clone()],
        ] {
            let (mut fresh, _engine, _) = toy_contract_runtime();
            assert!(is_refusal(fresh.restore_witnessed_submission_persistence(
                WitnessedSubmissionPersistenceSnapshot::new(records)
            )));
            assert_eq!(
                fresh.witnessed_submission_count(),
                0,
                "nothing was restored"
            );
            fresh
                .restore_witnessed_submission_persistence(
                    WitnessedSubmissionPersistenceSnapshot::new(vec![original_record.clone()]),
                )
                .unwrap();
            assert_retry_of(&mut fresh, original_envelope.clone(), original);
        }
    }

    /// PR #884 review: record-only replay restores submissions without their
    /// envelopes, so Echo cannot know which occurrences they admitted. Unknown
    /// coverage must obstruct occurrence admission, not read as an unused key;
    /// restoring the envelopes resumes ordinary retry and conflict behaviour.
    #[test]
    fn record_only_replay_obstructs_occurrence_admission_until_envelopes_return() {
        let (mut source, _engine, worldline_id) = toy_contract_runtime();
        let original_envelope = occurrence_envelope(worldline_id, b"content", [0xa1; 32]);
        let original = accepted_intent(source.submit_intent(original_envelope.clone()).unwrap());
        let records = source.witnessed_submission_replay_records();
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();

        let (mut replayed, _engine, _) = toy_contract_runtime();
        replayed.replay_witnessed_submissions(records).unwrap();
        let is_obstruction = |result: Result<IntentSubmissionDisposition, RuntimeError>| {
            matches!(
                result,
                Err(RuntimeError::OccurrenceCoverageUnavailable {
                    worldline_id: obstructed,
                    submission_id,
                }) if obstructed == worldline_id && submission_id == original
            )
        };
        assert!(is_obstruction(replayed.submit_intent(occurrence_envelope(
            worldline_id,
            b"changed",
            [0xa1; 32]
        ))));
        assert!(is_obstruction(
            replayed.submit_intent(original_envelope.clone())
        ));
        assert_eq!(replayed.witnessed_submission_count(), 1);
        // A lookup does not call the occurrence unused either.
        assert!(matches!(
            replayed.occurrence_submission(worldline_id, [1; 32]),
            Err(RuntimeError::OccurrenceCoverageUnavailable { submission_id, .. })
                if submission_id == original
        ));
        // Ingress without an occurrence needs no occurrence coverage.
        accepted_intent(
            replayed
                .submit_intent(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    make_intent_kind("echo.intent/eint-v1"),
                    b"content".to_vec(),
                ))
                .unwrap(),
        );

        replayed
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();
        assert_retry_of(&mut replayed, original_envelope, original);
        assert!(matches!(
            replayed.submit_intent(occurrence_envelope(worldline_id, b"changed", [0xa1; 32])),
            Err(RuntimeError::OccurrenceConflict {
                existing_submission_id,
                ..
            }) if existing_submission_id == original
        ));
    }

    /// Code review of #884: restaging a staged submission with a different
    /// applied digest keeps the ingress id and ticketed ingress id, so the
    /// ticketed duplicate path must apply the occurrence binding too.
    #[test]
    fn restaging_with_changed_occurrence_material_is_a_conflict() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let original_envelope = occurrence_envelope(worldline_id, b"content", [0xa1; 32]);
        let altered_envelope = occurrence_envelope(worldline_id, b"content", [0xb2; 32]);
        let original = accepted_intent(runtime.submit_intent(original_envelope.clone()).unwrap());
        let authority = TicketedRuntimeIngressAuthority::assume_runtime_owner();
        let ticket = crate::OpticAdmissionTicket {
            kind: crate::OPTIC_ADMISSION_TICKET_KIND.to_owned(),
            artifact_handle: crate::OpticArtifactHandle {
                kind: crate::OPTIC_ARTIFACT_HANDLE_KIND.to_owned(),
                id: "occurrence-restage".to_owned(),
            },
            artifact_hash: "artifact".to_owned(),
            operation_id: "operation".to_owned(),
            requirements_digest: "requirements".to_owned(),
            canonical_variables_digest: vec![7],
            basis_request_digest: [7; 32],
            aperture_request_digest: [8; 32],
            budget_request_digest: [9; 32],
            law_witness_digest: [10; 32],
            ticket_digest: [11; 32],
        };
        assert!(matches!(
            runtime.ingest_ticketed_invocation(
                &authority,
                original,
                &ticket,
                original_envelope.clone()
            ),
            Ok(TicketedRuntimeIngressDisposition::Staged { .. })
        ));

        assert!(matches!(
            runtime.ingest_ticketed_invocation(&authority, original, &ticket, altered_envelope),
            Err(RuntimeError::OccurrenceConflict {
                existing_submission_id,
                ..
            }) if existing_submission_id == original
        ));
        assert!(matches!(
            runtime.ingest_ticketed_invocation(&authority, original, &ticket, original_envelope),
            Ok(TicketedRuntimeIngressDisposition::Duplicate { .. })
        ));
    }

    fn fork_child(
        runtime: &mut WorldlineRuntime,
        provenance: &mut ProvenanceService,
        source_lane_id: WorldlineId,
        fork_tick: u64,
        label: &str,
        seed: u8,
    ) -> (WorldlineId, crate::ForkBasisRef) {
        let child_worldline_id = wl(seed);
        let receipt = runtime
            .fork_strand(
                provenance,
                ForkStrandRequest {
                    strand_id: make_strand_id(label),
                    source_lane_id,
                    fork_tick: wt(fork_tick),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        WriterHeadKey {
                            worldline_id: child_worldline_id,
                            head_id: make_head_id(label),
                        },
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        None,
                        true,
                    )],
                    retention_posture: test_retention_posture(10),
                },
            )
            .unwrap();
        (child_worldline_id, receipt.fork_basis_ref)
    }

    /// Issue #886: a strand inherits the occurrences decided in its causal
    /// past at the fork basis. Redelivering one is an idempotency result that
    /// admits nothing; reusing its key for other material is a conflict; an
    /// occurrence pending at the basis or decided after it is admitted on the
    /// child as usual. Nested forks inherit through every level.
    #[test]
    fn a_strand_inherits_the_occurrences_of_its_fork_basis() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let occurred = |worldline_id: WorldlineId, key: u8, bytes: &[u8]| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                bytes.to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([key; 32], [0xa1; 32]),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        let before_basis =
            accepted_submission(runtime.ingest(occurred(source, 1, b"one")).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        accepted_submission(runtime.ingest(occurred(source, 2, b"two")).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        accepted_submission(runtime.ingest(occurred(source, 3, b"pending")).unwrap());

        // Fork at tick 0: only the first occurrence is in the child's past.
        let (child, child_basis) = fork_child(&mut runtime, &mut provenance, source, 0, "child", 2);
        let assert_inherited =
            |result: IngressDisposition, original: Hash, basis: crate::ForkBasisRef| match result {
                IngressDisposition::AlreadyPresentInInheritedHistory { inherited, .. } => {
                    assert_eq!(inherited.submission_id, original);
                    assert_eq!(inherited.fork_basis_ref, basis);
                }
                other => panic!("expected an inherited occurrence, got {other:?}"),
            };
        let witnessed = runtime.witnessed_submission_count();
        assert_inherited(
            runtime.ingest(occurred(child, 1, b"one")).unwrap(),
            before_basis,
            child_basis,
        );
        assert!(matches!(
            runtime.submit_intent(occurred(child, 1, b"one")).unwrap(),
            IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { inherited, .. }
                if inherited.submission_id == before_basis
        ));
        assert_eq!(
            runtime.witnessed_submission_count(),
            witnessed,
            "an inherited occurrence admits nothing on the child"
        );
        assert!(matches!(
            runtime.ingest(occurred(child, 1, b"other")),
            Err(RuntimeError::OccurrenceConflict {
                worldline_id,
                existing_submission_id,
                ..
            }) if worldline_id == child && existing_submission_id == before_basis
        ));
        // Decided after the basis, or pending at it: not inherited.
        accepted_submission(runtime.ingest(occurred(child, 2, b"two")).unwrap());
        accepted_submission(runtime.ingest(occurred(child, 3, b"pending")).unwrap());
        let child_own = accepted_submission(runtime.ingest(occurred(child, 4, b"four")).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        // A grandchild forked after the child's tick inherits through both levels.
        let (grandchild, grandchild_basis) =
            fork_child(&mut runtime, &mut provenance, child, 1, "grandchild", 3);
        assert_inherited(
            runtime.ingest(occurred(grandchild, 1, b"one")).unwrap(),
            before_basis,
            grandchild_basis,
        );
        assert_inherited(
            runtime.ingest(occurred(grandchild, 4, b"four")).unwrap(),
            child_own,
            grandchild_basis,
        );
        assert!(matches!(
            runtime.ingest(occurred(grandchild, 4, b"changed")),
            Err(RuntimeError::OccurrenceConflict {
                existing_submission_id,
                ..
            }) if existing_submission_id == child_own
        ));
        // The grandchild forked from the child's tick 0 sees only the source's.
        let (early, early_basis) = fork_child(
            &mut runtime,
            &mut provenance,
            child,
            0,
            "early-grandchild",
            4,
        );
        assert_inherited(
            runtime.ingest(occurred(early, 1, b"one")).unwrap(),
            before_basis,
            early_basis,
        );
        accepted_submission(runtime.ingest(occurred(early, 4, b"four")).unwrap());
    }

    /// Retains `envelope` as an accepted submission of generation `generation`,
    /// as restore does for a request accepted by an earlier writer.
    fn retain_submission(
        runtime: &mut WorldlineRuntime,
        envelope: IngressEnvelope,
        generation: u64,
    ) -> Hash {
        let head_key = runtime.resolve_target(envelope.target()).unwrap();
        let submission_id = derive_intent_submission_id(head_key, envelope.ingress_id());
        runtime
            .restore_witnessed_submission_persistence(WitnessedSubmissionPersistenceSnapshot::new(
                vec![WitnessedSubmissionPersistenceRecord {
                    submission: IntentSubmissionRecord {
                        submission_id,
                        ingress_id: envelope.ingress_id(),
                        head_key,
                        submission_generation: IngressSubmissionGeneration::from_raw(generation),
                    },
                    envelope,
                }],
            ))
            .unwrap();
        submission_id
    }

    fn causal_request(worldline_id: WorldlineId, parent_seed: u8) -> IngressEnvelope {
        IngressEnvelope::local_intent_with_causal_parents(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test/causal"),
            b"causal payload".to_vec(),
            vec![crate::IngressCausalParent::TickReceipt {
                receipt_ref: CausalTickReceiptRef {
                    worldline_id,
                    worldline_tick_after: wt(1),
                    commit_global_tick: gt(1),
                    commit_hash: hash(parent_seed),
                    submission_id: hash(parent_seed.wrapping_add(1)),
                    ticket_digest: hash(parent_seed.wrapping_add(2)),
                    receipt_content_digest: hash(parent_seed.wrapping_add(3)),
                },
            }],
        )
    }

    /// Issue #885: a resend of a causal request accepted under the original
    /// recipe resolves to that submission, and staging uses its retained
    /// envelope. A plain alias of the original recipe, or a request with a
    /// different parent, is not a match and is admitted under the separated
    /// recipe. New requests cannot use the original causal recipe.
    #[test]
    fn a_causal_resend_resolves_to_its_original_identity_submission() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let separated = causal_request(worldline_id, 40);
        let original = separated.original_identity_form().unwrap();
        assert_ne!(original.ingress_id(), separated.ingress_id());

        // An earlier writer could create the original form; this one cannot.
        assert!(matches!(
            runtime.submit_intent(original.clone()),
            Err(RuntimeError::OriginalCausalIdentityNotAdmissible { .. })
        ));
        assert!(matches!(
            runtime.ingest(original.clone()),
            Err(RuntimeError::OriginalCausalIdentityNotAdmissible { .. })
        ));
        let legacy = retain_submission(&mut runtime, original.clone(), 1);

        // Genuine resend: the retained submission, nothing new witnessed.
        match runtime.submit_intent(separated.clone()).unwrap() {
            IntentSubmissionDisposition::Duplicate {
                submission_id,
                ingress_id,
                ..
            } => {
                assert_eq!(submission_id, legacy);
                assert_eq!(ingress_id, original.ingress_id());
            }
            other => panic!("a resend must resolve to the retained submission, got {other:?}"),
        }
        assert_eq!(runtime.witnessed_submission_count(), 1);
        // A resend of the original form itself is an ordinary retry.
        assert!(matches!(
            runtime.submit_intent(original.clone()).unwrap(),
            IntentSubmissionDisposition::Duplicate { submission_id, .. } if submission_id == legacy
        ));

        // Staging with the separated form stages the retained request.
        let authority = TicketedRuntimeIngressAuthority::assume_runtime_owner();
        match runtime
            .ingest_ticketed_invocation(&authority, legacy, &test_ticket(21), separated)
            .unwrap()
        {
            TicketedRuntimeIngressDisposition::Staged { record, .. } => {
                assert_eq!(record.ingress_id, original.ingress_id());
            }
            TicketedRuntimeIngressDisposition::Duplicate { .. } => panic!("first staging"),
        }

        // A different parent is a different request.
        accepted_intent(
            runtime
                .submit_intent(causal_request(worldline_id, 50))
                .unwrap(),
        );
    }

    #[test]
    fn a_plain_alias_of_the_original_recipe_is_not_a_resend() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let separated = causal_request(worldline_id, 40);
        let original = separated.original_identity_form().unwrap();
        let IngressPayload::LocalIntent {
            intent_kind,
            intent_bytes,
        } = separated.payload();
        let parent = separated.causal_parents()[0].receipt_ref();
        let mut alias_kind = [0u8; 32];
        alias_kind[..10].copy_from_slice(b"causal:v2\0");
        alias_kind[10..].copy_from_slice(&intent_kind.as_hash()[..22]);
        let mut alias_bytes = intent_kind.as_hash()[22..].to_vec();
        alias_bytes.extend_from_slice(&(intent_bytes.len() as u64).to_le_bytes());
        alias_bytes.extend_from_slice(intent_bytes);
        alias_bytes.extend_from_slice(&1u64.to_le_bytes());
        alias_bytes.extend_from_slice(b"tick-receipt\0");
        alias_bytes.extend_from_slice(&parent.to_canonical_bytes());
        let alias = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            crate::IntentKind::from_hash(alias_kind),
            alias_bytes,
        );
        assert_eq!(alias.ingress_id(), original.ingress_id());

        let planted = accepted_intent(runtime.submit_intent(alias).unwrap());
        let genuine = accepted_intent(runtime.submit_intent(separated).unwrap());
        assert_ne!(
            genuine, planted,
            "the alias neither counts as a retry nor reserves the request"
        );
    }

    /// PR #900 review: an ingress id shared by two different requests (an
    /// alias under the original causal recipe) is neither a retry nor a
    /// reason to overwrite the retained request, in either direction.
    #[test]
    fn a_retained_alias_is_refused_and_never_overwritten() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let separated = causal_request(worldline_id, 40);
        let original = separated.original_identity_form().unwrap();
        let IngressPayload::LocalIntent {
            intent_kind,
            intent_bytes,
        } = separated.payload();
        let parent = separated.causal_parents()[0].receipt_ref();
        let mut alias_kind = [0u8; 32];
        alias_kind[..10].copy_from_slice(b"causal:v2\0");
        alias_kind[10..].copy_from_slice(&intent_kind.as_hash()[..22]);
        let mut alias_bytes = intent_kind.as_hash()[22..].to_vec();
        alias_bytes.extend_from_slice(&(intent_bytes.len() as u64).to_le_bytes());
        alias_bytes.extend_from_slice(intent_bytes);
        alias_bytes.extend_from_slice(&1u64.to_le_bytes());
        alias_bytes.extend_from_slice(b"tick-receipt\0");
        alias_bytes.extend_from_slice(&parent.to_canonical_bytes());
        let alias = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            crate::IntentKind::from_hash(alias_kind),
            alias_bytes,
        );

        // A planted plain alias, then the original causal form through ingest.
        let planted = accepted_intent(runtime.submit_intent(alias.clone()).unwrap());
        assert!(matches!(
            runtime.ingest(original.clone()),
            Err(RuntimeError::IngressIdentityAlias { submission_id }) if submission_id == planted
        ));
        assert_eq!(
            runtime.witnessed_submission_envelope(&planted),
            Some(&alias)
        );

        // A retained legacy causal request, then its plain alias.
        let (mut runtime, _engine, _) = toy_contract_runtime();
        let legacy = retain_submission(&mut runtime, original.clone(), 1);
        assert!(matches!(
            runtime.submit_intent(alias.clone()),
            Err(RuntimeError::IngressIdentityAlias { submission_id }) if submission_id == legacy
        ));
        assert!(matches!(
            runtime.ingest(alias),
            Err(RuntimeError::IngressIdentityAlias { submission_id }) if submission_id == legacy
        ));
        assert_eq!(
            runtime.witnessed_submission_envelope(&legacy),
            Some(&original)
        );
    }

    #[test]
    fn original_identity_resends_obstruct_on_ambiguity_or_missing_material() {
        // Both identities of one request retained: Echo will not choose.
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let separated = causal_request(worldline_id, 40);
        let original = separated.original_identity_form().unwrap();
        let legacy = retain_submission(&mut runtime, original.clone(), 1);
        let current = retain_submission(&mut runtime, separated.clone(), 2);
        assert!(matches!(
            runtime.submit_intent(separated.clone()),
            Err(RuntimeError::IngressIdentityAmbiguous {
                original_submission_id,
                separated_submission_id,
                ..
            }) if original_submission_id == legacy && separated_submission_id == current
        ));

        // A legacy submission without retained material cannot be compared.
        let (mut replayed, _engine, _) = toy_contract_runtime();
        let head_key = replayed
            .resolve_target(&IngressTarget::DefaultWriter { worldline_id })
            .unwrap();
        replayed
            .replay_witnessed_submissions([IntentSubmissionRecord {
                submission_id: legacy,
                ingress_id: original.ingress_id(),
                head_key,
                submission_generation: IngressSubmissionGeneration::from_raw(1),
            }])
            .unwrap();
        assert!(matches!(
            replayed.submit_intent(separated),
            Err(RuntimeError::OriginalIngressIdentityUnverifiable { original_ingress_id, .. })
                if original_ingress_id == original.ingress_id()
        ));
        assert_eq!(replayed.witnessed_submission_count(), 1);
    }

    #[test]
    fn a_causal_occurrence_resend_keeps_its_original_binding() {
        let (mut runtime, _engine, worldline_id) = toy_contract_runtime();
        let occurred = |applied: Hash| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/causal"),
                b"causal payload".to_vec(),
                causal_request(worldline_id, 40).causal_parents().to_vec(),
                crate::IngressOccurrence::new([9; 32], applied),
            )
        };
        let separated = occurred([0xa1; 32]);
        let original = separated.original_identity_form().unwrap();
        let legacy = retain_submission(&mut runtime, original, 1);
        assert!(matches!(
            runtime.submit_intent(separated).unwrap(),
            IntentSubmissionDisposition::Duplicate { submission_id, .. } if submission_id == legacy
        ));
        assert!(matches!(
            runtime.submit_intent(occurred([0xb2; 32])),
            Err(RuntimeError::OccurrenceConflict { existing_submission_id, .. })
                if existing_submission_id == legacy
        ));
    }

    /// Owner conditions for #890: an inherited occurrence keeps resolving to
    /// its decision at the fork basis however the parent advances; a parent
    /// decision made after the fork never leaks into the strand, even for a
    /// request already pending at the basis; and redelivery changes no
    /// retained receipt on either lane.
    #[test]
    fn inherited_decisions_are_stable_and_post_fork_decisions_do_not_leak() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let occurred = |worldline_id: WorldlineId, key: u8, bytes: &[u8]| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                bytes.to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([key; 32], [0xa1; 32]),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        let decided = accepted_submission(runtime.ingest(occurred(source, 1, b"one")).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        accepted_submission(runtime.ingest(occurred(source, 5, b"pending")).unwrap());
        let (child, _) = fork_child(&mut runtime, &mut provenance, source, 0, "child", 2);
        let inherited_now = |runtime: &mut WorldlineRuntime| match runtime
            .ingest(occurred(child, 1, b"one"))
            .unwrap()
        {
            IngressDisposition::AlreadyPresentInInheritedHistory { inherited, .. } => *inherited,
            other => panic!("expected an inherited occurrence, got {other:?}"),
        };
        let at_fork = inherited_now(&mut runtime);
        assert_eq!(at_fork.submission_id, decided);

        // The parent advances: it decides the request pending at the basis
        // and a new one.
        accepted_submission(runtime.ingest(occurred(source, 6, b"later")).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(provenance.len(source).unwrap(), 2);

        let entries = |provenance: &ProvenanceService, worldline_id| {
            (0..provenance.len(worldline_id).unwrap())
                .map(|tick| provenance.entry(worldline_id, wt(tick)).unwrap())
                .collect::<Vec<_>>()
        };
        let (parent_before, child_before) =
            (entries(&provenance, source), entries(&provenance, child));
        assert_eq!(
            inherited_now(&mut runtime),
            at_fork,
            "stable at the fork basis"
        );
        assert_eq!(entries(&provenance, source), parent_before);
        assert_eq!(entries(&provenance, child), child_before);

        // Decided on the parent after the fork: ordinary admission on the child.
        accepted_submission(runtime.ingest(occurred(child, 5, b"pending")).unwrap());
        accepted_submission(runtime.ingest(occurred(child, 6, b"later")).unwrap());
    }

    /// PR #890 review: a strand registered without forking has no recorded
    /// prefix evidence. An unknown causal past is not an empty one, so an
    /// occurrence admitted by its source obstructs instead of being admitted
    /// again.
    #[test]
    fn a_strand_registered_without_forking_obstructs_occurrence_admission() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let occurred = |worldline_id: WorldlineId| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                b"one".to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([1; 32], [0xa1; 32]),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        accepted_submission(runtime.ingest(occurred(source)).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        let (_, fork_basis_ref) = fork_child(&mut runtime, &mut provenance, source, 0, "forked", 2);

        let registered = wl(3);
        runtime
            .register_worldline(registered, WorldlineState::empty())
            .unwrap();
        let head = register_head(
            &mut runtime,
            registered,
            "registered",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .register_strand(
                Strand::new(
                    make_strand_id("registered"),
                    fork_basis_ref,
                    registered,
                    vec![head],
                    Vec::new(),
                    test_retention_posture(11),
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            runtime.ingest(occurred(registered)),
            Err(RuntimeError::AdmissionCoverageUnestablished { worldline_id, .. })
                if worldline_id == registered
        ));
    }

    /// PR #890 review: a strand forked from a registered-only strand has a
    /// recorded prefix, but its parent's relation upward is unproven. The
    /// ancestry walk must not follow it.
    #[test]
    fn an_unproven_intermediate_relation_obstructs_inheritance_through_it() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let occurred = |worldline_id: WorldlineId| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                b"one".to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([1; 32], [0xa1; 32]),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        accepted_submission(runtime.ingest(occurred(source)).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        let (_, fork_basis_ref) = fork_child(&mut runtime, &mut provenance, source, 0, "forked", 2);

        // B claims to descend from the source, by registration only.
        let registered = wl(3);
        runtime
            .register_worldline(registered, WorldlineState::empty())
            .unwrap();
        provenance
            .register_worldline(registered, &WorldlineState::empty())
            .unwrap();
        let head = register_head(
            &mut runtime,
            registered,
            "registered",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .register_strand(
                Strand::new(
                    make_strand_id("registered"),
                    fork_basis_ref,
                    registered,
                    vec![head],
                    Vec::new(),
                    test_retention_posture(11),
                )
                .unwrap(),
            )
            .unwrap();
        accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter {
                        worldline_id: registered,
                    },
                    make_intent_kind("echo.intent/eint-v1"),
                    toy_increment_intent(TOY_INCREMENT_VARS),
                ))
                .unwrap(),
        );
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        // C is forked properly from B, so it has a recorded prefix.
        let (grandchild, _) = fork_child(
            &mut runtime,
            &mut provenance,
            registered,
            0,
            "grandchild",
            4,
        );
        assert!(matches!(
            runtime.ingest(occurred(grandchild)),
            Err(RuntimeError::AdmissionCoverageUnestablished { worldline_id, .. })
                if worldline_id == registered
        ));
    }

    /// PR #890 review: the unproven intermediate may itself hold the binding;
    /// its lineage must be validated before its binding is trusted.
    #[test]
    fn an_unproven_intermediate_binding_is_not_trusted() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let occurred = |worldline_id: WorldlineId| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                b"one".to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([1; 32], [0xa1; 32]),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter {
                        worldline_id: source,
                    },
                    make_intent_kind("echo.intent/eint-v1"),
                    toy_increment_intent(TOY_INCREMENT_VARS),
                ))
                .unwrap(),
        );
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        let (_, fork_basis_ref) = fork_child(&mut runtime, &mut provenance, source, 0, "forked", 2);

        // B decides the occurrence itself, then claims descent by registration.
        let registered = wl(3);
        runtime
            .register_worldline(registered, WorldlineState::empty())
            .unwrap();
        provenance
            .register_worldline(registered, &WorldlineState::empty())
            .unwrap();
        let head = register_head(
            &mut runtime,
            registered,
            "registered",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        accepted_submission(runtime.ingest(occurred(registered)).unwrap());
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        runtime
            .register_strand(
                Strand::new(
                    make_strand_id("registered"),
                    fork_basis_ref,
                    registered,
                    vec![head],
                    Vec::new(),
                    test_retention_posture(11),
                )
                .unwrap(),
            )
            .unwrap();
        let (grandchild, _) = fork_child(
            &mut runtime,
            &mut provenance,
            registered,
            0,
            "grandchild",
            4,
        );
        assert!(matches!(
            runtime.ingest(occurred(grandchild)),
            Err(RuntimeError::AdmissionCoverageUnestablished { worldline_id, .. })
                if worldline_id == registered
        ));
    }

    /// PR #890 review: a child worldline has exactly one causal past, so a
    /// second strand relation for it is refused instead of letting lookups
    /// pick one of two fork bases.
    #[test]
    fn a_child_worldline_cannot_belong_to_two_strands() {
        let (mut runtime, mut engine, source) = toy_contract_runtime();
        let mut provenance = mirrored_provenance(&runtime);
        accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter {
                        worldline_id: source,
                    },
                    make_intent_kind("echo.intent/eint-v1"),
                    toy_increment_intent(TOY_INCREMENT_VARS),
                ))
                .unwrap(),
        );
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        let (child, fork_basis_ref) =
            fork_child(&mut runtime, &mut provenance, source, 0, "child", 2);
        let head = runtime
            .resolve_target(&IngressTarget::DefaultWriter {
                worldline_id: child,
            })
            .unwrap();
        assert!(matches!(
            runtime.register_strand(
                Strand::new(
                    make_strand_id("second-relation"),
                    fork_basis_ref,
                    child,
                    vec![head],
                    Vec::new(),
                    test_retention_posture(12),
                )
                .unwrap(),
            ),
            Err(RuntimeError::Strand(StrandError::ChildWorldlineAlreadyRelated {
                child: refused,
                ..
            })) if refused == child
        ));
    }

    /// PR #890 review: a prefix tick older than attribution cannot say what it
    /// decided. The evidence is the submission's receipt correlation (the
    /// attested decision log): it counts only when it lies on the ancestor at
    /// or before the last tick the child inherits. Without one the submission
    /// was not decided; final graph state is never consulted.
    #[test]
    fn a_legacy_prefix_counts_only_correlated_decisions_within_the_cap() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let head_key = runtime
            .resolve_target(&IngressTarget::DefaultWriter { worldline_id })
            .unwrap();
        let mut provenance = mirrored_provenance(&runtime);
        let decision = |bytes: &[u8]| {
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                toy_increment_intent(bytes),
            )
        };
        let first = commit_ticketed_envelope(
            &mut runtime,
            &mut provenance,
            &mut engine,
            head_key,
            decision(b"amount=1"),
            hash(91),
        );
        let second = commit_ticketed_envelope(
            &mut runtime,
            &mut provenance,
            &mut engine,
            head_key,
            decision(b"amount=2"),
            hash(92),
        );
        let legacy = InheritedPrefix {
            attributed: BTreeSet::new(),
            unattributed_ticks: true,
        };
        // Decided at tick 0 and tick 1 of the ancestor.
        assert!(legacy.proves_decided(&runtime, first.submission_id, worldline_id, wt(0)));
        assert!(!legacy.proves_decided(&runtime, second.submission_id, worldline_id, wt(0)));
        assert!(legacy.proves_decided(&runtime, second.submission_id, worldline_id, wt(1)));
        // On another ancestor, or with no correlation, nothing is proven.
        assert!(!legacy.proves_decided(&runtime, first.submission_id, wl(9), wt(5)));
        assert!(!legacy.proves_decided(&runtime, hash(93), worldline_id, wt(5)));
        // A fully attributed prefix relies on its attribution alone.
        let attributed_only = InheritedPrefix {
            attributed: BTreeSet::new(),
            unattributed_ticks: false,
        };
        assert!(!attributed_only.proves_decided(
            &runtime,
            first.submission_id,
            worldline_id,
            wt(5)
        ));
    }

    /// Issue #887: restoring committed history alone keeps inspection working
    /// but cannot tell a resent request from a new one, so every admission
    /// entry point is obstructed until a complete witnessed restore covers the
    /// restored basis. A partial or failed restore does not unlock admission.
    #[test]
    fn history_only_restore_obstructs_admission_until_coverage_is_established() {
        let (mut source, mut engine, worldline_id) = toy_contract_runtime();
        let kind = make_intent_kind("echo.intent/eint-v1");
        let committed = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        let first = accepted_submission(source.ingest(committed.clone()).unwrap());
        let mut provenance = mirrored_provenance(&source);
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        let second = accepted_submission(
            source
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    kind,
                    toy_increment_intent(b"amount=43"),
                ))
                .unwrap(),
        );
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        // Accepted but undecided at the basis: no tick names it.
        let occurrence_at = |bytes: &[u8]| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test/occurrence"),
                bytes.to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([5; 32], [0xa5; 32]),
            )
        };
        let pending = accepted_submission(source.ingest(occurrence_at(b"pending")).unwrap());
        let entries = (0..2)
            .map(|tick| provenance.entry(worldline_id, wt(tick)).unwrap())
            .collect::<Vec<_>>();
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();
        let without = |omitted: Hash| {
            WitnessedSubmissionPersistenceSnapshot::new(
                snapshot
                    .records()
                    .iter()
                    .filter(|record| record.submission.submission_id != omitted)
                    .cloned()
                    .collect(),
            )
        };

        let (mut restored, _engine, _) = toy_contract_runtime();
        restored
            .restore_causal_runtime_history(&provenance, &entries, &[])
            .unwrap();
        assert_eq!(
            restored.global_tick(),
            source.global_tick(),
            "history reads back"
        );

        let is_obstructed = |error: RuntimeError| {
            matches!(
                error,
                RuntimeError::AdmissionCoverageUnestablished {
                    worldline_id: obstructed,
                    basis_tick,
                } if obstructed == worldline_id && basis_tick == wt(2)
            )
        };
        let fresh = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"never submitted".to_vec(),
        );
        let assert_obstructed = |runtime: &mut WorldlineRuntime| {
            assert!(is_obstructed(
                runtime.ingest(committed.clone()).unwrap_err()
            ));
            assert!(is_obstructed(
                runtime.submit_intent(committed.clone()).unwrap_err()
            ));
            assert!(is_obstructed(
                runtime.submit_intent(fresh.clone()).unwrap_err()
            ));
        };
        assert_obstructed(&mut restored);
        assert_eq!(restored.witnessed_submission_count(), 0);
        // Staging reports missing coverage, not an unknown submission.
        let authority = TicketedRuntimeIngressAuthority::assume_runtime_owner();
        assert!(is_obstructed(
            restored
                .ingest_ticketed_invocation(&authority, first, &test_ticket(13), committed.clone())
                .unwrap_err()
        ));

        // A restore missing a submission the history attributes is partial:
        // even an attestation cannot release it.
        restored
            .restore_witnessed_submission_persistence(without(second))
            .unwrap();
        assert_obstructed(&mut restored);
        assert!(is_obstructed(
            restored
                .ingest_ticketed_invocation(&authority, first, &test_ticket(12), committed.clone())
                .unwrap_err()
        ));
        restored.attest_complete_witnessed_submissions();
        assert_obstructed(&mut restored);
        assert_eq!(
            restored.admission_coverage_unestablished(),
            vec![worldline_id]
        );

        // A failed restore changes nothing.
        let mut corrupt = snapshot.records().to_vec();
        corrupt[1].envelope = fresh.clone();
        assert!(restored
            .restore_witnessed_submission_persistence(WitnessedSubmissionPersistenceSnapshot::new(
                corrupt
            ))
            .is_err());
        assert_obstructed(&mut restored);
        assert_eq!(restored.witnessed_submission_count(), 2);

        // Every attributed submission, but not the pending occurrence: a public
        // snapshot cannot prove it omits nothing, so admission stays closed and
        // the occurrence's key cannot be reused for other content.
        restored
            .restore_witnessed_submission_persistence(without(pending))
            .unwrap();
        assert_obstructed(&mut restored);
        assert!(is_obstructed(
            restored.ingest(occurrence_at(b"other")).unwrap_err()
        ));

        // The complete log, attested by its owner, establishes coverage.
        restored
            .restore_witnessed_submission_persistence(snapshot.clone())
            .unwrap();
        assert_obstructed(&mut restored);
        restored.attest_complete_witnessed_submissions();
        assert!(restored.admission_coverage_unestablished().is_empty());
        match restored.ingest(committed.clone()).unwrap() {
            IngressDisposition::Duplicate { submission_id, .. } => assert_eq!(submission_id, first),
            IngressDisposition::Accepted { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("a committed request must be a retry")
            }
        }
        assert!(matches!(
            restored.ingest(occurrence_at(b"other")),
            Err(RuntimeError::OccurrenceConflict { existing_submission_id, .. })
                if existing_submission_id == pending
        ));
        accepted_submission(restored.ingest(fresh).unwrap());
    }

    /// PR #888 review: an attestation covers the restores made before it,
    /// not history restored afterwards.
    #[test]
    fn an_attestation_covers_only_the_restores_before_it() {
        let (mut source, mut engine, worldline_id) = toy_contract_runtime();
        let committed = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        accepted_submission(source.ingest(committed.clone()).unwrap());
        let mut provenance = mirrored_provenance(&source);
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        let entries = vec![provenance.entry(worldline_id, wt(0)).unwrap()];
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();

        let (mut restored, _engine, _) = toy_contract_runtime();
        restored
            .restore_causal_runtime_history(&provenance, &entries, &[])
            .unwrap();
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();
        restored.attest_complete_witnessed_submissions();
        assert!(restored.ingest(committed.clone()).is_ok());

        restored
            .restore_causal_runtime_history(&provenance, &entries, &[])
            .unwrap();
        assert!(matches!(
            restored.occurrence_submission(worldline_id, [1; 32]),
            Err(RuntimeError::AdmissionCoverageUnestablished { .. })
        ));
        assert!(matches!(
            restored.ingest(committed),
            Err(RuntimeError::AdmissionCoverageUnestablished { .. })
        ));
    }

    /// PR #888 review: a tick older than attribution cannot say which
    /// submissions it decided, so no public snapshot can prove coverage
    /// across it; a snapshot omitting its request must not reopen admission.
    /// Only a trusted host attesting its complete acceptance log can.
    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn unattributed_history_needs_an_attested_complete_acceptance_log() {
        let (mut source, mut engine, worldline_id) = toy_contract_runtime();
        let committed = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        accepted_submission(source.ingest(committed.clone()).unwrap());
        let mut provenance = mirrored_provenance(&source);
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        let legacy_entry = without_attribution(provenance.entry(worldline_id, wt(0)).unwrap());
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();

        let (mut restored, _engine, _) = toy_contract_runtime();
        let mut legacy_provenance = mirrored_provenance(&restored);
        legacy_provenance
            .append_local_commit(legacy_entry.clone())
            .unwrap();
        restored
            .restore_causal_runtime_history(&legacy_provenance, &[legacy_entry], &[])
            .unwrap();
        let is_obstructed = |result: Result<IngressDisposition, RuntimeError>| {
            matches!(
                result,
                Err(RuntimeError::AdmissionCoverageUnestablished { .. })
            )
        };

        // A snapshot that omits the committed request: nothing proves the gap.
        restored
            .restore_witnessed_submission_persistence(WitnessedSubmissionPersistenceSnapshot::new(
                Vec::new(),
            ))
            .unwrap();
        assert!(is_obstructed(restored.ingest(committed.clone())));
        // Even the complete snapshot cannot prove itself complete.
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();
        assert!(is_obstructed(restored.ingest(committed)));

        // The trusted host's attestation reopens admission. (Under its WAL every
        // decided submission has a restored correlation; this unticketed tick
        // has none, so the attestation would not be made for it in practice.)
        restored.attest_complete_witnessed_submissions();
        accepted_submission(
            restored
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    make_intent_kind("echo.intent/eint-v1"),
                    b"after attestation".to_vec(),
                ))
                .unwrap(),
        );
    }

    /// PR #888 review: an ingress id does not name its head, and final graph
    /// state is no evidence of a decision. When a tick older than attribution
    /// decided content on one head and identical content is pending on
    /// another, the pending submission must not be marked committed (which
    /// would strand it). Decisions come only from the attested decision log.
    #[test]
    fn identical_legacy_content_on_two_heads_does_not_strand_the_pending_one() {
        let (mut source, mut engine, worldline_id) = toy_contract_runtime();
        let other = register_head(
            &mut source,
            worldline_id,
            "other",
            None,
            false,
            InboxPolicy::AcceptAll,
        );
        let content = |target: IngressTarget| {
            IngressEnvelope::local_intent(
                target,
                make_intent_kind("echo.intent/eint-v1"),
                toy_increment_intent(TOY_INCREMENT_VARS),
            )
        };
        accepted_submission(
            source
                .ingest(content(IngressTarget::DefaultWriter { worldline_id }))
                .unwrap(),
        );
        let mut provenance = mirrored_provenance(&source);
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        accepted_submission(
            source
                .ingest(content(IngressTarget::ExactHead { key: other }))
                .unwrap(),
        );
        let legacy_entry = without_attribution(provenance.entry(worldline_id, wt(0)).unwrap());
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();

        let (mut restored, _engine, _) = toy_contract_runtime();
        register_head(
            &mut restored,
            worldline_id,
            "other",
            None,
            false,
            InboxPolicy::AcceptAll,
        );
        let mut legacy_provenance = mirrored_provenance(&restored);
        legacy_provenance
            .append_local_commit(legacy_entry.clone())
            .unwrap();
        restored
            .restore_causal_runtime_history(&legacy_provenance, &[legacy_entry], &[])
            .unwrap();
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();
        restored.attest_complete_witnessed_submissions();
        assert!(matches!(
            restored
                .ingest(content(IngressTarget::ExactHead { key: other }))
                .unwrap(),
            IngressDisposition::Accepted { .. }
        ));
    }

    /// PR #888 review: final graph state is not commit evidence. A node whose
    /// id equals a pending request's ingress id may already be in the base
    /// state; the pending request must not be marked committed (it could then
    /// never run).
    #[test]
    fn a_base_state_node_is_not_evidence_that_a_legacy_tick_decided_a_request() {
        let kind = make_intent_kind("echo.intent/eint-v1");
        let pending_bytes = toy_increment_intent(b"amount=44");
        let colliding = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: wl(1),
            },
            kind,
            pending_bytes.clone(),
        )
        .ingress_id();
        let base = || {
            let mut store = crate::GraphStore::default();
            let root = make_node_id("root");
            store.insert_node(
                root,
                NodeRecord {
                    ty: make_type_id("world"),
                },
            );
            store.insert_node(
                NodeId(colliding),
                NodeRecord {
                    ty: make_type_id("app/thing"),
                },
            );
            WorldlineState::from_root_store(store, root).unwrap()
        };
        let runtime_on = |state: WorldlineState| {
            let mut runtime = WorldlineRuntime::new();
            runtime.register_worldline(wl(1), state).unwrap();
            register_head(
                &mut runtime,
                wl(1),
                "default",
                None,
                true,
                InboxPolicy::AcceptAll,
            );
            runtime
        };
        let mut source = runtime_on(base());
        let mut engine = empty_engine();
        engine.register_rule(toy_increment_contract_rule()).unwrap();
        let worldline_id = wl(1);
        accepted_submission(
            source
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    kind,
                    toy_increment_intent(TOY_INCREMENT_VARS),
                ))
                .unwrap(),
        );
        let mut provenance = mirrored_provenance(&source);
        SchedulerCoordinator::super_tick(&mut source, &mut provenance, &mut engine).unwrap();
        let pending = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            pending_bytes,
        );
        accepted_submission(source.ingest(pending.clone()).unwrap());
        let legacy_entry = without_attribution(provenance.entry(worldline_id, wt(0)).unwrap());
        let snapshot = source.witnessed_submission_persistence_snapshot().unwrap();

        let mut restored = runtime_on(base());
        let mut legacy_provenance = mirrored_provenance(&restored);
        legacy_provenance
            .append_local_commit(legacy_entry.clone())
            .unwrap();
        restored
            .restore_causal_runtime_history(&legacy_provenance, &[legacy_entry], &[])
            .unwrap();
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();
        restored.attest_complete_witnessed_submissions();
        assert!(matches!(
            restored.ingest(pending).unwrap(),
            IngressDisposition::Accepted { .. }
        ));
    }

    fn test_ticket(seed: u8) -> crate::OpticAdmissionTicket {
        crate::OpticAdmissionTicket {
            kind: crate::OPTIC_ADMISSION_TICKET_KIND.to_owned(),
            artifact_handle: crate::OpticArtifactHandle {
                kind: crate::OPTIC_ARTIFACT_HANDLE_KIND.to_owned(),
                id: format!("test-ticket-{seed}"),
            },
            artifact_hash: format!("artifact-{seed}"),
            operation_id: format!("operation-{seed}"),
            requirements_digest: format!("requirements-{seed}"),
            canonical_variables_digest: vec![seed],
            basis_request_digest: [seed; 32],
            aperture_request_digest: [seed.wrapping_add(1); 32],
            budget_request_digest: [seed.wrapping_add(2); 32],
            law_witness_digest: [seed.wrapping_add(3); 32],
            ticket_digest: [seed.wrapping_add(4); 32],
        }
    }

    /// Issue #880: Echo preserves Continuum occurrence identity at admission.
    /// Identical content admitted as two occurrences is two submissions, each
    /// decided and attributed in the tick; redelivering an occurrence is a
    /// retry; reusing its key for other content, another applied intent or
    /// another head is a typed conflict that leaves the submission unchanged.
    #[test]
    fn continuum_occurrences_of_identical_content_are_separate_attributable_submissions() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let other_head = register_head(
            &mut runtime,
            worldline_id,
            "other",
            None,
            false,
            InboxPolicy::AcceptAll,
        );
        let kind = make_intent_kind("echo.intent/eint-v1");
        let bytes = toy_increment_intent(TOY_INCREMENT_VARS);
        let applied = [0xa1; 32];
        let occurred = |key: u8, bytes: &[u8], applied: Hash| {
            IngressEnvelope::occurred_intent(
                IngressTarget::DefaultWriter { worldline_id },
                kind,
                bytes.to_vec(),
                Vec::new(),
                crate::IngressOccurrence::new([key; 32], applied),
            )
        };
        let is_conflict_with = |result: Result<IngressDisposition, RuntimeError>, existing| {
            matches!(
                result,
                Err(RuntimeError::OccurrenceConflict {
                    worldline_id: conflict_worldline,
                    occurrence_key_digest,
                    existing_submission_id,
                }) if conflict_worldline == worldline_id
                    && occurrence_key_digest == [1; 32]
                    && existing_submission_id == existing
            )
        };

        let first = accepted_submission(runtime.ingest(occurred(1, &bytes, applied)).unwrap());
        let second = accepted_submission(runtime.ingest(occurred(2, &bytes, applied)).unwrap());
        assert_ne!(first, second, "two occurrences are two submissions");
        let local = accepted_submission(
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    kind,
                    bytes.clone(),
                ))
                .unwrap(),
        );
        assert!(
            local != first && local != second,
            "local content carries no occurrence and keeps its own submission"
        );

        let assert_retry_and_conflicts = |runtime: &mut WorldlineRuntime| {
            match runtime.ingest(occurred(1, &bytes, applied)).unwrap() {
                IngressDisposition::Duplicate { submission_id, .. } => {
                    assert_eq!(submission_id, first, "redelivery returns the submission");
                }
                IngressDisposition::Accepted { .. }
                | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                    panic!("redelivery must be a retry")
                }
            }
            let mut other_bytes = bytes.clone();
            other_bytes.extend_from_slice(b";other");
            assert!(is_conflict_with(
                runtime.ingest(occurred(1, &other_bytes, applied)),
                first
            ));
            assert!(is_conflict_with(
                runtime.ingest(occurred(1, &bytes, [0xb2; 32])),
                first
            ));
            assert!(is_conflict_with(
                runtime.ingest(IngressEnvelope::occurred_intent(
                    IngressTarget::ExactHead { key: other_head },
                    kind,
                    bytes.clone(),
                    Vec::new(),
                    crate::IngressOccurrence::new([1; 32], applied),
                )),
                first
            ));
        };
        assert_retry_and_conflicts(&mut runtime);

        let mut provenance = mirrored_provenance(&runtime);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);
        let mut attributed = retained_receipt(&provenance, worldline_id, 0)
            .attribution()
            .unwrap()
            .iter()
            .map(|record| record.submission_id)
            .collect::<Vec<_>>();
        attributed.sort_unstable();
        let mut expected = vec![first, second, local];
        expected.sort_unstable();
        assert_eq!(
            attributed, expected,
            "each occurrence has its own attributed decision"
        );

        // The same distinctions hold once the submissions are committed.
        assert_retry_and_conflicts(&mut runtime);
        let retry_steps =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert!(
            retry_steps.is_empty(),
            "neither a retry nor a conflict commits"
        );
    }

    /// The same tick as a legacy (receipt format 2) entry: no attribution
    /// section, and the patch header naming the legacy receipt digest.
    fn without_attribution(mut entry: crate::ProvenanceEntry) -> crate::ProvenanceEntry {
        let receipt = entry.tick_receipt.take().unwrap();
        let blocked_by = (0..receipt.entries().len())
            .map(|index| receipt.blocked_by(index).to_vec())
            .collect();
        let legacy = crate::TickReceipt::try_from_retained_parts(
            receipt.tx(),
            receipt.entries().to_vec(),
            blocked_by,
        )
        .unwrap();
        if let Some(patch) = entry.patch.as_mut() {
            patch.header.decision_digest = legacy.digest();
        }
        // A legacy tick's identity is commit hash v2, which does not cover
        // the receipt.
        entry.expected.commit_hash = crate::compute_commit_hash_v2(
            &entry.expected.state_root,
            &entry
                .parents
                .iter()
                .map(|parent| parent.commit_hash)
                .collect::<Vec<_>>(),
            &entry.expected.patch_digest,
            entry.patch.as_ref().unwrap().policy_id(),
        );
        entry.with_tick_receipt(legacy)
    }

    /// `entry` rechained onto `parent`, with the commit hash its own receipt
    /// selects recomputed for the new parent.
    fn rechained(
        mut entry: crate::ProvenanceEntry,
        parent: crate::ProvenanceRef,
    ) -> crate::ProvenanceEntry {
        entry.parents = vec![parent];
        entry.expected.commit_hash = crate::compute_commit_hash_for_receipt(
            &entry.expected.state_root,
            &[parent.commit_hash],
            &entry.expected.patch_digest,
            entry.patch.as_ref().unwrap().policy_id(),
            entry.tick_receipt.as_ref(),
        );
        entry
    }

    /// One real attributed plain tick and its retained provenance entry.
    fn one_attributed_tick() -> crate::ProvenanceEntry {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let mut provenance = mirrored_provenance(&runtime);
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                toy_increment_intent(TOY_INCREMENT_VARS),
            ))
            .unwrap();
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        provenance.entry(worldline_id, WorldlineTick::ZERO).unwrap()
    }

    /// `entry` with its receipt's attribution replaced and the patch header
    /// updated to the new receipt digest, but its commit hash left as it was.
    fn with_substituted_attribution(
        mut entry: crate::ProvenanceEntry,
        attribution: Vec<crate::TickSubmissionAttribution>,
    ) -> crate::ProvenanceEntry {
        let receipt = entry.tick_receipt.take().unwrap();
        let blocked_by = (0..receipt.entries().len())
            .map(|index| receipt.blocked_by(index).to_vec())
            .collect();
        let altered = crate::TickReceipt::try_from_retained_parts(
            receipt.tx(),
            receipt.entries().to_vec(),
            blocked_by,
        )
        .unwrap()
        .with_bound_attribution(attribution)
        .unwrap();
        if let Some(patch) = entry.patch.as_mut() {
            patch.header.decision_digest = altered.digest();
        }
        entry.with_tick_receipt(altered)
    }

    #[test]
    fn an_attributed_tick_retained_before_commit_binding_still_validates() {
        use crate::provenance_codec::{decode_local_commit_v1, encode_local_commit_v1};

        // Between attribution and commit binding, Echo retained attributed
        // ticks as EPRV0002 with commit hash v2. Rebuild one such record.
        let mut entry = one_attributed_tick();
        let receipt = entry.tick_receipt.take().unwrap();
        let blocked_by = (0..receipt.entries().len())
            .map(|index| receipt.blocked_by(index).to_vec())
            .collect();
        let unbound = crate::TickReceipt::try_from_retained_parts(
            receipt.tx(),
            receipt.entries().to_vec(),
            blocked_by,
        )
        .unwrap()
        .with_attribution(receipt.attribution().unwrap().to_vec())
        .unwrap();
        if let Some(patch) = entry.patch.as_mut() {
            patch.header.decision_digest = unbound.digest();
        }
        entry.expected.commit_hash = crate::compute_commit_hash_v2(
            &entry.expected.state_root,
            &entry
                .parents
                .iter()
                .map(|parent| parent.commit_hash)
                .collect::<Vec<_>>(),
            &entry.expected.patch_digest,
            entry.patch.as_ref().unwrap().policy_id(),
        );
        let entry = entry.with_tick_receipt(unbound);

        let bytes =
            encode_local_commit_v1(&entry).expect("the earlier attributed record validates");
        assert_eq!(&bytes[..8], b"EPRV0002");
        assert_eq!(decode_local_commit_v1(&bytes).unwrap(), entry);
    }

    #[test]
    fn substituting_attribution_under_a_ticks_commit_fails_validation() {
        use crate::provenance_codec::encode_local_commit_v1;

        let entry = one_attributed_tick();
        encode_local_commit_v1(&entry).expect("the committed tick validates");
        let original = entry.tick_receipt.clone().unwrap();
        let parent_hashes = entry
            .parents
            .iter()
            .map(|parent| parent.commit_hash)
            .collect::<Vec<_>>();
        let policy_id = entry.patch.as_ref().unwrap().policy_id();
        let commit_with = |receipt: &crate::TickReceipt| {
            crate::compute_commit_hash_for_receipt(
                &entry.expected.state_root,
                &parent_hashes,
                &entry.expected.patch_digest,
                policy_id,
                Some(receipt),
            )
        };
        // The tick's identity is commit hash v3 over its receipt digest.
        assert_eq!(commit_with(&original), entry.expected.commit_hash);
        assert_ne!(
            entry.expected.commit_hash,
            crate::compute_commit_hash_v2(
                &entry.expected.state_root,
                &parent_hashes,
                &entry.expected.patch_digest,
                policy_id,
            )
        );
        let mut records = original.attribution().unwrap().to_vec();
        assert_eq!(records.len(), 1);
        // Change only the attributed submission ID: same entries, same
        // decision, same patch, same state.
        records[0].submission_id = hash(200);
        let forged = with_substituted_attribution(entry.clone(), records);
        assert_ne!(
            forged.tick_receipt.as_ref().unwrap().digest(),
            original.digest(),
            "the receipt digest covers the attribution"
        );
        assert_ne!(
            commit_with(forged.tick_receipt.as_ref().unwrap()),
            forged.expected.commit_hash,
            "the commit hash covers the receipt digest"
        );
        assert!(
            matches!(
                encode_local_commit_v1(&forged),
                Err(crate::RetainedProvenanceError::Inconsistent("commit hash"))
            ),
            "altered attribution under the original commit hash must not validate"
        );
    }

    #[test]
    fn retained_ticks_keep_their_format_and_a_legacy_history_extends_with_attributed_ticks() {
        use crate::provenance_codec::{decode_local_commit_v1, encode_local_commit_v1};

        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let mut provenance = mirrored_provenance(&runtime);
        let mut store = mirrored_provenance(&runtime);
        for amount in [b"amount=1".as_slice(), b"amount=2".as_slice()] {
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    make_intent_kind("echo.intent/eint-v1"),
                    toy_increment_intent(amount),
                ))
                .unwrap();
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        }
        let first = provenance.entry(worldline_id, WorldlineTick::ZERO).unwrap();
        let second = provenance
            .entry(worldline_id, WorldlineTick::from_raw(1))
            .unwrap();

        // New ticks are commit-bound, written as version 3, and decode to
        // exactly themselves.
        let attributed_bytes = encode_local_commit_v1(&first).unwrap();
        assert_eq!(&attributed_bytes[..8], b"EPRV0003");
        assert_eq!(decode_local_commit_v1(&attributed_bytes).unwrap(), first);

        // The same tick without attribution is a legacy record: version 1,
        // no section, and its own commit hash v2.
        let legacy = without_attribution(first.clone());
        let legacy_bytes = encode_local_commit_v1(&legacy).unwrap();
        assert_eq!(&legacy_bytes[..8], b"EPRV0001");
        let decoded_legacy = decode_local_commit_v1(&legacy_bytes).unwrap();
        assert_eq!(decoded_legacy, legacy);
        assert_eq!(decoded_legacy.tick_receipt.unwrap().attribution(), None);
        assert_ne!(
            legacy.expected.commit_hash, first.expected.commit_hash,
            "an attributed tick's commit hash (v3) binds its receipt; the legacy form's (v2) does not"
        );
        // Stripping the section while keeping the v3 commit hash does not
        // validate: the stripped receipt selects v2.
        let mut stripped = legacy.clone();
        stripped.expected.commit_hash = first.expected.commit_hash;
        assert!(matches!(
            encode_local_commit_v1(&stripped),
            Err(crate::RetainedProvenanceError::Inconsistent("commit hash"))
        ));

        // A record cannot change version by relabelling.
        let mut relabelled_legacy = legacy_bytes;
        relabelled_legacy[..8].copy_from_slice(b"EPRV0002");
        assert!(decode_local_commit_v1(&relabelled_legacy).is_err());
        for other in [b"EPRV0001", b"EPRV0002"] {
            let mut relabelled_attributed = attributed_bytes.clone();
            relabelled_attributed[..8].copy_from_slice(other);
            assert!(decode_local_commit_v1(&relabelled_attributed).is_err());
        }

        // A legacy tick followed by an attributed tick is one valid history:
        // the attributed tick chains to the legacy tick's v2 identity.
        let legacy_ref = crate::ProvenanceRef {
            worldline_id,
            worldline_tick: WorldlineTick::ZERO,
            commit_hash: legacy.expected.commit_hash,
        };
        let second = rechained(second, legacy_ref);
        encode_local_commit_v1(&second).expect("the attributed successor validates");
        store.append_local_commit(legacy).unwrap();
        store.append_local_commit(second).unwrap();
        assert_eq!(
            store
                .entry(worldline_id, WorldlineTick::ZERO)
                .unwrap()
                .tick_receipt
                .unwrap()
                .attribution(),
            None
        );
        assert!(store
            .entry(worldline_id, WorldlineTick::from_raw(1))
            .unwrap()
            .tick_receipt
            .unwrap()
            .attribution()
            .is_some());
    }

    #[test]
    fn installed_contract_handler_runs_only_during_scheduler_owned_tick() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();

        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        let event_id = NodeId(envelope.ingress_id());
        let result_id = toy_increment_result_node_id(&event_id);
        let dispatch = runtime.ingest(envelope).unwrap();
        assert!(matches!(dispatch, IngressDisposition::Accepted { .. }));
        assert!(
            runtime_store(&runtime, worldline_id)
                .node(&result_id)
                .is_none(),
            "application dispatch must not call installed contract handlers synchronously"
        );

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].admitted_count, 1);

        let store = runtime_store(&runtime, worldline_id);
        assert!(store.node(&event_id).is_some());
        assert_eq!(
            store.node(&result_id).map(|node| node.ty),
            Some(make_type_id(TOY_INCREMENT_RESULT_TYPE))
        );
        assert!(matches!(
            store.node_attachment(&result_id),
            Some(crate::AttachmentValue::Atom(payload))
                if payload.type_id == make_type_id(TOY_INCREMENT_RESULT_TYPE)
                    && payload.bytes.as_ref() == TOY_INCREMENT_RESULT_BYTES
        ));
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);
    }

    #[test]
    fn installed_contract_handler_ignores_nonmatching_eint_operation() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let other_intent =
            echo_wasm_abi::pack_intent_v1(TOY_INCREMENT_OP_ID + 1, TOY_INCREMENT_VARS).unwrap();
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            other_intent,
        );
        let event_id = NodeId(envelope.ingress_id());
        let result_id = toy_increment_result_node_id(&event_id);
        runtime.ingest(envelope).unwrap();

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 1);

        let store = runtime_store(&runtime, worldline_id);
        assert!(store.node(&event_id).is_some());
        assert!(
            store.node(&result_id).is_none(),
            "installed contract handlers must only run for their generated op id"
        );
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);
    }

    #[cfg(feature = "application_root_profile")]
    #[test]
    fn application_profile_commits_the_tagged_application_root_and_verifies_only_under_it() {
        use crate::application_root::{profile_tagged_state_root, CommitmentProfile};

        let worldline_id = wl(1);
        let base =
            WorldlineState::empty().with_commitment_profile(CommitmentProfile::ApplicationRadixV0);
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        engine.register_rule(toy_increment_contract_rule()).unwrap();
        runtime
            .register_worldline(worldline_id, base.clone())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let mut provenance = mirrored_provenance(&runtime);
        assert_eq!(
            provenance.initial_boundary_hash(worldline_id).unwrap(),
            profile_tagged_state_root(&base.application_root()),
            "the initial boundary is committed under the profile too"
        );
        for index in 0..4_u8 {
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter { worldline_id },
                    make_intent_kind("echo.intent/eint-v1"),
                    toy_increment_intent(&[index]),
                ))
                .unwrap();
            let records =
                SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
                    .unwrap();
            let state = runtime.worldlines().get(&worldline_id).unwrap().state();
            let tagged = profile_tagged_state_root(&state.application_root_rebuilt());
            assert_eq!(records[0].state_root, tagged, "commit {index}");
            assert_eq!(state.state_root(), tagged, "commit {index}");
            assert_ne!(
                tagged,
                crate::snapshot::compute_state_root_for_warp_state(
                    state.warp_state(),
                    state.root()
                ),
                "the profile never reinterprets a legacy root"
            );
        }

        let live = runtime.worldlines().get(&worldline_id).unwrap().state();
        let replayed = provenance
            .replay_worldline_state(worldline_id, &base)
            .unwrap();
        assert_eq!(replayed.state_root(), live.state_root());
        assert_eq!(
            replayed.commitment_profile(),
            CommitmentProfile::ApplicationRadixV0
        );
        let legacy_base = base.with_commitment_profile(CommitmentProfile::LegacyReachableV1);
        assert!(
            matches!(
                provenance.replay_worldline_state(worldline_id, &legacy_base),
                Err(crate::provenance_store::ReplayError::InitialBoundaryHashMismatch { .. })
            ),
            "an application-profile history does not verify under the legacy profile"
        );

        let child_worldline_id = wl(43);
        runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id: make_strand_id("application-profile-fork"),
                    source_lane_id: worldline_id,
                    fork_tick: wt(3),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        WriterHeadKey {
                            worldline_id: child_worldline_id,
                            head_id: make_head_id("application-profile-child"),
                        },
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        None,
                        true,
                    )],
                    retention_posture: test_retention_posture(10),
                },
            )
            .unwrap();
        let source = runtime.worldlines().get(&worldline_id).unwrap().state();
        let child = runtime
            .worldlines()
            .get(&child_worldline_id)
            .unwrap()
            .state();
        assert_eq!(
            child.commitment_profile(),
            CommitmentProfile::ApplicationRadixV0
        );
        assert_eq!(child.state_root(), source.state_root());
    }

    #[cfg(feature = "application_root_shadow")]
    #[test]
    fn application_root_tracks_runtime_commits_forks_and_replay() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let mut provenance = mirrored_provenance(&runtime);
        let base = runtime
            .worldlines()
            .get(&worldline_id)
            .unwrap()
            .state()
            .clone();
        for index in 0..4_u8 {
            let envelope = IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                toy_increment_intent(&[index]),
            );
            runtime.ingest(envelope).unwrap();
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
            let state = runtime.worldlines().get(&worldline_id).unwrap().state();
            assert!(state.application_root_is_incremental(), "commit {index}");
            assert_eq!(
                state.application_root(),
                state.application_root_rebuilt(),
                "commit {index}"
            );
        }
        let live = runtime.worldlines().get(&worldline_id).unwrap().state();
        let replayed = provenance
            .replay_worldline_state(worldline_id, &base)
            .unwrap();
        assert_eq!(replayed.state_root(), live.state_root());
        assert!(replayed.application_root_is_incremental());
        assert_eq!(replayed.application_root(), live.application_root());

        let child_worldline_id = wl(42);
        let source_root = live.application_root();
        runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id: make_strand_id("application-root-fork"),
                    source_lane_id: worldline_id,
                    fork_tick: wt(3),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        WriterHeadKey {
                            worldline_id: child_worldline_id,
                            head_id: make_head_id("application-root-child"),
                        },
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        None,
                        true,
                    )],
                    retention_posture: test_retention_posture(10),
                },
            )
            .unwrap();
        let child = runtime
            .worldlines()
            .get(&child_worldline_id)
            .unwrap()
            .state();
        assert_eq!(child.application_root(), source_root);
        assert_eq!(child.application_root(), child.application_root_rebuilt());
    }

    #[test]
    fn fork_strand_registers_child_frontier_and_strand_relation() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-runtime");

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-source-commit",
        );

        let child_head_key = WriterHeadKey {
            worldline_id: child_worldline_id,
            head_id: make_head_id("child-default"),
        };
        let receipt = runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id,
                    source_lane_id,
                    fork_tick: wt(0),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        child_head_key,
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        None,
                        true,
                    )],
                    retention_posture: test_retention_posture(10),
                },
            )
            .unwrap();

        let child_frontier = runtime.worldlines().get(&child_worldline_id).unwrap();
        assert_eq!(child_frontier.frontier_tick(), wt(1));
        assert_eq!(child_frontier.state().current_tick(), wt(1));
        assert_eq!(
            child_frontier.state().state_root(),
            runtime
                .worldlines()
                .get(&source_lane_id)
                .unwrap()
                .state()
                .state_root()
        );

        let strand = runtime.strands().get(&strand_id).unwrap();
        assert_eq!(strand.fork_basis_ref, receipt.fork_basis_ref);
        assert_eq!(receipt.fork_basis_ref.source_lane_id, source_lane_id);
        assert_eq!(receipt.fork_basis_ref.fork_tick, wt(0));
        assert_eq!(receipt.child_worldline_id, child_worldline_id);
        assert_eq!(receipt.writer_heads, vec![child_head_key]);
        assert!(runtime.heads().get(&child_head_key).is_some());
        assert_eq!(provenance.len(child_worldline_id).unwrap(), 1);
    }

    #[test]
    fn session_default_posture_inherits_into_created_work() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-session-posture");
        let admission_scope = AdmissionScopeId::from_bytes([0x91; 32]);
        let session = test_session_context(1, CausalPosture::Shared, Some(admission_scope));

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-source-commit",
        );

        let child_head_key = WriterHeadKey {
            worldline_id: child_worldline_id,
            head_id: make_head_id("child-default"),
        };
        let request = ForkStrandRequest::from_session_default(
            strand_id,
            source_lane_id,
            wt(0),
            child_worldline_id,
            vec![WriterHead::with_routing(
                child_head_key,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            )],
            &session,
        )
        .unwrap();
        assert_eq!(
            request.retention_posture.causal_posture,
            CausalPosture::Shared
        );
        assert_eq!(
            request.retention_posture.posture_derivation,
            PostureDerivation::SessionDefault
        );
        assert_eq!(
            request.retention_posture.admission_scope,
            Some(admission_scope)
        );

        let receipt = runtime.fork_strand(&mut provenance, request).unwrap();
        let strand = runtime.strands().get(&strand_id).unwrap();
        assert_eq!(receipt.retention_posture, strand.retention_posture);
        assert_eq!(
            strand.retention_posture.posture_derivation,
            PostureDerivation::SessionDefault
        );
        assert_eq!(
            strand.retention_posture.admission_scope,
            Some(admission_scope)
        );
    }

    #[test]
    fn debugger_fork_defaults_to_non_shared_posture() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-debugger-posture");
        let session = test_session_context(
            2,
            CausalPosture::Shared,
            Some(AdmissionScopeId::from_bytes([0x92; 32])),
        );

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-source-commit",
        );

        let child_head_key = WriterHeadKey {
            worldline_id: child_worldline_id,
            head_id: make_head_id("child-default"),
        };
        let request = ForkStrandRequest::debugger_default(
            strand_id,
            source_lane_id,
            wt(0),
            child_worldline_id,
            vec![WriterHead::with_routing(
                child_head_key,
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                true,
            )],
            &session,
        )
        .unwrap();
        assert_ne!(
            request.retention_posture.causal_posture,
            CausalPosture::Shared
        );
        assert_eq!(
            request.retention_posture.causal_posture,
            CausalPosture::AuthorOnly
        );
        assert_eq!(
            request.retention_posture.posture_derivation,
            PostureDerivation::DebuggerDefault
        );
        assert_eq!(request.retention_posture.admission_scope, None);

        let receipt = runtime.fork_strand(&mut provenance, request).unwrap();
        let strand = runtime.strands().get(&strand_id).unwrap();
        assert_eq!(receipt.retention_posture, strand.retention_posture);
        assert_eq!(
            strand.retention_posture.posture_derivation,
            PostureDerivation::DebuggerDefault
        );
        assert_eq!(strand.retention_posture.admission_scope, None);
    }

    #[test]
    fn fork_strand_from_non_tip_tick_materializes_historical_basis() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-non-tip");

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-source-commit-a",
        );
        let historical_state = provenance
            .replay_worldline_state_at(
                source_lane_id,
                runtime.worldlines().get(&source_lane_id).unwrap().state(),
                wt(1),
            )
            .unwrap();
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-source-commit-b",
        );

        let child_head_key = WriterHeadKey {
            worldline_id: child_worldline_id,
            head_id: make_head_id("child-default"),
        };
        runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id,
                    source_lane_id,
                    fork_tick: wt(0),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        child_head_key,
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        None,
                        true,
                    )],
                    retention_posture: test_retention_posture(11),
                },
            )
            .unwrap();

        let child_frontier = runtime.worldlines().get(&child_worldline_id).unwrap();
        assert_eq!(child_frontier.frontier_tick(), wt(1));
        assert_eq!(child_frontier.state().current_tick(), wt(1));
        assert_eq!(
            child_frontier.state().state_root(),
            historical_state.state_root()
        );
        assert_eq!(provenance.len(child_worldline_id).unwrap(), 1);
    }

    #[test]
    fn fork_strand_rejects_empty_writer_heads_and_rolls_back() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-empty-heads");

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-empty-heads-source",
        );

        let err = runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id,
                    source_lane_id,
                    fork_tick: wt(0),
                    child_worldline_id,
                    writer_heads: Vec::new(),
                    retention_posture: test_retention_posture(12),
                },
            )
            .unwrap_err();

        assert!(matches!(
            err,
            RuntimeError::Strand(StrandError::InvariantViolation(
                "INV-S2: v1 strands must carry exactly one writer head"
            ))
        ));
        assert!(runtime.worldlines().get(&child_worldline_id).is_none());
        assert!(runtime.strands().get(&strand_id).is_none());
        assert!(provenance.len(child_worldline_id).is_err());
        assert_eq!(provenance.len(source_lane_id).unwrap(), 1);
    }

    #[test]
    fn fork_strand_rolls_back_runtime_and_provenance_on_error() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let source_lane_id = wl(1);
        let child_worldline_id = wl(2);
        let strand_id = make_strand_id("fork-rollback");

        runtime
            .register_worldline(source_lane_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            source_lane_id,
            "source-default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        commit_one_tick(
            &mut runtime,
            &mut provenance,
            &mut engine,
            source_lane_id,
            "fork-rollback-source",
        );

        let wrong_head_key = WriterHeadKey {
            worldline_id: source_lane_id,
            head_id: make_head_id("wrong-worldline"),
        };
        let err = runtime
            .fork_strand(
                &mut provenance,
                ForkStrandRequest {
                    strand_id,
                    source_lane_id,
                    fork_tick: wt(0),
                    child_worldline_id,
                    writer_heads: vec![WriterHead::with_routing(
                        wrong_head_key,
                        PlaybackMode::Play,
                        InboxPolicy::AcceptAll,
                        Some(InboxAddress("wrong-worldline".to_owned())),
                        false,
                    )],
                    retention_posture: test_retention_posture(12),
                },
            )
            .unwrap_err();

        assert!(matches!(
            err,
            RuntimeError::Strand(StrandError::InvariantViolation(_))
        ));
        assert!(runtime.worldlines().get(&child_worldline_id).is_none());
        assert!(runtime.strands().get(&strand_id).is_none());
        assert!(runtime.heads().get(&wrong_head_key).is_none());
        assert!(provenance.len(child_worldline_id).is_err());
        assert_eq!(provenance.len(source_lane_id).unwrap(), 1);
    }

    fn noop_runtime_rule(rule_name: &'static str) -> RewriteRule {
        RewriteRule {
            id: [1; 32],
            name: rule_name,
            left: PatternGraph { nodes: vec![] },
            matcher: runtime_marker_matches,
            executor: crate::RuleExecutor::observed(|_view, _scope, _delta| {}),
            compute_footprint: |_view, _scope| crate::Footprint::default(),
            factor_mask: 0,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    fn test_rule_id(rule_name: &str) -> Hash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"echo.coordinator.test-rule");
        hasher.update(rule_name.as_bytes());
        hasher.finalize().into()
    }

    fn shared_footprint_runtime_rule(rule_name: &'static str) -> RewriteRule {
        RewriteRule {
            id: test_rule_id(rule_name),
            name: rule_name,
            left: PatternGraph { nodes: vec![] },
            matcher: |_view, _scope| true,
            executor: crate::RuleExecutor::observed(|_view, _scope, _delta| {}),
            compute_footprint: |view, _scope| {
                let mut footprint = crate::Footprint::default();
                footprint
                    .n_write
                    .insert_with_warp(view.warp_id(), make_node_id("shared-footprint"));
                footprint.factor_mask = 1;
                footprint
            },
            factor_mask: 0,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    #[allow(clippy::panic)]
    fn panic_runtime_rule(rule_name: &'static str) -> RewriteRule {
        RewriteRule {
            id: [2; 32],
            name: rule_name,
            left: PatternGraph { nodes: vec![] },
            matcher: runtime_panic_matches,
            executor: crate::RuleExecutor::observed(|_view, _scope, _delta| {
                std::panic::panic_any("runtime-commit-panic")
            }),
            compute_footprint: |_view, _scope| crate::Footprint::default(),
            factor_mask: 0,
            conflict_policy: ConflictPolicy::Abort,
            join_fn: None,
        }
    }

    #[test]
    fn lawful_rejection_does_not_fault_head() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        engine
            .register_rule(shared_footprint_runtime_rule("cmd/shared-footprint"))
            .unwrap();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let kind = make_intent_kind("test");
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                kind,
                b"conflict-a".to_vec(),
            ))
            .unwrap();
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                kind,
                b"conflict-b".to_vec(),
            ))
            .unwrap();

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].head_key, head_key);
        assert_eq!(runtime.scheduler_fault_count(), 0);
        assert!(runtime.scheduler_fault_for_head(&head_key).is_none());
        assert!(runtime.scheduler_runtime_fault().is_none());
        let (_, receipt, _) = runtime
            .worldlines
            .get(&worldline_id)
            .unwrap()
            .state()
            .tick_history()
            .last()
            .unwrap();
        assert!(receipt.entries().iter().any(|entry| {
            entry.disposition
                == crate::receipt::TickReceiptDisposition::Rejected(
                    crate::receipt::TickReceiptRejection::FootprintConflict,
                )
        }));
    }

    #[test]
    fn default_and_named_routes_are_deterministic() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let default_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let named_key = register_head(
            &mut runtime,
            worldline_id,
            "orders",
            Some("orders"),
            false,
            InboxPolicy::AcceptAll,
        );

        let kind = make_intent_kind("test");
        let default_env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"default".to_vec(),
        );
        let named_env = IngressEnvelope::local_intent(
            IngressTarget::InboxAddress {
                worldline_id,
                inbox: InboxAddress("orders".to_string()),
            },
            kind,
            b"named".to_vec(),
        );

        let default_result = runtime.ingest(default_env).unwrap();
        let named_result = runtime.ingest(named_env).unwrap();
        let default_id = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"default".to_vec(),
        )
        .ingress_id();
        let named_id = IngressEnvelope::local_intent(
            IngressTarget::InboxAddress {
                worldline_id,
                inbox: InboxAddress("orders".to_string()),
            },
            kind,
            b"named".to_vec(),
        )
        .ingress_id();

        assert!(matches!(
            default_result,
            IngressDisposition::Accepted { ingress_id, head_key, .. }
                if ingress_id == default_id && head_key == default_key
        ));
        assert!(matches!(
            named_result,
            IngressDisposition::Accepted { ingress_id, head_key, .. }
                if ingress_id == named_id && head_key == named_key
        ));
    }

    #[test]
    fn duplicate_public_inbox_is_rejected() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let head_a = WriterHead::with_routing(
            WriterHeadKey {
                worldline_id,
                head_id: make_head_id("a"),
            },
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            Some(InboxAddress("orders".to_string())),
            true,
        );
        let head_b = WriterHead::with_routing(
            WriterHeadKey {
                worldline_id,
                head_id: make_head_id("b"),
            },
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            Some(InboxAddress("orders".to_string())),
            false,
        );

        runtime.register_writer_head(head_a).unwrap();
        let err = runtime.register_writer_head(head_b).unwrap_err();
        assert!(matches!(err, RuntimeError::DuplicateInboxAddress { .. }));
    }

    #[test]
    fn duplicate_ingress_is_scoped_to_the_resolved_head() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let default_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let named_key = register_head(
            &mut runtime,
            worldline_id,
            "orders",
            Some("orders"),
            false,
            InboxPolicy::AcceptAll,
        );

        let kind = make_intent_kind("test");
        let default_env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"same-payload".to_vec(),
        );
        let named_env = IngressEnvelope::local_intent(
            IngressTarget::InboxAddress {
                worldline_id,
                inbox: InboxAddress("orders".to_owned()),
            },
            kind,
            b"same-payload".to_vec(),
        );

        assert!(matches!(
            runtime.ingest(default_env.clone()).unwrap(),
            IngressDisposition::Accepted { ingress_id, head_key, .. }
                if ingress_id == default_env.ingress_id() && head_key == default_key
        ));
        assert!(matches!(
            runtime.ingest(default_env.clone()).unwrap(),
            IngressDisposition::Duplicate { ingress_id, head_key, .. }
                if ingress_id == default_env.ingress_id() && head_key == default_key
        ));

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 1);

        assert!(matches!(
            runtime.ingest(named_env.clone()).unwrap(),
            IngressDisposition::Accepted { ingress_id, head_key, .. }
                if ingress_id == named_env.ingress_id() && head_key == named_key
        ));
        assert!(matches!(
            runtime.ingest(named_env).unwrap(),
            IngressDisposition::Duplicate { ingress_id, head_key, .. }
                if ingress_id == default_env.ingress_id() && head_key == named_key
        ));
    }

    #[test]
    fn submission_event_is_content_addressed_by_intent_bytes_and_target() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let default_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let named_key = register_head(
            &mut runtime,
            worldline_id,
            "orders",
            Some("orders"),
            false,
            InboxPolicy::AcceptAll,
        );

        let kind = make_intent_kind("test");
        let default_env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"same-payload".to_vec(),
        );
        let named_env = IngressEnvelope::local_intent(
            IngressTarget::InboxAddress {
                worldline_id,
                inbox: InboxAddress("orders".to_owned()),
            },
            kind,
            b"same-payload".to_vec(),
        );

        let default_accepted = match runtime.ingest(default_env.clone()).unwrap() {
            IngressDisposition::Accepted {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
            } => Some((ingress_id, head_key, submission_id, submission_generation)),
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => None,
        };
        assert!(
            default_accepted.is_some(),
            "default submission should be accepted"
        );
        let Some((default_ingress, default_head, default_submission, default_generation)) =
            default_accepted
        else {
            return;
        };

        let named_accepted = match runtime.ingest(named_env.clone()).unwrap() {
            IngressDisposition::Accepted {
                ingress_id,
                head_key,
                submission_id,
                submission_generation,
            } => Some((ingress_id, head_key, submission_id, submission_generation)),
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => None,
        };
        assert!(
            named_accepted.is_some(),
            "named submission should be accepted"
        );
        let Some((named_ingress, named_head, named_submission, named_generation)) = named_accepted
        else {
            return;
        };

        assert_eq!(default_ingress, default_env.ingress_id());
        assert_eq!(named_ingress, named_env.ingress_id());
        assert_eq!(default_ingress, named_ingress);
        assert_eq!(default_head, default_key);
        assert_eq!(named_head, named_key);
        assert_ne!(
            default_submission, named_submission,
            "same canonical intent bytes routed to different heads must have distinct submission ids"
        );
        assert_eq!(default_generation.as_u64(), 1);
        assert_eq!(named_generation.as_u64(), 2);

        let default_record = runtime.witnessed_submission(&default_submission);
        assert!(
            default_record.is_some(),
            "default submission should be recorded"
        );
        let Some(default_record) = default_record else {
            return;
        };
        assert_eq!(default_record.ingress_id, default_env.ingress_id());
        assert_eq!(default_record.head_key, default_key);
        assert_eq!(default_record.submission_generation, default_generation);

        let named_record = runtime.witnessed_submission(&named_submission);
        assert!(
            named_record.is_some(),
            "named submission should be recorded"
        );
        let Some(named_record) = named_record else {
            return;
        };
        assert_eq!(named_record.ingress_id, named_env.ingress_id());
        assert_eq!(named_record.head_key, named_key);
        assert_eq!(named_record.submission_generation, named_generation);
    }

    #[test]
    fn duplicate_submission_returns_same_submission_identity_without_duplicate_history() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"duplicate".to_vec(),
        );

        let first = runtime.ingest(env.clone()).unwrap();
        let duplicate = runtime.ingest(env).unwrap();

        let first_accepted = match first {
            IngressDisposition::Accepted {
                submission_id,
                submission_generation,
                ..
            } => Some((submission_id, submission_generation)),
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => None,
        };
        assert!(
            first_accepted.is_some(),
            "first submission should be accepted"
        );
        let Some((first_submission, first_generation)) = first_accepted else {
            return;
        };

        let duplicate_posture = match duplicate {
            IngressDisposition::Duplicate {
                submission_id,
                submission_generation,
                ..
            } => Some((submission_id, submission_generation)),
            IngressDisposition::Accepted { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => None,
        };
        assert!(
            duplicate_posture.is_some(),
            "second submission should be duplicate"
        );
        let Some((duplicate_submission, duplicate_generation)) = duplicate_posture else {
            return;
        };

        assert_eq!(first_submission, duplicate_submission);
        assert_eq!(first_generation, duplicate_generation);
        assert_eq!(runtime.witnessed_submission_count(), 1);
    }

    #[test]
    fn submission_history_does_not_advance_worldline_tick() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"pending".to_vec(),
        );
        let ingress_id = env.ingress_id();

        assert!(matches!(
            runtime.ingest(env).unwrap(),
            IngressDisposition::Accepted { .. }
        ));

        assert_eq!(runtime.global_tick(), gt(0));
        let frontier = runtime.worldlines().get(&worldline_id).unwrap();
        assert_eq!(frontier.frontier_tick(), wt(0));
        assert!(!frontier
            .state()
            .contains_committed_ingress(&head_key, &ingress_id));
        assert_eq!(
            runtime
                .heads
                .get(&head_key)
                .unwrap()
                .inbox()
                .pending_count(),
            1
        );
        assert_eq!(runtime.witnessed_submission_count(), 1);
    }

    #[test]
    fn witnessed_submission_persistence_restores_envelope_without_ticking() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"pending-persisted".to_vec(),
        );
        let accepted = runtime.submit_intent(env.clone()).unwrap();
        let (submission_id, submission_generation) = match accepted {
            IntentSubmissionDisposition::Accepted {
                submission_id,
                submission_generation,
                ..
            } => (submission_id, submission_generation),
            IntentSubmissionDisposition::Duplicate { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("first submission should be accepted")
            }
        };

        let snapshot = runtime.witnessed_submission_persistence_snapshot().unwrap();
        assert_eq!(snapshot.len(), 1);

        let mut restored = WorldlineRuntime::new();
        restored
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let restored_head = register_head(
            &mut restored,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();

        let restored_record = restored
            .witnessed_submission(&submission_id)
            .expect("restored runtime should have witnessed submission");
        assert_eq!(restored_record.submission_generation, submission_generation);
        assert_eq!(restored_record.head_key, head_key);
        assert_eq!(
            restored
                .witnessed_submission_envelope(&submission_id)
                .expect("restored runtime should retain canonical envelope")
                .ingress_id(),
            env.ingress_id()
        );
        assert_eq!(restored.global_tick(), gt(0));
        assert_eq!(
            restored
                .worldlines()
                .get(&worldline_id)
                .unwrap()
                .frontier_tick(),
            wt(0)
        );
        assert_eq!(
            restored
                .heads
                .get(&restored_head)
                .unwrap()
                .inbox()
                .pending_count(),
            0,
            "recovery must not stage scheduler-visible inbox work"
        );
        assert_eq!(restored.ticketed_runtime_ingress_count(), 0);
    }

    #[test]
    fn duplicate_submit_after_persistence_restore_returns_duplicate() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(2);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"duplicate-after-restore".to_vec(),
        );
        let accepted = runtime.submit_intent(env.clone()).unwrap();
        let (submission_id, submission_generation) = match accepted {
            IntentSubmissionDisposition::Accepted {
                submission_id,
                submission_generation,
                ..
            } => (submission_id, submission_generation),
            IntentSubmissionDisposition::Duplicate { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("first submission should be accepted")
            }
        };
        let snapshot = runtime.witnessed_submission_persistence_snapshot().unwrap();

        let mut restored = WorldlineRuntime::new();
        restored
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut restored,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        restored
            .restore_witnessed_submission_persistence(snapshot)
            .unwrap();

        assert!(matches!(
            restored.submit_intent(env).unwrap(),
            IntentSubmissionDisposition::Duplicate {
                submission_id: restored_submission,
                submission_generation: restored_generation,
                ..
            } if restored_submission == submission_id && restored_generation == submission_generation
        ));
        assert_eq!(restored.witnessed_submission_count(), 1);
    }

    #[test]
    fn witnessed_submission_persistence_snapshot_rejects_replayed_submission_without_envelope() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(3);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"replayed-without-envelope".to_vec(),
        );
        let submission_id = match runtime.submit_intent(env).unwrap() {
            IntentSubmissionDisposition::Accepted { submission_id, .. } => submission_id,
            IntentSubmissionDisposition::Duplicate { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("first submission should be accepted")
            }
        };
        let replay_records = runtime.witnessed_submission_replay_records();

        let mut replayed = WorldlineRuntime::new();
        replayed
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut replayed,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        replayed
            .replay_witnessed_submissions(replay_records)
            .unwrap();

        assert_eq!(replayed.witnessed_submission_count(), 1);
        assert!(matches!(
            replayed.witnessed_submission_persistence_snapshot(),
            Err(RuntimeError::WitnessedSubmissionEnvelopeUnavailable(id)) if id == submission_id
        ));
    }

    #[test]
    fn persistence_restore_rejects_mismatched_envelope_without_partial_import() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(4);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"original".to_vec(),
        );
        runtime.submit_intent(env).unwrap();
        let mut record = runtime
            .witnessed_submission_persistence_snapshot()
            .unwrap()
            .records()[0]
            .clone();
        record.envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"different".to_vec(),
        );
        let snapshot = WitnessedSubmissionPersistenceSnapshot::new(vec![record]);

        let mut restored = WorldlineRuntime::new();
        restored
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut restored,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        assert!(matches!(
            restored.restore_witnessed_submission_persistence(snapshot),
            Err(RuntimeError::IntentSubmissionReplayMismatch(_))
        ));
        assert_eq!(restored.witnessed_submission_count(), 0);
        assert!(restored
            .witnessed_submission_persistence_snapshot()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn receipt_correlation_restore_rejects_causal_parents_not_bound_by_envelope() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(5);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let parent_receipt_ref = CausalTickReceiptRef {
            worldline_id,
            worldline_tick_after: wt(7),
            commit_global_tick: gt(7),
            commit_hash: hash(71),
            submission_id: hash(72),
            ticket_digest: hash(73),
            receipt_content_digest: hash(74),
        };
        let envelope = IngressEnvelope::local_intent_with_causal_parents(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"restore-parent-binding".to_vec(),
            vec![crate::IngressCausalParent::TickReceipt {
                receipt_ref: parent_receipt_ref,
            }],
        );
        let mut provenance = mirrored_provenance(&runtime);
        let correlation = commit_ticketed_envelope(
            &mut runtime,
            &mut provenance,
            &mut engine,
            head_key,
            envelope,
            hash(75),
        );
        assert_eq!(correlation.causal_parent_receipts, vec![parent_receipt_ref]);

        let canonical_persisted = ReceiptCorrelationPersistenceRecord::from(&correlation);
        let mut persisted = canonical_persisted.clone();
        persisted.causal_parent_receipts = vec![CausalTickReceiptRef {
            ticket_digest: hash(76),
            ..parent_receipt_ref
        }];
        runtime.receipt_correlations_by_ticketed_ingress.clear();
        runtime.receipt_correlation_by_submission.clear();
        runtime.receipt_correlation_by_ticket.clear();

        assert!(matches!(
            runtime.restore_receipt_correlation(&persisted),
            Err(RuntimeError::ReceiptCorrelationReplayMismatch(digest))
                if digest == persisted.causal_receipt_ref.identity_digest()
        ));
        assert_eq!(runtime.receipt_correlation_count(), 0);

        runtime.receipt_correlation_by_receipt_ref.clear();
        runtime.receipt_correlations_by_current_basis.clear();
        runtime
            .restore_receipt_correlation(&canonical_persisted)
            .unwrap();
        assert_eq!(
            runtime
                .receipt_correlation_for_receipt_ref(&correlation.causal_receipt_ref)
                .map(|restored| restored.ticketed_ingress_id),
            Some(correlation.ticketed_ingress_id)
        );
        assert_eq!(
            runtime
                .receipt_correlations_for_current_basis(
                    correlation.causal_receipt_ref.worldline_id,
                    correlation.causal_receipt_ref.worldline_tick_after,
                    correlation.causal_receipt_ref.commit_hash,
                )
                .map(|restored| restored.ticketed_ingress_id)
                .collect::<Vec<_>>(),
            vec![correlation.ticketed_ingress_id]
        );
    }

    #[test]
    fn receipt_correlation_restore_accepts_an_attributed_no_match_beside_an_applied_submission() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let head_key = runtime
            .resolve_target(&IngressTarget::DefaultWriter { worldline_id })
            .unwrap();
        let matched = stage_ticketed_envelope(
            &mut runtime,
            head_key,
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("echo.intent/eint-v1"),
                toy_increment_intent(TOY_INCREMENT_VARS),
            ),
            hash(83),
        );
        let unmatched = stage_ticketed_envelope(
            &mut runtime,
            head_key,
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"no rule matches this".to_vec(),
            ),
            hash(84),
        );
        let mut provenance = mirrored_provenance(&runtime);
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        let matched = runtime
            .receipt_correlation_for_ticketed_ingress(&matched)
            .unwrap()
            .clone();
        let unmatched = runtime
            .receipt_correlation_for_ticketed_ingress(&unmatched)
            .unwrap()
            .clone();
        assert_eq!(
            matched.worldline_tick_after, unmatched.worldline_tick_after,
            "both submissions are decided by one tick"
        );
        assert!(matches!(
            runtime.observe_intent_outcome(&unmatched.submission_id),
            IntentOutcomeObservation::Decided {
                decision: IntentOutcomeDecision::NoMatchingRule,
                ..
            }
        ));

        // The receipt has an entry, none scoped to the unmatched submission,
        // yet its attribution names it, so its correlation restores.
        let persisted = ReceiptCorrelationPersistenceRecord::from(&unmatched);
        runtime.receipt_correlations_by_ticketed_ingress.clear();
        runtime.receipt_correlation_by_submission.clear();
        runtime.receipt_correlation_by_ticket.clear();
        runtime.receipt_correlation_by_receipt_ref.clear();
        runtime.receipt_correlations_by_current_basis.clear();
        runtime.restore_receipt_correlation(&persisted).unwrap();
        assert!(runtime
            .receipt_correlation_for_submission(&unmatched.submission_id)
            .is_some());
    }

    #[test]
    fn receipt_correlation_restore_rejects_receipt_without_submission_ingress() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let head_key = runtime
            .resolve_target(&IngressTarget::DefaultWriter { worldline_id })
            .unwrap();
        let first_envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        let mut provenance = mirrored_provenance(&runtime);
        let first_correlation = commit_ticketed_envelope(
            &mut runtime,
            &mut provenance,
            &mut engine,
            head_key,
            first_envelope,
            hash(81),
        );
        assert!(matches!(
            runtime.observe_app_intent_outcome(&first_correlation.submission_id),
            IntentOutcome::Applied { .. }
        ));

        let unrelated_envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"unrelated-submission".to_vec(),
        );
        let unrelated_submission_id = match runtime.submit_intent(unrelated_envelope).unwrap() {
            IntentSubmissionDisposition::Accepted { submission_id, .. } => submission_id,
            IntentSubmissionDisposition::Duplicate { .. }
            | IntentSubmissionDisposition::AlreadyPresentInInheritedHistory { .. } => {
                panic!("unrelated submission must be newly witnessed")
            }
        };
        let unrelated_ticket_digest = hash(82);
        let mut persisted = ReceiptCorrelationPersistenceRecord::from(&first_correlation);
        persisted.submission_id = unrelated_submission_id;
        persisted.ticket_digest = unrelated_ticket_digest;
        persisted.causal_receipt_ref.submission_id = unrelated_submission_id;
        persisted.causal_receipt_ref.ticket_digest = unrelated_ticket_digest;

        assert!(matches!(
            runtime.restore_receipt_correlation(&persisted),
            Err(RuntimeError::ReceiptCorrelationReplayMismatch(digest))
                if digest == persisted.causal_receipt_ref.identity_digest()
        ));
        assert!(runtime
            .receipt_correlation_for_submission(&unrelated_submission_id)
            .is_none());
    }

    #[test]
    fn submit_app_intent_returns_handle_without_ticking() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(4);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"app-submit".to_vec(),
        );

        let handle = runtime.submit_app_intent(env.clone()).unwrap();

        assert_eq!(handle.ingress_id, env.ingress_id());
        assert_eq!(handle.head_key, head_key);
        assert_eq!(handle.submission_generation.as_u64(), 1);
        assert!(!handle.duplicate);
        assert_eq!(runtime.global_tick(), gt(0));
        assert_eq!(
            runtime
                .worldlines()
                .get(&worldline_id)
                .unwrap()
                .frontier_tick(),
            wt(0)
        );
        assert_eq!(runtime.ticketed_runtime_ingress_count(), 0);
    }

    #[test]
    fn observe_app_intent_outcome_reports_unknown_and_pending() {
        let mut runtime = WorldlineRuntime::new();
        let unknown_submission = hash(99);
        assert!(matches!(
            runtime.observe_app_intent_outcome(&unknown_submission),
            IntentOutcome::Unknown { submission_id } if submission_id == unknown_submission
        ));

        let worldline_id = wl(5);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let handle = runtime
            .submit_app_intent(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"pending-app".to_vec(),
            ))
            .unwrap();

        assert!(matches!(
            runtime.observe_app_intent_outcome(&handle.submission_id),
            IntentOutcome::Pending {
                submission_id,
                submission_generation,
                ticketed_ingress_id: None,
            } if submission_id == handle.submission_id
                && submission_generation == handle.submission_generation
        ));
    }

    fn attributed_test_head() -> WriterHeadKey {
        WriterHeadKey {
            worldline_id: wl(6),
            head_id: make_head_id("default"),
        }
    }

    /// A correlation for the submission that ingress `ingress` derives to on
    /// the test head, as the identity law requires.
    fn attributed_test_correlation(ingress: u8) -> ReceiptCorrelationRecord {
        let head_key = attributed_test_head();
        let submission_id = derive_intent_submission_id(head_key, hash(ingress));
        ReceiptCorrelationRecord {
            ticketed_ingress_id: hash(1),
            submission_id,
            ticket_digest: hash(3),
            ingress_id: hash(ingress),
            head_key,
            contract: None,
            commit_global_tick: gt(7),
            worldline_tick_after: wt(8),
            tick_receipt_digest: hash(9),
            commit_hash: hash(10),
            causal_receipt_ref: CausalTickReceiptRef {
                worldline_id: head_key.worldline_id,
                worldline_tick_after: wt(8),
                commit_global_tick: gt(7),
                commit_hash: hash(10),
                submission_id,
                ticket_digest: hash(3),
                receipt_content_digest: hash(9),
            },
            causal_parent_receipts: Vec::new(),
        }
    }

    fn attributed_test_submission(ingress: u8) -> Hash {
        attributed_test_correlation(ingress).submission_id
    }

    /// An Action-shaped receipt: three entries, the middle one rejected for a
    /// conflict with the first, attributed to the submissions of ingress 21,
    /// 22 and 23 in that entry order.
    fn attributed_action_receipt() -> crate::TickReceipt {
        let entry = |rule: u8, disposition| crate::TickReceiptEntry {
            rule_id: hash(rule),
            scope_hash: hash(40),
            scope: crate::NodeKey {
                warp_id: crate::ident::make_warp_id("attributed-outcome"),
                local_id: make_node_id("target"),
            },
            disposition,
        };
        let mut attribution = [21, 22, 23]
            .into_iter()
            .zip(0_u32..)
            .map(|(ingress, entry)| crate::TickSubmissionAttribution {
                submission_id: attributed_test_submission(ingress),
                decision: crate::TickSubmissionDecision::ReceiptEntries(vec![entry]),
            })
            .collect::<Vec<_>>();
        attribution.sort_by_key(|record| record.submission_id);
        crate::TickReceipt::new(
            crate::TxId::from_raw(9),
            vec![
                entry(31, TickReceiptDisposition::Applied),
                entry(
                    32,
                    TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict),
                ),
                entry(33, TickReceiptDisposition::Applied),
            ],
            vec![Vec::new(), vec![0], Vec::new()],
        )
        .with_attribution(attribution)
        .expect("the attribution fits the receipt")
    }

    #[test]
    fn attributed_outcomes_resolve_from_the_receipt_alone() {
        let receipt = attributed_action_receipt();
        let attribution = receipt.attribution().expect("attributed");
        // Each submission resolves with no sibling correlation present, which
        // the legacy positional rule cannot do.
        assert_eq!(
            attributed_outcome_decision(&receipt, attribution, &attributed_test_correlation(23)),
            Some(IntentOutcomeDecision::Applied {
                receipt_entry_index: 2,
                rule_id: hash(33),
            })
        );
        assert_eq!(
            attributed_outcome_decision(&receipt, attribution, &attributed_test_correlation(22)),
            Some(IntentOutcomeDecision::Rejected {
                receipt_entry_index: 1,
                rule_id: hash(32),
                reason: TickReceiptRejection::FootprintConflict,
                blocked_by: vec![0],
            })
        );
        // A submission the tick did not decide has no attributed outcome.
        assert_eq!(
            attributed_outcome_decision(&receipt, attribution, &attributed_test_correlation(24)),
            None
        );
        // A correlation whose ingress does not derive to its submission names
        // no decision, even though the submission is attributed.
        let mut inconsistent = attributed_test_correlation(23);
        inconsistent.ingress_id = hash(99);
        assert_eq!(
            attributed_outcome_decision(&receipt, attribution, &inconsistent),
            None
        );
    }

    #[test]
    fn an_attributed_no_match_is_a_decision_and_ambiguity_is_refused() {
        let no_match = crate::TickReceipt::new(crate::TxId::from_raw(9), Vec::new(), Vec::new())
            .with_attribution(vec![crate::TickSubmissionAttribution {
                submission_id: attributed_test_submission(21),
                decision: crate::TickSubmissionDecision::NoMatchingRule,
            }])
            .expect("attributed");
        assert_eq!(
            attributed_outcome_decision(
                &no_match,
                no_match.attribution().expect("attributed"),
                &attributed_test_correlation(21)
            ),
            Some(IntentOutcomeDecision::NoMatchingRule)
        );

        // Two entries for one submission, with no provider rule to choose
        // between them, name no single decision.
        let receipt = attributed_action_receipt();
        let two_entries = crate::TickReceipt::new(
            crate::TxId::from_raw(9),
            receipt.entries().to_vec(),
            vec![Vec::new(), vec![0], Vec::new()],
        )
        .with_attribution(vec![crate::TickSubmissionAttribution {
            submission_id: attributed_test_submission(21),
            decision: crate::TickSubmissionDecision::ReceiptEntries(vec![0, 2]),
        }])
        .expect("attributed");
        assert_eq!(
            attributed_outcome_decision(
                &two_entries,
                two_entries.attribution().expect("attributed"),
                &attributed_test_correlation(21)
            ),
            None
        );

        let outcome = IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
            correlation: Box::new(attributed_test_correlation(21)),
            decision: IntentOutcomeDecision::NoMatchingRule,
        });
        assert_eq!(
            outcome,
            IntentOutcome::NoMatchingRule {
                submission_id: attributed_test_submission(21),
                causal_receipt_ref: attributed_test_correlation(21).causal_receipt_ref,
            }
        );
    }

    #[test]
    fn app_intent_outcome_maps_decisions_and_missing_receipt_evidence() {
        let head_key = WriterHeadKey {
            worldline_id: wl(6),
            head_id: make_head_id("default"),
        };
        let causal_receipt_ref = CausalTickReceiptRef {
            worldline_id: head_key.worldline_id,
            worldline_tick_after: wt(8),
            commit_global_tick: gt(7),
            commit_hash: hash(10),
            submission_id: hash(2),
            ticket_digest: hash(3),
            receipt_content_digest: hash(9),
        };
        let correlation = ReceiptCorrelationRecord {
            ticketed_ingress_id: hash(1),
            submission_id: hash(2),
            ticket_digest: hash(3),
            ingress_id: hash(4),
            head_key,
            contract: None,
            commit_global_tick: gt(7),
            worldline_tick_after: wt(8),
            tick_receipt_digest: hash(9),
            commit_hash: hash(10),
            causal_receipt_ref,
            causal_parent_receipts: Vec::new(),
        };

        let applied = IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
            correlation: Box::new(correlation.clone()),
            decision: IntentOutcomeDecision::Applied {
                receipt_entry_index: 3,
                rule_id: hash(11),
            },
        });
        assert!(matches!(
            applied,
            IntentOutcome::Applied {
                submission_id,
                receipt,
            } if submission_id == correlation.submission_id
                && receipt.tick_receipt_digest == correlation.tick_receipt_digest
                && receipt.receipt_entry_index == 3
        ));

        let rejected = IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
            correlation: Box::new(correlation.clone()),
            decision: IntentOutcomeDecision::Rejected {
                receipt_entry_index: 4,
                rule_id: hash(12),
                reason: TickReceiptRejection::FootprintConflict,
                blocked_by: vec![1, 2],
            },
        });
        assert!(matches!(
            rejected,
            IntentOutcome::Rejected {
                submission_id,
                reason: TickReceiptRejection::FootprintConflict,
                blocked_by,
                ..
            } if submission_id == correlation.submission_id && blocked_by == vec![1, 2]
        ));

        let obstructed = IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
            correlation: Box::new(correlation.clone()),
            decision: IntentOutcomeDecision::NoMatchingReceiptEntry {
                tick_receipt_digest: correlation.tick_receipt_digest,
            },
        });
        match obstructed {
            IntentOutcome::Obstructed {
                submission_id,
                obstruction,
            } => {
                assert_eq!(submission_id, correlation.submission_id);
                assert_eq!(
                    obstruction.kind,
                    crate::ContractObstructionKind::MissingRetention
                );
                assert_eq!(
                    obstruction.subject,
                    crate::ContractObstructionSubject::Retention {
                        retention_id: correlation.tick_receipt_digest
                    }
                );
            }
            other => panic!("expected obstructed outcome, got {other:?}"),
        }

        let contract = crate::ContractEvidenceIdentity {
            package_id: crate::InstalledContractPackageId::from_bytes(hash(13)),
            echo_abi_version: 1,
            package_name: "test-package".to_owned(),
            package_version: "0.1.0".to_owned(),
            artifact_hash_hex: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                .to_owned(),
            codec_id: "cbor-canon-v1".to_owned(),
            registry_version: 1,
            wesley_generator_version: "echo-wesley-gen/0.1.0".to_owned(),
            helper_api_version: 1,
            schema_sha256_hex: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_owned(),
            op_id: 7,
            op_kind: crate::ContractOperationKind::Mutation,
        };
        let contract_correlation = ReceiptCorrelationRecord {
            contract: Some(crate::InstalledInvocationEvidence::LegacyContract(
                contract.clone(),
            )),
            ..correlation
        };
        let applied_with_contract =
            IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
                correlation: Box::new(contract_correlation.clone()),
                decision: IntentOutcomeDecision::Applied {
                    receipt_entry_index: 5,
                    rule_id: hash(14),
                },
            });
        let IntentOutcome::Applied { receipt, .. } = applied_with_contract else {
            panic!("expected applied contract outcome");
        };
        assert_eq!(
            receipt.contract,
            Some(crate::InstalledInvocationEvidence::LegacyContract(
                contract.clone()
            ))
        );
        match receipt.retained_evidence.as_slice() {
            [crate::RetainedEvidencePosture::MissingCoordinate {
                coordinate,
                obstruction,
            }] => {
                assert_eq!(coordinate.contract, contract);
                assert_eq!(
                    coordinate.role,
                    crate::RetainedEvidenceRole::ContractReceipt
                );
                assert_eq!(
                    coordinate.semantic_digest,
                    contract_correlation.tick_receipt_digest
                );
                assert_eq!(
                    obstruction.subject,
                    crate::ContractObstructionSubject::Retention {
                        retention_id: coordinate.coordinate_id()
                    }
                );
            }
            other => panic!("expected retained receipt coordinate posture, got {other:?}"),
        }

        let obstructed_with_contract =
            IntentOutcome::from_observation(IntentOutcomeObservation::Decided {
                correlation: Box::new(contract_correlation.clone()),
                decision: IntentOutcomeDecision::NoMatchingReceiptEntry {
                    tick_receipt_digest: contract_correlation.tick_receipt_digest,
                },
            });
        let IntentOutcome::Obstructed { obstruction, .. } = obstructed_with_contract else {
            panic!("expected obstructed contract outcome");
        };
        assert!(obstruction.contract.is_some());
    }

    #[test]
    fn ordinary_outcome_never_uses_positional_action_attribution() {
        let (mut runtime, mut engine, worldline_id) = toy_contract_runtime();
        let head_key = runtime
            .resolve_target(&IngressTarget::DefaultWriter { worldline_id })
            .expect("the toy runtime has a default writer");
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("echo.intent/eint-v1"),
            toy_increment_intent(TOY_INCREMENT_VARS),
        );
        let mut provenance = mirrored_provenance(&runtime);
        let mut correlation = commit_ticketed_envelope(
            &mut runtime,
            &mut provenance,
            &mut engine,
            head_key,
            envelope,
            hash(91),
        );
        let receipt = &runtime
            .worldlines()
            .get(&worldline_id)
            .expect("the toy worldline remains registered")
            .state()
            .tick_history()
            .last()
            .expect("the toy intent commits one Tick")
            .1;
        assert_eq!(receipt.entries().len(), 1);
        correlation.ingress_id = (92_u8..=u8::MAX)
            .map(hash)
            .find(|candidate| {
                receipt
                    .entries()
                    .iter()
                    .all(|entry| entry.scope.local_id != NodeId(*candidate))
            })
            .expect("the fixture provides an ingress id outside the receipt scopes");
        runtime
            .receipt_correlations_by_ticketed_ingress
            .insert(correlation.ticketed_ingress_id, correlation.clone());

        assert!(matches!(
            runtime.observe_intent_outcome(&correlation.submission_id),
            IntentOutcomeObservation::Decided {
                decision: IntentOutcomeDecision::NoMatchingReceiptEntry {
                    tick_receipt_digest,
                },
                ..
            } if tick_receipt_digest == correlation.tick_receipt_digest
        ));
    }

    #[test]
    fn submission_order_does_not_define_scheduler_order() {
        let worldline_id = wl(1);
        let kind = make_intent_kind("test");
        let first = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"first-submitted".to_vec(),
        );
        let second = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            kind,
            b"second-submitted".to_vec(),
        );

        let mut runtime_ab = WorldlineRuntime::new();
        runtime_ab
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_ab = register_head(
            &mut runtime_ab,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime_ab.ingest(first.clone()).unwrap();
        runtime_ab.ingest(second.clone()).unwrap();
        let admitted_ab = runtime_ab
            .heads
            .inbox_mut(&head_ab)
            .unwrap()
            .admit()
            .into_iter()
            .map(|env| env.ingress_id())
            .collect::<Vec<_>>();

        let mut runtime_ba = WorldlineRuntime::new();
        runtime_ba
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_ba = register_head(
            &mut runtime_ba,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime_ba.ingest(second).unwrap();
        runtime_ba.ingest(first).unwrap();
        let admitted_ba = runtime_ba
            .heads
            .inbox_mut(&head_ba)
            .unwrap()
            .admit()
            .into_iter()
            .map(|env| env.ingress_id())
            .collect::<Vec<_>>();

        assert_eq!(
            admitted_ab, admitted_ba,
            "scheduler admission order must follow canonical ingress ids, not submission order"
        );
    }

    #[test]
    fn submission_history_has_deterministic_replay_shape() {
        fn record_shape(runtime: &WorldlineRuntime) -> Vec<(Hash, Hash, WriterHeadKey, u64)> {
            runtime
                .witnessed_submissions()
                .map(|record| {
                    (
                        record.submission_id,
                        record.ingress_id,
                        record.head_key,
                        record.submission_generation.as_u64(),
                    )
                })
                .collect()
        }

        fn build_runtime_with_submissions() -> WorldlineRuntime {
            let mut runtime = WorldlineRuntime::new();
            let worldline_id = wl(1);
            runtime
                .register_worldline(worldline_id, WorldlineState::empty())
                .unwrap();
            register_head(
                &mut runtime,
                worldline_id,
                "default",
                None,
                true,
                InboxPolicy::AcceptAll,
            );
            for bytes in [b"alpha".as_slice(), b"beta".as_slice(), b"gamma".as_slice()] {
                runtime
                    .ingest(IngressEnvelope::local_intent(
                        IngressTarget::DefaultWriter { worldline_id },
                        make_intent_kind("test"),
                        bytes.to_vec(),
                    ))
                    .unwrap();
            }
            runtime
        }

        let first = build_runtime_with_submissions();
        let second = build_runtime_with_submissions();

        assert_eq!(record_shape(&first), record_shape(&second));
    }

    #[test]
    fn exact_head_route_is_deterministic() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let exact_key = register_head(
            &mut runtime,
            worldline_id,
            "control",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let envelope = IngressEnvelope::local_intent(
            IngressTarget::ExactHead { key: exact_key },
            make_intent_kind("test"),
            b"exact".to_vec(),
        );

        assert!(matches!(
            runtime.ingest(envelope.clone()).unwrap(),
            IngressDisposition::Accepted { ingress_id, head_key, .. }
                if ingress_id == envelope.ingress_id() && head_key == exact_key
        ));
        assert!(matches!(
            runtime.ingest(envelope.clone()).unwrap(),
            IngressDisposition::Duplicate { ingress_id, head_key, .. }
                if ingress_id == envelope.ingress_id() && head_key == exact_key
        ));
    }

    #[test]
    fn missing_default_writer_returns_error() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let env = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"hello".to_vec(),
        );
        let err = runtime.ingest(env).unwrap_err();
        assert!(matches!(err, RuntimeError::MissingDefaultWriter(id) if id == worldline_id));
    }

    #[test]
    fn missing_named_inbox_returns_error() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let env = IngressEnvelope::local_intent(
            IngressTarget::InboxAddress {
                worldline_id,
                inbox: InboxAddress("missing".to_owned()),
            },
            make_intent_kind("test"),
            b"hello".to_vec(),
        );
        let err = runtime.ingest(env).unwrap_err();
        assert!(matches!(
            err,
            RuntimeError::MissingInboxAddress {
                worldline_id: id,
                inbox
            } if id == worldline_id && inbox == InboxAddress("missing".to_owned())
        ));
    }

    #[test]
    fn super_tick_commits_heads_in_canonical_order() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();

        let first = register_head(
            &mut runtime,
            worldline_id,
            "alpha",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let second = register_head(
            &mut runtime,
            worldline_id,
            "beta",
            Some("beta"),
            false,
            InboxPolicy::AcceptAll,
        );

        let kind = make_intent_kind("test");
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::ExactHead { key: second },
                kind,
                b"second".to_vec(),
            ))
            .unwrap();
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::ExactHead { key: first },
                kind,
                b"first".to_vec(),
            ))
            .unwrap();

        let expected_order = SchedulerCoordinator::peek_order(&runtime);
        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        assert_eq!(
            records
                .iter()
                .map(|record| record.head_key)
                .collect::<Vec<_>>(),
            expected_order
        );
        assert!(records.iter().all(|record| record.admitted_count == 1));
        assert_eq!(provenance.len(worldline_id).unwrap(), 2);
        assert_eq!(
            provenance.entry(worldline_id, wt(0)).unwrap().head_key,
            Some(first)
        );
        assert_eq!(
            provenance.entry(worldline_id, wt(1)).unwrap().head_key,
            Some(second)
        );
    }

    #[test]
    fn super_tick_keeps_worldlines_isolated() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();

        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env_a = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_a,
            },
            make_intent_kind("test"),
            b"alpha".to_vec(),
        );
        let env_b = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_b,
            },
            make_intent_kind("test"),
            b"beta".to_vec(),
        );

        runtime.ingest(env_a.clone()).unwrap();
        runtime.ingest(env_b.clone()).unwrap();

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(provenance.len(worldline_a).unwrap(), 1);
        assert_eq!(provenance.len(worldline_b).unwrap(), 1);
        assert_eq!(
            provenance.entry(worldline_a, wt(0)).unwrap().head_key,
            Some(head_a)
        );
        assert_eq!(
            provenance.entry(worldline_b, wt(0)).unwrap().head_key,
            Some(head_b)
        );
        assert_eq!(
            runtime
                .worldlines
                .get(&worldline_a)
                .unwrap()
                .frontier_tick(),
            wt(1)
        );
        assert_eq!(
            runtime
                .worldlines
                .get(&worldline_b)
                .unwrap()
                .frontier_tick(),
            wt(1)
        );
        assert!(runtime
            .worldlines
            .get(&worldline_a)
            .unwrap()
            .state()
            .contains_committed_ingress(&head_a, &env_a.ingress_id()));
        assert!(runtime
            .worldlines
            .get(&worldline_b)
            .unwrap()
            .state()
            .contains_committed_ingress(&head_b, &env_b.ingress_id()));
        assert!(runtime_store(&runtime, worldline_a)
            .node(&crate::NodeId(env_a.ingress_id()))
            .is_some());
        assert!(runtime_store(&runtime, worldline_b)
            .node(&crate::NodeId(env_b.ingress_id()))
            .is_some());
        assert!(runtime_store(&runtime, worldline_a)
            .node(&crate::NodeId(env_b.ingress_id()))
            .is_none());
        assert!(runtime_store(&runtime, worldline_b)
            .node(&crate::NodeId(env_a.ingress_id()))
            .is_none());
    }

    #[test]
    fn empty_super_tick_does_not_advance_frontier_ticks() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert!(records.is_empty());
        assert_eq!(provenance.len(worldline_id).unwrap(), 0);
        assert_eq!(
            runtime
                .worldlines
                .get(&worldline_id)
                .unwrap()
                .frontier_tick(),
            wt(0)
        );
    }

    #[test]
    fn dormant_head_is_skipped_by_super_tick_until_readmitted() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"dormant".to_vec(),
        );
        let ingress_id = envelope.ingress_id();
        runtime.ingest(envelope).unwrap();
        runtime
            .set_head_eligibility(head_key, HeadEligibility::Dormant)
            .unwrap();

        let mut provenance = mirrored_provenance(&runtime);
        let skipped =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert!(skipped.is_empty(), "dormant head should not be executed");
        assert_eq!(provenance.len(worldline_id).unwrap(), 0);
        assert_eq!(
            runtime
                .heads
                .get(&head_key)
                .unwrap()
                .inbox()
                .pending_count(),
            1,
            "dormant head should retain its pending ingress"
        );
        assert!(
            runtime_store(&runtime, worldline_id)
                .node(&crate::NodeId(ingress_id))
                .is_none(),
            "dormant head should not mutate worldline state"
        );

        runtime
            .set_head_eligibility(head_key, HeadEligibility::Admitted)
            .unwrap();
        let resumed =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(resumed.len(), 1, "readmitted head should execute");
        assert_eq!(resumed[0].head_key, head_key);
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);
    }

    #[test]
    fn frontier_tick_overflow_preflight_preserves_uncommitted_state_and_faults_head() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        let head_key = register_head(
            {
                runtime
                    .register_worldline(worldline_id, WorldlineState::empty())
                    .unwrap();
                &mut runtime
            },
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"overflow-frontier".to_vec(),
        );
        runtime.ingest(envelope.clone()).unwrap();
        runtime
            .worldlines
            .frontier_mut(&worldline_id)
            .unwrap()
            .frontier_tick = WorldlineTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::FrontierTickOverflow(id) if id == worldline_id));
        assert_eq!(
            runtime
                .worldlines
                .get(&worldline_id)
                .unwrap()
                .frontier_tick(),
            WorldlineTick::MAX
        );
        assert_eq!(
            runtime
                .heads
                .get(&head_key)
                .unwrap()
                .inbox()
                .pending_count(),
            1,
            "overflow must leave the admitted envelope pending"
        );
        assert!(
            runtime
                .worldlines
                .get(&worldline_id)
                .unwrap()
                .state()
                .last_snapshot()
                .is_none(),
            "overflow must not record a committed snapshot"
        );
        assert!(
            runtime_store(&runtime, worldline_id)
                .node(&crate::NodeId(envelope.ingress_id()))
                .is_none(),
            "overflow must not mutate the worldline state"
        );
        let fault = runtime
            .scheduler_fault_for_head(&head_key)
            .expect("frontier overflow should fault the scoped head");
        assert_eq!(fault.scope, SchedulerFaultScope::Head(head_key));
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
        assert!(runtime.scheduler_runtime_fault().is_none());
        assert!(
            SchedulerCoordinator::peek_order(&runtime).is_empty(),
            "faulted head must not remain scheduler-runnable"
        );
    }

    #[test]
    fn global_tick_overflow_preflight_preserves_uncommitted_state_and_faults_runtime() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        let head_key = register_head(
            {
                runtime
                    .register_worldline(worldline_id, WorldlineState::empty())
                    .unwrap();
                &mut runtime
            },
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"overflow-global".to_vec(),
        );
        runtime.ingest(envelope.clone()).unwrap();
        runtime.global_tick = GlobalTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::GlobalTickOverflow));
        assert_eq!(
            runtime
                .heads
                .get(&head_key)
                .unwrap()
                .inbox()
                .pending_count(),
            1,
            "global-tick overflow must leave the envelope pending"
        );
        assert!(
            runtime
                .worldlines
                .get(&worldline_id)
                .unwrap()
                .state()
                .last_snapshot()
                .is_none(),
            "global-tick overflow must not record a committed snapshot"
        );
        assert!(
            runtime_store(&runtime, worldline_id)
                .node(&crate::NodeId(envelope.ingress_id()))
                .is_none(),
            "global-tick overflow must not mutate the worldline state"
        );
        let fault = runtime
            .scheduler_runtime_fault()
            .expect("global tick overflow should fault the runtime");
        assert_eq!(fault.scope, SchedulerFaultScope::Runtime);
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
        let fault_id = fault.fault_id;
        assert!(runtime.scheduler_fault_for_head(&head_key).is_none());
        let blocked = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            blocked,
            RuntimeError::SchedulerRuntimeFaultActive(id) if id == fault_id
        ));
    }

    #[test]
    fn scheduler_rollback_checkpoint_does_not_copy_committed_history() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline = wl(1);
        runtime
            .register_worldline(worldline, WorldlineState::empty())
            .unwrap();
        let head = register_head(
            &mut runtime,
            worldline,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let mut provenance = mirrored_provenance(&runtime);
        for index in 0_u8..4 {
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::DefaultWriter {
                        worldline_id: worldline,
                    },
                    make_intent_kind("test"),
                    vec![index],
                ))
                .unwrap();
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        }
        let state = runtime.worldlines.get(&worldline).unwrap().state();
        assert_eq!(state.tick_history().len(), 4);
        assert_eq!(state.committed_ingress.len(), 4);

        let checkpoint = runtime.checkpoint_for(&[head]).unwrap();

        assert_eq!(
            checkpoint.retained_history_entries(),
            0,
            "a rollback checkpoint must mark append-only history, not copy it"
        );
        assert!(
            !checkpoint
                .frontiers
                .values()
                .any(WorldlineFrontierRollback::retains_graph_copy),
            "a rollback checkpoint must journal graph writes, not copy the graph"
        );
    }

    #[test]
    fn super_tick_rollback_preserves_prior_history_and_ingress_dedupe() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let _head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let intent = |worldline_id, bytes: &[u8]| {
            IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                bytes.to_vec(),
            )
        };
        let mut provenance = mirrored_provenance(&runtime);
        let mut prior_ingress = Vec::new();
        for bytes in [b"prior-1".as_slice(), b"prior-2".as_slice()] {
            let envelope = intent(worldline_a, bytes);
            prior_ingress.push(envelope.ingress_id());
            runtime.ingest(envelope).unwrap();
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        }
        let history_before: Vec<Hash> = runtime
            .worldlines
            .get(&worldline_a)
            .unwrap()
            .state()
            .tick_history()
            .iter()
            .map(|(snapshot, _, _)| snapshot.hash)
            .collect();
        assert_eq!(history_before.len(), 2);
        let global_tick_before = runtime.global_tick();

        let rolled_back = intent(worldline_a, b"rolled-back");
        let rolled_back_ingress = rolled_back.ingress_id();
        runtime.ingest(rolled_back).unwrap();
        runtime.ingest(intent(worldline_b, b"fails")).unwrap();
        {
            let frontier = runtime.worldlines.frontier_mut(&worldline_b).unwrap();
            let broken_root = frontier.state.root.warp_id;
            assert!(frontier
                .state
                .warp_state_mut()
                .delete_instance(&broken_root));
        }
        SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap_err();

        let state = runtime.worldlines.get(&worldline_a).unwrap().state();
        let history_after: Vec<Hash> = state
            .tick_history()
            .iter()
            .map(|(snapshot, _, _)| snapshot.hash)
            .collect();
        assert_eq!(
            history_after, history_before,
            "rollback must keep exactly the previously committed ticks"
        );
        assert_eq!(state.current_tick(), wt(2));
        assert_eq!(
            runtime
                .worldlines
                .get(&worldline_a)
                .unwrap()
                .frontier_tick(),
            wt(2)
        );
        assert_eq!(runtime.global_tick(), global_tick_before);
        for ingress_id in &prior_ingress {
            assert!(
                state.contains_committed_ingress(&head_a, ingress_id),
                "rollback must keep earlier committed ingress deduplicated"
            );
        }
        assert!(
            !state.contains_committed_ingress(&head_a, &rolled_back_ingress),
            "rollback must forget ingress committed only by the failed tick"
        );
        assert_eq!(state.committed_ingress.len(), 2);
        assert_eq!(
            runtime.heads.get(&head_a).unwrap().inbox().pending_count(),
            1,
            "the rolled-back intent must be pending again"
        );
    }

    #[test]
    fn super_tick_rolls_back_earlier_head_commits_when_a_later_head_fails() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env_a = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_a,
            },
            make_intent_kind("test"),
            b"commit-a".to_vec(),
        );
        let env_b = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_b,
            },
            make_intent_kind("test"),
            b"commit-b".to_vec(),
        );
        let env_a_ingress_id = env_a.ingress_id();
        runtime.ingest(env_a).unwrap();
        runtime.ingest(env_b).unwrap();

        {
            let frontier = runtime.worldlines.frontier_mut(&worldline_b).unwrap();
            let broken_root = frontier.state.root.warp_id;
            assert!(frontier
                .state
                .warp_state_mut()
                .delete_instance(&broken_root));
        }

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            err,
            RuntimeError::Engine(EngineError::UnknownWarp(warp_id))
                if warp_id == runtime
                    .worldlines
                    .get(&worldline_b)
                    .unwrap()
                    .state()
                    .root()
                    .warp_id
        ));

        assert_eq!(
            runtime.global_tick(),
            gt(0),
            "failed SuperTick must not advance global tick"
        );
        assert_eq!(
            runtime.heads.get(&head_a).unwrap().inbox().pending_count(),
            1,
            "rollback must restore the earlier head inbox"
        );
        assert_eq!(
            runtime.heads.get(&head_b).unwrap().inbox().pending_count(),
            1,
            "rollback must preserve the failing head inbox contents"
        );
        assert!(
            runtime
                .worldlines
                .get(&worldline_a)
                .unwrap()
                .state()
                .last_snapshot()
                .is_none(),
            "rollback must discard snapshots from earlier successful heads"
        );
        assert!(
            runtime
                .worldlines
                .get(&worldline_b)
                .unwrap()
                .state()
                .last_snapshot()
                .is_none(),
            "the failing head must not record a committed snapshot"
        );
        assert!(
            runtime_store(&runtime, worldline_a)
                .node(&crate::NodeId(env_a_ingress_id))
                .is_none(),
            "rollback must discard earlier runtime ingress materialization"
        );
        assert_eq!(provenance.len(worldline_a).unwrap(), 0);
        assert_eq!(provenance.len(worldline_b).unwrap(), 0);
        assert!(
            runtime
                .worldlines
                .get(&worldline_b)
                .unwrap()
                .state()
                .warp_state()
                .store(
                    &runtime
                        .worldlines
                        .get(&worldline_b)
                        .unwrap()
                        .state()
                        .root()
                        .warp_id
                )
                .is_none(),
            "rollback must restore the failing worldline to its pre-SuperTick state"
        );
    }

    #[test]
    fn super_tick_failure_rolls_back_ticketed_receipt_correlations() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env_a = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_a,
            },
            make_intent_kind("test"),
            b"commit-a".to_vec(),
        );
        let env_b = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_b,
            },
            make_intent_kind("test"),
            b"commit-b".to_vec(),
        );
        let ingress_id = env_a.ingress_id();
        let submission_id = match runtime.ingest(env_a).unwrap() {
            IngressDisposition::Accepted { submission_id, .. } => submission_id,
            IngressDisposition::Duplicate { .. }
            | IngressDisposition::AlreadyPresentInInheritedHistory { .. } => {
                unreachable!("first runtime ingress must be accepted")
            }
        };
        runtime.ingest(env_b).unwrap();

        let ticket_digest = [7; 32];
        let ticketed_ingress_id =
            derive_ticketed_runtime_ingress_id(submission_id, ticket_digest, ingress_id, head_a);
        let ticketed_record = TicketedRuntimeIngressRecord {
            ticketed_ingress_id,
            submission_id,
            ticket_digest,
            ingress_id,
            head_key: head_a,
            contract: None,
        };
        runtime
            .ticketed_runtime_ingress
            .insert(ticketed_ingress_id, ticketed_record);
        runtime
            .ticketed_runtime_ingress_by_submission
            .insert(submission_id, ticketed_ingress_id);
        runtime
            .ticketed_runtime_ingress_by_target
            .insert((head_a, ingress_id), ticketed_ingress_id);

        {
            let frontier = runtime.worldlines.frontier_mut(&worldline_b).unwrap();
            let broken_root = frontier.state.root.warp_id;
            assert!(frontier
                .state
                .warp_state_mut()
                .delete_instance(&broken_root));
        }

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            err,
            RuntimeError::Engine(EngineError::UnknownWarp(warp_id))
                if warp_id == runtime
                    .worldlines
                    .get(&worldline_b)
                    .unwrap()
                    .state()
                    .root()
                    .warp_id
        ));
        assert_eq!(
            runtime.receipt_correlation_count(),
            0,
            "failed SuperTick must roll back receipt correlations from earlier heads"
        );
        assert!(runtime
            .receipt_correlation_for_ticketed_ingress(&ticketed_ingress_id)
            .is_none());
        assert!(runtime
            .receipt_correlation_for_submission(&submission_id)
            .is_none());
        assert!(runtime
            .receipt_correlation_for_ticket(&ticket_digest)
            .is_none());
        assert!(runtime.receipt_correlation_by_receipt_ref.is_empty());
        assert!(runtime.receipt_correlations_by_current_basis.is_empty());
        assert_eq!(
            runtime.heads.get(&head_b).unwrap().inbox().pending_count(),
            1,
            "rollback must preserve the failing head inbox contents"
        );
    }

    #[test]
    fn failed_later_head_rolls_back_attempt_and_faults_only_failing_head() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env_a = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_a,
            },
            make_intent_kind("test"),
            b"commit-a".to_vec(),
        );
        let env_b = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_b,
            },
            make_intent_kind("test"),
            b"commit-b".to_vec(),
        );
        let env_a_ingress_id = env_a.ingress_id();
        runtime.ingest(env_a).unwrap();
        runtime.ingest(env_b).unwrap();

        {
            let frontier = runtime.worldlines.frontier_mut(&worldline_b).unwrap();
            let broken_root = frontier.state.root.warp_id;
            assert!(frontier
                .state
                .warp_state_mut()
                .delete_instance(&broken_root));
        }

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            err,
            RuntimeError::Engine(EngineError::UnknownWarp(_))
        ));

        assert_eq!(runtime.global_tick(), gt(0));
        assert_eq!(provenance.len(worldline_a).unwrap(), 0);
        assert_eq!(provenance.len(worldline_b).unwrap(), 0);
        assert!(runtime_store(&runtime, worldline_a)
            .node(&crate::NodeId(env_a_ingress_id))
            .is_none());
        assert!(
            runtime.scheduler_fault_for_head(&head_a).is_none(),
            "rollback collateral must not fault the earlier successful head"
        );
        let fault = runtime
            .scheduler_fault_for_head(&head_b)
            .expect("failing head should be quarantined");
        assert_eq!(fault.scope, SchedulerFaultScope::Head(head_b));
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
        assert!(runtime.scheduler_runtime_fault().is_none());
    }

    #[test]
    fn faulted_head_is_skipped_and_unrelated_head_continues_on_next_tick() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter {
                    worldline_id: worldline_a,
                },
                make_intent_kind("test"),
                b"commit-a".to_vec(),
            ))
            .unwrap();
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter {
                    worldline_id: worldline_b,
                },
                make_intent_kind("test"),
                b"commit-b".to_vec(),
            ))
            .unwrap();

        {
            let frontier = runtime.worldlines.frontier_mut(&worldline_b).unwrap();
            let broken_root = frontier.state.root.warp_id;
            assert!(frontier
                .state
                .warp_state_mut()
                .delete_instance(&broken_root));
        }

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            err,
            RuntimeError::Engine(EngineError::UnknownWarp(_))
        ));
        assert!(runtime.scheduler_fault_for_head(&head_b).is_some());

        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].head_key, head_a);
        assert_eq!(runtime.global_tick(), gt(1));
        assert_eq!(provenance.len(worldline_a).unwrap(), 1);
        assert_eq!(provenance.len(worldline_b).unwrap(), 0);
        assert_eq!(
            runtime.heads.get(&head_b).unwrap().inbox().pending_count(),
            1,
            "faulted head keeps pending ingress but is not retried"
        );
        assert!(runtime.scheduler_fault_for_head(&head_b).is_some());
    }

    #[test]
    fn trusted_recovery_is_required_to_resume_faulted_head() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"commit".to_vec(),
            ))
            .unwrap();
        runtime
            .worldlines
            .frontier_mut(&worldline_id)
            .unwrap()
            .frontier_tick = WorldlineTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::FrontierTickOverflow(id) if id == worldline_id));
        let fault_id = runtime
            .scheduler_fault_for_head(&head_key)
            .expect("overflowing head should be faulted")
            .fault_id;

        runtime
            .set_head_eligibility(head_key, HeadEligibility::Admitted)
            .unwrap();
        assert!(
            runtime.scheduler_fault_for_head(&head_key).is_some(),
            "generic eligibility changes must not clear fault quarantine"
        );

        let authority = SchedulerFaultRecoveryAuthority::assume_runtime_owner();
        runtime
            .resolve_scheduler_fault(&authority, fault_id, [9; 32])
            .unwrap();
        assert!(runtime.scheduler_fault_for_head(&head_key).is_none());
    }

    #[test]
    fn retried_head_fault_after_recovery_keeps_resolved_fault_evidence() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"commit".to_vec(),
            ))
            .unwrap();
        runtime
            .worldlines
            .frontier_mut(&worldline_id)
            .unwrap()
            .frontier_tick = WorldlineTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::FrontierTickOverflow(id) if id == worldline_id));
        let first_fault_id = runtime
            .scheduler_fault_for_head(&head_key)
            .expect("overflowing head should be faulted")
            .fault_id;

        let authority = SchedulerFaultRecoveryAuthority::assume_runtime_owner();
        runtime
            .resolve_scheduler_fault(&authority, first_fault_id, [7; 32])
            .unwrap();
        assert_eq!(
            runtime.scheduler_fault(&first_fault_id).unwrap().status,
            SchedulerFaultStatus::Resolved {
                recovery_id: [7; 32]
            }
        );

        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::FrontierTickOverflow(id) if id == worldline_id));
        let second_fault = runtime
            .scheduler_fault_for_head(&head_key)
            .expect("retried overflowing head should be faulted again");

        assert_ne!(
            first_fault_id, second_fault.fault_id,
            "retry after trusted recovery must not overwrite resolved fault evidence"
        );
        assert_eq!(
            runtime.scheduler_fault(&first_fault_id).unwrap().status,
            SchedulerFaultStatus::Resolved {
                recovery_id: [7; 32]
            }
        );
        assert_eq!(second_fault.status, SchedulerFaultStatus::Active);
        assert_eq!(runtime.scheduler_fault_count(), 2);
    }

    #[test]
    fn retried_runtime_fault_after_recovery_keeps_resolved_fault_evidence() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        engine
            .register_rule(panic_runtime_rule("cmd/runtime-panic"))
            .unwrap();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"panic-b".to_vec(),
            ))
            .unwrap();
        let mut provenance = mirrored_provenance(&runtime);

        let first_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine);
        }));
        assert!(first_panic.is_err());
        let first_fault_id = runtime
            .scheduler_runtime_fault()
            .expect("panic should fault the runtime")
            .fault_id;

        let authority = SchedulerFaultRecoveryAuthority::assume_runtime_owner();
        runtime
            .resolve_scheduler_fault(&authority, first_fault_id, [8; 32])
            .unwrap();
        assert_eq!(
            runtime.scheduler_fault(&first_fault_id).unwrap().status,
            SchedulerFaultStatus::Resolved {
                recovery_id: [8; 32]
            }
        );

        let second_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine);
        }));
        assert!(second_panic.is_err());
        let second_fault = runtime
            .scheduler_runtime_fault()
            .expect("retried panic should fault the runtime again");

        assert_ne!(
            first_fault_id, second_fault.fault_id,
            "retry after trusted recovery must not overwrite resolved runtime fault evidence"
        );
        assert_eq!(
            runtime.scheduler_fault(&first_fault_id).unwrap().status,
            SchedulerFaultStatus::Resolved {
                recovery_id: [8; 32]
            }
        );
        assert_eq!(second_fault.status, SchedulerFaultStatus::Active);
        assert_eq!(runtime.scheduler_fault_count(), 2);
    }

    #[test]
    fn runtime_error_fault_digest_uses_canonical_variant_tags() {
        let fault_id = SchedulerFaultId::from_bytes([7; 32]);
        let digest = scheduler_error_cause_digest(&RuntimeError::UnknownSchedulerFault(fault_id));

        let mut expected = blake3::Hasher::new();
        expected.update(b"echo.scheduler-fault-cause.error");
        expected.update(b"unknown-scheduler-fault");
        expected.update(fault_id.as_bytes());

        let expected: Hash = expected.finalize().into();
        assert_eq!(digest, expected);
    }

    #[test]
    fn provider_operation_conflict_fault_digest_uses_canonical_variant_tag() {
        let operation_id = 0x0102_0304;
        let digest = scheduler_error_cause_digest(&RuntimeError::Engine(
            EngineError::ProviderOperationConflict(operation_id),
        ));

        let mut expected = blake3::Hasher::new();
        expected.update(b"echo.scheduler-fault-cause.error");
        expected.update(b"engine");
        expected.update(b"provider-operation-conflict");
        expected.update(&operation_id.to_le_bytes());

        let expected: Hash = expected.finalize().into();
        assert_eq!(digest, expected);
    }

    #[test]
    fn unsupported_provider_mutation_fault_digest_uses_canonical_variant_tag() {
        let operation_id = 0x0102_0304;
        let digest = scheduler_error_cause_digest(
            &RuntimeError::UnsupportedInstalledProviderContractMutation {
                op_id: operation_id,
            },
        );

        let mut expected = blake3::Hasher::new();
        expected.update(b"echo.scheduler-fault-cause.error");
        expected.update(b"unsupported-installed-provider-contract-mutation");
        expected.update(&operation_id.to_le_bytes());

        let expected: Hash = expected.finalize().into();
        assert_eq!(digest, expected);
    }

    #[test]
    fn installed_contract_kind_mismatch_fault_digest_uses_canonical_variant_tag() {
        let expected_kind = make_intent_kind("echo.intent/eint-v1");
        let actual_kind = make_intent_kind("echo.intent/not-eint-v1");
        let digest =
            scheduler_error_cause_digest(&RuntimeError::InstalledContractIntentKindMismatch {
                expected: expected_kind,
                actual: actual_kind,
            });

        let mut expected = blake3::Hasher::new();
        expected.update(b"echo.scheduler-fault-cause.error");
        expected.update(b"installed-contract-intent-kind-mismatch");
        expected.update(expected_kind.as_hash());
        expected.update(actual_kind.as_hash());

        let expected: Hash = expected.finalize().into();
        assert_eq!(digest, expected);
    }

    #[test]
    fn super_tick_restores_runtime_before_resuming_a_later_head_panic() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let register_ok = engine.register_rule(noop_runtime_rule("cmd/runtime-ok"));
        assert!(register_ok.is_ok(), "runtime ok rule should register");
        let register_panic = engine.register_rule(panic_runtime_rule("cmd/runtime-panic"));
        assert!(register_panic.is_ok(), "runtime panic rule should register");
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let env_a = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_a,
            },
            make_intent_kind("test"),
            b"commit-a".to_vec(),
        );
        let env_b = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: worldline_b,
            },
            make_intent_kind("test"),
            b"panic-b".to_vec(),
        );
        let env_a_ingress_id = env_a.ingress_id();
        runtime.ingest(env_a).unwrap();
        runtime.ingest(env_b).unwrap();
        let mut provenance = mirrored_provenance(&runtime);

        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine);
        }));
        let Err(payload) = panic_result else {
            unreachable!("later head panic should resume through coordinator");
        };
        let panic_message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        assert_eq!(panic_message, Some("runtime-commit-panic"));

        assert_eq!(
            runtime.global_tick(),
            gt(0),
            "panic unwind must not advance global tick"
        );
        assert_eq!(
            runtime.heads.get(&head_a).unwrap().inbox().pending_count(),
            1,
            "panic rollback must restore the earlier head inbox"
        );
        assert_eq!(
            runtime.heads.get(&head_b).unwrap().inbox().pending_count(),
            1,
            "panic rollback must preserve the failing head inbox"
        );
        assert!(
            runtime
                .worldlines
                .get(&worldline_a)
                .unwrap()
                .state()
                .last_snapshot()
                .is_none(),
            "panic rollback must discard earlier committed snapshots"
        );
        assert!(
            runtime_store(&runtime, worldline_a)
                .node(&crate::NodeId(env_a_ingress_id))
                .is_none(),
            "panic rollback must discard earlier runtime ingress materialization"
        );
        assert_eq!(provenance.len(worldline_a).unwrap(), 0);
        assert_eq!(provenance.len(worldline_b).unwrap(), 0);
    }

    #[test]
    fn runtime_fault_blocks_all_scheduler_work_when_fault_is_unscoped() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_a = wl(1);
        let worldline_b = wl(2);
        runtime
            .register_worldline(worldline_a, WorldlineState::empty())
            .unwrap();
        runtime
            .register_worldline(worldline_b, WorldlineState::empty())
            .unwrap();
        let register_ok = engine.register_rule(noop_runtime_rule("cmd/runtime-ok"));
        assert!(register_ok.is_ok(), "runtime ok rule should register");
        let register_panic = engine.register_rule(panic_runtime_rule("cmd/runtime-panic"));
        assert!(register_panic.is_ok(), "runtime panic rule should register");
        let head_a = register_head(
            &mut runtime,
            worldline_a,
            "default-a",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        let head_b = register_head(
            &mut runtime,
            worldline_b,
            "default-b",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter {
                    worldline_id: worldline_a,
                },
                make_intent_kind("test"),
                b"commit-a".to_vec(),
            ))
            .unwrap();
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter {
                    worldline_id: worldline_b,
                },
                make_intent_kind("test"),
                b"panic-b".to_vec(),
            ))
            .unwrap();
        let mut provenance = mirrored_provenance(&runtime);

        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine);
        }));
        assert!(panic_result.is_err());
        let fault = runtime
            .scheduler_runtime_fault()
            .expect("unscoped panic should fault the runtime");
        assert_eq!(fault.scope, SchedulerFaultScope::Runtime);
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
        let fault_id = fault.fault_id;

        let blocked = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(
            blocked,
            RuntimeError::SchedulerRuntimeFaultActive(id) if id == fault_id
        ));
        assert_eq!(
            runtime.heads.get(&head_a).unwrap().inbox().pending_count(),
            1,
            "runtime fault must block otherwise healthy pending work"
        );
        assert_eq!(
            runtime.heads.get(&head_b).unwrap().inbox().pending_count(),
            1,
            "runtime fault must block the panicking pending work"
        );
        assert_eq!(provenance.len(worldline_a).unwrap(), 0);
        assert_eq!(provenance.len(worldline_b).unwrap(), 0);
    }

    #[test]
    fn budgeted_inbox_admits_up_to_its_limit() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let budget_key = register_head(
            &mut runtime,
            worldline_id,
            "budgeted",
            None,
            true,
            InboxPolicy::Budgeted { max_per_tick: 2 },
        );
        let kind = make_intent_kind("test");

        for payload in [b"a".as_slice(), b"b".as_slice(), b"c".as_slice()] {
            runtime
                .ingest(IngressEnvelope::local_intent(
                    IngressTarget::ExactHead { key: budget_key },
                    kind,
                    payload.to_vec(),
                ))
                .unwrap();
        }

        let mut provenance = mirrored_provenance(&runtime);
        let first =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].admitted_count, 2);
        assert_eq!(provenance.len(worldline_id).unwrap(), 1);
        assert_eq!(
            runtime
                .heads
                .get(&budget_key)
                .unwrap()
                .inbox()
                .pending_count(),
            1
        );

        let second =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].admitted_count, 1);
        assert_eq!(provenance.len(worldline_id).unwrap(), 2);
        assert!(runtime.heads.get(&budget_key).unwrap().inbox().is_empty());
    }

    #[test]
    fn runtime_commit_path_does_not_create_legacy_graph_inbox_nodes() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        let envelope = IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter { worldline_id },
            make_intent_kind("test"),
            b"runtime".to_vec(),
        );
        runtime.ingest(envelope.clone()).unwrap();

        let mut provenance = mirrored_provenance(&runtime);
        let records =
            SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine).unwrap();
        assert_eq!(records.len(), 1);

        let store = runtime_store(&runtime, worldline_id);
        assert!(store.node(&make_node_id("sim")).is_none());
        assert!(store.node(&make_node_id("sim/inbox")).is_none());
        assert!(store.node(&crate::NodeId(envelope.ingress_id())).is_some());
    }

    #[test]
    fn peek_order_rebuilds_from_heads_when_cache_is_stale() {
        let mut runtime = WorldlineRuntime::new();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );

        runtime.runnable = crate::head::RunnableWriterSet::new();

        assert_eq!(SchedulerCoordinator::peek_order(&runtime), vec![head_key]);
    }

    #[test]
    fn super_tick_returns_frontier_tick_overflow_error() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        let head_key = register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime
            .ingest(IngressEnvelope::local_intent(
                IngressTarget::DefaultWriter { worldline_id },
                make_intent_kind("test"),
                b"runtime".to_vec(),
            ))
            .unwrap();
        runtime
            .worldlines
            .frontier_mut(&worldline_id)
            .unwrap()
            .frontier_tick = WorldlineTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::FrontierTickOverflow(id) if id == worldline_id));
        let fault = runtime
            .scheduler_fault_for_head(&head_key)
            .expect("frontier overflow should fault the scoped head");
        assert_eq!(fault.scope, SchedulerFaultScope::Head(head_key));
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
        assert!(runtime.scheduler_runtime_fault().is_none());
    }

    #[test]
    fn super_tick_returns_global_tick_overflow_error() {
        let mut runtime = WorldlineRuntime::new();
        let mut engine = empty_engine();
        let worldline_id = wl(1);
        runtime
            .register_worldline(worldline_id, WorldlineState::empty())
            .unwrap();
        register_head(
            &mut runtime,
            worldline_id,
            "default",
            None,
            true,
            InboxPolicy::AcceptAll,
        );
        runtime.global_tick = GlobalTick::MAX;

        let mut provenance = mirrored_provenance(&runtime);
        let err = SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .unwrap_err();
        assert!(matches!(err, RuntimeError::GlobalTickOverflow));
        let fault = runtime
            .scheduler_runtime_fault()
            .expect("global overflow should fault the runtime");
        assert_eq!(fault.scope, SchedulerFaultScope::Runtime);
        assert_eq!(fault.status, SchedulerFaultStatus::Active);
    }
}
