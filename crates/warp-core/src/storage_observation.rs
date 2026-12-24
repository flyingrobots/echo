// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What a look at uncertain storage established.

use thiserror::Error;

/// The outcome of looking for something in storage that may have failed.
///
/// The inability to establish a fact is not evidence of its absence. A failed
/// look is therefore never `Absent`, and only `Absent` permits a conclusion
/// that rests on the thing not being there.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "an indeterminate observation must not be taken for an absent one"]
pub enum StorageObservation<T> {
    /// It is there.
    Present(T),
    /// The look succeeded, and it is not there.
    Absent,
    /// Storage did not establish either.
    Indeterminate(StorageObservationFailure),
}

/// Why storage did not establish whether something is there.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorageObservationFailure {
    /// The look itself failed. It can succeed when storage works again.
    #[error("storage could not be read: {0}")]
    NotRead(String),
    /// Storage was read, and what it holds does not say. Another look gives
    /// the same.
    #[error("what storage holds does not say: {0}")]
    NotUnderstood(String),
}
