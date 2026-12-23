// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Host sessions in the log: what a restart, a stop, a failed write and a
//! cut log leave of them. That they move no worldline is in
//! `tests/trusted_runtime_host_loop_tests.rs`, where a worldline has history.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use std::fs;
use std::path::{Path, PathBuf};

use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as V};

use super::host_sessions::{Contradiction, HostSessions};
use super::*;
use crate::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget as Fault};
use crate::{make_node_id, make_type_id, EngineBuilder, GraphStore, NodeRecord};
use HostSessionState::{Closed, Confirmed, Issued};

/// A directory this test made, which goes when the test ends.
struct LogDir(PathBuf);

impl LogDir {
    fn new(label: &str) -> Self {
        for ordinal in 0_u64.. {
            let path = std::env::temp_dir().join(format!("echo-host-session-{label}-{ordinal}"));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("{error}"),
            }
        }
        unreachable!("some ordinal is free")
    }

    fn segment(&self) -> PathBuf {
        let segments: Vec<_> = fs::read_dir(self.0.join("segments"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|end| end == "ecwal"))
            .collect();
        assert_eq!(segments.len(), 1, "{segments:?}");
        segments[0].clone()
    }
}

impl Drop for LogDir {
    fn drop(&mut self) {
        // Best effort: a directory left behind fails no test.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bare_host() -> TrustedRuntimeHost {
    let root = make_node_id("root");
    let mut store = GraphStore::default();
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("world"),
        },
    );
    let engine = EngineBuilder::new(store, root).build();
    TrustedRuntimeHost::new(WorldlineRuntime::new(), engine).unwrap()
}

fn try_open(log: &Path) -> Result<TrustedRuntimeHost, TrustedRuntimeHostError> {
    let mut host = bare_host();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(log))?;
    Ok(host)
}

fn open(log: &LogDir) -> TrustedRuntimeHost {
    try_open(&log.0).expect("the log opens")
}

fn fail_next(host: &mut TrustedRuntimeHost, fault: Fault) {
    host.inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(fault))
        .unwrap();
}

fn transactions(host: &TrustedRuntimeHost) -> usize {
    host.runtime_wal().unwrap().commits().len()
}

/// Appends a context entry past the check a live host makes of its own.
fn forge(log: &LogDir, fields: Vec<V>) {
    let mut host = open(log);
    let wal = host.runtime_wal.as_mut().unwrap();
    let bytes = encode_canonical_cbor_v1(&V::Array(fields)).unwrap();
    let id = WalTransactionId::from_hash(*blake3::hash(b"forged").as_bytes());
    let mut builder = wal.builder(
        WalTransactionKind::RuntimePosture,
        WalAppendAuthority::RuntimeControl,
        id,
    );
    builder
        .push_record(WalRecordKind::ExecutableOperationContextRetained, bytes)
        .unwrap();
    wal.store
        .append_transaction(builder.commit(Vec::new()).unwrap())
        .unwrap();
}

fn session_entry(session: &str, state: &str) -> Vec<V> {
    ["echo.operation-context/v1", "session", session, state]
        .map(|field| V::Text(field.to_owned()))
        .to_vec()
}

/// The three changes a session goes through, each on a session that is ready
/// for it.
const CHANGES: [HostSessionState; 3] = [Issued, Confirmed, Closed];

/// Brings a new session to where `to` is the next change to it. For an issue
/// that is no session at all, and the identity returned is the next one.
fn ready_for(host: &mut TrustedRuntimeHost, to: HostSessionState) -> HostSessionId {
    match to {
        Issued => {
            let last = host.issue_host_session().unwrap();
            HostSessionId::from_ordinal(last.ordinal() + 1)
        }
        Confirmed => host.issue_host_session().unwrap(),
        Closed => {
            let session = host.issue_host_session().unwrap();
            host.confirm_host_session(session).unwrap();
            session
        }
    }
}

fn change(
    host: &mut TrustedRuntimeHost,
    session: HostSessionId,
    to: HostSessionState,
) -> Result<(), HostSessionError> {
    match to {
        Issued => host
            .issue_host_session()
            .map(|issued| assert_eq!(issued, session)),
        Confirmed => host.confirm_host_session(session),
        Closed => host.close_host_session(session),
    }
}

const fn before(to: HostSessionState) -> Option<HostSessionState> {
    match to {
        Issued => None,
        Confirmed => Some(Issued),
        Closed => Some(Confirmed),
    }
}

