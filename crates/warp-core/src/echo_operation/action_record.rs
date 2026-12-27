// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The terminal outcome record `EOACT004` and the attempt record
//! `ActionAttemptRecorded` (`EATT0001`) of ruling C016 (N1 and N2), for
//! flyingrobots/echo#1065.
//!
//! `EOACT004` replaces `EOACT003` in place: no reader of `EOACT003` remains.
//! An outer record carries one arm and, for tags 1 to 9, a coordinate; inside
//! an attempt record an arm is embedded with neither magic nor coordinate.
//! Byte order is little-endian; `H32` is a 32-byte hash; a string is a `u64`
//! length then UTF-8 bytes.
//!
//! The reader enforces every predicate that holds among a record's own
//! fields (C016 N4 rule 6, Table 70: V1, V9, V11, V12, V15, V16, V18, V19,
//! V20 and the abort-legality rule V21 over one attempt record's members).
//! Predicates that need retained data are checked at recovery.

use super::reader_predicate::{enforced, ReaderPredicateV1 as Pred};
use super::*;
use crate::causal_wal::{recover_contract_evidence_v1, retain_contract_evidence_v1};
use crate::{InstalledInvocationEvidence, WorldlineTick};
use admitted_evaluator::OutcomeClass as Class;

mod effect_arm;
pub(crate) use effect_arm::push_effect_arm;
use effect_arm::{ABORTED_EFFECT_TAG, EFFECT_TAG};

/// The outer terminal outcome record (C016 N2 rule 2).
pub(crate) const OUTCOME_MAGIC: &[u8; 8] = b"EOACT004";
/// The attempt record (C016 N1 rule 2, Table 65).
pub(crate) const ATTEMPT_MAGIC: &[u8; 8] = b"EATT0001";
/// The member-binding digest's domain (C016 N1 rule 3).
const ATTEMPT_MEMBERS_DOMAIN: &[u8] = b"echo:action-attempt-members:v1\0";
/// The input digest's domain (C016 Table 69, tag 8).
const OPERATION_INPUT_DOMAIN: &[u8] = b"echo:operation-input:v1\0";
/// The aperture digest's domain (C016 N8).
const APERTURE_DOMAIN: &[u8] = b"echo:bounded-read-aperture:v1\0";
/// The longest detail and diagnostic string a record carries (C016 N2 rule 7).
const DETAIL_LIMIT: usize = 1024;

/// Tag 0 inside an attempt record: a member with no arm, and its cause
/// (C016 Table 65).
pub(crate) const NO_ARM: u8 = 0;
/// A void attempt from an evaluator limit.
pub(crate) const NO_ARM_VOID_LIMIT: u8 = 1;
/// A void attempt from a transient infrastructure condition.
#[allow(
    dead_code,
    reason = "named for the grammar; the reader accepts it by range"
)]
pub(crate) const NO_ARM_VOID_INFRASTRUCTURE: u8 = 2;
/// An aperture stop under an abort.
pub(crate) const NO_ARM_APERTURE_STOP_ABORTED: u8 = 3;
/// A key deferral: an effect deferred under D3 (V20 as amended by #1258).
pub(crate) const NO_ARM_KEY_DEFERRAL: u8 = 4;

// ---------------------------------------------------------------------------
// Public outcome types
// ---------------------------------------------------------------------------

/// The coordinate of a settlement unit that made no application commit
/// (C016 N2 rule 3, `2` Attempt): the writer head, the parent the unit was
/// decided against, the host's attempt sequence and the member's index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationActionAttemptCoordinateV1 {
    pub(crate) writer_head: WriterHeadKey,
    pub(crate) parent_commit_id: Hash,
    pub(crate) parent_frontier_tick: WorldlineTick,
    pub(crate) attempt_sequence: u64,
    pub(crate) member_index: u32,
}

impl EchoOperationActionAttemptCoordinateV1 {
    /// Returns the writer head whose unit made no commit.
    #[must_use]
    pub const fn writer_head(self) -> WriterHeadKey {
        self.writer_head
    }

    /// Returns the parent commit the unit was decided against; it is
    /// unchanged by the unit.
    #[must_use]
    pub const fn parent_commit_id(self) -> Hash {
        self.parent_commit_id
    }

    /// Returns the parent's frontier tick; the unit leaves it unchanged.
    #[must_use]
    pub const fn parent_frontier_tick(self) -> WorldlineTick {
        self.parent_frontier_tick
    }

    /// Returns the host's attempt sequence of the unit (C016 N1 rule 5).
    #[must_use]
    pub const fn attempt_sequence(self) -> u64 {
        self.attempt_sequence
    }

    /// Returns the member's position in canonical ingress order.
    #[must_use]
    pub const fn member_index(self) -> u32 {
        self.member_index
    }
}

/// Where a terminal Action outcome was decided (C016 N2 rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationActionCoordinateV1 {
    /// A Tick that committed.
    Commit(EchoOperationActionDecisionCoordinateV1),
    /// A settlement unit that made no application commit.
    Attempt(EchoOperationActionAttemptCoordinateV1),
}

/// One uncovered read of a bounded read's coverage evidence (C014 K4;
/// C016 N2 rule 4, CE): the address read and the type requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationCoverageEntryV1 {
    pub(crate) address: NodeKey,
    pub(crate) requested_type: TypeId,
}

impl EchoOperationCoverageEntryV1 {
    /// Returns the node the uncovered read addressed.
    #[must_use]
    pub const fn address(self) -> NodeKey {
        self.address
    }

    /// Returns the atom type the read requested.
    #[must_use]
    pub const fn requested_type(self) -> TypeId {
        self.requested_type
    }
}

/// A bounded read's terminal result other than a commit (C016 Table 66,
/// tags 5 to 8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoOperationBoundedReadArmV1 {
    /// Tag 5: the invocation's basis was not the deciding parent; refused
    /// before evaluation.
    RefusedStale {
        /// The refused invocation.
        invocation_id: EchoOperationInvocationIdV1,
        /// The basis the invocation claimed.
        evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
    },
    /// Tag 6: a complete failed Ambyte observation.
    Failed {
        /// The evaluated invocation.
        invocation_id: EchoOperationInvocationIdV1,
        /// The canonical Ambyte observation bytes (flyingrobots/echo#1054).
        observation: Vec<u8>,
        /// The recorded reads the admitted aperture does not cover.
        coverage: Vec<EchoOperationCoverageEntryV1>,
    },
    /// Tag 7: a successful observation with an uncovered dependency (C014
    /// K1).
    RefusedOutsideKeys {
        /// The evaluated invocation.
        invocation_id: EchoOperationInvocationIdV1,
        /// The canonical Ambyte observation bytes.
        observation: Vec<u8>,
        /// The uncovered reads; at least one.
        coverage: Vec<EchoOperationCoverageEntryV1>,
    },
    /// Tag 8: a read of a node outside the admitted aperture, stopped before
    /// the read.
    ReadOutsideAperture {
        /// The stopped invocation.
        invocation_id: EchoOperationInvocationIdV1,
        /// The basis it was evaluated on.
        evaluation_basis_id: EchoOperationEvaluationBasisIdV1,
        /// BLAKE3 over `echo:operation-input:v1\0`, the input length and the
        /// canonical application input bytes.
        input_digest: Hash,
        /// The admitted aperture's digest (C016 N8).
        aperture_digest: Hash,
        /// The address the read was about to take.
        address: NodeKey,
    },
}

impl EchoOperationBoundedReadArmV1 {
    /// Returns the invocation the arm concerns.
    #[must_use]
    pub const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        match self {
            Self::RefusedStale { invocation_id, .. }
            | Self::Failed { invocation_id, .. }
            | Self::RefusedOutsideKeys { invocation_id, .. }
            | Self::ReadOutsideAperture { invocation_id, .. } => *invocation_id,
        }
    }

    /// Returns the canonical Ambyte observation bytes of an evaluated arm.
    #[must_use]
    pub fn observation_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Failed { observation, .. } | Self::RefusedOutsideKeys { observation, .. } => {
                Some(observation)
            }
            Self::RefusedStale { .. } | Self::ReadOutsideAperture { .. } => None,
        }
    }

    const fn tag(&self) -> u8 {
        match self {
            Self::RefusedStale { .. } => 5,
            Self::Failed { .. } => 6,
            Self::RefusedOutsideKeys { .. } => 7,
            Self::ReadOutsideAperture { .. } => 8,
        }
    }
}

/// A bounded read's terminal non-committing outcome with its coordinate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationBoundedReadResultV1 {
    pub(crate) arm: EchoOperationBoundedReadArmV1,
    pub(crate) coordinate: Option<EchoOperationActionCoordinateV1>,
}

impl EchoOperationBoundedReadResultV1 {
    /// Returns the arm.
    #[must_use]
    pub const fn arm(&self) -> &EchoOperationBoundedReadArmV1 {
        &self.arm
    }

    /// Returns where the outcome was decided, once it is terminal.
    #[must_use]
    pub const fn coordinate(&self) -> Option<EchoOperationActionCoordinateV1> {
        self.coordinate
    }
}

/// The capability a `CapabilityNotGranted` violation names (C016 N2 rule 6,
/// class 1), in the oracle's declaration order. A bounded read can need only
/// `ReadAtoms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationViolationCapabilityV1 {
    /// Code 1, the oracle's `Capability::ReadSlots`.
    ReadSlots,
    /// Code 2, the oracle's `Capability::WriteSlots`.
    WriteSlots,
    /// Code 3, the oracle's `Capability::ReadAtoms`.
    ReadAtoms,
}

impl EchoOperationViolationCapabilityV1 {
    const fn code(self) -> u8 {
        match self {
            Self::ReadSlots => 1,
            Self::WriteSlots => 2,
            Self::ReadAtoms => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::ReadSlots),
            2 => Some(Self::WriteSlots),
            3 => Some(Self::ReadAtoms),
            _ => None,
        }
    }
}

/// A violation: what replaces a candidate's observation when it violates,
/// and aborts its unit (O10; ruling C016 N2 rule 6, tag 9, Table 68). Codes
/// in comments are the record's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoOperationViolationV1 {
    /// Class 1: the plan needs a capability the admitted grant lacks.
    CapabilityNotGranted {
        /// The first missing capability.
        capability: EchoOperationViolationCapabilityV1,
    },
    /// Class 2: the atom port delivered more than the read's maximum. The
    /// site and maximum are the oracle's fields; the rest is Echo's host
    /// evidence.
    AdapterExceededBound {
        /// The Ambyte plan site of the read.
        site: u64,
        /// The read's maximum `M`.
        maximum: u64,
        /// The address the read took.
        address: NodeKey,
        /// The byte length the port delivered.
        delivered: u64,
        /// BLAKE3 over `echo:adapter-breach:v1\0`, the delivered length and
        /// the delivered bytes.
        breach_hash: Hash,
    },
    /// Class 3: a program error the evaluator classes as a violation; the
    /// `EvaluationError` code of rule 6, with its text for codes 7 to 9.
    Program {
        /// The code, 1 to 9.
        error: u8,
        /// The text of codes 7 to 9, at most 1024 bytes.
        detail: Option<String>,
    },
    /// Class 4: a fixed operation's invariant cause, with its fixed
    /// evidence.
    FixedInvariant(Box<EchoOperationObstructionV1>),
    /// Class 5 code 1 (F5): the completed charge exceeds the admitted bound
    /// `U`.
    ChargeExceedsBound {
        /// The completed charge.
        charge: u64,
        /// The admitted bound `U`.
        bound: u64,
    },
    /// Class 5 code 2: the semantic charge overflows `u64`.
    ChargeOverflow,
    /// Class 6 code 1: the basis given to the evaluator is not the
    /// invocation's; a host fault.
    BasisMismatch,
    /// Class 6 code 2: a primitive the tariff does not price, in the
    /// oracle's order, with the integer type of `Arith`.
    Unpriced {
        /// The primitive, 1 to 12.
        primitive: u8,
        /// For `Arith` (2) the integer type, 1 or 2; otherwise 0.
        integer_type: u8,
    },
    /// Class 6 code 3: a malformed plan.
    MalformedPlan(String),
}

impl EchoOperationViolationV1 {
    /// Returns the semantic charge this violation reports: the completed
    /// charge for `ChargeExceedsBound` (F5), and 0 for every other violation
    /// (specification TA-Viol). It is computed from the recorded violation;
    /// the record carries no separate charge field, so the persisted
    /// encoding (C016 tag 9) is unchanged.
    #[must_use]
    pub const fn charge(&self) -> u64 {
        match self {
            Self::ChargeExceedsBound { charge, .. } => *charge,
            Self::CapabilityNotGranted { .. }
            | Self::AdapterExceededBound { .. }
            | Self::Program { .. }
            | Self::FixedInvariant(_)
            | Self::ChargeOverflow
            | Self::BasisMismatch
            | Self::Unpriced { .. }
            | Self::MalformedPlan(_) => 0,
        }
    }
}

/// A violator's terminal outcome, `RefusedViolation` (tag 9): its
/// invocation, its violation and the Attempt coordinate of its aborted unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationViolationResultV1 {
    pub(crate) invocation_id: EchoOperationInvocationIdV1,
    pub(crate) violation: EchoOperationViolationV1,
    pub(crate) coordinate: EchoOperationActionAttemptCoordinateV1,
}

