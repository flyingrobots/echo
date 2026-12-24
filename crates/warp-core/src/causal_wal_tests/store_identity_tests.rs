// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The name of a filesystem log (flyingrobots/echo#1847): it is given once,
//! and only to a log that is established to have none.

use super::damaged_log_tests::{contents, save_in_epoch, temp_wal_dir};
use super::*;
use crate::causal_wal::{
    read_filesystem_store_identity, FilesystemWalFaultPlan, FilesystemWalFaultTarget,
    WalStoreIdentity,
};
use crate::{StorageObservation, StorageObservationFailure};

const FIRST: WalSegmentId = WalSegmentId::from_raw(1);
const NAME: WalStoreIdentity = WalStoreIdentity::from_bytes([0xA1; 16]);
const OTHER: WalStoreIdentity = WalStoreIdentity::from_bytes([0xB2; 16]);

fn file(root: &Path) -> PathBuf {
    root.join("store-identity.ecwal")
}

fn temporary(root: &Path) -> PathBuf {
    root.join(".store-identity.ecwal.tmp")
}

/// A store that holds the lease of the log at `root`.
fn writer(root: &Path) -> FilesystemWalStore {
    let mut store = must_ok(FilesystemWalStore::open(root, FIRST));
    must_ok(store.acquire_writer_lease());
    store
}

/// A log with one save, and no name.
fn log_with_a_save(label: &str) -> PathBuf {
    let root = temp_wal_dir(label);
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    let epoch = must_ok(store.acquire_fresh_writer_epoch(Lsn::from_raw(0)));
    let save = save_in_epoch(epoch.epoch_id, FIRST, Lsn::from_raw(0), "one");
    must_ok(store.append_transaction(save));
    root
}

fn assert_named(root: &Path, name: WalStoreIdentity) {
    let found = read_filesystem_store_identity(root);
    assert_eq!(found, StorageObservation::Present(name));
}

/// Nobody can tell which log this is. No writer gets it, a store that has the
/// lease already does not name it, and it stays as it is.
fn assert_refused(root: &Path, not_read: bool) {
    let mut holder = {
        let name = file(root);
        let aside = root.join("aside");
        must_ok(fs::rename(&name, &aside));
        let holder = writer(root);
        must_ok(fs::rename(&aside, &name));
        holder
    };
    let before = entries(root);
    for _ in 0..2 {
        let found = read_filesystem_store_identity(root);
        match &found {
            StorageObservation::Indeterminate(StorageObservationFailure::NotRead(_)) => {
                assert!(not_read, "{found:?}");
            }
            StorageObservation::Indeterminate(_) => assert!(!not_read, "{found:?}"),
            _ => panic!("{found:?}"),
        }
        let mut store = must_ok(FilesystemWalStore::open(root, FIRST));
        let mut refusals = vec![
            store.acquire_writer_lease().map(drop),
            store.acquire_fresh_writer_epoch(Lsn::from_raw(0)).map(drop),
            holder.name_store(NAME),
            holder.name_store(OTHER),
        ];
        refusals.push(match FilesystemWriterLease::acquire(root) {
            Err(WalRecoveryError::Store(error)) => Err(error),
            other => panic!("{other:?}"),
        });
        for refused in refusals {
            assert!(
                matches!(refused, Err(WalStoreError::StoreIdentityNotEstablished(_))),
                "{refused:?}"
            );
        }
        assert_eq!(entries(root), before);
    }
}

/// [`contents`], for a log in which a name leads to nothing.
fn entries(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut found: Vec<_> = must_ok(fs::read_dir(root))
        .map(|entry| must_ok(entry).path())
        .map(|path| (path.clone(), fs::read(path).ok()))
        .collect();
    found.sort();
    found
}

#[test]
fn a_new_and_an_existing_log_get_a_name_once() {
    for root in [temp_wal_dir("new"), log_with_a_save("existing")] {
        let mut store = writer(&root);
        assert_eq!(store.store_identity(), StorageObservation::Absent);
        must_ok(store.name_store(NAME));
        assert_eq!(store.store_identity(), StorageObservation::Present(NAME));
        drop(store);
        let named = must_ok(fs::read(file(&root)));
        for _ in 0..2 {
            let mut store = writer(&root);
            assert_named(&root, NAME);
            must_ok(store.name_store(NAME));
            assert_eq!(
                store.name_store(OTHER),
                Err(WalStoreError::StoreIdentityMismatch {
                    expected: OTHER,
                    found: NAME
                })
            );
            drop(store);
            assert_eq!(must_ok(fs::read(file(&root))), named);
        }
    }
}

/// The name is not in the bytes of the log, so an existing one stays as it is.
#[test]
fn a_name_changes_no_other_file() {
    let root = log_with_a_save("others");
    let before = contents(&root);
    let mut store = writer(&root);
    must_ok(store.name_store(NAME));
    drop(store);
    let mut after = contents(&root);
    assert!(after.remove(&file(&root)).is_some());
    assert_eq!(after, before);
}

#[test]
fn a_damaged_name_is_not_replaced() {
    let root = log_with_a_save("damaged");
    let mut store = writer(&root);
    must_ok(store.name_store(NAME));
    drop(store);
    let whole = must_ok(fs::read(file(&root)));
    let cut = (0..whole.len()).map(|length| whole[..length].to_vec());
    let changed = (0..whole.len()).map(|at| {
        let mut changed = whole.clone();
        changed[at] ^= 0x10;
        changed
    });
    let longer = [&whole[..], b"x"].concat();
    for damaged in cut.chain(changed).chain([longer]) {
        must_ok(fs::write(file(&root), damaged));
        assert_refused(&root, false);
    }
    must_ok(fs::write(file(&root), &whole));
    must_ok(writer(&root).name_store(NAME));
}

