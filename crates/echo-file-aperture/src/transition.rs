// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The transition that moves a binding from one host file site to another.

use std::fmt;

use crate::{
    CausalSiteId, FileApertureError, FileBindingNotHeld, FileBindingScope, FileBindingVersion,
    FileReadingCoordinate, FileSiteId, FileSiteIdentityPosture, FileSiteResolution, DIGEST_LEN,
};

/// What happened to a file so that it has another host file site.
///
/// The host says which it was, and vouches that the two host file sites are
/// one file. An aperture keeps the claim and does not check it against the
/// evidence, except that an identity upgrade has to be to stronger evidence.
/// So a rename between two host file sites at one path is taken, and so is a
/// replacement at another path. The record shows neither path. It holds the
/// two host file sites, and one that a platform identity identified does not
/// depend on a path at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileTransitionEvent {
    /// The file is found at another path. A file identified by a platform
    /// identity keeps its host file site then, and needs no transition.
    Rename,
    /// Another host object took the file's place at its path, and it
    /// represents the same logical content.
    Replacement,
    /// The host identifies the same file by stronger evidence than before.
    IdentityUpgrade,
}

impl FileTransitionEvent {
    /// The byte this event enters a history as.
    const fn tag(self) -> u8 {
        match self {
            Self::Rename => 1,
            Self::Replacement => 2,
            Self::IdentityUpgrade => 3,
        }
    }
}

impl fmt::Display for FileTransitionEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rename => "rename",
            Self::Replacement => "replacement",
            Self::IdentityUpgrade => "identity upgrade",
        })
    }
}

/// What an aperture recorded of one transition: a binding of one causal site
/// that moved from one host file site to another.
///
/// It links the version the transition ended to the one it began. Each of
/// the two has its own [`FileBindingRecord`](crate::FileBindingRecord), and
/// the first ends at the coordinate the second begins at.
///
/// More evidence may be added to it, so other crates read its fields and
/// cannot build one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileBindingTransition {
    /// What the host said happened.
    pub event: FileTransitionEvent,
    /// The scope both bindings hold in.
    pub scope: FileBindingScope,
    /// The causal site, which is the same before and after.
    pub causal_site: CausalSiteId,
    /// The host file site it was bound to, and the strength of its evidence.
    pub from: FileSiteResolution,
    /// The host file site it is bound to now, and the strength of its
    /// evidence.
    pub to: FileSiteResolution,
    /// The version the transition ended.
    pub ended: FileBindingVersion,
    /// The version the transition began.
    pub began: FileBindingVersion,
    /// The coordinate the transition moved the aperture to.
    pub at: FileReadingCoordinate,
}

/// Why an aperture did not move a binding. Nothing changed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileTransitionError {
    /// The evidence for one of the two host file sites identifies nothing.
    #[error("the evidence for a host file site is not valid: {0}")]
    Evidence(#[from] FileApertureError),
    /// The version to end is not held at the host file site to move from.
    #[error(transparent)]
    NotHeld(#[from] FileBindingNotHeld),
    /// The host file site to move from holds another binding too. Moving one
    /// would leave the other to resolve, and nobody decided between them.
    #[error("file site {host_site} has more than one binding, and none of them moves")]
    AmbiguousHostSite {
        /// The host file site to move from.
        host_site: FileSiteId,
    },
    /// The host file site to move to holds a binding already.
    #[error("file site {host_site} has a binding already")]
    HostSiteBound {
        /// The host file site to move to.
        host_site: FileSiteId,
    },
    /// An identity upgrade named evidence that is not stronger than what
    /// identified the file before.
    #[error("an identity upgrade from {from:?} to {to:?} is not to stronger evidence")]
    NotStronger {
        /// The strength of the evidence before.
        from: FileSiteIdentityPosture,
        /// The strength of the evidence the upgrade named.
        to: FileSiteIdentityPosture,
    },
}

/// The history an aperture has after `causal_site` moved to `to`, given the
/// history it had before.
///
/// It is one entry, so there is no coordinate between the end of one version
/// and the beginning of the next. The host file site the causal site moved
/// from needs no entry of its own, and neither do the two versions: the
/// history says already where the causal site was bound, and how often.
pub(crate) fn moved_in(
    history: [u8; DIGEST_LEN],
    event: FileTransitionEvent,
    causal_site: CausalSiteId,
    to: FileSiteId,
) -> [u8; DIGEST_LEN] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-aperture.binding-moved.v1");
    hasher.update(&history);
    hasher.update(&[event.tag()]);
    hasher.update(causal_site.as_bytes());
    hasher.update(to.as_bytes());
    *hasher.finalize().as_bytes()
}
