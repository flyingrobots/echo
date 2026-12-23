// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! An operation's settlement does not change because an aperture forgot it.
//!
//! The rules are under "Identity and retries" in
//! `docs/topics/FileAperture.md`.

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingScope,
    FileCapabilityRef, FileContentDecision, FileContentIntentReceipt, FileContentProposal,
    FileObstructionReason, FileOperationId, FileProposalError, FileSessionAuthority,
    FileSessionError, FileSessionId, FileSessionLimits, FileSiteBinding, FileSiteId,
    HostFileIdentity, HostFileSnapshot, InMemoryFileAperture,
};
use std::num::{NonZeroU64, NonZeroUsize};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Settlement = Result<FileContentIntentReceipt, FileProposalError>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
/// A capability the aperture is not bound to.
const UNGRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);
const FIRST_LIFE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([1; 16]);
const SECOND_LIFE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([2; 16]);
/// The first file an aperture here is given. It holds `one`.
const FILE: &str = "/tmp/file.txt";
/// A second file, which holds `one` too once it is observed.
const LATER: &str = "/tmp/later.txt";

const fn limits(sessions: usize, window: u64) -> FileSessionLimits {
    FileSessionLimits {
        sessions: NonZeroUsize::MIN.saturating_add(sessions - 1),
        window: NonZeroU64::MIN.saturating_add(window - 1),
    }
}

fn site(path: &str) -> Result<FileSiteId, FileApertureError> {
    HostFileIdentity::new(path.as_bytes(), None)?.site_id()
}

/// Binds the file at `path` and observes it holding `one`.
fn observe(
    aperture: &mut InMemoryFileAperture,
    path: &str,
) -> Result<FileBasisToken, FileApertureError> {
    let identity = HostFileIdentity::new(path.as_bytes(), None)?;
    let host_site = identity.site_id()?;
    aperture.declare_binding(FileSiteBinding {
        scope: SCOPE,
        host_site,
        causal_site: CausalSiteId::from_bytes(*host_site.as_bytes()),
    })?;
    let observed = aperture.observe(HostFileSnapshot::new(identity, b"one".to_vec())?)?;
    Ok(observed.projection.basis)
}

/// An aperture that holds [`FILE`], and the basis of the reading of it.
fn aperture(
    limits: FileSessionLimits,
) -> Result<(InMemoryFileAperture, FileBasisToken), FileApertureError> {
    let mut aperture = InMemoryFileAperture::with_session_limits(SCOPE, FIRST_LIFE, limits);
    let basis = observe(&mut aperture, FILE)?;
    Ok((aperture, basis))
}

/// Opens a session and confirms it.
fn session(aperture: &mut InMemoryFileAperture) -> Result<FileSessionId, FileSessionError> {
    let session = aperture.open_session()?;
    aperture.confirm_session(session)?;
    Ok(session)
}

fn operation(session: FileSessionId, number: u64) -> FileOperationId {
    let number = NonZeroU64::new(number).unwrap_or(NonZeroU64::MIN);
    FileOperationId::new(session, number)
}

/// A save of `bytes` to the file at `path`, by an issuer that is finished
/// with every operation up to `acknowledged`.
fn save(
    operation_id: FileOperationId,
    acknowledged: u64,
    path: &str,
    basis: FileBasisToken,
    bytes: &[u8],
) -> Result<FileContentProposal, FileApertureError> {
    let proposal = FileContentProposal::new(operation_id, CAPABILITY, site(path)?, basis, bytes)?;
    Ok(proposal.acknowledging(acknowledged))
}

fn committed(settlement: &Settlement) -> bool {
    let decision = settlement.as_ref().map(|receipt| &receipt.decision);
    matches!(decision, Ok(FileContentDecision::Committed { .. }))
}

fn obstructed(settlement: &Settlement) -> Option<FileObstructionReason> {
    settlement.as_ref().ok()?.decision.obstruction()
}

const fn unknown(operation_id: FileOperationId) -> Settlement {
    Err(FileProposalError::OutcomeUnknown { operation_id })
}

const fn malformed(error: FileApertureError) -> Settlement {
    Err(FileProposalError::MalformedRequest(error))
}

