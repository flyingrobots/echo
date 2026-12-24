// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What a look at uncertain storage established.

/// The outcome of looking for something in storage that may have failed.
///
/// The inability to establish a fact is not evidence of its absence. A failed
/// look is therefore never `Absent`, and only `Absent` permits a conclusion
/// that rests on the thing not being there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "an indeterminate observation must not be taken for an absent one"]
pub enum StorageObservation<T, E> {
    /// It is there.
    Present(T),
    /// Storage was read as far as needed, and it is not there.
    Absent,
    /// Storage did not establish either.
    Indeterminate(E),
}
