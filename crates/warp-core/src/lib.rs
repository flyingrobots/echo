// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! warp-core: typed deterministic graph rewriting engine.
//!
//! The current implementation executes queued rewrites deterministically via the
//! motion-rule spike utilities. Broader storage and scheduling features will
//! continue to land over subsequent phases.
//!
//! # Protocol Determinism
//!
//! `warp-core` enforces strict determinism for all protocol artifacts (snapshots, patches, receipts).
//!
//! - **Wire Format:** Canonical CBOR via `echo_wasm_abi`.
//!   - Maps must have sorted keys.
//!   - Floats are forbidden or strictly canonicalized (see `math` module).
//! - **JSON:** Forbidden for protocol/hashing. Allowed ONLY for debug/view layers (e.g. telemetry).
//! - **Float Math:** The default `F32Scalar` backend is optimistic (assumes IEEE 754).
//!   For strict cross-platform consensus, use the `det_fixed` feature.
// Escalate workspace `deny(unsafe_code)` to `forbid` — no exceptions in the engine.
#![forbid(unsafe_code)]

#[cfg(all(feature = "footprint_enforce_release", feature = "unsafe_graph"))]
compile_error!(
    "features `footprint_enforce_release` and `unsafe_graph` are mutually exclusive: \
     unsafe_graph disables enforcement"
);

/// Deterministic fixed-point helpers (Q32.32).
pub mod fixed;
pub mod math {
    //! Deterministic math subsystem (Vec3, Mat4, Quat, PRNG).
    //!
    //! Compatibility re-export for deterministic math primitives.
    //!
    //! New code that only needs math should depend on `warp-math` directly.

    pub use warp_math::*;
}
/// WSC (Write-Streaming Columnar) snapshot format for deterministic serialization.
pub mod wsc;

pub mod content_address_v1;