impl EchoOperationViolationResultV1 {
    /// Returns the violating invocation.
    #[must_use]
    pub const fn invocation_id(&self) -> EchoOperationInvocationIdV1 {
        self.invocation_id
    }

    /// Returns the violation.
    #[must_use]
    pub const fn violation(&self) -> &EchoOperationViolationV1 {
        &self.violation
    }

    /// Returns the aborted unit's coordinate.
    #[must_use]
    pub const fn coordinate(&self) -> EchoOperationActionAttemptCoordinateV1 {
        self.coordinate
    }
}

/// A violator as preparation reports it: its violation, and the obstruction
/// a fixed-only unit still settles it as under a Commit coordinate (C016
/// N2 rule 5a; C007 owner item 2), whose evidence binds the invocation.
#[derive(Clone, Debug)]
pub struct EchoOperationViolatorV1 {
    pub(crate) obstruction: EchoOperationObstructionV1,
    pub(crate) violation: EchoOperationViolationV1,
}

impl EchoOperationViolatorV1 {
    /// Returns the violation.
    #[must_use]
    pub const fn violation(&self) -> &EchoOperationViolationV1 {
        &self.violation
    }
}

/// The breach hash of an over-delivery (C016 N2 rule 6, class 2).
pub(crate) fn adapter_breach_hash(delivered: &[u8]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(b"echo:adapter-breach:v1\0");
    hasher.update(&(delivered.len() as u64).to_le_bytes());
    hasher.update(delivered);
    hasher.finalize().into()
}

// ---------------------------------------------------------------------------
// Rule 5a: one encoding per fixed result
// ---------------------------------------------------------------------------

/// The cause bytes of a fixed obstruction (C016 N2 rule 5a, "Cause byte"):
/// for codes 1, 10 and 13 the `FixedOperationCause` ordinal (0 for a
/// preparation refusal with no evaluator cause), and for `Projection` its
/// `ProjectionCause` ordinal. Both are 0 for every other code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObstructionCauseV1 {
    pub(crate) cause: u8,
    pub(crate) projection: u8,
}

impl ObstructionCauseV1 {
    /// A preparation refusal with no evaluator cause.
    pub(crate) const NONE: Self = Self {
        cause: 0,
        projection: 0,
    };

    /// The cause bytes of `cause` under its obstruction code.
    pub(crate) const fn of(cause: admitted_evaluator::FixedOperationCause) -> Self {
        use admitted_evaluator::{FixedOperationCause as C, ProjectionCause as P};
        let code = obstruction_kind_code(cause.kind());
        if !matches!(code, 1 | 10 | 13) {
            return Self::NONE;
        }
        let ordinal = match cause {
            C::ProgramInvocationKindMismatch => 1,
            C::MissingAnchor => 2,
            C::ReplacementTooLarge => 3,
            C::ObservationChanged => 4,
            C::ObservationUnavailable => 5,
            C::BudgetExhausted => 6,
            C::InvocationWarpMissing => 7,
            C::ObservedWarpMissing => 8,
            C::AncestorWarpMissing => 9,
            C::MalformedDescent => 10,
            C::FootprintMismatch => 11,
            C::NodeMissing => 12,
            C::NodeTypeMismatch => 13,
            C::AttachmentMissing => 14,
            C::AttachmentNotAtom => 15,
            C::AttachmentTypeMismatch => 16,
            C::PreconditionMismatch => 17,
            C::Projection(_) => 18,
        };
        let projection = match cause {
            C::Projection(projection) => match projection {
                P::InputNotCanonical => 1,
                P::BoundUnrepresentable => 2,
                P::OutputRefused => 3,
                P::ExpressionFailed => 4,
                P::ResultNotCanonical => 5,
                P::LengthUnrepresentable => 6,
                P::ResultExceedsBound => 7,
                P::ResultInvalid => 8,
            },
            _ => 0,
        };
        Self {
            cause: ordinal,
            projection,
        }
    }
}

/// The C007 class of a fixed result's cause, by its code and cause bytes
/// (C016 N2 rule 5a). `None` for a pairing no writer emits.
pub(crate) const fn fixed_cause_class(
    code: u8,
    cause: ObstructionCauseV1,
) -> Option<admitted_evaluator::OutcomeClass> {
    match (code, cause.cause, cause.projection) {
        // Language class: tag 4.
        (4..=9 | 11, 0, 0) | (10, 7, 0) | (13, 18, 3) => Some(Class::Language),
        // Host refusals: tag 2.
        (1 | 2 | 3 | 14 | 15, 0, 0) | (10, 8, 0) => Some(Class::Host),
        // Invariant causes.
        (1, 1 | 2, 0) | (10, 9..=11, 0) | (12, 0, 0) | (13, 18, 1 | 2 | 4..=8) => {
            Some(Class::Invariant)
        }
        _ => None,
    }
}

/// The tag a fixed terminal result is recorded under: 2 for a host refusal,
/// 4 for a language-class result (C016 N2 rule 5a). Test support.
#[cfg(any(test, feature = "host_test"))]
pub(crate) fn fixed_terminal_tag(obstruction: &EchoOperationObstructionV1) -> u8 {
    let code = obstruction_kind_code(obstruction.kind);
    match fixed_cause_class(code, obstruction.cause) {
        Some(Class::Host) => 2,
        _ => 4,
    }
}

fn push_fixed_cause(out: &mut Vec<u8>, code: u8, cause: ObstructionCauseV1) {
    out.push(code);
    if matches!(code, 1 | 10 | 13) {
        out.push(cause.cause);
        if code == 13 {
            out.push(cause.projection);
        }
    }
}

fn read_fixed_cause(reader: &mut Reader<'_>) -> Result<(u8, ObstructionCauseV1), RecordError> {
    let code = reader.u8()?;
    let mut cause = ObstructionCauseV1::NONE;
    if matches!(code, 1 | 10 | 13) {
        cause.cause = reader.u8()?;
        if code == 13 {
            if cause.cause != 18 {
                return Err(RecordError("code 13 carries the Projection cause"));
            }
            cause.projection = reader.u8()?;
        }
    }
    Ok((code, cause))
}

// ---------------------------------------------------------------------------
// The reader
// ---------------------------------------------------------------------------

/// A record that does not follow C016's grammar or one of its intra-record
/// predicates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordError(pub(crate) &'static str);

impl From<RecordError> for EchoOperationArtifactErrorV1 {
    fn from(error: RecordError) -> Self {
        invalid_structure(error.0)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], RecordError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(RecordError("record length overflows"))?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(RecordError("record is truncated"))?;
        self.offset = end;
        Ok(value)
    }

    fn u8(&mut self) -> Result<u8, RecordError> {
        Ok(self.take(1)?[0])
    }

    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "tag 10 is written by flyingrobots/echo#1073")
    )]
    fn u16(&mut self) -> Result<u16, RecordError> {
        let raw: [u8; 2] = self
            .take(2)?
            .try_into()
            .map_err(|_| RecordError("record is truncated"))?;
        Ok(u16::from_le_bytes(raw))
    }

    fn u32(&mut self) -> Result<u32, RecordError> {
        let raw: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| RecordError("record is truncated"))?;
        Ok(u32::from_le_bytes(raw))
    }

    fn u64(&mut self) -> Result<u64, RecordError> {
        let raw: [u8; 8] = self
            .take(8)?
            .try_into()
            .map_err(|_| RecordError("record is truncated"))?;
        Ok(u64::from_le_bytes(raw))
    }

    fn h32(&mut self) -> Result<Hash, RecordError> {
        self.take(32)?
            .try_into()
            .map_err(|_| RecordError("record is truncated"))
    }

    fn node_key(&mut self) -> Result<NodeKey, RecordError> {
        Ok(NodeKey {
            warp_id: crate::WarpId(self.h32()?),
            local_id: crate::NodeId(self.h32()?),
        })
    }

    /// A `u64`-length byte string whose length the remaining input bounds.
    fn bytes_u64(&mut self) -> Result<&'a [u8], RecordError> {
        let len = usize::try_from(self.u64()?)
            .map_err(|_| RecordError("record length is not representable"))?;
        self.take(len)
    }

    /// A string of at most 1024 bytes (C016 N2 rules 6 and 7).
    fn bounded_string_u64(&mut self) -> Result<String, RecordError> {
        let bytes = self.bytes_u64()?;
        if bytes.len() > DETAIL_LIMIT {
            return Err(RecordError("a diagnostic exceeds 1024 bytes"));
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| RecordError("a diagnostic is not UTF-8"))
    }

    fn end(&self) -> Result<(), RecordError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(RecordError("record has trailing bytes"))
        }
    }

    fn contract(&mut self) -> Result<Option<InstalledInvocationEvidence>, RecordError> {
        let mut offset = self.offset;
        let contract = recover_contract_evidence_v1(self.bytes, &mut offset)
            .map_err(|_| RecordError("contract evidence is malformed"))?;
        self.offset = offset;
        Ok(contract)
    }
}

// ---------------------------------------------------------------------------
// Shared blocks
// ---------------------------------------------------------------------------

/// FE, the fixed evidence block (216 bytes; C016 N2 rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FixedEvidenceV1 {
    pub(crate) package_id: Hash,
    pub(crate) installed_operation_id: Hash,
    pub(crate) admission_policy_id: Hash,
    pub(crate) maximum_budget: EchoOperationBudgetV1,
    pub(crate) admission_id: Hash,
    pub(crate) invocation_id: Hash,
    pub(crate) evaluation_basis_id: Hash,
}

impl FixedEvidenceV1 {
    pub(crate) fn of(obstruction: &EchoOperationObstructionV1) -> Self {
        Self {
            package_id: obstruction.package_id.as_hash(),
            installed_operation_id: obstruction.installed_operation_id.as_hash(),
            admission_policy_id: obstruction.invocation_admission.policy_id,
            maximum_budget: obstruction.invocation_admission.maximum_budget,
            admission_id: obstruction.invocation_admission.admission_id.as_hash(),
            invocation_id: obstruction.invocation_id.as_hash(),
            evaluation_basis_id: obstruction.evaluation_basis_id.as_hash(),
        }
    }

    fn push(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.package_id);
        out.extend_from_slice(&self.installed_operation_id);
        out.extend_from_slice(&self.admission_policy_id);
        out.extend_from_slice(&self.maximum_budget.steps.to_le_bytes());
        out.extend_from_slice(&self.maximum_budget.read_bytes.to_le_bytes());
        out.extend_from_slice(&self.maximum_budget.write_bytes.to_le_bytes());
        out.extend_from_slice(&self.admission_id);
        out.extend_from_slice(&self.invocation_id);
        out.extend_from_slice(&self.evaluation_basis_id);
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self, RecordError> {
        Ok(Self {
            package_id: reader.h32()?,
            installed_operation_id: reader.h32()?,
            admission_policy_id: reader.h32()?,
            maximum_budget: EchoOperationBudgetV1 {
                steps: reader.u64()?,
                read_bytes: reader.u64()?,
                write_bytes: reader.u64()?,
            },
            admission_id: reader.h32()?,
            invocation_id: reader.h32()?,
            evaluation_basis_id: reader.h32()?,
        })
    }

    pub(crate) fn into_obstruction(
        self,
        kind: EchoOperationObstructionKindV1,
        cause: ObstructionCauseV1,
        coordinate: Option<EchoOperationActionCoordinateV1>,
    ) -> EchoOperationObstructionV1 {
        EchoOperationObstructionV1 {
            kind,
            cause,
            package_id: EchoOperationPackageIdV1(self.package_id),
            installed_operation_id: InstalledEchoOperationIdV1(self.installed_operation_id),
            invocation_admission: Box::new(EchoOperationObstructionAdmissionEvidenceV1 {
                policy_id: self.admission_policy_id,
                maximum_budget: self.maximum_budget,
                admission_id: EchoOperationInvocationAdmissionIdV1(self.admission_id),
            }),
            invocation_id: EchoOperationInvocationIdV1(self.invocation_id),
            evaluation_basis_id: EchoOperationEvaluationBasisIdV1(self.evaluation_basis_id),
            decision_coordinate: coordinate.map(Box::new),
        }
    }
}

fn push_observation(out: &mut Vec<u8>, observation: &[u8]) {
    out.extend_from_slice(&(observation.len() as u64).to_le_bytes());
    out.extend_from_slice(observation);
}

fn push_coverage(
    out: &mut Vec<u8>,
    coverage: &[EchoOperationCoverageEntryV1],
) -> Result<(), RecordError> {
    let count =
        u32::try_from(coverage.len()).map_err(|_| RecordError("coverage count exceeds u32"))?;
    out.extend_from_slice(&count.to_le_bytes());
    for entry in coverage {
        out.extend_from_slice(&entry.address.warp_id.0);
        out.extend_from_slice(&entry.address.local_id.0);
        out.extend_from_slice(&entry.requested_type.0);
    }
    Ok(())
}

