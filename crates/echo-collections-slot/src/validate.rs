// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Cross-field rules that need no target state.

use crate::error::SlotArtifactError;
use crate::model::{Body, Feature};

pub(crate) fn artifact(_features: &[Feature], _body: &Body) -> Result<(), SlotArtifactError> {
    Ok(())
}
