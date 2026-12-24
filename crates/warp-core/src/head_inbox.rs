// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Deterministic ingress model and per-head inbox policy (ADR-0008 Phase 3).
//!
//! This module introduces the unified [`IngressEnvelope`] model and the
//! [`HeadInbox`] that replaces raw per-head byte queues with deterministic,
//! content-addressed ingress.
//!
//! # Design Notes
//!
//! - `TypeId` is banned here. Stable kind identifiers only ([`IntentKind`]).
//! - `pending` is keyed by content address for deterministic order and idempotence.
//! - Routing uses [`IngressTarget`]: application traffic targets `DefaultWriter`
//!   or `InboxAddress`, control/debug traffic may target `ExactHead`.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "trusted_runtime")]
use std::ops::Bound;

use thiserror::Error;

use crate::head::WriterHeadKey;
use crate::ident::Hash;
use crate::worldline::WorldlineId;
use crate::{CausalTickReceiptRef, CAUSAL_TICK_RECEIPT_REF_LEN};

const RETAINED_INGRESS_ENVELOPE_MAGIC_V1: &[u8; 8] = b"EINGR001";
const RETAINED_INGRESS_ENVELOPE_MAGIC_V2: &[u8; 8] = b"EINGR002";
/// Retained envelope format that also carries an occurrence.
const RETAINED_INGRESS_ENVELOPE_MAGIC_V3: &[u8; 8] = b"EINGR003";
/// Retained envelope format for causal intents identified by the separated
/// causal recipe ([`IngressIdentityVersion::SeparatedCausal`]).
const RETAINED_INGRESS_ENVELOPE_MAGIC_V4: &[u8; 8] = b"EINGR004";
/// Ingress id domain of the separated causal recipe.
///
/// Like the occurrence domain, it must not begin with `"ingress:"`.
const SEPARATED_CAUSAL_INGRESS_DOMAIN: &[u8] = b"echo.ingress.causal.v3\0";
/// Ingress id domain for an occurrence of content-addressed intent.
///
/// The text names Continuum, whose occurrences were the first. It is hashed
/// into retained identities, so it does not change.
///
/// It must not begin with `"ingress:"`; see [`compute_ingress_id`].
const OCCURRENCE_INGRESS_DOMAIN: &[u8] = b"echo.ingress.continuum-occurrence.v1\0";

// =============================================================================
// IntentKind
// =============================================================================

/// Stable, content-addressed intent kind identifier.
///
/// This is **not** a Rust `TypeId`. It is a domain-separated BLAKE3 hash of
/// the intent kind label, ensuring stability across compiler versions and
/// platforms.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct IntentKind(Hash);

impl IntentKind {
    /// Reconstructs a stable intent kind from its canonical hash.
    #[must_use]
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// Returns the canonical hash backing this stable intent-kind identifier.
    #[must_use]
    pub fn as_hash(&self) -> &Hash {
        &self.0
    }
}

/// Produces a stable, domain-separated intent kind identifier.
#[must_use]
pub fn make_intent_kind(label: &str) -> IntentKind {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"intent-kind:");
    hasher.update(label.as_bytes());
    IntentKind(hasher.finalize().into())
}

// =============================================================================
// IngressTarget
// =============================================================================

/// Named inbox address within a worldline.
///
/// Inbox addresses are human-readable string aliases (not content-addressed
/// hashes). They allow multiple logical entry points per worldline without
/// exposing internal head identities to application code.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct InboxAddress(pub String);

/// Routing target for an ingress envelope.
///
/// Application code targets worldlines or named inbox addresses.
/// Exact-head routing is for control/debug/admin paths only.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum IngressTarget {
    /// Route to the default writer head for the given worldline.
    DefaultWriter {
        /// Target worldline.
        worldline_id: WorldlineId,
    },
    /// Route to a named inbox address within a worldline.
    InboxAddress {
        /// Target worldline.
        worldline_id: WorldlineId,
        /// Named inbox within that worldline.
        inbox: InboxAddress,
    },
    /// Route to a specific head (control/debug only).
    ExactHead {
        /// The exact head key to target.
        key: WriterHeadKey,
    },
}

impl IngressTarget {
    /// Returns the worldline targeted by this ingress.
    #[must_use]
    pub fn worldline_id(&self) -> WorldlineId {
        match self {
            Self::DefaultWriter { worldline_id } | Self::InboxAddress { worldline_id, .. } => {
                *worldline_id
            }
            Self::ExactHead { key } => key.worldline_id,
        }
    }
}

// =============================================================================
// IngressPayload
// =============================================================================

/// Payload carried by an ingress envelope.
///
/// Early phases use only `LocalIntent`. Cross-worldline messages and imports
/// are added in Phases 10 and 11 respectively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngressPayload {
    /// A local intent from the application layer.
    LocalIntent {
        /// Stable kind identifier for this intent.
        intent_kind: IntentKind,
        /// Raw intent bytes (content-addressed).
        intent_bytes: Vec<u8>,
    },
    // Phase 10: CrossWorldlineMessage { ... }
    // Phase 11: ImportedPatch { ... }
    // Phase 9C: ConflictArtifact { ... }
}

/// Typed retained causal evidence cited by an ingress claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum IngressCausalParent {
    /// Scheduler-owned tick receipt cited by a later contract intent.
    TickReceipt {
        /// Exact causal coordinate of the retained target receipt.
        receipt_ref: CausalTickReceiptRef,
    },
    /// Exact receipt whose contract transition an admitted inverse derives from.
    ContractInverseTarget {
        /// Exact causal coordinate of the transition being inverted.
        receipt_ref: CausalTickReceiptRef,
    },
}

impl IngressCausalParent {
    /// Returns the cited causal tick-receipt coordinate.
    #[must_use]
    pub const fn receipt_ref(self) -> CausalTickReceiptRef {
        match self {
            Self::TickReceipt { receipt_ref } | Self::ContractInverseTarget { receipt_ref } => {
                receipt_ref
            }
        }
    }
}

// =============================================================================
// IngressOccurrence
// =============================================================================

/// Identity of one occurrence of an intent, as its issuer names it.
///
/// It separates *what* is intended, the applied digest, from *which
/// happening* it is, the occurrence key. Echo keeps both digests exactly as
/// it was given them and derives neither. It cannot tell one issuer's keys
/// from another's, so an issuer derives its keys with a collision-resistant
/// hash of its own identity and a local id it uses once.
///
/// There are two kinds of issuer:
///
/// - Continuum, whose `occurrenceKeyDigest = hash({ issuer, localId })` and
///   `appliedDigest` are SHA-256 digests. The issuer and the local id stay in
///   Continuum. See [`Self::from_occurred_digests`].
/// - A trusted host binding whose callers number their own operations, such
///   as one for the file-aperture contract. Its key is a digest of the
///   operation's identity, and its applied digest one of the whole request.
///
/// One binding law decides what a repeated key means: the same key with the
/// same applied digest is a retry, the same key with a different applied
/// digest is an occurrence conflict, and a different key is a separate
/// occurrence. See `docs/spec/canonical-inbox-sequencing.md`, Decisions 6
/// and 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IngressOccurrence {
    occurrence_key_digest: Hash,
    applied_digest: Hash,
}

impl IngressOccurrence {
    /// Binds an occurrence key to the applied intent it occurred as.
    ///
    /// For an occurrence Continuum issued, both values are the raw 32 bytes
    /// of its `sha256:` digests.
    #[must_use]
    pub const fn new(occurrence_key_digest: Hash, applied_digest: Hash) -> Self {
        Self {
            occurrence_key_digest,
            applied_digest,
        }
    }