#[test]
fn an_issued_a_confirmed_and_a_closed_session_are_found_so_after_a_restart() {
    let log = LogDir::new("restart");
    let mut host = open(&log);
    let issued = host.issue_host_session().unwrap();
    let confirmed = host.issue_host_session().unwrap();
    let closed = host.issue_host_session().unwrap();
    let given_up = host.issue_host_session().unwrap();
    host.confirm_host_session(confirmed).unwrap();
    host.confirm_host_session(closed).unwrap();
    host.close_host_session(closed).unwrap();
    host.close_host_session(given_up).unwrap();
    let never = HostSessionId::from_ordinal(given_up.ordinal() + 1);

    let check = |host: &TrustedRuntimeHost| {
        assert_eq!(host.host_session_state(issued), Ok(Some(Issued)));
        assert_eq!(host.host_session_state(confirmed), Ok(Some(Confirmed)));
        assert_eq!(host.host_session_state(closed), Ok(Some(Closed)));
        assert_eq!(host.host_session_state(given_up), Ok(Some(Closed)));
        assert_eq!(host.host_session_state(never), Ok(None));
        assert_eq!(
            host.live_host_sessions(),
            Ok(vec![(issued, Issued), (confirmed, Confirmed)])
        );
    };
    check(&host);
    drop(host);
    check(&open(&log));
}

#[test]
fn a_repeated_change_records_nothing_and_a_wrong_one_is_refused() {
    let log = LogDir::new("repeated");
    let mut host = open(&log);
    let session = host.issue_host_session().unwrap();
    host.confirm_host_session(session).unwrap();
    let recorded = transactions(&host);
    host.confirm_host_session(session).unwrap();
    assert_eq!(transactions(&host), recorded);

    host.close_host_session(session).unwrap();
    let recorded = transactions(&host);
    host.close_host_session(session).unwrap();
    assert_eq!(
        host.confirm_host_session(session),
        Err(HostSessionError::Closed { session })
    );
    let never = HostSessionId::from_ordinal(9);
    let refused = Err(HostSessionError::NeverIssued { session: never });
    assert_eq!(host.confirm_host_session(never), refused);
    assert_eq!(host.close_host_session(never), refused);
    assert_eq!(transactions(&host), recorded);
}

#[test]
fn a_host_without_a_log_has_no_sessions() {
    let mut host = bare_host();
    let session = HostSessionId::from_ordinal(0);
    assert_eq!(host.issue_host_session(), Err(HostSessionError::NoLog));
    assert_eq!(
        host.confirm_host_session(session),
        Err(HostSessionError::NoLog)
    );
    assert_eq!(
        host.close_host_session(session),
        Err(HostSessionError::NoLog)
    );
    assert_eq!(
        host.host_session_state(session),
        Err(HostSessionError::NoLog)
    );
    assert_eq!(host.live_host_sessions(), Err(HostSessionError::NoLog));
}

/// The host stops with the identity issued and handed to nobody. All its
/// successor has is the log.
#[test]
fn a_host_that_stops_before_it_answers_leaves_an_identity_nobody_gets_again() {
    let log = LogDir::new("unanswered");
    let mut seen = Vec::new();
    for _ in 0..3 {
        let mut host = open(&log);
        let unanswered = host.issue_host_session().unwrap();
        drop(host);
        let mut next = open(&log);
        assert_eq!(next.host_session_state(unanswered), Ok(Some(Issued)));
        let answered = next.issue_host_session().unwrap();
        seen.extend([unanswered, answered]);
        // A closed identity is not issued again either.
        next.close_host_session(answered).unwrap();
    }
    let mut distinct = seen.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct, seen, "each is issued once, in order");
}

/// The write reached the log and the sync of it failed. The host says so and
/// refuses to go on. Whether the storage kept the entry decides what the next
/// host finds, and it finds one or the other.
#[test]
fn a_failed_sync_is_reported_and_the_next_host_finds_the_change_or_not() {
    for to in CHANGES {
        for kept in [true, false] {
            let log = LogDir::new("failed-sync");
            let mut host = open(&log);
            let session = ready_for(&mut host, to);
            let synced = fs::read(log.segment()).unwrap();
            fail_next(&mut host, Fault::CommitMarkerSync);

            let error = change(&mut host, session, to).unwrap_err();
            assert!(
                matches!(error, HostSessionError::MayBeRecorded { .. }),
                "{to:?}: {error}"
            );
            // The entry is readable now, and this host does not go by it.
            let unavailable = |error: HostSessionError| {
                assert!(
                    matches!(&error, HostSessionError::Unavailable { reason }
                        if **reason == TrustedRuntimeWalError::StorageFailed),
                    "{to:?}: {error}"
                );
            };
            unavailable(change(&mut host, session, to).unwrap_err());
            unavailable(host.issue_host_session().unwrap_err());
            unavailable(host.host_session_state(session).unwrap_err());
            unavailable(host.live_host_sessions().unwrap_err());
            drop(host);

            if !kept {
                fs::write(log.segment(), &synced).unwrap();
            }
            let mut next = open(&log);
            let found = if kept { Some(to) } else { before(to) };
            assert_eq!(next.host_session_state(session), Ok(found), "{to:?}");
            // Making the change again is safe where it names the session.
            if to != Issued {
                change(&mut next, session, to).unwrap();
                assert_eq!(next.host_session_state(session), Ok(Some(to)));
            }
        }
    }
}

