// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the admitted evaluator of the bounded-read kind
//! `compiler-produced-bounded-read/v1` (flyingrobots/echo#1046; design B2).
//!
//! It runs the kind's one read core (`edict_read::evaluate_with_access`,
//! shared with the standalone evaluator, under the kind's one meter, ruling
//! C011) over the frozen parent, and records each logical read at the
//! accessor: its typed address and whether the atom was present or absent.
//! It reports what the W9 comparison needs: the outcome, the empty proposal,
//! the recorded reads, the semantic charge under `ambyte-tariff/2`
//! (flyingrobots/echo#1053) and the Ambyte observation with its encoding and
//! digest (flyingrobots/echo#1054).
//!
//! Classes (C006 Table 31; C007 "Aperture codes" and M7; C005 B4):
//! - a delivered value, and a missing, wrong-type or too-large read or a
//!   failed guard, are complete results (`Complete`), with their reads;
//! - a read outside the accepted aperture stops before the read attempt
//!   (`Obstructed`, `ReadOutsideAperture`), with no reads;
//! - an adapter delivering more than `M` bytes is `Violated`
//!   (`AdapterExceededBound`, with the read's site and the breach hash of
//!   ruling C016 N2 rule 6), with no reads;
//! - a basis the shared core refuses is `Violated` (`BasisMismatch`, a host
//!   fault: admission refuses a stale basis first), and an input refusal is
//!   `Violated` as a program error (admission and evaluation disagree about
//!   one shared check; C016 N2 rule 6);
//! - an operational limit reached during evaluation is a void attempt
//!   (`Err(InfrastructureFault)`), with no reads.
//!
//! - a plan that needs a capability the admitted grant lacks is `Violated`
//!   (`CapabilityNotGranted`) before any step, with no reads (C009,
//!   "Evaluation"; flyingrobots/echo#1082).
//!
//! The charge-above-bound check (F5) and the charge overflow are decided on
//! the completed run by `bounded_read_commit::dispose`, which holds the
//! admitted bound `U`.
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "preparation dispatches the bounded-read kind in flyingrobots/echo#1047"
    )
)]

use super::admitted_evaluator::{
    AdmittedEvaluator, CompletedEvaluation, EvaluationVerdict, FrozenParent, HostObstruction,
    InfrastructureFault, InvariantDiagnostic, ProgramResult,
};
use super::bounded_read::ReadCapability;
use super::{
    AdmittedEchoOperationInvocation, EchoOperationBoundedReadCeilingsV1,
    EchoOperationBoundedReadProgramV1,
};
use crate::edict_pure::evaluate::Meter;
use crate::edict_pure::model::Predicate;

// `ambyte-tariff/2`'s prices: the one copy in Echo, the table the bound
// calculation uses too, so charge and bound cannot disagree on a price.
use crate::edict_pure::{EvaluationError, EvaluationLimits};
use crate::edict_read::{
    self, Material, NodeAtomAccess, Outgoing, ReadBasis, ReadError, ReadLimits, ReadObstruction,
};
use crate::{
    AmbyteFailureCode, AmbyteFailureOccurrence, AmbyteInstanceIdentity, AmbyteObservationV1,
    AmbyteOutcome, AmbyteReadDependency, AmbyteTypedAddress, AmbyteValue,
};
use crate::{NodeKey, OutgoingEdgeRange, TypeId, WorldlineState};
use echo_edict_canonical::{decode_canonical_cbor_v1, CanonicalValueV1};
use echo_edict_semantic_bound::tariff_2;

/// Where an admitted evaluation reads atoms. Production reads the frozen
/// parent; a test can substitute a port that misbehaves.
pub(crate) trait AtomStore {
    /// One typed atom read, in the specification's check order.
    fn atom(
        &self,
        node: NodeKey,
        expected: TypeId,
        max_bytes: u64,
    ) -> Result<&[u8], ReadObstruction>;
}

impl AtomStore for WorldlineState {
    fn atom(
        &self,
        node: NodeKey,
        expected: TypeId,
        max_bytes: u64,
    ) -> Result<&[u8], ReadObstruction> {
        edict_read::stored_atom(self, node, expected, max_bytes)
    }
}

/// Whether a recorded read found an atom at its typed address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadDependency {
    /// `atom_absent(address)`: no store, node or attachment (C006 Table 31,
    /// `missing`).
    Absent,
    /// `atom(address)`: something is stored there. `delivered` is the
    /// logical payload length `n` when the value was delivered, and 0 for a
    /// `wrong_type` or `too_large` read, which delivers nothing.
    Present {
        /// Bytes delivered to the program.
        delivered: u64,
    },
}

