// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Bounded structural types and exact local identities for atom-read lowering.

use super::{
    entries, field, invalid, require_exact_fields, required_u64, text, ProviderRefusalV1, Value,
    SUBJECT,
};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReadType {
    Bool,
    Bytes(u64, u64),
    Unsigned(u64),
    List(Option<Box<ReadType>>, u64),
    Record(BTreeMap<String, ReadType>),
    Nominal(String, Box<ReadType>),
    Variant(String, BTreeMap<String, Option<ReadType>>),
}

impl ReadType {
    pub(super) fn representation(&self) -> &Self {
        match self {
            Self::Nominal(_, inner) => inner.representation(),
            _ => self,
        }
    }

    pub(super) fn is_address(&self) -> bool {
        let Self::Record(fields) = self else {
            return false;
        };
        fields.len() == 3
            && ["nodeId", "typeId", "warpId"].iter().all(|key| {
                fields
                    .get(*key)
                    .is_some_and(|ty| ty.representation() == &Self::Bytes(32, 32))
            })
    }

    fn accepts(&self, actual: &Self) -> bool {
        match (self, actual) {
            (Self::Bytes(min, max), Self::Bytes(actual_min, actual_max)) => {
                min <= actual_min && actual_max <= max
            }
            (Self::List(item, max), Self::List(actual_item, count)) => {
                count <= max
                    && match (item, actual_item) {
                        (_, None) => *count == 0,
                        (Some(want), Some(actual)) => want.accepts(actual),
                        _ => false,
                    }
            }
            (Self::Record(expected), Self::Record(actual)) => {
                expected.len() == actual.len()
                    && expected
                        .iter()
                        .all(|(name, ty)| actual.get(name).is_some_and(|value| ty.accepts(value)))
            }
            _ => self == actual,
        }
    }
}

pub(super) struct Scope<'a> {
    core: &'a Value,
    exports: &'a Value,
    inventory: BTreeMap<&'a str, &'a Value>,
    available: BTreeMap<&'a str, &'a Value>,
    used: BTreeSet<&'a str>,
    input: &'a Value,
    remaining_type_work: Cell<usize>,
}

impl<'a> Scope<'a> {
    pub(super) fn new(
        core: &'a Value,
        exports: &'a Value,
        locals: &'a [Value],
        input_type: &str,
    ) -> Result<Self, ProviderRefusalV1> {
        let mut inventory = BTreeMap::new();
        for local in locals {
            require_exact_fields(local, &["id", "type", "alphaName"], SUBJECT)?;
            text(local, "alphaName")?;
            text(local, "type")?;
            if inventory.insert(text(local, "id")?, local).is_some() {
                return Err(invalid());
            }
        }
        let input = *inventory.get("arg.0").ok_or_else(invalid)?;
        if text(input, "type")? != input_type {
            return Err(invalid());
        }
        let scope = Self {
            core,
            exports,
            inventory,
            available: BTreeMap::from([("arg.0", input)]),
            used: BTreeSet::from(["arg.0"]),
            input,
            remaining_type_work: Cell::new(65_536),
        };
        scope.ty(input_type)?;
        Ok(scope)
    }

    pub(super) fn input(&self) -> &Value {
        self.input
    }

    pub(super) fn ty(&self, coordinate: &str) -> Result<ReadType, ProviderRefusalV1> {
        self.resolve(coordinate, 0)
    }

