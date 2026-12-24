// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo-owned host file aperture contract.
//!
//! A host file is not Echo state. It is an observed boundary artifact and a
//! materialization target. This crate owns the deterministic file-aperture
//! contract used by Echo consumers such as editors and projection adapters.
//!
//! The first implementation slice is in-memory: callers supply host bytes and
//! path evidence, while the aperture records file-site basis, admitted content,
//! observation posture, and materialization verification posture. Later slices
//! should bind these records to WAL/WSC retention and Echo scheduler receipts.
//!
//! A content proposal is answered with a [`FileContentDecision`]: committed,
//! unchanged, or obstructed for a stated [`FileObstructionReason`]. A refusal
//! is a decision. A proposal that got no decision is a [`FileProposalError`].
//!
//! The decision arrives in a [`FileContentIntentReceipt`]. Whatever the
//! aperture cannot supply is in the receipt as unavailable, with the reason:
//! see [`FileEvidence`]. The in-memory reference has no runtime, so its
//! receipts mark every runtime identifier unavailable.
//!
//! Every proposal carries a [`FileOperationId`]: a session the aperture
//! opened and a number the caller gave the operation in it. The same ID
//! with the same input is a retry and gets the decision the operation first
//! got. The same ID with different input is refused and never answered with
//! the earlier success. A proposal also says which numbers its caller is
//! finished with, and only those are forgotten. An operation the aperture
//! has forgotten is never decided again: it is answered
//! [`FileProposalError::OutcomeUnknown`].
//!
//! Every proposal also names the [`FileContractVersion`] it was written
//! against and the [`FileCapabilityRef`] it is made under. A proposal in a
//! version the aperture does not support is a malformed request. One whose
//! capability gives no authority is denied, and is then no operation. The
//! in-memory reference enforces the capability it is bound to, if any.
//!
//! Three identities stay apart. A [`FileSiteId`] is a host file site: a
//! local object, identified by host evidence, inside one
//! [`FileBindingScope`]. A [`CausalSiteId`] is a causal site: what a read
//! reads and a proposal changes. A [`FileContentProjection`] is an optic
//! reading, and its [`FileReadingKey`] names the causal site, the coordinate,
//! the optic law and the optic aperture it was taken under. A host file site
//! reaches a causal site only through a declared [`FileSiteBinding`]. One
//! that has no binding, or more than one, or one that names a causal site
//! holding nothing, resolves to nothing. A binding can end. The causal site
//! keeps its content then, and the aperture keeps a [`FileBindingRecord`] of
//! the binding. A binding moves to another host file site only through a
//! [`FileBindingTransition`] that a host asks for.
//!
//! A caller of [`FileAperture`] that gets no reading is told why in a
//! [`FileReadError`], and one that gets no causal site in a
//! [`FileDiscoveryError`]. A denial in either carries nothing of the site it
//! was asked about.
//!
//! A [`FileName`] is a label in a group and leads to a file, a group or
//! nothing. Only an aperture made with names has any. Reading one gives a
//! [`FileNameBasisToken`], which is not a [`FileBasisToken`].
//!
//! [`FileAperture`] is the part of the contract a reader and a writer use,
//! and [`conformance`] holds its behavioral cases, to run against any
//! implementation. [`InMemoryFileAperture`] is the reference one.

#![forbid(unsafe_code)]

mod aperture;
mod binding;
pub mod conformance;
mod evidence;
#[cfg(test)]
mod history_tests;
mod name;
mod read;
mod session;
mod transition;

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU64;

pub use aperture::FileAperture;
use binding::Bindings;
pub use binding::{FileBindingNotHeld, FileBindingRecord, FileBindingVersion};
pub use evidence::{
    FileCommitId, FileContentRevision, FileEvidence, FileEvidenceGap, FileEvidenceRef,
    FileRuntimeEvidence, FileSettlementTick, FileStateRoot, FileSubmissionId,
};
pub use name::{
    FileGroupId, FileLabel, FileLabelError, FileName, FileNameBasisToken, FileNameGeneration,
    FileNameReadError, FileNameReading, FileNameTarget, FileNames, FileNamesError,
};
pub use read::{FileDiscoveryError, FileReadError};

pub use session::{
    FileApertureIncarnation, FileOperationId, FileSessionAuthority, FileSessionError,
    FileSessionId, FileSessionLimits,
};
use session::{Sessions, Standing, UndecidedAcknowledged};
pub use transition::{FileBindingTransition, FileTransitionError, FileTransitionEvent};

/// Number of bytes in Echo file-aperture digests.
const DIGEST_LEN: usize = 32;

/// Number of bytes in a capability reference.
const CAPABILITY_REF_LEN: usize = 32;

/// Domain prefix for platform-stable file-site identity.
const FILE_SITE_PLATFORM_DOMAIN: &[u8] = b"echo.file-site.v2.platform";
/// Domain prefix for path-bound file-site identity.
const FILE_SITE_PATH_BOUND_DOMAIN: &[u8] = b"echo.file-site.v2.path-bound";
/// Domain prefix for host metadata fingerprints.
const HOST_METADATA_DOMAIN: &[u8] = b"echo:file-aperture:metadata:v1";
/// Domain prefix for basis tokens.
const BASIS_DOMAIN: &[u8] = b"echo:file-aperture:basis:v2";

/// Stable Echo identity for a file-like host artifact.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileSiteId([u8; DIGEST_LEN]);

impl FileSiteId {
    /// Derives a file site id from the strongest available identity tier.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if identity evidence is
    /// too large to length-prefix deterministically.
    pub fn for_identity(identity: &HostFileIdentity) -> Result<Self, FileApertureError> {
        Ok(identity.site_resolution()?.file_site_id)
    }

    /// Derives a platform-stable file site id.
    ///
    /// Platform identity should include any host or aperture namespace needed to
    /// make the bytes meaningful within the local filesystem aperture. This id
    /// is host-aperture evidence, not portable WSC causal identity.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::EmptyPlatformIdentity`] when
    /// `platform_identity` is empty, or [`FileApertureError::LengthOverflow`]
    /// when it is too large to length-prefix deterministically.
    pub fn from_platform_identity(platform_identity: &[u8]) -> Result<Self, FileApertureError> {
        if platform_identity.is_empty() {
            return Err(FileApertureError::EmptyPlatformIdentity);
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(FILE_SITE_PLATFORM_DOMAIN);
        update_len_prefixed(&mut hasher, platform_identity)?;
        Ok(Self(*hasher.finalize().as_bytes()))
    }

    /// Derives a path-bound file site id.
    ///
    /// Path-bound identity is weaker than platform-stable identity. It is useful
    /// when no stronger host-local identity exists, but a rename cannot be
    /// proven as the same file site from path evidence alone.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::EmptyPathEvidence`] when `path_evidence` is
    /// empty, or [`FileApertureError::LengthOverflow`] when it is too large to
    /// length-prefix deterministically.
    pub fn from_path_bound_evidence(path_evidence: &[u8]) -> Result<Self, FileApertureError> {
        if path_evidence.is_empty() {
            return Err(FileApertureError::EmptyPathEvidence);
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(FILE_SITE_PATH_BOUND_DOMAIN);
        update_len_prefixed(&mut hasher, path_evidence)?;
        Ok(Self(*hasher.finalize().as_bytes()))
    }

    /// Constructs a file site id from raw digest bytes.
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

impl fmt::Display for FileSiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// Identity posture for an Echo file site resolution: how strong the evidence
/// is that identified the site.
///
/// Platform identity is stronger than a path. Two pieces of evidence with one
/// posture are equally strong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSiteIdentityPosture {
    /// Site id was derived from stable host-local platform identity evidence.
    PlatformStable,
    /// Site id was derived only from path evidence and is rename-sensitive.
    PathBound,
}

impl FileSiteIdentityPosture {
    /// Whether evidence of this posture is stronger than evidence of `other`.
    const fn is_stronger_than(self, other: Self) -> bool {
        matches!((self, other), (Self::PlatformStable, Self::PathBound))
    }
}

/// Resolved host identity for a file-like local aperture artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSiteResolution {
    /// Resolved host-aperture file site id.
    pub file_site_id: FileSiteId,
    /// Identity strength that produced `file_site_id`.
    pub posture: FileSiteIdentityPosture,
}

/// Identity of a causal site: the logical target of an operation.
///
/// A causal site is what a read reads and what a proposal changes. Whoever
/// owns the causal history issues the ID, and an aperture reads nothing from
/// its value. It is never derived from host evidence. A host file site
/// reaches a causal site only through a declared [`FileSiteBinding`], so
/// neither an equal path nor equal bytes makes two sites one.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CausalSiteId([u8; DIGEST_LEN]);

impl CausalSiteId {
    /// Wraps the thirty-two bytes a causal site is identified by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the ID was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for CausalSiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// The declared context a binding holds in.
///
/// A host file site is a local object within its host aperture. The scope
/// names that aperture: one mount, or one session's view of a tree. A
/// [`FileSiteId`] means something only inside the scope it was resolved in,
/// so the same path in two scopes is two host file sites.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileBindingScope([u8; DIGEST_LEN]);

impl FileBindingScope {
    /// Wraps the thirty-two bytes a scope is identified by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the scope was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for FileBindingScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// An explicit binding from a host file site to a causal site, in one scope.
///
/// A binding is declared. Nothing derives one from a path, and an aperture
/// that holds none for a host file site resolves that site to nothing.
///
/// A binding names the host file site and says nothing about the evidence
/// that identified it. How strong that evidence is comes from an
/// observation, where the aperture can see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSiteBinding {
    /// The scope the binding holds in.
    pub scope: FileBindingScope,
    /// The host file site.
    pub host_site: FileSiteId,
    /// The causal site the host file site resolves to.
    pub causal_site: CausalSiteId,
}

/// Why a host file site resolved to no causal site.
///
/// A content proposal answers all three with
/// [`FileObstructionReason::UnresolvedSite`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileBindingFailure {
    /// No binding is declared for the host file site, or each one that was
    /// has ended.
    Missing,
    /// More than one binding is declared for the host file site. The aperture
    /// chooses none of them.
    Ambiguous,
    /// The one declared binding names a causal site that holds nothing.
    Invalid,
}

impl fmt::Display for FileBindingFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "no binding is declared for it",
            Self::Ambiguous => "more than one binding is declared for it",
            Self::Invalid => "its binding names a causal site that holds nothing",
        })
    }
}

