// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! An operation's settlement does not change because an aperture forgot it.
//!
//! The rules are under "Identity and retries" in
//! `docs/topics/FileAperture.md`.

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBasisToken, FileBindingScope,
    FileCapabilityRef, FileContentDecision, FileContentIntentReceipt, FileContentProposal,
    FileObstructionReason, FileOperationId, FileProposalError, FileSessionError, FileSessionId,
    FileSessionLimits, FileSiteBinding, FileSiteId, HostFileIdentity, HostFileSnapshot,
    InMemoryFileAperture,
};
use std::num::{NonZeroU64, NonZeroUsize};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Settlement = Result<FileContentIntentReceipt, FileProposalError>;

const SCOPE: FileBindingScope = FileBindingScope::from_bytes([0x5C; 32]);
const CAPABILITY: FileCapabilityRef = FileCapabilityRef::from_bytes([0xC4; 32]);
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

/// A save that committed is not told later that it was refused.
#[test]
fn a_forgotten_save_is_unknown_and_the_site_is_as_it_was() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    let first = save(operation(session, 1), 0, FILE, basis, b"two")?;
    assert!(committed(&aperture.propose_content(first.clone())));
    let current = aperture.projection(site(FILE)?)?.basis;
    let second = save(operation(session, 2), 1, FILE, current, b"three")?;
    assert!(committed(&aperture.propose_content(second)));
    let before = aperture.projection(site(FILE)?)?;

    let retried = aperture.propose_content(first);

    assert_eq!(retried, unknown(operation(session, 1)));
    assert_eq!(aperture.projection(site(FILE)?)?, before);
    assert_eq!(before.bytes, b"three");
    Ok(())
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

/// Several operations wait at once, are decided in the order they arrive, and
/// each retry gets its own first decision.
#[test]
fn operations_of_one_session_are_decided_in_any_order() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 3))?;
    let session = session(&mut aperture)?;
    let saves = [b"a", b"b", b"c"].into_iter().zip(1..);
    let saves = saves
        .map(|(bytes, number)| save(operation(session, number), 0, FILE, basis, bytes))
        .collect::<Result<Vec<_>, _>>()?;

    let third = aperture.propose_content(saves[2].clone());
    let first = aperture.propose_content(saves[0].clone());
    let second = aperture.propose_content(saves[1].clone());

    assert!(committed(&third));
    for refused in [&first, &second] {
        assert_eq!(obstructed(refused), Some(FileObstructionReason::StaleBasis));
    }
    assert_eq!(aperture.propose_content(saves[0].clone()), first);
    assert_eq!(aperture.propose_content(saves[1].clone()), second);
    assert_eq!(aperture.propose_content(saves[2].clone()), third);
    Ok(())
}

/// An operation past the window gets no decision and can be proposed again.
/// A slow operation is never pushed out by the ones after it.
#[test]
fn a_full_window_refuses_new_work_and_forgets_nothing() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    let first = save(operation(session, 1), 0, FILE, basis, b"two")?;
    let answer = aperture.propose_content(first.clone());
    aperture.propose_content(save(operation(session, 2), 0, FILE, basis, b"two")?)?;
    let third = save(operation(session, 3), 0, FILE, basis, b"three")?;

    let full = Err(FileProposalError::WindowFull {
        operation_id: operation(session, 3),
        last: 2,
    });
    assert_eq!(aperture.propose_content(third.clone()), full);
    assert_eq!(aperture.propose_content(first), answer);
    assert_eq!(aperture.projection(site(FILE)?)?.bytes, b"two");

    let decided = aperture.propose_content(third.acknowledging(1));
    assert_eq!(
        obstructed(&decided),
        Some(FileObstructionReason::StaleBasis)
    );
    Ok(())
}

/// An acknowledgement is taken from a proposal that gets no decision itself,
/// and an older one that arrives late takes nothing back.
#[test]
fn an_acknowledgement_only_moves_forward() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    let first = save(operation(session, 1), 0, FILE, basis, b"two")?;
    aperture.propose_content(first.clone())?;
    aperture.propose_content(save(operation(session, 2), 0, FILE, basis, b"two")?)?;

    let far = save(operation(session, 9), 1, FILE, basis, b"two")?;
    assert_eq!(
        aperture.propose_content(far),
        Err(FileProposalError::WindowFull {
            operation_id: operation(session, 9),
            last: 3,
        })
    );
    assert_eq!(aperture.remembered_operations(), 1);
    // It was sent before the first was acknowledged.
    aperture.propose_content(save(operation(session, 2), 0, FILE, basis, b"two")?)?;
    assert_eq!(
        aperture.propose_content(first),
        unknown(operation(session, 1))
    );
    Ok(())
}