/// One logical read, recorded at the accessor in the order the program made
/// it. Two reads of one address are two records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordedRead {
    /// The node the read addressed.
    pub(crate) address: NodeKey,
    /// The atom type the read required.
    pub(crate) atom_type: TypeId,
    /// The read's admitted maximum `M`.
    pub(crate) maximum: u64,
    /// What the read found.
    pub(crate) dependency: ReadDependency,
    /// The read's Ambyte plan site (see [`RecordingAccess::next_site`]).
    pub(crate) site: u64,
}

/// One requirement that fired, recorded at the accessor in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordedRequirement {
    /// The Ambyte plan site of the guard; its comparison is the site before.
    pub(crate) guard_site: u64,
    /// Whether the predicate is one comparison, the only requirement shape
    /// with an Ambyte translation (one `cmp`, then one `require`).
    pub(crate) one_comparison: bool,
    /// Whether the requirement held.
    pub(crate) held: bool,
}

/// Why a complete evaluation has no Ambyte observation. Never a language
/// result. Ruling C015 puts a program that reaches one of these outside the
/// domain, to be refused at installation; installation does not check that
/// yet (flyingrobots/echo#1210), so a caller must classify this refusal
/// before settlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObservationUnavailable {
    /// The program's output is not a canonical `Bytes` value.
    OutputNotBytes,
    /// A requirement's predicate is not one comparison.
    RequirementNotOneComparison,
    /// A failure with no recorded event that failed.
    NoFailingEvent,
    /// The charge overflows `u64` (the meter violation of spec Section 4.3).
    ChargeUnavailable,
}

/// A language failure of a bounded read (C006 Table 31), with the authored
/// coordinate that is host evidence, not part of the observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReadFailure {
    /// Ambyte `missing`.
    Missing { coordinate: String },
    /// Ambyte `wrong_type`: not an atom, or an atom of another type.
    WrongType { coordinate: String },
    /// Ambyte `too_large`: an atom of the right type longer than `M`.
    TooLarge { coordinate: String },
    /// An authored `require` that did not hold.
    Guard { coordinate: String },
}

/// The outcome of a complete bounded-read evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundedReadOutcome {
    /// The program's canonical output bytes.
    Value(Vec<u8>),
    /// A language failure.
    Failed(ReadFailure),
}

/// A complete bounded-read evaluation: what W9 compares, apart from the
/// charge and the observation's encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundedReadEvaluation {
    pub(crate) outcome: BoundedReadOutcome,
    /// The ordered proposal. A bounded read proposes nothing: it is empty.
    pub(crate) proposal: Vec<()>,
    /// Every logical read, in order, at its actual typed address.
    pub(crate) reads: Vec<RecordedRead>,
    /// Every requirement that fired, in order.
    pub(crate) requirements: Vec<RecordedRequirement>,
    /// Echo's internal counters after a delivered value; `None` after a
    /// language failure, whose run stops with an error. Operational, never
    /// the semantic charge.
    pub(crate) internal: Option<InternalCounters>,
}

/// The operational counters of one completed run (steps and allocation of
/// the kind's meter; read count and read bytes of the core's usage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InternalCounters {
    pub(crate) steps: u64,
    pub(crate) allocated_bytes: u64,
    pub(crate) reads: u64,
    pub(crate) read_bytes: u64,
}

impl BoundedReadEvaluation {
    /// The semantic charge `C` of this run under `ambyte-tariff/2` (spec
    /// Section 3.6, Table 6b; E-ReadAtom), counted at the semantic events
    /// that fired: each read `a + b*n` (`n = 0` when it delivered nothing),
    /// each requirement one comparison and one guard. Events after a failure
    /// never fired, so they are not charged. Echo's step, read-byte and
    /// allocation meters are internal limits and never enter it. `None` on
    /// overflow, or for a requirement that is not one comparison, which has
    /// no price.
    pub(crate) fn semantic_charge(&self) -> Option<u64> {
        let reads = self.reads.iter().try_fold(0_u64, |total, read| {
            let delivered = match read.dependency {
                ReadDependency::Absent => 0,
                ReadDependency::Present { delivered } => delivered,
            };
            let price = tariff_2::READ_LOOKUP
                .checked_add(tariff_2::READ_PER_BYTE.checked_mul(delivered)?)?;
            total.checked_add(price)
        })?;
        self.requirements
            .iter()
            .try_fold(reads, |total, requirement| {
                requirement.one_comparison.then_some(())?;
                total.checked_add(tariff_2::CMP.checked_add(tariff_2::REQUIRE)?)
            })
    }

