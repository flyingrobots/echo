// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the shared value representation of `edict.core-cost/v2`.
//!
//! Scalars are held inline. An `Option` is absent or a presence around one
//! shared item. Byte strings, lists, records and variants are
//! immutable and reference-counted, so a clone is one reference-count update
//! whatever the value's size: reading a local, field, element or fold state
//! never copies. Record keys and variant labels borrow the program's own text.
//! Conversion to and from canonical values is the only full-size walk, and
//! happens only at the intent's input and output.
use super::super::{
    evaluate::{Meter, VALUE_CELL_BYTES},
    model::RuntimeType,
    EvaluationError as Error,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// One immutable runtime value; `clone` is O(1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared<'p> {
    Bool(bool),
    Integer(i128),
    Bytes(Rc<[u8]>),
    List(Rc<[Shared<'p>]>),
    Record(Rc<[(&'p str, Shared<'p>)]>),
    Variant(Rc<Tagged<'p>>),
    /// An absent `Option`.
    Absent,
    /// A present `Option` around its shared item.
    Present(Rc<Shared<'p>>),
}

/// A closed-union value: its type identity, case and optional payload.
#[derive(Debug, PartialEq, Eq)]
pub struct Tagged<'p> {
    pub identity: &'p str,
    pub case: &'p str,
    pub payload: Option<Shared<'p>>,
}

/// Portable size in 64-byte value cells and bytes, as the schedule counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub cells: u64,
    pub bytes: u64,
}

/// Fixed cell and metadata units of the schedule.
pub(super) const CELL: Size = Size {
    cells: 1,
    bytes: 64,
};
/// A variant's header beyond its payload: six cells and 399 bytes, plus the
/// identity and case text.
const VARIANT_HEADER_CELLS: u64 = 6;
const VARIANT_HEADER_BYTES: u64 = 399;

impl Size {
    pub(super) fn plus(self, other: Self) -> Result<Self, Error> {
        Ok(Self {
            cells: self
                .cells
                .checked_add(other.cells)
                .ok_or(Error::StepBudgetExceeded)?,
            bytes: self
                .bytes
                .checked_add(other.bytes)
                .ok_or(Error::AllocationBudgetExceeded)?,
        })
    }

    /// A record field slot: one cell plus 64 bytes and the key text.
    pub(super) fn field(self, key: &str) -> Result<Self, Error> {
        self.plus(Size {
            cells: 1,
            bytes: 64_u64
                .checked_add(length(key.len())?)
                .ok_or(Error::AllocationBudgetExceeded)?,
        })
    }

    /// A variant header around `payload`.
    pub(super) fn variant(payload: Self, identity: &str, case: &str) -> Result<Self, Error> {
        payload.plus(Size {
            cells: VARIANT_HEADER_CELLS,
            bytes: VARIANT_HEADER_BYTES
                .checked_add(length(identity.len())?)
                .and_then(|n| n.checked_add(length(case.len()).ok()?))
                .ok_or(Error::AllocationBudgetExceeded)?,
        })
    }

    /// A list shell holding `items` shared references.
    pub(super) fn list_shell(items: usize) -> Result<Self, Error> {
        let items = length(items)?;
        CELL.plus(Size {
            cells: items,
            bytes: items
                .checked_mul(64)
                .ok_or(Error::AllocationBudgetExceeded)?,
        })
    }
}

pub(super) fn length(value: usize) -> Result<u64, Error> {
    u64::try_from(value).map_err(|_| Error::AllocationBudgetExceeded)
}

impl Shared<'_> {
    /// The value's full (logical) size, as a comparison or the intent
    /// boundary sees it: every shared child counted once per reference.
    /// Shared children make the logical size exponential in construction
    /// work, so each distinct node is sized once and remembered by identity;
    /// the work is proportional to the distinct nodes, which construction
    /// already paid for, and an oversized total refuses by checked addition.
    pub fn full_size(&self) -> Result<Size, Error> {
        self.sized(&mut BTreeMap::new(), &mut 0)
    }

    /// `full_size` and the number of values the walk visited.
    #[cfg(any(test, feature = "meter_inspection"))]
    pub fn full_size_visits(&self) -> (Result<Size, Error>, u64) {
        let mut visits = 0;
        (self.sized(&mut BTreeMap::new(), &mut visits), visits)
    }

    fn sized(&self, known: &mut BTreeMap<usize, Size>, visits: &mut u64) -> Result<Size, Error> {
        *visits = visits.saturating_add(1);
        let node = self.node();
        if let Some(size) = node.and_then(|node| known.get(&node)) {
            return Ok(*size);
        }
        let size = match self {
            // Absence is one cell; a presence is one cell plus its item.
            Self::Bool(_) | Self::Integer(_) | Self::Absent => CELL,
            Self::Bytes(bytes) => CELL.plus(Size {
                cells: 0,
                bytes: length(bytes.len())?,
            })?,
            Self::List(items) => items
                .iter()
                .try_fold(CELL, |total, item| total.plus(item.sized(known, visits)?))?,
            Self::Record(fields) => fields.iter().try_fold(CELL, |total, (key, value)| {
                total.plus(value.sized(known, visits)?)?.field(key)
            })?,
            Self::Present(item) => CELL.plus(item.sized(known, visits)?)?,
            Self::Variant(tagged) => {
                let payload = match &tagged.payload {
                    Some(payload) => payload.sized(known, visits)?,
                    None => CELL,
                };
                Size::variant(payload, tagged.identity, tagged.case)?
            }
        };
        if let Some(node) = node {
            known.insert(node, size);
        }
        Ok(size)
    }

    /// The identity of this value's shared allocation, for a composite.
    /// Equal identities are the same immutable node, so anything computed
    /// from the node alone may be reused.
    fn node(&self) -> Option<usize> {
        match self {
            Self::List(items) => Some(Rc::as_ptr(items).cast::<()>() as usize),
            Self::Record(fields) => Some(Rc::as_ptr(fields).cast::<()>() as usize),
            Self::Variant(tagged) => Some(Rc::as_ptr(tagged).cast::<()>() as usize),
            Self::Present(item) => Some(Rc::as_ptr(item).cast::<()>() as usize),
            Self::Bool(_) | Self::Integer(_) | Self::Bytes(_) | Self::Absent => None,
        }
    }
}

impl Shared<'_> {
    /// The canonical value this one stands for, in the representation the
    /// copying evaluator would hold: a record keeps its own field order, a
    /// variant is `{ type, case, payload? }` and an `Option` is `null` or a
    /// one-item array. Effect steps take canonical values; this conversion is
    /// the boundary work they already charge as an input.
    /// Charges `meter` exactly what `meter.charge(&self.to_value(), depth)`
    /// charges, in the same order, without materializing the canonical
    /// value. A value that shares one child many times is charged for every
    /// copy before any copy is made.
    pub fn charge_canonical(&self, meter: &mut Meter, depth: usize) -> Result<(), Error> {
        meter.step(depth)?;
        meter.allocate(VALUE_CELL_BYTES)?;
        let text = |meter: &mut Meter, text: &str| {
            meter.step(depth + 1)?;
            meter.allocate(VALUE_CELL_BYTES)?;
            meter.allocate(text.len() as u64)
        };
        match self {
            Self::Bool(_) | Self::Integer(_) | Self::Absent => Ok(()),
            Self::Bytes(bytes) => meter.allocate(bytes.len() as u64),
            Self::List(items) => items
                .iter()
                .try_for_each(|item| item.charge_canonical(meter, depth + 1)),
            Self::Record(fields) => fields.iter().try_for_each(|(key, value)| {
                text(meter, key)?;
                value.charge_canonical(meter, depth + 1)
            }),
            Self::Variant(tagged) => {
                text(meter, "type")?;
                text(meter, tagged.identity)?;
                text(meter, "case")?;
                text(meter, tagged.case)?;
                if let Some(payload) = &tagged.payload {
                    text(meter, "payload")?;
                    payload.charge_canonical(meter, depth + 1)?;
                }
                Ok(())
            }
            Self::Present(item) => item.charge_canonical(meter, depth + 1),
        }
    }

    /// Validates this value against `ty` exactly as
    /// `evaluate::validate` validates its canonical form: the same steps at
    /// the same depths, in the same order, and the same refusals, without
    /// materializing it.
    pub fn validate(&self, ty: &RuntimeType, meter: &mut Meter, depth: usize) -> Result<(), Error> {
        meter.step(depth)?;
        // One arm per type constructor and no wildcard over types: a
        // constructor without a rule here is a compile error.
        match ty.representation() {
            RuntimeType::Variant { identity, cases } => {
                meter.step(depth + 1)?;
                meter.step(depth + 1)?;
                let Self::Variant(tagged) = self else {
                    return Err(Error::InvalidArtifact);
                };
                if tagged.identity != identity {
                    return Err(Error::InvalidArtifact);
                }
                match (
                    cases.get(tagged.case).ok_or(Error::InvalidArtifact)?,
                    &tagged.payload,
                ) {
                    (Some(ty), Some(payload)) => payload.validate(ty, meter, depth + 1),
                    (None, None) => Ok(()),
                    _ => Err(Error::InvalidArtifact),
                }
            }
            RuntimeType::Option(item) => match self {
                Self::Absent => Ok(()),
                Self::Present(value) => value.validate(item, meter, depth + 1),
                _ => Err(Error::InvalidArtifact),
            },
            RuntimeType::Bool => match self {
                Self::Bool(_) => Ok(()),
                _ => Err(Error::InvalidArtifact),
            },
            RuntimeType::Unsigned(max) => match self {
                Self::Integer(value) if *value >= 0 && *value <= i128::from(*max) => Ok(()),
                _ => Err(Error::InvalidArtifact),
            },
            RuntimeType::Bytes { min, max } => match self {
                Self::Bytes(bytes)
                    if (bytes.len() as u64) >= *min && (bytes.len() as u64) <= *max =>
                {
                    Ok(())
                }
                _ => Err(Error::InvalidArtifact),
            },
            RuntimeType::List { item, max } => match self {
                Self::List(items) if items.len() as u64 <= *max => {
                    let item = item.as_deref().ok_or(Error::InvalidArtifact)?;
                    items
                        .iter()
                        .try_for_each(|value| value.validate(item, meter, depth + 1))
                }
                _ => Err(Error::InvalidArtifact),
            },
            RuntimeType::Record(types) => match self {
                Self::Record(fields) if fields.len() == types.len() => {
                    for (name, ty) in types.iter() {
                        let value = fields
                            .iter()
                            .find_map(|(key, value)| (*key == name).then_some(value))
                            .ok_or(Error::InvalidArtifact)?;
                        value.validate(ty, meter, depth + 1)?;
                    }
                    Ok(())
                }
                _ => Err(Error::InvalidArtifact),
            },
            // `representation` strips every nominal wrapper.
            RuntimeType::Nominal(..) => Err(Error::InvalidArtifact),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Bool(value) => Value::Bool(*value),
            Self::Integer(value) => Value::Integer(*value),
            Self::Bytes(bytes) => Value::Bytes(bytes.to_vec()),
            Self::List(items) => Value::Array(items.iter().map(Self::to_value).collect()),
            Self::Record(fields) => Value::Map(
                fields
                    .iter()
                    .map(|(key, value)| (Value::Text((*key).into()), value.to_value()))
                    .collect(),
            ),
            Self::Variant(tagged) => {
                let mut entries = vec![
                    (
                        Value::Text("type".into()),
                        Value::Text(tagged.identity.into()),
                    ),
                    (Value::Text("case".into()), Value::Text(tagged.case.into())),
                ];
                if let Some(payload) = &tagged.payload {
                    entries.push((Value::Text("payload".into()), payload.to_value()));
                }
                Value::Map(entries)
            }
            Self::Absent => Value::Null,
            Self::Present(item) => Value::Array(vec![item.to_value()]),
        }
    }
}