/// An operation that was obstructed does not commit later, when what
/// obstructed it has gone.
#[test]
fn a_forgotten_obstruction_is_unknown_and_nothing_commits() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    // Another aperture that sees the same changes issues the same tokens, so
    // it can say which one this aperture will issue for a file it has not
    // seen.
    let (mut twin, _) = self::aperture(limits(1, 2))?;
    let will_be = observe(&mut twin, LATER)?;
    let session = session(&mut aperture)?;
    let early = save(operation(session, 1), 0, LATER, will_be, b"two")?;
    let first = aperture.propose_content(early.clone());
    assert_eq!(
        obstructed(&first),
        Some(FileObstructionReason::UnresolvedSite)
    );
    assert_eq!(observe(&mut aperture, LATER)?, will_be);
    let next = save(operation(session, 2), 1, FILE, basis, b"one")?;
    aperture.propose_content(next)?;

    let retried = aperture.propose_content(early);

    assert_eq!(retried, unknown(operation(session, 1)));
    assert_eq!(aperture.projection(site(LATER)?)?.bytes, b"one");

    // The same bytes under a new identity are a new attempt.
    let again = save(operation(session, 3), 2, LATER, will_be, b"two")?;
    assert!(committed(&aperture.propose_content(again)));
    Ok(())
}

/// A forgotten operation is unknown whatever it is proposed with now. The
/// aperture has nothing left to compare it with.
#[test]
fn a_forgotten_identity_is_not_decided_with_other_input_either() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    aperture.propose_content(save(operation(session, 1), 0, FILE, basis, b"two")?)?;
    let current = aperture.projection(site(FILE)?)?.basis;
    aperture.propose_content(save(operation(session, 2), 1, FILE, current, b"two")?)?;

    let other_bytes = save(operation(session, 1), 0, FILE, current, b"other")?;
    let mut other_capability = other_bytes.clone();
    other_capability.capability = FileCapabilityRef::from_bytes([0x5E; 32]);

    for proposal in [other_bytes, other_capability] {
        assert_eq!(
            aperture.propose_content(proposal),
            unknown(operation(session, 1))
        );
    }
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"two");
    Ok(())
}

/// A closed session is over. A request that still arrives for it is not
/// decided, also when it never was.
#[test]
fn a_closed_session_decides_nothing_more() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let closed = session(&mut aperture)?;
    aperture.propose_content(save(operation(closed, 1), 0, FILE, basis, b"two")?)?;
    let current = aperture.projection(site(FILE)?)?.basis;

    aperture.close_session(closed)?;
    aperture.close_session(closed)?;

    assert_eq!(aperture.remembered_operations(), 0);
    for number in [1, 2] {
        let late = save(operation(closed, number), 0, FILE, current, b"three")?;
        let answer = aperture.propose_content(late);
        assert_eq!(answer, unknown(operation(closed, number)));
    }
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"two");
    Ok(())
}

/// An aperture that was started again knows nothing of the sessions of its
/// earlier life, and does not issue one of them again.
#[test]
fn an_operation_of_an_earlier_life_is_unknown() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let before = session(&mut aperture)?;
    let first = save(operation(before, 1), 0, FILE, basis, b"two")?;
    assert!(committed(&aperture.propose_content(first.clone())));

    let mut restarted = InMemoryFileAperture::with_session_limits(SCOPE, SECOND_LIFE, limits(1, 2));
    observe(&mut restarted, FILE)?;
    // It has issued no session yet, and still cannot say that this one never
    // was.
    assert_eq!(
        restarted.propose_content(first.clone()),
        unknown(operation(before, 1))
    );
    let after = restarted.open_session()?;
    assert_eq!(
        restarted.confirm_session(before),
        Err(FileSessionError::NotLive { session: before })
    );
    let current = restarted.projection(site(FILE)?)?.basis;
    let own = save(operation(after, 1), 0, FILE, current, b"one")?;
    assert_eq!(
        restarted.propose_content(own.clone()),
        malformed(FileApertureError::UnconfirmedSession { session: after })
    );
    restarted.confirm_session(after)?;
    let answer = restarted.propose_content(own.clone());

    assert_ne!(after, before);
    assert_eq!(after.ordinal(), before.ordinal());
    assert_eq!(
        restarted.propose_content(first),
        unknown(operation(before, 1))
    );
    // What it acknowledges is not taken for the session of this life that has
    // the same ordinal.
    let late = save(operation(before, 2), 1, FILE, basis, b"two")?;
    assert_eq!(
        restarted.propose_content(late),
        unknown(operation(before, 2))
    );
    assert_eq!(restarted.propose_content(own), answer);
    restarted.close_session(before)?;
    assert_eq!(restarted.confirm_session(after), Ok(()));
    assert_eq!(restarted.projection(site(FILE)?)?.bytes, b"one");
    Ok(())
}

/// What the aperture keeps stays within the bound the README states, over a
/// run of operations many times as long.
#[test]
fn what_is_remembered_stays_within_the_limits() -> TestResult {
    let default = FileSessionLimits::default();
    assert_eq!((default.sessions.get(), default.window.get()), (16, 64));

    let (mut aperture, _) = aperture(limits(2, 3))?;
    let sessions = [session(&mut aperture)?, session(&mut aperture)?];
    let mut most = 0;
    for number in 1..=50_u64 {
        for session in sessions {
            let basis = aperture.projection(site(FILE)?)?.basis;
            let bytes = number.to_be_bytes();
            let id = operation(session, number);
            let acknowledged = number.saturating_sub(3);
            aperture.propose_content(save(id, acknowledged, FILE, basis, &bytes)?)?;
            most = most.max(aperture.remembered_operations());
        }
    }
    assert_eq!(most, 6);
    Ok(())
}

