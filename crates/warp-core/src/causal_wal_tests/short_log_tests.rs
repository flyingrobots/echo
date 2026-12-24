// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What the writer epoch ledger shows about a log that lost committed
//! history, and what it does not (flyingrobots/echo#1800).

use super::damaged_log_tests::{contents, put_segment, save_in_epoch, segment_bytes, temp_wal_dir};
use super::*;
use crate::causal_wal::{
    canonical_segment_path, read_log_with_step_for_test, set_newest_epoch_start_for_test,
};

const FIRST: WalSegmentId = WalSegmentId::from_raw(1);
const SECOND: WalSegmentId = WalSegmentId::from_raw(2);

const fn lsn(raw: u64) -> Lsn {
    Lsn::from_raw(raw)
}

fn ledger_path(root: &Path) -> PathBuf {
    root.join("writer-epochs.ecwal")
}

/// A store whose writer took over, as after a writer that stopped.
fn taken_over(root: &Path, next: u64) -> (FilesystemWalStore, WriterEpoch) {
    let mut store = must_ok(FilesystemWalStore::open(root, FIRST));
    let epoch = must_ok(store.acquire_fresh_writer_epoch(lsn(next)));
    (store, epoch)
}

/// Saves two records at `first` and returns the digest of their commit.
fn save(store: &mut FilesystemWalStore, epoch: &WriterEpoch, first: u64, label: &str) -> Hash {
    let transaction = save_in_epoch(epoch.epoch_id, FIRST, lsn(first), label);
    let digest = transaction.commit.commit_digest;
    must_ok(store.append_transaction(transaction));
    digest
}

/// Why a log is refused. Every way in refuses it, twice, with the same answer,
/// and leaves the directory byte for byte as it was.
fn refusal(root: &Path) -> WalStoreError {
    let before = contents(root);
    let mut answers = Vec::new();
    for _ in 0..2 {
        for answer in [
            recover_filesystem_store(root).map(drop),
            FilesystemWriterLease::acquire(root).map(drop),
        ] {
            match answer {
                Err(WalRecoveryError::Store(error)) => answers.push(error),
                other => panic!("recovery answered {other:?}"),
            }
            assert_eq!(contents(root), before);
        }
        for segment in [FIRST, SECOND] {
            answers.push(must_err(
                FilesystemWalStore::open(root, segment),
                "a short log",
            ));
            assert_eq!(contents(root), before);
        }
    }
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");
    answers.remove(0)
}

/// Two saves of the first epoch, and one of the second. Returns the length of
/// the segment behind each save, and the digest of the second commit.
fn two_epochs(root: &Path) -> ([usize; 3], Hash) {
    let (mut store, epoch) = taken_over(root, 0);
    save(&mut store, &epoch, 0, "one");
    let one = segment_bytes(root, FIRST).len();
    let digest = save(&mut store, &epoch, 2, "two");
    let two = segment_bytes(root, FIRST).len();
    drop(store);
    let (mut store, epoch) = taken_over(root, 4);
    save(&mut store, &epoch, 4, "three");
    ([one, two, segment_bytes(root, FIRST).len()], digest)
}

#[test]
fn a_log_that_ends_before_the_recorded_end_of_an_epoch_is_refused() {
    let root = temp_wal_dir("cut");
    let ([one, two, _], _) = two_epochs(&root);
    let whole = segment_bytes(&root, FIRST);
    for (length, last_committed) in [(one, Some(lsn(1))), (0, None)] {
        put_segment(&root, FIRST, &whole[..length]);
        let error = refusal(&root);
        assert_eq!(
            error,
            WalStoreError::LogEndsBeforeRecordedCommit {
                recorded: lsn(3),
                last_committed,
            }
        );
        assert!(error.to_string().contains("LSN 3"), "{error}");
    }
    // A torn frame behind the cut is not removed either.
    put_segment(&root, FIRST, &whole[..one + 40]);
    refusal(&root);
    must_ok(fs::remove_file(canonical_segment_path(&root, FIRST)));
    refusal(&root);
    // The ledger does not know the save behind the start of the last epoch.
    put_segment(&root, FIRST, &whole[..two]);
    let (mut store, epoch) = taken_over(&root, 4);
    save(&mut store, &epoch, 4, "after");
    drop(store);
    let report = must_ok(recover_filesystem_store(&root));
    assert_eq!(report.transactions.len(), 3);
}

