// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What recovery refuses, what it takes for a torn write, and what it keeps
//! of the bytes it removes (flyingrobots/echo#1788).

use super::*;
use crate::causal_wal::{
    canonical_segment_path, recover_wal_segment_bytes,
    truncate_filesystem_segments_failing_at_for_test,
};

/// The log in which a damaged length first lost history: a file aperture's
/// after three saves, undamaged. The runtime wrote it at 65b39de0a.
const THREE_SAVES: &[u8] = include_bytes!("../../tests/fixtures/causal-wal/three-saves.ecwal");

const FIRST: WalSegmentId = WalSegmentId::from_raw(1);
const SECOND: WalSegmentId = WalSegmentId::from_raw(2);
const FRAME: u8 = 1;
const COMMIT: u8 = 2;
/// The magic, the kind and the length in front of a record's payload.
const RECORD_HEADER: usize = 17;
const DIGEST: usize = 32;

/// A record as a test finds it: where it starts, its kind and its end.
#[derive(Clone, Copy, Debug)]
struct Record {
    start: usize,
    kind: u8,
    end: usize,
}

/// The records of an undamaged segment.
fn records(bytes: &[u8]) -> Vec<Record> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        assert_eq!(&bytes[start..start + 8], b"ECWALR1!");
        let end = start + RECORD_HEADER + stored_length(bytes, start) + DIGEST;
        found.push(Record {
            start,
            kind: bytes[start + 8],
            end,
        });
        start = end;
    }
    found
}

fn stored_length(bytes: &[u8], record: usize) -> usize {
    let length = must_some(bytes[record + 9..].first_chunk());
    must_ok(usize::try_from(u64::from_le_bytes(*length)))
}

fn flipped(bytes: &[u8], at: usize, bit: usize) -> Vec<u8> {
    let mut damaged = bytes.to_vec();
    damaged[at + bit / 8] ^= 1 << (bit % 8);
    damaged
}

/// Every file and directory below `directory`, with what each file holds.
fn contents(directory: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in must_ok(fs::read_dir(directory)) {
        let path = must_ok(entry).path();
        if path.is_dir() {
            found.extend(contents(&path));
            found.insert(path, None);
        } else {
            let bytes = must_ok(fs::read(&path));
            found.insert(path, Some(bytes));
        }
    }
    found
}

/// A log directory that holds `segments` and nothing else.
fn log_of(label: &str, segments: &[&[u8]]) -> PathBuf {
    let root = temp_wal_dir(label);
    must_ok(fs::create_dir(root.join("segments")));
    for (id, bytes) in (1..).zip(segments) {
        put_segment(&root, WalSegmentId::from_raw(id), bytes);
    }
    root
}

fn put_segment(root: &Path, segment: WalSegmentId, bytes: &[u8]) {
    must_ok(fs::write(canonical_segment_path(root, segment), bytes));
}

fn segment_bytes(root: &Path, segment: WalSegmentId) -> Vec<u8> {
    must_ok(fs::read(canonical_segment_path(root, segment)))
}

/// What a refused log says. Every way in refuses it, twice, with the same
/// answer, and leaves the directory byte for byte as it was.
fn refusal(root: &Path, context: &str) -> (WalSegmentId, u64, WalSegmentDamage) {
    let before = contents(root);
    let mut answers = Vec::new();
    for mode in [RecoveryAccessMode::ReadOnly, RecoveryAccessMode::Writable].repeat(2) {
        match recover_filesystem_store(root, mode) {
            Err(WalRecoveryError::Store(error)) => answers.push(error),
            other => panic!("{context}: {mode:?} recovery answered {other:?}"),
        }
        assert_eq!(contents(root), before, "{context}: {mode:?} changed it");
    }
    match FilesystemWalStore::open(root, FIRST) {
        Err(error) => answers.push(error),
        Ok(_) => panic!("{context}: a store opened"),
    }
    assert_eq!(contents(root), before, "{context}: opening changed it");
    answers.dedup();
    assert_eq!(answers.len(), 1, "{context}: {answers:?}");
    match answers.remove(0) {
        WalStoreError::DamagedSegment {
            segment_id,
            offset,
            damage,
        } => (segment_id, offset, damage),
        other => panic!("{context}: {other:?}"),
    }
}

fn at(offset: usize) -> u64 {
    must_ok(u64::try_from(offset))
}

/// Writable recovery of a log with a torn last write.
fn recovered(root: &Path, context: &str) -> RecoveryScanReport {
    match recover_filesystem_store(root, RecoveryAccessMode::Writable) {
        Ok(report) => report,
        Err(error) => panic!("{context}: {error}"),
    }
}