mod actual_footprint;
mod admission;
mod ambyte_observation;
#[cfg(feature = "application_root_shadow")]
pub mod application_root;
mod attachment;
mod braid;
mod braid_shell;
mod causal_anchor;
#[cfg(test)]
mod causal_anchor_wal_tests;
mod causal_facts;
mod causal_receipt;
mod causal_receipt_history;
pub mod causal_wal;
#[cfg(test)]
mod causal_wal_tests;
mod clock;
mod cmd;
pub mod collections_slot;
mod constants;
mod contract_host;
mod contract_inverse;
mod contract_obstruction;
mod contract_registry;
/// Domain separation prefixes for hashing.
pub mod domain;
#[cfg_attr(not(feature = "trusted_runtime"), allow(dead_code))]
mod echo_operation;
#[cfg(feature = "trusted_runtime")]
pub mod edict_effects;
#[cfg(feature = "trusted_runtime")]
mod effect_package_host;
#[cfg(feature = "trusted_runtime")]
pub mod scoped_history;
// Compile the same data checker without exposing trusted-host helper APIs.
#[cfg(not(feature = "trusted_runtime"))]
#[allow(dead_code, unused_imports)]
mod edict_effects;
/// Echo's pure Core language, shared with the provider lowerer
/// (`echo-edict-pure`).
#[cfg(feature = "trusted_runtime")]
pub use echo_edict_pure as edict_pure;
// Compile the same data checker without exposing trusted-host helper APIs.
#[cfg(not(feature = "trusted_runtime"))]
#[allow(unused_imports)]
pub(crate) use echo_edict_pure as edict_pure;
#[cfg(feature = "trusted_runtime")]
pub mod edict_read;
// Compile the same data checker without exposing trusted-host helper APIs.
#[cfg(not(feature = "trusted_runtime"))]
#[allow(dead_code, unused_imports)]
mod edict_read;
pub use edict_effects::EffectPackageError;
mod edict_target_ir;
mod engine_impl;
pub mod evidence;
mod execution_evidence;
mod execution_graph_view;
pub mod external_action;
#[cfg(not(target_arch = "wasm32"))]
pub mod external_action_adapter;
#[cfg(all(feature = "trusted_runtime", not(target_arch = "wasm32")))]
pub mod fenced_realm;
mod footprint;
/// Footprint enforcement guard for parallel execution.
///
/// # Intent
///
/// Validates that execute functions stay within their declared footprints.
/// Every read and write is checked against the `Footprint` declared by the rule.
///
/// # Gating
///
/// - **Debug builds**: enforcement enabled by default (`debug_assertions`)
/// - **Release builds**: enforcement disabled unless `footprint_enforce_release` feature is enabled
/// - **`unsafe_graph` feature**: mutually exclusive with `footprint_enforce_release` at
///   compile time (enabling both is a compile error). Use `unsafe_graph` as an escape
///   hatch for benchmarks/fuzzing where safety checks are deliberately bypassed
///
/// # Invariants
///
/// - Each `ExecItem` is paired with a `FootprintGuard` aligned by index in the `WorkUnit`
/// - Reads via `GraphView::new_guarded()` are intercepted and validated inline
/// - Writes are validated post-hoc via `check_op()` after the executor completes or unwinds
///   (panics); validation runs even when the executor panics to catch violations on emitted ops
///
/// # Violation Surfacing
///
/// Violations produce panic payloads:
/// - [`FootprintViolation`]: emitted when an illegal op is detected (undeclared read/write,
///   cross-warp emission, unauthorized instance op)
/// - [`FootprintViolationWithPanic`]: wraps both a `FootprintViolation` and an executor panic
///   when both occur
///
/// Downstream effects: a violation causes the `TickDelta` to become a `PoisonedDelta`,
/// preventing merge. At the engine layer, poisoned deltas trigger `MergeError::PoisonedDelta`.
///
/// # Recommended Usage
///
/// - **Tests (debug)**: enforcement is active by default (`debug_assertions`); tests
///   should exercise both valid and intentionally-violating footprints
/// - **Tests (release)**: enforcement is disabled unless `footprint_enforce_release`
///   feature is enabled (e.g., `cargo test --release --features footprint_enforce_release`)
/// - **Production**: leave enforcement off (default) for maximum throughput, or enable
///   `footprint_enforce_release` during validation/staging
/// - **Opting out**: `unsafe_graph` feature disables enforcement unconditionally, even
///   in debug builds; use for benchmarks or fuzzing where safety checks are bypassed
pub mod footprint_guard;
mod graph;
mod graph_view;
mod ident;
/// Legacy graph-backed inbox helpers for compatibility and older tests.
///
/// New runtime-owned ingress code should prefer [`WorldlineRuntime`],
/// [`IngressEnvelope`], and [`HeadInbox`]. This module remains available for
/// legacy tests and transitional callers, but it is no longer the primary live
/// ingress path in Phase 3.
pub mod inbox;
/// Materialization subsystem for deterministic channel-based output.
pub mod materialization;
mod neighborhood;
mod observation;
mod optic;
mod optic_artifact;
/// Parallel execution module.
///
/// Provides both serial and parallel execution strategies for rewrite rules,
/// with deterministic results guaranteed through canonical merge sorting.
///
/// # Key Types
///
/// - [`ExecItem`]: Encapsulates a single rewrite ready for execution
/// - [`MergeConflict`]: Error type for footprint model violations
///
/// # Key Functions
///
/// - [`execute_serial`]: Baseline serial execution
/// - [`execute_parallel`]: Parallel execution with shard partitioning
/// - [`shard_of`]: Compute shard ID from a scope `NodeId`
///
/// # Determinism Guarantee
///
/// Execution order across workers is non-deterministic, but the final merged
/// output is always canonical regardless of worker count or thread scheduling.
pub mod parallel;
mod payload;
mod playback;
mod plurality_law;
pub mod proof;
mod provenance_codec;
mod provenance_store;
mod provider_contract;
mod receipt;
mod record;
mod retained_evidence;
mod revelation;
mod rule;
mod sandbox;
mod scheduler;
mod sealed_membership;
mod settlement;
mod slot_reading;
mod snapshot;
mod snapshot_accum;
mod storage_observation;
mod telemetry;
mod tick_delta;
mod tick_patch;
#[cfg(feature = "trusted_runtime")]
mod trusted_runtime_host;
mod tx;
#[cfg(not(target_arch = "wasm32"))]
pub mod validated_workspace_patch;
mod warp_state;
mod witness;
mod witnessed_suffix;
#[cfg(test)]
mod witnessed_suffix_tests;
mod worldline;

// ADR-0008 runtime primitives (Phases 1–3)
mod coordinator;
mod head;
mod head_inbox;
/// Strand contract for speculative execution lanes.
pub mod strand;
mod worldline_registry;
mod worldline_state;

