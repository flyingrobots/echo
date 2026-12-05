// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns recovery's checks of an abort record's bounded-read
//! members (flyingrobots/echo#1087; ruling C016 N4 rules 1, 5 and 7, Table
//! 70).
//!
//! A violation (tag 9) is attested by the log: recovery checks its grammar
//! (the reader), its bindings (the host) and the validity predicates that
//! need retained data:
//! - V8, class 1: the capability is required by the retained plan and is
//!   the first one missing from the grant the member's admission used,
//!   resolved by the member's grant digest at the record's position;
//! - V10, class 2: site, address and maximum are one read step of the
//!   retained plan on the retained input, and the address is in the retained
//!   aperture. A healthy replay at the parent does not reproduce the breach
//!   (N4 rule 7), but it takes the same read steps up to it;
//! - V13, class 5 code 1: the bound equals the admitted bound `U` of the
//!   installation;
//! - V14, class 6 code 2: the primitive is used by the plan and has no price
//!   in `ambyte-tariff/2`.
//!
//! An evaluated peer held pending (tag 128) is re-derived at the frozen
//! parent by the function the writer calls, and its observation and
//! coverage evidence must equal the re-derivation's.

use super::action_record::RecordError;
use super::admitted_evaluator::{
    AdmittedEvaluator, CompletedEvaluation, EvaluationVerdict, FrozenParent, ProgramResult,
};
use super::bounded_read::ReadCapability;
use super::bounded_read_evaluator::{BoundedReadEvaluator, RecordedRead};
use super::reader_predicate::{enforced, ReaderPredicateV1 as Pred};
use super::*;

/// The primitives a domain program fires, in the oracle's numbering (C016
/// N2 rule 6, class 6 code 2): `Cmp` 3, `Require` 5 and `ReadAtom` 12. C008
/// D6 admits exactly one typed atom read, one comparison and one guard.
const DOMAIN_PRIMITIVES: [u8; 3] = [3, 5, 12];

/// The primitives `ambyte-tariff/2` prices among them: `CMP`, `REQUIRE` and
/// the read's `READ_LOOKUP` and `READ_PER_BYTE` (`tariff_2`).
const TARIFF_2_PRIMITIVES: [u8; 3] = [3, 5, 12];

/// A violation's read does not re-admit under its grant.
const READMIT_REFUSED: &str = "a violator's read does not re-admit under its grant";

/// What recovery holds for one bounded-read member of an abort record.
pub(crate) struct RecordedReadMember<'a> {
    pub(crate) installed: &'a InstalledEchoOperation,
    pub(crate) invocation_bytes: &'a [u8],
    pub(crate) grant_digest: Hash,
    pub(crate) deciding_basis: EchoOperationEvaluationBasisV1,
    pub(crate) state: &'a WorldlineState,
    pub(crate) policy_id: u32,
    pub(crate) grants: RecordedBoundedReadGrantsV1<'a>,
    /// Whether the writer's rule corroborates a stale fixed origin here.
    pub(crate) origin_corroborated: bool,
}

impl RecordedReadMember<'_> {
    fn program(&self) -> Result<&EchoOperationBoundedReadProgramV1, RecordError> {
        match &self.installed.program {
            EchoOperationProgram::BoundedRead(program) => Ok(program),
            _ => Err(RecordError(
                "a bounded read's installation is not a bounded read",
            )),
        }
    }

    /// Whether the member's grant digest is the grant identity its retained
    /// invocation names (C016 Table 69; C009 "Admission"): re-admission
    /// resolves exactly that identity, so a record may carry no other.
    pub(crate) fn digest_is_the_invocations(&self) -> bool {
        EchoOperationInvocation::from_canonical_bytes(self.invocation_bytes)
            .is_ok_and(|invocation| invocation.authority_grant_identity == self.grant_digest)
    }

    /// The retained read re-admitted under the grant its invocation names, as
    /// the writer admitted it before evaluation.
    fn readmit(&self) -> Option<Box<AdmittedEchoOperationInvocation>> {
        readmit_bounded_read_v1(self.installed, self.invocation_bytes, self.grants)
    }

    /// The read steps the retained plan takes on the retained input at the
    /// parent: each read's site, address and maximum.
    fn read_steps(&self) -> Option<Vec<RecordedRead>> {
        let admitted = readmit_bounded_read_v1(self.installed, self.invocation_bytes, self.grants)?;
        let program = self.program().ok()?;
        let evaluator = BoundedReadEvaluator::new(
            program,
            bounded_read_commit::effective_ceilings(program, &admitted),
        );
        let parent = FrozenParent {
            state: self.state,
            basis: self.deciding_basis,
            policy_id: self.policy_id,
        };
        match evaluator.evaluate(&admitted, &parent) {
            Ok(EvaluationVerdict::Complete(CompletedEvaluation {
                result: ProgramResult::BoundedRead(evaluation),
            })) => Some(evaluation.reads),
            _ => None,
        }
    }
}

