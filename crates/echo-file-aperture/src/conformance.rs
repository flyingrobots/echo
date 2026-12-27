// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The contract's behavioral cases, to run against any [`FileAperture`].
//!
//! An implementation's tests supply a [`Subject`], which opens an aperture
//! over given files, and expect [`failures`] to be empty. The README maps
//! each rule of the contract to the case that asserts it.
//!
//! A case asserts what the contract asks and nothing only one implementation
//! does. In particular:
//!
//! - a coordinate may move when a decision is recorded, so a case that wants
//!   a site unchanged compares its content and not its whole reading;
//! - an acknowledged operation may be answered with its first receipt or as
//!   [`FileProposalError::OutcomeUnknown`], because an implementation that
//!   still holds the decision recovers it;
//! - a receipt may leave a revision unavailable. A case compares two
//!   revisions only when both are there.
//!
//! What a policy decides about a read is here, and an implementation that
//! enforces none has no aperture to run those cases on:
//! [`Subject::open_granted`]. [`skipped`] names those it did not run.
//!
//! Those cases ask about a file that is held and one that is not bound. A
//! [`CaseFile`] has one binding and content, so no case has a site with more
//! than one binding, or with a binding to a causal site that holds nothing.
//! An implementation with a policy that can have such sites tests itself
//! that only a caller that may discover one is told of it.
//!
//! What a policy decides about a proposal is here too, and those cases need a
//! capability that gives no authority: [`Subject::ungranted`].
//!
//! What needs a restart, a storage failure, a second host change or two
//! proposals settled in one step is not here. An implementation that has
//! those tests them itself.

use std::error::Error;
use std::num::{NonZeroU64, NonZeroUsize};

use crate::{
    CausalSiteId, FileAperture, FileApertureError, FileApertureIncarnation, FileBasisToken,
    FileBindingFailure, FileCapabilityRef, FileContentDecision, FileContentDigest,
    FileContentIntentReceipt, FileContentProjection, FileContentProposal, FileContentRevision,
    FileContractVersion, FileDiscoveryError, FileEvidence, FileGroupId, FileLabel, FileLabelError,
    FileName, FileNameBasisToken, FileNameGeneration, FileNameReadError, FileNameTarget,
    FileObstructionReason, FileOperationId, FileOpticAperture, FileOpticLaw, FileProposalError,
    FileReadError, FileSessionAuthority, FileSessionError, FileSessionId, FileSessionLimits,
    FileSiteId, HostFileIdentity,
};

/// What a case ends with. The error says what the implementation did wrong.
pub type CaseResult = Result<(), Box<dyn Error>>;

/// A file an aperture holds when a case begins.
#[derive(Clone, Debug)]
pub struct CaseFile {
    /// The evidence that names the file's host file site.
    pub identity: HostFileIdentity,
    /// What its causal site holds.
    pub bytes: Vec<u8>,
}

/// The authority to read that a caller is given in a case.
#[derive(Clone, Debug)]
pub struct CaseGrant {
    /// Whether the caller may discover what the grant covers.
    pub discover: bool,
    /// Whether the caller may read the content of what the grant covers.
    pub read_content: bool,
    /// What the grant covers. The aperture need not hold a file for each.
    pub covers: Vec<HostFileIdentity>,
}

/// An implementation under test.
pub trait Subject {
    /// The implementation.
    type Aperture: FileAperture;

    /// Opens a fresh aperture that holds exactly `files`, each bound to a
    /// causal site of its own, with no session open and room for `limits`.
    /// Its caller may discover and read every site, also one it does not
    /// hold. The aperture has no names.
    ///
    /// # Errors
    ///
    /// Returns why it could not be opened. The case then fails.
    fn open(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
    ) -> Result<Self::Aperture, Box<dyn Error>>;

    /// Opens an aperture as [`Subject::open`] does, for a caller that has
    /// the authority of `grant` to read and no other.
    ///
    /// `None` says that the implementation enforces no policy on a read. It
    /// is then held to the answers of one that does not: a site it does not
    /// hold is unresolved, and never absent. The cases about authority to
    /// read then count as passed and were not run, which [`skipped`] shows.
    /// An implementation that enforces a policy never returns `None`.
    ///
    /// # Errors
    ///
    /// Returns why it could not be opened. The case then fails.
    fn open_granted(
        &self,
        files: &[CaseFile],
        limits: FileSessionLimits,
        grant: &CaseGrant,
    ) -> Result<Option<Self::Aperture>, Box<dyn Error>>;

    /// A capability under which the aperture lets a caller read and save
    /// every file it holds, and learn that it does not hold another.
    fn capability(&self) -> FileCapabilityRef;

    /// A capability that gives no authority to propose anything to an
    /// aperture [`Subject::open`] opened.
    ///
    /// `None` says that the implementation enforces no policy on a proposal.
    /// The cases about authority to propose then count as passed and were not
    /// run, which [`skipped`] shows. An implementation that enforces a policy
    /// never returns `None`.
    fn ungranted(&self) -> Option<FileCapabilityRef>;
}

/// One behavioral case.
pub struct Case<S> {
    name: &'static str,
    check: fn(&S) -> CaseResult,
}

impl<S: Subject> Case<S> {
    /// The case's name, which is also the name of its function in this
    /// module.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Runs the case on a fresh aperture of `subject`.
    ///
    /// # Errors
    ///
    /// Returns what the implementation did that the contract does not allow.
    pub fn check(&self, subject: &S) -> CaseResult {
        (self.check)(subject)
    }
}

/// Runs every case and returns the name and the reason of each that failed.
#[must_use]
pub fn failures<S: Subject>(subject: &S) -> Vec<(&'static str, String)> {
    cases::<S>()
        .iter()
        .filter_map(|case| {
            let failure = case.check(subject).err()?;
            Some((case.name(), failure.to_string()))
        })
        .collect()
}

/// The cases about authority to read, in the order of [`cases`].
const ABOUT_AUTHORITY_TO_READ: [&str; 5] = [
    "a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there",
    "a_caller_that_may_only_discover_is_told_what_is_there_and_no_content",
    "a_caller_that_may_only_read_content_is_told_of_no_absence",
    "a_caller_that_may_discover_and_read_is_told_both",
    "a_name_read_without_the_authority_to_discover_gets_one_denial",
];

/// The cases about authority to propose, in the order of [`cases`].
const ABOUT_AUTHORITY_TO_PROPOSE: [&str; 7] = [
    "a_proposal_without_authority_gets_one_denial_whatever_it_names",
    "a_denied_proposal_takes_no_operation_id",
    "a_denied_proposal_moves_no_window_and_forgets_nothing",
    "a_denied_proposal_is_not_settled_and_cannot_be_acknowledged",
    "an_admitted_operation_has_one_settlement_whatever_is_denied_under_its_id",
    "a_denied_retry_does_not_free_the_number_of_its_operation",
    "a_session_of_another_authority_is_denied_and_stays_its_owners",
];

/// The names of the cases that [`failures`] counts as passed without having
/// run them, because [`Subject::open_granted`] or [`Subject::ungranted`]
/// returned `None`.
///
/// An implementation that enforces a policy on reads and on proposals expects
/// this to be empty, beside [`failures`]. Otherwise one that returned `None` by mistake
/// would pass, and nothing would show that its policy was never looked at.
///
/// # Errors
///
/// Returns why the aperture could not be opened.
pub fn skipped<S: Subject>(subject: &S) -> Result<Vec<&'static str>, Box<dyn Error>> {
    let mut skipped = Vec::new();
    if granted(subject, false, false, &[])?.is_none() {
        skipped.extend(ABOUT_AUTHORITY_TO_READ);
    }
    if subject.ungranted().is_none() {
        skipped.extend(ABOUT_AUTHORITY_TO_PROPOSE);
    }
    Ok(skipped)
}

macro_rules! cases {
    ($($name:ident,)+) => {
        /// Every case, in the order the contract states the rules.
        #[must_use]
        pub fn cases<S: Subject>() -> Vec<Case<S>> {
            vec![$(Case { name: stringify!($name), check: $name::<S> },)+]
        }
    };
}