    /// The type that `coordinate` names. Let `C` be the Core's `coordinate`.
    /// Each form of type reference has the outcome below. The three forms
    /// outside the Core contract (an incomplete `Bytes<…`, `Option<…>`, a
    /// named `Int` record) are refused here and by `warp-core`'s runtime
    /// decoder for a node-atom read's binding (`edict_pure::syntax::Parser::ty`,
    /// `edict_read::instructions::read`), flyingrobots/echo#1101.
    /// `echo-edict-semantic-bound`'s `bytes_maximum` prices only a named
    /// `Bytes` record of exactly `kind` and `max`, and refuses every other row.
    ///
    /// | Form | Outcome |
    /// | --- | --- |
    /// | `Bool`, `U8`, `U16`, `U32`, `U64` | The intrinsic type |
    /// | `Bytes<exact=N>`, `Bytes<max=N>`, `Bytes<min=A,max=B>` with `A < B`, canonical decimals | Structural `Bytes` |
    /// | Any other text beginning `Bytes<`, an incomplete `Bytes<…` included | Refused |
    /// | `List<T,max=N>`, `Record<…>` | Structural, resolved recursively |
    /// | `Option<…>`, complete or not | Refused |
    /// | `C.N` | As `N` |
    /// | `N` holding whitespace or any of `<>,:=`, or empty | Refused, never looked up |
    /// | `N` a key of `types` of kind `Bytes`, `Bool`, `Nominal`, `Variant`, `List` or `Record` | That record's type |
    /// | `N` a key of `types` of kind `Int`, or any other kind | Refused |
    /// | `N` not a key of `types` | Refused |
    fn resolve(&self, coordinate: &str, depth: usize) -> Result<ReadType, ProviderRefusalV1> {
        if depth > 64 {
            return Err(invalid());
        }
        let remaining = self
            .remaining_type_work
            .get()
            .checked_sub(1)
            .ok_or_else(invalid)?;
        self.remaining_type_work.set(remaining);
        if coordinate == "Bool" {
            return Ok(ReadType::Bool);
        }
        let word = match coordinate {
            "U8" => Some(u64::from(u8::MAX)),
            "U16" => Some(u64::from(u16::MAX)),
            "U32" => Some(u64::from(u32::MAX)),
            "U64" => Some(u64::MAX),
            _ => None,
        };
        if let Some(max) = word {
            return Ok(ReadType::Unsigned(max));
        }
        if let Some(spec) = coordinate
            .strip_prefix("Bytes<")
            .and_then(|rest| rest.strip_suffix('>'))
        {
            if let Some(exact) = spec.strip_prefix("exact=") {
                let exact = canonical_number(exact)?;
                return Ok(ReadType::Bytes(exact, exact));
            }
            if let Some(max) = spec.strip_prefix("max=") {
                return Ok(ReadType::Bytes(0, canonical_number(max)?));
            }
            if let Some((left, right)) = spec
                .strip_prefix("min=")
                .and_then(|value| value.split_once(",max="))
            {
                let min = canonical_number(left)?;
                let max = canonical_number(right)?;
                if min < max {
                    return Ok(ReadType::Bytes(min, max));
                }
            }
            return Err(invalid());
        }
        let prefix = format!("{}.", text(self.core, "coordinate")?);
        if let Some(spec) = coordinate
            .strip_prefix("List<")
            .and_then(|s| s.strip_suffix('>'))
        {
            let (item, max) = spec.rsplit_once(",max=").ok_or_else(invalid)?;
            return Ok(ReadType::List(
                Some(Box::new(self.resolve(item, depth + 1)?)),
                canonical_number(max)?,
            ));
        }
        if let Some(spec) = coordinate
            .strip_prefix("Record<")
            .and_then(|s| s.strip_suffix('>'))
        {
            self.remaining_type_work.set(
                self.remaining_type_work
                    .get()
                    .checked_sub(spec.len())
                    .ok_or_else(invalid)?,
            );
            let mut fields = BTreeMap::new();
            for (name, coordinate) in
                super::super::super::record_type::fields(spec).map_err(|()| invalid())?
            {
                fields.insert(name.to_owned(), self.resolve(coordinate, depth + 1)?);
            }
            return Ok(ReadType::Record(fields));
        }
        let key = coordinate.strip_prefix(&prefix).unwrap_or(coordinate);
        // A named reference never holds whitespace or `<>,:=` (the Core
        // type-reference grammar's `named-ref`). Such text is a structural
        // spelling not recognized above, such as an incomplete `Bytes<…` or
        // any `Option<…`, and is refused rather than looked up, as `warp-core`'s
        // runtime decoder refuses it (flyingrobots/echo#1101).
        if key.is_empty()
            || key
                .chars()
                .any(|c| c.is_whitespace() || "<>,:=".contains(c))
        {
            return Err(invalid());
        }
        let value = field(field(self.core, "types")?, key)?;
        match text(value, "kind")? {
            "Bytes" => {
                let max = required_u64(value, "max", SUBJECT)?;
                let min = match super::super::map_field(value, "min") {
                    Some(_) => required_u64(value, "min", SUBJECT)?,
                    None => 0,
                };
                if min > max {
                    return Err(invalid());
                }
                Ok(ReadType::Bytes(min, max))
            }
            "Bool" => Ok(ReadType::Bool),
            "Nominal" => {
                if text(value, "contract")? != key {
                    return Err(invalid());
                }
                Ok(ReadType::Nominal(
                    key.to_owned(),
                    Box::new(self.resolve(text(value, "representation")?, depth + 1)?),
                ))
            }
            "Variant" => self.variant_type(value, key, depth),
            "List" => {
                require_exact_fields(value, &["kind", "item", "max"], SUBJECT)?;
                Ok(ReadType::List(
                    Some(Box::new(self.resolve(text(value, "item")?, depth + 1)?)),
                    required_u64(value, "max", SUBJECT)?,
                ))
            }
            "Record" => {
                let fields = entries(field(value, "fields")?)?
                    .iter()
                    .map(|(key, coordinate)| {
                        let (Value::Text(key), Value::Text(coordinate)) = (key, coordinate) else {
                            return Err(invalid());
                        };
                        if key.len() > 1024 || coordinate.len() > 1024 {
                            return Err(invalid());
                        }
                        Ok((key.clone(), self.resolve(coordinate, depth + 1)?))
                    })
                    .collect::<Result<BTreeMap<_, _>, ProviderRefusalV1>>()?;
                Ok(ReadType::Record(fields))
            }
            _ => Err(invalid()),
        }
    }

