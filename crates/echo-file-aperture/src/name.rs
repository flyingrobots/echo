// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Names: what a label in a group leads to, and the basis of a reading of it.
//!
//! A name says where a file is found. It is not the file, which is a
//! [`CausalSiteId`], and not a host file site, which is an object of one
//! mount. A [`FileSiteBinding`](crate::FileSiteBinding) joins those two and
//! says nothing about names.
//!
//! The design is `docs/architecture/file-names.md`. This crate reads names.
//! No request changes one yet.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{write_hex, CausalSiteId, DIGEST_LEN};

/// Domain prefix for the identity of a group a name leads to.
const GROUP_DOMAIN: &[u8] = b"echo:file-aperture:name-group:v1";
/// Domain prefix for the basis tokens of names.
const NAME_BASIS_DOMAIN: &[u8] = b"echo:file-aperture:name-basis:v1";

/// Identity of a group: what a directory is in this contract.
///
/// A group is identified by the name that leads to it, and the root group by
/// a constant. It never ends and its name never changes, so its identity
/// does not either. An identity means something only within one aperture: two
/// apertures can each have a group of the same name.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileGroupId([u8; DIGEST_LEN]);

impl FileGroupId {
    /// The group every aperture with names has. No name leads to it.
    pub const ROOT: Self = Self(*b"echo.file-aperture.root-group.v1");

    /// The identity of the group `name` leads to, when it leads to one.
    ///
    /// Deriving it does not make the group.
    #[must_use]
    pub fn under(name: &FileName) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(GROUP_DOMAIN);
        name.update(&mut hasher);
        Self(*hasher.finalize().as_bytes())
    }

    /// Returns raw digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for FileGroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// A label: 1 to 1,024 bytes that name something within a group.
///
/// The contract compares labels byte for byte and interprets none. It gives
/// no meaning to `.`, `..`, a separator, a zero byte, an encoding or letter
/// case. A host decides which of them it can present. A valid label can be
/// longer than a host can show: many file systems stop at 255 bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileLabel(Vec<u8>);

impl FileLabel {
    /// The most bytes a label can have.
    pub const MAX_LEN: usize = 1024;

    /// Builds a label from its exact bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FileLabelError::Empty`] when there are none, and
    /// [`FileLabelError::TooLong`] when there are more than
    /// [`FileLabel::MAX_LEN`].
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, FileLabelError> {
        let bytes = bytes.into();
        match bytes.len() {
            0 => Err(FileLabelError::Empty),
            len if len > Self::MAX_LEN => Err(FileLabelError::TooLong { len }),
            _ => Ok(Self(bytes)),
        }
    }

    /// Returns the bytes the label was built from.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Why bytes are no label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileLabelError {
    /// There are no bytes.
    #[error("a label is empty")]
    Empty,
    /// There are more bytes than a label can have.
    #[error(
        "a label has {len} bytes, and at most {} are allowed",
        FileLabel::MAX_LEN
    )]
    TooLong {
        /// How many bytes there are.
        len: usize,
    },
}

/// A name: a label in a group.
///
/// It is not a path. A path is a series of names, each in the group the one
/// before leads to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileName {
    /// The group the label is in.
    pub group: FileGroupId,
    /// The label.
    pub label: FileLabel,
}

impl FileName {
    /// Adds the name to a digest. The label has no fixed length, so it has to
    /// be the last thing that goes in.
    fn update(&self, hasher: &mut blake3::Hasher) {
        hasher.update(self.group.as_bytes());
        hasher.update(self.label.as_bytes());
    }
}

/// What a name leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileNameTarget {
    /// The name leads to nothing. A name that was never used and one that was
    /// vacated are both this. The basis of the two readings differs.
    Nothing,
    /// The name leads to this file.
    File(CausalSiteId),
    /// The name leads to this group.
    Group(FileGroupId),
}

/// How often what a name leads to was written.
///
/// Every write of a name gives it the next generation, also one that makes it
/// lead to what it led to before. It is kept when the name is vacated, so no
/// generation of a name comes twice.
///
/// It is not a [`FileBindingVersion`](crate::FileBindingVersion), which
/// counts the bindings of a causal site to host file sites.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileNameGeneration(u64);

