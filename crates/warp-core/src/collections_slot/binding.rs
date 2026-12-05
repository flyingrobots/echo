// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Binding decoded slot artifacts to the slot kernel (echo#1452).

use echo_collections_slot::{Collection, ResourceRef, RootOccurrence, SlotArtifact};

use super::{SlotCandidate, SlotCollection};

/// Identifier of Echo's slot claim evidence type.
pub const SLOT_CLAIM_TYPE_ID: &str = "echo.dpo@2.collections-slot-claim/v1";

/// Echo's slot claim evidence type.
#[must_use]
pub fn slot_claim_type() -> ResourceRef {
    ResourceRef {
        id: SLOT_CLAIM_TYPE_ID.to_owned(),
        digest: [0; 32],
    }
}

/// Why a decoded artifact does not bind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotBindingError {
    /// The artifact is not a candidate.
    NotACandidate,
    /// A collection names another namespace.
    ForeignNamespace,
    /// The basis or a collection names another root occurrence.
    ForeignRoot,
    /// The basis snapshot is not eight big-endian bytes.
    Snapshot,
    /// A support fact's evidence is not an Echo slot claim.
    ClaimType,
    /// A claim's form does not fit its support kind.
    ClaimShape,
    /// A value does not encode canonically.
    Encoding,
}

/// What the host grants one candidate.
#[derive(Clone, Debug)]
pub struct SlotBinding {
    namespace: ResourceRef,
    root: RootOccurrence,
}

impl SlotBinding {
    /// A binding with no authority yet.
    #[must_use]
    pub const fn new(namespace: ResourceRef, root: RootOccurrence) -> Self {
        Self { namespace, root }
    }

    /// The bound namespace.
    #[must_use]
    pub const fn namespace(&self) -> &ResourceRef {
        &self.namespace
    }

    /// The bound root occurrence.
    #[must_use]
    pub const fn root(&self) -> &RootOccurrence {
        &self.root
    }

    /// Grant authority over `collection`.
    pub fn grant(&mut self, _collection: SlotCollection) {}

    /// Bind a wire collection.
    pub fn collection(&self, _collection: &Collection) -> Result<SlotCollection, SlotBindingError> {
        Err(SlotBindingError::Encoding)
    }

    /// Bind a decoded candidate.
    pub fn candidate(&self, _artifact: &SlotArtifact) -> Result<SlotCandidate, SlotBindingError> {
        Err(SlotBindingError::Encoding)
    }
}