    pub(super) fn introduce(
        &mut self,
        local: &'a Value,
        actual: Option<ReadType>,
    ) -> Result<(), ProviderRefusalV1> {
        self.claim(local)?;
        let expected = self.ty(text(local, "type")?)?;
        if actual.is_some_and(|actual| !expected.accepts(&actual)) {
            return Err(invalid());
        }
        self.available.insert(text(local, "id")?, local);
        Ok(())
    }

    fn claim(&mut self, local: &'a Value) -> Result<(), ProviderRefusalV1> {
        let id = text(local, "id")?;
        if self.inventory.get(id).copied() != Some(local) || !self.used.insert(id) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn obstruction_binder(
        &mut self,
        local: &'a Value,
        address: &ReadType,
    ) -> Result<(), ProviderRefusalV1> {
        self.claim(local)?;
        if &self.ty(text(local, "type")?)? != address {
            return Err(invalid());
        }
        // Failure locals are checked but never introduced into the success scope.
        Ok(())
    }

    pub(super) fn expression(
        &self,
        value: &Value,
        depth: usize,
    ) -> Result<ReadType, ProviderRefusalV1> {
        if depth > 64 {
            return Err(invalid());
        }
        self.remaining_type_work.set(
            self.remaining_type_work
                .get()
                .checked_sub(1)
                .ok_or_else(invalid)?,
        );
        match text(value, "kind")? {
            "list" => {
                require_exact_fields(value, &["kind", "values"], SUBJECT)?;
                let values = super::array(value, "values")?;
                let mut item: Option<ReadType> = None;
                for value in values {
                    let actual = self.expression(value, depth + 1)?;
                    item = Some(match item {
                        None => actual,
                        Some(previous) => previous.join(actual)?,
                    });
                }
                Ok(ReadType::List(
                    item.map(Box::new),
                    u64::try_from(values.len()).map_err(|_| invalid())?,
                ))
            }
            "match" => self.variant_match(value, depth),
            "local" => {
                require_exact_fields(value, &["kind", "ref"], SUBJECT)?;
                let local = field(value, "ref")?;
                if self.available.get(text(local, "id")?).copied() != Some(local) {
                    return Err(invalid());
                }
                self.ty(text(local, "type")?)
            }
            "field" => {
                require_exact_fields(value, &["kind", "base", "field"], SUBJECT)?;
                let ReadType::Record(mut fields) =
                    self.expression(field(value, "base")?, depth + 1)?
                else {
                    return Err(invalid());
                };
                fields.remove(text(value, "field")?).ok_or_else(invalid)
            }
            "record" => {
                require_exact_fields(value, &["kind", "fields"], SUBJECT)?;
                let fields = entries(field(value, "fields")?)?
                    .iter()
                    .map(|(key, value)| {
                        let Value::Text(key) = key else {
                            return Err(invalid());
                        };
                        Ok((key.clone(), self.expression(value, depth + 1)?))
                    })
                    .collect::<Result<BTreeMap<_, _>, ProviderRefusalV1>>()?;
                Ok(ReadType::Record(fields))
            }
            "const" => {
                require_exact_fields(value, &["kind", "value"], SUBJECT)?;
                let literal = field(value, "value")?;
                if text(literal, "kind")? == "bool" {
                    require_exact_fields(literal, &["kind", "value"], SUBJECT)?;
                    return if matches!(field(literal, "value")?, Value::Bool(_)) {
                        Ok(ReadType::Bool)
                    } else {
                        Err(invalid())
                    };
                }
                require_exact_fields(literal, &["kind", "value", "width"], SUBJECT)?;
                let width = text(literal, "width")?;
                if text(literal, "kind")? != "int" || !["U8", "U32", "U64"].contains(&width) {
                    return Err(invalid());
                }
                let ReadType::Unsigned(max) = self.ty(width)? else {
                    return Err(invalid());
                };
                if required_u64(literal, "value", SUBJECT)? > max {
                    return Err(invalid());
                }
                Ok(ReadType::Unsigned(max))
            }
            "if" => {
                require_exact_fields(value, &["kind", "predicate", "then", "else"], SUBJECT)?;
                self.predicate_at(field(value, "predicate")?, depth + 1)?;
                let yes = self.expression(field(value, "then")?, depth + 1)?;
                let no = self.expression(field(value, "else")?, depth + 1)?;
                yes.join(no)
            }
            "fold" => {
                require_exact_fields(
                    value,
                    &["kind", "initial", "step", "bound", "stateType"],
                    SUBJECT,
                )?;
                required_u64(value, "bound", SUBJECT)?;
                let state = text(value, "stateType")?;
                let prefix = format!("{}.", text(self.core, "coordinate")?);
                let name = text(value, "step")?
                    .strip_prefix(&prefix)
                    .ok_or_else(invalid)?;
                let function = field(field(self.core, "functions")?, name)?;
                let params = super::array(function, "params")?;
                if params.len() != 1
                    || text(&params[0], "type")? != state
                    || text(function, "returnType")? != state
                {
                    return Err(invalid());
                }
                let expected = self.ty(state)?;
                let initial = self.expression(field(value, "initial")?, depth + 1)?;
                if !expected.accepts(&initial) {
                    return Err(invalid());
                }
                // bounded_read calls source_functions::validate before this
                // relation to check helper closure, capability and costs.
                Ok(expected)
            }
            "call" => self.call(value, depth),
            _ => Err(invalid()),
        }
    }

    fn call(&self, value: &Value, depth: usize) -> Result<ReadType, ProviderRefusalV1> {
        require_exact_fields(value, &["kind", "callee", "args", "typeArgs"], SUBJECT)?;
        let args = super::array(value, "args")?;
        let types = super::array(value, "typeArgs")?;
        let name = text(value, "callee")?;
        // A count's needle is a one-byte constant, checked structurally.
        let args = crate::executable_operation::source_functions::checked_arguments(name, args)
            .map_err(|()| invalid())?;
        let actual = args
            .iter()
            .map(|value| self.expression(value, depth + 1))
            .collect::<Result<Vec<_>, _>>()?;
        let prefix = format!("{}.", text(self.core, "coordinate")?);
        let signature = name.strip_prefix(&prefix).and_then(|member| {
            super::map_field(self.core, "functions")
                .and_then(|functions| super::map_field(functions, member))
        });
        if let Some(function) = signature {
            let params = super::array(function, "params")?;
            if !types.is_empty() || params.len() != actual.len() {
                return Err(invalid());
            }
            for (parameter, ty) in params.iter().zip(&actual) {
                if !self.ty(text(parameter, "type")?)?.accepts(ty) {
                    return Err(invalid());
                }
            }
            return self.ty(text(function, "returnType")?);
        }
        if let Some(function) = super::array(self.exports, "pureFunctions")?
            .iter()
            .find(|function| super::text_field(function, "coordinate") == Some(name))
        {
            if !types.is_empty()
                || !args.is_empty()
                || !super::array(function, "parameterTypes")?.is_empty()
            {
                return Err(invalid());
            }
            return self.ty(text(function, "returnType")?);
        }
        let declared = types
            .iter()
            .map(|value| {
                let Value::Text(name) = value else {
                    return Err(invalid());
                };
                self.ty(name)
            })
            .collect::<Result<Vec<_>, _>>()?;
        match (name, actual.as_slice(), declared.as_slice()) {
            // Whole-intent checking has already proved the list domains.
            ("core.list.length", [value], [ty @ ReadType::List(Some(_), _)])
                if ty.accepts(value) =>
            {
                Ok(ReadType::Unsigned(u64::MAX))
            }
            (
                "core.list.at",
                [value, ReadType::Unsigned(u64::MAX)],
                [ty @ ReadType::List(Some(item), _)],
            ) if ty.accepts(value) => Ok(*item.clone()),
            ("core.list.append", [value, entry], [ty @ ReadType::List(Some(item), _)])
                if ty == value && item.accepts(entry) =>
            {
                Ok(ty.clone())
            }
            (
                "core.list.concat",
                [left, right],
                [a @ ReadType::List(Some(item), n), b @ ReadType::List(Some(other), m)],
            ) if item == other && a.accepts(left) && b.accepts(right) => Ok(ReadType::List(
                Some(item.clone()),
                n.checked_add(*m).ok_or_else(invalid)?,
            )),
            // source_functions::validate already established the independent
            // no-overflow and order proofs before this read relation is constructed.
            ("core.integer.add", [left, right], [expected @ ReadType::Unsigned(_)])
                if left == expected && right == expected =>
            {
                Ok(expected.clone())
            }
            ("core.integer.subtract", [left, right], [expected @ ReadType::Unsigned(_)])
                if expected.accepts(left) && expected.accepts(right) =>
            {
                Ok(expected.clone())
            }
            // The same validation established start <= end <= len(bytes).
            (
                "core.bytes.slice",
                [actual, ReadType::Unsigned(a), ReadType::Unsigned(b)],
                [expected @ ReadType::Bytes(_, max)],
            ) if *a == u64::MAX && *b == u64::MAX && expected.accepts(actual) => {
                Ok(ReadType::Bytes(0, *max))
            }
            ("core.bytes.isUtf8", [actual], [expected @ ReadType::Bytes(_, _)])
                if expected == actual =>
            {
                Ok(ReadType::Bool)
            }
            ("core.bytes.count", [actual], [expected @ ReadType::Bytes(_, _)])
                if expected == actual =>
            {
                Ok(ReadType::Unsigned(u64::MAX))
            }
            ("core.bytes.length", [actual], [expected @ ReadType::Bytes(_, _)])
                if expected.accepts(actual) =>
            {
                Ok(ReadType::Unsigned(u64::MAX))
            }
            (
                "core.bytes.concat",
                [left, right],
                [a @ ReadType::Bytes(a_min, a_max), b @ ReadType::Bytes(b_min, b_max)],
            ) if a.accepts(left) && b.accepts(right) => Ok(ReadType::Bytes(
                a_min.checked_add(*b_min).ok_or_else(invalid)?,
                a_max.checked_add(*b_max).ok_or_else(invalid)?,
            )),
            _ => Err(invalid()),
        }
    }

    pub(super) fn predicate(&self, value: &Value) -> Result<(), ProviderRefusalV1> {
        self.predicate_at(value, 0)
    }

    fn predicate_at(&self, value: &Value, depth: usize) -> Result<(), ProviderRefusalV1> {
        if depth > 64 {
            return Err(invalid());
        }
        match text(value, "kind")? {
            "not" => {
                require_exact_fields(value, &["kind", "value"], SUBJECT)?;
                return self.predicate_at(field(value, "value")?, depth + 1);
            }
            "all" => {
                require_exact_fields(value, &["kind", "values"], SUBJECT)?;
                let children = super::array(value, "values")?;
                if children.is_empty() {
                    return Err(invalid());
                }
                for child in children {
                    self.predicate_at(child, depth + 1)?;
                }
                return Ok(());
            }
            _ => {}
        }
        require_exact_fields(value, &["kind", "op", "left", "right"], SUBJECT)?;
        if text(value, "kind")? != "compare" {
            return Err(invalid());
        }
        let left = self.expression(field(value, "left")?, depth + 1)?;
        let right = self.expression(field(value, "right")?, depth + 1)?;
        if (matches!(left, ReadType::Nominal(..)) || matches!(right, ReadType::Nominal(..)))
            && left != right
        {
            return Err(invalid());
        }
        match (
            text(value, "op")?,
            left.representation(),
            right.representation(),
        ) {
            ("==", ReadType::Bool, ReadType::Bool)
            | ("==", ReadType::Bytes(_, _), ReadType::Bytes(_, _)) => Ok(()),
            (
                "==" | "<=" | "<" | ">" | ">=",
                ReadType::Unsigned(left),
                ReadType::Unsigned(right),
            ) if left == right => Ok(()),
            _ => Err(invalid()),
        }
    }

    pub(super) fn matches_output(
        &self,
        expression: &Value,
        coordinate: &str,
    ) -> Result<(), ProviderRefusalV1> {
        if !self
            .ty(coordinate)?
            .accepts(&self.expression(expression, 0)?)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn finish(&self) -> Result<(), ProviderRefusalV1> {
        if self.used.len() != self.inventory.len() {
            return Err(invalid());
        }
        Ok(())
    }
}

fn canonical_number(value: &str) -> Result<u64, ProviderRefusalV1> {
    let number: u64 = value.parse().map_err(|_| invalid())?;
    if number.to_string() != value {
        return Err(invalid());
    }
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Map(
            fields
                .into_iter()
                .map(|(key, value)| (Value::Text(key.to_owned()), value))
                .collect(),
        )
    }

    #[test]
    fn source_u8_read_literals_preserve_the_byte_domain() {
        let core = map([]);
        let scope = Scope {
            core: &core,
            exports: &core,
            inventory: BTreeMap::new(),
            available: BTreeMap::new(),
            used: BTreeSet::new(),
            input: &core,
            remaining_type_work: Cell::new(65_536),
        };
        for value in [0_i128, 128, 255] {
            let expression = u8_constant(Value::Integer(value));
            assert_eq!(
                scope.expression(&expression, 0),
                Ok(ReadType::Unsigned(255))
            );
        }
        for (value, kind) in [
            (
                Value::Integer(256),
                crate::ProviderRefusalKind::InvalidSemanticArtifact,
            ),
            (
                Value::Integer(-1),
                crate::ProviderRefusalKind::UnsupportedSemantics,
            ),
            (
                Value::Bytes(vec![255]),
                crate::ProviderRefusalKind::UnsupportedSemantics,
            ),
        ] {
            assert!(
                matches!(scope.expression(&u8_constant(value), 0), Err(ref error)
                if error.kind == kind)
            );
        }
    }
    fn u8_constant(value: Value) -> Value {
        map([
            ("kind", Value::Text("const".into())),
            (
                "value",
                map([
                    ("kind", Value::Text("int".into())),
                    ("width", Value::Text("U8".into())),
                    ("value", value),
                ]),
            ),
        ])
    }

    #[test]
    fn distinct_nominals_without_source_functions_do_not_convert() -> Result<(), ProviderRefusalV1>
    {
        let nominal = |contract: &str| {
            map([
                ("kind", Value::Text("Nominal".into())),
                ("contract", Value::Text(contract.into())),
                ("representation", Value::Text("U64".into())),
            ])
        };
        let core = map([
            ("coordinate", Value::Text("example@1".into())),
            ("types", map([("A", nominal("A")), ("B", nominal("B"))])),
        ]);
        let scope = Scope {
            core: &core,
            exports: &core,
            inventory: BTreeMap::new(),
            available: BTreeMap::new(),
            used: BTreeSet::new(),
            input: &core,
            remaining_type_work: Cell::new(65_536),
        };
        let a = scope.ty("A")?;
        assert!(scope.ty("example@1.A")?.accepts(&a));
        assert!(!scope.ty("B")?.accepts(&a));
        assert!(!scope.ty("U64")?.accepts(&a));
        Ok(())
    }

    /// A Core whose `types` table holds a `Bytes` record of max 7 under each
    /// of `names`, plus `Wide`, a named `Int` record whose width is `Bytes<max=7>`.
    fn out_of_contract_core(names: &[&'static str]) -> Value {
        let bytes = || {
            map([
                ("kind", Value::Text("Bytes".into())),
                ("max", Value::Integer(7)),
            ])
        };
        let mut types: Vec<(&'static str, Value)> =
            names.iter().map(|name| (*name, bytes())).collect();
        types.push((
            "Wide",
            map([
                ("kind", Value::Text("Int".into())),
                ("width", Value::Text("Bytes<max=7>".into())),
            ]),
        ));
        types.push(("X", bytes()));
        map([
            ("coordinate", Value::Text("example@1".into())),
            ("types", map(types)),
        ])
    }

    fn scope_of(core: &Value) -> Scope<'_> {
        Scope {
            core,
            exports: core,
            inventory: BTreeMap::new(),
            available: BTreeMap::new(),
            used: BTreeSet::new(),
            input: core,
            remaining_type_work: Cell::new(65_536),
        }
    }

    /// flyingrobots/echo#1101, form 1: an incomplete `Bytes<…` is structural
    /// text, refused like `warp-core`'s `bounded_bytes`; it is never looked
    /// up in the named table, even when the table defines it.
    #[test]
    fn an_incomplete_bytes_spelling_is_refused_even_when_named() {
        let core = out_of_contract_core(&["Bytes<max=7", "example@1.Bytes<max=7"]);
        let scope = scope_of(&core);
        for name in ["Bytes<max=7", "Bytes<", "example@1.Bytes<max=7"] {
            assert_eq!(scope.ty(name), Err(invalid()), "{name}");
        }
    }

    /// flyingrobots/echo#1101, form 2: `Option<…>` is not a bounded-read
    /// type; it is refused, never looked up in the named table.
    #[test]
    fn an_option_spelling_is_refused_even_when_named() {
        let core = out_of_contract_core(&["Option<X>", "Option<X"]);
        let scope = scope_of(&core);
        for name in ["Option<X>", "Option<X", "example@1.Option<X>"] {
            assert_eq!(scope.ty(name), Err(invalid()), "{name}");
        }
    }

    /// flyingrobots/echo#1101, form 3: a named record of `kind: "Int"` is
    /// refused, as the runtime decoder has no `Int` kind.
    #[test]
    fn a_named_int_record_is_refused() {
        let core = out_of_contract_core(&[]);
        let scope = scope_of(&core);
        for name in ["Wide", "example@1.Wide"] {
            assert_eq!(scope.ty(name), Err(invalid()), "{name}");
        }
    }

    #[test]
    fn named_types_starting_with_u_are_not_unsigned_widths() {
        let core = map([
            ("coordinate", Value::Text("Ucorp.data@1".to_owned())),
            (
                "types",
                map([(
                    "UserBytes",
                    map([
                        ("kind", Value::Text("Bytes".to_owned())),
                        ("max", Value::Integer(32)),
                    ]),
                )]),
            ),
        ]);
        let scope = Scope {
            core: &core,
            exports: &core,
            inventory: BTreeMap::new(),
            available: BTreeMap::new(),
            used: BTreeSet::new(),
            input: &core,
            remaining_type_work: Cell::new(65_536),
        };
        for name in ["UserBytes", "Ucorp.data@1.UserBytes"] {
            assert_eq!(scope.ty(name), Ok(ReadType::Bytes(0, 32)), "{name}");
        }
        for (name, max) in [
            ("U8", u64::from(u8::MAX)),
            ("U16", u64::from(u16::MAX)),
            ("U32", u64::from(u32::MAX)),
            ("U64", u64::MAX),
        ] {
            assert_eq!(scope.ty(name), Ok(ReadType::Unsigned(max)), "{name}");
        }
        for name in ["U0", "U128", "Ucorp.data@1.Unknown"] {
            assert!(scope.ty(name).is_err(), "{name}");
        }
    }
}

#[cfg(test)]
mod variant_tests;

#[cfg(test)]
mod list_tests;

mod variants;

mod matches;

mod lists;