fn read_coverage(
    reader: &mut Reader<'_>,
) -> Result<Vec<EchoOperationCoverageEntryV1>, RecordError> {
    let count = reader.u32()?;
    // Each entry is 96 bytes; the input bounds the allocation.
    let remaining = reader.bytes.len().saturating_sub(reader.offset) / 96;
    if usize::try_from(count).map_or(true, |count| count > remaining) {
        return Err(RecordError("coverage evidence is truncated"));
    }
    (0..count)
        .map(|_| {
            Ok(EchoOperationCoverageEntryV1 {
                address: reader.node_key()?,
                requested_type: TypeId(reader.h32()?),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Arms
// ---------------------------------------------------------------------------

/// Where an arm is being read or written: outer record with a Commit or
/// Attempt coordinate, or embedded in an attempt record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    Commit,
    Attempt,
    Embedded,
}

/// A terminal arm as read from an attempt record (tags 2 to 9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalArmV1 {
    /// Tags 2 and 4.
    Fixed(EchoOperationObstructionV1),
    /// Tags 5 to 8.
    BoundedRead(EchoOperationBoundedReadArmV1),
    /// Tag 9: a violator under an abort.
    Violation {
        invocation_id: Hash,
        violation: EchoOperationViolationV1,
    },
    /// Tag 11: an effect's terminal arm (#1258), with no coordinate.
    Effect(Box<EchoOperationEffectResultV1>),
}

/// A pending arm (tags 128 and 129), read from an abort record only.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::enum_variant_names,
    reason = "each is C016's name for an arm under an abort"
)]
pub(crate) enum PendingArmV1 {
    /// Tag 128: an evaluated Ambyte observation held pending by an abort.
    AbortedAmbyte {
        invocation_id: Hash,
        observation: Vec<u8>,
        coverage: Vec<EchoOperationCoverageEntryV1>,
    },
    /// Tag 129 sub-tag 1: a fixed preparation that would have committed.
    AbortedWouldCommit {
        preparation_id: Hash,
        private_evaluation_id: Hash,
        prepared_result_id: Hash,
        prepared_patch_digest: Hash,
        evidence: FixedEvidenceV1,
    },
    /// Tag 129 sub-tag 2: a fixed language-class result held pending.
    AbortedFixedLanguage {
        code: u8,
        cause: ObstructionCauseV1,
        evidence: FixedEvidenceV1,
    },
    /// Tag 130: an evaluated effect held pending by an abort, with its
    /// completed evaluation's output (ruling C021 rules 7 and 8).
    AbortedEffect {
        invocation_id: Hash,
        admission: super::effect_outcome::EchoOperationEffectAdmissionV1,
        output: Vec<u8>,
    },
}

/// The class 4 cause byte of a fixed invariant obstruction (C016 N2 rule 6,
/// class 4): 1 `ProgramInvocationKindMismatch`, 2 `MissingAnchor`, 3
/// `AncestorWarpMissing`, 4 `MalformedDescent`, 5 `FootprintMismatch`, 6
/// `Projection` (then its projection cause), 7
/// `EvaluationAuthorityMismatch`. `None` for a cause that is not invariant.
const fn invariant_cause_byte(code: u8, cause: ObstructionCauseV1) -> Option<u8> {
    match (code, cause.cause, cause.projection) {
        (1, 1, 0) => Some(1),
        (1, 2, 0) => Some(2),
        (10, 9, 0) => Some(3),
        (10, 10, 0) => Some(4),
        (10, 11, 0) => Some(5),
        (13, 18, 1 | 2 | 4..=8) => Some(6),
        (12, 0, 0) => Some(7),
        _ => None,
    }
}

/// The obstruction code and cause bytes of a class 4 cause byte: the
/// inverse of [`invariant_cause_byte`].
const fn invariant_cause_of_byte(byte: u8, projection: u8) -> Option<(u8, ObstructionCauseV1)> {
    let (code, cause) = match byte {
        1 => (1, 1),
        2 => (1, 2),
        3 => (10, 9),
        4 => (10, 10),
        5 => (10, 11),
        6 => (13, 18),
        7 => (12, 0),
        _ => return None,
    };
    let cause = ObstructionCauseV1 {
        cause,
        projection: if byte == 6 { projection } else { 0 },
    };
    match invariant_cause_byte(code, cause) {
        Some(_) => Some((code, cause)),
        None => None,
    }
}

fn push_string_u64(out: &mut Vec<u8>, text: &str) {
    let text = truncated_detail(text);
    out.extend_from_slice(&(text.len() as u64).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// Writes a violation's detail (C016 N2 rule 6).
fn push_violation(
    out: &mut Vec<u8>,
    violation: &EchoOperationViolationV1,
) -> Result<(), RecordError> {
    match violation {
        EchoOperationViolationV1::CapabilityNotGranted { capability } => {
            out.extend_from_slice(&[1, capability.code()]);
        }
        EchoOperationViolationV1::AdapterExceededBound {
            site,
            maximum,
            address,
            delivered,
            breach_hash,
        } => {
            out.push(2);
            out.extend_from_slice(&site.to_le_bytes());
            out.extend_from_slice(&maximum.to_le_bytes());
            out.extend_from_slice(&address.warp_id.0);
            out.extend_from_slice(&address.local_id.0);
            out.extend_from_slice(&delivered.to_le_bytes());
            out.extend_from_slice(breach_hash);
        }
        EchoOperationViolationV1::Program { error, detail } => {
            out.extend_from_slice(&[3, *error]);
            match (error, detail) {
                (1..=6, None) => {}
                (7..=9, Some(detail)) => push_string_u64(out, detail),
                _ => return Err(RecordError("a program violation's code and text disagree")),
            }
        }
        EchoOperationViolationV1::FixedInvariant(obstruction) => {
            let code = obstruction_kind_code(obstruction.kind);
            let byte = invariant_cause_byte(code, obstruction.cause)
                .ok_or(RecordError("a fixed invariant violation has no cause byte"))?;
            out.extend_from_slice(&[4, byte]);
            if byte == 6 {
                out.push(obstruction.cause.projection);
            }
            FixedEvidenceV1::of(obstruction).push(out);
        }
        EchoOperationViolationV1::ChargeExceedsBound { charge, bound } => {
            out.extend_from_slice(&[5, 1]);
            out.extend_from_slice(&charge.to_le_bytes());
            out.extend_from_slice(&bound.to_le_bytes());
        }
        EchoOperationViolationV1::ChargeOverflow => out.extend_from_slice(&[5, 2]),
        EchoOperationViolationV1::BasisMismatch => out.extend_from_slice(&[6, 1]),
        EchoOperationViolationV1::Unpriced {
            primitive,
            integer_type,
        } => {
            out.extend_from_slice(&[6, 2, *primitive]);
            if *primitive == 2 {
                out.push(*integer_type);
            }
        }
        EchoOperationViolationV1::MalformedPlan(text) => {
            out.extend_from_slice(&[6, 3]);
            push_string_u64(out, text);
        }
    }
    Ok(())
}

fn read_violation(reader: &mut Reader<'_>) -> Result<EchoOperationViolationV1, RecordError> {
    let class = reader.u8()?;
    Ok(match class {
        1 => EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::from_code(reader.u8()?)
                .ok_or(RecordError("unknown capability"))?,
        },
        2 => {
            let site = reader.u64()?;
            let maximum = reader.u64()?;
            let address = reader.node_key()?;
            let delivered = reader.u64()?;
            let breach_hash = reader.h32()?;
            // V9: the breach is raised only when the delivery exceeds the
            // declared maximum.
            if delivered <= maximum && enforced(Pred::V9) {
                return Err(RecordError(
                    "V9: an adapter breach delivers more than its maximum",
                ));
            }
            EchoOperationViolationV1::AdapterExceededBound {
                site,
                maximum,
                address,
                delivered,
                breach_hash,
            }
        }
        3 => {
            let error = reader.u8()?;
            let detail = match error {
                1..=6 => None,
                7..=9 => Some(reader.bounded_string_u64()?),
                _ => return Err(RecordError("unknown program error")),
            };
            EchoOperationViolationV1::Program { error, detail }
        }
        4 => {
            let byte = reader.u8()?;
            let projection = if byte == 6 { reader.u8()? } else { 0 };
            // V11: an invariant cause, and never the language-class P3.
            let (code, cause) = match invariant_cause_of_byte(byte, projection) {
                Some(found) => found,
                // V11: the language-class `Projection` sub-code 3 is not an
                // invariant cause. With V11 switched off (a mutation test
                // only), it is read as given.
                None if byte == 6 && projection == 3 => {
                    if enforced(Pred::V11) {
                        return Err(RecordError("V11: tag 9 class 4 carries an invariant cause"));
                    }
                    (
                        13,
                        ObstructionCauseV1 {
                            cause: 18,
                            projection,
                        },
                    )
                }
                // A byte or sub-code no cause has: grammar, not V11.
                None => return Err(RecordError("tag 9 class 4 carries an unknown cause byte")),
            };
            let kind = obstruction_kind_from_code(code)
                .map_err(|_| RecordError("unknown obstruction code"))?;
            EchoOperationViolationV1::FixedInvariant(Box::new(
                FixedEvidenceV1::read(reader)?.into_obstruction(kind, cause, None),
            ))
        }
        5 => match reader.u8()? {
            1 => {
                let charge = reader.u64()?;
                let bound = reader.u64()?;
                // V12: F5 is raised only when the charge exceeds the bound.
                if charge <= bound && enforced(Pred::V12) {
                    return Err(RecordError(
                        "V12: ChargeExceedsBound has charge above bound",
                    ));
                }
                EchoOperationViolationV1::ChargeExceedsBound { charge, bound }
            }
            2 => EchoOperationViolationV1::ChargeOverflow,
            _ => return Err(RecordError("unknown semantic-charge violation")),
        },
        6 => match reader.u8()? {
            1 => EchoOperationViolationV1::BasisMismatch,
            2 => {
                let primitive = reader.u8()?;
                let integer_type = if primitive == 2 { reader.u8()? } else { 0 };
                if !(1..=12).contains(&primitive)
                    || (primitive == 2 && !(1..=2).contains(&integer_type))
                {
                    return Err(RecordError("unknown unpriced primitive"));
                }
                EchoOperationViolationV1::Unpriced {
                    primitive,
                    integer_type,
                }
            }
            3 => EchoOperationViolationV1::MalformedPlan(reader.bounded_string_u64()?),
            _ => return Err(RecordError("unknown evaluator-boundary violation")),
        },
        _ => return Err(RecordError("unknown violation class")),
    })
}

fn push_pending_arm(out: &mut Vec<u8>, arm: &PendingArmV1) -> Result<(), RecordError> {
    match arm {
        PendingArmV1::AbortedAmbyte {
            invocation_id,
            observation,
            coverage,
        } => {
            out.push(128);
            out.extend_from_slice(invocation_id);
            push_observation(out, observation);
            push_coverage(out, coverage)?;
        }
        PendingArmV1::AbortedWouldCommit {
            preparation_id,
            private_evaluation_id,
            prepared_result_id,
            prepared_patch_digest,
            evidence,
        } => {
            out.extend_from_slice(&[129, 1]);
            out.extend_from_slice(preparation_id);
            out.extend_from_slice(private_evaluation_id);
            out.extend_from_slice(prepared_result_id);
            out.extend_from_slice(prepared_patch_digest);
            evidence.push(out);
        }
        PendingArmV1::AbortedFixedLanguage {
            code,
            cause,
            evidence,
        } => {
            if fixed_cause_class(*code, *cause) != Some(Class::Language) {
                return Err(RecordError(
                    "tag 129 sub-tag 2 holds a language-class result",
                ));
            }
            out.extend_from_slice(&[129, 2]);
            push_fixed_cause(out, *code, *cause);
            evidence.push(out);
        }
        PendingArmV1::AbortedEffect {
            invocation_id,
            admission,
            output,
        } => effect_arm::push_aborted_effect(out, invocation_id, admission, output),
    }
    Ok(())
}

fn read_pending_arm(tag: u8, reader: &mut Reader<'_>) -> Result<PendingArmV1, RecordError> {
    match tag {
        128 => Ok(PendingArmV1::AbortedAmbyte {
            invocation_id: reader.h32()?,
            observation: reader.bytes_u64()?.to_vec(),
            coverage: read_coverage(reader)?,
        }),
        129 => match reader.u8()? {
            1 => Ok(PendingArmV1::AbortedWouldCommit {
                preparation_id: reader.h32()?,
                private_evaluation_id: reader.h32()?,
                prepared_result_id: reader.h32()?,
                prepared_patch_digest: reader.h32()?,
                evidence: FixedEvidenceV1::read(reader)?,
            }),
            2 => {
                let (code, cause) = read_fixed_cause(reader)?;
                if fixed_cause_class(code, cause)
                    != Some(admitted_evaluator::OutcomeClass::Language)
                {
                    return Err(RecordError(
                        "tag 129 sub-tag 2 holds a language-class result",
                    ));
                }
                Ok(PendingArmV1::AbortedFixedLanguage {
                    code,
                    cause,
                    evidence: FixedEvidenceV1::read(reader)?,
                })
            }
            _ => Err(RecordError("unknown tag 129 sub-tag")),
        },
        ABORTED_EFFECT_TAG => {
            let (invocation_id, admission, output) = effect_arm::read_aborted_effect(reader)?;
            Ok(PendingArmV1::AbortedEffect {
                invocation_id,
                admission,
                output,
            })
        }
        _ => Err(RecordError("not a pending tag")),
    }
}

/// Reads a terminal arm body (tags 2 to 9) at `site`.
fn read_terminal_arm(
    tag: u8,
    site: Site,
    reader: &mut Reader<'_>,
) -> Result<TerminalArmV1, RecordError> {
    match tag {
        2 | 4 => {
            let (code, cause) = read_fixed_cause(reader)?;
            let class = fixed_cause_class(code, cause)
                .ok_or(RecordError("an obstruction code and cause no writer pairs"))?;
            // V1: tag 4 holds the language class; tag 2 holds host refusals,
            // and invariant causes only under a Commit coordinate.
            let legal = match (tag, class) {
                (4, Class::Language) | (2, Class::Host) => true,
                (2, Class::Invariant) => site == Site::Commit,
                _ => false,
            };
            if !legal && enforced(Pred::V1) {
                return Err(RecordError(
                    "V1: an obstruction's cause is not of its tag's class",
                ));
            }
            let kind = obstruction_kind_from_code(code)
                .map_err(|_| RecordError("unknown obstruction code"))?;
            let evidence = FixedEvidenceV1::read(reader)?;
            Ok(TerminalArmV1::Fixed(
                evidence.into_obstruction(kind, cause, None),
            ))
        }
        5 => Ok(TerminalArmV1::BoundedRead(
            EchoOperationBoundedReadArmV1::RefusedStale {
                invocation_id: EchoOperationInvocationIdV1(reader.h32()?),
                evaluation_basis_id: EchoOperationEvaluationBasisIdV1(reader.h32()?),
            },
        )),
        6 | 7 => {
            let invocation_id = EchoOperationInvocationIdV1(reader.h32()?);
            let observation = reader.bytes_u64()?.to_vec();
            let coverage = read_coverage(reader)?;
            Ok(TerminalArmV1::BoundedRead(if tag == 6 {
                EchoOperationBoundedReadArmV1::Failed {
                    invocation_id,
                    observation,
                    coverage,
                }
            } else {
                if coverage.is_empty() {
                    return Err(RecordError("RefusedOutsideKeys names an uncovered read"));
                }
                EchoOperationBoundedReadArmV1::RefusedOutsideKeys {
                    invocation_id,
                    observation,
                    coverage,
                }
            }))
        }
        8 => Ok(TerminalArmV1::BoundedRead(
            EchoOperationBoundedReadArmV1::ReadOutsideAperture {
                invocation_id: EchoOperationInvocationIdV1(reader.h32()?),
                evaluation_basis_id: EchoOperationEvaluationBasisIdV1(reader.h32()?),
                input_digest: reader.h32()?,
                aperture_digest: reader.h32()?,
                address: reader.node_key()?,
            },
        )),
        9 => {
            // An abort makes no commit: a violator has an Attempt coordinate
            // or is embedded in its abort record.
            if site == Site::Commit {
                return Err(RecordError(
                    "RefusedViolation appears only in an abort record",
                ));
            }
            Ok(TerminalArmV1::Violation {
                invocation_id: reader.h32()?,
                violation: read_violation(reader)?,
            })
        }
        EFFECT_TAG => Ok(TerminalArmV1::Effect(Box::new(
            effect_arm::read_effect_arm(site, reader)?,
        ))),
        _ => Err(RecordError("not a terminal tag")),
    }
}

fn push_fixed_arm(
    out: &mut Vec<u8>,
    obstruction: &EchoOperationObstructionV1,
    site: Site,
) -> Result<(), RecordError> {
    let code = obstruction_kind_code(obstruction.kind);
    let tag = match fixed_cause_class(code, obstruction.cause) {
        Some(Class::Language) => 4,
        Some(Class::Host) => 2,
        Some(Class::Invariant) if site == Site::Commit => 2,
        // An invariant cause beside a bounded read aborts the unit (O10),
        // whose record flyingrobots/echo#1087 writes.
        Some(Class::Invariant) => {
            return Err(RecordError(
                "an invariant cause outside a commit is an abort",
            ))
        }
        None => return Err(RecordError("an obstruction code and cause no writer pairs")),
    };
    out.push(tag);
    push_fixed_cause(out, code, obstruction.cause);
    FixedEvidenceV1::of(obstruction).push(out);
    Ok(())
}

fn push_bounded_read_arm(
    out: &mut Vec<u8>,
    arm: &EchoOperationBoundedReadArmV1,
) -> Result<(), RecordError> {
    out.push(arm.tag());
    match arm {
        EchoOperationBoundedReadArmV1::RefusedStale {
            invocation_id,
            evaluation_basis_id,
        } => {
            out.extend_from_slice(&invocation_id.as_hash());
            out.extend_from_slice(&evaluation_basis_id.as_hash());
        }
        EchoOperationBoundedReadArmV1::Failed {
            invocation_id,
            observation,
            coverage,
        }
        | EchoOperationBoundedReadArmV1::RefusedOutsideKeys {
            invocation_id,
            observation,
            coverage,
        } => {
            out.extend_from_slice(&invocation_id.as_hash());
            push_observation(out, observation);
            push_coverage(out, coverage)?;
        }
        EchoOperationBoundedReadArmV1::ReadOutsideAperture {
            invocation_id,
            evaluation_basis_id,
            input_digest,
            aperture_digest,
            address,
        } => {
            out.extend_from_slice(&invocation_id.as_hash());
            out.extend_from_slice(&evaluation_basis_id.as_hash());
            out.extend_from_slice(input_digest);
            out.extend_from_slice(aperture_digest);
            out.extend_from_slice(&address.warp_id.0);
            out.extend_from_slice(&address.local_id.0);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Coordinates
// ---------------------------------------------------------------------------

fn push_commit_coordinate(out: &mut Vec<u8>, coordinate: EchoOperationActionDecisionCoordinateV1) {
    out.push(1);
    out.extend_from_slice(coordinate.writer_head.worldline_id.as_bytes());
    out.extend_from_slice(coordinate.writer_head.head_id.as_bytes());
    out.extend_from_slice(&coordinate.worldline_tick_after.as_u64().to_le_bytes());
    out.extend_from_slice(&coordinate.commit_global_tick.as_u64().to_le_bytes());
    out.extend_from_slice(&coordinate.commit_id);
    out.extend_from_slice(&coordinate.tick_receipt_digest);
    out.extend_from_slice(&u64::from(coordinate.member_index).to_le_bytes());
}

fn push_coordinate(out: &mut Vec<u8>, coordinate: EchoOperationActionCoordinateV1) {
    match coordinate {
        EchoOperationActionCoordinateV1::Commit(coordinate) => {
            push_commit_coordinate(out, coordinate);
        }
        EchoOperationActionCoordinateV1::Attempt(coordinate) => {
            out.push(2);
            out.extend_from_slice(coordinate.writer_head.worldline_id.as_bytes());
            out.extend_from_slice(coordinate.writer_head.head_id.as_bytes());
            out.extend_from_slice(&coordinate.parent_commit_id);
            out.extend_from_slice(&coordinate.parent_frontier_tick.as_u64().to_le_bytes());
            out.extend_from_slice(&coordinate.attempt_sequence.to_le_bytes());
            out.extend_from_slice(&u64::from(coordinate.member_index).to_le_bytes());
        }
    }
}

fn read_member_index(reader: &mut Reader<'_>) -> Result<u32, RecordError> {
    u32::try_from(reader.u64()?).map_err(|_| RecordError("member index is not representable"))
}

fn read_coordinate(
    reader: &mut Reader<'_>,
) -> Result<EchoOperationActionCoordinateV1, RecordError> {
    match reader.u8()? {
        1 => Ok(EchoOperationActionCoordinateV1::Commit(
            EchoOperationActionDecisionCoordinateV1 {
                writer_head: WriterHeadKey {
                    worldline_id: crate::WorldlineId::from_bytes(reader.h32()?),
                    head_id: HeadId::from_bytes(reader.h32()?),
                },
                worldline_tick_after: WorldlineTick::from_raw(reader.u64()?),
                commit_global_tick: GlobalTick::from_raw(reader.u64()?),
                commit_id: reader.h32()?,
                tick_receipt_digest: reader.h32()?,
                member_index: read_member_index(reader)?,
            },
        )),
        2 => Ok(EchoOperationActionCoordinateV1::Attempt(
            EchoOperationActionAttemptCoordinateV1 {
                writer_head: WriterHeadKey {
                    worldline_id: crate::WorldlineId::from_bytes(reader.h32()?),
                    head_id: HeadId::from_bytes(reader.h32()?),
                },
                parent_commit_id: reader.h32()?,
                parent_frontier_tick: WorldlineTick::from_raw(reader.u64()?),
                attempt_sequence: reader.u64()?,
                member_index: read_member_index(reader)?,
            },
        )),
        _ => Err(RecordError("unknown coordinate tag")),
    }
}

// ---------------------------------------------------------------------------
// Outer records
// ---------------------------------------------------------------------------

/// The `EOACT004` outer record of one terminal Action outcome. A committed
/// outcome takes its Commit coordinate from its receipt and
/// `committed_member_index`, its position in the committing Tick.
pub(crate) fn encode_outcome_record(
    submission_id: Hash,
    ingress_id: Hash,
    outcome: &EchoOperationActionOutcomeV1,
    committed_member_index: Option<u32>,
) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
    let mut out = Vec::new();
    out.extend_from_slice(OUTCOME_MAGIC);
    out.extend_from_slice(&submission_id);
    out.extend_from_slice(&ingress_id);
    match outcome {
        EchoOperationActionOutcomeV1::Committed(receipt) => {
            out.push(1);
            let receipt_bytes = receipt.to_canonical_bytes()?;
            push_observation(&mut out, &receipt_bytes);
            let member_index = committed_member_index
                .ok_or_else(|| invalid_structure("a committed outcome has no member index"))?;
            let commit_global_tick = receipt
                .commit_global_tick()
                .ok_or_else(|| invalid_structure("a committed outcome has no global tick"))?;
            push_commit_coordinate(
                &mut out,
                EchoOperationActionDecisionCoordinateV1 {
                    writer_head: receipt.evaluation_basis().writer_head(),
                    worldline_tick_after: receipt.worldline_tick_after(),
                    commit_global_tick,
                    commit_id: receipt.commit_id(),
                    tick_receipt_digest: receipt.tick_receipt_digest(),
                    member_index,
                },
            );
        }
        EchoOperationActionOutcomeV1::Obstructed(obstruction) => {
            let coordinate = obstruction
                .decision_coordinate
                .as_deref()
                .copied()
                .ok_or_else(|| {
                    invalid_structure("terminal Action obstruction has no coordinate")
                })?;
            let site = match coordinate {
                EchoOperationActionCoordinateV1::Commit(_) => Site::Commit,
                EchoOperationActionCoordinateV1::Attempt(_) => Site::Attempt,
            };
            push_fixed_arm(&mut out, obstruction, site)?;
            push_coordinate(&mut out, coordinate);
        }
        EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict) => {
            out.push(3);
            out.extend_from_slice(&conflict.package_id.as_hash());
            out.extend_from_slice(&conflict.installed_operation_id.as_hash());
            out.extend_from_slice(&conflict.invocation_admission_policy_id);
            let budget = conflict.invocation_admission_maximum_budget;
            out.extend_from_slice(&budget.steps.to_le_bytes());
            out.extend_from_slice(&budget.read_bytes.to_le_bytes());
            out.extend_from_slice(&budget.write_bytes.to_le_bytes());
            out.extend_from_slice(&conflict.invocation_admission_id.as_hash());
            out.extend_from_slice(&conflict.invocation_id.as_hash());
            out.extend_from_slice(&conflict.evaluation_basis_id.as_hash());
            out.extend_from_slice(&conflict.private_evaluation_id.as_hash());
            out.extend_from_slice(&conflict.prepared_patch_digest);
            out.extend_from_slice(&conflict.prepared_result_id.as_hash());
            out.extend_from_slice(&conflict.actual_footprint_digest);
            out.extend_from_slice(&conflict.preparation_id.as_hash());
            let blockers = u32::try_from(conflict.blocked_by.len())
                .map_err(|_| invalid_structure("Action blocker count exceeds u32"))?;
            out.extend_from_slice(&blockers.to_le_bytes());
            for blocker in &conflict.blocked_by {
                out.extend_from_slice(&blocker.to_le_bytes());
            }
            let coordinate = conflict.decision_coordinate().ok_or_else(|| {
                invalid_structure("terminal Action conflict has no deciding Tick")
            })?;
            push_commit_coordinate(&mut out, coordinate);
        }
        EchoOperationActionOutcomeV1::BoundedRead(result) => {
            let coordinate = result
                .coordinate
                .ok_or_else(|| invalid_structure("terminal bounded read has no coordinate"))?;
            push_bounded_read_arm(&mut out, &result.arm)?;
            push_coordinate(&mut out, coordinate);
        }
        EchoOperationActionOutcomeV1::Violated(result) => {
            out.push(9);
            out.extend_from_slice(&result.invocation_id.as_hash());
            push_violation(&mut out, &result.violation)?;
            push_coordinate(
                &mut out,
                EchoOperationActionCoordinateV1::Attempt(result.coordinate),
            );
        }
        EchoOperationActionOutcomeV1::Effect(result) => {
            let coordinate = result
                .coordinate
                .ok_or_else(|| invalid_structure("terminal effect has no coordinate"))?;
            push_effect_arm(&mut out, result)?;
            push_coordinate(&mut out, coordinate);
        }
    }
    Ok(out)
}

/// Reads an `EOACT004` outer record. Returns the submission, the ingress,
/// the outcome and, for a committed outcome, its member index (the reader
/// checks the rest of its Commit coordinate against the receipt).
pub(crate) fn decode_outcome_record(
    bytes: &[u8],
) -> Result<(Hash, Hash, EchoOperationActionOutcomeV1, Option<u32>), RecordError> {
    let mut reader = Reader::new(bytes);
    if reader.take(OUTCOME_MAGIC.len())? != OUTCOME_MAGIC {
        return Err(RecordError("Action outcome record has invalid framing"));
    }
    let submission_id = reader.h32()?;
    let ingress_id = reader.h32()?;
    let tag = reader.u8()?;
    let (outcome, committed_member_index) = match tag {
        1 => {
            let mut receipt =
                EchoOperationReceiptV1::from_action_batch_canonical_bytes(reader.bytes_u64()?)
                    .map_err(|_| RecordError("Action receipt bytes are invalid"))?;
            let EchoOperationActionCoordinateV1::Commit(coordinate) = read_coordinate(&mut reader)?
            else {
                return Err(RecordError("a committed outcome has a Commit coordinate"));
            };
            if coordinate.writer_head != receipt.evaluation_basis().writer_head()
                || coordinate.worldline_tick_after != receipt.worldline_tick_after()
                || Some(coordinate.commit_global_tick) != receipt.commit_global_tick()
                || coordinate.commit_id != receipt.commit_id()
                || coordinate.tick_receipt_digest != receipt.tick_receipt_digest()
            {
                return Err(RecordError(
                    "a committed outcome's coordinate differs from its receipt",
                ));
            }
            receipt.decision_coordinate = Some(coordinate);
            (
                EchoOperationActionOutcomeV1::Committed(Box::new(receipt)),
                Some(coordinate.member_index),
            )
        }
        3 => {
            let package_id = EchoOperationPackageIdV1(reader.h32()?);
            let installed_operation_id = InstalledEchoOperationIdV1(reader.h32()?);
            let invocation_admission_policy_id = reader.h32()?;
            let invocation_admission_maximum_budget = EchoOperationBudgetV1 {
                steps: reader.u64()?,
                read_bytes: reader.u64()?,
                write_bytes: reader.u64()?,
            };
            let invocation_admission_id = EchoOperationInvocationAdmissionIdV1(reader.h32()?);
            let invocation_id = EchoOperationInvocationIdV1(reader.h32()?);
            let evaluation_basis_id = EchoOperationEvaluationBasisIdV1(reader.h32()?);
            let private_evaluation_id = EchoOperationPrivateEvaluationIdV1(reader.h32()?);
            let prepared_patch_digest = reader.h32()?;
            let prepared_result_id = EchoOperationResultIdV1(reader.h32()?);
            let actual_footprint_digest = reader.h32()?;
            let preparation_id = PreparedEchoOperationIdV1(reader.h32()?);
            let count = reader.u32()?;
            let remaining = reader.bytes.len().saturating_sub(reader.offset) / 4;
            if usize::try_from(count).map_or(true, |count| count > remaining) {
                return Err(RecordError("Action blocker bytes are truncated"));
            }
            let blocked_by = (0..count)
                .map(|_| reader.u32())
                .collect::<Result<Vec<_>, _>>()?;
            // V3 (grammar part): a conflict is decided only in a commit.
            let coordinate = match read_coordinate(&mut reader)? {
                EchoOperationActionCoordinateV1::Commit(coordinate) => coordinate,
                _ if enforced(Pred::V3) => {
                    return Err(RecordError(
                        "V3: a footprint conflict has a Commit coordinate",
                    ))
                }
                // V3 switched off (a mutation test only): the conflict is
                // read with its Attempt coordinate carried into a Commit one.
                EchoOperationActionCoordinateV1::Attempt(attempt) => {
                    EchoOperationActionDecisionCoordinateV1 {
                        writer_head: attempt.writer_head,
                        worldline_tick_after: attempt.parent_frontier_tick,
                        commit_global_tick: crate::GlobalTick::from_raw(0),
                        commit_id: attempt.parent_commit_id,
                        tick_receipt_digest: [0; 32],
                        member_index: attempt.member_index,
                    }
                }
            };
            (
                EchoOperationActionOutcomeV1::RejectedFootprintConflict(Box::new(
                    EchoOperationFootprintConflictV1 {
                        package_id,
                        installed_operation_id,
                        invocation_admission_policy_id,
                        invocation_admission_maximum_budget,
                        invocation_admission_id,
                        invocation_id,
                        evaluation_basis_id,
                        private_evaluation_id,
                        prepared_patch_digest,
                        prepared_result_id,
                        actual_footprint_digest,
                        preparation_id,
                        blocked_by,
                        decision_coordinate: Some(Box::new(coordinate)),
                    },
                )),
                None,
            )
        }
        EFFECT_TAG => {
            let mut result = effect_arm::read_effect_body(&mut reader)?;
            let coordinate = read_coordinate(&mut reader)?;
            let site = match coordinate {
                EchoOperationActionCoordinateV1::Commit(_) => Site::Commit,
                EchoOperationActionCoordinateV1::Attempt(_) => Site::Attempt,
            };
            effect_arm::check_effect_site(&result.arm, site)?;
            result.coordinate = Some(coordinate);
            (EchoOperationActionOutcomeV1::Effect(Box::new(result)), None)
        }
        2 | 4..=9 => {
            // The coordinate follows the body; the body's legality depends
            // on it (V1), so the body is read twice: once to find the
            // coordinate, once at its site.
            let body_start = reader.offset;
            // The most permissive site for the tag finds the coordinate.
            let probe = if tag == 9 {
                Site::Attempt
            } else {
                Site::Commit
            };
            let _ = read_terminal_arm(tag, probe, &mut reader)?;
            let coordinate = read_coordinate(&mut reader)?;
            let site = match coordinate {
                EchoOperationActionCoordinateV1::Commit(_) => Site::Commit,
                EchoOperationActionCoordinateV1::Attempt(_) => Site::Attempt,
            };
            let end = reader.offset;
            reader.offset = body_start;
            let arm = read_terminal_arm(tag, site, &mut reader)?;
            let _ = read_coordinate(&mut reader)?;
            debug_assert_eq!(reader.offset, end);
            let outcome = match arm {
                TerminalArmV1::Fixed(mut obstruction) => {
                    obstruction.decision_coordinate = Some(Box::new(coordinate));
                    EchoOperationActionOutcomeV1::Obstructed(obstruction)
                }
                TerminalArmV1::Effect(_) => {
                    return Err(RecordError("an effect arm is read under its own tag"))
                }
                TerminalArmV1::BoundedRead(arm) => EchoOperationActionOutcomeV1::BoundedRead(
                    Box::new(EchoOperationBoundedReadResultV1 {
                        arm,
                        coordinate: Some(coordinate),
                    }),
                ),
                TerminalArmV1::Violation {
                    invocation_id,
                    violation,
                } => {
                    let EchoOperationActionCoordinateV1::Attempt(coordinate) = coordinate else {
                        return Err(RecordError(
                            "RefusedViolation appears only in an abort record",
                        ));
                    };
                    EchoOperationActionOutcomeV1::Violated(Box::new(
                        EchoOperationViolationResultV1 {
                            invocation_id: EchoOperationInvocationIdV1(invocation_id),
                            violation,
                            coordinate,
                        },
                    ))
                }
            };
            (outcome, None)
        }
        10 => return Err(RecordError("an admission refusal is its own record kind")),
        128 | 129 | ABORTED_EFFECT_TAG => {
            return Err(RecordError("the outcome reader refuses a pending arm"))
        }
        _ => return Err(RecordError("unknown Action outcome tag")),
    };
    reader.end()?;
    Ok((submission_id, ingress_id, outcome, committed_member_index))
}

/// A tag 10 record (C016 N2 rules 7 and 8): a durable static admission
/// refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AdmissionRefusalRecordV1 {
    pub(crate) submission_id: Hash,
    pub(crate) ingress_id: Hash,
    pub(crate) code: u8,
    pub(crate) cause: Option<u8>,
    pub(crate) aperture_digest: Option<Hash>,
    pub(crate) detail: String,
    pub(crate) admission_policy_id: Hash,
    pub(crate) identity_flag: u8,
    pub(crate) identity: Hash,
}

/// The cause byte a tag 10 code carries (C016 Table 72; code 14's reason).
const fn admission_cause_range(code: u8) -> Option<(u8, u8)> {
    match code {
        10 => Some((1, 2)),
        3 | 6 | 9 => Some((1, 3)),
        // V16: an operational reason of C016 N7.
        14 => Some((1, 6)),
        _ => None,
    }
}

/// Reads a tag 10 record: an outer record with no coordinate.
pub(crate) fn decode_admission_refusal_record(
    bytes: &[u8],
) -> Result<AdmissionRefusalRecordV1, RecordError> {
    let mut reader = Reader::new(bytes);
    if reader.take(OUTCOME_MAGIC.len())? != OUTCOME_MAGIC {
        return Err(RecordError("admission refusal record has invalid framing"));
    }
    let submission_id = reader.h32()?;
    let ingress_id = reader.h32()?;
    if reader.u8()? != 10 {
        return Err(RecordError("an admission refusal record holds tag 10"));
    }
    let code = reader.u8()?;
    if !(1..=17).contains(&code) {
        return Err(RecordError("unknown admission error code"));
    }
    let cause = match admission_cause_range(code) {
        Some((low, high)) => {
            let cause = reader.u8()?;
            if !(low..=high).contains(&cause) {
                // V16 is code 14's reason; any other code's range is
                // grammar.
                if code != 14 {
                    return Err(RecordError("an admission cause outside its code's range"));
                }
                if enforced(Pred::V16) {
                    return Err(RecordError(
                        "V16: an admission cause outside its code's range",
                    ));
                }
            }
            Some(cause)
        }
        None => None,
    };
    let aperture_digest = if code == 15 {
        Some(reader.h32()?)
    } else {
        None
    };
    // V18: valid UTF-8 of at most 1024 bytes.
    let detail_len = usize::from(reader.u16()?);
    if detail_len > DETAIL_LIMIT && enforced(Pred::V18) {
        return Err(RecordError("V18: an admission detail exceeds 1024 bytes"));
    }
    let detail_bytes = reader.take(detail_len)?.to_vec();
    let detail = match String::from_utf8(detail_bytes) {
        Ok(detail) => detail,
        Err(_) if enforced(Pred::V18) => {
            return Err(RecordError("V18: an admission detail is not UTF-8"))
        }
        // V18 switched off (a mutation test only).
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    };
    let admission_policy_id = reader.h32()?;
    let identity_flag = reader.u8()?;
    // V15: flag 2 (the raw-envelope digest) if and only if code 1.
    if !matches!((code, identity_flag), (1, 2) | (2..=17, 1)) && enforced(Pred::V15) {
        return Err(RecordError(
            "V15: identity flag 2 exactly for MalformedInvocation",
        ));
    }
    let identity = reader.h32()?;
    reader.end()?;
    Ok(AdmissionRefusalRecordV1 {
        submission_id,
        ingress_id,
        code,
        cause,
        aperture_digest,
        detail,
        admission_policy_id,
        identity_flag,
        identity,
    })
}

/// Writes a tag 10 record, the inverse of [`decode_admission_refusal_record`].
/// The detail is truncated to its longest prefix of at most 1024 bytes that
/// ends on a character boundary (C016 N2 rule 7).
pub(crate) fn encode_admission_refusal_record(record: &AdmissionRefusalRecordV1) -> Vec<u8> {
    let detail = truncated_detail(&record.detail);
    let mut out = Vec::with_capacity(8 + 32 + 32 + 4 + 32 + 2 + detail.len() + 32 + 1 + 32);
    out.extend_from_slice(OUTCOME_MAGIC);
    out.extend_from_slice(&record.submission_id);
    out.extend_from_slice(&record.ingress_id);
    out.push(10);
    out.push(record.code);
    if let Some(cause) = record.cause {
        out.push(cause);
    }
    if let Some(digest) = record.aperture_digest {
        out.extend_from_slice(&digest);
    }
    // A truncated detail is at most 1024 bytes, so it fits in u16.
    let detail_len = u16::try_from(detail.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&detail_len.to_le_bytes());
    out.extend_from_slice(detail.as_bytes());
    out.extend_from_slice(&record.admission_policy_id);
    out.push(record.identity_flag);
    out.extend_from_slice(&record.identity);
    out
}

/// The domain of the raw-envelope digest (C016 N2 rule 7, Identity).
const RAW_ENVELOPE_DOMAIN: &[u8] = b"echo:action-raw-envelope:v1\0";

/// The tag 10 code of an admission error kind, in declaration order (C016
/// N2 rule 7), with its code-specific fields: code 14's reason and code
/// 15's aperture digest. Every kind has a code.
fn admission_refusal_code_v1(
    kind: EchoOperationInvocationAdmissionErrorKind,
) -> (u8, Option<u8>, Option<Hash>) {
    use EchoOperationInvocationAdmissionErrorKind as Kind;
    use EchoOperationOperationalRequirementReasonV1 as Reason;
    match kind {
        Kind::MalformedInvocation => (1, None, None),
        Kind::OperationUnavailable => (2, None, None),
        Kind::ExecutionUnavailable => (3, None, None),
        Kind::OperationCoordinateMismatch => (4, None, None),
        Kind::OperationProfileMismatch => (5, None, None),
        Kind::ApplicationInputMismatch => (6, None, None),
        Kind::AuthorityProfileMismatch => (7, None, None),
        Kind::AuthorityGrantMismatch => (8, None, None),
        Kind::BudgetExceeded => (9, None, None),
        Kind::BasisMismatch => (10, None, None),
        Kind::UnsupportedTariff => (11, None, None),
        Kind::TariffMismatch => (12, None, None),
        Kind::SemanticBudgetExceeded => (13, None, None),
        Kind::OperationalRequirementExceeded { reason } => {
            let reason = match reason {
                Reason::NoProvedBound => 1,
                Reason::StepsShortfall => 2,
                Reason::AllocatedBytesShortfall => 3,
                Reason::OutputBytesShortfall => 4,
                Reason::ReadsShortfall => 5,
                Reason::ReadBytesShortfall => 6,
            };
            (14, Some(reason), None)
        }
        Kind::ReadApertureUnauthorized { aperture_digest } => (15, None, Some(aperture_digest)),
        Kind::EffectProfileMetadataMissing => (16, None, None),
        Kind::EffectKeysUnavailable => (17, None, None),
    }
}

/// The admission error kind a tag 10 record names: the inverse of
/// `admission_refusal_code_v1` over a record the reader accepted.
pub(crate) fn admission_refusal_kind_v1(
    record: &AdmissionRefusalRecordV1,
) -> Option<EchoOperationInvocationAdmissionErrorKind> {
    use EchoOperationInvocationAdmissionErrorKind as Kind;
    use EchoOperationOperationalRequirementReasonV1 as Reason;
    Some(match record.code {
        1 => Kind::MalformedInvocation,
        2 => Kind::OperationUnavailable,
        3 => Kind::ExecutionUnavailable,
        4 => Kind::OperationCoordinateMismatch,
        5 => Kind::OperationProfileMismatch,
        6 => Kind::ApplicationInputMismatch,
        7 => Kind::AuthorityProfileMismatch,
        8 => Kind::AuthorityGrantMismatch,
        9 => Kind::BudgetExceeded,
        10 => Kind::BasisMismatch,
        11 => Kind::UnsupportedTariff,
        12 => Kind::TariffMismatch,
        13 => Kind::SemanticBudgetExceeded,
        14 => Kind::OperationalRequirementExceeded {
            reason: match record.cause? {
                1 => Reason::NoProvedBound,
                2 => Reason::StepsShortfall,
                3 => Reason::AllocatedBytesShortfall,
                4 => Reason::OutputBytesShortfall,
                5 => Reason::ReadsShortfall,
                6 => Reason::ReadBytesShortfall,
                _ => return None,
            },
        },
        15 => Kind::ReadApertureUnauthorized {
            aperture_digest: record.aperture_digest?,
        },
        16 => Kind::EffectProfileMetadataMissing,
        17 => Kind::EffectKeysUnavailable,
        _ => return None,
    })
}

/// The tag 10 record of one static admission refusal (C016 N2 rule 7), or
/// `None` when the refusal has no tag 10 encoding: a code Table 72 gives
/// causes raised where no cause is assigned, or a
/// `MalformedInvocation` raised after the invocation decoded. Such a refusal
/// is not written and stays pending.
///
/// Code 1 carries flag 2 and the digest of the retained envelope bytes
/// (V15); every other code carries flag 1 and the invocation identity
/// derived from the canonical invocation bytes.
pub(crate) fn admission_refusal_record_v1(
    submission_id: Hash,
    ingress_id: Hash,
    error: &EchoOperationInvocationAdmissionError,
    admission_policy_id: Hash,
    invocation_bytes: &[u8],
    retained_envelope_bytes: &[u8],
) -> Option<AdmissionRefusalRecordV1> {
    let (code, reason, aperture_digest) = admission_refusal_code_v1(error.kind());
    // Code 1 has one cause, inner bytes that do not decode (C016 Table 71):
    // a `MalformedInvocation` raised after decoding has no tag 10 encoding.
    if code == 1 && decode_invocation_route_v1(invocation_bytes).is_ok() {
        return None;
    }
    let cause = match admission_cause_range(code) {
        Some((low, high)) => {
            let cause = reason.or_else(|| error.cause())?;
            (low..=high).contains(&cause).then_some(cause)?;
            Some(cause)
        }
        None => None,
    };
    let (identity_flag, identity) = if code == 1 {
        (2, domain_hash(RAW_ENVELOPE_DOMAIN, retained_envelope_bytes))
    } else {
        (1, domain_hash(INVOCATION_ID_DOMAIN, invocation_bytes))
    };
    Some(AdmissionRefusalRecordV1 {
        submission_id,
        ingress_id,
        code,
        cause,
        aperture_digest,
        detail: truncated_detail(error.detail()).to_owned(),
        admission_policy_id,
        identity_flag,
        identity,
    })
}

/// Whether a recovered tag 10 record's identity is the one its retained
/// envelope gives (C016 N2 rule 7, Identity): flag 2 the raw-envelope
/// digest, flag 1 the invocation identity of the envelope's invocation.
pub(crate) fn admission_refusal_identity_matches_v1(
    record: &AdmissionRefusalRecordV1,
    invocation_bytes: &[u8],
    retained_envelope_bytes: &[u8],
) -> bool {
    match record.identity_flag {
        2 => record.identity == domain_hash(RAW_ENVELOPE_DOMAIN, retained_envelope_bytes),
        1 => record.identity == domain_hash(INVOCATION_ID_DOMAIN, invocation_bytes),
        _ => false,
    }
}

/// The flag 1 identity of `invocation_bytes` (C016 N2 rule 7), for tests
/// that write a record by hand.
#[cfg(test)]
pub(crate) fn invocation_identity_for_test(invocation_bytes: &[u8]) -> Hash {
    domain_hash(INVOCATION_ID_DOMAIN, invocation_bytes)
}

/// The longest prefix of `detail` that is at most 1024 bytes and ends on a
/// character boundary (C016 N2 rule 7).
pub(crate) fn truncated_detail(detail: &str) -> &str {
    if detail.len() <= DETAIL_LIMIT {
        return detail;
    }
    let mut end = DETAIL_LIMIT;
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    &detail[..end]
}

// ---------------------------------------------------------------------------
// Digests
// ---------------------------------------------------------------------------

/// Tag 8's input digest (C016 Table 69).
pub(crate) fn operation_input_digest(input: &[u8]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(OPERATION_INPUT_DOMAIN);
    hasher.update(&(input.len() as u64).to_le_bytes());
    hasher.update(input);
    hasher.finalize().into()
}

/// The aperture digest of C016 N8, over the decoder's validated strictly
/// ascending order.
pub(crate) fn aperture_digest(entries: &[NodeKey]) -> Hash {
    let mut hasher = Hasher::new();
    hasher.update(APERTURE_DOMAIN);
    hasher.update(&(entries.len() as u64).to_le_bytes());
    for entry in entries {
        hasher.update(&entry.warp_id.0);
        hasher.update(&entry.local_id.0);
    }
    hasher.finalize().into()
}

// ---------------------------------------------------------------------------
// The attempt record
// ---------------------------------------------------------------------------

/// One member of an attempt record (C016 Table 65).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AttemptMemberV1 {
    pub(crate) submission_id: Hash,
    pub(crate) ingress_id: Hash,
    pub(crate) admission_id: Hash,
    pub(crate) grant_digest: Hash,
    pub(crate) evaluation_basis_id: Hash,
    pub(crate) arm: AttemptArmV1,
}

/// A member's arm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AttemptArmV1 {
    /// Tag 0 and its cause.
    NoArm(u8),
    /// A terminal arm and its custody fields.
    Terminal {
        arm: TerminalArmV1,
        ticket_digest: Hash,
        contract: Option<InstalledInvocationEvidence>,
    },
    /// A pending arm (128, 129).
    Pending(PendingArmV1),
}

