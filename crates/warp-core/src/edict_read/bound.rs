// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The bound fields of a bounded-read package: ruling C015 rule 4, steps 2
//! and 3, as the standalone decoder and installation see them.
//!
//! Both boundaries see the embedded `semanticBound` of the target IR intent
//! and the package's top-level `semantic_bound`. This module classifies them;
//! each boundary maps a [`FieldFault`] to its own refusal (the standalone
//! decoder's `InvalidArtifact`, installation's `InvalidStructure`) and runs
//! the later steps itself.

use echo_edict_canonical::CanonicalValueV1 as Value;

/// The target IR intent field (C008, "In the target IR").
pub(crate) const EMBEDDED: &str = "semanticBound";
/// The package field (C008, "In the package").
pub(crate) const PACKAGE: &str = "semantic_bound";

/// Which field a fault or a refusal names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    /// `semanticBound` in the embedded target IR intent.
    Embedded,
    /// The package's `semantic_bound`.
    Package,
}

/// A refusal of steps 2 and 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldFault {
    /// Step 2: a graph-read configuration carries this field.
    Unexpected(Field),
    /// Step 3: this field is present and malformed.
    Malformed(Field),
    /// Step 3: the other field is present and this one is absent.
    Missing(Field),
}

/// A well-formed carried bound (C008 Table 55).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Carried {
    /// The tariff identifier.
    pub tariff: String,
    /// `U` in that tariff's units.
    pub units: u64,
}

/// Both fields, well formed, when present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CarriedPair {
    /// The embedded `semanticBound`.
    pub embedded: Carried,
    /// The package's `semantic_bound`.
    pub package: Carried,
}

fn entry<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find(|(name, _)| matches!(name, Value::Text(name) if name == key))
        .map(|(_, value)| value)
}

/// The value when it is exactly a nonempty `tariff` text and unsigned 64-bit
/// `units`.
fn well_formed(value: &Value) -> Option<Carried> {
    let Value::Map(entries) = value else {
        return None;
    };
    let mut tariff = None;
    let mut units = None;
    for (key, value) in entries {
        match (key, value) {
            (Value::Text(key), Value::Text(text)) if key == "tariff" && tariff.is_none() => {
                tariff = Some(text.clone());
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

/// Steps 2 and 3 on `package` (the decoded package map) and `intent` (its
/// embedded target IR intent). Returns the paired fields, or `None` when
/// neither is present.
pub(crate) fn structure(
    package: &Value,
    intent: &Value,
    graph_reads: bool,
) -> Result<Option<CarriedPair>, FieldFault> {
    let embedded = entry(intent, EMBEDDED);
    let top_level = entry(package, PACKAGE);
    if graph_reads {
        if embedded.is_some() {
            return Err(FieldFault::Unexpected(Field::Embedded));
        }
        if top_level.is_some() {
            return Err(FieldFault::Unexpected(Field::Package));
        }
        return Ok(None);
    }
    let embedded = embedded
        .map(|value| well_formed(value).ok_or(FieldFault::Malformed(Field::Embedded)))
        .transpose()?;
    let package = top_level
        .map(|value| well_formed(value).ok_or(FieldFault::Malformed(Field::Package)))
        .transpose()?;
    match (embedded, package) {
        (Some(embedded), Some(package)) => Ok(Some(CarriedPair { embedded, package })),
        (None, None) => Ok(None),
        (None, Some(_)) => Err(FieldFault::Missing(Field::Embedded)),
        (Some(_), None) => Err(FieldFault::Missing(Field::Package)),
    }
}
