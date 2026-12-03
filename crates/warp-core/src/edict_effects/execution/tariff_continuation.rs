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
//! are charged in its place. A binding of a failed value fails too. An
//! independent atom read is performed through [`AtomPeek`], which records
//! no access or footprint, and charged what it delivers (`5 + n`, or 5 if it
//! fails, which makes its dependents inactive); an independent outgoing-edge
//! or closure read likewise, through [`AtomPeek::peek_graph`]. A graph read
//! that would end the frame stops the walk. An independent branch charges
//! its condition, its selection and the arm it takes; an independent loop
//! charges each entered round and its body. Nothing here records a read,
//! emits a mutation or changes the outcome.
use crate::edict_pure::{
    evaluate::{expression, predicate, Meter},
    model::{Expr, Helper, Predicate},
    tariff_size::typed_size,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::{BTreeMap, BTreeSet};

use super::{GraphRead, Instruction, MutationKind};

/// What a non-recording atom or graph read found.
pub(super) enum GraphPeek {
    /// The value the recording read would deliver.
    Delivered(Value),
    /// The recording read would deliver nothing (an authored obstruction).
    Failed,
    /// The recording read would end the frame; the walk stops here.
    Unknown,
}

/// Reads that record nothing: no node access, no footprint, no reading.
pub(super) trait AtomPeek {
    /// A typed atom read: its bytes, an authored obstruction, or
    /// [`GraphPeek::Unknown`] where the recording read would end the frame
    /// (outside the aperture, or refused by the footprint law or schema).
    fn peek_atom(&self, address: &Value, max_bytes: u64) -> GraphPeek;
    /// An outgoing-edge or closure read of `input`. Its selector's events
    /// are charged to `meter`, as on the recording path.
    fn peek_graph(&mut self, read: &GraphRead, input: &Value, meter: &mut Meter) -> GraphPeek;
}

pub(super) struct Continuation<'p, 'h, 'a> {
    helpers: &'h BTreeMap<String, Helper>,
    locals: BTreeMap<&'p str, Value>,
    failed: BTreeSet<&'p str>,
    meter: Meter,
    atoms: &'a mut dyn AtomPeek,
}