/// What recovery kept of the bytes it removed, by file name.
fn kept_tails(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let directory = root.join("removed");
    if !directory.exists() {
        return BTreeMap::new();
    }
    contents(&directory)
        .into_iter()
        .map(|(path, bytes)| {
            let name = must_some(path.file_name()).to_string_lossy().into_owned();
            (name, must_some(bytes))
        })
        .collect()
}

fn tail_name(segment: WalSegmentId, offset: usize, bytes: &[u8]) -> String {
    format!(
        "segment-{:020}-at-{offset}-{}.bin",
        segment.as_u64(),
        blake3::hash(bytes).to_hex()
    )
}

/// The bytes of a segment written by a store.
fn written(label: &str, write: impl FnOnce(&mut FilesystemWalStore)) -> Vec<u8> {
    let root = temp_wal_dir(label);
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    write(&mut store);
    segment_bytes(&root, FIRST)
}

/// Two committed transactions.
fn two_transactions() -> Vec<u8> {
    written("damage-two", |store| {
        for (label, lsn) in [("damage-first", 0), ("damage-second", 2)] {
            must_ok(
                store.append_transaction(durable_submission_transaction(label, Lsn::from_raw(lsn))),
            );
        }
    })
}

/// One committed transaction and one intact frame without a commit.
fn a_transaction_and_a_frame() -> Vec<u8> {
    written("damage-frame", |store| {
        must_ok(store.append_transaction(durable_submission_transaction(
            "damage-first",
            Lsn::from_raw(0),
        )));
        let next = durable_submission_transaction("damage-second", Lsn::from_raw(2));
        must_ok(store.append_uncommitted_frame(epoch_id(), next.frames[0].clone()));
    })
}

/// Two segments of one log, with one committed transaction in each.
fn two_segments() -> (Vec<u8>, Vec<u8>) {
    let root = temp_wal_dir("damage-rotated");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    must_ok(store.rotate_segment(epoch_id()));
    must_ok(store.append_transaction(submission_transaction_in_segment(
        SECOND,
        "damage-second",
        Lsn::from_raw(2),
    )));
    (segment_bytes(&root, FIRST), segment_bytes(&root, SECOND))
}

/// A transaction whose last frame retains `envelope`.
fn transaction_with_envelope(
    label: &str,
    first_lsn: Lsn,
    envelope: Vec<u8>,
) -> WalCommittedTransaction {
    let acceptance = submission_acceptance(label);
    let material = WalSubmissionEnvelopeRecord {
        submission_id: acceptance.submission_id,
        canonical_envelope_digest: acceptance.canonical_envelope_digest,
        submission_generation: 1,
        head_key: head(7, worldline(6)),
        retained_envelope_bytes: envelope,
    };
    must_ok(build_submission_acceptance_with_material_transaction(
        builder(
            transaction_id(&format!("tx:submission:{label}")),
            first_lsn,
            WalAppendAuthority::SubmissionIntake,
            WalTransactionKind::SubmissionIntake,
        ),
        acceptance,
        material,
        vec![frontier(
            AffectedFrontierKind::SubmissionQueue,
            &format!("queue:{label}:before"),
            &format!("queue:{label}:after"),
        )],
    ))
}

#[test]
fn the_observed_damage_is_refused() {
    assert_eq!(THREE_SAVES.len(), 27_944);
    let root = log_of("damage-observed", &[THREE_SAVES]);
    let whole = must_ok(recover_filesystem_store(
        &root,
        RecoveryAccessMode::ReadOnly,
    ));
    assert_eq!(whole.tail_posture, RecoveryTailPosture::Clean);
    assert_eq!(
        whole.transactions.len(),
        7,
        "an installation and three saves"
    );

    let hit = must_some(
        records(THREE_SAVES)
            .into_iter()
            .find(|record| record.end > 3405),
    );
    assert_eq!((hit.start, hit.kind), (3394, FRAME));
    assert_eq!(3405 - hit.start - 9, 2, "the third byte of the length");
    put_segment(&root, FIRST, &flipped(THREE_SAVES, 3405, 0));
    let (segment, offset, damage) = refusal(&root, "the observed damage");
    assert_eq!((segment, offset), (FIRST, at(hit.start)));
    assert_eq!(
        damage,
        WalSegmentDamage::FrameLengthMismatch {
            stored: 311 + (1 << 16)
        }
    );
    let text = must_err(
        recover_filesystem_store(&root, RecoveryAccessMode::Writable),
        "refused above",
    )
    .to_string();
    assert!(
        text.contains(&format!("WAL segment 1 is damaged at byte {offset}")),
        "{text}"
    );
    assert!(
        text.contains("the record's length, 65847, is not the length of the frame inside it"),
        "{text}"
    );
}