/// Content digest for a file projection.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileContentDigest([u8; DIGEST_LEN]);

impl FileContentDigest {
    /// Computes a content digest from exact file bytes.
    #[must_use]
    pub fn for_bytes(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Constructs a content digest from raw digest bytes.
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

impl fmt::Display for FileContentDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// Echo-owned token naming the causal basis for a file projection.
///
/// It is opaque to a host. An aperture decides whether one is valid, and
/// that is a question about what was written since the read it names, and
/// whether the binding it was read through is still held. It is never one of
/// comparing it with the token a read would be given now.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileBasisToken([u8; DIGEST_LEN]);

impl FileBasisToken {
    /// Derives a basis token from a causal site, the coordinate it was read
    /// at, and the digest of the content read there.
    ///
    /// A token names one read of one causal site at one coordinate, so two
    /// reads there are given the same token. Deriving a token does not issue
    /// it: an aperture accepts only those it handed out with a reading.
    #[must_use]
    pub fn derive(
        causal_site: CausalSiteId,
        coordinate: FileReadingCoordinate,
        digest: FileContentDigest,
    ) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(BASIS_DOMAIN);
        hasher.update(causal_site.as_bytes());
        hasher.update(coordinate.as_bytes());
        hasher.update(digest.as_bytes());
        Self(*hasher.finalize().as_bytes())
    }

    /// Constructs a basis token from raw digest bytes.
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

impl fmt::Display for FileBasisToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// Host-supplied evidence used to locate and identify file material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFileIdentity {
    /// Host path bytes or path-like evidence supplied by the caller.
    pub path_evidence: Vec<u8>,
    /// Optional platform file identity, such as namespaced device/inode or file
    /// id bytes.
    pub platform_identity: Option<Vec<u8>>,
}

impl HostFileIdentity {
    /// Builds host file identity evidence.
    ///
    /// Path evidence is required because it is the user's visible observation
    /// coordinate even when a stronger platform identity is available.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::EmptyPathEvidence`] when `path_evidence`
    /// is empty, [`FileApertureError::EmptyPlatformIdentity`] when
    /// `platform_identity` is present but empty, or
    /// [`FileApertureError::LengthOverflow`] when evidence is too large to
    /// length-prefix deterministically.
    pub fn new(
        path_evidence: impl Into<Vec<u8>>,
        platform_identity: Option<Vec<u8>>,
    ) -> Result<Self, FileApertureError> {
        let path_evidence = path_evidence.into();
        if path_evidence.is_empty() {
            return Err(FileApertureError::EmptyPathEvidence);
        }
        ensure_len_fits(path_evidence.len())?;
        if let Some(platform_identity) = &platform_identity {
            if platform_identity.is_empty() {
                return Err(FileApertureError::EmptyPlatformIdentity);
            }
            ensure_len_fits(platform_identity.len())?;
        }
        Ok(Self {
            path_evidence,
            platform_identity,
        })
    }

    /// Resolves the Echo file site id and identity posture for this host
    /// identity.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if identity evidence is
    /// too large to length-prefix deterministically.
    pub fn site_resolution(&self) -> Result<FileSiteResolution, FileApertureError> {
        if let Some(platform_identity) = &self.platform_identity {
            return Ok(FileSiteResolution {
                file_site_id: FileSiteId::from_platform_identity(platform_identity)?,
                posture: FileSiteIdentityPosture::PlatformStable,
            });
        }

        Ok(FileSiteResolution {
            file_site_id: FileSiteId::from_path_bound_evidence(&self.path_evidence)?,
            posture: FileSiteIdentityPosture::PathBound,
        })
    }

    /// Derives the Echo file site id for this host identity.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if identity evidence is
    /// too large to length-prefix deterministically.
    pub fn site_id(&self) -> Result<FileSiteId, FileApertureError> {
        Ok(self.site_resolution()?.file_site_id)
    }
}

/// Deterministic metadata retained with a host observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFileMetadata {
    /// Exact observed byte length.
    pub byte_len: u64,
}

impl HostFileMetadata {
    /// Builds metadata for exact file bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if the byte length cannot
    /// be represented in Echo's deterministic metadata encoding.
    pub fn for_bytes(bytes: &[u8]) -> Result<Self, FileApertureError> {
        Ok(Self {
            byte_len: ensure_len_fits(bytes.len())?,
        })
    }

    /// Computes a deterministic metadata digest.
    #[must_use]
    pub fn digest(&self) -> [u8; DIGEST_LEN] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(HOST_METADATA_DOMAIN);
        hasher.update(&self.byte_len.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

/// Fingerprint of observed host file content and metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFileFingerprint {
    /// Digest of exact file bytes.
    pub content_digest: FileContentDigest,
    /// Exact observed byte length.
    pub byte_len: u64,
    /// Digest of deterministic host metadata retained by this slice.
    pub metadata_digest: [u8; DIGEST_LEN],
}

impl HostFileFingerprint {
    /// Builds a host fingerprint from exact bytes and metadata.
    #[must_use]
    pub fn from_parts(bytes: &[u8], metadata: HostFileMetadata) -> Self {
        Self {
            content_digest: FileContentDigest::for_bytes(bytes),
            byte_len: metadata.byte_len,
            metadata_digest: metadata.digest(),
        }
    }
}

/// Exact host file material supplied to the aperture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFileSnapshot {
    /// Host identity evidence for the observed material.
    pub identity: HostFileIdentity,
    /// Exact bytes observed from the host.
    pub bytes: Vec<u8>,
    /// Deterministic metadata for the observed material.
    pub metadata: HostFileMetadata,
    /// Content and metadata fingerprint for the observation.
    pub fingerprint: HostFileFingerprint,
}

impl HostFileSnapshot {
    /// Builds a host file snapshot from identity evidence and exact bytes.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if the bytes are too long
    /// for deterministic metadata encoding.
    pub fn new(
        identity: HostFileIdentity,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<Self, FileApertureError> {
        let bytes = bytes.into();
        let metadata = HostFileMetadata::for_bytes(&bytes)?;
        let fingerprint = HostFileFingerprint::from_parts(&bytes, metadata);
        Ok(Self {
            identity,
            bytes,
            metadata,
            fingerprint,
        })
    }

    fn into_observed_material(self) -> Result<ObservedHostFileMaterial, FileApertureError> {
        let metadata = HostFileMetadata::for_bytes(&self.bytes)?;
        let fingerprint = HostFileFingerprint::from_parts(&self.bytes, metadata);
        Ok(ObservedHostFileMaterial {
            identity: self.identity,
            bytes: self.bytes,
            fingerprint,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ObservedHostFileMaterial {
    identity: HostFileIdentity,
    bytes: Vec<u8>,
    fingerprint: HostFileFingerprint,
}

/// The worldline coordinate a reading was taken at.
///
/// It is thirty-two opaque bytes that the aperture issues. A host compares
/// two for equality and reads nothing else from them.
///
/// A coordinate names one point in one history. An aperture issues the same
/// coordinate twice only where no causal site it holds has changed in
/// between, so two readings of a causal site at one coordinate, under one
/// law and one optic aperture, hold the same content.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileReadingCoordinate([u8; DIGEST_LEN]);

impl FileReadingCoordinate {
    /// Wraps the thirty-two bytes a coordinate is identified by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the coordinate was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

impl fmt::Display for FileReadingCoordinate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0)
    }
}

/// The optic law a reading was taken under: what a projection reveals of a
/// causal site.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileOpticLaw([u8; DIGEST_LEN]);

impl FileOpticLaw {
    /// The one law this contract's readings are taken under: a file's
    /// content, byte for byte. Every aperture that answers in this contract
    /// names it, so a host can tell that two apertures read under one law.
    pub const CONTENT: Self = Self(*b"echo.file-aperture.content.v1\0\0\0");

    /// Wraps the thirty-two bytes an optic law is identified by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the law was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

/// The optic aperture a reading was taken under: the bounded part of a causal
/// site a projection covers.
///
/// This is the aperture of an optic. The file aperture as a whole, which
/// this crate is named for, is the service a host reads and proposes through.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileOpticAperture([u8; DIGEST_LEN]);

impl FileOpticAperture {
    /// The one optic aperture this contract's readings are taken under: the
    /// whole of a causal site's content.
    pub const WHOLE_SITE: Self = Self(*b"echo.file-aperture.whole-site.v1");

    /// Wraps the thirty-two bytes an optic aperture is identified by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; DIGEST_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the aperture was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }
}

/// What one optic reading is a reading of.
///
/// A reading is a projection of one causal site at one worldline coordinate,
/// under one optic law and one optic aperture. Two readings that differ in
/// any of the four are different readings, whatever bytes they carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileReadingKey {
    /// The causal site the reading is of.
    pub causal_site: CausalSiteId,
    /// The worldline coordinate the reading was taken at.
    pub coordinate: FileReadingCoordinate,
    /// The optic law the reading was taken under.
    pub law: FileOpticLaw,
    /// The optic aperture the reading was taken under.
    pub aperture: FileOpticAperture,
}

/// Bounded Echo projection of file content at a basis.
///
/// A projection is an optic reading. Its [`FileReadingKey`] names what it is
/// a reading of, and its basis token is what a proposal made on it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContentProjection {
    /// The host file site the reading was asked for through.
    pub site_id: FileSiteId,
    /// Identity strength for that host file site.
    pub site_identity_posture: FileSiteIdentityPosture,
    /// What this reading is a reading of.
    pub reading: FileReadingKey,
    /// Basis token a proposal on this projection carries.
    pub basis: FileBasisToken,
    /// Content digest for the projected bytes.
    pub content_digest: FileContentDigest,
    /// Exact projected byte length.
    pub byte_len: u64,
    /// Exact projected bytes.
    pub bytes: Vec<u8>,
}

/// Readings a host has kept, each under the name it was taken under.
///
/// A reading is served for the [`FileReadingKey`] it was taken under and for
/// no other: not for another causal site, coordinate, optic law or optic
/// aperture, whatever bytes it holds.
///
/// Reusing a reading across any of those needs equivalence to be shown, and
/// this contract defines no way to show it yet. So the cache never does.
/// An aperture's word that a basis is still valid for a causal site would be
/// such evidence, and no request asks for it alone.
///
/// One cache can hold the readings of several apertures. Two apertures give
/// two readings the same key only where the key names the same content:
/// [`InMemoryFileAperture`] does so only for two apertures opened in one
/// scope that have seen the same changes.
#[derive(Clone, Debug, Default)]
pub struct FileReadingCache {
    readings: BTreeMap<FileReadingKey, FileContentProjection>,
}

impl FileReadingCache {
    /// Keeps `reading` under its own [`FileReadingKey`], and returns the
    /// reading it replaced there, if there was one.
    pub fn insert(&mut self, reading: FileContentProjection) -> Option<FileContentProjection> {
        self.readings.insert(reading.reading, reading)
    }

    /// Returns the reading kept under exactly `key`.
    ///
    /// A reading kept at another coordinate, or under another law or
    /// aperture, is not returned, whatever bytes it holds.
    #[must_use]
    pub fn get(&self, key: &FileReadingKey) -> Option<&FileContentProjection> {
        self.readings.get(key)
    }
}

/// Posture assigned to a host observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostObservationPosture {
    /// The file site had no prior causal basis and this observation imported it.
    InitialImport,
    /// The observed bytes matched the current Echo basis.
    Unchanged,
    /// The host bytes differed from the current Echo basis and were admitted
    /// as external drift.
    ExternalChange,
}

/// Receipt returned after accepting host file material into the aperture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFileObservationReceipt {
    /// Deterministic per-aperture observation sequence.
    pub observation_id: u64,
    /// File site named by the observation.
    pub site_id: FileSiteId,
    /// Identity strength used to resolve `site_id`.
    pub site_identity_posture: FileSiteIdentityPosture,
    /// Observation posture.
    pub posture: HostObservationPosture,
    /// Host fingerprint observed by this receipt.
    pub fingerprint: HostFileFingerprint,
    /// Projection returned to the caller after reconciliation.
    pub projection: FileContentProjection,
}

