// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What a proposal gets that was accepted and not decided when the process
//! stopped or its Tick failed, and what two proposals of one Tick get. A
//! public call leaves a proposal undecided only when its Tick fails, so these
//! tests submit one by hand. The one about an unbound site is here too,
//! because no public call ends a binding yet.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr
)]

use std::fs;
use std::num::NonZeroU64;
use std::path::PathBuf;

use echo_file_aperture::{
    FileApertureIncarnation, FileBindingScope, FileOperationId, FileSessionAuthority,
};

use super::*;
use crate::GenesisFile;

pub(super) const FILE: FileSiteId = FileSiteId::from_bytes([0xF1; 32]);
pub(super) const OTHER: FileSiteId = FileSiteId::from_bytes([0xF2; 32]);
pub(super) const ABSENT: FileSiteId = FileSiteId::from_bytes([0xF3; 32]);
pub(super) const GRANTED: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);
pub(super) const ANOTHER: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);

pub(super) fn genesis() -> FileGenesis {
    let file = |host_site, causal: u8, bytes: &[u8]| GenesisFile {
        host_site,
        posture: FileSiteIdentityPosture::PlatformStable,
        causal_site: CausalSiteId::from_bytes([causal; 32]),
        bytes: bytes.to_vec(),
    };
    FileGenesis::new(
        FileBindingScope::from_bytes([0x5C; 32]),
        vec![file(FILE, 0xA1, b"one"), file(OTHER, 0xA2, b"other")],
    )
    .unwrap()
}

/// A new empty directory outside the repository. Nothing removes it.
pub(super) fn empty_directory(label: &str) -> PathBuf {
    let root = std::env::temp_dir();
    (0..1_000_000)
        .map(|ordinal| {
            root.join(format!(
                "echo-file-aperture-runtime-{label}-{}-{ordinal}",
                std::process::id()
            ))
        })
        .find(|path| match fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => panic!("{error}"),
        })
        .unwrap()
}

/// Room for every number used here.
pub(super) const LIMITS: FileSessionLimits = FileSessionLimits {
    window: NonZeroU64::MAX,
    ..FileSessionLimits::DEFAULT
};
pub(super) const STORE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);

pub(super) fn create(
    directory: &Path,
    genesis: &FileGenesis,
    granted: FileCapabilityRef,
) -> Result<RuntimeFileAperture, OpenError> {
    RuntimeFileAperture::create(directory, genesis, STORE, granted, LIMITS).map(with_a_session)
}

pub(super) fn open(
    directory: &Path,
    granted: FileCapabilityRef,
) -> Result<RuntimeFileAperture, OpenError> {
    RuntimeFileAperture::open(directory, granted, LIMITS)
}

fn ephemeral(
    genesis: &FileGenesis,
    granted: FileCapabilityRef,
) -> Result<RuntimeFileAperture, OpenError> {
    RuntimeFileAperture::ephemeral(genesis, STORE, granted, LIMITS).map(with_a_session)
}

/// Opens the session that every proposal here is made in.
pub(super) fn with_a_session(mut aperture: RuntimeFileAperture) -> RuntimeFileAperture {
    let session = aperture.open_session().unwrap();
    assert_eq!(session, first_session());
    aperture.confirm_session(session).unwrap();
    aperture
}

pub(super) fn first_session() -> FileSessionId {
    FileSessionId::from_parts(FileSessionAuthority::for_capability(GRANTED), STORE, 0)
}

/// A proposal on a read made now.
pub(super) fn proposal(
    aperture: &mut RuntimeFileAperture,
    number: u64,
    site: FileSiteId,
    bytes: &[u8],
) -> FileContentProposal {
    let operation = FileOperationId::new(first_session(), NonZeroU64::new(number).unwrap());
    let basis = aperture.projection(site).unwrap().basis;
    FileContentProposal::new(operation, GRANTED, site, basis, bytes).unwrap()
}

/// Everything `propose_content` does before its Tick.
pub(super) fn submit_alone(
    aperture: &mut RuntimeFileAperture,
    proposal: &FileContentProposal,
) -> Hash {
    let occurrence = (
        operation_key(proposal.operation_id),
        request_digest(proposal),
    );
    aperture.submit(proposal, occurrence).unwrap()
}

/// An aperture that was closed with `bytes` accepted for `FILE` and not
/// decided, and the proposal that carried them.
fn closed_with_one_undecided(
    label: &str,
    number: u64,
    bytes: &[u8],
) -> (PathBuf, FileContentProposal) {
    let directory = empty_directory(label);
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let undecided = proposal(&mut aperture, number, FILE, bytes);
    submit_alone(&mut aperture, &undecided);
    (directory, undecided)
}

