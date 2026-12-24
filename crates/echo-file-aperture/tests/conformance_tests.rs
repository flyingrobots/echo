// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The in-memory reference passes every shared case of the contract, and
//! every case can fail.

use echo_file_aperture::conformance::{
    cases, failures, skipped, Case, CaseFile, CaseGrant, Subject,
};
use echo_file_aperture::{
    CausalSiteId, FileAperture, FileApertureError, FileApertureIncarnation, FileBasisToken,
    FileBindingFailure, FileBindingScope, FileCapabilityRef, FileContentDecision,
    FileContentDigest, FileContentIntentReceipt, FileContentProjection, FileContentProposal,
    FileContentRevision, FileContractVersion, FileDiscoveryError, FileEvidence, FileEvidenceGap,
    FileName, FileNameBasisToken, FileNameGeneration, FileNameReadError, FileNameReading,
    FileNameTarget, FileObstructionReason, FileOperationId, FileProposalError, FileReadError,
    FileReadingKey, FileRuntimeEvidence, FileSessionAuthority, FileSessionError, FileSessionId,
    FileSessionLimits, FileSiteBinding, FileSiteId, HostFileIdentity, HostFileSnapshot,
    InMemoryFileAperture,
};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::num::NonZeroU64;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
/// A capability the reference of these tests is not bound to.
const UNGRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);
const INCARNATION: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);

/// The in-memory reference, bound to [`CAPABILITY`].
struct Reference;

/// The in-memory reference as it is when nobody binds it.
struct Unbound;

impl Subject for Unbound {
    type Aperture = InMemoryFileAperture;

    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<InMemoryFileAperture, Box<dyn Error>> {
        filled(
            InMemoryFileAperture::with_session_limits(SCOPE, INCARNATION, limits),
            files,
        )
    }

    fn open_granted(
        &self,
        _: &[CaseFile],
        _: FileSessionLimits,
        _: &CaseGrant,
    ) -> Result<Option<InMemoryFileAperture>, Box<dyn Error>> {
        Ok(None)
    }

    fn capability(&self) -> FileCapabilityRef {
        CAPABILITY
    }

    /// It decides a proposal under any capability.
    fn ungranted(&self) -> Option<FileCapabilityRef> {
        None
    }
}

/// `aperture`, holding `files`.
fn filled(
    mut aperture: InMemoryFileAperture,
    files: &[CaseFile],
) -> Result<InMemoryFileAperture, Box<dyn Error>> {
    for file in files {
        let host_site = file.identity.site_id()?;
        aperture.declare_binding(FileSiteBinding {
            scope: SCOPE,
            host_site,
            causal_site: CausalSiteId::from_bytes(host_site.as_bytes().map(|byte| !byte)),
        })?;
        aperture.observe(HostFileSnapshot::new(
            file.identity.clone(),
            file.bytes.clone(),
        )?)?;
    }
    Ok(aperture)
}

impl Subject for Reference {
    type Aperture = InMemoryFileAperture;

    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<InMemoryFileAperture, Box<dyn Error>> {
        filled(
            InMemoryFileAperture::with_session_limits(SCOPE, INCARNATION, limits)
                .bound_to(CAPABILITY),
            files,
        )
    }

    /// The reference holds no policy on reads.
    fn open_granted(
        &self,
        _: &[CaseFile],
        _: FileSessionLimits,
        _: &CaseGrant,
    ) -> Result<Option<InMemoryFileAperture>, Box<dyn Error>> {
        Ok(None)
    }

    fn capability(&self) -> FileCapabilityRef {
        CAPABILITY
    }

    fn ungranted(&self) -> Option<FileCapabilityRef> {
        Some(UNGRANTED)
    }
}

#[test]
fn the_reference_passes_every_case() {
    assert_eq!(failures(&Reference), []);
    assert_eq!(failures(&Unbound), []);
}

/// The reference behind a policy on reads, and the ways to get one wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    /// The policy the contract asks for.
    Kept,
    /// Anybody may discover what the grant covers.
    LetsAnybodyDiscover,
    /// The authority to read content is taken for the authority to discover.
    TakesReadingForDiscovering,
    /// The authority to discover is taken for the authority to read content.
    TakesDiscoveringForReading,
    /// The grant is taken to cover every site.
    IgnoresWhatTheGrantCovers,
    /// A caller that may read content and not discover is told of an absence.
    TellsAReaderOfAnAbsence,
    /// Nobody is told of an absence.
    DeniesEveryAbsence,
    /// A caller that may discover is not told that the content is withheld.
    HidesThatTheContentIsWithheld,
    /// An absence is answered as an aperture without a policy does.
    CallsAnAbsenceUnresolved,
    /// A name is read for anybody.
    ReadsANameForAnybody,
    /// The authority to read content is taken for the authority to discover a
    /// name.
    TakesReadingForDiscoveringAName,
    /// A caller that may read content and not discover is told that a site
    /// has more than one binding.
    TellsAReaderOfAnAmbiguity,
    /// A caller that may read content and not discover is told that a
    /// binding names a causal site that holds nothing.
    TellsAReaderOfAnEmptyBinding,
    /// A caller that may discover is told that such a site is unresolved and
    /// not that it is absent.
    CallsAnEmptyBindingUnresolved,
}