/// Version of the file-aperture contract a request is written against.
///
/// A request names its version so that an aperture which reads requests
/// differently refuses the request and does not guess. An aperture supports
/// the versions it says it does, and answers a request in any other with
/// [`FileApertureError::UnsupportedContractVersion`] before it reads
/// anything else in the request.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileContractVersion(u32);

impl FileContractVersion {
    /// The version this crate states, and the one
    /// [`FileContentProposal::new`] stamps on a request.
    pub const CURRENT: Self = Self(3);

    /// Wraps a version number, such as one read from a request built
    /// elsewhere.
    #[must_use]
    pub const fn from_u32(version: u32) -> Self {
        Self(version)
    }

    /// Returns the version number.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

impl fmt::Display for FileContractVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Reference to the capability, or the session that grants authority, a
/// request is made under. Such a session is not a [`FileSessionId`], which
/// confers none.
///
/// Authority is named by the request. It is never deduced from a path, and
/// holding an aperture confers none by itself. The reference is thirty-two opaque
/// bytes that whoever grants authority issued, and the aperture reads
/// nothing from its value.
///
/// The in-memory reference enforces one only when it is bound to it with
/// [`InMemoryFileAperture::bound_to`], and then on proposals alone. Otherwise
/// it decides a request on its basis. It treats the capability as part of
/// what an operation ID names, so a request under another capability is never
/// answered as a retry.
///
/// A reference to such a session can be enough to act under it, so this type does
/// not print its bytes. Its `Debug` output is the same for every value:
///
/// ```
/// use echo_file_aperture::FileCapabilityRef;
///
/// let capability = FileCapabilityRef::from_bytes([0x5E; 32]);
/// assert_eq!(format!("{capability:?}"), "FileCapabilityRef(..)");
/// ```
///
/// It has no `Display`:
///
/// ```compile_fail
/// use echo_file_aperture::FileCapabilityRef;
///
/// let capability = FileCapabilityRef::from_bytes([0x5E; 32]);
/// let printed = format!("{capability}");
/// ```
///
/// The type guards its own output and nothing else. Whatever is given
/// [`FileCapabilityRef::as_bytes`] holds the bytes, and a runtime that is
/// handed them may log and print them. Equality is ordinary byte comparison,
/// with no defence against a caller who measures how long it takes.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileCapabilityRef([u8; CAPABILITY_REF_LEN]);

impl FileCapabilityRef {
    /// Wraps the thirty-two bytes a grant of authority is referred to by.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; CAPABILITY_REF_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the reference was built from.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; CAPABILITY_REF_LEN] {
        &self.0
    }
}

impl fmt::Debug for FileCapabilityRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileCapabilityRef(..)")
    }
}

/// Proposed file content against an explicit Echo basis.
///
/// A proposal is a request, and it accounts for every field the contract
/// names for one. It carries all of them but the requested revision, which
/// it names through its basis: a basis is the evidence of one read of one
/// site, and the revision that read saw is the one the proposal asks to
/// replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContentProposal {
    /// The contract version the request is written against.
    pub contract_version: FileContractVersion,
    /// The identity of this operation. A retry carries the same one.
    pub operation_id: FileOperationId,
    /// The caller is finished with every operation of the session up to
    /// this number, and zero is none. It has written down everything it
    /// needs of their answers, and it will not ask about them again.
    ///
    /// It is not part of the operation's input. A retry carries whatever the
    /// caller is finished with by then.
    pub acknowledged_through: u64,
    /// The authority the request is made under. It is not the session of
    /// `operation_id`, which confers none.
    pub capability: FileCapabilityRef,
    /// Echo file site the proposal targets.
    pub site_id: FileSiteId,
    /// Basis token the caller claims to have edited from.
    pub basis: FileBasisToken,
    /// Desired file bytes.
    pub bytes: Vec<u8>,
}

impl FileContentProposal {
    /// Builds a file content proposal in the contract version this crate
    /// states, [`FileContractVersion::CURRENT`].
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if the desired bytes are
    /// too long for deterministic metadata encoding.
    pub fn new(
        operation_id: FileOperationId,
        capability: FileCapabilityRef,
        site_id: FileSiteId,
        basis: FileBasisToken,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<Self, FileApertureError> {
        let bytes = bytes.into();
        ensure_len_fits(bytes.len())?;
        Ok(Self {
            contract_version: FileContractVersion::CURRENT,
            operation_id,
            acknowledged_through: 0,
            capability,
            site_id,
            basis,
            bytes,
        })
    }

    /// Says that the caller is finished with every operation of the session
    /// up to `through`. See
    /// [`FileContentProposal::acknowledged_through`]. A proposal that says
    /// nothing acknowledges nothing.
    #[must_use]
    pub fn acknowledging(mut self, through: u64) -> Self {
        self.acknowledged_through = through;
        self
    }
}

/// Why Echo refused a content proposal.
///
/// The reasons stay apart so a caller can tell a writer whose copy is out of
/// date from one whose basis cannot be checked at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileObstructionReason {
    /// The site was written after the read the basis names, or the binding
    /// it was read through has ended.
    StaleBasis,
    /// The basis names no read of this site that the aperture can verify.
    UnknownBasis,
    /// Another proposal settled in the same step wrote the same site.
    FootprintConflict,
    /// Policy refused an operation that was admitted with authority: the host
    /// granted another authority before the operation was decided.
    ///
    /// It settles the operation like every other reason here, and its caller
    /// acknowledges the number as usual. A proposal that has no authority when
    /// it arrives is no operation, and gets [`FileProposalError::Denied`].
    PolicyDenied,
    /// Evidence the decision needs is not available.
    MissingEvidence,
    /// The proposal's site resolves to nothing the aperture holds.
    UnresolvedSite,
}

/// Echo's answer to a content proposal.
///
/// The refusal of an operation is a decision, and it settles the operation. A
/// proposal that got no decision is a [`FileProposalError`]. A denied proposal
/// is one of those, because it is no operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileContentDecision {
    /// The proposal was valid and changed the site's content.
    Committed {
        /// The site's projection after the change.
        projection: FileContentProjection,
    },
    /// The proposal was valid and its bytes equal the site's current content.
    /// Nothing changed, and the basis the proposal was made on stays valid.
    Unchanged {
        /// The reading the proposal's basis was issued with. It still holds,
        /// because the site was not written since.
        projection: FileContentProjection,
    },
    /// The proposal was refused. Nothing changed.
    Obstructed {
        /// Why the proposal was refused.
        reason: FileObstructionReason,
    },
}

impl FileContentDecision {
    /// Returns the site's projection after a decision that accepted the
    /// proposal. An obstruction has none.
    #[must_use]
    pub const fn projection(&self) -> Option<&FileContentProjection> {
        match self {
            Self::Committed { projection } | Self::Unchanged { projection } => Some(projection),
            Self::Obstructed { .. } => None,
        }
    }