// Re-exports for stable public API
pub use actual_footprint::{build_footprint_posture, ActualFootprint, ActualFootprintPosture};
pub use admission::{
    AdmissionOutcome, AdmissionOutcomeKind, AdmissionPolicyRef, AffectedRegion, BoundedSite,
    PluralArtifact, ReintegrationBoundary,
};
pub use ambyte_observation::{
    AmbyteFailureCode, AmbyteFailureOccurrence, AmbyteInstanceIdentity, AmbyteObservationV1,
    AmbyteOutcome, AmbyteReadDependency, AmbyteTypedAddress, AmbyteValue,
};
pub use attachment::{
    AtomPayload, AttachmentKey, AttachmentOwner, AttachmentPlane, AttachmentValue, Codec,
    DecodeError,
};
pub use causal_facts::{
    digest_invocation_request_bytes, ArtifactRegistrationObstructionKind,
    ArtifactRegistrationReceipt, CapabilityGrantValidationObstructionKind, FactDigest, GraphFact,
    InvocationObstructionKind, PublishedGraphFact, ARTIFACT_REGISTRATION_RECEIPT_KIND,
};
pub use causal_receipt::{CausalTickReceiptRef, CAUSAL_TICK_RECEIPT_REF_LEN};
pub use causal_receipt_history::{
    CausalReceiptHistoryCompleteness, CausalReceiptHistoryCursor, CausalReceiptHistoryDirection,
    CausalReceiptHistoryEntry, CausalReceiptHistoryObstruction, CausalReceiptHistoryPage,
    CausalReceiptHistoryRequest, CausalReceiptHistoryTickRange,
    MAX_CAUSAL_RECEIPT_HISTORY_INSPECTED_RECORDS, MAX_CAUSAL_RECEIPT_HISTORY_INSPECTED_TICKS,
    MAX_CAUSAL_RECEIPT_HISTORY_PAGE_SIZE, MAX_CAUSAL_RECEIPT_HISTORY_PARENTS,
};
pub use clock::{GlobalTick, RunId, WorldlineTick};
pub use cmd::{
    import_suffix_intent_rule, import_suffix_result_edge_id, import_suffix_result_node_id,
    IMPORT_SUFFIX_INTENT_RULE_NAME, IMPORT_SUFFIX_RESULT_ATTACHMENT_TYPE,
    IMPORT_SUFFIX_RESULT_EDGE_TYPE, IMPORT_SUFFIX_RESULT_NODE_TYPE,
};
pub use constants::{blake3_empty, digest_len0_u64, POLICY_ID_NO_POLICY_V0};
pub use contract_host::{
    eint_op_id, eint_vars_for_op, matches_eint_op, observed_eint_vars_for_op,
    runtime_ingress_eint_read_footprint,
};
pub use contract_inverse::{
    ContractInverseAdmissionRequest, ContractInverseContext, ContractInverseDerivation,
    ContractInverseHandler, ContractInverseHandlerError, ContractInverseHistoryObstruction,
    ContractInverseIntent, ContractInverseObstruction, ContractInverseResolveFn,
};
pub use contract_registry::{
    ContractEvidenceIdentity, ContractMutationHandler, ContractOperationKind,
    ContractPackageIdentity, InstalledContractPackage, InstalledContractPackageError,
    InstalledContractPackageId, InstalledContractPackageRecord, InstalledInvocationEvidence,
};
pub use echo_operation::{
    echo_operation_action_envelope_v1, echo_operation_action_intent_kind_v1,
    echo_operation_action_occurrence_envelope_v1,
    echo_operation_anchored_node_absent_application_basis_v1,
    echo_operation_anchored_node_application_basis_v1,
    echo_operation_anchored_node_creation_application_basis_v1,
    echo_operation_atom_value_digest_v1,
    echo_operation_create_if_absent_target_profile_identity_v1, echo_operation_package_id_v1,
    echo_operation_read_aperture_digest_v1, echo_operation_target_profile_identity_v1,
    AdmittedEchoOperationInvocation, AdmittedExecutableOperationPackage,
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantErrorV1,
    EchoBoundedReadGrantV1, EchoOperationActionAttemptCoordinateV1,
    EchoOperationActionCoordinateV1, EchoOperationActionDecisionCoordinateV1,
    EchoOperationActionOutcomeV1, EchoOperationAdmissionError, EchoOperationAdmissionErrorKind,
    EchoOperationAdmissionPolicy, EchoOperationAnchoredNodeOccupancyV1,
    EchoOperationApplicationBasisV1, EchoOperationApplicationResultV1,
    EchoOperationArtifactErrorKindV1, EchoOperationArtifactErrorV1, EchoOperationBoundedReadArmV1,
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBoundedReadPreparationV1, EchoOperationBoundedReadProgramV1,
    EchoOperationBoundedReadResultV1, EchoOperationBudgetV1, EchoOperationCommitErrorV1,
    EchoOperationCoverageEntryV1, EchoOperationEffectArmV1, EchoOperationEffectChargeV1,
    EchoOperationEffectDerivationKindV1, EchoOperationEffectDerivationRefusalV1,
    EchoOperationEffectEvaluationRefusalV1, EchoOperationEffectEvaluationStageV1,
    EchoOperationEffectFailedObservationV1, EchoOperationEffectHostPolicyV1,
    EchoOperationEffectPreparationV1, EchoOperationEffectResultV1,
    EchoOperationEvaluationBasisIdV1, EchoOperationEvaluationBasisV1,
    EchoOperationExecutionEvidenceV1, EchoOperationFootprintConflictV1,
    EchoOperationFootprintContractV1, EchoOperationInstallationErrorKindV1,
    EchoOperationInstallationErrorV1, EchoOperationInvocation,
    EchoOperationInvocationAdmissionError, EchoOperationInvocationAdmissionErrorKind,
    EchoOperationInvocationAdmissionIdV1, EchoOperationInvocationAdmissionPolicy,
    EchoOperationInvocationIdV1, EchoOperationObservationV1, EchoOperationObstructionIdV1,
    EchoOperationObstructionKindV1, EchoOperationObstructionV1,
    EchoOperationOperationalRequirementReasonV1, EchoOperationPackageAdmissionIdV1,
    EchoOperationPackageIdV1, EchoOperationPreparationV1, EchoOperationPrivateEvaluationIdV1,
    EchoOperationProgram, EchoOperationProgramIdV1, EchoOperationReadApertureV1,
    EchoOperationReceiptV1, EchoOperationResultIdV1, EchoOperationSemanticBoundFieldV1,
    EchoOperationSemanticBoundUnavailableV1, EchoOperationSemanticBudgetV1,
    EchoOperationSemanticClosure, EchoOperationTerminalPostureV1,
    EchoOperationViolationCapabilityV1, EchoOperationViolationResultV1, EchoOperationViolationV1,
    EchoOperationViolatorV1, EchoOperationVoidCauseV1, ExecutableOperationPackage,
    InstalledEchoOperation, InstalledEchoOperationIdV1, PreparedEchoOperationIdV1,
    PreparedEchoOperationV1, ACTION_BATCH_CANDIDATE_LIMIT_V1,
    MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS, MAX_BOUNDED_READ_GRANT_CAPABILITIES,
    MAX_BOUNDED_READ_GRANT_NODE_KEYS, MAX_READ_APERTURE_ENTRIES, MAX_SUPPORTED_TARGET_PROFILES,
};
pub use edict_target_ir::{
    accept_edict_echo_target_ir, execute_accepted_edict_echo_target_ir, AcceptedEdictEchoTargetIr,
    EdictEchoAttemptInput, EdictEchoAttemptObstruction, EdictEchoAttemptOutcomeKind,
    EdictEchoAttemptReceipt, EdictEchoObstructionReason, EdictEchoTargetIrAcceptanceError,
    EdictEchoTargetIrAcceptanceErrorKind, EdictEchoTargetIrArtifact, EdictEchoTargetIrDigestField,
    EdictEchoTargetIrIntent, EdictEchoTargetIrPredicate, EdictEchoTargetIrRequirement,
    EdictEchoTargetIrRequirementFailure, EDICT_ECHO_ATTEMPT_RECEIPT_SCHEMA,
    EDICT_ECHO_TARGET_IR_DOMAIN,
};
pub use engine_impl::{
    scope_hash, ApplyResult, CommitOutcome, DispatchDisposition, Engine, EngineBuilder,
    EngineError, ExistingState, FreshStore, IngestDisposition,
};
pub use execution_evidence::{ExecutionEvidenceKey, ExecutionFootprintEvidence};
pub use execution_graph_view::ExecutionGraphView;
pub use footprint::{
    pack_port_key, AttachmentSet, EdgeSet, Footprint, NodeSet, OutgoingEdgeRange,
    OutgoingEdgeRangeSet, PortKey, PortSet, WarpScopedPortKey,
};
pub use footprint_guard::{FootprintViolation, FootprintViolationWithPanic, ViolationKind};
pub use graph::{DeleteNodeError, GraphStore};
pub use graph_view::GraphView;
pub use ident::{
    make_edge_id, make_node_id, make_type_id, make_warp_id, EdgeId, EdgeKey, Hash, NodeId, NodeKey,
    TypeId, WarpId,
};
pub use parallel::{
    execute_parallel, execute_parallel_sharded, execute_parallel_sharded_with_policy,
    execute_parallel_with_policy, execute_serial, shard_of, DeltaAccumulationPolicy, ExecItem,
    MergeConflict, ParallelExecutionPolicy, PoisonedDelta, ShardAssignmentPolicy, NUM_SHARDS,
};
/// Delta merging functions, only available with `delta_validate` feature.
///
/// These functions are feature-gated because they are primarily used for testing
/// and validation. `merge_deltas` accepts `Vec<Result<TickDelta, PoisonedDelta>>`
/// and performs poisoned-delta rejection; `merge_deltas_ok` is a convenience wrapper
/// that maps `Vec<TickDelta>` into `Ok` variants and delegates to `merge_deltas`.
/// Enable `delta_validate` to access them.
#[cfg(any(test, feature = "delta_validate"))]
#[cfg_attr(docsrs, doc(cfg(feature = "delta_validate")))]
pub use parallel::{merge_deltas, merge_deltas_ok, MergeError};
pub use payload::{
    decode_motion_atom_payload, decode_motion_atom_payload_q32_32, decode_motion_payload,
    encode_motion_atom_payload, encode_motion_atom_payload_v0, encode_motion_payload,
    encode_motion_payload_q32_32, encode_motion_payload_v0, motion_payload_type_id,
    motion_payload_type_id_v0,
};
pub use provider_contract::{
    propose_provider_contract_package_v1, AdmittedProviderContractPackageV1,
    GeneratedProviderMutationDispatchV1, InstalledProviderBundleIdentityV1,
    InstalledProviderContractPackageIdV1, InstalledProviderContractPackageOccurrenceV1,
    InstalledProviderContractPackageRecordV1, InstalledProviderDigestIdentityV1,
    InstalledProviderFootprintIdentityV1, InstalledProviderMutationRuleIdentityV1,
    InstalledProviderOperationV1, InstalledProviderRegistryV1, InstalledProviderSchemaIdentityV1,
    InstalledProviderSemanticIdentityV1, InstalledProviderValueContractV1,
    ProviderContractAdmissionError, ProviderContractAdmissionErrorKind,
    ProviderContractAdmissionPolicyV1, ProviderContractEvidenceIdentityV1,
    ProviderContractInstallationError, ProviderContractInstallationErrorKind,
    ProviderContractPackageInstallerV1, ProviderContractPackageProposalV1,
    ProviderMutationExecuteFnV1, ProviderMutationFootprintFnV1, ProviderMutationHooksV1,
    ProviderMutationHostV1, ProviderMutationImplementationIdentityV1, ProviderMutationMatchFnV1,
    ProviderPackageProposalError, ProviderPackageProposalErrorKind, ProviderPackageReferenceV1,
};
// --- Plurality law types ---
pub use plurality_law::{
    PluralityLawAuthorization, PluralityLawCard, PluralityLawCardError, PluralityLawConcealment,
    PluralityLawEmission, PluralityLawEvidencePosture, PluralityLawFamily, PluralityLawName,
    PluralityLawObstruction, PluralityLawObstructionKind, PluralityLawReading,
    PluralityLawReadingError, PluralityLawRef, PluralityLawRefError, PluralityLawRegistry,
    PluralityLawRegistryError, PluralityLawRequirement,
};
// --- Cursor types ---
pub use causal_anchor::{
    CausalAnchorAdmissionReceipt, CausalAnchorAdmissionReceiptId, CausalAnchorAdmissionRequest,
    CausalAnchorAppRootRole, CausalAnchorCasRole, CausalAnchorClaim, CausalAnchorError,
    CausalAnchorFact, CausalAnchorGraphRole, CausalAnchorId, CausalAnchorPurpose, CausalAnchorRoot,
    CausalAnchorRootSupportGrant, CausalAnchorRootSupportPolicy, CausalAnchorSubject,
    CausalAnchorSupportError, CausalAnchorSupportSet, CausalFrontierRef,
    CAUSAL_ANCHOR_SCHEMA_VERSION,
};
pub use causal_wal::{ObservedCausalAnchorAdmission, RecoveredCausalAnchorAdmission};
pub use contract_obstruction::{
    ContractObstruction, ContractObstructionKind, ContractObstructionSubject,
};
pub use playback::{
    CursorId, CursorRole, PlaybackCursor, PlaybackMode, SeekError, SeekThen, StepResult,
};
pub use retained_evidence::{
    RetainedEvidenceAccess, RetainedEvidenceBoundaryPosture, RetainedEvidenceCompleteness,
    RetainedEvidenceCoordinate, RetainedEvidenceLayer, RetainedEvidenceOrigin,
    RetainedEvidencePosture, RetainedEvidenceProofStrength, RetainedEvidenceRef,
    RetainedEvidenceRole,
};
// --- Sealed membership capability types ---
pub use sealed_membership::{
    DisclosureBudget, PresentationPurpose, SealedMembershipPresentation,
    SealedMembershipPresentationError,
};
// --- Session types ---
pub use playback::{SessionId, ViewSession};
// --- Proof types ---
pub use proof::{
    ObserverHonestyClaim, ProofEnvelope, ProofError, ProofKind, VerificationFailureCode,
};
// --- Witness receipt types ---
pub use witness::{
    WitnessAttestation, WitnessBackend, WitnessBackendSimulator, WitnessCompatibilityRule,
    WitnessError, WitnessKind, WitnessReceipt, WitnessRejectionCode, WitnessRequest,
    WitnessSimulatorFixture,
};
// --- Braid Log types ---
pub use braid::{
    Braid, BraidError, BraidEvent, BraidMembershipCursor, BraidMembershipDiff,
    BraidMembershipDisclosureChange, BraidMembershipEntry, BraidStatus, BraidTransitionKind,
};
// --- Retained boundary shell family (θ_tick, θ_braid) ---
pub use braid_shell::{
    audit_braid_shell, collapse_braid_shell, replay_braid_shell, BraidCoordinate, BraidMemberRef,
    BraidProofBinding, BraidShell, BraidShellAudit, BraidShellError, BraidShellMember,
    BraidShellMemberAuditFact, BraidShellMemberQuery, BraidShellOutcome, BraidShellQuery,
    BraidShellRecords, BraidShellReplay, BraidWitnessPosture, CollapsePolicy, CollapseResult,
    MemberVerdict, RetainedBoundaryKind, RetainedBoundaryRecord, BRAID_SHELL_VERSION,
    COLLAPSE_WITHOUT_POLICY_REASON,
};
pub use neighborhood::{
    NeighborhoodCore, NeighborhoodError, NeighborhoodParticipant, NeighborhoodParticipantRole,
    NeighborhoodPlurality, NeighborhoodSite, NeighborhoodSiteId, NeighborhoodSiteService,
    ParticipantRole, SiteParticipant, SitePlurality,
};
pub use observation::{
    AuthoredObserverPlan, BuiltinObserverPlan, ContractQueryObserveFn, ContractQueryObserver,
    ContractQueryObserverContext, ContractQueryObserverError, ContractQueryObserverResult,
    HeadObservation, ObservationArtifact, ObservationAt, ObservationBasisPosture,
    ObservationCoordinate, ObservationError, ObservationFrame, ObservationPayload,
    ObservationProjection, ObservationProjectionKind, ObservationReadBudget, ObservationRequest,
    ObservationRights, ObservationService, ObserverInstanceId, ObserverInstanceRef, ObserverPlanId,
    QueryReadingIdentity, ReadingBudgetPosture, ReadingEnvelope, ReadingObserverBasis,
    ReadingObserverPlan, ReadingResidualPosture, ReadingRightsPosture, ReadingWitnessRef,
    ResolvedObservationCoordinate, WorldlineSnapshot,
};
pub use optic::{
    AdmissionLawId, AdmittedIntent, AttachmentDescentPolicy, BraidId, CapabilityPosture,
    CloseOpticRequest, CloseOpticResult, CoordinateAt, DispatchOpticIntentRequest, EchoCoordinate,
    EchoOptic, IntentConflict, IntentConflictReason, IntentDispatchResult, IntentFamilyId,
    MissingWitnessBasisReason, ObserveOpticRequest, ObserveOpticResult, OpenOpticRequest,
    OpenOpticResult, OpticActorId, OpticAperture, OpticApertureShape, OpticCapability,
    OpticCapabilityId, OpticCause, OpticCloseError, OpticFocus, OpticId, OpticIntentPayload,
    OpticObstruction, OpticObstructionKind, OpticOpenError, OpticReadBudget, OpticReading,
    OpticReadingEnvelope, PluralIntent, ProjectionVersion, ReadIdentity, ReducerVersion,
    RetainReadingRequest, RetainReadingResult, RetainedReadingCache, RetainedReadingCodecId,
    RetainedReadingDescriptor, RetainedReadingKey, RevealReadingRequest, RevealReadingResult,
    StagedIntent, StagedIntentReason, WitnessBasis, WorldlineHeadOptic,
};
pub use optic_artifact::{
    AuthorityContext, AuthorityPolicy, AuthorityPolicyEvaluation, CapabilityGrantExpiryPosture,
    CapabilityGrantIdentityCoverage, CapabilityGrantIntent, CapabilityGrantIntentGate,
    CapabilityGrantIntentObstruction, CapabilityGrantIntentOutcome, CapabilityGrantIntentPosture,
    CapabilityGrantValidationObstruction, CapabilityGrantValidationOutcome,
    CapabilityGrantValidationPosture, CapabilityPresentationValidator, ObstructionReceipt,
    OpticAdmissionEvidenceAuthority, OpticAdmissionRequirements, OpticAdmissionTicket,
    OpticAdmissionTicketPosture, OpticApertureRequest, OpticArtifact, OpticArtifactHandle,
    OpticArtifactOperation, OpticArtifactRegistrationError, OpticArtifactRegistry,
    OpticBasisRequest, OpticBudgetRequest, OpticCapabilityPresentation, OpticInvocation,
    OpticInvocationAdmissionOutcome, OpticInvocationObstruction, OpticRegistrationDescriptor,
    PrincipalRef, RegisteredOpticArtifact, RewriteDisposition,
    CAPABILITY_GRANT_VALIDATION_POSTURE_KIND, OBSTRUCTION_RECEIPT_KIND,
    OPTIC_ADMISSION_TICKET_KIND, OPTIC_ADMISSION_TICKET_POSTURE_KIND, OPTIC_ARTIFACT_HANDLE_KIND,
};
pub use playback::{CursorReceipt, TruthFrame, TruthSink};
pub use provenance_codec::RetainedProvenanceError;
pub use provenance_store::{
    BoundaryTransitionRecord, BtrError, BtrPayload, CheckpointRef, HistoryError,
    LocalProvenanceStore, ProvenanceCommitSummary, ProvenanceEntry, ProvenanceEventKind,
    ProvenanceRef, ProvenanceService, ProvenanceStore, ReplayCheckpoint, ReplayError,
};
pub use receipt::{
    TickAttributionError, TickReceipt, TickReceiptDisposition, TickReceiptEntry,
    TickReceiptPartsError, TickReceiptRejection, TickSubmissionAttribution, TickSubmissionDecision,
};
pub use record::{EdgeRecord, NodeRecord};
#[allow(deprecated)]
pub use revelation::RevelationPosture;
pub use revelation::{
    import_posture_disposition, least_revealed, revelation_operation_effect,
    shell_posture_obstruction, ActorId, AdmissionId, AdmissionScopeId, AdmissionSourceDisclosure,
    AuthorOnly, AuthorityBinding, AuthorityCapabilityDigest, AuthorityDomainId, AuthorityDomainRef,
    AuthorityResolutionProof, CapabilityProof, CausalAuthority, CausalPosture, CausalPostureState,
    DynamicPosture, ImportAdmissionReceipt, ImportPostureDisposition, ImportQuarantineNamespace,
    ImportedArtifactId, IntentId, KeyId, KeyProofId, MaterializationBasis, MaterializationReceipt,
    OperationPostureEffect, OriginId, PostureDerivation, PostureObstruction, ProjectionPolicy,
    ProjectionSpecId, PromotionBasis, PromotionIntent, RetentionContractId, RetentionPosture,
    RevelationOperation, Scratch, SealStrength, SessionContext, Shared, SharedAdmission,
    SourceDisclosurePolicy, WitnessDigest,
};
#[cfg(feature = "native_rule_bootstrap")]
pub use rule::{
    ConflictPolicy, ExecuteFn, MatchFn, ObservedExecuteFn, PatternGraph, RewriteRule, RuleExecutor,
};
pub use sandbox::DeterminismError;
#[cfg(feature = "native_rule_bootstrap")]
pub use sandbox::{build_engine, run_pair_determinism, EchoConfig};
pub use scheduler::SchedulerKind;
pub use settlement::{
    ConflictArtifactDraft, ConflictReason, ImportCandidate, MemberBlindingSalt,
    PluralAlternativeDraft, PluralSettlementPolicy, SettlementDecision, SettlementDelta,
    SettlementError, SettlementPlan, SettlementPolicy, SettlementResult, SettlementService,
};
pub use slot_reading::{SlotReader, SlotReading, SlotReadingError, SlotWriteIndex};
pub use snapshot::{
    compute_commit_hash_for_receipt, compute_commit_hash_v2, compute_commit_hash_v3,
    compute_emissions_digest, compute_op_emission_index_digest, compute_tick_commit_hash_v2,
    OpEmissionEntry, Snapshot,
};
pub use strand::{
    make_strand_id, DropReceipt, ForkBasisRef, ParentMovementFootprint, Strand, StrandBasisReport,
    StrandDivergenceFootprint, StrandError, StrandId, StrandOverlapRevalidation, StrandRegistry,
    StrandRevalidationState, SupportPin,
};
pub use telemetry::{NullTelemetrySink, TelemetrySink};
pub use tick_delta::{DeltaStats, OpOrigin, ScopedDelta, TickDelta};
pub use tick_patch::{
    slice_worldline_indices, PortalInit, SlotId, TickCommitStatus, TickPatchError, WarpOp,
    WarpOpKey, WarpTickPatchV1,
};
#[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
pub use trusted_runtime_host::EchoOperationParentStateWorkForTest;

