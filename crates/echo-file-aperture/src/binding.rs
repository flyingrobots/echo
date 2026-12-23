// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lifetime of a binding, and the records an aperture keeps of it.

use std::collections::BTreeMap;
use std::fmt;

use crate::{
    ensure_len_fits, CausalSiteId, FileApertureError, FileBindingFailure, FileBindingTransition,
    FileReadingCoordinate, FileSiteBinding, FileSiteId, FileSiteResolution, FileTransitionError,
    FileTransitionEvent, DIGEST_LEN,
};

/// Which of a causal site's bindings one is, counted from one.
///
/// A causal site's binding gets the next version each time it is declared
/// after it ended, and each time it moves to another host file site. A
/// version is never given to a second binding of the same causal site.
/// Versions of two causal sites' bindings say nothing about each other.
///
/// A version is unique only within one life of an aperture: one that is
/// started again without storage counts from one again. An implementation
/// whose records outlive it has to carry its
/// [`FileApertureIncarnation`](crate::FileApertureIncarnation) beside each
/// version, or go on counting where it stopped.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileBindingVersion(u64);

impl FileBindingVersion {
    /// Wraps a version number, such as one a host stored. Zero is the version
    /// of no binding.
    #[must_use]
    pub const fn from_u64(version: u64) -> Self {
        Self(version)
    }

    /// Returns the version number.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FileBindingVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What an aperture recorded of one binding: its declaration, and its end
/// once it has one.
///
/// A [transition](FileBindingTransition) ends one binding and begins the
/// next, both at one coordinate.
///
/// Both coordinates are those the change moved the aperture to. So the
/// binding held for every reading from `declared_at` until the one at
/// `ended_at`, which is the first it did not hold for.
///
/// More evidence may be added to it, so other crates read its fields and
/// cannot build one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileBindingRecord {
    /// The scope and the two sites the binding named.
    pub binding: FileSiteBinding,
    /// Which binding of its causal site it is.
    pub version: FileBindingVersion,
    /// The coordinate that its declaration, or the transition that began it,
    /// moved the aperture to.
    pub declared_at: FileReadingCoordinate,
    /// The coordinate that its end, or the transition that ended it, moved the
    /// aperture to. A binding that is held has none.
    pub ended_at: Option<FileReadingCoordinate>,
}

/// An aperture was asked to end a version of a binding that it does not
/// hold: one that was never declared to it, or one that already ended. A
/// later version may be held. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "version {version} of a binding of file site {} to causal site {} is not held in scope {}",
    .binding.host_site, .binding.causal_site, .binding.scope
)]
pub struct FileBindingNotHeld {
    /// The binding that was to end.
    pub binding: FileSiteBinding,
    /// The version of it that was to end.
    pub version: FileBindingVersion,
}

/// Every binding declared to one aperture: those it holds, and those that
/// ended.
#[derive(Debug)]
pub(crate) struct Bindings {
    /// The records of each causal site ever bound, oldest first. Only the
    /// last can be of a binding that is held. That one names the host file
    /// site the causal site belongs to. It outlives the binding, so ending
    /// one is no way to move it.
    records: BTreeMap<CausalSiteId, Vec<FileBindingRecord>>,
    /// The causal sites each host file site is bound to now. More than one is
    /// an ambiguity.
    held: BTreeMap<FileSiteId, Vec<CausalSiteId>>,
    /// Every transition, oldest first.
    transitions: Vec<FileBindingTransition>,
}

