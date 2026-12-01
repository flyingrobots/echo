// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer's bound checks: ruling C015 rule 4 and Table 56e (lowerer
//! column), with the codes of ruling C008 Table 56.
//!
//! The lowerer sees only the embedded `semanticBound` of the target IR intent.
//! For a `compiler-produced-bounded-read/v1` configuration under `echo.dpo@1`
//! it runs rule 4's steps in order and stops at the first that gives an
//! outcome:
//!
//! 2. a configuration that declares `graphReads` refuses the field, whatever
//!    its value, as unexpected ([`refuse_in_intent`]);
//! 3. a present, malformed field is refused as malformed ([`structure`]);
//! 4. the program's validity is the route's existing relation checks;
//! 5. to 9. the tariff, domain membership, presence, the calculation and the
//!    comparison ([`decide`]).
//!
//! Every other intent refuses the field as unexpected (rule 11).

use echo_edict_semantic_bound::{
    bounded_read_domain, bounded_read_semantic_bound, SemanticBoundRefusal,
    SemanticBoundUnavailable, AMBYTE_TARIFF_2,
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

fn unexpected() -> ProviderRefusalV1 {
    invalid(
        "semantic-bound-unexpected",
        "semanticBound is carried only by a bounded read under echo.dpo@1 whose configuration declares no graphReads",
    )
}

/// Refuses `semanticBound` in one intent, whatever its value (C015 rule 4
/// step 2 for a graph read; rule 11 for every other kind).
pub(super) fn refuse_in_intent(intent: &Value) -> Result<(), ProviderRefusalV1> {
    if map_field(intent, INTENT_FIELD).is_some() {
        return Err(unexpected());
    }
    Ok(())
}

/// Refuses `semanticBound` in every intent of a target IR whose lowering does
/// not carry the bound (C015 rule 11).
pub(super) fn refuse_in_every_intent(target_ir: &Value) -> Result<(), ProviderRefusalV1> {
    let Some(Value::Map(intents)) = map_field(target_ir, "intents") else {
        return Ok(());
    };
    intents
        .iter()
        .try_for_each(|(_, intent)| refuse_in_intent(intent))
}

/// A well-formed carried bound (C008 Table 55).
#[derive(Clone, Copy)]
pub(super) struct Carried<'a> {
    tariff: &'a str,
    units: u64,
}

/// The carried value's `tariff` and `units`, when it is well formed: exactly
/// the two keys, nonempty text, an unsigned 64-bit integer.
fn well_formed(value: &Value) -> Option<Carried<'_>> {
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
        (Some(tariff), Some(units)) if !tariff.is_empty() => Some(Carried { tariff, units }),
        _ => None,
    }
}

/// Rule 4 step 3: refuses a present, malformed field and returns the field,
/// if present.
pub(super) fn structure(intent: &Value) -> Result<Option<Carried<'_>>, ProviderRefusalV1> {
    map_field(intent, INTENT_FIELD)
        .map(|value| {
            well_formed(value).ok_or_else(|| {
                invalid(
                    "semantic-bound-malformed",
                    "semanticBound must be exactly a nonempty tariff and unsigned units",
                )
            })
        })
        .transpose()
}

/// Rule 4 steps 5 to 9 for a valid program whose configuration declares no
/// `graphReads`. Returns the package's `semantic_bound`, Echo's own result,
/// or `None` for a program outside the domain that carries no field.
pub(super) fn decide(
    carried: Option<Carried<'_>>,
    intent: &Value,
    configuration: &Value,
    core: &Value,
) -> Result<Option<Value>, ProviderRefusalV1> {
    // Step 5: tariff support.
    if carried.is_some_and(|carried| carried.tariff != AMBYTE_TARIFF_2) {
        return Err(unsupported(
            "unsupported-tariff",
            "semanticBound names an unsupported tariff",
        ));
    }
    // Step 6: membership, with the one domain predicate.
    if bounded_read_domain(intent, configuration, core).is_err() {
        return match carried {
            Some(_) => Err(unsupported(
                "semantic-bound-unsupported-construct",
                "the program is outside the bound's domain and must not carry semanticBound",
            )),
            None => Ok(None),
        };
    }
    // Step 7: presence.
    let Some(carried) = carried else {
        return Err(invalid(
            "semantic-bound-missing",
            "a bounded read inside the bound's domain must carry semanticBound",
        ));
    };
    // Step 8: the calculation.
    let computed = bounded_read_semantic_bound(carried.tariff, intent, configuration, core)
        .map_err(|refused| match refused {
            SemanticBoundRefusal::UnsupportedTariff => unsupported(
                "unsupported-tariff",
                "semanticBound names an unsupported tariff",
            ),
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow { .. }) => {
                unsupported("semantic-bound-overflow", "the bound overflows u64")
            }
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice {
                ..
            }) => unsupported(
                "semantic-bound-missing-price",
                "a charged event has no price under the tariff",
            ),
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::UnsupportedConstruct {
                ..
            }) => unsupported(
                "semantic-bound-unsupported-construct",
                "the program is outside the bound's domain",
            ),
        })?;
    // Step 9: the comparison of the complete tagged value.
    if computed.tariff != carried.tariff || computed.units != carried.units {
        return Err(invalid(
            "semantic-bound-mismatch",
            "semanticBound differs from the lowerer's own bound",
        ));
    }
    Ok(Some(Value::Map(vec![
        (
            Value::Text("tariff".to_owned()),
            Value::Text(computed.tariff.to_owned()),
        ),
        (
            Value::Text("units".to_owned()),
            Value::Integer(i128::from(computed.units)),
        ),
    ])))
}
