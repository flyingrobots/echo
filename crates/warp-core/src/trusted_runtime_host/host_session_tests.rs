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

/// Whom the sessions of most tests are issued to. Its text has letters.
const OWNER: Hash = [0xA1; 32];
/// Somebody else.
const OTHER: Hash = [0xB2; 32];

/// A directory this test made, which goes when the test ends.
pub(super) struct LogDir(pub(super) PathBuf);

impl LogDir {
    pub(super) fn new(label: &str) -> Self {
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
    forge_all(log, vec![fields]);
}

/// As [`forge`], with several entries in one transaction.
fn forge_all(log: &LogDir, entries: Vec<Vec<V>>) {
    let mut host = open(log);
    let wal = host.runtime_wal.as_mut().unwrap();
    let records = entries
        .into_iter()
        .map(|fields| encode_canonical_cbor_v1(&V::Array(fields)).unwrap())
        .collect();
    let forged = context_transaction(wal, records);
    wal.store.append_transaction(forged).unwrap();
}

fn context_transaction(wal: &TrustedRuntimeWal, records: Vec<Vec<u8>>) -> WalCommittedTransaction {
    let kind = WalRecordKind::ExecutableOperationContextRetained;
    transaction_of(wal, kind, records)
}

fn transaction_of(
    wal: &TrustedRuntimeWal,
    kind: WalRecordKind,
    records: Vec<Vec<u8>>,
) -> WalCommittedTransaction {
    let id = WalTransactionId::from_hash(*blake3::hash(&records.concat()).as_bytes());
    let mut builder = wal.builder(
        WalTransactionKind::RuntimePosture,
        WalAppendAuthority::RuntimeControl,
        id,
    );
    for record in records {
        builder.push_record(kind, record).unwrap();
    }
    builder.commit(Vec::new()).unwrap()
}

/// The entry that session `ordinal` of [`OWNER`] is now in `state`.
fn session_entry(ordinal: &str, state: &str) -> Vec<V> {
    named_entry(&format!("{}/{ordinal}", owner_text(OWNER)), state)
}

fn owner_text(owner: Hash) -> String {
    blake3::Hash::from_bytes(owner).to_hex().to_string()
}

fn named_entry(session: &str, state: &str) -> Vec<V> {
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
            let last = host.issue_host_session(OWNER).unwrap();
            HostSessionId::from_parts(OWNER, last.ordinal() + 1)
        }
        Confirmed => host.issue_host_session(OWNER).unwrap(),
        Closed => {
            let session = host.issue_host_session(OWNER).unwrap();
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
            .issue_host_session(OWNER)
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
    let issued = host.issue_host_session(OWNER).unwrap();
    let confirmed = host.issue_host_session(OWNER).unwrap();
    let closed = host.issue_host_session(OWNER).unwrap();
    let given_up = host.issue_host_session(OWNER).unwrap();
    host.confirm_host_session(confirmed).unwrap();
    host.confirm_host_session(closed).unwrap();
    host.close_host_session(closed).unwrap();
    host.close_host_session(given_up).unwrap();
    let never = HostSessionId::from_parts(OWNER, given_up.ordinal() + 1);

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
    let session = host.issue_host_session(OWNER).unwrap();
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
    let never = HostSessionId::from_parts(OWNER, 9);
    let refused = Err(HostSessionError::NeverIssued { session: never });
    assert_eq!(host.confirm_host_session(never), refused);
    assert_eq!(host.close_host_session(never), refused);
    assert_eq!(transactions(&host), recorded);
}

#[test]
fn a_host_without_a_log_has_no_sessions() {
    let mut host = bare_host();
    let session = HostSessionId::from_parts(OWNER, 0);
    assert_eq!(host.issue_host_session(OWNER), Err(HostSessionError::NoLog));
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
        let unanswered = host.issue_host_session(OWNER).unwrap();
        drop(host);
        let mut next = open(&log);
        assert_eq!(next.host_session_state(unanswered), Ok(Some(Issued)));
        let answered = next.issue_host_session(OWNER).unwrap();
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
            unavailable(host.issue_host_session(OWNER).unwrap_err());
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
                assert_ne!(next.issue_host_session(OWNER).unwrap(), session);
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
    let report = store.recover().unwrap();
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
        let [closed, confirmed, _issued] =
            [(); 3].map(|()| host.issue_host_session(OWNER).unwrap());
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
    let session = open(&log).issue_host_session(OWNER).unwrap();
    forge(&log, session_entry("0", "confirmed"));
    assert_eq!(open(&log).host_session_state(session), Ok(Some(Confirmed)));
}

#[test]
fn a_full_log_closes_nothing_to_make_room_and_a_closed_session_makes_some() {
    let mut host = bare_host();
    host.enable_in_memory_runtime_wal().unwrap();
    let first = host.issue_host_session(OWNER).unwrap();
    for _ in 1..MAX_LIVE_HOST_SESSIONS {
        host.issue_host_session(OWNER).unwrap();
    }
    host.confirm_host_session(first).unwrap();
    let recorded = transactions(&host);
    let full = HostSessionError::NoRoom {
        limit: MAX_LIVE_HOST_SESSIONS,
    };
    assert_eq!(host.issue_host_session(OWNER), Err(full));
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
    let last = host.issue_host_session(OWNER).unwrap();
    assert_eq!(last.ordinal(), MAX_LIVE_HOST_SESSIONS as u64);
    assert_eq!(host.host_session_state(first), Ok(Some(Confirmed)));
}

#[test]
fn the_last_number_is_never_issued() {
    let mut sessions = HostSessions::all_issued_for_test(OWNER);
    let last = HostSessionId::from_parts(OWNER, u64::MAX);
    assert_eq!(
        sessions.next_to_issue(OWNER),
        Err(HostSessionError::Exhausted)
    );
    assert_eq!(
        sessions.apply(last, Issued),
        Err(Contradiction::Exhausted(last))
    );
}

/// Another writer's append fails and leaves the host unsure where its log
/// ends. The next change settles that first.
#[test]
fn a_change_goes_through_after_the_failed_write_of_another_writer() {
    for fault in [
        Fault::AppendFrame,
        Fault::FlushCommit,
        Fault::CommitMarkerSynced,
    ] {
        for to in CHANGES {
            let log = LogDir::new("other-writer");
            let mut host = open(&log);
            let session = ready_for(&mut host, to);
            fail_next(&mut host, fault);
            let wal = host.runtime_wal.as_mut().unwrap();
            let other = transaction_of(
                wal,
                WalRecordKind::TrustedRuntimeControlRecorded,
                vec![b"another writer".to_vec()],
            );
            wal.append_transaction(other).unwrap_err();
            assert!(wal.operation_context_index.is_none());

            assert_eq!(host.host_session_state(session), Ok(before(to)));
            change(&mut host, session, to)
                .unwrap_or_else(|error| panic!("{to:?} after {fault:?}: {error}"));
            assert_eq!(host.host_session_state(session), Ok(Some(to)));
            drop(host);
            assert_eq!(open(&log).host_session_state(session), Ok(Some(to)));
        }
    }
}

#[test]
fn a_full_log_opens_again_and_one_with_a_session_too_many_is_refused() {
    let log = LogDir::new("full");
    let issued = |ordinal: usize| session_entry(&ordinal.to_string(), "issued");
    forge_all(&log, (0..MAX_LIVE_HOST_SESSIONS).map(issued).collect());
    let live = open(&log).live_host_sessions().unwrap();
    assert_eq!(live.len(), MAX_LIVE_HOST_SESSIONS);

    forge(&log, issued(MAX_LIVE_HOST_SESSIONS));
    let error = try_open(&log.0).err().expect("the log is refused");
    assert!(error.to_string().contains("no room"), "{error}");
}

fn every_call_is_unavailable(host: &mut TrustedRuntimeHost, session: HostSessionId) {
    let failed = || HostSessionError::Unavailable {
        reason: Box::new(TrustedRuntimeWalError::StorageFailed),
    };
    assert_eq!(host.host_session_state(session), Err(failed()));
    assert_eq!(host.live_host_sessions(), Err(failed()));
    assert_eq!(host.issue_host_session(OWNER), Err(failed()));
    assert_eq!(host.confirm_host_session(session), Err(failed()));
    assert_eq!(host.close_host_session(session), Err(failed()));
}

/// A batch of submissions whose shared sync fails marks the storage failed.
/// The sessions the host holds in memory are not answered from either.
#[test]
fn a_storage_failure_of_another_writer_makes_sessions_unavailable() {
    let log = LogDir::new("other-storage-failure");
    let mut host = open(&log);
    let session = host.issue_host_session(OWNER).unwrap();
    let wal = host.runtime_wal.as_mut().unwrap();
    wal.fail_storage();
    assert!(wal.operation_context_index.is_some());
    every_call_is_unavailable(&mut host, session);
}

/// The store alone knows of this failure until something settles the log. The
/// entry whose sync failed is readable, and is not answered from.
#[test]
fn a_failed_sync_of_another_entry_makes_sessions_unavailable() {
    let log = LogDir::new("other-failed-sync");
    let mut host = open(&log);
    let session = host.issue_host_session(OWNER).unwrap();
    fail_next(&mut host, Fault::CommitMarkerSync);
    let wal = host.runtime_wal.as_mut().unwrap();
    wal.append_operation_context(session_entry("0", "confirmed"))
        .unwrap_err();
    assert!(!wal.storage_failed);
    every_call_is_unavailable(&mut host, session);
}

/// A log that was moved away issued its sessions all the same. This host does
/// not say that it never did, and knows them again when the log is back.
#[test]
fn a_missing_segment_does_not_show_that_no_session_was_issued() {
    let log = LogDir::new("missing-segment");
    let mut host = open(&log);
    let session = host.issue_host_session(OWNER).unwrap();
    let segment = log.segment();
    let aside = log.0.join("aside");
    fs::rename(&segment, &aside).unwrap();
    let issued = host.issue_host_session(OWNER);
    assert!(
        matches!(issued, Err(HostSessionError::MayBeRecorded { .. })),
        "{issued:?}"
    );
    let state = host.host_session_state(session);
    assert!(
        matches!(state, Err(HostSessionError::Unavailable { .. })),
        "{state:?}"
    );
    fs::rename(&aside, &segment).unwrap();
    let state = host.host_session_state(session).unwrap();
    assert_eq!(state, Some(HostSessionState::Issued));
}

fn activate(host: &mut TrustedRuntimeHost, log: &LogDir) -> Result<(), TrustedRuntimeHostError> {
    host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(&log.0))
}