#[test]
fn a_log_with_another_commit_at_the_recorded_end_is_refused() {
    let root = temp_wal_dir("whole");
    let ([one, two, _], recorded) = two_epochs(&root);
    let other = temp_wal_dir("other");
    let (mut store, epoch) = taken_over(&other, 0);
    save(&mut store, &epoch, 0, "one");
    let found = save(&mut store, &epoch, 2, "another");
    drop(store);
    let whole = segment_bytes(&root, FIRST);
    let replaced = segment_bytes(&other, FIRST);
    assert_eq!(whole[..one], replaced[..one]);
    let error = WalStoreError::LogHoldsAnotherCommit {
        lsn: lsn(3),
        recorded,
        found: Some(found),
    };
    put_segment(&root, FIRST, &replaced);
    assert_eq!(refusal(&root), error);
    // Also with what came behind it.
    put_segment(&root, FIRST, &[&replaced, &whole[two..]].concat());
    assert_eq!(refusal(&root), error);
}

/// Behind an epoch that committed nothing only the start of the newest one is
/// left in the ledger.
#[test]
fn a_log_that_ends_before_the_start_of_the_newest_epoch_is_refused() {
    for closed in [false, true] {
        let root = temp_wal_dir(&format!("idle-{closed}"));
        let ([one, _, three], _) = two_epochs(&root);
        let (mut store, idle) = taken_over(&root, 6);
        if closed {
            // The ledger holds this epoch and nothing about the one before.
            must_ok(store.close_epoch(idle.epoch_id));
        } else {
            drop(store);
            drop(taken_over(&root, 6));
        }
        let whole = segment_bytes(&root, FIRST);
        assert_eq!(whole.len(), three);
        put_segment(&root, FIRST, &whole[..one]);
        let error = refusal(&root);
        assert_eq!(
            error,
            WalStoreError::LogEndsBeforeEpochStart {
                started_at: lsn(6),
                last_committed: Some(lsn(1)),
            }
        );
        let text = error.to_string();
        for part in ["LSN 6", "LSN 1", "missing", "wrong start"] {
            assert!(text.contains(part), "{text}");
        }
        // A log that ends exactly there opens, also with the start of a save
        // that nobody was told about.
        put_segment(&root, FIRST, &whole);
        must_ok(recover_filesystem_store(&root));
        let (mut store, epoch) = taken_over(&root, 6);
        let lost = save_in_epoch(epoch.epoch_id, FIRST, lsn(6), "lost");
        must_ok(store.append_frame(epoch.epoch_id, lost.frames[0].clone()));
        drop(store);
        let unfinished = segment_bytes(&root, FIRST);
        for end in [unfinished.len(), unfinished.len() - 1, whole.len()] {
            put_segment(&root, FIRST, &unfinished[..end]);
            must_ok(recover_writable(&root));
            assert_eq!(segment_bytes(&root, FIRST), whole);
        }
        let (mut store, epoch) = taken_over(&root, 6);
        save(&mut store, &epoch, 6, "after");
        drop(store);
        let report = must_ok(recover_filesystem_store(&root));
        assert_eq!(report.transactions.len(), 4);
    }
}

/// Echo as it was let a caller admit an epoch with a start behind the end of
/// the log. Behind an idle epoch, such a ledger looks like one whose log lost
/// its end, so the store is refused although nothing is missing.
#[test]
fn an_epoch_that_was_admitted_with_a_wrong_start_is_refused_behind_an_idle_one() {
    let root = temp_wal_dir("wrong-start");
    two_epochs(&root);
    drop(taken_over(&root, 6));
    let (mut store, epoch) = taken_over(&root, 6);
    save(&mut store, &epoch, 6, "after");
    drop(store);
    must_ok(set_newest_epoch_start_for_test(&root, lsn(9)));
    assert_eq!(
        refusal(&root),
        WalStoreError::LogEndsBeforeEpochStart {
            started_at: lsn(9),
            last_committed: Some(lsn(7)),
        }
    );
}

