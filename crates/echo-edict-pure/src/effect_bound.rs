// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns the static `ambyte-tariff/3` bound `U` of an effect
//! intent (echo#1299; placement ruled on echo#1296).
//!
//! It ports the compiler's `Meter::{block, node}` (Amblicit
//! `crates/amblicit-syntax/src/target_ir/effect_bound.rs` at `a448baf2`) on
//! top of the pure pricing of [`crate::static_bound`]. The effect-intent
//! nodes are modelled in `warp-core`, so this module gives the shared crate
//! the minimal shape it needs ([`EffectIntent`]); `warp-core` and Echo's
//! provider lowerer both build it and call [`effect_bound`].
//!
//! The rules: a block is its nodes, then its result. A read touches what it
//! delivers, at its type's maximum `M`; a write touches the whole value it
//! stores. A loop is its iterable plus, for each of its rounds, a
//! loop-round event and its body. A `require` and an attempt add a guard
//! event `5 + 1`. A branch is its predicate, a selection event `5 + 1` and
//! its costliest arm. An external action and input constraints are
//! refused, as the compiler refuses them, never priced as zero.
//!
//! C022 rule 2 takes each round bound from the fact the certificate names.
//! The judgment has already checked every authored bound against the
//! certificate's `rounds`; [`effect_bound`] takes the intent body's
//! certified rounds and refuses a model whose loop and fold bounds are not
//! exactly those, in the order the judgment records them (a loop's
//! iterable, then its bound, then its body; a fold's bound, then its initial
//! value; a `require`'s predicate, then its reason's payload; an attempt's
//! call, then each failure arm's payload). A fold in the intent's `basis`
//! (judged first), which this model does not keep, makes the orders differ:
//! such an intent is refused, never mispriced.
//!
//! A failing guard prices its payload as the compiler does since Amblicit
//! `a448baf2` (amblicit#446, echo#1307): a `require` adds its reason's
//! payload fields after its predicate and guard event, and an attempt adds
//! its costliest failure arm's payload after its call and guard event. The
//! reason envelope is no event.
use crate::model::{Binding, Expr, Helper, Predicate, RuntimeType, MAX_DEPTH};
use crate::static_bound::{BoundError, Pricer, Scope};
use std::collections::BTreeMap;

/// A block: its nodes, then its result expression.
pub struct EffectBlock {
    pub nodes: Vec<EffectNode>,
    pub result: Expr,
}

/// One node of an effect intent's body, as Core states it.
pub enum EffectNode {
    Let(Binding),
    /// An effect call: `binding.value` is its input, `binding.ty` what it
    /// delivers. `writes` when the adapter says the effect writes. `arms`
    /// holds each failure arm that builds a payload: its binder's id and type
    /// and its payload fields, arms and fields in Core's key order
    /// (Amblicit #448, flyingrobots/echo#1312).
    Effect {
        binding: Binding,
        writes: bool,
        arms: Vec<EffectArm>,
    },
    /// A guard: its predicate, then, on the failing path, its reason's
    /// payload fields in Core's key order.
    Require {
        predicate: Predicate,
        payload: Vec<Expr>,
    },
    /// A call to a failing helper, guarded on its outcome. `failures` holds
    /// each failure arm's reason payload fields, arms and fields in Core's
    /// key order.
    Attempt {
        binding: Binding,
        failures: Vec<Vec<Expr>>,
    },
    For {
        binder: String,
        item: RuntimeType,
        iterable: Expr,
        bound: u64,
        body: EffectBlock,
    },
    Branch {
        condition: Predicate,
        then_body: EffectBlock,
        else_body: EffectBlock,
    },
    /// An external action request, which this calculation does not price.
    ExternalAction,
}

/// An effect failure arm that builds a payload: the arm binder, which holds
/// the failure's payload, and the payload's field expressions.
pub struct EffectArm {
    pub binder: String,
    pub binder_type: RuntimeType,
    pub payload: Vec<Expr>,
}

/// An effect intent: its input, its input constraints and its body.
pub struct EffectIntent {
    pub input_id: String,
    pub input_type: RuntimeType,
    pub constraints: Vec<(String, Predicate)>,
    pub body: EffectBlock,
}

type Result<T> = std::result::Result<T, BoundError>;

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(BoundError::Overflow)
}

fn event(t: u64) -> Result<u64> {
    add(5, t)
}

