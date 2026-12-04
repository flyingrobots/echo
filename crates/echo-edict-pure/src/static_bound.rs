// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the static `ambyte-tariff/3` bound of the pure part of
//! a certified program (echo#1298, placement ruled on echo#1296).
//!
//! It is a port of the pure-expression rules of the compiler's `effectBound`
//! (Amblicit `crates/amblicit-syntax/src/target_ir/effect_bound.rs` at
//! `a448baf2`: `Shape`, `type_shape` and `Meter::{helper_body, predicate,
//! expr, call, composite, record}`), over [`crate::model`]. Echo keeps one
//! copy; the provider lowerer and installation both call it, and the
//! compiler keeps its own, so the two are held equal by test vectors
//! (echo#1296).
//!
//! The rules: each Core node is one event, charged `5 + t` for the logical
//! bytes `t` it touches. Reading a local is no event. A value's size is its
//! static maximum ([`Shape`]): an integer its width, bytes their maximum, a
//! record the sum of its fields, a list its maximum items, an option or a
//! variant its largest payload. A source helper call is a call-overhead
//! event plus the helper's body, priced once at its parameters' maxima. A
//! fold is its initial value plus, per round, a loop-round event, a
//! call-overhead event and the step's body. A branch or a `match` is charged
//! at its costliest arm. `core.list.length` touches its `u64` result,
//! `core.list.at` its index and item. Every other call (a prelude operation
//! or a target pure intrinsic, which Echo's model keeps as its own variants)
//! is one event over its operands and result at their type maxima.
//!
//! Echo's model keeps the Core nodes one to one: each lowered variant
//! (`ByteAt`, `UnsignedAdd`, `Integer`, `Option`, `Identity`, the list
//! operations) is exactly one Core `call`, with the same operands; a
//! `ByteCount` needle, a model field, is the one-byte literal operand it was
//! in Core. Anything this module cannot size
//! or price is refused ([`BoundError`]), never priced as zero, and checked
//! arithmetic refuses overflow.
use crate::evaluate::unsigned_width;
use crate::model::{
    Expr, Helper, IntegerOperation, OptionOperation, Predicate, Program, RuntimeType, MAX_DEPTH,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The lookup fee `a` of `ambyte-tariff/3`; the byte price `b` is 1.
const A: u64 = 5;

/// The static types of the locals in scope, by identity.
pub type Scope = BTreeMap<String, RuntimeType>;

/// Why a bound cannot be established. The caller refuses the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoundError {
    /// A construct this calculation does not price.
    Unsupported(String),
    /// A value whose size has no static maximum.
    Unsized(String),
    /// Checked arithmetic overflowed.
    Overflow,
}

type Result<T> = std::result::Result<T, BoundError>;

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(BoundError::Overflow)
}

fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b).ok_or(BoundError::Overflow)
}

fn event(t: u64) -> Result<u64> {
    add(A, t)
}

fn count(n: usize) -> Result<u64> {
    u64::try_from(n).map_err(|_| BoundError::Overflow)
}

/// The largest size a value can have, in logical bytes, kept per field and
/// per item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Leaf(u64),
    Record(BTreeMap<String, Shape>),
    List { max: u64, item: Box<Shape> },
}

impl Shape {
    /// The shape's total logical bytes.
    ///
    /// # Errors
    /// [`BoundError::Overflow`].
    pub fn bytes(&self) -> Result<u64> {
        match self {
            Self::Leaf(n) => Ok(*n),
            Self::Record(fields) => fields.values().try_fold(0, |acc, f| add(acc, f.bytes()?)),
            Self::List { max, item } => mul(*max, item.bytes()?),
        }
    }

    fn join(&self, other: &Self) -> Result<Self> {
        Ok(match (self, other) {
            (Self::Record(a), Self::Record(b)) if a.keys().eq(b.keys()) => Self::Record(
                a.iter()
                    .zip(b.values())
                    .map(|((k, x), y)| Ok((k.clone(), x.join(y)?)))
                    .collect::<Result<_>>()?,
            ),
            (Self::List { max: m, item: x }, Self::List { max: n, item: y }) => Self::List {
                max: (*m).max(*n),
                item: Box::new(x.join(y)?),
            },
            (a, b) => Self::Leaf(a.bytes()?.max(b.bytes()?)),
        })
    }
}

/// The shape of a value of type `ty` at its maximum.
///
/// # Errors
/// [`BoundError::Unsized`] for a list of no item type or nesting past
/// [`MAX_DEPTH`]; [`BoundError::Overflow`].
pub fn type_shape(ty: &RuntimeType) -> Result<Shape> {
    shape_at(ty, 0)
}