    /// Returns why the proposal was refused, when it was.
    #[must_use]
    pub const fn obstruction(&self) -> Option<FileObstructionReason> {
        match self {
            Self::Committed { .. } | Self::Unchanged { .. } => None,
            Self::Obstructed { reason } => Some(*reason),
        }
    }
}

/// Receipt returned for a decided content proposal.
///
/// It accounts for every field the contract names for a receipt. What the
/// aperture cannot supply is present as [`FileEvidence::Unavailable`], with
/// the reason. The result digest and the updated basis are read from the
/// decision by [`FileContentIntentReceipt::result_digest`] and
/// [`FileContentIntentReceipt::updated_basis`], so they cannot contradict
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContentIntentReceipt {
    /// The identity of the operation this receipt answers and settles.
    pub operation_id: FileOperationId,
    /// File site targeted by the content intent.
    pub site_id: FileSiteId,
    /// Basis token supplied by the caller.
    pub previous_basis: FileBasisToken,
    /// Digest of the proposed bytes.
    pub input_digest: FileContentDigest,
    /// What Echo decided.
    pub decision: FileContentDecision,
    /// The revision the proposal asked to replace: the one its basis names.
    pub prior_revision: FileEvidence<FileContentRevision>,
    /// The revision the decision left the site at. It equals the prior one
    /// when nothing changed. A refusal settles none.
    pub settled_revision: FileEvidence<FileContentRevision>,
    /// What the runtime retained of the decision.
    pub runtime: FileRuntimeEvidence,
}

impl FileContentIntentReceipt {
    /// Digest of the content the decision left the site with. A refusal has
    /// none.
    #[must_use]
    pub fn result_digest(&self) -> FileEvidence<FileContentDigest> {
        self.settled(|projection| projection.content_digest)
    }

    /// The basis a next proposal is made on. It is the previous basis when
    /// nothing changed. A refusal has none, and the writer reads again to
    /// get one.
    #[must_use]
    pub fn updated_basis(&self) -> FileEvidence<FileBasisToken> {
        self.settled(|projection| projection.basis)
    }

    fn settled<T>(&self, field: impl FnOnce(&FileContentProjection) -> T) -> FileEvidence<T> {
        self.decision.projection().map_or(
            FileEvidence::Unavailable(FileEvidenceGap::Refused),
            |projection| FileEvidence::Available(field(projection)),
        )
    }
}

/// Why a content proposal got no decision.
///
/// None of these settles an operation. The refusal of an operation does: it is
/// [`FileContentDecision::Obstructed`], and it arrives in a receipt.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileProposalError {
    /// The caller has no authority for the proposal. It is an attempt and not
    /// an operation: nothing was submitted or remembered for it.
    ///
    /// It says nothing about an earlier submission under the operation ID the
    /// proposal named. That one may have committed.
    ///
    /// The number is not finished, and an acknowledgement must not count it
    /// as such. A caller that knows that every proposal it made under the
    /// number was denied may give the number to any other proposal. One that
    /// got another answer under it, or does not know, sends the same input
    /// again once it has authority, and never other input.
    #[error("the request was denied")]
    Denied,
    /// The request is malformed. Nothing was submitted for it.
    #[error("malformed file content proposal: {0}")]
    MalformedRequest(#[source] FileApertureError),
    /// The aperture failed before it reached a decision.
    #[error("file aperture failed before deciding a content proposal: {detail}")]
    InfrastructureFailure {
        /// What failed.
        detail: String,
    },
    /// The proposal was submitted and its outcome is not known. It may have
    /// committed.
    #[error("the outcome of a submitted file content proposal is not known: {detail}")]
    IndeterminateSettlement {
        /// What is known about the submission.
        detail: String,
    },
    /// The aperture may have decided this operation before, and cannot
    /// establish what it decided. Nothing was submitted for this proposal.
    ///
    /// It is not a refusal. The operation may have committed, so a caller
    /// that proposes the same content under a new identity can write twice.
    #[error("the outcome of operation {operation_id} is not known")]
    OutcomeUnknown {
        /// The operation that was asked about.
        operation_id: FileOperationId,
    },
    /// The session has too many operations its caller is not finished with.
    /// Nothing was decided for this one, and it may be proposed again under
    /// the same identity once an earlier one is acknowledged.
    #[error("operation {operation_id} is past the last one the session has room for, {last}")]
    WindowFull {
        /// The operation that was proposed.
        operation_id: FileOperationId,
        /// The highest number the session has room for now.
        last: u64,
    },
}

/// Posture assigned to host materialization verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterializationVerificationPosture {
    /// Host material matched the admitted projection digest.
    Verified,
    /// Host material did not match the admitted projection digest.
    DigestMismatch,
    /// The basis is not valid for the site: the site was written since the
    /// read it names, the binding it was read through ended, or the aperture
    /// issued no such token for the site. So nothing was verified against it.
    BasisNotCurrent,
}
/// Receipt returned after checking materialized host bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMaterializationReceipt {
    /// File site whose materialization was checked.
    pub site_id: FileSiteId,
    /// Basis token expected by the verification.
    pub basis: FileBasisToken,
    /// Expected content digest from Echo's admitted projection.
    pub expected_digest: FileContentDigest,
    /// Observed host content digest.
    pub observed_digest: FileContentDigest,
    /// Materialization verification posture.
    pub posture: MaterializationVerificationPosture,
}

/// Errors returned by the file aperture contract.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileApertureError {
    /// Host identity did not include path evidence.
    #[error("host file identity path evidence is empty")]
    EmptyPathEvidence,
    /// Host identity carried an empty platform identity.
    #[error("host file identity platform identity is empty")]
    EmptyPlatformIdentity,
    /// Input length cannot be represented in deterministic file aperture
    /// encodings.
    #[error("file aperture input length overflows deterministic encoding")]
    LengthOverflow,
    /// The host file site resolved to no causal site.
    #[error("file site {site_id} is unresolved: {failure}")]
    UnresolvedFileSite {
        /// The host file site that did not resolve.
        site_id: FileSiteId,
        /// Why it did not.
        failure: FileBindingFailure,
    },
    /// A binding was declared to an aperture for a scope that is not the
    /// aperture's own.
    #[error("a binding for scope {binding_scope} was declared in scope {aperture_scope}")]
    BindingOutOfScope {
        /// The scope the binding was declared for.
        binding_scope: FileBindingScope,
        /// The scope of the aperture it was declared to.
        aperture_scope: FileBindingScope,
    },
    /// A binding named a causal site that a binding of another host file
    /// site already names in this scope, or named before it ended. That
    /// other site may be ambiguous or unbound and resolve to nothing.
    #[error("causal site {causal_site} is or was named by a binding of file site {host_site}")]
    CausalSiteAlreadyBound {
        /// The causal site the binding named.
        causal_site: CausalSiteId,
        /// The host file site whose binding names it, or named it last.
        host_site: FileSiteId,
    },
    /// Host material was observed for a causal site that no name leads to, in
    /// an aperture with names. Every file there has one.
    #[error("no name leads to causal site {causal_site}, and the aperture has names")]
    FileWithoutName {
        /// The causal site.
        causal_site: CausalSiteId,
    },
    /// Host materialization evidence named a different file site.
    #[error("host file identity mapped to {observed_site_id}, expected {expected_site_id}")]
    SiteIdentityMismatch {
        /// Expected file site id.
        expected_site_id: FileSiteId,
        /// Observed file site id.
        observed_site_id: FileSiteId,
    },
    /// A proposal carried an operation ID the aperture remembers with
    /// different input: another capability, site, basis or bytes.
    #[error("operation {operation_id} was already proposed with different input")]
    OperationIdReused {
        /// The reused operation ID.
        operation_id: FileOperationId,
    },
    /// A request was written against a contract version the aperture does
    /// not support.
    #[error("file-aperture contract version {version} is not supported")]
    UnsupportedContractVersion {
        /// The version the request named.
        version: FileContractVersion,
    },
    /// A proposal named a session this aperture has not issued.
    #[error("file-aperture session {session} was never issued")]
    UnknownSession {
        /// The session the proposal named.
        session: FileSessionId,
    },
    /// A proposal named a session its issuer has not confirmed.
    #[error("file-aperture session {session} was not confirmed")]
    UnconfirmedSession {
        /// The session the proposal named.
        session: FileSessionId,
    },
    /// A proposal acknowledged an operation that was never decided, or the
    /// one it proposes. Its caller cannot be finished with that.
    #[error("operation {number} of session {session} was acknowledged and is not settled")]
    UnsettledAcknowledged {
        /// The session of the operation.
        session: FileSessionId,
        /// The first operation that is not settled.
        number: NonZeroU64,
    },
    /// A proposal carried more content than the aperture can hold in one
    /// site.
    #[error("the content has {len} bytes, and a file site holds at most {limit}")]
    ContentTooLarge {
        /// The length of the proposed content.
        len: u64,
        /// The most a site can hold.
        limit: u64,
    },
}

/// In-memory implementation of the Echo file aperture contract.
///
/// One aperture is one host aperture: it is opened in one
/// [`FileBindingScope`], and every host file site it is asked about is a
/// site in that scope. It holds causal sites under their [`CausalSiteId`]s
/// and the bindings declared to it, and it reaches a causal site from a host
/// file site only through one of those bindings.
///
/// Its coordinate names its history: the scope it was opened in, and every
/// change to a causal site it holds and to a binding declared to it, in
/// order. Two of these issue the same coordinate only when they were opened
/// in one scope and have seen the same changes, and then they hold the same
/// content. The names an aperture was opened with are not part of it, because
/// a coordinate is of content.
///
/// It remembers what it decided for every operation its caller is not
/// finished with, within its [`FileSessionLimits`]. It has no storage, so a
/// session of an earlier life of it is one it knows nothing of.
///
/// It remembers every basis token it issued, for as long as it lives. That
/// record grows with each new pair of a site and a coordinate it is read at,
/// and nothing bounds it. It also keeps the records of every causal site ever
/// bound, also once each of its bindings ended, and of every transition, and
/// nothing bounds those.
/// Both are acceptable for a reference used in tests.
#[derive(Debug)]
pub struct InMemoryFileAperture {
    scope: FileBindingScope,
    next_observation_id: u64,
    /// A digest of every change to a causal site this aperture holds and to
    /// a binding, in order. With the scope it is the aperture's worldline
    /// coordinate.
    history: [u8; DIGEST_LEN],
    bindings: Bindings,
    sites: BTreeMap<CausalSiteId, FileState>,
    issued: IssuedBases,
    sessions: Sessions<OperationRecord>,
    /// The authority proposals have to claim, when the aperture is bound to
    /// one.
    bound_to: Option<FileCapabilityRef>,
    /// Its names, when it was opened with them.
    names: Option<FileNames>,
}

