// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Stable refusal kinds for slot collections artifacts.

use std::fmt;

use echo_edict_canonical::CanonicalValueError;

/// Why Echo refused a slot collections artifact.
///
/// The variants from [`Self::UnsupportedVersion`] through
/// [`Self::UnsupportedFeature`] are the wire contract's `contract` failure
/// codes of the same names. The rest are integrity and shape refusals that
/// the contract leaves to the consumer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotArtifactErrorKind {
    /// The bytes exceed the caller's limit; nothing was decoded.
    TooLarge,
    /// The bytes are not `edict.canonical-cbor/v1`, or an outcome to encode
    /// would read back from them as a different value.
    Canonical,
    /// `apiVersion` is not `ambyte.collections.artifact/v1`.
    UnsupportedVersion,
    /// The semantic coordinate is not `ambyte.collections/v1`.
    UnknownSemantics,
    /// A digest is not `["sha256", bytes32]`.
    InvalidDigestLength,
    /// More than three features are listed.
    TooManyFeatures,
    /// A feature is not `content`, `slot` or `traversal`.
    UnknownFeature,
    /// Features are not strictly increasing in UTF-8 text order.
    NonCanonicalFeatures,
    /// `traversal` is listed without `slot`.
    TraversalNeedsSlot,
    /// A traversal or content feature or body form, which this slot codec does not carry.
    UnsupportedFeature,
    /// The body uses a slot form that the envelope does not declare.
    UndeclaredFeature,
    /// `kind` is not one of the four artifact kinds.
    UnknownKind,
    /// A record has a missing, unknown or mistyped field, or an out-of-range value.
    Shape,
    /// Permits or support facts are not strictly increasing.
    Unordered,
    /// Two exclusive requests name one place.
    DuplicateMutation,
    /// The mutations are not the exclusive requests in place order.
    MutationsMismatch,
    /// The support facts are not exactly those the requests or focus observe.
    SupportMismatch,
    /// A place, collection or subject lies outside the basis root.
    ForeignRoot,
    /// A count, depth or work total exceeds the declared limits.
    BoundExceeded,
    /// A failure code is outside the closed v1 table.
    UnknownFailureCode,
    /// A failure code is paired with a category other than its own.
    FailureCategoryMismatch,
}

/// A refused slot artifact: a stable kind and deterministic detail.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotArtifactError {
    kind: SlotArtifactErrorKind,
    detail: String,
}

impl SlotArtifactError {
    pub(crate) fn new(kind: SlotArtifactErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    /// The stable refusal kind; match on this, never on the detail text.
    #[must_use]
    pub const fn kind(&self) -> SlotArtifactErrorKind {
        self.kind
    }

    /// Deterministic diagnostic detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for SlotArtifactError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for SlotArtifactError {}

impl From<CanonicalValueError> for SlotArtifactError {
    fn from(error: CanonicalValueError) -> Self {
        Self::new(SlotArtifactErrorKind::Canonical, error.to_string())
    }
}