cases![
    // Validate before comparing bytes.
    a_proposal_on_a_basis_the_site_left_is_obstructed_and_nothing_changes,
    a_site_that_returned_to_the_same_bytes_still_refuses_the_older_token,
    a_proposal_of_the_current_bytes_is_unchanged_and_its_basis_stays_valid,
    an_unchanged_proposal_leaves_a_competing_basis_valid,
    // Opaque bases.
    tokens_read_at_different_coordinates_are_both_valid_for_an_unwritten_site,
    a_commit_to_one_site_leaves_a_token_for_another_valid,
    a_token_never_issued_for_the_site_is_unknown_and_nothing_changes,
    the_token_of_a_name_is_unknown_as_a_basis_for_content,
    a_read_at_the_same_coordinate_reissues_the_same_token,
    the_basis_a_commit_answers_with_needs_no_read_to_be_valid,
    an_unchanged_proposal_keeps_the_basis_it_was_made_on,
    // Readings.
    a_reading_names_its_causal_site_coordinate_law_and_aperture,
    two_causal_sites_holding_identical_bytes_yield_different_readings_and_tokens,
    // Names.
    a_name_at_an_aperture_without_names_is_refused_and_names_no_file,
    // Authority to read.
    a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there,
    a_caller_that_may_only_discover_is_told_what_is_there_and_no_content,
    a_caller_that_may_only_read_content_is_told_of_no_absence,
    a_caller_that_may_discover_and_read_is_told_both,
    a_name_read_without_the_authority_to_discover_gets_one_denial,
    // Authority to propose.
    a_proposal_without_authority_gets_one_denial_whatever_it_names,
    a_denied_proposal_takes_no_operation_id,
    a_denied_proposal_moves_no_window_and_forgets_nothing,
    a_denied_proposal_is_not_settled_and_cannot_be_acknowledged,
    an_admitted_operation_has_one_settlement_whatever_is_denied_under_its_id,
    a_denied_retry_does_not_free_the_number_of_its_operation,
    a_session_of_another_authority_is_denied_and_stays_its_owners,
    // Typed outcomes.
    a_proposal_on_the_current_basis_that_changes_content_is_committed,
    a_proposal_for_a_site_the_aperture_never_saw_is_obstructed_as_unresolved,
    an_obstruction_has_a_reason_and_no_projection,
    // Identity and retries.
    a_retry_with_the_same_operation_id_and_input_returns_the_first_decision,
    a_retry_gets_the_first_receipt_field_for_field,
    an_operation_id_reused_with_different_input_is_refused_and_nothing_changes,
    the_same_operation_id_on_a_second_site_is_refused_as_reuse,
    the_same_operation_id_under_another_capability_is_never_answered_as_a_retry,
    an_operation_refused_for_its_site_or_its_token_keeps_its_input,
    two_writers_with_one_basis_and_the_same_bytes_get_two_decisions,
    operations_of_one_session_are_decided_in_any_order,
    one_number_in_two_sessions_is_two_operations,
    a_forgotten_save_is_recovered_or_unknown_and_never_decided_again,
    a_forgotten_identity_is_not_decided_with_other_input_either,
    a_full_window_refuses_new_work_and_forgets_nothing,
    an_acknowledgement_only_moves_forward,
    an_unsettled_operation_cannot_be_acknowledged,
    a_reused_identity_acknowledges_nothing,
    a_full_aperture_refuses_a_session_and_keeps_every_answer,
    a_session_nobody_confirmed_gives_way,
    an_unconfirmed_session_can_be_closed,
    a_closed_session_decides_nothing_more,
    a_session_that_was_never_issued_is_malformed,
    a_session_of_another_life_decides_nothing,
    // Requests and receipts.
    a_request_built_with_the_current_contract_version_is_accepted,
    a_request_in_an_unsupported_contract_version_is_malformed_and_decides_nothing,
    an_unsupported_contract_version_is_reported_before_anything_else_is_read,
    a_committed_receipt_accounts_for_what_was_replaced_and_what_replaced_it,
    an_unchanged_receipt_settles_the_revision_it_was_made_on,
    an_obstructed_receipt_says_there_is_no_result,
    a_site_that_returned_to_the_same_bytes_is_at_another_revision,
    a_revision_names_its_causal_site_and_is_not_a_basis,
];

/// Ends the case with a failure when `$holds` is false.
macro_rules! ensure {
    ($holds:expr, $($why:tt)+) => {
        let holds: bool = $holds;
        if !holds {
            return Err(format!($($why)+).into());
        }
    };
}

/// Ends the case with a failure when the two values differ.
macro_rules! ensure_eq {
    ($got:expr, $want:expr, $what:expr) => {
        match (&$got, &$want) {
            (got, want) => {
                ensure!(got == want, "{}: got {got:?}, want {want:?}", $what);
            }
        }
    };
}

/// Ends the case with a failure when the two values are equal.
macro_rules! ensure_ne {
    ($one:expr, $other:expr, $what:expr) => {
        match (&$one, &$other) {
            (one, other) => {
                ensure!(one != other, "{}: both are {one:?}", $what);
            }
        }
    };
}

/// What a proposal is answered with.
type Settlement = Result<FileContentIntentReceipt, FileProposalError>;

/// The file most cases are about.
const FILE: &[u8] = b"/conformance/file";
/// A second file, which a case writes to leave [`FILE`] alone.
const OTHER: &[u8] = b"/conformance/other";
/// A file no aperture here holds.
const ABSENT: &[u8] = b"/conformance/absent";
/// What each file holds when a case begins.
const HELD: &[u8] = b"one";
/// A token nobody issued.
const MADE_UP: FileBasisToken = FileBasisToken::from_bytes([0xEE; 32]);

fn identity(name: &[u8]) -> Result<HostFileIdentity, FileApertureError> {
    HostFileIdentity::new(name, Some(name.to_vec()))
}

/// `label` in the root group.
fn root_name(label: &[u8]) -> Result<FileName, FileLabelError> {
    Ok(FileName {
        group: FileGroupId::ROOT,
        label: FileLabel::new(label)?,
    })
}

fn site(name: &[u8]) -> Result<FileSiteId, FileApertureError> {
    identity(name)?.site_id()
}

const fn limits(sessions: usize, window: u64) -> FileSessionLimits {
    FileSessionLimits {
        sessions: NonZeroUsize::MIN.saturating_add(sessions - 1),
        window: NonZeroU64::MIN.saturating_add(window - 1),
    }
}

/// Operation `number` of `session`. Zero is not a number, and stands for
/// one here.
const fn operation(session: FileSessionId, number: u64) -> FileOperationId {
    let number = NonZeroU64::MIN.saturating_add(number.saturating_sub(1));
    FileOperationId::new(session, number)
}

/// A life of an aperture that did not issue `session`.
fn another_life(session: FileSessionId) -> FileApertureIncarnation {
    FileApertureIncarnation::from_bytes(session.incarnation().as_bytes().map(|byte| !byte))
}

/// `session` with `ordinal` in place of its own.
const fn another_ordinal(session: FileSessionId, ordinal: u64) -> FileSessionId {
    FileSessionId::from_parts(session.authority(), session.incarnation(), ordinal)
}

const fn unknown(operation_id: FileOperationId) -> Settlement {
    Err(FileProposalError::OutcomeUnknown { operation_id })
}

const fn malformed(error: FileApertureError) -> Settlement {
    Err(FileProposalError::MalformedRequest(error))
}

const fn reused(operation_id: FileOperationId) -> Settlement {
    malformed(FileApertureError::OperationIdReused { operation_id })
}

const fn unsupported(version: FileContractVersion) -> Settlement {
    malformed(FileApertureError::UnsupportedContractVersion { version })
}

const fn committed(receipt: &FileContentIntentReceipt) -> bool {
    matches!(receipt.decision, FileContentDecision::Committed { .. })
}

const fn unchanged(receipt: &FileContentIntentReceipt) -> bool {
    matches!(receipt.decision, FileContentDecision::Unchanged { .. })
}

const fn obstructed(reason: FileObstructionReason) -> FileContentDecision {
    FileContentDecision::Obstructed { reason }
}

const STALE: FileContentDecision = obstructed(FileObstructionReason::StaleBasis);
const UNKNOWN_BASIS: FileContentDecision = obstructed(FileObstructionReason::UnknownBasis);

/// What a reading saw, apart from the coordinate it was taken at.
fn seen(reading: &FileContentProjection) -> (CausalSiteId, FileContentDigest, &[u8]) {
    (
        reading.reading.causal_site,
        reading.content_digest,
        &reading.bytes,
    )
}

/// Whether two receipts name one revision, when both name one.
fn one_revision(
    one: &FileEvidence<FileContentRevision>,
    other: &FileEvidence<FileContentRevision>,
) -> Option<bool> {
    Some(one.available()? == other.available()?)
}

/// [`FILE`] and [`OTHER`], as an aperture holds them when a case begins.
fn held_files() -> Result<Vec<CaseFile>, FileApertureError> {
    let file = |name| {
        Ok(CaseFile {
            identity: identity(name)?,
            bytes: HELD.to_vec(),
        })
    };
    [FILE, OTHER].into_iter().map(file).collect()
}

/// An aperture that holds [`FILE`] and [`OTHER`], for a caller with the
/// authority to read that is given here. There is none when the subject
/// enforces no policy.
fn granted<S: Subject>(
    subject: &S,
    discover: bool,
    read_content: bool,
    covers: &[&[u8]],
) -> Result<Option<S::Aperture>, Box<dyn Error>> {
    let grant = CaseGrant {
        discover,
        read_content,
        covers: covers
            .iter()
            .map(|name| identity(name))
            .collect::<Result<_, _>>()?,
    };
    subject.open_granted(&held_files()?, FileSessionLimits::DEFAULT, &grant)
}

/// An aperture that holds [`FILE`] and [`OTHER`], and a caller of it.
struct Run<A> {
    aperture: A,
    capability: FileCapabilityRef,
}