    /// Accepts a Continuum `OccurredIntent`'s digests after checking that its
    /// `occurredDigest` binds exactly this occurrence key and applied digest.
    ///
    /// This checks only the relationship between the three digests. It does
    /// not authenticate the issuer, and it does not prove that the applied
    /// digest describes the intent bytes Echo is asked to admit; the
    /// admitting boundary owns both.
    ///
    /// # Errors
    ///
    /// Returns [`IngressOccurrenceError::OccurredDigestMismatch`] when the
    /// occurred digest is not Continuum's digest of the other two.
    pub fn from_occurred_digests(
        occurrence_key_digest: Hash,
        applied_digest: Hash,
        occurred_digest: Hash,
    ) -> Result<Self, IngressOccurrenceError> {
        let occurrence = Self::new(occurrence_key_digest, applied_digest);
        let expected = occurrence.occurred_digest();
        if expected != occurred_digest {
            return Err(IngressOccurrenceError::OccurredDigestMismatch {
                expected,
                found: occurred_digest,
            });
        }
        Ok(occurrence)
    }

    /// Returns the issuer's occurrence key digest.
    #[must_use]
    pub const fn occurrence_key_digest(&self) -> Hash {
        self.occurrence_key_digest
    }

    /// Returns the issuer's applied intent digest bound to this occurrence.
    #[must_use]
    pub const fn applied_digest(&self) -> Hash {
        self.applied_digest
    }

    /// Computes Continuum's `occurredDigest` for this binding.
    ///
    /// Continuum hashes the canonical JSON
    /// `{"appliedDigest":"sha256:<hex>","occurrenceKeyDigest":"sha256:<hex>"}`
    /// (keys sorted, no whitespace) with SHA-256.
    #[must_use]
    pub fn occurred_digest(&self) -> Hash {
        use sha2::{Digest as _, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(b"{\"appliedDigest\":\"sha256:");
        hasher.update(lower_hex(&self.applied_digest));
        hasher.update(b"\",\"occurrenceKeyDigest\":\"sha256:");
        hasher.update(lower_hex(&self.occurrence_key_digest));
        hasher.update(b"\"}");
        hasher.finalize().into()
    }
}

/// Error returned when Continuum occurrence material is not self-consistent.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum IngressOccurrenceError {
    /// The occurred digest does not bind the occurrence key and applied digest.
    #[error(
        "continuum occurred digest {found:?} does not bind the occurrence (expected {expected:?})"
    )]
    OccurredDigestMismatch {
        /// Digest Continuum's law gives for the occurrence key and applied digest.
        expected: Hash,
        /// Digest that was presented.
        found: Hash,
    },
}

fn lower_hex(bytes: &Hash) -> [u8; 64] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 64];
    for (index, byte) in bytes.iter().enumerate() {
        out[index * 2] = DIGITS[usize::from(byte >> 4)];
        out[index * 2 + 1] = DIGITS[usize::from(byte & 0x0f)];
    }
    out
}

// =============================================================================
// IngressIdentityVersion
// =============================================================================

/// Which identity recipe an envelope's ingress id uses.
///
/// The original recipes hash a parentless intent as `"ingress:" || kind ||
/// bytes` and a causal intent as `"ingress:causal:v2\0" || kind || ...`. The
/// second begins with the first and the kind is any 32 bytes, so a plain intent
/// can alias a causal intent's hash input exactly (#885). New causal intents
/// therefore use a separated recipe whose domain cannot alias plain input.
///
/// The version is retained with the envelope so stored requests keep their
/// exact identity. It only matters for causal intents: an envelope without
/// causal parents uses the unchanged plain recipe and is always `Original`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IngressIdentityVersion {
    /// The recipes in use before #885, kept for retained requests. Retention
    /// formats `EINGR001`, `EINGR002` and `EINGR003` decode to this version.
    Original,
    /// The separated causal recipe, `"echo.ingress.causal.v3\0" || ...`,
    /// used by every newly constructed causal intent and retained as
    /// `EINGR004`.
    SeparatedCausal,
}

// =============================================================================
// IngressEnvelope
// =============================================================================

/// Content-addressed, deterministic ingress envelope.
///
/// All inbound work flows through this envelope model:
/// - content-addressed by `ingress_id` for idempotence,
/// - deterministically routed via `target`,
/// - causally linked via `causal_parents`,
/// - optionally bound to one occurrence via `occurrence`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngressEnvelope {
    /// Content address of this envelope (BLAKE3 of payload, causal parents
    /// and, when present, the occurrence key).
    ingress_id: Hash,
    /// Routing target.
    target: IngressTarget,
    /// Causal parent references (empty for local intents in early phases).
    causal_parents: Vec<IngressCausalParent>,
    /// The payload.
    payload: IngressPayload,
    /// Occurrence this envelope admits, if its issuer named one.
    occurrence: Option<IngressOccurrence>,
    /// Identity recipe of `ingress_id`; `Original` when there are no parents.
    identity_version: IngressIdentityVersion,
}

impl IngressEnvelope {
    /// Creates a new local intent envelope with auto-computed ingress_id.
    #[must_use]
    pub fn local_intent(
        target: IngressTarget,
        intent_kind: IntentKind,
        intent_bytes: Vec<u8>,
    ) -> Self {
        Self::local_intent_with_causal_parents(target, intent_kind, intent_bytes, Vec::new())
    }

    /// Creates a local intent that explicitly cites retained causal evidence.
    ///
    /// Parent references are canonicalized as a set. The trusted contract-inverse
    /// admission path uses the typed inverse-target role; ordinary runtime
    /// submission rejects that reserved role.
    #[must_use]
    pub fn local_intent_with_causal_parents(
        target: IngressTarget,
        intent_kind: IntentKind,
        intent_bytes: Vec<u8>,
        causal_parents: Vec<IngressCausalParent>,
    ) -> Self {
        Self::build(
            target,
            intent_kind,
            intent_bytes,
            causal_parents,
            None,
            IngressIdentityVersion::SeparatedCausal,
        )
    }

    /// Creates an intent that admits one occurrence.
    ///
    /// The ingress id hashes the occurrence key together with the content
    /// identity a local intent of the same kind, bytes and causal parents would
    /// have. Two distinct occurrences of identical content therefore become
    /// two distinct submissions, and redelivering one occurrence is an
    /// idempotent retry. Envelopes without an occurrence keep their existing
    /// identity.
    #[must_use]
    pub fn occurred_intent(
        target: IngressTarget,
        intent_kind: IntentKind,
        intent_bytes: Vec<u8>,
        causal_parents: Vec<IngressCausalParent>,
        occurrence: IngressOccurrence,
    ) -> Self {
        Self::build(
            target,
            intent_kind,
            intent_bytes,
            causal_parents,
            Some(occurrence),
            IngressIdentityVersion::SeparatedCausal,
        )
    }

    fn build(
        target: IngressTarget,
        intent_kind: IntentKind,
        intent_bytes: Vec<u8>,
        mut causal_parents: Vec<IngressCausalParent>,
        occurrence: Option<IngressOccurrence>,
        identity_version: IngressIdentityVersion,
    ) -> Self {
        causal_parents.sort_unstable();
        causal_parents.dedup();
        let identity_version = if causal_parents.is_empty() {
            IngressIdentityVersion::Original
        } else {
            identity_version
        };
        let ingress_id = compute_ingress_id(
            &intent_kind,
            &intent_bytes,
            &causal_parents,
            occurrence,
            identity_version,
        );
        Self {
            ingress_id,
            target,
            causal_parents,
            payload: IngressPayload::LocalIntent {
                intent_kind,
                intent_bytes,
            },
            occurrence,
            identity_version,
        }
    }

    /// Returns the identity recipe of this envelope's ingress id.
    #[must_use]
    pub fn identity_version(&self) -> IngressIdentityVersion {
        self.identity_version
    }

    /// Returns this request as identified by the original recipe, when it is
    /// a causal request identified by the separated recipe.
    ///
    /// Echo uses it to recognise a resend of a request accepted before #885;
    /// a match must still compare the retained request, because the original
    /// recipe can be aliased.
    #[must_use]
    pub(crate) fn original_identity_form(&self) -> Option<Self> {
        if self.identity_version != IngressIdentityVersion::SeparatedCausal {
            return None;
        }
        let IngressPayload::LocalIntent {
            intent_kind,
            intent_bytes,
        } = &self.payload;
        Some(Self::build(
            self.target.clone(),
            *intent_kind,
            intent_bytes.clone(),
            self.causal_parents.clone(),
            self.occurrence,
            IngressIdentityVersion::Original,
        ))
    }

