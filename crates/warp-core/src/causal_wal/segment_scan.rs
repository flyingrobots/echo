// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Reads the records of one WAL segment, and tells damage from a torn write.
//!
//! A record is a magic, a kind, a length, a payload and a digest. The digest
//! covers the length, and the length is needed to find the digest. So a
//! record that ends behind the end of the file cannot be checked by its
//! digest. What such a record holds is checked against the rest of the
//! evidence here before it is called torn: one torn write leaves a prefix of
//! a record a writer makes, and nothing after it.

use std::collections::BTreeMap;
use std::ops::Range;

use thiserror::Error;

use super::{
    decode_commit, decode_frame, decode_frame_header, disk_record_digest, Hash, Lsn,
    WalDecodeError, WalFrame, WalFrameHeader, WalPayloadCursor, WalSegmentId, WalStoreError,
    WalTransactionCommit, WAL_SEGMENT_RECORD_MAGIC,
};

pub(super) const DISK_RECORD_FRAME: u8 = 1;
pub(super) const DISK_RECORD_COMMIT: u8 = 2;

const HASH_LEN: usize = size_of::<Hash>();
/// The magic, the kind and the payload length.
const RECORD_HEADER_LEN: usize = WAL_SEGMENT_RECORD_MAGIC.len() + 1 + size_of::<u64>();

/// The length of every encoded commit: six digests, three `u64`, one `u16`
/// and two enum codes. `every_commit_has_one_length` holds it to the codec.
pub(super) const COMMIT_PAYLOAD_LEN: usize =
    6 * HASH_LEN + 3 * size_of::<u64>() + size_of::<u16>() + 2;

/// Where an encoded frame's header stores the length of the frame's payload:
/// behind two digests, two `u64`, one `u32`, one `u16` and one enum code.
pub(super) const FRAME_PAYLOAD_LEN_AT: usize =
    2 * HASH_LEN + 2 * size_of::<u64>() + size_of::<u32>() + size_of::<u16>() + 1;

/// The length of an encoded frame without its payload: seven digests, four
/// `u64`, three `u32`, four `u16` and three enum codes.
/// `a_frame_is_as_long_as_its_payload_and_a_constant` holds both constants
/// to the codec.
pub(super) const FRAME_OVERHEAD_LEN: usize =
    7 * HASH_LEN + 4 * size_of::<u64>() + 3 * size_of::<u32>() + 4 * size_of::<u16>() + 3;

/// Why a WAL segment was refused as damaged.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum WalSegmentDamage {
    /// A record does not start with the record magic.
    #[error("no record starts here")]
    RecordMagicMismatch,
    /// No writer makes a record of this kind.
    #[error("the record is of the unknown kind {0}")]
    UnknownRecordKind(u8),
    /// No record of this kind has this length.
    #[error("no record of kind {kind} is {length} bytes long")]
    ImpossibleRecordLength {
        /// Kind of the disk record.
        kind: u8,
        /// Payload length the record stores.
        length: u64,
    },
    /// The record ends behind the end of the segment, and its length is not
    /// the one the frame inside it states.
    #[error("the record's length, {stored}, is not the length of the frame inside it")]
    FrameLengthMismatch {
        /// Payload length the record stores.
        stored: u64,
    },
    /// The record ends behind the end of the segment, and the header of the
    /// frame inside it is not the one that was written.
    #[error("the header of the frame in the incomplete record fails its checksum")]
    FrameHeaderChecksumMismatch,
    /// The record's bytes do not have the digest the record stores.
    #[error("the record's digest does not match its bytes")]
    RecordDigestMismatch,
    /// The record's bytes are not an encoded frame or commit.
    #[error("the record cannot be decoded: {0}")]
    RecordUndecodable(WalDecodeError),
    /// An incomplete record is followed by an intact one of the same or later
    /// history. A torn write is the last one of its segment.
    #[error("the record is incomplete, and an intact one follows at byte {next_offset}")]
    RecordAfterIncompleteRecord {
        /// Where the later record starts in the segment.
        next_offset: u64,
    },
    /// The segment ends inside a record and is not the last one. A writer
    /// starts no segment behind an incomplete record.
    #[error("the record is incomplete, and a later segment exists")]
    IncompleteRecordBeforeLaterSegment,
    /// A frame has no commit, and later history exists.
    #[error("the frame at LSN {lsn:?} has no commit, and later history exists")]
    UncommittedFrameBeforeLaterHistory {
        /// Position of the frame.
        lsn: Lsn,
    },
    /// The next segment does not start where this one ends.
    #[error("the segment ends before LSN {expected:?}, and the next one starts at {actual:?}")]
    NextSegmentDoesNotFollow {
        /// First LSN the next segment has to hold.
        expected: Lsn,
        /// First LSN it holds.
        actual: Lsn,
    },
    /// The frame was written to another segment.
    #[error("the frame belongs to segment {}", .0.as_u64())]
    FrameOfAnotherSegment(WalSegmentId),
}