#[cfg(feature = "host_test")]
pub use echo_operation::reader_predicate::{
    disable_reader_predicate_for_test, ReaderPredicateDisabledForTest, ReaderPredicateV1,
};
#[cfg(feature = "trusted_runtime")]
pub use effect_package_host::{EffectPackageHost, EffectPackageHostError};
pub use storage_observation::{StorageObservation, StorageObservationFailure};
#[cfg(all(feature = "trusted_runtime", feature = "host_test"))]
pub use trusted_runtime_host::ActionAttemptTamperForTest;
#[cfg(feature = "trusted_runtime")]
pub use trusted_runtime_host::{
    EchoBoundedReadAdmissionPairMismatchV1, EchoBoundedReadObservationFactsV1,
    EchoBoundedReadObservationLookupV1, EchoBoundedReadObservationOutcomeKindV1,
    EchoOperationContextErrorV1, EvidenceCatalogPosture, FalseBasisCommit, GrantedAtomRead,
    GrantedAtomReadError, GrantedDiscoveryError, GrantedNodeDiscovery, GrantedNodePresence,
    HostSessionError, HostSessionId, HostSessionState, LateGrantRefusal, RuntimeWalActivationGap,
    SlotReceiptEntry, TrustedRuntimeApp, TrustedRuntimeHost, TrustedRuntimeHostError,
    TrustedRuntimeHostParts, TrustedRuntimeHostRunReport, TrustedRuntimeWal,
    TrustedRuntimeWalConfig, TrustedRuntimeWalError, TrustedRuntimeWalRecovery,
    TrustedRuntimeWalStoreKind, UnfinishedWork, WitnessedCausalAnchorAdmission,
    DEFAULT_BOUNDED_READ_OBSERVATION_CACHE_BYTES_V1, MAX_GRANTED_ATOM_READ_BYTES,
    MAX_LIVE_HOST_SESSIONS,
};
pub use tx::TxId;
pub use warp_state::{WarpInstance, WarpState};
pub use witnessed_suffix::{
    derive_witnessed_suffix_shell_digest, evaluate_witnessed_suffix_admission, export_suffix,
    import_suffix, CausalSuffixBundle, ExportSuffixObstruction, ExportSuffixRequest,
    ImportSuffixRequest, ImportSuffixResult, VerifiedSuffixMapping,
    WitnessedSuffixAdmissionContext, WitnessedSuffixAdmissionOutcome,
    WitnessedSuffixAdmissionRequest, WitnessedSuffixAdmissionResponse,
    WitnessedSuffixExportContext, WitnessedSuffixLocalAdmissionPosture,
    WitnessedSuffixLocalAdmissionPostureError, WitnessedSuffixShell,
};
pub use worldline::{
    ApplyError, AtomWrite, AtomWriteSet, HashTriplet, OutputFrameSet, WorldlineId,
    WorldlineTickHeaderV1, WorldlineTickPatchV1,
};

