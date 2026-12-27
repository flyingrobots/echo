// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Reports what the unfinished pieces of a log name.
//!
//! Writable recovery cuts a transaction without a whole commit from the end of
//! the log and keeps its bytes in the `removed` directory. An operation in such
//! a piece may have been decided, and the commit may have been lost later. The
//! report only says what is there. It decides nothing.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use super::log_directory::LogDirectory;
use super::segment_scan::scan_segment;
use super::{
    decode_tick_receipt_records, Hash, SubmissionAcceptanceRecord, WalFrame, WalRecordKind,
    WalSegmentId, WalStoreError, WalSubmissionEnvelopeRecord, WalTransactionKind, WAL_REMOVED_DIR,
};
use crate::worldline::WorldlineId;
use crate::{IngressEnvelope, StorageObservation, StorageObservationFailure};

/// The files in the `removed` directory of a log, each kind by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalRemovedFiles {
    /// The pieces: the files whose names recovery gives.
    pub pieces: Vec<WalUnfinishedPiece>,
    /// The names of all other files. They change nothing. One that ends in
    /// `.rewrite-tmp` is what a stop left while a piece was written. The segment
    /// still held those bytes, and the next recovery cut them again.
    pub other_files: Vec<String>,
}

/// Bytes that recovery cut off a segment and kept.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalUnfinishedPiece {
    /// The file's name.
    pub file_name: String,
    /// The segment the bytes were cut from.
    pub segment_id: WalSegmentId,
    /// Where they were in that segment.
    pub offset: u64,
    /// What the piece holds. It is absent if the file was gone when it was read
    /// after its name had been listed, and then nobody knows what it named. It is
    /// indeterminate if the file could not be read, if its bytes do not have the
    /// digest in its name, or if they cannot be decoded.
    pub contents: StorageObservation<WalPieceContents>,
}

/// What a piece holds, as far as its whole frames say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalPieceContents {
    /// The kinds of the whole frames, in their order.
    pub record_kinds: Vec<WalRecordKind>,
    /// The kind of the transaction, if the first whole frame shows it.
    pub transaction_kind: Option<WalTransactionKind>,
    /// The submissions the whole frames name: of an acceptance, a refusal, a
    /// Tick or an attempt.
    pub submissions: BTreeSet<Hash>,
    /// The occurrence keys of the requests in it. A key is unique in its
    /// worldline.
    pub occurrence_keys: BTreeSet<(WorldlineId, Hash)>,
}

impl WalPieceContents {
    /// Whether the piece names no operation. Something was cut off, and nothing
    /// here tells whose it was. It does not show that it was nobody's.
    #[must_use]
    pub fn names_nothing(&self) -> bool {
        self.submissions.is_empty() && self.occurrence_keys.is_empty()
    }
}

/// Reports every file in the `removed` directory of `log`.
pub(super) fn read_removed_files(log: &LogDirectory) -> Result<WalRemovedFiles, WalStoreError> {
    let mut paths = log.entries(Path::new(WAL_REMOVED_DIR))?;
    paths.sort();
    let mut files = WalRemovedFiles::default();
    for path in paths {
        let file_name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some((segment_id, offset, digest)) = place_in(&file_name) else {
            files.other_files.push(file_name);
            continue;
        };
        files.pieces.push(WalUnfinishedPiece {
            contents: read_piece(segment_id, digest, log.read(&path)),
            file_name,
            segment_id,
            offset: super::len_u64(offset),
        });
    }
    Ok(files)
}

/// The name of the file that keeps bytes with `digest`, cut from `segment_id`
/// at `offset`.
pub(super) fn piece_name(segment_id: WalSegmentId, offset: usize, digest: blake3::Hash) -> String {
    format!(
        "segment-{:020}-at-{offset}-{}.bin",
        segment_id.as_u64(),
        digest.to_hex(),
    )
}

fn read_piece(
    segment_id: WalSegmentId,
    digest: blake3::Hash,
    read: io::Result<Vec<u8>>,
) -> StorageObservation<WalPieceContents> {
    let not_understood = |why: String| {
        StorageObservation::Indeterminate(StorageObservationFailure::NotUnderstood(why))
    };
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return StorageObservation::Absent,
        Err(error) => {
            return StorageObservation::Indeterminate(StorageObservationFailure::NotRead(
                error.to_string(),
            ))
        }
    };
    if blake3::hash(&bytes) != digest {
        return not_understood("the bytes do not have the digest in the name".to_owned());
    }
    match decode_piece(segment_id, &bytes) {
        Ok(contents) => StorageObservation::Present(contents),
        Err(why) => not_understood(why),
    }
}

fn decode_piece(segment_id: WalSegmentId, bytes: &[u8]) -> Result<WalPieceContents, String> {
    let frames = scan_segment(segment_id, bytes)
        .map_err(|error| error.to_string())?
        .frames;
    let mut contents = WalPieceContents {
        record_kinds: frames
            .iter()
            .map(|frame| frame.header.record_kind)
            .collect(),
        transaction_kind: frames
            .first()
            .and_then(|frame| transaction_starting_with(frame.header.record_kind)),
        submissions: BTreeSet::new(),
        occurrence_keys: BTreeSet::new(),
    };
    for frame in &frames {
        add_names(&mut contents, frame)?;
    }
    Ok(contents)
}