/// The records of one segment.
#[derive(Debug, Default)]
pub(super) struct SegmentScan {
    pub(super) frames: Vec<WalFrame>,
    pub(super) commits: Vec<WalTransactionCommit>,
    /// The bytes of each frame's record, in the order of `frames`.
    pub(super) frame_records: Vec<Range<usize>>,
    /// The bytes of each commit's record, in the order of `commits`.
    pub(super) commit_records: Vec<Range<usize>>,
    /// Where the torn last record starts.
    pub(super) torn_at: Option<usize>,
    /// The length of the segment.
    pub(super) len: usize,
}

/// Names the damage at `offset` of `segment_id`.
pub(super) fn damaged(
    segment_id: WalSegmentId,
    offset: usize,
    damage: WalSegmentDamage,
) -> WalStoreError {
    WalStoreError::DamagedSegment {
        segment_id,
        offset: super::len_u64(offset),
        damage,
    }
}

/// Reads every record of a segment.
///
/// `torn_at` is set when the last record is incomplete and nothing in the
/// segment contradicts a write that stopped there. Everything else that is
/// not an intact record is an error.
pub(super) fn scan_segment(
    segment_id: WalSegmentId,
    bytes: &[u8],
) -> Result<SegmentScan, WalStoreError> {
    let mut scan = SegmentScan {
        len: bytes.len(),
        ..SegmentScan::default()
    };
    let mut offset = 0;
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        let found = read_record(rest).map_err(|damage| {
            // The record names a later one from its own start.
            let damage = match damage {
                WalSegmentDamage::RecordAfterIncompleteRecord { next_offset } => {
                    WalSegmentDamage::RecordAfterIncompleteRecord {
                        next_offset: next_offset.saturating_add(super::len_u64(offset)),
                    }
                }
                damage => damage,
            };
            damaged(segment_id, offset, damage)
        })?;
        let Some((record, len)) = found else {
            scan.torn_at = Some(offset);
            break;
        };
        let end = offset + len;
        match record {
            DiskRecord::Frame(frame) => {
                scan.frames.push(frame);
                scan.frame_records.push(offset..end);
            }
            DiskRecord::Commit(commit) => {
                scan.commits.push(commit);
                scan.commit_records.push(offset..end);
            }
        }
        offset = end;
    }
    Ok(scan)
}

