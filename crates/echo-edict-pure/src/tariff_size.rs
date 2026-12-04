// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the logical size of a value under `ambyte-tariff/3` when
//! its static type is known (Table 1 of amblicit
//! `docs/design/ambyte-tariff-3-decision.md`, echo#1263): an integer is its
//! type's width, a variant its active case's payload, a record, list or
//! option the sum of its elements. Where no static type is known, or the
//! value's shape does not match the type, the untyped [`logical_size`]
//! applies.
use echo_edict_canonical::CanonicalValueV1 as Value;

use super::evaluate::{logical_size, unsigned_width};
use super::model::{Expr, Helper, IntegerOperation, OptionOperation, RuntimeType};
use std::collections::BTreeMap;

/// The logical size of `value` read as `ty`.
#[must_use]
pub fn typed_size(value: &Value, ty: &RuntimeType) -> u64 {
    match (ty.representation(), value) {
        (RuntimeType::Unsigned(max), Value::Integer(_)) => unsigned_width(*max),
        (
            RuntimeType::List {
                item: Some(item), ..
            }
            | RuntimeType::Option(item),
            Value::Array(items),
        ) => sum(items.iter().map(|value| typed_size(value, item))),
        (RuntimeType::Option(_), Value::Null) => 0,
        (RuntimeType::Record(fields), Value::Map(values)) => {
            sum(values.iter().map(|(key, value)| {
                match fields
                    .iter()
                    .find(|(name, _)| matches!(key, Value::Text(key) if key == name))
                {
                    Some((_, ty)) => typed_size(value, ty),
                    None => logical_size(value),
                }
            }))
        }
        (RuntimeType::Variant { cases, .. }, Value::Map(_)) => {
            let case_type = text_field(value, "case")
                .and_then(|case| cases.get(case))
                .and_then(Option::as_ref);
            match (field_value(value, "payload"), case_type) {
                (Some(payload), Some(ty)) => typed_size(payload, ty),
                (Some(payload), None) => logical_size(payload),
                (None, _) => 0,
            }
        }
        _ => logical_size(value),
    }
}

/// The logical size of a `match` scrutinee: its active case's payload, or 0
/// for a case without one. Echo's variant value is a record of its type and
/// case labels and its payload; the labels are a tag, not data, and never
/// count.
#[must_use]
pub fn scrutinee_size(value: &Value, ty: Option<&RuntimeType>) -> u64 {
    match ty {
        Some(ty) if matches!(ty.representation(), RuntimeType::Variant { .. }) => {
            typed_size(value, ty)
        }
        _ => field_value(value, "payload").map_or(0, logical_size),
    }
}

/// The static type of `expr`'s result, where the program states it: a typed
/// local, a field of a typed record, a list element, a call's declared
/// result (`helpers`), a fold's state, or an option's item where `unwrap` or
/// `default` returns it (F3 of #1268).
#[must_use]
pub fn static_type<'e>(
    expr: &'e Expr,
    helpers: &'e BTreeMap<String, Helper>,
) -> Option<&'e RuntimeType> {
    match expr {
        Expr::Local(_, ty) => ty.0.as_ref(),
        Expr::Field(base, name) => match static_type(base, helpers)?.representation() {
            RuntimeType::Record(fields) => fields
                .iter()
                .find_map(|(field, ty)| (field == name).then_some(ty)),
            _ => None,
        },
        Expr::ListAt { ty, .. } => match ty.representation() {
            RuntimeType::List { item, .. } => item.as_deref(),
            _ => None,
        },
        Expr::Call(name, _) => helpers.get(name).map(|helper| &helper.ty),
        Expr::Fold { state, .. } => Some(state),
        Expr::Option {
            operation: OptionOperation::Unwrap | OptionOperation::Default,
            item,
            ..
        } => Some(item),
        _ => None,
    }
}