    /// Whether two envelopes state the same request: kind, bytes, causal
    /// parents, occurrence (both digests) and identity version. The routing
    /// target is compared by the caller after resolution.
    #[must_use]
    pub(crate) fn same_request_as(&self, other: &Self) -> bool {
        self.payload == other.payload
            && self.causal_parents == other.causal_parents
            && self.occurrence == other.occurrence
            && self.identity_version == other.identity_version
    }

    /// Returns the canonical content address of this envelope.
    #[must_use]
    pub fn ingress_id(&self) -> Hash {
        self.ingress_id
    }

    /// Returns the occurrence this envelope admits, if any.
    #[must_use]
    pub fn occurrence(&self) -> Option<IngressOccurrence> {
        self.occurrence
    }

    /// Returns the content identity of this envelope without its occurrence.
    ///
    /// For an envelope without an occurrence this equals [`Self::ingress_id`].
    #[must_use]
    pub fn content_ingress_id(&self) -> Hash {
        match &self.payload {
            IngressPayload::LocalIntent {
                intent_kind,
                intent_bytes,
            } => compute_ingress_id(
                intent_kind,
                intent_bytes,
                &self.causal_parents,
                None,
                self.identity_version,
            ),
        }
    }

    /// Returns the routing target for this envelope.
    #[must_use]
    pub fn target(&self) -> &IngressTarget {
        &self.target
    }

    /// Returns the payload carried by this envelope.
    #[must_use]
    pub fn payload(&self) -> &IngressPayload {
        &self.payload
    }

    /// Returns the causal parents for this envelope.
    #[must_use]
    pub fn causal_parents(&self) -> &[IngressCausalParent] {
        &self.causal_parents
    }

    /// Returns the canonical receipt set cited by every typed causal relation.
    #[must_use]
    pub(crate) fn canonical_causal_parent_receipt_refs(&self) -> Vec<CausalTickReceiptRef> {
        let mut receipt_refs = self
            .causal_parents
            .iter()
            .copied()
            .map(IngressCausalParent::receipt_ref)
            .collect::<Vec<_>>();
        receipt_refs.sort_unstable();
        receipt_refs.dedup();
        receipt_refs
    }

    /// Encodes this envelope as bounded, versioned retained material.
    ///
    /// These bytes preserve the canonical claim needed for restart replay. The
    /// ingress id remains the semantic content address; this retention codec is
    /// a storage format and does not replace that identity law.
    ///
    /// An envelope without an occurrence is written as `EINGR002`,
    /// byte for byte as before. An envelope with one is written as `EINGR003`:
    /// the `EINGR002` layout followed by the occurrence key digest and the
    /// applied digest.
    #[must_use]
    pub fn to_retained_bytes(&self) -> Vec<u8> {
        let separated = self.identity_version == IngressIdentityVersion::SeparatedCausal;
        let mut out = Vec::new();
        out.extend_from_slice(if separated {
            RETAINED_INGRESS_ENVELOPE_MAGIC_V4
        } else if self.occurrence.is_some() {
            RETAINED_INGRESS_ENVELOPE_MAGIC_V3
        } else {
            RETAINED_INGRESS_ENVELOPE_MAGIC_V2
        });
        match &self.target {
            IngressTarget::DefaultWriter { worldline_id } => {
                out.push(1);
                out.extend_from_slice(worldline_id.as_bytes());
            }
            IngressTarget::InboxAddress {
                worldline_id,
                inbox,
            } => {
                out.push(2);
                out.extend_from_slice(worldline_id.as_bytes());
                push_len(&mut out, inbox.0.len());
                out.extend_from_slice(inbox.0.as_bytes());
            }
            IngressTarget::ExactHead { key } => {
                out.push(3);
                out.extend_from_slice(key.worldline_id.as_bytes());
                out.extend_from_slice(key.head_id.as_bytes());
            }
        }
        push_len(&mut out, self.causal_parents.len());
        for parent in &self.causal_parents {
            match parent {
                IngressCausalParent::TickReceipt { receipt_ref } => {
                    out.push(1);
                    out.extend_from_slice(&receipt_ref.to_canonical_bytes());
                }
                IngressCausalParent::ContractInverseTarget { receipt_ref } => {
                    out.push(2);
                    out.extend_from_slice(&receipt_ref.to_canonical_bytes());
                }
            }
        }
        match &self.payload {
            IngressPayload::LocalIntent {
                intent_kind,
                intent_bytes,
            } => {
                out.push(1);
                out.extend_from_slice(intent_kind.as_hash());
                push_len(&mut out, intent_bytes.len());
                out.extend_from_slice(intent_bytes);
            }
        }
        if separated {
            out.push(u8::from(self.occurrence.is_some()));
        }
        if let Some(occurrence) = &self.occurrence {
            out.extend_from_slice(&occurrence.occurrence_key_digest);
            out.extend_from_slice(&occurrence.applied_digest);
        }
        out
    }

    /// Decodes retained ingress material without admitting or executing it.
    ///
    /// # Errors
    ///
    /// Returns a typed decode error for truncated, malformed, unsupported, or
    /// non-canonical retained material.
    pub fn from_retained_bytes(bytes: &[u8]) -> Result<Self, IngressEnvelopeDecodeError> {
        let magic = bytes
            .get(..RETAINED_INGRESS_ENVELOPE_MAGIC_V2.len())
            .ok_or(IngressEnvelopeDecodeError::UnexpectedEof)?;
        if magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V4 {
            return Self::from_retained_bytes_v2_or_v3(bytes, RETAINED_INGRESS_ENVELOPE_MAGIC_V4);
        }
        if magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V3 {
            return Self::from_retained_bytes_v2_or_v3(bytes, RETAINED_INGRESS_ENVELOPE_MAGIC_V3);
        }
        if magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V2 {
            return Self::from_retained_bytes_v2_or_v3(bytes, RETAINED_INGRESS_ENVELOPE_MAGIC_V2);
        }
        if magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V1 {
            return Self::from_retained_bytes_v1(bytes);
        }
        Err(IngressEnvelopeDecodeError::InvalidMagic)
    }