impl<A: FileAperture> Run<A> {
    fn open<S: Subject<Aperture = A>>(
        subject: &S,
        limits: FileSessionLimits,
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            aperture: subject.open(&held_files()?, limits)?,
            capability: subject.capability(),
        })
    }

    /// Opens a session and confirms it.
    fn session(&mut self) -> Result<FileSessionId, FileSessionError> {
        let session = self.aperture.open_session()?;
        self.aperture.confirm_session(session)?;
        Ok(session)
    }

    fn read(&mut self, name: &[u8]) -> Result<FileContentProjection, Box<dyn Error>> {
        Ok(self.aperture.projection(site(name)?)?)
    }

    fn save(
        &self,
        operation_id: FileOperationId,
        name: &[u8],
        basis: FileBasisToken,
        bytes: &[u8],
    ) -> Result<FileContentProposal, FileApertureError> {
        FileContentProposal::new(operation_id, self.capability, site(name)?, basis, bytes)
    }

    fn send(&mut self, proposal: &FileContentProposal) -> Settlement {
        self.aperture.propose_content(proposal.clone())
    }
}

/// A [`Run`] whose caller numbers its operations in one session with the
/// default limits.
struct Writer<A> {
    run: Run<A>,
    session: FileSessionId,
}

impl<A: FileAperture> Writer<A> {
    fn open<S: Subject<Aperture = A>>(subject: &S) -> Result<Self, Box<dyn Error>> {
        let mut run = Run::open(subject, FileSessionLimits::DEFAULT)?;
        let session = run.session()?;
        Ok(Self { run, session })
    }

    fn read(&mut self, name: &[u8]) -> Result<FileContentProjection, Box<dyn Error>> {
        self.run.read(name)
    }

    fn save(
        &self,
        number: u64,
        name: &[u8],
        basis: FileBasisToken,
        bytes: &[u8],
    ) -> Result<FileContentProposal, FileApertureError> {
        self.run
            .save(operation(self.session, number), name, basis, bytes)
    }

    /// Proposes a save that has to get a decision.
    fn propose(
        &mut self,
        number: u64,
        name: &[u8],
        basis: FileBasisToken,
        bytes: &[u8],
    ) -> Result<FileContentIntentReceipt, Box<dyn Error>> {
        let proposal = self.save(number, name, basis, bytes)?;
        Ok(self.run.send(&proposal)?)
    }

    /// Saves on a basis read now, and that has to commit.
    fn commit(
        &mut self,
        number: u64,
        name: &[u8],
        bytes: &[u8],
    ) -> Result<FileContentIntentReceipt, Box<dyn Error>> {
        let basis = self.read(name)?.basis;
        let receipt = self.propose(number, name, basis, bytes)?;
        ensure!(
            committed(&receipt),
            "a save on the current basis commits, got {:?}",
            receipt.decision
        );
        Ok(receipt)
    }
}

/// The basis is validated before the bytes are compared, so a stale proposal
/// is obstructed when its bytes equal what its writer read and when they
/// equal what the site holds now.
fn a_proposal_on_a_basis_the_site_left_is_obstructed_and_nothing_changes<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let first = writer.read(FILE)?;
    writer.commit(1, FILE, b"two")?;
    let held = writer.read(FILE)?;

    for (number, bytes) in (2..).zip([b"three".as_slice(), HELD, b"two"]) {
        let receipt = writer.propose(number, FILE, first.basis, bytes)?;
        ensure_eq!(receipt.decision, STALE, "a save on a basis the site left");
        ensure_eq!(receipt.previous_basis, first.basis, "the basis refused");
        ensure_eq!(seen(&writer.read(FILE)?), seen(&held), "the site after it");
    }
    Ok(())
}

/// Validity is about writes and not about bytes.
fn a_site_that_returned_to_the_same_bytes_still_refuses_the_older_token<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let first = writer.read(FILE)?;
    writer.commit(1, FILE, b"two")?;
    writer.commit(2, FILE, HELD)?;
    let now = writer.read(FILE)?;
    ensure_eq!(now.bytes, first.bytes, "the site returned to its bytes");

    for (number, bytes) in (3..).zip([HELD, b"three"]) {
        let receipt = writer.propose(number, FILE, first.basis, bytes)?;
        ensure_eq!(receipt.decision, STALE, "a save on the older basis");
    }
    ensure_eq!(seen(&writer.read(FILE)?), seen(&now), "the site after them");
    Ok(())
}

/// A valid proposal whose bytes equal the current content changes nothing,
/// and the next proposal can be made on the same basis.
fn a_proposal_of_the_current_bytes_is_unchanged_and_its_basis_stays_valid<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let read = writer.read(FILE)?;

    let same = writer.propose(1, FILE, read.basis, HELD)?;
    ensure!(unchanged(&same), "nothing changed, got {:?}", same.decision);
    let left = same.decision.projection().map(seen);
    ensure_eq!(left, Some(seen(&read)), "the content it was answered with");

    // A read here would issue the token again and hide that it was lost.
    let next = writer.propose(2, FILE, read.basis, b"two")?;
    ensure!(committed(&next), "the basis holds, got {:?}", next.decision);
    Ok(())
}

/// Two writers read at two coordinates. One saves what is already there, and
/// that takes nothing from the other.
fn an_unchanged_proposal_leaves_a_competing_basis_valid<S: Subject>(subject: &S) -> CaseResult {
    for first_is_unchanged in [true, false] {
        let mut writer = Writer::open(subject)?;
        let early = writer.read(FILE)?.basis;
        writer.commit(1, OTHER, b"moved")?;
        let late = writer.read(FILE)?.basis;
        let (same, competing) = if first_is_unchanged {
            (early, late)
        } else {
            (late, early)
        };

        let receipt = writer.propose(2, FILE, same, HELD)?;
        ensure!(unchanged(&receipt), "got {:?}", receipt.decision);

        let receipt = writer.propose(3, FILE, competing, b"two")?;
        ensure!(
            committed(&receipt),
            "the other writer's basis holds, got {:?}",
            receipt.decision
        );
    }
    Ok(())
}

/// Nobody wrote the site between two reads, so either can be proposed on.
/// Once it is written it has left them both.
fn tokens_read_at_different_coordinates_are_both_valid_for_an_unwritten_site<S: Subject>(
    subject: &S,
) -> CaseResult {
    for use_first in [true, false] {
        let mut writer = Writer::open(subject)?;
        let first = writer.read(FILE)?;
        writer.commit(1, OTHER, b"moved")?;
        let second = writer.read(FILE)?;
        ensure_ne!(
            first.reading.coordinate,
            second.reading.coordinate,
            "the coordinates before and after a commit"
        );
        ensure_ne!(first.basis, second.basis, "the tokens read there");

        let basis = if use_first { first.basis } else { second.basis };
        let receipt = writer.propose(2, FILE, basis, b"two")?;
        ensure!(committed(&receipt), "got {:?}", receipt.decision);

        for (number, left) in [(3, first.basis), (4, second.basis)] {
            let receipt = writer.propose(number, FILE, left, b"three")?;
            ensure_eq!(receipt.decision, STALE, "a basis the site left");
        }
    }
    Ok(())
}

fn a_commit_to_one_site_leaves_a_token_for_another_valid<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let before = writer.read(FILE)?.basis;
    writer.commit(1, OTHER, b"moved")?;

    let receipt = writer.propose(2, FILE, before, b"two")?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// A token is unknown whatever it is made of when it was not issued for the
/// site: one nobody derived, one issued for another site, and the right one
/// for a coordinate nobody read the site at.
fn a_token_never_issued_for_the_site_is_unknown_and_nothing_changes<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let causal_site = writer
        .run
        .aperture
        .resolve(site(FILE)?)
        .map_err(|failure| format!("the file resolves, got {failure}"))?;
    writer.commit(1, OTHER, b"moved")?;
    let other = writer.read(OTHER)?;
    let unread = FileBasisToken::derive(
        causal_site,
        other.reading.coordinate,
        FileContentDigest::for_bytes(HELD),
    );

    for (number, basis) in (2..).zip([MADE_UP, other.basis, unread]) {
        for (step, bytes) in [(0, HELD), (10, b"two")] {
            let receipt = writer.propose(number + step, FILE, basis, bytes)?;
            ensure_eq!(receipt.decision, UNKNOWN_BASIS, "a token never issued");
        }
    }
    ensure_eq!(writer.read(FILE)?.bytes, HELD, "the site after them");
    Ok(())
}

/// The two kinds of token are two types. Their bytes are not each other's
/// either: those of a name that leads to the file are no basis for its content.
fn the_token_of_a_name_is_unknown_as_a_basis_for_content<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let causal_site = writer.read(FILE)?.reading.causal_site;
    let token = FileNameBasisToken::derive(
        &root_name(FILE)?,
        FileNameGeneration::FIRST,
        FileNameTarget::File(causal_site),
    );
    let basis = FileBasisToken::from_bytes(*token.as_bytes());
    for (number, bytes) in (1..).zip([HELD, b"two"]) {
        let receipt = writer.propose(number, FILE, basis, bytes)?;
        ensure_eq!(receipt.decision, UNKNOWN_BASIS, "the token of a name");
    }
    ensure_eq!(writer.read(FILE)?.bytes, HELD, "the site after them");
    Ok(())
}