/// An error is not an absence. When the name can be read again, it is the same.
#[test]
fn a_name_that_cannot_be_read_is_not_replaced() {
    let root = log_with_a_save("unreadable");
    let mut store = writer(&root);
    must_ok(store.name_store(NAME));
    drop(store);
    let kept = root.with_extension("kept");
    must_ok(fs::rename(file(&root), &kept));
    must_ok(fs::create_dir(file(&root)));
    assert_refused(&root, true);
    must_ok(fs::remove_dir(file(&root)));
    must_ok(fs::rename(&kept, file(&root)));
    must_ok(writer(&root).name_store(NAME));
}

/// The name is there, although nothing is found behind it.
#[cfg(unix)]
#[test]
fn a_link_that_leads_nowhere_is_not_an_absent_name() {
    let root = log_with_a_save("link");
    must_ok(std::os::unix::fs::symlink("nowhere", file(&root)));
    assert_refused(&root, true);
}

/// A stop before the rename leaves no name, whatever part of the file is
/// written, and the next writer gives one. A stop after it leaves the name.
#[test]
fn a_stop_while_the_name_is_written_leaves_it_or_none() {
    let root = log_with_a_save("stop");
    let whole = {
        let named = log_with_a_save("whole");
        must_ok(writer(&named).name_store(OTHER));
        must_ok(fs::read(file(&named)))
    };
    for written in 0..=whole.len() {
        must_ok(fs::write(temporary(&root), &whole[..written]));
        assert_eq!(
            read_filesystem_store_identity(&root),
            StorageObservation::Absent
        );
        let mut store = writer(&root);
        assert!(!temporary(&root).exists());
        must_ok(store.name_store(NAME));
        assert_named(&root, NAME);
        drop(store);
        must_ok(fs::remove_file(file(&root)));
    }
    must_ok(fs::write(file(&root), &whole));
    let mut store = writer(&root);
    must_err(store.name_store(NAME), "the log has the other name");
    must_ok(store.name_store(OTHER));
}

#[test]
fn a_name_that_was_not_written_is_absent_and_can_be_given_again() {
    let root = log_with_a_save("not-written");
    let mut store = writer(&root);
    must_ok(fs::create_dir(temporary(&root)));
    must_err(store.name_store(NAME), "the file cannot be written");
    assert_eq!(store.store_identity(), StorageObservation::Absent);
    must_ok(fs::remove_dir(temporary(&root)));
    must_ok(store.name_store(NAME));
    assert_named(&root, NAME);
}

/// The name is readable then, and a second sync could report a success that it
/// did not have. So it is written again as a new file.
#[cfg(unix)]
#[test]
fn a_name_whose_sync_failed_is_written_again() {
    use std::os::unix::fs::MetadataExt;
    let root = log_with_a_save("sync");
    let mut store = writer(&root);
    store.replace_fault_plan_for_test(FilesystemWalFaultPlan::fail_next(
        FilesystemWalFaultTarget::StoreIdentitySync,
    ));
    must_err(store.name_store(NAME), "the directory is not synced");
    assert_named(&root, NAME);
    let kept = root.with_extension("kept");
    must_ok(fs::hard_link(file(&root), &kept));
    let inode = |path: &Path| must_ok(fs::metadata(path)).ino();
    must_err(store.name_store(OTHER), "the log may have the first name");
    must_ok(store.name_store(NAME));
    assert_ne!(inode(&file(&root)), inode(&kept));
    let written = inode(&file(&root));
    must_ok(store.name_store(NAME));
    assert_eq!(inode(&file(&root)), written, "it is durable now");
}

#[test]
fn a_store_without_the_lease_names_nothing() {
    let root = log_with_a_save("no-lease");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    assert_eq!(
        store.name_store(NAME),
        Err(WalStoreError::WriterEpochLeaseUnavailable)
    );
    assert_eq!(store.store_identity(), StorageObservation::Absent);
}

/// The first writer found no name. Then its lock file was moved away, and
/// another one took the log over and named it.
#[test]
fn a_writer_whose_lease_was_taken_over_does_not_replace_the_name() {
    let root = log_with_a_save("taken-over");
    let lock = root.join("writer-epoch.lock");
    let moved = root.join("moved.lock");
    let mut late = writer(&root);
    must_ok(fs::rename(&lock, &moved));
    let mut current = writer(&root);
    let lost = Err(WalStoreError::WriterEpochLeaseUnavailable);
    assert_eq!(late.name_store(NAME), lost);
    assert_eq!(late.store_identity(), StorageObservation::Absent);
    must_ok(current.name_store(OTHER));
    drop(current);
    assert_eq!(late.name_store(NAME), lost);
    assert_named(&root, OTHER);
    // Its own lock file is back, so nothing but the name stops it.
    must_ok(fs::rename(&moved, &lock));
    must_err(late.name_store(NAME), "the log has a name now");
    assert_named(&root, OTHER);
}

/// Neither reading the name nor reading the log writes anything.
#[test]
fn reading_writes_nothing() {
    let root = log_with_a_save("read-only");
    must_ok(fs::write(temporary(&root), b"half"));
    let before = contents(&root);
    assert_eq!(
        read_filesystem_store_identity(&root),
        StorageObservation::Absent
    );
    must_ok(recover_filesystem_store(&root));
    let store = must_ok(FilesystemWalStore::open(&root, FIRST));
    assert_eq!(store.store_identity(), StorageObservation::Absent);
    must_ok(store.recover());
    assert_eq!(contents(&root), before);
    let nowhere = root.join("nowhere");
    assert_eq!(
        read_filesystem_store_identity(&nowhere),
        StorageObservation::Absent
    );
    assert!(!nowhere.exists());
}
