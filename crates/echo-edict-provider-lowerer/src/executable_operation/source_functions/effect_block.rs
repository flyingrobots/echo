// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Lowerer-owned judgment of one block of an authored effect body: its
//! instructions in order and, under the structured contract, bounded loops
//! and statement branches with their own scopes.
//!
//! The worst case of a block is the sum of its nodes. A loop costs its
//! iterable once and then, `bound` times, one step, the validation of its
//! binder's type and its body; a branch costs its predicate and the larger of
//! its arms. Mutations multiply and add the same way, and the largest
//! obstruction payload is the largest of any path.
use super::effect_intent::{abi, EffectSite};
use super::{
    exact, get, includes, list, members, number, shape, string, Check, Cost, Judgment, Scope, Ty,
    Value,
};
use crate::executable_operation::effect_program::GraphReads;
use crate::executable_operation::intrinsic_names::operation;
use crate::refusal_reason::{RefusalReason as R, Trail};
use std::collections::{BTreeMap, BTreeSet};

/// The worst case of one block.
#[derive(Clone, Copy, Default)]
pub(super) struct Totals {
    pub(super) cost: Cost,
    /// The most mutations the block emits.
    pub(super) mutations: u64,
    /// The largest obstruction payload any failure inside the block encodes.
    pub(super) obstruction_output: u64,
}
impl Totals {
    fn then(self, other: Self) -> Check<Self> {
        Ok(Self {
            cost: self.cost.plus(other.cost)?,
            mutations: self.mutations.checked_add(other.mutations).ok_or(())?,
            obstruction_output: self.obstruction_output.max(other.obstruction_output),
        })
    }
    fn either(self, other: Self) -> Self {
        Self {
            cost: self.cost.maximum(other.cost),
            mutations: self.mutations.max(other.mutations),
            obstruction_output: self.obstruction_output.max(other.obstruction_output),
        }
    }
    fn times(self, count: u64) -> Check<Self> {
        Ok(Self {
            cost: Cost {
                steps: self.cost.steps.checked_mul(count).ok_or(())?,
                bytes: self.cost.bytes.checked_mul(count).ok_or(())?,
            },
            mutations: self.mutations.checked_mul(count).ok_or(())?,
            obstruction_output: self.obstruction_output,
        })
    }
    fn costing(cost: Cost) -> Self {
        Self {
            cost,
            ..Self::default()
        }
    }
}

/// The locals a block declares, not yet claimed by a node.
pub(super) type Pending<'a> = BTreeMap<&'a str, &'a Value>;

/// State shared by every block of one body.
pub(super) struct Walk<'s, 't> {
    pub(super) sites: &'s BTreeMap<usize, EffectSite>,
    /// The next instruction's position in the pre-order walk, the key the
    /// lowering relation gave each effect site.
    pub(super) index: usize,
    /// Every local claimed anywhere in the body: identities are unique
    /// across the whole intent.
    pub(super) claimed: BTreeSet<String>,
    /// The package's graph-read declaration (echo#982).
    pub(super) graph: Option<GraphReads<'s>>,
    /// The running check and the node it judges.
    pub(super) trail: &'t mut Trail,
}

impl Walk<'_, '_> {
    /// Judges `check` inside the child `segment`, which is left once the
    /// child is accepted.
    fn within<T>(
        &mut self,
        segment: &str,
        reason: R,
        check: impl FnOnce(&mut Self) -> Check<T>,
    ) -> Check<T> {
        self.trail.enter(segment);
        self.trail.mark(reason);
        let value = check(self)?;
        self.trail.leave();
        Ok(value)
    }
}

