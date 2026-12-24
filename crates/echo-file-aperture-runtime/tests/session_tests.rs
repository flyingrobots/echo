// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Sessions of a durable aperture: what a restart leaves of them, and what a
//! caller with other authority can do with one it knows. What needs an
//! operation that was accepted and not decided, or a full log, is in
//! `src/aperture/shared_tick_tests.rs`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};

use echo_file_aperture::{
    CausalSiteId, FileApertureError, FileApertureIncarnation, FileBindingScope, FileCapabilityRef,
    FileContentDecision, FileContentIntentReceipt, FileContentProposal, FileOperationId,
    FileProposalError, FileSessionAuthority, FileSessionError, FileSessionId, FileSessionLimits,
    FileSiteId, FileSiteIdentityPosture,
};
use echo_file_aperture_runtime::{
    FileGenesis, FileGenesisError, GenesisFile, LiveSessionState, OpenError, RuntimeFileAperture,
    GENESIS_FILE,
};

const FILE: FileSiteId = FileSiteId::from_bytes([0xF1; 32]);
const MINE: FileCapabilityRef = FileCapabilityRef::from_bytes([0xCA; 32]);
const THEIRS: FileCapabilityRef = FileCapabilityRef::from_bytes([0xBA; 32]);
const STORE: FileApertureIncarnation = FileApertureIncarnation::from_bytes([0x1A; 16]);

type Answer = Result<FileContentIntentReceipt, FileProposalError>;

fn genesis() -> FileGenesis {
    let file = GenesisFile {
        host_site: FILE,
        posture: FileSiteIdentityPosture::PlatformStable,
        causal_site: CausalSiteId::from_bytes([0xA1; 32]),
        bytes: b"one".to_vec(),
    };
    FileGenesis::new(FileBindingScope::from_bytes([0x5C; 32]), vec![file]).unwrap()
}

/// A new empty directory. Nothing removes it; `cargo clean` does.
fn empty_directory(label: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    (0..1_000_000)
        .map(|ordinal| root.join(format!("session-{label}-{}-{ordinal}", std::process::id())))
        .find(|path| match fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => panic!("{error}"),
        })
        .unwrap()
}

const fn limits(sessions: usize, window: u64) -> FileSessionLimits {
    FileSessionLimits {
        sessions: NonZeroUsize::MIN.saturating_add(sessions - 1),
        window: NonZeroU64::MIN.saturating_add(window - 1),
    }
}

fn create(directory: &Path, limits: FileSessionLimits) -> RuntimeFileAperture {
    RuntimeFileAperture::create(directory, &genesis(), STORE, MINE, limits).unwrap()
}

fn open(
    directory: &Path,
    granted: FileCapabilityRef,
    limits: FileSessionLimits,
) -> RuntimeFileAperture {
    RuntimeFileAperture::open(directory, granted, limits).unwrap()
}

/// A session that is open and confirmed.
fn session(aperture: &mut RuntimeFileAperture) -> FileSessionId {
    let session = aperture.open_session().unwrap();
    aperture.confirm_session(session).unwrap();
    session
}

fn operation(session: FileSessionId, number: u64) -> FileOperationId {
    FileOperationId::new(session, NonZeroU64::new(number).unwrap())
}

/// A save on a read made now.
fn proposal(
    aperture: &mut RuntimeFileAperture,
    granted: FileCapabilityRef,
    operation_id: FileOperationId,
    bytes: &[u8],
) -> FileContentProposal {
    let basis = aperture.projection(FILE).unwrap().basis;
    FileContentProposal::new(operation_id, granted, FILE, basis, bytes).unwrap()
}

fn committed(answer: &Answer) -> bool {
    let decision = answer.as_ref().map(|receipt| &receipt.decision);
    matches!(decision, Ok(FileContentDecision::Committed { .. }))
}

fn bytes(aperture: &mut RuntimeFileAperture) -> Vec<u8> {
    aperture.projection(FILE).unwrap().bytes
}

