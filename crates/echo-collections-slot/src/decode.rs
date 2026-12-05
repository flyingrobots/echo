// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Parsing canonical values into closed slot records.

use echo_edict_canonical::CanonicalValueV1;

use crate::error::{SlotArtifactError, SlotArtifactErrorKind as Kind};
use crate::model::{Body, Feature};

pub(crate) fn artifact(
    _value: &CanonicalValueV1,
) -> Result<([u8; 32], Vec<Feature>, Body), SlotArtifactError> {
    Err(SlotArtifactError::new(
        Kind::Shape,
        "decoder not written yet",
    ))
}