/// Each length of two logs is damaged in each of its bits: of frames and
/// commits, in the middle and at the end. The observed frame, the first
/// commit, the last frame and the last commit are damaged on disk too.
#[test]
fn a_length_damaged_in_any_bit_is_refused() {
    let root = log_of("damage-lengths", &[THREE_SAVES]);
    let last_is_a_frame = a_transaction_and_a_frame();
    for segment in [THREE_SAVES, &last_is_a_frame] {
        let found = records(segment);
        for (index, record) in found.iter().enumerate() {
            for bit in 0..64 {
                let damaged = flipped(segment, record.start + 9, bit);
                let context = format!("bit {bit} of the length of {record:?}");
                let (offset, damage) = if [1, 3, found.len() - 2, found.len() - 1].contains(&index)
                {
                    put_segment(&root, FIRST, &damaged);
                    let (_, offset, damage) = refusal(&root, &context);
                    (offset, damage)
                } else {
                    match recover_wal_segment_bytes(FIRST, &damaged, RecoveryAccessMode::Writable) {
                        Err(WalRecoveryError::Store(WalStoreError::DamagedSegment {
                            offset,
                            damage,
                            ..
                        })) => (offset, damage),
                        other => panic!("{context}: {other:?}"),
                    }
                };
                assert_eq!(offset, at(record.start), "{context}");
                let fits =
                    |length: usize| record.start + RECORD_HEADER + length + DIGEST <= segment.len();
                let length = stored_length(segment, record.start) ^ (1_usize << bit);
                let expected = match damage {
                    WalSegmentDamage::ImpossibleRecordLength { .. } => {
                        record.kind == COMMIT || length < 279 || bit == 63
                    }
                    WalSegmentDamage::RecordDigestMismatch => {
                        record.kind == FRAME && bit != 63 && fits(length)
                    }
                    WalSegmentDamage::FrameLengthMismatch { .. } => {
                        record.kind == FRAME && bit != 63 && !fits(length)
                    }
                    _ => false,
                };
                assert!(expected, "{context}: {damage:?}");
            }
        }
    }
}

#[test]
fn a_length_no_record_can_have_is_refused() {
    let whole = a_transaction_and_a_frame();
    let root = log_of("damage-impossible", &[]);
    for record in records(&whole) {
        for length in [
            u64::MAX,
            u64::MAX - 48,
            1 << 63,
            (1 << 63) - 1,
            (1 << 63) - 49,
            278,
            0,
        ] {
            let mut damaged = whole.clone();
            damaged[record.start + 9..record.start + 17].copy_from_slice(&length.to_le_bytes());
            put_segment(&root, FIRST, &damaged);
            let context = format!("length {length} at {record:?}");
            assert_eq!(refusal(&root, &context).1, at(record.start), "{context}");
        }
    }
}

/// One flipped bit anywhere in a log whose last record is a commit, and in
/// one whose last record is a frame.
#[test]
fn a_bit_flipped_anywhere_is_refused() {
    for whole in [two_transactions(), a_transaction_and_a_frame()] {
        for bit in 0..whole.len() * 8 {
            let damaged = flipped(&whole, 0, bit);
            for mode in [RecoveryAccessMode::ReadOnly, RecoveryAccessMode::Writable] {
                let recovery = recover_wal_segment_bytes(FIRST, &damaged, mode);
                assert!(
                    matches!(
                        recovery,
                        Err(WalRecoveryError::Store(
                            WalStoreError::DamagedSegment { .. }
                        ))
                    ),
                    "bit {bit}: {recovery:?}"
                );
            }
        }
    }
}

#[test]
fn a_damaged_digest_of_the_last_commit_is_refused() {
    let whole = two_transactions();
    let last = must_some(records(&whole).pop());
    assert_eq!((last.kind, last.end), (COMMIT, whole.len()));
    let root = log_of("damage-digest", &[]);
    for byte in last.end - DIGEST..last.end {
        put_segment(&root, FIRST, &flipped(&whole, byte, 5));
        assert_eq!(
            refusal(&root, "a damaged digest"),
            (
                FIRST,
                at(last.start),
                WalSegmentDamage::RecordDigestMismatch
            )
        );
    }
}