const fn malformed(error: FileApertureError) -> Answer {
    Err(FileProposalError::MalformedRequest(error))
}

/// What every file below `directory` holds.
fn contents(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            let held = fs::read(&path).unwrap();
            found.insert(path, held);
        }
    }
    found
}

#[test]
fn a_session_and_what_was_decided_in_it_are_there_after_a_restart() {
    let directory = empty_directory("restart");
    let mut aperture = create(&directory, limits(2, 4));
    let confirmed = session(&mut aperture);
    let waiting = aperture.open_session().unwrap();
    let made = [(1, b"two"), (2, b"six")].map(|(number, bytes)| {
        let made = proposal(&mut aperture, MINE, operation(confirmed, number), bytes);
        let answer = aperture.propose_content(&made);
        assert!(committed(&answer), "{answer:?}");
        (made, answer)
    });
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(2, 4));
    for (made, answer) in &made {
        assert_eq!(&aperture.propose_content(made), answer);
    }
    let early = proposal(&mut aperture, MINE, operation(waiting, 1), b"early");
    let unconfirmed = FileApertureError::UnconfirmedSession { session: waiting };
    assert_eq!(aperture.propose_content(&early), malformed(unconfirmed));
    for session in [confirmed, waiting] {
        aperture.confirm_session(session).unwrap();
    }
    assert!(committed(&aperture.propose_content(&early)));
    let next = proposal(&mut aperture, MINE, operation(confirmed, 3), b"ten");
    assert!(committed(&aperture.propose_content(&next.acknowledging(2))));
}

#[test]
fn a_session_closed_before_a_restart_decides_nothing_after_it() {
    let directory = empty_directory("closed");
    let mut aperture = create(&directory, limits(2, 4));
    let closed = session(&mut aperture);
    let decided = proposal(&mut aperture, MINE, operation(closed, 1), b"two");
    let first = aperture.propose_content(&decided);
    aperture.close_session(closed).unwrap();
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(2, 4));
    for number in [2, 3, u64::MAX] {
        let operation_id = operation(closed, number);
        let late = proposal(&mut aperture, MINE, operation_id, b"late");
        for late in [late.clone(), late.acknowledging(1)] {
            let unknown = Err(FileProposalError::OutcomeUnknown { operation_id });
            assert_eq!(aperture.propose_content(&late), unknown);
        }
    }
    // The log still holds what was decided, so that is recovered.
    assert_eq!(aperture.propose_content(&decided), first);
    let gone = Err(FileSessionError::NotLive { session: closed });
    assert_eq!(aperture.confirm_session(closed), gone);
    aperture.close_session(closed).unwrap();
    assert_eq!(bytes(&mut aperture), b"two");
}

/// The acknowledgement is in memory only. Losing it decides nothing twice.
/// What it costs is room: the window starts at the beginning again, until the
/// caller sends its next acknowledgement.
#[test]
fn a_restart_that_loses_an_acknowledgement_decides_nothing_twice() {
    let directory = empty_directory("acknowledgement");
    let mut aperture = create(&directory, limits(1, 2));
    let session = session(&mut aperture);
    let mut made = Vec::new();
    for number in 1..=3 {
        let bytes = number.to_string();
        let next = proposal(
            &mut aperture,
            MINE,
            operation(session, number),
            bytes.as_bytes(),
        );
        let next = next.acknowledging(number - 1);
        let answer = aperture.propose_content(&next);
        assert!(committed(&answer), "{answer:?}");
        made.push((next.acknowledging(0), answer));
    }
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(1, 2));
    let log = contents(&directory);
    for (made, answer) in &made {
        assert_eq!(&aperture.propose_content(made), answer);
        let mut other = made.clone();
        other.bytes = b"other".to_vec();
        let operation_id = made.operation_id;
        let reused = FileApertureError::OperationIdReused { operation_id };
        assert_eq!(aperture.propose_content(&other), malformed(reused));
    }
    let fourth = operation(session, 4);
    let next = proposal(&mut aperture, MINE, fourth, b"4");
    let full = Err(FileProposalError::WindowFull {
        operation_id: fourth,
        last: 2,
    });
    assert_eq!(aperture.propose_content(&next), full);
    assert!(contents(&directory) == log, "something was decided again");
    assert_eq!(bytes(&mut aperture), b"3");

    let answer = aperture.propose_content(&next.acknowledging(3));
    assert!(committed(&answer), "{answer:?}");
}