impl InMemoryFileAperture {
    /// Builds an aperture in `scope` with [`FileSessionLimits::DEFAULT`].
    ///
    /// `incarnation` names this life of the aperture. A host never gives two
    /// apertures the same one, a rebuilt one included, because two that share
    /// it issue the same session identities.
    #[must_use]
    pub const fn new(scope: FileBindingScope, incarnation: FileApertureIncarnation) -> Self {
        Self::with_session_limits(scope, incarnation, FileSessionLimits::DEFAULT)
    }

    /// Builds an aperture in `scope`, as [`InMemoryFileAperture::new`] does,
    /// that keeps no more than `limits` allow.
    #[must_use]
    pub const fn with_session_limits(
        scope: FileBindingScope,
        incarnation: FileApertureIncarnation,
        limits: FileSessionLimits,
    ) -> Self {
        Self {
            scope,
            next_observation_id: 0,
            history: [0; DIGEST_LEN],
            bindings: Bindings::new(),
            sites: BTreeMap::new(),
            issued: IssuedBases(BTreeMap::new()),
            sessions: Sessions::new(incarnation, limits),
            bound_to: None,
            names: None,
        }
    }

    /// Builds an aperture as [`InMemoryFileAperture::with_session_limits`]
    /// does, that has names and starts with these.
    ///
    /// Only an aperture built here has any. A name can lead to a file whose
    /// host material was not observed yet.
    #[must_use]
    pub fn with_names(
        scope: FileBindingScope,
        incarnation: FileApertureIncarnation,
        limits: FileSessionLimits,
        names: FileNames,
    ) -> Self {
        Self {
            names: Some(names),
            ..Self::with_session_limits(scope, incarnation, limits)
        }
    }

    /// Binds the aperture to one authority: a proposal that claims another
    /// is denied, and so is a session of another. One that was never bound
    /// decides a proposal under any capability, in the sessions it opened
    /// itself.
    ///
    /// It covers proposals. A read names no capability, and this reference
    /// answers one for every caller.
    #[must_use]
    pub const fn bound_to(mut self, capability: FileCapabilityRef) -> Self {
        self.bound_to = Some(capability);
        self
    }

    /// The authority its sessions are opened under.
    fn authority(&self) -> FileSessionAuthority {
        self.bound_to.map_or(
            FileSessionAuthority::UNBOUND,
            FileSessionAuthority::for_capability,
        )
    }

    /// Opens a session for one issuer to number its operations in.
    ///
    /// The issuer writes the session down and then confirms it with
    /// [`InMemoryFileAperture::confirm_session`], before it proposes anything
    /// in it. When every session is taken, the oldest that was never
    /// confirmed gives way: its issuer may never have heard of it, and
    /// nothing was decided in it.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::NoRoom`] when every session is taken and
    /// confirmed. None of them is taken away, because its issuer may be
    /// waiting for an answer. Returns [`FileSessionError::Exhausted`] when
    /// there is no identity left that was not issued.
    pub fn open_session(&mut self) -> Result<FileSessionId, FileSessionError> {
        self.sessions.open(self.authority())
    }