/// The policies that are wrong only about a site whose binding cannot be
/// used. No shared case has such a site, so none fails for them.
const WRONG_ABOUT_A_BINDING: &[Policy] = &[
    Policy::TellsAReaderOfAnAmbiguity,
    Policy::TellsAReaderOfAnEmptyBinding,
    Policy::CallsAnEmptyBindingUnresolved,
];

/// The policy the contract asks for, and the wrong ones a shared case fails.
const POLICIES: &[Policy] = &[
    Policy::Kept,
    Policy::LetsAnybodyDiscover,
    Policy::TakesReadingForDiscovering,
    Policy::TakesDiscoveringForReading,
    Policy::IgnoresWhatTheGrantCovers,
    Policy::TellsAReaderOfAnAbsence,
    Policy::DeniesEveryAbsence,
    Policy::HidesThatTheContentIsWithheld,
    Policy::CallsAnAbsenceUnresolved,
    Policy::ReadsANameForAnybody,
    Policy::TakesReadingForDiscoveringAName,
];

/// The reference, held by a caller with some authority to read.
struct Guarded {
    policy: Policy,
    inner: InMemoryFileAperture,
    discover: bool,
    read_content: bool,
    /// The sites the authority covers, or every one.
    covers: Option<BTreeSet<FileSiteId>>,
}

impl Subject for Policy {
    type Aperture = Guarded;

    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<Guarded, Box<dyn Error>> {
        Ok(Guarded {
            policy: *self,
            inner: Reference.open(files, limits)?,
            discover: true,
            read_content: true,
            covers: None,
        })
    }

    fn open_granted(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
        grant: &CaseGrant,
    ) -> Result<Option<Guarded>, Box<dyn Error>> {
        let covers = grant.covers.iter().map(HostFileIdentity::site_id);
        Ok(Some(Guarded {
            discover: grant.discover,
            read_content: grant.read_content,
            covers: Some(covers.collect::<Result<_, _>>()?),
            ..self.open(files, limits)?
        }))
    }

    fn capability(&self) -> FileCapabilityRef {
        CAPABILITY
    }

    fn ungranted(&self) -> Option<FileCapabilityRef> {
        Some(UNGRANTED)
    }
}

impl Guarded {
    fn covers(&self, site_id: FileSiteId) -> bool {
        self.policy == Policy::IgnoresWhatTheGrantCovers
            || self
                .covers
                .as_ref()
                .is_none_or(|covers| covers.contains(&site_id))
    }

    fn may_discover(&self, site_id: FileSiteId) -> bool {
        let may = match self.policy {
            Policy::LetsAnybodyDiscover => true,
            Policy::TakesReadingForDiscovering => self.discover || self.read_content,
            _ => self.discover,
        };
        may && self.covers(site_id)
    }

    fn may_read(&self, site_id: FileSiteId) -> bool {
        let may = match self.policy {
            Policy::TakesDiscoveringForReading => self.discover || self.read_content,
            _ => self.read_content,
        };
        may && self.covers(site_id)
    }

    /// The answer for a site that does not resolve, to a caller that may
    /// discover it.
    fn not_there(&self, failure: FileBindingFailure) -> FileDiscoveryError {
        match (self.policy, failure) {
            (Policy::DeniesEveryAbsence, _) => FileDiscoveryError::Denied,
            (Policy::CallsAnAbsenceUnresolved, _)
            | (Policy::CallsAnEmptyBindingUnresolved, FileBindingFailure::Invalid)
            | (_, FileBindingFailure::Ambiguous) => FileDiscoveryError::Unresolved(failure),
            (_, FileBindingFailure::Missing | FileBindingFailure::Invalid) => {
                FileDiscoveryError::Absent
            }
        }
    }
}

impl FileAperture for Guarded {
    fn open_session(&mut self) -> Result<FileSessionId, FileSessionError> {
        self.inner.open_session()
    }

    fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.inner.confirm_session(session)
    }

    fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.inner.close_session(session)
    }

    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileDiscoveryError> {
        if !self.may_discover(site_id) {
            return Err(FileDiscoveryError::Denied);
        }
        let resolved = self.inner.resolve(site_id);
        resolved.map_err(|failure| self.not_there(failure))
    }

    fn projection(&mut self, site_id: FileSiteId) -> Result<FileContentProjection, FileReadError> {
        let (may_discover, may_read) = (self.may_discover(site_id), self.may_read(site_id));
        if !may_discover && !may_read {
            return Err(FileReadError::Denied);
        }
        if let Err(failure) = self.inner.resolve(site_id) {
            if !may_discover {
                match (self.policy, failure) {
                    (Policy::TellsAReaderOfAnAbsence, _) => {}
                    (Policy::TellsAReaderOfAnAmbiguity, FileBindingFailure::Ambiguous)
                    | (Policy::TellsAReaderOfAnEmptyBinding, FileBindingFailure::Invalid) => {
                        return Err(FileReadError::Unresolved(failure));
                    }
                    _ => return Err(FileReadError::Denied),
                }
            }
            return Err(match self.not_there(failure) {
                FileDiscoveryError::Absent => FileReadError::Absent,
                FileDiscoveryError::Unresolved(failure) => FileReadError::Unresolved(failure),
                _ => FileReadError::Denied,
            });
        }
        if may_read {
            FileAperture::projection(&mut self.inner, site_id)
        } else if self.policy == Policy::HidesThatTheContentIsWithheld {
            Err(FileReadError::Denied)
        } else {
            Err(FileReadError::ContentDenied)
        }
    }

    fn read_name(&mut self, name: &FileName) -> Result<FileNameReading, FileNameReadError> {
        // A grant here covers host file sites, and so no name.
        let may = match self.policy {
            Policy::ReadsANameForAnybody => true,
            Policy::TakesReadingForDiscoveringAName => self.read_content,
            _ => self.discover && self.covers.is_none(),
        };
        if may {
            self.inner.read_name(name)
        } else {
            Err(FileNameReadError::Denied)
        }
    }

    fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        self.inner.propose_content(proposal)
    }
}

/// The cases of a policy on reads can be passed by an aperture that has one.
#[test]
fn an_aperture_with_a_policy_passes_every_case() {
    assert_eq!(failures(&Policy::Kept), []);
}

/// What `policy` answers wrongly for a site with two bindings and for one
/// whose binding names a causal site that holds nothing, under every grant.
fn wrong_about_a_binding(policy: Policy) -> Result<Vec<String>, Box<dyn Error>> {
    let site = |name: &[u8]| HostFileIdentity::new(name, None)?.site_id();
    let (ambiguous, empty) = (site(b"/bound-twice")?, site(b"/holds-nothing")?);
    let two = FileBindingFailure::Ambiguous;
    let mut wrong = Vec::new();
    for (discover, read_content, covered) in [
        (false, false, true),
        (true, false, true),
        (false, true, true),
        (true, true, true),
        (true, true, false),
    ] {
        let mut aperture = Guarded {
            discover,
            read_content,
            covers: Some(if covered {
                BTreeSet::from([ambiguous, empty])
            } else {
                BTreeSet::new()
            }),
            ..policy.open(&[], FileSessionLimits::DEFAULT)?
        };
        for (host_site, causal) in [(ambiguous, 1), (ambiguous, 2), (empty, 3)] {
            aperture.inner.declare_binding(FileSiteBinding {
                scope: SCOPE,
                host_site,
                causal_site: CausalSiteId::from_bytes([causal; 32]),
            })?;
        }
        let answers = if discover && covered {
            [
                (
                    ambiguous,
                    FileDiscoveryError::Unresolved(two),
                    FileReadError::Unresolved(two),
                ),
                (empty, FileDiscoveryError::Absent, FileReadError::Absent),
            ]
        } else {
            [ambiguous, empty].map(|site| (site, FileDiscoveryError::Denied, FileReadError::Denied))
        };
        for (site_id, unresolved, unread) in answers {
            let grant = format!("discover {discover}, read {read_content}, covered {covered}");
            let resolved = aperture.resolve(site_id);
            if resolved != Err(unresolved) {
                wrong.push(format!("{grant}: resolve answered {resolved:?}"));
            }
            let read = aperture.projection(site_id);
            if read != Err(unread) {
                wrong.push(format!("{grant}: projection answered {read:?}"));
            }
        }
    }
    Ok(wrong)
}

/// The shared cases pass each of these wrong policies, so an implementation
/// with a policy needs a test like this one of its own.
#[test]
fn only_a_caller_that_may_discover_is_told_of_an_unusable_binding() {
    let wrong = |policy| wrong_about_a_binding(policy).map_err(|error| error.to_string());
    assert_eq!(wrong(Policy::Kept), Ok(Vec::new()));
    for policy in WRONG_ABOUT_A_BINDING {
        assert_eq!(failures(policy), [], "{policy:?}");
        let wrong = wrong(*policy);
        assert!(
            wrong.as_ref().is_ok_and(|wrong| !wrong.is_empty()),
            "{policy:?}: {wrong:?}"
        );
    }
}

