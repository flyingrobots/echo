// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Verifier-owned bounded representations and independently accumulated charges.
use super::{exact, get, members, string, unsigned, Check};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Schema {
    Truth,
    Word(u64),
    Blob {
        low: u64,
        high: u64,
    },
    Sequence {
        element: Option<Box<Schema>>,
        bound: u64,
    },
    Fields(BTreeMap<String, Schema>),
    Alternatives {
        identity: String,
        cases: BTreeMap<String, Option<Schema>>,
    },
    Nominal {
        identity: String,
        representation: Box<Schema>,
    },
    /// `Option<T>`: a runtime `null`, or a one-item array when present.
    Optional(Box<Schema>),
}
#[derive(Clone, Copy, Default)]
pub(super) struct Charge {
    pub ticks: u128,
    pub storage: u128,
}
impl Charge {
    pub(super) fn append(&mut self, other: Self) -> Check<()> {
        self.ticks = self.ticks.checked_add(other.ticks).ok_or(())?;
        self.storage = self.storage.checked_add(other.storage).ok_or(())?;
        if self.ticks > u128::from(u64::MAX) || self.storage > u128::from(u64::MAX) {
            return Err(());
        }
        Ok(())
    }
    pub(super) fn choice(a: Self, b: Self) -> Self {
        Self {
            ticks: a.ticks.max(b.ticks),
            storage: a.storage.max(b.storage),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Size {
    pub copy: Charge,
    pub checks: u128,
    pub encoded: u128,
    pub height: usize,
}
impl Schema {
    pub(super) fn representation(&self) -> &Self {
        match self {
            Self::Nominal { representation, .. } => representation.representation(),
            _ => self,
        }
    }
    pub(super) fn encloses(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Blob { low, high }, Self::Blob { low: a, high: b }) => low <= a && b <= high,
            (
                Self::Sequence { element, bound },
                Self::Sequence {
                    element: actual,
                    bound: count,
                },
            ) => {
                count <= bound
                    && match (element, actual) {
                        (_, None) => *count == 0,
                        (Some(want), Some(got)) => want.encloses(got),
                        _ => false,
                    }
            }
            (Self::Optional(want), Self::Optional(got)) => want.encloses(got),
            (Self::Fields(a), Self::Fields(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(name, ty)| b.get(name).is_some_and(|value| ty.encloses(value)))
            }
            _ => self == other,
        }
    }
    pub(super) fn choice(self, other: Self) -> Check<Self> {
        match (self, other) {
            (Self::Blob { low: a, high: b }, Self::Blob { low: c, high: d }) => Ok(Self::Blob {
                low: a.min(c),
                high: b.max(d),
            }),
            (
                Self::Sequence {
                    element: a,
                    bound: n,
                },
                Self::Sequence {
                    element: b,
                    bound: m,
                },
            ) => {
                let element = match (a, b) {
                    (Some(a), Some(b)) => Some(Box::new(a.choice(*b)?)),
                    (a, b) => a.or(b),
                };
                Ok(Self::Sequence {
                    element,
                    bound: n.max(m),
                })
            }
            (Self::Optional(a), Self::Optional(b)) => Ok(Self::Optional(Box::new(a.choice(*b)?))),
            (Self::Fields(a), Self::Fields(b)) => {
                if !a.keys().eq(b.keys()) {
                    return Err(());
                }
                let fields = a
                    .into_iter()
                    .zip(b)
                    .map(|((key, a), (_, b))| Ok((key, a.choice(b)?)))
                    .collect::<Check<BTreeMap<_, _>>>()?;
                Ok(Self::Fields(fields))
            }
            (a, b) if a == b => Ok(a),
            _ => Err(()),
        }
    }
    pub(super) fn measure(&self) -> Check<Size> {
        let mut size = Size {
            copy: Charge {
                ticks: 1,
                storage: 64,
            },
            checks: 1,
            encoded: 9,
            height: 0,
        };
        match self {
            // Nominal types retain identity without adding physical value tags.
            Self::Nominal { representation, .. } => return representation.measure(),
            Self::Alternatives { identity, cases } => {
                return super::variants::measure(identity, cases)
            }
            Self::Truth => size.encoded = 1,
            Self::Optional(item) => {
                // Absent is one cell; present is one cell holding the item.
                let child = item.measure()?;
                size.copy.append(child.copy)?;
                size.checks = child.checks.checked_add(1).ok_or(())?;
                size.encoded = child.encoded.checked_add(9).ok_or(())?;
                size.height = child.height + 1;
            }
            Self::Word(_) => {}
            Self::Blob { high, .. } => {
                size.copy.storage += u128::from(*high);
                size.encoded += u128::from(*high);
            }
            Self::Sequence { element, bound } => {
                if let Some(element) = element {
                    let child = element.measure()?;
                    let count = u128::from(*bound);
                    size.copy.append(Charge {
                        ticks: child.copy.ticks.checked_mul(count).ok_or(())?,
                        storage: child.copy.storage.checked_mul(count).ok_or(())?,
                    })?;
                    size.checks = child
                        .checks
                        .checked_mul(count)
                        .and_then(|n| n.checked_add(1))
                        .ok_or(())?;
                    size.encoded = child
                        .encoded
                        .checked_mul(count)
                        .and_then(|n| n.checked_add(9))
                        .ok_or(())?;
                    size.height = if *bound == 0 { 0 } else { child.height + 1 };
                } else if *bound != 0 {
                    return Err(());
                }
            }
            Self::Fields(fields) => {
                for (name, ty) in fields {
                    let child = ty.measure()?;
                    size.copy.append(child.copy)?;
                    size.copy.append(Charge {
                        ticks: 1,
                        storage: 64 + name.len() as u128,
                    })?;
                    size.checks = size.checks.checked_add(child.checks).ok_or(())?;
                    size.encoded = size
                        .encoded
                        .checked_add(9 + name.len() as u128)
                        .and_then(|value| value.checked_add(child.encoded))
                        .ok_or(())?;
                    size.height = size.height.max(child.height + 1);
                }
            }
        }
        if size.copy.storage > u128::from(u64::MAX) || size.encoded > u128::from(u64::MAX) {
            return Err(());
        }
        Ok(size)
    }
}

/// The proof-work budget of one module's audit: one unit per node judged, per
/// type-text byte parsed and per type node copied. A host safety limit, not a
/// tariff: no charge derives from it, and exhausting it refuses the package.
/// Twice the largest measured need (the whole revised ReplaceRange, helpers and
/// effect body, needs 697,971), rounded up to a power of two.
pub(in crate::executable_operation) const PROOF_WORK: usize = 2_097_152;

pub(super) struct Types<'a> {
    pub module: &'a Value,
    remaining: usize,
    /// The module requires the shared-read schedule, `edict.core-cost/v2`.
    pub shared: bool,
    /// Under the shared-read schedule, the schema the audit established for
    /// each expression, keyed by the node's address in the borrowed module.
    pub audited: BTreeMap<usize, Schema>,
    /// Shared-read list-length bounds and the helper charges under them.
    pub shared_helpers: super::shared_charge::Lengths,
}
impl<'a> Types<'a> {
    pub(super) fn new(module: &'a Value) -> Self {
        Self {
            module,
            remaining: PROOF_WORK,
            // A malformed inventory is refused by the audit itself.
            shared: super::shared_charge::required(module).unwrap_or(false),
            audited: BTreeMap::new(),
            shared_helpers: super::shared_charge::Lengths::default(),
        }
    }
    /// An audit under an explicit proof-work budget, so tests can find a
    /// package's exact need.
    #[cfg(test)]
    pub(super) fn with_budget(module: &'a Value, budget: usize) -> Self {
        Self {
            remaining: budget,
            ..Self::new(module)
        }
    }
    /// The proof work left unspent.
    #[cfg(test)]
    pub(super) const fn remaining(&self) -> usize {
        self.remaining
    }
    pub(super) fn proof_work(&mut self, bytes: usize) -> Check<()> {
        self.remaining = self.remaining.checked_sub(bytes).ok_or(())?;
        Ok(())
    }
    pub(super) fn step(&mut self, depth: usize) -> Check<()> {
        if depth > 64 {
            return Err(());
        }
        self.remaining = self.remaining.checked_sub(1).ok_or(())?;
        Ok(())
    }
    pub(super) fn copy_type(&mut self, schema: &Schema) -> Check<Schema> {
        let count = super::variants::type_nodes(schema)?;
        self.remaining = self.remaining.checked_sub(count).ok_or(())?;
        Ok(schema.clone())
    }
    pub(super) fn resolve(&mut self, name: &str, depth: usize) -> Check<Schema> {
        self.step(depth)?;
        if name == "Bool" {
            return Ok(Schema::Truth);
        }
        if let Some(width) = match name {
            "U8" => Some(u8::MAX.into()),
            "U16" => Some(u16::MAX.into()),
            "U32" => Some(u32::MAX.into()),
            "U64" => Some(u64::MAX),
            _ => None,
        } {
            return Ok(Schema::Word(width));
        }
        if let Some(spec) = name
            .strip_prefix("Bytes<")
            .and_then(|s| s.strip_suffix('>'))
        {
            let decimal = |s: &str| -> Check<u64> {
                let value = s.parse::<u64>().map_err(|_| ())?;
                if value.to_string() != s {
                    return Err(());
                }
                Ok(value)
            };
            if let Some(s) = spec.strip_prefix("max=") {
                return Ok(Schema::Blob {
                    low: 0,
                    high: decimal(s)?,
                });
            }
            if let Some(s) = spec.strip_prefix("exact=") {
                let value = decimal(s)?;
                return Ok(Schema::Blob {
                    low: value,
                    high: value,
                });
            }
            if let Some((a, b)) = spec
                .strip_prefix("min=")
                .and_then(|s| s.split_once(",max="))
            {
                let (low, high) = (decimal(a)?, decimal(b)?);
                if low < high {
                    return Ok(Schema::Blob { low, high });
                }
            }
            return Err(());
        }
        if let Some(inner) = name.strip_prefix("List<").and_then(|s| s.strip_suffix('>')) {
            let (item, digits) = inner.rsplit_once(",max=").ok_or(())?;
            let bound: u64 = digits.parse().map_err(|_| ())?;
            if bound.to_string() != digits {
                return Err(());
            }
            return Ok(Schema::Sequence {
                element: Some(Box::new(self.resolve(item, depth + 1)?)),
                bound,
            });
        }
        if let Some(item) = name
            .strip_prefix("Option<")
            .and_then(|s| s.strip_suffix('>'))
        {
            return Ok(Schema::Optional(Box::new(self.resolve(item, depth + 1)?)));
        }
        if let Some(spec) = name
            .strip_prefix("Record<")
            .and_then(|s| s.strip_suffix('>'))
        {
            self.proof_work(spec.len())?;
            let mut fields = BTreeMap::new();
            for (field, ty) in super::super::record_type::fields(spec)? {
                fields.insert(field.to_owned(), self.resolve(ty, depth + 1)?);
            }
            return Ok(Schema::Fields(fields));
        }
        let prefix = format!("{}.", string(get(self.module, "coordinate")?)?);
        let resolved = name.strip_prefix(&prefix).unwrap_or(name);
        let definition = get(get(self.module, "types")?, resolved)?;
        match string(get(definition, "kind")?)? {
            "Bool" => Ok(Schema::Truth),
            "Int" => self.resolve(string(get(definition, "width")?)?, depth + 1),
            // A table entry may also name an unsigned width directly, as Core does.
            kind @ ("U8" | "U16" | "U32" | "U64") => {
                if members(definition)?.len() != 1 {
                    return Err(());
                }
                self.resolve(kind, depth + 1)
            }
            "Nominal" => {
                let identity = string(get(definition, "contract")?)?;
                if identity != resolved {
                    return Err(());
                }
                let representation =
                    self.resolve(string(get(definition, "representation")?)?, depth + 1)?;
                Ok(Schema::Nominal {
                    identity: identity.to_owned(),
                    representation: Box::new(representation),
                })
            }
            "Bytes" => {
                let high = unsigned(get(definition, "max")?)?;
                let low = super::super::map_field(definition, "min")
                    .map(unsigned)
                    .transpose()?
                    .unwrap_or(0);
                if low > high {
                    return Err(());
                }
                Ok(Schema::Blob { low, high })
            }
            "Variant" => self.alternatives(definition, resolved, &prefix, depth),
            "Option" => {
                exact(definition, &["kind", "item"])?;
                Ok(Schema::Optional(Box::new(
                    self.resolve(string(get(definition, "item")?)?, depth + 1)?,
                )))
            }
            "List" => {
                exact(definition, &["kind", "item", "max"])?;
                Ok(Schema::Sequence {
                    element: Some(Box::new(
                        self.resolve(string(get(definition, "item")?)?, depth + 1)?,
                    )),
                    bound: unsigned(get(definition, "max")?)?,
                })
            }
            "Record" => {
                let mut fields = BTreeMap::new();
                for (name, coordinate) in members(get(definition, "fields")?)? {
                    if fields
                        .insert(
                            string(name)?.to_owned(),
                            self.resolve(string(coordinate)?, depth + 1)?,
                        )
                        .is_some()
                    {
                        return Err(());
                    }
                }
                Ok(Schema::Fields(fields))
            }
            _ => Err(()),
        }
    }
    pub(super) fn local(&mut self, value: &Value) -> Check<Schema> {
        exact(value, &["id", "type", "alphaName"])?;
        string(get(value, "id")?)?;
        string(get(value, "alphaName")?)?;
        self.resolve(string(get(value, "type")?)?, 0)
    }
}