/// An aperture has names only when it was made with them. One without them
/// says so, whatever the name, and does not take a label for what a host
/// calls a file. Its files are read and saved as before.
fn a_name_at_an_aperture_without_names_is_refused_and_names_no_file<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let before = writer.read(FILE)?;
    let absent = writer.run.aperture.resolve(site(ABSENT)?);
    ensure!(absent.is_err(), "the absent one resolves");
    let name = root_name(FILE)?;
    let below = FileName {
        group: FileGroupId::under(&name),
        label: name.label.clone(),
    };
    for asked in [&name, &root_name(ABSENT)?, &below, &name] {
        let answer = writer.run.aperture.read_name(asked);
        ensure_eq!(
            answer,
            Err(FileNameReadError::WithoutNames),
            "a name at an aperture without names"
        );
    }
    ensure_eq!(
        seen(&writer.read(FILE)?),
        seen(&before),
        "the file after it"
    );
    let after = writer.run.aperture.resolve(site(ABSENT)?);
    ensure_eq!(after, absent, "the absent one after it");
    let receipt = writer.propose(1, FILE, before.basis, b"two")?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    ensure_eq!(
        writer.run.aperture.read_name(&name),
        Err(FileNameReadError::WithoutNames),
        "the name after a save"
    );
    Ok(())
}

/// A token is not minted for each read.
fn a_read_at_the_same_coordinate_reissues_the_same_token<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let first = writer.read(FILE)?;
    ensure_eq!(writer.read(FILE)?, first, "a second read at one coordinate");
    Ok(())
}

/// The basis a commit answers with is issued by the commit.
fn the_basis_a_commit_answers_with_needs_no_read_to_be_valid<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let mut basis = writer.read(FILE)?.basis;
    for (number, bytes) in (1..).zip([b"two".as_slice(), b"three"]) {
        let receipt = writer.propose(number, FILE, basis, bytes)?;
        ensure!(committed(&receipt), "got {:?}", receipt.decision);
        basis = *receipt
            .updated_basis()
            .available()
            .ok_or("a commit answers with a basis")?;
    }
    ensure_eq!(writer.read(FILE)?.bytes, b"three", "the site after both");
    Ok(())
}

/// A save that changed nothing, made on a basis read at an earlier
/// coordinate, leaves that basis valid. The basis it answers with is valid
/// too, whether or not it is the same one. The answer may name the reading
/// of either coordinate, and under one key there is one reading.
fn an_unchanged_proposal_keeps_the_basis_it_was_made_on<S: Subject>(subject: &S) -> CaseResult {
    for use_the_answer in [true, false] {
        let mut writer = Writer::open(subject)?;
        let read = writer.read(FILE)?;
        writer.commit(1, OTHER, b"moved")?;

        let receipt = writer.propose(2, FILE, read.basis, HELD)?;
        ensure!(unchanged(&receipt), "got {:?}", receipt.decision);
        let updated = receipt.updated_basis();
        let basis = if use_the_answer {
            *updated.available().ok_or("it answers with a basis")?
        } else {
            read.basis
        };
        let next = writer.propose(3, FILE, basis, b"two")?;
        ensure!(committed(&next), "the basis holds, got {:?}", next.decision);
    }

    // On its own, because a read issues a token again.
    let mut writer = Writer::open(subject)?;
    let before = writer.read(FILE)?;
    writer.commit(1, OTHER, b"moved")?;
    let receipt = writer.propose(2, FILE, before.basis, HELD)?;
    let answer = receipt.decision.projection().ok_or("a reading")?;
    for read in [before, writer.read(FILE)?] {
        ensure!(
            read.reading != answer.reading || read == *answer,
            "two readings under one key: {read:?} and {answer:?}"
        );
    }
    Ok(())
}

/// Two readings of one site at two coordinates are different readings, also
/// when they carry the same bytes.
fn a_reading_names_its_causal_site_coordinate_law_and_aperture<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let resolved = writer.run.aperture.resolve(site(FILE)?);
    let before = writer.read(FILE)?;
    ensure_eq!(Ok(before.reading.causal_site), resolved, "the causal site");
    ensure_eq!(before.reading.law, FileOpticLaw::CONTENT, "the optic law");
    ensure_eq!(
        before.reading.aperture,
        FileOpticAperture::WHOLE_SITE,
        "the optic aperture"
    );
    ensure_eq!(before.site_id, site(FILE)?, "the host file site");

    writer.commit(1, OTHER, b"moved")?;
    let after = writer.read(FILE)?;
    ensure_eq!(seen(&after), seen(&before), "what was read");
    ensure_ne!(after.reading, before.reading, "the readings");
    ensure_ne!(after.basis, before.basis, "their tokens");
    Ok(())
}

/// Equal bytes do not establish causal identity.
fn two_causal_sites_holding_identical_bytes_yield_different_readings_and_tokens<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let first = writer.read(FILE)?;
    let second = writer.read(OTHER)?;
    ensure_eq!(first.content_digest, second.content_digest, "the content");
    ensure_eq!(
        first.reading.coordinate,
        second.reading.coordinate,
        "the coordinate"
    );
    ensure_ne!(
        first.reading.causal_site,
        second.reading.causal_site,
        "the causal sites"
    );
    ensure_ne!(first.basis, second.basis, "the tokens");

    let crossed = writer.propose(1, OTHER, first.basis, b"two")?;
    ensure_eq!(crossed.decision, UNKNOWN_BASIS, "the other site's token");
    ensure_eq!(writer.read(OTHER)?.bytes, HELD, "the site after it");
    Ok(())
}

fn a_proposal_on_the_current_basis_that_changes_content_is_committed<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let read = writer.read(FILE)?;

    let receipt = writer.propose(1, FILE, read.basis, b"two")?;

    let current = writer.read(FILE)?;
    ensure_eq!(current.bytes, b"two", "the site after it");
    ensure_ne!(current.basis, read.basis, "the basis before and after");
    ensure_eq!(receipt.site_id, site(FILE)?, "the site of the receipt");
    ensure_eq!(receipt.previous_basis, read.basis, "the basis replaced");
    let want = FileContentDecision::Committed {
        projection: current,
    };
    ensure_eq!(receipt.decision, want, "the decision");
    Ok(())
}

/// A grant that gives nothing and one that does not cover the site are one
/// denial each, for a site that is there and for one that is not. Neither
/// the value nor what it prints tells the two apart.
fn a_read_without_authority_gets_one_denial_whether_or_not_the_site_is_there<S: Subject>(
    subject: &S,
) -> CaseResult {
    let both: &[&[u8]] = &[FILE, ABSENT];
    let neither: &[&[u8]] = &[OTHER];
    for (discover, read_content, covers) in [
        (false, false, both),
        (false, false, neither),
        (true, false, neither),
        (false, true, neither),
        (true, true, neither),
    ] {
        let Some(mut aperture) = granted(subject, discover, read_content, covers)? else {
            return Ok(());
        };
        for name in [FILE, ABSENT] {
            let resolved = aperture.resolve(site(name)?);
            ensure_eq!(resolved, Err(FileDiscoveryError::Denied), "resolving it");
            let read = aperture.projection(site(name)?);
            ensure_eq!(read, Err(FileReadError::Denied), "reading it");
        }
    }
    Ok(())
}

/// It learns that a file is there and that none is, and it is not given the
/// content of the one that is.
fn a_caller_that_may_only_discover_is_told_what_is_there_and_no_content<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(mut aperture) = granted(subject, true, false, &[FILE, ABSENT])? else {
        return Ok(());
    };
    let there = aperture.resolve(site(FILE)?);
    ensure!(there.is_ok(), "the file is there, got {there:?}");
    let read = aperture.projection(site(FILE)?);
    ensure_eq!(read, Err(FileReadError::ContentDenied), "reading it");

    let absent = aperture.resolve(site(ABSENT)?);
    ensure_eq!(absent, Err(FileDiscoveryError::Absent), "the absent one");
    let read = aperture.projection(site(ABSENT)?);
    ensure_eq!(read, Err(FileReadError::Absent), "reading the absent one");
    Ok(())
}

/// It gets the content of a file that is there. Of one that is not it gets
/// the denial, and it may not ask which files are there.
fn a_caller_that_may_only_read_content_is_told_of_no_absence<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(mut aperture) = granted(subject, false, true, &[FILE, ABSENT])? else {
        return Ok(());
    };
    let read = aperture.projection(site(FILE)?)?;
    ensure_eq!(read.bytes, HELD, "the content");
    let read = aperture.projection(site(ABSENT)?);
    ensure_eq!(read, Err(FileReadError::Denied), "reading the absent one");
    for name in [FILE, ABSENT] {
        let resolved = aperture.resolve(site(name)?);
        ensure_eq!(resolved, Err(FileDiscoveryError::Denied), "resolving it");
    }
    Ok(())
}