impl AttemptArmV1 {
    /// Whether the member was refused with `PreconditionMismatch`, terminal
    /// or held pending by an abort.
    pub(crate) fn is_a_precondition_mismatch(&self) -> bool {
        let mismatch = EchoOperationObstructionKindV1::PreconditionMismatch;
        match self {
            Self::Terminal {
                arm: TerminalArmV1::Fixed(obstruction),
                ..
            } => obstruction.kind() == mismatch,
            Self::Pending(PendingArmV1::AbortedFixedLanguage { code, .. }) => {
                *code == obstruction_kind_code(mismatch)
            }
            Self::NoArm(_) | Self::Terminal { .. } | Self::Pending(_) => false,
        }
    }
}

/// An `ActionAttemptRecorded` payload (C016 N1, Table 65).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AttemptRecordV1 {
    pub(crate) writer_head: WriterHeadKey,
    pub(crate) parent_commit_id: Hash,
    pub(crate) parent_frontier_tick: WorldlineTick,
    pub(crate) pass_global_tick: GlobalTick,
    pub(crate) attempt_sequence: u64,
    pub(crate) members: Vec<AttemptMemberV1>,
}

impl AttemptRecordV1 {
    /// The member-binding digest (C016 N1 rule 3).
    pub(crate) fn member_binding_digest(&self) -> Hash {
        let mut hasher = Hasher::new();
        hasher.update(ATTEMPT_MEMBERS_DOMAIN);
        hasher.update(self.writer_head.worldline_id.as_bytes());
        hasher.update(self.writer_head.head_id.as_bytes());
        hasher.update(&self.parent_commit_id);
        hasher.update(&self.parent_frontier_tick.as_u64().to_le_bytes());
        hasher.update(&self.pass_global_tick.as_u64().to_le_bytes());
        hasher.update(&self.attempt_sequence.to_le_bytes());
        // The encoder bounds `n` by the batch limit, so these fit in `u32`.
        hasher.update(
            &u32::try_from(self.members.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        for (index, member) in (0_u32..).zip(&self.members) {
            hasher.update(&index.to_le_bytes());
            hasher.update(&member.submission_id);
            hasher.update(&member.ingress_id);
            hasher.update(&member.admission_id);
            hasher.update(&member.grant_digest);
            hasher.update(&member.evaluation_basis_id);
        }
        hasher.finalize().into()
    }

    /// Whether the record is an abort record: one with a violator.
    pub(crate) fn aborts(&self) -> bool {
        self.members.iter().any(|member| {
            matches!(
                member.arm,
                AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Violation { .. },
                    ..
                }
            ) || matches!(
                &member.arm,
                AttemptArmV1::Terminal {
                    arm: TerminalArmV1::Effect(result),
                    ..
                } if matches!(result.arm, EchoOperationEffectArmV1::Violated(_))
            )
        })
    }

    /// The Attempt coordinate of member `index`.
    pub(crate) const fn coordinate(&self, index: u32) -> EchoOperationActionAttemptCoordinateV1 {
        EchoOperationActionAttemptCoordinateV1 {
            writer_head: self.writer_head,
            parent_commit_id: self.parent_commit_id,
            parent_frontier_tick: self.parent_frontier_tick,
            attempt_sequence: self.attempt_sequence,
            member_index: index,
        }
    }

    /// The canonical payload.
    pub(crate) fn encode(&self) -> Result<Vec<u8>, EchoOperationArtifactErrorV1> {
        let count = u32::try_from(self.members.len())
            .ok()
            .filter(|count| {
                usize::try_from(*count)
                    .is_ok_and(|count| (1..=ACTION_BATCH_CANDIDATE_LIMIT_V1).contains(&count))
            })
            .ok_or_else(|| invalid_structure("an attempt record holds 1 to the batch limit"))?;
        // The writer emits only what the reader accepts (V19, V21).
        self.check_abort_legality()?;
        let mut out = Vec::new();
        out.extend_from_slice(ATTEMPT_MAGIC);
        out.extend_from_slice(self.writer_head.worldline_id.as_bytes());
        out.extend_from_slice(self.writer_head.head_id.as_bytes());
        out.extend_from_slice(&self.parent_commit_id);
        out.extend_from_slice(&self.parent_frontier_tick.as_u64().to_le_bytes());
        out.extend_from_slice(&self.pass_global_tick.as_u64().to_le_bytes());
        out.extend_from_slice(&self.attempt_sequence.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for (index, member) in (0_u32..).zip(&self.members) {
            out.extend_from_slice(&index.to_le_bytes());
            out.extend_from_slice(&member.submission_id);
            out.extend_from_slice(&member.ingress_id);
            out.extend_from_slice(&member.admission_id);
            out.extend_from_slice(&member.grant_digest);
            out.extend_from_slice(&member.evaluation_basis_id);
            match &member.arm {
                AttemptArmV1::NoArm(cause) => {
                    out.push(NO_ARM);
                    out.push(*cause);
                }
                AttemptArmV1::Terminal {
                    arm,
                    ticket_digest,
                    contract,
                } => {
                    match arm {
                        TerminalArmV1::Fixed(obstruction) => {
                            push_fixed_arm(&mut out, obstruction, Site::Embedded)?;
                        }
                        TerminalArmV1::BoundedRead(arm) => push_bounded_read_arm(&mut out, arm)?,
                        TerminalArmV1::Violation {
                            invocation_id,
                            violation,
                        } => {
                            out.push(9);
                            out.extend_from_slice(invocation_id);
                            push_violation(&mut out, violation)?;
                        }
                        TerminalArmV1::Effect(result) => push_effect_arm(&mut out, result)?,
                    }
                    out.extend_from_slice(ticket_digest);
                    retain_contract_evidence_v1(&mut out, contract.as_ref());
                }
                AttemptArmV1::Pending(arm) => push_pending_arm(&mut out, arm)?,
            }
        }
        out.extend_from_slice(&self.member_binding_digest());
        Ok(out)
    }

    /// Reads an attempt payload and checks its grammar, its member indexes,
    /// its ingress order, its digest and the intra-record predicates (V1,
    /// V9, V11, V12, V19, V20, V21).
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, RecordError> {
        let mut reader = Reader::new(bytes);
        if reader.take(ATTEMPT_MAGIC.len())? != ATTEMPT_MAGIC {
            return Err(RecordError("attempt record has invalid framing"));
        }
        let writer_head = WriterHeadKey {
            worldline_id: crate::WorldlineId::from_bytes(reader.h32()?),
            head_id: HeadId::from_bytes(reader.h32()?),
        };
        let parent_commit_id = reader.h32()?;
        let parent_frontier_tick = WorldlineTick::from_raw(reader.u64()?);
        let pass_global_tick = GlobalTick::from_raw(reader.u64()?);
        let attempt_sequence = reader.u64()?;
        let count = reader.u32()?;
        let limit = usize::try_from(count)
            .ok()
            .filter(|count| (1..=ACTION_BATCH_CANDIDATE_LIMIT_V1).contains(count))
            .ok_or(RecordError("an attempt record holds 1 to the batch limit"))?;
        let mut members = Vec::with_capacity(limit);
        for expected in 0..count {
            if reader.u32()? != expected {
                return Err(RecordError("attempt member indexes run 0..n"));
            }
            let submission_id = reader.h32()?;
            let ingress_id = reader.h32()?;
            let admission_id = reader.h32()?;
            let grant_digest = reader.h32()?;
            let evaluation_basis_id = reader.h32()?;
            let tag = reader.u8()?;
            let arm = match tag {
                NO_ARM => {
                    let cause = reader.u8()?;
                    if !(NO_ARM_VOID_LIMIT..=NO_ARM_KEY_DEFERRAL).contains(&cause) {
                        return Err(RecordError("unknown no-arm cause"));
                    }
                    // V20 (amended by #1258): only an effect holds D3
                    // keys; its key deferral is legal in any attempt.
                    AttemptArmV1::NoArm(cause)
                }
                2..=9 | EFFECT_TAG => {
                    let arm = read_terminal_arm(tag, Site::Embedded, &mut reader)?;
                    AttemptArmV1::Terminal {
                        arm,
                        ticket_digest: reader.h32()?,
                        contract: reader.contract()?,
                    }
                }
                128 | 129 | ABORTED_EFFECT_TAG => {
                    AttemptArmV1::Pending(read_pending_arm(tag, &mut reader)?)
                }
                1 => return Err(RecordError("a committed arm never appears in an attempt")),
                10 => return Err(RecordError("an admission refusal is not a member")),
                _ => return Err(RecordError("unknown attempt arm tag")),
            };
            members.push(AttemptMemberV1 {
                submission_id,
                ingress_id,
                admission_id,
                grant_digest,
                evaluation_basis_id,
                arm,
            });
        }
        let digest = reader.h32()?;
        reader.end()?;
        let record = Self {
            writer_head,
            parent_commit_id,
            parent_frontier_tick,
            pass_global_tick,
            attempt_sequence,
            members,
        };
        if record
            .members
            .windows(2)
            .any(|pair| pair[0].ingress_id >= pair[1].ingress_id)
        {
            return Err(RecordError(
                "attempt members are in strictly increasing ingress order",
            ));
        }
        let mut submissions = BTreeSet::new();
        if !record
            .members
            .iter()
            .all(|member| submissions.insert(member.submission_id))
        {
            return Err(RecordError("an attempt record repeats a submission"));
        }
        if digest != record.member_binding_digest() {
            return Err(RecordError(
                "attempt member-binding digest does not recompute",
            ));
        }
        record.check_abort_legality()?;
        Ok(record)
    }

    /// V19 and V21: the abort legality matrix (C016 Table 67) over the
    /// recorded members.
    fn check_abort_legality(&self) -> Result<(), RecordError> {
        let aborts = self.aborts();
        for member in &self.members {
            let legal = match &member.arm {
                AttemptArmV1::NoArm(cause) => {
                    // V19: an aperture stop under an abort.
                    if *cause == NO_ARM_APERTURE_STOP_ABORTED && !aborts && enforced(Pred::V19) {
                        return Err(RecordError(
                            "V19: an aperture stop's no-arm cause outside an abort",
                        ));
                    }
                    true
                }
                AttemptArmV1::Pending(_) => aborts,
                AttemptArmV1::Terminal { arm, .. } => match arm {
                    TerminalArmV1::Violation { .. }
                    | TerminalArmV1::BoundedRead(EchoOperationBoundedReadArmV1::RefusedStale {
                        ..
                    }) => true,
                    TerminalArmV1::Fixed(obstruction) => {
                        // Host refusals stay terminal under an abort; the
                        // language class is pending there (129).
                        !aborts
                            || fixed_cause_class(
                                obstruction_kind_code(obstruction.kind),
                                obstruction.cause,
                            ) == Some(admitted_evaluator::OutcomeClass::Host)
                    }
                    // Tags 6, 7 and 8 are illegal in an abort record.
                    TerminalArmV1::BoundedRead(_) => !aborts,
                    // Under an abort only the violator and the host refusal
                    // stay terminal (ruling C021 rule 7).
                    TerminalArmV1::Effect(result) => !aborts || result.arm.is_kept_under_abort(),
                },
            };
            if !legal && enforced(Pred::V21) {
                return Err(RecordError("V21: a member's arm is illegal for its unit"));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The writer
// ---------------------------------------------------------------------------

/// One member of a unit that made no commit, bound to its admission and its
/// ticket before evaluation.
#[derive(Clone, Debug)]
pub(crate) struct SchedulerActionAttemptMemberV1 {
    submission_id: Hash,
    ingress_id: Hash,
    admission_id: Hash,
    grant_digest: Hash,
    evaluation_basis_id: Hash,
    ticket_digest: Option<Hash>,
    contract: Option<InstalledInvocationEvidence>,
}

impl SchedulerActionAttemptMemberV1 {
    /// Binds an admitted member: its admission, the digest of the grant its
    /// admission used (all zero for a kind that takes none, C016 Table 65)
    /// and its ticket.
    pub(crate) fn bind(
        submission_id: Hash,
        ingress_id: Hash,
        admitted: &AdmittedEchoOperationInvocation,
        ticketed: Option<&crate::coordinator::TicketedRuntimeIngressRecord>,
    ) -> Self {
        Self {
            submission_id,
            ingress_id,
            admission_id: admitted.admission_id.as_hash(),
            grant_digest: admitted.bounded_read_grant_digest().unwrap_or([0; 32]),
            evaluation_basis_id: admitted.invocation.evaluation_basis.identity().as_hash(),
            ticket_digest: ticketed.map(|ticketed| ticketed.ticket_digest),
            contract: ticketed.and_then(|ticketed| ticketed.contract.clone()),
        }
    }

    /// The binding a recorded member names, for recovery's replay of its
    /// unit (flyingrobots/echo#1289): its identities as recorded, and the
    /// ticket and contract of a terminal arm. A member the replay decides
    /// terminal but the record does not has no ticket, so its record is
    /// refused.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn recorded(member: &AttemptMemberV1) -> Self {
        let (ticket_digest, contract) = match &member.arm {
            AttemptArmV1::Terminal {
                ticket_digest,
                contract,
                ..
            } => (Some(*ticket_digest), contract.clone()),
            _ => (None, None),
        };
        Self {
            submission_id: member.submission_id,
            ingress_id: member.ingress_id,
            admission_id: member.admission_id,
            grant_digest: member.grant_digest,
            evaluation_basis_id: member.evaluation_basis_id,
            ticket_digest,
            contract,
        }
    }
}

/// A unit that made no commit, before the host gives it its attempt
/// sequence (C016 N1 rule 5).
#[derive(Debug)]
pub(crate) struct SchedulerActionAttemptV1 {
    /// How many of the pass's commits precede this unit in scheduler order.
    commits_before: usize,
    writer_head: WriterHeadKey,
    parent_commit_id: Hash,
    parent_frontier_tick: WorldlineTick,
    pass_global_tick: GlobalTick,
    /// Each member in canonical ingress order with its decision; `None` is
    /// a void member (tag 0, cause 1 or 2).
    members: Vec<(
        SchedulerActionAttemptMemberV1,
        Option<EchoOperationNoCommitDecisionV1>,
        Option<EchoOperationVoidCauseV1>,
    )>,
}

impl core::fmt::Debug for EchoOperationNoCommitDecisionV1 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Fixed(obstruction) => f.debug_tuple("Fixed").field(obstruction).finish(),
            Self::BoundedRead(prepared) => {
                f.debug_tuple("BoundedRead").field(&prepared.arm).finish()
            }
            Self::Violated(violator) => f.debug_tuple("Violated").field(violator).finish(),
            Self::Pending(arm) => f.debug_tuple("Pending").field(arm).finish(),
            Self::ApertureStopAborted => f.write_str("ApertureStopAborted"),
            Self::Effect(result) => f.debug_tuple("Effect").field(result).finish(),
            Self::KeyDeferral => f.write_str("KeyDeferral"),
        }
    }
}

/// A terminal outcome a no-commit unit publishes: the submission, the
/// outcome with its Attempt coordinate, and an evaluated arm's observation.
pub(crate) type AttemptOutcomeV1 = (
    Hash,
    EchoOperationActionOutcomeV1,
    Option<crate::AmbyteObservationV1>,
);

impl SchedulerActionAttemptV1 {
    /// Assembles the unit's record from its bound members and the decided
    /// members; a bound member with no decision was void.
    #[expect(
        clippy::too_many_arguments,
        reason = "the unit's coordinates, its bound members, its decisions and its void causes"
    )]
    pub(crate) fn assemble(
        commits_before: usize,
        writer_head: WriterHeadKey,
        parent_commit_id: Hash,
        parent_frontier_tick: WorldlineTick,
        pass_global_tick: GlobalTick,
        mut bound: BTreeMap<Hash, SchedulerActionAttemptMemberV1>,
        decided: Vec<(Hash, Hash, EchoOperationNoCommitDecisionV1)>,
        void_causes: &BTreeMap<Hash, EchoOperationVoidCauseV1>,
    ) -> Result<Self, EchoOperationCommitErrorV1> {
        let mut decided = decided
            .into_iter()
            .map(|(submission_id, ingress_id, decision)| (ingress_id, (submission_id, decision)))
            .collect::<BTreeMap<_, _>>();
        let mut members = Vec::with_capacity(bound.len());
        for (ingress_id, member) in core::mem::take(&mut bound) {
            let decision = match decided.remove(&ingress_id) {
                Some((submission_id, decision)) => {
                    if submission_id != member.submission_id {
                        return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                            decided: 0,
                            entries: 0,
                        });
                    }
                    Some(decision)
                }
                None => None,
            };
            let cause = void_causes.get(&ingress_id).copied();
            members.push((member, decision, cause));
        }
        if !decided.is_empty() {
            return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                decided: decided.len(),
                entries: 0,
            });
        }
        Ok(Self {
            commits_before,
            writer_head,
            parent_commit_id,
            parent_frontier_tick,
            pass_global_tick,
            members,
        })
    }

    /// How many of the pass's commits precede this unit in scheduler order.
    pub(crate) const fn commits_before(&self) -> usize {
        self.commits_before
    }

    /// The record under `attempt_sequence`, and the terminal outcomes it
    /// publishes, each with its Attempt coordinate (C016 N2 rule 3).
    pub(crate) fn into_record(
        self,
        attempt_sequence: u64,
    ) -> Result<(AttemptRecordV1, Vec<AttemptOutcomeV1>), EchoOperationArtifactErrorV1> {
        let mut record = AttemptRecordV1 {
            writer_head: self.writer_head,
            parent_commit_id: self.parent_commit_id,
            parent_frontier_tick: self.parent_frontier_tick,
            pass_global_tick: self.pass_global_tick,
            attempt_sequence,
            members: Vec::with_capacity(self.members.len()),
        };
        let mut outcomes = Vec::new();
        for (index, (member, decision, cause)) in self.members.into_iter().enumerate() {
            let index = u32::try_from(index)
                .map_err(|_| invalid_structure("attempt member index exceeds u32"))?;
            let coordinate = EchoOperationActionCoordinateV1::Attempt(record.coordinate(index));
            let arm = match decision {
                None => AttemptArmV1::NoArm(
                    cause
                        .unwrap_or(EchoOperationVoidCauseV1::OperationalLimit)
                        .code(),
                ),
                // Table 67: an evaluated peer of an aborted unit stays
                // pending with its evidence; an aperture stop records
                // nothing.
                Some(EchoOperationNoCommitDecisionV1::Pending(arm)) => AttemptArmV1::Pending(arm),
                Some(EchoOperationNoCommitDecisionV1::ApertureStopAborted) => {
                    AttemptArmV1::NoArm(NO_ARM_APERTURE_STOP_ABORTED)
                }
                Some(EchoOperationNoCommitDecisionV1::KeyDeferral) => {
                    AttemptArmV1::NoArm(NO_ARM_KEY_DEFERRAL)
                }
                Some(decision) => {
                    let ticket_digest = member.ticket_digest.ok_or_else(|| {
                        invalid_structure("a terminal attempt member has no ticket")
                    })?;
                    let (arm, outcome, observation) = terminal_member(decision, coordinate)?;
                    outcomes.push((member.submission_id, outcome, observation));
                    AttemptArmV1::Terminal {
                        arm,
                        ticket_digest,
                        contract: member.contract.clone(),
                    }
                }
            };
            record.members.push(AttemptMemberV1 {
                submission_id: member.submission_id,
                ingress_id: member.ingress_id,
                admission_id: member.admission_id,
                grant_digest: member.grant_digest,
                evaluation_basis_id: member.evaluation_basis_id,
                arm,
            });
        }
        Ok((record, outcomes))
    }
}

