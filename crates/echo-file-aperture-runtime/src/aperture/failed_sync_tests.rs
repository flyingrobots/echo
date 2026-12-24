// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What is answered during and after a failed sync, and what the next host
//! makes of what it left. Each test makes every sync of one call fail in
//! turn, until the call no longer reaches the one that would.
//!
//! A record whose sync failed is in the log or not after a power loss. So
//! the next host is given the log cut after every record that the failed call
//! may have written, and the log as it is.
//!
//! A cut inside a transaction leaves an unfinished piece, which recovery sets
//! aside. What the next host does with an operation of such a piece is against
//! the owner's rule. The tests named `known_defect_*` describe that behavior
//! and are replaced when it is corrected. No other test decides an operation
//! while such a piece is there.
//!
//! A cut exactly between the submission and its decision leaves no piece. The
//! next host decides that operation too, and the tests here expect it. The
//! owner's rule is read as covering that case as well, so
//! flyingrobots/echo#1838 changes that expectation to `OutcomeUnknown`.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stderr)]

use std::cell::Cell;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::PathBuf;

use warp_core::causal_wal::{FilesystemWalFaultPlan as Plan, FilesystemWalFaultTarget as Fault};
use warp_core::TrustedRuntimeWalConfig;

use super::shared_tick_tests::*;
use super::*;
use crate::directory::{GENESIS_FILE, LOG_DIRECTORY, UNFINISHED_GENESIS_FILE};

/// What every file below `directory` holds.
fn contents(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files_below(directory)
        .into_iter()
        .map(|path| {
            let name = path.strip_prefix(directory).unwrap().to_path_buf();
            (name, fs::read(path).unwrap())
        })
        .collect()
}

