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
//! Every proposal carries a caller-issued [`FileOperationId`]. The same ID
//! with the same input is a retry and gets the decision the operation first
//! got. The same ID with different input is refused and never answered with
//! the earlier success.
//!
//! Every proposal also names the [`FileContractVersion`] it was written
//! against and the [`FileCapabilityRef`] it is made under. A proposal in a
//! version the aperture does not support is a malformed request. The
//! in-memory reference holds no policy and enforces no capability.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// Number of bytes in Echo file-aperture digests.
const DIGEST_LEN: usize = 32;

/// Number of bytes in a caller-issued operation ID.
const OPERATION_ID_LEN: usize = 16;

/// Number of bytes in a capability reference.
const CAPABILITY_REF_LEN: usize = 32;

/// Domain prefix for platform-stable file-site identity.
const FILE_SITE_PLATFORM_DOMAIN: &[u8] = b"echo.file-site.v2.platform";
/// Domain prefix for path-bound file-site identity.
const FILE_SITE_PATH_BOUND_DOMAIN: &[u8] = b"echo.file-site.v2.path-bound";
/// Domain prefix for host metadata fingerprints.
const HOST_METADATA_DOMAIN: &[u8] = b"echo:file-aperture:metadata:v1";
/// Domain prefix for basis tokens.
const BASIS_DOMAIN: &[u8] = b"echo:file-aperture:basis:v1";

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

/// Identity posture for an Echo file site resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSiteIdentityPosture {
    /// Site id was derived from stable host-local platform identity evidence.
    PlatformStable,
    /// Site id was derived only from path evidence and is rename-sensitive.
    PathBound,
}

/// Resolved host identity for a file-like local aperture artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSiteResolution {
    /// Resolved host-aperture file site id.
    pub file_site_id: FileSiteId,
    /// Identity strength that produced `file_site_id`.
    pub posture: FileSiteIdentityPosture,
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
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileBasisToken([u8; DIGEST_LEN]);

impl FileBasisToken {
    /// Derives a basis token from a site id, generation, and content digest.
    #[must_use]
    pub fn derive(site_id: FileSiteId, generation: u64, digest: FileContentDigest) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(BASIS_DOMAIN);
        hasher.update(site_id.as_bytes());
        hasher.update(&generation.to_le_bytes());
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

/// Bounded Echo projection of file content at a basis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContentProjection {
    /// Echo file site being projected.
    pub site_id: FileSiteId,
    /// Identity strength for the projected file site.
    pub site_identity_posture: FileSiteIdentityPosture,
    /// Basis token for this exact projection.
    pub basis: FileBasisToken,
    /// Content digest for the projected bytes.
    pub content_digest: FileContentDigest,
    /// Exact projected byte length.
    pub byte_len: u64,
    /// Exact projected bytes.
    pub bytes: Vec<u8>,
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

/// Caller-issued identity of one logical content operation.
///
/// The caller issues it, because only the caller knows whether two requests
/// are one save sent twice or two saves. It is sixteen opaque bytes. The
/// aperture never derives one and reads nothing from its value.
///
/// An ID is unique across the aperture, not for each site. The caller sends
/// one ID with one input, which is every other field of the request, and
/// sends the same ID again only to retry that input.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileOperationId([u8; OPERATION_ID_LEN]);

impl FileOperationId {
    /// Wraps the sixteen bytes a caller issued.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; OPERATION_ID_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the bytes the caller issued.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; OPERATION_ID_LEN] {
        &self.0
    }
}

impl fmt::Display for FileOperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for FileOperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileOperationId({self})")
    }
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
    pub const CURRENT: Self = Self(1);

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

/// Reference to the capability or session a request is made under.
///
/// Authority is named by the request. It is never deduced from a path or
/// from who happens to hold the aperture. The reference is thirty-two opaque
/// bytes that whoever grants authority issued, and the aperture reads
/// nothing from its value.
///
/// The in-memory reference enforces no capability: it holds no policy and
/// decides a request on its basis alone. It does treat the capability as
/// part of what an operation ID names, so a request under another capability
/// is never answered as a retry.
///
/// A reference to a session can be enough to act under it, so this type does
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
    /// Wraps the thirty-two bytes a capability or session is referred to by.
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
    /// The caller's identity for this operation. A retry carries the same
    /// one.
    pub operation_id: FileOperationId,
    /// The capability or session the request is made under.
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
            capability,
            site_id,
            basis,
            bytes,
        })
    }
}