/// The terminal arm, published outcome and observation of a member decided
/// terminal in a unit that made no commit, at `coordinate`.
fn terminal_member(
    decision: EchoOperationNoCommitDecisionV1,
    coordinate: EchoOperationActionCoordinateV1,
) -> Result<
    (
        TerminalArmV1,
        EchoOperationActionOutcomeV1,
        Option<crate::AmbyteObservationV1>,
    ),
    EchoOperationArtifactErrorV1,
> {
    Ok(match decision {
        EchoOperationNoCommitDecisionV1::Fixed(mut obstruction) => {
            obstruction.decision_coordinate = Some(Box::new(coordinate));
            (
                TerminalArmV1::Fixed(obstruction.clone()),
                EchoOperationActionOutcomeV1::Obstructed(obstruction),
                None,
            )
        }
        EchoOperationNoCommitDecisionV1::BoundedRead(prepared) => {
            let EchoOperationBoundedReadPreparationV1 { arm, observation } = *prepared;
            (
                TerminalArmV1::BoundedRead(arm.clone()),
                EchoOperationActionOutcomeV1::BoundedRead(Box::new(
                    EchoOperationBoundedReadResultV1 {
                        arm,
                        coordinate: Some(coordinate),
                    },
                )),
                observation,
            )
        }
        EchoOperationNoCommitDecisionV1::Violated(violator) => {
            let EchoOperationActionCoordinateV1::Attempt(coordinate) = coordinate else {
                return Err(invalid_structure("a violator has an Attempt coordinate"));
            };
            let EchoOperationViolatorV1 {
                obstruction,
                violation,
            } = *violator;
            (
                TerminalArmV1::Violation {
                    invocation_id: obstruction.invocation_id.as_hash(),
                    violation: violation.clone(),
                },
                EchoOperationActionOutcomeV1::Violated(Box::new(EchoOperationViolationResultV1 {
                    invocation_id: obstruction.invocation_id,
                    violation,
                    coordinate,
                })),
                None,
            )
        }
        EchoOperationNoCommitDecisionV1::Effect(mut result) => {
            result.coordinate = Some(coordinate);
            let mut arm = result.clone();
            arm.coordinate = None;
            (
                TerminalArmV1::Effect(arm),
                EchoOperationActionOutcomeV1::Effect(result),
                None,
            )
        }
        EchoOperationNoCommitDecisionV1::Pending(_)
        | EchoOperationNoCommitDecisionV1::KeyDeferral
        | EchoOperationNoCommitDecisionV1::ApertureStopAborted => {
            return Err(invalid_structure(
                "a pending member has no terminal outcome",
            ))
        }
    })
}