#[test]
fn opening_decides_what_was_accepted_before_anybody_reads() {
    let (directory, undecided) = closed_with_one_undecided("visible", 1, b"accepted");
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.projection(FILE).unwrap().bytes, b"accepted");

    let decided = aperture.propose_content(&undecided).unwrap();
    assert!(
        matches!(decided.decision, FileContentDecision::Committed { .. }),
        "{decided:?}"
    );
    drop(aperture);
    let mut again = open(&directory, GRANTED).unwrap();
    assert_eq!(again.propose_content(&undecided).unwrap(), decided);
}

/// The runtime picks the winner of a Tick by a digest, so one number proves
/// little.
#[test]
fn an_undecided_save_of_the_same_bytes_obstructs_no_later_save() {
    for number in 1..=8 {
        let (directory, _) = closed_with_one_undecided("unchanged", number, b"one");
        let mut aperture = open(&directory, GRANTED).unwrap();
        let next = proposal(&mut aperture, 100, FILE, b"two");
        let receipt = aperture.propose_content(&next).unwrap();
        assert!(
            matches!(receipt.decision, FileContentDecision::Committed { .. }),
            "operation {number}: {receipt:?}"
        );
    }
}

/// The log takes the proposal and not its Tick. The next host decides it before
/// the next proposal.
#[cfg(unix)]
#[test]
fn a_proposal_whose_tick_failed_shares_no_tick_with_the_next() {
    use std::os::unix::fs::PermissionsExt;

    for number in 1..=8 {
        let directory = empty_directory("failed-tick");
        let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
        let first = proposal(&mut aperture, number, FILE, b"one");
        let earlier = proposal(&mut aperture, 50, OTHER, b"earlier");
        let decided = aperture.propose_content(&earlier).unwrap();
        submit_alone(&mut aperture, &first);

        let log = files_below(&directory.join(crate::LOG_DIRECTORY));
        let set = |mode| {
            for path in &log {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        set(0o400);
        let writes_anyway = fs::OpenOptions::new().append(true).open(&log[0]).is_ok();
        let next = proposal(&mut aperture, 100, FILE, b"two");
        let failed = aperture.propose_content(&first);
        // An answer about another operation decides nothing.
        assert_eq!(aperture.propose_content(&earlier).unwrap(), decided);
        let unsubmitted = aperture.propose_content(&next);
        set(0o600);
        if writes_anyway {
            assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
            eprintln!("skipped: this user writes to a read-only file");
            return;
        }
        assert!(
            matches!(
                failed,
                Err(FileProposalError::IndeterminateSettlement { .. })
            ),
            "{failed:?}"
        );
        let operation_id = next.operation_id;
        let unknown = Err(FileProposalError::OutcomeUnknown { operation_id });
        assert_eq!(unsubmitted, unknown);
        // The log can be written again. This host does not go back to it.
        assert_eq!(aperture.propose_content(&next), unknown);
        drop(aperture);

        let mut aperture = open(&directory, GRANTED).unwrap();
        let next = proposal(&mut aperture, 100, FILE, b"two");
        let receipt = aperture.propose_content(&next).unwrap();
        assert!(
            matches!(receipt.decision, FileContentDecision::Committed { .. }),
            "operation {number}: {receipt:?}"
        );
        let first = aperture.propose_content(&first).unwrap();
        assert!(
            matches!(first.decision, FileContentDecision::Unchanged { .. }),
            "{first:?}"
        );
    }
}

/// Every file below `directory`.
pub(super) fn files_below(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn two_saves_of_one_site_in_one_tick_give_one_commit_and_one_conflict() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let first = proposal(&mut aperture, 1, FILE, b"two");
    let second = proposal(&mut aperture, 2, FILE, b"three");
    submit_alone(&mut aperture, &first);
    submit_alone(&mut aperture, &second);
    let receipts = [&first, &second].map(|made| aperture.propose_content(made).unwrap());
    let conflicts = receipts
        .iter()
        .filter(|receipt| {
            receipt.decision.obstruction() == Some(FileObstructionReason::FootprintConflict)
        })
        .count();
    let commits = receipts
        .iter()
        .filter(|receipt| matches!(receipt.decision, FileContentDecision::Committed { .. }))
        .count();
    assert_eq!((commits, conflicts), (1, 1), "{receipts:?}");
}

#[test]
fn two_sites_written_by_one_commit_have_revisions_of_their_own() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let first = proposal(&mut aperture, 1, FILE, b"two");
    let second = proposal(&mut aperture, 2, OTHER, b"two");
    submit_alone(&mut aperture, &first);
    submit_alone(&mut aperture, &second);
    let [first, second] = [&first, &second].map(|made| aperture.propose_content(made).unwrap());
    assert_eq!(first.runtime.commit, second.runtime.commit);
    assert!(first.settled_revision.available().is_some());
    assert_ne!(first.settled_revision, second.settled_revision);
}

/// Nothing in this crate ends a binding yet, so the test takes it away. The
/// record of what was declared stays, as the contract asks.
#[test]
fn an_operation_in_the_log_gets_its_first_decision_after_its_site_is_unbound() {
    let directory = empty_directory("unbound");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let same = proposal(&mut aperture, 1, FILE, b"one");
    let saved = proposal(&mut aperture, 2, FILE, b"two");
    let stale = proposal(&mut aperture, 3, FILE, b"three");
    let mut unknown = proposal(&mut aperture, 4, FILE, b"four");
    unknown.basis = FileBasisToken::from_bytes([0xEE; 32]);
    let made = [same, saved, stale, unknown];
    let told = made
        .each_ref()
        .map(|made| aperture.propose_content(made).unwrap());
    assert!(matches!(
        [&told[0].decision, &told[1].decision],
        [
            FileContentDecision::Unchanged { .. },
            FileContentDecision::Committed { .. }
        ]
    ));
    let mut new = proposal(&mut aperture, 5, FILE, b"five");
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    assert!(aperture.bindings.remove(&FILE).is_some());
    let again = made
        .each_ref()
        .map(|made| aperture.propose_content(made).unwrap());
    assert_eq!(again, told);
    let refused = aperture.propose_content(&new).unwrap();
    assert_eq!(
        refused.decision.obstruction(),
        Some(FileObstructionReason::UnresolvedSite)
    );
    new.operation_id = made[1].operation_id;
    assert_eq!(
        aperture.propose_content(&new),
        Err(malformed(FileApertureError::OperationIdReused {
            operation_id: new.operation_id
        }))
    );
}

/// A caller without authority runs no Tick for somebody else's proposal, and
/// is not told that there is one or that the log failed.
#[cfg(unix)]
#[test]
fn a_denial_is_the_same_while_a_proposal_waits_and_the_log_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("denied-while-waiting");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let waiting = proposal(&mut aperture, 1, FILE, b"two");
    let mut attempt = proposal(&mut aperture, 2, OTHER, b"theirs");
    attempt.capability = ANOTHER;
    let submission = submit_alone(&mut aperture, &waiting);
    let mut same = waiting.clone();
    same.capability = ANOTHER;

    let log = files_below(&directory.join(crate::LOG_DIRECTORY));
    for mode in [0o400, 0o600] {
        for path in &log {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        for attempt in [&attempt, &same] {
            let answer = aperture.propose_content(attempt);
            assert_eq!(answer, Err(FileProposalError::Denied));
        }
        let settlement = aperture.runtime.settlement(&submission, b"two");
        assert!(matches!(settlement, Ok(None)), "{settlement:?}");
    }
    let decided = aperture.propose_content(&waiting).unwrap();
    assert!(matches!(
        decided.decision,
        FileContentDecision::Committed { .. }
    ));
}

/// The process stops between the two steps of a refusal. The site is read
/// again before the operation is sent again, so its token is a known one.
#[test]
fn a_refusal_that_was_accepted_and_not_decided_keeps_its_reason_after_a_restart() {
    let directory = empty_directory("undecided-refusals");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let mut absent = proposal(&mut aperture, 1, FILE, b"two");
    absent.site_id = ABSENT;
    let early = proposal(&mut aperture, 2, FILE, b"two");
    aperture.origins.clear();
    submit_alone(&mut aperture, &absent);
    submit_alone(&mut aperture, &early);
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.projection(FILE).unwrap().basis, early.basis);
    for (made, reason) in [
        (&absent, FileObstructionReason::UnresolvedSite),
        (&early, FileObstructionReason::UnknownBasis),
    ] {
        let receipt = aperture.propose_content(made).unwrap();
        assert_eq!(receipt.decision.obstruction(), Some(reason));
    }
    assert_eq!(aperture.projection(FILE).unwrap().bytes, b"one");
}

