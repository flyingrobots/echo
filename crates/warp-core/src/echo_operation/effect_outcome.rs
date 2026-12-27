// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the terminal outcome of an effect Action in a Tick
//! (flyingrobots/echo#1258, rulings C019, C021 and C023): what a selected
//! effect's evaluation, derivation and settlement decided, and the charge
//! it reports.
//!
//! The charge is the frame's `ambyte-tariff/3` charge of the authored
//! evaluation (flyingrobots/echo#1263), labelled with the tariff the
//! invocation was admitted under.

use crate::ident::Hash;

use super::{
    EchoOperationActionCoordinateV1, EchoOperationBudgetV1, EchoOperationInvocationAdmissionIdV1,
};

/// An effect's charge in tariff units (the cost standard of 2026-11-29:
/// `C_Echo = C_specified`): the frame's `ambyte-tariff/3` charge
/// (flyingrobots/echo#1263). An overflowed charge refuses the effect as over
/// budget and carries no numeric units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationEffectChargeV2 {
    pub(crate) tariff: String,
    pub(crate) units: Option<u64>,
}

impl EchoOperationEffectChargeV2 {
    /// The tariff the units are counted in.
    #[must_use]
    pub fn tariff(&self) -> &str {
        &self.tariff
    }

    /// Exact tariff units, or `None` when the charge overflowed.
    #[must_use]
    pub const fn units(&self) -> Option<u64> {
        self.units
    }
}

/// Where an effect evaluation refused, before derivation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationEffectEvaluationStageV1 {
    /// The frame could not be opened at the parent, or its footprint law
    /// could not be installed.
    Setup,
    /// The program's evaluation refused.
    Evaluation,
    /// The completed evaluation could not be taken from the frame.
    Completion,
}

impl EchoOperationEffectEvaluationStageV1 {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Setup => 1,
            Self::Evaluation => 2,
            Self::Completion => 3,
        }
    }

    pub(crate) const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Setup),
            2 => Some(Self::Evaluation),
            3 => Some(Self::Completion),
            _ => None,
        }
    }
}

/// The observation a failed authored evaluation keeps (Table 11's
/// complete-language-failure row, flyingrobots/echo#1290): its reads and
/// the intents it staged before it failed, as fixed-size evidence. The
/// charge is on the outcome. The staged intents are never published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EchoOperationEffectFailedObservationV1 {
    pub(crate) reads_digest: Hash,
    pub(crate) staged_digest: Hash,
    pub(crate) staged_count: u32,
}

impl EchoOperationEffectFailedObservationV1 {
    /// The digest of the frame's recorded read footprint, in the same
    /// digest a committed effect's footprint uses.
    #[must_use]
    pub const fn reads_digest(&self) -> Hash {
        self.reads_digest
    }

    /// The digest of the staged intents, in emission order.
    #[must_use]
    pub const fn staged_digest(&self) -> Hash {
        self.staged_digest
    }

    /// How many intents were staged before the failure.
    #[must_use]
    pub const fn staged_count(&self) -> u32 {
        self.staged_count
    }
}

/// An effect evaluation's refusal: its stage, its diagnostic and, for a
/// failure of the authored evaluation itself, its kept observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationEffectEvaluationRefusalV1 {
    pub(crate) stage: EchoOperationEffectEvaluationStageV1,
    pub(crate) detail: String,
    pub(crate) observation: Option<EchoOperationEffectFailedObservationV1>,
}

impl EchoOperationEffectEvaluationRefusalV1 {
    /// Where the evaluation refused.
    #[must_use]
    pub const fn stage(&self) -> EchoOperationEffectEvaluationStageV1 {
        self.stage
    }

    /// The diagnostic, at most 1024 bytes.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The kept observation: present exactly when the stage is
    /// [`EchoOperationEffectEvaluationStageV1::Evaluation`].
    #[must_use]
    pub const fn observation(&self) -> Option<&EchoOperationEffectFailedObservationV1> {
        self.observation.as_ref()
    }
}

/// The kind of an effect derivation's refusal, as the record carries it
/// (one variant per `edict_effects::EffectDerivationKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOperationEffectDerivationKindV1 {
    /// `EchoOperationEffectDerivationKindV1::AuthorityMismatch`.
    AuthorityMismatch,
    /// `EchoOperationEffectDerivationKindV1::OperationUnavailable`.
    OperationUnavailable,
    /// `EchoOperationEffectDerivationKindV1::OriginMismatch`.
    OriginMismatch,
    /// `EchoOperationEffectDerivationKindV1::BasisChanged`.
    BasisChanged,
    /// `EchoOperationEffectDerivationKindV1::BudgetExceeded`.
    BudgetExceeded,
    /// `EchoOperationEffectDerivationKindV1::UnreachableWarp`.
    UnreachableWarp,
    /// `EchoOperationEffectDerivationKindV1::DuplicateEffectTarget`.
    DuplicateEffectTarget,
    /// `EchoOperationEffectDerivationKindV1::SchemaViolation`.
    SchemaViolation,
    /// `EchoOperationEffectDerivationKindV1::IdentityLawViolation`.
    IdentityLawViolation,
    /// `EchoOperationEffectDerivationKindV1::FootprintLawViolation`.
    FootprintLawViolation,
    /// `EchoOperationEffectDerivationKindV1::NodeMissing`.
    NodeMissing,
    /// `EchoOperationEffectDerivationKindV1::PreconditionMismatch`.
    PreconditionMismatch,
    /// `EchoOperationEffectDerivationKindV1::ContentIdentityConflict`.
    ContentIdentityConflict,
    /// `EchoOperationEffectDerivationKindV1::DanglingReference`.
    DanglingReference,
    /// `EchoOperationEffectDerivationKindV1::FootprintMismatch`.
    FootprintMismatch,
}