impl Bindings {
    pub(crate) const fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            held: BTreeMap::new(),
            transitions: Vec::new(),
        }
    }

    /// The latest record of a binding of `causal_site`.
    fn latest(&self, causal_site: CausalSiteId) -> Option<&FileBindingRecord> {
        self.records.get(&causal_site)?.last()
    }

    /// The version of `binding` that is held, if one is.
    pub(crate) fn held_version(&self, binding: FileSiteBinding) -> Option<FileBindingVersion> {
        self.latest(binding.causal_site)
            .filter(|record| record.binding == binding && record.ended_at.is_none())
            .map(|record| record.version)
    }

    /// Takes `binding`, declared at `at`, and returns its version. The caller
    /// has checked that none is held.
    pub(crate) fn declare(
        &mut self,
        binding: FileSiteBinding,
        at: FileReadingCoordinate,
    ) -> Result<FileBindingVersion, FileApertureError> {
        let causal_site = binding.causal_site;
        if let Some(latest) = self.latest(causal_site) {
            if latest.binding.host_site != binding.host_site {
                return Err(FileApertureError::CausalSiteAlreadyBound {
                    causal_site,
                    host_site: latest.binding.host_site,
                });
            }
        }
        let earlier = ensure_len_fits(self.records.get(&causal_site).map_or(0, Vec::len))?;
        // The most records a `Vec` can hold is below the largest `u64`.
        let version = FileBindingVersion(earlier.saturating_add(1));
        self.begin(binding, version, at);
        Ok(version)
    }

    /// Holds `version` of `binding` from `at` on.
    fn begin(
        &mut self,
        binding: FileSiteBinding,
        version: FileBindingVersion,
        at: FileReadingCoordinate,
    ) {
        self.records
            .entry(binding.causal_site)
            .or_default()
            .push(FileBindingRecord {
                binding,
                version,
                declared_at: at,
                ended_at: None,
            });
        self.held
            .entry(binding.host_site)
            .or_default()
            .push(binding.causal_site);
    }

    /// Ends `version` of `binding` at `at`, and returns the record that is
    /// kept of it.
    pub(crate) fn end(
        &mut self,
        binding: FileSiteBinding,
        version: FileBindingVersion,
        at: FileReadingCoordinate,
    ) -> Result<FileBindingRecord, FileBindingNotHeld> {
        let record = self
            .records
            .get_mut(&binding.causal_site)
            .and_then(|records| records.last_mut())
            .filter(|record| {
                record.binding == binding && record.version == version && record.ended_at.is_none()
            })
            .ok_or(FileBindingNotHeld { binding, version })?;
        record.ended_at = Some(at);
        if let Some(candidates) = self.held.get_mut(&binding.host_site) {
            candidates.retain(|causal_site| *causal_site != binding.causal_site);
        }
        Ok(*record)
    }

    /// Moves `version` of `binding`, whose host file site is `from`, to `to`
    /// at `at`, and returns the record that is kept of the transition.
    pub(crate) fn transfer(
        &mut self,
        event: FileTransitionEvent,
        binding: FileSiteBinding,
        version: FileBindingVersion,
        [from, to]: [FileSiteResolution; 2],
        at: FileReadingCoordinate,
    ) -> Result<FileBindingTransition, FileTransitionError> {
        if self.held_version(binding) != Some(version) {
            return Err(FileBindingNotHeld { binding, version }.into());
        }
        if self.candidates(from.file_site_id) > 1 {
            return Err(FileTransitionError::AmbiguousHostSite {
                host_site: from.file_site_id,
            });
        }
        if self.candidates(to.file_site_id) > 0 {
            return Err(FileTransitionError::HostSiteBound {
                host_site: to.file_site_id,
            });
        }
        if event == FileTransitionEvent::IdentityUpgrade
            && !to.posture.is_stronger_than(from.posture)
        {
            return Err(FileTransitionError::NotStronger {
                from: from.posture,
                to: to.posture,
            });
        }
        self.end(binding, version, at)?;
        // The causal site has as many records as its last version says.
        let began = FileBindingVersion(version.0.saturating_add(1));
        let moved = FileSiteBinding {
            host_site: to.file_site_id,
            ..binding
        };
        self.begin(moved, began, at);
        let transition = FileBindingTransition {
            event,
            scope: binding.scope,
            causal_site: binding.causal_site,
            from,
            to,
            ended: version,
            began,
            at,
        };
        self.transitions.push(transition);
        Ok(transition)
    }

    /// How many bindings `site_id` holds.
    fn candidates(&self, site_id: FileSiteId) -> usize {
        self.held.get(&site_id).map_or(0, Vec::len)
    }

    /// The one binding held for `site_id`, whether or not its causal site
    /// holds anything.
    pub(crate) fn bound(
        &self,
        site_id: FileSiteId,
    ) -> Result<FileBindingRecord, FileBindingFailure> {
        match self.held.get(&site_id).map(Vec::as_slice) {
            None | Some([]) => Err(FileBindingFailure::Missing),
            Some([causal_site]) => self
                .latest(*causal_site)
                .copied()
                .ok_or(FileBindingFailure::Missing),
            Some(_candidates) => Err(FileBindingFailure::Ambiguous),
        }
    }

    /// Every record, by causal site and then by version.
    pub(crate) fn records(&self) -> impl Iterator<Item = &FileBindingRecord> + '_ {
        self.records.values().flatten()
    }

    /// Every transition, oldest first.
    pub(crate) fn transitions(&self) -> impl Iterator<Item = &FileBindingTransition> + '_ {
        self.transitions.iter()
    }
}

/// The history an aperture has after `binding` was declared, given the
/// history it had before.
pub(crate) fn declared_in(history: [u8; DIGEST_LEN], binding: FileSiteBinding) -> [u8; DIGEST_LEN] {
    changed_in(b"echo.file-aperture.binding-declared.v1", history, binding)
}

/// The history an aperture has after `binding` ended, given the history it
/// had before.
pub(crate) fn ended_in(history: [u8; DIGEST_LEN], binding: FileSiteBinding) -> [u8; DIGEST_LEN] {
    changed_in(b"echo.file-aperture.binding-ended.v1", history, binding)
}

/// Two things need no entry of their own. The scope is part of the
/// coordinate already. The version follows from how many ends and moves of
/// the causal site's binding the history holds.
fn changed_in(
    domain: &[u8],
    history: [u8; DIGEST_LEN],
    binding: FileSiteBinding,
) -> [u8; DIGEST_LEN] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&history);
    hasher.update(binding.host_site.as_bytes());
    hasher.update(binding.causal_site.as_bytes());
    *hasher.finalize().as_bytes()
}