impl<'a> Judgment<'a> {
    /// A block's local table, each declaration well formed and unique.
    pub(super) fn block_locals(&mut self, body: &'a Value) -> Check<Pending<'a>> {
        exact(body, &["locals", "nodes", "result"])?;
        let mut pending = BTreeMap::new();
        for declaration in list(get(body, "locals")?)? {
            exact(declaration, &["id", "type", "alphaName"])?;
            string(get(declaration, "alphaName")?)?;
            self.ty(string(get(declaration, "type")?)?, 0)?;
            if pending
                .insert(string(get(declaration, "id")?)?, declaration)
                .is_some()
            {
                return Err(());
            }
        }
        Ok(pending)
    }

    /// Judges a block's nodes in order in `scope`, claiming each local it
    /// introduces from `pending`, which must end empty.
    pub(super) fn effect_block(
        &mut self,
        body: &'a Value,
        scope: &mut Scope<'a>,
        mut pending: Pending<'a>,
        walk: &mut Walk<'_, '_>,
    ) -> Check<Totals> {
        let mut totals = Totals::default();
        for (position, node) in list(get(body, "nodes")?)?.iter().enumerate() {
            walk.trail.enter(format!("nodes/{position}"));
            walk.trail.mark(R::NodeKind);
            // Every node, control or instruction, is one runtime step.
            totals = totals.then(Totals::costing(Cost { steps: 1, bytes: 0 }))?;
            let node_totals = match string(get(node, "kind")?)? {
                "for" => self.effect_loop(node, scope, walk)?,
                "branch" => self.effect_branch(node, scope, walk)?,
                kind => {
                    let index = walk.index;
                    walk.index = index.checked_add(1).ok_or(())?;
                    let site = walk.sites.get(&index);
                    self.effect_instruction(kind, node, site, scope, &mut pending, walk)?
                }
            };
            walk.trail.mark(R::CostOverflow);
            totals = totals.then(node_totals)?;
            walk.trail.leave();
        }
        // Every local the block declares is introduced by one of its nodes.
        walk.trail.mark(R::LocalClaim);
        if !pending.is_empty() {
            return Err(());
        }
        Ok(totals)
    }

    /// `for binder in iter bounded n`: the literal bound covers the
    /// iterable's list type and the binder, the body's own first claim,
    /// accepts its items.
    fn effect_loop(
        &mut self,
        node: &'a Value,
        scope: &Scope<'a>,
        walk: &mut Walk<'_, '_>,
    ) -> Check<Totals> {
        exact(node, &["kind", "binder", "iter", "bound", "body"])?;
        let iter = get(node, "iter")?;
        let iterable = walk.within("iter", R::Expression, |_| {
            self.expression(iter, scope, true, 0)
        })?;
        let iterable_cost = self.effect_value(iter, iterable.cost)?;
        walk.trail.mark(R::LoopBound);
        let Ty::List(item, max) = iterable.ty.representation().clone() else {
            return Err(());
        };
        let bound = get(node, "bound")?;
        exact(bound, &["kind", "value"])?;
        if string(get(bound, "kind")?)? != "literal" {
            return Err(());
        }
        let bound = number(get(bound, "value")?)?;
        if max > bound {
            return Err(());
        }
        let body = get(node, "body")?;
        walk.trail.enter("body");
        walk.trail.mark(R::BlockLocals);
        let mut pending = self.block_locals(body)?;
        let mut child = scope.clone();
        let binder = get(node, "binder")?;
        walk.trail.mark(R::LocalClaim);
        claim(binder, &mut pending, walk)?;
        walk.trail.mark(R::LoopBinder);
        let binder_ty = self.declaration(binder, &mut child)?;
        if item.is_some_and(|item| !includes(&binder_ty, &item)) {
            return Err(());
        }
        let body = self.effect_block(body, &mut child, pending, walk)?;
        walk.trail.leave();
        walk.trail.mark(R::CostOverflow);
        let iteration = Totals::costing(Cost {
            steps: shape(&binder_ty)?.1.checked_add(1).ok_or(())?,
            bytes: 0,
        })
        .then(body)?;
        Totals::costing(iterable_cost).then(iteration.times(bound)?)
    }

    /// `if predicate { then } else { else }`: each arm in its own scope; the
    /// worst case is the larger arm.
    fn effect_branch(
        &mut self,
        node: &'a Value,
        scope: &Scope<'a>,
        walk: &mut Walk<'_, '_>,
    ) -> Check<Totals> {
        exact(node, &["kind", "predicate", "then", "else"])?;
        // A branch predicate is not a fact for either arm.
        let condition = get(node, "predicate")?;
        let (copying, _) = walk.within("predicate", R::Expression, |_| {
            self.predicate(condition, scope, true, 0)
        })?;
        let predicate = self.effect_condition(condition, copying)?;
        let mut arms = Vec::with_capacity(2);
        for arm in ["then", "else"] {
            let body = get(node, arm)?;
            walk.trail.enter(arm);
            walk.trail.mark(R::BlockLocals);
            let pending = self.block_locals(body)?;
            let mut child = scope.clone();
            arms.push(self.effect_block(body, &mut child, pending, walk)?);
            walk.trail.leave();
        }
        walk.trail.mark(R::CostOverflow);
        let [then, otherwise] = arms.as_slice() else {
            return Err(());
        };
        Totals::costing(predicate).then(then.either(*otherwise))
    }

    /// One `let`, `require` or `effect` node, with the effect site the
    /// lowering relation established for it, if any.
    #[allow(
        clippy::too_many_lines,
        reason = "One node's scope, proof and cost are judged together."
    )]
    fn effect_instruction(
        &mut self,
        kind: &str,
        node: &'a Value,
        site: Option<&EffectSite>,
        scope: &mut Scope<'a>,
        pending: &mut Pending<'a>,
        walk: &mut Walk<'_, '_>,
    ) -> Check<Totals> {
        match kind {
            "let" => {
                exact(node, &["kind", "binding", "value"])?;
                if site.is_some() {
                    return Err(());
                }
                walk.trail.mark(R::LocalClaim);
                claim(get(node, "binding")?, pending, walk)?;
                let value = get(node, "value")?;
                let fact = walk.within("value", R::Expression, |_| {
                    self.expression(value, scope, true, 0)
                })?;
                walk.trail.mark(R::BindingType);
                let ty = self.declaration(get(node, "binding")?, scope)?;
                if !includes(&ty, &fact.ty) {
                    return Err(());
                }
                walk.trail.mark(R::Expression);
                self.record_bound(get(node, "binding")?, value, &ty)?;
                walk.trail.mark(R::CostOverflow);
                let work = self.effect_value(value, fact.cost)?;
                self.effect_bound(get(node, "binding")?, value)?;
                Ok(Totals::costing(work.plus(Cost {
                    steps: shape(&ty)?.1,
                    bytes: 0,
                })?))
            }
            "attempt" => {
                exact(node, &["kind", "binding", "value", "failureMap"])?;
                if site.is_some() {
                    return Err(());
                }
                walk.trail.mark(R::LocalClaim);
                claim(get(node, "binding")?, pending, walk)?;
                // Each arm's payload reads only what precedes the attempt.
                let mut worst = Cost::default();
                let mut obstruction_output = 0;
                walk.trail.enter("failureMap");
                walk.trail.mark(R::Obstruction);
                for (_, reason) in members(get(node, "failureMap")?)? {
                    let (charge, encoded) = self.obstruction(reason, scope)?;
                    worst = worst.maximum(charge);
                    obstruction_output = obstruction_output.max(encoded);
                }
                walk.trail.leave();
                let value = get(node, "value")?;
                let fact = walk.within("value", R::Expression, |_| {
                    self.expression(value, scope, true, 0)
                })?;
                walk.trail.mark(R::BindingType);
                let ty = self.declaration(get(node, "binding")?, scope)?;
                if !includes(&ty, &fact.ty) {
                    return Err(());
                }
                walk.trail.mark(R::CostOverflow);
                let work = self.effect_value(value, fact.cost)?;
                self.effect_bound(get(node, "binding")?, value)?;
                // The call runs, then either its result is validated or
                // exactly one arm's payload is built: charge the larger.
                // The shared executor binds the result without validating
                // it, so under the schedule success adds nothing.
                let validations = if self.shared { 0 } else { shape(&ty)?.1 };
                Ok(Totals {
                    cost: work.plus(worst.maximum(Cost {
                        steps: validations,
                        bytes: 0,
                    }))?,
                    mutations: 0,
                    obstruction_output,
                })
            }
            "require" => {
                exact(node, &["kind", "predicate", "onFailure"])?;
                if site.is_some() {
                    return Err(());
                }
                // A require refuses later work; it is not a proof for it.
                let condition = get(node, "predicate")?;
                let copying = walk
                    .within("predicate", R::Expression, |_| {
                        self.predicate(condition, scope, true, 0)
                    })?
                    .0;
                let mut cost = self.effect_condition(condition, copying)?;
                walk.trail.enter("onFailure");
                walk.trail.mark(R::Require);
                let failure = get(node, "onFailure")?;
                exact(failure, &["kind", "reason"])?;
                if string(get(failure, "kind")?)? != "terminal" {
                    return Err(());
                }
                let reason = get(failure, "reason")?;
                exact(reason, &["reasonKind", "payload"])?;
                if string(get(reason, "reasonKind")?)?.is_empty() {
                    return Err(());
                }
                // On failure the runtime builds this record and encodes it as
                // the obstruction payload, under the result's output ceiling.
                let mut fields = BTreeMap::new();
                let mut payload = Cost {
                    steps: 1,
                    bytes: 64,
                };
                let entries = members(get(reason, "payload")?)?;
                for (name, value) in entries {
                    let name = string(name)?;
                    let fact = self.expression(value, scope, true, 0)?;
                    payload = payload.plus(fact.cost)?.plus(Cost {
                        steps: 0,
                        bytes: 64_u64.checked_add(name.len() as u64).ok_or(())?,
                    })?;
                    if fields.insert(name.to_owned(), fact.ty).is_some() {
                        return Err(());
                    }
                }
                let pairs: Vec<_> = entries.iter().map(|(name, value)| (name, value)).collect();
                if let Some(shared) = self.effect_payload(&pairs)? {
                    payload = shared;
                }
                let (scratch, _, encoded, _) = shape(&Ty::Record(fields))?;
                cost = cost.plus(payload)?.plus(scratch)?;
                walk.trail.leave();
                Ok(Totals {
                    cost,
                    mutations: 0,
                    obstruction_output: encoded,
                })
            }
            "effect" => self.effect_call(node, site.ok_or(())?, scope, pending, walk),
            _ => Err(()),
        }
    }

    fn effect_call(
        &mut self,
        node: &'a Value,
        site: &EffectSite,
        scope: &mut Scope<'a>,
        pending: &mut Pending<'a>,
        walk: &mut Walk<'_, '_>,
    ) -> Check<Totals> {
        exact(
            node,
            &["kind", "binding", "effect", "input", "obstructionMap"],
        )?;
        let input = get(node, "input")?;
        let fact = walk.within("input", R::Expression, |_| {
            self.expression(input, scope, true, 0)
        })?;
        walk.trail.mark(R::EffectInput);
        let expected = self.ty(&site.input, 0)?;
        if !includes(&expected, &fact.ty) {
            return Err(());
        }
        walk.trail.mark(R::EffectAbi);
        let output = self.ty(&site.output, 0)?;
        let charge = match site.graph_read() {
            Some(read) => self.graph_read(read, &expected, &output, walk.graph)?,
            None => abi(&site.intrinsic, &expected, &output)?,
        };
        let mutations = u64::from(
            operation(&site.intrinsic) != Some("node-atom-read") && site.graph_read().is_none(),
        );
        let mut cost = Cost::default();
        let mut obstruction_output = 0;
        let arms = members(get(node, "obstructionMap")?)?;
        if !arms.is_empty() {
            // A mapped read failure encodes an empty payload.
            let (scratch, _, encoded, _) = shape(&Ty::Record(BTreeMap::new()))?;
            cost = cost.plus(scratch)?;
            obstruction_output = encoded;
        }
        walk.trail.mark(R::LocalClaim);
        // At most one arm runs: the costliest arm payload is charged, as an
        // `attempt` arm's (Amblicit #448, flyingrobots/echo#1312). A bare arm
        // builds nothing beyond the empty record above.
        let mut payloads = Cost::default();
        for (_, arm) in arms {
            let payload = super::super::map_field(arm, "payload");
            if payload.is_some() {
                exact(arm, &["binder", "value", "payload"])?;
            } else {
                exact(arm, &["binder", "value"])?;
            }
            let binder = get(arm, "binder")?;
            claim(binder, pending, walk)?;
            let reason = get(arm, "value")?;
            exact(reason, &["kind", "callee", "args", "typeArgs"])?;
            if string(get(reason, "kind")?)? != "call"
                || !list(get(reason, "args")?)?.is_empty()
                || !list(get(reason, "typeArgs")?)?.is_empty()
            {
                return Err(());
            }
            if let Some(payload) = payload {
                // The fields read the arm binder, which holds the failure's
                // payload (the effect's input), and what precedes the effect.
                let entries = members(payload)?;
                if entries.is_empty() {
                    return Err(());
                }
                let mut arm_scope = scope.clone();
                self.declaration(binder, &mut arm_scope)?;
                self.effect_binder(binder)?;
                let (charge, encoded) = self.payload_record(entries, &arm_scope)?;
                payloads = payloads.maximum(charge);
                obstruction_output = obstruction_output.max(encoded);
            }
        }
        cost = cost.plus(payloads)?;
        claim(get(node, "binding")?, pending, walk)?;
        walk.trail.mark(R::EffectOutput);
        let declared = self.declaration(get(node, "binding")?, scope)?;
        if declared != output {
            return Err(());
        }
        walk.trail.mark(R::CostOverflow);
        let work = self.effect_value(input, fact.cost)?;
        cost = cost
            .plus(work)?
            .plus(Cost {
                steps: shape(&expected)?.1,
                bytes: 0,
            })?
            .plus(charge)?;
        Ok(Totals {
            cost,
            mutations,
            obstruction_output,
        })
    }
}