impl SegmentScan {
    /// Checks what the segment's place in the log says about its records.
    ///
    /// A writer leaves an incomplete record, or a frame without a commit,
    /// only at the end of the last segment. Anywhere else it is the trace of
    /// a commit that was there.
    pub(super) fn check_place(
        &self,
        segment_id: WalSegmentId,
        is_last: bool,
    ) -> Result<(), WalStoreError> {
        if let (false, Some(offset)) = (is_last, self.torn_at) {
            let damage = WalSegmentDamage::IncompleteRecordBeforeLaterSegment;
            return Err(damaged(segment_id, offset, damage));
        }
        let committed: BTreeMap<Lsn, Lsn> = self
            .commits
            .iter()
            .map(|commit| (commit.first_lsn, commit.last_lsn))
            .collect();
        let last_committed = self.commits.iter().map(|commit| commit.last_lsn).max();
        for (frame, record) in self.frames.iter().zip(&self.frame_records) {
            if frame.header.segment_id != segment_id {
                let damage = WalSegmentDamage::FrameOfAnotherSegment(frame.header.segment_id);
                return Err(damaged(segment_id, record.start, damage));
            }
            let lsn = frame.header.lsn;
            let has_commit = committed
                .range(..=lsn)
                .next_back()
                .is_some_and(|(_, last)| lsn <= *last);
            if !has_commit && (!is_last || last_committed.is_some_and(|last| lsn < last)) {
                let damage = WalSegmentDamage::UncommittedFrameBeforeLaterHistory { lsn };
                return Err(damaged(segment_id, record.start, damage));
            }
        }
        Ok(())
    }

    /// The first and the last LSN the segment's frames have.
    pub(super) fn lsn_bounds(&self) -> Option<(Lsn, Lsn)> {
        let lsns = || self.frames.iter().map(|frame| frame.header.lsn);
        lsns().min().zip(lsns().max())
    }
}

enum DiskRecord {
    Frame(WalFrame),
    Commit(WalTransactionCommit),
}

/// Reads the record `rest` starts with, and its length on disk. `None` is a
/// record whose write can have stopped at the end of `rest`.
fn read_record(rest: &[u8]) -> Result<Option<(DiskRecord, usize)>, WalSegmentDamage> {
    let Some((kind, payload_len)) = read_record_header(rest)? else {
        return Ok(None);
    };
    let body = &rest[RECORD_HEADER_LEN..];
    let Some(payload) = checked_payload(kind, payload_len, body)? else {
        if kind == DISK_RECORD_FRAME {
            check_incomplete_frame(payload_len, body)?;
        }
        return Ok(None);
    };
    let record = if kind == DISK_RECORD_COMMIT {
        decode_commit(payload).map(DiskRecord::Commit)
    } else {
        decode_frame(payload).map(DiskRecord::Frame)
    };
    let record = record.map_err(WalSegmentDamage::RecordUndecodable)?;
    Ok(Some((record, RECORD_HEADER_LEN + payload_len + HASH_LEN)))
}

/// Reads a record's kind and payload length, or `None` when `rest` ends
/// before the length does.
///
/// A record that ends that early holds nothing that could be lost. It is
/// incomplete whatever its length was, so a part of the length is not
/// judged.
fn read_record_header(rest: &[u8]) -> Result<Option<(u8, usize)>, WalSegmentDamage> {
    let (magic, after_magic) = rest.split_at(rest.len().min(WAL_SEGMENT_RECORD_MAGIC.len()));
    if !WAL_SEGMENT_RECORD_MAGIC.starts_with(magic) {
        return Err(WalSegmentDamage::RecordMagicMismatch);
    }
    let Some((&kind, after_kind)) = after_magic.split_first() else {
        return Ok(None);
    };
    if kind != DISK_RECORD_FRAME && kind != DISK_RECORD_COMMIT {
        return Err(WalSegmentDamage::UnknownRecordKind(kind));
    }
    let Some(length) = after_kind.first_chunk() else {
        return Ok(None);
    };
    let length = u64::from_le_bytes(*length);
    usize::try_from(length)
        .ok()
        .filter(|&len| {
            if kind == DISK_RECORD_COMMIT {
                len == COMMIT_PAYLOAD_LEN
            } else {
                // A writer encodes a record in one allocation, which has
                // this limit. It keeps every sum below from overflowing.
                (FRAME_OVERHEAD_LEN..=isize::MAX.unsigned_abs()).contains(&len)
            }
        })
        .map(|len| Some((kind, len)))
        .ok_or(WalSegmentDamage::ImpossibleRecordLength { kind, length })
}

