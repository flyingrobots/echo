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

use thiserror::Error;

use super::log_directory::LogDirectory;
use super::segment_scan::scan_segment;
use super::{
    decode_tick_receipt_records, Hash, SubmissionAcceptanceRecord, WalFrame, WalRecordKind,
    WalSegmentId, WalStoreError, WalSubmissionEnvelopeRecord, WalTransactionKind, WAL_REMOVED_DIR,
    WAL_SEGMENT_REWRITE_SUFFIX,
};
use crate::worldline::WorldlineId;
use crate::IngressEnvelope;

/// One file in the `removed` directory of a log.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalUnfinishedPiece {
    /// The file's name.
    pub file_name: String,
    /// What the piece holds, or why that is not known.
    pub contents: Result<WalPieceContents, WalPieceUnreadable>,
}

/// What a piece holds, as far as its whole frames say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalPieceContents {
    /// The segment the bytes were cut from.
    pub segment_id: WalSegmentId,
    /// Where they were in that segment.
    pub offset: u64,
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

/// Why a file in the `removed` directory does not say what it holds.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum WalPieceUnreadable {
    /// Recovery gives no file such a name.
    #[error("the name is not one that recovery gives")]
    UnknownName,
    /// The file could not be read.
    #[error("the file cannot be read: {0}")]
    Io(String),
    /// The file does not hold the bytes that its name states.
    #[error("the bytes do not have the digest in the name")]
    DigestMismatch,
    /// The bytes are the ones that were cut, and are not understood.
    #[error("the bytes cannot be decoded: {0}")]
    Undecodable(String),
}

/// Reports every file in the `removed` directory of `log`, by name.
///
/// A file that a crash left without its final name is not a piece: the segment
/// still holds those bytes, and the next recovery cuts them again.
pub(super) fn read_unfinished_pieces(
    log: &LogDirectory,
) -> Result<Vec<WalUnfinishedPiece>, WalStoreError> {
    let mut paths = log.entries(Path::new(WAL_REMOVED_DIR))?;
    paths.retain(|path| {
        path.extension()
            .is_none_or(|extension| extension != WAL_SEGMENT_REWRITE_SUFFIX)
    });
    paths.sort();
    Ok(paths
        .iter()
        .map(|path| {
            let file_name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let contents = read_piece(&file_name, || log.read(path));
            WalUnfinishedPiece {
                file_name,
                contents,
            }
        })
        .collect())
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
    file_name: &str,
    read: impl FnOnce() -> io::Result<Vec<u8>>,
) -> Result<WalPieceContents, WalPieceUnreadable> {
    let (segment_id, offset, digest) =
        place_in(file_name).ok_or(WalPieceUnreadable::UnknownName)?;
    let bytes = read().map_err(|error| WalPieceUnreadable::Io(error.to_string()))?;
    if blake3::hash(&bytes) != digest {
        return Err(WalPieceUnreadable::DigestMismatch);
    }
    let undecodable = |error: WalStoreError| WalPieceUnreadable::Undecodable(error.to_string());
    let frames = scan_segment(segment_id, &bytes)
        .map_err(undecodable)?
        .frames;
    let mut contents = WalPieceContents {
        segment_id,
        offset: super::len_u64(offset),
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
        add_names(&mut contents, frame).map_err(WalPieceUnreadable::Undecodable)?;
    }
    Ok(contents)
}

/// The segment, the offset and the digest in a file name that recovery gives.
fn place_in(file_name: &str) -> Option<(WalSegmentId, usize, blake3::Hash)> {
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
        WalRecordKind::TickReceiptRecorded | WalRecordKind::ActionAttemptRecorded => {
            WalTransactionKind::SchedulerTick
        }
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