/// The operation was admitted, and the host granted another authority before
/// its Tick. Echo's policy refuses it there, and that is its one settlement.
/// While the grant is another one its owner gets the denial everybody gets.
/// Once it is back the owner gets the settlement: a decision in a receipt that
/// names a submission, which it can acknowledge like any other.
#[test]
fn an_operation_whose_grant_ended_before_its_tick_is_refused_once_and_for_good() {
    let (directory, made) = closed_with_one_undecided("grant-ended", 1, b"two");
    let mut aperture = open(&directory, ANOTHER).unwrap();
    let mut elsewhere = made.clone();
    elsewhere.site_id = ABSENT;
    for attempt in [&made, &elsewhere] {
        let answer = aperture.propose_content(attempt);
        assert_eq!(answer, Err(FileProposalError::Denied));
    }
    drop(aperture);

    let mut first = None;
    for _ in 0..2 {
        let mut aperture = open(&directory, GRANTED).unwrap();
        let settled = aperture.propose_content(&made).unwrap();
        assert_eq!(
            settled.decision.obstruction(),
            Some(FileObstructionReason::PolicyDenied)
        );
        assert!(settled.runtime.submission.available().is_some());
        assert_eq!(first.get_or_insert_with(|| settled.clone()), &settled);
        assert_eq!(aperture.projection(FILE).unwrap().bytes, b"one");
        assert!(matches!(
            aperture.propose_content(&elsewhere),
            Err(FileProposalError::MalformedRequest(
                FileApertureError::OperationIdReused { .. }
            ))
        ));
    }
}