/// The segment, the offset and the digest in a file name that recovery gives.
pub(super) fn place_in(file_name: &str) -> Option<(WalSegmentId, usize, blake3::Hash)> {
    let place = file_name.strip_prefix("segment-")?.strip_suffix(".bin")?;
    let (segment, rest) = place.split_once("-at-")?;
    let (offset, digest) = rest.split_once('-')?;
    let segment = WalSegmentId::from_raw(segment.parse().ok()?);
    let offset = offset.parse().ok()?;
    let digest = blake3::Hash::from_hex(digest).ok()?;
    (piece_name(segment, offset, digest) == file_name).then_some((segment, offset, digest))
}

fn add_names(contents: &mut WalPieceContents, frame: &WalFrame) -> Result<(), String> {
    let payload = &frame.payload.canonical_bytes;
    let kind = frame.header.record_kind;
    let reason = |error: &dyn std::fmt::Display| format!("{}: {error}", kind.label());
    match kind {
        WalRecordKind::SubmissionAcceptedRecorded => {
            let record = SubmissionAcceptanceRecord::from_payload_bytes(payload)
                .map_err(|error| reason(&error))?;
            contents.submissions.insert(record.submission_id);
        }
        WalRecordKind::SubmissionEnvelopeRetained => {
            let record = WalSubmissionEnvelopeRecord::from_payload_bytes(payload)
                .map_err(|error| reason(&error))?;
            let envelope = IngressEnvelope::from_retained_bytes(&record.retained_envelope_bytes)
                .map_err(|error| reason(&error))?;
            if let Some(occurrence) = envelope.occurrence() {
                let key = occurrence.occurrence_key_digest();
                contents
                    .occurrence_keys
                    .insert((record.head_key.worldline_id, key));
            }
        }
        WalRecordKind::TickReceiptRecorded => {
            let members = decode_tick_receipt_records(payload).map_err(|error| reason(&error))?;
            contents.submissions.extend(
                members
                    .iter()
                    .map(|member| member.receipt_ref.submission_id),
            );
        }
        #[cfg(feature = "trusted_runtime")]
        WalRecordKind::ActionAdmissionRefusalRecorded => {
            let record = crate::echo_operation::decode_admission_refusal_record(payload)
                .map_err(|error| reason(&error.0))?;
            contents.submissions.insert(record.submission_id);
        }
        #[cfg(feature = "trusted_runtime")]
        WalRecordKind::ActionAttemptRecorded => {
            let record = crate::echo_operation::AttemptRecordV1::decode(payload)
                .map_err(|error| reason(&error.0))?;
            contents
                .submissions
                .extend(record.members.iter().map(|member| member.submission_id));
        }
        // A build without the runtime cannot read these two, and says so.
        #[cfg(not(feature = "trusted_runtime"))]
        WalRecordKind::ActionAdmissionRefusalRecorded | WalRecordKind::ActionAttemptRecorded => {
            return Err(reason(&"this build has no trusted runtime"));
        }
        // The other records of these transactions name no submission that an
        // earlier one did not name.
        _ => {}
    }
    Ok(())
}

/// The transaction that starts with a record of `kind`, for those that Echo's
/// runtime writes.
const fn transaction_starting_with(kind: WalRecordKind) -> Option<WalTransactionKind> {
    Some(match kind {
        WalRecordKind::SubmissionAcceptedRecorded
        | WalRecordKind::ActionAdmissionRefusalRecorded => WalTransactionKind::SubmissionIntake,
        WalRecordKind::TickReceiptRecorded
        | WalRecordKind::SlotOutcomeRecorded
        | WalRecordKind::ActionAttemptRecorded => WalTransactionKind::SchedulerTick,
        WalRecordKind::ExecutableOperationContextRetained => WalTransactionKind::RuntimePosture,
        WalRecordKind::ExecutableOperationPackageInstalled => {
            WalTransactionKind::ExecutableOperationInstallation
        }
        WalRecordKind::ExecutableOperationExecutionRecorded => {
            WalTransactionKind::ExecutableOperationTick
        }
        WalRecordKind::TopologyStrandForkRecorded => WalTransactionKind::TopologyIntent,
        WalRecordKind::CausalAnchorFactRecorded => WalTransactionKind::CausalAnchorAdmission,
        WalRecordKind::ExternalActionRequestRecorded => WalTransactionKind::ExternalActionRequest,
        WalRecordKind::ExternalActionClaimRecorded => WalTransactionKind::ExternalActionClaim,
        WalRecordKind::ExternalActionSettlementRecorded => {
            WalTransactionKind::ExternalActionSettlement
        }
        _ => return None,
    })
}