impl<'p, 'h, 'a> Continuation<'p, 'h, 'a> {
    pub(super) fn new(
        helpers: &'h BTreeMap<String, Helper>,
        locals: BTreeMap<&'p str, Value>,
        failed: &'p str,
        meter: Meter,
        atoms: &'a mut dyn AtomPeek,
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

    /// Charges a block; `false` when it stopped at a graph read that would
    /// end the frame or at the frame's ceilings.
    pub(super) fn block(&mut self, instructions: &'p [Instruction]) -> bool {
        for instruction in instructions {
            // The walk is bounded by the frame's ceilings, with a step per
            // instruction as on the recording path.
            let _ = self.meter.charge_steps(1);
            if self.meter.exceeded() {
                return false;
            }
            match instruction {
                Instruction::Let(binding) | Instruction::Attempt { binding, .. } => {
                    self.bind(binding.name.as_str(), &binding.value);
                }
                Instruction::Mutation { kind, binding } => {
                    self.mutation(*kind, binding.name.as_str(), &binding.value);
                }
                Instruction::Require { condition, .. } => self.guard(condition),
                Instruction::Read {
                    binding, max_bytes, ..
                } => {
                    if !self.read(binding.name.as_str(), &binding.value, *max_bytes) {
                        return false;
                    }
                }
                Instruction::GraphRead { binding, read, .. } => {
                    if !self.graph_read(binding.name.as_str(), &binding.value, &binding.ty, read) {
                        return false;
                    }
                }
                Instruction::Branch {
                    condition,
                    then_body,
                    else_body,
                } => {
                    if mentions_predicate(condition, &self.failed) {
                        // A dependent branch selects nothing: 0 beyond its
                        // independent operands.
                        self.predicate_operands(condition);
                        continue;
                    }
                    let Ok(selected) =
                        predicate(condition, &self.locals, self.helpers, &mut self.meter, 0)
                    else {
                        continue;
                    };
                    self.meter.tariff_event(1);
                    if !self.block(if selected { then_body } else { else_body }) {
                        return false;
                    }
                }
                Instruction::For {
                    binder,
                    iterable,
                    body,
                    ..
                } => {
                    if !self.for_loop(binder.as_str(), iterable, body) {
                        return false;
                    }
                }
            }
        }
        // An instruction may itself have crossed a ceiling.
        !self.meter.exceeded()
    }

    /// An independent atom read; `false` when the recording read would end
    /// the frame.
    fn read(&mut self, name: &'p str, address: &Expr, max_bytes: u64) -> bool {
        let Some(address) = self.charge(address) else {
            // A read whose address depends on a failure, or fails, is
            // inactive.
            self.failed.insert(name);
            return true;
        };
        match self.atoms.peek_atom(&address, max_bytes) {
            GraphPeek::Delivered(value) => {
                // A typed atom read touches the bytes it delivers.
                let count = match &value {
                    Value::Bytes(bytes) => bytes.len() as u64,
                    _ => 0,
                };
                self.meter.tariff_event(count);
                self.failed.remove(name);
                self.locals.insert(name, value);
                true
            }
            GraphPeek::Failed => {
                // A read that delivers nothing costs `a`.
                self.meter.tariff_event(0);
                self.failed.insert(name);
                true
            }
            GraphPeek::Unknown => false,
        }
    }

    /// An independent graph read, performed through [`AtomPeek::peek_graph`]
    /// and charged what it delivers (`5 + n`, or 5 if it fails). `false`
    /// when the recording read would end the frame.
    fn graph_read(
        &mut self,
        name: &'p str,
        input: &Expr,
        ty: &crate::edict_pure::model::RuntimeType,
        read: &GraphRead,
    ) -> bool {
        let Some(input) = self.charge(input) else {
            self.failed.insert(name);
            return true;
        };
        match self.atoms.peek_graph(read, &input, &mut self.meter) {
            GraphPeek::Delivered(value) => {
                // A scan touches the list it delivers, sized by its type.
                self.meter.tariff_event(typed_size(&value, ty));
                self.failed.remove(name);
                self.locals.insert(name, value);
                true
            }
            GraphPeek::Failed => {
                self.meter.tariff_event(0);
                self.failed.insert(name);
                true
            }
            GraphPeek::Unknown => false,
        }
    }

    fn for_loop(&mut self, binder: &'p str, iterable: &Expr, body: &'p [Instruction]) -> bool {
        let Some(Value::Array(items)) = self.charge(iterable) else {
            // A dependent loop enters no round.
            return true;
        };
        self.rounds(binder, items, body)
    }

    /// Charges the rounds of a loop over `items`: one loop-round event and
    /// the body per round. `false` as for [`Self::block`].
    pub(super) fn rounds(
        &mut self,
        binder: &'p str,
        items: Vec<Value>,
        body: &'p [Instruction],
    ) -> bool {
        for item in items {
            // A step per round, as on the recording path.
            let _ = self.meter.charge_steps(1);
            if self.meter.exceeded() {
                return false;
            }
            // One loop-round event per entered round.
            self.meter.tariff_event(0);
            self.failed.remove(binder);
            self.locals.insert(binder, item);
            if !self.block(body) {
                return false;
            }
        }
        true
    }

    /// The block's result, after its instructions.
    pub(super) fn result(&mut self, result: &Expr) {
        self.charge(result);
    }

    fn bind(&mut self, name: &'p str, value: &Expr) {
        match self.charge(value) {
            Some(value) => {
                self.failed.remove(name);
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
                self.failed.remove(name);
                self.locals.insert(name, Value::Map(Vec::new()));
            }
            None => {
                self.failed.insert(name);
            }
        }
    }

    /// A guard: its condition, and the guard event touching its Bool when
    /// the condition is independent (`5 + 1`).
    fn guard(&mut self, condition: &Predicate) {
        if mentions_predicate(condition, &self.failed) {
            self.predicate_operands(condition);
        } else if predicate(condition, &self.locals, self.helpers, &mut self.meter, 0).is_ok() {
            self.meter.tariff_event(1);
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