    /// Decodes `EINGR002`; `EINGR003`, which appends an occurrence;
    /// or `EINGR004`, a separated-causal request with an occurrence flag.
    fn from_retained_bytes_v2_or_v3(
        bytes: &[u8],
        magic: &[u8; 8],
    ) -> Result<Self, IngressEnvelopeDecodeError> {
        let mut cursor = RetainedIngressCursor::new(bytes);
        if cursor.read_exact(magic.len())? != magic {
            return Err(IngressEnvelopeDecodeError::InvalidMagic);
        }
        let target = match cursor.read_u8()? {
            1 => IngressTarget::DefaultWriter {
                worldline_id: WorldlineId::from_bytes(cursor.read_hash()?),
            },
            2 => {
                let worldline_id = WorldlineId::from_bytes(cursor.read_hash()?);
                let inbox_len = cursor.read_len()?;
                let inbox = String::from_utf8(cursor.read_exact(inbox_len)?.to_vec())
                    .map_err(|_| IngressEnvelopeDecodeError::InvalidInboxUtf8)?;
                IngressTarget::InboxAddress {
                    worldline_id,
                    inbox: InboxAddress(inbox),
                }
            }
            3 => IngressTarget::ExactHead {
                key: WriterHeadKey {
                    worldline_id: WorldlineId::from_bytes(cursor.read_hash()?),
                    head_id: crate::head::HeadId::from_bytes(cursor.read_hash()?),
                },
            },
            tag => return Err(IngressEnvelopeDecodeError::UnknownTargetTag(tag)),
        };
        let parent_count = cursor.read_len()?;
        if parent_count > cursor.remaining_len() / (1 + CAUSAL_TICK_RECEIPT_REF_LEN) {
            return Err(IngressEnvelopeDecodeError::UnexpectedEof);
        }
        let mut causal_parents = Vec::with_capacity(parent_count);
        for _ in 0..parent_count {
            let parent = match cursor.read_u8()? {
                1 => IngressCausalParent::TickReceipt {
                    receipt_ref: CausalTickReceiptRef::from_canonical_bytes(
                        cursor
                            .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                            .try_into()
                            .map_err(|_| IngressEnvelopeDecodeError::UnexpectedEof)?,
                    ),
                },
                2 => IngressCausalParent::ContractInverseTarget {
                    receipt_ref: CausalTickReceiptRef::from_canonical_bytes(
                        cursor
                            .read_exact(CAUSAL_TICK_RECEIPT_REF_LEN)?
                            .try_into()
                            .map_err(|_| IngressEnvelopeDecodeError::UnexpectedEof)?,
                    ),
                },
                tag => return Err(IngressEnvelopeDecodeError::UnknownCausalParentTag(tag)),
            };
            causal_parents.push(parent);
        }
        let envelope = match cursor.read_u8()? {
            1 => {
                let intent_kind = IntentKind::from_hash(cursor.read_hash()?);
                let intent_len = cursor.read_len()?;
                let intent_bytes = cursor.read_exact(intent_len)?.to_vec();
                let (has_occurrence, identity_version) =
                    if magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V4 {
                        let has_occurrence = match cursor.read_u8()? {
                            0 => false,
                            1 => true,
                            _ => return Err(IngressEnvelopeDecodeError::NonCanonical),
                        };
                        (has_occurrence, IngressIdentityVersion::SeparatedCausal)
                    } else {
                        (
                            magic == RETAINED_INGRESS_ENVELOPE_MAGIC_V3,
                            IngressIdentityVersion::Original,
                        )
                    };
                let occurrence = if has_occurrence {
                    Some(IngressOccurrence::new(
                        cursor.read_hash()?,
                        cursor.read_hash()?,
                    ))
                } else {
                    None
                };
                Self::build(
                    target,
                    intent_kind,
                    intent_bytes,
                    causal_parents,
                    occurrence,
                    identity_version,
                )
            }
            tag => return Err(IngressEnvelopeDecodeError::UnknownPayloadTag(tag)),
        };
        cursor.finish()?;
        if envelope.to_retained_bytes() != bytes {
            return Err(IngressEnvelopeDecodeError::NonCanonical);
        }
        Ok(envelope)
    }

    fn from_retained_bytes_v1(bytes: &[u8]) -> Result<Self, IngressEnvelopeDecodeError> {
        let mut cursor = RetainedIngressCursor::new(bytes);
        if cursor.read_exact(RETAINED_INGRESS_ENVELOPE_MAGIC_V1.len())?
            != RETAINED_INGRESS_ENVELOPE_MAGIC_V1
        {
            return Err(IngressEnvelopeDecodeError::InvalidMagic);
        }
        let target = match cursor.read_u8()? {
            1 => IngressTarget::DefaultWriter {
                worldline_id: WorldlineId::from_bytes(cursor.read_hash()?),
            },
            2 => {
                let worldline_id = WorldlineId::from_bytes(cursor.read_hash()?);
                let inbox_len = cursor.read_len()?;
                let inbox = String::from_utf8(cursor.read_exact(inbox_len)?.to_vec())
                    .map_err(|_| IngressEnvelopeDecodeError::InvalidInboxUtf8)?;
                IngressTarget::InboxAddress {
                    worldline_id,
                    inbox: InboxAddress(inbox),
                }
            }
            3 => IngressTarget::ExactHead {
                key: WriterHeadKey {
                    worldline_id: WorldlineId::from_bytes(cursor.read_hash()?),
                    head_id: crate::head::HeadId::from_bytes(cursor.read_hash()?),
                },
            },
            tag => return Err(IngressEnvelopeDecodeError::UnknownTargetTag(tag)),
        };
        let parent_count = cursor.read_len()?;
        if parent_count > cursor.remaining_len() / (1 + core::mem::size_of::<Hash>()) {
            return Err(IngressEnvelopeDecodeError::UnexpectedEof);
        }
        let mut legacy_parent_digests = Vec::with_capacity(parent_count);
        for _ in 0..parent_count {
            match cursor.read_u8()? {
                1 => legacy_parent_digests.push(cursor.read_hash()?),
                tag => return Err(IngressEnvelopeDecodeError::UnknownCausalParentTag(tag)),
            }
        }
        let (intent_kind, intent_bytes) = match cursor.read_u8()? {
            1 => {
                let intent_kind = IntentKind::from_hash(cursor.read_hash()?);
                let intent_len = cursor.read_len()?;
                let intent_bytes = cursor.read_exact(intent_len)?.to_vec();
                (intent_kind, intent_bytes)
            }
            tag => return Err(IngressEnvelopeDecodeError::UnknownPayloadTag(tag)),
        };
        cursor.finish()?;
        if let Some(receipt_digest) = legacy_parent_digests.first().copied() {
            let mut canonical_parents = legacy_parent_digests.clone();
            canonical_parents.sort_unstable();
            canonical_parents.dedup();
            if canonical_parents != legacy_parent_digests {
                return Err(IngressEnvelopeDecodeError::NonCanonical);
            }
            return Err(
                IngressEnvelopeDecodeError::AmbiguousLegacyTickReceiptParent { receipt_digest },
            );
        }
        let envelope = Self::local_intent(target, intent_kind, intent_bytes);
        let mut canonical = envelope.to_retained_bytes();
        canonical[..RETAINED_INGRESS_ENVELOPE_MAGIC_V1.len()]
            .copy_from_slice(RETAINED_INGRESS_ENVELOPE_MAGIC_V1);
        if canonical != bytes {
            return Err(IngressEnvelopeDecodeError::NonCanonical);
        }
        Ok(envelope)
    }

    fn expected_ingress_id(&self) -> Hash {
        match &self.payload {
            IngressPayload::LocalIntent {
                intent_kind,
                intent_bytes,
            } => compute_ingress_id(
                intent_kind,
                intent_bytes,
                &self.causal_parents,
                self.occurrence,
                self.identity_version,
            ),
        }
    }

    fn assert_canonical_ingress_id(&self) {
        assert_eq!(
            self.ingress_id,
            self.expected_ingress_id(),
            "ingress_id does not match payload — envelope was constructed incorrectly"
        );
    }
}

/// Error returned while decoding retained ingress envelope material.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum IngressEnvelopeDecodeError {
    /// Retained bytes ended before the declared value was complete.
    #[error("retained ingress envelope ended unexpectedly")]
    UnexpectedEof,
    /// Retained bytes did not carry a supported envelope magic.
    #[error("retained ingress envelope has invalid magic")]
    InvalidMagic,
    /// Retained target tag is unknown.
    #[error("retained ingress envelope has unknown target tag {0}")]
    UnknownTargetTag(u8),
    /// Retained causal parent tag is unknown.
    #[error("retained ingress envelope has unknown causal parent tag {0}")]
    UnknownCausalParentTag(u8),
    /// A v1 parent names receipt content but not one admitted receipt event.
    #[error("legacy retained ingress cites ambiguous tick receipt digest {receipt_digest:?}")]
    AmbiguousLegacyTickReceiptParent {
        /// Bare receipt-content digest that cannot identify one causal event.
        receipt_digest: Hash,
    },
    /// Retained payload tag is unknown.
    #[error("retained ingress envelope has unknown payload tag {0}")]
    UnknownPayloadTag(u8),
    /// Named inbox material was not valid UTF-8.
    #[error("retained ingress envelope inbox is not valid UTF-8")]
    InvalidInboxUtf8,
    /// Retained bytes decoded but did not use the canonical versioned encoding.
    #[error("retained ingress envelope is not canonically encoded")]
    NonCanonical,
    /// Retained bytes contained trailing material outside the envelope.
    #[error("retained ingress envelope has trailing bytes")]
    TrailingBytes,
}

fn push_len(out: &mut Vec<u8>, len: usize) {
    out.extend_from_slice(&(len as u64).to_le_bytes());
}