fn shape_at(ty: &RuntimeType, depth: usize) -> Result<Shape> {
    if depth > MAX_DEPTH {
        return Err(BoundError::Unsized("nesting".into()));
    }
    let child = |ty: &RuntimeType| shape_at(ty, depth + 1);
    Ok(match ty {
        RuntimeType::Bool => Shape::Leaf(1),
        RuntimeType::Unsigned(max) => Shape::Leaf(unsigned_width(*max)),
        RuntimeType::Bytes { max, .. } => Shape::Leaf(*max),
        RuntimeType::Nominal(_, inner) => child(inner)?,
        RuntimeType::Record(fields) => Shape::Record(
            fields
                .iter()
                .map(|(k, ty)| Ok((k.clone(), child(ty)?)))
                .collect::<Result<_>>()?,
        ),
        RuntimeType::List { item, max } => Shape::List {
            max: *max,
            item: Box::new(child(
                item.as_deref()
                    .ok_or_else(|| BoundError::Unsized("list of no item type".into()))?,
            )?),
        },
        RuntimeType::Option(item) => Shape::Leaf(child(item)?.bytes()?),
        RuntimeType::Variant { cases, .. } => {
            Shape::Leaf(cases.values().try_fold(0, |acc, ty| {
                Ok::<u64, BoundError>(acc.max(match ty {
                    Some(ty) => child(ty)?.bytes()?,
                    None => 0,
                }))
            })?)
        }
    })
}

/// Prices pure expressions over one program's helpers. A helper's body is
/// priced once and cached.
pub struct Pricer<'p> {
    helpers: &'p BTreeMap<String, Helper>,
    /// The program's declared types by name (the certificate's `names`),
    /// which give a variant constructor its type.
    named: &'p BTreeMap<String, RuntimeType>,
    cache: RefCell<BTreeMap<String, u64>>,
    visiting: RefCell<Vec<String>>,
}

impl<'p> Pricer<'p> {
    #[must_use]
    pub fn new(
        helpers: &'p BTreeMap<String, Helper>,
        named: &'p BTreeMap<String, RuntimeType>,
    ) -> Self {
        Self {
            helpers,
            named,
            cache: RefCell::new(BTreeMap::new()),
            visiting: RefCell::new(Vec::new()),
        }
    }

    /// The bound of one evaluation of helper `name`'s body, its parameters
    /// at their types' maxima.
    ///
    /// # Errors
    /// [`BoundError::Unsupported`] for an unknown, recursive or too deeply
    /// nested helper, and any error of its body.
    pub fn helper_body(&self, name: &str) -> Result<u64> {
        let helper = self
            .helpers
            .get(name)
            .ok_or_else(|| BoundError::Unsupported(format!("call {name}")))?;
        if let Some(units) = self.cache.borrow().get(name) {
            return Ok(*units);
        }
        {
            let visiting = self.visiting.borrow();
            if visiting.iter().any(|v| v == name) || visiting.len() >= MAX_DEPTH {
                return Err(BoundError::Unsupported(format!(
                    "recursive or deep call {name}"
                )));
            }
        }
        self.visiting.borrow_mut().push(name.to_owned());
        let mut scope: Scope = helper
            .params
            .iter()
            .map(|p| (p.id.clone(), p.ty.clone()))
            .collect();
        let units = self.body(&helper.bindings, &helper.result, &mut scope);
        self.visiting.borrow_mut().pop();
        let units = units?;
        self.cache.borrow_mut().insert(name.to_owned(), units);
        Ok(units)
    }

    /// Bindings in order, each in scope for the next, then the result.
    fn body(
        &self,
        bindings: &[crate::model::Binding],
        result: &Expr,
        scope: &mut Scope,
    ) -> Result<u64> {
        let mut units = 0;
        for binding in bindings {
            units = add(units, self.expr(&binding.value, scope)?.0)?;
            scope.insert(binding.id.clone(), binding.ty.clone());
        }
        add(units, self.expr(result, scope)?.0)
    }

    /// An expression's bound and its value's shape.
    ///
    /// # Errors
    /// [`BoundError`] when the expression cannot be sized or priced.
    pub fn expr(&self, expr: &Expr, scope: &Scope) -> Result<(u64, Shape)> {
        self.expr_at(expr, scope, 0)
    }