/// Checks a bounded read's recorded violation against retained data (V8,
/// V10, V13, V14). Classes with no predicate (C016 N4 rule 6) are accepted
/// on their grammar and bindings.
pub(crate) fn validate_bounded_read_violation(
    violation: &EchoOperationViolationV1,
    member: &RecordedReadMember<'_>,
) -> Result<(), RecordError> {
    let program = member.program()?;
    // The writer admits a read against its grant before it evaluates, so a
    // violation is attested only for a read that re-admits under the grant
    // its invocation names (C009 "Recovery"). A V8 digest that does not
    // resolve is refused first, as its own failure.
    if !matches!(
        violation,
        EchoOperationViolationV1::CapabilityNotGranted { .. }
    ) && member.readmit().is_none()
    {
        return Err(RecordError(READMIT_REFUSED));
    }
    match violation {
        EchoOperationViolationV1::CapabilityNotGranted { capability } => {
            // The member's bindings, which V8 needs to be evaluated: they
            // are not V8, so no predicate switch removes them (#1372).
            if !member.digest_is_the_invocations() {
                return Err(RecordError(
                    "a violator's grant digest is not the one its invocation names",
                ));
            }
            let grant = member
                .grants
                .resolve(&member.grant_digest)
                .ok_or(RecordError(
                    "a violator's grant does not resolve at its position",
                ))?;
            if member.readmit().is_none() {
                return Err(RecordError(READMIT_REFUSED));
            }
            let first_missing = program
                .required_capabilities()
                .first_missing_from(grant.read_capabilities())
                .map(|missing| match missing {
                    ReadCapability::ReadAtoms => EchoOperationViolationCapabilityV1::ReadAtoms,
                });
            if first_missing != Some(*capability) && enforced(Pred::V8) {
                return Err(RecordError(
                    "V8: the capability is not the first the grant lacks",
                ));
            }
        }
        EchoOperationViolationV1::AdapterExceededBound {
            site,
            maximum,
            address,
            ..
        } => {
            let invocation = EchoOperationInvocation::from_canonical_bytes(member.invocation_bytes)
                .map_err(|_| RecordError("a retained invocation does not decode"))?;
            let in_aperture = invocation
                .read_aperture()
                .is_some_and(|aperture| aperture.entries().contains(address));
            let is_read_step = member.read_steps().is_some_and(|reads| {
                reads.iter().any(|read| {
                    read.site == *site && read.address == *address && read.maximum == *maximum
                })
            });
            if (!in_aperture || !is_read_step) && enforced(Pred::V10) {
                return Err(RecordError(
                    "V10: an adapter breach is not a read step of the plan in its aperture",
                ));
            }
        }
        EchoOperationViolationV1::ChargeExceedsBound { bound, .. } => {
            if *bound != program.semantic_bound() && enforced(Pred::V13) {
                return Err(RecordError("V13: the bound is not the admitted bound"));
            }
        }
        EchoOperationViolationV1::Unpriced { primitive, .. } => {
            if (!DOMAIN_PRIMITIVES.contains(primitive) || TARIFF_2_PRIMITIVES.contains(primitive))
                && enforced(Pred::V14)
            {
                return Err(RecordError(
                    "V14: the primitive is not one the plan uses and the tariff leaves unpriced",
                ));
            }
        }
        EchoOperationViolationV1::FixedInvariant(_) => {
            return Err(RecordError("a bounded read's violation is a fixed cause"));
        }
        EchoOperationViolationV1::Program { .. }
        | EchoOperationViolationV1::ChargeOverflow
        | EchoOperationViolationV1::BasisMismatch
        | EchoOperationViolationV1::MalformedPlan(_) => {}
    }
    Ok(())
}

/// Re-derives an evaluated peer held pending by an abort (tag 128): its
/// observation and coverage evidence equal those the writer's function gives
/// at the frozen parent.
pub(crate) fn validate_pending_observation(
    observation: &[u8],
    coverage: &[EchoOperationCoverageEntryV1],
    member: &RecordedReadMember<'_>,
) -> Result<(), RecordError> {
    let rederived = rederive_bounded_read_v1(
        member.installed,
        member.invocation_bytes,
        member.deciding_basis,
        member.state,
        member.policy_id,
        member.grants,
    );
    let matches = match rederived {
        Some(EchoOperationPreparationV1::Prepared(prepared)) => {
            coverage.is_empty()
                && prepared
                    .bounded_read_evaluation()
                    .and_then(|evaluation| evaluation.observation().ok())
                    .is_some_and(|rederived| rederived.encode() == observation)
        }
        Some(EchoOperationPreparationV1::BoundedRead(prepared)) => match &prepared.arm {
            EchoOperationBoundedReadArmV1::Failed {
                observation: rederived,
                coverage: rederived_coverage,
                ..
            }
            | EchoOperationBoundedReadArmV1::RefusedOutsideKeys {
                observation: rederived,
                coverage: rederived_coverage,
                ..
            } => rederived == observation && rederived_coverage == coverage,
            EchoOperationBoundedReadArmV1::RefusedStale { .. }
            | EchoOperationBoundedReadArmV1::ReadOutsideAperture { .. } => false,
        },
        _ => false,
    };
    if matches {
        Ok(())
    } else {
        Err(RecordError(
            "a pending observation differs from its re-derivation",
        ))
    }
}