/// A recorded end, of the newest epoch or of the one before, shows what the log
/// has to hold. A wrong start beside it says nothing more, and the store opens.
#[test]
fn a_wrong_start_beside_a_recorded_end_does_not_close_the_store() {
    for closed in [false, true] {
        let root = temp_wal_dir(&format!("wrong-start-{closed}"));
        two_epochs(&root);
        let mut end = 6;
        if closed {
            let (mut store, epoch) = taken_over(&root, end);
            save(&mut store, &epoch, end, "closed");
            must_ok(store.close_epoch(epoch.epoch_id));
            end += 2;
        }
        must_ok(set_newest_epoch_start_for_test(&root, lsn(end + 3)));
        let (mut store, epoch) = taken_over(&root, end);
        assert_eq!(epoch.started_at_lsn, lsn(end));
        save(&mut store, &epoch, end, "after");
        drop(store);
        let report = must_ok(recover_filesystem_store(&root));
        assert_eq!(report.last_committed_lsn(), Some(lsn(end + 1)));
    }
}

#[test]
fn no_epoch_with_a_predecessor_starts_behind_the_end_of_the_log() {
    let root = temp_wal_dir("late-epoch");
    two_epochs(&root);
    let before = contents(&root);
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    let refused = |started_at| {
        Err(WalStoreError::WriterEpochStartsBehindLogEnd {
            started_at,
            log_end: lsn(6),
        })
    };
    assert_eq!(
        store.acquire_fresh_writer_epoch(lsn(7)).map(drop),
        refused(lsn(7))
    );
    assert!(!store.holds_writer_lease());
    assert_eq!(contents(&root), before);

    let idle = must_ok(store.acquire_fresh_writer_epoch(lsn(6)));
    must_ok(store.close_epoch(idle.epoch_id));
    let before = contents(&root);
    let request = |started_at_lsn| WriterEpochRequest {
        started_at_lsn,
        previous_epoch_id: Some(idle.epoch_id),
        ..writer_epoch_request()
    };
    assert_eq!(
        store.acquire_writer_epoch(request(lsn(7))).map(drop),
        refused(lsn(7))
    );
    assert!(!store.holds_writer_lease());
    assert_eq!(contents(&root), before);
    must_ok(store.acquire_writer_epoch(request(lsn(6))));
}

/// The ledger file is written when an epoch is admitted or closed, and the log
/// at every save. So a stop, or a loss, can leave any ledger of a store's
/// history beside any log of it. The store opens exactly when the log holds
/// every commit that was there when the ledger was written.
#[test]
fn a_store_opens_with_each_ledger_and_each_log_that_reaches_it() {
    let root = temp_wal_dir("history");
    let mut ledgers = Vec::new();
    let mut logs = vec![Vec::new()];
    let mut end = 0;
    let mut first = true;
    // The saves of each epoch, and whether its writer closes it.
    for (saves, closes) in [
        (0, false),
        (2, false),
        (0, false),
        (0, true),
        (1, true),
        (0, true),
        (0, false),
        (1, false),
        (1, true),
    ] {
        let (mut store, epoch) = taken_over(&root, end);
        assert!(first || epoch.previous_epoch_id.is_some());
        first = false;
        assert_eq!(epoch.started_at_lsn, lsn(end));
        ledgers.push((must_ok(fs::read(ledger_path(&root))), logs.len()));
        for _ in 0..saves {
            save(&mut store, &epoch, end, &format!("save-{end}"));
            end += 2;
            logs.push(segment_bytes(&root, FIRST));
        }
        // A takeover closes the epoch before it admits its own. A stop between
        // the two leaves the ledger that closing leaves.
        if closes {
            must_ok(store.close_epoch(epoch.epoch_id));
            ledgers.push((must_ok(fs::read(ledger_path(&root))), logs.len()));
        }
    }
    let root = temp_wal_dir("mixed");
    must_ok(fs::create_dir(root.join("segments")));
    for (ledger, known) in &ledgers {
        for (saves, log) in logs.iter().enumerate() {
            must_ok(fs::write(ledger_path(&root), ledger));
            put_segment(&root, FIRST, log);
            let context = format!("{saves} saves, and a ledger that knows {}", known - 1);
            // Commits of an epoch that the ledger never heard of are refused
            // as before. No stop leaves them: an epoch is in the ledger first.
            let opened = FilesystemWalStore::open(&root, FIRST).map(drop);
            if opened == Err(WalStoreError::UnknownPreviousWriterEpoch) {
                assert!(saves >= *known, "{context}");
                continue;
            }
            assert_eq!(opened.is_ok(), saves + 1 >= *known, "{context}: {opened:?}");
            if opened.is_err() {
                refusal(&root);
                continue;
            }
            let end = must_ok(u64::try_from(2 * saves));
            let (mut store, epoch) = taken_over(&root, end);
            save(&mut store, &epoch, end, "next");
            drop(store);
            let (_store, _) = taken_over(&root, end + 2);
            let report = must_ok(recover_filesystem_store(&root));
            assert_eq!(report.transactions.len(), saves + 1, "{context}");
        }
    }
}