/// The size of the value `expr` produced, from its static type or literal
/// width; `None` where neither is known. `typed` sizes the value as a type.
pub fn static_size(
    expr: &Expr,
    helpers: &BTreeMap<String, Helper>,
    typed: impl Fn(&RuntimeType) -> u64,
) -> Option<u64> {
    match expr {
        Expr::Constant(Value::Integer(_), Some(width)) => Some(*width),
        Expr::UnsignedAdd { max, .. }
        | Expr::UnsignedSubtract { max, .. }
        | Expr::Integer {
            operation: IntegerOperation::Min | IntegerOperation::Max,
            max,
            ..
        } => Some(typed(&RuntimeType::Unsigned(*max))),
        // A `checked*` result is an option: absent, it has size 0 (R3-F5
        // of #1268).
        Expr::Integer { max, .. } => Some(typed(&RuntimeType::Option(std::sync::Arc::new(
            RuntimeType::Unsigned(*max),
        )))),
        _ => static_type(expr, helpers).map(typed),
    }
}

/// The logical size of the value `expr` produced (Table 1): a constructed
/// record, list, variant or present option is the sum of the sizes its
/// operands produced (`operands`), a branch the size its taken arm produced,
/// a `match` the size its taken arm produced (`taken`, the last value
/// produced before the match ended); any other result is sized by its
/// static type or literal width where known, else `untyped`.
pub fn produced_size(
    expr: &Expr,
    helpers: &BTreeMap<String, Helper>,
    (operands, taken): (u64, u64),
    typed: impl Fn(&RuntimeType) -> u64,
    untyped: impl FnOnce() -> u64,
) -> u64 {
    match expr {
        Expr::Record(_)
        | Expr::OrderedRecord(_)
        | Expr::List(_)
        | Expr::Variant { .. }
        | Expr::If(..)
        | Expr::Option {
            operation: OptionOperation::Some,
            ..
        } => operands,
        Expr::Match(..) => taken,
        _ => static_size(expr, helpers, typed).unwrap_or_else(untyped),
    }
}

/// The logical bytes `expr`'s own event touches (Table 2), given the size
/// of its result and of the values its operands produced; `None` where the
/// expression is no event of its own. A local reference is no event; a
/// branch, `match` and fold charge their selection and rounds where they
/// are decided; a constant, list, record or variant counts only the value
/// built; a list length only its result; a list index the `u64` index and
/// the element; a call its overhead (its body is charged as its own
/// events); an integer operation its two operands and result at its width;
/// anything else its operands and its result.
#[must_use]
pub fn event_touched(expr: &Expr, size: u64, operands: u64) -> Option<u64> {
    match expr {
        Expr::Local(..) | Expr::If(..) | Expr::Match(..) | Expr::Fold { .. } => None,
        Expr::Constant(..)
        | Expr::Record(_)
        | Expr::OrderedRecord(_)
        | Expr::List(_)
        | Expr::Variant { .. }
        | Expr::ListLength { .. } => Some(size),
        Expr::ListAt { .. } => Some(size.saturating_add(8)),
        Expr::Call(..) => Some(0),
        Expr::UnsignedAdd { max, .. } | Expr::UnsignedSubtract { max, .. } => {
            Some(unsigned_width(*max).saturating_mul(3))
        }
        // Its two operands and what it delivers: an absent `checked*`
        // result delivers nothing, as failed arithmetic in the oracle
        // (R3-F5 of #1268).
        Expr::Integer { max, .. } => {
            Some(unsigned_width(*max).saturating_mul(2).saturating_add(size))
        }
        _ => Some(operands.saturating_add(size)),
    }
}

fn sum(sizes: impl Iterator<Item = u64>) -> u64 {
    sizes.fold(0, u64::saturating_add)
}

fn field_value<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    let Value::Map(fields) = value else {
        return None;
    };
    fields
        .iter()
        .find_map(|(key, value)| matches!(key, Value::Text(key) if key == name).then_some(value))
}

fn text_field<'v>(value: &'v Value, name: &str) -> Option<&'v str> {
    match field_value(value, name)? {
        Value::Text(text) => Some(text),
        _ => None,
    }
}
