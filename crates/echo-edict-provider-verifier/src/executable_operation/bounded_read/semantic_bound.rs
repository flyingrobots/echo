// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier's bound checks: ruling C015 rule 4 and Table 56e (verifier
//! column), with the codes of ruling C008 Table 56.
//!
//! The verifier sees both fields: the embedded `semanticBound` of the target
//! IR intent and the package's top-level `semantic_bound`. [`structure`] runs
//! rule 4's steps 2 and 3 before the relation audit, which is step 4 (a
//! program the audit rejects gets the existing `rejected` report). [`decide`]
//! runs steps 5 to 9 on a package the audit accepted, so the embedded Core,
//! target IR and configuration are the request's bound artifacts. Where both
//! fields are examined, the embedded field comes first.

use echo_edict_semantic_bound::{
    bounded_read_domain, bounded_read_semantic_bound, SemanticBound, SemanticBoundRefusal,
    SemanticBoundUnavailable, AMBYTE_TARIFF_2,
};

use super::{map_field, members, Evidence, ProviderRefusalV1, Value};
use crate::ProviderRefusalKind;

const EMBEDDED: &str = "semanticBound";
const PACKAGE: &str = "semantic_bound";
/// The subject of a refusal about the program rather than a field (Table 56e
/// rows 11 and 13).
const PROGRAM: &str = "program";

fn refusal(kind: ProviderRefusalKind, subject: &str, code: &str) -> ProviderRefusalV1 {
    crate::refusal(
        kind,
        subject,
        &format!("echo.provider.{code}"),
        &format!("bounded-read bound check failed: {code}"),
    )
}

fn invalid(subject: &str, code: &str) -> ProviderRefusalV1 {
    refusal(ProviderRefusalKind::InvalidSemanticArtifact, subject, code)
}

fn unsupported(subject: &str, code: &str) -> ProviderRefusalV1 {
    refusal(ProviderRefusalKind::UnsupportedSemantics, subject, code)
}

/// A well-formed carried bound (C008 Table 55).
#[derive(Clone, Copy)]
pub(super) struct Carried<'a> {
    tariff: &'a str,
    units: u64,
}

/// The carried value's `tariff` and `units` when it is well formed: exactly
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

fn checked<'a>(
    value: Option<&'a Value>,
    subject: &str,
) -> Result<Option<Carried<'a>>, ProviderRefusalV1> {
    value
        .map(|value| well_formed(value).ok_or_else(|| invalid(subject, "semantic-bound-malformed")))
        .transpose()
}

/// What steps 2 and 3 leave for steps 5 to 9.
pub(super) enum Fields<'a> {
    /// The request's target IR has no single intent; the audit refuses it.
    Unread,
    /// A graph-read configuration without either field: no membership,
    /// pricing or comparison (step 2).
    Graph,
    /// A configuration without `graphReads`: both fields well formed and
    /// both present, or both absent.
    Bounded {
        intent: &'a Value,
        carried: Option<(Carried<'a>, Carried<'a>)>,
    },
}

fn single_intent(target: &Value) -> Option<&Value> {
    match members(map_field(target, "intents")?).ok()? {
        [(_, intent)] => Some(intent),
        _ => None,
    }
}

/// Rule 4 steps 2 and 3, before the relation audit.
pub(super) fn structure<'a>(e: &'a Evidence<'_>) -> Result<Fields<'a>, ProviderRefusalV1> {
    // Step 1 first: a package whose envelope fails gets the audit's
    // `rejected` report, whatever its bound fields hold.
    if super::envelope(&e.package).is_err() {
        return Ok(Fields::Unread);
    }
    let Some(intent) = single_intent(&e.target) else {
        return Ok(Fields::Unread);
    };
    let embedded = map_field(intent, EMBEDDED);
    let package = map_field(&e.package, PACKAGE);
    // Step 2: a graph read refuses either field, whatever its value.
    if map_field(&e.configuration, "graphReads").is_some() {
        if embedded.is_some() {
            return Err(invalid(EMBEDDED, "semantic-bound-unexpected"));
        }
        if package.is_some() {
            return Err(invalid(PACKAGE, "semantic-bound-unexpected"));
        }
        return Ok(Fields::Graph);
    }
    // Step 3: each present field is well formed, and the two are paired.
    let embedded = checked(embedded, EMBEDDED)?;
    let package = checked(package, PACKAGE)?;
    let carried = match (embedded, package) {
        (Some(embedded), Some(package)) => Some((embedded, package)),
        (None, None) => None,
        (None, Some(_)) => return Err(invalid(EMBEDDED, "semantic-bound-missing")),
        (Some(_), None) => return Err(invalid(PACKAGE, "semantic-bound-missing")),
    };
    Ok(Fields::Bounded { intent, carried })
}

/// Rule 4 steps 5 to 9, on a package the relation audit accepted. It returns
/// the bound it recomputed (step 8) when both carried fields equal it, and
/// `None` when no bound was compared (a graph read, or a program outside the
/// domain that carries no field).
pub(super) fn decide(
    e: &Evidence<'_>,
    fields: Fields<'_>,
) -> Result<Option<SemanticBound>, ProviderRefusalV1> {
    let Fields::Bounded { intent, carried } = fields else {
        return Ok(None);
    };
    // Step 5: tariff support, embedded first.
    if let Some((embedded, package)) = carried {
        if embedded.tariff != AMBYTE_TARIFF_2 {
            return Err(unsupported(EMBEDDED, "unsupported-tariff"));
        }
        if package.tariff != AMBYTE_TARIFF_2 {
            return Err(unsupported(PACKAGE, "unsupported-tariff"));
        }
    }
    // Step 6: membership, with the one domain predicate.
    if bounded_read_domain(intent, &e.configuration, &e.core).is_err() {
        return match carried {
            Some(_) => Err(unsupported(PROGRAM, "semantic-bound-unsupported-construct")),
            None => Ok(None),
        };
    }
    // Step 7: presence.
    let Some((embedded, package)) = carried else {
        return Err(invalid(EMBEDDED, "semantic-bound-missing"));
    };
    // Step 8: the calculation.
    let computed = bounded_read_semantic_bound(embedded.tariff, intent, &e.configuration, &e.core)
        .map_err(|refused| {
            let code = match refused {
                SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow {
                    ..
                }) => "semantic-bound-overflow",
                SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice {
                    ..
                }) => "semantic-bound-missing-price",
                SemanticBoundRefusal::UnsupportedTariff => "unsupported-tariff",
                SemanticBoundRefusal::Unavailable(
                    SemanticBoundUnavailable::UnsupportedConstruct { .. },
                ) => "semantic-bound-unsupported-construct",
            };
            unsupported(PROGRAM, code)
        })?;
    // Step 9: the comparisons of the complete tagged value, embedded first.
    let equal =
        |carried: Carried<'_>| carried.tariff == computed.tariff && carried.units == computed.units;
    if !equal(embedded) {
        return Err(invalid(EMBEDDED, "semantic-bound-mismatch-embedded"));
    }
    if !equal(package) {
        return Err(invalid(PACKAGE, "semantic-bound-mismatch-package"));
    }
    Ok(Some(computed))
}