/// The last transaction was never committed: its write stopped at each byte
/// in turn. The transaction before it stays, and what goes is kept.
#[test]
fn a_write_torn_at_any_byte_is_recovered_and_its_bytes_are_kept() {
    let whole = two_transactions();
    let first_commit = must_some(
        records(&whole)
            .into_iter()
            .find(|record| record.kind == COMMIT),
    );
    let recover_cut = |cut: usize| {
        let context = format!("cut at {cut}");
        let root = log_of("damage-torn", &[&whole[..cut]]);
        let before = contents(&root);
        let read_only = must_ok(recover_filesystem_store(
            &root,
            RecoveryAccessMode::ReadOnly,
        ));
        assert_eq!(read_only.transactions.len(), 1, "{context}");
        assert_eq!(contents(&root), before, "{context}: a reader changed it");

        let report = recovered(&root, &context);
        assert_eq!(report.transactions, read_only.transactions, "{context}");
        assert_eq!(
            segment_bytes(&root, FIRST),
            &whole[..first_commit.end],
            "{context}"
        );
        let removed = &whole[first_commit.end..cut];
        let kept = kept_tails(&root);
        if removed.is_empty() {
            assert_eq!(report.tail_posture, RecoveryTailPosture::Clean);
            assert!(kept.is_empty(), "{context}");
        } else {
            assert_eq!(
                report.tail_posture,
                RecoveryTailPosture::TruncatedAfter(Lsn::from_raw(1)),
                "{context}"
            );
            let name = tail_name(FIRST, first_commit.end, removed);
            assert_eq!(
                kept,
                BTreeMap::from([(name, removed.to_vec())]),
                "{context}"
            );
        }
        let settled = contents(&root);
        let again = recovered(&root, &context);
        assert_eq!(again.tail_posture, RecoveryTailPosture::Clean, "{context}");
        assert_eq!(contents(&root), settled, "{context}: again");
        must_ok(fs::remove_dir_all(root));
    };
    // Each recovery waits for storage several times, so they share the wait.
    let cuts: Vec<_> = (first_commit.end..whole.len()).collect();
    std::thread::scope(|scope| {
        for some in cuts.chunks(cuts.len().div_ceil(16)) {
            scope.spawn(|| some.iter().copied().for_each(&recover_cut));
        }
    });
}

/// An incomplete record is torn only if what is there of it is what a writer
/// writes. Its header and the header of the frame inside it can be checked.
#[test]
fn an_incomplete_frame_with_a_damaged_header_is_refused() {
    let whole = a_transaction_and_a_frame();
    let last = must_some(records(&whole).pop());
    let frame_header = last.start..last.start + RECORD_HEADER + 265;
    let cut = &whole[..last.end - 1];
    assert!(recover_wal_segment_bytes(FIRST, cut, RecoveryAccessMode::ReadOnly).is_ok());
    for bit in frame_header.start * 8..frame_header.end * 8 {
        let damaged = flipped(cut, 0, bit);
        let recovery = recover_wal_segment_bytes(FIRST, &damaged, RecoveryAccessMode::Writable);
        assert!(
            matches!(
                recovery,
                Err(WalRecoveryError::Store(WalStoreError::DamagedSegment { offset, .. }))
                    if offset == at(last.start)
            ),
            "bit {bit}: {recovery:?}"
        );
    }
    // The payload's length is stored a third time, in front of the payload.
    let repeated = frame_header.end + 2;
    for bit in 0..64 {
        let damaged = flipped(cut, repeated, bit);
        assert!(
            recover_wal_segment_bytes(FIRST, &damaged, RecoveryAccessMode::Writable).is_err(),
            "bit {bit}"
        );
    }
}

/// A saved payload can hold records: a copy of this log, or another log whose
/// first writer epoch has the same ID and whose positions are later. The
/// header of the frame says how far its payload reaches, so they are payload.
#[test]
fn a_torn_frame_that_holds_records_is_torn() {
    let first = |store: &mut FilesystemWalStore| {
        must_ok(store.append_transaction(durable_submission_transaction(
            "damage-first",
            Lsn::from_raw(0),
        )));
    };
    let kept = written("damage-copied", first);
    let later_log = written("damage-later-log", |store| {
        for lsn in [0, 2, 4, 6] {
            must_ok(store.append_transaction(durable_submission_transaction(
                &format!("damage-other-{lsn}"),
                Lsn::from_raw(lsn),
            )));
        }
    });
    let started_records = later_log[..RECORD_HEADER + 265].repeat(200);
    for payload in [&kept, &later_log, &started_records] {
        let whole = written("damage-copy", |store| {
            first(store);
            must_ok(store.append_transaction(transaction_with_envelope(
                "damage-copy",
                Lsn::from_raw(2),
                payload.clone(),
            )));
        });
        let found = records(&whole);
        let frame = found[found.len() - 2];
        for cut in [
            frame.end - 1,
            frame.end - DIGEST - 4,
            frame.end - DIGEST - 5,
        ] {
            let root = log_of("damage-copy-log", &[&whole[..cut]]);
            assert_eq!(recovered(&root, "a torn copy").transactions.len(), 1);
            assert_eq!(segment_bytes(&root, FIRST), kept);
        }
    }
}

