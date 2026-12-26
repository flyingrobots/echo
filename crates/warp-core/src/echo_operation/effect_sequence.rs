// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Fixed, owner-pinned sequence of independently verified effect packages.
//! Nested programs never receive their own admission policy or call the host.
use super::*;
use crate::edict_effects::{DeclaredEffectKeys, EffectBoundV1, EffectProgram};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) bytes: Vec<u8>,
    pub(super) id: Hash,
    pub(super) package: ExecutableOperationPackage,
}

impl Stage {
    fn new((id, bytes): (Hash, Vec<u8>)) -> Result<Self, EchoOperationArtifactErrorV1> {
        if echo_operation_package_id_v1(&bytes).as_hash() != id {
            return Err(invalid_structure("sequence package differs from its pin"));
        }
        let package = ExecutableOperationPackage::from_canonical_bytes(&bytes)?;
        if package
            .program
            .as_effect_program()
            .and_then(EffectProgram::effect_profile)
            .is_none()
        {
            return Err(invalid_structure("a sequence requires profiled effects"));
        }
        Ok(Self { bytes, id, package })
    }
}

impl EchoOperationAdmissionPolicy {
    #[cfg(all(feature = "trusted_runtime", not(target_arch = "wasm32")))]
    pub(crate) fn is_sequence(&self) -> bool {
        self.sequence.is_some()
    }
    /// Pin the reading, decision, child and continuation packages, in that
    /// order. Each pair contains the independent package ID and exact bytes.
    /// The entry event's `release` field must equal the resulting policy ID.
    /// # Errors
    /// Rejects mismatched pins, invalid artifacts and unprofiled operations.
    pub fn with_effect_sequence(
        mut self,
        stages: [(Hash, Vec<u8>); 4],
    ) -> Result<Self, EchoOperationArtifactErrorV1> {
        let [read, decide, child, settle] = stages;
        self.sequence = Some(Arc::new([
            Stage::new(read)?,
            Stage::new(decide)?,
            Stage::new(child)?,
            Stage::new(settle)?,
        ]));
        Ok(self)
    }

    pub(super) fn validate_sequence(
        &self,
        entry: &ExecutableOperationPackage,
    ) -> Result<(), EchoOperationAdmissionError> {
        let Some(stages) = &self.sequence else {
            return Ok(());
        };
        let invalid = || {
            admission_error(
                EchoOperationAdmissionErrorKind::ArtifactInvalid,
                "sequence requires profiled programs with one tariff and host",
            )
        };
        let profile = entry
            .program
            .as_effect_program()
            .and_then(EffectProgram::effect_profile)
            .ok_or_else(invalid)?;
        self.effect_host.as_ref().ok_or_else(invalid)?;
        let EffectBoundV1::Constant { units: mut total } = profile.bound();
        for stage in stages.iter() {
            let package = &stage.package;
            if package.authority_profile_identity != self.expected_authority_profile_identity {
                return Err(admission_error(
                    EchoOperationAdmissionErrorKind::AuthorityProfileMismatch,
                    "sequence crosses authority profiles",
                ));
            }
            if !package.budget_ceiling.fits_within(self.maximum_budget)
                || !entry.budget_ceiling.fits_within(package.budget_ceiling)
            {
                return Err(admission_error(
                    EchoOperationAdmissionErrorKind::BudgetExceedsPolicy,
                    "sequence component exceeds policy",
                ));
            }
            let component = package
                .program
                .as_effect_program()
                .and_then(EffectProgram::effect_profile)
                .ok_or_else(invalid)?;
            if component.tariff() != profile.tariff() {
                return Err(invalid());
            }
            let EffectBoundV1::Constant { units } = component.bound();
            total = total.checked_add(units).ok_or_else(invalid)?;
        }
        if self.maximum_effect_units.is_some_and(|max| total > max) {
            return Err(admission_error(
                EchoOperationAdmissionErrorKind::BudgetExceedsPolicy,
                "sequence exceeds semantic ceiling",
            ));
        }
        Ok(())
    }
}

pub(super) fn recover(
    value: CanonicalValueV1,
) -> Result<Arc<[Stage; 4]>, EchoOperationArtifactErrorV1> {
    let CanonicalValueV1::Array(items) = value else {
        return Err(invalid_structure("sequence must be an array"));
    };
    let items: [_; 4] = items
        .try_into()
        .map_err(|_| invalid_structure("expected four sequence components"))?;
    let decode = |item| {
        let mut fields = exact_text_map(item, &["pin", "package"])?;
        Stage::new((
            take_hash(&mut fields, "pin")?,
            take_bytes(&mut fields, "package")?,
        ))
    };
    let [a, b, c, d] = items.map(decode);
    Ok(Arc::new([a?, b?, c?, d?]))
}

pub(super) fn reserve(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
) -> Result<DeclaredEffectKeys, EchoOperationInvocationAdmissionError> {
    use EchoOperationInvocationAdmissionErrorKind as Kind;
    let bad = || {
        invocation_admission_error(
            Kind::EffectKeysUnavailable,
            "sequence requires event-selected keys",
        )
    };
    let input = invocation.application_input_bytes().ok_or_else(bad)?;
    let program = installed.program.as_effect_program().ok_or_else(bad)?;
    let profile = program.effect_profile().ok_or_else(bad)?;
    let mut keys = profile.declaration().select(input).map_err(|_| bad())?;
    let Some(stages) = &installed.admission_policy.sequence else {
        return Ok(keys);
    };
    let event = decode_canonical_cbor_v1(input).map_err(|_| bad())?;
    let release = text_map(event.clone())
        .and_then(|mut map| take_hash(&mut map, "release"))
        .map_err(|_| bad())?;
    if release != installed.admission_policy_id {
        return Err(bad());
    }
    let nested = encode_canonical_cbor_v1(&map_value([("event", event)])).map_err(|_| bad())?;
    let EffectBoundV1::Constant { units: mut total } = profile.bound();
    for (index, stage) in stages.iter().enumerate() {
        let component = stage
            .package
            .program
            .as_effect_program()
            .and_then(EffectProgram::effect_profile)
            .ok_or_else(bad)?;
        let EffectBoundV1::Constant { units } = component.bound();
        total = total.checked_add(units).ok_or_else(bad)?;
        let source = if index == 0 { input } else { &nested };
        keys.include(component.declaration().select(source).map_err(|_| bad())?);
    }
    if invocation.effect_budget.as_ref().ok_or_else(bad)?.units() < total {
        return Err(invocation_admission_error(
            Kind::SemanticBudgetExceeded,
            "sequence exceeds invocation budget",
        ));
    }
    Ok(keys)
}