/// A new directory that holds `files`.
fn directory_of(files: &BTreeMap<PathBuf, Vec<u8>>) -> PathBuf {
    let directory = empty_directory("next-host");
    fs::create_dir(directory.join(LOG_DIRECTORY)).unwrap();
    for (name, bytes) in files {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    directory
}

/// The one segment among `files`.
fn segment(files: &BTreeMap<PathBuf, Vec<u8>>) -> &PathBuf {
    let mut segments = files
        .keys()
        .filter(|name| name.starts_with(Path::new(LOG_DIRECTORY).join("segments")));
    let segment = segments.next().unwrap();
    assert_eq!(segments.next(), None);
    segment
}

/// What a power loss can leave of a call that failed.
#[derive(Default)]
struct Survivals {
    /// Every transaction in the log is finished.
    finished: Vec<BTreeMap<PathBuf, Vec<u8>>>,
    /// The last transaction has frames and no commit.
    unfinished: Vec<BTreeMap<PathBuf, Vec<u8>>>,
}

/// `left` with its segment cut where `before` ended, after each record
/// behind that, and not at all.
fn survivals(before: &BTreeMap<PathBuf, Vec<u8>>, left: &BTreeMap<PathBuf, Vec<u8>>) -> Survivals {
    const COMMIT: u8 = 2;
    let name = segment(left);
    let whole = &left[name];
    let mut end = before[name].len();
    assert_eq!(whole[..end], before[name]);
    let mut found = Survivals::default();
    let mut finished = true;
    loop {
        let mut files = left.clone();
        files.insert(name.clone(), whole[..end].to_vec());
        if finished {
            found.finished.push(files);
        } else {
            found.unfinished.push(files);
        }
        if end == whole.len() {
            return found;
        }
        finished = whole[end + 8] == COMMIT;
        let length = whole[end + 9..].first_chunk().unwrap();
        end += 17 + usize::try_from(u64::from_le_bytes(*length)).unwrap() + 32;
    }
}

/// What recovery set aside in `directory`.
fn set_aside(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let removed = directory.join(LOG_DIRECTORY).join("removed");
    if removed.exists() {
        contents(&removed)
    } else {
        BTreeMap::new()
    }
}

fn unknown<T>(made: &FileContentProposal) -> Result<T, FileProposalError> {
    Err(FileProposalError::OutcomeUnknown {
        operation_id: made.operation_id,
    })
}

fn indeterminate_answer<T: fmt::Debug>(answer: &Result<T, FileProposalError>) {
    assert!(
        matches!(
            answer,
            Err(FileProposalError::IndeterminateSettlement { .. })
        ),
        "{answer:?}"
    );
}

/// Whether the aperture holds the operation, decided or not.
fn holds(aperture: &RuntimeFileAperture, made: &FileContentProposal) -> bool {
    let key = operation_key(made.operation_id);
    aperture.runtime.recorded(key).unwrap().is_some()
}

/// An aperture whose log failed says nothing that the next one can take
/// back, and writes nothing. `settled` was decided before, and the log
/// never got `never`.
fn answers_only_what_it_holds(
    aperture: &mut RuntimeFileAperture,
    directory: &Path,
    (settled, receipt): (&FileContentProposal, &FileContentIntentReceipt),
    never: &FileContentProposal,
) {
    let left = contents(directory);
    assert_eq!(aperture.propose_content(settled).as_ref(), Ok(receipt));
    assert_eq!(aperture.propose_content(never), unknown(never));
    let mut denied = never.clone();
    denied.capability = ANOTHER;
    let answer = aperture.propose_content(&denied);
    assert_eq!(answer, Err(FileProposalError::Denied));
    for site in [FILE, OTHER] {
        let read = aperture.projection(site);
        assert!(
            matches!(read, Err(FileReadError::StorageFailed { .. })),
            "{read:?}"
        );
    }
    let read = aperture.projection(ABSENT);
    let absent = FileReadError::Unresolved(FileBindingFailure::Missing);
    assert_eq!(read, Err(absent));
    let session = first_session();
    let changes = [
        aperture.open_session().map(drop),
        aperture.confirm_session(session),
        aperture.close_session(session),
    ];
    assert_eq!(changes, [Err(FileSessionError::NotRecorded); 3]);
    assert!(aperture.live_sessions().is_err());
    assert_eq!(contents(directory), left);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Saved,
    Unchanged,
    Stale,
    UnresolvedSite,
    UnknownBasis,
}

/// An aperture that decided one operation, that operation with its receipt,
/// one of `kind` that was not sent, and another one.
struct Ready {
    directory: PathBuf,
    aperture: RuntimeFileAperture,
    settled: FileContentProposal,
    receipt: FileContentIntentReceipt,
    made: FileContentProposal,
    never: FileContentProposal,
}

fn ready(kind: Kind) -> Ready {
    let directory = empty_directory("failed-sync");
    let mut aperture = create(&directory, &genesis(), GRANTED).unwrap();
    let settled = proposal(&mut aperture, 1, FILE, b"settled");
    let stale = proposal(&mut aperture, 2, FILE, b"stale");
    let receipt = aperture.propose_content(&settled).unwrap();
    let never = proposal(&mut aperture, 3, OTHER, b"never");
    let mut made = proposal(&mut aperture, 2, FILE, b"saved");
    match kind {
        Kind::Saved => {}
        Kind::Unchanged => made = proposal(&mut aperture, 2, FILE, b"settled"),
        Kind::Stale => made = stale,
        Kind::UnresolvedSite => made.site_id = ABSENT,
        Kind::UnknownBasis => made.basis = FileBasisToken::from_bytes([0xEE; 32]),
    }
    Ready {
        directory,
        aperture,
        settled,
        receipt,
        made,
        never,
    }
}

/// Every host after this one gives `made` the same one decision, whether
/// `files` hold it or not. They hold no unfinished piece.
///
/// `files` can hold the submission and nothing of a decision. This requires
/// the decision there too, which is what happens today and not what should:
/// flyingrobots/echo#1838 changes it to `OutcomeUnknown`.
fn is_decided_once(files: &BTreeMap<PathBuf, Vec<u8>>, kind: Kind, was: &Ready) {
    let directory = directory_of(files);
    let mut other_input = was.made.clone();
    other_input.bytes = b"other input".to_vec();
    let mut first = None;
    for _ in 0..2 {
        let mut aperture = open(&directory, GRANTED).unwrap();
        // The tokens of the host before are known here once the site is read.
        aperture.projection(FILE).unwrap();
        for _ in 0..2 {
            let decided = aperture.propose_content(&was.made).unwrap();
            assert_eq!(first.get_or_insert_with(|| decided.clone()), &decided);
        }
        assert_eq!(
            aperture.propose_content(&other_input),
            Err(malformed(FileApertureError::OperationIdReused {
                operation_id: was.made.operation_id
            }))
        );
        assert_eq!(aperture.propose_content(&was.settled).unwrap(), was.receipt);
        let held = aperture.projection(FILE).unwrap().bytes;
        let want: &[u8] = if kind == Kind::Saved {
            b"saved"
        } else {
            b"settled"
        };
        assert_eq!(held, want);
    }
    assert_eq!(set_aside(&directory), BTreeMap::new());
    let decision = first.unwrap().decision;
    let fits = match kind {
        Kind::Saved => matches!(decision, FileContentDecision::Committed { .. }),
        Kind::Unchanged => matches!(decision, FileContentDecision::Unchanged { .. }),
        // The next host does not know the older token. So a proposal that it
        // does not find, and gets again, is refused for the token.
        Kind::Stale => matches!(
            decision.obstruction(),
            Some(FileObstructionReason::StaleBasis | FileObstructionReason::UnknownBasis)
        ),
        Kind::UnresolvedSite => {
            decision.obstruction() == Some(FileObstructionReason::UnresolvedSite)
        }
        Kind::UnknownBasis => decision.obstruction() == Some(FileObstructionReason::UnknownBasis),
    };
    assert!(fits, "{kind:?}: {decision:?}");
}

/// Lets `skip` operations of `fault` succeed and fails the next one, while
/// `kind` is proposed. Returns whether the proposal got that far.
fn a_failed_proposal(kind: Kind, fault: Fault, skip: u32) -> bool {
    let mut was = ready(kind);
    let before = contents(&was.directory);
    let plan = Plan::fail_next(fault).after(skip);
    was.aperture.runtime.fail_for_test(plan);
    let sent = was.aperture.propose_content(&was.made);
    if sent.is_ok() {
        return false;
    }
    indeterminate_answer(&sent);
    answers_only_what_it_holds(
        &mut was.aperture,
        &was.directory,
        (&was.settled, &was.receipt),
        &was.never,
    );
    let mut other_input = was.made.clone();
    other_input.bytes = b"other input".to_vec();
    let again = was.aperture.propose_content(&was.made);
    let reused = was.aperture.propose_content(&other_input);
    if holds(&was.aperture, &was.made) {
        indeterminate_answer(&again);
        let operation_id = was.made.operation_id;
        let error = FileApertureError::OperationIdReused { operation_id };
        assert_eq!(reused, Err(malformed(error)));
    } else {
        assert_eq!(again, unknown(&was.made));
        assert_eq!(reused, unknown(&was.made));
    }
    let left = contents(&was.directory);
    if fault == Fault::CommitMarkerSync {
        let next = survivals(&before, &left).finished;
        assert!(next.len() > 1);
        for files in &next {
            is_decided_once(files, kind, &was);
        }
    }
    true
}

#[test]
fn a_proposal_whose_sync_failed_is_unknown_here_and_decided_once_by_the_next_host() {
    for kind in [
        Kind::Saved,
        Kind::Unchanged,
        Kind::Stale,
        Kind::UnresolvedSite,
        Kind::UnknownBasis,
    ] {
        let failed = (0..100)
            .take_while(|skip| a_failed_proposal(kind, Fault::CommitMarkerSync, *skip))
            .count();
        // The proposal is synced, and then its decision.
        assert_eq!(failed, 2, "{kind:?}");
    }
}

/// These fail before the sync and leave a part of a record, which this host
/// sets aside when it reads its log again. For what the next host does then,
/// see the two tests named `known_defect_*`.
#[test]
fn a_proposal_the_log_did_not_take_is_unknown_here() {
    for fault in [Fault::AppendFrame, Fault::FlushCommit] {
        let failed = (0..100)
            .take_while(|skip| a_failed_proposal(Kind::Saved, fault, *skip))
            .count();
        assert!(failed >= 2, "{fault:?}");
    }
}

/// Logs that hold `finished` whole transactions of the proposal `made`, and
/// then frames of the next one without its commit. First those that a crash
/// or a failed sync leaves, and last one in which the host met the failure
/// while it ran and set the piece aside itself.
fn unfinished(finished: usize) -> (Ready, Vec<BTreeMap<PathBuf, Vec<u8>>>) {
    let fail = |fault| {
        let mut was = ready(Kind::Saved);
        let before = contents(&was.directory);
        let plan = Plan::fail_next(fault).after(u32::try_from(finished).unwrap());
        was.aperture.runtime.fail_for_test(plan);
        indeterminate_answer(&was.aperture.propose_content(&was.made));
        let left = contents(&was.directory);
        (was, before, left)
    };
    let (was, before, left) = fail(Fault::CommitMarkerSync);
    let cuts = survivals(&before, &left);
    let length = |files: &BTreeMap<PathBuf, Vec<u8>>| files[segment(files)].len();
    let whole = length(&cuts.finished[finished]);
    let mut logs = cuts.unfinished;
    logs.retain(|files| length(files) > whole);
    let (_, _, met_it_itself) = fail(Fault::FlushCommit);
    logs.push(met_it_itself);
    (was, logs)
}

/// The owner's rule of 2026-12-23, for an operation that is found only in an
/// unfinished piece: it "remains uncertain unless its original settlement or
/// absence of settlement can be independently established. Never silently
/// reconsider an uncertain operation as new." So the answer has to be
/// `OutcomeUnknown` here. Recovery sets the piece aside and tells nobody what
/// is in it, and the operation is decided as a new one.
/// flyingrobots/echo#1837 makes recovery report the piece, and
/// flyingrobots/echo#1838 corrects the answer and replaces this test.
#[test]
fn known_defect_an_operation_in_an_unfinished_submission_is_decided_as_new() {
    let (was, left) = unfinished(0);
    let key = operation_key(was.made.operation_id);
    let mut named = 0;
    for files in &left {
        let directory = directory_of(files);
        let mut aperture = open(&directory, GRANTED).unwrap();
        let aside = set_aside(&directory);
        assert_eq!(aside.len(), 1);
        if !aside.values().any(|piece| contains(piece, &key)) {
            continue;
        }
        named += 1;
        assert!(!holds(&aperture, &was.made));
        aperture.projection(FILE).unwrap();
        let decided = aperture.propose_content(&was.made).unwrap();
        assert!(
            matches!(decided.decision, FileContentDecision::Committed { .. }),
            "{decided:?}"
        );
        // The evidence is still there when it is decided.
        assert_eq!(set_aside(&directory), aside);
    }
    // Only the last frame of a submission names the operation. So one cut
    // does, and the piece that the failing host set aside.
    assert_eq!(named, 2);
}

/// The same rule. The submission is whole and its decision is an unfinished
/// piece. Opening decides the operation again, and does not say that a
/// decision may have been made. Under another grant it decides otherwise than
/// the piece says. flyingrobots/echo#1837 makes recovery hold the submission
/// back, and flyingrobots/echo#1838 corrects the answer and replaces this test.
#[test]
fn known_defect_an_unfinished_decision_is_ignored_and_made_again() {
    let (was, left) = unfinished(1);
    assert!(left.len() > 1);
    for files in &left {
        for (granted, refused) in [
            (GRANTED, None),
            (ANOTHER, Some(FileObstructionReason::PolicyDenied)),
        ] {
            let directory = directory_of(files);
            drop(open(&directory, granted).unwrap());
            assert!(!set_aside(&directory).is_empty());
            let mut aperture = open(&directory, GRANTED).unwrap();
            let decided = aperture.propose_content(&was.made).unwrap();
            assert_eq!(decided.decision.obstruction(), refused);
        }
    }
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

/// The record is on disk, and the host cannot read the log to see that. Once
/// it can be read again this host still lacks the operation, and the log has
/// it. Deciding it here as new gave it two decisions, and no host opened the
/// log after that.
#[cfg(unix)]
#[test]
fn an_operation_this_host_forgot_is_not_decided_as_new_when_the_log_is_readable_again() {
    use std::os::unix::fs::PermissionsExt;

    for skip in 0..2 {
        let mut was = ready(Kind::Saved);
        let log = files_below(&was.directory.join(LOG_DIRECTORY));
        let set = |mode| {
            for path in &log {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        let plan = Plan::fail_next(Fault::CommitMarkerSynced).after(skip);
        was.aperture.runtime.fail_for_test(plan);
        set(0o200);
        let reads_anyway = fs::File::open(&log[0]).is_ok();
        let sent = was.aperture.propose_content(&was.made);
        set(0o600);
        if reads_anyway {
            assert!(std::env::var_os("CI").is_none(), "CI has to run this test");
            eprintln!("skipped: this user reads every file");
            return;
        }
        indeterminate_answer(&sent);
        answers_only_what_it_holds(
            &mut was.aperture,
            &was.directory,
            (&was.settled, &was.receipt),
            &was.never,
        );
        let mut other_input = was.made.clone();
        other_input.bytes = b"other input".to_vec();
        let reused = was.aperture.propose_content(&other_input);
        assert!(reused.is_err(), "{reused:?}");
        is_decided_once(&contents(&was.directory), Kind::Saved, &was);
    }
}

/// An earlier proposal has to be decided first, and that fails. The next one
/// was looked for in a log that worked and was not in it, and it was not
/// sent. So it did not happen. From then on nothing new is said to be new.
#[test]
fn a_proposal_that_was_not_sent_is_told_so_once() {
    for fault in [Fault::CommitMarkerSync, Fault::FlushCommit] {
        let mut was = ready(Kind::Saved);
        submit_alone(&mut was.aperture, &was.made);
        let before = contents(&was.directory);
        let plan = Plan::fail_next(fault);
        was.aperture.runtime.fail_for_test(plan);
        let answer = was.aperture.propose_content(&was.never);
        assert!(
            matches!(answer, Err(FileProposalError::InfrastructureFailure { .. })),
            "{answer:?}"
        );
        assert!(!holds(&was.aperture, &was.never));
        answers_only_what_it_holds(
            &mut was.aperture,
            &was.directory,
            (&was.settled, &was.receipt),
            &was.never,
        );
        if fault == Fault::CommitMarkerSync {
            for files in &survivals(&before, &contents(&was.directory)).finished {
                is_decided_once(files, Kind::Saved, &was);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Open,
    /// One that nobody confirmed gives way for it.
    OpenInAFullAperture,
    Confirm,
    Close,
    /// An operation of the session waits for its decision.
    CloseUndecided,
}

/// Room for two sessions.
const FEW: FileSessionLimits = FileSessionLimits {
    sessions: NonZeroUsize::MIN.saturating_add(1),
    ..LIMITS
};

/// As [`a_failed_proposal`], for a change to a session.
fn a_failed_change(change: Change, fault: Fault, skip: u32) -> bool {
    let was = ready(Kind::Saved);
    drop(was.aperture);
    let mut aperture = RuntimeFileAperture::open(&was.directory, GRANTED, FEW).unwrap();
    let confirmed = first_session();
    let waiting = match change {
        Change::Open => None,
        _ => Some(aperture.open_session().unwrap()),
    };
    if change == Change::CloseUndecided {
        aperture.projection(FILE).unwrap();
        submit_alone(&mut aperture, &was.made);
    }
    let before = contents(&was.directory);
    let plan = Plan::fail_next(fault).after(skip);
    aperture.runtime.fail_for_test(plan);
    let make = |aperture: &mut RuntimeFileAperture| match change {
        Change::Open | Change::OpenInAFullAperture => aperture.open_session().map(drop),
        Change::Confirm => aperture.confirm_session(waiting.unwrap()),
        Change::Close | Change::CloseUndecided => aperture.close_session(confirmed),
    };
    let answer = make(&mut aperture);
    if answer.is_ok() {
        return false;
    }
    assert_eq!(answer, Err(FileSessionError::NotRecorded));
    if fault == Fault::CommitMarkerSync {
        answers_only_what_it_holds(
            &mut aperture,
            &was.directory,
            (&was.settled, &was.receipt),
            &was.never,
        );
    }
    let left = contents(&was.directory);
    drop(aperture);
    let mut next = survivals(&before, &left);
    let mut logs = next.finished;
    if change != Change::CloseUndecided {
        // A piece of a change to a session is not one of an operation.
        logs.append(&mut next.unfinished);
    } else if !set_aside(&was.directory).is_empty() {
        // Here it can be one of an operation.
        return true;
    }
    for files in logs {
        let directory = directory_of(&files);
        let mut next = RuntimeFileAperture::open(&directory, GRANTED, FEW).unwrap();
        let live = next.live_sessions().unwrap();
        assert!(live.len() <= FEW.sessions.get(), "{live:?}");
        // Each change is safe to make again.
        make(&mut next).unwrap();
        let states: BTreeMap<_, _> = next.live_sessions().unwrap().into_iter().collect();
        match change {
            Change::Open | Change::OpenInAFullAperture => {
                assert_eq!(states.len(), 2);
                assert_eq!(states[&confirmed], LiveSessionState::Confirmed);
            }
            Change::Confirm => {
                assert_eq!(states[&waiting.unwrap()], LiveSessionState::Confirmed);
            }
            Change::Close | Change::CloseUndecided => {
                assert!(!states.contains_key(&confirmed));
                next.projection(FILE).unwrap();
                assert_eq!(next.propose_content(&was.never), unknown(&was.never));
                let made = next.propose_content(&was.made);
                if change == Change::Close {
                    assert_eq!(made, unknown(&was.made));
                } else {
                    let decision = made.unwrap().decision;
                    let committed = matches!(decision, FileContentDecision::Committed { .. });
                    assert!(committed, "{decision:?}");
                }
            }
        }
        assert_eq!(next.propose_content(&was.settled).unwrap(), was.receipt);
    }
    true
}

#[test]
fn a_change_to_a_session_whose_sync_failed_is_not_recorded_and_is_safe_to_make_again() {
    for (change, syncs) in [
        (Change::Open, 1),
        (Change::OpenInAFullAperture, 2),
        (Change::Confirm, 1),
        (Change::Close, 1),
        (Change::CloseUndecided, 2),
    ] {
        for fault in [Fault::CommitMarkerSync, Fault::FlushCommit] {
            let failed = (0..100)
                .take_while(|skip| a_failed_change(change, fault, *skip))
                .count();
            assert_eq!(failed, syncs, "{change:?} {fault:?}");
        }
    }
}

/// A disk on which `syncs` succeed before one fails.
fn failing_after(syncs: u32) -> Disk {
    let done = Cell::new(0);
    Disk {
        sync: Box::new(move |file| {
            if done.replace(done.get() + 1) == syncs {
                return Err(io::Error::other("a test made this sync fail"));
            }
            file.sync_all()
        }),
        ..Disk::default()
    }
}

/// A disk on which the log fails as `plan` says.
fn failing_log(plan: Plan) -> Disk {
    Disk {
        log: Box::new(move |path| {
            TrustedRuntimeWalConfig::filesystem_with_fault_plan_for_test(path, plan.clone())
        }),
        ..Disk::default()
    }
}

fn create_on(disk: &Disk, directory: &Path) -> Result<RuntimeFileAperture, OpenError> {
    RuntimeFileAperture::create_on(disk, directory, &genesis(), STORE, GRANTED, LIMITS)
}

/// Whoever opens what a failed creation left finds an aperture that holds
/// the genesis, or is told that the creation is unfinished. The next one is
/// told the same, and no creation goes on in it.
fn opens_whole_or_is_unfinished(directory: &Path) -> bool {
    let left = contents(directory);
    let again = create_on(&Disk::default(), directory).map(drop);
    assert!(matches!(again, Err(OpenError::NotEmpty)), "{again:?}");
    assert_eq!(contents(directory), left);
    if !directory.join(GENESIS_FILE).exists() {
        for _ in 0..2 {
            let opened = open(directory, GRANTED).map(drop);
            assert!(
                matches!(opened, Err(OpenError::CreationUnfinished)),
                "{opened:?}"
            );
        }
        assert_eq!(contents(directory), left);
        return false;
    }
    let mut aperture = with_a_session(open(directory, GRANTED).unwrap());
    let made = proposal(&mut aperture, 1, FILE, b"two");
    let receipt = aperture.propose_content(&made).unwrap();
    drop(aperture);
    let mut aperture = open(directory, GRANTED).unwrap();
    assert_eq!(aperture.propose_content(&made).unwrap(), receipt);
    true
}

#[test]
fn a_creation_whose_sync_failed_opens_whole_or_is_unfinished() {
    let mut opened = Vec::new();
    for syncs in 0..100 {
        let directory = empty_directory("failed-creation");
        let disk = failing_after(syncs);
        if create_on(&disk, &directory).is_ok() {
            break;
        }
        let whole = opens_whole_or_is_unfinished(&directory);
        opened.push(whole);
        if whole {
            // A power loss can take the last name back. It was not used yet.
            let directory = empty_directory("failed-creation");
            assert!(create_on(&Disk::default(), &directory).is_ok());
            fs::rename(
                directory.join(GENESIS_FILE),
                directory.join(UNFINISHED_GENESIS_FILE),
            )
            .unwrap();
            assert!(!opens_whole_or_is_unfinished(&directory));
        }
    }
    // The record, its name, and the name that finishes the creation.
    assert_eq!(opened, [false, false, true]);

    let mut failed = 0;
    for skip in 0..100 {
        let directory = empty_directory("failed-creation");
        let disk = failing_log(Plan::fail_next(Fault::CommitMarkerSync).after(skip));
        if create_on(&disk, &directory).is_ok() {
            break;
        }
        assert!(!opens_whole_or_is_unfinished(&directory));
        failed += 1;
    }
    // The log's record of the one operation.
    assert_eq!(failed, 1);
}

/// Opening syncs the directory and what the log already holds, and decides
/// what waits. When one of these fails there is no aperture, and the next
/// host decides the operation once.
#[test]
fn an_opening_whose_sync_failed_gives_no_aperture_and_the_next_one_decides_once() {
    let was = {
        let mut was = ready(Kind::Saved);
        submit_alone(&mut was.aperture, &was.made);
        was
    };
    let before = contents(&was.directory);
    let disks = [
        failing_after(0),
        failing_log(Plan::fail_next(Fault::RecoveredSegmentSync)),
        failing_log(Plan::fail_next(Fault::CommitMarkerSync)),
    ];
    for (number, disk) in disks.iter().enumerate() {
        let directory = directory_of(&before);
        let opened = RuntimeFileAperture::open_on(disk, &directory, GRANTED, LIMITS);
        assert!(opened.is_err(), "disk {number}");
        for files in &survivals(&before, &contents(&directory)).finished {
            is_decided_once(files, Kind::Saved, &was);
        }
    }
}