/// The intent's static bound `U` under `ambyte-tariff/3`. `rounds` is the
/// certificate's `rounds` bounds for the intent's body, in order
/// ([`crate::certificate::Recorder::certified_rounds`]); every caller must
/// pass them.
///
/// # Errors
/// [`BoundError`] when a construct is unpriced or unsized, arithmetic
/// overflows, or the loop and fold bounds are not the certified ones.
pub fn effect_bound(
    intent: &EffectIntent,
    helpers: &BTreeMap<String, Helper>,
    named: &BTreeMap<String, RuntimeType>,
    rounds: &[u64],
) -> Result<u64> {
    if !intent.constraints.is_empty() {
        return Err(BoundError::Unsupported("input constraints".into()));
    }
    let mut authored = Vec::new();
    block_bounds(&intent.body, &mut authored, 0)?;
    if authored != rounds {
        return Err(BoundError::Unsupported(
            "round bounds the certificate does not name".into(),
        ));
    }
    let pricer = Pricer::new(helpers, named);
    let mut scope = Scope::from([(intent.input_id.clone(), intent.input_type.clone())]);
    Meter { pricer: &pricer }.block(&intent.body, &mut scope, 0)
}

struct Meter<'a, 'p> {
    pricer: &'a Pricer<'p>,
}

impl Meter<'_, '_> {
    fn block(&self, block: &EffectBlock, scope: &mut Scope, depth: usize) -> Result<u64> {
        if depth > MAX_DEPTH {
            return Err(BoundError::Unsupported("nesting".into()));
        }
        let mut total = 0;
        for node in &block.nodes {
            total = add(total, self.node(node, scope, depth)?)?;
        }
        add(
            total,
            self.pricer.expr_at(&block.result, scope, depth + 1)?.0,
        )
    }

    /// A failure reason's payload: each field's expression. Under
    /// `ambyte-tariff/3` the reason envelope is no event.
    fn payload(&self, payload: &[Expr], scope: &Scope, depth: usize) -> Result<u64> {
        let mut total = 0;
        for value in payload {
            total = add(total, self.pricer.expr_at(value, scope, depth + 2)?.0)?;
        }
        Ok(total)
    }

    fn node(&self, node: &EffectNode, scope: &mut Scope, depth: usize) -> Result<u64> {
        Ok(match node {
            EffectNode::Let(binding) => {
                let charge = self.pricer.expr_at(&binding.value, scope, depth + 1)?.0;
                scope.insert(binding.id.clone(), binding.ty.clone());
                charge
            }
            // The predicate and the guard, then, on the failing path, the
            // reason's payload fields.
            EffectNode::Require { predicate, payload } => add(
                add(
                    self.pricer.predicate_at(predicate, scope, depth + 1)?,
                    event(1)?,
                )?,
                self.payload(payload, scope, depth)?,
            )?,
            EffectNode::Effect {
                binding,
                writes,
                arms,
            } => {
                let (charge, input) = self.pricer.expr_at(&binding.value, scope, depth + 1)?;
                // On a failing path, the costliest arm's payload fields, as
                // an attempt's (Amblicit #448): at most one arm runs. A field
                // reads the arm binder and what precedes the effect.
                let mut arm = 0;
                for effect_arm in arms {
                    let mut arm_scope = scope.clone();
                    arm_scope.insert(effect_arm.binder.clone(), effect_arm.binder_type.clone());
                    arm = arm.max(self.payload(&effect_arm.payload, &arm_scope, depth)?);
                }
                // A read touches what it delivers (at most its output type);
                // a write the whole value it stores.
                let touched = if *writes {
                    input.bytes()?
                } else {
                    crate::static_bound::type_shape(&binding.ty)?.bytes()?
                };
                scope.insert(binding.id.clone(), binding.ty.clone());
                add(add(charge, event(touched)?)?, arm)?
            }
            // The call and the guard, then the costliest failure arm's
            // payload: at most one arm runs. A payload reads only what
            // precedes the attempt.
            EffectNode::Attempt { binding, failures } => {
                let charge = self.pricer.expr_at(&binding.value, scope, depth + 1)?.0;
                let mut arm = 0;
                for payload in failures {
                    arm = arm.max(self.payload(payload, scope, depth)?);
                }
                scope.insert(binding.id.clone(), binding.ty.clone());
                add(add(charge, event(1)?)?, arm)?
            }
            EffectNode::Branch {
                condition,
                then_body,
                else_body,
            } => {
                let arms = self
                    .block(then_body, &mut scope.clone(), depth + 1)?
                    .max(self.block(else_body, &mut scope.clone(), depth + 1)?);
                add(
                    add(
                        self.pricer.predicate_at(condition, scope, depth + 1)?,
                        event(1)?,
                    )?,
                    arms,
                )?
            }
            EffectNode::For {
                binder,
                item,
                iterable,
                bound,
                body,
            } => {
                let mut inner = scope.clone();
                inner.insert(binder.clone(), item.clone());
                let per_round = add(event(0)?, self.block(body, &mut inner, depth + 1)?)?;
                add(
                    self.pricer.expr_at(iterable, scope, depth + 1)?.0,
                    per_round.checked_mul(*bound).ok_or(BoundError::Overflow)?,
                )?
            }
            EffectNode::ExternalAction => {
                return Err(BoundError::Unsupported("external action".into()))
            }
        })
    }
}