/// The other caller has authority of its own and a session of its own, and
/// knows every identity the first one has. The log is compared byte for byte.
#[test]
fn a_session_of_another_authority_is_denied_and_its_owner_goes_on() {
    let directory = empty_directory("ownership");
    let mut aperture = create(&directory, limits(3, 2));
    let used = session(&mut aperture);
    let closed = session(&mut aperture);
    aperture.close_session(closed).unwrap();
    let waiting = aperture.open_session().unwrap();
    let first = proposal(&mut aperture, MINE, operation(used, 1), b"two");
    let answer = aperture.propose_content(&first);
    assert!(committed(&answer), "{answer:?}");
    drop(aperture);

    let mut aperture = open(&directory, THEIRS, limits(3, 2));
    let own = session(&mut aperture);
    assert_ne!(own, used);
    // Its first session is number 0, however many another authority has.
    assert_eq!(own.ordinal(), 0);
    let kept = proposal(&mut aperture, THEIRS, operation(own, 1), b"mine");
    let mine = aperture.propose_content(&kept);
    assert!(committed(&mine), "{mine:?}");
    let log = contents(&directory);
    let printed = format!("{aperture:?}");
    let never = FileSessionId::from_parts(used.authority(), used.incarnation(), 9);
    let another_life = FileApertureIncarnation::from_bytes([0x1B; 16]);
    let elsewhere = FileSessionId::from_parts(used.authority(), another_life, 0);
    for session in [used, closed, waiting, never, elsewhere] {
        for number in [1, 2, 9] {
            let attempt = proposal(&mut aperture, THEIRS, operation(session, number), b"x");
            for through in [0, 1, u64::MAX] {
                let attempt = attempt.clone().acknowledging(through);
                let answer = aperture.propose_content(&attempt);
                assert_eq!(answer, Err(FileProposalError::Denied));
            }
        }
        let denied = Err(FileSessionError::Denied);
        assert_eq!(aperture.confirm_session(session), denied);
        assert_eq!(aperture.close_session(session), denied);
    }
    // Rebuilt under its own authority it is a session nobody was issued.
    let rebuilt = FileSessionId::from_parts(own.authority(), STORE, waiting.ordinal());
    let attempt = proposal(&mut aperture, THEIRS, operation(rebuilt, 1), b"x");
    let unknown = FileApertureError::UnknownSession { session: rebuilt };
    assert_eq!(aperture.propose_content(&attempt), malformed(unknown));
    let not_live = Err(FileSessionError::NotLive { session: rebuilt });
    assert_eq!(aperture.confirm_session(rebuilt), not_live);
    aperture.close_session(rebuilt).unwrap();
    assert!(contents(&directory) == log, "an attempt is in the log");
    assert_eq!(format!("{aperture:?}"), printed);
    assert_eq!(aperture.propose_content(&kept), mine);
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(3, 2));
    let early = proposal(&mut aperture, MINE, operation(waiting, 1), b"ten");
    let unconfirmed = FileApertureError::UnconfirmedSession { session: waiting };
    assert_eq!(aperture.propose_content(&early), malformed(unconfirmed));
    aperture.confirm_session(waiting).unwrap();
    assert_eq!(aperture.propose_content(&first), answer);
    let second = proposal(&mut aperture, MINE, operation(used, 2), b"six");
    assert!(committed(&aperture.propose_content(&second)));
    assert_eq!(
        aperture.propose_content(&kept),
        Err(FileProposalError::Denied)
    );
}

