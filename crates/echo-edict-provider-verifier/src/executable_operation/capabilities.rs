// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Verifier-owned inventory of required capabilities, independent of lowering.
use super::{
    array_field, as_map, as_text, map_field, text_field, CanonicalValueV1 as Value,
    ProviderRefusalV1,
};
use std::collections::BTreeSet;

pub(super) fn validate(core: &Value) -> Result<(), ProviderRefusalV1> {
    let refused = || {
        super::super::unsupported_semantics(
            "core.required-capabilities",
            "required capability inventory is unsupported or incomplete",
        )
    };
    let mut supported = BTreeSet::new();
    for capability in array_field(core, "requiredCoreCapabilities").ok_or_else(refused)? {
        let capability = as_text(capability).ok_or_else(refused)?;
        // The shared-read cost schedule is audited by `source_functions`.
        if !matches!(
            capability,
            "core.variant/v1"
                | "core.fold/v1"
                | "core.list/v1"
                | "core.option/v1"
                | "core.cost.shared-reads/v1"
        ) || !supported.insert(capability)
        {
            return Err(refused());
        }
    }
    let definitions = map_field(core, "types")
        .and_then(as_map)
        .ok_or_else(refused)?;
    for (_, definition) in definitions {
        if text_field(definition, "kind") == Some("Variant")
            && !supported.contains("core.variant/v1")
        {
            return Err(refused());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::panic,
        reason = "test fixtures fail loudly"
    )]
    use super::validate;
    use echo_edict_canonical::{decode_canonical_cbor_v1, CanonicalValueV1 as Value};

    const READS: &str =
        include_str!("../../../warp-core/tests/fixtures/edict-core-cost-v2/reads.core.cbor.hex");

    #[test]
    fn shared_capability_admits_only_the_pure_inventory() {
        let core = decode_canonical_cbor_v1(&hex::decode(READS.trim()).unwrap()).unwrap();
        assert!(validate(&core).is_ok());
        let mut duplicated = core;
        let Value::Map(entries) = &mut duplicated else {
            panic!("Core is a map")
        };
        let Some((_, Value::Array(capabilities))) = entries
            .iter_mut()
            .find(|(key, _)| key == &Value::Text("requiredCoreCapabilities".into()))
        else {
            panic!("capabilities are a list")
        };
        capabilities.push(Value::Text("core.cost.shared-reads/v1".into()));
        assert!(validate(&duplicated).is_err());
    }
}