/// What an acknowledgement covers has to be decided, and not only accepted.
/// Closing the session is the other way to be finished with an operation, so
/// that decides it first and nothing is left for a later opening to decide.
#[test]
fn an_undecided_operation_is_not_acknowledged_and_is_decided_before_its_session_closes() {
    let directory = empty_directory("close-undecided");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let waiting = proposal(&mut aperture, 1, FILE, b"two");
    submit_alone(&mut aperture, &waiting);
    let next = proposal(&mut aperture, 2, OTHER, b"next").acknowledging(1);
    let unsettled = FileApertureError::UnsettledAcknowledged {
        session: first_session(),
        number: NonZeroU64::MIN,
    };
    assert_eq!(aperture.propose_content(&next), Err(malformed(unsettled)));
    assert_eq!(aperture.projection(FILE).unwrap().bytes, b"one");

    aperture.close_session(first_session()).unwrap();
    let held = aperture.projection(FILE).unwrap();
    assert_eq!(held.bytes, b"two");
    drop(aperture);
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.projection(FILE).unwrap(), held);
    let settled = aperture.propose_content(&waiting).unwrap();
    assert!(matches!(
        settled.decision,
        FileContentDecision::Committed { .. }
    ));
}

/// The one place where the sessions of other authorities show: the log holds
/// 1024 of all authorities together. The caller is told of that bound. One of
/// its own that nobody confirmed gives way, and never one of another.
#[test]
fn a_log_full_of_the_sessions_of_others_refuses_and_takes_none_of_theirs() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let waiting = aperture.open_session().unwrap();
    let theirs = [0xEE; 32];
    for _ in 2..1024 {
        aperture.runtime.issue_session(theirs).unwrap();
    }
    let next = aperture.open_session().unwrap();
    let gone = Err(FileSessionError::NotLive { session: waiting });
    assert_eq!(aperture.confirm_session(waiting), gone);
    aperture.confirm_session(next).unwrap();

    let full = Err(FileSessionError::NoRoom {
        limit: std::num::NonZeroUsize::new(1024).unwrap(),
    });
    assert_eq!(aperture.open_session(), full);
    assert_eq!(aperture.runtime.live_sessions(theirs).unwrap().len(), 1022);
}

/// A change the log cannot take is reported, and can be made again.
#[cfg(unix)]
#[test]
fn a_change_to_a_session_that_the_log_cannot_take_is_not_recorded() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("unrecorded");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let waiting = aperture.open_session().unwrap();
    let log = files_below(&directory.join(crate::LOG_DIRECTORY));
    let set = |mode| {
        for path in &log {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o400);
    let writes_anyway = fs::OpenOptions::new().append(true).open(&log[0]).is_ok();
    let answers = [
        aperture.open_session().map(drop),
        aperture.confirm_session(waiting),
        aperture.close_session(first_session()),
    ];
    set(0o600);
    if writes_anyway {
        assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
        eprintln!("skipped: this user writes to a read-only file");
        return;
    }
    assert_eq!(answers, [Err(FileSessionError::NotRecorded); 3]);
    aperture.confirm_session(waiting).unwrap();
    aperture.close_session(first_session()).unwrap();
}