#[cfg(feature = "trusted_runtime")]
impl From<crate::edict_effects::EffectDerivationKind> for EchoOperationEffectDerivationKindV1 {
    fn from(kind: crate::edict_effects::EffectDerivationKind) -> Self {
        use crate::edict_effects::EffectDerivationKind as Kind;
        match kind {
            Kind::AuthorityMismatch => Self::AuthorityMismatch,
            Kind::OperationUnavailable => Self::OperationUnavailable,
            Kind::OriginMismatch => Self::OriginMismatch,
            Kind::BasisChanged => Self::BasisChanged,
            Kind::BudgetExceeded => Self::BudgetExceeded,
            Kind::UnreachableWarp => Self::UnreachableWarp,
            Kind::DuplicateEffectTarget => Self::DuplicateEffectTarget,
            Kind::SchemaViolation => Self::SchemaViolation,
            Kind::IdentityLawViolation => Self::IdentityLawViolation,
            Kind::FootprintLawViolation => Self::FootprintLawViolation,
            Kind::NodeMissing => Self::NodeMissing,
            Kind::PreconditionMismatch => Self::PreconditionMismatch,
            Kind::ContentIdentityConflict => Self::ContentIdentityConflict,
            Kind::DanglingReference => Self::DanglingReference,
            Kind::FootprintMismatch => Self::FootprintMismatch,
        }
    }
}

/// An effect derivation's refusal: its kind and its diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationEffectDerivationRefusalV1 {
    pub(crate) kind: EchoOperationEffectDerivationKindV1,
    pub(crate) detail: String,
}

impl EchoOperationEffectDerivationRefusalV1 {
    /// The derivation's refusal kind.
    #[must_use]
    pub const fn kind(&self) -> EchoOperationEffectDerivationKindV1 {
        self.kind
    }

    /// The diagnostic, at most 1024 bytes.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Whether this refusal is an invariant violation that aborts its unit
    /// (ruling C021 rule 7, O10): the derived operations differ from their
    /// resolved write set, or the completed evaluation does not match its
    /// producing program, input, parent or owner. Every other kind is a
    /// terminal refusal of the effect alone.
    #[must_use]
    pub const fn is_violation(&self) -> bool {
        matches!(
            self.kind,
            EchoOperationEffectDerivationKindV1::FootprintMismatch
                | EchoOperationEffectDerivationKindV1::OriginMismatch
                | EchoOperationEffectDerivationKindV1::AuthorityMismatch
        )
    }
}

pub(crate) const fn derivation_kind_code(kind: EchoOperationEffectDerivationKindV1) -> u8 {
    match kind {
        EchoOperationEffectDerivationKindV1::AuthorityMismatch => 1,
        EchoOperationEffectDerivationKindV1::OperationUnavailable => 2,
        EchoOperationEffectDerivationKindV1::OriginMismatch => 3,
        EchoOperationEffectDerivationKindV1::BasisChanged => 4,
        EchoOperationEffectDerivationKindV1::BudgetExceeded => 5,
        EchoOperationEffectDerivationKindV1::UnreachableWarp => 6,
        EchoOperationEffectDerivationKindV1::DuplicateEffectTarget => 7,
        EchoOperationEffectDerivationKindV1::SchemaViolation => 8,
        EchoOperationEffectDerivationKindV1::IdentityLawViolation => 9,
        EchoOperationEffectDerivationKindV1::FootprintLawViolation => 10,
        EchoOperationEffectDerivationKindV1::NodeMissing => 11,
        EchoOperationEffectDerivationKindV1::PreconditionMismatch => 12,
        EchoOperationEffectDerivationKindV1::ContentIdentityConflict => 13,
        EchoOperationEffectDerivationKindV1::DanglingReference => 14,
        EchoOperationEffectDerivationKindV1::FootprintMismatch => 15,
    }
}