    /// The tariff [`Self::semantic_charge`] is counted in.
    pub(crate) const fn tariff() -> &'static str {
        tariff_2::IDENTIFIER
    }

    /// The charge of [`Self::observation`], with the same errors in the same
    /// order, without building it: a disposal only compares the charge with
    /// the admitted bound. A read's output is a canonical byte string, so its
    /// type check is the major type.
    pub(crate) fn observation_charge(&self) -> Result<u64, ObservationUnavailable> {
        if self.requirements.iter().any(|r| !r.one_comparison) {
            return Err(ObservationUnavailable::RequirementNotOneComparison);
        }
        let charge = self
            .semantic_charge()
            .ok_or(ObservationUnavailable::ChargeUnavailable)?;
        match &self.outcome {
            // The output is a canonical byte string (major type 2).
            BoundedReadOutcome::Value(output) => {
                if !matches!(output.first(), Some(0x40..=0x5f)) {
                    return Err(ObservationUnavailable::OutputNotBytes);
                }
            }
            BoundedReadOutcome::Failed(failure) => {
                self.failing_site(failure)
                    .ok_or(ObservationUnavailable::NoFailingEvent)?;
            }
        }
        Ok(charge)
    }

    /// The plan site of a run's failing event, if it has one.
    fn failing_site(&self, failure: &ReadFailure) -> Option<u64> {
        match failure {
            ReadFailure::Guard { .. } => self
                .requirements
                .last()
                .filter(|r| !r.held)
                .map(|r| r.guard_site),
            // The run stops at its first failure, so the failing event is
            // the last read recorded.
            _ => self.reads.last().map(|read| read.site),
        }
    }

    /// The Ambyte observation of this complete run with semantic charge
    /// [`Self::semantic_charge`] (spec Section 4.1 with TA-Obs). The authored coordinate and
    /// Echo's runtime failure tag are host evidence and do not enter it.
    pub(crate) fn observation(&self) -> Result<AmbyteObservationV1, ObservationUnavailable> {
        // The shape first: an unpriced requirement is not a charge overflow.
        if self.requirements.iter().any(|r| !r.one_comparison) {
            return Err(ObservationUnavailable::RequirementNotOneComparison);
        }
        let charge = self
            .semantic_charge()
            .ok_or(ObservationUnavailable::ChargeUnavailable)?;
        let outcome = match &self.outcome {
            BoundedReadOutcome::Value(output) => match decode_canonical_cbor_v1(output) {
                Ok(CanonicalValueV1::Bytes(bytes)) => {
                    AmbyteOutcome::Value(AmbyteValue::Bytes(bytes))
                }
                _ => return Err(ObservationUnavailable::OutputNotBytes),
            },
            BoundedReadOutcome::Failed(failure) => {
                // The run stops at its first failure, so the failing event is
                // the last one of its kind that was recorded.
                let read_site = self.reads.last().map(|read| read.site);
                let (site, code) = match failure {
                    ReadFailure::Missing { .. } => (read_site, AmbyteFailureCode::Missing),
                    ReadFailure::WrongType { .. } => (read_site, AmbyteFailureCode::WrongType),
                    ReadFailure::TooLarge { .. } => (read_site, AmbyteFailureCode::TooLarge),
                    ReadFailure::Guard { .. } => (
                        self.requirements
                            .last()
                            .filter(|r| !r.held)
                            .map(|r| r.guard_site),
                        AmbyteFailureCode::Require,
                    ),
                };
                let site = site.ok_or(ObservationUnavailable::NoFailingEvent)?;
                AmbyteOutcome::Failure(AmbyteFailureOccurrence::new(
                    AmbyteInstanceIdentity::top_level(site),
                    code,
                ))
            }
        };
        let reads = self.reads.iter().map(|read| {
            let address = AmbyteTypedAddress::new(
                read.address.warp_id.0,
                read.address.local_id.0,
                read.atom_type.0,
            );
            match read.dependency {
                ReadDependency::Absent => AmbyteReadDependency::AtomAbsent(address),
                ReadDependency::Present { .. } => AmbyteReadDependency::Atom(address),
            }
        });
        Ok(AmbyteObservationV1::new(outcome, reads, charge))
    }
}