/// The first bytes of a record that hold a frame's segment and LSN.
const FRAME_PLACE_END: usize = RECORD_HEADER + 2 + 32 + 8 + 8;

/// The segment before the last lost its last transactions, exactly between
/// two of them. The last one holds a single frame, and it names its position,
/// whether it is whole or torn.
#[test]
fn a_torn_frame_that_does_not_follow_the_segment_before_it_is_refused() {
    let root = temp_wal_dir("damage-gap");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    for (label, lsn) in [("damage-first", 0), ("damage-second", 2)] {
        must_ok(
            store.append_transaction(durable_submission_transaction(label, Lsn::from_raw(lsn))),
        );
    }
    must_ok(store.rotate_segment(epoch_id()));
    let next = submission_transaction_in_segment(SECOND, "damage-third", Lsn::from_raw(4));
    must_ok(store.append_uncommitted_frame(epoch_id(), next.frames[0].clone()));
    drop(store);
    let first = segment_bytes(&root, FIRST);
    let frame = segment_bytes(&root, SECOND);
    let first_end = must_some(records(&first).into_iter().find(|it| it.kind == COMMIT)).end;

    let root = log_of("damage-gap-log", &[&first, &frame]);
    for cut in FRAME_PLACE_END..=frame.len() {
        put_segment(&root, SECOND, &frame[..cut]);
        for (end, expected) in [(first_end, 2), (0, 0)] {
            put_segment(&root, FIRST, &first[..end]);
            assert_eq!(
                refusal(&root, &format!("frame cut at {cut}, segment at {end}")),
                (
                    FIRST,
                    at(end),
                    WalSegmentDamage::NextSegmentDoesNotFollow {
                        expected: Lsn::from_raw(expected),
                        actual: Lsn::from_raw(4),
                    }
                )
            );
        }
        put_segment(&root, FIRST, &first);
        let report = must_ok(recover_filesystem_store(
            &root,
            RecoveryAccessMode::ReadOnly,
        ));
        assert_eq!(report.transactions.len(), 2, "frame cut at {cut}");
    }
    // One byte less, and nothing names the position. The documentation names
    // this loss.
    put_segment(&root, FIRST, &first[..first_end]);
    put_segment(&root, SECOND, &frame[..FRAME_PLACE_END - 1]);
    assert_eq!(recovered(&root, "no position").transactions.len(), 1);
}

/// The same inside one segment: whole records are gone in front of the torn
/// one.
#[test]
fn a_torn_record_that_does_not_follow_its_segment_is_refused() {
    let whole = written("damage-inner-gap", |store| {
        for (label, lsn) in [
            ("damage-first", 0),
            ("damage-second", 2),
            ("damage-third", 4),
        ] {
            must_ok(
                store.append_transaction(durable_submission_transaction(label, Lsn::from_raw(lsn))),
            );
        }
    });
    let found = records(&whole);
    let kinds: Vec<_> = found.iter().map(|record| record.kind).collect();
    assert_eq!(kinds, [FRAME, FRAME, COMMIT].repeat(3));
    let root = log_of("damage-inner-gap-log", &[]);
    let refused = |kept: usize, torn: Record, len: usize| {
        let start = if kept == 0 { 0 } else { found[kept - 1].end };
        let bytes = [&whole[..start], &whole[torn.start..torn.start + len]].concat();
        put_segment(&root, FIRST, &bytes);
        let (segment, offset, damage) = refusal(&root, &format!("{kept} records, {torn:?}, {len}"));
        assert_eq!((segment, offset), (FIRST, at(start)));
        damage
    };
    let short = |record: Record| record.end - record.start - 1;

    // A frame behind the first transaction, which is not the next one.
    for torn in [found[4], found[6]] {
        for len in [FRAME_PLACE_END, short(torn)] {
            assert_eq!(
                refused(3, torn, len),
                WalSegmentDamage::IncompleteRecordDoesNotFollow
            );
        }
    }
    // The same frame again.
    assert_eq!(
        refused(1, found[0], short(found[0])),
        WalSegmentDamage::IncompleteRecordDoesNotFollow
    );
    // A commit without a frame of its own, and one that lacks its last frame.
    let last_lsn_end = RECORD_HEADER + 32 + 32 + 1 + 8 + 8;
    for (kept, len) in [
        (3, RECORD_HEADER),
        (3, short(found[5])),
        (4, last_lsn_end),
        (4, short(found[5])),
    ] {
        assert_eq!(
            refused(kept, found[5], len),
            WalSegmentDamage::IncompleteRecordDoesNotFollow
        );
    }
    // Nothing is left but a frame that is not the log's first, torn or whole.
    for len in [FRAME_PLACE_END, short(found[3]), short(found[3]) + 1] {
        assert_eq!(
            refused(0, found[3], len),
            WalSegmentDamage::FirstRecordsMissing {
                actual: Lsn::from_raw(2)
            }
        );
    }
}