struct RetainedIngressCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> RetainedIngressCursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining_len(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], IngressEnvelopeDecodeError> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or(IngressEnvelopeDecodeError::UnexpectedEof)?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(IngressEnvelopeDecodeError::UnexpectedEof)?;
        self.offset = end;
        Ok(value)
    }

    fn read_u8(&mut self) -> Result<u8, IngressEnvelopeDecodeError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_hash(&mut self) -> Result<Hash, IngressEnvelopeDecodeError> {
        self.read_exact(core::mem::size_of::<Hash>())?
            .try_into()
            .map_err(|_| IngressEnvelopeDecodeError::UnexpectedEof)
    }

    fn read_len(&mut self) -> Result<usize, IngressEnvelopeDecodeError> {
        let raw = u64::from_le_bytes(
            self.read_exact(core::mem::size_of::<u64>())?
                .try_into()
                .map_err(|_| IngressEnvelopeDecodeError::UnexpectedEof)?,
        );
        usize::try_from(raw).map_err(|_| IngressEnvelopeDecodeError::UnexpectedEof)
    }

    fn finish(self) -> Result<(), IngressEnvelopeDecodeError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(IngressEnvelopeDecodeError::TrailingBytes)
        }
    }
}

/// Computes the content address of a local intent.
///
/// Every recipe's hash input begins with a domain no other recipe's input can
/// begin with, and every later field has a fixed length or a length prefix:
///
/// - plain intent: `"ingress:" || kind || bytes` (unchanged since the first
///   release);
/// - causal intent, [`IngressIdentityVersion::SeparatedCausal`]:
///   `"echo.ingress.causal.v3\0" || kind || len || bytes || count ||
///   (tag || receipt_ref)*`, with one-byte role tags and fixed-length refs;
/// - causal intent, [`IngressIdentityVersion::Original`] (retained requests
///   only): `"ingress:causal:v2\0" || ...`, which a plain intent can alias;
/// - occurrence: `"echo.ingress.continuum-occurrence.v1\0" ||
///   occurrence_key || content_id`, where `content_id` is the request's own
///   id under the same identity version.
///
/// The `echo.` domains differ from `"ingress:"` (and from the engine's
/// `"intent:"`) at the first byte, and from each other at byte 14.
fn compute_ingress_id(
    kind: &IntentKind,
    bytes: &[u8],
    causal_parents: &[IngressCausalParent],
    occurrence: Option<IngressOccurrence>,
    identity_version: IngressIdentityVersion,
) -> Hash {
    if let Some(occurrence) = occurrence {
        let content_id = compute_ingress_id(kind, bytes, causal_parents, None, identity_version);
        let mut hasher = blake3::Hasher::new();
        hasher.update(OCCURRENCE_INGRESS_DOMAIN);
        hasher.update(&occurrence.occurrence_key_digest);
        hasher.update(&content_id);
        return hasher.finalize().into();
    }
    let mut hasher = blake3::Hasher::new();
    if !causal_parents.is_empty() {
        match identity_version {
            IngressIdentityVersion::SeparatedCausal => {
                hasher.update(SEPARATED_CAUSAL_INGRESS_DOMAIN);
                hasher.update(kind.as_hash());
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
                hasher.update(&(causal_parents.len() as u64).to_le_bytes());
                for parent in causal_parents {
                    let (tag, receipt_ref) = match parent {
                        IngressCausalParent::TickReceipt { receipt_ref } => (1u8, receipt_ref),
                        IngressCausalParent::ContractInverseTarget { receipt_ref } => {
                            (2u8, receipt_ref)
                        }
                    };
                    hasher.update(&[tag]);
                    hasher.update(&receipt_ref.to_canonical_bytes());
                }
            }
            IngressIdentityVersion::Original => {
                hasher.update(b"ingress:causal:v2\0");
                hasher.update(kind.as_hash());
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
                hasher.update(&(causal_parents.len() as u64).to_le_bytes());
                for parent in causal_parents {
                    match parent {
                        IngressCausalParent::TickReceipt { receipt_ref } => {
                            hasher.update(b"tick-receipt\0");
                            hasher.update(&receipt_ref.to_canonical_bytes());
                        }
                        IngressCausalParent::ContractInverseTarget { receipt_ref } => {
                            hasher.update(b"contract-inverse-target\0");
                            hasher.update(&receipt_ref.to_canonical_bytes());
                        }
                    }
                }
            }
        }
        return hasher.finalize().into();
    }
    hasher.update(b"ingress:");
    hasher.update(kind.as_hash());
    hasher.update(bytes);
    hasher.finalize().into()
}

// =============================================================================
// InboxPolicy
// =============================================================================

/// Policy controlling which envelopes a head's inbox will accept.
#[derive(Clone, Debug, Default)]
pub enum InboxPolicy {
    /// Accept all envelopes.
    #[default]
    AcceptAll,
    /// Accept only envelopes whose intent kind is in the filter set.
    KindFilter(BTreeSet<IntentKind>),
    /// Accept up to `max_per_tick` envelopes per SuperTick.
    ///
    /// An executable-operation Action that is void stays pending and does not
    /// count: the next one is evaluated in its place, up to
    /// `ACTION_BATCH_CANDIDATE_LIMIT_V1` evaluations.
    Budgeted {
        /// Maximum envelopes to admit per SuperTick.
        max_per_tick: u32,
    },
}

/// Outcome of attempting to ingest an envelope into a head inbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxIngestResult {
    /// The envelope was accepted and stored as pending.
    Accepted,
    /// The envelope was already pending (idempotent retry).
    Duplicate,
    /// The envelope was rejected by the current inbox policy.
    Rejected,
}

// =============================================================================
// HeadInbox
// =============================================================================

/// Per-head inbox with deterministic admission and idempotent deduplication.
///
/// Pending envelopes are stored in a `BTreeMap` keyed by `ingress_id`
/// (content address), which provides:
/// - deterministic iteration order,
/// - automatic deduplication (re-ingesting the same envelope is a no-op).
#[derive(Clone, Debug)]
pub struct HeadInbox {
    head_key: WriterHeadKey,
    pending: BTreeMap<Hash, IngressEnvelope>,
    policy: InboxPolicy,
    #[cfg(all(test, feature = "trusted_runtime"))]
    partitioned_filtered_removals_for_test: usize,
}

impl Default for HeadInbox {
    fn default() -> Self {
        Self {
            head_key: WriterHeadKey {
                worldline_id: WorldlineId::from_bytes([0u8; 32]),
                head_id: crate::head::HeadId::MIN,
            },
            pending: BTreeMap::new(),
            policy: InboxPolicy::AcceptAll,
            #[cfg(all(test, feature = "trusted_runtime"))]
            partitioned_filtered_removals_for_test: 0,
        }
    }
}

impl HeadInbox {
    /// Creates a new inbox with the given policy.
    #[must_use]
    pub fn new(head_key: WriterHeadKey, policy: InboxPolicy) -> Self {
        Self {
            head_key,
            pending: BTreeMap::new(),
            policy,
            #[cfg(all(test, feature = "trusted_runtime"))]
            partitioned_filtered_removals_for_test: 0,
        }
    }

    /// Returns the writer head that owns this inbox.
    #[must_use]
    pub fn head_key(&self) -> &WriterHeadKey {
        &self.head_key
    }

    /// Ingests an envelope if it passes the inbox policy.
    ///
    /// Returns the ingest outcome for this envelope. Envelopes that do not
    /// match a [`InboxPolicy::KindFilter`] are rejected at ingest time
    /// (never stored).
    pub fn ingest(&mut self, envelope: IngressEnvelope) -> InboxIngestResult {
        use std::collections::btree_map::Entry;

        // Invariant: content-addressed envelopes must remain canonical even in
        // release builds. Invalid ids indicate a programming error upstream.
        envelope.assert_canonical_ingress_id();
        let ingress_id = envelope.ingress_id();

        // Early rejection: check policy before storing.
        if !self.policy_accepts(&envelope) {
            return InboxIngestResult::Rejected;
        }

        match self.pending.entry(ingress_id) {
            Entry::Vacant(v) => {
                v.insert(envelope);
                InboxIngestResult::Accepted
            }
            Entry::Occupied(_) => InboxIngestResult::Duplicate,
        }
    }

