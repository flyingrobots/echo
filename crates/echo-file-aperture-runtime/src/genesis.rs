// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What the files held when the aperture was created.
//!
//! The runtime's log records changes and not what they started from, and
//! recovery replays them onto the start. So the start is kept beside the log.

use std::collections::BTreeSet;
use std::fmt;

use echo_file_aperture::{
    CausalSiteId, FileApertureIncarnation, FileBindingScope, FileSiteBinding, FileSiteId,
    FileSiteIdentityPosture,
};

use crate::MAX_CONTENT_BYTES;

const MAGIC: &[u8; 8] = b"ECHOFG01";
/// Starts the stored record: the name of the store, and then a genesis.
const RECORD_MAGIC: &[u8; 8] = b"ECHOFR01";
const DIGEST_LEN: usize = 32;

/// One file site, the causal site it is bound to, and its first content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenesisFile {
    /// The host file site.
    pub host_site: FileSiteId,
    /// How strong the evidence is that names the host file site.
    pub posture: FileSiteIdentityPosture,
    /// The causal site that holds its content.
    pub causal_site: CausalSiteId,
    /// The content it starts with.
    pub bytes: Vec<u8>,
}

/// The files of an aperture and what each starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileGenesis {
    scope: FileBindingScope,
    files: Vec<GenesisFile>,
}

/// Names a genesis by everything it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileGenesisId([u8; DIGEST_LEN]);

impl FileGenesisId {
    /// The digest that is the identity.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for FileGenesisId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(blake3::Hash::from_bytes(self.0).to_hex().as_str())
    }
}

/// Why a genesis was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileGenesisError {
    /// Two files name one host file site.
    #[error("file site {0} is named twice")]
    HostSiteTwice(FileSiteId),
    /// Two files name one causal site. Each file has a history of its own.
    #[error("causal site {0} is named twice")]
    CausalSiteTwice(CausalSiteId),
    /// A file starts with more than a site can hold.
    #[error("file site {host_site} starts with {len} bytes, more than {MAX_CONTENT_BYTES}")]
    ContentTooLarge {
        /// The file.
        host_site: FileSiteId,
        /// The length of its content.
        len: usize,
    },
    /// The stored record is whole and from before a store had a name. This
    /// version does not read it, and changed nothing.
    #[error("the stored record has an older format, without the name of the store")]
    OlderFormat,
    /// The stored record is damaged, or is not one this version reads.
    #[error("the stored record is damaged or has an unknown format")]
    Unreadable,
}

impl FileGenesis {
    /// The genesis of `files` in `scope`. Their order does not matter.
    ///
    /// # Errors
    ///
    /// Returns a [`FileGenesisError`] when two files share a site or one is
    /// too large.
    pub fn new(scope: FileBindingScope, files: Vec<GenesisFile>) -> Result<Self, FileGenesisError> {
        let mut files = files;
        files.sort_by(|one, other| one.host_site.as_bytes().cmp(other.host_site.as_bytes()));
        let mut host_sites = BTreeSet::new();
        let mut causal_sites = BTreeSet::new();
        for file in &files {
            if !host_sites.insert(*file.host_site.as_bytes()) {
                return Err(FileGenesisError::HostSiteTwice(file.host_site));
            }
            if !causal_sites.insert(*file.causal_site.as_bytes()) {
                return Err(FileGenesisError::CausalSiteTwice(file.causal_site));
            }
            if file.bytes.len() > MAX_CONTENT_BYTES {
                return Err(FileGenesisError::ContentTooLarge {
                    host_site: file.host_site,
                    len: file.bytes.len(),
                });
            }
        }
        Ok(Self { scope, files })
    }

    /// The files, ordered by host file site.
    #[must_use]
    pub fn files(&self) -> &[GenesisFile] {
        &self.files
    }

    /// The binding of each file.
    pub fn bindings(&self) -> impl Iterator<Item = FileSiteBinding> + '_ {
        self.files.iter().map(|file| FileSiteBinding {
            scope: self.scope,
            host_site: file.host_site,
            causal_site: file.causal_site,
        })
    }

    /// The identity of this genesis.
    #[must_use]
    pub fn id(&self) -> FileGenesisId {
        FileGenesisId(*blake3::hash(&self.body()).as_bytes())
    }

    /// The stored form: the name of the store, the body, and a digest of
    /// both. The name is no part of the genesis, so nothing that is named
    /// after a genesis depends on which store holds it.
    pub(crate) fn encode(&self, store: FileApertureIncarnation) -> Vec<u8> {
        let mut bytes = RECORD_MAGIC.to_vec();
        bytes.extend_from_slice(store.as_bytes());
        bytes.extend_from_slice(&self.body());
        let digest = blake3::hash(&bytes);
        bytes.extend_from_slice(digest.as_bytes());
        bytes
    }

    /// Every part but the content has a fixed length, and the content follows
    /// its own length. So two geneses have two bodies.
    fn body(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(self.scope.as_bytes());
        for file in &self.files {
            bytes.extend_from_slice(file.host_site.as_bytes());
            bytes.push(match file.posture {
                FileSiteIdentityPosture::PlatformStable => 0,
                FileSiteIdentityPosture::PathBound => 1,
            });
            bytes.extend_from_slice(file.causal_site.as_bytes());
            bytes.extend_from_slice(&(file.bytes.len() as u64).to_le_bytes());
            bytes.extend_from_slice(&file.bytes);
        }
        bytes
    }

    /// Reads the stored form. The digest guards against damage and not
    /// against somebody who rewrites both.
    pub(crate) fn decode(
        stored: &[u8],
    ) -> Result<(Self, FileApertureIncarnation), FileGenesisError> {
        let unreadable = FileGenesisError::Unreadable;
        let (record, digest) = stored.split_last_chunk::<DIGEST_LEN>().ok_or(unreadable)?;
        if blake3::hash(record).as_bytes() != digest {
            return Err(unreadable);
        }
        // Before a store had a name the record was the genesis alone.
        if record.starts_with(MAGIC) {
            return Err(FileGenesisError::OlderFormat);
        }
        let mut body = record.strip_prefix(RECORD_MAGIC).ok_or(unreadable)?;
        let store = FileApertureIncarnation::from_bytes(take(&mut body)?);
        let mut rest = body.strip_prefix(MAGIC).ok_or(unreadable)?;
        let scope = FileBindingScope::from_bytes(take(&mut rest)?);
        let mut files = Vec::new();
        while !rest.is_empty() {
            let host_site = FileSiteId::from_bytes(take(&mut rest)?);
            let posture = match take::<1>(&mut rest)? {
                [0] => FileSiteIdentityPosture::PlatformStable,
                [1] => FileSiteIdentityPosture::PathBound,
                _ => return Err(unreadable),
            };
            let causal_site = CausalSiteId::from_bytes(take(&mut rest)?);
            let len =
                usize::try_from(u64::from_le_bytes(take(&mut rest)?)).map_err(|_| unreadable)?;
            let (bytes, after) = rest.split_at_checked(len).ok_or(unreadable)?;
            rest = after;
            files.push(GenesisFile {
                host_site,
                posture,
                causal_site,
                bytes: bytes.to_vec(),
            });
        }
        let genesis = Self::new(scope, files)?;
        // One genesis has one stored form.
        if genesis.body() == body {
            Ok((genesis, store))
        } else {
            Err(unreadable)
        }
    }
}

fn take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], FileGenesisError> {
    let (taken, after) = rest
        .split_first_chunk::<N>()
        .ok_or(FileGenesisError::Unreadable)?;
    *rest = after;
    Ok(*taken)
}