/// An aperture that says it has no policy passes the cases about one without
/// running them, and that can be seen.
#[test]
fn the_cases_an_aperture_without_a_policy_skips_are_named() {
    let named = |skipped: Result<Vec<_>, Box<dyn Error>>| skipped.map_err(|e| e.to_string());
    assert_eq!(
        named(skipped(&Reference)),
        Ok(vec![
            "a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there",
            "a_caller_that_may_only_discover_is_told_what_is_there_and_no_content",
            "a_caller_that_may_only_read_content_is_told_of_no_absence",
            "a_caller_that_may_discover_and_read_is_told_both",
            "a_name_read_without_the_authority_to_discover_gets_one_denial",
        ])
    );
    assert_eq!(
        named(skipped(&Unbound)),
        Ok(vec![
            "a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there",
            "a_caller_that_may_only_discover_is_told_what_is_there_and_no_content",
            "a_caller_that_may_only_read_content_is_told_of_no_absence",
            "a_caller_that_may_discover_and_read_is_told_both",
            "a_name_read_without_the_authority_to_discover_gets_one_denial",
            "a_proposal_without_authority_gets_one_denial_whatever_it_names",
            "a_denied_proposal_takes_no_operation_id",
            "a_denied_proposal_moves_no_window_and_forgets_nothing",
            "a_denied_proposal_is_not_settled_and_cannot_be_acknowledged",
            "an_admitted_operation_has_one_settlement_whatever_is_denied_under_its_id",
            "a_denied_retry_does_not_free_the_number_of_its_operation",
            "a_session_of_another_authority_is_denied_and_stays_its_owners",
        ])
    );
    assert_eq!(named(skipped(&Policy::Kept)), Ok(Vec::new()));
}

