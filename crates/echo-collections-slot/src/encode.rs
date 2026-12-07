// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Encoding outcome artifacts (echo#1676). Stub.

use crate::error::{SlotArtifactError, SlotArtifactErrorKind};
use crate::model::Outcome;

pub(crate) fn outcome_artifact(
    _semantics_digest: [u8; 32],
    _outcome: &Outcome,
) -> Result<Vec<u8>, SlotArtifactError> {
    Err(SlotArtifactError::new(
        SlotArtifactErrorKind::Shape,
        "not implemented",
    ))
}
