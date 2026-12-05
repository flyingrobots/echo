// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use std::collections::BTreeMap;

use echo_edict_canonical::CanonicalValueV1 as Value;

use super::model::{
    Comparison, Expr, IdentityIntrinsic, Predicate, RuntimeType, StaticType, MAX_DEPTH,
};
use super::values::{array, bytes, exact_fields, field, map, number, text, text_field};
use super::EvaluationError as Error;

#[cfg(any(test, feature = "parse_probe"))]
thread_local! {
    static PARSER_ENTRIES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many nodes the typing parser has entered on this thread (test only).
#[cfg(any(test, feature = "parse_probe"))]
#[must_use]
pub fn parser_entries() -> u64 {
    PARSER_ENTRIES.with(std::cell::Cell::get)
}

pub struct Parser<'a> {
    pub types: &'a Value,
    pub coordinate: &'a str,
    pub remaining: usize,
    /// The declared types a checked typing certificate gives (C020 T6):
    /// a declared name resolves to its certified type in one step instead
    /// of being expanded again. `None` expands every name.
    pub certified: Option<std::sync::Arc<BTreeMap<String, RuntimeType>>>,
}

/// Runtime-owned grammar; byte work is charged by the caller before scanning.
fn record_fields(spec: &str) -> Result<Vec<(&str, &str)>, Error> {
    let mut boundaries = Vec::new();
    let mut depth = 0_usize;
    for (index, byte) in spec.bytes().enumerate() {
        match byte {
            b'<' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Error::UnsupportedProgram);
                }
            }
            b'>' => depth = depth.checked_sub(1).ok_or(Error::InvalidArtifact)?,
            b',' if depth == 0 => boundaries.push(index),
            _ => {}
        }
    }
    if depth != 0 {
        return Err(Error::InvalidArtifact);
    }
    if spec.is_empty() {
        return Ok(Vec::new());
    }
    boundaries.push(spec.len());
    let mut start = 0;
    let mut fields = Vec::new();
    for end in boundaries {
        let (name, ty) = spec[start..end]
            .split_once(':')
            .ok_or(Error::InvalidArtifact)?;
        let valid = name
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid || ty.is_empty() || fields.last().is_some_and(|(prior, _)| *prior >= name) {
            return Err(Error::InvalidArtifact);
        }
        fields.push((name, ty));
        start = end + 1;
    }
    Ok(fields)
}