/// The payload at the start of `body`, checked against the digest behind it,
/// or `None` when `body` ends before the digest does.
fn checked_payload(
    kind: u8,
    payload_len: usize,
    body: &[u8],
) -> Result<Option<&[u8]>, WalSegmentDamage> {
    let digest = body
        .get(payload_len..)
        .and_then(<[u8]>::first_chunk::<HASH_LEN>);
    let Some(digest) = digest else {
        return Ok(None);
    };
    let payload = &body[..payload_len];
    if *digest != disk_record_digest(kind, payload) {
        return Err(WalSegmentDamage::RecordDigestMismatch);
    }
    Ok(Some(payload))
}

/// Refuses an incomplete frame that no torn write leaves.
///
/// `body` starts with the frame and ends before the record's digest does. A
/// complete last frame whose stored length was damaged ends up here with its
/// whole header, so the header decides. Where `body` ends inside the header,
/// it is shorter than any frame, and the frame is incomplete whatever its
/// length was.
fn check_incomplete_frame(payload_len: usize, body: &[u8]) -> Result<(), WalSegmentDamage> {
    let mismatch = WalSegmentDamage::FrameLengthMismatch {
        stored: super::len_u64(payload_len),
    };
    let states_this_length = |canonical_len: u64| {
        super::len_u64(FRAME_OVERHEAD_LEN).checked_add(canonical_len)
            == Some(super::len_u64(payload_len))
    };
    let stated = body
        .get(FRAME_PAYLOAD_LEN_AT..)
        .and_then(<[u8]>::first_chunk)
        .map(|len| u64::from_le_bytes(*len));
    if stated.is_some_and(|len| !states_this_length(len)) {
        return Err(mismatch);
    }
    let mut cursor = WalPayloadCursor::new(body);
    let header = match decode_frame_header(&mut cursor) {
        Ok(header) => header,
        Err(WalDecodeError::UnexpectedEof) => return Ok(()),
        Err(error) => return Err(WalSegmentDamage::RecordUndecodable(error)),
    };
    if header.compute_checksum() != header.header_checksum {
        return Err(WalSegmentDamage::FrameHeaderChecksumMismatch);
    }
    let repeated = cursor.read_u16().and_then(|_| cursor.read_u64());
    if repeated.is_ok_and(|len| !states_this_length(len)) {
        return Err(mismatch);
    }
    if let Some(at) = find_later_record(&header, body) {
        return Err(WalSegmentDamage::RecordAfterIncompleteRecord {
            next_offset: super::len_u64(RECORD_HEADER_LEN + at),
        });
    }
    Ok(())
}

