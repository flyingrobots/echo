// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lifetime of a binding, and the records an aperture keeps of it.

use std::collections::BTreeMap;
use std::fmt;

use crate::{
    ensure_len_fits, CausalSiteId, FileApertureError, FileBindingFailure, FileReadingCoordinate,
    FileSiteBinding, FileSiteId, DIGEST_LEN,
};

/// Which of a causal site's bindings one is, counted from one.
///
/// A causal site's binding gets the next version each time it is declared
/// after it ended. A version is never given to a second binding of the same
/// causal site. Versions of two causal sites' bindings say nothing about
/// each other.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileBindingVersion(u64);

impl FileBindingVersion {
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
/// Both coordinates are those the change moved the aperture to. So the
/// binding held for every reading from `declared_at` until the one at
/// `ended_at`, which is the first it did not hold for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileBindingRecord {
    /// The scope and the two sites the binding named.
    pub binding: FileSiteBinding,
    /// Which binding of its causal site it is.
    pub version: FileBindingVersion,
    /// The coordinate its declaration moved the aperture to.
    pub declared_at: FileReadingCoordinate,
    /// The coordinate its end moved the aperture to. A binding that is held
    /// has none.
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

/// Every binding declared to one aperture: those it holds, and the record of
/// each that ended.
#[derive(Debug)]
pub(crate) struct Bindings {
    /// The bindings held for each host file site. More than one is an
    /// ambiguity.
    held: BTreeMap<FileSiteId, Vec<FileBindingRecord>>,
    /// The bindings of each causal site that ended, oldest first.
    ended: BTreeMap<CausalSiteId, Vec<FileBindingRecord>>,
    /// The one host file site each causal site was ever bound to. It outlives
    /// the binding, so ending one is no way to move it.
    hosts: BTreeMap<CausalSiteId, FileSiteId>,
}

impl Bindings {
    pub(crate) const fn new() -> Self {
        Self {
            held: BTreeMap::new(),
            ended: BTreeMap::new(),
            hosts: BTreeMap::new(),
        }
    }

    /// The version of `binding` that is held, if one is.
    pub(crate) fn held_version(&self, binding: FileSiteBinding) -> Option<FileBindingVersion> {
        self.held
            .get(&binding.host_site)?
            .iter()
            .find(|record| record.binding == binding)
            .map(|record| record.version)
    }

    /// Takes `binding`, declared at `at`, and returns its version. The caller
    /// has checked that none is held.
    pub(crate) fn declare(
        &mut self,
        binding: FileSiteBinding,
        at: FileReadingCoordinate,
    ) -> Result<FileBindingVersion, FileApertureError> {
        let FileSiteBinding {
            host_site,
            causal_site,
            ..
        } = binding;
        if let Some(bound) = self.hosts.get(&causal_site) {
            if *bound != host_site {
                return Err(FileApertureError::CausalSiteAlreadyBound {
                    causal_site,
                    host_site: *bound,
                });
            }
        }
        let ended = ensure_len_fits(self.ended.get(&causal_site).map_or(0, Vec::len))?;
        // The most records a `Vec` can hold is below the largest `u64`.
        let version = FileBindingVersion(ended.saturating_add(1));
        self.held
            .entry(host_site)
            .or_default()
            .push(FileBindingRecord {
                binding,
                version,
                declared_at: at,
                ended_at: None,
            });
        self.hosts.insert(causal_site, host_site);
        Ok(version)
    }

    /// Ends `version` of `binding` at `at`, and returns the record that is kept of it.
    pub(crate) fn end(
        &mut self,
        binding: FileSiteBinding,
        version: FileBindingVersion,
        at: FileReadingCoordinate,
    ) -> Result<FileBindingRecord, FileBindingNotHeld> {
        let not_held = FileBindingNotHeld { binding, version };
        let candidates = self.held.get_mut(&binding.host_site).ok_or(not_held)?;
        let index = candidates
            .iter()
            .position(|record| record.binding == binding && record.version == version)
            .ok_or(not_held)?;
        let record = FileBindingRecord {
            ended_at: Some(at),
            ..candidates.remove(index)
        };
        self.ended
            .entry(binding.causal_site)
            .or_default()
            .push(record);
        Ok(record)
    }

    /// The one binding held for `site_id`, whether or not its causal site
    /// holds anything.
    pub(crate) fn bound(
        &self,
        site_id: FileSiteId,
    ) -> Result<FileBindingRecord, FileBindingFailure> {
        match self.held.get(&site_id).map(Vec::as_slice) {
            None | Some([]) => Err(FileBindingFailure::Missing),
            Some([record]) => Ok(*record),
            Some(_candidates) => Err(FileBindingFailure::Ambiguous),
        }
    }

    /// Every record, by causal site and then by version.
    pub(crate) fn records(&self) -> impl Iterator<Item = &FileBindingRecord> + '_ {
        self.hosts.iter().flat_map(|(causal_site, host_site)| {
            let ended = self.ended.get(causal_site).into_iter().flatten();
            let held = self.held.get(host_site).into_iter().flatten();
            ended.chain(held.filter(move |record| record.binding.causal_site == *causal_site))
        })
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
/// coordinate already. The version is how many ends of the causal site's
/// binding the history holds.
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