/// Nothing that makes the entry history reached the log, so the host knows it
/// is not recorded, and it goes on.
#[test]
fn a_failed_write_is_reported_as_not_recorded_and_can_be_made_again() {
    for to in CHANGES {
        for fault in [Fault::AppendFrame, Fault::FlushCommit] {
            let log = LogDir::new("failed-write");
            let mut host = open(&log);
            let session = ready_for(&mut host, to);
            fail_next(&mut host, fault);
            let error = change(&mut host, session, to).unwrap_err();
            assert!(
                matches!(error, HostSessionError::NotRecorded { .. }),
                "{to:?} {fault:?}: {error}"
            );
            assert_eq!(host.host_session_state(session), Ok(before(to)));
            drop(host);

            let mut next = open(&log);
            assert_eq!(next.host_session_state(session), Ok(before(to)));
            fail_next(&mut next, fault);
            change(&mut next, session, to).unwrap_err();
            change(&mut next, session, to).unwrap();
            drop(next);
            assert_eq!(open(&log).host_session_state(session), Ok(Some(to)));
        }
    }
}

/// The entry was written and synced before the failure, so the change is made.
#[test]
fn a_failure_after_the_sync_is_not_an_error() {
    for to in CHANGES {
        let log = LogDir::new("after-sync");
        let mut host = open(&log);
        let session = ready_for(&mut host, to);
        fail_next(&mut host, Fault::CommitMarkerSynced);
        change(&mut host, session, to).unwrap();
        assert_eq!(host.host_session_state(session), Ok(Some(to)));
        drop(host);
        assert_eq!(open(&log).host_session_state(session), Ok(Some(to)));
    }
}

/// A crash can leave any part of the entry. The session is changed only where
/// the whole entry is there, and no cut is refused. The log is read at every
/// byte. Opening it as a host syncs, which is slow, so a host opens it at
/// every 32nd byte, at the last few and at the end.
#[test]
fn a_log_cut_at_every_byte_of_the_entry_holds_the_change_or_not() {
    for to in CHANGES {
        let log = LogDir::new("cut");
        let mut host = open(&log);
        let session = ready_for(&mut host, to);
        let start = fs::read(log.segment()).unwrap().len();
        change(&mut host, session, to).unwrap();
        drop(host);
        let whole = fs::read(log.segment()).unwrap();
        assert!(start < whole.len());
        let found_at = |cut: usize| {
            if cut == whole.len() {
                Some(to)
            } else {
                before(to)
            }
        };

        for cut in start..=whole.len() {
            fs::write(log.segment(), &whole[..cut]).unwrap();
            assert_eq!(
                read_only(&log).state(session),
                found_at(cut),
                "{to:?} cut at {cut}"
            );
        }

        // A host that opens the log also writes beside the segment.
        let ledger = beside_the_segment(&log);
        let end = whole.len();
        for cut in (start..end).step_by(32).chain(end - 3..=end) {
            restore(&ledger);
            fs::write(log.segment(), &whole[..cut]).unwrap();
            let mut next =
                try_open(&log.0).unwrap_or_else(|error| panic!("{to:?} cut at {cut}: {error}"));
            assert_eq!(
                next.host_session_state(session),
                Ok(found_at(cut)),
                "{to:?} cut at {cut}"
            );
            if to == Issued && cut == end {
                assert_ne!(next.issue_host_session().unwrap(), session);
            } else {
                change(&mut next, session, to)
                    .unwrap_or_else(|error| panic!("{to:?} again after {cut}: {error}"));
            }
        }
    }
}

/// The sessions in the log, read the way recovery reads them.
fn read_only(log: &LogDir) -> HostSessions {
    let store = FilesystemWalStore::open(&log.0, WalSegmentId::from_raw(1)).unwrap();
    let report = store.recover(RecoveryAccessMode::ReadOnly).unwrap();
    observed_context::Contexts::from_recovery(&report)
        .unwrap()
        .sessions
}