fn assert_sessions_refused(activated: Result<(), TrustedRuntimeHostError>) {
    let refused = TrustedRuntimeWalError::RuntimeAuthorityNotDurable {
        gap: RuntimeWalActivationGap::HostSessions,
    };
    assert!(
        matches!(&activated, Err(TrustedRuntimeHostError::Wal(error)) if *error == refused),
        "{activated:?}"
    );
}

/// A host that went on with a log that lacks its sessions would issue their
/// identities again.
#[test]
fn a_log_without_the_sessions_of_the_one_in_use_is_refused() {
    let durable = LogDir::new("in-use");
    let mut in_memory = bare_host();
    in_memory.enable_in_memory_runtime_wal().unwrap();
    for mut host in [in_memory, open(&durable)] {
        let session = host.issue_host_session(OWNER).unwrap();
        host.confirm_host_session(session).unwrap();
        let empty = LogDir::new("empty");
        assert_sessions_refused(activate(&mut host, &empty));

        // The log in use stays in use.
        assert_eq!(host.host_session_state(session), Ok(Some(Confirmed)));
        assert_ne!(host.issue_host_session(OWNER).unwrap(), session);

        // A session that is closed was issued all the same.
        for (session, _) in host.live_host_sessions().unwrap() {
            host.close_host_session(session).unwrap();
        }
        assert_sessions_refused(activate(&mut host, &empty));
    }
    let next = open(&durable).issue_host_session(OWNER).unwrap();
    assert_eq!(next.ordinal(), 2, "and no refusal changed it");
}

