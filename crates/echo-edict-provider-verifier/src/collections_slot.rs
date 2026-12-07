// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier's judgment of slot collections artifacts (echo#1125).
//!
//! Both provider crates call the one pure judgment in
//! `echo_collections_slot::judgment` with Echo's published offer and
//! ceilings, so they cannot reach different verdicts on the same bytes
//! (owner-delegated ruling J1, codex re-review queued). Exposing it through
//! the component's exports is publication, which belongs to echo#948.

use echo_collections_slot::judgment::{
    judge_slot_artifact, ContractHeader, JudgmentError, SlotOffer, ECHO_SLOT_CEILINGS,
};
use echo_collections_slot::SlotArtifact;

/// Largest artifact the verifier considers: the provider host's 1 MiB request cap.
pub const MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES: usize = 1024 * 1024;

/// Judge one slot artifact under `requirement` for Echo's `echo.dpo@2` offer.
///
/// # Errors
///
/// Returns the first refusal in the judgment's documented order.
pub fn judge_collections_slot_artifact(
    bytes: &[u8],
    requirement: &ContractHeader,
) -> Result<SlotArtifact, JudgmentError> {
    judge_slot_artifact(
        bytes,
        MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES,
        requirement,
        &SlotOffer::echo(),
        &ECHO_SLOT_CEILINGS,
    )
}
