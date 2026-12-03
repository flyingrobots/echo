// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The Ambyte effect profile of an authored-effect program (ruling C022
//! rule 3; C018).
//!
//! `effect_profile` and `key_declaration` sit in the program envelope and
//! are present together or absent together. Decoding checks structure only:
//! the bound's recomputation on the typing-certificate path is
//! flyingrobots/echo#1262 (C022 rule 2).

use super::{EffectKeyDeclaration, EffectProgramRefusal};
use crate::edict_pure::values::{bytes, exact_fields, field, number, text};
use echo_edict_canonical::CanonicalValueV1 as Value;

/// The profile identifier C018 rule 1 names.
pub const EFFECT_PROFILE_ID_V1: &str = "ambyte.effect/v1";

/// The tariffs whose units Echo's effect profile accepts. `ambyte-tariff/3`
/// is the owner's ruling of 2026-12-02: every event, a write included,
/// costs `a + b * (bytes touched)` with `a = 5`, `b = 1`.
pub const EFFECT_PROFILE_TARIFFS_V1: &[&str] = &["ambyte-tariff/3"];

/// The program's static bound `U`, by form (C022 rule 3). Only `constant`
/// is defined; a new form is a new variant (C022 rule 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectBoundV1 {
    /// `U` does not depend on the invocation.
    Constant {
        /// `U` in tariff units.
        units: u64,
    },
}

/// A decoded, structurally checked effect profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectProfileV1 {
    tariff: String,
    bound: EffectBoundV1,
    declaration: EffectKeyDeclaration,
    declaration_bytes: Vec<u8>,
}

impl EffectProfileV1 {
    /// Decodes `effect_profile` against the envelope's `key_declaration`.
    ///
    /// # Errors
    /// [`EffectProgramRefusal::EffectProfile`] for unknown or missing fields,
    /// an unknown profile, tariff or bound form, a malformed declaration, or
    /// `keys` that is not the declaration's identity.
    pub fn decode(profile: &Value, key_declaration: &[u8]) -> Result<Self, EffectProgramRefusal> {
        let refuse = |_| EffectProgramRefusal::EffectProfile;
        exact_fields(profile, &["profile", "tariff", "bound", "keys"]).map_err(refuse)?;
        if text(field(profile, "profile").map_err(refuse)?).map_err(refuse)? != EFFECT_PROFILE_ID_V1
        {
            return Err(EffectProgramRefusal::EffectProfile);
        }
        let tariff = text(field(profile, "tariff").map_err(refuse)?).map_err(refuse)?;
        if !EFFECT_PROFILE_TARIFFS_V1.contains(&tariff) {
            return Err(EffectProgramRefusal::EffectProfile);
        }
        let bound = field(profile, "bound").map_err(refuse)?;
        let form = text(field(bound, "form").map_err(refuse)?).map_err(refuse)?;
        let bound = match form {
            "constant" => {
                exact_fields(bound, &["form", "units"]).map_err(refuse)?;
                EffectBoundV1::Constant {
                    units: number(field(bound, "units").map_err(refuse)?).map_err(refuse)?,
                }
            }
            _ => return Err(EffectProgramRefusal::EffectProfile),
        };
        let declaration = EffectKeyDeclaration::from_canonical_bytes(key_declaration)
            .map_err(|_| EffectProgramRefusal::EffectProfile)?;
        if bytes(field(profile, "keys").map_err(refuse)?).map_err(refuse)?
            != declaration.identity().as_slice()
        {
            return Err(EffectProgramRefusal::EffectProfile);
        }
        Ok(Self {
            tariff: tariff.to_owned(),
            bound,
            declaration,
            declaration_bytes: key_declaration.to_vec(),
        })
    }

    /// The tariff the bound and every charge are counted in.
    #[must_use]
    pub fn tariff(&self) -> &str {
        &self.tariff
    }

    /// The static bound `U`.
    #[must_use]
    pub const fn bound(&self) -> EffectBoundV1 {
        self.bound
    }

    /// The canonical bytes of the key declaration.
    #[must_use]
    pub fn declaration_bytes(&self) -> &[u8] {
        &self.declaration_bytes
    }

    /// The C019 key declaration `keys` names.
    #[must_use]
    pub const fn declaration(&self) -> &EffectKeyDeclaration {
        &self.declaration
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "test code fails loudly"
)]
#[path = "profile_tests.rs"]
mod tests;