/// The round bounds of every loop and fold in `block`, helpers excluded
/// (their folds are certified in their own bodies).
fn block_bounds(block: &EffectBlock, out: &mut Vec<u64>, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(BoundError::Unsupported("nesting".into()));
    }
    for node in &block.nodes {
        match node {
            EffectNode::Let(binding) => {
                expr_bounds(&binding.value, out, depth + 1)?;
            }
            // The judgment types the input, then each arm's payload.
            EffectNode::Effect { binding, arms, .. } => {
                expr_bounds(&binding.value, out, depth + 1)?;
                for value in arms.iter().flat_map(|arm| &arm.payload) {
                    expr_bounds(value, out, depth + 1)?;
                }
            }
            // The judgment types the call, then each arm's payload.
            EffectNode::Attempt { binding, failures } => {
                expr_bounds(&binding.value, out, depth + 1)?;
                for value in failures.iter().flatten() {
                    expr_bounds(value, out, depth + 1)?;
                }
            }
            // The predicate, then the reason's payload.
            EffectNode::Require { predicate, payload } => {
                predicate_bounds(predicate, out, depth + 1)?;
                for value in payload {
                    expr_bounds(value, out, depth + 1)?;
                }
            }
            EffectNode::For {
                iterable,
                bound,
                body,
                ..
            } => {
                expr_bounds(iterable, out, depth + 1)?;
                out.push(*bound);
                block_bounds(body, out, depth + 1)?;
            }
            EffectNode::Branch {
                condition,
                then_body,
                else_body,
            } => {
                predicate_bounds(condition, out, depth + 1)?;
                block_bounds(then_body, out, depth + 1)?;
                block_bounds(else_body, out, depth + 1)?;
            }
            EffectNode::ExternalAction => {}
        }
    }
    expr_bounds(&block.result, out, depth + 1)
}

fn predicate_bounds(predicate: &Predicate, out: &mut Vec<u64>, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(BoundError::Unsupported("nesting".into()));
    }
    match predicate {
        Predicate::Compare { left, right, .. } => {
            expr_bounds(left, out, depth + 1)?;
            expr_bounds(right, out, depth + 1)
        }
        Predicate::All(items) | Predicate::Any(items) => items
            .iter()
            .try_for_each(|item| predicate_bounds(item, out, depth + 1)),
        Predicate::Not(inner) => predicate_bounds(inner, out, depth + 1),
    }
}

fn expr_bounds(expr: &Expr, out: &mut Vec<u64>, depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(BoundError::Unsupported("nesting".into()));
    }
    let mut each = |exprs: &[&Expr]| {
        exprs
            .iter()
            .try_for_each(|e| expr_bounds(e, out, depth + 1))
    };
    match expr {
        Expr::Constant(..) | Expr::Local(..) | Expr::Fail(_) => Ok(()),
        Expr::Variant { payload, .. } => payload.as_deref().map_or(Ok(()), |p| each(&[p])),
        Expr::Match(scrutinee, arms) => {
            let mut all: Vec<&Expr> = vec![scrutinee];
            all.extend(arms.iter().map(|arm| &arm.body));
            each(&all)
        }
        Expr::Field(base, _) => each(&[base]),
        Expr::List(values) | Expr::Call(_, values) | Expr::Identity(_, values) => {
            each(&values.iter().collect::<Vec<_>>())
        }
        Expr::Option { args, .. } => each(&args.iter().collect::<Vec<_>>()),
        Expr::Record(fields) | Expr::OrderedRecord(fields) => {
            each(&fields.iter().map(|(_, v)| v).collect::<Vec<_>>())
        }
        Expr::If(condition, yes, no) => {
            predicate_bounds(condition, out, depth + 1)?;
            expr_bounds(yes, out, depth + 1)?;
            expr_bounds(no, out, depth + 1)
        }
        Expr::Fold { initial, bound, .. } => {
            out.push(*bound);
            expr_bounds(initial, out, depth + 1)
        }
        Expr::ListLength { value, .. }
        | Expr::ByteUtf8 { value, .. }
        | Expr::ByteLength { value, .. }
        | Expr::ByteCount { value, .. } => each(&[value]),
        Expr::ListAt { value, index, .. } | Expr::ByteAt { value, index, .. } => {
            each(&[value, index])
        }
        Expr::ListAppend { value, item, .. } => each(&[value, item]),
        Expr::ByteSlice {
            value, start, end, ..
        } => each(&[value, start, end]),
        Expr::ListConcat { left, right, .. }
        | Expr::ByteConcat { left, right, .. }
        | Expr::UnsignedAdd { left, right, .. }
        | Expr::UnsignedSubtract { left, right, .. }
        | Expr::Integer { left, right, .. } => each(&[left, right]),
    }
}