fn a_caller_that_may_discover_and_read_is_told_both<S: Subject>(subject: &S) -> CaseResult {
    let Some(mut aperture) = granted(subject, true, true, &[FILE, ABSENT])? else {
        return Ok(());
    };
    let read = aperture.projection(site(FILE)?)?;
    ensure_eq!(read.bytes, HELD, "the content");
    let there = aperture.resolve(site(FILE)?);
    ensure_eq!(there, Ok(read.reading.causal_site), "the causal site");

    let absent = aperture.resolve(site(ABSENT)?);
    ensure_eq!(absent, Err(FileDiscoveryError::Absent), "the absent one");
    let read = aperture.projection(site(ABSENT)?);
    ensure_eq!(read, Err(FileReadError::Absent), "reading the absent one");
    Ok(())
}

/// The denial comes before anything about the name, its group or whether the
/// aperture has names. The authority to read content does not help.
fn a_name_read_without_the_authority_to_discover_gets_one_denial<S: Subject>(
    subject: &S,
) -> CaseResult {
    let name = root_name(FILE)?;
    let below = FileName {
        group: FileGroupId::under(&name),
        label: name.label.clone(),
    };
    for read_content in [false, true] {
        let Some(mut aperture) = granted(subject, false, read_content, &[FILE, ABSENT])? else {
            return Ok(());
        };
        for asked in [&name, &root_name(ABSENT)?, &below] {
            let answer = aperture.read_name(asked);
            ensure_eq!(answer, Err(FileNameReadError::Denied), "a name read");
        }
    }
    Ok(())
}

fn a_proposal_for_a_site_the_aperture_never_saw_is_obstructed_as_unresolved<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let known = writer.read(FILE)?;
    let absent = site(ABSENT)?;

    let receipt = writer.propose(1, ABSENT, known.basis, b"two")?;

    ensure_eq!(receipt.site_id, absent, "the site of the receipt");
    let want = obstructed(FileObstructionReason::UnresolvedSite);
    ensure_eq!(receipt.decision, want, "a save to a site not held");
    // With a policy, this caller is one that may discover it.
    let missing = FileBindingFailure::Missing;
    let (unresolved, unread) = if granted(subject, true, true, &[])?.is_some() {
        (FileDiscoveryError::Absent, FileReadError::Absent)
    } else {
        (
            FileDiscoveryError::Unresolved(missing),
            FileReadError::Unresolved(missing),
        )
    };
    let resolved = writer.run.aperture.resolve(absent);
    ensure_eq!(resolved, Err(unresolved), "resolving it");
    let read = writer.run.aperture.projection(absent);
    ensure_eq!(read, Err(unread), "reading it");
    ensure_eq!(seen(&writer.read(FILE)?), seen(&known), "the site held");
    Ok(())
}

/// Only a decision that accepted the proposal has a projection, and only an
/// obstruction has a reason.
fn an_obstruction_has_a_reason_and_no_projection<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let same = writer.propose(1, FILE, basis, HELD)?.decision;
    let saved = writer.propose(2, FILE, basis, b"two")?.decision;
    let stale = writer.propose(3, FILE, basis, b"three")?.decision;

    for accepted in [&same, &saved] {
        ensure_eq!(accepted.obstruction(), None, "an accepted proposal");
        ensure!(accepted.projection().is_some(), "got {accepted:?}");
    }
    let reason = Some(FileObstructionReason::StaleBasis);
    ensure_eq!(stale.obstruction(), reason, "a refused proposal");
    ensure_eq!(stale.projection(), None, "a refused proposal");
    Ok(())
}

/// The site is not written a second time, even after another operation has
/// moved it on.
fn a_retry_with_the_same_operation_id_and_input_returns_the_first_decision<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    let first = writer.run.send(&save)?;
    ensure!(committed(&first), "got {:?}", first.decision);
    let after_first = writer.read(FILE)?;

    ensure_eq!(writer.run.send(&save)?, first, "a retry at once");
    ensure_eq!(writer.read(FILE)?, after_first, "the reading after it");

    writer.commit(2, FILE, b"three")?;
    let after_second = writer.read(FILE)?;
    ensure_eq!(writer.run.send(&save)?, first, "a retry after another save");
    ensure_eq!(writer.read(FILE)?, after_second, "the reading after it");
    ensure_eq!(after_second.bytes, b"three", "the site");
    Ok(())
}

/// Each decision is answered again as it was, its revisions included.
fn a_retry_gets_the_first_receipt_field_for_field<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let saves = [
        writer.save(1, FILE, basis, HELD)?,
        writer.save(2, FILE, basis, b"two")?,
        writer.save(3, FILE, basis, b"three")?,
    ];
    let mut first = Vec::new();
    for save in &saves {
        first.push(writer.run.send(save)?);
    }
    writer.commit(4, FILE, b"four")?;

    for (save, first) in saves.iter().zip(&first) {
        ensure_eq!(&writer.run.send(save)?, first, "a retry");
    }
    Ok(())
}

/// Other bytes or another basis under a used ID is never answered with the
/// earlier success, and does not replace the record of the first decision.
fn an_operation_id_reused_with_different_input_is_refused_and_nothing_changes<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    let first = writer.run.send(&save)?;
    let held = writer.read(FILE)?;

    let other_bytes = writer.save(1, FILE, basis, b"other")?;
    let other_basis = writer.save(1, FILE, held.basis, b"two")?;
    for other in [other_bytes, other_basis] {
        let want = reused(other.operation_id);
        ensure_eq!(writer.run.send(&other), want, "other input");
    }
    ensure_eq!(writer.read(FILE)?, held, "the reading after them");
    ensure_eq!(writer.run.send(&save)?, first, "a retry of the first");
    Ok(())
}

/// An operation ID is unique across the aperture and not for each site.
fn the_same_operation_id_on_a_second_site_is_refused_as_reuse<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    writer.commit(1, FILE, b"two")?;
    let other = writer.read(OTHER)?;

    let save = writer.save(1, OTHER, other.basis, b"two")?;
    let want = reused(save.operation_id);
    ensure_eq!(writer.run.send(&save), want, "the ID on a second site");
    ensure_eq!(writer.read(OTHER)?, other, "the second site after it");
    Ok(())
}

/// `proposal`, claiming the authority of `capability`.
fn claiming(capability: FileCapabilityRef, proposal: &FileContentProposal) -> FileContentProposal {
    FileContentProposal {
        capability,
        ..proposal.clone()
    }
}

/// Sends `proposal`, which has to be denied. The denial is one value, so it
/// has nowhere to say anything of what the proposal named.
fn denied<A: FileAperture>(run: &mut Run<A>, proposal: &FileContentProposal) -> CaseResult {
    ensure_eq!(
        run.send(proposal),
        Err(FileProposalError::Denied),
        "a proposal without authority"
    );
    Ok(())
}

/// What a caller without authority is told does not depend on what it names:
/// a site, a token, an operation, a session or an acknowledgement. Nothing at
/// the site moves, and neither does the coordinate.
fn a_proposal_without_authority_gets_one_denial_whatever_it_names<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut run = Run::open(subject, limits(3, 2))?;
    let session = run.session()?;
    let closed = run.session()?;
    run.aperture.close_session(closed)?;
    let unconfirmed = run.aperture.open_session()?;
    let ordinal = unconfirmed.ordinal().checked_add(1).ok_or("an ordinal")?;
    let never = another_ordinal(unconfirmed, ordinal);
    let left = run.read(FILE)?.basis;
    let elsewhere = run.read(OTHER)?.basis;
    let used = run.save(operation(session, 1), FILE, left, b"two")?;
    let first = run.send(&used);
    let held = run.read(FILE)?;
    let now = held.basis;

    let new = operation(session, 2);
    let bound = run.save(new, FILE, now, b"three")?;
    let mut attempts = vec![
        bound.clone(),
        run.save(new, ABSENT, now, b"three")?,
        run.save(new, FILE, MADE_UP, b"three")?,
        run.save(new, FILE, elsewhere, b"three")?,
        used.clone(),
        // Another input under the used ID, and other tokens and bytes.
        run.save(used.operation_id, FILE, now, b"three")?,
        run.save(new, FILE, left, b"three")?,
        run.save(new, FILE, now, b"two")?,
        run.save(operation(session, 9), FILE, now, b"three")?,
        bound.clone().acknowledging(1),
        bound.acknowledging(u64::MAX),
    ];
    for session in [closed, unconfirmed, never] {
        attempts.push(run.save(operation(session, 1), FILE, now, b"three")?);
    }

    for _ in 0..2 {
        for attempt in &attempts {
            denied(&mut run, &claiming(ungranted, attempt))?;
        }
    }
    ensure_eq!(run.read(FILE)?, held, "the reading after them");
    ensure_eq!(run.send(&used), first, "a retry of the used operation");
    Ok(())
}