/// A bounded read's host obstruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundedReadObstruction {
    /// A read of a node outside the accepted aperture, stopped before the
    /// read attempt (C007, "Aperture codes"; class H).
    ReadOutsideAperture { address: NodeKey },
}

/// A bounded read's invariant violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundedReadViolation {
    /// The plan needs a capability the admitted grant lacks: reported before
    /// any step, with charge 0, no reads and no proposal (C009,
    /// "Evaluation"; C006 layer 1; C014 K3 step 4).
    CapabilityNotGranted { capability: ReadCapability },
    /// The atom port delivered more than the read's maximum `M` (tariff
    /// record, "Reads that deliver nothing"; C006), at the read's plan site,
    /// with the breach hash of the delivered bytes (C016 N2 rule 6).
    AdapterExceededBound {
        site: u64,
        address: NodeKey,
        delivered: u64,
        maximum: u64,
        breach_hash: crate::Hash,
    },
    /// F5: the completed charge exceeds the admitted bound `U` (spec
    /// Section 4.3; C005).
    ChargeExceedsBound { charge: u64, bound: u64 },
    /// The semantic charge overflows `u64` (spec Section 4.3).
    ChargeOverflow,
    /// The basis given to the evaluator is not the invocation's (spec
    /// Section 4.3, `BasisMismatch`): a host fault after admission.
    BasisMismatch,
    /// The installed program or the invocation failed a check that
    /// installation or admission should have made impossible.
    Program(EvaluationError),
}

/// The operational limit an evaluation reached (C005, Table 27, row 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OperationalLimit {
    Steps,
    AllocatedBytes,
    OutputBytes,
    HostAllocation,
    Reads,
    ReadBytes,
}

/// Why the shared core stopped, as the recording access reports it.
#[derive(Debug)]
enum Stop {
    Read(ReadError),
    AdapterExceededBound {
        site: u64,
        address: NodeKey,
        delivered: u64,
        maximum: u64,
        breach_hash: crate::Hash,
    },
}

impl From<ReadError> for Stop {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

impl From<EvaluationError> for Stop {
    fn from(error: EvaluationError) -> Self {
        Self::Read(ReadError::Evaluation(error))
    }
}

/// The access the shared core reads through: the accepted aperture over an
/// atom store, recording each read attempt.
struct RecordingAccess<'a, S: AtomStore + ?Sized> {
    store: &'a S,
    aperture: &'a [NodeKey],
    basis: ReadBasis,
    reads: Vec<RecordedRead>,
    requirements: Vec<RecordedRequirement>,
    /// The next Ambyte plan site. Sites are numbered in execution order, as
    /// the specification numbers the retained program (Appendix A.1, Table
    /// 15: read 1, comparison 2, guard 3): a read takes one site, a
    /// requirement two. The program is straight-line, so firing order is
    /// execution order. Starts at 1.
    next_site: u64,
}

impl<S: AtomStore + ?Sized> RecordingAccess<'_, S> {
    fn take_sites(&mut self, count: u64) -> u64 {
        let first = self.next_site;
        self.next_site = first.saturating_add(count);
        first
    }
}

impl<S: AtomStore + ?Sized> NodeAtomAccess for RecordingAccess<'_, S> {
    type Error = Stop;

    fn basis(&self) -> ReadBasis {
        self.basis
    }

    fn contains(&self, node: NodeKey) -> bool {
        self.aperture.binary_search(&node).is_ok()
    }

    fn atom(
        &mut self,
        node: NodeKey,
        expected: TypeId,
        max_bytes: u64,
        _meter: &mut Meter,
    ) -> Result<Result<&[u8], ReadObstruction>, Self::Error> {
        let found = self.store.atom(node, expected, max_bytes);
        let dependency = match &found {
            Err(ReadObstruction::Missing) => ReadDependency::Absent,
            Err(_) => ReadDependency::Present { delivered: 0 },
            Ok(bytes) => {
                let delivered = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                if delivered > max_bytes {
                    // The site the read would take (Appendix A.1 numbering).
                    return Err(Stop::AdapterExceededBound {
                        site: self.next_site,
                        address: node,
                        delivered,
                        maximum: max_bytes,
                        breach_hash: super::action_record::adapter_breach_hash(bytes),
                    });
                }
                ReadDependency::Present { delivered }
            }
        };
        let site = self.take_sites(1);
        self.reads.push(RecordedRead {
            address: node,
            atom_type: expected,
            maximum: max_bytes,
            dependency,
            site,
        });
        Ok(found)
    }

    fn scan_ceiling(&self) -> u64 {
        0
    }

    fn requirement(&mut self, predicate: &Predicate, held: bool) {
        let comparison_site = self.take_sites(2);
        self.requirements.push(RecordedRequirement {
            guard_site: comparison_site.saturating_add(1),
            one_comparison: matches!(predicate, Predicate::Compare { .. }),
            held,
        });
    }

    // Installation refuses a package that declares graph reads (C006), so an
    // installed program of this kind never reaches the two graph accessors.
    fn outgoing(
        &mut self,
        _range: OutgoingEdgeRange,
        _source_type: Option<TypeId>,
        _allowance: u64,
        _meter: &mut Meter,
    ) -> Result<Outgoing, Self::Error> {
        Err(EvaluationError::InvalidArtifact.into())
    }

    fn material(
        &mut self,
        _node: NodeKey,
        _referrer: Option<TypeId>,
        _max_bytes: u64,
        _meter: &mut Meter,
    ) -> Result<Material<'_>, Self::Error> {
        Err(EvaluationError::InvalidArtifact.into())
    }
}

