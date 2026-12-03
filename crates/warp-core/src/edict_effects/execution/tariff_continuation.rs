// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The `ambyte-tariff/3` charge of the events that still run after a read
//! fails (echo#1263).
//!
//! The specified semantics evaluate every event that does not depend on a
//! failed one, and the oracle charges them; Echo stops at the authored
//! obstruction. So that `C_Echo == C_oracle`, the evaluator walks the rest of
//! the block once more, on a copy of the meter whose steps and allocations are
//! discarded: an expression that does not mention a failed local is evaluated
//! and charged, one that does is not an event, and its operands that do not
//! are charged in its place. A binding of a failed value fails too. Nothing
//! here reads the graph, emits a mutation or changes the outcome.
use crate::edict_pure::{
    evaluate::{expression, predicate, Meter},
    model::{Expr, Helper, Predicate},
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::{BTreeMap, BTreeSet};

use super::{Instruction, MutationKind};

/// A read of one typed atom that records nothing: no node access, no
/// footprint, no reading. `None` when the read would deliver nothing.
pub(super) trait AtomPeek {
    fn peek_atom(&self, address: &Value, max_bytes: u64) -> Option<Vec<u8>>;
}

pub(super) struct Continuation<'p, 'h, 'a> {
    helpers: &'h BTreeMap<String, Helper>,
    locals: BTreeMap<&'p str, Value>,
    failed: BTreeSet<&'p str>,
    meter: Meter,
    atoms: &'a dyn AtomPeek,
}

impl<'p, 'h, 'a> Continuation<'p, 'h, 'a> {
    pub(super) fn new(
        helpers: &'h BTreeMap<String, Helper>,
        locals: BTreeMap<&'p str, Value>,
        failed: &'p str,
        meter: Meter,
        atoms: &'a dyn AtomPeek,
    ) -> Self {
        Self {
            helpers,
            locals,
            failed: BTreeSet::from([failed]),
            meter,
            atoms,
        }
    }

    /// The meter whose tariff charge now includes the continuation.
    pub(super) const fn meter(&self) -> &Meter {
        &self.meter
    }

    #[expect(dead_code, reason = "RED scaffold: atoms is used by the next commit")]
    fn atoms(&self) -> &'a dyn AtomPeek {
        self.atoms
    }

    pub(super) fn block(&mut self, instructions: &'p [Instruction]) {
        for instruction in instructions {
            match instruction {
                Instruction::Let(binding) => self.bind(binding.name.as_str(), &binding.value),
                Instruction::Mutation { kind, binding } => {
                    self.mutation(*kind, binding.name.as_str(), &binding.value);
                }
                Instruction::Require { condition, .. } => self.condition(condition),
                // A read, a branch or a loop after a failed read stops the
                // continuation: what it reads or selects is not known here.
                // Its operands that do not depend on the failure are charged.
                Instruction::Read { binding, .. }
                | Instruction::GraphRead { binding, .. }
                | Instruction::Attempt { binding, .. } => {
                    self.operands_of(&binding.value);
                    return;
                }
                Instruction::Branch { condition, .. } => {
                    self.predicate_operands(condition);
                    return;
                }
                Instruction::For { iterable, .. } => {
                    self.operands_of(iterable);
                    return;
                }
            }
        }
    }

    /// The block's result, after its instructions.
    pub(super) fn result(&mut self, result: &Expr) {
        self.charge(result);
    }

    fn bind(&mut self, name: &'p str, value: &Expr) {
        match self.charge(value) {
            Some(value) => {
                self.locals.insert(name, value);
            }
            None => {
                self.failed.insert(name);
            }
        }
    }

    fn mutation(&mut self, _kind: MutationKind, name: &'p str, value: &Expr) {
        match self.charge(value) {
            Some(_) => {
                // A graph write touches the payload it writes.
                let payload_size = self.meter.last_produced();
                self.meter.tariff_event(payload_size);
                self.locals.insert(name, Value::Map(Vec::new()));
            }
            None => {
                self.failed.insert(name);
            }
        }
    }

    fn condition(&mut self, condition: &Predicate) {
        if mentions_predicate(condition, &self.failed) {
            self.predicate_operands(condition);
        } else {
            let _ = predicate(condition, &self.locals, self.helpers, &mut self.meter, 0);
        }
    }

    /// Evaluates and charges `expr` if it does not depend on a failure;
    /// otherwise charges its independent operands and returns `None`.
    fn charge(&mut self, expr: &Expr) -> Option<Value> {
        if mentions(expr, &self.failed) {
            self.operands_of(expr);
            None
        } else {
            expression(expr, &self.locals, self.helpers, &mut self.meter, 0).ok()
        }
    }

    fn operands_of(&mut self, expr: &Expr) {
        if let Expr::If(condition, yes, no) = expr {
            // A branch whose condition fails selects nothing: both arms are
            // inactive. One whose arm fails still selects, and only the
            // selected arm runs.
            if mentions_predicate(condition, &self.failed) {
                self.predicate_operands(condition);
            } else if let Ok(selected) =
                predicate(condition, &self.locals, self.helpers, &mut self.meter, 0)
            {
                self.meter.tariff_event(1);
                self.charge(if selected { yes } else { no });
            }
            return;
        }
        for operand in operands(expr) {
            self.charge(operand);
        }
        for condition in conditions(expr) {
            self.condition(condition);
        }
    }

    fn predicate_operands(&mut self, condition: &Predicate) {
        match condition {
            Predicate::Compare { left, right, .. } => {
                self.charge(left);
                self.charge(right);
            }
            Predicate::All(items) | Predicate::Any(items) => {
                for item in items {
                    self.condition(item);
                }
            }
            Predicate::Not(item) => self.condition(item),
        }
    }
}