/// Naming an operation without authority does not use it. Whoever owns the
/// session can still give it another input.
fn a_denied_proposal_takes_no_operation_id<S: Subject>(subject: &S) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let bound = writer.save(1, FILE, basis, b"theirs")?;
    let absent = writer.save(1, ABSENT, basis, b"theirs")?;
    let made_up = writer.save(1, FILE, MADE_UP, b"theirs")?;
    for attempt in [bound, absent, made_up] {
        denied(&mut writer.run, &claiming(ungranted, &attempt))?;
    }

    let receipt = writer.propose(1, FILE, basis, b"mine")?;
    ensure!(
        committed(&receipt),
        "the operation is still new, got {:?}",
        receipt.decision
    );
    Ok(())
}

/// A denied proposal acknowledges nothing for the session it names, and takes
/// no room in its window.
fn a_denied_proposal_moves_no_window_and_forgets_nothing<S: Subject>(subject: &S) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(session, 1), FILE, basis, b"two")?;
    let answer = run.send(&first);
    let second = run.save(operation(session, 2), FILE, basis, b"three")?;
    let third = run.save(operation(session, 3), FILE, basis, b"three")?;
    for attempt in [&second, &third] {
        let attempt = attempt.clone().acknowledging(1);
        denied(&mut run, &claiming(ungranted, &attempt))?;
    }

    let full = Err(FileProposalError::WindowFull {
        operation_id: third.operation_id,
        last: 2,
    });
    ensure_eq!(run.send(&third), full, "one past the window");
    ensure_eq!(run.send(&first), answer, "a retry of the first");
    ensure_eq!(run.send(&second)?.decision, STALE, "the next in the window");
    Ok(())
}

/// A denial is no settlement of the operation it was sent as. A caller that
/// takes it for one and acknowledges that number is refused, until the
/// operation is decided.
fn a_denied_proposal_is_not_settled_and_cannot_be_acknowledged<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let first = writer.save(1, FILE, basis, b"two")?;
    denied(&mut writer.run, &claiming(ungranted, &first))?;

    let second = writer.save(2, FILE, basis, b"two")?.acknowledging(1);
    let unsettled = malformed(FileApertureError::UnsettledAcknowledged {
        session: first.operation_id.session(),
        number: first.operation_id.number(),
    });
    ensure_eq!(writer.run.send(&second), unsettled, "acknowledging it");
    let receipt = writer.run.send(&first)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    let receipt = writer.run.send(&second)?;
    ensure_eq!(receipt.decision, STALE, "acknowledging it once decided");
    Ok(())
}

/// The same request is denied in the same way before and after the operation
/// it names was admitted, and the operation keeps the decision it got.
fn an_admitted_operation_has_one_settlement_whatever_is_denied_under_its_id<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    let refused = writer.save(2, ABSENT, basis, b"two")?;
    for admitted in [save, refused] {
        let attempt = claiming(ungranted, &admitted);
        denied(&mut writer.run, &attempt)?;
        let settled = writer.run.send(&admitted)?;
        denied(&mut writer.run, &attempt)?;
        ensure_eq!(writer.run.send(&admitted)?, settled, "a retry");
    }
    ensure_eq!(writer.read(FILE)?.bytes, b"two", "the site after them");
    Ok(())
}

/// A denied retry says nothing of the operation it was sent for, so it frees
/// no number. A caller that takes it for "nothing happened" and gives the
/// number to other content is told of the reuse, and its first save had
/// landed. Sent again with authority, the first input gets its first receipt,
/// and that settles the number.
fn a_denied_retry_does_not_free_the_number_of_its_operation<S: Subject>(subject: &S) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    let first = writer.run.send(&save)?;
    ensure!(committed(&first), "got {:?}", first.decision);
    denied(&mut writer.run, &claiming(ungranted, &save))?;

    let now = writer.read(FILE)?.basis;
    let other = writer.save(1, FILE, now, b"three")?;
    ensure_eq!(
        writer.run.send(&other),
        reused(save.operation_id),
        "a reuse"
    );
    ensure_eq!(writer.read(FILE)?.bytes, b"two", "the site after it");
    ensure_eq!(writer.run.send(&save)?, first, "the same input again");
    let next = writer.save(2, FILE, now, b"three")?.acknowledging(1);
    let receipt = writer.run.send(&next)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// A caller with authority of its own names a session of somebody else, as it
/// is, in another life, and one nobody was issued. The answer is one denial,
/// also for a request that is malformed in another way. The session it does
/// not name moves no less than the one it names.
fn a_session_of_another_authority_is_denied_and_stays_its_owners<S: Subject>(
    subject: &S,
) -> CaseResult {
    let Some(ungranted) = subject.ungranted() else {
        return Ok(());
    };
    let mut run = Run::open(subject, limits(2, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(session, 1), FILE, basis, b"two")?;
    let answer = run.send(&first);
    let held = run.read(FILE)?;

    let authority = FileSessionAuthority::for_capability(ungranted);
    for incarnation in [session.incarnation(), another_life(session)] {
        for ordinal in [session.ordinal(), u64::MAX] {
            let theirs = FileSessionId::from_parts(authority, incarnation, ordinal);
            for number in [1, 2, 9] {
                let save = run.save(operation(theirs, number), FILE, held.basis, b"three")?;
                for through in [0, 1, u64::MAX] {
                    denied(&mut run, &save.clone().acknowledging(through))?;
                }
            }
            let denied = Err(FileSessionError::Denied);
            ensure_eq!(run.aperture.confirm_session(theirs), denied, "confirming");
            ensure_eq!(run.aperture.close_session(theirs), denied, "closing");
        }
    }

    ensure_eq!(run.read(FILE)?, held, "the reading after them");
    ensure_eq!(run.send(&first), answer, "a retry in the caller's own");
    let third = run.save(operation(session, 3), FILE, held.basis, b"three")?;
    let full = Err(FileProposalError::WindowFull {
        operation_id: third.operation_id,
        last: 2,
    });
    ensure_eq!(run.send(&third), full, "the window did not move");
    let second = run.save(operation(session, 2), FILE, held.basis, b"three")?;
    let receipt = run.send(&second)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// The capability is part of what an operation ID names. An aperture without
/// a policy refuses the ID as reused. One with a policy denies a capability
/// it did not grant before it says anything of the ID. Neither gives the
/// first decision away.
fn the_same_operation_id_under_another_capability_is_never_answered_as_a_retry<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    let first = writer.run.send(&save)?;
    let held = writer.read(FILE)?;

    let mut other = save.clone();
    other.capability = FileCapabilityRef::from_bytes(save.capability.as_bytes().map(|byte| !byte));
    let answer = writer.run.send(&other);
    ensure!(
        answer == Err(FileProposalError::Denied) || answer == reused(other.operation_id),
        "a reuse or a denial, got {answer:?}"
    );
    ensure_eq!(seen(&writer.read(FILE)?), seen(&held), "the site after it");
    ensure_eq!(writer.run.send(&save)?, first, "a retry of the first");
    Ok(())
}

/// A refusal is remembered like any other decision, also one an aperture
/// could give without recording anything. The ID stays bound to the input it
/// was refused with: sent again it gets the same receipt, and with input
/// that would now commit it is a reuse.
fn an_operation_refused_for_its_site_or_its_token_keeps_its_input<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let read = writer.read(FILE)?;
    let absent = writer.save(1, ABSENT, read.basis, b"two")?;
    let made_up = writer.save(2, FILE, MADE_UP, b"two")?;

    for refused in [absent, made_up] {
        let first = writer.run.send(&refused)?;
        ensure!(
            first.decision.obstruction().is_some(),
            "got {:?}",
            first.decision
        );
        let number = refused.operation_id.number().get();
        let valid = writer.save(number, FILE, read.basis, b"two")?;
        let want = reused(refused.operation_id);
        ensure_eq!(writer.run.send(&valid), want, "the ID with valid input");
        ensure_eq!(writer.run.send(&refused)?, first, "a retry of the refusal");
    }
    ensure_eq!(writer.read(FILE)?.bytes, HELD, "the site after them");
    Ok(())
}

/// The second writer is told its basis is stale. It is not told the first
/// writer's save was its own.
fn two_writers_with_one_basis_and_the_same_bytes_get_two_decisions<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let first = writer.propose(1, FILE, basis, b"two")?;
    let second = writer.propose(2, FILE, basis, b"two")?;
    ensure!(committed(&first), "got {:?}", first.decision);
    ensure_eq!(second.decision, STALE, "the second writer's save");
    Ok(())
}

/// Several operations wait at once and are decided in the order they arrive.
fn operations_of_one_session_are_decided_in_any_order<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let mut answers = Vec::new();
    for (number, bytes) in [(3, b"c"), (1, b"a"), (2, b"b")] {
        let save = writer.save(number, FILE, basis, bytes)?;
        let receipt = writer.run.send(&save)?;
        answers.push((save, receipt));
    }

    let decisions = answers.iter().map(|(_, receipt)| &receipt.decision);
    let stale = decisions.skip(1).all(|decision| *decision == STALE);
    ensure!(committed(&answers[0].1) && stale, "got {answers:?}");
    for (save, first) in &answers {
        ensure_eq!(&writer.run.send(save)?, first, "a retry");
    }
    Ok(())
}