/// The widest window there is stays open after an acknowledgement.
#[test]
fn the_widest_window_does_not_wrap() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, u64::MAX))?;
    let session = session(&mut aperture)?;
    aperture.propose_content(save(operation(session, 1), 0, FILE, basis, b"one")?)?;
    for number in [2, u64::MAX] {
        let next = save(operation(session, number), 1, FILE, basis, b"one")?;
        aperture.propose_content(next)?;
    }
    Ok(())
}

/// The identity says which session and number it is, and prints both.
#[test]
fn an_operation_identity_names_its_session_and_number() {
    let authority = FileSessionAuthority::from_bytes([0xAB; 32]);
    let session = FileSessionId::from_parts(authority, FIRST_LIFE, 7);
    let id = operation(session, 9);
    assert_eq!((id.session(), id.number().get()), (session, 9));
    assert_eq!(session.authority(), authority);
    assert_eq!((session.incarnation(), session.ordinal()), (FIRST_LIFE, 7));
    assert_eq!(FIRST_LIFE.as_bytes(), &[1; 16]);
    let (authority, life) = ("ab".repeat(32), "01".repeat(16));
    assert_eq!(id.to_string(), format!("{authority}/{life}/7/9"));
}

/// The name of an authority is not the capability, and two have two names.
#[test]
fn the_name_of_an_authority_is_not_its_capability() {
    let name = FileSessionAuthority::for_capability(CAPABILITY);
    assert_ne!(name.as_bytes(), CAPABILITY.as_bytes());
    assert_ne!(name, FileSessionAuthority::for_capability(UNGRANTED));
    assert_ne!(name, FileSessionAuthority::UNBOUND);
}

/// One aperture that is bound to another authority afterwards. The second
/// caller rebuilds the first one's session under its own authority, which is
/// an identity nobody was issued, and it reaches nothing.
#[test]
fn a_session_rebuilt_under_another_authority_is_not_the_first_one() -> TestResult {
    let (aperture, basis) = aperture(limits(2, 2))?;
    let mut aperture = aperture.bound_to(CAPABILITY);
    let theirs = session(&mut aperture)?;
    let first = save(operation(theirs, 1), 0, FILE, basis, b"two")?;
    let settled = aperture.propose_content(first.clone());
    assert!(committed(&settled));

    let mut aperture = aperture.bound_to(UNGRANTED);
    let rebuilt = FileSessionId::from_parts(
        FileSessionAuthority::for_capability(UNGRANTED),
        theirs.incarnation(),
        theirs.ordinal(),
    );
    let mut attempt = save(operation(rebuilt, 1), 0, FILE, basis, b"two")?;
    attempt.capability = UNGRANTED;
    assert_eq!(
        aperture.confirm_session(theirs),
        Err(FileSessionError::Denied)
    );
    assert_eq!(
        aperture.close_session(theirs),
        Err(FileSessionError::Denied)
    );
    assert_eq!(
        aperture.propose_content(attempt),
        unknown(operation(rebuilt, 1))
    );
    assert_eq!(
        aperture.confirm_session(rebuilt),
        Err(FileSessionError::NotLive { session: rebuilt })
    );
    aperture.close_session(rebuilt)?;

    let mut aperture = aperture.bound_to(CAPABILITY);
    assert_eq!(aperture.propose_content(first), settled);
    Ok(())
}

/// What happens to the aperture in one step of
/// [`no_delivery_order_gives_one_operation_two_settlements`].
#[derive(Clone, Copy, Debug)]
enum Step {
    /// The request for this operation arrives, and its answer does too.
    Heard(usize),
    /// The request arrives and its answer is lost.
    Lost(usize),
    /// The file that obstructs a save to it is observed.
    Observe,
}