/// Phase 3 runtime-owned scheduler and ingress surface.
///
/// Prefer this coordinator/runtime API for new stepping and routing code.
pub use coordinator::{
    ForkStrandReceipt, ForkStrandRequest, IngressDisposition, IngressSubmissionGeneration,
    InheritedSubmission, InheritedThrough, IntentOutcome, IntentOutcomeDecision,
    IntentOutcomeObservation, IntentOutcomeReceipt, IntentSubmissionDisposition,
    IntentSubmissionHandle, IntentSubmissionRecord, ReceiptCorrelationPersistenceRecord,
    ReceiptCorrelationRecord, RuntimeError, SchedulerCoordinator, SchedulerFaultGeneration,
    SchedulerFaultId, SchedulerFaultRecord, SchedulerFaultRecoveryAuthority, SchedulerFaultScope,
    SchedulerFaultStatus, SchedulerRunId, StepRecord, TicketedRuntimeIngressAuthority,
    TicketedRuntimeIngressDisposition, TicketedRuntimeIngressRecord,
    WitnessedSubmissionPersistenceRecord, WitnessedSubmissionPersistenceSnapshot, WorldlineRuntime,
};
/// Writer-head registry and routing primitives used by the runtime-owned ingress path.
pub use head::{
    make_head_id, HeadEligibility, HeadId, PlaybackHeadRegistry, RunnableWriterSet, WriterHead,
    WriterHeadKey,
};
/// Primary ingress-envelope and per-head inbox types for the live runtime path.
///
/// Compatibility note: [`crate::inbox`] remains available for legacy tests and
/// transitional callers, but new code should route ingress via
/// [`WorldlineRuntime::ingest`] with these types.
pub use head_inbox::{
    make_intent_kind, HeadInbox, InboxAddress, InboxPolicy, IngressCausalParent, IngressEnvelope,
    IngressEnvelopeDecodeError, IngressIdentityVersion, IngressOccurrence, IngressOccurrenceError,
    IngressPayload, IngressTarget, IntentKind,
};
pub use worldline_registry::WorldlineRegistry;
pub use worldline_state::{WorldlineFrontier, WorldlineState, WorldlineStateError};

/// Zero-copy typed view over an atom payload.
pub trait AtomView<'a>: Sized {
    /// Generated constant identifying the type.
    const TYPE_ID: TypeId;
    /// Required exact byte length for the payload.
    const BYTE_LEN: usize;

    /// Parse a raw byte slice into the typed view.
    fn parse(bytes: &'a [u8]) -> Option<Self>;

    /// Safe downcast from a generic `AtomPayload`.
    #[inline]
    fn try_from_payload(payload: &'a AtomPayload) -> Option<Self> {
        if payload.type_id != Self::TYPE_ID {
            return None;
        }
        if payload.bytes.len() != Self::BYTE_LEN {
            return None;
        }
        Self::parse(payload.bytes.as_ref())
    }
}

/// Whether this build cross-checks every tick delta against a whole-state
/// copy (`delta_validate`). Allocation witnesses outside this crate read it:
/// such a build copies the state on purpose, so their measurement does not
/// apply to it.
#[doc(hidden)]
pub const DELTA_VALIDATE: bool = cfg!(feature = "delta_validate");