/// Nobody can read or write the log, so how a session stands is not known.
/// What this host holds of an operation is still true, and gives its receipt.
/// For any other the answer never says that nothing happened: the second may
/// have reached the log.
#[cfg(unix)]
#[test]
fn no_answer_says_that_nothing_happened_while_the_log_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("unreadable");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let first = proposal(&mut aperture, 1, FILE, b"two");
    let settled = aperture.propose_content(&first).unwrap();
    let second = proposal(&mut aperture, 2, FILE, b"three");
    let third = proposal(&mut aperture, 3, OTHER, b"four");
    let mut reuse = second.clone();
    reuse.operation_id = first.operation_id;

    let log = files_below(&directory.join(crate::LOG_DIRECTORY));
    let set = |mode| {
        for path in &log {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o000);
    let reads_anyway = fs::File::open(&log[0]).is_ok();
    let sent = aperture.propose_content(&second);
    let answers = [
        &second,
        &first,
        &reuse,
        &third,
        &second.clone().acknowledging(1),
    ]
    .map(|made| aperture.propose_content(made));
    let listed = aperture.live_sessions();
    set(0o600);
    if reads_anyway {
        assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
        eprintln!("skipped: this user reads every file");
        return;
    }
    assert!(
        matches!(sent, Err(FileProposalError::IndeterminateSettlement { .. })),
        "{sent:?}"
    );
    let unknown = |made: &FileContentProposal| {
        Err(FileProposalError::OutcomeUnknown {
            operation_id: made.operation_id,
        })
    };
    let reused = Err(malformed(FileApertureError::OperationIdReused {
        operation_id: first.operation_id,
    }));
    let want = [
        unknown(&second),
        Ok(settled.clone()),
        reused,
        unknown(&third),
        unknown(&second),
    ];
    assert_eq!(answers, want);
    assert!(listed.is_err(), "{listed:?}");
    drop(aperture);

    // The next host answers each with one decision.
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.propose_content(&first).unwrap(), settled);
    aperture.projection(FILE).unwrap();
    let decided = aperture.propose_content(&second).unwrap();
    assert!(matches!(
        decided.decision,
        FileContentDecision::Committed { .. }
    ));
    assert_eq!(aperture.propose_content(&second).unwrap(), decided);
}

/// The proposal may be in the log since its append failed, so this host never
/// takes it for a new one, also not when the log can be written again.
#[cfg(unix)]
#[test]
fn a_proposal_that_may_be_in_the_log_is_not_sent_again_by_the_same_host() {
    use std::os::unix::fs::PermissionsExt;

    let directory = empty_directory("unsure");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let unsure = proposal(&mut aperture, 1, FILE, b"two");
    let log = files_below(&directory.join(crate::LOG_DIRECTORY));
    let set = |mode| {
        for path in &log {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o400);
    let writes_anyway = fs::OpenOptions::new().append(true).open(&log[0]).is_ok();
    let sent = aperture.propose_content(&unsure);
    let waiting = aperture.propose_content(&unsure);
    set(0o600);
    if writes_anyway {
        assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
        eprintln!("skipped: this user writes to a read-only file");
        return;
    }
    assert!(
        matches!(sent, Err(FileProposalError::IndeterminateSettlement { .. })),
        "{sent:?}"
    );
    let operation_id = unsure.operation_id;
    let unknown = Err(FileProposalError::OutcomeUnknown { operation_id });
    assert_eq!(waiting, unknown);
    assert_eq!(aperture.propose_content(&unsure), unknown);
    drop(aperture);

    let mut aperture = open(&directory, GRANTED).unwrap();
    aperture.projection(FILE).unwrap();
    let decided = aperture.propose_content(&unsure).unwrap();
    assert!(matches!(
        decided.decision,
        FileContentDecision::Committed { .. }
    ));
    drop(aperture);
    let mut aperture = open(&directory, GRANTED).unwrap();
    assert_eq!(aperture.propose_content(&unsure).unwrap(), decided);
}

/// No aperture loses a declaration. If one did, a save that landed is not
/// answered as one that did not.
#[test]
fn a_commit_that_cannot_be_described_is_not_called_undone() {
    let mut aperture = ephemeral(&genesis(), GRANTED).unwrap();
    let made = proposal(&mut aperture, 1, FILE, b"two");
    aperture.propose_content(&made).unwrap();
    aperture.declared.remove(&FILE).unwrap();
    let answer = aperture.propose_content(&made);
    assert!(
        matches!(
            answer,
            Err(FileProposalError::IndeterminateSettlement { .. })
        ),
        "{answer:?}"
    );
}
