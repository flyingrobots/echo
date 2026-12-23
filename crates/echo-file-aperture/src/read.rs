// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What a caller is told when it does not get what it asked to read.
//!
//! Discovering a site and reading its content are two authorities, and
//! neither implies the other. So [`FileAperture::resolve`] and
//! [`FileAperture::projection`] fail with two types, and only the second can
//! say that a site is there and its content is not for the caller.
//!
//! What an aperture that enforces a policy answers for a host file site:
//!
//! | The caller may    | `resolve`, present | `resolve`, absent | `projection`, present | `projection`, absent |
//! | ----------------- | ------------------ | ----------------- | --------------------- | -------------------- |
//! | do neither        | `Denied`           | `Denied`          | `Denied`              | `Denied`             |
//! | discover          | the causal site    | `Absent`          | `ContentDenied`       | `Absent`             |
//! | read content      | `Denied`           | `Denied`          | the reading           | `Denied`             |
//! | do both           | the causal site    | `Absent`          | the reading           | `Absent`             |
//!
//! `Unresolved` is not a softer `Absent`. An aperture without a policy tells
//! it to everybody. One with a policy tells a caller that may discover the
//! site `Absent` when no binding is held for it or the binding names a causal
//! site that holds nothing, and `Unresolved` only when more than one binding
//! is declared. It tells every other caller `Denied`.
//!
//! [`FileAperture::resolve`]: crate::FileAperture::resolve
//! [`FileAperture::projection`]: crate::FileAperture::projection

use crate::FileBindingFailure;

/// Why [`FileAperture::resolve`](crate::FileAperture::resolve) named no
/// causal site.
///
/// It says nothing of a site's content, whatever the caller may read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileDiscoveryError {
    /// The caller may not discover the site.
    ///
    /// It is one value with nothing in it, so it is the same for a site that
    /// is there and for one that is not. It is not evidence of either.
    #[error("the request was denied")]
    Denied,
    /// Nothing is there, and the caller has the authority to be told so.
    #[error("no file is there")]
    Absent,
    /// The aperture cannot say which causal site is meant.
    #[error("the file site is unresolved: {0}")]
    Unresolved(FileBindingFailure),
    /// Storage failed before the aperture knew the answer. It is not known
    /// whether the site is there.
    ///
    /// A caller that may not discover the site is told
    /// [`FileDiscoveryError::Denied`] and never this.
    #[error("storage failed before the file site was resolved: {detail}")]
    StorageFailed {
        /// What failed.
        detail: String,
    },
}

/// Why [`FileAperture::projection`](crate::FileAperture::projection) gave no
/// reading.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileReadError {
    /// The caller may not have the answer to this request.
    ///
    /// It is one value with nothing in it, so it is the same for a site that
    /// is there and for one that is not. A caller that may read content and
    /// may not discover gets it for a site that is absent.
    #[error("the request was denied")]
    Denied,
    /// A file is there, which the caller may discover, and the caller may not
    /// read its content.
    #[error("a file is there, and reading its content was denied")]
    ContentDenied,
    /// Nothing is there, and the caller has the authority to be told so.
    #[error("no file is there")]
    Absent,
    /// The aperture cannot say which causal site is meant.
    #[error("the file site is unresolved: {0}")]
    Unresolved(FileBindingFailure),
    /// Storage failed before the aperture had the answer this caller may have.
    /// It says nothing of what the site holds.
    ///
    /// A caller without authority is told [`FileReadError::Denied`] and never
    /// this. So is one that may read content and not discover, when the
    /// aperture knows that the site is absent.
    #[error("storage failed before the file was read: {detail}")]
    StorageFailed {
        /// What failed. It does not say that the site is absent.
        detail: String,
    },
}
