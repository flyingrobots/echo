// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier's bound checks: ruling C008 Table 56's verification rows, as
//! amended by A1 (Table 56c).
//!
//! The verifier recomputes `U` from the package alone (C008 Table 51) and
//! refuses unless both the embedded `semanticBound` and the top-level
//! `semantic_bound` equal its result. It runs after the relation audit has
//! accepted the package, so the embedded Core, target IR and configuration
//! are the request's bound artifacts, whose identities the audit checked.
//! Order (Table 56): structure, tariff support (embedded, then top-level),
//! the computation, the comparisons (embedded, then top-level).

use echo_edict_semantic_bound::{
    bounded_read_semantic_bound, SemanticBound, SemanticBoundRefusal, SemanticBoundUnavailable,
};

use super::{map_field, members, Evidence, ProviderRefusalV1, Value};
use crate::ProviderRefusalKind;

const EMBEDDED: &str = "semanticBound";
const PACKAGE: &str = "semantic_bound";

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

/// The carried value's `tariff` and `units` when it is well formed (Table 55).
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

fn required<'a>(
    value: Option<&'a Value>,
    subject: &str,
) -> Result<(&'a str, u64), ProviderRefusalV1> {
    let value = value.ok_or_else(|| invalid(subject, "semantic-bound-missing"))?;
    well_formed(value).ok_or_else(|| invalid(subject, "semantic-bound-malformed"))
}

pub(super) fn check(e: &Evidence<'_>) -> Result<(), ProviderRefusalV1> {
    let package_field = map_field(&e.package, PACKAGE);
    let intent = members(map_field(&e.target, "intents").unwrap_or(&Value::Null))
        .ok()
        .and_then(|entries| match entries {
            [(_, intent)] => Some(intent),
            _ => None,
        })
        .ok_or_else(|| invalid(EMBEDDED, "semantic-bound-malformed"))?;
    let embedded_field = map_field(intent, EMBEDDED);
    if map_field(&e.configuration, "graphReads").is_some() {
        // A1: a graph-read package carries neither field.
        if package_field.is_some() {
            return Err(invalid(PACKAGE, "semantic-bound-unexpected"));
        }
        if embedded_field.is_some() {
            return Err(invalid(EMBEDDED, "semantic-bound-unexpected"));
        }
        return Ok(());
    }
    let package = required(package_field, PACKAGE)?;
    let embedded = required(embedded_field, EMBEDDED)?;
    let compute =
        |tariff: &str| bounded_read_semantic_bound(tariff, intent, &e.configuration, &e.core);
    let unsupported_tariff = |subject: &str| {
        refusal(
            ProviderRefusalKind::UnsupportedSemantics,
            subject,
            "unsupported-tariff",
        )
    };
    let result = compute(embedded.0);
    if result == Err(SemanticBoundRefusal::UnsupportedTariff) {
        return Err(unsupported_tariff(EMBEDDED));
    }
    if compute(package.0) == Err(SemanticBoundRefusal::UnsupportedTariff) {
        return Err(unsupported_tariff(PACKAGE));
    }
    let computed: SemanticBound = result.map_err(|refused| {
        let code = match refused {
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::Overflow { .. }) => {
                "semantic-bound-overflow"
            }
            SemanticBoundRefusal::Unavailable(SemanticBoundUnavailable::MissingPrice {
                ..
            }) => "semantic-bound-missing-price",
            _ => "semantic-bound-unsupported-construct",
        };
        refusal(ProviderRefusalKind::UnsupportedSemantics, "program", code)
    })?;
    let equal = |(tariff, units): (&str, u64)| tariff == computed.tariff && units == computed.units;
    if !equal(embedded) {
        return Err(invalid(EMBEDDED, "semantic-bound-mismatch-embedded"));
    }
    if !equal(package) {
        return Err(invalid(PACKAGE, "semantic-bound-mismatch-package"));
    }
    Ok(())
}