pub(crate) const fn derivation_kind_of_code(
    code: u8,
) -> Option<EchoOperationEffectDerivationKindV1> {
    Some(match code {
        1 => EchoOperationEffectDerivationKindV1::AuthorityMismatch,
        2 => EchoOperationEffectDerivationKindV1::OperationUnavailable,
        3 => EchoOperationEffectDerivationKindV1::OriginMismatch,
        4 => EchoOperationEffectDerivationKindV1::BasisChanged,
        5 => EchoOperationEffectDerivationKindV1::BudgetExceeded,
        6 => EchoOperationEffectDerivationKindV1::UnreachableWarp,
        7 => EchoOperationEffectDerivationKindV1::DuplicateEffectTarget,
        8 => EchoOperationEffectDerivationKindV1::SchemaViolation,
        9 => EchoOperationEffectDerivationKindV1::IdentityLawViolation,
        10 => EchoOperationEffectDerivationKindV1::FootprintLawViolation,
        11 => EchoOperationEffectDerivationKindV1::NodeMissing,
        12 => EchoOperationEffectDerivationKindV1::PreconditionMismatch,
        13 => EchoOperationEffectDerivationKindV1::ContentIdentityConflict,
        14 => EchoOperationEffectDerivationKindV1::DanglingReference,
        15 => EchoOperationEffectDerivationKindV1::FootprintMismatch,
        _ => return None,
    })
}

/// What a Tick decided for one effect Action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EchoOperationEffectArmV1 {
    /// The derived patch entered the composite Tick.
    Committed {
        /// The digest of the effect's own derived patch.
        patch_digest: Hash,
        /// The digest of its derived footprint.
        footprint_digest: Hash,
        /// The digest of the completed evaluation's observation (its output
        /// bytes), retained internally so recovery can compare the
        /// re-derived observation (flyingrobots/echo#1227). It is not
        /// returned to the submitter.
        observation_digest: Hash,
    },
    /// The derived footprint left the selected keys (ruling C019 rule 4).
    RefusedOutsideKeys {
        /// The first uncovered slot, as a diagnostic.
        detail: String,
    },
    /// The evaluation refused before derivation.
    EvaluationRefused(EchoOperationEffectEvaluationRefusalV1),
    /// The derivation refused, with a kind that is not a violation.
    DerivationRefused(EchoOperationEffectDerivationRefusalV1),
    /// The patch cannot fit under the Tick's operation limit even alone
    /// (ruling C021 rule 6, M1).
    BudgetExceeded {
        /// The patch's operation count.
        operations: u64,
        /// The Tick's operation limit.
        limit: u64,
    },
    /// The installed package changed or left between admission and the
    /// Tick: the effect is refused alone, not its Tick (#1258 review,
    /// finding 2). A terminal host refusal, kept under an abort.
    PackageChanged,
    /// The derivation reported an invariant violation; the unit aborted
    /// (ruling C021 rule 7). Recorded only in an abort record.
    Violated(EchoOperationEffectDerivationRefusalV1),
    /// The invocation's basis is not the deciding parent: refused under the
    /// exact-basis profile before it reserves its keys or is evaluated, and
    /// never rebased (one-admission-path.md, D2 and O4; #1258 review). A
    /// terminal host refusal, kept under an abort.
    RefusedStale {
        /// The basis the invocation claimed.
        evaluation_basis_id: Hash,
    },
}

impl EchoOperationEffectArmV1 {
    /// Whether this arm stays terminal in an aborted unit (ruling C021
    /// rule 7): the violator and the host refusal.
    #[must_use]
    pub const fn is_kept_under_abort(&self) -> bool {
        matches!(
            self,
            Self::Violated(_) | Self::PackageChanged | Self::RefusedStale { .. }
        )
    }
}

/// The admission an effect Action was decided under, retained with its
/// outcome as a fixed obstruction retains it (C016 Table 69): the policy
/// identity, the host's maximum delegated budget and the admission
/// identity. Recovery re-admits the retained invocation against exactly
/// this evidence, so a record cannot name a grant or a budget the host
/// never admitted (#1279 Baker Street F-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EchoOperationEffectAdmissionV1 {
    pub(crate) policy_id: Hash,
    pub(crate) maximum_budget: EchoOperationBudgetV1,
    pub(crate) admission_id: EchoOperationInvocationAdmissionIdV1,
}

/// The terminal result of one effect Action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoOperationEffectResultV1 {
    pub(crate) invocation_id: Hash,
    pub(crate) admission: EchoOperationEffectAdmissionV1,
    pub(crate) arm: EchoOperationEffectArmV1,
    pub(crate) charge: EchoOperationEffectChargeV2,
    pub(crate) coordinate: Option<EchoOperationActionCoordinateV1>,
}

impl EchoOperationEffectResultV1 {
    /// The admitted invocation's identity.
    #[must_use]
    pub const fn invocation_id(&self) -> Hash {
        self.invocation_id
    }

    /// The admission identity the effect was decided under.
    #[must_use]
    pub const fn invocation_admission_id(&self) -> EchoOperationInvocationAdmissionIdV1 {
        self.admission.admission_id
    }

    /// What the Tick decided.
    #[must_use]
    pub const fn arm(&self) -> &EchoOperationEffectArmV1 {
        &self.arm
    }

    /// The charge.
    #[must_use]
    pub const fn charge(&self) -> &EchoOperationEffectChargeV2 {
        &self.charge
    }

    /// Where it was decided: the committing Tick, or the abort record.
    #[must_use]
    pub const fn coordinate(&self) -> Option<EchoOperationActionCoordinateV1> {
        self.coordinate
    }
}