/// Declares the ways to get the contract wrong, and the list of them.
macro_rules! faults {
    ($($(#[$what:meta])+ $name:ident,)+) => {
        /// One way to get the contract wrong.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Fault {
            $($(#[$what])+ $name,)+
        }

        const FAULTS: &[Fault] = &[$(Fault::$name,)+];
    };
}

faults![
    /// None: what stands in front of the reference changes nothing by itself.
    Nothing,
    /// The basis is not looked at when the bytes are what the site holds.
    SkipsTheBasisWhenTheBytesMatch,
    /// Only the token a read would issue now is valid.
    TakesOnlyTheLatestToken,
    /// A token that was not issued for the site is taken as a current one.
    TakesATokenItNeverIssued,
    /// Each arrival of an operation is decided as a new one.
    ForgetsEveryOperation,
    /// A used ID is answered with its first receipt, whatever comes with it.
    AnswersAReuseWithTheFirstReceipt,
    /// Every operation is taken for one of the first session.
    IgnoresTheSession,
    /// No acknowledgement is taken.
    DropsAcknowledgements,
    /// Every contract version is read as the current one.
    ReadsAnyVersion,
    /// Every refusal is given the same reason.
    HidesTheReason,
    /// A commit is answered with the reading from before it.
    AnswersWithTheReadingBefore,
    /// A save that changed nothing is answered with a basis nobody can use.
    AnswersWithAnUnusableBasis,
    /// A refusal for an unbound site or an unknown token is not remembered.
    ForgetsARefusalItGaveByItself,
    /// A save that changed nothing is called a commit.
    CallsUnchangedACommit,
    /// A commit is called a save that changed nothing.
    CallsACommitUnchanged,
    /// A revision is a digest of the content.
    NamesARevisionByItsContent,
    /// A refusal names a revision it settled.
    SettlesARefusal,
    /// Every reading names one causal site, and so does its token.
    ReadsEverySiteAsOne,
    /// Each read is given a token of its own.
    MintsATokenForEachRead,
    /// A confirmed session is closed to make room for another.
    TakesASessionToMakeRoom,
    /// A session counts as confirmed when it is opened.
    ConfirmsWhateverItOpens,
    /// Closing a session does nothing.
    KeepsAClosedSession,
    /// A proposal is decided whatever authority it claims.
    EnforcesNoCapability,
    /// A used ID is looked up before the authority is asked for.
    LooksUpTheOperationFirst,
    /// A site is looked up before the authority is asked for.
    LooksUpTheSiteFirst,
    /// A token is looked up before the authority is asked for.
    LooksUpTheTokenFirst,
    /// A denial is recorded as the decision of the operation it named.
    RecordsADenial,
    /// A denied proposal's acknowledgement is taken.
    TakesTheAcknowledgementOfADenial,
    /// A denial is answered with a receipt, like the decision of an operation.
    AnswersADenialWithAReceipt,
    /// A denied retry frees its number: the operation is forgotten.
    ForgetsAnOperationWhoseRetryIsDenied,
    /// A session is used by whoever knows its identity.
    UsesASessionWhoeverOpenedIt,
    /// A session is closed by whoever knows its identity.
    LetsAnybodyEndASession,
    /// A session of an earlier life is taken for one of this life.
    TakesAnotherLifeForThisOne,
    /// An aperture without names answers that a name leads to nothing.
    CallsEveryNameVacant,
];

/// The reference with one fault put in front of it.
struct Faulty {
    fault: Fault,
    inner: InMemoryFileAperture,
    /// The sessions opened, oldest first.
    opened: Vec<FileSessionId>,
    /// How often a fault that numbers things has done so.
    count: u64,
    /// The operations a denied retry freed.
    freed: BTreeSet<FileOperationId>,
    /// The first receipt each operation got.
    first: BTreeMap<FileOperationId, FileContentIntentReceipt>,
    /// The tokens handed out for each site.
    issued: BTreeSet<(FileSiteId, FileBasisToken)>,
    /// The reference's token behind each one a fault handed out.
    behind: BTreeMap<FileBasisToken, FileBasisToken>,
    /// The basis each operation was decided on in place of the one it named.
    replaced: BTreeMap<(FileOperationId, FileBasisToken), FileBasisToken>,
}

impl Subject for Fault {
    type Aperture = Faulty;

    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<Faulty, Box<dyn Error>> {
        let limits = match self {
            Self::ForgetsEveryOperation => FileSessionLimits::DEFAULT,
            _ => limits,
        };
        Ok(Faulty {
            fault: *self,
            inner: Reference.open(files, limits)?,
            opened: Vec::new(),
            count: 0,
            freed: BTreeSet::new(),
            first: BTreeMap::new(),
            issued: BTreeSet::new(),
            behind: BTreeMap::new(),
            replaced: BTreeMap::new(),
        })
    }

    fn open_granted(
        &self,
        _: &[CaseFile],
        _: FileSessionLimits,
        _: &CaseGrant,
    ) -> Result<Option<Faulty>, Box<dyn Error>> {
        Ok(None)
    }

    fn capability(&self) -> FileCapabilityRef {
        CAPABILITY
    }

    fn ungranted(&self) -> Option<FileCapabilityRef> {
        Some(UNGRANTED)
    }
}

/// `session`, as if the caller had opened it.
fn as_its_owner(session: FileSessionId) -> FileSessionId {
    FileSessionId::from_parts(
        FileSessionAuthority::for_capability(CAPABILITY),
        session.incarnation(),
        session.ordinal(),
    )
}

impl Faulty {
    /// The session a fault takes `session` for.
    fn taken_for(&self, session: FileSessionId) -> FileSessionId {
        match self.fault {
            Fault::UsesASessionWhoeverOpenedIt => as_its_owner(session),
            Fault::TakesAnotherLifeForThisOne => {
                FileSessionId::from_parts(session.authority(), INCARNATION, session.ordinal())
            }
            _ => session,
        }
    }

    /// What a fault answers a proposal without authority before it is denied.
    fn before_the_denial(
        &mut self,
        proposal: &FileContentProposal,
    ) -> Result<Option<FileContentIntentReceipt>, FileProposalError> {
        let refusal = |reason| {
            Ok(Some(FileContentIntentReceipt {
                operation_id: proposal.operation_id,
                site_id: proposal.site_id,
                previous_basis: proposal.basis,
                input_digest: FileContentDigest::for_bytes(&proposal.bytes),
                decision: FileContentDecision::Obstructed { reason },
                prior_revision: FileEvidence::Unavailable(FileEvidenceGap::NotReported),
                settled_revision: FileEvidence::Unavailable(FileEvidenceGap::Refused),
                runtime: FileRuntimeEvidence::unavailable(FileEvidenceGap::NoRuntime),
            }))
        };
        let operation_id = proposal.operation_id;
        let token = (proposal.site_id, proposal.basis);
        match self.fault {
            Fault::LooksUpTheOperationFirst if self.first.contains_key(&operation_id) => {
                Err(FileProposalError::MalformedRequest(
                    FileApertureError::OperationIdReused { operation_id },
                ))
            }
            Fault::LooksUpTheSiteFirst if self.inner.resolve(proposal.site_id).is_err() => {
                refusal(FileObstructionReason::UnresolvedSite)
            }
            Fault::LooksUpTheTokenFirst if !self.issued.contains(&token) => {
                refusal(FileObstructionReason::UnknownBasis)
            }
            Fault::AnswersADenialWithAReceipt => refusal(FileObstructionReason::PolicyDenied),
            Fault::RecordsADenial => {
                let _ = self.inner.propose_content(FileContentProposal {
                    site_id: FileSiteId::from_bytes([0; 32]),
                    capability: CAPABILITY,
                    ..proposal.clone()
                });
                Ok(None)
            }
            Fault::ForgetsAnOperationWhoseRetryIsDenied => {
                self.freed.insert(operation_id);
                Ok(None)
            }
            Fault::TakesTheAcknowledgementOfADenial => {
                // It names an operation past every window, so it is decided
                // nothing for and only its acknowledgement is taken.
                let _ = self.inner.propose_content(FileContentProposal {
                    operation_id: FileOperationId::new(operation_id.session(), NonZeroU64::MAX),
                    capability: CAPABILITY,
                    ..proposal.clone()
                });
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// The site's reading, for a fault that needs one. Taking it issues a
    /// token, which no other fault may cause.
    fn look(&mut self, site_id: FileSiteId) -> Option<FileContentProjection> {
        match self.fault {
            Fault::SkipsTheBasisWhenTheBytesMatch
            | Fault::TakesOnlyTheLatestToken
            | Fault::TakesATokenItNeverIssued
            | Fault::AnswersWithTheReadingBefore
            | Fault::NamesARevisionByItsContent
            | Fault::SettlesARefusal => self.inner.projection(site_id).ok(),
            _ => None,
        }
    }

    /// Replaces the basis the reference is asked about. A retry gets the
    /// replacement the operation first got, so it stays a retry.
    fn replace_basis(&mut self, proposal: &mut FileContentProposal) {
        let named = (proposal.operation_id, proposal.basis);
        if let Some(replaced) = self.replaced.get(&named) {
            proposal.basis = *replaced;
            return;
        }
        let now = self.look(proposal.site_id);
        self.ask(proposal, now.as_ref());
        self.replaced.insert(named, proposal.basis);
    }

    /// Changes what the reference is asked. `now` is the site's reading.
    fn ask(&self, proposal: &mut FileContentProposal, now: Option<&FileContentProjection>) {
        if let Some(behind) = self.behind.get(&proposal.basis) {
            proposal.basis = *behind;
        }
        let Some(now) = now else { return };
        let issued = self.issued.contains(&(proposal.site_id, proposal.basis));
        match self.fault {
            Fault::SkipsTheBasisWhenTheBytesMatch if now.bytes == proposal.bytes => {
                proposal.basis = now.basis;
            }
            Fault::TakesOnlyTheLatestToken if now.basis != proposal.basis => {
                proposal.basis = FileBasisToken::from_bytes([0; 32]);
            }
            Fault::TakesATokenItNeverIssued if !issued => proposal.basis = now.basis,
            _ => {}
        }
    }

    /// Whether a binding could refuse `proposal` before it asks a runtime.
    /// It counts a token that only a decision answered with as unknown, so
    /// it also forgets a save made on one.
    fn refuses_by_itself(&self, proposal: &FileContentProposal) -> bool {
        self.inner.resolve(proposal.site_id).is_err()
            || !self.issued.contains(&(proposal.site_id, proposal.basis))
    }

    /// Changes what the reference answered.
    fn answer(
        &mut self,
        receipt: &mut FileContentIntentReceipt,
        before: Option<FileContentProjection>,
    ) {
        match (self.fault, &mut receipt.decision) {
            (Fault::HidesTheReason, FileContentDecision::Obstructed { reason }) => {
                *reason = FileObstructionReason::MissingEvidence;
            }
            (Fault::AnswersWithAnUnusableBasis, FileContentDecision::Unchanged { projection }) => {
                projection.basis = FileBasisToken::from_bytes([0; 32]);
            }
            (Fault::CallsUnchangedACommit, FileContentDecision::Unchanged { projection }) => {
                receipt.decision = FileContentDecision::Committed {
                    projection: projection.clone(),
                };
            }
            (Fault::CallsACommitUnchanged, FileContentDecision::Committed { projection }) => {
                receipt.decision = FileContentDecision::Unchanged {
                    projection: projection.clone(),
                };
            }
            _ => {}
        }
        let (Some(before), Some(now)) = (before, self.look(receipt.site_id)) else {
            return;
        };
        let by_content = |reading: &FileContentProjection| {
            FileEvidence::Available(FileContentRevision::from_bytes(
                *reading.content_digest.as_bytes(),
            ))
        };
        match (self.fault, &mut receipt.decision) {
            (Fault::AnswersWithTheReadingBefore, FileContentDecision::Committed { projection }) => {
                *projection = before;
            }

            (Fault::NamesARevisionByItsContent, _) => {
                receipt.prior_revision = by_content(&before);
                receipt.settled_revision = by_content(&now);
            }
            (Fault::SettlesARefusal, FileContentDecision::Obstructed { .. }) => {
                receipt.settled_revision = by_content(&now);
            }
            _ => {}
        }
    }
}

impl FileAperture for Faulty {
    fn open_session(&mut self) -> Result<FileSessionId, FileSessionError> {
        let mut opened = self.inner.open_session();
        if opened.is_err() && self.fault == Fault::TakesASessionToMakeRoom {
            self.inner.close_session(self.opened.remove(0))?;
            opened = self.inner.open_session();
        }
        let session = opened?;
        if self.fault == Fault::ConfirmsWhateverItOpens {
            self.inner.confirm_session(session)?;
        }
        self.opened.push(session);
        Ok(session)
    }

    fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        let session = self.taken_for(session);
        self.inner.confirm_session(session)
    }

    fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        let mut session = self.taken_for(session);
        if self.fault == Fault::LetsAnybodyEndASession {
            session = as_its_owner(session);
        }
        if self.fault == Fault::KeepsAClosedSession {
            return self.inner.confirm_session(session).or(Ok(()));
        }
        self.inner.close_session(session)
    }

    fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileDiscoveryError> {
        FileAperture::resolve(&self.inner, site_id)
    }

    fn projection(&mut self, site_id: FileSiteId) -> Result<FileContentProjection, FileReadError> {
        let mut reading = FileAperture::projection(&mut self.inner, site_id)?;
        let token = reading.basis;
        self.issued.insert((site_id, token));
        match self.fault {
            Fault::ReadsEverySiteAsOne => {
                let causal_site = CausalSiteId::from_bytes([0; 32]);
                let FileReadingKey { coordinate, .. } = reading.reading;
                reading.reading.causal_site = causal_site;
                reading.basis =
                    FileBasisToken::derive(causal_site, coordinate, reading.content_digest);
            }
            Fault::MintsATokenForEachRead => {
                self.count += 1;
                let mint = FileContentDigest::for_bytes(&self.count.to_le_bytes());
                reading.basis = FileBasisToken::from_bytes(*mint.as_bytes());
            }
            _ => return Ok(reading),
        }
        self.behind.insert(reading.basis, token);
        Ok(reading)
    }

    fn read_name(&mut self, name: &FileName) -> Result<FileNameReading, FileNameReadError> {
        let leads_to = FileNameTarget::Nothing;
        match self.fault {
            Fault::CallsEveryNameVacant => Ok(FileNameReading {
                leads_to,
                basis: FileNameBasisToken::derive(
                    name,
                    FileNameGeneration::NEVER_WRITTEN,
                    leads_to,
                ),
            }),
            _ => self.inner.read_name(name),
        }
    }

    fn propose_content(
        &mut self,
        mut proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        let (operation_id, basis) = (proposal.operation_id, proposal.basis);
        let site_id = proposal.site_id;
        if proposal.capability != CAPABILITY {
            if let Some(told) = self.before_the_denial(&proposal)? {
                return Ok(told);
            }
            if self.fault == Fault::EnforcesNoCapability {
                proposal.capability = CAPABILITY;
            }
        } else if self.freed.contains(&operation_id) {
            // Its number is a new operation's, in a session of its own.
            if let Ok(session) = self.inner.open_session() {
                self.inner.confirm_session(session).map_err(|error| {
                    FileProposalError::InfrastructureFailure {
                        detail: error.to_string(),
                    }
                })?;
                proposal.operation_id = FileOperationId::new(session, NonZeroU64::MIN);
                proposal.acknowledged_through = 0;
            }
        }
        match self.fault {
            Fault::AnswersAReuseWithTheFirstReceipt => {
                if let Some(first) = self.first.get(&operation_id) {
                    return Ok(first.clone());
                }
            }
            Fault::ForgetsEveryOperation | Fault::ForgetsARefusalItGaveByItself
                if self.fault == Fault::ForgetsEveryOperation
                    || self.refuses_by_itself(&proposal) =>
            {
                // The arrival is the one operation of a session of its own.
                if let Ok(session) = self.inner.open_session() {
                    if self.inner.confirm_session(session).is_ok() {
                        proposal.operation_id = FileOperationId::new(session, NonZeroU64::MIN);
                        proposal.acknowledged_through = 0;
                    }
                }
            }
            Fault::IgnoresTheSession => {
                if let Some(first) = self.opened.first() {
                    proposal.operation_id = FileOperationId::new(*first, operation_id.number());
                }
            }
            Fault::UsesASessionWhoeverOpenedIt | Fault::TakesAnotherLifeForThisOne => {
                let session = self.taken_for(operation_id.session());
                proposal.operation_id = FileOperationId::new(session, operation_id.number());
            }
            Fault::DropsAcknowledgements => proposal.acknowledged_through = 0,
            Fault::ReadsAnyVersion => proposal.contract_version = FileContractVersion::CURRENT,
            _ => {}
        }
        let before = self.look(proposal.site_id);
        self.replace_basis(&mut proposal);
        let asked = proposal.operation_id.session();
        let decided = self.inner.propose_content(proposal);
        let of_its_own = !matches!(
            self.fault,
            Fault::IgnoresTheSession
                | Fault::UsesASessionWhoeverOpenedIt
                | Fault::TakesAnotherLifeForThisOne
        );
        if asked != operation_id.session() && of_its_own {
            let _ = self.inner.close_session(asked);
        }
        let mut receipt = decided?;
        receipt.operation_id = operation_id;
        receipt.previous_basis = basis;
        receipt.site_id = site_id;
        self.answer(&mut receipt, before);
        self.first
            .entry(operation_id)
            .or_insert_with(|| receipt.clone());
        Ok(receipt)
    }
}

/// The names of the cases `subject` fails.
fn failed_by<S: Subject>(subject: &S) -> BTreeSet<&'static str> {
    failures(subject)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// The README maps each rule to what asserts it. Every name there is a case
/// or a test in the file it is given with, and every case is there.
#[test]
fn the_rules_table_names_every_case_and_nothing_that_does_not_exist() {
    let files = [
        (
            "tests/file_aperture_tests.rs",
            include_str!("file_aperture_tests.rs"),
        ),
        ("tests/binding_tests.rs", include_str!("binding_tests.rs")),
        (
            "tests/transition_tests.rs",
            include_str!("transition_tests.rs"),
        ),
        (
            "tests/binding_model_tests.rs",
            include_str!("binding_model_tests.rs"),
        ),
        ("tests/name_tests.rs", include_str!("name_tests.rs")),
        ("tests/receipt_tests.rs", include_str!("receipt_tests.rs")),
        ("tests/session_tests.rs", include_str!("session_tests.rs")),
        (
            "tests/conformance_tests.rs",
            include_str!("conformance_tests.rs"),
        ),
        (
            "tests/read_answer_tests.rs",
            include_str!("read_answer_tests.rs"),
        ),
        (
            "tests/file-aperture-host-consumer/conformance.rs",
            include_str!("../../../tests/file-aperture-host-consumer/conformance.rs"),
        ),
        (
            "tests/file-aperture-host-consumer/characterization.rs",
            include_str!("../../../tests/file-aperture-host-consumer/characterization.rs"),
        ),
        (
            "tests/file-aperture-host-consumer/granted_read.rs",
            include_str!("../../../tests/file-aperture-host-consumer/granted_read.rs"),
        ),
        (
            "crates/echo-file-aperture-runtime/tests/runtime_tests.rs",
            include_str!("../../echo-file-aperture-runtime/tests/runtime_tests.rs"),
        ),
        (
            "crates/echo-file-aperture-runtime/tests/session_tests.rs",
            include_str!("../../echo-file-aperture-runtime/tests/session_tests.rs"),
        ),
        (
            "crates/echo-file-aperture-runtime/src/aperture/failed_sync_tests.rs",
            include_str!("../../echo-file-aperture-runtime/src/aperture/failed_sync_tests.rs"),
        ),
        (
            "crates/echo-file-aperture-runtime/src/aperture/shared_tick_tests.rs",
            include_str!("../../echo-file-aperture-runtime/src/aperture/shared_tick_tests.rs"),
        ),
    ];
    let mut unnamed = cases::<Reference>()
        .iter()
        .map(Case::name)
        .collect::<BTreeSet<_>>();
    let all = unnamed.clone();
    let mut wrong = Vec::new();
    let mut rows = 0;
    let table = include_str!("../README.md")
        .lines()
        .skip_while(|line| !line.starts_with("| Rule "))
        .skip(2)
        .take_while(|line| line.starts_with('|'));
    for row in table {
        rows += 1;
        let asserted_by = row.trim_end_matches([' ', '|']).rsplit(" | ").next();
        let mut file = None;
        for name in asserted_by
            .unwrap_or_default()
            .split('`')
            .skip(1)
            .step_by(2)
        {
            if let Some((_, source)) = files.iter().find(|(path, _)| *path == name) {
                file = Some(*source);
            } else if name.contains('_') {
                let exists = file.map_or_else(
                    || all.contains(name),
                    |source| source.contains(&format!("#[test]\nfn {name}()")),
                );
                if !exists {
                    wrong.push(name);
                }
                unnamed.remove(name);
            }
        }
    }
    assert!(rows > 0, "the table is in the README");
    assert_eq!(wrong, Vec::<&str>::new(), "named and not there");
    assert_eq!(unnamed, BTreeSet::new(), "cases without a rule");
}

/// The implementation the contract was written against: one that compares
/// bytes before it looks at the basis.
#[test]
fn skipping_the_basis_when_the_bytes_match_fails_the_cases_about_it() {
    assert_eq!(
        failed_by(&Fault::SkipsTheBasisWhenTheBytesMatch),
        BTreeSet::from([
            "a_proposal_on_a_basis_the_site_left_is_obstructed_and_nothing_changes",
            "a_site_that_returned_to_the_same_bytes_still_refuses_the_older_token",
            "a_token_never_issued_for_the_site_is_unknown_and_nothing_changes",
            "an_acknowledgement_only_moves_forward",
            "one_number_in_two_sessions_is_two_operations",
            "the_token_of_a_name_is_unknown_as_a_basis_for_content",
            "two_writers_with_one_basis_and_the_same_bytes_get_two_decisions",
        ])
    );
}

/// No case passes against everything, and no fault here passes every case.
#[test]
fn every_case_is_failed_by_some_fault_and_every_fault_fails_some_case() {
    assert_eq!(failures(&Fault::Nothing), []);

    let faults = FAULTS.iter().filter(|fault| **fault != Fault::Nothing);
    let failed = faults.map(|fault| (format!("{fault:?}"), failed_by(fault)));
    let failed = failed.collect::<Vec<_>>();
    // No fault has a policy on reads, so what `skipped` names is what none
    // can fail.
    let by_a_fault = failed.iter().flat_map(|(_, cases)| cases);
    let by_a_fault = by_a_fault.copied().collect::<BTreeSet<_>>();
    let unreached = cases::<Reference>();
    let unreached = unreached.iter().map(Case::name);
    let unreached = unreached.filter(|name| !by_a_fault.contains(name));
    assert_eq!(
        skipped(&Reference).ok(),
        Some(unreached.collect::<Vec<_>>())
    );

    let policies = POLICIES.iter().filter(|policy| **policy != Policy::Kept);
    let leaky = policies.map(|policy| (format!("{policy:?}"), failed_by(policy)));
    let failed = failed.into_iter().chain(leaky).collect::<Vec<_>>();
    let harmless = failed.iter().filter(|(_, cases)| cases.is_empty());
    assert_eq!(harmless.count(), 0, "{failed:#?}");

    let caught = failed.iter().flat_map(|(_, cases)| cases);
    let caught = caught.copied().collect::<BTreeSet<_>>();
    let all = cases::<Reference>();
    let all = all.iter().map(Case::name).collect::<BTreeSet<_>>();
    let never = all.difference(&caught).collect::<Vec<_>>();
    assert_eq!(never, Vec::<&&str>::new());
}