/// A number is unique in its session. Two issuers use the same ones.
fn one_number_in_two_sessions_is_two_operations<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(2, 2))?;
    let sessions = [run.session()?, run.session()?];
    ensure_ne!(sessions[0], sessions[1], "the sessions of two issuers");
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(sessions[0], 1), FILE, basis, b"two")?;
    let second = run.save(operation(sessions[1], 1), FILE, basis, b"two")?;

    let committed_first = run.send(&first)?;
    ensure!(committed(&committed_first), "got {committed_first:?}");
    let refused = run.send(&second)?;
    ensure_eq!(refused.decision, STALE, "the other session's save");
    ensure_eq!(run.send(&first)?, committed_first, "a retry of the first");
    Ok(())
}

/// A save that committed is not told later that it was refused, and it is not
/// made twice.
fn a_forgotten_save_is_recovered_or_unknown_and_never_decided_again<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let save = run.save(operation(session, 1), FILE, basis, b"two")?;
    let first = run.send(&save);
    let current = run.read(FILE)?.basis;
    let next = run.save(operation(session, 2), FILE, current, b"three")?;
    run.send(&next.acknowledging(1))?;
    let held = run.read(FILE)?;

    let retried = run.send(&save);
    ensure!(
        retried == first || retried == unknown(save.operation_id),
        "the first receipt or an unknown outcome, got {retried:?}"
    );
    ensure_eq!(run.read(FILE)?, held, "the reading after it");
    ensure_eq!(held.bytes, b"three", "the site");
    Ok(())
}

/// With other input a forgotten operation is a reuse to an aperture that
/// recovers it, and unknown to one that cannot.
fn a_forgotten_identity_is_not_decided_with_other_input_either<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = operation(session, 1);
    run.send(&run.save(first, FILE, basis, b"two")?)?;
    let current = run.read(FILE)?.basis;
    let next = run.save(operation(session, 2), FILE, current, b"two")?;
    run.send(&next.acknowledging(1))?;

    let answer = run.send(&run.save(first, FILE, current, b"other")?);
    ensure!(
        answer == unknown(first) || answer == reused(first),
        "an unknown outcome or a reuse, got {answer:?}"
    );
    ensure_eq!(run.read(FILE)?.bytes, b"two", "the site after it");
    Ok(())
}

/// An operation past the window gets no decision and can be proposed again.
/// A slow operation is never pushed out by the ones after it.
fn a_full_window_refuses_new_work_and_forgets_nothing<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(session, 1), FILE, basis, b"two")?;
    let answer = run.send(&first);
    run.send(&run.save(operation(session, 2), FILE, basis, b"two")?)?;
    let third = run.save(operation(session, 3), FILE, basis, b"three")?;

    let full = Err(FileProposalError::WindowFull {
        operation_id: third.operation_id,
        last: 2,
    });
    ensure_eq!(run.send(&third), full, "a third operation");
    ensure_eq!(run.send(&first), answer, "a retry of the first");
    ensure_eq!(run.read(FILE)?.bytes, b"two", "the site");

    let decided = run.send(&third.acknowledging(1))?;
    ensure_eq!(decided.decision, STALE, "the third once there is room");
    Ok(())
}

/// An acknowledgement is taken from a proposal that gets no decision itself,
/// and an older one that arrives late takes nothing back.
fn an_acknowledgement_only_moves_forward<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let full = |number| {
        Err(FileProposalError::WindowFull {
            operation_id: operation(session, number),
            last: 3,
        })
    };
    run.send(&run.save(operation(session, 1), FILE, basis, b"two")?)?;
    let second = run.save(operation(session, 2), FILE, basis, b"two")?;
    let answer = run.send(&second);

    let far = run.save(operation(session, 9), FILE, basis, b"two")?;
    ensure_eq!(
        run.send(&far.acknowledging(1)),
        full(9),
        "one past the window"
    );
    // The retry was sent before the first operation was acknowledged.
    ensure_eq!(run.send(&second), answer, "a late retry of the second");
    let fourth = run.save(operation(session, 4), FILE, basis, b"two")?;
    ensure_eq!(run.send(&fourth), full(4), "one past the moved window");
    let third = run.save(operation(session, 3), FILE, basis, b"two")?;
    ensure_eq!(run.send(&third)?.decision, STALE, "one inside it");
    Ok(())
}

/// Nobody can be finished with an operation that was not decided, or with
/// the one they propose.
fn an_unsettled_operation_cannot_be_acknowledged<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 4))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(session, 1), FILE, basis, b"two")?;
    let settled = run.send(&first);
    // The second was never decided, and the third is what is proposed. An
    // aperture may name either when the acknowledgement covers both.
    let unsettled = |number| {
        malformed(FileApertureError::UnsettledAcknowledged {
            session,
            number: operation(session, number).number(),
        })
    };

    let third = run.save(operation(session, 3), FILE, basis, b"two")?;
    for through in [2, 3, 4, u64::MAX] {
        let answer = run.send(&third.clone().acknowledging(through));
        ensure!(
            answer == unsettled(2) || (through > 2 && answer == unsettled(3)),
            "acknowledging through {through}: got {answer:?}"
        );
    }
    // However far it reaches, the answer is the second.
    let largest = run.save(operation(session, u64::MAX), FILE, basis, b"two")?;
    let answer = run.send(&largest.acknowledging(u64::MAX - 1));
    ensure_eq!(answer, unsettled(2), "acknowledging almost every number");
    ensure_eq!(run.send(&first), settled, "a retry of the first");
    Ok(())
}

/// A malformed request leaves its acknowledgement untaken.
fn a_reused_identity_acknowledges_nothing<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(session, 1), FILE, basis, b"two")?;
    let answer = run.send(&first);
    let second = operation(session, 2);
    run.send(&run.save(second, FILE, basis, b"two")?)?;

    let other = run.save(second, FILE, basis, b"other")?.acknowledging(1);
    ensure_eq!(
        run.send(&other),
        reused(second),
        "the second with other bytes"
    );
    ensure_eq!(run.send(&first), answer, "a retry of the first");
    let third = run.save(operation(session, 3), FILE, basis, b"two")?;
    let full = Err(FileProposalError::WindowFull {
        operation_id: third.operation_id,
        last: 2,
    });
    ensure_eq!(run.send(&third), full, "the window did not move");
    Ok(())
}

/// A session that is in use is never taken away to make room for another,
/// and an identity is never issued twice.
fn a_full_aperture_refuses_a_session_and_keeps_every_answer<S: Subject>(subject: &S) -> CaseResult {
    let limits = limits(2, 2);
    let mut run = Run::open(subject, limits)?;
    let held = [run.session()?, run.session()?];
    let basis = run.read(FILE)?.basis;
    let first = run.save(operation(held[0], 1), FILE, basis, b"two")?;
    let answer = run.send(&first);

    let no_room = Err(FileSessionError::NoRoom {
        limit: limits.sessions,
    });
    ensure_eq!(run.aperture.open_session(), no_room, "a third session");
    ensure_eq!(run.send(&first), answer, "a retry in the first session");

    run.aperture.close_session(held[1])?;
    let next = run.session()?;
    ensure!(!held.contains(&next), "session {next} was issued twice");
    Ok(())
}

/// When every session is taken, one that nobody confirmed gives way and not
/// the confirmed one. Its issuer learns it from the confirmation. Nothing was
/// decided in it, because a save before confirming is malformed.
fn a_session_nobody_confirmed_gives_way<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(2, 2))?;
    let confirmed = run.session()?;
    let unheard = run.aperture.open_session()?;
    let basis = run.read(FILE)?.basis;
    let early = run.save(operation(unheard, 1), FILE, basis, b"two")?;
    let unconfirmed = malformed(FileApertureError::UnconfirmedSession { session: unheard });
    ensure_eq!(run.send(&early), unconfirmed, "a save before confirming");

    let third = run.aperture.open_session()?;
    let gone = Err(FileSessionError::NotLive { session: unheard });
    let answer = run.aperture.confirm_session(unheard);
    ensure_eq!(answer, gone, "confirming the one that gave way");
    for session in [confirmed, third, third] {
        run.aperture.confirm_session(session)?;
    }
    let save = run.save(operation(third, 1), FILE, basis, b"two")?;
    let receipt = run.send(&save)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// An issuer can close a session it never confirmed, and that makes room.
fn an_unconfirmed_session_can_be_closed<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 1))?;
    let abandoned = run.aperture.open_session()?;
    run.aperture.close_session(abandoned)?;
    let gone = Err(FileSessionError::NotLive { session: abandoned });
    let confirmed = run.aperture.confirm_session(abandoned);
    ensure_eq!(confirmed, gone, "confirming a closed session");
    run.session()?;
    Ok(())
}