    /// A predicate's bound.
    ///
    /// # Errors
    /// [`BoundError`] when an operand cannot be sized or priced.
    pub fn predicate(&self, predicate: &Predicate, scope: &Scope) -> Result<u64> {
        self.predicate_at(predicate, scope, 0)
    }

    pub(crate) fn predicate_at(
        &self,
        predicate: &Predicate,
        scope: &Scope,
        depth: usize,
    ) -> Result<u64> {
        if depth > MAX_DEPTH {
            return Err(BoundError::Unsupported("nesting".into()));
        }
        Ok(match predicate {
            Predicate::Not(inner) => add(self.predicate_at(inner, scope, depth + 1)?, event(2)?)?,
            Predicate::All(items) | Predicate::Any(items) => {
                let mut total = event(add(count(items.len())?, 1)?)?;
                for item in items {
                    total = add(total, self.predicate_at(item, scope, depth + 1)?)?;
                }
                total
            }
            Predicate::Compare { left, right, .. } => {
                let (lc, ls) = self.expr_at(left, scope, depth + 1)?;
                let (rc, rs) = self.expr_at(right, scope, depth + 1)?;
                add(
                    add(lc, rc)?,
                    event(add(add(ls.bytes()?, rs.bytes()?)?, 1)?)?,
                )?
            }
        })
    }

    /// The static type of `expr`, where the program states it: what a
    /// `match` needs to type its binders.
    fn static_type(&self, expr: &Expr, scope: &Scope) -> Option<RuntimeType> {
        match expr {
            Expr::Local(id, ty) => ty.0.clone().or_else(|| scope.get(id).cloned()),
            Expr::Field(base, name) => match self.static_type(base, scope)?.representation() {
                RuntimeType::Record(fields) => fields
                    .iter()
                    .find_map(|(field, ty)| (field == name).then(|| ty.clone())),
                _ => None,
            },
            Expr::ListAt { ty, .. } => match ty.representation() {
                RuntimeType::List { item, .. } => item.as_deref().cloned(),
                _ => None,
            },
            Expr::Call(name, _) => self.helpers.get(name).map(|h| h.ty.clone()),
            Expr::Fold { state, .. } => Some(state.clone()),
            Expr::Option {
                operation: OptionOperation::Unwrap | OptionOperation::Default,
                item,
                ..
            } => Some(item.clone()),
            Expr::Variant { identity, .. } => self.variant_type(identity),
            _ => None,
        }
    }

    fn variant_type(&self, identity: &str) -> Option<RuntimeType> {
        self.named.get(identity).cloned().or_else(|| {
            self.named
                .values()
                .find(|ty| {
                    matches!(ty.representation(),
                        RuntimeType::Variant { identity: id, .. } if id == identity)
                })
                .cloned()
        })
    }

