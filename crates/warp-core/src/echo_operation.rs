// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo-owned executable operation packages and bounded evaluation.
//!
//! This module is intentionally operation-oriented rather than a second
//! provider revision. Provider v1 binds ambient native callbacks and remains a
//! compatibility corridor. An executable operation package instead carries the
//! complete data-only program interpreted here by Echo.
//!
//! The first two earned program profiles are deliberately small. One anchors a
//! typed node and compares the digest of its typed alpha attachment before
//! replacing that attachment. The other requires the node and attachment to be
//! entirely absent and creates both atomically (ADR 0024). Each has one unique
//! match, a closed attachment algebra, explicit resource bounds, and no
//! callback, function pointer, matcher, executor, or application-specific
//! intrinsic.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use blake3::Hasher;
use bytes::Bytes;
use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueError, CanonicalValueErrorKind, CanonicalValueV1,
};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

pub(crate) mod action_record;
#[cfg(all(test, feature = "trusted_runtime"))]
mod admission_refusal_recovery_tests;
mod admitted_evaluator;
#[cfg(test)]
mod authority_scan_tests;
mod bounded_read;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod bounded_read_aperture_tests;
mod bounded_read_commit;
mod bounded_read_evaluator;
mod bounded_read_grant;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod bounded_read_input_tests;
mod bounded_read_invocation;
#[cfg(test)]
mod bounded_read_tick_tests;
#[cfg(all(test, feature = "trusted_runtime"))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod effect_admission_tests;
mod effect_host_policy;
mod effect_sequence;
pub use effect_host_policy::EchoOperationEffectHostPolicyV1;
mod effect_outcome;
#[cfg(feature = "trusted_runtime")]
pub(crate) use effect_outcome::EchoOperationEffectAdmissionV1;
pub use effect_outcome::{
    EchoOperationEffectArmV1, EchoOperationEffectChargeV1, EchoOperationEffectDerivationKindV1,
    EchoOperationEffectDerivationRefusalV1, EchoOperationEffectEvaluationRefusalV1,
    EchoOperationEffectEvaluationStageV1, EchoOperationEffectFailedObservationV1,
    EchoOperationEffectResultV1,
};
pub(crate) mod effect_tick;
#[cfg(all(test, feature = "trusted_runtime"))]
pub(crate) use admitted_evaluator::{FixedOperationCause, OutcomeClass, ProjectionCause};
pub use effect_tick::EchoOperationEffectPreparationV1;
pub(crate) use effect_tick::EffectTickResultV1;
#[cfg(all(test, feature = "trusted_runtime"))]
pub(crate) use effect_tick::{
    clear_settlement_faults_for_test, inject_effect_arm_for_test, inject_fixed_cause_for_test,
    inject_fixed_invariant_for_test, inject_footprint_mismatch_for_test,
    inject_host_allocation_failure_for_test, inject_mislabel_for_test,
    inject_outside_keys_for_test, inject_oversized_patch_for_test, inject_uncovered_read_for_test,
};
#[cfg(test)]
mod effect_settlement_tests;
#[cfg(test)]
mod fixed_characterization_tests;
mod observed;
pub(crate) mod reader_predicate;
pub(crate) mod settlement;
pub(crate) mod violation_record;
#[cfg(test)]
mod violation_record_tests;
#[cfg(feature = "trusted_runtime")]
pub(crate) use action_record::{
    admission_refusal_identity_matches_v1, admission_refusal_kind_v1, admission_refusal_record_v1,
    decode_admission_refusal_record, encode_admission_refusal_record, AdmissionRefusalRecordV1,
    AttemptArmV1, AttemptRecordV1, SchedulerActionAttemptMemberV1, SchedulerActionAttemptV1,
    TerminalArmV1,
};
pub use action_record::{
    EchoOperationActionAttemptCoordinateV1, EchoOperationActionCoordinateV1,
    EchoOperationBoundedReadArmV1, EchoOperationBoundedReadResultV1, EchoOperationCoverageEntryV1,
    EchoOperationViolationCapabilityV1, EchoOperationViolationResultV1, EchoOperationViolationV1,
    EchoOperationViolatorV1,
};
pub use bounded_read::{
    EchoOperationBoundedReadCeilingsV1, EchoOperationBoundedReadHostPolicyV1,
    EchoOperationBoundedReadProgramV1, MAX_SUPPORTED_TARGET_PROFILES,
};
pub use bounded_read_grant::{
    EchoBoundedReadAuthorizationV1, EchoBoundedReadCapabilityV1, EchoBoundedReadGrantErrorV1,
    EchoBoundedReadGrantV1, MAX_BOUNDED_READ_GRANT_AUTHORIZATIONS,
    MAX_BOUNDED_READ_GRANT_CAPABILITIES, MAX_BOUNDED_READ_GRANT_NODE_KEYS,
};
use bounded_read_invocation::{BoundedReadInvocationFieldsV1, BOUNDED_READ_INVOCATION_FIELDS};
pub use bounded_read_invocation::{
    EchoOperationReadApertureV1, EchoOperationSemanticBudgetV1, MAX_READ_APERTURE_ENTRIES,
};
pub use observed::EchoOperationObservationV1;

use crate::{
    attachment::{AtomPayload, AttachmentKey, AttachmentValue},
    clock::{GlobalTick, WorldlineTick},
    footprint::{Footprint, WarpScopedPortKey},
    head::{HeadId, WriterHeadKey},
    head_inbox::{
        make_intent_kind, IngressEnvelope, IngressOccurrence, IngressPayload, IngressTarget,
        IntentKind,
    },
    ident::{EdgeKey, Hash, NodeKey, TypeId},
    receipt::{
        TickReceipt, TickReceiptDisposition, TickReceiptEntry, TickReceiptRejection,
        TickSubmissionAttribution, TickSubmissionDecision,
    },
    record::NodeRecord,
    snapshot::Snapshot,
    tick_patch::{SlotId, TickCommitStatus, TickPatchError, WarpOp, WarpTickPatchV1},
    tx::TxId,
    worldline_state::WorldlineState,
};

const PACKAGE_SCHEMA: &str = "echo.operation-package/v1";
const PROGRAM_SCHEMA: &str = "echo.operation-program/v1";
const INVOCATION_SCHEMA: &str = "echo.operation-invocation/v1";
const PROGRAM_KIND: &str = "anchored-node-attachment-compare-and-set/v1";
const FOOTPRINT_CONTRACT: &str = "anchored-node-alpha-exact/v1";
const INPUT_SCHEMA: &str = "echo.operation.input.anchored-node-alpha-cas/v1";
const RESULT_SCHEMA: &str = "echo.operation.result.anchored-node-alpha-cas/v1";
const OBSTRUCTION_SCHEMA: &str = "echo.operation.obstruction.anchored-node-alpha-cas/v1";
const RESULT_INTERPRETATION: &str =
    "echo.operation.result-interpretation.anchored-node-alpha-cas/v1";
const OBSTRUCTION_INTERPRETATION: &str =
    "echo.operation.obstruction-interpretation.anchored-node-alpha-cas/v1";
const BASIS_SCHEMA: &str = "echo.operation.evaluation-basis/v1";
const APPLICATION_BASIS_SCHEMA: &str = "echo.operation.basis.anchored-node-alpha/v1";
const TARGET_PROFILE: &str = "echo.operation-target.anchored-node-alpha-cas/v1";
const CREATE_PROGRAM_KIND: &str = "anchored-node-attachment-create-if-absent/v1";
const CREATE_FOOTPRINT_CONTRACT: &str = "anchored-node-alpha-create-if-absent-exact/v1";
const CREATE_INPUT_SCHEMA: &str = "echo.operation.input.anchored-node-alpha-create-if-absent/v1";
const CREATE_RESULT_SCHEMA: &str = "echo.operation.result.anchored-node-alpha-create-if-absent/v1";
const CREATE_OBSTRUCTION_SCHEMA: &str =
    "echo.operation.obstruction.anchored-node-alpha-create-if-absent/v1";
const CREATE_RESULT_INTERPRETATION: &str =
    "echo.operation.result-interpretation.anchored-node-alpha-create-if-absent/v1";
const CREATE_OBSTRUCTION_INTERPRETATION: &str =
    "echo.operation.obstruction-interpretation.anchored-node-alpha-create-if-absent/v1";
const CREATE_APPLICATION_BASIS_SCHEMA: &str =
    "echo.operation.basis.anchored-node-alpha-create-if-absent/v1";
const CREATE_TARGET_PROFILE: &str = "echo.operation-target.anchored-node-alpha-create-if-absent/v1";
const CREATE_ABSENCE_PRECONDITION: &str = "node-and-alpha-attachment-absent/v1";
const INTERPRETER_PROFILE: &str = "echo.operation-interpreter/v1";
const INTRINSIC_PROFILE: &str = "echo.operation-attachment-algebra/v1";
const PACKAGE_ID_DOMAIN: &[u8] = b"echo:operation-package:v1\0";
const PROGRAM_ID_DOMAIN: &[u8] = b"echo:operation-program:v1\0";
const INVOCATION_ID_DOMAIN: &[u8] = b"echo:operation-invocation:v1\0";
const ACTION_INTENT_KIND: &str = "echo.executable-operation-action/v1";
const ACTION_BATCH_RULE_PACK_DOMAIN: &[u8] = b"echo:operation-action-batch-rule-pack:v1\0";
const ACTION_BATCH_PLAN_DOMAIN: &[u8] = b"echo:operation-action-batch-plan:v1\0";
const ACTION_BATCH_REWRITES_DOMAIN: &[u8] = b"echo:operation-action-batch-rewrites:v1\0";
const ACTION_BATCH_COMPOSITION_DOMAIN: &[u8] = b"echo:operation-action-batch-composition:v1\0";
/// Maximum number of executable-operation Action candidates selected for one
/// scheduler-owned Tick under the v1 bounded-composition profile.
pub const ACTION_BATCH_CANDIDATE_LIMIT_V1: usize = 64;
const ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1: usize =
    ACTION_BATCH_CANDIDATE_LIMIT_V1 * (ACTION_BATCH_CANDIDATE_LIMIT_V1 - 1) / 2;
const ACTION_BATCH_BLOCKER_EVIDENCE_LIMIT_V1: usize = ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1;
pub(crate) const ACTION_BATCH_OPERATION_LIMIT_V1: usize = ACTION_BATCH_CANDIDATE_LIMIT_V1 * 2;
const INVOCATION_BYTES_DIGEST_DOMAIN: &[u8] = b"echo:operation-invocation-bytes:v1\0";
const BASIS_ID_DOMAIN: &[u8] = b"echo:operation-evaluation-basis:v1\0";
const PACKAGE_ADMISSION_ID_DOMAIN: &[u8] = b"echo:operation-package-admission:v1\0";
const INSTALLATION_ID_DOMAIN: &[u8] = b"echo:operation-installation:v1\0";
const INVOCATION_ADMISSION_ID_DOMAIN: &[u8] = b"echo:operation-invocation-admission:v1\0";
const PRIVATE_EVALUATION_ID_DOMAIN: &[u8] = b"echo:operation-private-evaluation:v1\0";
const PREPARATION_ID_DOMAIN: &[u8] = b"echo:operation-preparation:v1\0";
const RESULT_ID_DOMAIN: &[u8] = b"echo:operation-result:v1\0";
const CREATE_RESULT_ID_DOMAIN: &[u8] =
    b"echo:operation-result-anchored-node-alpha-create-if-absent:v1\0";
const PROJECTED_CREATE_RESULT_ID_DOMAIN: &[u8] =
    b"echo:operation-result-anchored-node-alpha-create-if-absent-projected:v1\0";
const OBSTRUCTION_ID_DOMAIN: &[u8] = b"echo:operation-obstruction:v1\0";
const TERMINAL_OUTCOME_ID_DOMAIN: &[u8] = b"echo:operation-terminal-outcome:v1\0";
const ATOM_VALUE_DOMAIN: &[u8] = b"echo:operation-atom-value:v1\0";
const APPLICATION_BASIS_VALUE_DOMAIN: &[u8] = b"echo:operation-anchored-node-alpha-basis:v1\0";
const CREATE_APPLICATION_BASIS_DOMAIN: &[u8] =
    b"echo:operation-anchored-node-alpha-create-if-absent-basis:v1\0";
const CREATE_RESULT_ABSENCE_PROPOSITION_DOMAIN: &[u8] =
    b"echo:operation-result-anchored-node-alpha-absence-proposition:v1\0";
const FOOTPRINT_DIGEST_DOMAIN: &[u8] = b"echo:operation-footprint:v1\0";
const RANGE_FOOTPRINT_DIGEST_DOMAIN: &[u8] = b"echo:operation-footprint:v2\0";
const RECEIPT_DIGEST_DOMAIN: &[u8] = b"echo:operation-receipt:v1\0";
const COMPOSITION_DIGEST_DOMAIN: &[u8] = b"echo:operation-singleton-composition:v1\0";
const PLAN_DIGEST_DOMAIN: &[u8] = b"echo:operation-plan:v1\0";
const REWRITES_DIGEST_DOMAIN: &[u8] = b"echo:operation-rewrites:v1\0";
const GENESIS_COMMIT_DOMAIN: &[u8] = b"echo:operation-genesis-commit:v1\0";
const RESULT_PROJECTION_DOMAIN: &str = "edict.result-projection.artifact/v1";
const RESULT_PROJECTION_SCHEMA: &str = "edict.result-projection/v1";
const APPLICATION_RESULT_SCHEMA: &str = "echo.operation-application-result/v1";
const APPLICATION_RESULT_ID_DOMAIN: &[u8] = b"echo:operation-application-result:v1\0";
const MAX_RESULT_PROJECTION_NODES: usize = 256;
const MAX_RESULT_PROJECTION_PATH_SEGMENTS: usize = 32;
const MAX_RESULT_PROJECTION_TEXT_BYTES: usize = 1_024;
const MAX_RESULT_PROJECTION_ARTIFACT_BYTES: usize = 64 * 1_024;
const MAX_APPLICATION_INPUT_BYTES: usize = 64 * 1_024;
const MAX_APPLICATION_RESULT_BYTES: u64 = 64 * 1_024;

/// Process-local capability proving that admission, evaluation, and commit are
/// owned by the same Echo runtime instance.
#[derive(Clone, Debug)]
pub(crate) struct EchoOperationEvaluationAuthorityV1(Arc<()>);

impl EchoOperationEvaluationAuthorityV1 {
    pub(crate) fn new() -> Self {
        Self(Arc::new(()))
    }

    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Stable content identity of exact executable-operation package bytes.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationPackageIdV1(Hash);

impl EchoOperationPackageIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

impl From<Hash> for EchoOperationPackageIdV1 {
    fn from(value: Hash) -> Self {
        Self(value)
    }
}

/// Stable content identity of exact Echo operation-program bytes.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationProgramIdV1(Hash);

impl EchoOperationProgramIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable content identity of one canonical invocation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationInvocationIdV1(Hash);

impl EchoOperationInvocationIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable content identity of one exact Echo evaluation basis.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationEvaluationBasisIdV1(Hash);

impl EchoOperationEvaluationBasisIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of Echo's package-admission evidence.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationPackageAdmissionIdV1(Hash);

impl EchoOperationPackageAdmissionIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of Echo-owned installed executable meaning.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstalledEchoOperationIdV1(Hash);

impl InstalledEchoOperationIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of Echo's invocation-admission evidence.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationInvocationAdmissionIdV1(Hash);

impl EchoOperationInvocationAdmissionIdV1 {
    /// The admission identity recorded as `digest` (ruling C016 Table 65).
    pub(crate) const fn from_recorded(digest: Hash) -> Self {
        Self(digest)
    }

    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

impl EchoOperationInvocationIdV1 {
    /// The invocation identity recorded as `digest`.
    #[cfg(any(test, feature = "host_test"))]
    pub(crate) const fn from_recorded(digest: Hash) -> Self {
        Self(digest)
    }
}

/// Stable identity of one bounded private evaluation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationPrivateEvaluationIdV1(Hash);

impl EchoOperationPrivateEvaluationIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of one complete committable preparation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PreparedEchoOperationIdV1(Hash);

impl PreparedEchoOperationIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of the typed result produced by private evaluation.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationResultIdV1(Hash);

impl EchoOperationResultIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Stable identity of one typed no-patch evaluation obstruction.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoOperationObstructionIdV1(Hash);

impl EchoOperationObstructionIdV1 {
    /// Returns the raw digest bytes.
    #[must_use]
    pub const fn as_hash(self) -> Hash {
        self.0
    }
}

/// Computes the identity of exact canonical package bytes.
///
/// This digest is substitution evidence only. It does not confer an operation
/// coordinate, installation, invocability, or authority.
#[must_use]
pub fn echo_operation_package_id_v1(bytes: &[u8]) -> EchoOperationPackageIdV1 {
    EchoOperationPackageIdV1(domain_hash(PACKAGE_ID_DOMAIN, bytes))
}

/// Returns the reserved stable kind for Echo-interpreted executable-operation
/// Actions.
#[must_use]
pub fn echo_operation_action_intent_kind_v1() -> IntentKind {
    make_intent_kind(ACTION_INTENT_KIND)
}

/// Wraps one canonical executable-operation invocation in the ordinary Echo
/// Action envelope.
///
/// The helper decodes and reproduces the invocation before constructing
/// ingress, so non-canonical or unsupported bytes never acquire the reserved
/// Action kind.
pub fn echo_operation_action_envelope_v1(
    target: IngressTarget,
    canonical_invocation_bytes: Vec<u8>,
) -> Result<IngressEnvelope, EchoOperationArtifactErrorV1> {
    require_canonical_invocation(&canonical_invocation_bytes)?;
    Ok(IngressEnvelope::local_intent(
        target,
        echo_operation_action_intent_kind_v1(),
        canonical_invocation_bytes,
    ))
}

/// Wraps one canonical executable-operation invocation in an Action envelope
/// that admits one occurrence of it.
///
/// [`echo_operation_action_envelope_v1`] identifies an Action by its
/// invocation, so two callers that make the same invocation make one
/// submission. Here each occurrence is a submission of its own, and
/// presenting one again is a retry of it. The occurrence says which call
/// this is. It grants nothing.
///
/// # Errors
///
/// Refuses invocation bytes that are unsupported or not canonical, as
/// [`echo_operation_action_envelope_v1`] does.
pub fn echo_operation_action_occurrence_envelope_v1(
    target: IngressTarget,
    canonical_invocation_bytes: Vec<u8>,
    occurrence: IngressOccurrence,
) -> Result<IngressEnvelope, EchoOperationArtifactErrorV1> {
    require_canonical_invocation(&canonical_invocation_bytes)?;
    Ok(IngressEnvelope::occurred_intent(
        target,
        echo_operation_action_intent_kind_v1(),
        canonical_invocation_bytes,
        Vec::new(),
        occurrence,
    ))
}

fn require_canonical_invocation(bytes: &[u8]) -> Result<(), EchoOperationArtifactErrorV1> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(bytes)?;
    if invocation.to_canonical_bytes()? == bytes {
        Ok(())
    } else {
        Err(artifact_error(
            EchoOperationArtifactErrorKindV1::NonCanonical,
            "executable-operation Action must carry exact canonical invocation bytes",
        ))
    }
}

pub(crate) fn echo_operation_action_invocation_bytes_v1(
    envelope: &IngressEnvelope,
) -> Option<&[u8]> {
    match envelope.payload() {
        IngressPayload::LocalIntent {
            intent_kind,
            intent_bytes,
        } if *intent_kind == echo_operation_action_intent_kind_v1() => Some(intent_bytes),
        IngressPayload::LocalIntent { .. } => None,
    }
}

/// Computes the digest of one typed attachment atom.
#[must_use]
pub fn echo_operation_atom_value_digest_v1(type_id: TypeId, bytes: &[u8]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(ATOM_VALUE_DOMAIN);
    hasher.update(type_id.as_bytes());
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.finalize().into()
}

/// Returns the first program profile's canonical application-basis proposition.
#[must_use]
pub fn echo_operation_anchored_node_application_basis_v1(
    node: NodeKey,
    attachment_type: TypeId,
    bytes: &[u8],
) -> EchoOperationApplicationBasisV1 {
    let atom_digest = echo_operation_atom_value_digest_v1(attachment_type, bytes);
    let mut hasher = Hasher::new();
    hasher.update(APPLICATION_BASIS_VALUE_DOMAIN);
    hasher.update(node.warp_id.as_bytes());
    hasher.update(node.local_id.as_bytes());
    hasher.update(&atom_digest);
    EchoOperationApplicationBasisV1::new(
        profile_digest(APPLICATION_BASIS_SCHEMA),
        hasher.finalize().into(),
    )
}

/// Closed occupancy proposition used by the create-if-absent application
/// basis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationAnchoredNodeOccupancyV1 {
    /// Neither the node nor its alpha attachment exists.
    Absent,
    /// The node exists but its alpha attachment does not.
    NodeOnly,
    /// The alpha attachment exists without its owning node.
    AttachmentOnly,
    /// Both the node and its alpha attachment exist.
    NodeAndAttachment,
}

impl EchoOperationAnchoredNodeOccupancyV1 {
    const fn from_presence(node_present: bool, attachment_present: bool) -> Self {
        match (node_present, attachment_present) {
            (false, false) => Self::Absent,
            (true, false) => Self::NodeOnly,
            (false, true) => Self::AttachmentOnly,
            (true, true) => Self::NodeAndAttachment,
        }
    }

    const fn stable_code(self) -> u8 {
        match self {
            Self::Absent => 0,
            Self::NodeOnly => 1,
            Self::AttachmentOnly => 2,
            Self::NodeAndAttachment => 3,
        }
    }
}

/// Returns the create-if-absent profile's canonical application-basis
/// proposition for one exact occupancy state (ADR 0024).
///
/// This profile observes the node and attachment locations independently, so
/// a bare node and an orphan attachment cannot corroborate as total absence.
#[must_use]
pub fn echo_operation_anchored_node_creation_application_basis_v1(
    node: NodeKey,
    occupancy: EchoOperationAnchoredNodeOccupancyV1,
) -> EchoOperationApplicationBasisV1 {
    let mut hasher = Hasher::new();
    hasher.update(CREATE_APPLICATION_BASIS_DOMAIN);
    hasher.update(node.warp_id.as_bytes());
    hasher.update(node.local_id.as_bytes());
    hasher.update(&[occupancy.stable_code()]);
    EchoOperationApplicationBasisV1::new(
        profile_digest(CREATE_APPLICATION_BASIS_SCHEMA),
        hasher.finalize().into(),
    )
}

/// Returns the create-if-absent profile's total-absence application basis.
#[must_use]
pub fn echo_operation_anchored_node_absent_application_basis_v1(
    node: NodeKey,
) -> EchoOperationApplicationBasisV1 {
    echo_operation_anchored_node_creation_application_basis_v1(
        node,
        EchoOperationAnchoredNodeOccupancyV1::Absent,
    )
}

/// Returns the exact target-profile identity implemented by the v1 evaluator.
#[must_use]
pub fn echo_operation_target_profile_identity_v1() -> Hash {
    profile_digest(TARGET_PROFILE)
}

/// Returns the exact create-if-absent target-profile identity.
#[must_use]
pub fn echo_operation_create_if_absent_target_profile_identity_v1() -> Hash {
    profile_digest(CREATE_TARGET_PROFILE)
}

/// A three-axis resource budget for one bounded operation evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EchoOperationBudgetV1 {
    steps: u64,
    read_bytes: u64,
    write_bytes: u64,
}

impl EchoOperationBudgetV1 {
    /// Creates one explicit budget.
    #[must_use]
    pub const fn new(steps: u64, read_bytes: u64, write_bytes: u64) -> Self {
        Self {
            steps,
            read_bytes,
            write_bytes,
        }
    }

    /// Returns the step allowance or consumption.
    #[must_use]
    pub const fn steps(self) -> u64 {
        self.steps
    }

    /// Returns the read-byte allowance or consumption.
    #[must_use]
    pub const fn read_bytes(self) -> u64 {
        self.read_bytes
    }

    /// Returns the write-byte allowance or consumption.
    #[must_use]
    pub const fn write_bytes(self) -> u64 {
        self.write_bytes
    }

    fn is_nonzero(self) -> bool {
        self.steps != 0
    }

    fn fits_within(self, ceiling: Self) -> bool {
        self.steps <= ceiling.steps
            && self.read_bytes <= ceiling.read_bytes
            && self.write_bytes <= ceiling.write_bytes
    }

    pub(crate) fn to_value(self) -> CanonicalValueV1 {
        map_value([
            ("read_bytes", uint_value(self.read_bytes)),
            ("steps", uint_value(self.steps)),
            ("write_bytes", uint_value(self.write_bytes)),
        ])
    }

    pub(crate) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(value, &["read_bytes", "steps", "write_bytes"])?;
        Ok(Self {
            steps: take_u64(&mut fields, "steps")?,
            read_bytes: take_u64(&mut fields, "read_bytes")?,
            write_bytes: take_u64(&mut fields, "write_bytes")?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EchoOperationBudgetMeterV1 {
    delegated: EchoOperationBudgetV1,
    consumed: EchoOperationBudgetV1,
}

impl EchoOperationBudgetMeterV1 {
    pub(crate) const fn new(delegated: EchoOperationBudgetV1) -> Self {
        Self {
            delegated,
            consumed: EchoOperationBudgetV1::new(0, 0, 0),
        }
    }

    pub(crate) fn charge(&mut self, steps: u64, read_bytes: u64, write_bytes: u64) -> bool {
        let Some(next_steps) = self.consumed.steps.checked_add(steps) else {
            return false;
        };
        let Some(next_read_bytes) = self.consumed.read_bytes.checked_add(read_bytes) else {
            return false;
        };
        let Some(next_write_bytes) = self.consumed.write_bytes.checked_add(write_bytes) else {
            return false;
        };
        let next = EchoOperationBudgetV1::new(next_steps, next_read_bytes, next_write_bytes);
        if !next.fits_within(self.delegated) {
            return false;
        }
        self.consumed = next;
        true
    }

    pub(crate) const fn delegated(self) -> EchoOperationBudgetV1 {
        self.delegated
    }

    pub(crate) const fn consumed(self) -> EchoOperationBudgetV1 {
        self.consumed
    }
}

/// The declared footprint-derivation contract implemented by the first program profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationFootprintContractV1 {
    /// Read one anchored node and alpha attachment; write that same attachment.
    AnchoredNodeAlphaExact,
    /// Read an absent anchored node and alpha attachment; create both.
    AnchoredNodeAlphaCreateIfAbsentExact,
}

/// Data-only executable meaning interpreted by Echo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoOperationProgram {
    /// An authored program with executable schema, footprint law and resource declarations.
    EdictEffect(Arc<crate::edict_effects::EffectProgram>),

    /// Compare and replace one anchored typed node attachment.
    ///
    /// A replacement equal to the value the attachment holds commits and
    /// writes nothing: its footprint has the attachment as a read, its patch
    /// is empty, and it makes no other basis for the attachment stale.
    AnchoredNodeAttachmentCompareAndSet {
        /// Required skeleton node type.
        required_node_type: TypeId,
        /// Required alpha attachment atom type.
        required_attachment_type: TypeId,
        /// Maximum replacement byte count accepted by the program.
        max_replacement_bytes: u64,
    },
    /// Create one anchored typed node and alpha attachment only when both are absent.
    AnchoredNodeAttachmentCreateIfAbsent {
        /// Skeleton node type created by the program.
        required_node_type: TypeId,
        /// Alpha attachment atom type created by the program.
        required_attachment_type: TypeId,
        /// Maximum attachment byte count accepted by the program.
        max_replacement_bytes: u64,
    },
    /// A compiler-produced bounded read, `compiler-produced-bounded-read/v1`,
    /// installed from the compiler's package bytes unchanged (ruling C006).
    /// Its ten-field invocation decodes, and every entry point then refuses
    /// it in the order "Refusal order of a bounded-read invocation" in
    /// `docs/architecture/one-admission-path.md` states: no admitted
    /// evaluation of this kind exists.
    BoundedRead(Arc<EchoOperationBoundedReadProgramV1>),
}

impl EchoOperationProgram {
    /// Returns the authored-effect payload when this is that program kind.
    #[must_use]
    pub fn as_effect_program(&self) -> Option<&crate::edict_effects::EffectProgram> {
        match self {
            Self::EdictEffect(program) => Some(program),
            _ => None,
        }
    }

    /// Returns the bounded-read payload when this is that program kind.
    #[must_use]
    pub fn as_bounded_read(&self) -> Option<&EchoOperationBoundedReadProgramV1> {
        match self {
            Self::BoundedRead(program) => Some(program),
            _ => None,
        }
    }

    /// Returns the canonical program kind string.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::EdictEffect(_) => "edict-effect-program/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => PROGRAM_KIND,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_PROGRAM_KIND,
            Self::BoundedRead(_) => bounded_read::BOUNDED_READ_KIND,
        }
    }

    const fn interpreter_profile(&self) -> &'static str {
        match self {
            Self::EdictEffect(_) => "echo.operation-interpreter.edict-effect/v1",
            Self::BoundedRead(_) => bounded_read::labels::INTERPRETER,
            _ => INTERPRETER_PROFILE,
        }
    }
    const fn intrinsic_profile(&self) -> &'static str {
        match self {
            Self::EdictEffect(_) => "echo.operation-intrinsics.edict-effect/v1",
            Self::BoundedRead(_) => bounded_read::labels::INTRINSICS,
            _ => INTRINSIC_PROFILE,
        }
    }

    /// Creates the first bounded, unique-match operation program.
    #[must_use]
    pub const fn anchored_node_attachment_compare_and_set(
        required_node_type: TypeId,
        required_attachment_type: TypeId,
        max_replacement_bytes: u64,
    ) -> Self {
        Self::AnchoredNodeAttachmentCompareAndSet {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        }
    }

    /// Creates the bounded create-if-absent operation program.
    #[must_use]
    pub const fn anchored_node_attachment_create_if_absent(
        required_node_type: TypeId,
        required_attachment_type: TypeId,
        max_replacement_bytes: u64,
    ) -> Self {
        Self::AnchoredNodeAttachmentCreateIfAbsent {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        }
    }

    /// Returns the exact program identity.
    pub fn identity(&self) -> Result<EchoOperationProgramIdV1, EchoOperationArtifactErrorV1> {
        Ok(EchoOperationProgramIdV1(program_identity_bytes(
            &self.to_canonical_bytes()?,
        )))
    }

    /// Encodes this program using Edict's canonical CBOR profile.
    pub fn to_canonical_bytes(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        if let Self::BoundedRead(program) = self {
            return Ok(program.program_bytes().to_vec());
        }
        self.validate_supported_profile()?;
        encode_canonical_cbor_v1(&self.to_value()).map_err(canonical_error)
    }

    fn footprint_contract_identity(&self) -> Hash {
        match self {
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => profile_digest(FOOTPRINT_CONTRACT),
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => {
                profile_digest(CREATE_FOOTPRINT_CONTRACT)
            }
            Self::EdictEffect(program) => program.footprint_identity(),
            Self::BoundedRead(_) => profile_digest(bounded_read::labels::FOOTPRINT),
        }
    }

    const fn minimum_budget(&self) -> EchoOperationBudgetV1 {
        match self {
            // Bounded read: a structural minimum that shared admission checks
            // (decoding already requires steps >= 1, so it never refuses);
            // its operational requirement `R` (C006) is not derived.
            Self::EdictEffect(_) | Self::BoundedRead(_) => EchoOperationBudgetV1::new(1, 0, 0),
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => {
                EchoOperationBudgetV1::new(4, 64, 32)
            }
            // Steps meter deterministic evaluator stages, not emitted
            // `WarpOp`s: node probe, attachment probe, and one atomic
            // create consequence. The consequence emits two operations but
            // remains one semantic rewrite step.
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => {
                EchoOperationBudgetV1::new(3, 64, 64)
            }
        }
    }

    const fn input_schema(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::INPUT,
            Self::EdictEffect(_) => "echo.operation.input.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => INPUT_SCHEMA,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_INPUT_SCHEMA,
        }
    }

    const fn result_schema(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::RESULT,
            Self::EdictEffect(_) => "echo.operation.result.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => RESULT_SCHEMA,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_RESULT_SCHEMA,
        }
    }

    const fn obstruction_schema(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::OBSTRUCTION,
            Self::EdictEffect(_) => "echo.operation.obstruction.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => OBSTRUCTION_SCHEMA,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_OBSTRUCTION_SCHEMA,
        }
    }

    const fn result_interpretation(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::RESULT_INTERPRETATION,
            Self::EdictEffect(_) => "echo.operation.result-interpretation.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => RESULT_INTERPRETATION,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_RESULT_INTERPRETATION,
        }
    }

    const fn obstruction_interpretation(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::OBSTRUCTION_INTERPRETATION,
            Self::EdictEffect(_) => "echo.operation.obstruction-interpretation.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => OBSTRUCTION_INTERPRETATION,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_OBSTRUCTION_INTERPRETATION,
        }
    }

    const fn application_basis_schema(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::BASIS,
            Self::EdictEffect(_) => "echo.operation.basis.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => APPLICATION_BASIS_SCHEMA,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_APPLICATION_BASIS_SCHEMA,
        }
    }

    const fn target_profile(&self) -> &'static str {
        match self {
            Self::BoundedRead(_) => bounded_read::labels::TARGET,
            Self::EdictEffect(_) => "echo.operation-target.edict-effect/v1",
            Self::AnchoredNodeAttachmentCompareAndSet { .. } => TARGET_PROFILE,
            Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => CREATE_TARGET_PROFILE,
        }
    }

    const fn accepts_invocation_kind(&self, kind: EchoOperationInvocationKind) -> bool {
        #[cfg(feature = "trusted_runtime")]
        if matches!(
            (self, kind),
            (
                Self::EdictEffect(_),
                EchoOperationInvocationKind::EdictEffect
            )
        ) {
            return true;
        }
        matches!(
            (self, kind),
            (
                Self::AnchoredNodeAttachmentCompareAndSet { .. },
                EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet { .. }
            ) | (
                Self::AnchoredNodeAttachmentCreateIfAbsent { .. },
                EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent
            ) | (
                Self::BoundedRead(_),
                EchoOperationInvocationKind::BoundedRead
            )
        )
    }

    fn validate_supported_profile(&self) -> Result<(), EchoOperationArtifactErrorV1> {
        match self {
            Self::AnchoredNodeAttachmentCompareAndSet {
                max_replacement_bytes,
                ..
            }
            | Self::AnchoredNodeAttachmentCreateIfAbsent {
                max_replacement_bytes,
                ..
            } if *max_replacement_bytes == 0 => Err(artifact_error(
                EchoOperationArtifactErrorKindV1::UnsupportedProgram,
                "program replacement bound must be nonzero",
            )),
            Self::EdictEffect(_)
            | Self::BoundedRead(_)
            | Self::AnchoredNodeAttachmentCompareAndSet { .. }
            | Self::AnchoredNodeAttachmentCreateIfAbsent { .. } => Ok(()),
        }
    }

    fn to_value(&self) -> CanonicalValueV1 {
        let (kind, required_node_type, required_attachment_type, max_replacement_bytes) = match self
        {
            Self::EdictEffect(program) => return program.to_value(),
            // `to_canonical_bytes` returns a bounded read's exact bytes and
            // never reaches this arm.
            Self::BoundedRead(_) => return CanonicalValueV1::Null,
            Self::AnchoredNodeAttachmentCompareAndSet {
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            } => (
                PROGRAM_KIND,
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            ),
            Self::AnchoredNodeAttachmentCreateIfAbsent {
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            } => (
                CREATE_PROGRAM_KIND,
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            ),
        };
        map_value([
            (
                "interpreter_profile_identity",
                hash_value(profile_digest(INTERPRETER_PROFILE)),
            ),
            (
                "intrinsic_profile_identity",
                hash_value(profile_digest(INTRINSIC_PROFILE)),
            ),
            ("kind", text_value(kind)),
            ("max_replacement_bytes", uint_value(*max_replacement_bytes)),
            (
                "required_attachment_type",
                hash_value(required_attachment_type.0),
            ),
            ("required_node_type", hash_value(required_node_type.0)),
            ("schema", text_value(PROGRAM_SCHEMA)),
        ])
    }

    fn from_canonical_bytes(bytes: &[u8]) -> Result<Self, EchoOperationArtifactErrorV1> {
        let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
        if text_map(value.clone())?.get("kind") == Some(&text_value("edict-effect-program/v1")) {
            return crate::edict_effects::EffectProgram::from_value(&value)
                .map(|program| Self::EdictEffect(Arc::new(program)))
                .map_err(program_refusal);
        }
        let mut fields = exact_text_map(
            value,
            &[
                "interpreter_profile_identity",
                "intrinsic_profile_identity",
                "kind",
                "max_replacement_bytes",
                "required_attachment_type",
                "required_node_type",
                "schema",
            ],
        )?;
        require_text(&mut fields, "schema", PROGRAM_SCHEMA)?;
        let kind = take_text(&mut fields, "kind")?;
        let interpreter_profile_identity = take_hash(&mut fields, "interpreter_profile_identity")?;
        let intrinsic_profile_identity = take_hash(&mut fields, "intrinsic_profile_identity")?;
        if interpreter_profile_identity != profile_digest(INTERPRETER_PROFILE)
            || intrinsic_profile_identity != profile_digest(INTRINSIC_PROFILE)
        {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile,
                "operation program names an unsupported interpreter or intrinsic profile",
            ));
        }
        let required_node_type = TypeId(take_hash(&mut fields, "required_node_type")?);
        let required_attachment_type = TypeId(take_hash(&mut fields, "required_attachment_type")?);
        let max_replacement_bytes = take_u64(&mut fields, "max_replacement_bytes")?;
        let program = match kind.as_str() {
            PROGRAM_KIND => Self::anchored_node_attachment_compare_and_set(
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            ),
            CREATE_PROGRAM_KIND => Self::anchored_node_attachment_create_if_absent(
                required_node_type,
                required_attachment_type,
                max_replacement_bytes,
            ),
            _ => {
                return Err(artifact_error(
                    EchoOperationArtifactErrorKindV1::UnsupportedProgram,
                    "operation program names an unsupported kind",
                ));
            }
        };
        program.validate_supported_profile()?;
        Ok(program)
    }
}

/// Application- and Edict-owned identities that close one executable meaning.
///
/// Echo treats these as opaque substitution evidence. It does not infer source,
/// Core, Target IR, application schema, or lawpack identity from program bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationSemanticClosure {
    edict_source_identity: Hash,
    canonical_meaning_identity: Hash,
    core_identity: Hash,
    target_ir_identity: Hash,
    application_schema_coordinate: String,
    application_schema_identity: Hash,
    lawpack_coordinate: Option<String>,
    lawpack_identity: Option<Hash>,
}

impl EchoOperationSemanticClosure {
    /// Creates the exact upstream semantic closure bound by one package.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        edict_source_identity: Hash,
        canonical_meaning_identity: Hash,
        core_identity: Hash,
        target_ir_identity: Hash,
        application_schema_coordinate: impl Into<String>,
        application_schema_identity: Hash,
        lawpack_coordinate: impl Into<String>,
        lawpack_identity: Hash,
    ) -> Self {
        Self {
            edict_source_identity,
            canonical_meaning_identity,
            core_identity,
            target_ir_identity,
            application_schema_coordinate: application_schema_coordinate.into(),
            application_schema_identity,
            lawpack_coordinate: Some(lawpack_coordinate.into()),
            lawpack_identity: Some(lawpack_identity),
        }
    }

    /// Returns the canonical Edict meaning identity.
    #[must_use]
    pub const fn canonical_meaning_identity(&self) -> Hash {
        self.canonical_meaning_identity
    }

    /// Returns the application-owned lawpack identity.
    #[must_use]
    pub const fn lawpack_identity(&self) -> Option<Hash> {
        self.lawpack_identity
    }

    fn validate(&self) -> Result<(), EchoOperationArtifactErrorV1> {
        if self.application_schema_coordinate.is_empty()
            || self
                .lawpack_coordinate
                .as_ref()
                .is_some_and(String::is_empty)
            || self.lawpack_coordinate.is_some() != self.lawpack_identity.is_some()
        {
            return Err(invalid_structure(
                "application schema and lawpack coordinates must not be empty",
            ));
        }
        Ok(())
    }

    fn to_value(&self) -> CanonicalValueV1 {
        let mut fields = vec![
            (
                "application_schema_coordinate",
                text_value(&self.application_schema_coordinate),
            ),
            (
                "application_schema_identity",
                hash_value(self.application_schema_identity),
            ),
            (
                "canonical_meaning_identity",
                hash_value(self.canonical_meaning_identity),
            ),
            ("core_identity", hash_value(self.core_identity)),
            (
                "edict_source_identity",
                hash_value(self.edict_source_identity),
            ),
            ("target_ir_identity", hash_value(self.target_ir_identity)),
        ];
        if let (Some(coordinate), Some(identity)) =
            (&self.lawpack_coordinate, self.lawpack_identity)
        {
            fields.push(("lawpack_coordinate", text_value(coordinate)));
            fields.push(("lawpack_identity", hash_value(identity)));
        }
        CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        )
    }

    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let has_lawpack = text_map(value.clone())?.contains_key("lawpack_coordinate");
        let mut names = vec![
            "application_schema_coordinate",
            "application_schema_identity",
            "canonical_meaning_identity",
            "core_identity",
            "edict_source_identity",
            "target_ir_identity",
        ];
        if has_lawpack {
            names.extend(["lawpack_coordinate", "lawpack_identity"]);
        }
        let mut fields = exact_text_map(value, &names)?;
        let closure = Self {
            edict_source_identity: take_hash(&mut fields, "edict_source_identity")?,
            canonical_meaning_identity: take_hash(&mut fields, "canonical_meaning_identity")?,
            core_identity: take_hash(&mut fields, "core_identity")?,
            target_ir_identity: take_hash(&mut fields, "target_ir_identity")?,
            application_schema_coordinate: take_text(&mut fields, "application_schema_coordinate")?,
            application_schema_identity: take_hash(&mut fields, "application_schema_identity")?,
            lawpack_coordinate: if has_lawpack {
                Some(take_text(&mut fields, "lawpack_coordinate")?)
            } else {
                None
            },
            lawpack_identity: if has_lawpack {
                Some(take_hash(&mut fields, "lawpack_identity")?)
            } else {
                None
            },
        };
        closure.validate()?;
        Ok(closure)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum EchoOperationResultExpressionV1 {
    Record(BTreeMap<String, Self>),
    ApplicationInputPath(Vec<String>),
}

impl EchoOperationResultExpressionV1 {
    fn from_runtime_value(
        value: CanonicalValueV1,
        nodes: &mut usize,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        *nodes = nodes
            .checked_add(1)
            .ok_or_else(|| invalid_structure("result projection node count overflowed"))?;
        if *nodes > MAX_RESULT_PROJECTION_NODES {
            return Err(invalid_structure(
                "result projection exceeds the expression-node bound",
            ));
        }
        let mut fields = text_map(value)?;
        let kind = take_text(&mut fields, "kind")?;
        match kind.as_str() {
            "record" => {
                require_field_names(&fields, &["fields"])?;
                let field_values = text_map(take_field(&mut fields, "fields")?)?;
                let mut result = BTreeMap::new();
                for (name, expression) in field_values {
                    validate_projection_text(&name)?;
                    result.insert(name, Self::from_runtime_value(expression, nodes)?);
                }
                Ok(Self::Record(result))
            }
            "source" => {
                require_field_names(&fields, &["path", "source"])?;
                let mut source = exact_text_map(take_field(&mut fields, "source")?, &["kind"])?;
                require_text(&mut source, "kind", "applicationInput")?;
                Ok(Self::ApplicationInputPath(take_projection_path(
                    &mut fields,
                    "path",
                )?))
            }
            _ => Err(invalid_structure(
                "result projection contains an unsupported runtime expression",
            )),
        }
    }

    fn to_value(&self) -> CanonicalValueV1 {
        match self {
            Self::Record(fields) => map_value([
                (
                    "fields",
                    CanonicalValueV1::Map(
                        fields
                            .iter()
                            .map(|(name, expression)| (text_value(name), expression.to_value()))
                            .collect(),
                    ),
                ),
                ("kind", text_value("record")),
            ]),
            Self::ApplicationInputPath(path) => map_value([
                ("kind", text_value("source")),
                (
                    "path",
                    CanonicalValueV1::Array(
                        path.iter().map(|segment| text_value(segment)).collect(),
                    ),
                ),
                (
                    "source",
                    map_value([("kind", text_value("applicationInput"))]),
                ),
            ]),
        }
    }

    fn evaluate(
        &self,
        application_input: &CanonicalValueV1,
    ) -> Result<CanonicalValueV1, EchoOperationArtifactErrorV1> {
        match self {
            Self::Record(fields) => Ok(CanonicalValueV1::Map(
                fields
                    .iter()
                    .map(|(name, expression)| {
                        Ok((text_value(name), expression.evaluate(application_input)?))
                    })
                    .collect::<Result<Vec<_>, EchoOperationArtifactErrorV1>>()?,
            )),
            Self::ApplicationInputPath(path) => {
                value_at_projection_path(application_input, path).cloned()
            }
        }
    }

    fn encoded_len_with_limit(
        &self,
        application_input: &CanonicalValueV1,
        limit: usize,
    ) -> Result<usize, EchoOperationArtifactErrorV1> {
        match self {
            Self::Record(fields) => {
                let mut encoded_len =
                    bounded_projection_len(0, canonical_map_header_len(fields.len()), limit)?;
                for (name, expression) in fields {
                    let encoded_name =
                        encode_canonical_cbor_v1(&text_value(name)).map_err(canonical_error)?;
                    encoded_len = bounded_projection_len(encoded_len, encoded_name.len(), limit)?;
                    let remaining = limit
                        .checked_sub(encoded_len)
                        .ok_or_else(projected_result_exceeds_bound)?;
                    let expression_len =
                        expression.encoded_len_with_limit(application_input, remaining)?;
                    encoded_len = bounded_projection_len(encoded_len, expression_len, limit)?;
                }
                Ok(encoded_len)
            }
            Self::ApplicationInputPath(path) => {
                let value = value_at_projection_path(application_input, path)?;
                let encoded_value = encode_canonical_cbor_v1(value).map_err(canonical_error)?;
                bounded_projection_len(0, encoded_value.len(), limit)
            }
        }
    }
}

fn canonical_map_header_len(entry_count: usize) -> usize {
    if entry_count <= 23 {
        1
    } else if u8::try_from(entry_count).is_ok() {
        2
    } else if u16::try_from(entry_count).is_ok() {
        3
    } else if u32::try_from(entry_count).is_ok() {
        5
    } else {
        9
    }
}

fn bounded_projection_len(
    current: usize,
    additional: usize,
    limit: usize,
) -> Result<usize, EchoOperationArtifactErrorV1> {
    current
        .checked_add(additional)
        .filter(|encoded_len| *encoded_len <= limit)
        .ok_or_else(projected_result_exceeds_bound)
}

fn projected_result_exceeds_bound() -> EchoOperationArtifactErrorV1 {
    invalid_structure("application result exceeds the compiler-declared output bound")
}

/// Opt-in, nonempty text-key limits bound into the operation package.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ApplicationInputKeyBound {
    max_unicode_scalars: u64,
    max_utf8_bytes: u64,
}

impl ApplicationInputKeyBound {
    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields =
            exact_text_map(value, &["schema", "max_unicode_scalars", "max_utf8_bytes"])?;
        if take_field(&mut fields, "schema")? != text_value("echo.application-input-key-bound/v1") {
            return Err(invalid_structure(
                "unsupported application input key-bound schema",
            ));
        }
        let max_unicode_scalars = take_u64(&mut fields, "max_unicode_scalars")?;
        let max_utf8_bytes = take_u64(&mut fields, "max_utf8_bytes")?;
        if max_unicode_scalars == 0
            || max_utf8_bytes == 0
            || max_unicode_scalars > MAX_APPLICATION_INPUT_BYTES as u64
            || max_utf8_bytes > MAX_APPLICATION_INPUT_BYTES as u64
        {
            return Err(invalid_structure(
                "application input key limits exceed supported bounds",
            ));
        }
        Ok(Self {
            max_unicode_scalars,
            max_utf8_bytes,
        })
    }

    fn to_value(&self) -> CanonicalValueV1 {
        map_value([
            ("schema", text_value("echo.application-input-key-bound/v1")),
            ("max_unicode_scalars", uint_value(self.max_unicode_scalars)),
            ("max_utf8_bytes", uint_value(self.max_utf8_bytes)),
        ])
    }

    fn validate(&self, key: &str) -> Result<(), EchoOperationArtifactErrorV1> {
        if key.is_empty()
            || key.len() as u64 > self.max_utf8_bytes
            || key.chars().count() as u64 > self.max_unicode_scalars
        {
            return Err(invalid_structure(
                "application input key exceeds declared text bounds",
            ));
        }
        Ok(())
    }
}

/// Compiler-owned application-result projection plus Echo's verified target plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationApplicationResultProjectionV1 {
    artifact_bytes: Vec<u8>,
    artifact_identity: Hash,
    operation_coordinate: String,
    output_type: String,
    max_output_bytes: u64,
    application_input_node_key_path: Vec<String>,
    application_input_replacement_path: Vec<String>,
    application_input_key_bound: Option<ApplicationInputKeyBound>,
    application_input_expected_value_digest_path: Option<Vec<String>>,
    runtime_expression: EchoOperationResultExpressionV1,
}

impl EchoOperationApplicationResultProjectionV1 {
    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let has_field = |name: &str| matches!(&value, CanonicalValueV1::Map(entries) if entries.iter().any(|(key, _)| key == &text_value(name)));
        let has_expected_digest = has_field("application_input_expected_value_digest_path");
        let has_key_bound = has_field("application_input_key_bound");
        let mut names = vec![
            "application_input_node_key_path",
            "application_input_replacement_path",
            "artifact_bytes",
            "artifact_identity",
            "runtime_expression",
        ];
        if has_expected_digest {
            names.push("application_input_expected_value_digest_path");
        }
        if has_key_bound {
            names.push("application_input_key_bound");
        }
        let mut fields = exact_text_map(value, &names)?;
        let expected_digest_path = if has_expected_digest {
            Some(take_projection_path(
                &mut fields,
                "application_input_expected_value_digest_path",
            )?)
        } else {
            None
        };
        let application_input_key_bound = fields
            .remove("application_input_key_bound")
            .map(ApplicationInputKeyBound::from_value)
            .transpose()?;
        let artifact_bytes = take_bytes(&mut fields, "artifact_bytes")?;
        let artifact_identity = take_hash(&mut fields, "artifact_identity")?;
        let node_key_path = take_projection_path(&mut fields, "application_input_node_key_path")?;
        let replacement_path =
            take_projection_path(&mut fields, "application_input_replacement_path")?;
        if node_key_path == replacement_path
            || expected_digest_path
                .as_ref()
                .is_some_and(|path| path == &node_key_path || path == &replacement_path)
        {
            return Err(invalid_structure(
                "result projection input bindings must be distinct",
            ));
        }
        if let Some(path) = &expected_digest_path {
            // Zipping stops at the shorter path, so equality of every pair
            // means one binding is a prefix of the other.
            let overlaps =
                |other: &[String]| path.iter().zip(other).all(|(left, right)| left == right);
            if path.is_empty() || overlaps(&node_key_path) || overlaps(&replacement_path) {
                return Err(invalid_structure(
                    "expected digest binding must be a nonempty path disjoint from the key and replacement bindings",
                ));
            }
        }
        let mut runtime_nodes = 0;
        let runtime_expression = EchoOperationResultExpressionV1::from_runtime_value(
            take_field(&mut fields, "runtime_expression")?,
            &mut runtime_nodes,
        )?;
        let (operation_coordinate, output_type, max_output_bytes, authored_expression) =
            validate_edict_result_projection(&artifact_bytes, artifact_identity)?;
        if !same_projection_shape(&authored_expression, &runtime_expression, &node_key_path) {
            return Err(invalid_structure(
                "runtime result plan does not preserve the authored projection shape",
            ));
        }
        Ok(Self {
            artifact_bytes,
            artifact_identity,
            operation_coordinate,
            output_type,
            max_output_bytes,
            application_input_node_key_path: node_key_path,
            application_input_replacement_path: replacement_path,
            application_input_key_bound,
            application_input_expected_value_digest_path: expected_digest_path,
            runtime_expression,
        })
    }

    fn to_value(&self) -> CanonicalValueV1 {
        let mut fields = vec![
            (
                "application_input_node_key_path",
                projection_path_value(&self.application_input_node_key_path),
            ),
            (
                "application_input_replacement_path",
                projection_path_value(&self.application_input_replacement_path),
            ),
            (
                "artifact_bytes",
                CanonicalValueV1::Bytes(self.artifact_bytes.clone()),
            ),
            ("artifact_identity", hash_value(self.artifact_identity)),
            ("runtime_expression", self.runtime_expression.to_value()),
        ];
        if let Some(path) = &self.application_input_expected_value_digest_path {
            fields.push((
                "application_input_expected_value_digest_path",
                projection_path_value(path),
            ));
        }
        if let Some(bound) = &self.application_input_key_bound {
            fields.push(("application_input_key_bound", bound.to_value()));
        }
        CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        )
    }

    /// Returns the exact compiler-owned projection identity.
    #[must_use]
    pub const fn artifact_identity(&self) -> Hash {
        self.artifact_identity
    }

    /// Returns the application result type coordinate carried by the projection.
    #[must_use]
    pub fn output_type(&self) -> &str {
        &self.output_type
    }

    fn validate_application_input_binding(
        &self,
        canonical_application_input_bytes: &[u8],
        node: NodeKey,
        replacement_bytes: &[u8],
        kind: EchoOperationInvocationKind,
    ) -> Result<(), EchoOperationArtifactErrorV1> {
        let application_input =
            decode_canonical_cbor_v1(canonical_application_input_bytes).map_err(canonical_error)?;
        if encode_canonical_cbor_v1(&application_input).map_err(canonical_error)?
            != canonical_application_input_bytes
        {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::NonCanonical,
                "application input did not reproduce the exact invocation bytes",
            ));
        }
        let CanonicalValueV1::Text(node_key) =
            value_at_projection_path(&application_input, &self.application_input_node_key_path)?
        else {
            return Err(invalid_structure(
                "application input node-key binding must resolve to text",
            ));
        };
        if let Some(bound) = &self.application_input_key_bound {
            bound.validate(node_key)?;
        }
        let derived_node_id: Hash = Sha256::digest(node_key.as_bytes()).into();
        if derived_node_id != node.local_id.0 {
            return Err(invalid_structure(
                "application input node-key binding disagrees with the invocation node",
            ));
        }
        let CanonicalValueV1::Text(replacement) =
            value_at_projection_path(&application_input, &self.application_input_replacement_path)?
        else {
            return Err(invalid_structure(
                "application input replacement binding must resolve to text",
            ));
        };
        if replacement.as_bytes() != replacement_bytes {
            return Err(invalid_structure(
                "application input replacement binding disagrees with invocation bytes",
            ));
        }
        self.validate_expected_digest_binding(&application_input, kind)
    }

    fn validate_expected_digest_binding(
        &self,
        application_input: &CanonicalValueV1,
        kind: EchoOperationInvocationKind,
    ) -> Result<(), EchoOperationArtifactErrorV1> {
        match (&self.application_input_expected_value_digest_path, kind) {
            (None, EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent) => Ok(()),
            (
                Some(path),
                EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
                    expected_value_digest,
                },
            ) => {
                if value_at_projection_path(application_input, path)?
                    != &hash_value(expected_value_digest)
                {
                    return Err(invalid_structure(
                        "application input expected digest differs from invocation precondition",
                    ));
                }
                Ok(())
            }
            _ => Err(invalid_structure(
                "expected digest binding does not match invocation program",
            )),
        }
    }

    /// Evaluates the projection on the invocation's application input. A
    /// refusal names its cause (C007 Table 39, P1 to P8).
    fn evaluate(
        &self,
        canonical_application_input_bytes: &[u8],
    ) -> Result<EchoOperationApplicationResultV1, admitted_evaluator::ProjectionCause> {
        use admitted_evaluator::ProjectionCause as Cause;
        let application_input = decode_canonical_cbor_v1(canonical_application_input_bytes)
            .map_err(|_| Cause::InputNotCanonical)?;
        if encode_canonical_cbor_v1(&application_input).map_err(|_| Cause::InputNotCanonical)?
            != canonical_application_input_bytes
        {
            return Err(Cause::InputNotCanonical);
        }
        let max_output_bytes =
            usize::try_from(self.max_output_bytes).map_err(|_| Cause::BoundUnrepresentable)?;
        self.runtime_expression
            .encoded_len_with_limit(&application_input, max_output_bytes)
            .map_err(|_| Cause::OutputRefused)?;
        let result = self
            .runtime_expression
            .evaluate(&application_input)
            .map_err(|_| Cause::ExpressionFailed)?;
        let canonical_result_bytes =
            encode_canonical_cbor_v1(&result).map_err(|_| Cause::ResultNotCanonical)?;
        let result_len = u64::try_from(canonical_result_bytes.len())
            .map_err(|_| Cause::LengthUnrepresentable)?;
        if result_len > self.max_output_bytes {
            return Err(Cause::ResultExceedsBound);
        }
        EchoOperationApplicationResultV1::new(
            self.artifact_identity,
            self.output_type.clone(),
            canonical_result_bytes,
        )
        .map_err(|_| Cause::ResultInvalid)
    }
}

/// Exact canonical typed application result produced during private evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationApplicationResultV1 {
    projection_identity: Hash,
    output_type: String,
    canonical_bytes: Vec<u8>,
    identity: Hash,
}

impl EchoOperationApplicationResultV1 {
    fn new(
        projection_identity: Hash,
        output_type: String,
        canonical_bytes: Vec<u8>,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        validate_projection_text(&output_type)?;
        let value = decode_canonical_cbor_v1(&canonical_bytes).map_err(canonical_error)?;
        if encode_canonical_cbor_v1(&value).map_err(canonical_error)? != canonical_bytes {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::NonCanonical,
                "application result did not reproduce the exact canonical bytes",
            ));
        }
        let identity =
            application_result_identity(projection_identity, &output_type, &canonical_bytes);
        Ok(Self {
            projection_identity,
            output_type,
            canonical_bytes,
            identity,
        })
    }

    fn from_value(value: CanonicalValueV1) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(
            value,
            &[
                "canonical_bytes",
                "identity",
                "output_type",
                "projection_identity",
                "schema",
            ],
        )?;
        require_text(&mut fields, "schema", APPLICATION_RESULT_SCHEMA)?;
        let projection_identity = take_hash(&mut fields, "projection_identity")?;
        let output_type = take_text(&mut fields, "output_type")?;
        let canonical_bytes = take_bytes(&mut fields, "canonical_bytes")?;
        let retained_identity = take_hash(&mut fields, "identity")?;
        let result = Self::new(projection_identity, output_type, canonical_bytes)?;
        if result.identity != retained_identity {
            return Err(invalid_structure(
                "application result identity disagrees with its exact evidence",
            ));
        }
        Ok(result)
    }

    fn to_value(&self) -> CanonicalValueV1 {
        map_value([
            (
                "canonical_bytes",
                CanonicalValueV1::Bytes(self.canonical_bytes.clone()),
            ),
            ("identity", hash_value(self.identity)),
            ("output_type", text_value(&self.output_type)),
            ("projection_identity", hash_value(self.projection_identity)),
            ("schema", text_value(APPLICATION_RESULT_SCHEMA)),
        ])
    }

    /// Returns the compiler-owned projection identity consumed by evaluation.
    #[must_use]
    pub const fn projection_identity(&self) -> Hash {
        self.projection_identity
    }

    /// Returns the Edict-authored result type coordinate.
    #[must_use]
    pub fn output_type(&self) -> &str {
        &self.output_type
    }

    /// Returns the exact canonical result bytes.
    #[must_use]
    pub fn canonical_bytes(&self) -> &[u8] {
        &self.canonical_bytes
    }

    /// Returns the domain-bound identity of the projection, type, and bytes.
    #[must_use]
    pub const fn identity(&self) -> Hash {
        self.identity
    }
}

fn application_result_identity(
    projection_identity: Hash,
    output_type: &str,
    canonical_bytes: &[u8],
) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(APPLICATION_RESULT_ID_DOMAIN);
    hasher.update(&projection_identity);
    hash_len_bytes(&mut hasher, output_type.as_bytes());
    hash_len_bytes(&mut hasher, canonical_bytes);
    hasher.finalize().into()
}

fn validate_edict_result_projection(
    bytes: &[u8],
    expected_identity: Hash,
) -> Result<(String, String, u64, EchoOperationResultExpressionShapeV1), EchoOperationArtifactErrorV1>
{
    if bytes.len() > MAX_RESULT_PROJECTION_ARTIFACT_BYTES {
        return Err(invalid_structure(
            "result projection exceeds the canonical byte bound",
        ));
    }
    let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
    let actual_identity = digest_canonical_value_bytes_v1(RESULT_PROJECTION_DOMAIN, &value)
        .map_err(canonical_error)?;
    if actual_identity != expected_identity {
        return Err(invalid_structure(
            "result projection bytes disagree with their identity",
        ));
    }
    let mut fields = exact_text_map(
        value,
        &[
            "expression",
            "maxOutputBytes",
            "operationCoordinate",
            "outputType",
            "schema",
        ],
    )?;
    require_text(&mut fields, "schema", RESULT_PROJECTION_SCHEMA)?;
    let operation_coordinate = take_text(&mut fields, "operationCoordinate")?;
    let output_type = take_text(&mut fields, "outputType")?;
    validate_projection_text(&operation_coordinate)?;
    validate_projection_text(&output_type)?;
    let max_output_bytes = take_u64(&mut fields, "maxOutputBytes")?;
    if max_output_bytes == 0 {
        return Err(invalid_structure(
            "result projection output bound must be positive",
        ));
    }
    if max_output_bytes > MAX_APPLICATION_RESULT_BYTES {
        return Err(invalid_structure(
            "result projection output bound exceeds the runtime byte ceiling",
        ));
    }
    let mut nodes = 0;
    let expression =
        parse_edict_result_projection_shape(take_field(&mut fields, "expression")?, &mut nodes)?;
    if encode_canonical_cbor_v1(&decode_canonical_cbor_v1(bytes).map_err(canonical_error)?)
        .map_err(canonical_error)?
        != bytes
    {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::NonCanonical,
            "result projection did not reproduce the exact admitted bytes",
        ));
    }
    Ok((
        operation_coordinate,
        output_type,
        max_output_bytes,
        expression,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum EchoOperationResultExpressionShapeV1 {
    Record(BTreeMap<String, Self>),
    ApplicationInput(Vec<String>),
    CapabilityResult(Vec<String>),
}

fn parse_edict_result_projection_shape(
    value: CanonicalValueV1,
    nodes: &mut usize,
) -> Result<EchoOperationResultExpressionShapeV1, EchoOperationArtifactErrorV1> {
    *nodes = nodes
        .checked_add(1)
        .ok_or_else(|| invalid_structure("result projection node count overflowed"))?;
    if *nodes > MAX_RESULT_PROJECTION_NODES {
        return Err(invalid_structure(
            "result projection exceeds the expression-node bound",
        ));
    }
    let mut fields = text_map(value)?;
    match take_text(&mut fields, "kind")?.as_str() {
        "record" => {
            require_field_names(&fields, &["fields"])?;
            let values = text_map(take_field(&mut fields, "fields")?)?;
            let mut result = BTreeMap::new();
            for (name, expression) in values {
                validate_projection_text(&name)?;
                result.insert(
                    name,
                    parse_edict_result_projection_shape(expression, nodes)?,
                );
            }
            Ok(EchoOperationResultExpressionShapeV1::Record(result))
        }
        "source" => {
            require_field_names(&fields, &["path", "source"])?;
            let mut source = text_map(take_field(&mut fields, "source")?)?;
            let source_kind = take_text(&mut source, "kind")?;
            let path = take_projection_path(&mut fields, "path")?;
            match source_kind.as_str() {
                "applicationInput" => {
                    require_field_names(&source, &[])?;
                    Ok(EchoOperationResultExpressionShapeV1::ApplicationInput(path))
                }
                "capabilityResult" => {
                    require_field_names(&source, &["stepId"])?;
                    validate_projection_text(&take_text(&mut source, "stepId")?)?;
                    Ok(EchoOperationResultExpressionShapeV1::CapabilityResult(path))
                }
                _ => Err(invalid_structure(
                    "result projection contains an unsupported source",
                )),
            }
        }
        _ => Err(invalid_structure(
            "result projection contains an unsupported expression",
        )),
    }
}

fn same_projection_shape(
    authored: &EchoOperationResultExpressionShapeV1,
    runtime: &EchoOperationResultExpressionV1,
    capability_result_path: &[String],
) -> bool {
    match (authored, runtime) {
        (
            EchoOperationResultExpressionShapeV1::Record(authored),
            EchoOperationResultExpressionV1::Record(runtime),
        ) => {
            authored.len() == runtime.len()
                && authored.iter().all(|(name, authored)| {
                    runtime.get(name).is_some_and(|runtime| {
                        same_projection_shape(authored, runtime, capability_result_path)
                    })
                })
        }
        (
            EchoOperationResultExpressionShapeV1::ApplicationInput(authored_path),
            EchoOperationResultExpressionV1::ApplicationInputPath(runtime_path),
        ) => authored_path == runtime_path,
        (
            EchoOperationResultExpressionShapeV1::CapabilityResult(authored_path),
            EchoOperationResultExpressionV1::ApplicationInputPath(runtime_path),
        ) => authored_path == capability_result_path && runtime_path == capability_result_path,
        _ => false,
    }
}

fn take_projection_path(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<Vec<String>, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Array(values) = take_field(fields, name)? else {
        return Err(invalid_structure(format!("field {name} must be an array")));
    };
    if values.len() > MAX_RESULT_PROJECTION_PATH_SEGMENTS {
        return Err(invalid_structure(
            "result projection path exceeds the segment bound",
        ));
    }
    values
        .into_iter()
        .map(|value| {
            let CanonicalValueV1::Text(value) = value else {
                return Err(invalid_structure(
                    "result projection path segment must be text",
                ));
            };
            validate_projection_text(&value)?;
            Ok(value)
        })
        .collect()
}

fn projection_path_value(path: &[String]) -> CanonicalValueV1 {
    CanonicalValueV1::Array(path.iter().map(|segment| text_value(segment)).collect())
}

fn validate_projection_text(value: &str) -> Result<(), EchoOperationArtifactErrorV1> {
    if value.is_empty() || value.len() > MAX_RESULT_PROJECTION_TEXT_BYTES {
        return Err(invalid_structure(
            "result projection text is empty or exceeds its byte bound",
        ));
    }
    Ok(())
}

fn value_at_projection_path<'a>(
    root: &'a CanonicalValueV1,
    path: &[String],
) -> Result<&'a CanonicalValueV1, EchoOperationArtifactErrorV1> {
    let mut current = root;
    for segment in path {
        let CanonicalValueV1::Map(entries) = current else {
            return Err(invalid_structure(
                "result projection path traverses a non-record value",
            ));
        };
        current = entries
            .iter()
            .find_map(|(key, value)| {
                (key == &CanonicalValueV1::Text(segment.clone())).then_some(value)
            })
            .ok_or_else(|| invalid_structure("result projection path is absent"))?;
    }
    Ok(current)
}

fn text_map(
    value: CanonicalValueV1,
) -> Result<BTreeMap<String, CanonicalValueV1>, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Map(entries) = value else {
        return Err(invalid_structure("result projection node must be a map"));
    };
    let mut fields = BTreeMap::new();
    for (key, value) in entries {
        let CanonicalValueV1::Text(key) = key else {
            return Err(invalid_structure("result projection map key must be text"));
        };
        if fields.insert(key, value).is_some() {
            return Err(invalid_structure("result projection repeats a map field"));
        }
    }
    Ok(fields)
}

fn require_field_names(
    fields: &BTreeMap<String, CanonicalValueV1>,
    expected: &[&str],
) -> Result<(), EchoOperationArtifactErrorV1> {
    let actual = fields.keys().map(String::as_str).collect::<Vec<_>>();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    if actual != expected {
        return Err(invalid_structure(
            "result projection has an unexpected field set",
        ));
    }
    Ok(())
}

/// Exact executable-operation publication material and provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutableOperationPackage {
    operation_coordinate: String,
    /// Present for fixed-profile programs and absent for authored effect
    /// programs, whose embedded exports declare every obstruction.
    obstruction_coordinate: Option<String>,
    semantic_closure: EchoOperationSemanticClosure,
    target_profile_identity: Hash,
    interpreter_profile_identity: Hash,
    intrinsic_profile_identity: Hash,
    authority_profile_identity: Hash,
    application_basis_schema_identity: Hash,
    input_schema_identity: Hash,
    result_schema_identity: Hash,
    obstruction_schema_identity: Hash,
    result_interpretation_identity: Hash,
    obstruction_interpretation_identity: Hash,
    evaluation_basis_schema_identity: Hash,
    footprint_contract_identity: Hash,
    budget_ceiling: EchoOperationBudgetV1,
    program: EchoOperationProgram,
    application_result_projection: Option<EchoOperationApplicationResultProjectionV1>,
}

impl ExecutableOperationPackage {
    /// Prepares exact pinned current publication bytes, without admission authority.
    ///
    /// This data-only compiler/verifier check is available without trusted-host
    /// features. It checks the current package and embedded program contract;
    /// it does not authenticate source-to-Core compilation, select an authorized
    /// release pin, install a package, or grant invocation rights.
    /// # Errors
    /// Refuses a different pin or an unsupported canonical publication contract.
    pub fn prepare(
        bytes: &[u8],
        expected: Hash,
    ) -> Result<Self, crate::edict_effects::EffectPackageError> {
        use crate::edict_effects::EffectPackageError;
        if echo_operation_package_id_v1(bytes).as_hash() != expected {
            return Err(EffectPackageError::IdentityMismatch);
        }
        Self::from_canonical_bytes(bytes).map_err(|_| EffectPackageError::InvalidPackage)
    }

    /// Creates publication material for the supported bounded operation profile.
    #[must_use]
    pub fn new(
        operation_coordinate: impl Into<String>,
        obstruction_coordinate: impl Into<String>,
        semantic_closure: EchoOperationSemanticClosure,
        target_profile_identity: Hash,
        authority_profile_identity: Hash,
        budget_ceiling: EchoOperationBudgetV1,
        program: EchoOperationProgram,
    ) -> Self {
        let input_schema_identity = profile_digest(program.input_schema());
        let result_schema_identity = profile_digest(program.result_schema());
        let obstruction_schema_identity = profile_digest(program.obstruction_schema());
        let result_interpretation_identity = profile_digest(program.result_interpretation());
        let obstruction_interpretation_identity =
            profile_digest(program.obstruction_interpretation());
        let application_basis_schema_identity = profile_digest(program.application_basis_schema());
        Self {
            operation_coordinate: operation_coordinate.into(),
            obstruction_coordinate: Some(obstruction_coordinate.into()),
            semantic_closure,
            target_profile_identity,
            interpreter_profile_identity: profile_digest(program.interpreter_profile()),
            intrinsic_profile_identity: profile_digest(program.intrinsic_profile()),
            authority_profile_identity,
            input_schema_identity,
            result_schema_identity,
            obstruction_schema_identity,
            result_interpretation_identity,
            obstruction_interpretation_identity,
            application_basis_schema_identity,
            evaluation_basis_schema_identity: profile_digest(BASIS_SCHEMA),
            footprint_contract_identity: program.footprint_contract_identity(),
            budget_ceiling,
            program,
            application_result_projection: None,
        }
    }

    /// Adds one compiler-owned application-result projection and checked target plan.
    ///
    /// # Errors
    ///
    /// Returns a structured artifact failure when either canonical artifact,
    /// its identity, the bounded input paths, or the runtime expression is
    /// malformed or mutually inconsistent.
    #[allow(clippy::too_many_arguments)]
    pub fn with_application_result_projection(
        self,
        artifact_bytes: Vec<u8>,
        artifact_identity: Hash,
        application_input_node_key_path: Vec<String>,
        application_input_replacement_path: Vec<String>,
        canonical_runtime_expression_bytes: &[u8],
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        self.with_projection_bindings(
            artifact_bytes,
            artifact_identity,
            application_input_node_key_path,
            application_input_replacement_path,
            None,
            canonical_runtime_expression_bytes,
        )
    }

    /// Adds one compiler-owned application-result projection whose application
    /// input also carries the compare-and-set expected value digest.
    ///
    /// # Errors
    ///
    /// Returns a structured artifact failure when either canonical artifact,
    /// its identity, the bounded input paths, or the runtime expression is
    /// malformed or mutually inconsistent.
    #[allow(clippy::too_many_arguments)]
    pub fn with_compare_and_set_application_result_projection(
        self,
        artifact_bytes: Vec<u8>,
        artifact_identity: Hash,
        application_input_node_key_path: Vec<String>,
        application_input_replacement_path: Vec<String>,
        application_input_expected_value_digest_path: Vec<String>,
        canonical_runtime_expression_bytes: &[u8],
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        self.with_projection_bindings(
            artifact_bytes,
            artifact_identity,
            application_input_node_key_path,
            application_input_replacement_path,
            Some(application_input_expected_value_digest_path),
            canonical_runtime_expression_bytes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_projection_bindings(
        mut self,
        artifact_bytes: Vec<u8>,
        artifact_identity: Hash,
        application_input_node_key_path: Vec<String>,
        application_input_replacement_path: Vec<String>,
        application_input_expected_value_digest_path: Option<Vec<String>>,
        canonical_runtime_expression_bytes: &[u8],
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let runtime_expression = decode_canonical_cbor_v1(canonical_runtime_expression_bytes)
            .map_err(canonical_error)?;
        let mut fields = vec![
            (
                text_value("application_input_node_key_path"),
                projection_path_value(&application_input_node_key_path),
            ),
            (
                text_value("application_input_replacement_path"),
                projection_path_value(&application_input_replacement_path),
            ),
            (
                text_value("artifact_bytes"),
                CanonicalValueV1::Bytes(artifact_bytes),
            ),
            (
                text_value("artifact_identity"),
                hash_value(artifact_identity),
            ),
            (text_value("runtime_expression"), runtime_expression),
        ];
        if let Some(path) = &application_input_expected_value_digest_path {
            fields.push((
                text_value("application_input_expected_value_digest_path"),
                projection_path_value(path),
            ));
        }
        let projection =
            EchoOperationApplicationResultProjectionV1::from_value(CanonicalValueV1::Map(fields))?;
        if projection.operation_coordinate != self.operation_coordinate {
            return Err(invalid_structure(
                "result projection operation differs from the package operation",
            ));
        }
        self.application_result_projection = Some(projection);
        Ok(self)
    }

    /// Returns the public operation coordinate.
    #[must_use]
    pub fn operation_coordinate(&self) -> &str {
        &self.operation_coordinate
    }

    /// Returns the application-authored obstruction coordinate of a
    /// fixed-profile package. An authored effect package has none: its
    /// embedded exports declare every obstruction its program can return.
    #[must_use]
    pub fn obstruction_coordinate(&self) -> Option<&str> {
        self.obstruction_coordinate.as_deref()
    }

    /// Returns the Edict semantic identity bound by this package.
    #[must_use]
    pub const fn semantic_identity(&self) -> Hash {
        self.semantic_closure.canonical_meaning_identity
    }

    /// Returns the application-owned lawpack identity bound by this package.
    #[must_use]
    pub const fn lawpack_identity(&self) -> Option<Hash> {
        self.semantic_closure.lawpack_identity
    }

    /// Returns the Echo target-profile identity bound by this package.
    #[must_use]
    pub const fn target_profile_identity(&self) -> Hash {
        self.target_profile_identity
    }

    /// Returns the required authority-profile identity.
    #[must_use]
    pub const fn authority_profile_identity(&self) -> Hash {
        self.authority_profile_identity
    }

    /// Returns the interpreter profile identity bound by this package.
    #[must_use]
    pub const fn interpreter_profile_identity(&self) -> Hash {
        self.interpreter_profile_identity
    }

    /// Returns the intrinsic profile identity bound by this package.
    #[must_use]
    pub const fn intrinsic_profile_identity(&self) -> Hash {
        self.intrinsic_profile_identity
    }

    /// Returns the footprint contract identity bound by this package.
    #[must_use]
    pub const fn footprint_contract_identity(&self) -> Hash {
        self.footprint_contract_identity
    }

    /// Returns the input schema identity bound by this package.
    #[must_use]
    pub const fn input_schema_identity(&self) -> Hash {
        self.input_schema_identity
    }

    /// Returns the result schema identity bound by this package.
    #[must_use]
    pub const fn result_schema_identity(&self) -> Hash {
        self.result_schema_identity
    }

    /// Returns the obstruction schema identity bound by this package.
    #[must_use]
    pub const fn obstruction_schema_identity(&self) -> Hash {
        self.obstruction_schema_identity
    }

    /// Returns the result interpretation identity bound by this package.
    #[must_use]
    pub const fn result_interpretation_identity(&self) -> Hash {
        self.result_interpretation_identity
    }

    /// Returns the obstruction interpretation identity bound by this package.
    #[must_use]
    pub const fn obstruction_interpretation_identity(&self) -> Hash {
        self.obstruction_interpretation_identity
    }

    /// Returns the application basis schema identity bound by this package.
    #[must_use]
    pub const fn application_basis_schema_identity(&self) -> Hash {
        self.application_basis_schema_identity
    }

    /// Returns the evaluation basis schema identity bound by this package.
    #[must_use]
    pub const fn evaluation_basis_schema_identity(&self) -> Hash {
        self.evaluation_basis_schema_identity
    }

    /// Returns the package budget ceiling.
    #[must_use]
    pub const fn budget_ceiling(&self) -> EchoOperationBudgetV1 {
        self.budget_ceiling
    }

    /// Returns the executable program.
    #[must_use]
    pub const fn program(&self) -> &EchoOperationProgram {
        &self.program
    }

    /// Returns the compiler-owned application-result projection when present.
    #[must_use]
    pub const fn application_result_projection(
        &self,
    ) -> Option<&EchoOperationApplicationResultProjectionV1> {
        self.application_result_projection.as_ref()
    }

    /// Encodes exact package bytes using Edict's canonical CBOR profile.
    /// A bounded-read package is returned as the exact bytes it was decoded
    /// from: Echo installs the compiler's package unchanged.
    pub fn to_canonical_bytes(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        if let EchoOperationProgram::BoundedRead(program) = &self.program {
            bounded_read::check_publishable(self, program)?;
            return Ok(program.package_bytes().to_vec());
        }
        if self.operation_coordinate.is_empty() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::EmptyOperationCoordinate,
                "operation coordinate must not be empty",
            ));
        }
        self.validate_obstruction_header()?;
        if !self.budget_ceiling.is_nonzero() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::InvalidBudget,
                "package step budget must be nonzero",
            ));
        }
        if !self
            .program
            .minimum_budget()
            .fits_within(self.budget_ceiling)
        {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::InvalidBudget,
                "package budget cannot complete the program's smallest lawful evaluation",
            ));
        }
        self.semantic_closure.validate()?;
        let program_bytes = self.program.to_canonical_bytes()?;
        let mut fields = vec![
            (
                "application_basis_schema_identity",
                hash_value(self.application_basis_schema_identity),
            ),
            (
                "authority_profile_identity",
                hash_value(self.authority_profile_identity),
            ),
            ("budget_ceiling", self.budget_ceiling.to_value()),
            (
                "evaluation_basis_schema_identity",
                hash_value(self.evaluation_basis_schema_identity),
            ),
            (
                "footprint_contract_identity",
                hash_value(self.footprint_contract_identity),
            ),
            (
                "interpreter_profile_identity",
                hash_value(self.interpreter_profile_identity),
            ),
            (
                "input_schema_identity",
                hash_value(self.input_schema_identity),
            ),
            (
                "intrinsic_profile_identity",
                hash_value(self.intrinsic_profile_identity),
            ),
            (
                "obstruction_schema_identity",
                hash_value(self.obstruction_schema_identity),
            ),
            (
                "obstruction_interpretation_identity",
                hash_value(self.obstruction_interpretation_identity),
            ),
            (
                "operation_coordinate",
                text_value(&self.operation_coordinate),
            ),
            ("program", CanonicalValueV1::Bytes(program_bytes)),
            (
                "result_schema_identity",
                hash_value(self.result_schema_identity),
            ),
            (
                "result_interpretation_identity",
                hash_value(self.result_interpretation_identity),
            ),
            ("schema", text_value(PACKAGE_SCHEMA)),
            ("semantic_closure", self.semantic_closure.to_value()),
            (
                "target_profile_identity",
                hash_value(self.target_profile_identity),
            ),
        ];
        if let Some(obstruction) = &self.obstruction_coordinate {
            fields.push(("obstruction_coordinate", text_value(obstruction)));
        }
        if let Some(projection) = &self.application_result_projection {
            fields.push(("application_result_projection", projection.to_value()));
        }
        let value = CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        );
        encode_canonical_cbor_v1(&value).map_err(canonical_error)
    }

    fn from_canonical_bytes(bytes: &[u8]) -> Result<Self, EchoOperationArtifactErrorV1> {
        let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
        let has_key = |name: &str| match &value {
            CanonicalValueV1::Map(entries) => entries
                .iter()
                .any(|(key, _)| key == &CanonicalValueV1::Text(name.to_owned())),
            _ => false,
        };
        // The bounded-read arm is the one arm that names its kind in the
        // envelope; every other `package_kind` is refused there.
        if has_key("package_kind") {
            return bounded_read::decode_package(bytes, value);
        }
        let has_application_result_projection = has_key("application_result_projection");
        let has_obstruction_coordinate = has_key("obstruction_coordinate");
        let mut expected_fields = vec![
            "authority_profile_identity",
            "application_basis_schema_identity",
            "budget_ceiling",
            "evaluation_basis_schema_identity",
            "footprint_contract_identity",
            "interpreter_profile_identity",
            "input_schema_identity",
            "intrinsic_profile_identity",
            "obstruction_schema_identity",
            "obstruction_interpretation_identity",
            "operation_coordinate",
            "program",
            "result_schema_identity",
            "result_interpretation_identity",
            "schema",
            "semantic_closure",
            "target_profile_identity",
        ];
        if has_application_result_projection {
            expected_fields.push("application_result_projection");
        }
        if has_obstruction_coordinate {
            expected_fields.push("obstruction_coordinate");
        }
        let mut fields = exact_text_map(value, &expected_fields)?;
        require_text(&mut fields, "schema", PACKAGE_SCHEMA)?;
        let operation_coordinate = take_text(&mut fields, "operation_coordinate")?;
        if operation_coordinate.is_empty() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::EmptyOperationCoordinate,
                "operation coordinate must not be empty",
            ));
        }
        let obstruction_coordinate = if has_obstruction_coordinate {
            Some(take_text(&mut fields, "obstruction_coordinate")?)
        } else {
            None
        };
        let program_bytes = take_bytes(&mut fields, "program")?;
        let program = EchoOperationProgram::from_canonical_bytes(&program_bytes)?;
        let application_result_projection = if has_application_result_projection {
            Some(EchoOperationApplicationResultProjectionV1::from_value(
                take_field(&mut fields, "application_result_projection")?,
            )?)
        } else {
            None
        };
        let package = Self {
            operation_coordinate,
            obstruction_coordinate,
            semantic_closure: EchoOperationSemanticClosure::from_value(take_field(
                &mut fields,
                "semantic_closure",
            )?)?,
            target_profile_identity: take_hash(&mut fields, "target_profile_identity")?,
            interpreter_profile_identity: take_hash(&mut fields, "interpreter_profile_identity")?,
            intrinsic_profile_identity: take_hash(&mut fields, "intrinsic_profile_identity")?,
            authority_profile_identity: take_hash(&mut fields, "authority_profile_identity")?,
            input_schema_identity: take_hash(&mut fields, "input_schema_identity")?,
            result_schema_identity: take_hash(&mut fields, "result_schema_identity")?,
            obstruction_schema_identity: take_hash(&mut fields, "obstruction_schema_identity")?,
            result_interpretation_identity: take_hash(
                &mut fields,
                "result_interpretation_identity",
            )?,
            obstruction_interpretation_identity: take_hash(
                &mut fields,
                "obstruction_interpretation_identity",
            )?,
            application_basis_schema_identity: take_hash(
                &mut fields,
                "application_basis_schema_identity",
            )?,
            evaluation_basis_schema_identity: take_hash(
                &mut fields,
                "evaluation_basis_schema_identity",
            )?,
            footprint_contract_identity: take_hash(&mut fields, "footprint_contract_identity")?,
            budget_ceiling: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "budget_ceiling",
            )?)?,
            program,
            application_result_projection,
        };
        package.self_validate_supported_profile()?;
        if package.to_canonical_bytes()? != bytes {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::NonCanonical,
                "package did not reproduce the exact admitted bytes",
            ));
        }
        Ok(package)
    }

    /// A fixed-profile package names one nonempty obstruction coordinate; an
    /// authored effect package names none.
    fn validate_obstruction_header(&self) -> Result<(), EchoOperationArtifactErrorV1> {
        let effect = matches!(&self.program, EchoOperationProgram::EdictEffect(_));
        match (&self.obstruction_coordinate, effect) {
            (Some(coordinate), false) if !coordinate.is_empty() => Ok(()),
            (None, true) => Ok(()),
            (Some(_), false) => Err(artifact_error(
                EchoOperationArtifactErrorKindV1::EmptyObstructionCoordinate,
                "obstruction coordinate must not be empty",
            )),
            (None, false) => Err(invalid_structure(
                "a fixed-profile package requires its obstruction coordinate",
            )),
            (Some(_), true) => Err(invalid_structure(
                "an authored effect package declares its obstructions in its exports",
            )),
        }
    }

    fn self_validate_supported_profile(&self) -> Result<(), EchoOperationArtifactErrorV1> {
        self.validate_obstruction_header()?;
        if !self.budget_ceiling.is_nonzero() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::InvalidBudget,
                "package step budget must be nonzero",
            ));
        }
        self.semantic_closure.validate()?;
        let requires_lawpack = !matches!(&self.program, EchoOperationProgram::EdictEffect(_));
        if requires_lawpack != self.semantic_closure.lawpack_identity.is_some() {
            return Err(invalid_structure(
                "lawpack binding does not match the program kind",
            ));
        }
        if let Some(effect) = self.program.as_effect_program() {
            effect
                .validate_compiled_binding(
                    &self.operation_coordinate,
                    self.semantic_closure.core_identity,
                    self.semantic_closure.application_schema_identity,
                )
                .map_err(program_refusal)?;

            if self.semantic_closure.target_ir_identity != effect.target_ir_identity()
                || self.application_result_projection.is_some()
            {
                return Err(invalid_structure(
                    "effect closure, program and projection disagree",
                ));
            }
        }
        let expected = [
            (
                "input schema",
                self.input_schema_identity,
                profile_digest(self.program.input_schema()),
            ),
            (
                "result schema",
                self.result_schema_identity,
                profile_digest(self.program.result_schema()),
            ),
            (
                "obstruction schema",
                self.obstruction_schema_identity,
                profile_digest(self.program.obstruction_schema()),
            ),
            (
                "result interpretation",
                self.result_interpretation_identity,
                profile_digest(self.program.result_interpretation()),
            ),
            (
                "obstruction interpretation",
                self.obstruction_interpretation_identity,
                profile_digest(self.program.obstruction_interpretation()),
            ),
            (
                "application basis schema",
                self.application_basis_schema_identity,
                profile_digest(self.program.application_basis_schema()),
            ),
            (
                "evaluation basis schema",
                self.evaluation_basis_schema_identity,
                profile_digest(BASIS_SCHEMA),
            ),
            (
                "footprint contract",
                self.footprint_contract_identity,
                self.program.footprint_contract_identity(),
            ),
        ];
        if let Some((label, _, _)) = expected
            .iter()
            .find(|(_, actual, required)| actual != required)
        {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::UnsupportedSchema,
                format!("unsupported {label} identity"),
            ));
        }
        if self.target_profile_identity != profile_digest(self.program.target_profile()) {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile,
                "unsupported Echo target profile identity",
            ));
        }
        if self.interpreter_profile_identity != profile_digest(self.program.interpreter_profile())
            || self.intrinsic_profile_identity != profile_digest(self.program.intrinsic_profile())
        {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::UnsupportedTargetProfile,
                "unsupported interpreter or intrinsic profile identity",
            ));
        }
        if let Some(projection) = &self.application_result_projection {
            let requires_digest = matches!(
                self.program,
                EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet { .. }
            );
            if projection
                .application_input_expected_value_digest_path
                .is_some()
                != requires_digest
            {
                return Err(invalid_structure(
                    "expected digest binding does not match the package program",
                ));
            }
        }
        if self
            .application_result_projection
            .as_ref()
            .is_some_and(|projection| projection.operation_coordinate != self.operation_coordinate)
        {
            return Err(invalid_structure(
                "result projection operation differs from the package operation",
            ));
        }
        Ok(())
    }
}

/// Stable package decode/self-validation failure categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationArtifactErrorKindV1 {
    /// Canonical bytes were malformed or outside the accepted value model.
    MalformedCanonicalBytes,
    /// The decoded value did not have the exact supported structure.
    InvalidStructure,
    /// Exact canonical bytes were not supplied.
    NonCanonical,
    /// The public operation coordinate was empty.
    EmptyOperationCoordinate,
    /// The application-authored obstruction coordinate was empty.
    EmptyObstructionCoordinate,
    /// The target profile is not implemented by this Echo runtime.
    UnsupportedTargetProfile,
    /// A schema or footprint profile is not implemented by this runtime.
    UnsupportedSchema,
    /// The program kind or its values are unsupported.
    UnsupportedProgram,
    /// The budget is malformed or cannot execute any step.
    InvalidBudget,
    /// A bounded-read bound field names a tariff this runtime does not
    /// support (ruling C015 rule 4 step 5; C008 Table 56).
    UnsupportedTariff {
        /// The field that names it.
        field: EchoOperationSemanticBoundFieldV1,
    },
    /// The bounded read has no bound `U`: its program is outside the bound's
    /// domain, or the calculation failed (C015 rule 4 steps 6 and 8; C005).
    SemanticBoundUnavailable {
        /// Why.
        reason: EchoOperationSemanticBoundUnavailableV1,
    },
    /// A carried bound differs from Echo's own result (C015 rule 4 step 9;
    /// C008 Table 51).
    SemanticBoundMismatch {
        /// The field that differs.
        field: EchoOperationSemanticBoundFieldV1,
    },
}

/// Which carried bound field a refusal names (ruling C008).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationSemanticBoundFieldV1 {
    /// `semanticBound` in the target IR intent embedded in `program`.
    Embedded,
    /// The package's top-level `semantic_bound`.
    Package,
}

/// C005's `SemanticBoundUnavailable` subreasons, as C008 and C015 use them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationSemanticBoundUnavailableV1 {
    /// A checked addition or multiplication left `u64`.
    Overflow,
    /// A charged event has no price under the tariff.
    MissingPrice,
    /// The program is outside the bound's domain (C008 D1 to D8).
    UnsupportedConstruct,
}

/// One structured artifact failure.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{kind:?}: {detail}")]
pub struct EchoOperationArtifactErrorV1 {
    kind: EchoOperationArtifactErrorKindV1,
    detail: String,
    reason: Option<crate::edict_effects::EffectProgramRefusal>,
}

impl EchoOperationArtifactErrorKindV1 {
    /// The stable machine-readable code of this category.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::MalformedCanonicalBytes => "artifact.malformed-canonical-bytes",
            Self::InvalidStructure => "artifact.invalid-structure",
            Self::NonCanonical => "artifact.non-canonical",
            Self::EmptyOperationCoordinate => "artifact.empty-operation-coordinate",
            Self::EmptyObstructionCoordinate => "artifact.empty-obstruction-coordinate",
            Self::UnsupportedTargetProfile => "artifact.unsupported-target-profile",
            Self::UnsupportedSchema => "artifact.unsupported-schema",
            Self::UnsupportedProgram => "artifact.unsupported-program",
            Self::InvalidBudget => "artifact.invalid-budget",
            Self::UnsupportedTariff {
                field: EchoOperationSemanticBoundFieldV1::Embedded,
            } => "artifact.unsupported-tariff.embedded",
            Self::UnsupportedTariff {
                field: EchoOperationSemanticBoundFieldV1::Package,
            } => "artifact.unsupported-tariff.package",
            Self::SemanticBoundUnavailable {
                reason: EchoOperationSemanticBoundUnavailableV1::Overflow,
            } => "artifact.semantic-bound-unavailable.overflow",
            Self::SemanticBoundUnavailable {
                reason: EchoOperationSemanticBoundUnavailableV1::MissingPrice,
            } => "artifact.semantic-bound-unavailable.missing-price",
            Self::SemanticBoundUnavailable {
                reason: EchoOperationSemanticBoundUnavailableV1::UnsupportedConstruct,
            } => "artifact.semantic-bound-unavailable.unsupported-construct",
            Self::SemanticBoundMismatch {
                field: EchoOperationSemanticBoundFieldV1::Embedded,
            } => "artifact.semantic-bound-mismatch.embedded",
            Self::SemanticBoundMismatch {
                field: EchoOperationSemanticBoundFieldV1::Package,
            } => "artifact.semantic-bound-mismatch.package",
        }
    }
}

impl EchoOperationArtifactErrorV1 {
    /// Returns the stable failure category.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationArtifactErrorKindV1 {
        self.kind
    }

    /// Returns the authored-effect program check that refused, when one did.
    #[must_use]
    pub const fn reason(&self) -> Option<crate::edict_effects::EffectProgramRefusal> {
        self.reason
    }

    /// Returns the stable reason code: the refusing authored-effect check's
    /// `effect-program.*` code, or else the category's `artifact.*` code.
    #[must_use]
    pub const fn reason_code(&self) -> &'static str {
        match self.reason {
            Some(reason) => reason.code(),
            None => self.kind.code(),
        }
    }

    /// Returns deterministic diagnostic detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// Independently pinned policy for the package-admission crossing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationAdmissionPolicy {
    expected_package_id: Hash,
    expected_operation_coordinate: String,
    expected_authority_profile_identity: Hash,
    maximum_budget: EchoOperationBudgetV1,
    bounded_read_host: Option<EchoOperationBoundedReadHostPolicyV1>,
    effect_host: Option<EchoOperationEffectHostPolicyV1>,
    maximum_effect_units: Option<u64>,
    sequence: Option<Arc<[effect_sequence::Stage; 4]>>,
}

impl EchoOperationAdmissionPolicy {
    /// Pins the exact package, public operation, authority profile, and budget ceiling.
    #[must_use]
    pub fn exact(
        expected_package_id: Hash,
        expected_operation_coordinate: impl Into<String>,
        expected_authority_profile_identity: Hash,
        maximum_budget: EchoOperationBudgetV1,
    ) -> Self {
        Self {
            expected_package_id,
            expected_operation_coordinate: expected_operation_coordinate.into(),
            expected_authority_profile_identity,
            maximum_budget,
            bounded_read_host: None,
            effect_host: None,
            maximum_effect_units: None,
            sequence: None,
        }
    }

    /// Adds the scalar effect maximum `B` (ruling C022 rule 2): installation
    /// refuses an effect package whose `effect_profile` bound `U` is above
    /// it, as `effect-program.bound-above-maximum`. Without it, installation
    /// checks no scalar maximum and the invocation's own budget is the only
    /// `U <= B` check.
    #[must_use]
    pub const fn with_maximum_effect_units(mut self, units: u64) -> Self {
        self.maximum_effect_units = Some(units);
        self
    }

    /// The scalar effect maximum `B`, if any (ruling C022 rule 2).
    #[must_use]
    pub const fn maximum_effect_units(&self) -> Option<u64> {
        self.maximum_effect_units
    }

    /// Adds the effect host policy (ruling C023): the range-edge cap, the
    /// absent-node type and the evaluation limits of an effect evaluation in
    /// a Tick. Without it, an installed effect is refused in the Tick.
    #[must_use]
    pub fn with_effect_host_policy(mut self, host: EchoOperationEffectHostPolicyV1) -> Self {
        self.effect_host = Some(host);
        self
    }

    /// The effect host policy, if any (ruling C023).
    #[must_use]
    pub const fn effect_host_policy(&self) -> Option<&EchoOperationEffectHostPolicyV1> {
        self.effect_host.as_ref()
    }

    /// Adds the host policy a bounded-read package is installed under: the
    /// target-profile identities the host supports and its five ceilings.
    /// Without it, a bounded-read package is refused as
    /// `UnsupportedTargetProfile`.
    #[must_use]
    pub fn with_bounded_read_host_policy(
        mut self,
        host: EchoOperationBoundedReadHostPolicyV1,
    ) -> Self {
        self.bounded_read_host = Some(host);
        self
    }

    /// Identity of the independently selected pins and resource ceiling.
    #[must_use]
    pub fn identity(&self) -> Hash {
        let mut hasher = Hasher::new();
        hasher.update(b"echo:operation-admission-policy:v1\0");
        hasher.update(&self.expected_package_id);
        hash_len_bytes(&mut hasher, self.expected_operation_coordinate.as_bytes());
        hasher.update(&self.expected_authority_profile_identity);
        hash_budget(&mut hasher, self.maximum_budget);
        // Absent host policy adds nothing, so a policy without it keeps its
        // identity; the fields before this point are fixed-width or
        // length-prefixed, so the suffix is unambiguous.
        if let Some(host) = &self.bounded_read_host {
            host.hash_into(&mut hasher);
        }
        // Domain-tagged, so it cannot be read as a bounded-read suffix.
        if let Some(host) = &self.effect_host {
            host.hash_into(&mut hasher);
        }
        // Domain-tagged and fixed-width, so it cannot be read as either host
        // suffix, and a policy without `B` keeps its identity.
        if let Some(stages) = &self.sequence {
            hasher.update(b"echo:effect-sequence:v1\0");
            for stage in stages.iter() {
                hasher.update(&stage.id);
            }
        }
        if let Some(units) = self.maximum_effect_units {
            hasher.update(b"echo:operation-admission-policy:maximum-effect-units:v1\0");
            hasher.update(&units.to_be_bytes());
        }
        hasher.finalize().into()
    }

    pub(crate) fn validate_contract(
        &self,
        operation_coordinate: &str,
        authority_profile_identity: Hash,
        budget: EchoOperationBudgetV1,
    ) -> Result<(), EchoOperationAdmissionError> {
        if operation_coordinate != self.expected_operation_coordinate {
            return Err(admission_error(
                EchoOperationAdmissionErrorKind::OperationCoordinateMismatch,
                "package operation coordinate differs from admission policy",
            ));
        }
        if authority_profile_identity != self.expected_authority_profile_identity {
            return Err(admission_error(
                EchoOperationAdmissionErrorKind::AuthorityProfileMismatch,
                "package authority profile differs from admission policy",
            ));
        }
        // The retained policy decoder refuses a zero-step maximum, so
        // admission refuses it too: an admitted installation must recover.
        // Every package budget other kinds declare has nonzero steps, so
        // they already met this refusal as `BudgetExceedsPolicy`.
        if !self.maximum_budget.is_nonzero() {
            return Err(admission_error(
                EchoOperationAdmissionErrorKind::BudgetExceedsPolicy,
                "admission policy maximum allows no step",
            ));
        }
        if !budget.fits_within(self.maximum_budget) {
            return Err(admission_error(
                EchoOperationAdmissionErrorKind::BudgetExceedsPolicy,
                "package budget ceiling exceeds admission policy",
            ));
        }
        Ok(())
    }

    /// C022 rule 2: an effect package whose `effect_profile` bound `U` is
    /// above `B` is refused. A policy without `B`, or a package without an
    /// effect profile, passes unchanged.
    fn validate_effect_maximum(
        &self,
        package: &ExecutableOperationPackage,
    ) -> Result<(), EchoOperationAdmissionError> {
        let Some(maximum) = self.maximum_effect_units else {
            return Ok(());
        };
        let Some(profile) = package
            .program
            .as_effect_program()
            .and_then(crate::edict_effects::EffectProgram::effect_profile)
        else {
            return Ok(());
        };
        let crate::edict_effects::EffectBoundV1::Constant { units } = profile.bound();
        if units <= maximum {
            return Ok(());
        }
        let artifact =
            program_refusal(crate::edict_effects::EffectProgramRefusal::BoundAboveMaximum);
        Err(EchoOperationAdmissionError {
            kind: EchoOperationAdmissionErrorKind::ArtifactInvalid,
            detail: format!(
                "effect_profile bound {units} is above the admission policy maximum {maximum}: {artifact}"
            ),
            artifact: Some(artifact),
        })
    }

    pub(crate) fn to_value(&self) -> CanonicalValueV1 {
        let mut fields = vec![
            (
                "expected_authority_profile_identity",
                hash_value(self.expected_authority_profile_identity),
            ),
            (
                "expected_operation_coordinate",
                text_value(&self.expected_operation_coordinate),
            ),
            ("expected_package_id", hash_value(self.expected_package_id)),
            ("maximum_budget", self.maximum_budget.to_value()),
        ];
        if let Some(host) = &self.bounded_read_host {
            fields.push(("bounded_read_host_policy", host.to_value()));
        }
        if let Some(host) = &self.effect_host {
            fields.push(("effect_host_policy", host.to_value()));
        }
        if let Some(stages) = &self.sequence {
            fields.push((
                "sequence",
                CanonicalValueV1::Array(
                    stages
                        .iter()
                        .map(|s| {
                            map_value([
                                ("pin", hash_value(s.id)),
                                ("package", CanonicalValueV1::Bytes(s.bytes.clone())),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
        if let Some(units) = self.maximum_effect_units {
            fields.push((
                "maximum_effect_units",
                CanonicalValueV1::Integer(i128::from(units)),
            ));
        }
        CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        )
    }

    pub(crate) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let present = text_map(value.clone())?;
        let has_host = present.contains_key("bounded_read_host_policy");
        let has_effect_host = present.contains_key("effect_host_policy");
        let mut names = vec![
            "expected_authority_profile_identity",
            "expected_operation_coordinate",
            "expected_package_id",
            "maximum_budget",
        ];
        if has_host {
            names.push("bounded_read_host_policy");
        }
        if has_effect_host {
            names.push("effect_host_policy");
        }
        let has_maximum = present.contains_key("maximum_effect_units");
        if has_maximum {
            names.push("maximum_effect_units");
        }
        if present.contains_key("sequence") {
            names.push("sequence");
        }
        let mut fields = exact_text_map(value, &names)?;
        let bounded_read_host = if has_host {
            Some(EchoOperationBoundedReadHostPolicyV1::from_value(
                take_field(&mut fields, "bounded_read_host_policy")?,
            )?)
        } else {
            None
        };
        let effect_host = if has_effect_host {
            Some(EchoOperationEffectHostPolicyV1::from_value(take_field(
                &mut fields,
                "effect_host_policy",
            )?)?)
        } else {
            None
        };
        let maximum_effect_units = if has_maximum {
            Some(take_u64(&mut fields, "maximum_effect_units")?)
        } else {
            None
        };
        let policy = Self {
            bounded_read_host,
            effect_host,
            maximum_effect_units,
            sequence: fields
                .remove("sequence")
                .map(effect_sequence::recover)
                .transpose()?,
            expected_package_id: take_hash(&mut fields, "expected_package_id")?,
            expected_operation_coordinate: take_text(&mut fields, "expected_operation_coordinate")?,
            expected_authority_profile_identity: take_hash(
                &mut fields,
                "expected_authority_profile_identity",
            )?,
            maximum_budget: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "maximum_budget",
            )?)?,
        };
        if policy.expected_operation_coordinate.is_empty() || !policy.maximum_budget.is_nonzero() {
            return Err(invalid_structure(
                "package-admission policy coordinate and budget must be nonempty",
            ));
        }
        Ok(policy)
    }
}

/// Stable package-admission refusal categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationAdmissionErrorKind {
    /// Exact package bytes were malformed or unsupported.
    ArtifactInvalid,
    /// Exact package bytes did not match the independently pinned package id.
    PackageIdentityMismatch,
    /// The public operation coordinate differed from policy.
    OperationCoordinateMismatch,
    /// The authority profile differed from policy.
    AuthorityProfileMismatch,
    /// The package budget exceeded policy.
    BudgetExceedsPolicy,
}

/// One structured package-admission refusal.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{kind:?}: {detail}")]
pub struct EchoOperationAdmissionError {
    kind: EchoOperationAdmissionErrorKind,
    detail: String,
    artifact: Option<EchoOperationArtifactErrorV1>,
}

impl EchoOperationAdmissionError {
    /// Returns the stable refusal category.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationAdmissionErrorKind {
        self.kind
    }

    /// Returns the artifact failure, when admission failed during decoding.
    #[must_use]
    pub const fn artifact(&self) -> Option<&EchoOperationArtifactErrorV1> {
        self.artifact.as_ref()
    }

    /// Returns the stable reason code naming the check that refused: the
    /// artifact's code when decoding refused, or else the policy check's
    /// `admission.*` code.
    #[must_use]
    pub const fn reason_code(&self) -> &'static str {
        if let Some(artifact) = &self.artifact {
            return artifact.reason_code();
        }
        match self.kind {
            EchoOperationAdmissionErrorKind::ArtifactInvalid => "admission.artifact-invalid",
            EchoOperationAdmissionErrorKind::PackageIdentityMismatch => {
                "admission.package-identity-mismatch"
            }
            EchoOperationAdmissionErrorKind::OperationCoordinateMismatch => {
                "admission.operation-coordinate-mismatch"
            }
            EchoOperationAdmissionErrorKind::AuthorityProfileMismatch => {
                "admission.authority-profile-mismatch"
            }
            EchoOperationAdmissionErrorKind::BudgetExceedsPolicy => {
                "admission.budget-exceeds-policy"
            }
        }
    }
}

/// Opaque evidence that Echo admitted exact package bytes under separate policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmittedExecutableOperationPackage {
    package: ExecutableOperationPackage,
    // Installation state: the program and budget ceiling the installed
    // operation keeps. For a bounded read these carry the host-lowered
    // ceilings; the package keeps exactly what its bytes declare.
    installed_program: EchoOperationProgram,
    installed_budget_ceiling: EchoOperationBudgetV1,
    canonical_package_bytes: Vec<u8>,
    package_id: EchoOperationPackageIdV1,
    program_id: EchoOperationProgramIdV1,
    admission_policy_id: Hash,
    admission_id: EchoOperationPackageAdmissionIdV1,
    admission_policy: EchoOperationAdmissionPolicy,
}

impl AdmittedExecutableOperationPackage {
    /// Exact publication admitted by the runtime owner.
    #[must_use]
    pub const fn package(&self) -> &ExecutableOperationPackage {
        &self.package
    }
    /// Exact canonical publication retained at admission.
    #[must_use]
    pub fn canonical_package_bytes(&self) -> &[u8] {
        &self.canonical_package_bytes
    }
    /// Identity of the exact current publication.
    #[must_use]
    pub const fn package_identity(&self) -> Hash {
        self.package_id.as_hash()
    }
    /// Identity of the exact current program.
    #[must_use]
    pub const fn program_identity(&self) -> Hash {
        self.program_id.as_hash()
    }
    /// The independently selected owner policy.
    #[must_use]
    pub const fn admission_policy(&self) -> &EchoOperationAdmissionPolicy {
        &self.admission_policy
    }
    /// Identity of that independent policy.
    #[must_use]
    pub const fn admission_policy_identity(&self) -> Hash {
        self.admission_policy_id
    }
    /// Evidence identity under the sole current admission recipe.
    #[must_use]
    pub const fn identity(&self) -> Hash {
        self.admission_id.as_hash()
    }
}

/// Installed executable meaning. Installation does not itself authorize an invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledEchoOperation {
    installed_operation_id: InstalledEchoOperationIdV1,
    package_id: EchoOperationPackageIdV1,
    package_admission_id: EchoOperationPackageAdmissionIdV1,
    // Shared, not copied, by every prepared Action (#903).
    operation_coordinate: std::sync::Arc<str>,
    semantic_identity: Hash,
    lawpack_identity: Option<Hash>,
    target_profile_identity: Hash,
    interpreter_profile_identity: Hash,
    intrinsic_profile_identity: Hash,
    authority_profile_identity: Hash,
    application_basis_schema_identity: Hash,
    budget_ceiling: EchoOperationBudgetV1,
    program_id: EchoOperationProgramIdV1,
    program: EchoOperationProgram,
    application_result_projection:
        Option<std::sync::Arc<EchoOperationApplicationResultProjectionV1>>,
    canonical_package_bytes: std::sync::Arc<[u8]>,
    admission_policy_id: Hash,
    admission_policy: std::sync::Arc<EchoOperationAdmissionPolicy>,
}

impl InstalledEchoOperation {
    /// Raw identity of the current installation evidence.
    #[must_use]
    pub const fn identity(&self) -> Hash {
        self.installed_operation_id.as_hash()
    }
    /// Raw identity of the exact current publication.
    #[must_use]
    pub const fn package_identity(&self) -> Hash {
        self.package_id.as_hash()
    }
    /// Raw identity of the exact current program.
    #[must_use]
    pub const fn program_identity(&self) -> Hash {
        self.program_id.as_hash()
    }
    /// Canonical retained evidence; this does not grant invocation authority.
    /// # Errors
    /// Refuses invalid canonical material.
    pub fn retained_bytes(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        retain_operation_installation(self)
    }
    /// Reconstructs retained evidence without inserting it into a registry.
    /// # Errors
    /// Refuses unsupported records, policy substitutions or inconsistent identities.
    pub fn from_retained_bytes(bytes: &[u8]) -> Result<Self, EchoOperationArtifactErrorV1> {
        recover_operation_installation(bytes)
    }
    /// Returns Echo's installed-operation identity.
    #[must_use]
    pub const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed_operation_id
    }

    /// Returns the public operation coordinate admitted by Echo.
    #[must_use]
    pub fn operation_coordinate(&self) -> &str {
        &self.operation_coordinate
    }

    /// Returns the exact package identity.
    #[must_use]
    pub const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.package_id
    }

    /// Returns the package-admission evidence identity consumed by installation.
    #[must_use]
    pub const fn package_admission_id(&self) -> EchoOperationPackageAdmissionIdV1 {
        self.package_admission_id
    }

    /// Returns the subordinate executable-program identity.
    #[must_use]
    pub const fn program_id(&self) -> EchoOperationProgramIdV1 {
        self.program_id
    }

    /// Returns the installed current program kind and metadata.
    #[must_use]
    pub const fn program(&self) -> &EchoOperationProgram {
        &self.program
    }

    /// Returns the compiler-owned application-result projection when installed.
    #[must_use]
    pub fn application_result_projection(
        &self,
    ) -> Option<&EchoOperationApplicationResultProjectionV1> {
        self.application_result_projection.as_deref()
    }

    /// Returns the installed budget ceiling the delegated-budget check sees.
    /// For a bounded read it is `{ steps, read_bytes, 0 }` from the effective
    /// (host-lowered) ceilings.
    #[must_use]
    pub const fn budget_ceiling(&self) -> EchoOperationBudgetV1 {
        self.budget_ceiling
    }

    /// Returns the semantic identity bound by the admitted package.
    #[must_use]
    pub const fn semantic_identity(&self) -> Hash {
        self.semantic_identity
    }

    /// Returns the lawpack identity bound by the admitted package.
    #[must_use]
    pub const fn lawpack_identity(&self) -> Option<Hash> {
        self.lawpack_identity
    }

    /// Returns the admission policy installed with the package. Every
    /// prepared Action shares it with the registry.
    #[must_use]
    pub fn admission_policy(&self) -> &EchoOperationAdmissionPolicy {
        &self.admission_policy
    }

    /// Returns the exact canonical package bytes retained at installation.
    #[must_use]
    pub fn canonical_package_bytes(&self) -> &[u8] {
        &self.canonical_package_bytes
    }
}

/// Stable installation refusal categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationInstallationErrorKindV1 {
    /// The package id is already installed with different exact evidence.
    PackageIdentityConflict,
    /// The public operation coordinate is already bound to another package.
    OperationCoordinateConflict,
}

/// One structured installation refusal.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{kind:?}: {detail}")]
pub struct EchoOperationInstallationErrorV1 {
    kind: EchoOperationInstallationErrorKindV1,
    detail: String,
}

impl EchoOperationInstallationErrorV1 {
    /// Returns the stable refusal category.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationInstallationErrorKindV1 {
        self.kind
    }
}

/// Admits exact package bytes under `policy`, and issues the token only when
/// the installation it yields reproduces through retention and recovery.
///
/// Admission does not list the retained form's invariants: it runs
/// recovery's own decoder and checks on the retained installation it would
/// produce, so an admitted installation recovers by construction. The cost is
/// one retention encoding and one recovery pass, which itself re-admits the
/// package once, so roughly twice the admission work.
pub(crate) fn admit_operation_package(
    policy: &EchoOperationAdmissionPolicy,
    canonical_package_bytes: Vec<u8>,
) -> Result<AdmittedExecutableOperationPackage, EchoOperationAdmissionError> {
    let admitted = admit_operation_package_unchecked(policy, canonical_package_bytes)?;
    let installed = installed_from_admitted(admitted.clone());
    retain_operation_installation(&installed)
        .and_then(|retained| recover_operation_installation(&retained))
        .map_err(|artifact| EchoOperationAdmissionError {
            kind: EchoOperationAdmissionErrorKind::ArtifactInvalid,
            detail: format!("the installation would not recover: {artifact}"),
            artifact: Some(artifact),
        })?;
    Ok(admitted)
}

/// Admission without the recovery check: the re-admission step recovery
/// itself performs.
fn admit_operation_package_unchecked(
    policy: &EchoOperationAdmissionPolicy,
    canonical_package_bytes: Vec<u8>,
) -> Result<AdmittedExecutableOperationPackage, EchoOperationAdmissionError> {
    let package_id = echo_operation_package_id_v1(&canonical_package_bytes);
    if package_id.as_hash() != policy.expected_package_id {
        return Err(admission_error(
            EchoOperationAdmissionErrorKind::PackageIdentityMismatch,
            "exact package bytes differ from the independently pinned package id",
        ));
    }
    let (package, installed_program, installed_budget_ceiling) =
        ExecutableOperationPackage::from_canonical_bytes(&canonical_package_bytes)
            .and_then(|package| {
                let (program, budget) =
                    bounded_read::installation_state(&package, policy.bounded_read_host.as_ref())?;
                Ok((package, program, budget))
            })
            .map_err(|artifact| EchoOperationAdmissionError {
                kind: EchoOperationAdmissionErrorKind::ArtifactInvalid,
                detail: artifact.to_string(),
                artifact: Some(artifact),
            })?;
    policy.validate_contract(
        &package.operation_coordinate,
        package.authority_profile_identity,
        installed_budget_ceiling,
    )?;
    policy.validate_effect_maximum(&package)?;
    policy.validate_sequence(&package)?;
    let program_id =
        package
            .program
            .identity()
            .map_err(|artifact| EchoOperationAdmissionError {
                kind: EchoOperationAdmissionErrorKind::ArtifactInvalid,
                detail: artifact.to_string(),
                artifact: Some(artifact),
            })?;
    let admission_policy_id = policy.identity();
    Ok(AdmittedExecutableOperationPackage {
        package,
        installed_program,
        installed_budget_ceiling,
        program_id,
        canonical_package_bytes,
        package_id,
        admission_policy_id,
        admission_id: package_admission_id(package_id, admission_policy_id),
        admission_policy: policy.clone(),
    })
}

pub(crate) fn installed_from_admitted(
    admitted: AdmittedExecutableOperationPackage,
) -> InstalledEchoOperation {
    let package = admitted.package;
    let mut installed = InstalledEchoOperation {
        installed_operation_id: InstalledEchoOperationIdV1([0; 32]),
        package_id: admitted.package_id,
        package_admission_id: admitted.admission_id,
        operation_coordinate: package.operation_coordinate.into(),
        semantic_identity: package.semantic_closure.canonical_meaning_identity,
        lawpack_identity: package.semantic_closure.lawpack_identity,
        target_profile_identity: package.target_profile_identity,
        interpreter_profile_identity: package.interpreter_profile_identity,
        intrinsic_profile_identity: package.intrinsic_profile_identity,
        authority_profile_identity: package.authority_profile_identity,
        application_basis_schema_identity: package.application_basis_schema_identity,
        budget_ceiling: admitted.installed_budget_ceiling,
        program_id: admitted.program_id,
        program: admitted.installed_program,
        application_result_projection: package
            .application_result_projection
            .map(std::sync::Arc::new),
        canonical_package_bytes: admitted.canonical_package_bytes.into(),
        admission_policy_id: admitted.admission_policy_id,
        admission_policy: std::sync::Arc::new(admitted.admission_policy),
    };
    installed.installed_operation_id = installed_operation_id(&installed);
    installed
}

pub(crate) fn retain_operation_installation(
    installed: &InstalledEchoOperation,
) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
    encode_canonical_cbor_v1(&map_value([
        ("admission_policy", installed.admission_policy.to_value()),
        (
            "admission_policy_id",
            hash_value(installed.admission_policy_id),
        ),
        (
            "installed_operation_id",
            hash_value(installed.installed_operation_id.as_hash()),
        ),
        (
            "package_bytes",
            CanonicalValueV1::Bytes(installed.canonical_package_bytes.to_vec()),
        ),
        (
            "package_admission_id",
            hash_value(installed.package_admission_id.as_hash()),
        ),
        ("package_id", hash_value(installed.package_id.as_hash())),
        ("schema", text_value("echo.operation-installation/v1")),
    ]))
    .map_err(canonical_error)
}

pub(crate) fn recover_operation_installation(
    bytes: &[u8],
) -> Result<InstalledEchoOperation, EchoOperationArtifactErrorV1> {
    let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
    let mut fields = exact_text_map(
        value,
        &[
            "admission_policy_id",
            "admission_policy",
            "installed_operation_id",
            "package_bytes",
            "package_admission_id",
            "package_id",
            "schema",
        ],
    )?;
    require_text(&mut fields, "schema", "echo.operation-installation/v1")?;
    let package_id = EchoOperationPackageIdV1(take_hash(&mut fields, "package_id")?);
    let canonical_package_bytes = take_bytes(&mut fields, "package_bytes")?;
    if echo_operation_package_id_v1(&canonical_package_bytes) != package_id {
        return Err(invalid_structure(
            "retained installation package identity does not match exact bytes",
        ));
    }
    let admission_policy =
        EchoOperationAdmissionPolicy::from_value(take_field(&mut fields, "admission_policy")?)?;
    let admission_policy_id = take_hash(&mut fields, "admission_policy_id")?;
    if admission_policy.identity() != admission_policy_id {
        return Err(invalid_structure(
            "retained package-admission policy identity mismatch",
        ));
    }
    let package_admission_id = package_admission_id(package_id, admission_policy_id);
    let retained_package_admission_id =
        EchoOperationPackageAdmissionIdV1(take_hash(&mut fields, "package_admission_id")?);
    if retained_package_admission_id != package_admission_id {
        return Err(invalid_structure(
            "retained package-admission identity does not match package and policy",
        ));
    }
    let admitted = admit_operation_package_unchecked(&admission_policy, canonical_package_bytes)
        .map_err(|error| {
            invalid_structure(format!(
                "retained executable-operation package no longer admits: {error}"
            ))
        })?;
    if admitted.package_id != package_id || admitted.admission_id != package_admission_id {
        return Err(invalid_structure(
            "retained package-admission evidence does not match re-admission",
        ));
    }
    let installed = installed_from_admitted(admitted);
    let retained_installed_operation_id =
        InstalledEchoOperationIdV1(take_hash(&mut fields, "installed_operation_id")?);
    if retained_installed_operation_id != installed.installed_operation_id {
        return Err(invalid_structure(
            "retained installed-operation identity does not match exact installation",
        ));
    }
    if retain_operation_installation(&installed)? != bytes {
        return Err(artifact_error(
            EchoOperationArtifactErrorKindV1::NonCanonical,
            "installation did not reproduce the exact retained bytes",
        ));
    }
    Ok(installed)
}

pub(crate) fn restore_operation_catalog_entry(
    packages: &mut BTreeMap<EchoOperationPackageIdV1, InstalledEchoOperation>,
    operations: &mut BTreeMap<String, EchoOperationPackageIdV1>,
    installed: InstalledEchoOperation,
) -> Result<InstalledEchoOperation, EchoOperationInstallationErrorV1> {
    if let Some(existing) = packages.get(&installed.package_id) {
        if existing == &installed {
            return Ok(existing.clone());
        }
        return Err(installation_error(
            EchoOperationInstallationErrorKindV1::PackageIdentityConflict,
            "recovered package conflicts with installed exact evidence",
        ));
    }
    if operations
        .get(&*installed.operation_coordinate)
        .is_some_and(|existing| *existing != installed.package_id)
    {
        return Err(installation_error(
            EchoOperationInstallationErrorKindV1::OperationCoordinateConflict,
            "recovered operation coordinate conflicts with installed package",
        ));
    }
    operations.insert(
        installed.operation_coordinate.to_string(),
        installed.package_id,
    );
    packages.insert(installed.package_id, installed.clone());
    Ok(installed)
}

/// Application-owned basis proposition carried inside the exact Echo basis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationApplicationBasisV1 {
    schema_identity: Hash,
    value_identity: Hash,
}

impl EchoOperationApplicationBasisV1 {
    /// Creates one typed application basis proposition.
    #[must_use]
    pub const fn new(schema_identity: Hash, value_identity: Hash) -> Self {
        Self {
            schema_identity,
            value_identity,
        }
    }

    /// Returns its schema identity.
    #[must_use]
    pub const fn schema_identity(self) -> Hash {
        self.schema_identity
    }

    /// Returns its value identity.
    #[must_use]
    pub const fn value_identity(self) -> Hash {
        self.value_identity
    }
}

/// Exact parent basis against which Echo evaluated a prepared operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationEvaluationBasisV1 {
    writer_head: WriterHeadKey,
    worldline_tick: WorldlineTick,
    commit_global_tick: Option<GlobalTick>,
    state_root: Hash,
    commit_id: Hash,
    application_basis: EchoOperationApplicationBasisV1,
}

impl EchoOperationEvaluationBasisV1 {
    pub(crate) fn new(
        writer_head: WriterHeadKey,
        worldline_tick: WorldlineTick,
        commit_global_tick: Option<GlobalTick>,
        state_root: Hash,
        commit_id: Hash,
        application_basis: EchoOperationApplicationBasisV1,
    ) -> Self {
        Self {
            writer_head,
            worldline_tick,
            commit_global_tick,
            state_root,
            commit_id,
            application_basis,
        }
    }

    /// Returns the writer head whose frontier is named.
    #[must_use]
    pub const fn writer_head(self) -> WriterHeadKey {
        self.writer_head
    }

    /// Returns the exact worldline tick.
    #[must_use]
    pub const fn worldline_tick(self) -> WorldlineTick {
        self.worldline_tick
    }

    /// Returns the committing global tick, or `None` for U0.
    #[must_use]
    pub const fn commit_global_tick(self) -> Option<GlobalTick> {
        self.commit_global_tick
    }

    /// Returns the exact state root.
    #[must_use]
    pub const fn state_root(self) -> Hash {
        self.state_root
    }

    /// Returns the exact commit identity (including the U0 derived identity).
    #[must_use]
    pub const fn commit_id(self) -> Hash {
        self.commit_id
    }

    /// Returns the application-owned basis proposition.
    #[must_use]
    pub const fn application_basis(self) -> EchoOperationApplicationBasisV1 {
        self.application_basis
    }

    /// Returns the stable identity of every basis field in the ADR-defined order.
    #[must_use]
    pub fn identity(self) -> EchoOperationEvaluationBasisIdV1 {
        let mut hasher = Hasher::new();
        hasher.update(BASIS_ID_DOMAIN);
        hasher.update(self.writer_head.worldline_id.as_bytes());
        hasher.update(self.writer_head.head_id.as_bytes());
        hasher.update(&self.worldline_tick.as_u64().to_le_bytes());
        match self.commit_global_tick {
            None => {
                hasher.update(&[0]);
            }
            Some(tick) => {
                hasher.update(&[1]);
                hasher.update(&tick.as_u64().to_le_bytes());
            }
        }
        hasher.update(&self.state_root);
        hasher.update(&self.commit_id);
        hasher.update(&self.application_basis.schema_identity);
        hasher.update(&self.application_basis.value_identity);
        EchoOperationEvaluationBasisIdV1(hasher.finalize().into())
    }

    fn to_value(self) -> CanonicalValueV1 {
        map_value([
            (
                "application_basis_schema_identity",
                hash_value(self.application_basis.schema_identity),
            ),
            (
                "application_basis_value_identity",
                hash_value(self.application_basis.value_identity),
            ),
            ("commit_id", hash_value(self.commit_id)),
            (
                "commit_global_tick",
                self.commit_global_tick
                    .map_or(CanonicalValueV1::Null, |tick| uint_value(tick.as_u64())),
            ),
            ("head_id", hash_value(*self.writer_head.head_id.as_bytes())),
            ("state_root", hash_value(self.state_root)),
            (
                "worldline_id",
                hash_value(*self.writer_head.worldline_id.as_bytes()),
            ),
            ("worldline_tick", uint_value(self.worldline_tick.as_u64())),
        ])
    }

    pub(crate) fn from_value(
        value: CanonicalValueV1,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let mut fields = exact_text_map(
            value,
            &[
                "application_basis_schema_identity",
                "application_basis_value_identity",
                "commit_global_tick",
                "commit_id",
                "head_id",
                "state_root",
                "worldline_id",
                "worldline_tick",
            ],
        )?;
        let commit_global_tick = match take_field(&mut fields, "commit_global_tick")? {
            CanonicalValueV1::Null => None,
            CanonicalValueV1::Integer(value) => Some(GlobalTick::from_raw(i128_to_u64(value)?)),
            _ => return Err(invalid_structure("commit_global_tick must be null or uint")),
        };
        Ok(Self {
            writer_head: WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes(take_hash(
                    &mut fields,
                    "worldline_id",
                )?),
                head_id: crate::HeadId::from_bytes(take_hash(&mut fields, "head_id")?),
            },
            worldline_tick: WorldlineTick::from_raw(take_u64(&mut fields, "worldline_tick")?),
            commit_global_tick,
            state_root: take_hash(&mut fields, "state_root")?,
            commit_id: take_hash(&mut fields, "commit_id")?,
            application_basis: EchoOperationApplicationBasisV1::new(
                take_hash(&mut fields, "application_basis_schema_identity")?,
                take_hash(&mut fields, "application_basis_value_identity")?,
            ),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EchoOperationInvocationKind {
    #[cfg(feature = "trusted_runtime")]
    EdictEffect,
    AnchoredNodeAttachmentCompareAndSet {
        expected_value_digest: Hash,
    },
    AnchoredNodeAttachmentCreateIfAbsent,
    /// `compiler-produced-bounded-read/v1`: no anchor; its own fields live in
    /// `EchoOperationInvocation::bounded_read`.
    BoundedRead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnchoredNodeOperationModeV1 {
    CompareAndSet { expected_value_digest: Hash },
    CreateIfAbsent,
}

/// Canonical basis-bearing invocation emitted by a generated client/helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationInvocation {
    observation: Option<EchoOperationObservationV1>,
    package_id: EchoOperationPackageIdV1,
    operation_coordinate: String,
    evaluation_basis: EchoOperationEvaluationBasisV1,
    authority_grant_identity: Hash,
    delegated_budget: EchoOperationBudgetV1,
    node: Option<NodeKey>,
    kind: EchoOperationInvocationKind,
    replacement_bytes: Vec<u8>,
    application_input_bytes: Option<Vec<u8>>,
    /// Present exactly when `kind` is `BoundedRead`.
    bounded_read: Option<BoundedReadInvocationFieldsV1>,
    /// The scalar budget `B` of an effect invocation under the Ambyte
    /// effect profile (ruling C018 rule 2; C022 rule 4).
    effect_budget: Option<EchoOperationSemanticBudgetV1>,
}

impl EchoOperationInvocation {
    /// Creates an invocation for the update-only compare-and-set program.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn anchored_node_attachment_compare_and_set(
        package_id: EchoOperationPackageIdV1,
        operation_coordinate: impl Into<String>,
        evaluation_basis: EchoOperationEvaluationBasisV1,
        authority_grant_identity: Hash,
        delegated_budget: EchoOperationBudgetV1,
        node: NodeKey,
        expected_value_digest: Hash,
        replacement_bytes: Vec<u8>,
    ) -> Self {
        Self {
            package_id,
            operation_coordinate: operation_coordinate.into(),
            evaluation_basis,
            authority_grant_identity,
            delegated_budget,
            node: Some(node),
            kind: EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
                expected_value_digest,
            },
            replacement_bytes,
            application_input_bytes: None,
            observation: None,
            bounded_read: None,
            effect_budget: None,
        }
    }

    /// Creates a projected compare-and-set invocation with exact canonical
    /// application input retained for scheduler-owned result evaluation.
    ///
    /// Static admission requires the package-bound input path to carry the
    /// same expected value digest.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn anchored_node_attachment_compare_and_set_with_application_input(
        package_id: EchoOperationPackageIdV1,
        operation_coordinate: impl Into<String>,
        evaluation_basis: EchoOperationEvaluationBasisV1,
        authority_grant_identity: Hash,
        delegated_budget: EchoOperationBudgetV1,
        node: NodeKey,
        expected_value_digest: Hash,
        replacement_bytes: Vec<u8>,
        canonical_application_input_bytes: Vec<u8>,
    ) -> Self {
        Self {
            package_id,
            operation_coordinate: operation_coordinate.into(),
            evaluation_basis,
            authority_grant_identity,
            delegated_budget,
            node: Some(node),
            kind: EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
                expected_value_digest,
            },
            replacement_bytes,
            application_input_bytes: Some(canonical_application_input_bytes),
            observation: None,
            bounded_read: None,
            effect_budget: None,
        }
    }

    /// Creates an invocation for the create-if-absent program.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn anchored_node_attachment_create_if_absent(
        package_id: EchoOperationPackageIdV1,
        operation_coordinate: impl Into<String>,
        evaluation_basis: EchoOperationEvaluationBasisV1,
        authority_grant_identity: Hash,
        delegated_budget: EchoOperationBudgetV1,
        node: NodeKey,
        replacement_bytes: Vec<u8>,
    ) -> Self {
        Self {
            package_id,
            operation_coordinate: operation_coordinate.into(),
            evaluation_basis,
            authority_grant_identity,
            delegated_budget,
            node: Some(node),
            kind: EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent,
            replacement_bytes,
            application_input_bytes: None,
            observation: None,
            bounded_read: None,
            effect_budget: None,
        }
    }

    /// Creates a projected create-if-absent invocation with exact canonical
    /// application input retained for scheduler-owned result evaluation.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn anchored_node_attachment_create_if_absent_with_application_input(
        package_id: EchoOperationPackageIdV1,
        operation_coordinate: impl Into<String>,
        evaluation_basis: EchoOperationEvaluationBasisV1,
        authority_grant_identity: Hash,
        delegated_budget: EchoOperationBudgetV1,
        node: NodeKey,
        replacement_bytes: Vec<u8>,
        canonical_application_input_bytes: Vec<u8>,
    ) -> Self {
        Self {
            package_id,
            operation_coordinate: operation_coordinate.into(),
            evaluation_basis,
            authority_grant_identity,
            delegated_budget,
            node: Some(node),
            kind: EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent,
            replacement_bytes,
            application_input_bytes: Some(canonical_application_input_bytes),
            observation: None,
            bounded_read: None,
            effect_budget: None,
        }
    }

    /// The fixed-operation anchor, absent for authored effects.
    #[must_use]
    pub const fn anchor_node(&self) -> Option<NodeKey> {
        self.node
    }
    /// Exact canonical application input, when required by the program.
    #[must_use]
    pub fn application_input_bytes(&self) -> Option<&[u8]> {
        self.application_input_bytes.as_deref()
    }
    /// Claimed exact parent, corroborated only by owner admission.
    #[must_use]
    pub const fn evaluation_basis(&self) -> EchoOperationEvaluationBasisV1 {
        self.evaluation_basis
    }
    /// Claimed grant, corroborated only by owner admission.
    #[must_use]
    pub const fn authority_grant_identity(&self) -> Hash {
        self.authority_grant_identity
    }
    /// Requested resource budget.
    #[must_use]
    pub const fn delegated_budget(&self) -> EchoOperationBudgetV1 {
        self.delegated_budget
    }
    /// Claimed package, corroborated only by owner admission.
    #[must_use]
    pub const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.package_id
    }
    /// Public operation coordinate.
    #[must_use]
    pub fn operation_coordinate(&self) -> &str {
        &self.operation_coordinate
    }
    /// The canonical invocation kind string.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self.kind {
            #[cfg(feature = "trusted_runtime")]
            EchoOperationInvocationKind::EdictEffect => "edict-effect-program/v1",
            EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet { .. } => PROGRAM_KIND,
            EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent => {
                CREATE_PROGRAM_KIND
            }
            EchoOperationInvocationKind::BoundedRead => bounded_read::BOUNDED_READ_KIND,
        }
    }
    /// The scalar semantic budget `B`: present for a bounded read, and for
    /// an effect invocation under the Ambyte effect profile (C018 rule 2).
    #[must_use]
    pub fn semantic_budget(&self) -> Option<&EchoOperationSemanticBudgetV1> {
        self.bounded_read
            .as_ref()
            .map(|read| &read.semantic_budget)
            .or(self.effect_budget.as_ref())
    }
    /// The declared read aperture, present exactly for a bounded read.
    #[must_use]
    pub fn read_aperture(&self) -> Option<&EchoOperationReadApertureV1> {
        self.bounded_read.as_ref().map(|read| &read.read_aperture)
    }

    /// Prepares current invocation bytes against the selected publication.
    /// This establishes static binding only, not a grant or runtime freshness.
    /// # Errors
    /// Refuses malformed bytes, inconsistent input or an exceeded package budget.
    #[cfg(feature = "trusted_runtime")]
    pub fn prepare(
        bytes: &[u8],
        package: &ExecutableOperationPackage,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let invocation = Self::from_canonical_bytes(bytes)?;
        if invocation.kind == EchoOperationInvocationKind::BoundedRead {
            // Its budget ceiling is the installed operation's effective
            // (host-lowered) budget (C006 rule 6), which a package alone
            // does not carry; only invocation admission can check it.
            return Err(invalid_structure(
                "a bounded-read invocation is checked only against an installed operation",
            ));
        }
        if invocation.package_id != echo_operation_package_id_v1(&package.to_canonical_bytes()?)
            || invocation.operation_coordinate != package.operation_coordinate()
            || !package.program().accepts_invocation_kind(invocation.kind)
            || !invocation
                .delegated_budget
                .fits_within(package.budget_ceiling())
            || !package
                .program()
                .minimum_budget()
                .fits_within(invocation.delegated_budget)
        {
            return Err(invalid_structure(
                "invocation differs from the selected package contract",
            ));
        }
        invocation.validate_input_contract(
            package.program(),
            package.application_result_projection.as_ref(),
        )?;
        Ok(invocation)
    }

    fn validate_input_contract(
        &self,
        program: &EchoOperationProgram,
        projection: Option<&EchoOperationApplicationResultProjectionV1>,
    ) -> Result<(), EchoOperationArtifactErrorV1> {
        #[cfg(feature = "trusted_runtime")]
        if let EchoOperationProgram::EdictEffect(effect) = program {
            let input = self
                .application_input_bytes
                .as_deref()
                .ok_or_else(|| invalid_structure("effect invocation requires canonical input"))?;
            if u64::try_from(input.len()).map_err(|_| invalid_structure("input length overflow"))?
                > effect.max_input_bytes()
                || self.evaluation_basis.application_basis != self.effect_application_basis()?
            {
                return Err(invalid_structure(
                    "effect input exceeds its package ceiling or differs from its basis",
                ));
            }
            return Ok(());
        }
        if let EchoOperationProgram::BoundedRead(_) = program {
            // Decoding requires the input; its admission controls belong to
            // invocation admission (flyingrobots/echo#1055).
            return self
                .application_input_bytes
                .as_ref()
                .map(|_| ())
                .ok_or_else(|| invalid_structure("bounded-read invocation requires input"));
        }
        match (projection, self.application_input_bytes.as_deref()) {
            (Some(projection), Some(input)) => projection.validate_application_input_binding(
                input,
                self.node
                    .ok_or_else(|| invalid_structure("projected invocation requires an anchor"))?,
                &self.replacement_bytes,
                self.kind,
            ),
            (None, None) => Ok(()),
            _ => Err(invalid_structure(
                "application input does not match the installed result projection",
            )),
        }
    }

    #[cfg(feature = "trusted_runtime")]
    fn effect_application_basis(
        &self,
    ) -> Result<EchoOperationApplicationBasisV1, EchoOperationArtifactErrorV1> {
        let input = self
            .application_input_bytes
            .as_deref()
            .ok_or_else(|| invalid_structure("effect input is absent"))?;
        Ok(effect_input_basis(input))
    }

    /// Returns the canonical invocation identity.
    pub fn identity(&self) -> Result<EchoOperationInvocationIdV1, EchoOperationArtifactErrorV1> {
        Ok(EchoOperationInvocationIdV1(domain_hash(
            INVOCATION_ID_DOMAIN,
            &self.to_canonical_bytes()?,
        )))
    }

    /// Encodes exact invocation bytes using Edict's canonical CBOR profile.
    pub fn to_canonical_bytes(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        if self.operation_coordinate.is_empty() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::EmptyOperationCoordinate,
                "invocation operation coordinate must not be empty",
            ));
        }
        if !self.delegated_budget.is_nonzero() {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::InvalidBudget,
                "invocation delegated step budget must be nonzero",
            ));
        }
        if let Some(observation) = &self.observation {
            if self.kind == EchoOperationInvocationKind::BoundedRead {
                // The decoder refuses an observation wrapper around an
                // anchorless invocation; never emit one it would refuse.
                return Err(invalid_structure(
                    "a bounded-read invocation carries no observation",
                ));
            }
            let mut inner = self.clone();
            inner.observation = None;
            return encode_canonical_cbor_v1(&map_value([
                ("schema", text_value(observed::OBSERVED_SCHEMA)),
                (
                    "invocation",
                    CanonicalValueV1::Bytes(inner.to_canonical_bytes()?),
                ),
                ("observation", observation.to_value()),
            ]))
            .map_err(canonical_error);
        }
        let mut fields = vec![
            ("schema", text_value(INVOCATION_SCHEMA)),
            (
                "authority_grant_identity",
                hash_value(self.authority_grant_identity),
            ),
            ("delegated_budget", self.delegated_budget.to_value()),
            ("evaluation_basis", self.evaluation_basis.to_value()),
            (
                "operation_coordinate",
                text_value(&self.operation_coordinate),
            ),
            ("package_id", hash_value(self.package_id.as_hash())),
        ];
        match self.kind {
            #[cfg(feature = "trusted_runtime")]
            EchoOperationInvocationKind::EdictEffect => {
                if self.node.is_some()
                    || !self.replacement_bytes.is_empty()
                    || self.application_input_bytes.is_none()
                    || self.observation.is_some()
                {
                    return Err(invalid_structure(
                        "effect invocation requires input and has no fixed anchor",
                    ));
                }
                fields.push(("kind", text_value("edict-effect-program/v1")));
                if let Some(budget) = &self.effect_budget {
                    fields.push(("semantic_budget", budget.to_value()));
                }
            }
            EchoOperationInvocationKind::BoundedRead => {
                let read = self
                    .bounded_read
                    .as_ref()
                    .filter(|_| {
                        self.node.is_none()
                            && self.replacement_bytes.is_empty()
                            && self.application_input_bytes.is_some()
                            && self.observation.is_none()
                    })
                    .ok_or_else(|| {
                        invalid_structure(
                            "bounded-read invocation requires input, budget and aperture and has no anchor",
                        )
                    })?;
                fields.push(("kind", text_value(bounded_read::BOUNDED_READ_KIND)));
                read.append(&mut fields);
            }
            kind => {
                let node = self
                    .node
                    .ok_or_else(|| invalid_structure("fixed invocation requires an anchor"))?;
                fields.extend([
                    ("node_id", hash_value(node.local_id.0)),
                    ("warp_id", hash_value(node.warp_id.0)),
                    (
                        "replacement_bytes",
                        CanonicalValueV1::Bytes(self.replacement_bytes.clone()),
                    ),
                ]);
                match kind {
                    EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
                        expected_value_digest,
                    } => {
                        fields.push(("kind", text_value(PROGRAM_KIND)));
                        fields.push(("expected_value_digest", hash_value(expected_value_digest)));
                    }
                    EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent => {
                        fields.push(("kind", text_value(CREATE_PROGRAM_KIND)));
                        fields.push((
                            "absence_precondition",
                            text_value(CREATE_ABSENCE_PRECONDITION),
                        ));
                    }
                    #[cfg(feature = "trusted_runtime")]
                    EchoOperationInvocationKind::EdictEffect => {
                        return Err(invalid_structure("effect invocation is not anchored"))
                    }
                    EchoOperationInvocationKind::BoundedRead => {
                        return Err(invalid_structure("bounded-read invocation is not anchored"))
                    }
                }
            }
        }
        self.append_application_input(&mut fields)?;
        let value = CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        );
        encode_canonical_cbor_v1(&value).map_err(canonical_error)
    }

    fn append_application_input(
        &self,
        fields: &mut Vec<(&str, CanonicalValueV1)>,
    ) -> Result<(), EchoOperationArtifactErrorV1> {
        if let Some(application_input_bytes) = &self.application_input_bytes {
            if application_input_bytes.len() > MAX_APPLICATION_INPUT_BYTES {
                return Err(invalid_structure(
                    "application input exceeds the projected invocation byte ceiling",
                ));
            }
            let application_input =
                decode_canonical_cbor_v1(application_input_bytes).map_err(canonical_error)?;
            if encode_canonical_cbor_v1(&application_input).map_err(canonical_error)?
                != *application_input_bytes
            {
                return Err(artifact_error(
                    EchoOperationArtifactErrorKindV1::NonCanonical,
                    "application input did not reproduce the exact invocation bytes",
                ));
            }
            fields.push((
                "application_input_bytes",
                CanonicalValueV1::Bytes(application_input_bytes.clone()),
            ));
        }
        Ok(())
    }

    /// Decodes the sole current invocation format and rejects extra fields.
    pub fn from_canonical_bytes(bytes: &[u8]) -> Result<Self, EchoOperationArtifactErrorV1> {
        let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
        let schema = match &value {
            CanonicalValueV1::Map(entries) => entries
                .iter()
                .find_map(|(key, value)| {
                    (key == &CanonicalValueV1::Text("schema".to_owned())).then_some(value)
                })
                .and_then(|value| match value {
                    CanonicalValueV1::Text(value) => Some(value.as_str()),
                    _ => None,
                })
                .ok_or_else(|| invalid_structure("invocation schema must be text"))?,
            _ => return Err(invalid_structure("artifact root must be a map")),
        };
        if schema == observed::OBSERVED_SCHEMA {
            let mut fields = exact_text_map(value, &["schema", "invocation", "observation"])?;
            let inner_bytes = take_bytes(&mut fields, "invocation")?;
            let inner = decode_canonical_cbor_v1(&inner_bytes).map_err(canonical_error)?;
            if let CanonicalValueV1::Map(entries) = &inner {
                if entries.iter().any(|(key, value)| {
                    key == &text_value("schema") && value == &text_value(observed::OBSERVED_SCHEMA)
                }) {
                    return Err(invalid_structure("nested observed invocation is forbidden"));
                }
            }
            let mut invocation = Self::from_canonical_bytes(&inner_bytes)?;
            if invocation.kind == EchoOperationInvocationKind::BoundedRead {
                return Err(invalid_structure(
                    "a bounded-read invocation carries no observation",
                ));
            }
            if invocation.node.is_none() {
                return Err(invalid_structure(
                    "effect observation wrappers are not executable",
                ));
            }
            invocation.observation = Some(EchoOperationObservationV1::from_value(take_field(
                &mut fields,
                "observation",
            )?)?);
            if invocation.to_canonical_bytes()? != bytes {
                return Err(invalid_structure("observed invocation is not canonical"));
            }
            return Ok(invocation);
        }
        if schema != INVOCATION_SCHEMA {
            return Err(invalid_structure("unsupported invocation schema"));
        }
        let CanonicalValueV1::Map(entries) = &value else {
            return Err(invalid_structure("invocation must be a map"));
        };
        let projected = entries
            .iter()
            .any(|(key, _)| key == &text_value("application_input_bytes"));
        let kind_text = entries
            .iter()
            .find_map(|(key, value)| (key == &text_value("kind")).then_some(value));
        let mut expected_fields = vec![
            "schema",
            "kind",
            "authority_grant_identity",
            "delegated_budget",
            "evaluation_basis",
            "operation_coordinate",
            "package_id",
        ];
        let anchored = match kind_text {
            Some(CanonicalValueV1::Text(kind)) if kind == PROGRAM_KIND => {
                expected_fields.push("expected_value_digest");
                true
            }
            Some(CanonicalValueV1::Text(kind)) if kind == CREATE_PROGRAM_KIND => {
                expected_fields.push("absence_precondition");
                true
            }
            #[cfg(feature = "trusted_runtime")]
            Some(CanonicalValueV1::Text(kind))
                if kind == "edict-effect-program/v1" && projected =>
            {
                // `B`, present exactly when the package carries
                // `effect_profile`; admission checks the pairing (C018 rule 2).
                if entries
                    .iter()
                    .any(|(key, _)| key == &text_value("semantic_budget"))
                {
                    expected_fields.push("semantic_budget");
                }
                false
            }
            Some(CanonicalValueV1::Text(kind)) if kind == bounded_read::BOUNDED_READ_KIND => {
                // Ten fields (C006): the seven common fields, the required
                // input, `semantic_budget` and `read_aperture`.
                expected_fields.extend(BOUNDED_READ_INVOCATION_FIELDS);
                if !projected {
                    expected_fields.push("application_input_bytes");
                }
                false
            }
            _ => return Err(invalid_structure("unsupported invocation kind")),
        };
        if anchored {
            expected_fields.extend(["node_id", "warp_id", "replacement_bytes"]);
        }
        if projected {
            expected_fields.push("application_input_bytes");
        }
        let mut fields = exact_text_map(value, &expected_fields)?;
        require_text(&mut fields, "schema", INVOCATION_SCHEMA)?;
        let kind = match take_text(&mut fields, "kind")?.as_str() {
            PROGRAM_KIND => EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
                expected_value_digest: take_hash(&mut fields, "expected_value_digest")?,
            },
            CREATE_PROGRAM_KIND => {
                require_text(
                    &mut fields,
                    "absence_precondition",
                    CREATE_ABSENCE_PRECONDITION,
                )?;
                EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent
            }
            #[cfg(feature = "trusted_runtime")]
            "edict-effect-program/v1" => EchoOperationInvocationKind::EdictEffect,
            bounded_read::BOUNDED_READ_KIND => EchoOperationInvocationKind::BoundedRead,
            _ => return Err(invalid_structure("unsupported invocation kind")),
        };
        let bounded_read = if kind == EchoOperationInvocationKind::BoundedRead {
            Some(BoundedReadInvocationFieldsV1::take(&mut fields)?)
        } else {
            None
        };
        let effect_budget = if kind == EchoOperationInvocationKind::BoundedRead {
            None
        } else {
            fields
                .remove("semantic_budget")
                .map(EchoOperationSemanticBudgetV1::from_value)
                .transpose()?
        };
        let invocation = Self {
            observation: None,
            package_id: EchoOperationPackageIdV1(take_hash(&mut fields, "package_id")?),
            operation_coordinate: take_text(&mut fields, "operation_coordinate")?,
            evaluation_basis: EchoOperationEvaluationBasisV1::from_value(take_field(
                &mut fields,
                "evaluation_basis",
            )?)?,
            authority_grant_identity: take_hash(&mut fields, "authority_grant_identity")?,
            delegated_budget: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "delegated_budget",
            )?)?,
            node: if anchored {
                Some(NodeKey {
                    warp_id: crate::WarpId(take_hash(&mut fields, "warp_id")?),
                    local_id: crate::NodeId(take_hash(&mut fields, "node_id")?),
                })
            } else {
                None
            },
            kind,
            replacement_bytes: if anchored {
                take_bytes(&mut fields, "replacement_bytes")?
            } else {
                Vec::new()
            },
            application_input_bytes: if projected {
                Some(take_bytes(&mut fields, "application_input_bytes")?)
            } else {
                None
            },
            bounded_read,
            effect_budget,
        };
        if invocation.operation_coordinate.is_empty() || !invocation.delegated_budget.is_nonzero() {
            return Err(invalid_structure(
                "invocation coordinate and delegated step budget must be nonempty",
            ));
        }
        if invocation.to_canonical_bytes()? != bytes {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::NonCanonical,
                "invocation did not reproduce the exact admitted bytes",
            ));
        }
        Ok(invocation)
    }
}

/// Runtime-owner invocation policy, separate from authored invocation bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationInvocationAdmissionPolicy {
    authority_profile_identity: Hash,
    authority_grant_identity: Hash,
    maximum_delegated_budget: EchoOperationBudgetV1,
}

impl EchoOperationInvocationAdmissionPolicy {
    /// Creates one independently supplied invocation policy.
    #[must_use]
    pub const fn new(
        authority_profile_identity: Hash,
        authority_grant_identity: Hash,
        maximum_delegated_budget: EchoOperationBudgetV1,
    ) -> Self {
        Self {
            authority_profile_identity,
            authority_grant_identity,
            maximum_delegated_budget,
        }
    }

    pub(crate) const fn authority_grant_identity(self) -> Hash {
        self.authority_grant_identity
    }

    pub(crate) fn identity(self) -> Hash {
        let mut hasher = Hasher::new();
        hasher.update(b"echo:operation-invocation-admission-policy:v1\0");
        hasher.update(&self.authority_profile_identity);
        hasher.update(&self.authority_grant_identity);
        hash_budget(&mut hasher, self.maximum_delegated_budget);
        hasher.finalize().into()
    }
}

/// Stable invocation-admission refusal categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationInvocationAdmissionErrorKind {
    /// Invocation bytes were malformed or noncanonical.
    MalformedInvocation,
    /// No admitted executable operation package is installed under the claimed id.
    OperationUnavailable,
    /// The selected program has no scheduler execution implementation yet.
    ExecutionUnavailable,
    /// The installed effect package carries no Ambyte effect profile
    /// metadata, so no effect Action under it can be admitted (ruling C017,
    /// condition 1). Distinct from [`Self::ExecutionUnavailable`]: this
    /// names a missing contract, not a missing execution path.
    EffectProfileMetadataMissing,
    /// The effect invocation's declared keys cannot be selected from its
    /// input (ruling C019 rule 3), so it cannot be reserved before
    /// evaluation.
    EffectKeysUnavailable,
    /// The invocation's public operation coordinate disagrees with the package.
    OperationCoordinateMismatch,
    /// The invocation schema does not match the installed program profile.
    OperationProfileMismatch,
    /// Canonical application input is absent, unexpected, or rebound.
    ApplicationInputMismatch,
    /// The runtime-owned authority profile disagrees with the package.
    AuthorityProfileMismatch,
    /// The invocation's authority grant was not admitted by runtime policy.
    AuthorityGrantMismatch,
    /// Delegated budget exceeded the installed package or runtime policy.
    BudgetExceeded,
    /// The invocation named a basis other than the current exact parent basis.
    BasisMismatch,
    /// The installed bound's tariff is not one Echo's Ambyte profile
    /// implements (ruling C005, check 1).
    UnsupportedTariff,
    /// The invocation's `semantic_budget.tariff` differs from the installed
    /// bound's tariff (ruling C005, check 2).
    TariffMismatch,
    /// The installed bound `U` exceeds the invocation's semantic budget `B`
    /// (ruling C005, step 3). Never reported as `BudgetExceeded`.
    SemanticBudgetExceeded,
    /// The operational requirement does not fit an effective allowance, or
    /// none is proved (ruling C005, step 4; ruling C006, rules 2 to 4).
    OperationalRequirementExceeded {
        /// Why the requirement does not fit.
        reason: EchoOperationOperationalRequirementReasonV1,
    },
    /// The installed bounded-read grant does not authorize the whole declared
    /// `read_aperture` on the writer head's worldline (ruling C009,
    /// "Admission", step 4; reported after the C005 checks, ruling C007).
    ReadApertureUnauthorized {
        /// The declared aperture's digest
        /// ([`echo_operation_read_aperture_digest_v1`]).
        aperture_digest: Hash,
    },
}

/// Why a bounded read's operational requirement does not fit (ruling C006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationOperationalRequirementReasonV1 {
    /// No requirement is proved for the program (C005, "The meter boundary").
    NoProvedBound,
    /// `R`'s steps exceed the minimum of the delegated budget, the installed
    /// ceiling and the policy maximum (C006 rule 4).
    StepsShortfall,
    /// `R`'s allocation exceeds the installed ceiling (package and host).
    AllocatedBytesShortfall,
    /// `R`'s output exceeds the installed three-way output minimum.
    OutputBytesShortfall,
    /// `R`'s read count exceeds the installed ceiling (package and host).
    ReadsShortfall,
    /// `R`'s read bytes exceed the minimum of the delegated budget, the
    /// installed ceiling and the policy maximum.
    ReadBytesShortfall,
}

/// One structured invocation-admission refusal.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("{kind:?}: {detail}")]
pub struct EchoOperationInvocationAdmissionError {
    kind: EchoOperationInvocationAdmissionErrorKind,
    detail: String,
    /// An infrastructure interruption, not a refusal: the candidate stays
    /// pending (ruling C016; C007 class I).
    void: bool,
    /// The tag 10 cause byte for a code Table 72 gives causes (C016 N2
    /// rule 7); `None` for every other code.
    cause: Option<u8>,
}

impl EchoOperationInvocationAdmissionError {
    /// Whether admission was interrupted rather than refused: such a
    /// candidate stays pending and nothing terminal is recorded.
    pub(crate) const fn is_void(&self) -> bool {
        self.void
    }

    /// Returns the stable refusal category.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationInvocationAdmissionErrorKind {
        self.kind
    }

    /// The displayed detail the refusal carries.
    pub(crate) fn detail(&self) -> &str {
        &self.detail
    }

    /// The tag 10 cause byte (C016 Table 72), when the code has causes.
    pub(crate) const fn cause(&self) -> Option<u8> {
        self.cause
    }

    fn with_cause(mut self, cause: u8) -> Self {
        self.cause = Some(cause);
        self
    }
}

/// Why a delegated budget is refused (C016 Table 72, code 9), in the order
/// `budget_admission_v1` checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BudgetCause {
    /// The delegation exceeds the installed package ceiling.
    PackageCeiling = 1,
    /// The delegation exceeds the host policy's maximum.
    PolicyMaximum = 2,
    /// The delegation is below the program's minimum.
    ProgramMinimum = 3,
}

/// Why an Action has no execution path (C016 Table 72, code 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExecutionCause {
    /// The kind's admission is not implemented.
    #[allow(dead_code, reason = "flyingrobots/echo#1081 removed its only emitter")]
    KindNotImplemented = 1,
    /// An Action without a node anchor has no execution path.
    NoAnchor = 2,
    /// A profiled effect's installed admission policy has no effect host
    /// policy (C023 rule 3).
    NoEffectHostPolicy = 3,
}

/// The delegated-budget check of admission (C016 Table 72, code 9): the
/// package ceiling, then the host policy maximum, then the program minimum.
pub(crate) fn budget_admission_v1(
    installed: &InstalledEchoOperation,
    policy: EchoOperationInvocationAdmissionPolicy,
    delegated: EchoOperationBudgetV1,
) -> Result<(), BudgetCause> {
    if !delegated.fits_within(installed.budget_ceiling) {
        return Err(BudgetCause::PackageCeiling);
    }
    if !delegated.fits_within(policy.maximum_delegated_budget) {
        return Err(BudgetCause::PolicyMaximum);
    }
    if !installed.program.minimum_budget().fits_within(delegated) {
        return Err(BudgetCause::ProgramMinimum);
    }
    Ok(())
}

/// Opaque evidence that Echo admitted an installed, basis-bearing invocation.
#[derive(Clone, Debug)]
pub struct AdmittedEchoOperationInvocation {
    invocation: EchoOperationInvocation,
    invocation_id: EchoOperationInvocationIdV1,
    canonical_invocation_bytes: Vec<u8>,
    admission_policy_id: Hash,
    admission_id: EchoOperationInvocationAdmissionIdV1,
    installed_operation_id: InstalledEchoOperationIdV1,
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
    admission_policy: EchoOperationInvocationAdmissionPolicy,
    /// The grant a bounded read was admitted under (C009, "Admission");
    /// `None` for every other kind.
    bounded_read_grant: Option<EchoBoundedReadGrantV1>,
    /// The capabilities of the admitted grant, which evaluation checks before
    /// any step (ruling C009, "Evaluation"; C014 K3 step 4).
    read_capabilities: bounded_read::ReadCapabilities,
}

impl AdmittedEchoOperationInvocation {
    /// The canonical bytes of the bounded-read grant this invocation was
    /// admitted under, which evaluation and recording read (C009,
    /// "Admission"). `None` for every other invocation kind.
    #[must_use]
    pub fn bounded_read_grant_bytes(&self) -> Option<Vec<u8>> {
        self.bounded_read_grant
            .as_ref()
            .map(EchoBoundedReadGrantV1::to_canonical_bytes)
    }

    /// The identity of the grant this read was admitted under: the grant
    /// digest an admitted member carries (C016, Table 65). `None` for a
    /// kind whose admission takes no grant.
    #[must_use]
    pub fn bounded_read_grant_digest(&self) -> Option<Hash> {
        self.bounded_read_grant
            .as_ref()
            .map(EchoBoundedReadGrantV1::identity)
    }

    /// Whether this is a bounded read (`compiler-produced-bounded-read/v1`).
    pub(crate) fn is_bounded_read(&self) -> bool {
        self.invocation.kind == EchoOperationInvocationKind::BoundedRead
    }

    /// The evaluation authority this invocation was admitted with, which
    /// recovery prepares a re-admitted member under (#1289).
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn admitted_evaluation_authority(&self) -> &EchoOperationEvaluationAuthorityV1 {
        &self.evaluation_authority
    }

    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn is_edict_effect(&self) -> bool {
        self.invocation.kind == EchoOperationInvocationKind::EdictEffect
    }

    /// The bounded-read grant this invocation was admitted under, decoded.
    pub(crate) fn bounded_read_grant(&self) -> Option<&EchoBoundedReadGrantV1> {
        self.bounded_read_grant.as_ref()
    }

    /// The capabilities of the grant this invocation was admitted under.
    pub(crate) const fn read_capabilities(&self) -> bounded_read::ReadCapabilities {
        self.read_capabilities
    }

    /// This evidence holding `capabilities` in place of its grant's, so an
    /// evaluator test can vary the capability set alone.
    #[cfg(test)]
    pub(crate) fn holding(mut self, capabilities: bounded_read::ReadCapabilities) -> Self {
        self.read_capabilities = capabilities;
        self
    }

    pub(crate) fn is_owned_by(&self, authority: &EchoOperationEvaluationAuthorityV1) -> bool {
        self.evaluation_authority.same_owner(authority)
    }
    /// The invocation bound to this runtime owner's admission evidence.
    #[must_use]
    pub const fn invocation(&self) -> &EchoOperationInvocation {
        &self.invocation
    }

    pub(crate) const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.invocation.package_id
    }

    pub(crate) const fn evaluation_basis(&self) -> EchoOperationEvaluationBasisV1 {
        self.invocation.evaluation_basis
    }

    /// The scope of this Action's receipt entry on a worldline whose root
    /// warp is `root_warp`: the anchor of a fixed operation, and the
    /// synthetic `NodeKey { R, NodeId(I) }` of a bounded read (C006).
    pub(crate) fn settlement_scope(&self, root_warp: crate::WarpId) -> Option<NodeKey> {
        action_settlement_scope_v1(
            self.invocation.kind,
            self.invocation.node,
            self.invocation_id,
            root_warp,
        )
    }

    pub(crate) const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed_operation_id
    }

    pub(crate) const fn admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.admission_id
    }
}

/// What the host hands bounded-read admission (C009, "Admission"): the
/// installed grant whose identity equals the policy's, if any, and the
/// worldline of the writer head the Action was submitted to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoundedReadAdmissionAuthorityV1<'a> {
    pub(crate) grant: Option<&'a EchoBoundedReadGrantV1>,
    pub(crate) worldline: crate::WorldlineId,
}

/// The result of admitting one Action.
#[derive(Debug)]
pub(crate) enum EchoOperationActionAdmissionV1 {
    /// Admitted, with its evidence.
    Admitted(Box<AdmittedEchoOperationInvocation>),
    /// A bounded read with no installed grant matching the policy: skipped,
    /// pending without a code (C009, "A host without a matching grant").
    AwaitingGrant,
}

#[derive(Debug)]
enum StaticAdmissionV1<'a> {
    Ready {
        invocation: Box<EchoOperationInvocation>,
        installed: &'a InstalledEchoOperation,
        bounded_read_grant: Option<EchoBoundedReadGrantV1>,
    },
    AwaitingGrant,
    /// Recovery reached the attested check it stops at: every check before
    /// it passed (C016 N10, "Checks before the recorded one").
    ReachedAttested,
}

/// A check the log attests in a tag 10 record (C016 Table 71): recovery
/// does not re-evaluate it, but every reconstructable check before it must
/// pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttestedCheckV1 {
    /// Codes 7 and 8: the authority profile and grant of the admission
    /// policy, held in memory.
    Policy,
    /// Code 9 cause 2: the host policy's maximum delegated budget.
    PolicyMaximum,
    /// Code 15: the read aperture against the grant.
    Aperture,
}

/// How the admission checks run: live, under the host's policy and grant,
/// or in recovery, where the policy, the grant lookup and the aperture are
/// attested by the log and taken as passed, stopping at the attested check
/// a record names, if any.
#[derive(Clone, Copy, Debug)]
enum AdmissionModeV1<'g> {
    Live(Option<BoundedReadAdmissionAuthorityV1<'g>>),
    Recovery(Option<AttestedCheckV1>),
}

impl AdmissionModeV1<'_> {
    fn stops_at(self, check: AttestedCheckV1) -> bool {
        matches!(self, Self::Recovery(Some(stop)) if stop == check)
    }
}

pub(crate) fn admit_invocation_v1(
    installed: Option<&InstalledEchoOperation>,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    current_basis: EchoOperationEvaluationBasisV1,
    current_state: &WorldlineState,
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
    bounded_read: Option<BoundedReadAdmissionAuthorityV1<'_>>,
) -> Result<AdmittedEchoOperationInvocation, EchoOperationInvocationAdmissionError> {
    let StaticAdmissionV1::Ready {
        invocation,
        installed,
        bounded_read_grant,
    } = admit_invocation_static_v1(installed, policy, canonical_invocation_bytes, bounded_read)?
    else {
        // The direct route answers at once, so it cannot leave a read
        // pending until a grant arrives (C009): no installed grant matches
        // the policy.
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
            "no installed bounded-read grant matches the admission policy",
        ));
    };
    let invocation = *invocation;
    if invocation.evaluation_basis != current_basis {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "invocation does not name the current exact parent basis",
        ));
    }
    if invocation
        .evaluation_basis
        .application_basis
        .schema_identity
        != installed.application_basis_schema_identity
    {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "invocation application-basis schema differs from installed package",
        )
        .with_cause(1));
    }
    if let EchoOperationProgram::BoundedRead(program) = &installed.program {
        bounded_read_input_admission_v1(installed, program, &invocation)?;
        return Ok(build_admitted_invocation_v1(
            invocation,
            installed,
            policy,
            canonical_invocation_bytes,
            evaluation_authority,
            bounded_read_grant,
        ));
    }
    let current_application_basis =
        current_application_basis(installed, &invocation, current_state)?;
    if invocation.evaluation_basis.application_basis != current_application_basis {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "invocation application basis differs from Echo's current graph proposition",
        ));
    }
    Ok(build_admitted_invocation_v1(
        invocation,
        installed,
        policy,
        canonical_invocation_bytes,
        evaluation_authority,
        bounded_read_grant,
    ))
}

/// Admits the static installed meaning and runtime-owned authority for one
/// scheduler-bound executable-operation Action.
///
/// Exact basis freshness is deliberately deferred to private evaluation during
/// Tick construction. That lets an Action which was durably accepted at an
/// earlier basis reach the evaluator and receive a typed `BasisChanged`
/// obstruction instead of failing the host admission loop.
pub(crate) fn admit_action_invocation_v1(
    installed: Option<&InstalledEchoOperation>,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
    bounded_read: Option<BoundedReadAdmissionAuthorityV1<'_>>,
) -> Result<EchoOperationActionAdmissionV1, EchoOperationInvocationAdmissionError> {
    admit_action_invocation_mode_v1(
        installed,
        policy,
        canonical_invocation_bytes,
        evaluation_authority,
        AdmissionModeV1::Live(bounded_read),
    )
}

/// The checks of [`admit_action_invocation_v1`] in `mode`. In recovery,
/// `AwaitingGrant` means the attested check was reached.
fn admit_action_invocation_mode_v1(
    installed: Option<&InstalledEchoOperation>,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
    mode: AdmissionModeV1<'_>,
) -> Result<EchoOperationActionAdmissionV1, EchoOperationInvocationAdmissionError> {
    let StaticAdmissionV1::Ready {
        invocation,
        installed,
        bounded_read_grant,
    } = admit_invocation_static_mode_v1(installed, policy, canonical_invocation_bytes, mode)?
    else {
        return Ok(EchoOperationActionAdmissionV1::AwaitingGrant);
    };
    let invocation = *invocation;
    // An effect package without the profile's metadata names a missing
    // contract, not a missing execution path (ruling C017, condition 1).
    if installed
        .program
        .as_effect_program()
        .is_some_and(|effect| !effect.has_profile_metadata())
    {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::EffectProfileMetadataMissing,
            "the installed effect package carries no Ambyte effect profile metadata",
        ));
    }
    effect_tick_execution_v1(
        invocation.kind,
        invocation.node.is_some(),
        installed
            .program
            .as_effect_program()
            .is_some_and(crate::edict_effects::EffectProgram::has_profile_metadata),
        installed.admission_policy.effect_host_policy().is_some(),
    )
    .map_err(|detail| {
        let error = invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
            detail,
        );
        match execution_cause_v1(detail) {
            Some(cause) => error.with_cause(cause as u8),
            None => error,
        }
    })?;
    if invocation
        .evaluation_basis
        .application_basis
        .schema_identity
        != installed.application_basis_schema_identity
    {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "invocation application-basis schema differs from installed package",
        )
        .with_cause(1));
    }
    if let EchoOperationProgram::BoundedRead(program) = &installed.program {
        bounded_read_input_admission_v1(installed, program, &invocation)?;
    }
    Ok(EchoOperationActionAdmissionV1::Admitted(Box::new(
        build_admitted_invocation_v1(
            invocation,
            installed,
            policy,
            canonical_invocation_bytes,
            evaluation_authority,
            bounded_read_grant,
        ),
    )))
}

/// Recovery of one tag 10 record (C016 N10, Table 71 and Table 72):
/// re-evaluates the record's code through the writer's own admission
/// functions on the retained invocation bytes and `installed`, the
/// installation the invocation names at the record's log position (`None`
/// when none was installed before it). A reconstructable code must be the
/// one the writer would emit; an attested code (7, 8, 9 cause 2 and 15)
/// requires every reconstructable check before it to pass. The admission
/// policy, the grant lookup and the aperture are attested by the log and
/// taken as passed.
///
/// # Errors
///
/// The reason the writer would not have emitted the record.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn admission_refusal_recovers_v1(
    record: &AdmissionRefusalRecordV1,
    installed: Option<&InstalledEchoOperation>,
    invocation_bytes: &[u8],
) -> Result<(), &'static str> {
    let decodes = decode_invocation_route_v1(invocation_bytes).is_ok();
    // Code 1 has one cause: the inner invocation bytes do not decode.
    if record.code == 1 {
        return if decodes {
            Err("a MalformedInvocation record names an invocation that decodes")
        } else {
            Ok(())
        };
    }
    if !decodes {
        return Err("an invocation that does not decode is refused as code 1");
    }
    let stop = match (record.code, record.cause) {
        (7 | 8, _) => Some(AttestedCheckV1::Policy),
        (9, Some(2)) => Some(AttestedCheckV1::PolicyMaximum),
        (15, _) => Some(AttestedCheckV1::Aperture),
        _ => None,
    };
    // The policy is attested: recovery uses one that passes its checks.
    // Its maximum is unbounded; every code after the policy maximum check
    // attests that the delegation fits it, so the delegation-capped
    // allowances (`effective_allowances_v1`) are the writer's.
    let unbounded = EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX);
    let policy = match (
        installed,
        EchoOperationInvocation::from_canonical_bytes(invocation_bytes),
    ) {
        (Some(installed), Ok(invocation)) => EchoOperationInvocationAdmissionPolicy::new(
            installed.authority_profile_identity,
            invocation.authority_grant_identity,
            unbounded,
        ),
        // Static admission refuses before the policy is read.
        _ => EchoOperationInvocationAdmissionPolicy::new([0; 32], [0; 32], unbounded),
    };
    let verdict = admit_action_invocation_mode_v1(
        installed,
        policy,
        invocation_bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        AdmissionModeV1::Recovery(stop),
    );
    match (stop, verdict) {
        (Some(_), Ok(EchoOperationActionAdmissionV1::AwaitingGrant)) => Ok(()),
        (Some(_), _) => Err("a reconstructable check before the attested code fails"),
        (None, Ok(_)) => Err("the recorded check passes on recovery"),
        (None, Err(error)) if error.is_void() => {
            Err("the recorded check is interrupted on recovery, which records nothing")
        }
        (None, Err(error)) => {
            let derived = admission_refusal_record_v1(
                record.submission_id,
                record.ingress_id,
                &error,
                record.admission_policy_id,
                invocation_bytes,
                &[],
            )
            .ok_or("the writer records no tag 10 form for the refusal recovery derives")?;
            if (derived.code, derived.cause) == (record.code, record.cause) {
                Ok(())
            } else {
                Err("the recorded code or cause differs from the one recovery derives")
            }
        }
    }
}

impl EchoOperationInvocationKind {
    /// Whether this kind settles under the synthetic scope
    /// `NodeKey { R, NodeId(I) }` rather than an anchor: a bounded read
    /// (C006) and an effect (#1258).
    const fn has_synthetic_scope(self) -> bool {
        match self {
            Self::BoundedRead => true,
            #[cfg(feature = "trusted_runtime")]
            Self::EdictEffect => true,
            _ => false,
        }
    }
}

/// The keys an admitted effect Action reserves in a Tick (ruling C019 rule
/// 3), selected from its input; `None` for every other kind. Admission has
/// already refused an effect whose keys cannot be selected.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn tick_effect_keys_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: &AdmittedEchoOperationInvocation,
) -> Option<crate::edict_effects::DeclaredEffectKeys> {
    if admitted.invocation.kind != EchoOperationInvocationKind::EdictEffect {
        return None;
    }
    effect_sequence::reserve(installed?, &admitted.invocation).ok()
}

/// One admitted effect of a Tick's Action unit, before its effect pass.
#[cfg(feature = "trusted_runtime")]
pub(crate) struct TickEffectMemberV1<'a> {
    pub submission_id: Hash,
    pub ingress_id: Hash,
    pub scope: NodeKey,
    pub admitted: &'a AdmittedEchoOperationInvocation,
    /// The keys selected from the installed package; `None` when the
    /// package changed or left since admission.
    pub keys: Option<crate::edict_effects::DeclaredEffectKeys>,
}

/// The coordinator's effect pass for one Action unit (ruling C021; #1258):
/// one selection pass over the fixed candidates and the effects in ingress
/// order, the same pure `plan_v1` settlement runs, then the evaluation of
/// exactly the selected effects on the frozen parent. Returns each effect
/// as a settlement candidate; settlement decides coverage, capacity and the
/// abort.
///
/// # Errors
///
/// `EffectHostAllocationFailed` when a selected effect's evaluation hits a
/// host allocation failure: the Tick stops with nothing decided.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn run_tick_effect_pass_v1(
    engine: &crate::Engine,
    frontier: &crate::WorldlineFrontier,
    parent: &crate::coordinator::EchoOperationFrontierBasisV1,
    candidates: &[SchedulerEchoOperationCandidateV1],
    effects: Vec<TickEffectMemberV1<'_>>,
) -> Result<Vec<SchedulerEchoOperationCandidateV1>, EchoOperationCommitErrorV1> {
    effect_pass_v1(
        |package_id| engine.installed_echo_operation_package(package_id),
        engine.echo_operation_policy_id(),
        frontier,
        |application_basis| parent.evaluation_basis(application_basis),
        candidates,
        effects,
    )
}

/// The effect pass of [`run_tick_effect_pass_v1`] over an installation
/// lookup and the parent's evaluation basis. The writer's Tick runs it on
/// the engine's packages; recovery runs it on the log's installations at
/// an attempt's reconstructed parent, so both select and evaluate alike
/// (flyingrobots/echo#1289).
///
/// # Errors
///
/// As [`run_tick_effect_pass_v1`].
#[cfg(feature = "trusted_runtime")]
pub(crate) fn effect_pass_v1<'i>(
    installed: impl Fn(EchoOperationPackageIdV1) -> Option<&'i InstalledEchoOperation>,
    policy_id: u32,
    frontier: &crate::WorldlineFrontier,
    parent_basis: impl Fn(EchoOperationApplicationBasisV1) -> EchoOperationEvaluationBasisV1,
    candidates: &[SchedulerEchoOperationCandidateV1],
    effects: Vec<TickEffectMemberV1<'_>>,
) -> Result<Vec<SchedulerEchoOperationCandidateV1>, EchoOperationCommitErrorV1> {
    enum Member<'a> {
        Candidate(&'a SchedulerEchoOperationCandidateV1),
        Effect(usize),
    }
    let mut members = candidates
        .iter()
        .map(|candidate| (candidate.ingress_id, Member::Candidate(candidate)))
        .chain(
            effects
                .iter()
                .enumerate()
                .map(|(index, effect)| (effect.ingress_id, Member::Effect(index))),
        )
        .collect::<Vec<_>>();
    members.sort_by_key(|(ingress, _)| *ingress);
    // A changed package's effect holds nothing and is refused alone.
    let no_keys = crate::edict_effects::DeclaredEffectKeys::default();
    // Exact basis (D2, O4): an effect whose claimed basis is not the frozen
    // parent is refused stale before it reserves keys or is evaluated, as
    // `prepare_operation_v1` refuses a stale bounded read; it is never
    // rebased onto the current parent (#1258 review, P1).
    let stale = effects
        .iter()
        .map(|effect| {
            let claimed = effect.admitted.evaluation_basis();
            (claimed != parent_basis(claimed.application_basis()))
                .then(|| claimed.identity().as_hash())
        })
        .collect::<Vec<_>>();
    let inputs = members
        .iter()
        .map(|(_, member)| match member {
            Member::Candidate(candidate) => settlement::selection_input_v1(&candidate.preparation),
            Member::Effect(index) if stale[*index].is_some() => {
                settlement::SelectionInputV1::Decided
            }
            Member::Effect(index) => settlement::SelectionInputV1::Effect(
                effects[*index].keys.as_ref().unwrap_or(&no_keys),
            ),
        })
        .collect::<Vec<_>>();
    let plan = settlement::plan_v1(
        &inputs,
        ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1,
        ACTION_BATCH_BLOCKER_EVIDENCE_LIMIT_V1,
        ACTION_BATCH_OPERATION_LIMIT_V1,
    );
    let mut results = vec![None; effects.len()];
    for ((_, member), decision) in members.iter().zip(&plan.decisions) {
        let Member::Effect(index) = member else {
            continue;
        };
        let effect = &effects[*index];
        let result = match (stale[*index], decision) {
            (Some(claimed), _) => EffectTickResultV1::stale(claimed),
            (None, settlement::SelectionDecisionV1::EffectDeferred(_)) => {
                EffectTickResultV1::Deferred
            }
            (None, _) => effect_tick::evaluate_tick_effect_v1(
                frontier,
                installed(effect.admitted.package_id()).filter(|_| effect.keys.is_some()),
                effect.admitted,
                effect.keys.as_ref().unwrap_or(&no_keys),
                parent_basis(effect.admitted.evaluation_basis().application_basis()),
                policy_id,
            )?,
        };
        results[*index] = Some(result);
    }
    Ok(effects
        .into_iter()
        .zip(results)
        .filter_map(|(effect, result)| {
            let result = result?;
            Some(SchedulerEchoOperationCandidateV1 {
                submission_id: effect.submission_id,
                ingress_id: effect.ingress_id,
                scope: effect.scope,
                rule_id: effect.admitted.installed_operation_id().as_hash(),
                preparation: mislabelled(effect.admitted).unwrap_or_else(|| {
                    EchoOperationPreparationV1::Effect(Box::new(effect_preparation_v1(
                        effect.admitted,
                        effect.keys.unwrap_or_default(),
                        result,
                    )))
                }),
            })
        })
        .collect())
}

/// Whether an Action of `kind` has an execution path in a Tick. A fixed
/// operation needs its anchor; a bounded read has none. An effect executes
/// only when its package carries the effect profile and its installed
/// admission policy names an effect host policy (ruling C023 rule 3); every
/// other unanchored Action has no execution path.
fn effect_tick_execution_v1(
    kind: EchoOperationInvocationKind,
    anchored: bool,
    profiled: bool,
    has_effect_host_policy: bool,
) -> Result<(), &'static str> {
    #[cfg(not(feature = "trusted_runtime"))]
    let _ = (profiled, has_effect_host_policy);
    match kind {
        EchoOperationInvocationKind::BoundedRead => Ok(()),
        #[cfg(feature = "trusted_runtime")]
        EchoOperationInvocationKind::EdictEffect if profiled && !has_effect_host_policy => {
            Err(NO_EFFECT_HOST_POLICY_DETAIL)
        }
        #[cfg(feature = "trusted_runtime")]
        EchoOperationInvocationKind::EdictEffect if profiled => Ok(()),
        _ if anchored => Ok(()),
        _ => Err(NO_ANCHOR_EXECUTION_DETAIL),
    }
}

/// The detail of the one `effect_tick_execution_v1` refusal Table 72 gives a
/// cause: an Action with no anchor and no other execution path.
const NO_ANCHOR_EXECUTION_DETAIL: &str = "authored-effect Action execution is not implemented";

/// The detail of the C023 rule 3 refusal: a profiled effect whose installed
/// admission policy has no effect host policy (Table 72, code 3 cause 3).
const NO_EFFECT_HOST_POLICY_DETAIL: &str =
    "the installed effect's admission policy has no effect host policy (C023 rule 3)";

/// The typed cause of an `effect_tick_execution_v1` refusal (Table 72,
/// code 3): an Action with no anchor and no other execution path is cause
/// 2, and a profiled effect with no effect host policy is cause 3.
fn execution_cause_v1(detail: &str) -> Option<ExecutionCause> {
    match detail {
        NO_ANCHOR_EXECUTION_DETAIL => Some(ExecutionCause::NoAnchor),
        NO_EFFECT_HOST_POLICY_DETAIL => Some(ExecutionCause::NoEffectHostPolicy),
        _ => None,
    }
}

/// Step A, then for a bounded read the grant skip, the C005 checks and the
/// aperture check, in C009's order ("Admission"). `bounded_read` is `None`
/// on the direct route, which has no writer head and no installed grant.
fn admit_invocation_static_v1<'a>(
    installed: Option<&'a InstalledEchoOperation>,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    bounded_read: Option<BoundedReadAdmissionAuthorityV1<'_>>,
) -> Result<StaticAdmissionV1<'a>, EchoOperationInvocationAdmissionError> {
    admit_invocation_static_mode_v1(
        installed,
        policy,
        canonical_invocation_bytes,
        AdmissionModeV1::Live(bounded_read),
    )
}

/// The static checks of [`admit_invocation_static_v1`] in `mode`.
fn admit_invocation_static_mode_v1<'a>(
    installed: Option<&'a InstalledEchoOperation>,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    mode: AdmissionModeV1<'_>,
) -> Result<StaticAdmissionV1<'a>, EchoOperationInvocationAdmissionError> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
        .map_err(|error| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                error.to_string(),
            )
        })?;
    let installed = installed.ok_or_else(|| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::OperationUnavailable,
            "claimed executable operation package is not installed",
        )
    })?;
    if invocation.operation_coordinate != *installed.operation_coordinate {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::OperationCoordinateMismatch,
            "invocation operation coordinate differs from installed package",
        ));
    }
    if !installed.program.accepts_invocation_kind(invocation.kind) {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::OperationProfileMismatch,
            "invocation schema differs from the installed program profile",
        ));
    }
    invocation
        .validate_input_contract(
            &installed.program,
            installed.application_result_projection.as_deref(),
        )
        .map_err(|error| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch,
                error.to_string(),
            )
            .with_cause(1)
        })?;
    if mode.stops_at(AttestedCheckV1::Policy) {
        return Ok(StaticAdmissionV1::ReachedAttested);
    }
    if policy.authority_profile_identity != installed.authority_profile_identity {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::AuthorityProfileMismatch,
            "runtime authority profile differs from installed package",
        ));
    }
    if invocation.authority_grant_identity != policy.authority_grant_identity {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch,
            "invocation authority grant was not admitted by runtime policy",
        ));
    }
    let budget = budget_admission_v1(installed, policy, invocation.delegated_budget);
    // A recorded policy-maximum refusal attests the policy comparison only:
    // the package ceiling before it is re-evaluated (C016 Table 72).
    if mode.stops_at(AttestedCheckV1::PolicyMaximum) && budget != Err(BudgetCause::PackageCeiling) {
        return Ok(StaticAdmissionV1::ReachedAttested);
    }
    budget.map_err(|cause| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BudgetExceeded,
            "delegated budget is below the program minimum or exceeds an admitted ceiling",
        )
        .with_cause(cause as u8)
    })?;
    let bounded_read_grant = if let EchoOperationProgram::BoundedRead(program) = &installed.program
    {
        let grant = match mode {
            AdmissionModeV1::Live(bounded_read) => {
                let Some((grant, worldline)) = bounded_read.and_then(|authority| {
                    authority.grant.map(|grant| (grant, authority.worldline))
                }) else {
                    return Ok(StaticAdmissionV1::AwaitingGrant);
                };
                Some((grant, worldline))
            }
            // A tag 10 record attests that a matching grant was present
            // (C016 N10, "Checks before the recorded one").
            AdmissionModeV1::Recovery(_) => None,
        };
        admit_bounded_read_v1(&invocation, program, policy)?;
        let aperture = invocation.read_aperture().ok_or_else(|| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                "bounded-read invocation has no read aperture",
            )
        })?;
        if mode.stops_at(AttestedCheckV1::Aperture) {
            return Ok(StaticAdmissionV1::ReachedAttested);
        }
        // In recovery the aperture check is attested: the grant is not
        // retained in a refusal record (C016 Table 71, code 15).
        match grant {
            Some((grant, worldline)) => {
                authorize_read_aperture_v1(grant, &worldline, aperture)
                    .map_err(|kind| invocation_admission_error(kind, "read aperture refused"))?;
                Some(grant.clone())
            }
            None => None,
        }
    } else {
        None
    };
    if let Some(effect) = installed.program.as_effect_program() {
        admit_effect_profile_v1(&invocation, effect.effect_profile())?;
        if installed.admission_policy.sequence.is_some() {
            effect_sequence::reserve(installed, &invocation)?;
        }
    }
    Ok(StaticAdmissionV1::Ready {
        invocation: Box::new(invocation),
        installed,
        bounded_read_grant,
    })
}

/// The effect profile's admission (ruling C018 rule 2; C022 rule 4): `B`
/// exactly when the package carries `effect_profile`; then the tariff
/// checks and `U <= B` in C005's order; then the declared keys must be
/// selectable from the input alone (C019 rule 3), before any evaluation.
fn admit_effect_profile_v1(
    invocation: &EchoOperationInvocation,
    profile: Option<&crate::edict_effects::EffectProfileV1>,
) -> Result<(), EchoOperationInvocationAdmissionError> {
    let Some(profile) = profile else {
        return if invocation.effect_budget.is_some() {
            Err(invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                "an effect invocation carries a semantic budget its package does not profile",
            ))
        } else {
            Ok(())
        };
    };
    let budget = invocation.effect_budget.as_ref().ok_or_else(|| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
            "an effect invocation under the Ambyte profile has no semantic budget",
        )
    })?;
    let crate::edict_effects::EffectBoundV1::Constant { units: bound } = profile.bound();
    effect_semantic_admission_v1(profile.tariff(), budget.tariff(), budget.units(), bound)
        .map_err(|kind| invocation_admission_error(kind, "semantic budget refused"))?;
    let input = invocation.application_input_bytes().ok_or_else(|| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch,
            "an effect invocation has no application input",
        )
        .with_cause(1)
    })?;
    profile.declaration().select(input).map_err(|_| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::EffectKeysUnavailable,
            "the declared keys cannot be selected from the invocation input",
        )
    })?;
    Ok(())
}

/// C005's checks with the effect profile's supported tariffs.
fn effect_semantic_admission_v1(
    package_tariff: &str,
    tariff: &str,
    units: u64,
    bound: u64,
) -> Result<(), EchoOperationInvocationAdmissionErrorKind> {
    if !crate::edict_effects::EFFECT_PROFILE_TARIFFS_V1.contains(&package_tariff) {
        return Err(EchoOperationInvocationAdmissionErrorKind::UnsupportedTariff);
    }
    if tariff != package_tariff {
        return Err(EchoOperationInvocationAdmissionErrorKind::TariffMismatch);
    }
    if bound > units {
        return Err(EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded);
    }
    Ok(())
}

/// The checks of ruling C005 that follow step A for a bounded read, in its
/// order of computation, which ruling C007 makes the reported precedence:
/// tariff support, tariff equality, `U <= B`, then the operational
/// requirement. `U` is the installed, verified bound (ruling C015, rule 6);
/// admission never computes it.
fn admit_bounded_read_v1(
    invocation: &EchoOperationInvocation,
    program: &EchoOperationBoundedReadProgramV1,
    policy: EchoOperationInvocationAdmissionPolicy,
) -> Result<(), EchoOperationInvocationAdmissionError> {
    let budget = invocation.semantic_budget().ok_or_else(|| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
            "bounded-read invocation has no semantic budget",
        )
    })?;
    semantic_admission_v1(
        program.semantic_tariff(),
        budget.tariff(),
        budget.units(),
        program.semantic_bound(),
    )
    .map_err(|kind| invocation_admission_error(kind, "semantic budget refused"))?;
    // `R` is proved only for a program of the retained shape (the
    // derivation of flyingrobots/echo#1080); a package the read decoder
    // refuses here has no proved requirement either.
    let requirement =
        crate::edict_read::retained_read_shape(program.package_bytes(), program.package_digest())
            .ok()
            .flatten()
            .and_then(operational_requirement_v1)
            .or_else(|| {
                // Two or more reads: the same derivation, applied by the
                // meter's own charging rule to the program's input record.
                crate::edict_read::straight_line_read_shape(
                    program.package_bytes(),
                    program.package_digest(),
                )
                .ok()
                .flatten()
                .and_then(|shape| shape.requirement())
                .map(|r| {
                    EchoOperationBoundedReadCeilingsV1::new(
                        r.steps,
                        r.allocated_bytes,
                        r.output_bytes,
                        r.reads,
                        r.read_bytes,
                    )
                })
            });
    let allowances = effective_allowances_v1(
        invocation.delegated_budget,
        program.ceilings(),
        policy.maximum_delegated_budget,
    );
    operational_admission_v1(requirement, allowances).map_err(|reason| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::OperationalRequirementExceeded { reason },
            "the operational requirement does not fit, or none is proved",
        )
    })
}

/// `R` of the standalone evaluator for the retained shape with read maximum
/// `M` and `expected` maximum `E` (Table 31g): steps 67, allocation
/// `3,588 + 4M + 4E`, output `h(M) + M`, one read and `M` read bytes. `None`
/// when a component overflows, which leaves no proved requirement.
fn operational_requirement_v1(
    shape: crate::edict_read::RetainedReadShape,
) -> Option<EchoOperationBoundedReadCeilingsV1> {
    let m = shape.read_max_bytes;
    let e = shape.expected_max_bytes;
    let allocated = m
        .checked_mul(4)?
        .checked_add(e.checked_mul(4)?)?
        .checked_add(3_588)?;
    let output = canonical_bytes_head_len_v1(m).checked_add(m)?;
    Some(EchoOperationBoundedReadCeilingsV1::new(
        67, allocated, output, 1, m,
    ))
}

/// `h(n)`: the length of a canonical CBOR byte-string head (Table 31f).
const fn canonical_bytes_head_len_v1(n: u64) -> u64 {
    if n < 24 {
        1
    } else if n <= 0xff {
        2
    } else if n <= 0xffff {
        3
    } else if n <= 0xffff_ffff {
        5
    } else {
        9
    }
}

/// The effective allowances of C006 rule 4. The installed ceilings are
/// already the minimum of the package's and the host's (installation), and
/// the installed output ceiling is already the three-way output minimum;
/// steps and read bytes also take the delegated budget and policy maximum.
fn effective_allowances_v1(
    delegated: EchoOperationBudgetV1,
    installed: EchoOperationBoundedReadCeilingsV1,
    maximum: EchoOperationBudgetV1,
) -> EchoOperationBoundedReadCeilingsV1 {
    EchoOperationBoundedReadCeilingsV1::new(
        delegated
            .steps()
            .min(installed.steps())
            .min(maximum.steps()),
        installed.allocated_bytes(),
        installed.output_bytes(),
        installed.reads(),
        delegated
            .read_bytes()
            .min(installed.read_bytes())
            .min(maximum.read_bytes()),
    )
}

/// C005 step 4: with no proved requirement, `NoProvedBound`; otherwise the
/// first component of `R`, in rule 6's ceiling order, that exceeds its
/// allowance. `R` is never compared with `U` or `B` (C008).
fn operational_admission_v1(
    requirement: Option<EchoOperationBoundedReadCeilingsV1>,
    allowances: EchoOperationBoundedReadCeilingsV1,
) -> Result<(), EchoOperationOperationalRequirementReasonV1> {
    use EchoOperationOperationalRequirementReasonV1 as Reason;
    let Some(requirement) = requirement else {
        return Err(Reason::NoProvedBound);
    };
    let checks = [
        (
            requirement.steps(),
            allowances.steps(),
            Reason::StepsShortfall,
        ),
        (
            requirement.allocated_bytes(),
            allowances.allocated_bytes(),
            Reason::AllocatedBytesShortfall,
        ),
        (
            requirement.output_bytes(),
            allowances.output_bytes(),
            Reason::OutputBytesShortfall,
        ),
        (
            requirement.reads(),
            allowances.reads(),
            Reason::ReadsShortfall,
        ),
        (
            requirement.read_bytes(),
            allowances.read_bytes(),
            Reason::ReadBytesShortfall,
        ),
    ];
    for (required, allowed, reason) in checks {
        if required > allowed {
            return Err(reason);
        }
    }
    Ok(())
}

#[cfg(test)]
mod operational_admission_tests {
    use super::{
        operational_admission_v1, EchoOperationBoundedReadCeilingsV1 as Ceilings,
        EchoOperationOperationalRequirementReasonV1 as Reason,
    };

    const OPEN: Ceilings = Ceilings::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);

    /// flyingrobots/echo#1081 `out_of_domain_program_is_refused_no_proved_bound`
    /// at the internal boundary: a program whose shape the derivation does
    /// not cover (for example one extra input field,
    /// `edict_read::requirement_tests::an_extra_input_field_leaves_the_shape`)
    /// has no requirement and is refused even with unbounded allowances.
    #[test]
    fn out_of_domain_program_is_refused_no_proved_bound() {
        assert_eq!(
            operational_admission_v1(None, OPEN),
            Err(Reason::NoProvedBound)
        );
    }
}

const READ_APERTURE_DIGEST_DOMAIN: &[u8] = b"echo:bounded-read-aperture:v1\0";

/// The digest of a declared read aperture, the evidence of
/// `ReadApertureUnauthorized`: BLAKE3 over the domain
/// `echo:bounded-read-aperture:v1\0`, the entry count as a little-endian
/// `u64`, then each entry's warp id and node id bytes in canonical order.
#[must_use]
pub fn echo_operation_read_aperture_digest_v1(aperture: &EchoOperationReadApertureV1) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(READ_APERTURE_DIGEST_DOMAIN);
    let count = u64::try_from(aperture.entries().len()).unwrap_or(u64::MAX);
    hasher.update(&count.to_le_bytes());
    for key in aperture.entries() {
        hasher.update(&key.warp_id.0);
        hasher.update(&key.local_id.0);
    }
    hasher.finalize().into()
}

#[cfg(test)]
use echo_operation_read_aperture_digest_v1 as read_aperture_digest_v1;

/// C009 "Admission", step 4, at its own boundary: `grant` is the admitted
/// grant and `worldline` the writer head's.
fn authorize_read_aperture_v1(
    grant: &EchoBoundedReadGrantV1,
    worldline: &crate::WorldlineId,
    aperture: &EchoOperationReadApertureV1,
) -> Result<(), EchoOperationInvocationAdmissionErrorKind> {
    if !grant.authorizes_aperture(worldline, aperture.entries()) {
        return Err(
            EchoOperationInvocationAdmissionErrorKind::ReadApertureUnauthorized {
                aperture_digest: echo_operation_read_aperture_digest_v1(aperture),
            },
        );
    }
    Ok(())
}

/// C005 steps 1 to 3: the installed bound's tariff `package_tariff` must be
/// supported, the invocation's `tariff` must equal it, and the bound must
/// not exceed `units`. There is no scaling factor.
fn semantic_admission_v1(
    package_tariff: &str,
    tariff: &str,
    units: u64,
    bound: u64,
) -> Result<(), EchoOperationInvocationAdmissionErrorKind> {
    if package_tariff != echo_edict_semantic_bound::AMBYTE_TARIFF_2 {
        return Err(EchoOperationInvocationAdmissionErrorKind::UnsupportedTariff);
    }
    if tariff != package_tariff {
        return Err(EchoOperationInvocationAdmissionErrorKind::TariffMismatch);
    }
    if bound > units {
        return Err(EchoOperationInvocationAdmissionErrorKind::SemanticBudgetExceeded);
    }
    Ok(())
}

#[cfg(test)]
mod semantic_admission_tests {
    use super::{semantic_admission_v1, EchoOperationInvocationAdmissionErrorKind as Kind};

    const T: &str = "ambyte-tariff/2";

    /// C005 Table 26, last row, at the internal boundary: an installed bound
    /// under an unsupported tariff cannot be installed (C015 rule 5), so only
    /// a constructed admitted package reaches check 1, which precedes
    /// equality even when both tariffs agree.
    #[test]
    fn unsupported_package_tariff_is_refused_first() {
        assert_eq!(
            semantic_admission_v1("ambyte-oracle-tariff/1", "ambyte-oracle-tariff/1", 0, 1),
            Err(Kind::UnsupportedTariff)
        );
    }

    #[test]
    fn bound_equal_to_budget_passes_and_one_above_is_refused() {
        assert_eq!(semantic_admission_v1(T, T, 9, 9), Ok(()));
        assert_eq!(
            semantic_admission_v1(T, T, 8, 9),
            Err(Kind::SemanticBudgetExceeded)
        );
    }
}

fn build_admitted_invocation_v1(
    invocation: EchoOperationInvocation,
    installed: &InstalledEchoOperation,
    policy: EchoOperationInvocationAdmissionPolicy,
    canonical_invocation_bytes: &[u8],
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
    bounded_read_grant: Option<EchoBoundedReadGrantV1>,
) -> AdmittedEchoOperationInvocation {
    let invocation_id = EchoOperationInvocationIdV1(domain_hash(
        INVOCATION_ID_DOMAIN,
        canonical_invocation_bytes,
    ));
    let admission_policy_id = policy.identity();
    let installed_operation_id = installed.installed_operation_id;
    let evaluation_basis_id = invocation.evaluation_basis.identity();
    AdmittedEchoOperationInvocation {
        invocation,
        invocation_id,
        canonical_invocation_bytes: canonical_invocation_bytes.to_vec(),
        admission_policy_id,
        admission_id: invocation_admission_id(
            installed_operation_id,
            invocation_id,
            admission_policy_id,
            evaluation_basis_id,
        ),
        installed_operation_id,
        evaluation_authority,
        admission_policy: policy,
        // Evaluation reads the capabilities of the grant admission used
        // (C009, "Admission" and "Evaluation"); without a grant, none.
        read_capabilities: bounded_read_grant
            .as_ref()
            .map_or_else(bounded_read::ReadCapabilities::none, |grant| {
                grant.read_capabilities()
            }),
        bounded_read_grant,
    }
}

/// The application basis a durably admitted Action is checked against when
/// its parent state is reconstructed. A bounded read's is its authored
/// selection (`bounded_read_selected_basis_v1`, ruling C016 N10).
fn recorded_application_basis(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    state: &WorldlineState,
) -> Result<EchoOperationApplicationBasisV1, EchoOperationInvocationAdmissionError> {
    if let EchoOperationProgram::BoundedRead(program) = &installed.program {
        return bounded_read_selected_basis_v1(installed, program, invocation);
    }
    current_application_basis(installed, invocation, state)
}

/// The one application-basis selection of a bounded read (ruling C016 N10;
/// tariff decision, "Invocation unpacking and basis selection"): the
/// installed schema and the 32 bytes the package's authored basis
/// expression selects from the canonical input (`address.nodeId` for the
/// retained package). Admission and recovery both compare it with the
/// frozen basis; the exact causal basis is a separate check.
pub(crate) fn bounded_read_selected_basis_v1(
    installed: &InstalledEchoOperation,
    program: &EchoOperationBoundedReadProgramV1,
    invocation: &EchoOperationInvocation,
) -> Result<EchoOperationApplicationBasisV1, EchoOperationInvocationAdmissionError> {
    let refused = |detail: &str| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            detail,
        )
    };
    let input = invocation
        .application_input_bytes
        .as_deref()
        .ok_or_else(|| refused("bounded-read application input is absent"))?;
    let value = crate::edict_read::select_application_basis(
        program.package_bytes(),
        program.package_digest(),
        input,
        bounded_read_selection_limits_v1(program),
    )
    .map_err(bounded_read_input_error_v1)?;
    Ok(EchoOperationApplicationBasisV1::new(
        installed.application_basis_schema_identity,
        value,
    ))
}

/// The limits basis selection runs under: the installed ceilings.
fn bounded_read_selection_limits_v1(
    program: &EchoOperationBoundedReadProgramV1,
) -> crate::edict_read::ReadLimits {
    let ceilings = program.ceilings();
    crate::edict_read::ReadLimits {
        evaluation: crate::edict_pure::EvaluationLimits {
            max_package_bytes: usize::MAX,
            max_input_bytes: usize::MAX,
            max_steps: ceilings.steps(),
            max_allocated_bytes: ceilings.allocated_bytes(),
            max_output_bytes: ceilings.output_bytes(),
        },
        max_reads: ceilings.reads(),
        max_read_bytes: ceilings.read_bytes(),
    }
}

/// Ruling C016: a projected field that is absent, of the wrong type or not
/// a 32-byte identity is a malformed record, `ApplicationInputMismatch`
/// (N10 rule 4 steps 2 and 3); an operational limit or a host allocation
/// failure interrupts the check and is void, never a refusal.
fn bounded_read_input_error_v1(
    error: crate::edict_read::ReadError,
) -> EchoOperationInvocationAdmissionError {
    use crate::edict_pure::EvaluationError as Eval;
    match error {
        crate::edict_read::ReadError::Evaluation(
            Eval::StepBudgetExceeded
            | Eval::AllocationBudgetExceeded
            | Eval::OutputBudgetExceeded
            | Eval::HostAllocationFailed,
        ) => EchoOperationInvocationAdmissionError {
            kind: EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
            detail: "bounded-read input admission was interrupted".to_owned(),
            void: true,
            cause: None,
        },
        _ => invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch,
            "bounded-read input selects no 32-byte application basis",
        )
        .with_cause(2),
    }
}

/// The shared admission check of ruling C016 N10 rule 4 for a bounded read,
/// after decoding (step 1): the installed input type (step 2), the basis
/// selection (step 3), the comparison with the invocation's claimed
/// application basis (step 4) and the authored input predicates (step 5),
/// in that order. Admission and recovery call this one function. The exact
/// causal basis is a separate check. An interruption at any step is void.
pub(crate) fn bounded_read_input_admission_v1(
    installed: &InstalledEchoOperation,
    program: &EchoOperationBoundedReadProgramV1,
    invocation: &EchoOperationInvocation,
) -> Result<(), EchoOperationInvocationAdmissionError> {
    bounded_read_input_check_v1(
        BoundedReadInputPackageV1 {
            package_bytes: program.package_bytes(),
            package_digest: program.package_digest(),
            limits: bounded_read_selection_limits_v1(program),
            schema_identity: installed.application_basis_schema_identity,
        },
        invocation,
    )
}

/// What the shared input check reads from the installation the record
/// names: the package bytes and digest the read decoder is pinned to, the
/// limits selection runs under and the installed basis schema.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoundedReadInputPackageV1<'a> {
    pub(crate) package_bytes: &'a [u8],
    pub(crate) package_digest: Hash,
    pub(crate) limits: crate::edict_read::ReadLimits,
    pub(crate) schema_identity: Hash,
}

/// The body of the shared input check (`bounded_read_input_admission_v1`):
/// N10 rule 4 steps 2 to 5 over one package and the retained invocation.
pub(crate) fn bounded_read_input_check_v1(
    package: BoundedReadInputPackageV1<'_>,
    invocation: &EchoOperationInvocation,
) -> Result<(), EchoOperationInvocationAdmissionError> {
    let claimed = invocation.evaluation_basis.application_basis;
    if claimed.schema_identity != package.schema_identity {
        return Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "invocation application-basis schema differs from installed package",
        )
        .with_cause(1));
    }
    let input = invocation
        .application_input_bytes
        .as_deref()
        .ok_or_else(|| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch,
                "bounded-read application input is absent",
            )
            .with_cause(1)
        })?;
    let verdict = crate::edict_read::admit_input(
        package.package_bytes,
        package.package_digest,
        input,
        &claimed.value_identity,
        package.limits,
    )
    .map_err(bounded_read_input_error_v1)?;
    match verdict {
        crate::edict_read::InputAdmission::Admitted => Ok(()),
        crate::edict_read::InputAdmission::Stale => Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            "selected application basis differs from the frozen basis",
        )
        .with_cause(2)),
        crate::edict_read::InputAdmission::PredicateFalse(coordinate) => {
            Err(invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch,
                format!("bounded-read input predicate {coordinate} is false"),
            )
            .with_cause(3))
        }
    }
}

fn current_application_basis(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    state: &WorldlineState,
) -> Result<EchoOperationApplicationBasisV1, EchoOperationInvocationAdmissionError> {
    let basis_mismatch = |detail| {
        invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
            detail,
        )
    };
    match installed.program {
        #[cfg(feature = "trusted_runtime")]
        EchoOperationProgram::EdictEffect(_) => invocation
            .effect_application_basis()
            .map_err(|_| basis_mismatch("effect application input is absent")),
        #[cfg(not(feature = "trusted_runtime"))]
        EchoOperationProgram::EdictEffect(_) => Err(invocation_admission_error(
            EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
            "effect publication validation grants no invocation authority",
        )),
        // A bounded read's application basis is its authored selection,
        // checked by `bounded_read_input_admission_v1`; it has no graph
        // proposition here.
        EchoOperationProgram::BoundedRead(ref program) => {
            bounded_read_selected_basis_v1(installed, program, invocation)
        }
        EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet { .. } => {
            let node = invocation
                .node
                .ok_or_else(|| basis_mismatch("fixed invocation has no anchor"))?;
            let store = state
                .store(&node.warp_id)
                .ok_or_else(|| basis_mismatch("application-basis warp is unavailable"))?;
            store
                .node(&node.local_id)
                .ok_or_else(|| basis_mismatch("application-basis node is unavailable"))?;
            let attachment = store
                .node_attachment(&node.local_id)
                .ok_or_else(|| basis_mismatch("application-basis attachment is unavailable"))?;
            let AttachmentValue::Atom(atom) = attachment else {
                return Err(basis_mismatch(
                    "application-basis attachment is not a canonical atom",
                ));
            };
            let atom_len = u64::try_from(atom.bytes.len()).map_err(|_| {
                invocation_admission_error(
                    EchoOperationInvocationAdmissionErrorKind::BudgetExceeded,
                    "application-basis attachment length exceeds the v1 budget domain",
                )
            })?;
            let required_read_bytes = 64_u64.checked_add(atom_len).ok_or_else(|| {
                invocation_admission_error(
                    EchoOperationInvocationAdmissionErrorKind::BudgetExceeded,
                    "application-basis read requirement overflowed",
                )
            })?;
            if required_read_bytes > invocation.delegated_budget.read_bytes {
                return Err(invocation_admission_error(
                    EchoOperationInvocationAdmissionErrorKind::BudgetExceeded,
                    "application-basis corroboration exceeds the delegated read budget",
                ));
            }
            Ok(echo_operation_anchored_node_application_basis_v1(
                node,
                atom.type_id,
                &atom.bytes,
            ))
        }
        EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent { .. } => {
            let node = invocation
                .node
                .ok_or_else(|| basis_mismatch("fixed invocation has no anchor"))?;
            let store = state
                .store(&node.warp_id)
                .ok_or_else(|| basis_mismatch("application-basis warp is unavailable"))?;
            let occupancy = EchoOperationAnchoredNodeOccupancyV1::from_presence(
                store.node(&node.local_id).is_some(),
                store.node_attachment(&node.local_id).is_some(),
            );
            Ok(echo_operation_anchored_node_creation_application_basis_v1(
                node, occupancy,
            ))
        }
    }
}

/// Whether an Action evaluated against an earlier basis may still commit on
/// `current_head` at `current_tick` under dependency-scoped validity (#837).
///
/// The Action keeps its origin basis; nothing here re-stamps it. Scoped
/// validity applies only where the evaluator establishes the Action's complete
/// dependency set:
///
/// - the same writer head, and an origin tick strictly before `current_tick`;
/// - a program whose reads are exactly its target node and alpha attachment,
///   with the target in the worldline's root warp, so that no portal on a
///   descent path is read;
/// - the application basis recomputed from `state` equals the one the Action
///   carries: the same value digest for compare-and-set, the same occupancy for
///   create-if-absent. The comparison is by value;
/// - an embedded observation, if any, was captured no later than the origin and
///   reads only root-warp nodes, so its reads are value dependencies that
///   execution re-checks against `state` and no portal is read for them.
///
/// The caller must also have verified that the origin basis names a retained
/// coordinate of the worldline's history; this function does not.
///
/// Anything else keeps the whole-frontier rule, and the caller obstructs it
/// with `BasisChanged`. `state` must be the state the Action commits onto.
pub(crate) fn scoped_action_basis_holds_v1(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    current_head: WriterHeadKey,
    current_tick: WorldlineTick,
    state: &WorldlineState,
) -> bool {
    let Some(node) = invocation.node else {
        return false;
    };
    let origin = &invocation.evaluation_basis;
    let supported = matches!(
        installed.program,
        EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet { .. }
            | EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent { .. }
    );
    supported
        && origin.writer_head == current_head
        && origin.worldline_tick < current_tick
        && node.warp_id == state.root().warp_id
        && invocation.observation.as_ref().is_none_or(|observation| {
            observation.basis().worldline_tick() <= origin.worldline_tick
                && observation
                    .readings()
                    .all(|(node, _)| node.warp_id == state.root().warp_id)
        })
        && current_application_basis(installed, invocation, state)
            .is_ok_and(|basis| basis == origin.application_basis)
}

/// Slots written by a worldline's entries from `from` (inclusive) to `to`
/// (exclusive): each patch's declared `out_slots` and every slot its ops
/// write. `None` when one of those entries has no replay patch, or changes a
/// whole warp instance, and its writes are therefore unknown.
pub(crate) fn echo_operation_written_slots_v1(
    provenance: &crate::provenance_store::ProvenanceService,
    worldline_id: crate::WorldlineId,
    from: WorldlineTick,
    to: WorldlineTick,
) -> Option<BTreeSet<crate::tick_patch::SlotId>> {
    let mut written = Some(BTreeSet::new());
    extend_echo_operation_written_slots_v1(provenance, worldline_id, &mut written, from, to);
    written
}

/// Adds the slots written by entries `from..to` to `written`, which becomes
/// `None` once any entry's writes are unknown.
pub(crate) fn extend_echo_operation_written_slots_v1(
    provenance: &crate::provenance_store::ProvenanceService,
    worldline_id: crate::WorldlineId,
    written: &mut Option<BTreeSet<crate::tick_patch::SlotId>>,
    from: WorldlineTick,
    to: WorldlineTick,
) {
    use crate::provenance_store::ProvenanceStore as _;

    for tick in from.as_u64()..to.as_u64() {
        let Some(slots) = written.as_mut() else {
            return;
        };
        match provenance
            .entry(worldline_id, WorldlineTick::from_raw(tick))
            .ok()
            .and_then(|entry| entry.patch)
        {
            // `out_slots` is the declared write set; a write outside every
            // footprint (runtime-ingress materialization) appears only in the
            // ops. An instance-level op makes the writes unknown.
            Some(patch) => {
                slots.extend(patch.out_slots);
                if !patch.ops.iter().all(|op| op.extend_written_slots(slots)) {
                    *written = None;
                }
            }
            None => *written = None,
        }
    }
}

/// Whether the origin an Action claims is corroborated by retained history,
/// as dependency-scoped validity (#837) requires before it compares values at
/// the parent.
///
/// - The origin names a coordinate history actually holds: the entry before
///   its tick (commit id, global tick, state root), or the initial boundary at
///   genesis.
/// - `written`, the slots written between the origin and the parent (from
///   [`echo_operation_written_slots_v1`]), contains neither the node nor the
///   alpha slot of the target or of any observed node. A claim that holds at the
///   parent then held at the origin too. `None`, unknown writes, corroborates
///   nothing.
///
/// A value that changed and was restored therefore does not corroborate; such
/// an Action keeps the whole-frontier rule. Callers compute `written` once per
/// origin and share it, so a queue of Actions from one origin does not rescan
/// history per Action.
pub(crate) fn echo_operation_origin_corroborated_v1(
    provenance: &crate::provenance_store::ProvenanceService,
    invocation: &EchoOperationInvocation,
    written: Option<&BTreeSet<crate::tick_patch::SlotId>>,
) -> bool {
    use crate::provenance_store::ProvenanceStore as _;

    let Some(written) = written else {
        return false;
    };
    let origin = invocation.evaluation_basis;
    let worldline_id = origin.writer_head.worldline_id;
    let retained = match origin.worldline_tick.as_u64().checked_sub(1) {
        None => {
            origin.commit_global_tick.is_none()
                && provenance
                    .initial_boundary_hash(worldline_id)
                    .is_ok_and(|root| root == origin.state_root)
                && origin.commit_id == genesis_commit_id(origin.writer_head, origin.state_root)
        }
        Some(tip) => provenance
            .entry(worldline_id, WorldlineTick::from_raw(tip))
            .is_ok_and(|entry| {
                Some(entry.commit_global_tick) == origin.commit_global_tick
                    && entry.expected.commit_hash == origin.commit_id
                    && entry.expected.state_root == origin.state_root
            }),
    };
    let untouched = |node: NodeKey| {
        !written.contains(&crate::tick_patch::SlotId::Node(node))
            && !written.contains(&crate::tick_patch::SlotId::Attachment(
                AttachmentKey::node_alpha(node),
            ))
    };
    retained
        && invocation.node.is_some_and(untouched)
        && invocation
            .observation
            .as_ref()
            .is_none_or(|observation| observation.readings().all(|(node, _)| untouched(node)))
}

/// [`echo_operation_origin_corroborated_v1`] for an admitted Action.
pub(crate) fn admitted_origin_corroborated_v1(
    provenance: &crate::provenance_store::ProvenanceService,
    admitted: &AdmittedEchoOperationInvocation,
    written: Option<&BTreeSet<crate::tick_patch::SlotId>>,
) -> bool {
    echo_operation_origin_corroborated_v1(provenance, &admitted.invocation, written)
}

/// [`echo_operation_origin_corroborated_v1`] for a recovered canonical
/// invocation.
pub(crate) fn recovered_origin_corroborated_v1(
    provenance: &crate::provenance_store::ProvenanceService,
    canonical_invocation_bytes: &[u8],
    written: Option<&BTreeSet<crate::tick_patch::SlotId>>,
) -> bool {
    EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).is_ok_and(
        |invocation| echo_operation_origin_corroborated_v1(provenance, &invocation, written),
    )
}

/// [`scoped_action_basis_holds_v1`] for a recovered canonical invocation.
pub(crate) fn scoped_action_basis_holds_for_bytes_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    current_head: WriterHeadKey,
    current_tick: WorldlineTick,
    state: &WorldlineState,
) -> bool {
    EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).is_ok_and(
        |invocation| {
            scoped_action_basis_holds_v1(installed, &invocation, current_head, current_tick, state)
        },
    )
}

pub(crate) fn action_application_basis_matches_state_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    state: &WorldlineState,
) -> Result<bool, EchoOperationInvocationAdmissionError> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
        .map_err(|error| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                error.to_string(),
            )
        })?;
    Ok(recorded_application_basis(installed, &invocation, state)?
        == invocation.evaluation_basis.application_basis)
}

/// The application basis that `state` holds for a recorded fixed operation, if
/// the one that the operation states is another. `None` for a true statement,
/// for one that `state` cannot answer, and for every other kind of operation.
pub(crate) fn held_application_basis_if_false_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    state: &WorldlineState,
) -> Option<EchoOperationApplicationBasisV1> {
    if !matches!(
        installed.program,
        EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet { .. }
            | EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent { .. }
    ) {
        return None;
    }
    let invocation =
        EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).ok()?;
    current_application_basis(installed, &invocation, state)
        .ok()
        .filter(|held| *held != invocation.evaluation_basis.application_basis)
}

pub(crate) fn action_admission_evidence_matches_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    maximum_budget: EchoOperationBudgetV1,
    expected_policy_id: Hash,
    expected_admission_id: EchoOperationInvocationAdmissionIdV1,
) -> bool {
    let Ok(invocation) = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
    else {
        return false;
    };
    let policy = EchoOperationInvocationAdmissionPolicy::new(
        installed.authority_profile_identity,
        invocation.authority_grant_identity,
        maximum_budget,
    );
    let policy_id = policy.identity();
    policy_id == expected_policy_id
        && invocation_admission_id(
            installed.installed_operation_id,
            EchoOperationInvocationIdV1(domain_hash(
                INVOCATION_ID_DOMAIN,
                canonical_invocation_bytes,
            )),
            policy_id,
            invocation.evaluation_basis.identity(),
        ) == expected_admission_id
}

pub(crate) fn action_preparation_identity_matches_v1(
    private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    prepared_patch_digest: Hash,
    prepared_result_id: EchoOperationResultIdV1,
    expected_preparation_id: PreparedEchoOperationIdV1,
) -> bool {
    preparation_id(
        private_evaluation_id,
        prepared_patch_digest,
        prepared_result_id,
    ) == expected_preparation_id
}

/// What recovery re-admits a recorded Action under: the log's durable
/// bounded-read grant records by identity, each with the ordinal of its
/// transaction; the ordinal of the transaction that records the Action's
/// attempt; and the worldline of the record's writer head (C009
/// "Recovery"). Only a grant recorded before the attempt resolves (C016
/// V8: the grant as of the record's log position).
#[derive(Clone, Copy, Debug)]
pub(crate) struct RecordedBoundedReadGrantsV1<'a> {
    pub(crate) grants: &'a BTreeMap<Hash, (usize, EchoBoundedReadGrantV1)>,
    pub(crate) attempt_position: usize,
    pub(crate) worldline: crate::WorldlineId,
}

impl RecordedBoundedReadGrantsV1<'_> {
    pub(crate) fn resolve(&self, identity: &Hash) -> Option<&EchoBoundedReadGrantV1> {
        self.grants
            .get(identity)
            .filter(|(position, _)| *position < self.attempt_position)
            .map(|(_, grant)| grant)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "recovery re-admits one recorded Action from its retained parts"
)]
pub(crate) fn reconstruct_action_evaluation_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    maximum_budget: EchoOperationBudgetV1,
    expected_policy_id: Hash,
    expected_admission_id: EchoOperationInvocationAdmissionIdV1,
    state: &WorldlineState,
    policy_id: u32,
    recorded: RecordedBoundedReadGrantsV1<'_>,
    recorded_a_mismatch: bool,
) -> Option<EchoOperationPreparationV1> {
    let admitted = readmit_recorded_action_v1(
        installed,
        canonical_invocation_bytes,
        maximum_budget,
        expected_policy_id,
        expected_admission_id,
        recorded,
    )?;
    let authority = admitted.evaluation_authority.clone();
    let basis = admitted.invocation.evaluation_basis;
    Some(prepare_recorded_operation_v1(
        installed,
        admitted,
        basis,
        state,
        policy_id,
        &authority,
        false,
        recorded_a_mismatch,
    ))
}

/// Re-admits one recorded Action from its retained invocation bytes and
/// admission evidence, as every recovery branch must before it accepts the
/// record, whatever its outcome (stale included). The identities must
/// match, and the live admission function must admit it again: for a
/// bounded read, against the grant resolved from records that precede the
/// attempt (C009 "Recovery"; C016 V8). Recovery never re-admits against the
/// installed grant; a grant the log does not hold at that position leaves
/// the read awaiting a grant, which recovery refuses: it fails closed.
pub(crate) fn readmit_recorded_action_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    maximum_budget: EchoOperationBudgetV1,
    expected_policy_id: Hash,
    expected_admission_id: EchoOperationInvocationAdmissionIdV1,
    recorded: RecordedBoundedReadGrantsV1<'_>,
) -> Option<AdmittedEchoOperationInvocation> {
    if !action_admission_evidence_matches_v1(
        installed,
        canonical_invocation_bytes,
        maximum_budget,
        expected_policy_id,
        expected_admission_id,
    ) {
        return None;
    }
    let invocation =
        EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).ok()?;
    let policy = EchoOperationInvocationAdmissionPolicy::new(
        installed.authority_profile_identity,
        invocation.authority_grant_identity,
        maximum_budget,
    );
    let EchoOperationActionAdmissionV1::Admitted(admitted) = admit_action_invocation_v1(
        Some(installed),
        policy,
        canonical_invocation_bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        Some(BoundedReadAdmissionAuthorityV1 {
            grant: recorded.resolve(&invocation.authority_grant_identity),
            worldline: recorded.worldline,
        }),
    )
    .ok()?
    else {
        return None;
    };
    (admitted.admission_id() == expected_admission_id).then_some(*admitted)
}

/// Re-derives a bounded read's result at its deciding parent (ruling C016
/// N4 rule 1): the read is admitted again from its retained invocation under
/// the grant resolved at its log position, failing closed without one, and
/// prepared on `deciding_basis` and `state` by the function the writer
/// calls. The admission policy is not retained with a bounded read's
/// non-committing arm; evaluation depends on it only through the delegated
/// budget, which the invocation carries, so the policy is rebuilt with that
/// budget as its maximum.
pub(crate) fn rederive_bounded_read_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    recorded: RecordedBoundedReadGrantsV1<'_>,
) -> Option<EchoOperationPreparationV1> {
    let admitted = readmit_bounded_read_v1(installed, canonical_invocation_bytes, recorded)?;
    let authority = admitted.evaluation_authority.clone();
    Some(prepare_operation_v1(
        Some(installed),
        *admitted,
        deciding_basis,
        state,
        policy_id,
        &authority,
        false,
    ))
}

/// The member settlement receives for an effect: its keys, identity, the
/// tariff its semantic budget names, and what its effect pass produced.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn effect_preparation_v1(
    admitted: &AdmittedEchoOperationInvocation,
    keys: crate::edict_effects::DeclaredEffectKeys,
    result: EffectTickResultV1,
) -> EchoOperationEffectPreparationV1 {
    EchoOperationEffectPreparationV1 {
        keys,
        invocation_id: admitted.invocation_id.as_hash(),
        admission: effect_outcome::EchoOperationEffectAdmissionV1 {
            policy_id: admitted.admission_policy_id,
            maximum_budget: admitted.admission_policy.maximum_delegated_budget,
            admission_id: admitted.admission_id,
        },
        tariff: admitted
            .invocation
            .effect_budget
            .as_ref()
            .map_or_else(String::new, |budget| budget.tariff().to_owned()),
        result,
    }
}

/// Re-derives a recorded effect Action's outcome at its deciding parent
/// (ruling C016 N4 rule 1; flyingrobots/echo#1227). The effect is admitted
/// again from its retained invocation, its keys are selected again from the
/// installed profile, and it is evaluated and derived on `frontier` at
/// `deciding_basis` by the function the writer's Tick calls; recovery then
/// settles it with the Tick's other members as the writer did and compares
/// the outcome. A recorded stale or changed-package refusal is re-derived
/// with `refused` in place of evaluation. The effect is re-admitted against
/// the admission evidence its record retains, by the function that
/// re-admits a fixed obstruction ([`readmit_recorded_action_v1`]), which
/// checks that evidence's self-consistency; the caller binds a terminal
/// effect's admission to its ticket (#1279 Baker Street F-6). `None` when the
/// invocation cannot be admitted again under that evidence, its keys cannot
/// be selected, or the host failed while re-deriving (which never decides
/// an Action).
#[cfg(feature = "trusted_runtime")]
#[expect(
    clippy::too_many_arguments,
    reason = "recovery re-derives one recorded effect from its retained parts"
)]
pub(crate) fn rederive_effect_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    deciding_basis: EchoOperationEvaluationBasisV1,
    frontier: &crate::WorldlineFrontier,
    policy_id: u32,
    admission: EchoOperationEffectAdmissionV1,
    grants: RecordedBoundedReadGrantsV1<'_>,
    refused: Option<EffectTickResultV1>,
) -> Option<EchoOperationEffectPreparationV1> {
    let invocation =
        EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).ok()?;
    if invocation.kind != EchoOperationInvocationKind::EdictEffect {
        return None;
    }
    let admitted = readmit_recorded_action_v1(
        installed,
        canonical_invocation_bytes,
        admission.maximum_budget,
        admission.policy_id,
        admission.admission_id,
        grants,
    )?;
    let keys = tick_effect_keys_v1(Some(installed), &admitted)?;
    if let Some(refused) = refused {
        return Some(effect_preparation_v1(&admitted, keys, refused));
    }
    let result = effect_tick::evaluate_tick_effect_v1(
        frontier,
        Some(installed),
        &admitted,
        &keys,
        deciding_basis,
        policy_id,
    )
    .ok()?;
    Some(effect_preparation_v1(&admitted, keys, result))
}

/// A recorded bounded read admitted again from its retained invocation under
/// the grant resolved at its log position, failing closed without one (the
/// admission [`rederive_bounded_read_v1`] makes).
pub(crate) fn readmit_bounded_read_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    recorded: RecordedBoundedReadGrantsV1<'_>,
) -> Option<Box<AdmittedEchoOperationInvocation>> {
    let invocation =
        EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).ok()?;
    if invocation.kind != EchoOperationInvocationKind::BoundedRead {
        return None;
    }
    readmit_under_delegated_budget_v1(installed, canonical_invocation_bytes, recorded)
}

/// A recorded Action admitted again under a policy rebuilt with the
/// invocation's delegated budget as its maximum, for a member whose record
/// keeps no admission evidence (a bounded read's non-committing arm, a key
/// deferral, a void member; flyingrobots/echo#1289). Evaluation, selection
/// and the pending or deferred decision depend on the policy only through
/// the delegated budget, which the invocation carries; the admission
/// identity this gives is not the writer's, so the caller binds the
/// member's own admission identity, never this one.
pub(crate) fn readmit_under_delegated_budget_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    recorded: RecordedBoundedReadGrantsV1<'_>,
) -> Option<Box<AdmittedEchoOperationInvocation>> {
    let invocation =
        EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes).ok()?;
    let policy = EchoOperationInvocationAdmissionPolicy::new(
        installed.authority_profile_identity,
        invocation.authority_grant_identity,
        invocation.delegated_budget,
    );
    let EchoOperationActionAdmissionV1::Admitted(admitted) = admit_action_invocation_v1(
        Some(installed),
        policy,
        canonical_invocation_bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        Some(BoundedReadAdmissionAuthorityV1 {
            grant: recorded.resolve(&invocation.authority_grant_identity),
            worldline: recorded.worldline,
        }),
    )
    .ok()?
    else {
        return None;
    };
    Some(admitted)
}

#[expect(
    clippy::too_many_arguments,
    reason = "recovery re-admits one recorded Action from its retained parts"
)]
pub(crate) fn reconstruct_action_preparation_v1(
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    maximum_budget: EchoOperationBudgetV1,
    expected_policy_id: Hash,
    expected_admission_id: EchoOperationInvocationAdmissionIdV1,
    state: &WorldlineState,
    policy_id: u32,
    recorded: RecordedBoundedReadGrantsV1<'_>,
) -> Option<Box<PreparedEchoOperationV1>> {
    match reconstruct_action_evaluation_v1(
        installed,
        canonical_invocation_bytes,
        maximum_budget,
        expected_policy_id,
        expected_admission_id,
        state,
        policy_id,
        recorded,
        // The record says that the operation was prepared.
        false,
    )? {
        EchoOperationPreparationV1::Prepared(prepared) => Some(prepared),
        EchoOperationPreparationV1::Obstructed(_)
        | EchoOperationPreparationV1::Violated(_)
        | EchoOperationPreparationV1::BoundedRead(_)
        | EchoOperationPreparationV1::Effect(_)
        | EchoOperationPreparationV1::Void(_) => None,
    }
}

pub(crate) fn decode_invocation_route_v1(
    canonical_invocation_bytes: &[u8],
) -> Result<
    (EchoOperationPackageIdV1, EchoOperationEvaluationBasisV1),
    EchoOperationInvocationAdmissionError,
> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
        .map_err(|error| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                error.to_string(),
            )
        })?;
    Ok((invocation.package_id, invocation.evaluation_basis))
}

pub(crate) struct EchoOperationActionInvocationEvidenceV1 {
    pub package_id: EchoOperationPackageIdV1,
    /// The anchor of a fixed operation; `None` for a bounded read.
    pub anchor: Option<NodeKey>,
    pub kind: EchoOperationInvocationKind,
    pub evaluation_basis: EchoOperationEvaluationBasisV1,
    pub invocation_id: EchoOperationInvocationIdV1,
    pub invocation_bytes_digest: Hash,
}

impl EchoOperationActionInvocationEvidenceV1 {
    /// The receipt scope of this Action on a worldline whose root warp is
    /// `root_warp`, by the same derivation live settlement uses.
    pub(crate) fn scope(&self, root_warp: crate::WarpId) -> Option<NodeKey> {
        action_settlement_scope_v1(self.kind, self.anchor, self.invocation_id, root_warp)
    }
}

/// The one scope derivation for an Action's receipt entry, shared by live
/// settlement and both WAL recovery paths: a fixed operation's anchor, and a
/// bounded read's synthetic `NodeKey { R, NodeId(I) }` (C006), with `R` the
/// root warp of the writer head's worldline and `I` the invocation identity.
pub(crate) fn action_settlement_scope_v1(
    kind: EchoOperationInvocationKind,
    anchor: Option<NodeKey>,
    invocation_id: EchoOperationInvocationIdV1,
    root_warp: crate::WarpId,
) -> Option<NodeKey> {
    // An effect has no anchor: like a bounded read, it settles under the
    // synthetic scope of its invocation (#1258).
    if kind.has_synthetic_scope() {
        return Some(bounded_read_commit::synthetic_scope(
            root_warp,
            invocation_id,
        ));
    }
    anchor
}

/// What WAL log validation attests about an Action's receipt entry: its
/// scope is the shared derivation's for the retained invocation on the
/// recorded warp, and its scope hash is internally consistent. It does not
/// attest a bounded read's root warp `R`; parent-state validation checks
/// that (C006, as clarified in the review of flyingrobots/echo#1194).
pub(crate) fn log_action_scope_attested_v1(
    invocation: &EchoOperationActionInvocationEvidenceV1,
    entry: &crate::TickReceiptEntry,
) -> bool {
    invocation.scope(entry.scope.warp_id) == Some(entry.scope)
        && entry.scope_hash == crate::scope_hash(&entry.rule_id, &entry.scope)
}

pub(crate) fn inspect_action_invocation_v1(
    canonical_invocation_bytes: &[u8],
) -> Result<EchoOperationActionInvocationEvidenceV1, EchoOperationInvocationAdmissionError> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
        .map_err(|error| {
            invocation_admission_error(
                EchoOperationInvocationAdmissionErrorKind::MalformedInvocation,
                error.to_string(),
            )
        })?;
    Ok(EchoOperationActionInvocationEvidenceV1 {
        package_id: invocation.package_id,
        anchor: if invocation.kind.has_synthetic_scope() {
            None
        } else {
            Some(invocation.node.ok_or_else(|| {
                invocation_admission_error(
                    EchoOperationInvocationAdmissionErrorKind::ExecutionUnavailable,
                    "authored-effect Action execution is not implemented",
                )
            })?)
        },
        kind: invocation.kind,
        evaluation_basis: invocation.evaluation_basis,
        invocation_id: EchoOperationInvocationIdV1(domain_hash(
            INVOCATION_ID_DOMAIN,
            canonical_invocation_bytes,
        )),
        invocation_bytes_digest: domain_hash(
            INVOCATION_BYTES_DIGEST_DOMAIN,
            canonical_invocation_bytes,
        ),
    })
}

pub(crate) fn invocation_runtime_error(
    detail: impl Into<String>,
) -> EchoOperationInvocationAdmissionError {
    invocation_admission_error(
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch,
        detail,
    )
}

pub(crate) fn runtime_basis_obstruction(
    admitted: AdmittedEchoOperationInvocation,
) -> EchoOperationPreparationV1 {
    admitted_obstruction(&admitted, EchoOperationObstructionKindV1::BasisChanged)
}

/// The direct seam's preparation of a bounded read: the existing
/// `OperationUnavailable` obstruction. Only the scheduler's Action batch
/// commits a bounded read; the direct route admits it, so its admission is
/// observable, and prepares nothing.
pub(crate) fn direct_seam_preparation_refused(
    admitted: &AdmittedEchoOperationInvocation,
) -> Option<EchoOperationPreparationV1> {
    (admitted.invocation.kind == EchoOperationInvocationKind::BoundedRead).then(|| {
        admitted_obstruction(
            admitted,
            EchoOperationObstructionKindV1::OperationUnavailable,
        )
    })
}

/// The fault witness's wrong label for `admitted` (test builds only;
/// flyingrobots/echo#1829).
fn mislabelled(admitted: &AdmittedEchoOperationInvocation) -> Option<EchoOperationPreparationV1> {
    effect_tick::injected_mislabel(admitted.invocation_id.as_hash())
        .map(|kind| admitted_obstruction(admitted, kind))
}

fn admitted_obstruction(
    admitted: &AdmittedEchoOperationInvocation,
    kind: EchoOperationObstructionKindV1,
) -> EchoOperationPreparationV1 {
    EchoOperationPreparationV1::Obstructed(EchoOperationObstructionV1 {
        cause: action_record::ObstructionCauseV1::NONE,
        kind,
        package_id: admitted.invocation.package_id,
        installed_operation_id: admitted.installed_operation_id,
        invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
            policy_id: admitted.admission_policy_id,
            maximum_budget: admitted.admission_policy.maximum_delegated_budget,
            admission_id: admitted.admission_id,
        }),
        invocation_id: admitted.invocation_id,
        evaluation_basis_id: admitted.invocation.evaluation_basis.identity(),
        decision_coordinate: None,
    })
}

/// Stable private-evaluation obstruction categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationObstructionKindV1 {
    /// The installed operation changed or disappeared after admission.
    OperationUnavailable,
    /// Admission belongs to another Echo runtime owner.
    EvaluationAuthorityMismatch,
    /// The parent basis changed before or during preparation.
    BasisChanged,
    /// The delegated budget could not cover deterministic evaluation.
    BudgetExceeded,
    /// The anchored node is absent.
    NodeMissing,
    /// The anchored node has a different skeleton type.
    NodeTypeMismatch,
    /// The anchored node has no alpha attachment.
    AttachmentMissing,
    /// The alpha attachment is descended rather than an atom.
    AttachmentNotAtom,
    /// The alpha atom has a different declared type.
    AttachmentTypeMismatch,
    /// The current atom digest differs from the invocation precondition, or
    /// the invocation expected the node and attachment to be entirely
    /// absent (create-from-absence) but one or both already exist.
    PreconditionMismatch,
    /// Actual resource access exceeded the declared footprint contract.
    FootprintViolation,
    /// The program rejected a replacement outside its bound.
    ReplacementTooLarge,
    /// The compiler-owned result projection could not produce one bounded
    /// canonical result from the exact admitted application input.
    ResultProjectionInvalid,
    /// A supplied observation changed despite a current submission basis.
    ObservationChanged,
    /// An observed resource is no longer available under the bounded profile.
    ObservationUnavailable,
}

/// Retained runtime policy evidence needed to reproduce one obstruction.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EchoOperationObstructionAdmissionEvidenceV1 {
    policy_id: Hash,
    maximum_budget: EchoOperationBudgetV1,
    admission_id: EchoOperationInvocationAdmissionIdV1,
}

/// Exact scheduler-owned Tick coordinate which decided one noncommitted Action
/// outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationActionDecisionCoordinateV1 {
    writer_head: WriterHeadKey,
    worldline_tick_after: WorldlineTick,
    commit_global_tick: GlobalTick,
    commit_id: Hash,
    tick_receipt_digest: Hash,
    member_index: u32,
}

impl EchoOperationActionDecisionCoordinateV1 {
    /// Returns the writer head whose scheduler Tick decided the Action.
    #[must_use]
    pub const fn writer_head(self) -> WriterHeadKey {
        self.writer_head
    }

    /// Returns the worldline coordinate after the deciding Tick.
    #[must_use]
    pub const fn worldline_tick_after(self) -> WorldlineTick {
        self.worldline_tick_after
    }

    /// Returns the runtime-global coordinate of the deciding Tick.
    #[must_use]
    pub const fn commit_global_tick(self) -> GlobalTick {
        self.commit_global_tick
    }

    /// Returns the deciding Tick's commit identity.
    #[must_use]
    pub const fn commit_id(self) -> Hash {
        self.commit_id
    }

    /// Returns the deciding Tick receipt's digest.
    #[must_use]
    pub const fn tick_receipt_digest(self) -> Hash {
        self.tick_receipt_digest
    }

    /// Returns this Action's canonical member index in the deciding Tick.
    #[must_use]
    pub const fn member_index(self) -> u32 {
        self.member_index
    }
}

/// One typed obstruction. Obstruction never carries a parent-visible patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationObstructionV1 {
    kind: EchoOperationObstructionKindV1,
    /// The cause bytes rule 5a of ruling C016 N2 records for codes 1, 10
    /// and 13; zero for every other code.
    pub(crate) cause: action_record::ObstructionCauseV1,
    package_id: EchoOperationPackageIdV1,
    installed_operation_id: InstalledEchoOperationIdV1,
    invocation_admission: Box<EchoOperationObstructionAdmissionEvidenceV1>,
    invocation_id: EchoOperationInvocationIdV1,
    evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    pub(crate) decision_coordinate: Option<Box<EchoOperationActionCoordinateV1>>,
}

impl EchoOperationObstructionV1 {
    /// Flips one byte of one fixed-evidence identity: the installed
    /// operation id, or else the invocation id (C016 Required outcomes, a
    /// recovery vector that changes only one FE identity).
    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn change_evidence_identity_for_test(&mut self, installed_operation: bool) {
        if installed_operation {
            self.installed_operation_id.0[0] ^= 1;
        } else {
            self.invocation_id.0[0] ^= 1;
        }
    }
}

impl EchoOperationObstructionV1 {
    /// Returns the stable obstruction category.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationObstructionKindV1 {
        self.kind
    }

    /// Returns the installed package whose evaluation was obstructed.
    #[must_use]
    pub const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.package_id
    }

    /// Returns the exact installed operation against which evaluation was attempted.
    #[must_use]
    pub const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed_operation_id
    }

    /// Returns the exact canonical invocation refused by evaluation.
    #[must_use]
    pub const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        self.invocation_id
    }

    /// Returns the exact private-evaluation basis refused by evaluation.
    #[must_use]
    pub const fn evaluation_basis_id(&self) -> EchoOperationEvaluationBasisIdV1 {
        self.evaluation_basis_id
    }

    /// Returns the deciding Tick coordinate once this obstruction becomes a
    /// terminal Action outcome of a Tick that committed.
    #[must_use]
    pub const fn decision_coordinate(&self) -> Option<EchoOperationActionDecisionCoordinateV1> {
        match &self.decision_coordinate {
            Some(coordinate) => match **coordinate {
                EchoOperationActionCoordinateV1::Commit(coordinate) => Some(coordinate),
                EchoOperationActionCoordinateV1::Attempt(_) => None,
            },
            None => None,
        }
    }

    /// Returns where this obstruction was decided once it is terminal: a
    /// Tick that committed, or a unit that made no commit (ruling C016).
    #[must_use]
    pub const fn coordinate(&self) -> Option<EchoOperationActionCoordinateV1> {
        match &self.decision_coordinate {
            Some(coordinate) => Some(**coordinate),
            None => None,
        }
    }

    /// Returns the exact runtime admission that authorized this evaluation attempt.
    #[must_use]
    pub const fn invocation_admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.invocation_admission.admission_id
    }

    pub(crate) const fn invocation_admission_policy_id(&self) -> Hash {
        self.invocation_admission.policy_id
    }

    pub(crate) const fn invocation_admission_maximum_budget(&self) -> EchoOperationBudgetV1 {
        self.invocation_admission.maximum_budget
    }

    pub(crate) fn has_same_predecision_evidence(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.cause == other.cause
            && self.package_id == other.package_id
            && self.installed_operation_id == other.installed_operation_id
            && self.invocation_admission == other.invocation_admission
            && self.invocation_id == other.invocation_id
            && self.evaluation_basis_id == other.evaluation_basis_id
    }

    /// Returns the identity of this typed no-parent-patch obstruction.
    #[must_use]
    pub fn identity(&self) -> EchoOperationObstructionIdV1 {
        let mut hasher = Hasher::new();
        hasher.update(OBSTRUCTION_ID_DOMAIN);
        hasher.update(&self.package_id.as_hash());
        hasher.update(&self.installed_operation_id.as_hash());
        hasher.update(&self.invocation_admission.admission_id.as_hash());
        hasher.update(&self.invocation_id.as_hash());
        hasher.update(&self.evaluation_basis_id.as_hash());
        hasher.update(&[obstruction_kind_code(self.kind)]);
        EchoOperationObstructionIdV1(hasher.finalize().into())
    }
}

/// Complete retained evidence for a privately prepared Action rejected during
/// scheduler composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationFootprintConflictV1 {
    /// Exact installed package which admitted the rejected preparation.
    pub(crate) package_id: EchoOperationPackageIdV1,
    /// Exact installed operation whose prepared consequence conflicted.
    pub(crate) installed_operation_id: InstalledEchoOperationIdV1,
    /// Runtime policy identity used to admit the rejected invocation.
    pub(crate) invocation_admission_policy_id: Hash,
    /// Runtime policy ceiling used to admit the rejected invocation.
    pub(crate) invocation_admission_maximum_budget: EchoOperationBudgetV1,
    /// Exact invocation admission consumed by private evaluation.
    pub(crate) invocation_admission_id: EchoOperationInvocationAdmissionIdV1,
    /// Exact canonical invocation whose prepared consequence conflicted.
    pub(crate) invocation_id: EchoOperationInvocationIdV1,
    /// Exact evaluation basis consumed by private evaluation.
    pub(crate) evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    /// Exact private-evaluation identity produced before composition.
    pub(crate) private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    /// Exact prepared patch identity produced before composition.
    pub(crate) prepared_patch_digest: Hash,
    /// Exact prepared result identity produced before composition.
    pub(crate) prepared_result_id: EchoOperationResultIdV1,
    /// Exact actual footprint observed during private evaluation.
    pub(crate) actual_footprint_digest: Hash,
    /// Identity of the privately prepared candidate that was not applied.
    pub(crate) preparation_id: PreparedEchoOperationIdV1,
    /// Canonical indices of earlier applied Tick members that blocked it.
    pub(crate) blocked_by: Vec<u32>,
    /// Exact scheduler Tick and member position which decided the conflict.
    pub(crate) decision_coordinate: Option<Box<EchoOperationActionDecisionCoordinateV1>>,
}

impl EchoOperationFootprintConflictV1 {
    /// Returns the exact package which admitted the rejected preparation.
    #[must_use]
    pub const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.package_id
    }

    /// Returns the installed operation whose prepared consequence conflicted.
    #[must_use]
    pub const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed_operation_id
    }

    /// Returns the runtime policy identity used to admit the invocation.
    #[must_use]
    pub const fn invocation_admission_policy_id(&self) -> Hash {
        self.invocation_admission_policy_id
    }

    /// Returns the runtime policy ceiling used to admit the invocation.
    #[must_use]
    pub const fn invocation_admission_maximum_budget(&self) -> EchoOperationBudgetV1 {
        self.invocation_admission_maximum_budget
    }

    /// Returns the invocation-admission evidence consumed by evaluation.
    #[must_use]
    pub const fn invocation_admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.invocation_admission_id
    }

    /// Returns the exact canonical invocation which was privately evaluated.
    #[must_use]
    pub const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        self.invocation_id
    }

    /// Returns the exact private-evaluation basis identity.
    #[must_use]
    pub const fn evaluation_basis_id(&self) -> EchoOperationEvaluationBasisIdV1 {
        self.evaluation_basis_id
    }

    /// Returns the bounded private-evaluation identity.
    #[must_use]
    pub const fn private_evaluation_id(&self) -> EchoOperationPrivateEvaluationIdV1 {
        self.private_evaluation_id
    }

    /// Returns the rejected preparation's patch digest.
    #[must_use]
    pub const fn prepared_patch_digest(&self) -> Hash {
        self.prepared_patch_digest
    }

    /// Returns the rejected preparation's typed result identity.
    #[must_use]
    pub const fn prepared_result_id(&self) -> EchoOperationResultIdV1 {
        self.prepared_result_id
    }

    /// Returns the evaluator-recorded actual-footprint identity.
    #[must_use]
    pub const fn actual_footprint_digest(&self) -> Hash {
        self.actual_footprint_digest
    }

    /// Returns the complete rejected preparation's identity.
    #[must_use]
    pub const fn preparation_id(&self) -> PreparedEchoOperationIdV1 {
        self.preparation_id
    }

    /// Returns canonical indices of earlier applied Tick members which blocked
    /// this preparation.
    #[must_use]
    pub fn blocked_by(&self) -> &[u32] {
        &self.blocked_by
    }

    /// Returns the deciding Tick coordinate once this conflict becomes a
    /// terminal Action outcome.
    #[must_use]
    pub const fn decision_coordinate(&self) -> Option<EchoOperationActionDecisionCoordinateV1> {
        match &self.decision_coordinate {
            Some(coordinate) => Some(**coordinate),
            None => None,
        }
    }
}

/// Typed terminal outcome for one executable-operation Action selected by a
/// scheduler-owned Tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoOperationActionOutcomeV1 {
    /// The Action's prepared member consequence entered the composite Tick.
    Committed(Box<EchoOperationReceiptV1>),
    /// Private bounded evaluation refused the Action and emitted no mutation.
    Obstructed(EchoOperationObstructionV1),
    /// An earlier applied Action in the same Tick reserved an overlapping
    /// footprint.
    RejectedFootprintConflict(Box<EchoOperationFootprintConflictV1>),
    /// A bounded read's terminal result that did not commit: a stale
    /// refusal, a language failure, an uncovered success or an aperture
    /// stop (ruling C016, Table 66 tags 5 to 8).
    BoundedRead(Box<EchoOperationBoundedReadResultV1>),
    /// `RefusedViolation` (ruling C016 Table 66, tag 9): the Action violated
    /// and its unit aborted (O10), with no commit.
    Violated(Box<EchoOperationViolationResultV1>),
    /// An effect Action's terminal result (`EOACT004` tag 11; #1258).
    Effect(Box<EchoOperationEffectResultV1>),
}

impl EchoOperationActionOutcomeV1 {
    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn replace_obstruction_kind_for_test(
        &mut self,
        kind: EchoOperationObstructionKindV1,
    ) {
        if let Self::Obstructed(obstruction) = self {
            obstruction.kind = kind;
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn replace_conflict_preparation_id_for_test(&mut self, digest: Hash) {
        if let Self::RejectedFootprintConflict(conflict) = self {
            conflict.preparation_id = PreparedEchoOperationIdV1(digest);
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn replace_conflict_invocation_id_for_test(&mut self, digest: Hash) {
        if let Self::RejectedFootprintConflict(conflict) = self {
            conflict.invocation_id = EchoOperationInvocationIdV1(digest);
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn replace_conflict_blockers_for_test(&mut self, replacement: Vec<u32>) {
        if let Self::RejectedFootprintConflict(conflict) = self {
            conflict.blocked_by = replacement;
        }
    }

    #[cfg(any(test, feature = "host_test"))]
    pub(crate) fn replace_decision_member_index_for_test(&mut self, replacement: u32) {
        match self {
            Self::BoundedRead(_) | Self::Violated(_) => {}
            Self::Committed(receipt) => {
                if let Some(coordinate) = receipt.decision_coordinate.as_mut() {
                    coordinate.member_index = replacement;
                }
            }
            Self::Effect(result) => {
                if let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) =
                    result.coordinate.as_mut()
                {
                    coordinate.member_index = replacement;
                }
            }
            Self::Obstructed(obstruction) => {
                if let Some(EchoOperationActionCoordinateV1::Commit(coordinate)) =
                    obstruction.decision_coordinate.as_deref_mut()
                {
                    coordinate.member_index = replacement;
                }
            }
            Self::RejectedFootprintConflict(conflict) => {
                if let Some(coordinate) = conflict.decision_coordinate.as_deref_mut() {
                    coordinate.member_index = replacement;
                }
            }
        }
    }
}

/// The `EOACT004` record of one terminal Action outcome (ruling C016 N2).
/// `committed_member_index` is a committed outcome's position in its Tick.
pub(crate) fn retain_action_outcome_v1(
    submission_id: Hash,
    ingress_id: Hash,
    outcome: &EchoOperationActionOutcomeV1,
    committed_member_index: Option<u32>,
) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
    action_record::encode_outcome_record(submission_id, ingress_id, outcome, committed_member_index)
}

/// Reads an `EOACT004` record: the submission, the ingress, the outcome and,
/// for a committed outcome, its member index.
pub(crate) fn recover_action_outcome_v1(
    bytes: &[u8],
) -> Result<(Hash, Hash, EchoOperationActionOutcomeV1, Option<u32>), EchoOperationArtifactErrorV1> {
    Ok(action_record::decode_outcome_record(bytes)?)
}

pub(crate) fn obstruction_kind_from_code(
    code: u8,
) -> Result<EchoOperationObstructionKindV1, EchoOperationArtifactErrorV1> {
    match code {
        1 => Ok(EchoOperationObstructionKindV1::OperationUnavailable),
        2 => Ok(EchoOperationObstructionKindV1::BasisChanged),
        3 => Ok(EchoOperationObstructionKindV1::BudgetExceeded),
        4 => Ok(EchoOperationObstructionKindV1::NodeMissing),
        5 => Ok(EchoOperationObstructionKindV1::NodeTypeMismatch),
        6 => Ok(EchoOperationObstructionKindV1::AttachmentMissing),
        7 => Ok(EchoOperationObstructionKindV1::AttachmentNotAtom),
        8 => Ok(EchoOperationObstructionKindV1::AttachmentTypeMismatch),
        9 => Ok(EchoOperationObstructionKindV1::PreconditionMismatch),
        10 => Ok(EchoOperationObstructionKindV1::FootprintViolation),
        11 => Ok(EchoOperationObstructionKindV1::ReplacementTooLarge),
        12 => Ok(EchoOperationObstructionKindV1::EvaluationAuthorityMismatch),
        13 => Ok(EchoOperationObstructionKindV1::ResultProjectionInvalid),
        14 => Ok(EchoOperationObstructionKindV1::ObservationChanged),
        15 => Ok(EchoOperationObstructionKindV1::ObservationUnavailable),
        _ => Err(invalid_structure(
            "unknown executable-operation obstruction kind",
        )),
    }
}

/// Private evaluation result: exactly one complete preparation or one obstruction.
#[derive(Clone, Debug)]
pub enum EchoOperationPreparationV1 {
    /// A complete, privately evaluated patch that may be offered for exact-basis commit.
    Prepared(Box<PreparedEchoOperationV1>),
    /// A typed obstruction with no parent-visible patch.
    Obstructed(EchoOperationObstructionV1),
    /// A void attempt (C014 K3 step 4; C005 Table 27 row 3; C007 M7): an
    /// operational limit or a candidate-local infrastructure interruption.
    /// It has no observation, is not settled and records nothing: the
    /// intent stays pending (C003 Table 22, "Void only"; K3 step 6).
    Void(EchoOperationVoidCauseV1),
    /// A bounded read's terminal result that does not commit (ruling C016,
    /// Table 66 tags 5 to 8), with its Ambyte observation where it has one.
    BoundedRead(Box<EchoOperationBoundedReadPreparationV1>),
    /// A violator (O10): a fixed invariant cause or a bounded read's
    /// violation. It aborts a unit that holds a bounded read (ruling C016
    /// N6-b, Table 67); a fixed-only unit still settles it as its
    /// obstruction in a commit (rule 5a).
    Violated(Box<EchoOperationViolatorV1>),
    /// An effect member with what the Tick's effect pass produced for it
    /// (#1258); settlement decides it.
    Effect(Box<EchoOperationEffectPreparationV1>),
}

/// Why an attempt is void, as an abort record's tag 0 records it (ruling
/// C016 N2 rule 3): an operational limit the evaluation reached, or a
/// candidate-local infrastructure interruption such as a transient host
/// allocation failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationVoidCauseV1 {
    /// Tag 0 cause 1: a delegated or installed ceiling was reached.
    OperationalLimit,
    /// Tag 0 cause 2: an infrastructure interruption.
    Infrastructure,
}

impl EchoOperationVoidCauseV1 {
    /// The cause the limit `limit` gives: a host allocation failure is an
    /// infrastructure interruption; every other limit is operational.
    pub(crate) const fn of(limit: bounded_read_evaluator::OperationalLimit) -> Self {
        match limit {
            bounded_read_evaluator::OperationalLimit::HostAllocation => Self::Infrastructure,
            _ => Self::OperationalLimit,
        }
    }

    /// The tag 0 cause byte.
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::OperationalLimit => action_record::NO_ARM_VOID_LIMIT,
            Self::Infrastructure => action_record::NO_ARM_VOID_INFRASTRUCTURE,
        }
    }
}

/// A bounded read's terminal non-committing preparation: its arm and, for
/// an evaluated arm, the Ambyte observation of the run.
#[derive(Clone, Debug)]
pub struct EchoOperationBoundedReadPreparationV1 {
    pub(crate) arm: EchoOperationBoundedReadArmV1,
    pub(crate) observation: Option<crate::AmbyteObservationV1>,
}

impl EchoOperationBoundedReadPreparationV1 {
    /// Returns the arm.
    #[must_use]
    pub const fn arm(&self) -> &EchoOperationBoundedReadArmV1 {
        &self.arm
    }

    /// Returns the Ambyte observation of an evaluated arm.
    #[must_use]
    pub const fn observation(&self) -> Option<&crate::AmbyteObservationV1> {
        self.observation.as_ref()
    }
}

/// Complete private evaluation, bound to all substitution and resource evidence.
#[derive(Clone, Debug)]
pub struct PreparedEchoOperationV1 {
    scope: NodeKey,
    /// A bounded read's complete evaluation: its outcome, empty proposal and
    /// recorded reads. The receipt does not encode it yet: the observation,
    /// its digest and the charge are built from it by flyingrobots/echo#1054
    /// and flyingrobots/echo#1053.
    #[allow(
        dead_code,
        reason = "flyingrobots/echo#1054 encodes it into the receipt"
    )]
    bounded_read: Option<Box<bounded_read_evaluator::BoundedReadEvaluation>>,
    installed: InstalledEchoOperation,
    invocation: EchoOperationInvocation,
    invocation_id: EchoOperationInvocationIdV1,
    canonical_invocation_bytes: Vec<u8>,
    invocation_admission_policy_id: Hash,
    invocation_admission_maximum_budget: EchoOperationBudgetV1,
    invocation_admission_id: EchoOperationInvocationAdmissionIdV1,
    evaluation_basis: EchoOperationEvaluationBasisV1,
    declared_footprint: Footprint,
    actual_footprint: Footprint,
    declared_footprint_digest: Hash,
    actual_footprint_digest: Hash,
    consumed_budget: EchoOperationBudgetV1,
    patch: WarpTickPatchV1,
    application_result: Option<EchoOperationApplicationResultV1>,
    result_id: EchoOperationResultIdV1,
    private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    preparation_id: PreparedEchoOperationIdV1,
    evaluation_authority: EchoOperationEvaluationAuthorityV1,
}

impl PreparedEchoOperationV1 {
    /// A committed bounded read's retained evaluation, from which
    /// flyingrobots/echo#1054 builds the observation and its digest.
    pub(crate) fn bounded_read_evaluation(
        &self,
    ) -> Option<&bounded_read_evaluator::BoundedReadEvaluation> {
        self.bounded_read.as_deref()
    }

    /// Returns the installed operation this preparation evaluated. It shares
    /// the installed package's bytes and projection with the registry.
    #[must_use]
    pub const fn installed(&self) -> &InstalledEchoOperation {
        &self.installed
    }

    /// Returns the exact basis on which private evaluation occurred.
    #[must_use]
    pub const fn evaluation_basis(&self) -> &EchoOperationEvaluationBasisV1 {
        &self.evaluation_basis
    }

    /// Returns the invocation-derived declared footprint.
    #[must_use]
    pub const fn declared_footprint(&self) -> &Footprint {
        &self.declared_footprint
    }

    /// Returns the evaluator-recorded actual footprint.
    #[must_use]
    pub const fn actual_footprint(&self) -> &Footprint {
        &self.actual_footprint
    }

    /// Returns the complete parent-visible patch produced in private evaluation.
    #[must_use]
    pub const fn patch(&self) -> &WarpTickPatchV1 {
        &self.patch
    }

    /// Returns the exact invocation-admission evidence consumed by evaluation.
    #[must_use]
    pub const fn invocation_admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.invocation_admission_id
    }

    pub(crate) const fn invocation_admission_policy_id(&self) -> Hash {
        self.invocation_admission_policy_id
    }

    pub(crate) const fn invocation_admission_maximum_budget(&self) -> EchoOperationBudgetV1 {
        self.invocation_admission_maximum_budget
    }

    /// Returns the declared-footprint identity bound by evaluation.
    #[must_use]
    pub const fn declared_footprint_digest(&self) -> Hash {
        self.declared_footprint_digest
    }

    /// Returns the evaluator-recorded actual-footprint identity.
    #[must_use]
    pub const fn actual_footprint_digest(&self) -> Hash {
        self.actual_footprint_digest
    }

    /// Returns the invocation's admitted delegated budget.
    #[must_use]
    pub const fn delegated_budget(&self) -> EchoOperationBudgetV1 {
        self.invocation.delegated_budget
    }

    /// Returns the resource budget consumed during private evaluation.
    #[must_use]
    pub const fn consumed_budget(&self) -> EchoOperationBudgetV1 {
        self.consumed_budget
    }

    /// Returns the bounded private-evaluation identity.
    #[must_use]
    pub const fn private_evaluation_id(&self) -> EchoOperationPrivateEvaluationIdV1 {
        self.private_evaluation_id
    }

    /// Returns this complete committable preparation's identity.
    #[must_use]
    pub const fn preparation_id(&self) -> PreparedEchoOperationIdV1 {
        self.preparation_id
    }

    /// Returns the typed result identity produced by evaluation.
    #[must_use]
    pub const fn result_id(&self) -> EchoOperationResultIdV1 {
        self.result_id
    }

    /// Returns the exact typed application result produced by the compiler-owned projection.
    #[must_use]
    pub const fn application_result(&self) -> Option<&EchoOperationApplicationResultV1> {
        self.application_result.as_ref()
    }

    pub(crate) fn prepared_patch_digest(&self) -> Hash {
        self.patch.digest()
    }

    pub(crate) const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.installed.package_id
    }

    pub(crate) const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed.installed_operation_id
    }

    pub(crate) const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        self.invocation_id
    }

    pub(crate) fn is_owned_by(&self, authority: &EchoOperationEvaluationAuthorityV1) -> bool {
        self.evaluation_authority.same_owner(authority)
    }
}

pub(crate) fn prepare_operation_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: AdmittedEchoOperationInvocation,
    current_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    evaluation_authority: &EchoOperationEvaluationAuthorityV1,
    origin_corroborated: bool,
) -> EchoOperationPreparationV1 {
    prepare_operation_through_v1(
        installed,
        admitted,
        current_basis,
        state,
        policy_id,
        evaluation_authority,
        origin_corroborated,
        &mut admitted_evaluator::ProductionCall,
    )
}

/// Prepares a recorded Action for recovery, as the writer that decided it did
/// (flyingrobots/echo#1859).
///
/// The writer once prepared a fixed operation without a look at its
/// application basis, and a log does not tell which version wrote a record.
/// The record shows it: with a false application basis the writer of today
/// refuses the operation with `PreconditionMismatch` and records nothing else
/// for it. So the comparison is made when the record says that, and not when
/// it says that the operation was prepared. Recovery reports the commits this
/// lets in (`FalseBasisCommit`).
#[expect(
    clippy::too_many_arguments,
    reason = "the preparation inputs plus what the record says"
)]
pub(crate) fn prepare_recorded_operation_v1(
    installed: &InstalledEchoOperation,
    admitted: AdmittedEchoOperationInvocation,
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    evaluation_authority: &EchoOperationEvaluationAuthorityV1,
    origin_corroborated: bool,
    recorded_a_mismatch: bool,
) -> EchoOperationPreparationV1 {
    if recorded_a_mismatch {
        return prepare_operation_v1(
            Some(installed),
            admitted,
            deciding_basis,
            state,
            policy_id,
            evaluation_authority,
            origin_corroborated,
        );
    }
    let typed = evaluate_action_typed_v1(
        Some(installed),
        &admitted,
        deciding_basis,
        state,
        policy_id,
        evaluation_authority,
        origin_corroborated,
        &mut admitted_evaluator::ProductionCall,
    );
    project_typed_preparation_v1(Some(installed), admitted, typed)
}

/// An evaluation step whose evaluator reports the host allocation failure of
/// the shared core, `HostAllocationFailed`, which classification maps to the
/// operational limit `HostAllocation`. A real allocation failure cannot be
/// provoked from outside; this stands where the evaluator would report it, so
/// the rest of preparation, settlement and recording runs as in production.
#[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
struct HostAllocationFailureCall;

#[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
impl admitted_evaluator::EvaluationCall for HostAllocationFailureCall {
    fn call(
        &mut self,
        _: &dyn admitted_evaluator::AdmittedEvaluator,
        _: &AdmittedEchoOperationInvocation,
        _: &admitted_evaluator::FrozenParent<'_>,
    ) -> Result<admitted_evaluator::EvaluationVerdict, admitted_evaluator::InfrastructureFault>
    {
        Err(admitted_evaluator::InfrastructureFault::OperationalLimit(
            bounded_read_evaluator::OperationalLimit::HostAllocation,
        ))
    }
}

/// [`prepare_operation_v1`] with the evaluator reporting `HostAllocationFailed`.
#[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
pub(crate) fn prepare_operation_with_host_allocation_failure_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: AdmittedEchoOperationInvocation,
    current_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    evaluation_authority: &EchoOperationEvaluationAuthorityV1,
) -> EchoOperationPreparationV1 {
    prepare_operation_through_v1(
        installed,
        admitted,
        current_basis,
        state,
        policy_id,
        evaluation_authority,
        false,
        &mut HostAllocationFailureCall,
    )
}

/// Preparation with its evaluation step supplied: the installation, authority
/// and basis checks, then the evaluation step on the program kind's
/// evaluator. `prepare_operation_v1` supplies `ProductionCall`; a test may
/// wrap the evaluator it is handed and delegate to `ProductionCall`.
#[expect(
    clippy::too_many_arguments,
    reason = "the preparation inputs plus the evaluator call"
)]
pub(crate) fn prepare_operation_through_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: AdmittedEchoOperationInvocation,
    current_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    evaluation_authority: &EchoOperationEvaluationAuthorityV1,
    origin_corroborated: bool,
    call: &mut impl admitted_evaluator::EvaluationCall,
) -> EchoOperationPreparationV1 {
    let typed = prepare_action_typed_v1(
        installed,
        &admitted,
        current_basis,
        state,
        policy_id,
        evaluation_authority,
        origin_corroborated,
        call,
    );
    project_typed_preparation_v1(installed, admitted, typed)
}

/// The typed result of preparing one Action (ruling C016 Table 69, "What
/// #1065 changes in preparation"; flyingrobots/echo#1372). Each outcome has
/// one representation: a refusal before evaluation, a failed basis, a fixed
/// operation's prepared consequence or typed cause, or a bounded read's
/// disposition with its observation and uncovered reads. The writer's
/// public result is a projection of it (`project_typed_preparation_v1`),
/// and recovery re-derives the same value.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "moved once from preparation into its projection, as the disposition it holds"
)]
pub(crate) enum TypedPreparationV1 {
    /// Refused before evaluation with no evaluator cause (rule 5a's cause
    /// 0): the installation is missing or differs, the evaluation authority
    /// differs, the kind has no evaluator, or a fixed evaluator stopped
    /// without a cause.
    Refused(EchoOperationObstructionKindV1),
    /// The basis-validity decision failed: `BasisChanged` for a fixed
    /// operation, a stale refusal (tag 5) for a bounded read.
    BasisInvalid,
    /// A fixed operation's prepared consequence.
    FixedPrepared(Box<admitted_evaluator::FixedPreparation>),
    /// A fixed operation's typed cause (C007 Tables 38 and 39).
    FixedCause(admitted_evaluator::FixedOperationCause),
    /// A bounded read's disposition (C014 K3).
    BoundedRead(bounded_read_commit::BoundedReadDisposition),
}

/// The comparable part of a [`TypedPreparationV1`]: the typed cause, and for
/// a bounded read its observation and uncovered reads. Test support: the
/// witness that the writer and recovery get the same typed result.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypedCauseV1 {
    /// As [`TypedPreparationV1::Refused`].
    Refused(EchoOperationObstructionKindV1),
    /// As [`TypedPreparationV1::BasisInvalid`].
    BasisInvalid,
    /// A fixed operation prepared, by its preparation identity.
    FixedPrepared(PreparedEchoOperationIdV1),
    /// As [`TypedPreparationV1::FixedCause`].
    FixedCause(admitted_evaluator::FixedOperationCause),
    /// A bounded read committed, with its evaluation.
    ReadCommit(
        PreparedEchoOperationIdV1,
        Box<bounded_read_evaluator::BoundedReadEvaluation>,
    ),
    /// A bounded read failed, with its evaluation and uncovered reads.
    ReadFailed(
        Box<bounded_read_evaluator::BoundedReadEvaluation>,
        Vec<bounded_read_evaluator::RecordedRead>,
    ),
    /// A bounded read succeeded outside its keys.
    ReadOutsideKeys(
        Box<bounded_read_evaluator::BoundedReadEvaluation>,
        Vec<bounded_read_evaluator::RecordedRead>,
    ),
    /// A bounded read's host stop.
    ReadObstructed(bounded_read_evaluator::BoundedReadObstruction),
    /// A bounded read's violation.
    ReadViolated(bounded_read_evaluator::BoundedReadViolation),
    /// A bounded read's void attempt.
    ReadVoid(bounded_read_evaluator::OperationalLimit),
}

#[cfg(test)]
impl TypedPreparationV1 {
    /// The typed cause this preparation decided.
    pub(crate) fn cause(&self) -> TypedCauseV1 {
        use bounded_read_commit::BoundedReadDisposition as D;
        match self {
            Self::Refused(kind) => TypedCauseV1::Refused(*kind),
            Self::BasisInvalid => TypedCauseV1::BasisInvalid,
            Self::FixedPrepared(prepared) => TypedCauseV1::FixedPrepared(prepared.preparation_id),
            Self::FixedCause(cause) => TypedCauseV1::FixedCause(*cause),
            Self::BoundedRead(disposition) => match disposition {
                D::Commit {
                    preparation,
                    evaluation,
                } => TypedCauseV1::ReadCommit(
                    preparation.preparation_id,
                    Box::new(evaluation.clone()),
                ),
                D::Failed {
                    evaluation,
                    uncovered,
                } => TypedCauseV1::ReadFailed(Box::new(evaluation.clone()), uncovered.clone()),
                D::RefusedOutsideKeys {
                    evaluation,
                    uncovered,
                } => TypedCauseV1::ReadOutsideKeys(Box::new(evaluation.clone()), uncovered.clone()),
                D::Obstructed(obstruction) => TypedCauseV1::ReadObstructed(obstruction.clone()),
                D::Violated(violation) => TypedCauseV1::ReadViolated(violation.clone()),
                D::Void(limit) => TypedCauseV1::ReadVoid(*limit),
            },
        }
    }
}

/// Prepares one admitted Action at its deciding parent and keeps the typed
/// result (ruling C016 Table 69; flyingrobots/echo#1065 and #1372): the
/// installation, authority and basis checks, the evaluation step on the
/// program kind's evaluator, and then, for a fixed operation, whether its
/// application basis is what the parent holds. The writer and recovery both
/// call it, through [`prepare_operation_through_v1`], so a recorded cause is
/// compared against the cause the writer's own function gives.
#[expect(
    clippy::too_many_arguments,
    reason = "the preparation inputs plus the evaluator call"
)]
pub(crate) fn prepare_action_typed_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: &AdmittedEchoOperationInvocation,
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    authority: &EchoOperationEvaluationAuthorityV1,
    origin_corroborated: bool,
    call: &mut dyn admitted_evaluator::EvaluationCall,
) -> TypedPreparationV1 {
    let typed = evaluate_action_typed_v1(
        installed,
        admitted,
        deciding_basis,
        state,
        policy_id,
        authority,
        origin_corroborated,
        call,
    );
    // A request that is refused anyway keeps its reason, so this comes last
    // (flyingrobots/echo#1859). An operation that evaluated has read its
    // node within its budget, so the parent's application basis is there.
    if matches!(typed, TypedPreparationV1::FixedPrepared(_))
        && !installed.is_some_and(|installed| {
            current_application_basis(installed, &admitted.invocation, state)
                .is_ok_and(|held| held == admitted.invocation.evaluation_basis.application_basis)
        })
    {
        return TypedPreparationV1::FixedCause(
            admitted_evaluator::FixedOperationCause::PreconditionMismatch,
        );
    }
    typed
}

/// [`prepare_action_typed_v1`] without its last step: a fixed operation that
/// evaluates is prepared, also when its application basis is false.
#[expect(
    clippy::too_many_arguments,
    reason = "the preparation inputs plus the evaluator call"
)]
fn evaluate_action_typed_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: &AdmittedEchoOperationInvocation,
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    authority: &EchoOperationEvaluationAuthorityV1,
    origin_corroborated: bool,
    call: &mut dyn admitted_evaluator::EvaluationCall,
) -> TypedPreparationV1 {
    use EchoOperationObstructionKindV1 as Kind;
    // The fault witness's fixed violator (test builds only; #1279 review).
    if effect_tick::injected_fixed_invariant(admitted.invocation_id.as_hash()) {
        return TypedPreparationV1::Refused(Kind::EvaluationAuthorityMismatch);
    }
    let Some(installed) = installed else {
        return TypedPreparationV1::Refused(Kind::OperationUnavailable);
    };
    if installed.package_id != admitted.invocation.package_id
        || *installed.operation_coordinate != *admitted.invocation.operation_coordinate
        || installed.installed_operation_id != admitted.installed_operation_id
    {
        return TypedPreparationV1::Refused(Kind::OperationUnavailable);
    }
    if !admitted.evaluation_authority.same_owner(authority) {
        return TypedPreparationV1::Refused(Kind::EvaluationAuthorityMismatch);
    }
    if action_record::action_basis_validity_v1(
        installed,
        &admitted.invocation,
        deciding_basis,
        state,
        origin_corroborated,
    )
    .is_err()
    {
        return TypedPreparationV1::BasisInvalid;
    }
    // The fault witness's fixed cause (test builds only; echo#1829).
    if let Some(cause) = effect_tick::injected_fixed_cause(admitted.invocation_id.as_hash()) {
        return TypedPreparationV1::FixedCause(cause);
    }

    let parent = admitted_evaluator::FrozenParent {
        state,
        basis: deciding_basis,
        policy_id,
    };
    let compare_and_set;
    let create_if_absent;
    let bounded_read;
    let evaluator: &dyn admitted_evaluator::AdmittedEvaluator = match &installed.program {
        EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        } => {
            compare_and_set = admitted_evaluator::CompareAndSetEvaluator::new(
                installed,
                *required_node_type,
                *required_attachment_type,
                *max_replacement_bytes,
            );
            &compare_and_set
        }
        EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        } => {
            create_if_absent = admitted_evaluator::CreateIfAbsentEvaluator::new(
                installed,
                *required_node_type,
                *required_attachment_type,
                *max_replacement_bytes,
            );
            &create_if_absent
        }
        // C014 K3 step 4: the bounded read runs on the frozen parent under
        // the effective limits of its installed ceilings and its delegation.
        EchoOperationProgram::BoundedRead(program) => {
            bounded_read = bounded_read_evaluator::BoundedReadEvaluator::new(
                program,
                bounded_read_commit::effective_ceilings(program, admitted),
            );
            &bounded_read
        }
        // An unsupported preparation route: this kind has no evaluator.
        // A program and invocation disagreement (O2) is the fixed
        // evaluators' own `ProgramInvocationKindMismatch`.
        EchoOperationProgram::EdictEffect(_) => {
            return TypedPreparationV1::Refused(Kind::OperationUnavailable);
        }
    };
    let verdict = call.call(evaluator, admitted, &parent);
    if let EchoOperationProgram::BoundedRead(_) = &installed.program {
        return TypedPreparationV1::BoundedRead(bounded_read_commit::dispose(
            installed, admitted, &parent, verdict,
        ));
    }
    match verdict {
        Ok(verdict) => match verdict.into_fixed_preparation() {
            Ok(prepared) => TypedPreparationV1::FixedPrepared(Box::new(prepared)),
            Err(Some(cause)) => TypedPreparationV1::FixedCause(cause),
            Err(None) => TypedPreparationV1::Refused(Kind::OperationUnavailable),
        },
        // No fixed evaluator reports an infrastructure fault (C007, Tables
        // 38 and 39).
        Err(admitted_evaluator::InfrastructureFault::OperationalLimit(_)) => {
            TypedPreparationV1::Refused(Kind::OperationUnavailable)
        }
    }
}

/// The public preparation result a typed preparation projects to. Today's
/// results are unchanged: `EchoOperationPreparationV1` and the fixed
/// obstruction kinds are derived from the typed result (ruling C016, "What
/// #1065 changes in preparation").
pub(crate) fn project_typed_preparation_v1(
    installed: Option<&InstalledEchoOperation>,
    admitted: AdmittedEchoOperationInvocation,
    typed: TypedPreparationV1,
) -> EchoOperationPreparationV1 {
    if let Some(wrong) = mislabelled(&admitted) {
        return wrong;
    }
    let package_id = admitted.invocation.package_id;
    let invocation_id = admitted.invocation_id;
    let refusal = |kind, cause| EchoOperationObstructionV1 {
        kind,
        cause,
        package_id,
        installed_operation_id: admitted.installed_operation_id,
        invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
            policy_id: admitted.admission_policy_id,
            maximum_budget: admitted.admission_policy.maximum_delegated_budget,
            admission_id: admitted.admission_id,
        }),
        invocation_id,
        evaluation_basis_id: admitted.invocation.evaluation_basis.identity(),
        decision_coordinate: None,
    };
    // A fixed invariant cause: tag 9 class 4 with its fixed evidence, which
    // aborts a unit with a bounded read (O10; C016 N2 rules 5a and 6).
    let fixed_violator = |refused: EchoOperationObstructionV1| {
        EchoOperationPreparationV1::Violated(Box::new(EchoOperationViolatorV1 {
            violation: EchoOperationViolationV1::FixedInvariant(Box::new(refused.clone())),
            obstruction: refused,
        }))
    };
    // A refusal with no evaluator cause: rule 5a's cause 0 for code 1. Code
    // 12 (`EvaluationAuthorityMismatch`) is an invariant cause.
    let obstruction = |kind| {
        let refused = refusal(kind, action_record::ObstructionCauseV1::NONE);
        if kind == EchoOperationObstructionKindV1::EvaluationAuthorityMismatch {
            return fixed_violator(refused);
        }
        EchoOperationPreparationV1::Obstructed(refused)
    };
    let is_bounded_read = matches!(
        installed.map(|installed| &installed.program),
        Some(EchoOperationProgram::BoundedRead(_))
    );
    let (prepared, bounded_read) = match typed {
        TypedPreparationV1::Refused(kind) => return obstruction(kind),
        // A bounded read never takes the dependency-scoped path: its stale
        // refusal is tag 5 of ruling C016 (C014 K3 step 2).
        TypedPreparationV1::BasisInvalid if is_bounded_read => {
            return EchoOperationPreparationV1::BoundedRead(Box::new(
                EchoOperationBoundedReadPreparationV1 {
                    arm: EchoOperationBoundedReadArmV1::RefusedStale {
                        invocation_id,
                        evaluation_basis_id: admitted.invocation.evaluation_basis.identity(),
                    },
                    observation: None,
                },
            ));
        }
        TypedPreparationV1::BasisInvalid => {
            return obstruction(EchoOperationObstructionKindV1::BasisChanged)
        }
        TypedPreparationV1::FixedPrepared(prepared) => (*prepared, None),
        // C016 N2 rule 5a keeps the cause; an invariant cause is a
        // violator, which aborts a unit with a bounded read (O10).
        TypedPreparationV1::FixedCause(cause) => {
            let refused = refusal(cause.kind(), action_record::ObstructionCauseV1::of(cause));
            return if cause.class() == admitted_evaluator::OutcomeClass::Invariant {
                fixed_violator(refused)
            } else {
                EchoOperationPreparationV1::Obstructed(refused)
            };
        }
        TypedPreparationV1::BoundedRead(disposition) => match disposition {
            bounded_read_commit::BoundedReadDisposition::Commit {
                preparation,
                evaluation,
            } => (preparation, Some(Box::new(evaluation))),
            // C014 K3 steps 4 and 6: a void attempt has no observation, is
            // carried forward unsettled and records nothing (C003 Table 22,
            // "Void only"); the scheduler keeps it pending.
            bounded_read_commit::BoundedReadDisposition::Void(limit) => {
                return EchoOperationPreparationV1::Void(EchoOperationVoidCauseV1::of(limit))
            }
            // A violation: tag 9, which aborts the unit (O10). Its
            // obstruction is never settled: its unit holds a bounded read.
            bounded_read_commit::BoundedReadDisposition::Violated(violation) => {
                return EchoOperationPreparationV1::Violated(Box::new(EchoOperationViolatorV1 {
                    obstruction: refusal(
                        EchoOperationObstructionKindV1::OperationUnavailable,
                        action_record::ObstructionCauseV1::NONE,
                    ),
                    violation: bounded_read_commit::violation_record(violation),
                }));
            }
            // Ruling C016 Table 66: a language failure (tag 6) and an
            // uncovered success (tag 7), each with its observation and
            // coverage evidence, and the aperture stop (tag 8).
            disposition @ (bounded_read_commit::BoundedReadDisposition::Failed { .. }
            | bounded_read_commit::BoundedReadDisposition::RefusedOutsideKeys {
                ..
            }
            | bounded_read_commit::BoundedReadDisposition::Obstructed(_)) => {
                return match bounded_read_commit::terminal_arm(&admitted, disposition) {
                    Some(prepared) => EchoOperationPreparationV1::BoundedRead(Box::new(prepared)),
                    // `dispose` decides an unobservable run as a violation,
                    // so every evaluated arm has its observation.
                    None => {
                        EchoOperationPreparationV1::Violated(Box::new(EchoOperationViolatorV1 {
                            obstruction: refusal(
                                EchoOperationObstructionKindV1::OperationUnavailable,
                                action_record::ObstructionCauseV1::NONE,
                            ),
                            violation: EchoOperationViolationV1::Program {
                                error: 5,
                                detail: None,
                            },
                        }))
                    }
                };
            }
        },
    };
    let Some(installed) = installed else {
        unreachable!("a prepared consequence has an installation");
    };
    let admitted_evaluator::FixedPreparation {
        scope,
        declared_footprint,
        actual_footprint,
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch,
        application_result,
        result_id,
        private_evaluation_id,
        preparation_id,
    } = prepared;
    // The Action keeps its origin basis, even when dependency-scoped validity
    // (#837) lets it commit onto a later parent; it is never re-stamped. The
    // receipt records that parent in its Tick fields.
    let origin_basis = admitted.invocation.evaluation_basis;
    EchoOperationPreparationV1::Prepared(Box::new(PreparedEchoOperationV1 {
        scope,
        bounded_read,
        installed: installed.clone(),
        invocation: admitted.invocation,
        invocation_id,
        canonical_invocation_bytes: admitted.canonical_invocation_bytes,
        invocation_admission_policy_id: admitted.admission_policy_id,
        invocation_admission_maximum_budget: admitted.admission_policy.maximum_delegated_budget,
        invocation_admission_id: admitted.admission_id,
        evaluation_basis: origin_basis,
        declared_footprint,
        actual_footprint,
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch,
        application_result,
        result_id,
        private_evaluation_id,
        preparation_id,
        evaluation_authority: admitted.evaluation_authority,
    }))
}

/// Terminal posture bound by an executable-operation receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationTerminalPostureV1 {
    /// The exact prepared patch entered the parent worldline.
    Committed,
    /// The parent basis changed; no prepared patch entered history.
    NotCommittedBasisChanged,
    /// The admitted package was unavailable at the commit crossing.
    NotCommittedInstallationUnavailable,
    /// Private evaluation belongs to another Echo runtime owner.
    NotCommittedEvaluationAuthorityMismatch,
}

/// Typed receipt for the exact executable semantics and terminal outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationReceiptV1 {
    package_id: EchoOperationPackageIdV1,
    package_admission_id: EchoOperationPackageAdmissionIdV1,
    installed_operation_id: InstalledEchoOperationIdV1,
    operation_coordinate: String,
    semantic_identity: Hash,
    lawpack_identity: Option<Hash>,
    target_profile_identity: Hash,
    interpreter_profile_identity: Hash,
    intrinsic_profile_identity: Hash,
    package_admission_policy_id: Hash,
    authority_profile_identity: Hash,
    authority_grant_identity: Hash,
    invocation_admission_policy_id: Hash,
    invocation_admission_maximum_budget: EchoOperationBudgetV1,
    invocation_admission_id: EchoOperationInvocationAdmissionIdV1,
    program_id: EchoOperationProgramIdV1,
    invocation_id: EchoOperationInvocationIdV1,
    invocation_bytes_digest: Hash,
    evaluation_basis: EchoOperationEvaluationBasisV1,
    evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    declared_footprint_digest: Hash,
    actual_footprint_digest: Hash,
    delegated_budget: EchoOperationBudgetV1,
    consumed_budget: EchoOperationBudgetV1,
    private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    preparation_id: PreparedEchoOperationIdV1,
    prepared_patch_digest: Hash,
    prepared_result_id: EchoOperationResultIdV1,
    prepared_application_result: Option<EchoOperationApplicationResultV1>,
    committed_patch_digest: Option<Hash>,
    committed_result_id: Option<EchoOperationResultIdV1>,
    committed_application_result: Option<EchoOperationApplicationResultV1>,
    state_root_before: Hash,
    state_root_after: Hash,
    commit_id: Hash,
    composition_digest: Option<Hash>,
    tick_receipt_digest: Hash,
    commit_global_tick: Option<GlobalTick>,
    worldline_tick_after: WorldlineTick,
    terminal_posture: EchoOperationTerminalPostureV1,
    terminal_outcome_digest: Hash,
    receipt_digest: Hash,
    /// The scheduler Tick coordinate which committed this receipt's Action
    /// (C003 I3). Held beside the receipt, outside its canonical bytes and
    /// digests; `None` outside the scheduler's Action batch.
    decision_coordinate: Option<EchoOperationActionDecisionCoordinateV1>,
}

impl EchoOperationReceiptV1 {
    /// Returns the scheduler Tick coordinate which committed this Action,
    /// with its member index in that Tick. `None` for a receipt that no
    /// scheduler Action batch decided.
    #[must_use]
    pub const fn decision_coordinate(&self) -> Option<EchoOperationActionDecisionCoordinateV1> {
        self.decision_coordinate
    }

    /// Returns the terminal disposition.
    #[must_use]
    pub const fn terminal_posture(&self) -> EchoOperationTerminalPostureV1 {
        self.terminal_posture
    }

    /// Returns the admitted package identity.
    #[must_use]
    pub const fn package_id(&self) -> EchoOperationPackageIdV1 {
        self.package_id
    }

    /// Returns Echo's package-admission evidence identity.
    #[must_use]
    pub const fn package_admission_id(&self) -> EchoOperationPackageAdmissionIdV1 {
        self.package_admission_id
    }

    /// Returns Echo's installed-operation identity.
    #[must_use]
    pub const fn installed_operation_id(&self) -> InstalledEchoOperationIdV1 {
        self.installed_operation_id
    }

    /// Returns the public Edict operation coordinate.
    #[must_use]
    pub fn operation_coordinate(&self) -> &str {
        &self.operation_coordinate
    }

    /// Returns the canonical invocation identity admitted by Echo.
    #[must_use]
    pub const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        self.invocation_id
    }

    /// Returns the separately domain-bound digest of canonical invocation bytes.
    #[must_use]
    pub const fn invocation_bytes_digest(&self) -> Hash {
        self.invocation_bytes_digest
    }

    /// Returns the exact program identity subordinate to the package.
    #[must_use]
    pub const fn program_id(&self) -> EchoOperationProgramIdV1 {
        self.program_id
    }

    /// Returns the exact private-evaluation basis identity.
    #[must_use]
    pub const fn evaluation_basis_id(&self) -> EchoOperationEvaluationBasisIdV1 {
        self.evaluation_basis_id
    }

    /// Returns the exact complete basis value used during private evaluation.
    #[must_use]
    pub const fn evaluation_basis(&self) -> EchoOperationEvaluationBasisV1 {
        self.evaluation_basis
    }

    /// Returns the invocation-derived declared-footprint identity.
    #[must_use]
    pub const fn declared_footprint_digest(&self) -> Hash {
        self.declared_footprint_digest
    }

    /// Returns the evaluator-recorded actual-footprint identity.
    #[must_use]
    pub const fn actual_footprint_digest(&self) -> Hash {
        self.actual_footprint_digest
    }

    /// Returns the invocation's admitted delegated budget.
    #[must_use]
    pub const fn delegated_budget(&self) -> EchoOperationBudgetV1 {
        self.delegated_budget
    }

    /// Returns the resource budget consumed during private evaluation.
    #[must_use]
    pub const fn consumed_budget(&self) -> EchoOperationBudgetV1 {
        self.consumed_budget
    }

    /// Returns the invocation-admission evidence consumed by evaluation.
    #[must_use]
    pub const fn invocation_admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.invocation_admission_id
    }

    pub(crate) const fn retained_invocation_admission_policy_id(&self) -> Hash {
        self.invocation_admission_policy_id
    }

    pub(crate) const fn retained_invocation_admission_maximum_budget(
        &self,
    ) -> EchoOperationBudgetV1 {
        self.invocation_admission_maximum_budget
    }

    /// Returns the bounded private-evaluation identity.
    #[must_use]
    pub const fn private_evaluation_id(&self) -> EchoOperationPrivateEvaluationIdV1 {
        self.private_evaluation_id
    }

    /// Returns the complete preparation identity.
    #[must_use]
    pub const fn preparation_id(&self) -> PreparedEchoOperationIdV1 {
        self.preparation_id
    }

    /// Returns the typed result produced during private evaluation.
    #[must_use]
    pub const fn prepared_result_id(&self) -> EchoOperationResultIdV1 {
        self.prepared_result_id
    }

    /// Returns the exact typed application result produced during evaluation.
    #[must_use]
    pub const fn prepared_application_result(&self) -> Option<&EchoOperationApplicationResultV1> {
        self.prepared_application_result.as_ref()
    }

    /// Returns the typed result only when it entered the committed consequence.
    #[must_use]
    pub const fn committed_result_id(&self) -> Option<EchoOperationResultIdV1> {
        self.committed_result_id
    }

    /// Returns the exact typed application result only when it committed.
    #[must_use]
    pub const fn committed_application_result(&self) -> Option<&EchoOperationApplicationResultV1> {
        self.committed_application_result.as_ref()
    }

    /// Returns the parent-visible patch digest only for a committed consequence.
    #[must_use]
    pub const fn committed_patch_digest(&self) -> Option<Hash> {
        self.committed_patch_digest
    }

    /// Returns the evaluated candidate patch identity, committed or not.
    #[must_use]
    pub const fn prepared_patch_digest(&self) -> Hash {
        self.prepared_patch_digest
    }

    /// Returns composition evidence only for a committed consequence.
    ///
    /// Direct compatibility commits bind singleton composition. Scheduler-owned
    /// Action receipts bind the exact composite Tick consequence.
    #[must_use]
    pub const fn composition_digest(&self) -> Option<Hash> {
        self.composition_digest
    }

    /// Replaces composition evidence for adversarial recovery tests.
    #[cfg(any(test, feature = "host_test"))]
    pub fn replace_composition_digest_for_test(&mut self, composition_digest: Hash) {
        self.composition_digest = Some(composition_digest);
    }

    /// Returns the closed terminal-outcome identity.
    #[must_use]
    pub const fn terminal_outcome_digest(&self) -> Hash {
        self.terminal_outcome_digest
    }

    /// Returns the graph-state root at the terminal commit crossing's start.
    #[must_use]
    pub const fn state_root_before(&self) -> Hash {
        self.state_root_before
    }

    /// Returns the graph-state root after the terminal crossing.
    #[must_use]
    pub const fn state_root_after(&self) -> Hash {
        self.state_root_after
    }

    /// Returns the committed consequence identity, or the zero sentinel when not committed.
    #[must_use]
    pub const fn commit_id(&self) -> Hash {
        self.commit_id
    }

    /// Returns the commit's global tick, or `None` when no consequence committed.
    #[must_use]
    pub const fn commit_global_tick(&self) -> Option<GlobalTick> {
        self.commit_global_tick
    }

    /// Returns the worldline frontier tick after the terminal crossing.
    #[must_use]
    pub const fn worldline_tick_after(&self) -> WorldlineTick {
        self.worldline_tick_after
    }

    /// Returns the content identity of this typed receipt.
    #[must_use]
    pub const fn digest(&self) -> Hash {
        self.receipt_digest
    }

    pub(crate) const fn tick_receipt_digest(&self) -> Hash {
        self.tick_receipt_digest
    }

    /// Encodes the complete typed receipt as canonical Edict CBOR.
    pub fn to_canonical_bytes(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        encode_canonical_cbor_v1(&self.to_value()).map_err(canonical_error)
    }

    fn to_value(&self) -> CanonicalValueV1 {
        let mut fields = Vec::from([
            (
                "actual_footprint_digest",
                hash_value(self.actual_footprint_digest),
            ),
            (
                "authority_grant_identity",
                hash_value(self.authority_grant_identity),
            ),
            (
                "authority_profile_identity",
                hash_value(self.authority_profile_identity),
            ),
            ("commit_id", hash_value(self.commit_id)),
            (
                "commit_global_tick",
                self.commit_global_tick
                    .map_or(CanonicalValueV1::Null, |tick| uint_value(tick.as_u64())),
            ),
            ("consumed_budget", self.consumed_budget.to_value()),
            (
                "composition_digest",
                self.composition_digest
                    .map_or(CanonicalValueV1::Null, hash_value),
            ),
            (
                "declared_footprint_digest",
                hash_value(self.declared_footprint_digest),
            ),
            ("delegated_budget", self.delegated_budget.to_value()),
            ("evaluation_basis", self.evaluation_basis.to_value()),
            (
                "evaluation_basis_id",
                hash_value(self.evaluation_basis_id.as_hash()),
            ),
            (
                "installed_operation_id",
                hash_value(self.installed_operation_id.as_hash()),
            ),
            (
                "interpreter_profile_identity",
                hash_value(self.interpreter_profile_identity),
            ),
            (
                "intrinsic_profile_identity",
                hash_value(self.intrinsic_profile_identity),
            ),
            (
                "invocation_admission_id",
                hash_value(self.invocation_admission_id.as_hash()),
            ),
            (
                "invocation_admission_policy_id",
                hash_value(self.invocation_admission_policy_id),
            ),
            (
                "invocation_admission_maximum_budget",
                self.invocation_admission_maximum_budget.to_value(),
            ),
            (
                "invocation_bytes_digest",
                hash_value(self.invocation_bytes_digest),
            ),
            ("invocation_id", hash_value(self.invocation_id.as_hash())),
            (
                "lawpack_identity",
                self.lawpack_identity
                    .map_or(CanonicalValueV1::Null, hash_value),
            ),
            (
                "operation_coordinate",
                text_value(&self.operation_coordinate),
            ),
            (
                "package_admission_policy_id",
                hash_value(self.package_admission_policy_id),
            ),
            (
                "package_admission_id",
                hash_value(self.package_admission_id.as_hash()),
            ),
            ("package_id", hash_value(self.package_id.as_hash())),
            (
                "prepared_patch_digest",
                hash_value(self.prepared_patch_digest),
            ),
            (
                "prepared_result_id",
                hash_value(self.prepared_result_id.as_hash()),
            ),
            ("preparation_id", hash_value(self.preparation_id.as_hash())),
            (
                "private_evaluation_id",
                hash_value(self.private_evaluation_id.as_hash()),
            ),
            (
                "committed_patch_digest",
                self.committed_patch_digest
                    .map_or(CanonicalValueV1::Null, hash_value),
            ),
            (
                "committed_result_id",
                self.committed_result_id
                    .map_or(CanonicalValueV1::Null, |id| hash_value(id.as_hash())),
            ),
            ("program_id", hash_value(self.program_id.as_hash())),
            ("receipt_digest", hash_value(self.receipt_digest)),
            ("schema", text_value("echo.operation-receipt/v1")),
            ("semantic_identity", hash_value(self.semantic_identity)),
            ("state_root_after", hash_value(self.state_root_after)),
            ("state_root_before", hash_value(self.state_root_before)),
            (
                "target_profile_identity",
                hash_value(self.target_profile_identity),
            ),
            (
                "terminal_posture",
                text_value(match self.terminal_posture {
                    EchoOperationTerminalPostureV1::Committed => "committed",
                    EchoOperationTerminalPostureV1::NotCommittedBasisChanged => {
                        "not-committed:basis-changed"
                    }
                    EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable => {
                        "not-committed:installation-unavailable"
                    }
                    EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch => {
                        "not-committed:evaluation-authority-mismatch"
                    }
                }),
            ),
            (
                "terminal_outcome_digest",
                hash_value(self.terminal_outcome_digest),
            ),
            ("tick_receipt_digest", hash_value(self.tick_receipt_digest)),
            (
                "worldline_tick_after",
                uint_value(self.worldline_tick_after.as_u64()),
            ),
        ]);
        if let Some(prepared_application_result) = &self.prepared_application_result {
            fields.push((
                "prepared_application_result",
                prepared_application_result.to_value(),
            ));
            fields.push((
                "committed_application_result",
                self.committed_application_result.as_ref().map_or(
                    CanonicalValueV1::Null,
                    EchoOperationApplicationResultV1::to_value,
                ),
            ));
        }
        CanonicalValueV1::Map(
            fields
                .into_iter()
                .map(|(key, value)| (text_value(key), value))
                .collect(),
        )
    }

    pub(crate) fn from_canonical_bytes(bytes: &[u8]) -> Result<Self, EchoOperationArtifactErrorV1> {
        Self::decode_canonical_bytes(bytes, false)
    }

    fn from_action_batch_canonical_bytes(
        bytes: &[u8],
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        Self::decode_canonical_bytes(bytes, true)
    }

    fn decode_canonical_bytes(
        bytes: &[u8],
        allow_composite_context: bool,
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let value = decode_canonical_cbor_v1(bytes).map_err(canonical_error)?;
        let has_application_result = match &value {
            CanonicalValueV1::Map(entries) => entries.iter().any(|(key, _)| {
                key == &CanonicalValueV1::Text("prepared_application_result".to_owned())
                    || key == &CanonicalValueV1::Text("committed_application_result".to_owned())
            }),
            _ => false,
        };
        let mut expected_fields = vec![
            "actual_footprint_digest",
            "authority_grant_identity",
            "authority_profile_identity",
            "commit_global_tick",
            "commit_id",
            "committed_result_id",
            "composition_digest",
            "consumed_budget",
            "declared_footprint_digest",
            "delegated_budget",
            "evaluation_basis",
            "evaluation_basis_id",
            "installed_operation_id",
            "interpreter_profile_identity",
            "intrinsic_profile_identity",
            "invocation_admission_id",
            "invocation_admission_policy_id",
            "invocation_admission_maximum_budget",
            "invocation_bytes_digest",
            "invocation_id",
            "lawpack_identity",
            "operation_coordinate",
            "package_admission_id",
            "package_admission_policy_id",
            "package_id",
            "committed_patch_digest",
            "prepared_patch_digest",
            "prepared_result_id",
            "preparation_id",
            "private_evaluation_id",
            "program_id",
            "receipt_digest",
            "schema",
            "semantic_identity",
            "state_root_after",
            "state_root_before",
            "target_profile_identity",
            "terminal_posture",
            "terminal_outcome_digest",
            "tick_receipt_digest",
            "worldline_tick_after",
        ];
        if has_application_result {
            expected_fields.push("committed_application_result");
            expected_fields.push("prepared_application_result");
        }
        let mut fields = exact_text_map(value, &expected_fields)?;
        require_text(&mut fields, "schema", "echo.operation-receipt/v1")?;
        let terminal_posture = match take_text(&mut fields, "terminal_posture")?.as_str() {
            "committed" => EchoOperationTerminalPostureV1::Committed,
            "not-committed:basis-changed" => {
                EchoOperationTerminalPostureV1::NotCommittedBasisChanged
            }
            "not-committed:installation-unavailable" => {
                EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable
            }
            "not-committed:evaluation-authority-mismatch" => {
                EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch
            }
            _ => return Err(invalid_structure("unknown operation receipt posture")),
        };
        let commit_global_tick = match take_field(&mut fields, "commit_global_tick")? {
            CanonicalValueV1::Null => None,
            CanonicalValueV1::Integer(value) => Some(GlobalTick::from_raw(i128_to_u64(value)?)),
            _ => return Err(invalid_structure("commit_global_tick must be null or uint")),
        };
        let mut receipt = Self {
            package_id: EchoOperationPackageIdV1(take_hash(&mut fields, "package_id")?),
            package_admission_id: EchoOperationPackageAdmissionIdV1(take_hash(
                &mut fields,
                "package_admission_id",
            )?),
            installed_operation_id: InstalledEchoOperationIdV1(take_hash(
                &mut fields,
                "installed_operation_id",
            )?),
            operation_coordinate: take_text(&mut fields, "operation_coordinate")?,
            semantic_identity: take_hash(&mut fields, "semantic_identity")?,
            lawpack_identity: take_optional_hash(&mut fields, "lawpack_identity")?,
            target_profile_identity: take_hash(&mut fields, "target_profile_identity")?,
            interpreter_profile_identity: take_hash(&mut fields, "interpreter_profile_identity")?,
            intrinsic_profile_identity: take_hash(&mut fields, "intrinsic_profile_identity")?,
            package_admission_policy_id: take_hash(&mut fields, "package_admission_policy_id")?,
            authority_profile_identity: take_hash(&mut fields, "authority_profile_identity")?,
            authority_grant_identity: take_hash(&mut fields, "authority_grant_identity")?,
            invocation_admission_policy_id: take_hash(
                &mut fields,
                "invocation_admission_policy_id",
            )?,
            invocation_admission_maximum_budget: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "invocation_admission_maximum_budget",
            )?)?,
            invocation_admission_id: EchoOperationInvocationAdmissionIdV1(take_hash(
                &mut fields,
                "invocation_admission_id",
            )?),
            program_id: EchoOperationProgramIdV1(take_hash(&mut fields, "program_id")?),
            invocation_id: EchoOperationInvocationIdV1(take_hash(&mut fields, "invocation_id")?),
            invocation_bytes_digest: take_hash(&mut fields, "invocation_bytes_digest")?,
            evaluation_basis: EchoOperationEvaluationBasisV1::from_value(take_field(
                &mut fields,
                "evaluation_basis",
            )?)?,
            evaluation_basis_id: EchoOperationEvaluationBasisIdV1(take_hash(
                &mut fields,
                "evaluation_basis_id",
            )?),
            declared_footprint_digest: take_hash(&mut fields, "declared_footprint_digest")?,
            actual_footprint_digest: take_hash(&mut fields, "actual_footprint_digest")?,
            delegated_budget: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "delegated_budget",
            )?)?,
            consumed_budget: EchoOperationBudgetV1::from_value(take_field(
                &mut fields,
                "consumed_budget",
            )?)?,
            private_evaluation_id: EchoOperationPrivateEvaluationIdV1(take_hash(
                &mut fields,
                "private_evaluation_id",
            )?),
            preparation_id: PreparedEchoOperationIdV1(take_hash(&mut fields, "preparation_id")?),
            prepared_patch_digest: take_hash(&mut fields, "prepared_patch_digest")?,
            prepared_result_id: EchoOperationResultIdV1(take_hash(
                &mut fields,
                "prepared_result_id",
            )?),
            prepared_application_result: if has_application_result {
                Some(EchoOperationApplicationResultV1::from_value(take_field(
                    &mut fields,
                    "prepared_application_result",
                )?)?)
            } else {
                None
            },
            committed_patch_digest: match take_field(&mut fields, "committed_patch_digest")? {
                CanonicalValueV1::Null => None,
                CanonicalValueV1::Bytes(bytes) => Some(bytes.try_into().map_err(|_| {
                    invalid_structure("committed_patch_digest must be exactly 32 bytes")
                })?),
                _ => {
                    return Err(invalid_structure(
                        "committed_patch_digest must be null or 32 bytes",
                    ))
                }
            },
            committed_result_id: take_optional_hash(&mut fields, "committed_result_id")?
                .map(EchoOperationResultIdV1),
            committed_application_result: if has_application_result {
                match take_field(&mut fields, "committed_application_result")? {
                    CanonicalValueV1::Null => None,
                    value => Some(EchoOperationApplicationResultV1::from_value(value)?),
                }
            } else {
                None
            },
            state_root_before: take_hash(&mut fields, "state_root_before")?,
            state_root_after: take_hash(&mut fields, "state_root_after")?,
            commit_id: take_hash(&mut fields, "commit_id")?,
            composition_digest: take_optional_hash(&mut fields, "composition_digest")?,
            tick_receipt_digest: take_hash(&mut fields, "tick_receipt_digest")?,
            commit_global_tick,
            worldline_tick_after: WorldlineTick::from_raw(take_u64(
                &mut fields,
                "worldline_tick_after",
            )?),
            terminal_posture,
            terminal_outcome_digest: take_hash(&mut fields, "terminal_outcome_digest")?,
            receipt_digest: take_hash(&mut fields, "receipt_digest")?,
            decision_coordinate: None,
        };
        if receipt.evaluation_basis.identity() != receipt.evaluation_basis_id {
            return Err(invalid_structure(
                "operation receipt basis identity does not match complete basis",
            ));
        }
        if package_admission_id(receipt.package_id, receipt.package_admission_policy_id)
            != receipt.package_admission_id
        {
            return Err(invalid_structure(
                "operation receipt package-admission identity mismatch",
            ));
        }
        if invocation_admission_id(
            receipt.installed_operation_id,
            receipt.invocation_id,
            receipt.invocation_admission_policy_id,
            receipt.evaluation_basis_id,
        ) != receipt.invocation_admission_id
        {
            return Err(invalid_structure(
                "operation receipt invocation-admission identity mismatch",
            ));
        }
        let retained_invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
            receipt.authority_profile_identity,
            receipt.authority_grant_identity,
            receipt.invocation_admission_maximum_budget,
        );
        if retained_invocation_policy.identity() != receipt.invocation_admission_policy_id {
            return Err(invalid_structure(
                "operation receipt invocation-admission policy identity mismatch",
            ));
        }
        if !receipt
            .delegated_budget
            .fits_within(receipt.invocation_admission_maximum_budget)
            || !receipt
                .consumed_budget
                .fits_within(receipt.delegated_budget)
            || !receipt.consumed_budget.is_nonzero()
        {
            return Err(invalid_structure(
                "operation receipt budget evidence is internally inconsistent",
            ));
        }
        if receipt.declared_footprint_digest != receipt.actual_footprint_digest {
            return Err(invalid_structure(
                "operation receipt actual footprint differs from the v1 exact contract",
            ));
        }
        if private_evaluation_id_from_parts(
            receipt.installed_operation_id,
            receipt.program_id,
            receipt.invocation_admission_id,
            receipt.invocation_id,
            receipt.evaluation_basis_id,
            receipt.declared_footprint_digest,
            receipt.actual_footprint_digest,
            receipt.consumed_budget,
            receipt.prepared_patch_digest,
            receipt.prepared_result_id,
            receipt
                .prepared_application_result
                .as_ref()
                .map(EchoOperationApplicationResultV1::identity),
        ) != receipt.private_evaluation_id
        {
            return Err(invalid_structure(
                "operation receipt private-evaluation identity mismatch",
            ));
        }
        if preparation_id(
            receipt.private_evaluation_id,
            receipt.prepared_patch_digest,
            receipt.prepared_result_id,
        ) != receipt.preparation_id
        {
            return Err(invalid_structure(
                "operation receipt preparation identity mismatch",
            ));
        }
        if terminal_outcome_digest(&receipt) != receipt.terminal_outcome_digest {
            return Err(invalid_structure(
                "operation receipt terminal-outcome identity mismatch",
            ));
        }
        let retained_digest = receipt.receipt_digest;
        receipt.receipt_digest = [0; 32];
        let expected_digest = receipt_digest(&receipt);
        receipt.receipt_digest = retained_digest;
        if retained_digest != expected_digest {
            return Err(invalid_structure("operation receipt digest mismatch"));
        }
        let expected_composition_digest = singleton_composition_digest_from_parts(
            receipt.preparation_id,
            receipt.prepared_patch_digest,
            receipt.prepared_result_id,
            receipt.evaluation_basis_id,
            receipt.actual_footprint_digest,
        );
        match receipt.terminal_posture {
            EchoOperationTerminalPostureV1::Committed
                if receipt.commit_global_tick.is_none()
                    || receipt.commit_id == [0; 32]
                    || receipt.tick_receipt_digest == [0; 32]
                    || receipt.committed_patch_digest.is_none()
                    || receipt.committed_result_id != Some(receipt.prepared_result_id)
                    || receipt.committed_application_result
                        != receipt.prepared_application_result
                    || receipt.composition_digest.is_none()
                    || (receipt.committed_patch_digest != Some(receipt.prepared_patch_digest)
                        && !allow_composite_context)
                    || (receipt.committed_patch_digest == Some(receipt.prepared_patch_digest)
                        && receipt.composition_digest != Some(expected_composition_digest))
                    // The basis is the Tick parent, or an earlier origin
                    // committed under dependency-scoped validity (#837),
                    // which recovery recomputes; it is never later.
                    || receipt.evaluation_basis.worldline_tick >= receipt.worldline_tick_after
                    || (receipt.evaluation_basis.worldline_tick.as_u64().checked_add(1)
                        == Some(receipt.worldline_tick_after.as_u64())
                        && receipt.state_root_before != receipt.evaluation_basis.state_root) =>
            {
                return Err(invalid_structure(
                    "committed receipt is missing commit or tick evidence",
                ));
            }
            EchoOperationTerminalPostureV1::NotCommittedBasisChanged
            | EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable
            | EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch
                if receipt.commit_global_tick.is_some()
                    || receipt.commit_id != [0; 32]
                    || receipt.tick_receipt_digest != [0; 32]
                    || receipt.committed_patch_digest.is_some()
                    || receipt.committed_result_id.is_some()
                    || receipt.committed_application_result.is_some()
                    || receipt.composition_digest.is_some()
                    || receipt.state_root_before != receipt.state_root_after =>
            {
                return Err(invalid_structure(
                    "noncommitted receipt carries committed consequence evidence",
                ));
            }
            _ => {}
        }
        if receipt.to_canonical_bytes()? != bytes {
            return Err(artifact_error(
                EchoOperationArtifactErrorKindV1::NonCanonical,
                "receipt did not reproduce the exact retained bytes",
            ));
        }
        Ok(receipt)
    }
}

/// Terminal operation evidence, deliberately separate from generic [`TickReceipt`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationExecutionEvidenceV1 {
    receipt: EchoOperationReceiptV1,
    snapshot: Option<Snapshot>,
    tick_receipt: Option<TickReceipt>,
    patch: Option<WarpTickPatchV1>,
}

impl EchoOperationExecutionEvidenceV1 {
    /// Returns the typed operation receipt.
    #[must_use]
    pub const fn receipt(&self) -> &EchoOperationReceiptV1 {
        &self.receipt
    }

    /// Returns the committed snapshot, if the exact-basis crossing succeeded.
    #[must_use]
    pub const fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// Returns Echo's singleton commit receipt when committed.
    #[must_use]
    pub const fn tick_receipt(&self) -> Option<&TickReceipt> {
        self.tick_receipt.as_ref()
    }

    /// Returns the parent-visible committed patch, if any.
    #[must_use]
    pub const fn committed_patch(&self) -> Option<&WarpTickPatchV1> {
        self.patch.as_ref()
    }
}

pub(crate) fn retain_committed_execution_v1(
    evidence: &EchoOperationExecutionEvidenceV1,
) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
    if evidence.receipt.terminal_posture != EchoOperationTerminalPostureV1::Committed
        || evidence.snapshot.is_none()
        || evidence.tick_receipt.is_none()
        || evidence.patch.is_none()
    {
        return Err(invalid_structure(
            "WAL execution retention requires one committed operation consequence",
        ));
    }
    evidence.receipt.to_canonical_bytes()
}

pub(crate) fn recover_committed_execution_receipt_v1(
    bytes: &[u8],
) -> Result<EchoOperationReceiptV1, EchoOperationArtifactErrorV1> {
    let receipt = EchoOperationReceiptV1::from_canonical_bytes(bytes)?;
    if receipt.terminal_posture != EchoOperationTerminalPostureV1::Committed {
        return Err(invalid_structure(
            "WAL execution evidence cannot retain a noncommitted candidate patch",
        ));
    }
    Ok(receipt)
}

pub(crate) fn validate_receipt_installation_v1(
    receipt: &EchoOperationReceiptV1,
    installed: &InstalledEchoOperation,
) -> Result<(), EchoOperationArtifactErrorV1> {
    let package_evidence_matches = receipt.package_id == installed.package_id
        && receipt.package_admission_id == installed.package_admission_id
        && receipt.installed_operation_id == installed.installed_operation_id;
    let package_policy_matches =
        receipt.package_admission_policy_id == installed.admission_policy_id;
    let semantic_evidence_matches = receipt.operation_coordinate == *installed.operation_coordinate
        && receipt.semantic_identity == installed.semantic_identity
        && receipt.lawpack_identity == installed.lawpack_identity
        && receipt.target_profile_identity == installed.target_profile_identity
        && receipt.interpreter_profile_identity == installed.interpreter_profile_identity
        && receipt.intrinsic_profile_identity == installed.intrinsic_profile_identity
        && receipt.authority_profile_identity == installed.authority_profile_identity
        && receipt.evaluation_basis.application_basis.schema_identity
            == installed.application_basis_schema_identity
        && receipt.program_id == installed.program_id;
    let resource_evidence_matches = receipt
        .delegated_budget
        .fits_within(installed.budget_ceiling)
        && installed
            .program
            .minimum_budget()
            .fits_within(receipt.delegated_budget)
        && receipt
            .consumed_budget
            .fits_within(receipt.delegated_budget);
    let application_result_matches = match (
        installed.application_result_projection.as_deref(),
        receipt.prepared_application_result.as_ref(),
    ) {
        (None, None) => true,
        (Some(projection), Some(result)) => {
            let expected_projection_identity = projection.artifact_identity();
            let retained_projection_identity = result.projection_identity();
            retained_projection_identity == expected_projection_identity
                && result.output_type() == projection.output_type()
        }
        _ => false,
    };
    if !package_evidence_matches
        || !package_policy_matches
        || !semantic_evidence_matches
        || !resource_evidence_matches
        || !application_result_matches
    {
        return Err(invalid_structure(
            "operation receipt does not match its retained installation",
        ));
    }
    Ok(())
}

pub(crate) fn validate_receipt_application_result_v1(
    receipt: &EchoOperationReceiptV1,
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
) -> Result<(), EchoOperationArtifactErrorV1> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)?;
    // A bounded read has canonical application input, no projection and no
    // application result; its observation is reproduced by parent-state
    // replay, not here (flyingrobots/echo#1047).
    let result_matches = if matches!(installed.program, EchoOperationProgram::BoundedRead(_)) {
        invocation.kind == EchoOperationInvocationKind::BoundedRead
            && installed.application_result_projection.is_none()
            && receipt.prepared_application_result.is_none()
            && invocation
                .application_input_bytes
                .as_deref()
                .is_some_and(|input| decode_canonical_cbor_v1(input).is_ok())
    } else {
        match (
            installed.application_result_projection.as_deref(),
            receipt.prepared_application_result.as_ref(),
            invocation.application_input_bytes.as_deref(),
        ) {
            (None, None, None) => true,
            (Some(projection), Some(retained_result), Some(application_input_bytes)) => projection
                .evaluate(application_input_bytes)
                .is_ok_and(|expected_result| expected_result == *retained_result),
            _ => false,
        }
    };
    if !result_matches {
        return Err(invalid_structure(
            "operation receipt result does not reproduce from the retained invocation",
        ));
    }
    Ok(())
}

/// Failure while turning one complete private preparation into commit material.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum EchoOperationCommitErrorV1 {
    /// The parent-visible patch was structurally invalid.
    #[error(transparent)]
    Patch(#[from] TickPatchError),
    /// The worldline-local transaction coordinate cannot advance.
    #[error("executable-operation transaction coordinate overflow")]
    TransactionCoordinateOverflow,
    /// The candidate count cannot be represented by Tick blocker indices.
    #[error("executable-operation Action batch has too many candidates")]
    TooManyCandidates,
    /// More than one candidate claimed the same canonical ingress identity.
    #[error("executable-operation Action batch contains duplicate ingress identity")]
    DuplicateCandidateIngress,
    /// The Tick's attribution section does not account for its candidates
    /// exactly (#873): one record per submission, one entry per candidate.
    #[error("executable-operation Action batch attribution is invalid: {0}")]
    Attribution(#[from] crate::receipt::TickAttributionError),
    /// The batch decided a different number of candidates than it wrote
    /// receipt entries, so some decision would be unattributed.
    #[error(
        "executable-operation Action batch decided {decided} candidates but wrote {entries} receipt entries"
    )]
    AttributionIncomplete {
        /// Candidates the batch decided.
        decided: usize,
        /// Receipt entries the batch wrote.
        entries: usize,
    },
    /// A void preparation reached settlement. A void attempt is not settled
    /// (C014 K3 step 6): the scheduler keeps it out of the batch.
    #[error("a void executable-operation attempt reached Action batch settlement")]
    VoidCandidateSettled,
    /// A selected effect's evaluation hit a host fault: storage the host
    /// reserved could not be provisioned. This is an infrastructure fault,
    /// never an Action decision; the Tick stops and the effect stays
    /// undecided (#1258 review).
    #[error("an effect's evaluation hit a host allocation failure")]
    EffectHostAllocationFailed {
        /// The effect invocation being evaluated.
        invocation_id: Hash,
    },
    /// Test-only scheduler fault injected before Action Tick construction.
    #[cfg(all(feature = "trusted_runtime", any(test, feature = "host_test")))]
    #[error("injected executable-operation Action Tick construction failure")]
    InjectedTickConstructionFailure,
}

pub(crate) struct EchoOperationCommitMaterialV1 {
    pub evidence: EchoOperationExecutionEvidenceV1,
    pub snapshot: Snapshot,
    pub tick_receipt: TickReceipt,
    pub patch: WarpTickPatchV1,
}

pub(crate) struct SchedulerEchoOperationCandidateV1 {
    pub submission_id: Hash,
    pub ingress_id: Hash,
    pub scope: NodeKey,
    pub rule_id: Hash,
    pub preparation: EchoOperationPreparationV1,
}

pub(crate) struct EchoOperationActionBatchCommitMaterialV1 {
    pub snapshot: Snapshot,
    pub tick_receipt: TickReceipt,
    pub patch: WarpTickPatchV1,
    pub outcomes: Vec<(Hash, EchoOperationActionOutcomeV1)>,
    /// The Ambyte observation of each committed bounded read, by submission,
    /// from the evaluation that committed (flyingrobots/echo#1047).
    pub observations: BTreeMap<Hash, crate::AmbyteObservationV1>,
    /// Effects that stay pending (a D3 key deferral, M2 capacity, or a peer
    /// whose holders stayed pending), by ingress: returned to the inbox.
    pub pending: Vec<Hash>,
}

enum SchedulerEchoOperationDecisionV1 {
    Applied(Box<PreparedEchoOperationV1>),
    /// An effect's terminal decision; a committed one carries its patch.
    Effect {
        result: Box<EchoOperationEffectResultV1>,
        patch: Option<WarpTickPatchV1>,
    },
    Obstructed(EchoOperationObstructionV1),
    BoundedRead(Box<EchoOperationBoundedReadPreparationV1>),
    RejectedFootprintConflict(Box<EchoOperationFootprintConflictV1>),
}

/// What the Action-batch authority decided for one unit: a commit, or, for
/// a unit holding a bounded read in which no candidate commits, the terminal
/// decisions of its members with no commit (ruling C016 N6-b).
#[expect(
    clippy::large_enum_variant,
    reason = "moved once from settlement to the scheduler; boxing would add an allocation"
)]
pub(crate) enum EchoOperationActionBatchSettlementV1 {
    Commit(EchoOperationActionBatchCommitMaterialV1),
    /// (submission, ingress, decision), in canonical ingress order.
    NoCommit(Vec<(Hash, Hash, EchoOperationNoCommitDecisionV1)>),
}

impl EchoOperationActionBatchSettlementV1 {
    /// The commit material, when the unit committed.
    #[cfg(test)]
    pub(crate) fn into_commit(self) -> Option<EchoOperationActionBatchCommitMaterialV1> {
        match self {
            Self::Commit(material) => Some(material),
            Self::NoCommit(_) => None,
        }
    }
}

/// One member's decision in a unit that made no commit.
pub(crate) enum EchoOperationNoCommitDecisionV1 {
    /// A fixed host refusal or language-class result (tags 2 and 4).
    Fixed(EchoOperationObstructionV1),
    /// A bounded read's terminal arm (tags 5 to 8).
    BoundedRead(Box<EchoOperationBoundedReadPreparationV1>),
    /// A violator of an aborted unit (tag 9).
    Violated(Box<EchoOperationViolatorV1>),
    /// An evaluated peer of an aborted unit, pending with its evidence
    /// (tags 128 and 129; ruling C016 N3).
    Pending(action_record::PendingArmV1),
    /// An aperture stop under an abort: pending, nothing recorded (tag 0,
    /// cause 3).
    ApertureStopAborted,
    /// An effect's terminal arm, kept in a unit that made no commit (tag 11).
    Effect(Box<EchoOperationEffectResultV1>),
    /// A member deferred under D3 by a reservation it does not commit
    /// against: an effect never evaluated, or a fixed operation blocked by a
    /// refused effect's keys in a unit that made no commit. Pending (tag 0,
    /// cause 4).
    KeyDeferral,
}

impl EchoOperationNoCommitDecisionV1 {
    /// Whether the member stays pending: it is returned to the inbox and the
    /// next eligible Tick evaluates it again (ruling C016 N3).
    pub(crate) const fn is_pending(&self) -> bool {
        matches!(
            self,
            Self::Pending(_) | Self::ApertureStopAborted | Self::KeyDeferral
        )
    }
}

fn scheduler_composition_budget_obstruction_v1(
    prepared: &PreparedEchoOperationV1,
) -> EchoOperationObstructionV1 {
    EchoOperationObstructionV1 {
        cause: action_record::ObstructionCauseV1::NONE,
        kind: EchoOperationObstructionKindV1::BudgetExceeded,
        package_id: prepared.package_id(),
        installed_operation_id: prepared.installed_operation_id(),
        invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
            policy_id: prepared.invocation_admission_policy_id(),
            maximum_budget: prepared.invocation_admission_maximum_budget(),
            admission_id: prepared.invocation_admission_id(),
        }),
        invocation_id: prepared.invocation_id(),
        evaluation_basis_id: prepared.evaluation_basis().identity(),
        decision_coordinate: None,
    }
}

#[derive(Clone, Copy, Debug)]
struct EchoOperationTerminalMaterialV1 {
    posture: EchoOperationTerminalPostureV1,
    state_root_before: Hash,
    state_root_after: Hash,
    commit_id: Hash,
    tick_receipt_digest: Hash,
    commit_global_tick: Option<GlobalTick>,
    worldline_tick_after: WorldlineTick,
}

fn debug_assert_action_member_alignment_v1(decision_count: usize, receipt_entry_count: usize) {
    debug_assert_eq!(
        decision_count, receipt_entry_count,
        "Action member index is the Tick receipt entry index"
    );
}

pub(crate) fn action_batch_patch_from_preparations_v1(
    policy_id: u32,
    ordered_rule_ids: &[Hash],
    prepared: &[&PreparedEchoOperationV1],
) -> WarpTickPatchV1 {
    let patches = prepared
        .iter()
        .map(|member| member.patch())
        .collect::<Vec<_>>();
    action_batch_patch_from_member_patches_v1(policy_id, ordered_rule_ids, &patches)
}

/// The composite patch of the committing members' own patches, fixed
/// preparations and derived effects alike, in ingress order (#1258).
pub(crate) fn action_batch_patch_from_member_patches_v1(
    policy_id: u32,
    ordered_rule_ids: &[Hash],
    patches: &[&WarpTickPatchV1],
) -> WarpTickPatchV1 {
    let mut in_slots = Vec::new();
    let mut out_slots = Vec::new();
    let mut ops = Vec::new();
    for member in patches {
        in_slots.extend_from_slice(member.in_slots());
        out_slots.extend_from_slice(member.out_slots());
        ops.extend_from_slice(member.ops());
    }
    WarpTickPatchV1::new(
        policy_id,
        action_batch_rule_pack_id(ordered_rule_ids),
        TickCommitStatus::Committed,
        in_slots,
        out_slots,
        ops,
    )
}

fn action_batch_rule_pack_id(rule_ids: &[Hash]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(ACTION_BATCH_RULE_PACK_DOMAIN);
    hasher.update(&(rule_ids.len() as u64).to_le_bytes());
    for rule_id in rule_ids {
        hasher.update(rule_id);
    }
    hasher.finalize().into()
}

fn action_batch_plan_digest(entries: &[TickReceiptEntry]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(ACTION_BATCH_PLAN_DOMAIN);
    hasher.update(&(entries.len() as u64).to_le_bytes());
    for entry in entries {
        hasher.update(&entry.rule_id);
        hasher.update(&entry.scope_hash);
    }
    hasher.finalize().into()
}

fn action_batch_rewrites_digest(prepared: &[&PreparedEchoOperationV1]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(ACTION_BATCH_REWRITES_DOMAIN);
    hasher.update(&(prepared.len() as u64).to_le_bytes());
    for member in prepared {
        hasher.update(&member.preparation_id().as_hash());
    }
    hasher.finalize().into()
}

/// The rewrites digest with committed effects (#1258): a fixed-only Tick
/// keeps its digest byte for byte; a Tick that commits effects appends
/// their count and invocation identities, in ingress order.
fn action_batch_rewrites_digest_with_effects(
    prepared: &[&PreparedEchoOperationV1],
    effects: &[Hash],
) -> Hash {
    if effects.is_empty() {
        return action_batch_rewrites_digest(prepared);
    }
    let mut hasher = Hasher::new();
    hasher.update(ACTION_BATCH_REWRITES_DOMAIN);
    hasher.update(&(prepared.len() as u64).to_le_bytes());
    for member in prepared {
        hasher.update(&member.preparation_id().as_hash());
    }
    hasher.update(b"effects");
    hasher.update(&(effects.len() as u64).to_le_bytes());
    for invocation in effects {
        hasher.update(invocation);
    }
    hasher.finalize().into()
}

fn action_batch_composition_digest(
    prepared: &[&PreparedEchoOperationV1],
    committed_patch_digest: Hash,
) -> Hash {
    action_batch_composition_digest_from_parts(
        committed_patch_digest,
        prepared.len(),
        prepared.iter().map(|member| {
            (
                member.preparation_id(),
                member.patch().digest(),
                member.result_id(),
                member.evaluation_basis().identity(),
                member.actual_footprint_digest(),
            )
        }),
    )
}

pub(crate) fn action_batch_composition_digest_from_receipts_v1(
    receipts: &[&EchoOperationReceiptV1],
    committed_patch_digest: Hash,
) -> Hash {
    action_batch_composition_digest_from_parts(
        committed_patch_digest,
        receipts.len(),
        receipts.iter().map(|receipt| {
            (
                receipt.preparation_id,
                receipt.prepared_patch_digest,
                receipt.prepared_result_id,
                receipt.evaluation_basis_id,
                receipt.actual_footprint_digest,
            )
        }),
    )
}

fn action_batch_composition_digest_from_parts(
    committed_patch_digest: Hash,
    member_count: usize,
    members: impl IntoIterator<
        Item = (
            PreparedEchoOperationIdV1,
            Hash,
            EchoOperationResultIdV1,
            EchoOperationEvaluationBasisIdV1,
            Hash,
        ),
    >,
) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(ACTION_BATCH_COMPOSITION_DOMAIN);
    hasher.update(&committed_patch_digest);
    hasher.update(&(member_count as u64).to_le_bytes());
    for (
        preparation_id,
        prepared_patch_digest,
        prepared_result_id,
        evaluation_basis_id,
        actual_footprint_digest,
    ) in members
    {
        hasher.update(&preparation_id.as_hash());
        hasher.update(&prepared_patch_digest);
        hasher.update(&prepared_result_id.as_hash());
        hasher.update(&evaluation_basis_id.as_hash());
        hasher.update(&actual_footprint_digest);
    }
    hasher.finalize().into()
}

pub(crate) fn not_committed_basis_changed(
    prepared: &PreparedEchoOperationV1,
    current_state_root: Hash,
    current_worldline_tick: WorldlineTick,
) -> EchoOperationExecutionEvidenceV1 {
    let receipt = build_receipt(
        prepared,
        EchoOperationTerminalMaterialV1 {
            posture: EchoOperationTerminalPostureV1::NotCommittedBasisChanged,
            state_root_before: current_state_root,
            state_root_after: current_state_root,
            commit_id: [0; 32],
            tick_receipt_digest: [0; 32],
            commit_global_tick: None,
            worldline_tick_after: current_worldline_tick,
        },
    );
    EchoOperationExecutionEvidenceV1 {
        receipt,
        snapshot: None,
        tick_receipt: None,
        patch: None,
    }
}

pub(crate) fn not_committed_installation_unavailable(
    prepared: &PreparedEchoOperationV1,
    current_state_root: Hash,
    current_worldline_tick: WorldlineTick,
) -> EchoOperationExecutionEvidenceV1 {
    let receipt = build_receipt(
        prepared,
        EchoOperationTerminalMaterialV1 {
            posture: EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable,
            state_root_before: current_state_root,
            state_root_after: current_state_root,
            commit_id: [0; 32],
            tick_receipt_digest: [0; 32],
            commit_global_tick: None,
            worldline_tick_after: current_worldline_tick,
        },
    );
    EchoOperationExecutionEvidenceV1 {
        receipt,
        snapshot: None,
        tick_receipt: None,
        patch: None,
    }
}

pub(crate) fn not_committed_evaluation_authority_mismatch(
    prepared: &PreparedEchoOperationV1,
    current_state_root: Hash,
    current_worldline_tick: WorldlineTick,
) -> EchoOperationExecutionEvidenceV1 {
    let receipt = build_receipt(
        prepared,
        EchoOperationTerminalMaterialV1 {
            posture: EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch,
            state_root_before: current_state_root,
            state_root_after: current_state_root,
            commit_id: [0; 32],
            tick_receipt_digest: [0; 32],
            commit_global_tick: None,
            worldline_tick_after: current_worldline_tick,
        },
    );
    EchoOperationExecutionEvidenceV1 {
        receipt,
        snapshot: None,
        tick_receipt: None,
        patch: None,
    }
}

pub(crate) fn genesis_commit_id(writer_head: WriterHeadKey, state_root: Hash) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(GENESIS_COMMIT_DOMAIN);
    hasher.update(writer_head.worldline_id.as_bytes());
    hasher.update(writer_head.head_id.as_bytes());
    hasher.update(&state_root);
    hasher.finalize().into()
}

fn build_receipt(
    prepared: &PreparedEchoOperationV1,
    terminal: EchoOperationTerminalMaterialV1,
) -> EchoOperationReceiptV1 {
    let invocation_bytes_digest = domain_hash(
        INVOCATION_BYTES_DIGEST_DOMAIN,
        &prepared.canonical_invocation_bytes,
    );
    let committed = terminal.posture == EchoOperationTerminalPostureV1::Committed;
    let mut receipt = EchoOperationReceiptV1 {
        package_id: prepared.installed.package_id,
        package_admission_id: prepared.installed.package_admission_id,
        installed_operation_id: prepared.installed.installed_operation_id,
        operation_coordinate: prepared.installed.operation_coordinate.to_string(),
        semantic_identity: prepared.installed.semantic_identity,
        lawpack_identity: prepared.installed.lawpack_identity,
        target_profile_identity: prepared.installed.target_profile_identity,
        interpreter_profile_identity: prepared.installed.interpreter_profile_identity,
        intrinsic_profile_identity: prepared.installed.intrinsic_profile_identity,
        package_admission_policy_id: prepared.installed.admission_policy_id,
        authority_profile_identity: prepared.installed.authority_profile_identity,
        authority_grant_identity: prepared.invocation.authority_grant_identity,
        invocation_admission_policy_id: prepared.invocation_admission_policy_id,
        invocation_admission_maximum_budget: prepared.invocation_admission_maximum_budget,
        invocation_admission_id: prepared.invocation_admission_id,
        program_id: prepared.installed.program_id,
        invocation_id: prepared.invocation_id,
        invocation_bytes_digest,
        evaluation_basis: prepared.evaluation_basis,
        evaluation_basis_id: prepared.evaluation_basis.identity(),
        declared_footprint_digest: prepared.declared_footprint_digest,
        actual_footprint_digest: prepared.actual_footprint_digest,
        delegated_budget: prepared.invocation.delegated_budget,
        consumed_budget: prepared.consumed_budget,
        private_evaluation_id: prepared.private_evaluation_id,
        preparation_id: prepared.preparation_id,
        prepared_patch_digest: prepared.patch.digest(),
        prepared_result_id: prepared.result_id,
        prepared_application_result: prepared.application_result.clone(),
        committed_patch_digest: committed.then(|| prepared.patch.digest()),
        committed_result_id: committed.then_some(prepared.result_id),
        committed_application_result: committed
            .then(|| prepared.application_result.clone())
            .flatten(),
        state_root_before: terminal.state_root_before,
        state_root_after: terminal.state_root_after,
        commit_id: terminal.commit_id,
        composition_digest: committed.then(|| singleton_composition_digest(prepared)),
        tick_receipt_digest: terminal.tick_receipt_digest,
        commit_global_tick: terminal.commit_global_tick,
        worldline_tick_after: terminal.worldline_tick_after,
        terminal_posture: terminal.posture,
        terminal_outcome_digest: [0; 32],
        receipt_digest: [0; 32],
        decision_coordinate: None,
    };
    receipt.terminal_outcome_digest = terminal_outcome_digest(&receipt);
    receipt.receipt_digest = receipt_digest(&receipt);
    receipt
}

/// Rebinds a committed receipt to another tick receipt digest and
/// recomputes its own digests, for adversarial recovery tests that forge a
/// coherent record.
#[cfg(any(test, feature = "host_test"))]
pub(crate) fn rebind_receipt_tick_receipt_digest_for_test(
    receipt: &mut EchoOperationReceiptV1,
    tick_receipt_digest: Hash,
) {
    receipt.tick_receipt_digest = tick_receipt_digest;
    if let Some(coordinate) = receipt.decision_coordinate.as_mut() {
        coordinate.tick_receipt_digest = tick_receipt_digest;
    }
    receipt.terminal_outcome_digest = terminal_outcome_digest(receipt);
    receipt.receipt_digest = receipt_digest(receipt);
}

fn receipt_digest(receipt: &EchoOperationReceiptV1) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(RECEIPT_DIGEST_DOMAIN);
    hasher.update(&receipt.package_id.as_hash());
    hasher.update(&receipt.package_admission_id.as_hash());
    hasher.update(&receipt.installed_operation_id.as_hash());
    hash_len_bytes(&mut hasher, receipt.operation_coordinate.as_bytes());
    hasher.update(&receipt.semantic_identity);
    match receipt.lawpack_identity {
        Some(identity) => {
            hasher.update(&[1]);
            hasher.update(&identity);
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.update(&receipt.target_profile_identity);
    hasher.update(&receipt.interpreter_profile_identity);
    hasher.update(&receipt.intrinsic_profile_identity);
    hasher.update(&receipt.package_admission_policy_id);
    hasher.update(&receipt.authority_profile_identity);
    hasher.update(&receipt.authority_grant_identity);
    hasher.update(&receipt.invocation_admission_policy_id);
    hash_budget(&mut hasher, receipt.invocation_admission_maximum_budget);
    hasher.update(&receipt.invocation_admission_id.as_hash());
    hasher.update(&receipt.program_id.as_hash());
    hasher.update(&receipt.invocation_id.as_hash());
    hasher.update(&receipt.invocation_bytes_digest);
    hasher.update(&receipt.evaluation_basis_id.as_hash());
    hasher.update(&receipt.declared_footprint_digest);
    hasher.update(&receipt.actual_footprint_digest);
    hash_budget(&mut hasher, receipt.delegated_budget);
    hash_budget(&mut hasher, receipt.consumed_budget);
    hasher.update(&receipt.private_evaluation_id.as_hash());
    hasher.update(&receipt.preparation_id.as_hash());
    hasher.update(&receipt.prepared_patch_digest);
    hasher.update(&receipt.prepared_result_id.as_hash());
    hash_optional_application_result(&mut hasher, receipt.prepared_application_result.as_ref());
    match receipt.committed_patch_digest {
        None => {
            hasher.update(&[0]);
        }
        Some(digest) => {
            hasher.update(&[1]);
            hasher.update(&digest);
        }
    }
    hash_optional_id(
        &mut hasher,
        receipt
            .committed_result_id
            .map(EchoOperationResultIdV1::as_hash),
    );
    hash_optional_application_result(&mut hasher, receipt.committed_application_result.as_ref());
    hasher.update(&receipt.state_root_before);
    hasher.update(&receipt.state_root_after);
    hasher.update(&receipt.commit_id);
    hash_optional_id(&mut hasher, receipt.composition_digest);
    hasher.update(&receipt.tick_receipt_digest);
    match receipt.commit_global_tick {
        None => {
            hasher.update(&[0]);
        }
        Some(tick) => {
            hasher.update(&[1]);
            hasher.update(&tick.as_u64().to_le_bytes());
        }
    }
    hasher.update(&receipt.worldline_tick_after.as_u64().to_le_bytes());
    hasher.update(&[terminal_posture_code(receipt.terminal_posture)]);
    hasher.update(&receipt.terminal_outcome_digest);
    hasher.finalize().into()
}

fn terminal_outcome_digest(receipt: &EchoOperationReceiptV1) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(TERMINAL_OUTCOME_ID_DOMAIN);
    hasher.update(&receipt.preparation_id.as_hash());
    hasher.update(&receipt.prepared_patch_digest);
    hasher.update(&receipt.prepared_result_id.as_hash());
    hash_optional_application_result(&mut hasher, receipt.prepared_application_result.as_ref());
    hasher.update(&[terminal_posture_code(receipt.terminal_posture)]);
    hash_optional_id(&mut hasher, receipt.committed_patch_digest);
    hash_optional_id(
        &mut hasher,
        receipt
            .committed_result_id
            .map(EchoOperationResultIdV1::as_hash),
    );
    hash_optional_application_result(&mut hasher, receipt.committed_application_result.as_ref());
    hash_optional_id(&mut hasher, receipt.composition_digest);
    hasher.update(&receipt.state_root_before);
    hasher.update(&receipt.state_root_after);
    hasher.update(&receipt.commit_id);
    hasher.finalize().into()
}

fn terminal_posture_code(posture: EchoOperationTerminalPostureV1) -> u8 {
    match posture {
        EchoOperationTerminalPostureV1::Committed => 1,
        EchoOperationTerminalPostureV1::NotCommittedBasisChanged => 2,
        EchoOperationTerminalPostureV1::NotCommittedInstallationUnavailable => 3,
        EchoOperationTerminalPostureV1::NotCommittedEvaluationAuthorityMismatch => 4,
    }
}

fn hash_optional_id(hasher: &mut Hasher, value: Option<Hash>) {
    match value {
        None => {
            hasher.update(&[0]);
        }
        Some(value) => {
            hasher.update(&[1]);
            hasher.update(&value);
        }
    }
}

fn hash_optional_application_result(
    hasher: &mut Hasher,
    result: Option<&EchoOperationApplicationResultV1>,
) {
    match result {
        None => {
            hasher.update(&[0]);
        }
        Some(result) => {
            hasher.update(&[1]);
            hasher.update(&result.identity);
            hash_len_bytes(hasher, &result.canonical_bytes);
        }
    }
}

fn singleton_composition_digest(prepared: &PreparedEchoOperationV1) -> Hash {
    singleton_composition_digest_from_parts(
        prepared.preparation_id,
        prepared.patch.digest(),
        prepared.result_id,
        prepared.evaluation_basis.identity(),
        prepared.actual_footprint_digest,
    )
}

fn singleton_composition_digest_from_parts(
    preparation_id: PreparedEchoOperationIdV1,
    patch_digest: Hash,
    result_id: EchoOperationResultIdV1,
    evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    actual_footprint_digest: Hash,
) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(COMPOSITION_DIGEST_DOMAIN);
    hasher.update(&1_u64.to_le_bytes());
    hasher.update(&preparation_id.as_hash());
    hasher.update(&patch_digest);
    hasher.update(&result_id.as_hash());
    hasher.update(&evaluation_basis_id.as_hash());
    hasher.update(&actual_footprint_digest);
    hasher.finalize().into()
}

fn prepared_plan_digest(prepared: &PreparedEchoOperationV1) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(PLAN_DIGEST_DOMAIN);
    hasher.update(&prepared.installed.installed_operation_id.as_hash());
    hasher.update(&prepared.invocation_admission_id.as_hash());
    hasher.update(&prepared.preparation_id.as_hash());
    hasher.update(&prepared.declared_footprint_digest);
    hasher.update(&prepared.invocation_admission_policy_id);
    hasher.finalize().into()
}

fn prepared_rewrites_digest(prepared: &PreparedEchoOperationV1) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(REWRITES_DIGEST_DOMAIN);
    hasher.update(&prepared.installed.program_id.as_hash());
    hasher.update(&prepared.private_evaluation_id.as_hash());
    hasher.update(&prepared.patch.digest());
    hasher.update(&prepared.result_id.as_hash());
    hasher.finalize().into()
}

fn package_admission_id(
    package_id: EchoOperationPackageIdV1,
    admission_policy_id: Hash,
) -> EchoOperationPackageAdmissionIdV1 {
    let mut hasher = Hasher::new();
    hasher.update(PACKAGE_ADMISSION_ID_DOMAIN);
    hasher.update(&package_id.as_hash());
    hasher.update(&admission_policy_id);
    EchoOperationPackageAdmissionIdV1(hasher.finalize().into())
}

fn installed_operation_id(installed: &InstalledEchoOperation) -> InstalledEchoOperationIdV1 {
    let mut hasher = Hasher::new();
    hasher.update(INSTALLATION_ID_DOMAIN);
    hasher.update(&installed.package_id.as_hash());
    hasher.update(&installed.package_admission_id.as_hash());
    hash_len_bytes(&mut hasher, installed.operation_coordinate.as_bytes());
    hasher.update(&installed.program_id.as_hash());
    hash_len_bytes(&mut hasher, &installed.canonical_package_bytes);
    InstalledEchoOperationIdV1(hasher.finalize().into())
}

fn invocation_admission_id(
    installed_operation_id: InstalledEchoOperationIdV1,
    invocation_id: EchoOperationInvocationIdV1,
    admission_policy_id: Hash,
    evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
) -> EchoOperationInvocationAdmissionIdV1 {
    let mut hasher = Hasher::new();
    hasher.update(INVOCATION_ADMISSION_ID_DOMAIN);
    hasher.update(&installed_operation_id.as_hash());
    hasher.update(&invocation_id.as_hash());
    hasher.update(&admission_policy_id);
    hasher.update(&evaluation_basis_id.as_hash());
    EchoOperationInvocationAdmissionIdV1(hasher.finalize().into())
}

fn operation_result_id(
    installed: &InstalledEchoOperation,
    node: NodeKey,
    mode: AnchoredNodeOperationModeV1,
    replacement_value_digest: Hash,
    patch_digest: Hash,
    application_result: Option<&EchoOperationApplicationResultV1>,
) -> EchoOperationResultIdV1 {
    let mut hasher = Hasher::new();
    match mode {
        AnchoredNodeOperationModeV1::CompareAndSet {
            expected_value_digest,
        } => {
            // This is the exact pre-ADR-0024 update identity layout. Do not
            // add a variant tag or otherwise widen these hash inputs.
            hasher.update(RESULT_ID_DOMAIN);
            hasher.update(&installed.installed_operation_id.as_hash());
            hasher.update(&profile_digest(RESULT_SCHEMA));
            hasher.update(node.warp_id.as_bytes());
            hasher.update(node.local_id.as_bytes());
            hasher.update(&expected_value_digest);
        }
        AnchoredNodeOperationModeV1::CreateIfAbsent => {
            hasher.update(if application_result.is_some() {
                PROJECTED_CREATE_RESULT_ID_DOMAIN
            } else {
                CREATE_RESULT_ID_DOMAIN
            });
            hasher.update(&installed.installed_operation_id.as_hash());
            hasher.update(&profile_digest(CREATE_RESULT_SCHEMA));
            hasher.update(node.warp_id.as_bytes());
            hasher.update(node.local_id.as_bytes());
            hasher.update(CREATE_RESULT_ABSENCE_PROPOSITION_DOMAIN);
        }
    }
    hasher.update(&replacement_value_digest);
    hasher.update(&patch_digest);
    if let Some(application_result) = application_result {
        hasher.update(&application_result.identity);
    }
    EchoOperationResultIdV1(hasher.finalize().into())
}

#[allow(clippy::too_many_arguments)]
fn private_evaluation_id_from_parts(
    installed_operation_id: InstalledEchoOperationIdV1,
    program_id: EchoOperationProgramIdV1,
    invocation_admission_id: EchoOperationInvocationAdmissionIdV1,
    invocation_id: EchoOperationInvocationIdV1,
    evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    declared_footprint_digest: Hash,
    actual_footprint_digest: Hash,
    consumed_budget: EchoOperationBudgetV1,
    patch_digest: Hash,
    result_id: EchoOperationResultIdV1,
    application_result_identity: Option<Hash>,
) -> EchoOperationPrivateEvaluationIdV1 {
    let mut hasher = Hasher::new();
    hasher.update(PRIVATE_EVALUATION_ID_DOMAIN);
    hasher.update(&installed_operation_id.as_hash());
    hasher.update(&program_id.as_hash());
    hasher.update(&invocation_admission_id.as_hash());
    hasher.update(&invocation_id.as_hash());
    hasher.update(&evaluation_basis_id.as_hash());
    hasher.update(&declared_footprint_digest);
    hasher.update(&actual_footprint_digest);
    hash_budget(&mut hasher, consumed_budget);
    hasher.update(&patch_digest);
    hasher.update(&result_id.as_hash());
    if let Some(application_result_identity) = application_result_identity {
        hasher.update(&[1]);
        hasher.update(&application_result_identity);
    }
    EchoOperationPrivateEvaluationIdV1(hasher.finalize().into())
}

fn preparation_id(
    private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    patch_digest: Hash,
    result_id: EchoOperationResultIdV1,
) -> PreparedEchoOperationIdV1 {
    let mut hasher = Hasher::new();
    hasher.update(PREPARATION_ID_DOMAIN);
    hasher.update(&private_evaluation_id.as_hash());
    hasher.update(&patch_digest);
    hasher.update(&result_id.as_hash());
    PreparedEchoOperationIdV1(hasher.finalize().into())
}

pub(crate) const fn obstruction_kind_code(kind: EchoOperationObstructionKindV1) -> u8 {
    match kind {
        EchoOperationObstructionKindV1::OperationUnavailable => 1,
        EchoOperationObstructionKindV1::BasisChanged => 2,
        EchoOperationObstructionKindV1::BudgetExceeded => 3,
        EchoOperationObstructionKindV1::NodeMissing => 4,
        EchoOperationObstructionKindV1::NodeTypeMismatch => 5,
        EchoOperationObstructionKindV1::AttachmentMissing => 6,
        EchoOperationObstructionKindV1::AttachmentNotAtom => 7,
        EchoOperationObstructionKindV1::AttachmentTypeMismatch => 8,
        EchoOperationObstructionKindV1::PreconditionMismatch => 9,
        EchoOperationObstructionKindV1::FootprintViolation => 10,
        EchoOperationObstructionKindV1::ReplacementTooLarge => 11,
        EchoOperationObstructionKindV1::EvaluationAuthorityMismatch => 12,
        EchoOperationObstructionKindV1::ResultProjectionInvalid => 13,
        EchoOperationObstructionKindV1::ObservationChanged => 14,
        EchoOperationObstructionKindV1::ObservationUnavailable => 15,
    }
}

fn anchored_node_compare_and_set_footprint(
    node: NodeKey,
    descent_stack: &[AttachmentKey],
) -> Footprint {
    let mut footprint = Footprint::default();
    record_node_read(&mut footprint, node);
    for portal in descent_stack {
        footprint.a_read.insert(*portal);
    }
    let attachment = AttachmentKey::node_alpha(node);
    footprint.a_read.insert(attachment);
    footprint.a_write.insert(attachment);
    footprint
}

fn anchored_node_create_if_absent_footprint(
    node: NodeKey,
    descent_stack: &[AttachmentKey],
) -> Footprint {
    let mut footprint = anchored_node_compare_and_set_footprint(node, descent_stack);
    footprint.n_write.insert(node);
    footprint
}

pub(crate) fn operation_descent_stack(
    state: &WorldlineState,
    target_warp: crate::WarpId,
) -> Option<Vec<AttachmentKey>> {
    operation_descent_stack_with_portal_reads(state, target_warp, |_| true).ok()
}

fn operation_descent_stack_with_portal_reads(
    state: &WorldlineState,
    target_warp: crate::WarpId,
    mut read_portal: impl FnMut(AttachmentKey) -> bool,
) -> Result<Vec<AttachmentKey>, admitted_evaluator::DescentFailure> {
    use admitted_evaluator::DescentFailure;
    let mut current_warp = target_warp;
    let mut visited = BTreeSet::new();
    let mut reversed = Vec::new();

    loop {
        if !visited.insert(current_warp) {
            return Err(DescentFailure::Malformed);
        }
        let instance =
            state
                .warp_state()
                .instance(&current_warp)
                .ok_or(if current_warp == target_warp {
                    DescentFailure::StartWarpMissing
                } else {
                    DescentFailure::AncestorWarpMissing
                })?;
        let Some(parent) = instance.parent else {
            if current_warp != state.root().warp_id {
                return Err(DescentFailure::Malformed);
            }
            reversed.reverse();
            return Ok(reversed);
        };
        if !read_portal(parent) {
            return Err(DescentFailure::BudgetExhausted);
        }
        let parent_warp = match parent.owner {
            crate::AttachmentOwner::Node(node) => {
                if state
                    .store(&node.warp_id)
                    .ok_or(DescentFailure::Malformed)?
                    .node_attachment(&node.local_id)
                    != Some(&AttachmentValue::Descend(current_warp))
                {
                    return Err(DescentFailure::Malformed);
                }
                node.warp_id
            }
            crate::AttachmentOwner::Edge(edge) => {
                if state
                    .store(&edge.warp_id)
                    .ok_or(DescentFailure::Malformed)?
                    .edge_attachment(&edge.local_id)
                    != Some(&AttachmentValue::Descend(current_warp))
                {
                    return Err(DescentFailure::Malformed);
                }
                edge.warp_id
            }
        };
        reversed.push(parent);
        current_warp = parent_warp;
    }
}

fn record_node_read(footprint: &mut Footprint, node: NodeKey) {
    footprint.n_read.insert(node);
    footprint.factor_mask |= 1_u64 << (node.local_id.0[0] & 63);
}

pub(crate) fn footprint_digest(footprint: &Footprint) -> Hash {
    let mut hasher = Hasher::new();
    let has_ranges = !footprint.r_read.is_empty() || !footprint.r_write.is_empty();
    hasher.update(if has_ranges {
        RANGE_FOOTPRINT_DIGEST_DOMAIN
    } else {
        FOOTPRINT_DIGEST_DOMAIN
    });
    hash_node_set(
        &mut hasher,
        b"nr",
        footprint.n_read.len(),
        footprint.n_read.iter(),
    );
    hash_node_set(
        &mut hasher,
        b"nw",
        footprint.n_write.len(),
        footprint.n_write.iter(),
    );
    hash_edge_set(
        &mut hasher,
        b"er",
        footprint.e_read.len(),
        footprint.e_read.iter(),
    );
    hash_edge_set(
        &mut hasher,
        b"ew",
        footprint.e_write.len(),
        footprint.e_write.iter(),
    );
    hash_attachment_set(
        &mut hasher,
        b"ar",
        footprint.a_read.len(),
        footprint.a_read.iter(),
    );
    hash_attachment_set(
        &mut hasher,
        b"aw",
        footprint.a_write.len(),
        footprint.a_write.iter(),
    );
    hash_port_set(
        &mut hasher,
        b"bi",
        footprint.b_in.len(),
        footprint.b_in.iter(),
    );
    hash_port_set(
        &mut hasher,
        b"bo",
        footprint.b_out.len(),
        footprint.b_out.iter(),
    );
    hasher.update(&footprint.factor_mask.to_le_bytes());
    if has_ranges {
        for (label, ranges) in [(b"rr", &footprint.r_read), (b"rw", &footprint.r_write)] {
            hasher.update(label);
            hasher.update(&(ranges.len() as u64).to_le_bytes());
            for range in ranges.iter() {
                hasher.update(range.source.warp_id.as_bytes());
                hasher.update(range.source.local_id.as_bytes());
                hasher.update(range.edge_type.as_bytes());
            }
        }
    }
    hasher.finalize().into()
}

fn hash_edge_set<'a>(
    hasher: &mut Hasher,
    label: &[u8],
    count: usize,
    values: impl Iterator<Item = &'a EdgeKey>,
) {
    hasher.update(label);
    hasher.update(&(count as u64).to_le_bytes());
    for value in values {
        hasher.update(value.warp_id.as_bytes());
        hasher.update(value.local_id.as_bytes());
    }
}

fn hash_node_set<'a>(
    hasher: &mut Hasher,
    label: &[u8],
    count: usize,
    values: impl Iterator<Item = &'a NodeKey>,
) {
    hasher.update(label);
    hasher.update(&(count as u64).to_le_bytes());
    for value in values {
        hasher.update(value.warp_id.as_bytes());
        hasher.update(value.local_id.as_bytes());
    }
}

fn hash_attachment_set<'a>(
    hasher: &mut Hasher,
    label: &[u8],
    count: usize,
    values: impl Iterator<Item = &'a AttachmentKey>,
) {
    hasher.update(label);
    hasher.update(&(count as u64).to_le_bytes());
    for value in values {
        match value.owner {
            crate::AttachmentOwner::Node(node) => {
                hasher.update(&[1]);
                hasher.update(node.warp_id.as_bytes());
                hasher.update(node.local_id.as_bytes());
            }
            crate::AttachmentOwner::Edge(edge) => {
                hasher.update(&[2]);
                hasher.update(edge.warp_id.as_bytes());
                hasher.update(edge.local_id.as_bytes());
            }
        }
        hasher.update(&[match value.plane {
            crate::AttachmentPlane::Alpha => 1,
            crate::AttachmentPlane::Beta => 2,
        }]);
    }
}

fn hash_port_set<'a>(
    hasher: &mut Hasher,
    label: &[u8],
    count: usize,
    values: impl Iterator<Item = &'a WarpScopedPortKey>,
) {
    hasher.update(label);
    hasher.update(&(count as u64).to_le_bytes());
    for (warp_id, port) in values {
        hasher.update(warp_id.as_bytes());
        hasher.update(&port.to_le_bytes());
    }
}

pub(crate) fn program_identity_bytes(bytes: &[u8]) -> Hash {
    domain_hash(PROGRAM_ID_DOMAIN, bytes)
}
pub(crate) fn effect_input_basis(input: &[u8]) -> EchoOperationApplicationBasisV1 {
    EchoOperationApplicationBasisV1::new(
        profile_digest("echo.operation.basis.edict-effect/v1"),
        domain_hash(b"echo:operation-edict-effect-basis:v1\0", input),
    )
}
/// The digest a committed effect's arm retains for its observation, the
/// completed evaluation's output bytes (flyingrobots/echo#1227).
pub(crate) fn effect_observation_digest_v1(output: &[u8]) -> Hash {
    domain_hash(b"echo:effect-observation:v1\0", output)
}

fn domain_hash(domain: &[u8], bytes: &[u8]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.finalize().into()
}

fn profile_digest(label: &str) -> Hash {
    domain_hash(b"echo:operation-profile:v1\0", label.as_bytes())
}

fn hash_len_bytes(hasher: &mut Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn hash_budget(hasher: &mut Hasher, budget: EchoOperationBudgetV1) {
    hasher.update(&budget.steps.to_le_bytes());
    hasher.update(&budget.read_bytes.to_le_bytes());
    hasher.update(&budget.write_bytes.to_le_bytes());
}

pub(crate) fn map_value<const N: usize>(fields: [(&str, CanonicalValueV1); N]) -> CanonicalValueV1 {
    CanonicalValueV1::Map(
        fields
            .into_iter()
            .map(|(key, value)| (text_value(key), value))
            .collect(),
    )
}

fn text_value(value: &str) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.to_owned())
}

fn hash_value(value: Hash) -> CanonicalValueV1 {
    CanonicalValueV1::Bytes(value.to_vec())
}

fn uint_value(value: u64) -> CanonicalValueV1 {
    CanonicalValueV1::Integer(i128::from(value))
}

fn exact_text_map(
    value: CanonicalValueV1,
    expected: &[&str],
) -> Result<BTreeMap<String, CanonicalValueV1>, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Map(entries) = value else {
        return Err(invalid_structure("artifact root must be a map"));
    };
    let mut fields = BTreeMap::new();
    for (key, value) in entries {
        let CanonicalValueV1::Text(key) = key else {
            return Err(invalid_structure("artifact map keys must be text"));
        };
        if fields.insert(key, value).is_some() {
            return Err(invalid_structure("artifact map keys must be unique"));
        }
    }
    let actual = fields.keys().map(String::as_str).collect::<Vec<_>>();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    if actual != expected {
        return Err(invalid_structure(
            "artifact map fields differ from the v1 schema",
        ));
    }
    Ok(fields)
}

fn take_field(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<CanonicalValueV1, EchoOperationArtifactErrorV1> {
    fields
        .remove(name)
        .ok_or_else(|| invalid_structure(format!("missing field {name}")))
}

fn take_hash(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<Hash, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Bytes(bytes) = take_field(fields, name)? else {
        return Err(invalid_structure(format!("field {name} must be bytes")));
    };
    bytes
        .try_into()
        .map_err(|_| invalid_structure(format!("field {name} must be exactly 32 bytes")))
}

fn take_optional_hash(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<Option<Hash>, EchoOperationArtifactErrorV1> {
    match take_field(fields, name)? {
        CanonicalValueV1::Null => Ok(None),
        CanonicalValueV1::Bytes(bytes) => bytes
            .try_into()
            .map(Some)
            .map_err(|_| invalid_structure(format!("field {name} must be null or 32 bytes"))),
        _ => Err(invalid_structure(format!(
            "field {name} must be null or bytes"
        ))),
    }
}

fn take_bytes(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Bytes(bytes) = take_field(fields, name)? else {
        return Err(invalid_structure(format!("field {name} must be bytes")));
    };
    Ok(bytes)
}

fn take_text(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<String, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Text(value) = take_field(fields, name)? else {
        return Err(invalid_structure(format!("field {name} must be text")));
    };
    Ok(value)
}

fn take_u64(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
) -> Result<u64, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Integer(value) = take_field(fields, name)? else {
        return Err(invalid_structure(format!(
            "field {name} must be an unsigned integer"
        )));
    };
    i128_to_u64(value)
}

fn i128_to_u64(value: i128) -> Result<u64, EchoOperationArtifactErrorV1> {
    u64::try_from(value).map_err(|_| invalid_structure("integer must fit in u64"))
}

fn require_text(
    fields: &mut BTreeMap<String, CanonicalValueV1>,
    name: &str,
    expected: &str,
) -> Result<(), EchoOperationArtifactErrorV1> {
    let actual = take_text(fields, name)?;
    if actual == expected {
        Ok(())
    } else {
        Err(invalid_structure(format!(
            "field {name} must equal {expected}"
        )))
    }
}

fn canonical_error(error: CanonicalValueError) -> EchoOperationArtifactErrorV1 {
    let kind = if error.kind() == CanonicalValueErrorKind::NonCanonical {
        EchoOperationArtifactErrorKindV1::NonCanonical
    } else {
        EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
    };
    artifact_error(kind, error.to_string())
}

fn artifact_error(
    kind: EchoOperationArtifactErrorKindV1,
    detail: impl Into<String>,
) -> EchoOperationArtifactErrorV1 {
    EchoOperationArtifactErrorV1 {
        kind,
        detail: detail.into(),
        reason: None,
    }
}

/// An authored-effect program refusal, naming its check in the detail too.
fn program_refusal(
    reason: crate::edict_effects::EffectProgramRefusal,
) -> EchoOperationArtifactErrorV1 {
    EchoOperationArtifactErrorV1 {
        kind: EchoOperationArtifactErrorKindV1::InvalidStructure,
        // Display is the code, except for a refusal that carries values,
        // whose message names them (flyingrobots/echo#1325).
        detail: format!("invalid authored-effect program: {reason}"),
        reason: Some(reason),
    }
}

pub(crate) fn invalid_structure(detail: impl Into<String>) -> EchoOperationArtifactErrorV1 {
    artifact_error(EchoOperationArtifactErrorKindV1::InvalidStructure, detail)
}

pub(crate) fn admission_error(
    kind: EchoOperationAdmissionErrorKind,
    detail: impl Into<String>,
) -> EchoOperationAdmissionError {
    EchoOperationAdmissionError {
        kind,
        detail: detail.into(),
        artifact: None,
    }
}

fn invocation_admission_error(
    kind: EchoOperationInvocationAdmissionErrorKind,
    detail: impl Into<String>,
) -> EchoOperationInvocationAdmissionError {
    EchoOperationInvocationAdmissionError {
        kind,
        detail: detail.into(),
        void: false,
        cause: None,
    }
}

pub(crate) fn installation_error(
    kind: EchoOperationInstallationErrorKindV1,
    detail: impl Into<String>,
) -> EchoOperationInstallationErrorV1 {
    EchoOperationInstallationErrorV1 {
        kind,
        detail: detail.into(),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn digest(byte: u8) -> Hash {
        [byte; 32]
    }

    fn node_key_from_bytes(bytes: [u8; 64]) -> NodeKey {
        let mut warp_id = [0; 32];
        let mut node_id = [0; 32];
        warp_id.copy_from_slice(&bytes[..32]);
        node_id.copy_from_slice(&bytes[32..]);
        NodeKey {
            warp_id: crate::WarpId(warp_id),
            local_id: crate::NodeId(node_id),
        }
    }

    fn result_source(kind: &str, step_id: Option<&str>, path: &[&str]) -> CanonicalValueV1 {
        let source = match step_id {
            Some(step_id) => {
                map_value([("kind", text_value(kind)), ("stepId", text_value(step_id))])
            }
            None => map_value([("kind", text_value(kind))]),
        };
        map_value([
            ("kind", text_value("source")),
            (
                "path",
                CanonicalValueV1::Array(path.iter().map(|value| text_value(value)).collect()),
            ),
            ("source", source),
        ])
    }

    fn projection_test_package(operation_coordinate: &str) -> ExecutableOperationPackage {
        ExecutableOperationPackage::new(
            operation_coordinate,
            "echo.fixture.ProjectionBinding.Obstruction/v1",
            EchoOperationSemanticClosure::new(
                digest(171),
                digest(172),
                digest(173),
                digest(174),
                "echo.fixture.ProjectionBindingSchema.v1",
                digest(175),
                "echo.fixture.ProjectionBindingLawpack.v1",
                digest(176),
            ),
            echo_operation_create_if_absent_target_profile_identity_v1(),
            digest(177),
            EchoOperationBudgetV1::new(8, 1_024, 1_024),
            EchoOperationProgram::anchored_node_attachment_create_if_absent(
                crate::make_type_id("projection-binding-node"),
                crate::make_type_id("projection-binding-atom"),
                1_024,
            ),
        )
    }

    #[test]
    fn runtime_projection_cannot_rebind_authored_source_kind_or_path() {
        let operation_coordinate = "echo.fixture.ProjectionBinding.v1";
        let cases = [
            (
                result_source("applicationInput", None, &["message"]),
                result_source("applicationInput", None, &["key"]),
            ),
            (
                result_source("capabilityResult", Some("create"), &["key"]),
                result_source("applicationInput", None, &["message"]),
            ),
        ];

        for (authored_expression, runtime_expression) in cases {
            let projection_value = map_value([
                ("expression", authored_expression),
                ("maxOutputBytes", uint_value(1_024)),
                ("operationCoordinate", text_value(operation_coordinate)),
                (
                    "outputType",
                    text_value("echo.fixture.ProjectionBindingResult/v1"),
                ),
                ("schema", text_value(RESULT_PROJECTION_SCHEMA)),
            ]);
            let projection_bytes =
                encode_canonical_cbor_v1(&projection_value).expect("projection encodes");
            let projection_identity =
                digest_canonical_value_bytes_v1(RESULT_PROJECTION_DOMAIN, &projection_value)
                    .expect("projection identity computes");
            let runtime_expression_bytes =
                encode_canonical_cbor_v1(&runtime_expression).expect("runtime expression encodes");

            let error = projection_test_package(operation_coordinate)
                .with_application_result_projection(
                    projection_bytes,
                    projection_identity,
                    vec!["key".to_owned()],
                    vec!["message".to_owned()],
                    &runtime_expression_bytes,
                )
                .expect_err("runtime projection cannot rebind an authored source");
            assert_eq!(
                error.detail(),
                "runtime result plan does not preserve the authored projection shape",
            );
        }
    }

    pub(super) fn projected_create_fixture(
        max_output_bytes: u64,
    ) -> (
        InstalledEchoOperation,
        WorldlineState,
        EchoOperationEvaluationBasisV1,
        EchoOperationInvocationAdmissionPolicy,
        EchoOperationInvocation,
        Vec<u8>,
    ) {
        projected_create_fixture_with_key(max_output_bytes, "fixture-key", None)
    }

    fn projected_create_fixture_with_key(
        max_output_bytes: u64,
        key: &str,
        key_bound: Option<ApplicationInputKeyBound>,
    ) -> (
        InstalledEchoOperation,
        WorldlineState,
        EchoOperationEvaluationBasisV1,
        EchoOperationInvocationAdmissionPolicy,
        EchoOperationInvocation,
        Vec<u8>,
    ) {
        let operation_coordinate = "echo.fixture.ProjectedCreate.v1";
        let output_type = "echo.fixture.ProjectedCreated/v1";
        let authored_expression = map_value([
            (
                "fields",
                map_value([
                    (
                        "address",
                        result_source("capabilityResult", Some("create"), &["key"]),
                    ),
                    (
                        "body",
                        result_source("applicationInput", None, &["message"]),
                    ),
                ]),
            ),
            ("kind", text_value("record")),
        ]);
        let projection_value = map_value([
            ("expression", authored_expression),
            ("maxOutputBytes", uint_value(max_output_bytes)),
            ("operationCoordinate", text_value(operation_coordinate)),
            ("outputType", text_value(output_type)),
            ("schema", text_value(RESULT_PROJECTION_SCHEMA)),
        ]);
        let projection_bytes =
            encode_canonical_cbor_v1(&projection_value).expect("projection encodes");
        let projection_identity =
            digest_canonical_value_bytes_v1(RESULT_PROJECTION_DOMAIN, &projection_value)
                .expect("projection identity computes");
        let runtime_expression = map_value([
            (
                "fields",
                map_value([
                    ("address", result_source("applicationInput", None, &["key"])),
                    (
                        "body",
                        result_source("applicationInput", None, &["message"]),
                    ),
                ]),
            ),
            ("kind", text_value("record")),
        ]);
        let runtime_expression_bytes =
            encode_canonical_cbor_v1(&runtime_expression).expect("runtime expression encodes");
        let authority_profile = digest(201);
        let mut package = ExecutableOperationPackage::new(
            operation_coordinate,
            "echo.fixture.ProjectedCreate.Obstruction/v1",
            EchoOperationSemanticClosure::new(
                digest(202),
                digest(203),
                digest(204),
                digest(205),
                "echo.fixture.ProjectedCreateSchema.v1",
                digest(206),
                "echo.fixture.ProjectedCreateLawpack.v1",
                digest(207),
            ),
            echo_operation_create_if_absent_target_profile_identity_v1(),
            authority_profile,
            EchoOperationBudgetV1::new(8, 1_024, 1_024),
            EchoOperationProgram::anchored_node_attachment_create_if_absent(
                crate::make_type_id("projected-created-node"),
                crate::make_type_id("projected-created-atom"),
                1_024,
            ),
        )
        .with_application_result_projection(
            projection_bytes,
            projection_identity,
            vec!["key".to_owned()],
            vec!["message".to_owned()],
            &runtime_expression_bytes,
        )
        .expect("projection attaches");
        package
            .application_result_projection
            .as_mut()
            .expect("projection attached")
            .application_input_key_bound = key_bound;
        let package_bytes = package.to_canonical_bytes().expect("package encodes");
        let package_id = echo_operation_package_id_v1(&package_bytes);
        let installed = installed_from_admitted(
            admit_operation_package(
                &EchoOperationAdmissionPolicy::exact(
                    package_id.as_hash(),
                    operation_coordinate,
                    authority_profile,
                    EchoOperationBudgetV1::new(8, 1_024, 1_024),
                ),
                package_bytes,
            )
            .expect("package admits"),
        );

        let warp_id = crate::make_warp_id("projected-create-warp");
        let root_node = crate::make_node_id("projected-create-root");
        let mut store = crate::GraphStore::new(warp_id);
        store.insert_node(
            root_node,
            NodeRecord {
                ty: crate::make_type_id("projected-create-root-type"),
            },
        );
        let mut warp_state = crate::WarpState::new();
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id,
                root_node,
                parent: None,
            },
            store,
        );
        let state = WorldlineState::new(
            warp_state,
            NodeKey {
                warp_id,
                local_id: root_node,
            },
        )
        .expect("fixture state is lawful");
        let node = NodeKey {
            warp_id,
            local_id: crate::NodeId(Sha256::digest(key.as_bytes()).into()),
        };
        let application_input = map_value([
            ("key", text_value(key)),
            ("message", text_value("fixture-message")),
        ]);
        let application_input_bytes =
            encode_canonical_cbor_v1(&application_input).expect("application input encodes");
        let basis = EchoOperationEvaluationBasisV1::new(
            WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes(digest(208)),
                head_id: crate::HeadId::from_bytes(digest(209)),
            },
            WorldlineTick::ZERO,
            None,
            state.state_root(),
            digest(210),
            echo_operation_anchored_node_absent_application_basis_v1(node),
        );
        let authority_grant = digest(211);
        let invocation =
            EchoOperationInvocation::anchored_node_attachment_create_if_absent_with_application_input(
                package_id,
                operation_coordinate,
                basis,
                authority_grant,
                EchoOperationBudgetV1::new(3, 64, 79),
                node,
                b"fixture-message".to_vec(),
                application_input_bytes.clone(),
            );
        let policy = EchoOperationInvocationAdmissionPolicy::new(
            authority_profile,
            authority_grant,
            EchoOperationBudgetV1::new(8, 1_024, 1_024),
        );
        (
            installed,
            state,
            basis,
            policy,
            invocation,
            application_input_bytes,
        )
    }

    #[test]
    fn package_admission_rejects_projection_digest_binding_for_the_wrong_program() {
        let (installed, _, _, _, _, _) = projected_create_fixture(1_024);
        let create =
            ExecutableOperationPackage::from_canonical_bytes(installed.canonical_package_bytes())
                .expect("valid create package");
        for cas in [false, true] {
            let mut package = if cas {
                ExecutableOperationPackage::new(
                    create.operation_coordinate.clone(),
                    create
                        .obstruction_coordinate()
                        .expect("a fixed-profile package names its obstruction")
                        .to_owned(),
                    create.semantic_closure.clone(),
                    echo_operation_target_profile_identity_v1(),
                    create.authority_profile_identity,
                    create.budget_ceiling,
                    EchoOperationProgram::anchored_node_attachment_compare_and_set(
                        crate::make_type_id("projected-created-node"),
                        crate::make_type_id("projected-created-atom"),
                        1_024,
                    ),
                )
            } else {
                create.clone()
            };
            let mut projection = create
                .application_result_projection
                .clone()
                .expect("projection");
            projection.application_input_expected_value_digest_path =
                cas.then(|| vec!["expected".to_owned()]);
            package.application_result_projection = Some(projection);
            let valid = package.to_canonical_bytes().expect("valid package encodes");
            let policy_for = |bytes: &[u8]| {
                EchoOperationAdmissionPolicy::exact(
                    echo_operation_package_id_v1(bytes).as_hash(),
                    package.operation_coordinate.clone(),
                    package.authority_profile_identity,
                    package.budget_ceiling,
                )
            };
            admit_operation_package(&policy_for(&valid), valid.clone())
                .expect("matching projection admits");
            let CanonicalValueV1::Map(mut fields) =
                decode_canonical_cbor_v1(&valid).expect("package")
            else {
                panic!("package map")
            };
            let (_, CanonicalValueV1::Map(projection)) = fields
                .iter_mut()
                .find(|(key, _)| key == &text_value("application_result_projection"))
                .expect("projection field")
            else {
                panic!("projection map")
            };
            let key = text_value("application_input_expected_value_digest_path");
            if cas {
                projection.retain(|(name, _)| name != &key);
            } else {
                projection.push((key, projection_path_value(&["expected".to_owned()])));
            }
            let invalid = encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields))
                .expect("invalid package encodes");
            let error = admit_operation_package(&policy_for(&invalid), invalid)
                .expect_err("program-incompatible projection must refuse before installation");
            assert_eq!(
                error.kind(),
                EchoOperationAdmissionErrorKind::ArtifactInvalid
            );
            assert_eq!(
                error.artifact().expect("artifact failure").kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure
            );
        }
    }

    #[test]
    fn package_admission_rejects_empty_or_overlapping_expected_digest_paths() {
        let (installed, _, _, _, _, _) = projected_create_fixture(1_024);
        let create =
            ExecutableOperationPackage::from_canonical_bytes(installed.canonical_package_bytes())
                .expect("valid create package");
        let mut package = ExecutableOperationPackage::new(
            create.operation_coordinate.clone(),
            create
                .obstruction_coordinate()
                .expect("a fixed-profile package names its obstruction")
                .to_owned(),
            create.semantic_closure.clone(),
            echo_operation_target_profile_identity_v1(),
            create.authority_profile_identity,
            create.budget_ceiling,
            EchoOperationProgram::anchored_node_attachment_compare_and_set(
                crate::make_type_id("projected-created-node"),
                crate::make_type_id("projected-created-atom"),
                1_024,
            ),
        );
        let mut projection = create.application_result_projection.expect("projection");
        let key_path = projection.application_input_node_key_path.clone();
        let replacement_path = projection.application_input_replacement_path.clone();
        projection.application_input_expected_value_digest_path = Some(vec!["expected".to_owned()]);
        package.application_result_projection = Some(projection);
        let valid = package.to_canonical_bytes().expect("valid package encodes");
        let policy_for = |bytes: &[u8]| {
            EchoOperationAdmissionPolicy::exact(
                echo_operation_package_id_v1(bytes).as_hash(),
                package.operation_coordinate.clone(),
                package.authority_profile_identity,
                package.budget_ceiling,
            )
        };
        admit_operation_package(&policy_for(&valid), valid.clone())
            .expect("disjoint digest path admits");
        let inside = |path: &[String]| {
            let mut extended = path.to_vec();
            extended.push("inner".to_owned());
            extended
        };
        let digest_key = text_value("application_input_expected_value_digest_path");
        for path in [Vec::new(), inside(&key_path), inside(&replacement_path)] {
            let CanonicalValueV1::Map(mut fields) =
                decode_canonical_cbor_v1(&valid).expect("package")
            else {
                panic!("package map")
            };
            let (_, CanonicalValueV1::Map(projection)) = fields
                .iter_mut()
                .find(|(key, _)| key == &text_value("application_result_projection"))
                .expect("projection field")
            else {
                panic!("projection map")
            };
            for (name, value) in projection.iter_mut() {
                if name == &digest_key {
                    *value = projection_path_value(&path);
                }
            }
            let invalid = encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields))
                .expect("invalid package encodes");
            let error = admit_operation_package(&policy_for(&invalid), invalid)
                .expect_err("an unusable digest path must refuse before installation");
            assert_eq!(
                error.kind(),
                EchoOperationAdmissionErrorKind::ArtifactInvalid,
                "{path:?}"
            );
            assert_eq!(
                error.artifact().expect("artifact failure").kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure
            );
        }
    }

    #[test]
    fn projected_cas_admission_requires_an_expected_digest_binding() {
        let (mut installed, _, _, policy, mut invocation, _) = projected_create_fixture(1_024);
        invocation.delegated_budget = EchoOperationBudgetV1::new(8, 1_024, 1_024);
        installed.program = EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id("projected-created-node"),
            crate::make_type_id("projected-created-atom"),
            1_024,
        );
        invocation.kind = EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
            expected_value_digest: digest(212),
        };
        let bytes = invocation.to_canonical_bytes().expect("CAS encodes");
        let error = admit_invocation_static_v1(Some(&installed), policy, &bytes, None)
            .expect_err("projected CAS must bind its expected digest");
        assert_eq!(
            error.kind(),
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
        );
    }

    #[test]
    fn projected_cas_admission_rejects_substituted_expected_digest() {
        let (mut installed, _, _, policy, mut invocation, _) = projected_create_fixture(1_024);
        invocation.delegated_budget = EchoOperationBudgetV1::new(8, 1_024, 1_024);
        installed.program = EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id("projected-created-node"),
            crate::make_type_id("projected-created-atom"),
            1_024,
        );
        let mut projection_value = installed
            .application_result_projection
            .as_ref()
            .expect("projection")
            .to_value();
        let CanonicalValueV1::Map(ref mut fields) = projection_value else {
            panic!("projection is a map");
        };
        fields.push((
            text_value("application_input_expected_value_digest_path"),
            projection_path_value(&["expected".to_owned()]),
        ));
        installed.application_result_projection = Some(std::sync::Arc::new(
            EchoOperationApplicationResultProjectionV1::from_value(projection_value)
                .expect("CAS digest projection decodes"),
        ));
        invocation.application_input_bytes = Some(
            encode_canonical_cbor_v1(&map_value([
                ("key", text_value("fixture-key")),
                ("message", text_value("fixture-message")),
                ("expected", hash_value(digest(212))),
            ]))
            .expect("input encodes"),
        );
        invocation.kind = EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
            expected_value_digest: digest(212),
        };
        admit_invocation_static_v1(
            Some(&installed),
            policy,
            &invocation.to_canonical_bytes().expect("CAS encodes"),
            None,
        )
        .expect("exact expected digest admits at the static boundary");
        invocation.kind = EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
            expected_value_digest: digest(213),
        };
        let error = admit_invocation_static_v1(
            Some(&installed),
            policy,
            &invocation.to_canonical_bytes().expect("CAS encodes"),
            None,
        )
        .expect_err("substituted expected digest refuses");
        assert_eq!(
            error.kind(),
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
        );
    }

    #[test]
    fn projected_cas_invocation_preserves_application_input_and_identity() {
        let (_, _, _, _, mut invocation, application_input) = projected_create_fixture(1_024);
        invocation.kind = EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
            expected_value_digest: digest(212),
        };
        let encoded = invocation
            .to_canonical_bytes()
            .expect("projected CAS encodes");
        let decoded =
            EchoOperationInvocation::from_canonical_bytes(&encoded).expect("projected CAS decodes");
        assert_eq!(decoded.application_input_bytes, Some(application_input));
        assert_eq!(decoded.kind, invocation.kind);
        let projected_id = invocation.identity().expect("projected identity");
        invocation.application_input_bytes = None;
        assert_ne!(
            projected_id,
            invocation.identity().expect("legacy identity")
        );
    }

    #[test]
    fn projected_invocation_rejects_missing_or_rebound_application_input() {
        let (installed, state, basis, policy, invocation, _) = projected_create_fixture(1_024);
        let legacy = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
            invocation.package_id,
            invocation.operation_coordinate.clone(),
            basis,
            invocation.authority_grant_identity,
            invocation.delegated_budget,
            invocation.node.expect("anchored fixture"),
            invocation.replacement_bytes.clone(),
        );
        let authority = EchoOperationEvaluationAuthorityV1::new();
        let error = admit_invocation_v1(
            Some(&installed),
            policy,
            &legacy
                .to_canonical_bytes()
                .expect("legacy invocation encodes"),
            basis,
            &state,
            authority.clone(),
            None,
        )
        .expect_err("a projected package must reject an invocation without application input");
        assert_eq!(
            error.kind(),
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
        );

        let rebound_input = encode_canonical_cbor_v1(&map_value([
            ("key", text_value("another-key")),
            ("message", text_value("fixture-message")),
        ]))
        .expect("rebound input encodes");
        let rebound =
            EchoOperationInvocation::anchored_node_attachment_create_if_absent_with_application_input(
                invocation.package_id,
                invocation.operation_coordinate,
                basis,
                invocation.authority_grant_identity,
                invocation.delegated_budget,
                invocation.node.expect("anchored fixture"),
                invocation.replacement_bytes,
                rebound_input,
            );
        let error = admit_invocation_v1(
            Some(&installed),
            policy,
            &rebound
                .to_canonical_bytes()
                .expect("rebound invocation encodes"),
            basis,
            &state,
            authority,
            None,
        )
        .expect_err("application input cannot retarget the graph consequence");
        assert_eq!(
            error.kind(),
            EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
        );
    }

    #[test]
    fn projected_package_rejects_an_unbounded_result_declaration() {
        let operation_coordinate = "echo.fixture.UnboundedProjectedCreate.v1";
        let projection = map_value([
            (
                "expression",
                result_source("applicationInput", None, &["message"]),
            ),
            ("maxOutputBytes", uint_value(65_537)),
            ("operationCoordinate", text_value(operation_coordinate)),
            (
                "outputType",
                text_value("echo.fixture.UnboundedProjectedCreated/v1"),
            ),
            ("schema", text_value(RESULT_PROJECTION_SCHEMA)),
        ]);
        let projection_bytes = encode_canonical_cbor_v1(&projection).expect("projection encodes");
        let projection_identity =
            digest_canonical_value_bytes_v1(RESULT_PROJECTION_DOMAIN, &projection)
                .expect("projection identity computes");

        let error = validate_edict_result_projection(&projection_bytes, projection_identity)
            .expect_err("runtime admission must cap the compiler-declared result size");

        assert!(
            error
                .to_string()
                .contains("result projection output bound exceeds"),
            "unexpected refusal: {error}"
        );
    }

    #[test]
    fn projected_invocation_rejects_oversized_canonical_application_input() {
        let (_, _, _, _, mut invocation, _) = projected_create_fixture(1_024);
        invocation.application_input_bytes = Some(
            encode_canonical_cbor_v1(&map_value([
                ("key", text_value("fixture-key")),
                ("message", text_value(&"x".repeat(65_537))),
            ]))
            .expect("oversized application input remains canonical"),
        );

        let error = invocation
            .to_canonical_bytes()
            .expect_err("projected invocation input must have a fixed byte ceiling");

        assert!(
            error.to_string().contains("application input exceeds"),
            "unexpected refusal: {error}"
        );
    }

    #[test]
    fn projected_result_size_preflight_rejects_repeated_large_input() {
        let expression = EchoOperationResultExpressionV1::Record(
            (0..MAX_RESULT_PROJECTION_NODES - 1)
                .map(|index| {
                    (
                        format!("field-{index:03}"),
                        EchoOperationResultExpressionV1::ApplicationInputPath(vec![
                            "message".to_owned()
                        ]),
                    )
                })
                .collect(),
        );
        let application_input = map_value([("message", text_value(&"x".repeat(32_768)))]);

        let error = expression
            .encoded_len_with_limit(
                &application_input,
                usize::try_from(MAX_APPLICATION_RESULT_BYTES)
                    .expect("runtime result ceiling fits in usize"),
            )
            .expect_err("projection expansion must fail before constructing the result value");

        assert!(
            error
                .to_string()
                .contains("application result exceeds the compiler-declared output bound"),
            "unexpected refusal: {error}"
        );
    }

    #[test]
    fn optional_application_result_hashes_explicit_absence() {
        let mut actual = Hasher::new();
        hash_optional_application_result(&mut actual, None);
        let mut expected = Hasher::new();
        expected.update(&[0]);

        assert_eq!(actual.finalize(), expected.finalize());
    }

    #[test]
    fn scheduler_evaluation_commits_and_recovers_exact_projected_result() {
        let (installed, mut state, basis, policy, invocation, _) = projected_create_fixture(1_024);
        let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let authority = EchoOperationEvaluationAuthorityV1::new();
        let admitted = admit_invocation_v1(
            Some(&installed),
            policy,
            &invocation_bytes,
            basis,
            &state,
            authority.clone(),
            None,
        )
        .expect("projected invocation admits");
        let EchoOperationPreparationV1::Prepared(prepared) = prepare_operation_v1(
            Some(&installed),
            admitted,
            basis,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &authority,
            false,
        ) else {
            panic!("projected invocation prepares");
        };
        let expected_bytes = encode_canonical_cbor_v1(&map_value([
            ("address", text_value("fixture-key")),
            ("body", text_value("fixture-message")),
        ]))
        .expect("expected result encodes");
        let prepared_result = prepared
            .application_result()
            .expect("private evaluation produces an application result");
        assert_eq!(prepared_result.canonical_bytes(), expected_bytes);
        assert_eq!(
            prepared_result.output_type(),
            "echo.fixture.ProjectedCreated/v1"
        );

        let committed =
            settlement::commit_prepared_for_test(&prepared, &mut state, GlobalTick::from_raw(1))
                .expect("projected consequence commits");
        let receipt = committed.evidence.receipt();
        assert_eq!(
            receipt
                .committed_application_result()
                .expect("receipt carries committed application result")
                .canonical_bytes(),
            expected_bytes
        );
        let retained = retain_committed_execution_v1(&committed.evidence)
            .expect("committed result retains for WAL");
        let recovered = recover_committed_execution_receipt_v1(&retained)
            .expect("committed result recovers from WAL evidence");
        assert_eq!(
            recovered
                .committed_application_result()
                .expect("recovery preserves the application result")
                .canonical_bytes(),
            expected_bytes
        );
        validate_receipt_installation_v1(&recovered, &installed)
            .expect("recovered result remains bound to the installed projection");
        validate_receipt_application_result_v1(&recovered, &installed, &invocation_bytes)
            .expect("recovered result reproduces from the retained invocation");

        let mut substituted = recovered;
        let retained_result = substituted
            .prepared_application_result
            .as_ref()
            .expect("fixture has a projected result");
        let substituted_bytes = encode_canonical_cbor_v1(&map_value([
            ("address", text_value("fixture-key")),
            ("body", text_value("substituted-message")),
        ]))
        .expect("substituted result encodes");
        let substituted_result = EchoOperationApplicationResultV1::new(
            retained_result.projection_identity,
            retained_result.output_type.clone(),
            substituted_bytes,
        )
        .expect("substituted result remains canonical");
        substituted.prepared_application_result = Some(substituted_result.clone());
        substituted.committed_application_result = Some(substituted_result);
        validate_receipt_application_result_v1(&substituted, &installed, &invocation_bytes)
            .expect_err("substituted result bytes must not reproduce from the invocation");
        substituted.terminal_outcome_digest = terminal_outcome_digest(&substituted);
        substituted.receipt_digest = receipt_digest(&substituted);
        recover_committed_execution_receipt_v1(
            &substituted
                .to_canonical_bytes()
                .expect("coordinated substitution encodes"),
        )
        .expect_err("result-byte substitution must break private-evaluation evidence");
    }

    #[test]
    fn projected_result_bound_fails_closed_without_a_patch() {
        let (installed, state, basis, policy, invocation, _) = projected_create_fixture(1);
        let authority = EchoOperationEvaluationAuthorityV1::new();
        let admitted = admit_invocation_v1(
            Some(&installed),
            policy,
            &invocation.to_canonical_bytes().expect("invocation encodes"),
            basis,
            &state,
            authority.clone(),
            None,
        )
        .expect("bounded invocation admits before evaluation");
        let EchoOperationPreparationV1::Obstructed(obstruction) = prepare_operation_v1(
            Some(&installed),
            admitted,
            basis,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &authority,
            false,
        ) else {
            panic!("an oversized application result must not produce a patch");
        };
        assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::ResultProjectionInvalid
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "Action member index is the Tick receipt entry index")]
    fn action_member_alignment_rejects_divergent_decision_and_receipt_counts() {
        debug_assert_action_member_alignment_v1(2, 1);
    }

    #[test]
    fn footprint_without_ranges_retains_its_v1_identity() {
        assert_eq!(
            footprint_digest(&Footprint::default()),
            [
                133, 20, 8, 211, 91, 122, 210, 37, 17, 71, 156, 145, 21, 30, 109, 175, 39, 57, 176,
                34, 41, 209, 18, 169, 48, 224, 15, 83, 138, 167, 145, 2
            ]
        );
    }

    #[test]
    fn footprint_digest_is_prefix_free_across_adjacent_sets() {
        let mut read_node_bytes = [0; 64];
        read_node_bytes[..2].copy_from_slice(b"nw");
        let mut write_node_bytes = [0; 64];
        write_node_bytes[..62].copy_from_slice(&read_node_bytes[2..]);
        write_node_bytes[62..].copy_from_slice(b"nw");

        let mut read_footprint = Footprint::default();
        read_footprint
            .n_read
            .insert(node_key_from_bytes(read_node_bytes));
        read_footprint.factor_mask = 1;
        let mut write_footprint = Footprint::default();
        write_footprint
            .n_write
            .insert(node_key_from_bytes(write_node_bytes));
        write_footprint.factor_mask = 1;

        assert_ne!(
            footprint_digest(&read_footprint),
            footprint_digest(&write_footprint),
            "set cardinalities must prevent boundary-shift digest collisions"
        );
    }

    #[test]
    fn footprint_digest_binds_every_resource_axis() {
        let node = node_key_from_bytes([7; 64]);
        let edge = EdgeKey {
            warp_id: node.warp_id,
            local_id: crate::EdgeId(digest(8)),
        };
        let attachment = AttachmentKey::node_alpha(node);
        let mut footprints = Vec::new();

        let mut footprint = Footprint::default();
        footprint.n_read.insert(node);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.n_write.insert(node);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.e_read.insert(edge);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.e_write.insert(edge);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.a_read.insert(attachment);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.a_write.insert(attachment);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.b_in.insert(node.warp_id, 9);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.b_out.insert(node.warp_id, 9);
        footprints.push(footprint);
        let range = crate::footprint::OutgoingEdgeRange {
            source: node,
            edge_type: crate::TypeId(digest(10)),
        };
        let mut footprint = Footprint::default();
        footprint.r_read.insert(range);
        footprints.push(footprint);
        let mut footprint = Footprint::default();
        footprint.r_write.insert(range);
        footprints.push(footprint);
        for changed in [
            crate::footprint::OutgoingEdgeRange {
                source: NodeKey {
                    warp_id: crate::WarpId(digest(11)),
                    ..node
                },
                ..range
            },
            crate::footprint::OutgoingEdgeRange {
                source: NodeKey {
                    local_id: crate::NodeId(digest(11)),
                    ..node
                },
                ..range
            },
            crate::footprint::OutgoingEdgeRange {
                edge_type: crate::TypeId(digest(11)),
                ..range
            },
        ] {
            let mut footprint = Footprint::default();
            footprint.r_read.insert(changed);
            footprints.push(footprint);
        }
        footprints.push(Footprint {
            factor_mask: 1,
            ..Footprint::default()
        });

        let digests = footprints.iter().map(footprint_digest).collect::<Vec<_>>();
        for (index, digest) in digests.iter().enumerate() {
            assert_ne!(
                *digest,
                footprint_digest(&Footprint::default()),
                "resource axis {index} must differ from an empty footprint"
            );
            for (other_index, other) in digests.iter().enumerate().skip(index + 1) {
                assert_ne!(
                    digest, other,
                    "resource axes {index} and {other_index} must not alias"
                );
            }
        }
    }

    #[test]
    fn descended_creation_reads_and_retains_its_portal_chain() {
        let root_warp = crate::make_warp_id("operation-descended-root");
        let root_node = crate::make_node_id("operation-descended-root-node");
        let root = NodeKey {
            warp_id: root_warp,
            local_id: root_node,
        };
        let root_portal = AttachmentKey::node_alpha(root);
        let upper_warp = crate::make_warp_id("operation-descended-upper");
        let upper_root = crate::make_node_id("operation-descended-upper-root");
        let upper_root_key = NodeKey {
            warp_id: upper_warp,
            local_id: upper_root,
        };
        let upper_portal = AttachmentKey::node_alpha(upper_root_key);
        let middle_warp = crate::make_warp_id("operation-descended-middle");
        let middle_root = crate::make_node_id("operation-descended-middle-root");
        let middle_root_key = NodeKey {
            warp_id: middle_warp,
            local_id: middle_root,
        };
        let middle_portal = AttachmentKey::node_alpha(middle_root_key);
        let child_warp = crate::make_warp_id("operation-descended-child");
        let child_root = crate::make_node_id("operation-descended-child-root");
        let target = NodeKey {
            warp_id: child_warp,
            local_id: crate::make_node_id("operation-descended-target"),
        };

        let mut root_store = crate::GraphStore::new(root_warp);
        root_store.insert_node(
            root_node,
            NodeRecord {
                ty: crate::make_type_id("operation-descended-root-type"),
            },
        );
        root_store.set_node_attachment(root_node, Some(AttachmentValue::Descend(upper_warp)));
        let mut upper_store = crate::GraphStore::new(upper_warp);
        upper_store.insert_node(
            upper_root,
            NodeRecord {
                ty: crate::make_type_id("operation-descended-upper-root-type"),
            },
        );
        upper_store.set_node_attachment(upper_root, Some(AttachmentValue::Descend(middle_warp)));
        let mut middle_store = crate::GraphStore::new(middle_warp);
        middle_store.insert_node(
            middle_root,
            NodeRecord {
                ty: crate::make_type_id("operation-descended-middle-root-type"),
            },
        );
        middle_store.set_node_attachment(middle_root, Some(AttachmentValue::Descend(child_warp)));
        let mut child_store = crate::GraphStore::new(child_warp);
        child_store.insert_node(
            child_root,
            NodeRecord {
                ty: crate::make_type_id("operation-descended-child-root-type"),
            },
        );
        let mut warp_state = crate::WarpState::new();
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: root_warp,
                root_node,
                parent: None,
            },
            root_store,
        );
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: upper_warp,
                root_node: upper_root,
                parent: Some(root_portal),
            },
            upper_store,
        );
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: middle_warp,
                root_node: middle_root,
                parent: Some(upper_portal),
            },
            middle_store,
        );
        warp_state.upsert_instance(
            crate::WarpInstance {
                warp_id: child_warp,
                root_node: child_root,
                parent: Some(middle_portal),
            },
            child_store,
        );
        let mut state =
            WorldlineState::new(warp_state, root).expect("the descended fixture is lawful");

        let operation_coordinate = "echo.fixture.DescendedCreateIfAbsent.v1";
        let authority_profile = digest(40);
        let package = ExecutableOperationPackage::new(
            operation_coordinate,
            "echo.fixture.DescendedCreateIfAbsent.AlreadyExists/v1",
            EchoOperationSemanticClosure::new(
                digest(41),
                digest(42),
                digest(43),
                digest(44),
                "echo.fixture.DescendedSchema.v1",
                digest(45),
                "echo.fixture.DescendedLawpack.v1",
                digest(46),
            ),
            echo_operation_create_if_absent_target_profile_identity_v1(),
            authority_profile,
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
            EchoOperationProgram::anchored_node_attachment_create_if_absent(
                crate::make_type_id("operation-descended-created-node"),
                crate::make_type_id("operation-descended-created-atom"),
                1_024,
            ),
        );
        let package_bytes = package.to_canonical_bytes().expect("package encodes");
        let package_id = echo_operation_package_id_v1(&package_bytes);
        let installed = installed_from_admitted(
            admit_operation_package(
                &EchoOperationAdmissionPolicy::exact(
                    package_id.as_hash(),
                    operation_coordinate,
                    authority_profile,
                    EchoOperationBudgetV1::new(16, 4_096, 4_096),
                ),
                package_bytes,
            )
            .expect("package admits"),
        );

        let writer_head = WriterHeadKey {
            worldline_id: crate::WorldlineId::from_bytes(digest(47)),
            head_id: crate::HeadId::from_bytes(digest(48)),
        };
        let evaluation_basis = EchoOperationEvaluationBasisV1::new(
            writer_head,
            WorldlineTick::ZERO,
            None,
            state.state_root(),
            digest(49),
            echo_operation_anchored_node_absent_application_basis_v1(target),
        );
        let authority_grant = digest(50);
        let invocation = EchoOperationInvocation::anchored_node_attachment_create_if_absent(
            installed.package_id,
            operation_coordinate,
            evaluation_basis,
            authority_grant,
            EchoOperationBudgetV1::new(6, 160, 71),
            target,
            b"created".to_vec(),
        );
        // The target is absent and the head and an earlier origin match, so
        // only the root-warp condition keeps this descended Action out of
        // dependency-scoped validity (#837): its portal chain is not tracked.
        assert!(!scoped_action_basis_holds_v1(
            &installed,
            &invocation,
            writer_head,
            WorldlineTick::from_raw(1),
            &state,
        ));
        let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let invocation_policy = EchoOperationInvocationAdmissionPolicy::new(
            authority_profile,
            authority_grant,
            EchoOperationBudgetV1::new(16, 4_096, 4_096),
        );
        let evaluation_authority = EchoOperationEvaluationAuthorityV1::new();
        let admitted = admit_invocation_v1(
            Some(&installed),
            invocation_policy,
            &invocation_bytes,
            evaluation_basis,
            &state,
            evaluation_authority.clone(),
            None,
        )
        .expect("the descended invocation admits");
        let EchoOperationPreparationV1::Prepared(prepared) = prepare_operation_v1(
            Some(&installed),
            admitted,
            evaluation_basis,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &evaluation_authority,
            false,
        ) else {
            panic!("the descended invocation prepares");
        };

        for portal in [root_portal, upper_portal, middle_portal] {
            assert!(
                prepared
                    .actual_footprint()
                    .a_read
                    .iter()
                    .any(|key| key == &portal),
                "a descended creation must read every portal that makes its target reachable"
            );
            assert!(
                prepared
                    .patch()
                    .in_slots()
                    .contains(&SlotId::Attachment(portal)),
                "the replayable patch must retain every portal-chain dependency"
            );
        }
        assert_eq!(
            prepared.consumed_budget(),
            EchoOperationBudgetV1::new(6, 160, 71),
            "each portal pointer read must be charged as a bounded evaluator step"
        );

        state
            .warp_state_mut()
            .store_mut(&root_warp)
            .expect("the fixture retains its root store")
            .set_node_attachment(
                root_node,
                Some(AttachmentValue::Atom(AtomPayload::new(
                    crate::make_type_id("operation-descended-out-of-budget-corruption"),
                    Bytes::from_static(b"must-not-be-read"),
                ))),
            );
        let budget_limited_basis = EchoOperationEvaluationBasisV1::new(
            writer_head,
            WorldlineTick::ZERO,
            None,
            state.state_root(),
            digest(51),
            echo_operation_anchored_node_absent_application_basis_v1(target),
        );
        let budget_limited_invocation =
            EchoOperationInvocation::anchored_node_attachment_create_if_absent(
                installed.package_id,
                operation_coordinate,
                budget_limited_basis,
                authority_grant,
                EchoOperationBudgetV1::new(3, 64, 71),
                target,
                b"created".to_vec(),
            );
        let admitted = admit_invocation_v1(
            Some(&installed),
            EchoOperationInvocationAdmissionPolicy::new(
                authority_profile,
                authority_grant,
                EchoOperationBudgetV1::new(16, 4_096, 4_096),
            ),
            &budget_limited_invocation
                .to_canonical_bytes()
                .expect("budget-limited invocation encodes"),
            budget_limited_basis,
            &state,
            evaluation_authority.clone(),
            None,
        )
        .expect("the budget-limited invocation admits");
        let EchoOperationPreparationV1::Obstructed(obstruction) = prepare_operation_v1(
            Some(&installed),
            admitted,
            budget_limited_basis,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &evaluation_authority,
            false,
        ) else {
            panic!("the portal traversal must stop at its delegated read allowance");
        };
        assert_eq!(
            obstruction.kind(),
            EchoOperationObstructionKindV1::BudgetExceeded,
            "out-of-budget portal state must not influence the obstruction"
        );
    }

    #[test]
    fn public_artifact_encoders_refuse_values_their_decoders_refuse() {
        let invalid_program = EchoOperationProgram::anchored_node_attachment_compare_and_set(
            crate::make_type_id("invalid-program-node"),
            crate::make_type_id("invalid-program-atom"),
            0,
        );
        let error = invalid_program
            .to_canonical_bytes()
            .expect_err("a zero replacement bound must not produce program bytes");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::UnsupportedProgram
        );
        invalid_program
            .identity()
            .expect_err("an invalid program must not mint a stable identity");

        let node = node_key_from_bytes([10; 64]);
        let basis = EchoOperationEvaluationBasisV1::new(
            WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes(digest(11)),
                head_id: crate::HeadId::from_bytes(digest(12)),
            },
            WorldlineTick::ZERO,
            None,
            digest(13),
            digest(14),
            EchoOperationApplicationBasisV1::new(digest(15), digest(16)),
        );
        let invalid_invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            EchoOperationPackageIdV1(digest(17)),
            "echo.fixture.InvalidBudget.v1",
            basis,
            digest(18),
            EchoOperationBudgetV1::new(0, 64, 32),
            node,
            digest(19),
            Vec::new(),
        );
        let error = invalid_invocation
            .to_canonical_bytes()
            .expect_err("a zero-step budget must not produce invocation bytes");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::InvalidBudget
        );
        invalid_invocation
            .identity()
            .expect_err("an invalid invocation must not mint a stable identity");
    }

    fn retained_fixture_installation() -> InstalledEchoOperation {
        let package = ExecutableOperationPackage::new(
            "echo.fixture.Retention.v1",
            "echo.fixture.Retention.Obstruction/v1",
            EchoOperationSemanticClosure::new(
                digest(1),
                digest(2),
                digest(3),
                digest(4),
                "echo.fixture.RetentionSchema.v1",
                digest(5),
                "echo.fixture.RetentionLawpack.v1",
                digest(6),
            ),
            echo_operation_target_profile_identity_v1(),
            digest(7),
            EchoOperationBudgetV1::new(8, 512, 512),
            EchoOperationProgram::anchored_node_attachment_compare_and_set(
                crate::make_type_id("retention-node"),
                crate::make_type_id("retention-atom"),
                128,
            ),
        );
        let bytes = package.to_canonical_bytes().expect("package encodes");
        let package_id = echo_operation_package_id_v1(&bytes);
        let policy = EchoOperationAdmissionPolicy::exact(
            package_id.as_hash(),
            "echo.fixture.Retention.v1",
            digest(7),
            EchoOperationBudgetV1::new(8, 512, 512),
        );
        installed_from_admitted(admit_operation_package(&policy, bytes).expect("package admits"))
    }

    fn replace_map_field(bytes: &[u8], field_name: &str, replacement: CanonicalValueV1) -> Vec<u8> {
        let CanonicalValueV1::Map(mut fields) =
            decode_canonical_cbor_v1(bytes).expect("fixture bytes decode")
        else {
            panic!("fixture bytes must encode a map");
        };
        let field = fields
            .iter_mut()
            .find(|(key, _)| key == &CanonicalValueV1::Text(field_name.to_owned()))
            .expect("fixture field exists");
        field.1 = replacement;
        encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields)).expect("fixture map encodes")
    }

    #[test]
    fn retained_action_outcome_rejects_impossible_blocker_count_before_allocation() {
        // An `EOACT004` tag 3 record (ruling C016 N2): the blocker count is a
        // `u32` before the coordinate, and the reader bounds it by the
        // remaining input before allocating.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"EOACT004");
        bytes.extend_from_slice(&digest(1));
        bytes.extend_from_slice(&digest(2));
        bytes.push(3);
        bytes.extend_from_slice(&digest(3));
        bytes.extend_from_slice(&digest(4));
        bytes.extend_from_slice(&digest(5));
        for budget_value in [1_u64, 2, 3] {
            bytes.extend_from_slice(&budget_value.to_le_bytes());
        }
        for identity_seed in 6..14 {
            bytes.extend_from_slice(&digest(identity_seed));
        }
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());

        let error = recover_action_outcome_v1(&bytes)
            .expect_err("an impossible blocker count must fail before allocation");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::InvalidStructure
        );
        assert_eq!(error.detail(), "Action blocker bytes are truncated");
    }

    #[test]
    fn retained_installation_rejects_identity_substitution() {
        let installed = retained_fixture_installation();
        let bytes = retain_operation_installation(&installed).expect("installation retains");
        for field_name in [
            "admission_policy_id",
            "package_id",
            "package_admission_id",
            "installed_operation_id",
        ] {
            let substituted = replace_map_field(
                &bytes,
                field_name,
                CanonicalValueV1::Bytes(digest(99).to_vec()),
            );
            let error = recover_operation_installation(&substituted)
                .expect_err("retained installation identities cannot be substituted");
            assert_eq!(
                error.kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure,
                "field {field_name}"
            );
        }
        let substituted_policy = EchoOperationAdmissionPolicy::exact(
            installed.package_id.as_hash(),
            installed.operation_coordinate.to_string(),
            installed.authority_profile_identity,
            EchoOperationBudgetV1::new(9, 512, 512),
        );
        let substituted =
            replace_map_field(&bytes, "admission_policy", substituted_policy.to_value());
        let error = recover_operation_installation(&substituted)
            .expect_err("recovery must revalidate retained package-admission policy material");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::InvalidStructure
        );
    }

    #[test]
    fn retained_committed_receipt_rejects_field_substitution() {
        let installed = retained_fixture_installation();
        let basis = EchoOperationEvaluationBasisV1::new(
            WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes(digest(8)),
                head_id: crate::HeadId::from_bytes(digest(9)),
            },
            WorldlineTick::ZERO,
            None,
            digest(10),
            digest(11),
            EchoOperationApplicationBasisV1::new(
                installed.application_basis_schema_identity,
                digest(13),
            ),
        );
        let invocation_id = EchoOperationInvocationIdV1(digest(14));
        let invocation_admission_maximum_budget = EchoOperationBudgetV1::new(8, 512, 512);
        let invocation_admission_policy_id = EchoOperationInvocationAdmissionPolicy::new(
            installed.authority_profile_identity,
            digest(19),
            invocation_admission_maximum_budget,
        )
        .identity();
        let invocation_admission_id = invocation_admission_id(
            installed.installed_operation_id,
            invocation_id,
            invocation_admission_policy_id,
            basis.identity(),
        );
        let declared_footprint_digest = digest(21);
        let actual_footprint_digest = declared_footprint_digest;
        let delegated_budget = EchoOperationBudgetV1::new(8, 512, 512);
        let consumed_budget = EchoOperationBudgetV1::new(4, 70, 40);
        let prepared_patch_digest = digest(17);
        let prepared_result_id = EchoOperationResultIdV1(digest(18));
        let private_evaluation_id = private_evaluation_id_from_parts(
            installed.installed_operation_id,
            installed.program_id,
            invocation_admission_id,
            invocation_id,
            basis.identity(),
            declared_footprint_digest,
            actual_footprint_digest,
            consumed_budget,
            prepared_patch_digest,
            prepared_result_id,
            None,
        );
        let prepared_id = preparation_id(
            private_evaluation_id,
            prepared_patch_digest,
            prepared_result_id,
        );
        let composition_digest = singleton_composition_digest_from_parts(
            prepared_id,
            prepared_patch_digest,
            prepared_result_id,
            basis.identity(),
            actual_footprint_digest,
        );
        let mut receipt = EchoOperationReceiptV1 {
            package_id: installed.package_id,
            package_admission_id: installed.package_admission_id,
            installed_operation_id: installed.installed_operation_id,
            operation_coordinate: installed.operation_coordinate.to_string(),
            semantic_identity: installed.semantic_identity,
            lawpack_identity: installed.lawpack_identity,
            target_profile_identity: installed.target_profile_identity,
            interpreter_profile_identity: installed.interpreter_profile_identity,
            intrinsic_profile_identity: installed.intrinsic_profile_identity,
            package_admission_policy_id: installed.admission_policy_id,
            authority_profile_identity: installed.authority_profile_identity,
            authority_grant_identity: digest(19),
            invocation_admission_policy_id,
            invocation_admission_maximum_budget,
            invocation_admission_id,
            program_id: installed.program_id,
            invocation_id,
            invocation_bytes_digest: digest(20),
            evaluation_basis: basis,
            evaluation_basis_id: basis.identity(),
            declared_footprint_digest,
            actual_footprint_digest,
            delegated_budget,
            consumed_budget,
            private_evaluation_id,
            preparation_id: prepared_id,
            prepared_patch_digest,
            prepared_result_id,
            prepared_application_result: None,
            committed_patch_digest: Some(prepared_patch_digest),
            committed_result_id: Some(prepared_result_id),
            committed_application_result: None,
            state_root_before: basis.state_root,
            state_root_after: digest(24),
            commit_id: digest(25),
            composition_digest: Some(composition_digest),
            tick_receipt_digest: digest(27),
            commit_global_tick: Some(GlobalTick::from_raw(1)),
            worldline_tick_after: WorldlineTick::from_raw(1),
            terminal_posture: EchoOperationTerminalPostureV1::Committed,
            terminal_outcome_digest: [0; 32],
            receipt_digest: [0; 32],
            decision_coordinate: None,
        };
        receipt.terminal_outcome_digest = terminal_outcome_digest(&receipt);
        receipt.receipt_digest = receipt_digest(&receipt);
        validate_receipt_installation_v1(&receipt, &installed)
            .expect("the retained receipt fixture matches its installation");
        let mut absent_lawpack = receipt.clone();
        absent_lawpack.lawpack_identity = None;
        absent_lawpack.receipt_digest = receipt_digest(&absent_lawpack);
        let mut zero_lawpack = receipt.clone();
        zero_lawpack.lawpack_identity = Some([0; 32]);
        assert_ne!(
            receipt_digest(&absent_lawpack),
            receipt_digest(&zero_lawpack)
        );
        let absent_bytes = absent_lawpack
            .to_canonical_bytes()
            .expect("nullable lawpack record");
        let decoded_absence = recover_committed_execution_receipt_v1(&absent_bytes)
            .expect("nullable evidence is structurally valid");
        assert_eq!(decoded_absence.lawpack_identity, None);
        assert!(
            validate_receipt_installation_v1(&decoded_absence, &installed).is_err(),
            "a self-consistent absent claim cannot replace the installed fixed lawpack"
        );

        let mut mismatched_policy_receipt = receipt.clone();
        mismatched_policy_receipt.invocation_admission_maximum_budget =
            EchoOperationBudgetV1::new(9, 512, 512);
        mismatched_policy_receipt.receipt_digest = receipt_digest(&mismatched_policy_receipt);
        let mismatched_policy_bytes = mismatched_policy_receipt
            .to_canonical_bytes()
            .expect("mismatched policy receipt retains structurally");
        let error = recover_committed_execution_receipt_v1(&mismatched_policy_bytes)
            .expect_err("retained invocation-admission policy material must match its identity");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::InvalidStructure
        );

        let mut forged_private_evaluation = receipt.clone();
        forged_private_evaluation.private_evaluation_id =
            EchoOperationPrivateEvaluationIdV1(digest(90));
        forged_private_evaluation.preparation_id = preparation_id(
            forged_private_evaluation.private_evaluation_id,
            forged_private_evaluation.prepared_patch_digest,
            forged_private_evaluation.prepared_result_id,
        );
        forged_private_evaluation.composition_digest =
            Some(singleton_composition_digest_from_parts(
                forged_private_evaluation.preparation_id,
                forged_private_evaluation.prepared_patch_digest,
                forged_private_evaluation.prepared_result_id,
                forged_private_evaluation.evaluation_basis_id,
                forged_private_evaluation.actual_footprint_digest,
            ));
        forged_private_evaluation.terminal_outcome_digest =
            terminal_outcome_digest(&forged_private_evaluation);
        forged_private_evaluation.receipt_digest = receipt_digest(&forged_private_evaluation);
        let forged_private_bytes = forged_private_evaluation
            .to_canonical_bytes()
            .expect("coordinated private-evaluation substitution encodes");
        recover_committed_execution_receipt_v1(&forged_private_bytes)
            .expect_err("recovery must independently derive private-evaluation identity");

        let mut forged_composition = receipt.clone();
        forged_composition.composition_digest = Some(digest(91));
        forged_composition.terminal_outcome_digest = terminal_outcome_digest(&forged_composition);
        forged_composition.receipt_digest = receipt_digest(&forged_composition);
        let forged_composition_bytes = forged_composition
            .to_canonical_bytes()
            .expect("coordinated composition substitution encodes");
        recover_committed_execution_receipt_v1(&forged_composition_bytes)
            .expect_err("recovery must independently derive singleton composition identity");

        let mut contextless_composite = receipt.clone();
        contextless_composite.committed_patch_digest = Some(digest(92));
        contextless_composite.composition_digest = Some(digest(93));
        contextless_composite.terminal_outcome_digest =
            terminal_outcome_digest(&contextless_composite);
        contextless_composite.receipt_digest = receipt_digest(&contextless_composite);
        let contextless_composite_bytes = contextless_composite
            .to_canonical_bytes()
            .expect("contextless composite receipt encodes");
        recover_committed_execution_receipt_v1(&contextless_composite_bytes)
            .expect_err("a composite receipt requires its complete scheduler batch context");

        let mut impossible_budget = receipt.clone();
        impossible_budget.delegated_budget = EchoOperationBudgetV1::new(1, 1, 1);
        impossible_budget.receipt_digest = receipt_digest(&impossible_budget);
        let impossible_budget_bytes = impossible_budget
            .to_canonical_bytes()
            .expect("inconsistent budget evidence encodes");
        recover_committed_execution_receipt_v1(&impossible_budget_bytes)
            .expect_err("consumption cannot exceed the retained delegated budget");

        let mut below_program_minimum = receipt.clone();
        below_program_minimum.delegated_budget = EchoOperationBudgetV1::new(1, 1, 1);
        below_program_minimum.consumed_budget = EchoOperationBudgetV1::new(1, 1, 1);
        below_program_minimum.private_evaluation_id = private_evaluation_id_from_parts(
            below_program_minimum.installed_operation_id,
            below_program_minimum.program_id,
            below_program_minimum.invocation_admission_id,
            below_program_minimum.invocation_id,
            below_program_minimum.evaluation_basis_id,
            below_program_minimum.declared_footprint_digest,
            below_program_minimum.actual_footprint_digest,
            below_program_minimum.consumed_budget,
            below_program_minimum.prepared_patch_digest,
            below_program_minimum.prepared_result_id,
            None,
        );
        below_program_minimum.preparation_id = preparation_id(
            below_program_minimum.private_evaluation_id,
            below_program_minimum.prepared_patch_digest,
            below_program_minimum.prepared_result_id,
        );
        below_program_minimum.composition_digest = Some(singleton_composition_digest_from_parts(
            below_program_minimum.preparation_id,
            below_program_minimum.prepared_patch_digest,
            below_program_minimum.prepared_result_id,
            below_program_minimum.evaluation_basis_id,
            below_program_minimum.actual_footprint_digest,
        ));
        below_program_minimum.terminal_outcome_digest =
            terminal_outcome_digest(&below_program_minimum);
        below_program_minimum.receipt_digest = receipt_digest(&below_program_minimum);
        let below_program_minimum_bytes = below_program_minimum
            .to_canonical_bytes()
            .expect("coordinated low-budget evidence encodes");
        let recovered_below_program_minimum =
            recover_committed_execution_receipt_v1(&below_program_minimum_bytes)
                .expect("receipt self-validation cannot inspect an installed program");
        validate_receipt_installation_v1(&recovered_below_program_minimum, &installed)
            .expect_err("retained delegation must still cover the installed program minimum");

        let mut foreign_before_root = receipt.clone();
        foreign_before_root.state_root_before = digest(92);
        foreign_before_root.terminal_outcome_digest = terminal_outcome_digest(&foreign_before_root);
        foreign_before_root.receipt_digest = receipt_digest(&foreign_before_root);
        let foreign_before_root_bytes = foreign_before_root
            .to_canonical_bytes()
            .expect("foreign before-root evidence encodes");
        recover_committed_execution_receipt_v1(&foreign_before_root_bytes)
            .expect_err("committed evidence must start at the retained evaluation basis root");

        let bytes = receipt.to_canonical_bytes().expect("receipt retains");
        let substituted = replace_map_field(
            &bytes,
            "commit_id",
            CanonicalValueV1::Bytes(digest(100).to_vec()),
        );
        let error = recover_committed_execution_receipt_v1(&substituted)
            .expect_err("a retained receipt field cannot change under its digest");
        assert_eq!(
            error.kind(),
            EchoOperationArtifactErrorKindV1::InvalidStructure
        );
    }

    #[test]
    fn operation_result_id_preserves_the_legacy_hash_for_updates() {
        // The compare-and-set program keeps the exact pre-ADR-0024 hash
        // layout: a raw 32-byte previous digest with no variant tag.
        let installed = retained_fixture_installation();
        let node = node_key_from_bytes([20; 64]);
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            installed.package_id(),
            installed.operation_coordinate(),
            EchoOperationEvaluationBasisV1::new(
                WriterHeadKey {
                    worldline_id: crate::WorldlineId::from_bytes(digest(21)),
                    head_id: crate::HeadId::from_bytes(digest(22)),
                },
                WorldlineTick::ZERO,
                None,
                digest(23),
                digest(24),
                EchoOperationApplicationBasisV1::new(digest(25), digest(26)),
            ),
            digest(27),
            EchoOperationBudgetV1::new(8, 512, 512),
            node,
            digest(28),
            Vec::new(),
        );
        let replacement_value_digest = digest(29);
        let patch_digest = digest(30);
        let previous = digest(28);

        let mut expected = Hasher::new();
        expected.update(RESULT_ID_DOMAIN);
        expected.update(&installed.installed_operation_id.as_hash());
        expected.update(&profile_digest(RESULT_SCHEMA));
        expected.update(
            invocation
                .node
                .expect("anchored fixture")
                .warp_id
                .as_bytes(),
        );
        expected.update(
            invocation
                .node
                .expect("anchored fixture")
                .local_id
                .as_bytes(),
        );
        expected.update(&previous);
        expected.update(&replacement_value_digest);
        expected.update(&patch_digest);
        let expected_some = EchoOperationResultIdV1(expected.finalize().into());

        assert_eq!(
            operation_result_id(
                &installed,
                invocation.node.expect("anchored fixture"),
                AnchoredNodeOperationModeV1::CompareAndSet {
                    expected_value_digest: previous,
                },
                replacement_value_digest,
                patch_digest,
                None,
            ),
            expected_some,
            "compare-and-set must hash identically to the legacy untagged digest layout"
        );
    }

    #[test]
    fn current_compare_and_set_invocation_requires_its_program_kind() {
        let required_node_type = TypeId(digest(31));
        let required_attachment_type = TypeId(digest(32));
        let program = EchoOperationProgram::anchored_node_attachment_compare_and_set(
            required_node_type,
            required_attachment_type,
            1_024,
        );
        let expected_program = encode_canonical_cbor_v1(&map_value([
            (
                "interpreter_profile_identity",
                hash_value(profile_digest("echo.operation-interpreter/v1")),
            ),
            (
                "intrinsic_profile_identity",
                hash_value(profile_digest("echo.operation-attachment-algebra/v1")),
            ),
            (
                "kind",
                text_value("anchored-node-attachment-compare-and-set/v1"),
            ),
            ("max_replacement_bytes", uint_value(1_024)),
            (
                "required_attachment_type",
                hash_value(required_attachment_type.0),
            ),
            ("required_node_type", hash_value(required_node_type.0)),
            ("schema", text_value("echo.operation-program/v1")),
        ]))
        .expect("the legacy program fixture encodes");
        assert_eq!(
            program.to_canonical_bytes().expect("program encodes"),
            expected_program,
            "the legacy update program bytes are a compatibility fixture"
        );
        assert_eq!(
            program.identity().expect("program has an identity"),
            EchoOperationProgramIdV1(domain_hash(
                b"echo:operation-program:v1\0",
                &expected_program,
            ))
        );

        let node = node_key_from_bytes([33; 64]);
        let basis = EchoOperationEvaluationBasisV1::new(
            WriterHeadKey {
                worldline_id: crate::WorldlineId::from_bytes(digest(34)),
                head_id: crate::HeadId::from_bytes(digest(35)),
            },
            WorldlineTick::from_raw(7),
            Some(GlobalTick::from_raw(11)),
            digest(36),
            digest(37),
            EchoOperationApplicationBasisV1::new(digest(38), digest(39)),
        );
        let invocation = EchoOperationInvocation::anchored_node_attachment_compare_and_set(
            EchoOperationPackageIdV1(digest(40)),
            "echo.fixture.LegacyCompareAndSet.v1",
            basis,
            digest(41),
            EchoOperationBudgetV1::new(4, 70, 37),
            node,
            digest(42),
            b"after".to_vec(),
        );
        let expected_invocation = encode_canonical_cbor_v1(&map_value([
            ("kind", text_value(PROGRAM_KIND)),
            ("authority_grant_identity", hash_value(digest(41))),
            (
                "delegated_budget",
                EchoOperationBudgetV1::new(4, 70, 37).to_value(),
            ),
            ("evaluation_basis", basis.to_value()),
            ("expected_value_digest", hash_value(digest(42))),
            ("node_id", hash_value(node.local_id.0)),
            (
                "operation_coordinate",
                text_value("echo.fixture.LegacyCompareAndSet.v1"),
            ),
            ("package_id", hash_value(digest(40))),
            (
                "replacement_bytes",
                CanonicalValueV1::Bytes(b"after".to_vec()),
            ),
            ("schema", text_value("echo.operation-invocation/v1")),
            ("warp_id", hash_value(node.warp_id.0)),
        ]))
        .expect("the legacy invocation fixture encodes");
        assert_eq!(
            invocation.to_canonical_bytes().expect("invocation encodes"),
            expected_invocation,
            "the current invocation carries its explicit program kind"
        );

        let mut historical = decode_canonical_cbor_v1(&expected_invocation).expect("fixture");
        let CanonicalValueV1::Map(ref mut entries) = historical else {
            panic!("map");
        };
        entries.retain(|(key, _)| key != &text_value("kind"));
        assert!(
            EchoOperationInvocation::from_canonical_bytes(
                &encode_canonical_cbor_v1(&historical).expect("old bytes")
            )
            .is_err(),
            "an old invocation cannot enter the current runtime"
        );
        let mut widened_value =
            decode_canonical_cbor_v1(&expected_invocation).expect("fixture decodes");
        let CanonicalValueV1::Map(fields) = &mut widened_value else {
            panic!("fixture is a map");
        };
        let expected_digest = fields
            .iter_mut()
            .find(|(key, _)| key == &text_value("expected_value_digest"))
            .expect("fixture carries the update precondition");
        expected_digest.1 = CanonicalValueV1::Null;
        let widened_bytes =
            encode_canonical_cbor_v1(&widened_value).expect("mutated fixture re-encodes");
        assert!(
            EchoOperationInvocation::from_canonical_bytes(&widened_bytes).is_err(),
            "null must never gain creation meaning under the legacy invocation schema"
        );
    }

    #[test]
    fn legacy_projected_key_binding_has_no_declared_scalar_limit() {
        let (installed, _, _, policy, original, _) = projected_create_fixture(1_024);
        for key in [
            "a".repeat(64),
            "a".repeat(65),
            "🦀".repeat(64),
            "🦀".repeat(65),
        ] {
            let mut invocation = original.clone();
            invocation.node.as_mut().expect("anchored fixture").local_id =
                crate::NodeId(Sha256::digest(key.as_bytes()).into());
            invocation.application_input_bytes = Some(
                encode_canonical_cbor_v1(&map_value([
                    ("key", text_value(&key)),
                    ("message", text_value("fixture-message")),
                ]))
                .expect("canonical legacy input"),
            );
            let encoded = invocation
                .to_canonical_bytes()
                .expect("legacy invocation encodes");
            admit_invocation_static_v1(Some(&installed), policy, &encoded, None)
                .expect("legacy schema imposes no declared scalar-key limit");
        }
    }

    #[test]
    fn bounded_projection_key_counts_unicode_scalars() {
        let (installed, _, _, _, invocation, _) = projected_create_fixture(1_024);
        let projection = installed
            .application_result_projection
            .expect("projected fixture");
        let CanonicalValueV1::Map(mut fields) = projection.to_value() else {
            panic!("projection is a map");
        };
        fields.push((
            text_value("application_input_key_bound"),
            map_value([
                ("schema", text_value("echo.application-input-key-bound/v1")),
                ("max_unicode_scalars", CanonicalValueV1::Integer(64)),
                ("max_utf8_bytes", CanonicalValueV1::Integer(256)),
            ]),
        ));
        let bounded =
            EchoOperationApplicationResultProjectionV1::from_value(CanonicalValueV1::Map(fields))
                .expect("versioned bounded projection decodes");
        let roundtrip = EchoOperationApplicationResultProjectionV1::from_value(bounded.to_value())
            .expect("bounded projection roundtrips");
        assert_eq!(roundtrip, bounded);
        for (key, accepted) in [
            ("a".repeat(64), true),
            ("a".repeat(65), false),
            ("🦀".repeat(64), true),
            ("🦀".repeat(65), false),
            (String::new(), false),
        ] {
            let mut node = invocation.node.expect("anchored fixture");
            node.local_id = crate::NodeId(Sha256::digest(key.as_bytes()).into());
            let input = encode_canonical_cbor_v1(&map_value([
                ("key", text_value(&key)),
                ("message", text_value("fixture-message")),
            ]))
            .expect("key input encodes");
            let result = bounded.validate_application_input_binding(
                &input,
                node,
                &invocation.replacement_bytes,
                invocation.kind,
            );
            if accepted {
                result.expect("key within both limits is accepted");
            } else {
                assert_eq!(
                    result.expect_err("out-of-bound key refuses").kind(),
                    EchoOperationArtifactErrorKindV1::InvalidStructure
                );
            }
        }
    }

    #[test]
    fn projection_key_bound_rejects_invalid_metadata() {
        for (scalars, bytes) in [
            (0, 256),
            (64, 0),
            (-1, 256),
            (64, -1),
            (65_537, 256),
            (64, 65_537),
        ] {
            let value = map_value([
                ("schema", text_value("echo.application-input-key-bound/v1")),
                ("max_unicode_scalars", CanonicalValueV1::Integer(scalars)),
                ("max_utf8_bytes", CanonicalValueV1::Integer(bytes)),
            ]);
            assert_eq!(
                ApplicationInputKeyBound::from_value(value)
                    .expect_err("invalid limits refuse")
                    .kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure
            );
        }
        for schema in ["", "echo.application-input-key-bound/v2"] {
            let value = map_value([
                ("schema", text_value(schema)),
                ("max_unicode_scalars", CanonicalValueV1::Integer(64)),
                ("max_utf8_bytes", CanonicalValueV1::Integer(256)),
            ]);
            assert_eq!(
                ApplicationInputKeyBound::from_value(value)
                    .expect_err("unknown schema refuses")
                    .kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure
            );
        }
    }

    #[test]
    fn projection_key_byte_ceiling_is_independent_of_scalar_ceiling() {
        let bound = ApplicationInputKeyBound::from_value(map_value([
            ("schema", text_value("echo.application-input-key-bound/v1")),
            ("max_unicode_scalars", CanonicalValueV1::Integer(64)),
            ("max_utf8_bytes", CanonicalValueV1::Integer(4)),
        ]))
        .expect("independent finite limits decode");
        bound.validate("🦀").expect("one scalar in four bytes");
        bound
            .validate("abcd")
            .expect("four ASCII scalars in four bytes");
        for key in ["🦀a", "abcde"] {
            assert_eq!(
                bound
                    .validate(key)
                    .expect_err("byte ceiling refuses under scalar ceiling")
                    .kind(),
                EchoOperationArtifactErrorKindV1::InvalidStructure
            );
        }
    }
    #[test]
    fn bounded_projected_keys_admit_commit_and_recover_or_refuse_before_mutation() {
        for (key, accepted) in [
            ("a".repeat(64), true),
            ("🦀".repeat(64), true),
            ("a".repeat(65), false),
            ("🦀".repeat(65), false),
            (String::new(), false),
        ] {
            let (installed, mut state, basis, policy, invocation, _) =
                projected_create_fixture_with_key(
                    1_024,
                    &key,
                    Some(ApplicationInputKeyBound {
                        max_unicode_scalars: 64,
                        max_utf8_bytes: 256,
                    }),
                );
            let initial_root = state.state_root();
            let initial_tick = state.current_tick();
            assert!(state
                .store(&invocation.node.expect("anchored fixture").warp_id)
                .expect("store exists")
                .node(&invocation.node.expect("anchored fixture").local_id)
                .is_none());
            let invocation_bytes = invocation.to_canonical_bytes().expect("invocation encodes");
            let authority = EchoOperationEvaluationAuthorityV1::new();
            let admitted = admit_invocation_v1(
                Some(&installed),
                policy,
                &invocation_bytes,
                basis,
                &state,
                authority.clone(),
                None,
            );
            if !accepted {
                assert_eq!(
                    admitted
                        .expect_err("out-of-bounds key refuses at admission")
                        .kind(),
                    EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
                );
                assert_eq!(state.state_root(), initial_root);
                assert_eq!(state.current_tick(), initial_tick);
                let store = state
                    .store(&invocation.node.expect("anchored fixture").warp_id)
                    .expect("store exists");
                assert!(store
                    .node(&invocation.node.expect("anchored fixture").local_id)
                    .is_none());
                assert!(store
                    .node_attachment(&invocation.node.expect("anchored fixture").local_id)
                    .is_none());
                continue;
            }
            let EchoOperationPreparationV1::Prepared(prepared) = prepare_operation_v1(
                Some(&installed),
                admitted.expect("boundary key admits"),
                basis,
                &state,
                crate::POLICY_ID_NO_POLICY_V0,
                &authority,
                false,
            ) else {
                panic!("boundary key prepares");
            };
            let expected = encode_canonical_cbor_v1(&map_value([
                ("address", text_value(&key)),
                ("body", text_value("fixture-message")),
            ]))
            .expect("expected result encodes");
            let committed = settlement::commit_prepared_for_test(
                &prepared,
                &mut state,
                GlobalTick::from_raw(1),
            )
            .expect("boundary key commits");
            assert_eq!(state.current_tick().as_u64(), initial_tick.as_u64() + 1);
            let store = state
                .store(&invocation.node.expect("anchored fixture").warp_id)
                .expect("committed store exists");
            assert_eq!(
                store
                    .node(&invocation.node.expect("anchored fixture").local_id)
                    .expect("node created")
                    .ty,
                crate::make_type_id("projected-created-node")
            );
            let Some(AttachmentValue::Atom(atom)) =
                store.node_attachment(&invocation.node.expect("anchored fixture").local_id)
            else {
                panic!("created attachment is an atom");
            };
            assert_eq!(atom.bytes.as_ref(), b"fixture-message");
            assert_eq!(atom.type_id, crate::make_type_id("projected-created-atom"));
            let retained = retain_committed_execution_v1(&committed.evidence)
                .expect("committed evidence retains");
            let recovered =
                recover_committed_execution_receipt_v1(&retained).expect("receipt recovers");
            assert_eq!(
                recovered
                    .committed_application_result()
                    .expect("result survives recovery")
                    .canonical_bytes(),
                expected
            );
            validate_receipt_installation_v1(&recovered, &installed)
                .expect("receipt retains bounded package identity");
            validate_receipt_application_result_v1(&recovered, &installed, &invocation_bytes)
                .expect("recovered result reproduces from original invocation");
        }
    }
    #[test]
    fn bounded_key_admission_rejects_malformed_missing_and_substituted_inputs() {
        let (installed, state, basis, policy, invocation, _) = projected_create_fixture_with_key(
            1_024,
            "fixture-key",
            Some(ApplicationInputKeyBound {
                max_unicode_scalars: 64,
                max_utf8_bytes: 256,
            }),
        );
        let input = |value| Some(encode_canonical_cbor_v1(&value).expect("test input encodes"));
        for bytes in [
            None,
            input(map_value([("message", text_value("fixture-message"))])),
            input(map_value([
                ("key", CanonicalValueV1::Bytes(b"fixture-key".to_vec())),
                ("message", text_value("fixture-message")),
            ])),
            input(map_value([
                ("key", text_value("substituted-key")),
                ("message", text_value("fixture-message")),
            ])),
            input(map_value([
                ("key", text_value("fixture-key")),
                ("message", text_value("substituted-message")),
            ])),
        ] {
            let mut altered = invocation.clone();
            altered.application_input_bytes = bytes;
            let encoded = altered
                .to_canonical_bytes()
                .expect("outer invocation encodes");
            let error = admit_invocation_v1(
                Some(&installed),
                policy,
                &encoded,
                basis,
                &state,
                EchoOperationEvaluationAuthorityV1::new(),
                None,
            )
            .expect_err("malformed or substituted input refuses");
            assert_eq!(
                error.kind(),
                EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
            );
            assert_eq!(state.current_tick(), WorldlineTick::ZERO);
            let store = state
                .store(&invocation.node.expect("anchored fixture").warp_id)
                .expect("store exists");
            assert!(store
                .node(&invocation.node.expect("anchored fixture").local_id)
                .is_none());
            assert!(store
                .node_attachment(&invocation.node.expect("anchored fixture").local_id)
                .is_none());
        }
    }

    #[test]
    fn bounded_key_invalid_utf8_refuses_at_constructor_and_wire_admission() {
        let (installed, state, basis, policy, mut invocation, _) =
            projected_create_fixture_with_key(
                1_024,
                "fixture-key",
                Some(ApplicationInputKeyBound {
                    max_unicode_scalars: 64,
                    max_utf8_bytes: 256,
                }),
            );
        let bytes = invocation
            .to_canonical_bytes()
            .expect("valid invocation encodes");
        let malformed = vec![0xa1, 0x63, b'k', b'e', b'y', 0x61, 0xff];
        invocation.application_input_bytes = Some(malformed.clone());
        assert_eq!(
            invocation
                .to_canonical_bytes()
                .expect_err("safe encoder rejects invalid UTF8")
                .kind(),
            EchoOperationArtifactErrorKindV1::MalformedCanonicalBytes
        );
        let CanonicalValueV1::Map(mut fields) =
            decode_canonical_cbor_v1(&bytes).expect("outer map decodes")
        else {
            panic!("map");
        };
        let (_, input) = fields
            .iter_mut()
            .find(|(key, _)| key == &text_value("application_input_bytes"))
            .expect("input field exists");
        *input = CanonicalValueV1::Bytes(malformed);
        let forged = encode_canonical_cbor_v1(&CanonicalValueV1::Map(fields))
            .expect("outer CBOR remains canonical");
        let error = admit_invocation_v1(
            Some(&installed),
            policy,
            &forged,
            basis,
            &state,
            EchoOperationEvaluationAuthorityV1::new(),
            None,
        )
        .expect_err("wire decoder rejects invalid UTF8");
        assert_eq!(
            error.kind(),
            EchoOperationInvocationAdmissionErrorKind::MalformedInvocation
        );
        assert_eq!(state.current_tick(), WorldlineTick::ZERO);
        let store = state
            .store(&invocation.node.expect("anchored fixture").warp_id)
            .expect("store exists");
        assert!(store
            .node(&invocation.node.expect("anchored fixture").local_id)
            .is_none());
        assert!(store
            .node_attachment(&invocation.node.expect("anchored fixture").local_id)
            .is_none());
    }

    #[test]
    /// Corroboration must see every slot a tick wrote. Runtime-ingress
    /// materialization writes the event node, its intent attachment and its
    /// kind edge outside any rule footprint, so the patch's `out_slots` omits
    /// them while its ops record them.
    fn interval_written_slots_include_writes_outside_declared_footprints() {
        let worldline_id = crate::WorldlineId::from_bytes([0x5c; 32]);
        let mut runtime = crate::WorldlineRuntime::new();
        runtime
            .register_worldline(worldline_id, crate::WorldlineState::empty())
            .expect("the worldline registers");
        runtime
            .register_writer_head(crate::WriterHead::with_routing(
                crate::WriterHeadKey {
                    worldline_id,
                    head_id: crate::make_head_id("written-slots-writer"),
                },
                crate::PlaybackMode::Play,
                crate::InboxPolicy::AcceptAll,
                None,
                true,
            ))
            .expect("the writer registers");
        let envelope = crate::IngressEnvelope::local_intent(
            crate::IngressTarget::DefaultWriter { worldline_id },
            crate::make_intent_kind("test/written-slots"),
            b"materialized".to_vec(),
        );
        runtime
            .ingest(envelope.clone())
            .expect("the intent is accepted");
        let mut provenance = crate::provenance_store::ProvenanceService::new();
        for (id, frontier) in runtime.worldlines().iter() {
            provenance
                .register_worldline(*id, frontier.state())
                .expect("provenance registers the worldline");
        }
        let mut engine_store = crate::GraphStore::default();
        let engine_root = crate::make_node_id("root");
        engine_store.insert_node(
            engine_root,
            crate::NodeRecord {
                ty: crate::make_type_id("world"),
            },
        );
        let mut engine = crate::EngineBuilder::new(engine_store, engine_root)
            .scheduler(crate::SchedulerKind::Radix)
            .workers(1)
            .build();
        crate::SchedulerCoordinator::super_tick(&mut runtime, &mut provenance, &mut engine)
            .expect("the tick commits");

        let state = runtime
            .worldlines()
            .get(&worldline_id)
            .expect("the worldline exists")
            .state();
        let event = NodeKey {
            warp_id: state.root().warp_id,
            local_id: crate::NodeId(envelope.ingress_id()),
        };
        assert!(
            state
                .store(&event.warp_id)
                .and_then(|store| store.node(&event.local_id))
                .is_some(),
            "the tick materialized the event node"
        );
        let written = echo_operation_written_slots_v1(
            &provenance,
            worldline_id,
            WorldlineTick::ZERO,
            WorldlineTick::from_raw(1),
        )
        .expect("the tick retains its patch");
        assert!(written.contains(&crate::tick_patch::SlotId::Node(event)));
        assert!(written.contains(&crate::tick_patch::SlotId::Attachment(
            AttachmentKey::node_alpha(event)
        )));
    }
}