/// Validates a canonical input against its type while sharing it. Keys and
/// labels are taken from the type, which outlives the evaluation.
pub fn from_canonical<'p>(
    value: &Value,
    ty: &'p RuntimeType,
    depth: usize,
) -> Result<Shared<'p>, Error> {
    if depth > super::super::model::MAX_DEPTH {
        return Err(Error::UnsupportedProgram);
    }
    // One arm per type constructor and no wildcard over types.
    match ty.representation() {
        RuntimeType::Bool => match value {
            Value::Bool(value) => Ok(Shared::Bool(*value)),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Unsigned(max) => match value {
            Value::Integer(value) if *value >= 0 && *value <= i128::from(*max) => {
                Ok(Shared::Integer(*value))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Bytes { min, max } => match value {
            Value::Bytes(bytes) if (*min..=*max).contains(&length(bytes.len())?) => {
                Ok(Shared::Bytes(Rc::from(bytes.as_slice())))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Option(item) => match value {
            Value::Null => Ok(Shared::Absent),
            Value::Array(items) => match items.as_slice() {
                [value] => Ok(Shared::Present(Rc::new(from_canonical(
                    value,
                    item,
                    depth + 1,
                )?))),
                _ => Err(Error::InvalidArtifact),
            },
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::List { item, max } => match value {
            Value::Array(items) if length(items.len())? <= *max => {
                let item = item.as_deref().ok_or(Error::InvalidArtifact)?;
                let items = items
                    .iter()
                    .map(|value| from_canonical(value, item, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Shared::List(Rc::from(items)))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Record(types) => match value {
            Value::Map(entries) if entries.len() == types.len() => {
                let fields = types
                    .iter()
                    .map(|(name, ty)| {
                        let value = super::super::values::field(value, name)?;
                        Ok((name.as_str(), from_canonical(value, ty, depth + 1)?))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                Ok(Shared::Record(Rc::from(fields)))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Variant { identity, cases } => {
            let Value::Map(_) = value else {
                return Err(Error::InvalidArtifact);
            };
            let case = super::super::values::text_field(value, "case")?;
            if super::super::values::text_field(value, "type")? != identity {
                return Err(Error::InvalidArtifact);
            }
            let (case, payload_type) = cases.get_key_value(case).ok_or(Error::InvalidArtifact)?;
            let payload = if let Some(ty) = payload_type {
                super::super::values::exact_fields(value, &["type", "case", "payload"])?;
                let payload = super::super::values::field(value, "payload")?;
                Some(from_canonical(payload, ty, depth + 1)?)
            } else {
                super::super::values::exact_fields(value, &["type", "case"])?;
                None
            };
            Ok(Shared::Variant(Rc::new(Tagged {
                identity,
                case,
                payload,
            })))
        }
        // `representation` strips every nominal wrapper.
        RuntimeType::Nominal(..) => Err(Error::InvalidArtifact),
    }
}

/// The `full_size` of the shared value `from_canonical` would build from
/// `value`, computed without building it, and refusing exactly what that
/// conversion refuses. The intent boundary admits this size before the
/// conversion allocates anything.
pub fn canonical_size(value: &Value, ty: &RuntimeType, depth: usize) -> Result<Size, Error> {
    if depth > super::super::model::MAX_DEPTH {
        return Err(Error::UnsupportedProgram);
    }
    // One arm per type constructor and no wildcard over types.
    match ty.representation() {
        RuntimeType::Bool => match value {
            Value::Bool(_) => Ok(CELL),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Unsigned(max) => match value {
            Value::Integer(value) if *value >= 0 && *value <= i128::from(*max) => Ok(CELL),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Bytes { min, max } => match value {
            Value::Bytes(bytes) if (*min..=*max).contains(&length(bytes.len())?) => {
                CELL.plus(Size {
                    cells: 0,
                    bytes: length(bytes.len())?,
                })
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Option(item) => match value {
            Value::Null => Ok(CELL),
            Value::Array(items) => match items.as_slice() {
                [value] => CELL.plus(canonical_size(value, item, depth + 1)?),
                _ => Err(Error::InvalidArtifact),
            },
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::List { item, max } => match value {
            Value::Array(items) if length(items.len())? <= *max => {
                let item = item.as_deref().ok_or(Error::InvalidArtifact)?;
                items.iter().try_fold(CELL, |total, value| {
                    total.plus(canonical_size(value, item, depth + 1)?)
                })
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Record(types) => match value {
            Value::Map(entries) if entries.len() == types.len() => {
                types.iter().try_fold(CELL, |total, (name, ty)| {
                    let value = super::super::values::field(value, name)?;
                    total
                        .plus(canonical_size(value, ty, depth + 1)?)?
                        .field(name)
                })
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Variant { identity, cases } => {
            let Value::Map(_) = value else {
                return Err(Error::InvalidArtifact);
            };
            let case = super::super::values::text_field(value, "case")?;
            if super::super::values::text_field(value, "type")? != identity {
                return Err(Error::InvalidArtifact);
            }
            let (case, payload_type) = cases.get_key_value(case).ok_or(Error::InvalidArtifact)?;
            let payload = if let Some(ty) = payload_type {
                super::super::values::exact_fields(value, &["type", "case", "payload"])?;
                let payload = super::super::values::field(value, "payload")?;
                Some(canonical_size(payload, ty, depth + 1)?)
            } else {
                super::super::values::exact_fields(value, &["type", "case"])?;
                None
            };
            Size::variant(payload.unwrap_or(CELL), identity, case)
        }
        // `representation` strips every nominal wrapper.
        RuntimeType::Nominal(..) => Err(Error::InvalidArtifact),
    }
}

/// Validates a result against its type while materializing it canonically.
pub fn to_canonical(value: &Shared<'_>, ty: &RuntimeType, depth: usize) -> Result<Value, Error> {
    if depth > super::super::model::MAX_DEPTH {
        return Err(Error::UnsupportedProgram);
    }
    // One arm per type constructor and no wildcard over types.
    match ty.representation() {
        RuntimeType::Bool => match value {
            Shared::Bool(value) => Ok(Value::Bool(*value)),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Unsigned(max) => match value {
            Shared::Integer(value) if *value >= 0 && *value <= i128::from(*max) => {
                Ok(Value::Integer(*value))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Bytes { min, max } => match value {
            Shared::Bytes(bytes) if (*min..=*max).contains(&length(bytes.len())?) => {
                Ok(Value::Bytes(bytes.to_vec()))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Option(item) => match value {
            Shared::Absent => Ok(Value::Null),
            Shared::Present(value) => Ok(Value::Array(vec![to_canonical(value, item, depth + 1)?])),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::List { item, max } => match value {
            Shared::List(items) if length(items.len())? <= *max => {
                let item = item.as_deref().ok_or(Error::InvalidArtifact)?;
                Ok(Value::Array(
                    items
                        .iter()
                        .map(|value| to_canonical(value, item, depth + 1))
                        .collect::<Result<_, _>>()?,
                ))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Record(types) => match value {
            Shared::Record(fields) if fields.len() == types.len() => {
                let entries = types
                    .iter()
                    .map(|(name, ty)| {
                        let value = fields
                            .iter()
                            .find_map(|(key, value)| (*key == name).then_some(value))
                            .ok_or(Error::InvalidArtifact)?;
                        Ok((
                            Value::Text(name.clone()),
                            to_canonical(value, ty, depth + 1)?,
                        ))
                    })
                    .collect::<Result<_, Error>>()?;
                Ok(Value::Map(entries))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Variant { identity, cases } => match value {
            Shared::Variant(tagged) if tagged.identity == identity => {
                let payload_type = cases.get(tagged.case).ok_or(Error::InvalidArtifact)?;
                let mut entries = vec![
                    (Value::Text("type".into()), Value::Text(identity.clone())),
                    (Value::Text("case".into()), Value::Text(tagged.case.into())),
                ];
                match (payload_type, &tagged.payload) {
                    (Some(ty), Some(payload)) => entries.push((
                        Value::Text("payload".into()),
                        to_canonical(payload, ty, depth + 1)?,
                    )),
                    (None, None) => {}
                    _ => return Err(Error::InvalidArtifact),
                }
                Ok(Value::Map(entries))
            }
            _ => Err(Error::InvalidArtifact),
        },
        // `representation` strips every nominal wrapper.
        RuntimeType::Nominal(..) => Err(Error::InvalidArtifact),
    }
}

/// Whether `to_canonical(value, ty, depth)` would succeed, with the same
/// refusal, without materializing anything. A type check is not priced by
/// the schedule, so it must not do work proportional to the logical size:
/// each (node, type, depth) that has conformed is remembered by identity,
/// and the walk is proportional to the distinct nodes construction paid for.
pub fn conforms(value: &Shared<'_>, ty: &RuntimeType, depth: usize) -> Result<(), Error> {
    conforms_once(value, ty, depth, &mut BTreeSet::new(), &mut 0)
}

/// `conforms` and the number of values the walk visited.
#[cfg(test)]
pub fn conforms_visits(value: &Shared<'_>, ty: &RuntimeType) -> (Result<(), Error>, u64) {
    let mut visits = 0;
    (
        conforms_once(value, ty, 0, &mut BTreeSet::new(), &mut visits),
        visits,
    )
}

fn conforms_once(
    value: &Shared<'_>,
    ty: &RuntimeType,
    depth: usize,
    known: &mut BTreeSet<(usize, usize, usize)>,
    visits: &mut u64,
) -> Result<(), Error> {
    *visits = visits.saturating_add(1);
    if depth > super::super::model::MAX_DEPTH {
        return Err(Error::UnsupportedProgram);
    }
    let key = value
        .node()
        .map(|node| (node, std::ptr::from_ref(ty) as usize, depth));
    if key.is_some_and(|key| known.contains(&key)) {
        return Ok(());
    }
    // One arm per type constructor and no wildcard over types.
    match ty.representation() {
        RuntimeType::Bool => match value {
            Shared::Bool(_) => Ok(()),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Unsigned(max) => match value {
            Shared::Integer(value) if *value >= 0 && *value <= i128::from(*max) => Ok(()),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Bytes { min, max } => match value {
            Shared::Bytes(bytes) if (*min..=*max).contains(&length(bytes.len())?) => Ok(()),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Option(item) => match value {
            Shared::Absent => Ok(()),
            Shared::Present(value) => conforms_once(value, item, depth + 1, known, visits),
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::List { item, max } => match value {
            Shared::List(items) if length(items.len())? <= *max => {
                let item = item.as_deref().ok_or(Error::InvalidArtifact)?;
                items
                    .iter()
                    .try_for_each(|value| conforms_once(value, item, depth + 1, known, visits))
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Record(types) => match value {
            Shared::Record(fields) if fields.len() == types.len() => {
                types.iter().try_for_each(|(name, ty)| {
                    let value = fields
                        .iter()
                        .find_map(|(key, value)| (*key == name).then_some(value))
                        .ok_or(Error::InvalidArtifact)?;
                    conforms_once(value, ty, depth + 1, known, visits)
                })
            }
            _ => Err(Error::InvalidArtifact),
        },
        RuntimeType::Variant { identity, cases } => match value {
            Shared::Variant(tagged) if tagged.identity == identity => {
                match (
                    cases.get(tagged.case).ok_or(Error::InvalidArtifact)?,
                    &tagged.payload,
                ) {
                    (Some(ty), Some(payload)) => {
                        conforms_once(payload, ty, depth + 1, known, visits)
                    }
                    (None, None) => Ok(()),
                    _ => Err(Error::InvalidArtifact),
                }
            }
            _ => Err(Error::InvalidArtifact),
        },
        // `representation` strips every nominal wrapper.
        RuntimeType::Nominal(..) => Err(Error::InvalidArtifact),
    }?;
    if let Some(key) = key {
        known.insert(key);
    }
    Ok(())
}

#[cfg(test)]
mod charge_tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]
    use super::{Shared, Tagged};
    use crate::{evaluate::Meter, EvaluationError, EvaluationLimits};
    use std::rc::Rc;

    const LIMITS: EvaluationLimits = EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 20,
        max_output_bytes: 1 << 20,
    };

    /// Every shape, with one byte buffer shared by several fields.
    fn witness() -> Shared<'static> {
        let shared = Shared::Bytes(Rc::from(&[7_u8; 40][..]));
        let variant = Shared::Variant(Rc::new(Tagged {
            identity: "pkg@1.Choice",
            case: "some",
            payload: Some(shared.clone()),
        }));
        let empty = Shared::Variant(Rc::new(Tagged {
            identity: "pkg@1.Choice",
            case: "none",
            payload: None,
        }));
        Shared::Record(Rc::from(vec![
            ("a", shared.clone()),
            ("bb", Shared::List(Rc::from(vec![shared.clone(), shared]))),
            ("c", variant),
            ("d", empty),
            ("e", Shared::Present(Rc::new(Shared::Integer(3)))),
            ("f", Shared::Absent),
            ("g", Shared::Bool(true)),
        ]))
    }

    #[test]
    fn canonical_charge_equals_the_charge_of_the_materialized_value() {
        let value = witness();
        let mut materialized = Meter::new(LIMITS);
        materialized.charge(&value.to_value(), 0).unwrap();
        let mut shared = Meter::new(LIMITS);
        value.charge_canonical(&mut shared, 0).unwrap();
        assert_eq!(shared.usage(), materialized.usage());
    }

    #[test]
    fn canonical_charge_refuses_where_the_materialized_charge_refuses() {
        let value = witness();
        let mut full = Meter::new(LIMITS);
        full.charge(&value.to_value(), 0).unwrap();
        let (steps, bytes) = full.usage();
        for (limits, refusal) in [
            (
                EvaluationLimits {
                    max_steps: steps - 1,
                    ..LIMITS
                },
                EvaluationError::StepBudgetExceeded,
            ),
            (
                EvaluationLimits {
                    max_allocated_bytes: bytes - 1,
                    ..LIMITS
                },
                EvaluationError::AllocationBudgetExceeded,
            ),
        ] {
            let mut materialized = Meter::new(limits);
            let mut shared = Meter::new(limits);
            assert_eq!(
                materialized.charge(&value.to_value(), 0),
                Err(refusal.clone())
            );
            assert_eq!(value.charge_canonical(&mut shared, 0), Err(refusal));
        }
    }

    /// A canonical input of every shape, and its type.
    fn input() -> (
        echo_edict_canonical::CanonicalValueV1,
        crate::model::RuntimeType,
    ) {
        use crate::model::RuntimeType as T;
        use echo_edict_canonical::CanonicalValueV1 as V;
        use std::collections::BTreeMap;
        let text = |value: &str| V::Text(value.into());
        let ty = T::Record(
            vec![
                (
                    "items".into(),
                    T::List {
                        item: Some(std::sync::Arc::new(T::Bytes { min: 0, max: 64 })),
                        max: 4,
                    },
                ),
                ("count".into(), T::Unsigned(255)),
                ("flag".into(), T::Bool),
                (
                    "maybe".into(),
                    T::Option(std::sync::Arc::new(T::Unsigned(9))),
                ),
                (
                    "choice".into(),
                    T::Variant {
                        identity: "pkg@1.Choice".into(),
                        cases: BTreeMap::from([
                            ("some".into(), Some(T::Bytes { min: 0, max: 8 })),
                            ("none".into(), None),
                        ])
                        .into(),
                    },
                ),
            ]
            .into(),
        );
        let value = V::Map(vec![
            (text("flag"), V::Bool(true)),
            (text("count"), V::Integer(7)),
            (
                text("items"),
                V::Array(vec![V::Bytes(vec![1; 40]), V::Bytes(vec![])]),
            ),
            (text("maybe"), V::Array(vec![V::Integer(3)])),
            (
                text("choice"),
                V::Map(vec![
                    (text("type"), text("pkg@1.Choice")),
                    (text("case"), text("some")),
                    (text("payload"), V::Bytes(vec![2; 5])),
                ]),
            ),
        ]);
        (value, ty)
    }

    #[test]
    fn canonical_size_equals_the_size_of_the_converted_value() {
        let (value, ty) = input();
        let converted = super::from_canonical(&value, &ty, 0).unwrap();
        assert_eq!(
            super::canonical_size(&value, &ty, 0).unwrap(),
            converted.full_size().unwrap()
        );
    }

    /// One byte or one step under the input's boundary charge refuses the
    /// input as over budget. This pins the outcome only: the refusal
    /// precedes the conversion's allocations, which only a counting
    /// allocator could observe.
    #[test]
    fn an_input_over_the_boundary_budget_is_refused_before_conversion() {
        use crate::shared_reads::Evaluator;
        use std::collections::BTreeMap;
        let (value, ty) = input();
        let size = super::canonical_size(&value, &ty, 0).unwrap();
        let (steps, bytes) = (size.cells * 2, size.bytes);
        let helpers = BTreeMap::new();
        for (limits, refusal) in [
            (
                EvaluationLimits {
                    max_steps: steps - 1,
                    ..LIMITS
                },
                EvaluationError::StepBudgetExceeded,
            ),
            (
                EvaluationLimits {
                    max_allocated_bytes: bytes - 1,
                    ..LIMITS
                },
                EvaluationError::AllocationBudgetExceeded,
            ),
        ] {
            let mut meter = Meter::new(limits);
            let mut evaluator = Evaluator {
                helpers: &helpers,
                meter: &mut meter,
            };
            assert_eq!(evaluator.input(&value, &ty).err(), Some(refusal));
        }
        let mut meter = Meter::new(LIMITS);
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        assert!(evaluator.input(&value, &ty).is_ok());
        assert_eq!(meter.usage(), (steps, bytes));
    }

    /// The type of `witness()`.
    fn witness_type() -> crate::model::RuntimeType {
        use crate::model::RuntimeType as T;
        use std::collections::BTreeMap;
        let bytes = T::Bytes { min: 0, max: 64 };
        let choice = T::Variant {
            identity: "pkg@1.Choice".into(),
            cases: BTreeMap::from([("some".into(), Some(bytes.clone())), ("none".into(), None)])
                .into(),
        };
        T::Record(
            vec![
                ("a".into(), bytes.clone()),
                (
                    "bb".into(),
                    T::List {
                        item: Some(std::sync::Arc::new(bytes)),
                        max: 2,
                    },
                ),
                ("c".into(), choice.clone()),
                ("d".into(), choice),
                ("e".into(), T::Option(std::sync::Arc::new(T::Unsigned(9)))),
                ("f".into(), T::Option(std::sync::Arc::new(T::Unsigned(9)))),
                ("g".into(), T::Bool),
            ]
            .into(),
        )
    }

    /// A guide that shares one payload four times is validated in place
    /// with exactly the steps validating its canonical copy takes, conforms
    /// exactly when `to_canonical` succeeds, and one byte short of its copy
    /// charge is refused before any copy is made. These pin charges and
    /// outcomes; the ordering itself needs a counting allocator.
    #[test]
    fn a_shared_guide_is_validated_and_charged_as_its_canonical_copy() {
        let value = witness();
        let ty = witness_type();
        let mut canonical = Meter::new(LIMITS);
        crate::evaluate::validate(&value.to_value(), &ty, &mut canonical, 0).unwrap();
        let mut shared = Meter::new(LIMITS);
        value.validate(&ty, &mut shared, 0).unwrap();
        assert_eq!(shared.usage(), canonical.usage());
        assert!(super::conforms(&value, &ty, 0).is_ok());
        assert!(super::to_canonical(&value, &ty, 0).is_ok());
        let narrower = crate::model::RuntimeType::Bool;
        assert_eq!(
            super::conforms(&value, &narrower, 0),
            super::to_canonical(&value, &narrower, 0).map(|_| ())
        );
        let mut full = Meter::new(LIMITS);
        full.charge(&value.to_value(), 0).unwrap();
        let short = EvaluationLimits {
            max_allocated_bytes: full.usage().1 - 1,
            ..LIMITS
        };
        assert_eq!(
            value.charge_canonical(&mut Meter::new(short), 0),
            Err(EvaluationError::AllocationBudgetExceeded)
        );
    }

    /// `x0` is one byte; `x(i)` is a list holding `x(i-1)` twice. Its
    /// logical size doubles at each level while it is built from `depth`
    /// small shells, and its type nests `depth` lists of at most two.
    fn doubling(depth: u32) -> (Shared<'static>, crate::model::RuntimeType) {
        use crate::model::RuntimeType as T;
        let mut value = Shared::Bytes(Rc::from(&[1_u8][..]));
        let mut ty = T::Bytes { min: 1, max: 1 };
        for _ in 0..depth {
            value = Shared::List(Rc::from(vec![value.clone(), value]));
            ty = T::List {
                item: Some(std::sync::Arc::new(ty)),
                max: 2,
            };
        }
        (value, ty)
    }

    /// Sizing a value built by doubling visits each distinct node once per
    /// reference to it (two per level, plus the leaf), not every logical
    /// occurrence, and still returns the logical size: 2^(d+1) - 1 cells and
    /// 65 * 2^d + 64 * (2^d - 1) bytes.
    #[test]
    fn full_size_of_a_doubling_value_visits_its_distinct_nodes() {
        let depth = 30;
        let (value, _) = doubling(depth);
        let (size, visits) = value.full_size_visits();
        let leaves = 1_u64 << depth;
        assert_eq!(
            size,
            Ok(super::Size {
                cells: 2 * leaves - 1,
                bytes: 65 * leaves + 64 * (leaves - 1),
            })
        );
        assert!(visits <= 2 * u64::from(depth) + 1, "{visits} visits");
    }

    /// The decision type check is proportional to distinct nodes too.
    #[test]
    fn conforms_on_a_doubling_value_visits_its_distinct_nodes() {
        let depth = 30;
        let (value, ty) = doubling(depth);
        let (result, visits) = super::conforms_visits(&value, &ty);
        assert_eq!(result, Ok(()));
        assert!(visits <= 2 * u64::from(depth) + 1, "{visits} visits");
    }

    /// A priced walk over the same shape charges per visit and is refused by
    /// a small budget after at most that many visits.
    #[test]
    fn a_priced_walk_over_a_doubling_value_refuses_within_its_budget() {
        let (value, _) = doubling(40);
        let mut meter = Meter::new(EvaluationLimits {
            max_steps: 1_000,
            ..LIMITS
        });
        assert_eq!(
            value.charge_canonical(&mut meter, 0),
            Err(EvaluationError::StepBudgetExceeded)
        );
        // The refused step is the 1,001st; nothing is visited after it.
        assert_eq!(meter.usage().0, 1_001);
    }

    /// Every runtime type constructor, nested: values each built under its
    /// own type, and target types they do or do not fit.
    #[allow(clippy::too_many_lines, reason = "one table of cases")]
    fn differential_cases() -> (
        Vec<(
            echo_edict_canonical::CanonicalValueV1,
            crate::model::RuntimeType,
        )>,
        Vec<crate::model::RuntimeType>,
    ) {
        use crate::model::RuntimeType as T;
        use echo_edict_canonical::CanonicalValueV1 as V;
        use std::collections::BTreeMap;
        let text = |value: &str| V::Text(value.into());
        let word = T::Unsigned(1_000);
        let bytes = T::Bytes { min: 0, max: 4 };
        let opt = |ty: T| T::Option(std::sync::Arc::new(ty));
        let list = |ty: T, max| T::List {
            item: Some(std::sync::Arc::new(ty)),
            max,
        };
        let choice = |identity: &str| T::Variant {
            identity: identity.into(),
            cases: BTreeMap::from([
                ("some".into(), Some(opt(word.clone()))),
                ("none".into(), None),
            ])
            .into(),
        };
        let record = T::Record(
            vec![
                ("a".into(), opt(bytes.clone())),
                ("b".into(), list(opt(word.clone()), 2)),
            ]
            .into(),
        );
        let variant = |case: &str, payload: Option<V>| {
            let mut entries = vec![
                (text("type"), text("pkg@1.Choice")),
                (text("case"), text(case)),
            ];
            if let Some(payload) = payload {
                entries.push((text("payload"), payload));
            }
            V::Map(entries)
        };
        let values = vec![
            (V::Bool(true), T::Bool),
            (V::Integer(3), word.clone()),
            (V::Integer(300), word.clone()),
            (V::Bytes(vec![1, 2]), bytes.clone()),
            (V::Null, opt(word.clone())),
            (V::Array(vec![V::Integer(3)]), opt(word.clone())),
            (
                V::Array(vec![V::Array(vec![V::Integer(3)])]),
                opt(opt(word.clone())),
            ),
            (V::Array(vec![V::Null]), opt(opt(word.clone()))),
            (V::Array(vec![V::Bytes(vec![9])]), opt(bytes)),
            (
                V::Array(vec![V::Null, V::Array(vec![V::Integer(2)])]),
                list(opt(word.clone()), 2),
            ),
            (
                V::Map(vec![
                    (text("a"), V::Null),
                    (text("b"), V::Array(vec![V::Array(vec![V::Integer(1)])])),
                ]),
                record.clone(),
            ),
            (
                V::Array(vec![V::Map(vec![
                    (text("a"), V::Array(vec![V::Bytes(vec![])])),
                    (text("b"), V::Array(vec![])),
                ])]),
                opt(record.clone()),
            ),
            (
                variant("some", Some(V::Array(vec![V::Integer(4)]))),
                choice("pkg@1.Choice"),
            ),
            (variant("some", Some(V::Null)), choice("pkg@1.Choice")),
            (variant("none", None), choice("pkg@1.Choice")),
        ];
        let mut targets: Vec<T> = values.iter().map(|(_, ty)| ty.clone()).collect();
        targets.extend([
            T::Unsigned(255),
            T::Bytes { min: 0, max: 1 },
            opt(T::Bool),
            opt(T::Unsigned(2)),
            list(opt(word.clone()), 1),
            T::Nominal("pkg@1.Maybe".into(), std::sync::Arc::new(opt(word.clone()))),
            T::Nominal("pkg@1.Pair".into(), std::sync::Arc::new(record)),
            choice("pkg@1.Other"),
        ]);
        (values, targets)
    }

    /// A type's shape with every bound and union identity erased. A shared
    /// value always has the shape of the type it was built under: a present
    /// `Option` is never a list, though `[x]` encodes both canonically. So
    /// the two validators are compared on targets of the value's own shape.
    fn shape(ty: &crate::model::RuntimeType) -> String {
        use crate::model::RuntimeType as T;
        match ty.representation() {
            T::Bool => "bool".into(),
            T::Unsigned(_) => "word".into(),
            T::Bytes { .. } => "bytes".into(),
            T::Option(item) => format!("option({})", shape(item)),
            T::List { item, .. } => {
                format!("list({})", item.as_deref().map_or_else(String::new, shape))
            }
            T::Record(fields) => format!(
                "record({})",
                fields
                    .iter()
                    .map(|(name, ty)| format!("{name}:{}", shape(ty)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            T::Variant { cases, .. } => format!(
                "variant({})",
                cases
                    .iter()
                    .map(|(name, ty)| format!(
                        "{name}:{}",
                        ty.as_ref().map_or_else(String::new, shape)
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            T::Nominal(_, inner) => shape(inner),
        }
    }

    /// The shared in-place validator and the copying validator agree on
    /// every pair of a value and a target type of its shape: the same
    /// outcome, the same refusal and the same steps, and the same outcome
    /// one step short.
    #[test]
    fn shared_validation_matches_copying_validation_for_every_type_constructor() {
        let (values, targets) = differential_cases();
        let mut compared = 0;
        for (value, own) in &values {
            let shared = super::from_canonical(value, own, 0).unwrap();
            for target in targets.iter().filter(|target| shape(target) == shape(own)) {
                let mut copying = Meter::new(LIMITS);
                let expected = crate::evaluate::validate(value, target, &mut copying, 0);
                let mut sharing = Meter::new(LIMITS);
                let actual = shared.validate(target, &mut sharing, 0);
                assert_eq!(actual, expected, "{value:?} as {target:?}");
                assert_eq!(sharing.usage(), copying.usage(), "{value:?} as {target:?}");
                assert_eq!(
                    super::conforms(&shared, target, 0).is_ok(),
                    expected.is_ok(),
                    "conforms: {value:?} as {target:?}"
                );
                let (steps, _) = copying.usage();
                if steps > 0 {
                    let short = EvaluationLimits {
                        max_steps: steps - 1,
                        ..LIMITS
                    };
                    let expected =
                        crate::evaluate::validate(value, target, &mut Meter::new(short), 0);
                    let actual = shared.validate(target, &mut Meter::new(short), 0);
                    assert_eq!(actual, expected, "short: {value:?} as {target:?}");
                }
                compared += 1;
            }
        }
        assert_eq!(compared, 39, "pairs compared");
    }
}