    /// Returns `true` when this inbox policy would accept the envelope.
    ///
    /// This performs the policy check without storing the envelope. It is used
    /// by witnessed submission intake so Echo can record accepted ingress
    /// history without entering runtime scheduling.
    #[must_use]
    pub fn would_accept(&self, envelope: &IngressEnvelope) -> bool {
        envelope.assert_canonical_ingress_id();
        self.policy_accepts(envelope)
    }

    /// Returns `true` if the policy would accept this envelope.
    fn policy_accepts(&self, envelope: &IngressEnvelope) -> bool {
        match &self.policy {
            InboxPolicy::AcceptAll | InboxPolicy::Budgeted { .. } => true,
            InboxPolicy::KindFilter(allowed) => match &envelope.payload {
                IngressPayload::LocalIntent { intent_kind, .. } => allowed.contains(intent_kind),
            },
        }
    }

    /// Admits pending envelopes according to the inbox policy.
    ///
    /// Returns the admitted envelopes in deterministic (`ingress_id`) order
    /// and removes them from the pending set.
    pub fn admit(&mut self) -> Vec<IngressEnvelope> {
        match &self.policy {
            InboxPolicy::AcceptAll | InboxPolicy::KindFilter(_) => {
                // Drain all pending envelopes (already policy-compliant via
                // ingest-time filtering for KindFilter).
                std::mem::take(&mut self.pending).into_values().collect()
            }
            InboxPolicy::Budgeted { max_per_tick } => {
                let limit = *max_per_tick as usize;
                let reserve = limit.min(self.pending.len());
                let mut admitted = Vec::with_capacity(reserve);
                let mut to_remove = Vec::with_capacity(reserve);
                for (id, env) in &self.pending {
                    if admitted.len() >= limit {
                        break;
                    }
                    admitted.push(env.clone());
                    to_remove.push(*id);
                }
                for id in to_remove {
                    self.pending.remove(&id);
                }
                admitted
            }
        }
    }

    /// Whether pending work exists in the `partition_kind` partition and
    /// outside it.
    #[cfg(feature = "trusted_runtime")]
    fn pending_partitions(&self, partition_kind: IntentKind) -> (bool, bool) {
        let mut has_partition = false;
        let mut has_other = false;
        for envelope in self.pending.values() {
            let in_partition = matches!(
                envelope.payload(),
                IngressPayload::LocalIntent { intent_kind, .. }
                    if *intent_kind == partition_kind
            );
            has_partition |= in_partition;
            has_other |= !in_partition;
            if has_partition && has_other {
                break;
            }
        }
        (has_partition, has_other)
    }

    /// Whether both partitions hold pending work, so a pass admits one and
    /// defers the other to a later pass ([`Self::admit_partitioned`]).
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn defers_a_partition(&self, partition_kind: IntentKind) -> bool {
        self.pending_partitions(partition_kind) == (true, true)
    }

