// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! What a receipt can and cannot show for a decision.
//!
//! Every piece of evidence is a [`FileEvidence`]: a value, or the reason
//! there is none. Nothing here makes a runtime identifier up. Each
//! identifier is built only from bytes or a number somebody hands in, and
//! none has a default.

use std::fmt;

use crate::{write_hex, CausalSiteId, FileContentDigest, DIGEST_LEN};

/// Domain prefix for the in-memory reference's content revisions.
const REVISION_DOMAIN: &[u8] = b"echo:file-aperture:revision:v1";

/// Declares a name made of thirty-two opaque bytes. It can be built only
/// from bytes, and it has no `Default`.
macro_rules! opaque_name {
    ($(#[$docs:meta])* $name:ident) => {
        $(#[$docs])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; DIGEST_LEN]);

        impl $name {
            /// Wraps the thirty-two bytes the name consists of.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
                Self(bytes)
            }

            /// Returns the bytes the name was built from.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_hex(f, &self.0)
            }
        }
    };
}

opaque_name! {
    /// One revision of one causal site's content, as the aperture that
    /// issued it names it.
    ///
    /// A site gets a new revision each time its content is written, so a
    /// site that changed and came back to the same bytes is at another
    /// revision. A host compares two revisions from one aperture for
    /// equality and reads nothing else from them. A revision is not a basis:
    /// a proposal names a [`FileBasisToken`](crate::FileBasisToken).
    FileContentRevision
}

impl FileContentRevision {
    /// The in-memory reference's name for the content a causal site holds
    /// after `generation` changes.
    pub(crate) fn derive(
        causal_site: CausalSiteId,
        generation: u64,
        digest: FileContentDigest,
    ) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(REVISION_DOMAIN);
        hasher.update(causal_site.as_bytes());
        hasher.update(&generation.to_le_bytes());
        hasher.update(digest.as_bytes());
        Self(*hasher.finalize().as_bytes())
    }
}

opaque_name! {
    /// The runtime's identity for one submission.
    ///
    /// It is not the caller's [`FileOperationId`](crate::FileOperationId)
    /// and not a commit.
    ///
    /// Like every runtime identifier here it has no default, so none can be
    /// had without bytes from somewhere:
    ///
    /// ```compile_fail
    /// let submission = echo_file_aperture::FileSubmissionId::default();
    /// ```
    FileSubmissionId
}

opaque_name! {
    /// The runtime's identity for one commit in a worldline's history.
    FileCommitId
}

opaque_name! {
    /// The runtime's root digest of a worldline's whole state at one point.
    FileStateRoot
}

opaque_name! {
    /// Names the record a runtime retained of a decision, so that whoever
    /// holds the receipt can say which record backs it.
    FileEvidenceRef
}

/// The number of the worldline tick that settled a proposal.
///
/// It is a position in the runtime's history and not a time.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileSettlementTick(u64);

impl FileSettlementTick {
    /// Wraps a tick number a runtime reported.
    #[must_use]
    pub const fn from_u64(tick: u64) -> Self {
        Self(tick)
    }

    /// Returns the tick number.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FileSettlementTick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One piece of evidence: its value, or why there is none.
///
/// It is not an `Option`, because `None` does not say why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileEvidence<T> {
    /// The evidence, as whoever holds it reported it.
    Available(T),
    /// There is no value to report, for the stated reason.
    Unavailable(FileEvidenceGap),
}

impl<T> FileEvidence<T> {
    /// Returns the value, when there is one.
    #[must_use]
    pub const fn available(&self) -> Option<&T> {
        match self {
            Self::Available(value) => Some(value),
            Self::Unavailable(_) => None,
        }
    }

    /// Returns why there is no value, when there is none.
    #[must_use]
    pub const fn gap(&self) -> Option<FileEvidenceGap> {
        match self {
            Self::Available(_) => None,
            Self::Unavailable(gap) => Some(*gap),
        }
    }
}

/// Why a piece of evidence is unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileEvidenceGap {
    /// The aperture has no runtime behind it, so there is no such
    /// identifier.
    NoRuntime,
    /// The aperture answered the proposal itself and submitted nothing to
    /// its runtime.
    NotSubmitted,
    /// The proposal was refused, so there is nothing of this kind.
    Refused,
    /// The proposal's basis names no revision that the aperture could
    /// verify.
    UnverifiedBasis,
    /// It may exist. What answered the proposal does not report it.
    NotReported,
}

impl fmt::Display for FileEvidenceGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoRuntime => "the aperture has no runtime",
            Self::NotSubmitted => "nothing was submitted to the runtime",
            Self::Refused => "the proposal was refused",
            Self::UnverifiedBasis => "the basis names no revision the aperture could verify",
            Self::NotReported => "the aperture does not report it",
        })
    }
}

/// What a runtime retained of the decision in a receipt.
///
/// Each field is present in every receipt. One the aperture cannot supply
/// says why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileRuntimeEvidence {
    /// The record the runtime retained of the decision.
    pub reference: FileEvidence<FileEvidenceRef>,
    /// The submission the proposal was made to the runtime as.
    pub submission: FileEvidence<FileSubmissionId>,
    /// The commit of the tick that settled the proposal. For a refusal it is
    /// the commit that recorded the refusal, and it holds none of the
    /// proposed bytes.
    pub commit: FileEvidence<FileCommitId>,
    /// The state root that tick started from.
    pub state_root_before: FileEvidence<FileStateRoot>,
    /// The state root that tick ended at.
    pub state_root_after: FileEvidence<FileStateRoot>,
    /// The number of that tick.
    pub tick: FileEvidence<FileSettlementTick>,
}

impl FileRuntimeEvidence {
    /// The evidence of an aperture that can supply none of it, for `gap`.
    #[must_use]
    pub const fn unavailable(gap: FileEvidenceGap) -> Self {
        Self {
            reference: FileEvidence::Unavailable(gap),
            submission: FileEvidence::Unavailable(gap),
            commit: FileEvidence::Unavailable(gap),
            state_root_before: FileEvidence::Unavailable(gap),
            state_root_after: FileEvidence::Unavailable(gap),
            tick: FileEvidence::Unavailable(gap),
        }
    }
}