/// Claims `local` from the block's own table, once in the whole body.
pub(super) fn claim<'a>(
    local: &'a Value,
    pending: &mut Pending<'a>,
    walk: &mut Walk<'_, '_>,
) -> Check<()> {
    let id = string(get(local, "id")?)?;
    if pending.remove(id) == Some(local) && walk.claimed.insert(id.to_owned()) {
        Ok(())
    } else {
        Err(())
    }
}

impl<'a> Judgment<'a> {
    /// A terminal obstruction reason: what building and encoding its payload
    /// costs, and the payload's largest encoding.
    fn obstruction(&mut self, reason: &'a Value, scope: &Scope<'a>) -> Check<(Cost, u64)> {
        exact(reason, &["reasonKind", "payload"])?;
        if string(get(reason, "reasonKind")?)?.is_empty() {
            return Err(());
        }
        self.payload_record(members(get(reason, "payload")?)?, scope)
    }

    /// An obstruction payload record of `entries`: what building and encoding
    /// it costs, and its largest encoding.
    fn payload_record(
        &mut self,
        entries: &'a [(Value, Value)],
        scope: &Scope<'a>,
    ) -> Check<(Cost, u64)> {
        // On failure the runtime builds this record and encodes it as the
        // obstruction payload, under the result's output ceiling.
        let mut fields = BTreeMap::new();
        let mut payload = Cost {
            steps: 1,
            bytes: 64,
        };
        for (name, value) in entries {
            let name = string(name)?;
            let fact = self.expression(value, scope, true, 0)?;
            payload = payload.plus(fact.cost)?.plus(Cost {
                steps: 0,
                bytes: 64_u64.checked_add(name.len() as u64).ok_or(())?,
            })?;
            if fields.insert(name.to_owned(), fact.ty).is_some() {
                return Err(());
            }
        }
        let pairs: Vec<_> = entries.iter().map(|(name, value)| (name, value)).collect();
        if let Some(shared) = self.effect_payload(&pairs)? {
            payload = shared;
        }
        let (scratch, _, encoded, _) = shape(&Ty::Record(fields))?;
        Ok((payload.plus(scratch)?, encoded))
    }
}