impl FileNameGeneration {
    /// The generation of a name that was never written. It leads to nothing.
    pub const NEVER_WRITTEN: Self = Self(0);
    /// The generation of a name that was written once.
    pub const FIRST: Self = Self(1);

    /// Wraps the number of writes.
    #[must_use]
    pub const fn from_u64(writes: u64) -> Self {
        Self(writes)
    }

    /// Returns the number of writes.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Token naming the basis of a reading of a name.
///
/// It stands for one generation of one name. It stays the same until the name
/// is written, whatever else changes.
///
/// It holds within one aperture, for as long as that keeps its names, as a
/// [`FileGroupId`] does. An aperture that is made again counts its
/// generations from the start, and a token from before can then name another
/// write of the name.
///
/// It is another type than [`FileBasisToken`](crate::FileBasisToken), which
/// is the basis of a reading of content. A request for one does not take the
/// other:
///
/// ```compile_fail,E0308
/// use echo_file_aperture::{FileBasisToken, FileNameBasisToken};
///
/// fn save_on(_: FileBasisToken) {}
/// save_on(FileNameBasisToken::from_bytes([0; 32]));
/// ```
///
/// ```compile_fail,E0308
/// use echo_file_aperture::{FileBasisToken, FileNameBasisToken};
///
/// fn create_on(_: FileNameBasisToken) {}
/// create_on(FileBasisToken::from_bytes([0; 32]));
/// ```
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileNameBasisToken([u8; DIGEST_LEN]);

impl FileNameBasisToken {
    /// Derives the token of `name` at `generation`, where it led to `target`.
    ///
    /// Anyone who can guess all three can derive the token. So an aperture
    /// decides authority before it looks at a token. And a caller that has a
    /// reading can work out the generation it was made at.
    #[must_use]
    pub fn derive(name: &FileName, generation: FileNameGeneration, target: FileNameTarget) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(NAME_BASIS_DOMAIN);
        hasher.update(&generation.as_u64().to_le_bytes());
        let (kind, leads_to) = match &target {
            FileNameTarget::Nothing => (0, &[0; DIGEST_LEN]),
            FileNameTarget::File(site) => (1, site.as_bytes()),
            FileNameTarget::Group(group) => (2, group.as_bytes()),
        };
        hasher.update(&[kind]);
        hasher.update(leads_to);
        name.update(&mut hasher);
        Self(*hasher.finalize().as_bytes())
    }

    /// Constructs a token from raw digest bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns raw digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for FileNameBasisToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// What a name led to when it was read, and the basis of that reading.
///
/// `leads_to` is [`FileNameTarget::Nothing`] for a vacated name and for one
/// that was never used. The basis differs, because a creation on an older
/// vacancy has to be stale. A caller that may discover the name can work out
/// its generation from the basis, and so which of the two it is. The reading
/// hides nothing from such a caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileNameReading {
    /// What the name led to.
    pub leads_to: FileNameTarget,
    /// The basis of the reading.
    pub basis: FileNameBasisToken,
}

/// Why [`FileAperture::read_name`](crate::FileAperture::read_name) gave no
/// reading.
///
/// That a name leads to nothing is not one of these. It is a reading.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileNameReadError {
    /// The caller may not discover the name.
    ///
    /// It is one value with nothing in it, so it is the same whatever the
    /// name leads to.
    #[error("the request was denied")]
    Denied,
    /// The aperture has no names. It was made without them, and its files are
    /// reached through their host file sites alone.
    ///
    /// It is about the aperture, and not about the name that was asked for.
    #[error("the aperture has no names")]
    WithoutNames,
    /// The aperture has no group with the identity the name gives, and the
    /// caller has the authority to be told so.
    ///
    /// A caller that may discover `docs/x` learns from this whether `docs`
    /// leads to a group, also when it may not discover `docs`.
    #[error("the group of the name is not there")]
    UnknownGroup,
    /// Storage failed before the aperture knew the answer. A caller that may
    /// not discover the name is told [`FileNameReadError::Denied`] and never
    /// this.
    #[error("storage failed before the name was read: {detail}")]
    StorageFailed {
        /// What failed. It says neither the name nor what it leads to.
        detail: String,
    },
}