// ---------------------------------------------------------------------------
// Recovery: re-derivation and the predicates of log-attested arms
// ---------------------------------------------------------------------------

impl EchoOperationBoundedReadResultV1 {
    /// A recovered arm at its coordinate.
    pub(crate) const fn new(
        arm: EchoOperationBoundedReadArmV1,
        coordinate: EchoOperationActionCoordinateV1,
    ) -> Self {
        Self {
            arm,
            coordinate: Some(coordinate),
        }
    }
}

/// Why an invocation's basis does not hold at a deciding parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BasisInvalidity {
    /// The claimed basis is not the deciding parent: commit, frontier tick
    /// and state root are all compared.
    NotExact,
}

/// The exact-basis decision the writer makes for a bounded read, which
/// never takes the dependency-scoped path (ruling C016 V2 and V4; C014 K3
/// step 2). `prepare_operation_through_v1` refuses a bounded read stale
/// exactly when this fails.
pub(crate) fn action_basis_validity_v1(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    deciding: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    origin_corroborated: bool,
) -> Result<(), BasisInvalidity> {
    if invocation.evaluation_basis == deciding
        || (origin_corroborated
            && scoped_action_basis_holds_v1(
                installed,
                invocation,
                deciding.writer_head(),
                deciding.worldline_tick(),
                state,
            ))
    {
        Ok(())
    } else {
        Err(BasisInvalidity::NotExact)
    }
}