#[test]
fn a_torn_frame_of_another_segment_is_refused() {
    let (first, second) = two_segments();
    let frame = records(&second)[0];
    let root = log_of(
        "damage-foreign-torn",
        &[&[&first[..], &second[..frame.end - 1]].concat()],
    );
    assert_eq!(
        refusal(&root, "a frame of segment 2 in segment 1"),
        (
            FIRST,
            at(first.len()),
            WalSegmentDamage::FrameOfAnotherSegment(SECOND)
        )
    );
}

/// A later segment makes a torn one a damaged one. So a store that cannot
/// start its segment creates nothing.
#[test]
fn opening_judges_the_log_before_it_starts_a_segment() {
    let root = temp_wal_dir("damage-open-next");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    let clean = segment_bytes(&root, FIRST);
    let next = durable_submission_transaction("damage-second", Lsn::from_raw(2));
    must_ok(store.append_uncommitted_frame(epoch_id(), next.frames[0].clone()));
    drop(store);
    let whole = segment_bytes(&root, FIRST);
    let refused = |root: &Path, id| {
        let before = contents(root);
        let error = must_err(FilesystemWalStore::open(root, id), "a new segment");
        assert_eq!(contents(root), before, "{error}");
        assert_eq!(must_err(FilesystemWalStore::open(root, id), "again"), error);
        error
    };

    for tail in [&whole[..], &whole[..whole.len() - 1]] {
        put_segment(&root, FIRST, tail);
        assert_eq!(
            refused(&root, SECOND),
            WalStoreError::SegmentHasUncommittedTail(FIRST)
        );
    }
    put_segment(&root, FIRST, &flipped(&clean, 9, 40));
    let error = refused(&root, SECOND);
    assert!(
        matches!(error, WalStoreError::DamagedSegment { offset: 0, .. }),
        "{error}"
    );
    put_segment(&root, FIRST, &clean);
    let third = WalSegmentId::from_raw(3);
    let gap = |expected, actual| WalStoreError::SegmentGap { expected, actual };
    assert_eq!(refused(&root, third), gap(SECOND, third));
    let empty = temp_wal_dir("damage-open-empty");
    assert_eq!(refused(&empty, SECOND), gap(FIRST, SECOND));

    must_ok(FilesystemWalStore::open(&root, SECOND));
    assert_eq!(segment_bytes(&root, SECOND), b"");
}

/// A commit is gone from the middle, exactly from one record's end to the
/// next. Every record that is left is intact.
#[test]
fn a_frame_without_its_commit_before_later_history_is_refused() {
    let whole = two_transactions();
    let found = records(&whole);
    let commit = must_some(found.iter().find(|record| record.kind == COMMIT));
    let without = [&whole[..commit.start], &whole[commit.end..]].concat();
    let root = log_of("damage-no-commit", &[&without]);
    assert_eq!(
        refusal(&root, "a lost commit"),
        (
            FIRST,
            0,
            WalSegmentDamage::UncommittedFrameBeforeLaterHistory {
                lsn: Lsn::from_raw(0)
            }
        )
    );
}