/// `compiler-produced-bounded-read/v1` behind the common evaluator.
pub(crate) struct BoundedReadEvaluator<'a, S: AtomStore + ?Sized = WorldlineState> {
    program: &'a EchoOperationBoundedReadProgramV1,
    ceilings: EchoOperationBoundedReadCeilingsV1,
    store: Option<&'a S>,
}

impl<'a> BoundedReadEvaluator<'a> {
    /// An evaluator that reads the frozen parent, under the installed
    /// operation's effective ceilings.
    pub(crate) const fn new(
        program: &'a EchoOperationBoundedReadProgramV1,
        ceilings: EchoOperationBoundedReadCeilingsV1,
    ) -> Self {
        Self {
            program,
            ceilings,
            store: None,
        }
    }
}

#[cfg(test)]
impl<'a, S: AtomStore + ?Sized> BoundedReadEvaluator<'a, S> {
    /// An evaluator that reads `store` instead of the frozen parent.
    pub(crate) const fn reading(
        program: &'a EchoOperationBoundedReadProgramV1,
        ceilings: EchoOperationBoundedReadCeilingsV1,
        store: &'a S,
    ) -> Self {
        Self {
            program,
            ceilings,
            store: Some(store),
        }
    }
}

impl<S: AtomStore + ?Sized> BoundedReadEvaluator<'_, S> {
    fn limits(&self) -> ReadLimits {
        ReadLimits {
            evaluation: EvaluationLimits {
                max_package_bytes: usize::MAX,
                max_input_bytes: usize::MAX,
                max_steps: self.ceilings.steps(),
                max_allocated_bytes: self.ceilings.allocated_bytes(),
                max_output_bytes: self.ceilings.output_bytes(),
            },
            max_reads: self.ceilings.reads(),
            max_read_bytes: self.ceilings.read_bytes(),
        }
    }

    fn run(
        &self,
        store: &S,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        // C014 K3 step 4; C009 "Evaluation"; C006 layer 1: before any step,
        // a plan that needs a capability the admitted grant lacks is the
        // violation `CapabilityNotGranted`, with no reads and no proposal.
        if let Some(capability) = self
            .program
            .required_capabilities()
            .first_missing_from(admitted.read_capabilities())
        {
            return Ok(violated(BoundedReadViolation::CapabilityNotGranted {
                capability,
            }));
        }
        let invocation = &admitted.invocation;
        let (Some(aperture), Some(input)) = (
            invocation.read_aperture(),
            invocation.application_input_bytes.as_deref(),
        ) else {
            return Ok(violated(BoundedReadViolation::Program(
                EvaluationError::InvalidInput,
            )));
        };
        let basis = parent.basis;
        let mut access = RecordingAccess {
            store,
            aperture: aperture.entries(),
            basis: ReadBasis::from_parts(
                basis.writer_head().worldline_id,
                basis.worldline_tick(),
                basis.state_root(),
            ),
            reads: Vec::new(),
            requirements: Vec::new(),
            next_site: 1,
        };
        let result = edict_read::evaluate_with_access(
            self.program.package_bytes(),
            self.program.package_digest(),
            input,
            self.limits(),
            &mut access,
        );
        let reads = access.reads;
        let requirements = access.requirements;
        let complete = |outcome, internal| {
            EvaluationVerdict::Complete(CompletedEvaluation {
                result: ProgramResult::BoundedRead(BoundedReadEvaluation {
                    outcome,
                    proposal: Vec::new(),
                    reads,
                    requirements,
                    internal,
                }),
            })
        };
        match result {
            Ok(result) => Ok(complete(
                BoundedReadOutcome::Value(result.output),
                Some(InternalCounters {
                    steps: result.steps,
                    allocated_bytes: result.allocated_bytes,
                    reads: result.reads,
                    read_bytes: result.read_bytes,
                }),
            )),
            Err(Stop::AdapterExceededBound {
                site,
                address,
                delivered,
                maximum,
                breach_hash,
            }) => Ok(violated(BoundedReadViolation::AdapterExceededBound {
                site,
                address,
                delivered,
                maximum,
                breach_hash,
            })),
            Err(Stop::Read(error)) => classify(error).map(|class| match class {
                Class::Failed(failure) => complete(BoundedReadOutcome::Failed(failure), None),
                Class::Obstructed(obstruction) => {
                    EvaluationVerdict::Obstructed(HostObstruction::BoundedRead(obstruction))
                }
                Class::Violated(violation) => violated(violation),
            }),
        }
    }
}