#[test]
fn no_identity_is_issued_twice_by_one_store_or_by_two() {
    let directory = empty_directory("identities");
    drop(create(&directory, limits(2, 1)));
    let mut issued = BTreeSet::new();
    for round in 0..3 {
        for granted in [MINE, THEIRS] {
            let mut aperture = open(&directory, granted, limits(2, 1));
            // Each round leaves one that is not confirmed, which gives way.
            for close in [true, false] {
                let session = aperture.open_session().unwrap();
                assert!(issued.insert(session), "round {round}: {session}");
                if close {
                    aperture.close_session(session).unwrap();
                }
            }
        }
    }

    let other = empty_directory("identities-other");
    let store = FileApertureIncarnation::from_bytes([0x1B; 16]);
    let aperture = RuntimeFileAperture::create(&other, &genesis(), store, MINE, limits(2, 1));
    let mut aperture = aperture.unwrap();
    // The contents are the same and the name is not.
    assert_eq!(aperture.genesis(), genesis().id());
    let theirs = aperture.open_session().unwrap();
    assert!(!issued.contains(&theirs));
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(2, 1));
    let elsewhere = proposal(&mut aperture, MINE, operation(theirs, 1), b"two");
    let operation_id = elsewhere.operation_id;
    let unknown = Err(FileProposalError::OutcomeUnknown { operation_id });
    assert_eq!(aperture.propose_content(&elsewhere), unknown);
}

/// The limit the README states: the name is kept in the directory, so a copy
/// has it, and nothing tells the two apart.
#[test]
fn a_copy_of_a_store_issues_the_identities_of_the_first() {
    fn copy(from: &Path, to: &Path) {
        for entry in fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            let to = to.join(path.file_name().unwrap());
            if path.is_dir() {
                fs::create_dir(&to).unwrap();
                copy(&path, &to);
            } else {
                fs::copy(&path, &to).unwrap();
            }
        }
    }
    let (directory, copied) = (empty_directory("copied"), empty_directory("copy"));
    drop(create(&directory, limits(1, 1)));
    copy(&directory, &copied);
    let [one, other] =
        [&directory, &copied].map(|at| open(at, MINE, limits(1, 1)).open_session().unwrap());
    assert_eq!(one, other);
}

/// The limit counts the sessions of one authority. What gives way is its own,
/// also after a restart and after the host lowered the limit.
#[test]
fn each_authority_has_the_limit_to_itself() {
    let directory = empty_directory("limits");
    let mut aperture = create(&directory, limits(3, 1));
    let mine = [(); 3].map(|()| aperture.open_session().unwrap());
    aperture.confirm_session(mine[1]).unwrap();
    drop(aperture);

    let mut aperture = open(&directory, THEIRS, limits(2, 1));
    for _ in 0..2 {
        session(&mut aperture);
    }
    let no_room = |limit: FileSessionLimits| {
        Err(FileSessionError::NoRoom {
            limit: limit.sessions,
        })
    };
    assert_eq!(aperture.open_session(), no_room(limits(2, 1)));
    drop(aperture);

    // None of its three gave way to the other authority.
    let mut aperture = open(&directory, MINE, limits(3, 1));
    let fourth = aperture.open_session().unwrap();
    let gone = |session| Err(FileSessionError::NotLive { session });
    assert_eq!(aperture.confirm_session(mine[0]), gone(mine[0]));
    drop(aperture);

    let mut aperture = open(&directory, MINE, limits(1, 1));
    assert_eq!(aperture.open_session(), no_room(limits(1, 1)));
    aperture.close_session(mine[1]).unwrap();
    let last = aperture.open_session().unwrap();
    for session in [mine[2], fourth] {
        assert_eq!(aperture.confirm_session(session), gone(session));
    }
    aperture.confirm_session(last).unwrap();
}

