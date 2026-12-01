// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer's bound checks: ruling C008, "Disagreement and failure",
//! Table 56's lowering rows, as amended by A1 (Table 56c).
//!
//! An intent lowered to `compiler-produced-bounded-read/v1` under `echo.dpo@1`
//! from a configuration without `graphReads` must carry `semanticBound`; the
//! lowerer recomputes `U` with Echo's one calculation and refuses unless the
//! complete tagged value equals its result. Every other intent must not carry
//! the field. Checks run in Table 56's order: structure, tariff support, the
//! computation, the comparison.

use echo_edict_semantic_bound::{
    bounded_read_semantic_bound, SemanticBoundRefusal, SemanticBoundUnavailable,
};

use super::{map_field, CanonicalValueV1 as Value, ProviderRefusalKind, ProviderRefusalV1};

/// The target IR intent field (C008, "In the target IR").
pub(super) const INTENT_FIELD: &str = "semanticBound";

fn refusal(kind: ProviderRefusalKind, code: &str, message: &str) -> ProviderRefusalV1 {
    super::super::refusal(
        kind,
        INTENT_FIELD,
        &format!("echo.provider.{code}"),
        message,
    )
}

fn invalid(code: &str, message: &str) -> ProviderRefusalV1 {
    refusal(ProviderRefusalKind::InvalidSemanticArtifact, code, message)
}

fn unsupported(code: &str, message: &str) -> ProviderRefusalV1 {
    refusal(ProviderRefusalKind::UnsupportedSemantics, code, message)
}

/// Refuses `semanticBound` in every intent of a target IR whose lowering does
/// not require it, whatever its value (Table 56, "forbids the field").
pub(super) fn refuse_in_every_intent(target_ir: &Value) -> Result<(), ProviderRefusalV1> {
    let Some(Value::Map(intents)) = map_field(target_ir, "intents") else {
        return Ok(());
    };
    if intents
        .iter()
        .any(|(_, intent)| map_field(intent, INTENT_FIELD).is_some())
    {
        return Err(invalid(
            "semantic-bound-unexpected",
            "semanticBound is carried only by a bounded read whose configuration declares no graphReads",
        ));
    }
    Ok(())
}

/// The carried value's `tariff` and `units`, when it is well formed (C008
/// Table 55: exactly the two keys, nonempty text, an unsigned 64-bit integer).
fn well_formed(value: &Value) -> Option<(&str, u64)> {
    let Value::Map(entries) = value else {
        return None;
    };
    let mut tariff = None;
    let mut units = None;
    for (key, value) in entries {
        match (key, value) {
            (Value::Text(key), Value::Text(text)) if key == "tariff" && tariff.is_none() => {
                tariff = Some(text.as_str());
            }
            (Value::Text(key), Value::Integer(number)) if key == "units" && units.is_none() => {
                units = Some(u64::try_from(*number).ok()?);
            }
            _ => return None,
        }
    }
    match (tariff, units) {
        (Some(tariff), Some(units)) if !tariff.is_empty() => Some((tariff, units)),
        _ => None,
    }
}

/// Checks the required `semanticBound` of `intent` and returns the package's
/// `semantic_bound` value: Echo's own result, which equals the carried value.
pub(super) fn check(
    intent: &Value,
    configuration: &Value,
    core: &Value,
) -> Result<Value, ProviderRefusalV1> {
    let carried = map_field(intent, INTENT_FIELD).ok_or_else(|| {
        invalid(
            "semantic-bound-missing",
            "a bounded read without graphReads must carry semanticBound",
        )
    })?;
    let (tariff, units) = well_formed(carried).ok_or_else(|| {
        invalid(
            "semantic-bound-malformed",
            "semanticBound must be exactly a nonempty tariff and unsigned units",
        )
    })?;
    let computed =
        bounded_read_semantic_bound(tariff, intent, configuration, core).map_err(|refused| {
            match refused {
                SemanticBoundRefusal::UnsupportedTariff => unsupported(
                    "unsupported-tariff",
                    "semanticBound names an unsupported tariff",
                ),
                SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow {
                    ..
                }) => unsupported("semantic-bound-overflow", "the bound overflows u64"),
                SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice {
                    ..
                }) => unsupported(
                    "semantic-bound-missing-price",
                    "a charged event has no price under the tariff",
                ),
                SemanticBoundRefusal::Unavailable(
                    SemanticBoundUnavailable::UnsupportedConstruct { .. },
                ) => unsupported(
                    "semantic-bound-unsupported-construct",
                    "the program is outside the bound's domain",
                ),
            }
        })?;
    if computed.tariff != tariff || computed.units != units {
        return Err(invalid(
            "semantic-bound-mismatch",
            "semanticBound differs from the lowerer's own bound",
        ));
    }
    Ok(Value::Map(vec![
        (
            Value::Text("tariff".to_owned()),
            Value::Text(computed.tariff.to_owned()),
        ),
        (
            Value::Text("units".to_owned()),
            Value::Integer(i128::from(computed.units)),
        ),
    ]))
}
