// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Reports what a log holds that leaves the outcome of an operation in doubt
//! (flyingrobots/echo#1843). The report decides nothing.

use super::{
    decode_trusted_runtime_wal_payload, BTreeMap, Hash, RecoveryScanReport, TrustedRuntimeWal,
    TrustedRuntimeWalError, TrustedRuntimeWalStore, WalRecordKind, WriterEpochId,
};
use crate::causal_wal::{
    Lsn, SubmissionAcceptanceRecord, WalRecoveryError, WalRemovedFiles, WalStoreError,
    WalUnfinishedPiece,
};
use crate::echo_operation::{admission_refusal_kind_v1, decode_admission_refusal_record};
use crate::{
    EchoOperationInvocationAdmissionErrorKind, StorageObservation, StorageObservationFailure,
};

/// What a log holds that leaves the outcome of an operation in doubt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnfinishedWork {
    /// What recoveries cut off the log and kept, by file name: those of
    /// earlier openings, and those of this host after a failed write.
    pub pieces: Vec<WalUnfinishedPiece>,
    /// The names of the files beside the pieces that are none. They change
    /// nothing.
    pub other_files: Vec<String>,
    /// Refusals that may have replaced another outcome, by position.
    pub late_grant_refusals: Vec<LateGrantRefusal>,
}

/// A committed refusal of a submission for its grant, made by a later opening
/// of the log than the one that accepted the submission.
///
/// The opening that accepted it can have decided it otherwise and lost that
/// decision. The refusal is evidence, not proof of what was decided first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LateGrantRefusal {
    /// The submission that was refused.
    pub submission_id: Hash,
    /// Where the refusal is in the log.
    pub refused_at: Lsn,
    /// The writer epoch of the opening that accepted the submission.
    pub accepted_in: WriterEpochId,
    /// The writer epoch of the opening that refused it.
    pub refused_in: WriterEpochId,
    /// The admission policy it was refused under.
    pub admission_policy_id: Hash,
}

impl TrustedRuntimeWal {
    /// Reports what the log holds that leaves the outcome of an operation in
    /// doubt. The log is read now, so the report covers every earlier opening
    /// and what this host cut off after a failed write.
    ///
    /// The report decides nothing. Echo still takes an operation that only a
    /// piece names for one it never saw, and decides a submission again whose
    /// decision is only in a piece.
    ///
    /// [`StorageObservation::Absent`] says that the log was read and holds
    /// nothing of the kind. It cannot say that a file deleted from the log's `removed`
    /// directory was never there. After a storage failure, or if the log lacks
    /// the last commit this host knows, the answer is
    /// [`StorageObservation::Indeterminate`].
    pub fn unfinished_work(&self) -> StorageObservation<UnfinishedWork> {
        match self.read_unfinished_work() {
            Ok(work) if work == UnfinishedWork::default() => StorageObservation::Absent,
            Ok(work) => StorageObservation::Present(work),
            Err(error) => StorageObservation::Indeterminate(not_established(&error)),
        }
    }

    fn read_unfinished_work(&self) -> Result<UnfinishedWork, TrustedRuntimeWalError> {
        if self.storage_failed() {
            return Err(TrustedRuntimeWalError::StorageFailed);
        }
        let files = match &self.store {
            TrustedRuntimeWalStore::Filesystem(store) => store.removed_files()?,
            TrustedRuntimeWalStore::InMemory(_) => WalRemovedFiles::default(),
        };
        Ok(UnfinishedWork {
            pieces: files.pieces,
            other_files: files.other_files,
            late_grant_refusals: late_grant_refusals(&self.read_log()?)?,
        })
    }
}

/// Whether the log could not be read, or was read and does not say.
pub(super) fn not_established(error: &TrustedRuntimeWalError) -> StorageObservationFailure {
    match error {
        TrustedRuntimeWalError::StorageFailed
        | TrustedRuntimeWalError::KnownEndMissing
        | TrustedRuntimeWalError::Store(WalStoreError::Io(_))
        | TrustedRuntimeWalError::Recovery(WalRecoveryError::Store(
            WalStoreError::Io(_) | WalStoreError::SegmentMissing(_),
        )) => StorageObservationFailure::NotRead(error.to_string()),
        _ => StorageObservationFailure::NotUnderstood(error.to_string()),
    }
}

fn late_grant_refusals(
    log: &RecoveryScanReport,
) -> Result<Vec<LateGrantRefusal>, TrustedRuntimeWalError> {
    let mut accepted_in = BTreeMap::new();
    let mut late = Vec::new();
    // The report has the transactions in the order of the log.
    for transaction in &log.transactions {
        let Some(frame) = transaction.frames.first() else {
            continue;
        };
        let payload = &frame.payload.canonical_bytes;
        let epoch = frame.header.writer_epoch;
        match frame.header.record_kind {
            WalRecordKind::SubmissionAcceptedRecorded => {
                let accepted = SubmissionAcceptanceRecord::from_payload_bytes(payload)
                    .map_err(decode_trusted_runtime_wal_payload)?;
                accepted_in.insert(accepted.submission_id, epoch);
            }
            WalRecordKind::ActionAdmissionRefusalRecorded => {
                let refusal = decode_admission_refusal_record(payload).map_err(|error| {
                    TrustedRuntimeWalError::EchoOperationExecutionMismatch { detail: error.0 }
                })?;
                let for_its_grant = matches!(
                    admission_refusal_kind_v1(&refusal),
                    Some(EchoOperationInvocationAdmissionErrorKind::AuthorityGrantMismatch)
                );
                let Some(&accepted_in) = accepted_in.get(&refusal.submission_id) else {
                    continue;
                };
                if for_its_grant && accepted_in != epoch {
                    late.push(LateGrantRefusal {
                        submission_id: refusal.submission_id,
                        refused_at: frame.header.lsn,
                        accepted_in,
                        refused_in: epoch,
                        admission_policy_id: refusal.admission_policy_id,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(late)
}