#[test]
fn a_log_replaces_the_one_in_use_only_with_exactly_its_sessions() {
    // The log in use holds session 0 confirmed and 1 issued.
    let entries = |entries: &[(&str, &str)]| {
        let log = LogDir::new("replacement");
        let entries = entries
            .iter()
            .map(|(session, state)| session_entry(session, state))
            .collect();
        forge_all(&log, entries);
        log
    };
    let same = [("0", "issued"), ("1", "issued"), ("0", "confirmed")];
    let in_use = entries(&same);
    let mut host = open(&in_use);
    let held = host.live_host_sessions().unwrap();
    for differs in [
        &same[..1],
        &same[..2],
        &[same[0], same[1], same[2], ("1", "closed")],
        &[same[0], same[1], same[2], ("2", "issued")],
        &[same[0], same[1], same[2], ("2", "issued"), ("2", "closed")],
    ] {
        assert_sessions_refused(activate(&mut host, &entries(differs)));
        assert_eq!(host.live_host_sessions().unwrap(), held);
    }

    let replacement = entries(&same);
    activate(&mut host, &replacement).unwrap();
    assert_eq!(host.live_host_sessions().unwrap(), held);
    assert_eq!(host.issue_host_session(OWNER).unwrap().ordinal(), 2);
}

/// What a log in use cannot say, its replacement cannot be compared with. The
/// other log is not opened, so nothing is written to it.
#[test]
fn no_log_replaces_one_that_cannot_say_how_its_sessions_stand() {
    let (in_use, other) = (LogDir::new("failed"), LogDir::new("other"));
    let mut host = open(&in_use);
    fail_next(&mut host, Fault::CommitMarkerSync);
    host.issue_host_session(OWNER).unwrap_err();
    assert_sessions_refused(activate(&mut host, &other));
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 0);
    every_call_is_unavailable(&mut host, HostSessionId::from_parts(OWNER, 0));
}