/// Why a name could not be added to a [`FileNames`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileNamesError {
    /// The name is there already.
    #[error("the name is there already")]
    NameTaken,
    /// Another name leads to the file. A file has one name.
    #[error("another name leads to file {causal_site} already")]
    FileHasAName {
        /// The file.
        causal_site: CausalSiteId,
    },
    /// The group of the name was not added before it.
    #[error("the group of the name is not there")]
    UnknownGroup,
}

/// What a name's record holds.
#[derive(Clone, Copy, Debug)]
struct NameRecord {
    generation: FileNameGeneration,
    leads_to: FileNameTarget,
}

/// The names an aperture is opened with.
///
/// Each file in it has one name, and each name is in the root group or in a
/// group added before it.
#[derive(Clone, Debug, Default)]
pub struct FileNames {
    records: BTreeMap<FileName, NameRecord>,
    files: BTreeSet<CausalSiteId>,
    groups: BTreeSet<FileGroupId>,
}

impl FileNames {
    /// No names. An aperture opened with it has names, and each leads to
    /// nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            files: BTreeSet::new(),
            groups: BTreeSet::new(),
        }
    }

    /// Adds `name`, leading to the file `causal_site`.
    ///
    /// # Errors
    ///
    /// Returns a [`FileNamesError`] when the group is not there, the name is,
    /// or the file has a name. Nothing is added then.
    pub fn add_file(
        &mut self,
        name: FileName,
        causal_site: CausalSiteId,
    ) -> Result<(), FileNamesError> {
        self.check_vacant(&name)?;
        if !self.files.insert(causal_site) {
            return Err(FileNamesError::FileHasAName { causal_site });
        }
        self.write_first(name, FileNameTarget::File(causal_site));
        Ok(())
    }

    /// Adds `name`, leading to a new group, and returns the group.
    ///
    /// # Errors
    ///
    /// Returns a [`FileNamesError`] when the group of `name` is not there or
    /// the name is. Nothing is added then.
    pub fn add_group(&mut self, name: FileName) -> Result<FileGroupId, FileNamesError> {
        self.check_vacant(&name)?;
        let group = FileGroupId::under(&name);
        self.groups.insert(group);
        self.write_first(name, FileNameTarget::Group(group));
        Ok(group)
    }

    /// Whether `name` can be added.
    fn check_vacant(&self, name: &FileName) -> Result<(), FileNamesError> {
        if !self.holds(name.group) {
            return Err(FileNamesError::UnknownGroup);
        }
        if self.records.contains_key(name) {
            return Err(FileNamesError::NameTaken);
        }
        Ok(())
    }

    fn write_first(&mut self, name: FileName, leads_to: FileNameTarget) {
        let generation = FileNameGeneration::FIRST;
        self.records.insert(
            name,
            NameRecord {
                generation,
                leads_to,
            },
        );
    }

    fn holds(&self, group: FileGroupId) -> bool {
        group == FileGroupId::ROOT || self.groups.contains(&group)
    }

    /// Whether a name leads to the file `causal_site`.
    pub(crate) fn lead_to(&self, causal_site: CausalSiteId) -> bool {
        self.files.contains(&causal_site)
    }

    /// Reads `name`.
    pub(crate) fn read(&self, name: &FileName) -> Result<FileNameReading, FileNameReadError> {
        if !self.holds(name.group) {
            return Err(FileNameReadError::UnknownGroup);
        }
        let NameRecord {
            generation,
            leads_to,
        } = self.records.get(name).copied().unwrap_or(NameRecord {
            generation: FileNameGeneration::NEVER_WRITTEN,
            leads_to: FileNameTarget::Nothing,
        });
        Ok(FileNameReading {
            leads_to,
            basis: FileNameBasisToken::derive(name, generation, leads_to),
        })
    }
}
