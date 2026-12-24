// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What recovery refuses, what it takes for a torn write, and what it keeps
//! of the bytes it removes (flyingrobots/echo#1788).

use super::*;
use crate::causal_wal::{
    canonical_segment_path, recover_wal_segment_bytes,
    truncate_filesystem_segments_failing_at_for_test, WalPieceContents, WalUnfinishedPiece,
};
use crate::{
    make_intent_kind, IngressEnvelope, IngressOccurrence, IngressTarget, StorageObservation,
    StorageObservationFailure,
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
pub(super) fn contents(directory: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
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

/// A directory of this test's own. Several tests build the same log, and each
/// can run in a process of its own, where the counter behind the shared helper
/// starts again. So the name of the test is part of the directory's name.
pub(super) fn temp_wal_dir(label: &str) -> PathBuf {
    let thread = std::thread::current();
    let test = must_some(thread.name().and_then(|name| name.rsplit("::").next()));
    super::temp_wal_dir(&format!("{test}-{label}"))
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

pub(super) fn put_segment(root: &Path, segment: WalSegmentId, bytes: &[u8]) {
    must_ok(fs::write(canonical_segment_path(root, segment), bytes));
}

pub(super) fn segment_bytes(root: &Path, segment: WalSegmentId) -> Vec<u8> {
    must_ok(fs::read(canonical_segment_path(root, segment)))
}

/// What a refused log says. Every way in refuses it, twice, with the same
/// answer, and leaves the directory byte for byte as it was.
fn refusal(root: &Path, context: &str) -> (WalSegmentId, u64, WalSegmentDamage) {
    let before = contents(root);
    let mut answers = Vec::new();
    let read_only: fn(&Path) -> _ = |root| recover_filesystem_store(root);
    let writable: fn(&Path) -> _ = |root| recover_writable(root);
    for (mode, recover) in [("read-only", read_only), ("writable", writable)].repeat(2) {
        match recover(root) {
            Err(WalRecoveryError::Store(error)) => answers.push(error),
            other => panic!("{context}: {mode} recovery answered {other:?}"),
        }
        assert_eq!(contents(root), before, "{context}: {mode} changed it");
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
    match recover_writable(root) {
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
    let whole = must_ok(recover_filesystem_store(&root));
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
    let text = must_err(recover_writable(&root), "refused above").to_string();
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
    // The record ends right behind its length. Nothing else can be checked.
    let last = must_some(records(&whole).pop());
    let mut short = whole[..last.start + RECORD_HEADER].to_vec();
    short[last.start + 9..].copy_from_slice(&278_u64.to_le_bytes());
    put_segment(&root, FIRST, &short);
    assert_eq!(
        refusal(&root, "a frame of 278 bytes").2,
        WalSegmentDamage::ImpossibleRecordLength {
            kind: FRAME,
            length: 278
        }
    );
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
        let read_only = must_ok(recover_filesystem_store(&root));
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
    // They bear the name of the test, for the names of their directories.
    let test = std::thread::current();
    let name = must_some(test.name());
    std::thread::scope(|scope| {
        for some in cuts.chunks(cuts.len().div_ceil(16)) {
            must_ok(
                std::thread::Builder::new()
                    .name(name.to_owned())
                    .spawn_scoped(scope, || some.iter().copied().for_each(&recover_cut)),
            );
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
    // The frame ends behind its header. The header is intact, and only the
    // record's length is damaged.
    for bit in 0..64 {
        let damaged = flipped(&whole[..frame_header.end], last.start + 9, bit);
        assert!(
            recover_wal_segment_bytes(FIRST, &damaged, RecoveryAccessMode::Writable).is_err(),
            "bit {bit}"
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
        let report = must_ok(recover_filesystem_store(&root));
        assert_eq!(report.transactions.len(), 2, "frame cut at {cut}");
    }
    // A part of the LSN is enough to see that it is another one.
    put_segment(&root, FIRST, &first[..first_end]);
    for cut in FRAME_PLACE_END - 7..FRAME_PLACE_END {
        put_segment(&root, SECOND, &frame[..cut]);
        assert_eq!(
            refusal(&root, &format!("frame cut at {cut}")),
            (SECOND, 0, WalSegmentDamage::IncompleteRecordDoesNotFollow)
        );
    }
    // Before it, nothing names the position. The documentation names this
    // loss.
    put_segment(&root, SECOND, &frame[..FRAME_PLACE_END - 8]);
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
            let report = must_ok(recover_filesystem_store(&root));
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
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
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

/// A commit is gone, and the frames in front of it and behind it continue
/// each other. They belong to two transactions, and a writer starts one only
/// behind the commit of the one before.
#[test]
fn a_lost_commit_before_the_tail_is_refused() {
    let whole = written("damage-lost-commit", |store| {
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
    let lost = found[5];
    assert_eq!(lost.kind, COMMIT);
    let root = log_of("damage-lost-commit-log", &[]);
    let refused = |from: Record, end: usize| {
        put_segment(
            &root,
            FIRST,
            &[&whole[..lost.start], &whole[from.start..end]].concat(),
        );
        let (segment, offset, damage) = refusal(&root, &format!("{from:?} up to {end}"));
        assert_eq!(segment, FIRST);
        (offset, damage)
    };

    let two_open = (
        at(found[3].start),
        WalSegmentDamage::UncommittedFrameBeforeLaterHistory {
            lsn: Lsn::from_raw(2),
        },
    );
    // The next transaction's first frame, both its frames, and its commit
    // torn.
    for end in [found[6].end, found[7].end, found[8].end - 1] {
        assert_eq!(refused(found[6], end), two_open);
    }
    // Its first frame torn, from the first byte of its transaction ID on.
    let shared = found[6].start + FRAME_PLACE_END;
    for end in shared + 1..found[6].end {
        assert_eq!(
            refused(found[6], end),
            (
                at(lost.start),
                WalSegmentDamage::IncompleteRecordDoesNotFollow
            )
        );
    }
    // One byte less is what the first transaction's next frame starts with.
    put_segment(
        &root,
        FIRST,
        &[&whole[..lost.start], &whole[found[6].start..shared]].concat(),
    );
    assert_eq!(recovered(&root, "no transaction").transactions.len(), 1);
    // Its frames are gone too, and its torn commit is left.
    for end in found[8].start + RECORD_HEADER + 32 + 1..found[8].end {
        assert_eq!(
            refused(found[8], end),
            (
                at(lost.start),
                WalSegmentDamage::IncompleteRecordDoesNotFollow
            )
        );
    }
}

/// The frames in front of a torn commit say what it holds: the epoch, the
/// transaction, its positions, and the root over its frames.
#[test]
fn a_torn_commit_of_other_frames_is_refused() {
    let whole = two_transactions();
    let commit = must_some(records(&whole).pop());
    let cut = &whole[..commit.end - 1];
    assert!(recover_wal_segment_bytes(FIRST, cut, RecoveryAccessMode::ReadOnly).is_ok());
    let payload = commit.start + RECORD_HEADER;
    for byte in (0..64).chain(65..65 + 3 * 8 + 32) {
        for bit in 0..8 {
            let damaged = flipped(cut, payload + byte, bit);
            assert_eq!(
                recover_wal_segment_bytes(FIRST, &damaged, RecoveryAccessMode::Writable),
                Err(WalRecoveryError::Store(WalStoreError::DamagedSegment {
                    segment_id: FIRST,
                    offset: at(commit.start),
                    damage: WalSegmentDamage::IncompleteRecordDoesNotFollow,
                })),
                "bit {bit} of byte {byte}"
            );
        }
    }
}

/// Bytes are gone from the middle of a frame, so the frame reaches over the
/// end of the segment. Its commit is whole, and more history can follow.
#[test]
fn a_frame_that_lost_bytes_before_its_commit_is_refused() {
    let whole = written("damage-hole", |store| {
        must_ok(store.append_transaction(transaction_with_envelope(
            "damage-hole",
            Lsn::from_raw(0),
            vec![7; 3_000],
        )));
        must_ok(store.append_transaction(durable_submission_transaction(
            "damage-behind",
            Lsn::from_raw(3),
        )));
    });
    let found = records(&whole);
    let (frame, commit) = (found[2], found[3]);
    assert_eq!((frame.kind, commit.kind), (FRAME, COMMIT));
    let root = log_of("damage-hole-log", &[]);
    let hole = 1_500;
    let from = frame.start + RECORD_HEADER + 300;
    for end in [commit.end, found[4].end, whole.len() - 1, whole.len()] {
        put_segment(
            &root,
            FIRST,
            &[&whole[..from], &whole[from + hole..end]].concat(),
        );
        assert_eq!(
            refusal(&root, &format!("a hole, and {end}")),
            (
                FIRST,
                at(frame.start),
                WalSegmentDamage::CommitAfterIncompleteFrame {
                    commit_offset: at(commit.start - hole)
                }
            )
        );
    }
    // The hole reaches over the frame's checksum, or the commit is not whole.
    // Then nothing ties the two together. The documentation names this loss.
    for (from, end) in [
        (frame.end - DIGEST - 1 - hole, commit.end),
        (from, commit.end - 1),
    ] {
        let shift = usize::from(end == commit.end) * 2;
        let holed = [&whole[..from], &whole[from + hole + shift..end]].concat();
        put_segment(&root, FIRST, &holed);
        assert_eq!(recovered(&root, "no evidence").transactions.len(), 0);
    }
}

/// Two logs can start with the same transactions, down to their IDs. A frame
/// that retains the other log holds a commit that names the frame's own
/// transaction and position. It cannot be the commit of this frame, because
/// a commit covers what its frames hold.
#[test]
fn a_torn_frame_that_holds_the_log_of_a_twin_is_torn() {
    let log = |envelope: Vec<u8>| {
        written("damage-twin", |store| {
            must_ok(store.append_transaction(durable_submission_transaction(
                "damage-first",
                Lsn::from_raw(0),
            )));
            must_ok(store.append_transaction(transaction_with_envelope(
                "damage-twin",
                Lsn::from_raw(2),
                envelope,
            )));
        })
    };
    let twin = log(b"other".to_vec());
    let whole = log(twin.clone());
    let found = records(&whole);
    let frame = found[found.len() - 2];
    let copy = must_some(whole.windows(twin.len()).position(|it| it == twin));
    let root = log_of("damage-twin-log", &[]);
    for cut in copy + twin.len()..frame.end {
        put_segment(&root, FIRST, &whole[..cut]);
        assert_eq!(recovered(&root, "a twin's log").transactions.len(), 1);
    }
}

/// Recovery takes a log that starts later for one that lost its beginning, so
/// no writer may start one.
#[test]
fn a_writer_starts_an_empty_log_at_its_first_position() {
    let root = temp_wal_dir("damage-late-start");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    let late = Lsn::from_raw(5);
    let refused = Err(WalStoreError::EmptyLogStartsAtFirstLsn(late));
    assert_eq!(store.acquire_fresh_writer_epoch(late).map(drop), refused);
    let request = WriterEpochRequest {
        started_at_lsn: late,
        ..writer_epoch_request()
    };
    assert!(!store.holds_writer_lease());
    // An epoch that writes nothing may start anywhere. Its first frame may not.
    must_ok(store.acquire_writer_epoch(request));
    assert_eq!(
        store.append_transaction(durable_submission_transaction("damage-late", late)),
        refused
    );
    assert_eq!(segment_bytes(&root, FIRST), b"");
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    drop(store);
    assert_eq!(recovered(&root, "from the start").transactions.len(), 1);
}

/// A new segment ends the one a live writer writes to.
#[test]
fn opening_starts_no_segment_under_a_live_writer() {
    let root = temp_wal_dir("damage-live-writer");
    let mut live = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(live.acquire_writer_epoch(writer_epoch_request()));
    must_ok(live.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    let before = contents(&root);
    assert_eq!(
        must_err(FilesystemWalStore::open(&root, SECOND), "a live writer"),
        WalStoreError::WriterEpochLeaseUnavailable
    );
    assert_eq!(contents(&root), before);
    drop(live);
    let mut next = must_ok(FilesystemWalStore::open(&root, SECOND));
    must_ok(next.acquire_writer_lease());
}

/// A live store recovers its log and goes on. Its segment held nothing but an
/// uncommitted tail, and it is still the store's segment afterwards, as empty
/// as the rotation made it.
#[test]
fn a_store_goes_on_after_its_recovery_emptied_its_segment() {
    type Step = fn(&mut FilesystemWalStore);
    let third = WalSegmentId::from_raw(3);
    let append: Step = |store| {
        let next = submission_transaction_in_segment(SECOND, "damage-next", Lsn::from_raw(2));
        must_ok(store.append_transaction(next));
    };
    let append_frame: Step = |store| {
        let next = submission_transaction_in_segment(SECOND, "damage-next", Lsn::from_raw(2));
        must_ok(store.append_uncommitted_frame(epoch_id(), next.frames[0].clone()));
    };
    let rotate: Step = |store| {
        must_ok(store.rotate_segment(epoch_id()));
        let next = submission_transaction_in_segment(
            WalSegmentId::from_raw(3),
            "damage-next",
            Lsn::from_raw(2),
        );
        must_ok(store.append_transaction(next));
    };
    let recover: Step = |store| {
        must_ok(must_ok(store.held_writer_lease()).recover_writable());
    };
    let ways: [(&str, &[Step], WalSegmentId, usize); 5] = [
        ("append", &[append], SECOND, 2),
        ("frame", &[append_frame], SECOND, 1),
        ("rotate", &[rotate], third, 2),
        ("recover", &[recover, append], SECOND, 2),
        ("frame-again", &[append_frame, recover, append], SECOND, 2),
    ];
    for (label, steps, last, transactions) in ways {
        for before_rotation in [0, 1] {
            let root = temp_wal_dir(&format!("{label}-{before_rotation}"));
            let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
            must_ok(store.acquire_writer_epoch(writer_epoch_request()));
            must_ok(store.append_transaction(durable_submission_transaction(
                "damage-first",
                Lsn::from_raw(0),
            )));
            must_ok(store.rotate_segment(epoch_id()));
            for _ in 0..before_rotation {
                must_ok(must_ok(store.held_writer_lease()).recover_writable());
            }
            append_frame(&mut store);
            let first = segment_bytes(&root, FIRST);
            let tail = segment_bytes(&root, SECOND);
            must_ok(must_ok(store.held_writer_lease()).recover_writable());
            assert_eq!(segment_bytes(&root, FIRST), first, "{label}");
            assert_eq!(segment_bytes(&root, SECOND), b"", "{label}");
            assert_eq!(
                kept_tails(&root).remove(&tail_name(SECOND, 0, &tail)),
                Some(tail),
                "{label}"
            );
            for step in steps {
                step(&mut store);
            }
            assert_eq!(store.segment_path(), canonical_segment_path(&root, last));
            drop(store);
            assert_eq!(
                recovered(&root, label).transactions.len(),
                transactions,
                "{label}"
            );
            // Without a store there is no segment to keep. The next host opens
            // the last one that holds something.
            let empty = transactions == 1;
            assert_eq!(canonical_segment_path(&root, SECOND).exists(), !empty);
        }
    }
}

/// A segment that is gone, and that no recovery of this store emptied, is a
/// lost one. No append makes it again.
#[test]
fn a_store_does_not_replace_a_segment_that_is_gone() {
    let root = temp_wal_dir("gone");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    must_ok(store.rotate_segment(epoch_id()));
    let next = submission_transaction_in_segment(SECOND, "damage-next", Lsn::from_raw(2));
    for frame in &next.frames {
        must_ok(store.append_frame(epoch_id(), frame.clone()));
    }
    must_ok(fs::remove_file(canonical_segment_path(&root, SECOND)));
    let before = contents(&root);
    let answers = [
        store.append_frame(epoch_id(), next.frames[0].clone()),
        store.flush_commit(epoch_id(), next.commit),
    ];
    for answer in answers {
        assert!(matches!(answer, Err(WalStoreError::Io(_))), "{answer:?}");
    }
    assert_eq!(contents(&root), before);
}

/// A truncation asked for by position cuts the uncommitted tail and nothing
/// else. That tail is in the last segment, so an earlier one never loses a
/// record while the store is behind it.
#[test]
fn a_store_truncates_only_its_uncommitted_tail() {
    let root = temp_wal_dir("by-position");
    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_epoch(writer_epoch_request()));
    must_ok(store.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    must_ok(store.rotate_segment(epoch_id()));
    let next = submission_transaction_in_segment(SECOND, "damage-next", Lsn::from_raw(2));
    must_ok(store.append_uncommitted_frame(epoch_id(), next.frames[0].clone()));
    let before = contents(&root);
    assert!(store.truncate_tail_after(Lsn::from_raw(0)).is_err());
    assert_eq!(contents(&root), before);
    must_ok(store.truncate_tail_after(Lsn::from_raw(1)));
    assert_eq!(segment_bytes(&root, SECOND), b"");
    must_ok(store.append_transaction(next));
    let before = contents(&root);
    assert!(store.truncate_tail_after(Lsn::from_raw(1)).is_err());
    assert_eq!(contents(&root), before);
    drop(store);
    assert_eq!(recovered(&root, "by position").transactions.len(), 2);
}

/// A live writer with one save in the log, in the middle of the next one.
fn in_the_middle_of_a_save(label: &str) -> (PathBuf, FilesystemWalStore, WalCommittedTransaction) {
    let root = temp_wal_dir(label);
    let mut live = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(live.acquire_writer_epoch(writer_epoch_request()));
    must_ok(live.append_transaction(durable_submission_transaction(
        "damage-first",
        Lsn::from_raw(0),
    )));
    let next = durable_submission_transaction("damage-second", Lsn::from_raw(2));
    must_ok(live.append_frame(epoch_id(), next.frames[0].clone()));
    (root, live, next)
}

/// The rest of the save, up to its acknowledgement.
fn finish_the_save(live: &mut FilesystemWalStore, save: &WalCommittedTransaction) {
    for frame in &save.frames[1..] {
        must_ok(live.append_frame(epoch_id(), frame.clone()));
    }
    must_ok(live.flush_commit(epoch_id(), save.commit.clone()));
}

fn is_refused_without_the_lease<T: std::fmt::Debug>(answer: Result<T, WalRecoveryError>) {
    assert!(
        matches!(
            answer,
            Err(WalRecoveryError::Store(
                WalStoreError::WriterEpochLeaseUnavailable
            ))
        ),
        "{answer:?}"
    );
}

/// The frames of a save under way look like the tail of a stopped one. Only
/// the lease tells the two apart. A recovery that cut them left a log that
/// every opening refused, behind an acknowledged save.
#[test]
fn a_recovery_does_not_cut_a_live_save() {
    let (root, mut live, save) = in_the_middle_of_a_save("during-a-save");
    let answer = recover_writable(&root);
    finish_the_save(&mut live, &save);
    drop(live);
    assert_eq!(recovered(&root, "after the save").transactions.len(), 2);
    is_refused_without_the_lease(answer);
    assert!(!root.join("removed").exists());
}

/// The save is acknowledged after the tail was judged and before the segment
/// is replaced. The replacement took the acknowledged save with it.
#[test]
fn a_recovery_does_not_replace_a_segment_a_save_was_acknowledged_in() {
    let (root, mut live, save) = in_the_middle_of_a_save("before-the-cut");
    let mut unfinished = true;
    let answer = FilesystemWriterLease::acquire(&root).and_then(|lease| {
        lease.recover_writable_with_steps_for_test(&mut |_| {
            if std::mem::take(&mut unfinished) {
                finish_the_save(&mut live, &save);
            }
        })
    });
    if unfinished {
        finish_the_save(&mut live, &save);
    }
    drop(live);
    assert_eq!(recovered(&root, "after the save").transactions.len(), 2);
    is_refused_without_the_lease(answer);
}

/// Recovery holds the lease from its judgement to its last step, and gives it
/// back.
#[test]
fn no_writer_starts_while_a_recovery_cuts() {
    let (root, live, _) = in_the_middle_of_a_save("cut");
    drop(live);
    let mut writer = must_ok(FilesystemWalStore::open(&root, FIRST));
    let lease = must_ok(FilesystemWriterLease::acquire(&root));
    let mut steps = 0;
    let report = must_ok(lease.recover_writable_with_steps_for_test(&mut |_| {
        steps += 1;
        assert_eq!(
            writer.acquire_writer_lease(),
            Err(WalStoreError::WriterEpochLeaseUnavailable),
            "step {steps}"
        );
    }));
    drop(lease);
    assert_eq!(report.transactions.len(), 1);
    assert!(steps > 4, "{steps} steps");
    must_ok(writer.acquire_writer_lease());
}

/// The other ways to cut a log, by a store that does not hold the lease.
#[test]
fn no_store_cuts_a_log_without_the_lease() {
    let (root, live, _) = in_the_middle_of_a_save("no-lease");
    let mut bystander = must_ok(FilesystemWalStore::open(&root, FIRST));
    let mut live = Some(live);
    for writer in ["at work", "gone"] {
        let before = contents(&root);
        assert_eq!(
            bystander.truncate_tail_after(Lsn::from_raw(1)),
            Err(WalStoreError::WriterEpochLeaseUnavailable),
            "{writer}"
        );
        assert_eq!(
            bystander.held_writer_lease().map(drop),
            Err(WalStoreError::WriterEpochLeaseUnavailable)
        );
        assert_eq!(contents(&root), before, "{writer}");
        drop(live.take());
    }
    must_ok(bystander.acquire_writer_lease());
    must_ok(bystander.truncate_tail_after(Lsn::from_raw(1)));
    let report = must_ok(must_ok(bystander.held_writer_lease()).recover_writable());
    assert_eq!(report.transactions.len(), 1);
}

/// The segment of a store is gone. A truncation does not make it again: an
/// empty one would hide that history was lost.
#[test]
fn a_cut_does_not_replace_a_segment_that_is_gone() {
    for segment in [FIRST, SECOND] {
        let root = temp_wal_dir(&format!("gone-{}", segment.as_u64()));
        let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
        must_ok(store.acquire_writer_epoch(writer_epoch_request()));
        must_ok(store.append_transaction(durable_submission_transaction(
            "damage-first",
            Lsn::from_raw(0),
        )));
        if segment == SECOND {
            must_ok(store.rotate_segment(epoch_id()));
        }
        must_ok(fs::remove_file(canonical_segment_path(&root, segment)));
        let before = contents(&root);
        let refused = must_err(
            store.truncate_tail_after(Lsn::from_raw(1)),
            "a segment is gone",
        );
        assert_eq!(
            refused,
            WalStoreError::Io(format!("WAL segment {} is missing", segment.as_u64()))
        );
        assert_eq!(contents(&root), before);
    }
}

/// With the lock file moved away another lease is granted beside a live
/// writer. The writer then writes and acknowledges nothing more. That does not
/// make it safe to move the lock file of a live log. A writer that stalls
/// between its check and its append can still leave a record behind the saves of
/// the later one, and recovery can refuse that log.
#[test]
fn a_writer_whose_lock_file_is_gone_acknowledges_nothing() {
    let unavailable = Err(WalStoreError::WriterEpochLeaseUnavailable);
    for replaced in [false, true] {
        let (root, mut live, save) = in_the_middle_of_a_save(&format!("lock-gone-{replaced}"));
        let lock = root.join("writer-epoch.lock");
        must_ok(fs::rename(&lock, root.join("moved.lock")));
        if replaced {
            assert_eq!(recovered(&root, "beside the writer").transactions.len(), 1);
        }
        let before = contents(&root);
        assert_eq!(
            live.append_frame(epoch_id(), save.frames[1].clone()),
            unavailable
        );
        assert_eq!(live.flush_commit(epoch_id(), save.commit), unavailable);
        assert_eq!(live.truncate_tail_after(Lsn::from_raw(1)), unavailable);
        assert_eq!(live.rotate_segment(epoch_id()).map(drop), unavailable);
        assert_eq!(live.close_epoch(epoch_id()), unavailable);
        assert_eq!(contents(&root), before);
        drop(live);
        assert_eq!(recovered(&root, "after it").transactions.len(), 1);
    }
}

/// The same between the commit record and its sync, and for a lease that no
/// writer epoch was admitted under yet.
#[test]
fn a_lease_whose_lock_file_is_gone_admits_no_epoch_and_no_late_sync() {
    let unavailable = Err(WalStoreError::WriterEpochLeaseUnavailable);
    let (root, mut live, _) = in_the_middle_of_a_save("lock-gone-late");
    must_ok(live.truncate_tail_after(Lsn::from_raw(1)));
    must_ok(
        live.append_transaction_deferring_commit_sync(durable_submission_transaction(
            "damage-second",
            Lsn::from_raw(2),
        )),
    );
    let lock = root.join("writer-epoch.lock");
    must_ok(fs::rename(&lock, root.join("moved.lock")));
    assert_eq!(live.sync_deferred_commits(), unavailable);
    assert!(live.commit_sync_failed());
    drop(live);

    let mut store = must_ok(FilesystemWalStore::open(&root, FIRST));
    must_ok(store.acquire_writer_lease());
    must_ok(fs::rename(&lock, root.join("moved-again.lock")));
    let before = contents(&root);
    let next = Lsn::from_raw(4);
    assert_eq!(
        store.acquire_fresh_writer_epoch(next).map(drop),
        unavailable
    );
    assert_eq!(
        store.acquire_writer_epoch(writer_epoch_request()).map(drop),
        unavailable
    );
    assert_eq!(contents(&root), before);
}

/// The lock file can go at any step of a recovery. No segment changes after
/// that.
#[test]
fn a_recovery_whose_lock_file_goes_changes_no_segment() {
    let (root, live, _) = in_the_middle_of_a_save("lock-gone-in-recovery");
    drop(live);
    let segment = segment_bytes(&root, FIRST);
    let lock = root.join("writer-epoch.lock");
    let lease = must_ok(FilesystemWriterLease::acquire(&root));
    is_refused_without_the_lease(lease.recover_writable_with_steps_for_test(&mut |_| {
        if lock.exists() {
            must_ok(fs::rename(&lock, root.join("moved.lock")));
        }
    }));
    assert_eq!(segment_bytes(&root, FIRST), segment);
}

/// A `segments` that leads out of the log directory could lead to the segments
/// of another log.
#[cfg(unix)]
#[test]
fn segments_outside_the_log_directory_are_refused() {
    let (root, live, _) = in_the_middle_of_a_save("segments-outside");
    drop(live);
    let other = temp_wal_dir("segments-outside-link");
    must_ok(fs::create_dir_all(&other));
    let target = must_ok(fs::canonicalize(root.join("segments")));
    must_ok(std::os::unix::fs::symlink(target, other.join("segments")));
    let segment = segment_bytes(&root, FIRST);
    assert!(recover_filesystem_store(&other).is_err());
    assert!(FilesystemWriterLease::acquire(&other).is_err());
    assert!(FilesystemWalStore::open(&other, FIRST).is_err());
    assert_eq!(segment_bytes(&root, FIRST), segment);
}

/// A save of two records from `first_lsn` on, by the writer of `epoch`.
pub(super) fn save_in_epoch(
    epoch: WriterEpochId,
    segment: WalSegmentId,
    first_lsn: Lsn,
    label: &str,
) -> WalCommittedTransaction {
    let builder = WalTransactionBuilder::new(
        epoch,
        segment,
        transaction_id(&format!("tx:submission:{label}")),
        WalTransactionKind::SubmissionIntake,
        WalAppendAuthority::SubmissionIntake,
        first_lsn,
        digest("previous-frame"),
        digest("previous-commit"),
        WalDurabilityMode::Buffered,
        PayloadCodecId::from_hash(digest("codec")),
        PayloadSchemaId::from_hash(digest("schema")),
        1,
        1,
        digest("domain"),
    );
    must_ok(build_submission_acceptance_transaction(
        builder,
        submission_acceptance(label),
        vec![frontier(
            AffectedFrontierKind::SubmissionQueue,
            &format!("queue:{label}:before"),
            &format!("queue:{label}:after"),
        )],
    ))
}

/// The lock file goes in the last moment, after the recovery checked it and
/// before the recovery changes the segment. Another writer takes a lease and
/// saves into that segment. The change then fails, and the save stays.
#[test]
fn a_recovery_does_not_change_a_segment_after_another_lease_was_taken() {
    for last in [FIRST, SECOND] {
        let root = temp_wal_dir(&format!("late-lease-{}", last.as_u64()));
        let mut stopped = must_ok(FilesystemWalStore::open(&root, FIRST));
        must_ok(stopped.acquire_writer_epoch(writer_epoch_request()));
        must_ok(stopped.append_transaction(durable_submission_transaction(
            "damage-first",
            Lsn::from_raw(0),
        )));
        if last == SECOND {
            must_ok(stopped.rotate_segment(epoch_id()));
        }
        let save = submission_transaction_in_segment(last, "damage-next", Lsn::from_raw(2));
        must_ok(stopped.append_frame(epoch_id(), save.frames[0].clone()));
        drop(stopped);

        let lease = must_ok(FilesystemWriterLease::acquire(&root));
        let mut saved = false;
        let answer = lease.recover_writable_with_steps_for_test(&mut |lease_checked| {
            if lease_checked && !std::mem::replace(&mut saved, true) {
                must_ok(fs::rename(
                    root.join("writer-epoch.lock"),
                    root.join("moved.lock"),
                ));
                let mut other = must_ok(FilesystemWalStore::open(&root, last));
                must_ok(other.acquire_writer_lease());
                must_ok(must_ok(other.held_writer_lease()).recover_writable());
                let epoch = must_ok(other.acquire_fresh_writer_epoch(Lsn::from_raw(2)));
                let transaction = save_in_epoch(epoch.epoch_id, last, Lsn::from_raw(2), "other");
                must_ok(other.append_transaction(transaction));
            }
        });
        assert!(saved, "the other writer saved");
        assert_eq!(
            recovered(&root, "after both").transactions.len(),
            2,
            "segment {}",
            last.as_u64()
        );
        assert!(answer.is_err(), "{answer:?}");
    }
}

/// What each opening of the log at `root` reports about the pieces it cut.
fn reported(root: &Path) -> Vec<WalUnfinishedPiece> {
    let store = must_ok(FilesystemWalStore::open(root, FIRST));
    must_ok(store.removed_files()).pieces
}

fn readable(piece: &WalUnfinishedPiece) -> WalPieceContents {
    match &piece.contents {
        StorageObservation::Present(contents) => contents.clone(),
        other => panic!("{other:?}"),
    }
}

fn keep_piece(root: &Path, name: &str, bytes: &[u8]) {
    let directory = root.join("removed");
    must_ok(fs::create_dir_all(&directory));
    must_ok(fs::write(directory.join(name), bytes));
}

/// The submission of request `label` in one transaction, as a segment holds
/// it. Its occurrence key is `[7; 32]`.
fn an_occurred_submission(label: &str) -> Vec<u8> {
    let envelope = IngressEnvelope::occurred_intent(
        IngressTarget::DefaultWriter {
            worldline_id: worldline(6),
        },
        make_intent_kind("echo.intent/eint-v1"),
        b"save".to_vec(),
        Vec::new(),
        IngressOccurrence::new([7; 32], [0xa7; 32]),
    );
    written("piece-submission", |store| {
        must_ok(store.append_transaction(transaction_with_envelope(
            label,
            Lsn::from_raw(0),
            envelope.to_retained_bytes(),
        )));
    })
}

/// A piece names what its whole frames name, wherever the write stopped: the
/// submission from the first frame on, the occurrence key from the frame that
/// retains the request on. Before the first frame ends it names nothing, and
/// it is reported all the same.
#[test]
fn a_piece_names_what_its_whole_frames_name() {
    let whole = an_occurred_submission("piece");
    let submission = submission_acceptance("piece").submission_id;
    let records = records(&whole);
    let ends: Vec<_> = records.iter().map(|record| record.end).collect();
    assert_eq!(ends.len(), 4, "three frames and a commit");
    let root = log_of("piece-names", &[]);
    let store = must_ok(FilesystemWalStore::open(&root, FIRST));
    for cut in 1..whole.len() {
        let bytes = &whole[..cut];
        let name = tail_name(SECOND, 90, bytes);
        keep_piece(&root, &name, bytes);
        let mut report = must_ok(store.removed_files()).pieces;
        assert_eq!(report.len(), 1, "cut at {cut}");
        let piece = report.remove(0);
        assert_eq!(piece.file_name, name);
        let contents = readable(&piece);
        let frames = ends[..3].iter().filter(|&&end| end <= cut).count();
        assert_eq!((piece.segment_id, piece.offset), (SECOND, 90));
        assert_eq!(
            contents.record_kinds,
            [
                WalRecordKind::SubmissionAcceptedRecorded,
                WalRecordKind::SubmissionAcceptanceEvidenceRecorded,
                WalRecordKind::SubmissionEnvelopeRetained,
            ][..frames],
            "cut at {cut}"
        );
        assert_eq!(contents.names_nothing(), frames == 0, "cut at {cut}");
        assert_eq!(
            contents.transaction_kind,
            (frames > 0).then_some(WalTransactionKind::SubmissionIntake)
        );
        assert_eq!(
            Vec::from_iter(contents.submissions),
            Vec::from_iter((frames > 0).then_some(submission))
        );
        assert_eq!(
            Vec::from_iter(contents.occurrence_keys),
            Vec::from_iter((frames == 3).then_some((worldline(6), [7; 32])))
        );
        must_ok(fs::remove_file(root.join("removed").join(name)));
    }
}

/// Every opening reports the pieces of all earlier ones, and the report
/// changes nothing in the log.
#[test]
fn every_opening_reports_the_pieces_of_all_earlier_ones() {
    let whole = an_occurred_submission("piece");
    let cut = whole.len() - 1;
    let root = log_of("piece-openings", &[&whole[..cut]]);
    assert_eq!(reported(&root), [], "nothing was cut yet");

    recovered(&root, "first");
    let first = reported(&root);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].file_name, tail_name(FIRST, 0, &whole[..cut]));
    assert!(!readable(&first[0]).names_nothing());
    let settled = contents(&root);
    for opening in ["second", "third"] {
        recovered(&root, opening);
        assert_eq!(reported(&root), first, "{opening}");
        assert_eq!(contents(&root), settled, "{opening}");
    }

    // A later write is torn in its first frame.
    put_segment(&root, FIRST, &whole[..20]);
    recovered(&root, "fourth");
    let both = reported(&root);
    assert_eq!(both.len(), 2);
    assert!(both.contains(&first[0]), "{both:?}");
    assert!(both.is_sorted_by_key(|piece| piece.file_name.clone()));
    let unnamed = both.iter().filter(|piece| readable(piece).names_nothing());
    assert_eq!(unnamed.count(), 1);
}

/// A piece whose bytes are not the ones its name states is in the report, and
/// what it held is not established. So is one that cannot be read, or that
/// holds no records. One that is gone when it is read is absent.
#[test]
fn a_piece_that_cannot_be_used_names_nothing() {
    let whole = an_occurred_submission("piece");
    let piece = &whole[..whole.len() - 1];
    let name = tail_name(FIRST, 0, piece);
    let root = log_of("piece-unreadable", &[]);
    let only = |name: &str| {
        let report = reported(&root);
        assert_eq!(report.len(), 1, "{report:?}");
        assert_eq!(report[0].file_name, name);
        assert_eq!((report[0].segment_id, report[0].offset), (FIRST, 0));
        report[0].contents.clone()
    };
    let not_understood = |name: &str| {
        let contents = only(name);
        assert!(
            matches!(
                contents,
                StorageObservation::Indeterminate(StorageObservationFailure::NotUnderstood(_))
            ),
            "{contents:?}"
        );
    };

    // One byte differs, or the end is gone. Either still decodes up to there.
    for bytes in [&flipped(piece, piece.len() - 1, 0)[..], &piece[..400]] {
        keep_piece(&root, &name, bytes);
        not_understood(&name);
    }
    must_ok(fs::remove_file(root.join("removed").join(&name)));

    // The bytes are the ones that were kept, and they are no records.
    let noise = [0x5a; 64];
    let name = tail_name(FIRST, 0, &noise);
    keep_piece(&root, &name, &noise);
    not_understood(&name);
    must_ok(fs::remove_file(root.join("removed").join(&name)));

    // A directory with the name of a piece cannot be read as one.
    must_ok(fs::create_dir(root.join("removed").join(&name)));
    assert!(matches!(
        only(&name),
        StorageObservation::Indeterminate(StorageObservationFailure::NotRead(_))
    ));
    must_ok(fs::remove_dir(root.join("removed").join(&name)));

    // Its name is listed, and there is no file behind it.
    #[cfg(unix)]
    {
        must_ok(std::os::unix::fs::symlink(
            "nothing",
            root.join("removed").join(&name),
        ));
        assert_eq!(only(&name), StorageObservation::Absent);
    }
}

/// Only a file with a name that recovery gives is a piece. A scratch file is
/// none: the segment still held its bytes. All others are listed beside the
/// pieces, whatever they hold.
#[test]
fn a_file_without_the_name_of_a_piece_is_none() {
    let whole = an_occurred_submission("piece");
    let piece = &whole[..whole.len() - 1];
    let name = tail_name(FIRST, 0, piece);
    let digest = blake3::hash(piece).to_hex();
    let root = log_of("piece-names-other", &[]);
    let mut others = vec![
        "notes.txt".to_owned(),
        format!("{name}.rewrite-tmp"),
        // The right place and digest, not as recovery writes them.
        format!("segment-1-at-0-{digest}.bin"),
        name.replace("-at-0-", "-at-+0-"),
        name.replace("-at-0-", "-at-x-"),
    ];
    for other in &others {
        keep_piece(&root, other, piece);
    }
    others.sort();
    let store = must_ok(FilesystemWalStore::open(&root, FIRST));
    let files = must_ok(store.removed_files());
    assert_eq!((files.pieces, files.other_files), (Vec::new(), others));
}