/// A request that still arrives for a closed session is not decided, also
/// when it never was.
fn a_closed_session_decides_nothing_more<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let closed = run.session()?;
    let basis = run.read(FILE)?.basis;
    let decided = run.save(operation(closed, 1), FILE, basis, b"two")?;
    let answer = run.send(&decided);
    let current = run.read(FILE)?.basis;
    let never = run.save(operation(closed, 2), FILE, current, b"three")?;

    run.aperture.close_session(closed)?;
    run.aperture.close_session(closed)?;

    let late = run.send(&decided);
    ensure!(
        late == answer || late == unknown(decided.operation_id),
        "the first receipt or an unknown outcome, got {late:?}"
    );
    let want = unknown(never.operation_id);
    ensure_eq!(run.send(&never), want, "one that was never decided");
    ensure_eq!(run.read(FILE)?.bytes, b"two", "the site after them");
    Ok(())
}

/// A session the aperture has not issued yet cannot hold a decision.
fn a_session_that_was_never_issued_is_malformed<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(2, 2))?;
    let issued = run.session()?;
    let ordinal = issued.ordinal().checked_add(1).ok_or("a next ordinal")?;
    let never = another_ordinal(issued, ordinal);
    let basis = run.read(FILE)?.basis;
    let save = run.save(operation(never, 1), FILE, basis, b"two")?;
    let want = malformed(FileApertureError::UnknownSession { session: never });
    ensure_eq!(run.send(&save), want, "a session never issued");
    ensure_eq!(run.read(FILE)?.bytes, HELD, "the site after it");
    Ok(())
}

/// The caller's own session from a life of the aperture that is not this one.
/// What was decided there is not known here, so nothing is decided again. It
/// cannot be confirmed, and closing it ends nothing.
fn a_session_of_another_life_decides_nothing<S: Subject>(subject: &S) -> CaseResult {
    let mut run = Run::open(subject, limits(1, 2))?;
    let session = run.session()?;
    let before = FileSessionId::from_parts(
        session.authority(),
        another_life(session),
        session.ordinal(),
    );
    let basis = run.read(FILE)?.basis;
    let save = run.save(operation(before, 1), FILE, basis, b"two")?;
    ensure_eq!(run.send(&save), unknown(save.operation_id), "a save in it");
    let gone = Err(FileSessionError::NotLive { session: before });
    ensure_eq!(run.aperture.confirm_session(before), gone, "confirming it");
    run.aperture.close_session(before)?;
    ensure_eq!(run.read(FILE)?.bytes, HELD, "the site after it");
    let save = run.save(operation(session, 1), FILE, basis, b"two")?;
    let receipt = run.send(&save)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// The constructor stamps the version this crate states, and a request in
/// that version is decided.
fn a_request_built_with_the_current_contract_version_is_accepted<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let save = writer.save(1, FILE, basis, b"two")?;
    ensure_eq!(
        save.contract_version,
        FileContractVersion::CURRENT,
        "the version stamped"
    );
    let receipt = writer.run.send(&save)?;
    ensure!(committed(&receipt), "got {:?}", receipt.decision);
    Ok(())
}

/// Nothing is remembered of a request in another version: the same operation
/// ID in the supported version is then decided as a new operation.
fn a_request_in_an_unsupported_contract_version_is_malformed_and_decides_nothing<S: Subject>(
    subject: &S,
) -> CaseResult {
    for number in [0, 1, 2, u32::MAX] {
        let version = FileContractVersion::from_u32(number);
        let mut writer = Writer::open(subject)?;
        let read = writer.read(FILE)?;
        let save = writer.save(1, FILE, read.basis, b"two")?;
        let mut other = save.clone();
        other.contract_version = version;

        ensure_eq!(writer.run.send(&other), unsupported(version), "it");
        ensure_eq!(writer.read(FILE)?, read, "the reading after it");
        let receipt = writer.run.send(&save)?;
        ensure!(
            committed(&receipt),
            "the operation is still new, got {:?}",
            receipt.decision
        );
    }
    Ok(())
}

/// Nothing else in a request of another version has to mean what the aperture
/// takes it to mean. One that would otherwise be obstructed, or refused as a
/// reused operation ID, is refused for its version.
fn an_unsupported_contract_version_is_reported_before_anything_else_is_read<S: Subject>(
    subject: &S,
) -> CaseResult {
    let version = FileContractVersion::from_u32(2);
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    writer.commit(1, FILE, b"two")?;

    let unresolved = writer.save(2, ABSENT, basis, b"two")?;
    let reused = writer.save(1, FILE, basis, b"three")?;
    let itself = writer.save(3, FILE, basis, b"three")?.acknowledging(3);
    for mut proposal in [unresolved, reused, itself] {
        proposal.contract_version = version;
        ensure_eq!(writer.run.send(&proposal), unsupported(version), "it");
    }
    Ok(())
}

/// The receipt names the operation, the bytes proposed and held, the revision
/// replaced and the one that replaced it, and the basis the next save is
/// made on.
fn a_committed_receipt_accounts_for_what_was_replaced_and_what_replaced_it<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let first = writer.commit(1, FILE, b"two")?;
    let after = writer.read(FILE)?;
    let second = writer.propose(2, FILE, after.basis, b"three")?;

    let digest = FileContentDigest::for_bytes(b"two");
    let id = operation(writer.session, 1);
    ensure_eq!(first.operation_id, id, "the operation");
    ensure_eq!(first.input_digest, digest, "the input digest");
    let result = first.result_digest();
    ensure_eq!(result, FileEvidence::Available(digest), "the result digest");
    let basis = first.updated_basis();
    ensure_eq!(
        basis,
        FileEvidence::Available(after.basis),
        "the next basis"
    );
    let (prior, settled) = (&first.prior_revision, &first.settled_revision);
    let same = one_revision(prior, settled);
    ensure_ne!(same, Some(true), "the revisions before and after");
    let same = one_revision(&second.prior_revision, settled);
    ensure_ne!(same, Some(false), "the revision the second save replaced");
    Ok(())
}

fn an_unchanged_receipt_settles_the_revision_it_was_made_on<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let receipt = writer.propose(1, FILE, basis, HELD)?;

    ensure!(unchanged(&receipt), "got {:?}", receipt.decision);
    let same = one_revision(&receipt.prior_revision, &receipt.settled_revision);
    ensure_ne!(same, Some(false), "the revision it was made on");
    let digest = FileEvidence::Available(FileContentDigest::for_bytes(HELD));
    ensure_eq!(receipt.result_digest(), digest, "the result digest");
    let next = receipt.updated_basis();
    ensure!(next.available().is_some(), "a next basis, got {next:?}");
    Ok(())
}

/// A refusal settles nothing, and the receipt says that where a result would
/// be. The digest of the refused bytes is known. There is no revision to name
/// for a basis that was never issued or a site that resolves to nothing. For
/// a stale basis one is named or left unavailable, and never a wrong one.
fn an_obstructed_receipt_says_there_is_no_result<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let basis = writer.read(FILE)?.basis;
    let saved = writer.propose(1, FILE, basis, b"two")?;

    let stale = writer.propose(2, FILE, basis, b"three")?;
    let unresolved = writer.propose(3, ABSENT, basis, b"three")?;
    let unknown = writer.propose(4, FILE, MADE_UP, b"three")?;

    let same = one_revision(&stale.prior_revision, &saved.prior_revision);
    ensure_ne!(
        same,
        Some(false),
        "the revision the stale basis was read at"
    );
    for receipt in [&unresolved, &unknown] {
        let prior = &receipt.prior_revision;
        ensure!(prior.available().is_none(), "got {prior:?}");
    }
    for receipt in [stale, unresolved, unknown] {
        let digest = FileContentDigest::for_bytes(b"three");
        ensure_eq!(receipt.input_digest, digest, "the refused bytes");
        ensure_eq!(receipt.result_digest().available(), None, "a result");
        ensure_eq!(receipt.updated_basis().available(), None, "a next basis");
        let settled = &receipt.settled_revision;
        ensure_eq!(settled.available(), None, "a settled revision");
    }
    Ok(())
}

/// A revision is not its content.
fn a_site_that_returned_to_the_same_bytes_is_at_another_revision<S: Subject>(
    subject: &S,
) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let away = writer.commit(1, FILE, b"two")?;
    let back = writer.commit(2, FILE, HELD)?;
    let same = one_revision(&back.settled_revision, &away.prior_revision);
    ensure_ne!(same, Some(true), "two revisions of the bytes");
    Ok(())
}

/// Two sites that hold the same bytes are at two revisions, and a revision's
/// bytes are not those of the basis for the same content.
fn a_revision_names_its_causal_site_and_is_not_a_basis<S: Subject>(subject: &S) -> CaseResult {
    let mut writer = Writer::open(subject)?;
    let here = writer.read(FILE)?.basis;
    let there = writer.read(OTHER)?.basis;
    let here = writer.propose(1, FILE, here, HELD)?;
    let there = writer.propose(2, OTHER, there, HELD)?;

    let same = one_revision(&here.settled_revision, &there.settled_revision);
    ensure_ne!(same, Some(true), "the revisions of two sites");
    let basis = here.updated_basis();
    let basis = basis.available().map(|basis| *basis.as_bytes());
    if let Some(revision) = here.settled_revision.available() {
        ensure_ne!(Some(*revision.as_bytes()), basis, "a revision and a basis");
    }
    Ok(())
}