#[test]
fn a_log_that_issued_no_session_can_be_replaced() {
    let (in_use, other) = (LogDir::new("unused"), LogDir::new("with-sessions"));
    let session = open(&other).issue_host_session(OWNER).unwrap();
    let mut host = bare_host();
    host.enable_in_memory_runtime_wal().unwrap();
    activate(&mut host, &in_use).unwrap();
    activate(&mut host, &other).unwrap();
    assert_eq!(host.host_session_state(session), Ok(Some(Issued)));
}

/// Each owner is told of its own sessions. That another has some shows in no
/// number it is given and in no answer about a session it names.
#[test]
fn each_owner_has_sessions_and_numbers_of_its_own() {
    let log = LogDir::new("owners");
    let mut host = open(&log);
    let theirs = [(); 3].map(|()| host.issue_host_session(OTHER).unwrap());
    host.confirm_host_session(theirs[0]).unwrap();
    host.close_host_session(theirs[1]).unwrap();
    let mine = HostSessionId::from_parts(OWNER, 0);
    let never = HostSessionError::NeverIssued { session: mine };
    assert_eq!(host.host_session_state(mine), Ok(None));
    assert_eq!(host.confirm_host_session(mine), Err(never));

    assert_eq!(host.issue_host_session(OWNER), Ok(mine));
    assert_eq!((mine.owner(), mine.ordinal()), (OWNER, 0));
    host.confirm_host_session(mine).unwrap();
    host.close_host_session(mine).unwrap();
    let next = host.issue_host_session(OWNER).unwrap();
    assert_eq!(next.ordinal(), 1);

    let check = |host: &TrustedRuntimeHost| {
        assert_eq!(host.host_session_state(mine), Ok(Some(Closed)));
        assert_eq!(host.host_session_state(theirs[0]), Ok(Some(Confirmed)));
        assert_eq!(host.host_session_state(theirs[1]), Ok(Some(Closed)));
        assert_eq!(
            host.live_host_sessions(),
            Ok(vec![
                (theirs[0], Confirmed),
                (theirs[2], Issued),
                (next, Issued)
            ])
        );
    };
    check(&host);
    drop(host);
    let mut host = open(&log);
    check(&host);
    assert_eq!(host.issue_host_session(OWNER).unwrap().ordinal(), 2);
    assert_eq!(host.issue_host_session(OTHER).unwrap().ordinal(), 3);
}

/// A host that closes the oldest session nobody confirmed takes the first one
/// listed, whoever's it is. A restart, a close and a confirmation move none.
#[test]
fn sessions_are_listed_in_the_order_they_were_issued() {
    let log = LogDir::new("order");
    let mut host = open(&log);
    let mut issued =
        [OTHER, OWNER, [0; 32], OTHER, OWNER].map(|owner| host.issue_host_session(owner).unwrap());
    host.close_host_session(issued[1]).unwrap();
    host.confirm_host_session(issued[2]).unwrap();
    let listed = |host: &TrustedRuntimeHost| {
        let live = host.live_host_sessions().unwrap();
        live.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };
    let want = [issued[0], issued[2], issued[3], issued[4]];
    assert_eq!(listed(&host), want);
    drop(host);

    let mut host = open(&log);
    assert_eq!(listed(&host), want);
    issued[1] = host.issue_host_session([0; 32]).unwrap();
    let want = [issued[0], issued[2], issued[3], issued[4], issued[1]];
    assert_eq!(listed(&host), want);
    drop(host);
    assert_eq!(listed(&open(&log)), want);
}