/// A caller that stops after each confirmation and writes nothing down fills
/// its authority. The list is how it gets the sessions back to close them.
#[test]
fn an_authority_can_list_its_own_live_sessions_and_free_them() {
    let directory = empty_directory("listed");
    let mut confirmed = Vec::new();
    drop(create(&directory, limits(3, 1)));
    let theirs = session(&mut open(&directory, THEIRS, limits(3, 1)));
    for _ in 0..3 {
        confirmed.push(session(&mut open(&directory, MINE, limits(3, 1))));
    }
    let mut aperture = open(&directory, MINE, limits(3, 1));
    let full = FileSessionError::NoRoom {
        limit: limits(3, 1).sessions,
    };
    assert_eq!(aperture.open_session(), Err(full));
    let want: Vec<_> = confirmed
        .iter()
        .map(|session| (*session, LiveSessionState::Confirmed))
        .collect();
    assert_eq!(aperture.live_sessions().unwrap(), want);

    aperture.close_session(confirmed[1]).unwrap();
    let next = aperture.open_session().unwrap();
    let want = [
        (confirmed[0], LiveSessionState::Confirmed),
        (confirmed[2], LiveSessionState::Confirmed),
        (next, LiveSessionState::Unconfirmed),
    ];
    assert_eq!(aperture.live_sessions().unwrap(), want);
    drop(aperture);
    let aperture = open(&directory, THEIRS, limits(3, 1));
    let want = [(theirs, LiveSessionState::Confirmed)];
    assert_eq!(aperture.live_sessions().unwrap(), want);
}

/// The record from before a store had a name. Without one, a session of it
/// could be taken for a session of another store. The bytes are whole, so the
/// refusal says that they are older and not that they are damaged.
#[test]
fn a_genesis_record_without_the_name_of_the_store_is_refused() {
    let directory = empty_directory("unnamed");
    drop(create(&directory, limits(1, 1)));
    let path = directory.join(GENESIS_FILE);
    let stored = fs::read(&path).unwrap();
    let genesis = &stored[24..stored.len() - 32];
    let mut unnamed = genesis.to_vec();
    unnamed.extend_from_slice(blake3::hash(genesis).as_bytes());
    fs::write(&path, &unnamed).unwrap();
    let before = contents(&directory);
    let refused = RuntimeFileAperture::open(&directory, MINE, limits(1, 1)).unwrap_err();
    assert!(
        matches!(refused, OpenError::Genesis(FileGenesisError::OlderFormat)),
        "{refused:?}"
    );
    assert!(contents(&directory) == before, "the refusal changed it");
    // A damaged one shows nothing.
    unnamed[0] ^= 1;
    fs::write(&path, unnamed).unwrap();
    let refused = RuntimeFileAperture::open(&directory, MINE, limits(1, 1)).unwrap_err();
    assert!(
        matches!(refused, OpenError::Genesis(FileGenesisError::Unreadable)),
        "{refused:?}"
    );
    fs::write(&path, stored).unwrap();
    open(&directory, MINE, limits(1, 1));
}

/// The name of an authority is a digest, so knowing a session gives nobody
/// the capability, and neither does reading the log.
#[test]
fn neither_an_identity_nor_the_log_holds_the_capability() {
    let directory = empty_directory("capability");
    let mut aperture = create(&directory, limits(1, 1));
    let session = session(&mut aperture);
    assert_eq!(
        session.authority(),
        FileSessionAuthority::for_capability(MINE)
    );
    drop(aperture);
    let holds = |wanted: &[u8]| {
        let held = contents(&directory);
        held.into_values()
            .any(|held| held.windows(wanted.len()).any(|window| window == wanted))
    };
    let name = blake3::Hash::from_bytes(*session.authority().as_bytes()).to_hex();
    assert!(holds(name.as_bytes()), "the search finds nothing");
    let capability = blake3::Hash::from_bytes(*MINE.as_bytes()).to_hex();
    assert!(!holds(MINE.as_bytes()) && !holds(capability.as_bytes()));
}