/// V5: an aperture stop's address is not in the retained aperture
/// (C016 Table 70). Recovery checks every aperture stop through this.
pub(crate) fn aperture_stop_address_outside_v1(
    aperture: &[NodeKey],
    address: &NodeKey,
) -> Result<(), RecordError> {
    if aperture.contains(address) && enforced(Pred::V5) {
        return Err(RecordError(
            "V5: an aperture stop's address is inside the aperture",
        ));
    }
    Ok(())
}

/// Validates a recorded bounded-read arm of an attempt at its parent and
/// returns the observation of an evaluated arm.
///
/// Tags 6 and 7 are re-derived: the recorded arm must equal the one the
/// writer's function produces at the frozen parent. Tag 5 is attested: V4,
/// the exact-basis decision fails. Tag 8 is attested: V7, its digests are
/// recomputed from the retained invocation; V5, its address is outside the
/// retained aperture; V6, it is the address the plan's read takes on the
/// retained input, which only running the plan shows, so the stop is
/// re-derived and compared.
pub(crate) fn validate_bounded_read_arm(
    recorded: &EchoOperationBoundedReadArmV1,
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    grants: RecordedBoundedReadGrantsV1<'_>,
) -> Result<Option<crate::AmbyteObservationV1>, RecordError> {
    let invocation = EchoOperationInvocation::from_canonical_bytes(canonical_invocation_bytes)
        .map_err(|_| RecordError("a retained invocation does not decode"))?;
    let rederive = || {
        rederive_bounded_read_v1(
            installed,
            canonical_invocation_bytes,
            deciding_basis,
            state,
            policy_id,
            grants,
        )
        .ok_or(RecordError(
            "a bounded read cannot be re-derived at its parent",
        ))
    };
    match recorded {
        EchoOperationBoundedReadArmV1::RefusedStale { .. } => {
            // V4.
            // A bounded read never takes the dependency-scoped path, so no
            // origin evidence can make its stale basis hold.
            if enforced(Pred::V4)
                && action_basis_validity_v1(installed, &invocation, deciding_basis, state, false)
                    .is_ok()
            {
                return Err(RecordError(
                    "V4: a stale refusal's basis holds at its parent",
                ));
            }
            Ok(None)
        }
        EchoOperationBoundedReadArmV1::ReadOutsideAperture {
            invocation_id: recorded_invocation,
            evaluation_basis_id: recorded_basis,
            input_digest,
            aperture_digest: recorded_aperture,
            address,
        } => {
            let aperture = invocation
                .read_aperture()
                .map_or(&[][..], |aperture| aperture.entries());
            // V7.
            if enforced(Pred::V7)
                && (*input_digest
                    != operation_input_digest(
                        invocation.application_input_bytes().unwrap_or_default(),
                    )
                    || *recorded_aperture != self::aperture_digest(aperture))
            {
                return Err(RecordError(
                    "V7: an aperture stop's digests do not recompute",
                ));
            }
            aperture_stop_address_outside_v1(aperture, address)?;
            // V6: the address is the one the plan's read takes, as the
            // writer's own preparation re-derives it at the parent. Only the
            // address is compared here: the digests are V7's, and the
            // identities are the arm's binding to its member, each checked
            // on its own so that each predicate is proved alone (#1372).
            let rederived = match rederive()? {
                EchoOperationPreparationV1::BoundedRead(prepared) => match prepared.arm {
                    EchoOperationBoundedReadArmV1::ReadOutsideAperture {
                        invocation_id,
                        evaluation_basis_id,
                        address,
                        ..
                    } => Some((invocation_id, evaluation_basis_id, address)),
                    _ => None,
                },
                _ => None,
            };
            match rederived {
                Some((invocation_id, evaluation_basis_id, _))
                    if invocation_id != *recorded_invocation
                        || evaluation_basis_id != *recorded_basis =>
                {
                    Err(RecordError(
                        "an aperture stop's identities differ from its re-derivation",
                    ))
                }
                Some((_, _, rederived_address)) if rederived_address == *address => Ok(None),
                _ if !enforced(Pred::V6) => Ok(None),
                _ => Err(RecordError(
                    "V6: an aperture stop's address is not the plan's next read",
                )),
            }
        }
        EchoOperationBoundedReadArmV1::Failed { .. }
        | EchoOperationBoundedReadArmV1::RefusedOutsideKeys { .. } => match rederive()? {
            EchoOperationPreparationV1::BoundedRead(prepared) if prepared.arm == *recorded => {
                Ok(prepared.observation)
            }
            _ => Err(RecordError(
                "a bounded-read record differs from its re-derivation",
            )),
        },
    }
}