/// Where in `body` an intact record starts that was written behind the frame
/// of `header`.
///
/// The payload of the frame may itself hold records, such as a copy of this
/// log or of another one. A record counts only if this frame's writer wrote
/// it to this segment at the same position or a later one. A copy of what the
/// log held before the frame has earlier positions.
fn find_later_record(header: &WalFrameHeader, body: &[u8]) -> Option<usize> {
    let continues =
        |writer_epoch, lsn: Lsn| writer_epoch == header.writer_epoch && lsn >= header.lsn;
    let later = |candidate: &[u8]| {
        let Ok(Some((kind, payload_len))) = read_record_header(candidate) else {
            return false;
        };
        let body = &candidate[RECORD_HEADER_LEN..];
        // Read the cheap part first: hashing every candidate would make the
        // search quadratic in the size of the payload.
        if kind == DISK_RECORD_FRAME {
            let written_later =
                decode_frame_header(&mut WalPayloadCursor::new(body)).is_ok_and(|found| {
                    found.segment_id == header.segment_id
                        && continues(found.writer_epoch, found.lsn)
                });
            return written_later
                && matches!(checked_payload(kind, payload_len, body), Ok(Some(_)));
        }
        matches!(checked_payload(kind, payload_len, body), Ok(Some(payload))
        if decode_commit(payload)
            .is_ok_and(|commit| continues(commit.writer_epoch, commit.last_lsn)))
    };
    body.windows(WAL_SEGMENT_RECORD_MAGIC.len())
        .enumerate()
        .filter(|(_, window)| window == WAL_SEGMENT_RECORD_MAGIC)
        .map(|(at, _)| at)
        .find(|&at| later(&body[at..]))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod codec_length_tests {
    use super::super::{
        encode_commit, encode_frame, PayloadCodecId, PayloadSchemaId, TransactionLocalIndex,
        WalCompressionKind, WalDurabilityMode, WalRecordKind, WalRecordPayload,
        WalRedactionPosture, WalTransactionId, WalTransactionKind, WriterEpochId,
    };
    use super::*;

    fn commit(fill: u8, number: u64) -> WalTransactionCommit {
        WalTransactionCommit {
            writer_epoch: WriterEpochId::from_hash([fill; 32]),
            transaction_id: WalTransactionId::from_hash([fill; 32]),
            transaction_kind: WalTransactionKind::SubmissionIntake,
            first_lsn: Lsn::from_raw(number),
            last_lsn: Lsn::from_raw(number),
            record_count: number,
            records_root: [fill; 32],
            affected_frontiers_root: [fill; 32],
            previous_committed_transaction_digest: [fill; 32],
            durability_mode: WalDurabilityMode::Buffered,
            schema_version: u16::from(fill),
            commit_digest: [fill; 32],
        }
    }

    fn frame(payload: Vec<u8>) -> WalFrame {
        let payload = WalRecordPayload::new(WalRecordKind::SubmissionAcceptedRecorded, 1, payload);
        WalFrame::new(
            WalFrameHeader {
                wal_version: 1,
                writer_epoch: WriterEpochId::from_hash([1; 32]),
                segment_id: WalSegmentId::from_raw(2),
                lsn: Lsn::from_raw(3),
                transaction_id: WalTransactionId::from_hash([4; 32]),
                transaction_local_index: TransactionLocalIndex::from_raw(5),
                record_kind: payload.kind,
                payload_len: super::super::len_u64(payload.canonical_bytes.len()),
                payload_digest: payload.digest(),
                payload_codec_id: PayloadCodecId::from_hash([6; 32]),
                payload_schema_id: PayloadSchemaId::from_hash([7; 32]),
                payload_schema_version: 1,
                canonical_encoding_version: 1,
                digest_domain: [8; 32],
                compression_kind: WalCompressionKind::None,
                encryption_or_redaction_posture: WalRedactionPosture::Present,
                previous_frame_digest: [9; 32],
                header_checksum: 0,
            },
            payload,
        )
    }

    #[test]
    fn every_commit_has_one_length() {
        for commit in [commit(0, 0), commit(0xFF, u64::MAX)] {
            let bytes = encode_commit(&commit);
            assert_eq!(bytes.len(), COMMIT_PAYLOAD_LEN);
            assert_eq!(decode_commit(&bytes), Ok(commit));
            let longer = [&bytes[..], &[0]].concat();
            for other in [&bytes[..bytes.len() - 1], &longer] {
                assert!(decode_commit(other).is_err());
            }
        }
        assert_eq!(COMMIT_PAYLOAD_LEN, 220, "the length the logs of today have");
    }

    #[test]
    fn a_frame_is_as_long_as_its_payload_and_a_constant() {
        for len in [0, 1, 513] {
            let frame = frame(vec![0xAB; len]);
            let bytes = encode_frame(&frame);
            assert_eq!(bytes.len(), FRAME_OVERHEAD_LEN + len);
            let stated = bytes[FRAME_PAYLOAD_LEN_AT..].first_chunk().unwrap();
            assert_eq!(usize::try_from(u64::from_le_bytes(*stated)), Ok(len));
            assert_eq!(decode_frame(&bytes), Ok(frame));
        }
    }
}
