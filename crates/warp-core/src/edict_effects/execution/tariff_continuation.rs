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
//! or closure read likewise, through [`AtomPeek::peek_graph`]. Both are the
//! recording reads, on a copy of the session, so they count toward the
//! footprint law's `max_reads` and the session's budget. A read that would
//! end the frame stops the walk. An independent branch charges
//! its condition, its selection and the arm it takes; an independent loop
//! charges each entered round and its body. An independent `match` charges
//! its scrutinee, its selection and the arm it takes; one whose scrutinee
//! depends on a failure selects nothing. A guard that is false, or depends on
//! a failure, blocks the rest of its block, as the oracle gates every later
//! step of a region on its guards; the enclosing block goes on. Nothing here
//! records a read, emits a mutation or changes the outcome.
use crate::edict_pure::{
    evaluate::{expression, predicate, Meter},
    model::{Expr, Helper, MatchArm, Predicate},
    tariff_size::{scrutinee_size, static_type, typed_size},
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::{BTreeMap, BTreeSet};

use super::{Arm, GraphRead, Instruction, MutationKind};

/// What a non-recording atom or graph read found.
pub(super) enum GraphPeek {
    /// The value the recording read would deliver.
    Delivered(Value),
    /// The recording read would deliver nothing: the authored obstruction
    /// with this runtime tag, which selects the effect's failure arm.
    Failed(&'static str),
    /// The recording read would end the frame; the walk stops here.
    Unknown,
}

/// Reads that reach nothing the frame keeps: no node access, footprint or
/// reading of the evaluation.
pub(super) trait AtomPeek {
    /// A typed atom read: its bytes, an authored obstruction, or
    /// [`GraphPeek::Unknown`] where the recording read would end the frame
    /// (outside the aperture, or refused by the footprint law or schema).
    /// Its own steps and allocations are charged to `meter`, as on the
    /// recording path.
    fn peek_atom(&mut self, address: &Value, max_bytes: u64, meter: &mut Meter) -> GraphPeek;
    /// An outgoing-edge or closure read of `input`. Its selector's events
    /// are charged to `meter`, as on the recording path.
    fn peek_graph(&mut self, read: &GraphRead, input: &Value, meter: &mut Meter) -> GraphPeek;
}

/// How the walk of one block ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Every instruction was walked.
    Done,
    /// A guard was false or depended on a failure: the rest of the block is
    /// blocked, but the enclosing block goes on.
    Blocked,
    /// A read would end the frame, or a ceiling was crossed: the walk stops.
    Halt,
}

pub(super) struct Continuation<'p, 'h, 'a> {
    helpers: &'h BTreeMap<String, Helper>,
    locals: BTreeMap<&'p str, Value>,
    failed: BTreeSet<&'p str>,
    meter: Meter,
    atoms: &'a mut dyn AtomPeek,
    /// The walked block was blocked by a guard, so its result is too.
    blocked: bool,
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
            blocked: false,
        }
    }

    /// The meter whose tariff charge now includes the continuation.
    pub(super) const fn meter(&self) -> &Meter {
        &self.meter
    }

    /// Charges a block; `false` when it stopped at a graph read that would
    /// end the frame or at the frame's ceilings. A block a guard blocked
    /// returns `true`, and its result is not charged.
    pub(super) fn block(&mut self, instructions: &'p [Instruction]) -> bool {
        match self.region(instructions) {
            Flow::Done => true,
            Flow::Blocked => {
                self.blocked = true;
                true
            }
            Flow::Halt => false,
        }
    }

    fn region(&mut self, instructions: &'p [Instruction]) -> Flow {
        for instruction in instructions {
            // The walk is bounded by the frame's ceilings, with a step per
            // instruction as on the recording path.
            let _ = self.meter.charge_steps(1);
            if self.meter.exceeded() {
                return Flow::Halt;
            }
            match instruction {
                Instruction::Let(binding) | Instruction::Attempt { binding, .. } => {
                    self.bind(binding.name.as_str(), &binding.value);
                }
                Instruction::Mutation { kind, binding } => {
                    self.mutation(*kind, binding.name.as_str(), &binding.value);
                }
                Instruction::Require { condition, .. } => {
                    if !self.guard(condition) {
                        return Flow::Blocked;
                    }
                }
                Instruction::Read {
                    binding,
                    failures,
                    max_bytes,
                } => {
                    if !self.read(binding.name.as_str(), &binding.value, failures, *max_bytes) {
                        return Flow::Halt;
                    }
                }
                Instruction::GraphRead {
                    binding,
                    failures,
                    read,
                } => {
                    if !self.graph_read(
                        binding.name.as_str(),
                        &binding.value,
                        &binding.ty,
                        failures,
                        read,
                    ) {
                        return Flow::Halt;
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
                    // A guard in the arm blocks only the arm.
                    if self.region(if selected { then_body } else { else_body }) == Flow::Halt {
                        return Flow::Halt;
                    }
                }
                Instruction::For {
                    binder,
                    iterable,
                    body,
                    ..
                } => {
                    if !self.for_loop(binder.as_str(), iterable, body) {
                        return Flow::Halt;
                    }
                }
            }
        }
        // An instruction may itself have crossed a ceiling.
        if self.meter.exceeded() {
            Flow::Halt
        } else {
            Flow::Done
        }
    }

    /// An independent atom read; `false` when the recording read would end
    /// the frame.
    fn read(
        &mut self,
        name: &'p str,
        address: &'p Expr,
        failures: &'p BTreeMap<String, Arm>,
        max_bytes: u64,
    ) -> bool {
        let Some(address) = self.charge(address) else {
            // A read whose address depends on a failure, or fails, is
            // inactive.
            self.failed.insert(name);
            return true;
        };
        match self.atoms.peek_atom(&address, max_bytes, &mut self.meter) {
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
            GraphPeek::Failed(tag) => {
                // A read that delivers nothing costs `a`, and the arm it
                // selects its payload's fields.
                self.meter.tariff_event(0);
                self.arm_payload(failures.get(tag), address);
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
        input: &'p Expr,
        ty: &crate::edict_pure::model::RuntimeType,
        failures: &'p BTreeMap<String, Arm>,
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
            GraphPeek::Failed(tag) => {
                self.meter.tariff_event(0);
                self.arm_payload(failures.get(tag), input);
                self.failed.insert(name);
                true
            }
            GraphPeek::Unknown => false,
        }
    }

    /// The payload fields of the arm a failed read selected, charged as on
    /// the recording path (`reason_payload`), with the arm's binder bound to
    /// the read's input (flyingrobots/echo#1312). A field that reads a failed
    /// name charges only its independent operands.
    fn arm_payload(&mut self, arm: Option<&'p Arm>, input: Value) {
        let Some(built) = arm.and_then(|arm| arm.payload.as_ref()) else {
            return;
        };
        let binder = built.binder.as_str();
        let shadowed = self.locals.insert(binder, input);
        let was_failed = self.failed.remove(binder);
        if mentions(&built.record, &self.failed) {
            self.operands_of(&built.record);
        } else {
            let _ =
                super::reason_payload(&built.record, &self.locals, self.helpers, &mut self.meter);
        }
        match shadowed {
            Some(value) => {
                self.locals.insert(binder, value);
            }
            None => {
                self.locals.remove(binder);
            }
        }
        if was_failed {
            self.failed.insert(binder);
        }
    }

    fn for_loop(&mut self, binder: &'p str, iterable: &'p Expr, body: &'p [Instruction]) -> bool {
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
            // A guard in a round blocks only that round.
            if self.region(body) == Flow::Halt {
                return false;
            }
        }
        true
    }

    /// The block's result, after its instructions; nothing when a guard
    /// blocked the block, as the oracle gates a region's result on its
    /// guards.
    pub(super) fn result(&mut self, result: &'p Expr) {
        if !self.blocked {
            self.charge(result);
        }
    }

    fn bind(&mut self, name: &'p str, value: &'p Expr) {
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

    fn mutation(&mut self, _kind: MutationKind, name: &'p str, value: &'p Expr) {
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
    /// the condition is independent (`5 + 1`). `false` when the guard does
    /// not hold: it is false, fails, or depends on a failure (R3-F3 of
    /// #1268).
    fn guard(&mut self, condition: &'p Predicate) -> bool {
        if mentions_predicate(condition, &self.failed) {
            self.predicate_operands(condition);
            return false;
        }
        match predicate(condition, &self.locals, self.helpers, &mut self.meter, 0) {
            Ok(held) => {
                self.meter.tariff_event(1);
                held
            }
            Err(_) => false,
        }
    }

    fn condition(&mut self, condition: &'p Predicate) {
        if mentions_predicate(condition, &self.failed) {
            self.predicate_operands(condition);
        } else {
            let _ = predicate(condition, &self.locals, self.helpers, &mut self.meter, 0);
        }
    }

    /// Evaluates and charges `expr` if it does not depend on a failure;
    /// otherwise charges its independent operands and returns `None`.
    fn charge(&mut self, expr: &'p Expr) -> Option<Value> {
        if mentions(expr, &self.failed) {
            self.operands_of(expr);
            None
        } else {
            expression(expr, &self.locals, self.helpers, &mut self.meter, 0).ok()
        }
    }

    fn operands_of(&mut self, expr: &'p Expr) {
        if let Expr::Match(scrutinee, arms) = expr {
            self.match_operands(scrutinee, arms);
            return;
        }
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

    /// A `match` that depends on a failure (R3-F1 of #1268). One whose
    /// scrutinee depends on it selects nothing: 0 beyond the scrutinee's
    /// independent operands. Otherwise it charges the scrutinee and its
    /// selection, as `evaluate_match` does, and only the arm it takes.
    fn match_operands(&mut self, scrutinee: &'p Expr, arms: &'p [MatchArm]) {
        let Some(value) = self.charge(scrutinee) else {
            return;
        };
        let Some(tag) = case_of(&value) else {
            return;
        };
        self.meter
            .tariff_event(scrutinee_size(&value, static_type(scrutinee, self.helpers)));
        let Some(arm) = arms.iter().find(|arm| arm.case == tag) else {
            return;
        };
        let Some(binder) = arm.binder.as_deref() else {
            self.charge(&arm.body);
            return;
        };
        // The arm's binder holds the payload for the arm only.
        let shadowed = self.locals.remove(binder);
        let was_failed = self.failed.remove(binder);
        if let Some(payload) = field_of(&value, "payload") {
            self.locals.insert(binder, payload.clone());
        }
        self.charge(&arm.body);
        self.locals.remove(binder);
        if let Some(previous) = shadowed {
            self.locals.insert(binder, previous);
        }
        if was_failed {
            self.failed.insert(binder);
        }
    }

    fn predicate_operands(&mut self, condition: &'p Predicate) {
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

fn field_of<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    let Value::Map(fields) = value else {
        return None;
    };
    fields
        .iter()
        .find_map(|(key, value)| matches!(key, Value::Text(key) if key == name).then_some(value))
}

fn case_of(value: &Value) -> Option<&str> {
    match field_of(value, "case")? {
        Value::Text(tag) => Some(tag),
        _ => None,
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