#[test]
fn damage_in_a_segment_before_the_last_is_refused() {
    let (first, second) = two_segments();
    let root = log_of("damage-sealed", &[&first, &second]);
    assert_eq!(recovered(&root, "undamaged").transactions.len(), 2);
    for record in records(&first) {
        for bit in 0..64 {
            put_segment(&root, FIRST, &flipped(&first, record.start + 9, bit));
            let context = format!("bit {bit} of the length of {record:?}");
            let (segment, offset, _) = refusal(&root, &context);
            assert_eq!((segment, offset), (FIRST, at(record.start)), "{context}");
        }
        for byte in [record.start + RECORD_HEADER, record.end - DIGEST - 1] {
            put_segment(&root, FIRST, &flipped(&first, byte, 3));
            assert_eq!(
                refusal(&root, "a damaged body"),
                (
                    FIRST,
                    at(record.start),
                    WalSegmentDamage::RecordDigestMismatch
                )
            );
        }
    }
    for cut in 0..first.len() {
        put_segment(&root, FIRST, &first[..cut]);
        let (segment, offset, damage) = refusal(&root, &format!("cut at {cut}"));
        assert_eq!(segment, FIRST, "cut at {cut}");
        assert!(offset <= at(cut), "cut at {cut}");
        assert!(
            matches!(
                (cut, damage),
                (0, WalSegmentDamage::NextSegmentDoesNotFollow { .. })
                    | (
                        1..,
                        WalSegmentDamage::IncompleteRecordBeforeLaterSegment
                            | WalSegmentDamage::UncommittedFrameBeforeLaterHistory { .. }
                    )
            ),
            "cut at {cut}"
        );
    }
}

/// The last segment was just started and holds nothing, so nothing in it
/// names what the one before it held. Only a cut between two transactions
/// passes.
#[test]
fn a_cut_before_an_empty_last_segment_is_refused_except_between_transactions() {
    let first = two_transactions();
    let ends: Vec<_> = records(&first)
        .iter()
        .filter(|record| record.kind == COMMIT)
        .map(|record| record.end)
        .collect();
    let root = log_of("damage-sealed-empty", &[&first, &[]]);
    for cut in 0..first.len() {
        put_segment(&root, FIRST, &first[..cut]);
        if cut == 0 || ends.contains(&cut) {
            let report = must_ok(recover_filesystem_store(
                &root,
                RecoveryAccessMode::ReadOnly,
            ));
            assert_eq!(report.tail_posture, RecoveryTailPosture::Clean, "{cut}");
        } else {
            assert_eq!(refusal(&root, &format!("cut at {cut}")).0, FIRST);
        }
    }
}

#[test]
fn a_segment_that_holds_another_ones_frames_is_refused() {
    let (first, second) = two_segments();
    let root = log_of("damage-swapped", &[&second, &first]);
    assert_eq!(
        refusal(&root, "swapped segments"),
        (FIRST, 0, WalSegmentDamage::FrameOfAnotherSegment(SECOND))
    );
}

#[test]
fn opening_puts_no_new_segment_in_the_place_of_a_lost_one() {
    let (_, second) = two_segments();
    let root = log_of("damage-lost-first", &[]);
    put_segment(&root, SECOND, &second);
    let before = contents(&root);
    let error = must_err(FilesystemWalStore::open(&root, FIRST), "a lost segment");
    assert_eq!(
        error,
        WalStoreError::SegmentGap {
            expected: FIRST,
            actual: SECOND
        }
    );
    assert_eq!(contents(&root), before);
}

#[test]
fn no_writer_appends_to_a_segment_before_the_last() {
    let root = temp_wal_dir("damage-early-writer");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.rotate_segment(epoch_id()));
    drop(store);
    let mut early = must_ok(FilesystemWalStore::open(&root, FIRST));
    let refused = Err(WalStoreError::SegmentMismatch {
        expected: SECOND,
        actual: FIRST,
    });
    assert_eq!(early.acquire_writer_lease(), refused);
    assert_eq!(
        early.acquire_fresh_writer_epoch(Lsn::from_raw(0)).map(drop),
        refused
    );
    let mut last = must_ok(FilesystemWalStore::open(&root, SECOND));
    must_ok(last.acquire_writer_lease());
}

/// Two crashes leave two tails at one offset. Neither replaces the other,
/// and the first one again is the same file again.
#[test]
fn a_second_torn_tail_does_not_replace_the_first() {
    let whole = a_transaction_and_a_frame();
    let last = must_some(records(&whole).pop());
    let root = log_of("damage-second-tail", &[]);
    let longer = &whole[last.start..last.end - 1];
    let shorter = &whole[last.start..last.end - 200];
    for tail in [longer, shorter, longer] {
        let torn = [&whole[..last.start], tail].concat();
        put_segment(&root, FIRST, &torn);
        recovered(&root, "a torn tail");
    }
    let expected = [longer, shorter]
        .map(|tail| (tail_name(FIRST, last.start, tail), tail.to_vec()))
        .into();
    assert_eq!(kept_tails(&root), expected);
}