    fn local_shape(id: &str, ty: Option<&RuntimeType>, scope: &Scope) -> Result<Shape> {
        let ty = ty
            .or_else(|| scope.get(id))
            .ok_or_else(|| BoundError::Unsized(format!("local {id}")))?;
        type_shape(ty)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per model variant, so every variant's rule is visible together"
    )]
    pub(crate) fn expr_at(&self, expr: &Expr, scope: &Scope, depth: usize) -> Result<(u64, Shape)> {
        if depth > MAX_DEPTH {
            return Err(BoundError::Unsupported("nesting".into()));
        }
        let sub = |e: &Expr| self.expr_at(e, scope, depth + 1);
        Ok(match expr {
            Expr::Local(id, ty) => (0, Self::local_shape(id, ty.0.as_ref(), scope)?),
            Expr::Constant(value, width) => {
                let shape = Shape::Leaf(match value {
                    Value::Null => 0,
                    Value::Bool(_) => 1,
                    Value::Integer(_) => {
                        width.ok_or_else(|| BoundError::Unsized("integer literal".into()))?
                    }
                    Value::Text(s) => count(s.len())?,
                    Value::Bytes(b) => count(b.len())?,
                    _ => return Err(BoundError::Unsupported("constant".into())),
                });
                (event(shape.bytes()?)?, shape)
            }
            Expr::Field(base, field) => {
                let (charge, shape) = sub(base)?;
                let Shape::Record(fields) = &shape else {
                    return Err(BoundError::Unsized(format!(".{field}")));
                };
                let part = fields
                    .get(field)
                    .cloned()
                    .ok_or_else(|| BoundError::Unsized(format!(".{field}")))?;
                let t = add(shape.bytes()?, part.bytes()?)?;
                (add(charge, event(t)?)?, part)
            }
            Expr::Record(fields) | Expr::OrderedRecord(fields) => {
                let mut charge = 0;
                let mut shapes = BTreeMap::new();
                for (name, value) in fields {
                    let (c, s) = sub(value)?;
                    charge = add(charge, c)?;
                    shapes.insert(name.clone(), s);
                }
                let shape = Shape::Record(shapes);
                (add(charge, event(shape.bytes()?)?)?, shape)
            }
            Expr::List(values) => {
                // The item shape starts from the first element, so records
                // and lists keep theirs (Amblicit `a448baf2`, echo#1307).
                let mut charge = 0;
                let mut item: Option<Shape> = None;
                for value in values {
                    let (c, s) = sub(value)?;
                    charge = add(charge, c)?;
                    item = Some(match item {
                        None => s,
                        Some(joined) => joined.join(&s)?,
                    });
                }
                let item = item.unwrap_or(Shape::Leaf(0));
                let shape = Shape::List {
                    max: count(values.len())?,
                    item: Box::new(item),
                };
                (add(charge, event(shape.bytes()?)?)?, shape)
            }
            Expr::ListLength { value, .. } => (add(sub(value)?.0, event(8)?)?, Shape::Leaf(8)),
            Expr::ListAt { value, index, .. } => {
                let (lc, ls) = sub(value)?;
                let (ic, is) = sub(index)?;
                let Shape::List { item, .. } = ls else {
                    return Err(BoundError::Unsized("core.list.at operand".into()));
                };
                let t = add(is.bytes()?, item.bytes()?)?;
                (add(add(lc, ic)?, event(t)?)?, *item)
            }
            Expr::Call(name, args) => {
                let helper = self
                    .helpers
                    .get(name)
                    .ok_or_else(|| BoundError::Unsupported(format!("call {name}")))?;
                let mut charge = event(0)?;
                for arg in args {
                    charge = add(charge, sub(arg)?.0)?;
                }
                let shape = type_shape(&helper.ty)?;
                (add(charge, self.helper_body(name)?)?, shape)
            }
            Expr::If(predicate, then_value, else_value) => {
                let (tc, ts) = sub(then_value)?;
                let (ec, es) = sub(else_value)?;
                let charge = add(
                    add(self.predicate_at(predicate, scope, depth + 1)?, event(1)?)?,
                    tc.max(ec),
                )?;
                (charge, ts.join(&es)?)
            }
            Expr::Fail(_) => (event(0)?, Shape::Leaf(0)),
            Expr::Variant {
                identity, payload, ..
            } => {
                let charge = match payload {
                    Some(p) => sub(p)?.0,
                    None => 0,
                };
                let ty = self
                    .variant_type(identity)
                    .ok_or_else(|| BoundError::Unsized(format!("variant {identity}")))?;
                let shape = type_shape(&ty)?;
                (add(charge, event(shape.bytes()?)?)?, shape)
            }
            Expr::Fold {
                initial,
                step,
                bound,
                state,
            } => {
                let (charge, _) = sub(initial)?;
                // A loop round and a call overhead, then the step's body.
                let round = add(event(0)?, add(event(0)?, self.helper_body(step)?)?)?;
                (add(charge, mul(round, *bound)?)?, type_shape(state)?)
            }
            Expr::Match(scrutinee, arms) => {
                let (charge, scrutinee_shape) = sub(scrutinee)?;
                let cases = match self.static_type(scrutinee, scope) {
                    Some(ty) => match ty.representation() {
                        RuntimeType::Variant { cases, .. } => Some(cases.clone()),
                        _ => None,
                    },
                    None => None,
                };
                let mut costliest = 0;
                let mut shape: Option<Shape> = None;
                for arm in arms {
                    let (c, s) = match &arm.binder {
                        Some(binder) => {
                            let ty = cases
                                .as_ref()
                                .and_then(|cases| cases.get(&arm.case).cloned().flatten())
                                .ok_or_else(|| BoundError::Unsized(format!("binder {binder}")))?;
                            let mut inner = scope.clone();
                            inner.insert(binder.clone(), ty);
                            self.expr_at(&arm.body, &inner, depth + 1)?
                        }
                        None => sub(&arm.body)?,
                    };
                    costliest = costliest.max(c);
                    shape = Some(match shape {
                        Some(previous) => previous.join(&s)?,
                        None => s,
                    });
                }
                let selection = event(scrutinee_shape.bytes()?)?;
                (
                    add(add(charge, selection)?, costliest)?,
                    shape.unwrap_or(Shape::Leaf(0)),
                )
            }
            // Every other call: one event over its operands and its result.
            Expr::ByteUtf8 { value, .. } => self.call(&[value], Shape::Leaf(1), scope, depth)?,
            Expr::ByteAt { value, index, .. } => {
                self.call(&[value, index], Shape::Leaf(1), scope, depth)?
            }
            Expr::ByteLength { value, .. } => self.call(&[value], Shape::Leaf(8), scope, depth)?,
            // Core's needle is a one-byte constant operand, which Echo's
            // model keeps as a field: it is priced as the literal it was.
            Expr::ByteCount { value, needle, .. } => {
                let needle = Expr::Constant(Value::Integer((*needle).into()), Some(1));
                self.call(&[value, &needle], Shape::Leaf(8), scope, depth)?
            }
            Expr::ByteSlice {
                max,
                value,
                start,
                end,
                ..
            } => self.call(&[value, start, end], Shape::Leaf(*max), scope, depth)?,
            Expr::ByteConcat {
                left_max,
                right_max,
                left,
                right,
                ..
            } => self.call(
                &[left, right],
                Shape::Leaf(add(*left_max, *right_max)?),
                scope,
                depth,
            )?,
            // A `checked*` result is an option of the word: the same size.
            Expr::UnsignedAdd { max, left, right }
            | Expr::UnsignedSubtract { max, left, right }
            | Expr::Integer {
                operation:
                    IntegerOperation::CheckedAdd
                    | IntegerOperation::CheckedSub
                    | IntegerOperation::CheckedMul
                    | IntegerOperation::CheckedDiv
                    | IntegerOperation::CheckedRem
                    | IntegerOperation::Min
                    | IntegerOperation::Max,
                max,
                left,
                right,
            } => self.call(
                &[left, right],
                Shape::Leaf(unsigned_width(*max)),
                scope,
                depth,
            )?,
            Expr::Option {
                operation,
                item,
                args,
            } => {
                let result = match operation {
                    OptionOperation::IsSome => Shape::Leaf(1),
                    OptionOperation::Some | OptionOperation::None => {
                        Shape::Leaf(type_shape(item)?.bytes()?)
                    }
                    OptionOperation::Default | OptionOperation::Unwrap => type_shape(item)?,
                };
                self.call(&args.iter().collect::<Vec<_>>(), result, scope, depth)?
            }
            Expr::ListAppend { ty, value, item } => {
                self.call(&[value, item], type_shape(ty)?, scope, depth)?
            }
            Expr::ListConcat {
                left_type,
                right_type,
                left,
                right,
            } => {
                let result = match (type_shape(left_type)?, type_shape(right_type)?) {
                    (Shape::List { max: n, item }, Shape::List { max: m, .. }) => Shape::List {
                        max: add(n, m)?,
                        item,
                    },
                    _ => return Err(BoundError::Unsized("core.list.concat operand".into())),
                };
                self.call(&[left, right], result, scope, depth)?
            }
            Expr::Identity(_, args) => self.call(
                &args.iter().collect::<Vec<_>>(),
                type_shape(&crate::identity::id_type())?,
                scope,
                depth,
            )?,
        })
    }

    /// A prelude operation or target pure intrinsic: one event over its
    /// operands and its result.
    fn call(
        &self,
        args: &[&Expr],
        result: Shape,
        scope: &Scope,
        depth: usize,
    ) -> Result<(u64, Shape)> {
        let mut charge = 0;
        let mut touched = 0;
        for arg in args {
            let (c, s) = self.expr_at(arg, scope, depth + 1)?;
            charge = add(charge, c)?;
            touched = add(touched, s.bytes()?)?;
        }
        touched = add(touched, result.bytes()?)?;
        Ok((add(charge, event(touched)?)?, result))
    }
}

/// The static bound of a pure program: its bindings and result, with the
/// input at its type's maximum. Input constraints are not priced by the
/// compiler's calculation, so a program with any is refused.
///
/// # Errors
/// [`BoundError`] when the program cannot be sized or priced.
pub fn pure_bound(program: &Program, named: &BTreeMap<String, RuntimeType>) -> Result<u64> {
    if !program.constraints.is_empty() {
        return Err(BoundError::Unsupported("input constraints".into()));
    }
    let pricer = Pricer::new(&program.helpers, named);
    let mut scope = Scope::from([(program.input_id.clone(), program.input_type.clone())]);
    pricer.body(&program.bindings, &program.result, &mut scope)
}
