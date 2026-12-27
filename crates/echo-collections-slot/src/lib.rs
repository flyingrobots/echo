// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo's independent codec for `ambyte.collections.artifact/v1` slot artifacts.
//!
//! The wire contract is Ambyte's `docs/design/collections-wire-v1.md` with
//! rulings W1-W7 and the schema `docs/abi/ambyte-collections-artifact.cddl`.
//! This crate decodes and validates those artifacts without the compiler's
//! code, so the two implementations check each other through shared golden
//! vectors.
//!
//! Decoding is data validation, never authority. A decoded reading does not
//! make its observation current, and a decoded candidate or `admitted`
//! outcome is not admission evidence: Echo still verifies every support fact
//! and the basis against its own state. Only the `slot` feature is carried;
//! traversal and content forms refuse as `UnsupportedFeature`.
#![forbid(unsafe_code)]

mod decode;
mod encode;
mod error;
pub mod judgment;
mod model;
mod order;
mod validate;

use echo_edict_canonical::{decode_canonical_cbor_v1, digest_canonical_value_bytes_v1};

pub use error::{SlotArtifactError, SlotArtifactErrorKind};
pub use model::FAILURE_CODES as SLOT_FAILURE_TABLE;
pub use model::{
    ArtifactKind, Basis, Body, Candidate, Collection, Description, Failure, FailureCategory,
    Feature, Limits, Operation, Outcome, OutcomeStatus, OwnerComponent, Permit, Place, Reading,
    ReadingStatus, Request, ResourceRef, RootOccurrence, Subject, SupportFact, SupportKey,
    SupportKind, SupportSubject, TypedValue,
};

/// The artifact version, which is also the digest domain.
pub const COLLECTIONS_ARTIFACT_API_VERSION: &str = "ambyte.collections.artifact/v1";

/// The semantic contract coordinate every artifact names.
pub const COLLECTIONS_SEMANTICS_ID: &str = "ambyte.collections/v1";

/// A decoded, validated slot artifact and its identity.
///
/// Only [`SlotArtifact::decode`] builds one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotArtifact {
    semantics_digest: [u8; 32],
    features: Vec<Feature>,
    body: Body,
    digest: [u8; 32],
}

impl SlotArtifact {
    /// Decode and validate canonical bytes no longer than `max_bytes`.
    ///
    /// # Errors
    ///
    /// Refuses oversized input before decoding, then noncanonical CBOR, then
    /// the envelope in contract order (version, semantics, digest, features),
    /// then body shape, then cross-field rules, each with a stable kind.
    pub fn decode(bytes: &[u8], max_bytes: usize) -> Result<Self, SlotArtifactError> {
        if bytes.len() > max_bytes {
            return Err(SlotArtifactError::new(
                SlotArtifactErrorKind::TooLarge,
                format!("{} bytes exceed the {max_bytes}-byte limit", bytes.len()),
            ));
        }
        let value = decode_canonical_cbor_v1(bytes)?;
        let (semantics_digest, features, body) = decode::artifact(&value)?;
        validate::artifact(&features, &body)?;
        let digest = digest_canonical_value_bytes_v1(COLLECTIONS_ARTIFACT_API_VERSION, &value)?;
        Ok(Self {
            semantics_digest,
            features,
            body,
            digest,
        })
    }

    /// Encode an outcome as canonical artifact bytes under `semantics_digest`.
    ///
    /// # Errors
    ///
    /// Refuses a failure that is not a pair of the v1 failure table, a value
    /// that does not encode, any outcome [`Self::decode`] would refuse (with
    /// its kind), and one that would read back unequal, such as an embedded
    /// map whose entries are not in canonical order
    /// ([`SlotArtifactErrorKind::Canonical`]). The artifact declares no
    /// features.
    pub fn encode_outcome(
        semantics_digest: [u8; 32],
        outcome: &Outcome,
    ) -> Result<Vec<u8>, SlotArtifactError> {
        let bytes = encode::outcome_artifact(semantics_digest, outcome)?;
        let decoded = Self::decode(&bytes, bytes.len())?;
        if !matches!(&decoded.body, Body::Outcome(read) if **read == *outcome) {
            return Err(SlotArtifactError::new(
                SlotArtifactErrorKind::Canonical,
                "the outcome would read back as a different value",
            ));
        }
        Ok(bytes)
    }

    /// The `ambyte.collections/v1` semantic resource digest the artifact binds.
    #[must_use]
    pub const fn semantics_digest(&self) -> &[u8; 32] {
        &self.semantics_digest
    }

    /// The declared features, sorted and unique.
    #[must_use]
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// The decoded body.
    #[must_use]
    pub const fn body(&self) -> &Body {
        &self.body
    }

    /// The body's kind.
    #[must_use]
    pub const fn kind(&self) -> ArtifactKind {
        match self.body {
            Body::Description(_) => ArtifactKind::Description,
            Body::Reading(_) => ArtifactKind::Reading,
            Body::Candidate(_) => ArtifactKind::Candidate,
            Body::Outcome(_) => ArtifactKind::Outcome,
        }
    }

    /// The artifact identity: SHA-256 over canonical CBOR of
    /// `["edict.digest/v1", "ambyte.collections.artifact/v1", artifact]`.
    #[must_use]
    pub const fn digest(&self) -> &[u8; 32] {
        &self.digest
    }

    /// [`Self::digest`] rendered as `sha256:<64 lowercase hex>`.
    #[must_use]
    pub fn digest_text(&self) -> String {
        let mut text = String::from("sha256:");
        for byte in self.digest {
            text.push(char::from(HEX[usize::from(byte >> 4)]));
            text.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        text
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

pub use encode::traversal;
pub mod membership;