/// Nobody can be finished with an operation that was not decided, or with
/// the one they propose. Such a proposal changes nothing.
#[test]
fn an_unsettled_operation_cannot_be_acknowledged() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 4))?;
    let session = session(&mut aperture)?;
    aperture.propose_content(save(operation(session, 1), 0, FILE, basis, b"two")?)?;
    let unsettled = |number| {
        malformed(FileApertureError::UnsettledAcknowledged {
            session,
            number: operation(session, number).number(),
        })
    };

    // The second was never decided.
    let third = save(operation(session, 3), 2, FILE, basis, b"two")?;
    assert_eq!(aperture.propose_content(third.clone()), unsettled(2));
    // The third is what is proposed.
    for through in [3, 4, u64::MAX] {
        let itself = third.clone().acknowledging(through);
        assert_eq!(aperture.propose_content(itself), unsettled(3));
    }
    let largest = save(operation(session, u64::MAX), u64::MAX - 1, FILE, basis, b"")?;
    assert_eq!(aperture.propose_content(largest), unsettled(2));

    assert_eq!(aperture.remembered_operations(), 1);
    Ok(())
}

/// A malformed request leaves its acknowledgement untaken.
#[test]
fn a_reused_identity_acknowledges_nothing() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let session = session(&mut aperture)?;
    let first = save(operation(session, 1), 0, FILE, basis, b"two")?;
    let answer = aperture.propose_content(first.clone());
    aperture.propose_content(save(operation(session, 2), 0, FILE, basis, b"two")?)?;

    let reused = save(operation(session, 2), 1, FILE, basis, b"other")?;
    assert_eq!(
        aperture.propose_content(reused),
        malformed(FileApertureError::OperationIdReused {
            operation_id: operation(session, 2)
        })
    );
    assert_eq!(aperture.propose_content(first), answer);
    Ok(())
}

/// A session that is in use is never taken away to make room for another.
#[test]
fn a_full_aperture_refuses_a_session_and_keeps_every_answer() -> TestResult {
    let (mut aperture, basis) = aperture(limits(2, 2))?;
    let held = [session(&mut aperture)?, session(&mut aperture)?];
    let first = save(operation(held[0], 1), 0, FILE, basis, b"two")?;
    let answer = aperture.propose_content(first.clone());

    let limit = NonZeroUsize::MIN.saturating_add(1);
    assert_eq!(
        aperture.open_session(),
        Err(FileSessionError::NoRoom { limit })
    );
    assert_eq!(aperture.propose_content(first), answer);

    aperture.close_session(held[1]);
    let next = session(&mut aperture)?;
    assert!(!held.contains(&next), "an identity is never issued twice");
    Ok(())
}

/// A session nobody confirmed gives way, oldest first, and its issuer learns
/// it from the confirmation. Nothing was decided in it.
#[test]
fn a_session_nobody_confirmed_gives_way() -> TestResult {
    let (mut aperture, basis) = aperture(limits(2, 2))?;
    let unheard = aperture.open_session()?;
    let heard = aperture.open_session()?;
    let early = save(operation(heard, 1), 0, FILE, basis, b"two")?;
    assert_eq!(
        aperture.propose_content(early.clone()),
        malformed(FileApertureError::UnconfirmedSession { session: heard })
    );

    let third = aperture.open_session()?;

    assert_eq!(
        aperture.confirm_session(unheard),
        Err(FileSessionError::NotLive { session: unheard })
    );
    aperture.confirm_session(heard)?;
    aperture.confirm_session(heard)?;
    aperture.confirm_session(third)?;
    assert!(committed(&aperture.propose_content(early)));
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

    aperture.close_session(closed);
    aperture.close_session(closed);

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
    restarted.close_session(before);
    assert_eq!(restarted.confirm_session(after), Ok(()));
    assert_eq!(restarted.projection(site(FILE)?)?.bytes, b"one");
    Ok(())
}

/// A session this aperture has not issued yet cannot hold a decision.
#[test]
fn a_session_that_was_never_issued_is_malformed() -> TestResult {
    let (mut aperture, basis) = aperture(limits(1, 2))?;
    let never = FileSessionId::from_parts(FIRST_LIFE, 0);
    let early = save(operation(never, 1), 0, FILE, basis, b"two")?;
    assert_eq!(
        aperture.propose_content(early),
        malformed(FileApertureError::UnknownSession { session: never })
    );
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

/// An issuer can close a session it never confirmed, and that makes room.
#[test]
fn an_unconfirmed_session_can_be_closed() -> TestResult {
    let (mut aperture, _) = aperture(limits(1, 1))?;
    let abandoned = aperture.open_session()?;
    aperture.close_session(abandoned);
    assert_eq!(
        aperture.confirm_session(abandoned),
        Err(FileSessionError::NotLive { session: abandoned })
    );
    Ok(())
}

/// The identity says which session and number it is, and prints both.
#[test]
fn an_operation_identity_names_its_session_and_number() {
    let session = FileSessionId::from_parts(FIRST_LIFE, 7);
    let id = operation(session, 9);
    assert_eq!((id.session(), id.number().get()), (session, 9));
    assert_eq!((session.incarnation(), session.ordinal()), (FIRST_LIFE, 7));
    assert_eq!(FIRST_LIFE.as_bytes(), &[1; 16]);
    assert_eq!(id.to_string(), format!("{}/7/9", "01".repeat(16)));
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