    /// Confirms that the issuer of a session has written it down. From then
    /// on only [`InMemoryFileAperture::close_session`] ends it. Confirming it
    /// again changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::NotLive`] when the session gave way,
    /// was closed, or was never issued by this aperture. The issuer opens another. It has lost nothing if it never
    /// confirmed this one. Returns [`FileSessionError::Denied`] when the
    /// session was opened under another authority.
    pub fn confirm_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.ensure_own(session)?;
        self.sessions.confirm(session)
    }

    /// Ends a session whose issuer is finished with every operation in it.
    ///
    /// Everything the aperture decided in it is forgotten, and a request
    /// that still arrives for it is answered
    /// [`FileProposalError::OutcomeUnknown`], unless it is malformed. Closing a session that is not
    /// live changes nothing, so an issuer that did not hear the answer closes
    /// it again.
    ///
    /// # Errors
    ///
    /// Returns [`FileSessionError::Denied`] when the session was opened under
    /// another authority.
    pub fn close_session(&mut self, session: FileSessionId) -> Result<(), FileSessionError> {
        self.ensure_own(session)?;
        self.sessions.close(session);
        Ok(())
    }

    /// Refuses a session of another authority, and looks at nothing else.
    fn ensure_own(&self, session: FileSessionId) -> Result<(), FileSessionError> {
        if session.authority() == self.authority() {
            Ok(())
        } else {
            Err(FileSessionError::Denied)
        }
    }

    /// How many decided operations the aperture remembers now. It is never
    /// more than its limits' sessions times their window.
    #[must_use]
    pub fn remembered_operations(&self) -> usize {
        self.sessions.recorded()
    }

    /// Returns the scope this aperture was opened in.
    #[must_use]
    pub const fn scope(&self) -> FileBindingScope {
        self.scope
    }

    /// Declares a binding from a host file site to a causal site, and returns
    /// its version. A host names that version to end the binding.
    ///
    /// Declaring a binding the aperture already holds changes nothing, and
    /// returns the version that is held. Any other declaration moves the
    /// aperture's coordinate. A binding that ended can be declared again: the
    /// causal site still holds what it held, and the binding has its next
    /// [`FileBindingVersion`].
    ///
    /// A version is unique only within this aperture's life. An aperture
    /// built again counts from one, so a host that stores a version stores
    /// the [`FileApertureIncarnation`] beside it.
    ///
    /// In one scope a causal site is named by the bindings of one host file
    /// site. A binding that names a causal site another host file site's
    /// binding already names is refused, and that other binding need not be
    /// one that resolves: a candidate of an ambiguous site counts, and so
    /// does a binding that ended. What an observation through a second host
    /// file would mean is not decided: its file may simply not have been
    /// written since a save through the first, and reading that as an
    /// external change would put the old bytes back.
    ///
    /// A second binding of the same host file site to a causal site that no
    /// other host file site names is kept beside the first as another
    /// candidate, and the site is then ambiguous: the aperture resolves it
    /// to neither until [`InMemoryFileAperture::end_binding`] has ended all
    /// but one.
    ///
    /// A declaration never moves a binding. A file identified by its path
    /// alone is another host file site at another path, and so is any file
    /// under stronger identity evidence.
    /// [`InMemoryFileAperture::move_binding`] is how a host says that two
    /// host file sites are one file. A file identified by a platform identity
    /// keeps its host file site at another path.
    ///
    /// The causal site need not hold anything yet. An observation through
    /// the binding imports the host's bytes there.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::BindingOutOfScope`] when the binding was
    /// declared for a scope other than this aperture's, and
    /// [`FileApertureError::CausalSiteAlreadyBound`] when a binding of
    /// another host file site names the causal site, or named it before it
    /// ended. Nothing changes for either.
    pub fn declare_binding(
        &mut self,
        binding: FileSiteBinding,
    ) -> Result<FileBindingVersion, FileApertureError> {
        if binding.scope != self.scope {
            return Err(FileApertureError::BindingOutOfScope {
                binding_scope: binding.scope,
                aperture_scope: self.scope,
            });
        }
        if let Some(held) = self.bindings.held_version(binding) {
            return Ok(held);
        }
        let history = binding::declared_in(self.history, binding);
        let at = coordinate_of(self.scope, history);
        let version = self.bindings.declare(binding, at)?;
        self.history = history;
        Ok(version)
    }

    /// Ends one version of a binding the aperture holds, and returns the
    /// record it keeps of it.
    ///
    /// [`InMemoryFileAperture::declare_binding`] answered with the version.
    /// Naming it is what keeps a request that arrives twice from ending the
    /// binding a second time, after it was declared again.
    ///
    /// The host file site no longer resolves through the binding. The causal
    /// site keeps its content, and it stays refused to every other host file
    /// site, so ending a binding is no way to move one. A binding that ended
    /// does not move: [`InMemoryFileAperture::move_binding`] takes one that is
    /// held.
    ///
    /// The end moves the aperture's coordinate. Every basis token read
    /// through the binding is stale from then on, also once the binding is
    /// declared again. An operation decided before the end keeps its
    /// decision, and a retry is answered with it.
    ///
    /// # Errors
    ///
    /// Returns [`FileBindingNotHeld`] when the aperture does not hold
    /// `version` of `binding`: it was never declared here, or it already
    /// ended. Nothing changes then, also when a later version is held.
    pub fn end_binding(
        &mut self,
        binding: FileSiteBinding,
        version: FileBindingVersion,
    ) -> Result<FileBindingRecord, FileBindingNotHeld> {
        let history = binding::ended_in(self.history, binding);
        let at = coordinate_of(self.scope, history);
        let record = self.bindings.end(binding, version, at)?;
        self.history = history;
        Ok(record)
    }

    /// Moves one version of a causal site's binding from the host file site
    /// `from` identifies to the one `to` identifies, and returns the record it
    /// keeps of the transition.
    ///
    /// It is for a file that has another host file site than before, for one
    /// of the reasons in [`FileTransitionEvent`]. The host vouches that the
    /// two are one file, and which event it was. The aperture cannot check the
    /// first and does not compare the event with the paths. The record shows
    /// no path. Nothing undoes a wrong claim: it joins the histories of two
    /// files.
    ///
    /// The transition ends `version` and begins the next one, in one change.
    /// There is no coordinate at which both host file sites are bound, or
    /// neither. The causal site keeps its content and belongs to the new host
    /// file site from then on. The old one holds no binding.
    ///
    /// The coordinate moves. No way to show equivalence is defined, so every
    /// basis token read before is stale through the new host file site, also
    /// after a second transition back. An operation decided before keeps its
    /// decision. A retry names the host file site it named first.
    ///
    /// A host whose first answer was lost asks again and is told that the
    /// version is not held. It finds the answer in
    /// [`InMemoryFileAperture::binding_transitions`]: the transition of
    /// `causal_site` that ended `version`. At most one did. If there is none,
    /// or it names another event or other host file sites, the request was
    /// not carried out.
    ///
    /// A host observes the new file only after it has written the last save
    /// to it. Until then its bytes read as an external change, and the old
    /// content replaces the save.
    ///
    /// # Errors
    ///
    /// Nothing changes for any of these. Returns
    /// [`FileTransitionError::Evidence`] when `from` or `to` identifies
    /// nothing, [`FileTransitionError::NotHeld`] when `version` is not held
    /// at the host file site of `from`, as when the request arrives a second
    /// time, [`FileTransitionError::AmbiguousHostSite`] when that site holds
    /// another binding too, [`FileTransitionError::HostSiteBound`] when the
    /// host file site of `to` holds a binding, and
    /// [`FileTransitionError::NotStronger`] when `event` is an identity
    /// upgrade and `to` is not stronger evidence than `from`.
    pub fn move_binding(
        &mut self,
        event: FileTransitionEvent,
        causal_site: CausalSiteId,
        version: FileBindingVersion,
        from: &HostFileIdentity,
        to: &HostFileIdentity,
    ) -> Result<FileBindingTransition, FileTransitionError> {
        let (from, to) = (from.site_resolution()?, to.site_resolution()?);
        let binding = FileSiteBinding {
            scope: self.scope,
            host_site: from.file_site_id,
            causal_site,
        };
        let history = transition::moved_in(self.history, event, causal_site, to.file_site_id);
        let at = coordinate_of(self.scope, history);
        let transition = self
            .bindings
            .transfer(event, binding, version, [from, to], at)?;
        if let Some(state) = self.sites.get_mut(&causal_site) {
            state.identity_posture = to.posture;
        }
        self.history = history;
        Ok(transition)
    }

    /// The record of every transition, oldest first. Each is kept for as long
    /// as the aperture lives.
    pub fn binding_transitions(&self) -> impl Iterator<Item = &FileBindingTransition> + '_ {
        self.bindings.transitions()
    }

    /// The record of every binding declared to this aperture: those it holds
    /// and those that ended. They come by causal site, and for one causal
    /// site by version.
    ///
    /// The record of a binding that ended is kept for as long as the
    /// aperture lives.
    pub fn binding_records(&self) -> impl Iterator<Item = &FileBindingRecord> + '_ {
        self.bindings.records()
    }

    /// Resolves a host file site to the causal site its binding names.
    ///
    /// The answer depends only on the bindings declared to this aperture and
    /// on which causal sites hold content, so it is the same each time until
    /// one of those changes. The site's path is never consulted.
    ///
    /// # Errors
    ///
    /// Returns [`FileBindingFailure::Missing`] when no binding is held for
    /// `site_id`, [`FileBindingFailure::Ambiguous`] when more than one is,
    /// and [`FileBindingFailure::Invalid`] when the one binding names a
    /// causal site that holds nothing. A binding that ended is not held.
    pub fn resolve(&self, site_id: FileSiteId) -> Result<CausalSiteId, FileBindingFailure> {
        let FileBindingRecord { binding, .. } = self.bindings.bound(site_id)?;
        if self.sites.contains_key(&binding.causal_site) {
            Ok(binding.causal_site)
        } else {
            Err(FileBindingFailure::Invalid)
        }
    }

    /// The binding for `site_id` and the content its causal site holds.
    fn held(
        &self,
        site_id: FileSiteId,
    ) -> Result<(FileBindingRecord, &FileState), FileBindingFailure> {
        let bound = self.bindings.bound(site_id)?;
        let state = self
            .sites
            .get(&bound.binding.causal_site)
            .ok_or(FileBindingFailure::Invalid)?;
        Ok((bound, state))
    }

    /// Whether the aperture may take in a file at `causal_site`. One with
    /// names holds no file without one.
    fn may_hold(&self, causal_site: CausalSiteId) -> bool {
        self.names
            .as_ref()
            .is_none_or(|names| names.lead_to(causal_site))
    }

    /// The coordinate a reading taken now is taken at.
    fn coordinate_now(&self) -> FileReadingCoordinate {
        coordinate_of(self.scope, self.history)
    }

    /// Reads what `name` leads to, for every caller. This reference enforces
    /// no policy on a read.
    ///
    /// # Errors
    ///
    /// Returns [`FileNameReadError::WithoutNames`] when the aperture was not
    /// built by [`InMemoryFileAperture::with_names`], and
    /// [`FileNameReadError::UnknownGroup`] when it has no such group.
    pub fn read_name(&self, name: &FileName) -> Result<FileNameReading, FileNameReadError> {
        self.names
            .as_ref()
            .ok_or(FileNameReadError::WithoutNames)?
            .read(name)
    }

    /// Accepts host file material and returns a reconciled Echo projection.
    ///
    /// The host file site the material names has to be bound. Material for
    /// a bound site whose causal site holds nothing is imported there, and
    /// the strength of the evidence that identified the host file site is
    /// taken from the material then.
    ///
    /// Material whose bytes differ from what the causal site holds is an
    /// external change, and the host's bytes replace the content. The
    /// aperture cannot tell a file someone edited from a file that has not
    /// been written since a save, so a host observes a file only after it
    /// has written the last save to it.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnresolvedFileSite`] when no binding, or
    /// more than one, is declared for the host file site. Nothing is
    /// observed for it. Returns [`FileApertureError::FileWithoutName`]
    /// when the aperture has names, holds nothing at the causal site and has
    /// no name for it. Returns [`FileApertureError::LengthOverflow`] if
    /// host identity evidence cannot be encoded deterministically.
    pub fn observe(
        &mut self,
        snapshot: HostFileSnapshot,
    ) -> Result<HostFileObservationReceipt, FileApertureError> {
        let snapshot = snapshot.into_observed_material()?;
        let site_resolution = snapshot.identity.site_resolution()?;
        let site_id = site_resolution.file_site_id;
        let FileBindingRecord { binding, .. } = self
            .bindings
            .bound(site_id)
            .map_err(|failure| FileApertureError::UnresolvedFileSite { site_id, failure })?;
        let observation_id = self.next_observation_id;
        let next_observation_id = observation_id
            .checked_add(1)
            .ok_or(FileApertureError::LengthOverflow)?;

        let fingerprint = snapshot.fingerprint;
        let may_hold = self.may_hold(binding.causal_site);
        let posture = match self.sites.get_mut(&binding.causal_site) {
            Some(state) if state.content_digest == fingerprint.content_digest => {
                HostObservationPosture::Unchanged
            }
            Some(state) => {
                // `observe` has reported an exhausted revision counter as a
                // length overflow since before the counter had its own error.
                state
                    .advance(
                        fingerprint.content_digest,
                        fingerprint.byte_len,
                        snapshot.bytes,
                    )
                    .map_err(|RevisionExhausted| FileApertureError::LengthOverflow)?;
                self.history = state.recorded_in(self.history, binding);
                HostObservationPosture::ExternalChange
            }
            None if !may_hold => {
                return Err(FileApertureError::FileWithoutName {
                    causal_site: binding.causal_site,
                });
            }
            None => {
                let state = FileState::new(
                    site_resolution.posture,
                    fingerprint.content_digest,
                    fingerprint.byte_len,
                    snapshot.bytes,
                );
                self.history = state.recorded_in(self.history, binding);
                self.sites.insert(binding.causal_site, state);
                HostObservationPosture::InitialImport
            }
        };
        self.next_observation_id = next_observation_id;

        let projection = self.projection(site_id)?;
        Ok(HostFileObservationReceipt {
            observation_id,
            site_id,
            site_identity_posture: site_resolution.posture,
            posture,
            fingerprint,
            projection,
        })
    }

    /// Returns the reading of the causal site a host file site resolves to,
    /// at the aperture's current coordinate.
    ///
    /// It takes the aperture mutably because it issues the reading's basis
    /// token. A read at the same coordinate issues the same token again.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnresolvedFileSite`] when `site_id`
    /// resolves to no causal site.
    pub fn projection(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileApertureError> {
        self.issue_reading(site_id)
            .map_err(|failure| FileApertureError::UnresolvedFileSite { site_id, failure })
    }

    /// The reading [`InMemoryFileAperture::projection`] answers with. The one
    /// thing that can keep it from being taken is that the site is unresolved.
    fn issue_reading(
        &mut self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileBindingFailure> {
        let (bound, state) = self.held(site_id)?;
        let projection = state.projection(bound.binding, self.coordinate_now());
        let validity = state.validity(bound);
        self.issued.record(&projection, validity);
        Ok(projection)
    }

    /// Decides desired content against the basis its writer read.
    ///
    /// This is the causal content-intent step before any host filesystem
    /// write. The basis is validated before the bytes are compared, so a
    /// proposal on a basis the site has left is obstructed whatever bytes it
    /// carries. A refusal is returned as a decision in the receipt.
    ///
    /// A basis is valid while its site has not been written since the read
    /// it was issued for and the binding it was read through is held, so
    /// several can be valid for one site at once. One the site has left is
    /// reported as [`FileObstructionReason::StaleBasis`], also when the site
    /// has returned to the same bytes. So is one read through a binding that
    /// ended, once the binding is declared again. One this aperture never
    /// issued for the site is reported as
    /// [`FileObstructionReason::UnknownBasis`].
    ///
    /// A proposal whose operation ID the aperture remembers is not decided
    /// again. With the same input it is a retry, and the receipt carries the
    /// decision the operation first got. An operation is forgotten only
    /// after its caller acknowledged it or closed its session, and then it is
    /// not decided again either.
    ///
    /// A proposal that is malformed changes nothing, and its acknowledgement
    /// is not taken. Any other proposal's is, also when the proposal itself
    /// gets no decision.
    ///
    /// The contract version is read before anything else in the proposal.
    /// This reference supports [`FileContractVersion::CURRENT`] and no
    /// other. The authority is decided next. An aperture that was bound with
    /// [`InMemoryFileAperture::bound_to`] denies a proposal that claims
    /// another capability, or that names a session of another authority, as
    /// [`FileProposalError::Denied`]. Such a proposal
    /// is no operation: it takes no operation ID and no acknowledgement, and
    /// nothing is remembered of it. An aperture that was not bound enforces
    /// nothing.
    ///
    /// # Errors
    ///
    /// Returns [`FileProposalError::Denied`] when the aperture is bound to
    /// another authority than the proposal claims, or its session was opened
    /// under another.
    /// Returns [`FileProposalError::MalformedRequest`] when the proposal
    /// names a contract version this aperture does not support, when the
    /// proposed bytes are too long for deterministic encoding, when the
    /// operation ID is one the aperture remembers with different input, when
    /// its session was never issued or never confirmed, or when the proposal
    /// acknowledges an operation that is not settled.
    /// Returns [`FileProposalError::OutcomeUnknown`] when the operation may
    /// have been decided and nothing is recorded of it, and
    /// [`FileProposalError::WindowFull`] when its session has too many
    /// operations its caller is not finished with.
    /// Returns [`FileProposalError::InfrastructureFailure`] when the site has
    /// no revision left to advance to. None of these is a decision.
    pub fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        let FileContentProposal {
            contract_version,
            operation_id,
            acknowledged_through,
            capability,
            site_id,
            basis,
            bytes,
        } = proposal;
        if contract_version != FileContractVersion::CURRENT {
            return Err(FileProposalError::MalformedRequest(
                FileApertureError::UnsupportedContractVersion {
                    version: contract_version,
                },
            ));
        }
        let content_digest = FileContentDigest::for_bytes(&bytes);
        let decided = |decision, revisions: Revisions| FileContentIntentReceipt {
            operation_id,
            site_id,
            previous_basis: basis,
            input_digest: content_digest,
            decision,
            prior_revision: revisions.prior,
            settled_revision: revisions.settled,
            runtime: FileRuntimeEvidence::unavailable(FileEvidenceGap::NoRuntime),
        };
        // Before anything the proposal names is looked at. What it claims
        // without authority is no operation, so nothing is recorded of it.
        if self.bound_to.is_some_and(|granted| granted != capability)
            || operation_id.session().authority() != self.authority()
        {
            return Err(FileProposalError::Denied);
        }
        let byte_len = ensure_len_fits(bytes.len()).map_err(FileProposalError::MalformedRequest)?;
        let input = OperationInput {
            contract_version,
            capability,
            site_id,
            basis,
            content_digest,
            byte_len,
        };

        self.check_acknowledgement(operation_id, acknowledged_through)
            .map_err(FileProposalError::MalformedRequest)?;
        let session = operation_id.session();
        let known = match self.sessions.standing(operation_id, acknowledged_through) {
            Standing::NeverIssued => {
                return Err(FileProposalError::MalformedRequest(
                    FileApertureError::UnknownSession { session },
                ));
            }
            Standing::Unconfirmed => {
                return Err(FileProposalError::MalformedRequest(
                    FileApertureError::UnconfirmedSession { session },
                ));
            }
            Standing::Decided(record) if record.input != input => {
                return Err(FileProposalError::MalformedRequest(
                    FileApertureError::OperationIdReused { operation_id },
                ));
            }
            Standing::Decided(record) => Ok(Some(*record)),
            Standing::New => Ok(None),
            Standing::Forgotten => Err(FileProposalError::OutcomeUnknown { operation_id }),
            Standing::PastTheWindow { last } => {
                Err(FileProposalError::WindowFull { operation_id, last })
            }
        };
        self.sessions.acknowledge(session, acknowledged_through);
        if let Some(record) = known? {
            return Ok(decided(record.decision(bytes), record.revisions));
        }

        let (decision, revisions) = self.decide(input, bytes)?;
        self.sessions.record(
            operation_id,
            OperationRecord {
                input,
                outcome: RecordedOutcome::of(&decision),
                revisions,
            },
        );
        Ok(decided(decision, revisions))
    }

    /// Refuses an acknowledgement its caller cannot mean. A caller that
    /// proposes an operation still waits for that one, and it is finished
    /// only with operations that were decided.
    fn check_acknowledgement(
        &self,
        operation_id: FileOperationId,
        through: u64,
    ) -> Result<(), FileApertureError> {
        let session = operation_id.session();
        let number = operation_id.number();
        if through >= number.get() {
            return Err(FileApertureError::UnsettledAcknowledged { session, number });
        }
        self.sessions
            .check_acknowledgement(session, through)
            .map_err(
                |UndecidedAcknowledged { number }| FileApertureError::UnsettledAcknowledged {
                    session,
                    number,
                },
            )
    }

    /// Decides an operation the aperture does not remember, and names the
    /// revisions the decision was between.
    fn decide(
        &mut self,
        input: OperationInput,
        bytes: Vec<u8>,
    ) -> Result<(FileContentDecision, Revisions), FileProposalError> {
        let obstructed =
            |reason, revisions| Ok((FileContentDecision::Obstructed { reason }, revisions));
        let OperationInput {
            site_id,
            basis,
            content_digest,
            byte_len,
            ..
        } = input;
        // A missing, an ambiguous and an invalid binding are one refusal.
        let Ok(bound) = self.bindings.bound(site_id) else {
            return obstructed(FileObstructionReason::UnresolvedSite, Revisions::UNVERIFIED);
        };
        let binding = bound.binding;
        let (scope, history) = (self.scope, self.history);
        let Some(state) = self.sites.get_mut(&binding.causal_site) else {
            return obstructed(FileObstructionReason::UnresolvedSite, Revisions::UNVERIFIED);
        };
        let current = state.validity(bound);
        let prior = current.revision;
        let Some(read) = self.issued.read(binding.causal_site, basis) else {
            return obstructed(FileObstructionReason::UnknownBasis, Revisions::UNVERIFIED);
        };
        if read.validity != current {
            return obstructed(
                FileObstructionReason::StaleBasis,
                Revisions::stale(read.validity.revision),
            );
        }
        if content_digest == state.content_digest {
            // The site was not written since the proposal's basis was read,
            // so that reading still holds, and so does its basis.
            let projection = state.projection(binding, read.coordinate);
            return Ok((
                FileContentDecision::Unchanged { projection },
                Revisions::between(prior, prior),
            ));
        }
        state
            .advance(content_digest, byte_len, bytes)
            .map_err(
                |RevisionExhausted| FileProposalError::InfrastructureFailure {
                    detail: format!("file site {site_id} has no revision left to advance to"),
                },
            )?;
        let history = state.recorded_in(history, binding);
        let projection = state.projection(binding, coordinate_of(scope, history));
        let settled = state.validity(bound);
        self.issued.record(&projection, settled);
        self.history = history;
        Ok((
            FileContentDecision::Committed { projection },
            Revisions::between(prior, settled.revision),
        ))
    }

    /// Verifies that host material matches an admitted Echo projection.
    ///
    /// The basis is checked before the digests are compared, by the rule a
    /// proposal's is. One that is not valid for the site is reported as
    /// [`MaterializationVerificationPosture::BasisNotCurrent`].
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnresolvedFileSite`] when the site
    /// resolves to no causal site, or
    /// [`FileApertureError::SiteIdentityMismatch`] when `snapshot` names a
    /// different file site.
    pub fn verify_materialization(
        &self,
        site_id: FileSiteId,
        basis: FileBasisToken,
        snapshot: HostFileSnapshot,
    ) -> Result<FileMaterializationReceipt, FileApertureError> {
        let snapshot = snapshot.into_observed_material()?;
        let observed_site_id = snapshot.identity.site_id()?;
        if observed_site_id != site_id {
            return Err(FileApertureError::SiteIdentityMismatch {
                expected_site_id: site_id,
                observed_site_id,
            });
        }

        let (bound, state) = self
            .held(site_id)
            .map_err(|failure| FileApertureError::UnresolvedFileSite { site_id, failure })?;
        let expected_digest = state.content_digest;
        let observed_digest = snapshot.fingerprint.content_digest;
        let current = state.validity(bound);
        let valid = self
            .issued
            .read(bound.binding.causal_site, basis)
            .is_some_and(|read| read.validity == current);
        let posture = if !valid {
            MaterializationVerificationPosture::BasisNotCurrent
        } else if expected_digest == observed_digest {
            MaterializationVerificationPosture::Verified
        } else {
            MaterializationVerificationPosture::DigestMismatch
        };
        Ok(FileMaterializationReceipt {
            site_id,
            basis,
            expected_digest,
            observed_digest,
            posture,
        })
    }
}

/// A site's revision counter cannot advance.
struct RevisionExhausted;

/// The read a basis token was issued for.
#[derive(Clone, Copy, Debug)]
struct IssuedRead {
    causal_site: CausalSiteId,
    coordinate: FileReadingCoordinate,
    validity: BasisValidity,
}

/// What a basis token rests on. A token is valid for its site while both are
/// what they were at the read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BasisValidity {
    /// The revision the read saw. The basis is valid while its site is at
    /// this revision.
    revision: FileContentRevision,
    /// The version of the binding the site was read through.
    binding: FileBindingVersion,
}

/// Every basis token an aperture handed out with a reading.
#[derive(Debug)]
struct IssuedBases(BTreeMap<FileBasisToken, IssuedRead>);

impl IssuedBases {
    /// Records that `projection`, whose basis rests on `validity`, was
    /// handed out.
    fn record(&mut self, projection: &FileContentProjection, validity: BasisValidity) {
        self.0.insert(
            projection.basis,
            IssuedRead {
                causal_site: projection.reading.causal_site,
                coordinate: projection.reading.coordinate,
                validity,
            },
        );
    }

    /// The read of `causal_site` that `basis` was issued for. There is none
    /// for a token that was never issued, or was issued for another site.
    fn read(&self, causal_site: CausalSiteId, basis: FileBasisToken) -> Option<IssuedRead> {
        self.0
            .get(&basis)
            .copied()
            .filter(|read| read.causal_site == causal_site)
    }
}

/// What one operation ID was proposed with: every field of the request but
/// the ID, with a digest and a length standing for the bytes. Two proposals
/// are the same operation when these are equal.
///
/// A request in a contract version the aperture does not support is refused
/// before one of these is built. The aperture supports one version, so every
/// remembered `contract_version` is that one, and two of these never differ
/// by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OperationInput {
    contract_version: FileContractVersion,
    capability: FileCapabilityRef,
    site_id: FileSiteId,
    basis: FileBasisToken,
    content_digest: FileContentDigest,
    byte_len: u64,
}

/// What the aperture remembers of a decided operation.
///
/// It holds no content bytes. A retry carries the same bytes, and a decision
/// that accepted them projects exactly those.
#[derive(Clone, Copy, Debug)]
struct OperationRecord {
    input: OperationInput,
    outcome: RecordedOutcome,
    revisions: Revisions,
}

/// The revisions a decision was between, as its receipt reports them.
#[derive(Clone, Copy, Debug)]
struct Revisions {
    prior: FileEvidence<FileContentRevision>,
    settled: FileEvidence<FileContentRevision>,
}

impl Revisions {
    /// Those of a refusal whose basis names no read of the site that the
    /// aperture can verify.
    const UNVERIFIED: Self = Self {
        prior: FileEvidence::Unavailable(FileEvidenceGap::UnverifiedBasis),
        settled: FileEvidence::Unavailable(FileEvidenceGap::Refused),
    };

    /// Those of a refusal on a basis the site has left. `read` is the
    /// revision that basis was read at.
    const fn stale(read: FileContentRevision) -> Self {
        Self {
            prior: FileEvidence::Available(read),
            settled: FileEvidence::Unavailable(FileEvidenceGap::Refused),
        }
    }

    const fn between(prior: FileContentRevision, settled: FileContentRevision) -> Self {
        Self {
            prior: FileEvidence::Available(prior),
            settled: FileEvidence::Available(settled),
        }
    }
}

/// What a decision is rebuilt from. A decision that accepted the proposal
/// keeps the name of the reading it returned, so a retry is answered with
/// that reading and not with one taken at the retry's coordinate.
#[derive(Clone, Copy, Debug)]
enum RecordedOutcome {
    Committed {
        identity_posture: FileSiteIdentityPosture,
        reading: FileReadingKey,
        settled_basis: FileBasisToken,
    },
    Unchanged {
        identity_posture: FileSiteIdentityPosture,
        reading: FileReadingKey,
    },
    Obstructed {
        reason: FileObstructionReason,
    },
}

impl RecordedOutcome {
    const fn of(decision: &FileContentDecision) -> Self {
        match decision {
            FileContentDecision::Committed { projection } => Self::Committed {
                identity_posture: projection.site_identity_posture,
                reading: projection.reading,
                settled_basis: projection.basis,
            },
            FileContentDecision::Unchanged { projection } => Self::Unchanged {
                identity_posture: projection.site_identity_posture,
                reading: projection.reading,
            },
            FileContentDecision::Obstructed { reason } => Self::Obstructed { reason: *reason },
        }
    }
}

impl OperationRecord {
    /// Rebuilds the decision this operation first got. `bytes` are the
    /// retry's bytes, which equal the first proposal's.
    fn decision(&self, bytes: Vec<u8>) -> FileContentDecision {
        let input = self.input;
        let projection = |site_identity_posture, reading, basis| FileContentProjection {
            site_id: input.site_id,
            site_identity_posture,
            reading,
            basis,
            content_digest: input.content_digest,
            byte_len: input.byte_len,
            bytes,
        };
        match self.outcome {
            RecordedOutcome::Committed {
                identity_posture,
                reading,
                settled_basis,
            } => FileContentDecision::Committed {
                projection: projection(identity_posture, reading, settled_basis),
            },
            // An unchanged site kept the basis the proposal was made on.
            RecordedOutcome::Unchanged {
                identity_posture,
                reading,
            } => FileContentDecision::Unchanged {
                projection: projection(identity_posture, reading, input.basis),
            },
            RecordedOutcome::Obstructed { reason } => FileContentDecision::Obstructed { reason },
        }
    }
}

/// The content one causal site holds.
#[derive(Clone, Debug)]
struct FileState {
    /// The strength of the evidence that identified the one host file site
    /// bound to this causal site, as the observation that imported it or the
    /// last transition saw.
    identity_posture: FileSiteIdentityPosture,
    generation: u64,
    content_digest: FileContentDigest,
    /// Length of `bytes`, checked to fit the deterministic encoding by
    /// whoever handed the bytes in.
    byte_len: u64,
    bytes: Vec<u8>,
}

impl FileState {
    const fn new(
        identity_posture: FileSiteIdentityPosture,
        content_digest: FileContentDigest,
        byte_len: u64,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            identity_posture,
            generation: 0,
            content_digest,
            byte_len,
            bytes,
        }
    }

    fn advance(
        &mut self,
        content_digest: FileContentDigest,
        byte_len: u64,
        bytes: Vec<u8>,
    ) -> Result<(), RevisionExhausted> {
        self.generation = self.generation.checked_add(1).ok_or(RevisionExhausted)?;
        self.content_digest = content_digest;
        self.byte_len = byte_len;
        self.bytes = bytes;
        Ok(())
    }

    fn revision(&self, causal_site: CausalSiteId) -> FileContentRevision {
        FileContentRevision::derive(causal_site, self.generation, self.content_digest)
    }

    /// What a basis for a reading of this content through `bound`, taken
    /// now, rests on.
    fn validity(&self, bound: FileBindingRecord) -> BasisValidity {
        BasisValidity {
            revision: self.revision(bound.binding.causal_site),
            binding: bound.version,
        }
    }

    /// The history an aperture has after this content became what the
    /// causal site of `binding` holds, given the history it had before.
    ///
    /// The host file site is part of it. Two apertures that reached one
    /// causal site through two host file sites read it with different site
    /// IDs, and sometimes with different identity postures, and so they do
    /// not share a coordinate. The declarations in the history tell those
    /// two apart already, and with them either of the two sites here would
    /// do alone. Two things need no entry of their own. The posture is
    /// fixed by the domain a site ID is derived under. The
    /// revision is how many changes to the causal site the history already
    /// holds.
    fn recorded_in(&self, history: [u8; DIGEST_LEN], binding: FileSiteBinding) -> [u8; DIGEST_LEN] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"echo.file-aperture.history.v1");
        hasher.update(&history);
        hasher.update(binding.host_site.as_bytes());
        hasher.update(binding.causal_site.as_bytes());
        hasher.update(self.content_digest.as_bytes());
        *hasher.finalize().as_bytes()
    }

    /// The reading of this content that a host file site bound by `binding`
    /// is given at `coordinate`. It derives the reading's basis token, and
    /// whoever hands the reading out records it as issued.
    fn projection(
        &self,
        binding: FileSiteBinding,
        coordinate: FileReadingCoordinate,
    ) -> FileContentProjection {
        FileContentProjection {
            site_id: binding.host_site,
            site_identity_posture: self.identity_posture,
            reading: FileReadingKey {
                causal_site: binding.causal_site,
                coordinate,
                law: FileOpticLaw::CONTENT,
                aperture: FileOpticAperture::WHOLE_SITE,
            },
            basis: FileBasisToken::derive(binding.causal_site, coordinate, self.content_digest),
            content_digest: self.content_digest,
            byte_len: self.byte_len,
            bytes: self.bytes.clone(),
        }
    }
}

/// The coordinate of an aperture opened in `scope` whose changes so far
/// digest to `history`. Both are part of it. Two apertures in two scopes
/// never name a reading alike, and two in one scope do so only after the
/// same changes in the same order, when they hold the same content.
fn coordinate_of(scope: FileBindingScope, history: [u8; DIGEST_LEN]) -> FileReadingCoordinate {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo.file-aperture.reading-coordinate.v2");
    hasher.update(scope.as_bytes());
    hasher.update(&history);
    FileReadingCoordinate(*hasher.finalize().as_bytes())
}

fn ensure_len_fits(len: usize) -> Result<u64, FileApertureError> {
    u64::try_from(len).map_err(|_error| FileApertureError::LengthOverflow)
}

fn update_len_prefixed(hasher: &mut blake3::Hasher, bytes: &[u8]) -> Result<(), FileApertureError> {
    let len = ensure_len_fits(bytes.len())?;
    hasher.update(&len.to_le_bytes());
    hasher.update(bytes);
    Ok(())
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8; DIGEST_LEN]) -> fmt::Result {
    for byte in bytes {
        write!(f, "{byte:02x}")?;
    }
    Ok(())
}