/// Recovery stops at each of its steps. Until the removed bytes have their
/// name in the `removed` directory, the segment holds them.
#[test]
fn removed_bytes_are_kept_before_the_segment_is_cut() {
    let (first_sealed, _) = two_segments();
    let whole = a_transaction_and_a_frame();
    let last = must_some(records(&whole).pop());
    let one_segment = vec![whole[..last.end - 1].to_vec()];
    // The second segment holds nothing but a torn frame, so it is removed.
    let frame = uncommitted_tick_frame_in_segment(SECOND, "damage-tail", Lsn::from_raw(2));
    let root = temp_wal_dir("damage-second-segment");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.rotate_segment(epoch_id()));
    must_ok(store.append_uncommitted_frame(epoch_id(), frame));
    let tail = segment_bytes(&root, SECOND);
    let removed_segment = vec![first_sealed, tail[..tail.len() - 1].to_vec()];

    for (segments, torn, from) in [
        (one_segment, FIRST, last.start),
        (removed_segment, SECOND, 0),
    ] {
        let segments: Vec<&[u8]> = segments.iter().map(Vec::as_slice).collect();
        let torn_segment = must_some(segments.last()).to_vec();
        let removed = torn_segment[from..].to_vec();
        let kept = BTreeMap::from([(tail_name(torn, from, &removed), removed)]);
        let mut finished = false;
        for stop in 1.. {
            let root = log_of("damage-stopped", &segments);
            let through = Some(Lsn::from_raw(1));
            let (_, result) =
                truncate_filesystem_segments_failing_at_for_test(&root, through, stop);
            if kept_tails(&root) != kept {
                let still = canonical_segment_path(&root, torn);
                assert_eq!(must_ok(fs::read(still)), torn_segment, "stop {stop}");
            }
            let report = recovered(&root, "after a stop");
            assert_eq!(report.transactions.len(), 1, "stop {stop}");
            assert_eq!(kept_tails(&root), kept, "stop {stop}");
            finished = result.is_ok();
            if finished {
                assert!(stop > 4, "the truncation has steps to stop at");
                break;
            }
        }
        assert!(finished);
    }
}

/// What recovery cannot show: acknowledged commits that are gone with the end
/// of the log. The documentation names this loss.
#[test]
fn a_lost_end_looks_like_a_torn_write() {
    let whole = two_transactions();
    let first_commit = must_some(records(&whole).into_iter().find(|it| it.kind == COMMIT));
    let root = log_of("damage-unseen", &[]);
    for cut in [whole.len() - 1, first_commit.end] {
        put_segment(&root, FIRST, &whole[..cut]);
        assert_eq!(recovered(&root, "a lost end").transactions.len(), 1);
    }
}

/// A store was opened before the damage. No way to take the log over goes on,
/// or writes the ledger of writer epochs.
#[test]
fn no_writer_takes_over_a_damaged_log() {
    let root = temp_wal_dir("damage-takeover");
    let mut first = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(first.acquire_writer_epoch(writer_epoch_request()));
    must_ok(first.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    drop(first);
    let whole = segment_bytes(&root, FIRST);
    let commit = must_some(records(&whole).pop());
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    put_segment(&root, FIRST, &flipped(&whole, commit.start + 9, 40));
    let before = contents(&root);
    let answers = [
        store.acquire_writer_lease(),
        store.acquire_fresh_writer_epoch(Lsn::from_raw(0)).map(drop),
        store.acquire_writer_epoch(writer_epoch_request()).map(drop),
    ];
    for answer in answers {
        assert!(
            matches!(answer, Err(WalStoreError::DamagedSegment { offset, .. }) if offset == at(commit.start)),
            "{answer:?}"
        );
    }
    assert!(!store.holds_writer_lease());
    assert_eq!(contents(&root), before);
}

/// Storage can leave zeros behind a power loss. They do not show whether the
/// record was acknowledged, so the log is left to an operator on purpose.
#[test]
fn a_tail_of_zeros_is_refused() {
    let whole = a_transaction_and_a_frame();
    let last = must_some(records(&whole).pop());
    let root = log_of("damage-zeros", &[]);
    for (kept, zeros) in [
        (0, 1),
        (0, 16),
        (0, 4096),
        (RECORD_HEADER, FRAME_PLACE_END - RECORD_HEADER),
        (RECORD_HEADER, 4096),
    ] {
        let tail = [&whole[..last.start + kept], &vec![0; zeros]].concat();
        put_segment(&root, FIRST, &tail);
        let context = format!("{kept} bytes and {zeros} zeros");
        assert_eq!(refusal(&root, &context).1, at(last.start), "{context}");
    }
}
