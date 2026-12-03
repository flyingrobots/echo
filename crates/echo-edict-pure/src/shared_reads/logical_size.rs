// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the `ambyte-tariff/3` logical size of a shared value
//! (Table 1 of amblicit `docs/design/ambyte-tariff-3-decision.md`), the same
//! size [`crate::tariff_size`] gives the copying schedule's value: Bool 1, an
//! integer its type's width (8 untyped), bytes their length, a list, record
//! or present option the sum of its elements, a variant its payload (its
//! identity and case labels are a tag and never count), an absent option 0.
use super::value::Shared;
use crate::evaluate::unsigned_width;
use crate::model::RuntimeType;

/// The untyped logical size of `value`.
#[must_use]
pub fn untyped(value: &Shared<'_>) -> u64 {
    match value {
        Shared::Bool(_) => 1,
        Shared::Integer(_) => 8,
        Shared::Bytes(bytes) => bytes.len() as u64,
        Shared::List(items) => sum(items.iter().map(untyped)),
        Shared::Record(fields) => sum(fields.iter().map(|(_, value)| untyped(value))),
        Shared::Variant(tagged) => tagged.payload.as_ref().map_or(0, untyped),
        Shared::Absent => 0,
        Shared::Present(item) => untyped(item),
    }
}

/// The logical size of `value` read as `ty`; where the shape does not match
/// the type, the untyped size.
#[must_use]
pub fn typed(value: &Shared<'_>, ty: &RuntimeType) -> u64 {
    match (ty.representation(), value) {
        (RuntimeType::Unsigned(max), Shared::Integer(_)) => unsigned_width(*max),
        (
            RuntimeType::List {
                item: Some(item), ..
            },
            Shared::List(items),
        ) => sum(items.iter().map(|value| typed(value, item))),
        (RuntimeType::Option(item), Shared::Present(value)) => typed(value, item),
        (RuntimeType::Record(fields), Shared::Record(values)) => {
            sum(values.iter().map(|(key, value)| {
                match fields.iter().find(|(name, _)| name == key) {
                    Some((_, ty)) => typed(value, ty),
                    None => untyped(value),
                }
            }))
        }
        (RuntimeType::Variant { cases, .. }, Shared::Variant(tagged)) => {
            match (
                &tagged.payload,
                cases.get(tagged.case).and_then(Option::as_ref),
            ) {
                (Some(payload), Some(ty)) => typed(payload, ty),
                (Some(payload), None) => untyped(payload),
                (None, _) => 0,
            }
        }
        _ => untyped(value),
    }
}

fn sum(sizes: impl Iterator<Item = u64>) -> u64 {
    sizes.fold(0, u64::saturating_add)
}