/// Why Echo refused a content proposal.
///
/// The reasons stay apart so a caller can tell a writer whose copy is out of
/// date from one whose basis cannot be checked at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileObstructionReason {
    /// The site was written after the read the basis names.
    StaleBasis,
    /// The basis names no read of this site that the aperture can verify.
    UnknownBasis,
    /// Another proposal settled in the same step wrote the same site.
    FootprintConflict,
    /// Policy refused the proposal.
    PolicyDenied,
    /// Evidence the decision needs is not available.
    MissingEvidence,
    /// The proposal's site resolves to nothing the aperture holds.
    UnresolvedSite,
}

/// Echo's answer to a content proposal.
///
/// A refusal is a decision. A proposal that got no decision is a
/// [`FileProposalError`], which has no variant for a refusal.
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
        /// The site's projection, which the proposal did not change.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContentIntentReceipt {
    /// File site targeted by the content intent.
    pub site_id: FileSiteId,
    /// Basis token supplied by the caller.
    pub previous_basis: FileBasisToken,
    /// What Echo decided.
    pub decision: FileContentDecision,
}

/// Why a content proposal got no decision.
///
/// None of these is a refusal. A refusal is
/// [`FileContentDecision::Obstructed`], and it arrives in a receipt.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FileProposalError {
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
}

/// Posture assigned to host materialization verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterializationVerificationPosture {
    /// Host material matched the admitted projection digest.
    Verified,
    /// Host material did not match the admitted projection digest.
    DigestMismatch,
    /// The basis is not the site's current one, so nothing was verified
    /// against it.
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
    /// The requested file site has no admitted basis.
    #[error("unknown file site {site_id}")]
    UnknownFileSite {
        /// Unknown file site id.
        site_id: FileSiteId,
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
}

/// In-memory implementation of the Echo file aperture contract.
#[derive(Debug)]
pub struct InMemoryFileAperture {
    next_observation_id: u64,
    sites: BTreeMap<FileSiteId, FileState>,
    operations: BTreeMap<FileOperationId, OperationRecord>,
    /// The remembered operations, oldest decision first.
    operation_order: VecDeque<FileOperationId>,
    operation_retention: usize,
}

impl Default for InMemoryFileAperture {
    fn default() -> Self {
        Self::with_operation_retention(Self::DEFAULT_OPERATION_RETENTION)
    }
}

impl InMemoryFileAperture {
    /// How many decided operations an aperture remembers unless it is built
    /// with [`InMemoryFileAperture::with_operation_retention`].
    pub const DEFAULT_OPERATION_RETENTION: usize = 1024;

    /// Builds an aperture that remembers the last `retention` decided
    /// operations, so that a retry of one of them gets its first decision.
    ///
    /// The oldest decision is forgotten first, and a retry does not renew a
    /// record. With a retention of zero nothing is remembered and every
    /// proposal is decided as a new operation.
    #[must_use]
    pub const fn with_operation_retention(retention: usize) -> Self {
        Self {
            next_observation_id: 0,
            sites: BTreeMap::new(),
            operations: BTreeMap::new(),
            operation_order: VecDeque::new(),
            operation_retention: retention,
        }
    }