fn mentions(expr: &Expr, failed: &BTreeSet<&str>) -> bool {
    if let Expr::Local(id, _) = expr {
        return failed.contains(id.as_str());
    }
    operands(expr)
        .into_iter()
        .any(|operand| mentions(operand, failed))
        || conditions(expr)
            .into_iter()
            .any(|condition| mentions_predicate(condition, failed))
}

fn mentions_predicate(condition: &Predicate, failed: &BTreeSet<&str>) -> bool {
    match condition {
        Predicate::Compare { left, right, .. } => mentions(left, failed) || mentions(right, failed),
        Predicate::All(items) | Predicate::Any(items) => {
            items.iter().any(|item| mentions_predicate(item, failed))
        }
        Predicate::Not(item) => mentions_predicate(item, failed),
    }
}

/// The operand expressions of `expr`, in evaluation order.
fn operands(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Constant(..) | Expr::Local(..) | Expr::Fail(_) => Vec::new(),
        Expr::Variant { payload, .. } => payload.as_deref().into_iter().collect(),
        Expr::Match(scrutinee, arms) => std::iter::once(&**scrutinee)
            .chain(arms.iter().map(|arm| &arm.body))
            .collect(),
        Expr::Field(value, _)
        | Expr::ListLength { value, .. }
        | Expr::ByteUtf8 { value, .. }
        | Expr::ByteLength { value, .. }
        | Expr::ByteCount { value, .. } => vec![value],
        Expr::Fold { initial, .. } => vec![initial],
        Expr::ListAt { value, index, .. } | Expr::ByteAt { value, index, .. } => {
            vec![value, index]
        }
        Expr::ListAppend { value, item, .. } => vec![value, item],
        Expr::ListConcat { left, right, .. }
        | Expr::ByteConcat { left, right, .. }
        | Expr::UnsignedSubtract { left, right, .. }
        | Expr::UnsignedAdd { left, right, .. }
        | Expr::Integer { left, right, .. } => vec![left, right],
        Expr::ByteSlice {
            value, start, end, ..
        } => vec![value, start, end],
        Expr::List(items) | Expr::Call(_, items) | Expr::Identity(_, items) => {
            items.iter().collect()
        }
        Expr::Option { args, .. } => args.iter().collect(),
        Expr::Record(fields) | Expr::OrderedRecord(fields) => {
            fields.iter().map(|(_, value)| value).collect()
        }
        Expr::If(_, yes, no) => vec![yes, no],
    }
}

fn conditions(expr: &Expr) -> Vec<&Predicate> {
    match expr {
        Expr::If(condition, _, _) => vec![condition],
        _ => Vec::new(),
    }
}