impl Parser<'_> {
    /// A type at an intent boundary: input or output. Option values live only
    /// inside helpers; Echo defines no Option wire encoding.
    pub fn boundary_ty(&mut self, name: &str, depth: usize) -> Result<RuntimeType, Error> {
        let ty = self.ty(name, depth)?;
        if ty.holds_option() {
            return Err(Error::UnsupportedProgram);
        }
        Ok(ty)
    }

    pub fn enter(&mut self, depth: usize) -> Result<(), Error> {
        #[cfg(any(test, feature = "parse_probe"))]
        PARSER_ENTRIES.with(|entries| entries.set(entries.get() + 1));
        if depth > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Error::UnsupportedProgram)?;
        Ok(())
    }

    pub fn ty(&mut self, name: &str, depth: usize) -> Result<RuntimeType, Error> {
        self.enter(depth)?;
        if name == "Bool" {
            return Ok(RuntimeType::Bool);
        }
        if let Some(max) = match name {
            "U8" => Some(u64::from(u8::MAX)),
            "U16" => Some(u64::from(u16::MAX)),
            "U32" => Some(u64::from(u32::MAX)),
            "U64" => Some(u64::MAX),
            _ => None,
        } {
            return Ok(RuntimeType::Unsigned(max));
        }
        if name.starts_with("Bytes<") {
            return bounded_bytes(name);
        }
        if let Some(spec) = name.strip_prefix("List<").and_then(|s| s.strip_suffix('>')) {
            let (item, digits) = spec.rsplit_once(",max=").ok_or(Error::InvalidArtifact)?;
            let max: u64 = digits.parse().map_err(|_| Error::InvalidArtifact)?;
            if max.to_string() != digits {
                return Err(Error::InvalidArtifact);
            }
            return Ok(RuntimeType::List {
                item: Some(std::sync::Arc::new(self.ty(item, depth + 1)?)),
                max,
            });
        }
        if let Some(item) = name
            .strip_prefix("Option<")
            .and_then(|s| s.strip_suffix('>'))
        {
            return Ok(RuntimeType::Option(std::sync::Arc::new(
                self.ty(item, depth + 1)?,
            )));
        }
        if let Some(spec) = name
            .strip_prefix("Record<")
            .and_then(|s| s.strip_suffix('>'))
        {
            self.remaining = self
                .remaining
                .checked_sub(spec.len())
                .ok_or(Error::UnsupportedProgram)?;
            let mut fields = Vec::new();
            for (field, ty) in record_fields(spec)? {
                fields.push((field.to_owned(), self.ty(ty, depth + 1)?));
            }
            // Named records arrive in canonical CBOR text-key order. Structural
            // coordinates spell fields lexically; normalize for exact type equality.
            fields.sort_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            return Ok(RuntimeType::Record(fields.into()));
        }
        let name = name
            .strip_prefix(self.coordinate)
            .and_then(|name| name.strip_prefix('.'))
            .unwrap_or(name);
        // A named reference never holds whitespace or `<>,:=` (the Core
        // type-reference grammar's `named-ref`). Such text is a structural
        // spelling this parser did not recognize, such as an incomplete
        // `Bytes<…` or `Option<…`, and is refused rather than looked up in
        // the declarations (flyingrobots/echo#1101).
        if !is_named_ref(name) {
            return Err(Error::InvalidArtifact);
        }
        if let Some(ty) = self.certified.as_ref().and_then(|types| types.get(name)) {
            return Ok(ty.clone());
        }
        let ty = self.definition(name, depth)?;
        // With certified names, a name typed here is kept, so it is
        // expanded once whatever order the names are read in (#1305).
        if let Some(certified) = self.certified.as_mut() {
            std::sync::Arc::make_mut(certified).insert(name.to_owned(), ty.clone());
        }
        Ok(ty)
    }

    /// The type that the declaration of `name` defines, one level deep when
    /// the declared names it reads are certified.
    pub fn definition(&mut self, name: &str, depth: usize) -> Result<RuntimeType, Error> {
        let definition = field(self.types, name)?;
        self.definition_of(name, definition, depth)
    }

    /// [`Self::definition`] of the declaration `definition` of `name`, already
    /// in hand: no lookup in the declarations.
    pub fn definition_of(
        &mut self,
        name: &str,
        definition: &Value,
        depth: usize,
    ) -> Result<RuntimeType, Error> {
        match text_field(definition, "kind")? {
            "Bool" => Ok(RuntimeType::Bool),
            kind @ ("U8" | "U16" | "U32" | "U64") => {
                exact_fields(definition, &["kind"])?;
                self.ty(kind, depth + 1)
            }
            "Nominal" => {
                exact_fields(definition, &["kind", "contract", "representation"])?;
                let contract = text_field(definition, "contract")?;
                if contract != name {
                    return Err(Error::InvalidArtifact);
                }
                Ok(RuntimeType::Nominal(
                    contract.to_owned(),
                    std::sync::Arc::new(
                        self.ty(text_field(definition, "representation")?, depth + 1)?,
                    ),
                ))
            }
            "Bytes" => {
                let min = field(definition, "min").map_or(Ok(0), number)?;
                let max = number(field(definition, "max")?)?;
                if min > max {
                    return Err(Error::InvalidArtifact);
                }
                Ok(RuntimeType::Bytes { min, max })
            }
            "Variant" => self.variant_type(definition, name, depth),
            "Option" => {
                exact_fields(definition, &["kind", "item"])?;
                Ok(RuntimeType::Option(std::sync::Arc::new(
                    self.ty(text_field(definition, "item")?, depth + 1)?,
                )))
            }
            "List" => {
                exact_fields(definition, &["kind", "item", "max"])?;
                Ok(RuntimeType::List {
                    item: Some(std::sync::Arc::new(
                        self.ty(text_field(definition, "item")?, depth + 1)?,
                    )),
                    max: number(field(definition, "max")?)?,
                })
            }
            "Record" => {
                let mut fields = Vec::new();
                for (key, value) in map(field(definition, "fields")?)? {
                    fields.push((text(key)?.to_owned(), self.ty(text(value)?, depth + 1)?));
                }
                Ok(RuntimeType::Record(fields.into()))
            }
            _ => Err(Error::UnsupportedProgram),
        }
    }

    /// The static type a local `ref` carries (`id`, `alphaName`, `type`), if
    /// any. The type only sizes values under `ambyte-tariff/3`, so a missing
    /// or unknown `type` is no type, never a refusal, and parsing it spends
    /// none of the program's node budget.
    fn reference_type(&mut self, reference: &Value, depth: usize) -> Option<RuntimeType> {
        let name = text_field(reference, "type").ok()?;
        let remaining = self.remaining;
        let ty = self.ty(name, depth + 1).ok();
        self.remaining = remaining;
        ty
    }

    pub fn expr(&mut self, value: &Value, depth: usize) -> Result<Expr, Error> {
        self.enter(depth)?;
        match text_field(value, "kind")? {
            "match" => self.match_expression(value, depth),
            "variant" => self.variant_expression(value, depth),
            "local" => {
                exact_fields(value, &["kind", "ref"])?;
                let reference = field(value, "ref")?;
                let ty = self.reference_type(reference, depth);
                Ok(Expr::Local(
                    text_field(reference, "id")?.to_owned(),
                    StaticType(ty),
                ))
            }
            "field" => {
                exact_fields(value, &["kind", "base", "field"])?;
                Ok(Expr::Field(
                    Box::new(self.expr(field(value, "base")?, depth + 1)?),
                    text_field(value, "field")?.to_owned(),
                ))
            }
            "const" => {
                exact_fields(value, &["kind", "value"])?;
                constant(field(value, "value")?)
            }
            "list" => {
                exact_fields(value, &["kind", "values"])?;
                let values = array(field(value, "values")?)?;
                if values.len() > self.remaining {
                    return Err(Error::UnsupportedProgram);
                }
                Ok(Expr::List(
                    values
                        .iter()
                        .map(|value| self.expr(value, depth + 1))
                        .collect::<Result<_, _>>()?,
                ))
            }
            "record" => {
                exact_fields(value, &["kind", "fields"])?;
                let mut fields = Vec::new();
                for (key, expression) in map(field(value, "fields")?)? {
                    fields.push((text(key)?.to_owned(), self.expr(expression, depth + 1)?));
                }
                Ok(Expr::Record(fields))
            }
            "orderedRecord" => {
                exact_fields(value, &["kind", "fields"])?;
                let entries = array(field(value, "fields")?)?;
                if entries.is_empty() || entries.len() > self.remaining {
                    return Err(Error::InvalidArtifact);
                }
                let mut fields: Vec<(String, Expr)> = Vec::new();
                for entry in entries {
                    exact_fields(entry, &["name", "value"])?;
                    let name = text_field(entry, "name")?;
                    if fields.iter().any(|(prior, _)| prior == name) {
                        return Err(Error::InvalidArtifact);
                    }
                    fields.push((
                        name.to_owned(),
                        self.expr(field(entry, "value")?, depth + 1)?,
                    ));
                }
                Ok(Expr::OrderedRecord(fields))
            }
            "if" => {
                exact_fields(value, &["kind", "predicate", "then", "else"])?;
                Ok(Expr::If(
                    Box::new(self.predicate(field(value, "predicate")?, depth + 1)?),
                    Box::new(self.expr(field(value, "then")?, depth + 1)?),
                    Box::new(self.expr(field(value, "else")?, depth + 1)?),
                ))
            }
            "fold" => {
                exact_fields(value, &["kind", "initial", "step", "bound", "stateType"])?;
                Ok(Expr::Fold {
                    initial: Box::new(self.expr(field(value, "initial")?, depth + 1)?),
                    step: text_field(value, "step")?.to_owned(),
                    bound: number(field(value, "bound")?)?,
                    state: self.ty(text_field(value, "stateType")?, 0)?,
                })
            }
            "call" => self.call(value, depth),
            "fail" => {
                exact_fields(value, &["kind", "failure"])?;
                Ok(Expr::Fail(text_field(value, "failure")?.to_owned()))
            }
            _ => Err(Error::UnsupportedProgram),
        }
    }

    fn call(&mut self, value: &Value, depth: usize) -> Result<Expr, Error> {
        exact_fields(value, &["kind", "callee", "args", "typeArgs"])?;
        let callee = text_field(value, "callee")?;
        let args = array(field(value, "args")?)?;
        let types = array(field(value, "typeArgs")?)?;
        if super::list_operations::is_operation(callee) {
            return super::list_operations::parse(self, callee, args, types, depth);
        }
        if super::integer_operations::is_operation(callee) {
            return super::integer_operations::parse(self, callee, args, types, depth);
        }
        if super::option_operations::is_operation(callee) {
            return super::option_operations::parse(self, callee, args, types, depth);
        }
        if let Some(intrinsic) = IdentityIntrinsic::named(callee) {
            return super::identity::parse(self, intrinsic, args, types, depth);
        }
        if callee == "core.bytes.isUtf8" {
            let ([value], [coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes { min, max } = self.ty(text(coordinate)?, depth + 1)? else {
                return Err(Error::UnsupportedProgram);
            };
            return Ok(Expr::ByteUtf8 {
                min,
                max,
                value: Box::new(self.expr(value, depth + 1)?),
            });
        }
        if callee == "core.bytes.count" {
            let ([value, needle], [coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes { min, max } = self.ty(text(coordinate)?, depth + 1)? else {
                return Err(Error::UnsupportedProgram);
            };
            return Ok(Expr::ByteCount {
                min,
                max,
                needle: count_needle(needle)?,
                value: Box::new(self.expr(value, depth + 1)?),
            });
        }
        if callee == "core.bytes.at" {
            let ([value, index], [coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes { min, max } = self.ty(text(coordinate)?, depth + 1)? else {
                return Err(Error::UnsupportedProgram);
            };
            return Ok(Expr::ByteAt {
                min,
                max,
                value: Box::new(self.expr(value, depth + 1)?),
                index: Box::new(self.expr(index, depth + 1)?),
            });
        }
        if callee == "core.bytes.length" {
            let ([value], [coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes { min, max } = self.ty(text(coordinate)?, depth + 1)? else {
                return Err(Error::UnsupportedProgram);
            };
            return Ok(Expr::ByteLength {
                min,
                max,
                value: Box::new(self.expr(value, depth + 1)?),
            });
        }
        if callee == "core.bytes.slice" {
            let ([value, start, end], [coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes { min, max } = self.ty(text(coordinate)?, depth + 1)? else {
                return Err(Error::UnsupportedProgram);
            };
            return Ok(Expr::ByteSlice {
                min,
                max,
                value: Box::new(self.expr(value, depth + 1)?),
                start: Box::new(self.expr(start, depth + 1)?),
                end: Box::new(self.expr(end, depth + 1)?),
            });
        }
        if callee == "core.bytes.concat" {
            let ([left, right], [left_coordinate, right_coordinate]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes {
                min: left_min,
                max: left_max,
            } = self.ty(text(left_coordinate)?, depth + 1)?
            else {
                return Err(Error::UnsupportedProgram);
            };
            let RuntimeType::Bytes {
                min: right_min,
                max: right_max,
            } = self.ty(text(right_coordinate)?, depth + 1)?
            else {
                return Err(Error::UnsupportedProgram);
            };
            left_max
                .checked_add(right_max)
                .ok_or(Error::InvalidArtifact)?;
            return Ok(Expr::ByteConcat {
                left_min,
                left_max,
                right_min,
                right_max,
                left: Box::new(self.expr(left, depth + 1)?),
                right: Box::new(self.expr(right, depth + 1)?),
            });
        }
        if callee == "core.integer.subtract" || callee == "core.integer.add" {
            let ([left, right], [width]) = (args, types) else {
                return Err(Error::UnsupportedProgram);
            };
            let max = match text(width)? {
                "U32" => u64::from(u32::MAX),
                "U64" => u64::MAX,
                _ => return Err(Error::UnsupportedProgram),
            };
            let left = Box::new(self.expr(left, depth + 1)?);
            let right = Box::new(self.expr(right, depth + 1)?);
            return Ok(if callee == "core.integer.add" {
                Expr::UnsignedAdd { max, left, right }
            } else {
                Expr::UnsignedSubtract { max, left, right }
            });
        }
        if !types.is_empty() {
            return Err(Error::UnsupportedProgram);
        }
        let args = args
            .iter()
            .map(|value| self.expr(value, depth + 1))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Expr::Call(callee.to_owned(), args))
    }

    pub fn predicate(&mut self, value: &Value, depth: usize) -> Result<Predicate, Error> {
        self.enter(depth)?;
        if text_field(value, "kind")? == "not" {
            exact_fields(value, &["kind", "value"])?;
            return Ok(Predicate::Not(Box::new(
                self.predicate(field(value, "value")?, depth + 1)?,
            )));
        }
        if matches!(text_field(value, "kind")?, "all" | "any") {
            exact_fields(value, &["kind", "values"])?;
            let values = array(field(value, "values")?)?;
            if values.is_empty() {
                return Err(Error::InvalidArtifact);
            }
            if values.len() > self.remaining {
                return Err(Error::UnsupportedProgram);
            }
            let parsed = values
                .iter()
                .map(|value| self.predicate(value, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(if text_field(value, "kind")? == "all" {
                Predicate::All(parsed)
            } else {
                Predicate::Any(parsed)
            });
        }
        exact_fields(value, &["kind", "op", "left", "right"])?;
        if text_field(value, "kind")? != "compare" {
            return Err(Error::UnsupportedProgram);
        }
        let op = match text_field(value, "op")? {
            "==" => Comparison::Equal,
            "<=" => Comparison::LessOrEqual,
            "<" => Comparison::Less,
            ">" => Comparison::Greater,
            ">=" => Comparison::GreaterOrEqual,
            "!=" => Comparison::NotEqual,
            _ => return Err(Error::UnsupportedProgram),
        };
        Ok(Predicate::Compare {
            op,
            left: self.expr(field(value, "left")?, depth + 1)?,
            right: self.expr(field(value, "right")?, depth + 1)?,
        })
    }

    pub fn projection(
        &mut self,
        value: &Value,
        input_id: &str,
        bindings: &BTreeMap<String, String>,
        capabilities: &BTreeMap<String, String>,
        depth: usize,
    ) -> Result<Expr, Error> {
        self.enter(depth)?;
        match text_field(value, "kind")? {
            "record" => {
                exact_fields(value, &["kind", "fields"])?;
                let mut fields = Vec::new();
                for (key, expression) in map(field(value, "fields")?)? {
                    fields.push((
                        text(key)?.to_owned(),
                        self.projection(expression, input_id, bindings, capabilities, depth + 1)?,
                    ));
                }
                Ok(Expr::Record(fields))
            }
            "source" => {
                exact_fields(value, &["kind", "source", "path"])?;
                let source = field(value, "source")?;
                let id = match text_field(source, "kind")? {
                    "applicationInput" => input_id,
                    "pureBinding" => bindings
                        .get(text_field(source, "bindingId")?)
                        .ok_or(Error::InvalidArtifact)?,
                    "capabilityResult" => capabilities
                        .get(text_field(source, "stepId")?)
                        .ok_or(Error::InvalidArtifact)?,
                    _ => return Err(Error::UnsupportedProgram),
                };
                let mut expression = Expr::local(id.to_owned());
                for (index, segment) in array(field(value, "path")?)?.iter().enumerate() {
                    self.enter(depth + index + 1)?;
                    expression = Expr::Field(Box::new(expression), text(segment)?.to_owned());
                }
                Ok(expression)
            }
            _ => Err(Error::UnsupportedProgram),
        }
    }
}

fn constant(literal: &Value) -> Result<Expr, Error> {
    if text_field(literal, "kind")? == "bool" {
        exact_fields(literal, &["kind", "value"])?;
        let Value::Bool(value) = field(literal, "value")? else {
            return Err(Error::InvalidArtifact);
        };
        return Ok(Expr::constant(Value::Bool(*value)));
    }
    if text_field(literal, "kind")? == "bytes" {
        exact_fields(literal, &["kind", "value"])?;
        return Ok(Expr::constant(Value::Bytes(
            bytes(field(literal, "value")?)?.to_vec(),
        )));
    }
    exact_fields(literal, &["kind", "value", "width"])?;
    if text_field(literal, "kind")? != "int" {
        return Err(Error::UnsupportedProgram);
    }
    let number = number(field(literal, "value")?)?;
    // The literal's width sizes it under `ambyte-tariff/3` (Table 1).
    let width = match text_field(literal, "width")? {
        "U8" if u8::try_from(number).is_ok() => 1,
        "U32" if u32::try_from(number).is_ok() => 4,
        "U64" => 8,
        _ => return Err(Error::UnsupportedProgram),
    };
    Ok(Expr::Constant(Value::Integer(number.into()), Some(width)))
}

/// Whether `name` can be a `named-ref` of the Core type-reference grammar:
/// nonempty, with no whitespace and none of `<`, `>`, `,`, `:` and `=`.
fn is_named_ref(name: &str) -> bool {
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_whitespace() || "<>,:=".contains(c))
}

// Core's canonical structural Bytes coordinates are self-describing. They do
// never obtain their meaning from a caller-defined type-table entry.
fn bounded_bytes(name: &str) -> Result<RuntimeType, Error> {
    let fields = name
        .strip_prefix("Bytes<")
        .and_then(|name| name.strip_suffix('>'))
        .ok_or(Error::InvalidArtifact)?;
    let (min, max) = if let Some(exact) = fields.strip_prefix("exact=") {
        let exact = byte_bound(exact)?;
        (exact, exact)
    } else if let Some(max) = fields.strip_prefix("max=") {
        (0, byte_bound(max)?)
    } else if let Some(bounds) = fields.strip_prefix("min=") {
        let (min, max) = bounds.split_once(",max=").ok_or(Error::InvalidArtifact)?;
        let (min, max) = (byte_bound(min)?, byte_bound(max)?);
        // Equal endpoints have the canonical exact=N spelling.
        if min >= max {
            return Err(Error::InvalidArtifact);
        }
        (min, max)
    } else {
        return Err(Error::InvalidArtifact);
    };
    Ok(RuntimeType::Bytes { min, max })
}

fn byte_bound(value: &str) -> Result<u64, Error> {
    let bound: u64 = value.parse().map_err(|_| Error::InvalidArtifact)?;
    if bound.to_string() != value {
        return Err(Error::InvalidArtifact);
    }
    Ok(bound)
}

/// The counted byte is a Core constant of exactly one byte. Its shape is
/// checked structurally, never inferred from a type.
pub fn count_needle(needle: &Value) -> Result<u8, Error> {
    exact_fields(needle, &["kind", "value"])?;
    if text_field(needle, "kind")? != "const" {
        return Err(Error::UnsupportedProgram);
    }
    let literal = field(needle, "value")?;
    exact_fields(literal, &["kind", "value"])?;
    if text_field(literal, "kind")? != "bytes" {
        return Err(Error::UnsupportedProgram);
    }
    let [byte] = bytes(field(literal, "value")?)? else {
        return Err(Error::UnsupportedProgram);
    };
    Ok(*byte)
}

#[cfg(test)]
mod tests {
    use super::{constant, Error, Value};
    use crate::{
        evaluate::{expression, Meter},
        EvaluationLimits,
    };
    use std::collections::BTreeMap;

    fn integer(value: Value) -> Value {
        Value::Map(vec![
            (Value::Text("kind".into()), Value::Text("int".into())),
            (Value::Text("width".into()), Value::Text("U8".into())),
            (Value::Text("value".into()), value),
        ])
    }

    /// A list literal of `items` U8 constants: `1 + items` parser nodes.
    fn literal(items: usize) -> Value {
        let item = Value::Map(vec![
            (Value::Text("kind".into()), Value::Text("const".into())),
            (Value::Text("value".into()), integer(Value::Integer(1))),
        ]);
        Value::Map(vec![
            (Value::Text("kind".into()), Value::Text("list".into())),
            (
                Value::Text("values".into()),
                Value::Array(vec![item; items]),
            ),
        ])
    }

    /// The parser's node budget, `MAX_PROGRAM_NODES`, is kept where no
    /// certificate covers the walk (#1243): the runtime ABI and imported
    /// types, the declared names, a bounded-read program and the judgment's
    /// operand scans. A program of exactly the budget parses; one node more
    /// is refused.
    #[test]
    fn the_parser_admits_exactly_its_node_budget() {
        use crate::model::MAX_PROGRAM_NODES;
        let empty = Value::Map(vec![]);
        let parse = |items| {
            super::Parser {
                types: &empty,
                coordinate: "app",
                remaining: MAX_PROGRAM_NODES,
                certified: None,
            }
            .expr(&literal(items), 0)
            .map(drop)
        };
        assert_eq!(parse(MAX_PROGRAM_NODES - 1), Ok(()));
        assert_eq!(parse(MAX_PROGRAM_NODES), Err(Error::UnsupportedProgram));
    }

    /// A structural record type of `count - 1` `Bool` fields named `a00000`
    /// upward, then one `Bool` field named `z` followed by `pad` more `z`s.
    fn record_type(count: usize, pad: usize) -> String {
        let mut fields: Vec<String> = (0..count - 1).map(|i| format!("a{i:05}:Bool")).collect();
        fields.push(format!("z{}:Bool", "z".repeat(pad)));
        format!("Record<{}>", fields.join(","))
    }

    /// The same budget bounds type text, as the runtime ABI of an effect
    /// intrinsic is parsed (`runtime_abi.rs`). A structural record costs one
    /// node, one unit per byte of its field text and one node per field type:
    /// for `k` fields as built here that is `13k - 5 + pad` (names of six
    /// bytes, the last of `1 + pad`, `:Bool` and the commas). At the budget
    /// it parses; one byte more is refused.
    #[test]
    fn the_parser_admits_type_text_of_exactly_its_node_budget() {
        use crate::model::MAX_PROGRAM_NODES;
        let count = 5040;
        let pad = MAX_PROGRAM_NODES - (13 * count - 5);
        let empty = Value::Map(vec![]);
        let parse = |name: &str| {
            super::Parser {
                types: &empty,
                coordinate: "app",
                remaining: MAX_PROGRAM_NODES,
                certified: None,
            }
            .ty(name, 0)
            .map(drop)
        };
        assert_eq!(parse(&record_type(count, pad)), Ok(()));
        assert_eq!(
            parse(&record_type(count, pad + 1)),
            Err(Error::UnsupportedProgram)
        );
    }

    #[test]
    fn source_u8_literals_decode_and_materialize_with_existing_scalar_cost() -> Result<(), Error> {
        let limits = EvaluationLimits {
            max_package_bytes: 4096,
            max_input_bytes: 4096,
            max_steps: 2,
            max_allocated_bytes: 64,
            max_output_bytes: 1024,
        };
        for value in [0_i128, 128, 255] {
            let expr = constant(&integer(Value::Integer(value)))?;
            let mut meter = Meter::new(limits);
            assert_eq!(
                expression(&expr, &BTreeMap::new(), &BTreeMap::new(), &mut meter, 0),
                Ok(Value::Integer(value))
            );
            assert_eq!(meter.usage(), (2, 64));
            for (limits, expected) in [
                (
                    EvaluationLimits {
                        max_steps: 1,
                        ..limits
                    },
                    Error::StepBudgetExceeded,
                ),
                (
                    EvaluationLimits {
                        max_allocated_bytes: 63,
                        ..limits
                    },
                    Error::AllocationBudgetExceeded,
                ),
            ] {
                assert_eq!(
                    expression(
                        &expr,
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut Meter::new(limits),
                        0
                    ),
                    Err(expected)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn source_u8_literals_reject_overflow_negative_and_wrong_payloads() {
        for (value, expected) in [
            (Value::Integer(256), Error::UnsupportedProgram),
            (Value::Integer(-1), Error::InvalidArtifact),
            (Value::Bool(true), Error::InvalidArtifact),
            (Value::Bytes(vec![255]), Error::InvalidArtifact),
        ] {
            assert!(matches!(constant(&integer(value)), Err(actual) if actual == expected));
        }
        let mut extra = integer(Value::Integer(255));
        let Value::Map(fields) = &mut extra else {
            unreachable!()
        };
        fields.push((Value::Text("extra".into()), Value::Bool(true)));
        assert!(matches!(constant(&extra), Err(Error::InvalidArtifact)));
    }

    #[test]
    fn byte_constants_reject_text_payloads_and_extra_integer_fields() {
        let kind = (Value::Text("kind".into()), Value::Text("bytes".into()));
        let value = |value| (Value::Text("value".into()), value);
        for malformed in [
            Value::Map(vec![
                kind.clone(),
                value(Value::Text("not raw bytes".into())),
            ]),
            Value::Map(vec![
                kind.clone(),
                value(Value::Bytes(vec![255])),
                (Value::Text("width".into()), Value::Text("U64".into())),
            ]),
            Value::Map(vec![kind]),
        ] {
            assert!(matches!(constant(&malformed), Err(Error::InvalidArtifact)));
        }
    }
}