    /// Accepts host file material and returns a reconciled Echo projection.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::LengthOverflow`] if host identity evidence
    /// cannot be encoded deterministically.
    pub fn observe(
        &mut self,
        snapshot: HostFileSnapshot,
    ) -> Result<HostFileObservationReceipt, FileApertureError> {
        let snapshot = snapshot.into_observed_material()?;
        let site_resolution = snapshot.identity.site_resolution()?;
        let site_id = site_resolution.file_site_id;
        let observation_id = self.next_observation_id;
        self.next_observation_id = self
            .next_observation_id
            .checked_add(1)
            .ok_or(FileApertureError::LengthOverflow)?;

        let fingerprint = snapshot.fingerprint;
        let posture = match self.sites.get_mut(&site_id) {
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
                HostObservationPosture::ExternalChange
            }
            None => {
                self.sites.insert(
                    site_id,
                    FileState::new(
                        fingerprint.content_digest,
                        fingerprint.byte_len,
                        snapshot.bytes,
                        site_resolution.posture,
                    ),
                );
                HostObservationPosture::InitialImport
            }
        };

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

    /// Returns the current projection for a file site.
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnknownFileSite`] when `site_id` has no
    /// admitted basis.
    pub fn projection(
        &self,
        site_id: FileSiteId,
    ) -> Result<FileContentProjection, FileApertureError> {
        let state = self
            .sites
            .get(&site_id)
            .ok_or(FileApertureError::UnknownFileSite { site_id })?;
        Ok(state.projection(site_id))
    }

    /// Decides desired content against the basis its writer read.
    ///
    /// This is the causal content-intent step before any host filesystem
    /// write. The basis is validated before the bytes are compared, so a
    /// proposal on a basis the site has left is obstructed whatever bytes it
    /// carries. A refusal is returned as a decision in the receipt.
    ///
    /// This reference holds one valid basis for each site, so it reports
    /// every basis that is not the current one as
    /// [`FileObstructionReason::StaleBasis`].
    ///
    /// A proposal whose operation ID the aperture remembers is not decided
    /// again. With the same input it is a retry, and the receipt carries the
    /// decision the operation first got. A retry after the record has been
    /// forgotten is decided as a new operation.
    ///
    /// The contract version is read before anything else in the proposal.
    /// This reference supports [`FileContractVersion::CURRENT`] and no
    /// other. It carries the proposal's capability and enforces nothing by
    /// it.
    ///
    /// # Errors
    ///
    /// Returns [`FileProposalError::MalformedRequest`] when the proposal
    /// names a contract version this aperture does not support, when the
    /// proposed bytes are too long for deterministic encoding, or when the
    /// operation ID is one the aperture remembers with different input.
    /// Returns [`FileProposalError::InfrastructureFailure`] when the site has
    /// no revision left to advance to. None of these is a refusal.
    pub fn propose_content(
        &mut self,
        proposal: FileContentProposal,
    ) -> Result<FileContentIntentReceipt, FileProposalError> {
        let FileContentProposal {
            contract_version,
            operation_id,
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
        let byte_len = ensure_len_fits(bytes.len()).map_err(FileProposalError::MalformedRequest)?;
        let input = OperationInput {
            contract_version,
            capability,
            site_id,
            basis,
            content_digest: FileContentDigest::for_bytes(&bytes),
            byte_len,
        };
        let decided = |decision| FileContentIntentReceipt {
            site_id,
            previous_basis: basis,
            decision,
        };

        if let Some(record) = self.operations.get(&operation_id) {
            if record.input != input {
                return Err(FileProposalError::MalformedRequest(
                    FileApertureError::OperationIdReused { operation_id },
                ));
            }
            return Ok(decided(record.decision(bytes)));
        }

        let decision = self.decide(input, bytes)?;
        self.remember(operation_id, input, &decision);
        Ok(decided(decision))
    }

    /// Decides an operation the aperture does not remember.
    fn decide(
        &mut self,
        input: OperationInput,
        bytes: Vec<u8>,
    ) -> Result<FileContentDecision, FileProposalError> {
        let OperationInput {
            site_id,
            basis,
            content_digest,
            byte_len,
            ..
        } = input;
        let Some(state) = self.sites.get_mut(&site_id) else {
            return Ok(FileContentDecision::Obstructed {
                reason: FileObstructionReason::UnresolvedSite,
            });
        };
        if state.basis(site_id) != basis {
            return Ok(FileContentDecision::Obstructed {
                reason: FileObstructionReason::StaleBasis,
            });
        }
        if content_digest == state.content_digest {
            return Ok(FileContentDecision::Unchanged {
                projection: state.projection(site_id),
            });
        }
        state
            .advance(content_digest, byte_len, bytes)
            .map_err(
                |RevisionExhausted| FileProposalError::InfrastructureFailure {
                    detail: format!("file site {site_id} has no revision left to advance to"),
                },
            )?;
        Ok(FileContentDecision::Committed {
            projection: state.projection(site_id),
        })
    }

    /// Remembers a decided operation, forgetting the oldest to make room.
    fn remember(
        &mut self,
        operation_id: FileOperationId,
        input: OperationInput,
        decision: &FileContentDecision,
    ) {
        if self.operation_retention == 0 {
            return;
        }
        while self.operation_order.len() >= self.operation_retention {
            let Some(oldest) = self.operation_order.pop_front() else {
                break;
            };
            self.operations.remove(&oldest);
        }
        self.operations.insert(
            operation_id,
            OperationRecord {
                input,
                outcome: RecordedOutcome::of(decision),
            },
        );
        self.operation_order.push_back(operation_id);
    }

    /// Verifies that host material matches an admitted Echo projection.
    ///
    /// The basis is checked before the digests are compared. A basis that is
    /// not the site's current one is reported as
    /// [`MaterializationVerificationPosture::BasisNotCurrent`].
    ///
    /// # Errors
    ///
    /// Returns [`FileApertureError::UnknownFileSite`] when the site is not
    /// known, or [`FileApertureError::SiteIdentityMismatch`] when `snapshot`
    /// names a different file site.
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

        let state = self
            .sites
            .get(&site_id)
            .ok_or(FileApertureError::UnknownFileSite { site_id })?;
        let expected_digest = state.content_digest;
        let observed_digest = snapshot.fingerprint.content_digest;
        let posture = if state.basis(site_id) != basis {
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
}

#[derive(Clone, Copy, Debug)]
enum RecordedOutcome {
    Committed {
        identity_posture: FileSiteIdentityPosture,
        settled_basis: FileBasisToken,
    },
    Unchanged {
        identity_posture: FileSiteIdentityPosture,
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
                settled_basis: projection.basis,
            },
            FileContentDecision::Unchanged { projection } => Self::Unchanged {
                identity_posture: projection.site_identity_posture,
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
        let projection = |site_identity_posture, basis| FileContentProjection {
            site_id: input.site_id,
            site_identity_posture,
            basis,
            content_digest: input.content_digest,
            byte_len: input.byte_len,
            bytes,
        };
        match self.outcome {
            RecordedOutcome::Committed {
                identity_posture,
                settled_basis,
            } => FileContentDecision::Committed {
                projection: projection(identity_posture, settled_basis),
            },
            // An unchanged site kept the basis the proposal was made on.
            RecordedOutcome::Unchanged { identity_posture } => FileContentDecision::Unchanged {
                projection: projection(identity_posture, input.basis),
            },
            RecordedOutcome::Obstructed { reason } => FileContentDecision::Obstructed { reason },
        }
    }
}

#[derive(Clone, Debug)]
struct FileState {
    generation: u64,
    content_digest: FileContentDigest,
    identity_posture: FileSiteIdentityPosture,
    /// Length of `bytes`, checked to fit the deterministic encoding by
    /// whoever handed the bytes in.
    byte_len: u64,
    bytes: Vec<u8>,
}

impl FileState {
    fn new(
        content_digest: FileContentDigest,
        byte_len: u64,
        bytes: Vec<u8>,
        identity_posture: FileSiteIdentityPosture,
    ) -> Self {
        Self {
            generation: 0,
            content_digest,
            identity_posture,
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

    fn basis(&self, site_id: FileSiteId) -> FileBasisToken {
        FileBasisToken::derive(site_id, self.generation, self.content_digest)
    }

    fn projection(&self, site_id: FileSiteId) -> FileContentProjection {
        FileContentProjection {
            site_id,
            site_identity_posture: self.identity_posture,
            basis: self.basis(site_id),
            content_digest: self.content_digest,
            byte_len: self.byte_len,
            bytes: self.bytes.clone(),
        }
    }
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