/// Every file of the log but the segment, with its bytes.
fn beside_the_segment(log: &LogDir) -> Vec<(PathBuf, Vec<u8>)> {
    let segment = log.segment();
    let mut files = Vec::new();
    let mut directories = vec![log.0.clone()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                directories.push(path);
            } else if path != segment {
                files.push((path.clone(), fs::read(&path).unwrap()));
            }
        }
    }
    files
}

fn restore(files: &[(PathBuf, Vec<u8>)]) {
    for (path, bytes) in files {
        fs::write(path, bytes).unwrap();
    }
}

/// The log below holds session 0 closed, 1 confirmed and 2 issued.
#[test]
fn recovery_refuses_an_entry_that_contradicts_an_earlier_one_or_that_it_does_not_know() {
    let text = |value: &str| V::Text(value.to_owned());
    let mut longer = session_entry("2", "confirmed");
    longer.push(text("more"));
    let mut other_kind = session_entry("2", "confirmed");
    other_kind[1] = text("session-of-a-later-version");
    let mut other_schema = session_entry("2", "confirmed");
    other_schema[0] = text("echo.operation-context/v2");
    let refused = [
        (session_entry("0", "issued"), "issued out of order"),
        (session_entry("2", "issued"), "issued out of order"),
        (session_entry("4", "issued"), "issued out of order"),
        (session_entry("0", "confirmed"), "does not wait for it"),
        (session_entry("1", "confirmed"), "does not wait for it"),
        (session_entry("3", "confirmed"), "does not wait for it"),
        (session_entry("0", "closed"), "not live"),
        (session_entry("3", "closed"), "not live"),
        (session_entry("2", "suspended"), "unknown session state"),
        (session_entry("02", "closed"), "invalid session identity"),
        (session_entry("+2", "closed"), "invalid session identity"),
        (longer, "invalid context record kind"),
        (other_kind, "invalid context record kind"),
        (other_schema, "invalid context schema"),
    ];
    for (fields, reason) in refused {
        let log = LogDir::new("refused");
        let mut host = open(&log);
        let [closed, confirmed, _issued] = [(); 3].map(|()| host.issue_host_session().unwrap());
        host.confirm_host_session(confirmed).unwrap();
        host.close_host_session(closed).unwrap();
        drop(host);

        forge(&log, fields.clone());
        let bytes = fs::read(log.segment()).unwrap();
        for attempt in 0..2 {
            let error = try_open(&log.0)
                .err()
                .expect("the log is refused")
                .to_string();
            assert!(error.contains(reason), "{attempt} {fields:?}: {error}");
        }
        assert_eq!(
            fs::read(log.segment()).unwrap(),
            bytes,
            "a refused log is left as it was"
        );
    }

    // The way each entry above was written is not what gets it refused.
    let log = LogDir::new("forged-lawful");
    let session = open(&log).issue_host_session().unwrap();
    forge(&log, session_entry("0", "confirmed"));
    assert_eq!(open(&log).host_session_state(session), Ok(Some(Confirmed)));
}

#[test]
fn a_full_log_closes_nothing_to_make_room_and_a_closed_session_makes_some() {
    let mut host = bare_host();
    host.enable_in_memory_runtime_wal().unwrap();
    let first = host.issue_host_session().unwrap();
    for _ in 1..MAX_LIVE_HOST_SESSIONS {
        host.issue_host_session().unwrap();
    }
    host.confirm_host_session(first).unwrap();
    let recorded = transactions(&host);
    let full = HostSessionError::NoRoom {
        limit: MAX_LIVE_HOST_SESSIONS,
    };
    assert_eq!(host.issue_host_session(), Err(full));
    assert_eq!(transactions(&host), recorded);
    let live = host.live_host_sessions().unwrap();
    assert_eq!(live.len(), MAX_LIVE_HOST_SESSIONS);
    assert_eq!(live[0], (first, Confirmed));

    // The host lets the oldest that was never confirmed give way.
    let (waiting, _) = live
        .into_iter()
        .find(|(_, state)| *state == Issued)
        .unwrap();
    host.close_host_session(waiting).unwrap();
    let last = host.issue_host_session().unwrap();
    assert_eq!(last.ordinal(), MAX_LIVE_HOST_SESSIONS as u64);
    assert_eq!(host.host_session_state(first), Ok(Some(Confirmed)));
}

#[test]
fn the_last_number_is_never_issued() {
    let mut sessions = HostSessions::all_issued_for_test();
    let last = HostSessionId::from_ordinal(u64::MAX);
    assert_eq!(sessions.next_to_issue(), Err(HostSessionError::Exhausted));
    assert_eq!(
        sessions.apply(last, Issued),
        Err(Contradiction::Exhausted(last))
    );
}