/// The same sessions issued in another order are not the same record: the
/// host would answer another oldest one.
#[test]
fn a_log_that_issued_the_same_sessions_in_another_order_is_refused() {
    let (in_use, other) = (LogDir::new("order-in-use"), LogDir::new("order-other"));
    for owner in [OWNER, OTHER] {
        open(&other).issue_host_session(owner).unwrap();
    }
    let mut host = open(&in_use);
    for owner in [OTHER, OWNER] {
        host.issue_host_session(owner).unwrap();
    }
    let held = host.live_host_sessions().unwrap();
    assert_sessions_refused(activate(&mut host, &other));
    assert_eq!(host.live_host_sessions().unwrap(), held);
}

/// The bound is one on the log, so owners share it, and none loses a session
/// to another.
#[test]
fn owners_share_the_room_of_a_log() {
    let mut host = bare_host();
    host.enable_in_memory_runtime_wal().unwrap();
    let mine = host.issue_host_session(OWNER).unwrap();
    for _ in 1..MAX_LIVE_HOST_SESSIONS {
        host.issue_host_session(OTHER).unwrap();
    }
    for owner in [OWNER, OTHER, [0; 32]] {
        let full = HostSessionError::NoRoom {
            limit: MAX_LIVE_HOST_SESSIONS,
        };
        assert_eq!(host.issue_host_session(owner), Err(full));
    }
    assert_eq!(host.host_session_state(mine), Ok(Some(Issued)));
    host.close_host_session(mine).unwrap();
    assert_eq!(host.issue_host_session([0; 32]).unwrap().ordinal(), 0);
}

/// An entry names the owner in one spelling, and one without an owner is of
/// no version this Echo knows. The refusal says which it was, and leaves the
/// records as they are.
#[test]
fn recovery_refuses_an_entry_whose_owner_it_cannot_read() {
    let owner = owner_text(OWNER);
    let lawful = format!("{owner}/0");
    let nobody = "session entry names no owner";
    let unread = "invalid session identity";
    for (name, why) in [
        ("0".to_owned(), nobody),
        ("17".to_owned(), nobody),
        ("/0".to_owned(), nobody),
        ("/".to_owned(), nobody),
        (owner.clone(), unread),
        (format!("{owner}/"), unread),
        (format!("{owner}/00"), unread),
        (format!("{owner}/0/0"), unread),
        (format!("{}/0", owner.to_uppercase()), unread),
        (format!("{}/0", &owner[2..]), unread),
        (format!("{owner}a1/0"), unread),
    ] {
        let log = LogDir::new("owner-unread");
        forge(&log, named_entry(&name, "issued"));
        let records = fs::read(log.segment()).unwrap();
        for _ in 0..2 {
            let error = try_open(&log.0).err().expect("the log is refused");
            assert!(error.to_string().contains(why), "{name}: {error}");
            assert_eq!(fs::read(log.segment()).unwrap(), records, "{name}");
        }
    }
    let log = LogDir::new("owner-read");
    forge(&log, named_entry(&lawful, "issued"));
    let session = HostSessionId::from_parts(OWNER, 0);
    assert_eq!(open(&log).host_session_state(session), Ok(Some(Issued)));
}

/// A log that holds as many sessions, issued to others, is not the same log.
#[test]
fn a_log_with_the_sessions_of_another_owner_does_not_replace_the_one_in_use() {
    let (in_use, other) = (LogDir::new("owner-in-use"), LogDir::new("owner-other"));
    open(&other).issue_host_session(OTHER).unwrap();
    let mut host = open(&in_use);
    let session = host.issue_host_session(OWNER).unwrap();
    assert_sessions_refused(activate(&mut host, &other));
    assert_eq!(host.host_session_state(session), Ok(Some(Issued)));
}