/// Validates a recorded fixed arm of an attempt at its parent (rule 5a).
/// The member's admission is re-admitted from its fixed evidence. Tag 4 is
/// re-derived by the writer's preparation at the parent and must give the
/// same cause; tag 2 is attested, and code 2 (`BasisChanged`) requires the
/// exact-basis decision to fail (V2). `origin_corroborated` is the writer's
/// own evidence for a stale origin (dependency-scoped validity, #837),
/// computed by the same function from the reconstructed history.
#[expect(
    clippy::too_many_arguments,
    reason = "recovery re-derives one recorded fixed result from its retained parts"
)]
pub(crate) fn validate_fixed_arm(
    recorded: &EchoOperationObstructionV1,
    installed: &InstalledEchoOperation,
    canonical_invocation_bytes: &[u8],
    deciding_basis: EchoOperationEvaluationBasisV1,
    state: &WorldlineState,
    policy_id: u32,
    grants: RecordedBoundedReadGrantsV1<'_>,
    origin_corroborated: bool,
) -> Result<(), RecordError> {
    let admitted = readmit_recorded_action_v1(
        installed,
        canonical_invocation_bytes,
        recorded.invocation_admission.maximum_budget,
        recorded.invocation_admission.policy_id,
        recorded.invocation_admission.admission_id,
        grants,
    )
    .ok_or(RecordError(
        "a fixed member's admission evidence does not re-admit",
    ))?;
    let code = obstruction_kind_code(recorded.kind);
    match fixed_cause_class(code, recorded.cause) {
        Some(admitted_evaluator::OutcomeClass::Language) => {
            // The writer's own typed preparation at the parent: the
            // recorded code and cause must be the typed cause it gives, and
            // the evidence its projection (flyingrobots/echo#1372).
            let authority = admitted.evaluation_authority.clone();
            let typed = prepare_action_typed_v1(
                Some(installed),
                &admitted,
                deciding_basis,
                state,
                policy_id,
                &authority,
                origin_corroborated,
                &mut admitted_evaluator::ProductionCall,
            );
            let same_cause = matches!(
                typed,
                TypedPreparationV1::FixedCause(cause)
                    if cause.kind() == recorded.kind
                        && ObstructionCauseV1::of(cause) == recorded.cause
            );
            match project_typed_preparation_v1(Some(installed), admitted, typed) {
                EchoOperationPreparationV1::Obstructed(rederived)
                    if same_cause && rederived.has_same_predecision_evidence(recorded) =>
                {
                    Ok(())
                }
                _ => Err(RecordError(
                    "a language-class result differs from its re-derivation",
                )),
            }
        }
        Some(admitted_evaluator::OutcomeClass::Host) => {
            if recorded.kind == EchoOperationObstructionKindV1::BasisChanged
                && enforced(Pred::V2)
                && action_basis_validity_v1(
                    installed,
                    &admitted.invocation,
                    deciding_basis,
                    state,
                    origin_corroborated,
                )
                .is_ok()
            {
                return Err(RecordError(
                    "V2: a basis refusal's basis holds at its parent",
                ));
            }
            Ok(())
        }
        // V1 switched off (a mutation test only).
        _ if !enforced(Pred::V1) => Ok(()),
        _ => Err(RecordError(
            "V1: an obstruction's cause is not of its tag's class",
        )),
    }
}

#[cfg(test)]
#[path = "action_record_tests.rs"]
mod tests;