/// Such a store holds everything, so it opens. No epoch can follow the one with
/// the wrong start: not from there, because the log ends before, and not from
/// the end of the log, because epochs do not go back.
#[test]
fn a_store_whose_idle_epoch_has_a_wrong_start_opens_and_takes_no_writer() {
    let root = temp_wal_dir("wrong-start");
    let (mut store, epoch) = taken_over(&root, 0);
    save(&mut store, &epoch, 0, "one");
    must_ok(store.close_epoch(epoch.epoch_id));
    drop(store);
    drop(taken_over(&root, 2));
    must_ok(set_newest_epoch_start_for_test(&root, lsn(9)));
    let before = contents(&root);
    for _ in 0..2 {
        let report = must_ok(recover_filesystem_store(&root));
        assert_eq!(report.transactions.len(), 1);
        let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
        assert_eq!(
            store.acquire_fresh_writer_epoch(lsn(2)).map(drop),
            Err(WalStoreError::WriterEpochStartsBehindLogEnd {
                started_at: lsn(9),
                log_end: lsn(2),
            })
        );
        assert!(!store.holds_writer_lease());
        assert_eq!(contents(&root), before);
    }
}

/// A writer that saves and closes its epoch while a reader reads makes the log
/// longer first. The reader has the ledger from before, so nothing is missing.
#[test]
fn a_reader_beside_a_writer_that_closes_reports_no_loss() {
    let root = temp_wal_dir("beside");
    let (mut store, epoch) = taken_over(&root, 0);
    save(&mut store, &epoch, 0, "one");
    let writer = || {
        save(&mut store, &epoch, 2, "two");
        must_ok(store.close_epoch(epoch.epoch_id));
    };
    assert_eq!(read_log_with_step_for_test(&root, FIRST, writer), Ok(2));
    let report = must_ok(recover_filesystem_store(&root));
    assert_eq!(report.transactions.len(), 2);
}

/// The segment of a store is gone after the reading began. What is left is a
/// whole log without a commit, and it is not the log of this store.
#[test]
fn a_segment_that_vanishes_while_the_log_is_read_is_missing() {
    let root = temp_wal_dir("vanishes");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_lease());
    let segment = canonical_segment_path(&root, FIRST);
    let aside = root.join("aside");
    let vanish = || must_ok(fs::rename(&segment, &aside));
    assert_eq!(
        read_log_with_step_for_test(&root, FIRST, vanish),
        Err(WalStoreError::SegmentMissing(FIRST))
    );
    must_ok(fs::rename(&aside, &segment));
    assert_eq!(read_log_with_step_for_test(&root, FIRST, || ()), Ok(0));
}

/// A lease without a store does not know of a store that is open without one.
/// Its recovery removes a last segment that keeps nothing. The other store then
/// does not take the rest for its log.
#[test]
fn a_store_whose_segment_a_recovery_removed_says_that_it_is_missing() {
    let root = temp_wal_dir("removed");
    let (mut store, epoch) = taken_over(&root, 0);
    save(&mut store, &epoch, 0, "one");
    must_ok(store.rotate_segment(epoch.epoch_id));
    let unfinished = save_in_epoch(epoch.epoch_id, SECOND, lsn(2), "two");
    must_ok(store.append_frame(epoch.epoch_id, unfinished.frames[0].clone()));
    drop(store);

    let other = must_ok(FilesystemWalStore::open(&root, SECOND));
    must_ok(other.recover());
    let mut lease = must_ok(FilesystemWriterLease::acquire(&root));
    must_ok(lease.recover_writable());
    assert!(!canonical_segment_path(&root, SECOND).exists());
    match other.recover() {
        Err(WalRecoveryError::Store(error)) => {
            assert_eq!(error, WalStoreError::SegmentMissing(SECOND));
        }
        answer => panic!("{answer:?}"),
    }
}
