// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A holder whose lease was taken over cannot replace what a later holder
//! wrote (flyingrobots/echo#1853).
//!
//! The takeover tests move the lock file of a live log, which nobody may do. It is the
//! only way to two holders at once.

use std::sync::mpsc;

use super::damaged_log_tests::{contents, save_in_epoch, segment_bytes, temp_wal_dir};
use super::*;

const FIRST: WalSegmentId = WalSegmentId::from_raw(1);
const SECOND: WalSegmentId = WalSegmentId::from_raw(2);

const fn lsn(raw: u64) -> Lsn {
    Lsn::from_raw(raw)
}

fn move_lock_away(root: &Path) {
    must_ok(fs::rename(
        root.join("writer-epoch.lock"),
        root.join("moved.lock"),
    ));
}

fn put_lock_back(root: &Path) {
    must_ok(fs::rename(
        root.join("moved.lock"),
        root.join("writer-epoch.lock"),
    ));
}

fn saves(root: &Path) -> usize {
    must_ok(recover_filesystem_store(root)).transactions.len()
}

/// One save in the first segment, and an unfinished one in `last`.
fn unfinished(root: &Path, last: WalSegmentId) {
    let mut store = must_ok(FilesystemWalStore::open(root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.append_transaction(save_in_epoch(epoch_id(), FIRST, lsn(0), "one")));
    if last == SECOND {
        must_ok(store.rotate_segment(epoch_id()));
    }
    let save = save_in_epoch(epoch_id(), last, lsn(2), "lost");
    must_ok(store.append_frame(epoch_id(), save.frames[0].clone()));
}

/// Another writer recovers the log, saves in `last` and stops. With
/// `unfinished` it stops in the middle of one more save.
fn save_beside(root: &Path, last: WalSegmentId, unfinished: bool) {
    let mut other = must_ok(FilesystemWalStore::open(root, last));
    must_ok(other.acquire_writer_lease());
    must_ok(must_ok(other.held_writer_lease()).recover_writable());
    let epoch = must_ok(other.acquire_fresh_writer_epoch(lsn(2))).epoch_id;
    must_ok(other.append_transaction(save_in_epoch(epoch, last, lsn(2), "two")));
    if unfinished {
        let next = save_in_epoch(epoch, last, lsn(4), "three");
        must_ok(other.append_frame(epoch, next.frames[0].clone()));
    }
}

#[test]
fn a_stalled_metadata_write_cannot_overwrite_a_third_holders_scratch() {
    for name in ["manifest.ecwal", "writer-epochs.ecwal"] {
        for back in [false, true] {
            let root = temp_wal_dir(&format!("metadata-{name}-{back}"));
            unfinished(&root, FIRST);
            let stalled = must_ok(FilesystemWriterLease::acquire(&root));
            move_lock_away(&root);
            {
                let mut writer = must_ok(FilesystemWalStore::open(&root, FIRST));
                must_ok(writer.acquire_writer_lease());
                must_ok(must_ok(writer.held_writer_lease()).recover_writable());
                let epoch = must_ok(writer.acquire_fresh_writer_epoch(lsn(2))).epoch_id;
                must_ok(writer.append_transaction(save_in_epoch(epoch, FIRST, lsn(2), "two")));
                must_ok(writer.publish_manifest(
                    epoch,
                    WalManifest {
                        manifest_digest: digest("two"),
                        last_committed_lsn: Some(lsn(3)),
                        last_commit_digest: None,
                        sealed_segment_count: 0,
                    },
                ));
            }
            let third = must_ok(FilesystemWriterLease::acquire(&root));
            let saved = must_ok(fs::read(root.join(name)));
            must_ok(third.replace_during_test(name, &saved, || {
                if back {
                    put_lock_back(&root);
                }
                assert_eq!(
                    stalled.replace_during_test(name, b"obsolete", || ()),
                    Err(WalStoreError::WriterEpochLeaseUnavailable)
                );
                assert_eq!(
                    must_ok(fs::read(root.join("writer-scratch").join(name))),
                    saved
                );
            }));
            assert_eq!(must_ok(fs::read(root.join(name))), saved);
            assert_eq!(saves(&root), 2);
        }
    }
}

#[test]
fn interrupted_rewrite_of_a_padded_segment_allows_the_next_lease() {
    use crate::causal_wal::{
        canonical_segment_path, truncate_filesystem_segments_failing_at_for_test,
    };

    let root = temp_wal_dir("padded");
    unfinished(&root, FIRST);
    let canonical = canonical_segment_path(&root, FIRST);
    let padded = canonical.with_file_name("segment-01.ecwal");
    must_ok(fs::rename(&canonical, &padded));
    let original = must_ok(fs::read(&padded));
    let saved = must_ok(recover_filesystem_store(&root)).transactions;
    assert_eq!(saved.len(), 1);

    // The first three steps preserve the tail. Stop at ScratchWritten, before publication.
    let (steps, result) = truncate_filesystem_segments_failing_at_for_test(&root, Some(lsn(1)), 4);
    assert_eq!(steps, 4);
    assert!(
        matches!(result, Err(WalStoreError::Io(message)) if message == "injected truncation fault")
    );
    assert_eq!(must_ok(fs::read(&padded)), original);
    let scratch = root.join("writer-scratch");
    let payload = || {
        must_ok(fs::read_dir(&scratch))
            .map(|entry| must_ok(entry).path())
            .filter(|path| path.extension() == Some(std::ffi::OsStr::new("ecwal")))
            .collect::<Vec<_>>()
    };
    let prepared = payload();
    assert_eq!(prepared.len(), 1);
    let kept = must_ok(fs::read(&prepared[0]));
    assert!(kept.len() < original.len());

    let next = FilesystemWriterLease::acquire(&root);
    assert!(
        next.is_ok(),
        "next lease refused: {:?}",
        next.as_ref().err()
    );
    let mut lease = must_ok(next);
    assert!(payload().is_empty());
    assert_eq!(must_ok(lease.recover_writable()).transactions, saved);
    assert_eq!(must_ok(fs::read(&padded)), kept);
    assert!(!must_ok(canonical.try_exists()));
    assert_eq!(must_ok(recover_filesystem_store(&root)).transactions, saved);
}

/// The review of flyingrobots/echo#1849 found this one. A recovery stalls
/// before it writes its scratch file. Another writer saves and stops, and a
/// third recovery has its scratch file ready. The first one goes on, and then
/// the third.
#[test]
fn a_stalled_recovery_does_not_change_the_scratch_file_of_a_later_one() {
    for restore in [None, Some(4), Some(5)] {
        resume_during_third_recovery(restore);
    }
}

fn resume_during_third_recovery(restore: Option<usize>) {
    let root = temp_wal_dir(&format!("stalled-{restore:?}"));
    unfinished(&root, FIRST);
    let (stalled, first_stalled) = mpsc::channel();
    let (go_on, first_goes_on) = mpsc::channel::<()>();
    let path = root.as_path();
    std::thread::scope(|scope| {
        let first = scope.spawn(move || {
            let lease = must_ok(FilesystemWriterLease::acquire(path));
            let mut step = 0;
            lease.recover_writable_with_steps_for_test(&mut |_| {
                // The removed bytes are written, named and synced. The scratch
                // file of the segment comes next.
                step += 1;
                if step == 3 {
                    must_ok(stalled.send(()));
                    must_ok(first_goes_on.recv());
                }
            })
        });
        must_ok(first_stalled.recv());
        move_lock_away(&root);
        save_beside(&root, FIRST, true);
        let saved = must_ok(recover_filesystem_store(&root)).transactions;
        assert_eq!(saved.len(), 2);
        let mut first = Some(first);
        let third = must_ok(FilesystemWriterLease::acquire(&root));
        // Step four writes the prepared segment. Step five has checked the
        // lease, so the third recovery can finish its rename even if the
        // original lock returns at that point.
        let mut step = 0;
        let report = third.recover_writable_with_steps_for_test(&mut |lease_checked| {
            step += 1;
            if step == restore.unwrap_or(5) {
                assert_eq!(lease_checked, step == 5);
                if let Some(first) = first.take() {
                    let scratch = root
                        .join("writer-scratch")
                        .join("segment-00000000000000000001.ecwal");
                    let prepared = must_ok(fs::read(&scratch));
                    if restore.is_some() {
                        put_lock_back(&root);
                    }
                    must_ok(go_on.send(()));
                    assert!(matches!(
                        must_ok(first.join()),
                        Err(WalRecoveryError::Store(
                            WalStoreError::WriterEpochLeaseUnavailable
                        ))
                    ));
                    assert_eq!(must_ok(fs::read(scratch)), prepared);
                }
            }
        });
        assert!(first.is_none());
        if restore == Some(4) {
            assert!(matches!(
                report,
                Err(WalRecoveryError::Store(
                    WalStoreError::WriterEpochLeaseUnavailable
                ))
            ));
        } else {
            assert_eq!(must_ok(report).transactions, saved);
        }
        drop(third);
        assert_eq!(must_ok(recover_filesystem_store(&root)).transactions, saved);
    });
}

/// The first recovery has a scratch file of its own, and its lock file is back
/// where it was. What it judged is old all the same.
#[test]
fn a_stalled_recovery_changes_nothing_after_its_lock_file_is_back() {
    for last in [FIRST, SECOND] {
        // At every step, up to the last one before the change.
        for stall_at in 0..5 {
            let root = temp_wal_dir(&format!("back-{}-{stall_at}", last.as_u64()));
            unfinished(&root, last);
            let lease = must_ok(FilesystemWriterLease::acquire(&root));
            let mut step = 0;
            let mut after = None;
            let answer = lease.recover_writable_with_steps_for_test(&mut |_| {
                if step == stall_at {
                    move_lock_away(&root);
                    save_beside(&root, last, false);
                    put_lock_back(&root);
                    after = Some(segment_bytes(&root, last));
                }
                step += 1;
            });
            let context = format!("segment {}, step {stall_at}", last.as_u64());
            assert!(answer.is_err(), "{context}: {answer:?}");
            assert_eq!(Some(segment_bytes(&root, last)), after, "{context}");
            drop(lease);
            assert_eq!(saves(&root), 2, "{context}");
        }
    }
}

/// A writer that was taken over tries every write of a store, with its lock
/// file away and with it back.
#[test]
fn a_writer_that_was_taken_over_replaces_nothing() {
    for back in [false, true] {
        for write in ["manifest", "ledger", "segment", "append"] {
            let root = temp_wal_dir(&format!("{write}-{back}"));
            let mut old = must_ok(FilesystemWalStore::open(&root, FIRST));
            must_ok(old.acquire_writer_epoch(writer_epoch_request()));
            must_ok(old.append_transaction(save_in_epoch(epoch_id(), FIRST, lsn(0), "one")));
            move_lock_away(&root);
            save_beside(&root, FIRST, false);
            if back {
                put_lock_back(&root);
            }
            let newer = contents(&root);
            let answer = match write {
                "manifest" => {
                    let manifest = WalManifest {
                        manifest_digest: digest("late"),
                        last_committed_lsn: Some(lsn(1)),
                        last_commit_digest: None,
                        sealed_segment_count: 1,
                    };
                    old.publish_manifest(epoch_id(), manifest)
                }
                "ledger" => old.close_epoch(epoch_id()),
                "segment" => old.rotate_segment(epoch_id()).map(drop),
                _ => old.append_transaction(save_in_epoch(epoch_id(), FIRST, lsn(2), "late")),
            };
            assert_eq!(
                answer,
                Err(WalStoreError::WriterEpochLeaseUnavailable),
                "{write}, back: {back}"
            );
            assert_eq!(contents(&root), newer, "{write}, back: {back}");
        }
    }
}

/// Every file below `directory`, without following a link.
fn files(directory: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    contents(directory)
        .into_iter()
        .filter_map(|(path, bytes)| Some((path, bytes?)))
        .collect()
}

/// Whoever takes a lease removes scratch, and removes only what a writer of
/// Echo can have made. A link in its place led the removal to the segments
/// and to the kept bytes.
#[cfg(unix)]
#[test]
fn the_next_lease_deletes_nothing_that_is_no_scratch_of_echo() {
    use std::os::unix::fs::symlink;
    for (name, at) in [
        ("writer-scratch", ""),
        ("segment-1.ecwal.rewrite-tmp", "segments"),
        ("other.rewrite-tmp", ""),
        (".manifest.ecwal.tmp", ""),
        (".writer-epochs.ecwal.tmp", ""),
    ] {
        let up = if at.is_empty() { "" } else { "../" };
        for case in ["segments", "removed", "outside", "nothing", "directory"] {
            let root = temp_wal_dir(&format!("{name}-{case}"));
            let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
            must_ok(store.acquire_writer_epoch(writer_epoch_request()));
            must_ok(store.append_transaction(save_in_epoch(epoch_id(), FIRST, lsn(0), "one")));
            drop(store);
            must_ok(fs::create_dir_all(root.join("removed")));
            must_ok(fs::write(root.join("removed/kept.bin"), b"kept"));
            let outside = temp_wal_dir(&format!("{name}-{case}-outside"));
            must_ok(fs::write(outside.join("other"), b"other"));

            let entry = root.join(at).join(name);
            if entry.exists() {
                must_ok(fs::rename(&entry, root.join("original-scratch")));
            }
            match case {
                "outside" => must_ok(symlink(&outside, &entry)),
                "directory" => {
                    must_ok(fs::create_dir_all(entry.join("sub")));
                    must_ok(fs::write(entry.join("note"), b"note"));
                }
                target => must_ok(symlink(format!("{up}{target}"), &entry)),
            }
            let before = [
                files(&root.join("removed")),
                BTreeMap::from([(PathBuf::new(), segment_bytes(&root, FIRST))]),
                files(&outside),
            ];
            for attempt in 0..2 {
                let context = format!("{name}, {case}, attempt {attempt}");
                let error = must_err(FilesystemWriterLease::acquire(&root), &context);
                assert!(error.to_string().contains(name), "{context}: {error}");
                let after = [
                    files(&root.join("removed")),
                    BTreeMap::from([(PathBuf::new(), segment_bytes(&root, FIRST))]),
                    files(&outside),
                ];
                assert_eq!(after, before, "{context}");
                assert!(entry.symlink_metadata().is_ok(), "{context}");
                assert!(case != "directory" || entry.join("note").exists());
            }
            must_ok(fs::rename(&entry, outside.join("moved")));
            must_ok(FilesystemWriterLease::acquire(&root));
            assert_eq!(saves(&root), 1);
        }
    }
    // A file is no scratch directory either.
    let root = temp_wal_dir("file");
    must_ok(fs::write(root.join("writer-scratch"), b"note"));
    let error = must_err(FilesystemWriterLease::acquire(&root), "a file");
    assert!(error.to_string().contains("writer-scratch"), "{error}");
    assert_eq!(must_ok(fs::read(root.join("writer-scratch"))), b"note");
}