impl<S: AtomStore + ?Sized> AdmittedEvaluator for BoundedReadEvaluator<'_, S> {
    fn evaluate(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        match self.store {
            Some(store) => self.run(store, admitted, parent),
            None => self.run_frozen(admitted, parent),
        }
    }
}

impl<S: AtomStore + ?Sized> BoundedReadEvaluator<'_, S> {
    fn run_frozen(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        BoundedReadEvaluator::<WorldlineState> {
            program: self.program,
            ceilings: self.ceilings,
            store: None,
        }
        .run(parent.state, admitted, parent)
    }
}

fn violated(violation: BoundedReadViolation) -> EvaluationVerdict {
    EvaluationVerdict::Violated(InvariantDiagnostic::BoundedRead(violation))
}

enum Class {
    Failed(ReadFailure),
    Obstructed(BoundedReadObstruction),
    Violated(BoundedReadViolation),
}

/// The class of a stop of the shared core.
fn classify(error: ReadError) -> Result<Class, InfrastructureFault> {
    let limit = |limit| Err(InfrastructureFault::OperationalLimit(limit));
    match error {
        ReadError::Obstructed { coordinate, cause } => Ok(Class::Failed(match cause {
            ReadObstruction::Missing => ReadFailure::Missing { coordinate },
            ReadObstruction::AtomRequired | ReadObstruction::TypeMismatch => {
                ReadFailure::WrongType { coordinate }
            }
            ReadObstruction::AtomTooLarge => ReadFailure::TooLarge { coordinate },
            ReadObstruction::Guard => ReadFailure::Guard { coordinate },
        })),
        ReadError::OutsideAperture(address) => Ok(Class::Obstructed(
            BoundedReadObstruction::ReadOutsideAperture { address },
        )),
        ReadError::ReadCountExceeded => limit(OperationalLimit::Reads),
        ReadError::ReadBytesExceeded => limit(OperationalLimit::ReadBytes),
        ReadError::Evaluation(error) => match error {
            EvaluationError::StepBudgetExceeded => limit(OperationalLimit::Steps),
            EvaluationError::AllocationBudgetExceeded => limit(OperationalLimit::AllocatedBytes),
            EvaluationError::OutputBudgetExceeded => limit(OperationalLimit::OutputBytes),
            EvaluationError::HostAllocationFailed => limit(OperationalLimit::HostAllocation),
            // Every other error, an input refusal included (admission runs
            // the shared input check first), is a violation (C016 N2 rule 6).
            other => Ok(Class::Violated(BoundedReadViolation::Program(other))),
        },
        // Admission refuses a stale basis, so the core meeting one is a host
        // fault (C016 N2 rule 6, class 6 code 1).
        ReadError::BasisMismatch => Ok(Class::Violated(BoundedReadViolation::BasisMismatch)),
        // Installation refuses graph reads, and admission validates the
        // aperture's form.
        ReadError::InvalidAperture
        | ReadError::OutsideGraphAperture(_)
        | ReadError::GraphObstructed { .. } => Ok(Class::Violated(BoundedReadViolation::Program(
            EvaluationError::InvalidArtifact,
        ))),
    }
}

#[cfg(test)]
pub(crate) mod tests;