/// Two issuers with two operations each. Every order of five arrivals,
/// each with its answer heard or lost, and the acknowledgement each issuer
/// can give at that point. No operation gets two settlements, and one that
/// its issuer still waits for is never unknown.
#[test]
fn no_delivery_order_gives_one_operation_two_settlements() -> TestResult {
    let (mut twin, basis) = aperture(limits(2, 1))?;
    let will_be = observe(&mut twin, LATER)?;
    let inputs = [
        (0, 1, LATER, will_be),
        (0, 2, FILE, basis),
        (1, 1, FILE, basis),
        (1, 2, LATER, will_be),
    ];
    let steps = (0..4)
        .flat_map(|op| [Step::Heard(op), Step::Lost(op)])
        .chain([Step::Observe])
        .collect::<Vec<_>>();
    let (mut unknown, mut full, mut settled) = (0, 0, 0);

    for order in 0..9_usize.pow(5) {
        let (mut aperture, _) = aperture(limits(2, 1))?;
        let sessions = [session(&mut aperture)?, session(&mut aperture)?];
        let mut first: [Option<Settlement>; 4] = [const { None }; 4];
        let mut heard = [false; 4];
        let mut rest = order;
        for _ in 0..5 {
            let step = steps[rest % 9];
            rest /= 9;
            let (op, hears) = match step {
                Step::Heard(op) => (op, true),
                Step::Lost(op) => (op, false),
                Step::Observe => {
                    observe(&mut aperture, LATER)?;
                    continue;
                }
            };
            let (issuer, number, path, basis) = inputs[op];
            // An issuer acknowledges its first operation in its second.
            let acknowledged = u64::from(number == 2 && heard[op - 1]);
            let id = operation(sessions[issuer], number);
            let answer = aperture.propose_content(save(id, acknowledged, path, basis, &[b'a'; 3])?);
            match (&answer, &first[op]) {
                (Err(FileProposalError::OutcomeUnknown { .. }), _) => {
                    assert!(heard[op], "{order}: {step:?} is still waited for");
                    unknown += 1;
                }
                (Err(FileProposalError::WindowFull { .. }), None) => {
                    full += 1;
                    continue;
                }
                (Ok(_), None) => {
                    settled += 1;
                    first[op] = Some(answer);
                }
                (_, before) => assert_eq!(Some(&answer), before.as_ref(), "{order}: {step:?}"),
            }
            heard[op] |= hears;
        }
    }
    assert!(unknown > 0 && full > 0 && settled > 0);
    Ok(())
}

/// Of the sessions nobody confirmed the reference gives up the oldest.
#[test]
fn the_oldest_unconfirmed_session_gives_way() -> TestResult {
    let (mut aperture, _) = aperture(limits(2, 2))?;
    let oldest = aperture.open_session()?;
    let newer = aperture.open_session()?;
    aperture.open_session()?;
    assert_eq!(
        aperture.confirm_session(oldest),
        Err(FileSessionError::NotLive { session: oldest })
    );
    assert_eq!(aperture.confirm_session(newer), Ok(()));
    Ok(())
}

/// What an acknowledgement covers is dropped at once, also when the proposal
/// that carries it gets no decision or is refused.
#[test]
fn an_acknowledged_decision_is_dropped_at_once() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    aperture.propose_content(save(operation(session, 1), 0, FILE, basis, b"two")?)?;
    aperture.propose_content(save(operation(session, 2), 0, FILE, basis, b"two")?)?;

    let far = save(operation(session, 9), 1, FILE, basis, b"two")?;
    assert!(aperture.propose_content(far).is_err());
    assert_eq!(aperture.remembered_operations(), 1);
    let refused = save(operation(session, 3), 2, FILE, basis, b"two")?;
    let refused = aperture.propose_content(refused);
    assert_eq!(
        obstructed(&refused),
        Some(FileObstructionReason::StaleBasis)
    );
    assert_eq!(aperture.remembered_operations(), 1);
    Ok(())
}

/// The aperture prints everything it holds, so two equal prints are one
/// state: nothing of a denied proposal is in it, whatever the proposal named.
#[test]
fn a_denied_proposal_leaves_the_aperture_as_it_was() -> TestResult {
    let (aperture, basis) = aperture(limits(1, 2))?;
    let mut aperture = aperture.bound_to(CAPABILITY);
    let session = session(&mut aperture)?;
    let first = save(operation(session, 1), 0, FILE, basis, b"two")?;
    let settled = aperture.propose_content(first.clone());
    assert!(committed(&settled));
    let before = format!("{aperture:?}");

    let made_up = FileBasisToken::from_bytes([0xEE; 32]);
    for (number, acknowledged, path, basis) in [
        (1, 0, FILE, basis),
        (2, 1, FILE, basis),
        (2, 1, LATER, basis),
        (2, 1, FILE, made_up),
        (9, 8, FILE, basis),
    ] {
        let mut attempt = save(
            operation(session, number),
            acknowledged,
            path,
            basis,
            b"two",
        )?;
        attempt.capability = UNGRANTED;
        assert_eq!(
            aperture.propose_content(attempt),
            Err(FileProposalError::Denied)
        );
        assert_eq!(format!("{aperture:?}"), before);
    }
    assert_eq!(aperture.propose_content(first), settled);
    Ok(())
}