    /// Admits one deterministic execution category without mixing it with
    /// other pending categories.
    ///
    /// When both categories are pending, `parent_global_tick` parity chooses
    /// whether this batch contains the supplied `partition_kind` or everything
    /// else. That coordinate advances once on each scheduler pass that records a
    /// commit or an attempt, so every participating head alternates categories
    /// over those passes even when several heads advance one shared worldline.
    /// Recovery does not depend on process-local state, since the log holds
    /// every value of the coordinate. In a pass that would record nothing,
    /// [`Self::admit_outside_partition`] serves the others. When only one
    /// category is pending, it proceeds immediately. Existing per-Tick limits still bound the
    /// selected category, and [`Self::admit_partition_after`] replaces its
    /// void members.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn admit_partitioned(
        &mut self,
        partition_kind: IntentKind,
        partition_limit: usize,
        parent_global_tick: crate::GlobalTick,
    ) -> Vec<IngressEnvelope> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let (has_partition, has_other) = self.pending_partitions(partition_kind);
        let selected_partition = match (has_partition, has_other) {
            (true, true) => parent_global_tick.as_u64().is_multiple_of(2),
            (true, false) => true,
            (false, true) => false,
            (false, false) => return Vec::new(),
        };
        let limit = if selected_partition {
            self.policy_limit().min(partition_limit)
        } else {
            self.policy_limit()
        };
        if !(has_partition && has_other) && limit >= self.pending.len() {
            return std::mem::take(&mut self.pending).into_values().collect();
        }
        self.admit_category(partition_kind, selected_partition, limit)
    }

    /// Admits the work outside `partition_kind`, whatever the parity says.
    ///
    /// A head takes this turn when its turns of the partition settled nothing and
    /// the whole pass has recorded nothing, so that work which stays pending
    /// cannot keep the other category waiting.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn admit_outside_partition(
        &mut self,
        partition_kind: IntentKind,
    ) -> Vec<IngressEnvelope> {
        self.admit_category(partition_kind, false, self.policy_limit())
    }

    /// Admits at most `limit` envelopes of `partition_kind`, and no more than
    /// the policy does, whose ids come after `after`. They take the place of
    /// envelopes that were evaluated in this pass and are void: those stay
    /// pending with smaller ids and do not count towards the budget.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn admit_partition_after(
        &mut self,
        partition_kind: IntentKind,
        after: &Hash,
        limit: usize,
    ) -> Vec<IngressEnvelope> {
        let behind = (Bound::Excluded(*after), Bound::Unbounded);
        let selected_ids = self
            .pending
            .range(behind)
            .filter(|(_, envelope)| {
                matches!(
                    envelope.payload(),
                    IngressPayload::LocalIntent { intent_kind, .. }
                        if *intent_kind == partition_kind
                )
            })
            .map(|(ingress_id, _)| *ingress_id)
            .take(limit.min(self.policy_limit()))
            .collect::<Vec<_>>();
        selected_ids
            .into_iter()
            .filter_map(|ingress_id| self.pending.remove(&ingress_id))
            .collect()
    }

    #[cfg(feature = "trusted_runtime")]
    fn policy_limit(&self) -> usize {
        match self.policy {
            InboxPolicy::Budgeted { max_per_tick } => max_per_tick as usize,
            InboxPolicy::AcceptAll | InboxPolicy::KindFilter(_) => usize::MAX,
        }
    }

    /// Removes at most `limit` envelopes, by id, that are in the partition or
    /// outside it.
    #[cfg(feature = "trusted_runtime")]
    fn admit_category(
        &mut self,
        partition_kind: IntentKind,
        in_selected_partition: bool,
        limit: usize,
    ) -> Vec<IngressEnvelope> {
        if limit == 0 {
            return Vec::new();
        }
        let mut selected_ids = Vec::new();
        for (ingress_id, envelope) in &self.pending {
            let in_partition = matches!(
                envelope.payload(),
                IngressPayload::LocalIntent { intent_kind, .. }
                    if *intent_kind == partition_kind
            );
            if in_partition == in_selected_partition {
                selected_ids.push(*ingress_id);
                if selected_ids.len() == limit {
                    break;
                }
            }
        }
        selected_ids
            .into_iter()
            .filter_map(|ingress_id| {
                #[cfg(all(test, feature = "trusted_runtime"))]
                {
                    self.partitioned_filtered_removals_for_test += 1;
                }
                self.pending.remove(&ingress_id)
            })
            .collect()
    }

    /// The ingress ids of the pending envelopes.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn pending_ingress_ids(&self) -> impl Iterator<Item = &Hash> {
        self.pending.keys()
    }

    /// Removes the pending envelope `ingress_id`, if present.
    #[cfg(feature = "trusted_runtime")]
    pub(crate) fn remove_pending(&mut self, ingress_id: &Hash) -> Option<IngressEnvelope> {
        self.pending.remove(ingress_id)
    }

    /// Returns `true` if calling [`HeadInbox::admit`] would yield at least one envelope.
    #[must_use]
    pub fn can_admit(&self) -> bool {
        match &self.policy {
            InboxPolicy::AcceptAll | InboxPolicy::KindFilter(_) => !self.pending.is_empty(),
            InboxPolicy::Budgeted { max_per_tick } => *max_per_tick > 0 && !self.pending.is_empty(),
        }
    }

    /// Returns the number of pending envelopes.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Returns `true` if there are no pending envelopes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Returns a reference to the current policy.
    #[must_use]
    pub fn policy(&self) -> &InboxPolicy {
        &self.policy
    }

    /// Sets a new inbox policy.
    ///
    /// Pending envelopes that no longer pass the new policy are evicted
    /// immediately. This prevents envelopes accepted under a permissive
    /// policy from bypassing a stricter one.
    pub fn set_policy(&mut self, policy: InboxPolicy) {
        self.policy = policy;
        // Revalidate pending against the new policy. Borrow `self.policy`
        // separately from `self.pending` to satisfy the borrow checker.
        let policy_ref = &self.policy;
        self.pending.retain(|_, env| match policy_ref {
            InboxPolicy::AcceptAll | InboxPolicy::Budgeted { .. } => true,
            InboxPolicy::KindFilter(allowed) => match &env.payload {
                IngressPayload::LocalIntent { intent_kind, .. } => allowed.contains(intent_kind),
            },
        });
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn wl(n: u8) -> WorldlineId {
        WorldlineId::from_bytes([n; 32])
    }

    fn test_kind() -> IntentKind {
        make_intent_kind("test/action")
    }

    fn other_kind() -> IntentKind {
        make_intent_kind("test/other")
    }

    fn make_envelope(kind: IntentKind, bytes: &[u8]) -> IngressEnvelope {
        IngressEnvelope::local_intent(
            IngressTarget::DefaultWriter {
                worldline_id: wl(1),
            },
            kind,
            bytes.to_vec(),
        )
    }

    #[test]
    fn intent_kind_domain_separation() {
        let a = make_intent_kind("foo");
        let b = make_intent_kind("bar");
        assert_ne!(a, b);
        assert_eq!(a, make_intent_kind("foo"));
    }

    #[test]
    fn deterministic_admission_order() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let kind = test_kind();

        // Insert in non-deterministic order (content addresses will sort)
        inbox.ingest(make_envelope(kind, b"zzz"));
        inbox.ingest(make_envelope(kind, b"aaa"));
        inbox.ingest(make_envelope(kind, b"mmm"));

        let admitted = inbox.admit();
        assert_eq!(admitted.len(), 3);

        // Must be in ingress_id order (BTreeMap guarantees this)
        for i in 1..admitted.len() {
            assert!(
                admitted[i - 1].ingress_id() < admitted[i].ingress_id(),
                "admission must be in ingress_id order"
            );
        }
    }

    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn partitioned_admission_never_mixes_execution_categories() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let partition_kind = test_kind();
        let envelopes = [
            make_envelope(partition_kind, b"partition-a"),
            make_envelope(other_kind(), b"legacy-a"),
            make_envelope(partition_kind, b"partition-b"),
            make_envelope(other_kind(), b"legacy-b"),
        ];
        let first_is_partition = envelopes
            .iter()
            .min_by_key(|envelope| envelope.ingress_id())
            .is_some_and(|envelope| {
                matches!(
                    envelope.payload(),
                    IngressPayload::LocalIntent { intent_kind, .. }
                        if *intent_kind == partition_kind
                )
            });
        for envelope in envelopes {
            assert_eq!(inbox.ingest(envelope), InboxIngestResult::Accepted);
        }

        let first_tick = crate::GlobalTick::from_raw(u64::from(!first_is_partition));
        let first_batch = inbox.admit_partitioned(partition_kind, 2, first_tick);
        assert_eq!(first_batch.len(), 2);
        assert!(first_batch.iter().all(|envelope| {
            matches!(
                envelope.payload(),
                IngressPayload::LocalIntent { intent_kind, .. }
                    if (*intent_kind == partition_kind) == first_is_partition
            )
        }));
        assert_eq!(inbox.pending_count(), 2);

        let second_tick = first_tick
            .checked_add(1)
            .expect("the fixture Tick can advance");
        let second_batch = inbox.admit_partitioned(partition_kind, 2, second_tick);
        assert_eq!(second_batch.len(), 2);
        assert!(second_batch.iter().all(|envelope| {
            matches!(
                envelope.payload(),
                IngressPayload::LocalIntent { intent_kind, .. }
                    if (*intent_kind == partition_kind) != first_is_partition
            )
        }));
        assert!(inbox.is_empty());
    }

    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn homogeneous_unbounded_partitioned_admission_moves_the_whole_inbox() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let partition_kind = test_kind();
        for payload in [b"partition-a", b"partition-b", b"partition-c"] {
            assert_eq!(
                inbox.ingest(make_envelope(partition_kind, payload)),
                InboxIngestResult::Accepted
            );
        }

        let admitted = inbox.admit_partitioned(partition_kind, usize::MAX, crate::GlobalTick::ZERO);

        assert_eq!(admitted.len(), 3);
        assert!(inbox.is_empty());
        assert_eq!(
            inbox.partitioned_filtered_removals_for_test, 0,
            "homogeneous unbounded admission must move the map without per-key removals"
        );
    }

    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn scheduler_round_alternates_each_head_despite_even_worldline_progress() {
        let partition_kind = test_kind();
        for head_label in ["first", "second"] {
            let mut inbox = HeadInbox::new(
                WriterHeadKey {
                    worldline_id: wl(1),
                    head_id: crate::head::make_head_id(head_label),
                },
                InboxPolicy::Budgeted { max_per_tick: 1 },
            );
            for index in 0..2_u8 {
                assert_eq!(
                    inbox.ingest(make_envelope(
                        partition_kind,
                        format!("{head_label}-partition-{index}").as_bytes(),
                    )),
                    InboxIngestResult::Accepted
                );
                assert_eq!(
                    inbox.ingest(make_envelope(
                        other_kind(),
                        format!("{head_label}-other-{index}").as_bytes(),
                    )),
                    InboxIngestResult::Accepted
                );
            }

            let first_batch = inbox.admit_partitioned(partition_kind, 1, crate::GlobalTick::ZERO);
            let second_batch =
                inbox.admit_partitioned(partition_kind, 1, crate::GlobalTick::from_raw(1));
            let is_partition = |envelope: &IngressEnvelope| {
                matches!(
                    envelope.payload(),
                    IngressPayload::LocalIntent { intent_kind, .. }
                        if *intent_kind == partition_kind
                )
            };
            assert_eq!(first_batch.len(), 1);
            assert_eq!(second_batch.len(), 1);
            assert_ne!(
                is_partition(&first_batch[0]),
                is_partition(&second_batch[0]),
                "each head must switch categories on the next scheduler round"
            );
        }
    }

    /// Behind an id, the next ones of the same category are admitted, and no
    /// more than the limit or the budget. What has a smaller id is not looked
    /// at again.
    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn admission_behind_an_id_takes_the_next_ones_of_the_category() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::Budgeted { max_per_tick: 2 },
        );
        let mut ids = Vec::new();
        for index in 0..6_u8 {
            for kind in [test_kind(), other_kind()] {
                let envelope = make_envelope(kind, &[index]);
                if kind == test_kind() {
                    ids.push(envelope.ingress_id());
                }
                assert_eq!(inbox.ingest(envelope), InboxIngestResult::Accepted);
            }
        }
        ids.sort_unstable();
        let mut behind = |after: usize, limit| {
            inbox
                .admit_partition_after(test_kind(), &ids[after], limit)
                .iter()
                .map(IngressEnvelope::ingress_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(behind(0, 0), Vec::<Hash>::new());
        assert_eq!(behind(0, 1), ids[1..2], "the limit");
        assert_eq!(behind(1, 9), ids[2..4], "the budget");
        assert_eq!(behind(4, 9), ids[5..6]);
        assert_eq!(behind(4, 9), Vec::<Hash>::new());
        assert_eq!(inbox.pending_count(), 8, "two of these and the others");
    }

    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn partitioned_admission_applies_both_limit_directions_and_preserves_other_partition() {
        for (policy_limit, partition_limit, expected_partition_count) in
            [(2_u32, 5_usize, 2_usize), (5_u32, 3_usize, 3_usize)]
        {
            let mut inbox = HeadInbox::new(
                WriterHeadKey {
                    worldline_id: wl(
                        u8::try_from(policy_limit).expect("the fixture policy limit fits in u8")
                    ),
                    head_id: crate::head::make_head_id("default"),
                },
                InboxPolicy::Budgeted {
                    max_per_tick: policy_limit,
                },
            );
            let partition_kind = test_kind();
            for index in 0..6_u8 {
                assert_eq!(
                    inbox.ingest(make_envelope(
                        partition_kind,
                        format!("partition-{policy_limit}-{index}").as_bytes(),
                    )),
                    InboxIngestResult::Accepted
                );
            }
            let other = (0..2_u8)
                .map(|index| {
                    make_envelope(
                        other_kind(),
                        format!("other-{policy_limit}-{index}").as_bytes(),
                    )
                })
                .collect::<Vec<_>>();
            let mut other_ids = other
                .iter()
                .map(IngressEnvelope::ingress_id)
                .collect::<Vec<_>>();
            other_ids.sort_unstable();
            for envelope in other {
                assert_eq!(inbox.ingest(envelope), InboxIngestResult::Accepted);
            }

            let partition_batch =
                inbox.admit_partitioned(partition_kind, partition_limit, crate::GlobalTick::ZERO);
            assert_eq!(partition_batch.len(), expected_partition_count);
            assert!(partition_batch.iter().all(|envelope| {
                matches!(
                    envelope.payload(),
                    IngressPayload::LocalIntent { intent_kind, .. }
                        if *intent_kind == partition_kind
                )
            }));

            let other_batch = inbox.admit_partitioned(
                partition_kind,
                partition_limit,
                crate::GlobalTick::from_raw(1),
            );
            assert_eq!(
                other_batch
                    .iter()
                    .map(IngressEnvelope::ingress_id)
                    .collect::<Vec<_>>(),
                other_ids,
                "the non-selected partition must remain byte-for-byte pending"
            );
            assert_eq!(inbox.pending_count(), 6 - expected_partition_count);
        }
    }

    #[cfg(feature = "trusted_runtime")]
    #[test]
    fn partitioned_admission_cannot_starve_other_category_by_ingress_hash() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let partition_kind = test_kind();
        let legacy = (0..256_u16)
            .map(|index| make_envelope(other_kind(), format!("legacy-{index}").as_bytes()))
            .max_by_key(IngressEnvelope::ingress_id)
            .expect("the deterministic legacy candidate set is nonempty");
        let legacy_ingress_id = legacy.ingress_id();
        assert_eq!(inbox.ingest(legacy), InboxIngestResult::Accepted);

        let mut legacy_admitted = false;
        for round in 0..2_u16 {
            let partition = (0..1024_u16)
                .map(|index| {
                    make_envelope(
                        partition_kind,
                        format!("partition-{round}-{index}").as_bytes(),
                    )
                })
                .find(|envelope| envelope.ingress_id() < legacy_ingress_id)
                .expect("the deterministic partition candidates include a lower ingress hash");
            assert_eq!(inbox.ingest(partition), InboxIngestResult::Accepted);
            let batch = inbox.admit_partitioned(
                partition_kind,
                1,
                crate::GlobalTick::from_raw(u64::from(round)),
            );
            assert_eq!(batch.len(), 1);
            legacy_admitted |= batch[0].ingress_id() == legacy_ingress_id;
        }

        assert!(
            legacy_admitted,
            "a continuously replenished lower-hash partition must not starve legacy work"
        );
    }

    #[test]
    fn re_ingesting_same_envelope_is_idempotent() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let env = make_envelope(test_kind(), b"payload");

        assert_eq!(inbox.ingest(env.clone()), InboxIngestResult::Accepted);
        assert_eq!(inbox.ingest(env), InboxIngestResult::Duplicate);
        assert_eq!(inbox.pending_count(), 1);
    }

    #[test]
    fn budget_enforcement() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::Budgeted { max_per_tick: 2 },
        );
        let kind = test_kind();

        inbox.ingest(make_envelope(kind, b"a"));
        inbox.ingest(make_envelope(kind, b"b"));
        inbox.ingest(make_envelope(kind, b"c"));

        let admitted = inbox.admit();
        assert_eq!(admitted.len(), 2, "budget should limit to 2");
        assert_eq!(inbox.pending_count(), 1, "one should remain pending");
    }

    #[test]
    fn kind_filter_rejects_non_matching_at_ingest() {
        let mut allowed = BTreeSet::new();
        allowed.insert(test_kind());
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::KindFilter(allowed),
        );

        assert_eq!(
            inbox.ingest(make_envelope(test_kind(), b"accepted")),
            InboxIngestResult::Accepted
        );
        assert!(
            inbox.ingest(make_envelope(other_kind(), b"rejected")) == InboxIngestResult::Rejected,
            "non-matching kind must be rejected at ingest"
        );

        // Only the matching envelope should be pending
        assert_eq!(inbox.pending_count(), 1);

        let admitted = inbox.admit();
        assert_eq!(admitted.len(), 1);
        assert!(inbox.is_empty(), "all pending admitted");
    }

    #[test]
    fn routing_to_named_inbox() {
        let target = IngressTarget::InboxAddress {
            worldline_id: wl(1),
            inbox: InboxAddress("orders".to_string()),
        };
        assert_eq!(target.worldline_id(), wl(1));
    }

    #[test]
    fn ingress_id_is_content_addressed() {
        let kind = test_kind();
        let env1 = make_envelope(kind, b"same-payload");
        let env2 = make_envelope(kind, b"same-payload");
        assert_eq!(
            env1.ingress_id(),
            env2.ingress_id(),
            "same payload must produce same ingress_id"
        );

        let env3 = make_envelope(kind, b"different-payload");
        assert_ne!(
            env1.ingress_id(),
            env3.ingress_id(),
            "different payload must produce different ingress_id"
        );
    }

    #[test]
    fn policy_tightening_evicts_non_matching() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        inbox.ingest(make_envelope(test_kind(), b"kept"));
        inbox.ingest(make_envelope(other_kind(), b"evicted"));
        assert_eq!(inbox.pending_count(), 2);

        // Tighten policy to only accept test_kind
        let mut allowed = BTreeSet::new();
        allowed.insert(test_kind());
        inbox.set_policy(InboxPolicy::KindFilter(allowed));

        assert_eq!(
            inbox.pending_count(),
            1,
            "non-matching envelope must be evicted on policy change"
        );

        let admitted = inbox.admit();
        assert_eq!(admitted.len(), 1);
    }

    #[test]
    fn admit_clears_pending() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        inbox.ingest(make_envelope(test_kind(), b"data"));
        assert_eq!(inbox.pending_count(), 1);

        inbox.admit();
        assert!(inbox.is_empty());
    }

    #[test]
    #[should_panic(expected = "ingress_id does not match payload")]
    fn invalid_envelope_panics_on_ingest() {
        let mut inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let mut envelope = make_envelope(test_kind(), b"payload");
        envelope.ingress_id = [0xff; 32];
        let _ = inbox.ingest(envelope);
    }

    #[test]
    #[should_panic(expected = "ingress_id does not match payload")]
    fn invalid_envelope_panics_on_would_accept() {
        let inbox = HeadInbox::new(
            WriterHeadKey {
                worldline_id: wl(1),
                head_id: crate::head::make_head_id("default"),
            },
            InboxPolicy::AcceptAll,
        );
        let mut envelope = make_envelope(test_kind(), b"payload");
        envelope.ingress_id = [0xfe; 32];
        let _ = inbox.would_accept(&envelope);
    }
}
