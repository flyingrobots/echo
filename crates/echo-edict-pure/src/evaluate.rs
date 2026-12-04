// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use std::collections::BTreeMap;

use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};

use super::functions::CostSchedule;
use super::model::{
    Comparison, Expr, Helper, Predicate, Program, RuntimeType, CERTIFIED_WORK, MAX_DEPTH,
};
use super::tariff_size::{event_touched, produced_size, typed_size};
use super::{EvaluationError as Error, EvaluationLimits, EvaluationResult};

// Fixed interpreter storage units; Rust layout and pointer width cannot alter cost.
pub const VALUE_CELL_BYTES: u64 = 64;

/// The most operand slots the shared evaluator holds live at once while it
/// evaluates the items of literals, calls and intrinsics.
///
/// This is host scratch, outside the semantic tariff: no charge depends on
/// it and no package minimum includes it. Each slot holds the result of one
/// program node that is being evaluated. Helper graphs are closed and
/// acyclic, so a node is on the evaluation stack at most once, and the slots
/// live together never exceed the program's node count. That count is
/// bounded by [`CERTIFIED_WORK`]: an effect program's helpers and body are
/// all judged once under that budget when its typing certificate is checked
/// at installation (C020 T6), and every other program is decoded under the
/// smaller [`MAX_PROGRAM_NODES`](super::model::MAX_PROGRAM_NODES) (flyingrobots/echo#1243). A slot is at most
/// 48 bytes (a record's `(&str, Shared)`), so the bound is at most 96 MiB of
/// operand storage, reached only by a program whose own canonical bytes hold
/// as many nodes. A fold round passes its one argument without a heap
/// buffer, and the ordered-record sort is in place. It is reserved before
/// the storage is created, and a request beyond it is a host fault, not an
/// obstruction; no installed program can make that request.
pub const MAX_SCRATCH_SLOTS: usize = CERTIFIED_WORK;

/// Which program kind's step meter applies to per-byte delivery and bytes
/// equality (ruling C011 of `docs/architecture/one-admission-path.md`).
///
/// Every other charge is the same under both selections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteStepMeter {
    /// The shared meter of `compiler-produced-bounded-pure/v1` and effect
    /// programs: one step per delivered byte and per compared byte.
    Shared,
    /// The meter of `compiler-produced-bounded-read/v1`: no step per delivered
    /// byte, and no step per compared byte when both operand forms allocate
    /// their length ([`allocates_operand_length`]).
    BoundedRead,
}

/// The lookup fee `a` of `ambyte-tariff/3`; the byte price `b` is 1.
const TARIFF3_LOOKUP: u64 = 5;

/// The untyped logical size of a value under `ambyte-tariff/3` (Table 1 of
/// the decision): Bool 1, an integer 8, bytes and text their length, a list
/// or record the sum of its elements or field values. Keys, framing and
/// encodings never count. Where a value's static type is known, the
/// evaluator sizes it with [`super::tariff_size`] instead: an integer is then
/// its type's width.
#[must_use]
pub fn logical_size(value: &Value) -> u64 {
    match value {
        Value::Bool(_) => 1,
        Value::Integer(_) => 8,
        Value::Bytes(bytes) => bytes.len() as u64,
        Value::Text(text) => text.len() as u64,
        Value::Array(items) => items.iter().map(logical_size).fold(0, u64::saturating_add),
        Value::Map(fields) => fields
            .iter()
            .map(|(_, value)| logical_size(value))
            .fold(0, u64::saturating_add),
        Value::Null => 0,
    }
}

/// The byte width of an unsigned integer whose maximum is `max`.
#[must_use]
pub const fn unsigned_width(max: u64) -> u64 {
    if max <= u8::MAX as u64 {
        1
    } else if max <= u16::MAX as u64 {
        2
    } else if max <= u32::MAX as u64 {
        4
    } else {
        8
    }
}

/// The `ambyte-tariff/3` counter (amblicit `docs/design/ambyte-tariff-3-decision.md`).
#[derive(Debug, Clone, Copy)]
struct Tariff3 {
    charge: u64,
    overflowed: bool,
    /// Logical bytes of the values the current expression's operands
    /// produced, collected as each operand returns.
    operands: u64,
    /// Logical bytes of the value the last evaluated expression produced.
    last_produced: u64,
}

impl Tariff3 {
    const ZERO: Self = Self {
        charge: 0,
        overflowed: false,
        operands: 0,
        last_produced: 0,
    };
}

#[derive(Debug, Clone, Copy)]
pub struct Meter {
    limits: EvaluationLimits,
    steps: u64,
    allocated: u64,
    atomic_charges: bool,
    /// Operand slots reserved now, against `MAX_SCRATCH_SLOTS`.
    scratch_live: usize,
    /// Test-only: the most slots reserved at once.
    #[cfg(any(test, feature = "meter_inspection"))]
    scratch_peak: usize,
    byte_steps: ByteStepMeter,
    /// The `ambyte-tariff/3` charge, beside the step meter (echo#1263).
    tariff: Tariff3,
    /// Test-only record of the order of result admissions and allocations.
    #[cfg(any(test, feature = "meter_inspection"))]
    pub order: AdmissionOrder,
}

/// Test-only: how many result admissions the shared evaluator had made when
/// it last created an allocated result, so a test can see whether a result
/// was admitted before its storage existed.
#[cfg(any(test, feature = "meter_inspection"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdmissionOrder {
    /// Result admissions so far.
    pub admitted: u64,
    /// `admitted` at the most recent allocated-result construction.
    pub admitted_at_last_allocation: Option<u64>,
}

impl Meter {
    pub fn new(limits: EvaluationLimits) -> Self {
        Self {
            limits,
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            #[cfg(any(test, feature = "meter_inspection"))]
            scratch_peak: 0,
            #[cfg(any(test, feature = "meter_inspection"))]
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
            tariff: Tariff3::ZERO,
        }
    }

    /// The `ambyte-tariff/3` charge so far, in tariff units: each source event
    /// costs `5 + t` for the `t` logical bytes it touches. `None` once the
    /// charge has overflowed a `u64`. It runs beside the step meter and never
    /// decides a step, allocation or output ceiling.
    #[must_use]
    pub const fn tariff_charge(&self) -> Option<u64> {
        if self.tariff.overflowed {
            None
        } else {
            Some(self.tariff.charge)
        }
    }

    /// Charges one source event that touches `touched` logical bytes.
    pub fn tariff_event(&mut self, touched: u64) {
        match touched
            .checked_add(TARIFF3_LOOKUP)
            .and_then(|price| self.tariff.charge.checked_add(price))
        {
            Some(charge) => self.tariff.charge = charge,
            None => self.tariff.overflowed = true,
        }
    }

    /// A copy for a charge-only continuation (echo#1263). It keeps the
    /// frame's step and allocation ceilings but starts from zero usage: the
    /// continuation evaluates a subset of the events the rest of the program
    /// would, so an admitted program never reaches them, while any program's
    /// continuation is bounded by one more evaluation's work. Only its tariff
    /// charge is adopted back. Its charges are recorded past a ceiling, so
    /// [`Meter::exceeded`] reports one crossed.
    #[must_use]
    pub const fn for_tariff_continuation(&self) -> Self {
        let mut copy = *self;
        copy.steps = 0;
        copy.allocated = 0;
        copy.atomic_charges = false;
        copy
    }

    /// Whether the steps or allocations charged exceed their ceilings.
    #[must_use]
    pub const fn exceeded(&self) -> bool {
        self.steps > self.limits.max_steps || self.allocated > self.limits.max_allocated_bytes
    }

    /// Takes the tariff/3 charge another meter accumulated from this one, so a
    /// charge-only continuation can run on a copy whose steps are discarded.
    pub fn adopt_tariff(&mut self, other: &Self) {
        self.tariff.charge = other.tariff.charge;
        self.tariff.overflowed = other.tariff.overflowed;
    }

    /// Starts collecting operand sizes for one event; returns the outer
    /// collection for [`Meter::end_operands`].
    pub fn begin_operands(&mut self) -> u64 {
        std::mem::replace(&mut self.tariff.operands, 0)
    }

    /// Ends a collection started by [`Meter::begin_operands`], returning the
    /// operand bytes collected.
    pub fn end_operands(&mut self, outer: u64) -> u64 {
        std::mem::replace(&mut self.tariff.operands, outer)
    }

    pub fn produced(&mut self, bytes: u64) {
        self.tariff.operands = self.tariff.operands.saturating_add(bytes);
        self.tariff.last_produced = bytes;
    }

    /// The `ambyte-tariff/3` logical size of the value the last evaluated
    /// expression produced, by its static type where known (Table 1). A
    /// graph write sizes its payload with it.
    #[must_use]
    pub const fn last_produced(&self) -> u64 {
        self.tariff.last_produced
    }

    pub fn new_atomic(limits: EvaluationLimits) -> Self {
        Self {
            atomic_charges: true,
            ..Self::new(limits)
        }
    }

    pub const fn usage(&self) -> (u64, u64) {
        (self.steps, self.allocated)
    }

    pub fn with_component<T, E>(
        &mut self,
        limits: EvaluationLimits,
        run: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let saved = self.limits;
        self.limits.max_steps = saved
            .max_steps
            .min(self.steps.saturating_add(limits.max_steps));
        self.limits.max_allocated_bytes = saved
            .max_allocated_bytes
            .min(self.allocated.saturating_add(limits.max_allocated_bytes));
        let result = run(self);
        self.limits = saved;
        result
    }

    /// The effective step and allocation ceilings, for restoration tests.
    #[cfg(any(test, feature = "meter_inspection"))]
    pub const fn ceilings(&self) -> (u64, u64) {
        (self.limits.max_steps, self.limits.max_allocated_bytes)
    }

    /// The current per-byte step selection, for restoration tests.
    #[cfg(any(test, feature = "meter_inspection"))]
    pub const fn byte_steps(&self) -> ByteStepMeter {
        self.byte_steps
    }

    /// Runs one read component of `compiler-produced-bounded-read/v1` under
    /// that kind's meter, then restores the previous selection whatever the
    /// result. Accumulated usage, limits and `atomic_charges` are untouched.
    pub fn with_bounded_read<T, E>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let saved = self.byte_steps;
        self.byte_steps = ByteStepMeter::BoundedRead;
        let result = run(self);
        self.byte_steps = saved;
        result
    }

    /// Charges the steps of delivering `count` read bytes: one per byte under
    /// the shared meter, none under the bounded-read meter, where read bytes
    /// and allocation still bound the work per byte.
    pub fn charge_delivered_bytes(&mut self, count: u64) -> Result<(), Error> {
        match self.byte_steps {
            ByteStepMeter::Shared => self.charge_steps(count),
            ByteStepMeter::BoundedRead => Ok(()),
        }
    }

    // The caller already charged work and storage; only atomic frame paths
    // translate allocator refusal into a host fault. Standalone behavior stays.
    pub fn copy_precharged_read_bytes(&self, bytes: &[u8]) -> Result<Value, Error> {
        if !self.atomic_charges {
            return Ok(Value::Bytes(bytes.to_vec()));
        }
        let mut value = Vec::new();
        value
            .try_reserve_exact(bytes.len())
            .map_err(|_| Error::HostAllocationFailed)?;
        value.extend_from_slice(bytes);
        Ok(Value::Bytes(value))
    }

    /// Reserves `slots` operand slots of host scratch before any storage for
    /// them is created. Beyond the bound, nothing is reserved.
    pub fn reserve_scratch(&mut self, slots: usize) -> Result<(), Error> {
        let live = self
            .scratch_live
            .checked_add(slots)
            .filter(|live| *live <= MAX_SCRATCH_SLOTS)
            .ok_or(Error::HostAllocationFailed)?;
        self.scratch_live = live;
        #[cfg(any(test, feature = "meter_inspection"))]
        {
            self.scratch_peak = self.scratch_peak.max(live);
        }
        Ok(())
    }

    /// Returns slots reserved by `reserve_scratch`.
    pub fn release_scratch(&mut self, slots: usize) {
        self.scratch_live = self.scratch_live.saturating_sub(slots);
    }

    /// Test-only: slots live now and the most that were live at once.
    #[cfg(any(test, feature = "meter_inspection"))]
    pub const fn scratch(&self) -> (usize, usize) {
        (self.scratch_live, self.scratch_peak)
    }

    pub fn step(&mut self, depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::UnsupportedProgram);
        }
        self.charge_steps(1)
    }

    pub fn charge_steps(&mut self, count: u64) -> Result<(), Error> {
        let next = self
            .steps
            .checked_add(count)
            .ok_or(Error::StepBudgetExceeded)?;
        if self.atomic_charges && next > self.limits.max_steps {
            return Err(Error::StepBudgetExceeded);
        }
        self.steps = next;
        if self.steps > self.limits.max_steps {
            return Err(Error::StepBudgetExceeded);
        }
        Ok(())
    }

    pub fn allocate(&mut self, bytes: u64) -> Result<(), Error> {
        let next = self
            .allocated
            .checked_add(bytes)
            .ok_or(Error::AllocationBudgetExceeded)?;
        if self.atomic_charges && next > self.limits.max_allocated_bytes {
            return Err(Error::AllocationBudgetExceeded);
        }
        self.allocated = next;
        if self.allocated > self.limits.max_allocated_bytes {
            return Err(Error::AllocationBudgetExceeded);
        }
        Ok(())
    }

    pub fn copy(&mut self, value: &Value) -> Result<Value, Error> {
        self.charge(value, 0)?;
        Ok(value.clone())
    }

    fn charge_bytes(&mut self, length: usize) -> Result<(), Error> {
        let length = u64::try_from(length).map_err(|_| Error::AllocationBudgetExceeded)?;
        // Byte work and ordinary result storage are admitted before materialization.
        self.charge_steps(length)?;
        self.step(0)?;
        self.allocate(VALUE_CELL_BYTES)?;
        self.allocate(length)
    }

    pub fn copy_bytes(&mut self, bytes: &[u8]) -> Result<Value, Error> {
        self.charge_bytes(bytes.len())?;
        Ok(Value::Bytes(bytes.to_vec()))
    }

    fn concat_bytes(&mut self, left: &[u8], right: &[u8]) -> Result<Value, Error> {
        let length = left
            .len()
            .checked_add(right.len())
            .ok_or(Error::AllocationBudgetExceeded)?;
        self.charge_bytes(length)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| {
            if self.atomic_charges {
                Error::HostAllocationFailed
            } else {
                Error::AllocationBudgetExceeded
            }
        })?;
        bytes.extend_from_slice(left);
        bytes.extend_from_slice(right);
        Ok(Value::Bytes(bytes))
    }

    pub fn charge(&mut self, value: &Value, depth: usize) -> Result<(), Error> {
        self.step(depth)?;
        self.allocate(VALUE_CELL_BYTES)?;
        match value {
            Value::Bytes(value) => self.allocate(value.len() as u64),
            Value::Text(value) => self.allocate(value.len() as u64),
            Value::Array(values) => {
                for value in values {
                    self.charge(value, depth + 1)?;
                }
                Ok(())
            }
            Value::Map(values) => {
                for (key, value) in values {
                    self.charge(key, depth + 1)?;
                    self.charge(value, depth + 1)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

pub(super) fn run(program: &Program, input: Value) -> Result<EvaluationResult, Error> {
    run_with_meter(program, input, &mut Meter::new(program.limits))
}

pub fn run_with_meter(
    program: &Program,
    input: Value,
    meter: &mut Meter,
) -> Result<EvaluationResult, Error> {
    meter.with_component(program.limits, |meter| match program.schedule {
        CostSchedule::Copying => run_body(program, input, meter),
        CostSchedule::SharedReads => super::shared_reads::run(program, &input, meter),
    })
}

fn run_body(program: &Program, input: Value, meter: &mut Meter) -> Result<EvaluationResult, Error> {
    validate(&input, &program.input_type, meter, 0).map_err(|error| {
        if error == Error::InvalidArtifact {
            Error::InvalidInput
        } else {
            error
        }
    })?;
    meter.charge(&input, 0)?;
    let mut locals = BTreeMap::from([(program.input_id.as_str(), input)]);
    for (coordinate, constraint) in &program.constraints {
        if !predicate(constraint, &locals, &program.helpers, meter, 0)? {
            return Err(Error::InputConstraintFailed(coordinate.clone()));
        }
    }
    for binding in &program.bindings {
        let value = expression(&binding.value, &locals, &program.helpers, meter, 0)?;
        validate(&value, &binding.ty, meter, 0)?;
        locals.insert(binding.id.as_str(), value);
    }
    let result = expression(&program.result, &locals, &program.helpers, meter, 0)?;
    validate(&result, &program.output_type, meter, 0)?;
    // Encoding scratch is charged separately from the materialized result.
    meter.charge(&result, 0)?;
    let output = encode(&result).map_err(|_| Error::InvalidArtifact)?;
    if output.len() as u64 > program.limits.max_output_bytes {
        return Err(Error::OutputBudgetExceeded);
    }
    Ok(EvaluationResult {
        output,
        steps: meter.steps,
        allocated_bytes: meter.allocated,
    })
}

/// Evaluates one expression and charges its `ambyte-tariff/3` event: `5 + t`
/// for the logical bytes `t` it touches (Table 2 of the decision), as
/// [`event_touched`] states, with values sized by
/// [`super::tariff_size::produced_size`].
pub fn expression(
    expr: &Expr,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
    depth: usize,
) -> Result<Value, Error> {
    let outer = meter.begin_operands();
    let result = evaluate_expression(expr, locals, helpers, meter, depth);
    let operands = meter.end_operands(outer);
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            if matches!(expr, Expr::Fail(_)) {
                meter.tariff_event(0);
            }
            return Err(error);
        }
    };
    let size = produced_size(
        expr,
        helpers,
        (operands, meter.last_produced()),
        |ty| typed_size(&value, ty),
        || logical_size(&value),
    );
    if let Some(touched) = event_touched(expr, size, operands) {
        meter.tariff_event(touched);
    }
    meter.produced(size);
    Ok(value)
}

fn evaluate_expression(
    expr: &Expr,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
    depth: usize,
) -> Result<Value, Error> {
    meter.step(depth)?;
    match expr {
        Expr::ListLength { .. }
        | Expr::ListAt { .. }
        | Expr::ListAppend { .. }
        | Expr::ListConcat { .. } => {
            super::list_operations::evaluate(expr, locals, helpers, meter, depth)
        }
        Expr::Integer {
            operation,
            max,
            left,
            right,
        } => super::integer_operations::evaluate(
            *operation, *max, left, right, locals, helpers, meter, depth,
        ),
        Expr::Option {
            operation,
            item,
            args,
        } => super::option_operations::evaluate(
            *operation, item, args, locals, helpers, meter, depth,
        ),
        Expr::Identity(intrinsic, args) => {
            super::identity::evaluate(*intrinsic, args, locals, helpers, meter, depth)
        }
        Expr::Constant(value, _) => meter.copy(value),
        // A failure returns no value; its step is already charged.
        Expr::Fail(failure) => Err(Error::UnmappedFailure(failure.clone())),
        Expr::Variant {
            identity,
            case,
            payload,
        } => super::variants::evaluate_constructor(
            (identity, case),
            payload.as_deref(),
            locals,
            helpers,
            meter,
            depth,
        ),
        Expr::Match(scrutinee, arms) => {
            super::matches::evaluate_match(scrutinee, arms, locals, helpers, meter, depth)
        }
        Expr::Local(id, _) => meter.copy(locals.get(id.as_str()).ok_or(Error::InvalidArtifact)?),
        Expr::Field(base, name) => {
            let record = expression(base, locals, helpers, meter, depth + 1)?;
            let Value::Map(fields) = record else {
                return Err(Error::InvalidArtifact);
            };
            // Move the selected value, retaining the charge for all intermediate copies.
            fields
                .into_iter()
                .find_map(|(key, value)| {
                    if matches!(key, Value::Text(key) if key == *name) {
                        Some(value)
                    } else {
                        None
                    }
                })
                .ok_or(Error::InvalidArtifact)
        }
        Expr::List(items) => {
            meter.allocate(VALUE_CELL_BYTES)?;
            let mut values = Vec::new();
            // Reserve only after each element's storage has passed the meter.
            for item in items {
                let value = expression(item, locals, helpers, meter, depth + 1)?;
                values
                    .try_reserve_exact(1)
                    .map_err(|_| Error::HostAllocationFailed)?;
                values.push(value);
            }
            Ok(Value::Array(values))
        }
        Expr::Record(fields) => {
            meter.allocate(VALUE_CELL_BYTES)?;
            let mut values = Vec::new();
            for (key, value) in fields {
                meter.allocate(VALUE_CELL_BYTES + key.len() as u64)?;
                values.push((
                    Value::Text(key.clone()),
                    expression(value, locals, helpers, meter, depth + 1)?,
                ));
            }
            Ok(Value::Map(values))
        }
        Expr::OrderedRecord(fields) => {
            meter.allocate(VALUE_CELL_BYTES)?;
            let mut values = Vec::new();
            // Authored order decides which failing field ends the call.
            for (key, value) in fields {
                meter.allocate(VALUE_CELL_BYTES + key.len() as u64)?;
                values.push((
                    Value::Text(key.clone()),
                    expression(value, locals, helpers, meter, depth + 1)?,
                ));
            }
            // The value is the canonical record: text keys in canonical CBOR
            // order, shorter first, then bytewise. Names are unique.
            values.sort_by(|(left, _), (right, _)| match (left, right) {
                (Value::Text(left), Value::Text(right)) => left
                    .len()
                    .cmp(&right.len())
                    .then_with(|| left.as_bytes().cmp(right.as_bytes())),
                _ => std::cmp::Ordering::Equal,
            });
            Ok(Value::Map(values))
        }
        Expr::If(condition, yes, no) => {
            let selected = predicate(condition, locals, helpers, meter, depth + 1)?;
            // The branch-selection event touches its Bool condition.
            meter.tariff_event(1);
            let branch = if selected { yes } else { no };
            expression(branch, locals, helpers, meter, depth + 1)
        }
        Expr::Fold {
            initial,
            step,
            bound,
            state,
        } => {
            let helper = helpers.get(step).ok_or(Error::UnsupportedProgram)?;
            if !helper.source_owned
                || !helper.fold_capability
                || helper.params.len() != 1
                || helper.params[0].ty != *state
                || helper.ty != *state
            {
                return Err(Error::InvalidArtifact);
            }
            let mut value = expression(initial, locals, helpers, meter, depth + 1)?;
            validate(&value, state, meter, depth + 1)?;
            for _ in 0..*bound {
                meter.step(depth + 1)?;
                // One loop-round event per entered round.
                meter.tariff_event(0);
                validate(&value, &helper.params[0].ty, meter, depth + 1)?;
                let frame = BTreeMap::from([(helper.params[0].id.as_str(), value)]);
                value = helper_body(helper, frame, helpers, meter, depth + 1)?;
            }
            Ok(value)
        }
        Expr::Call(name, args) => {
            let helper = helpers.get(name).ok_or(Error::UnsupportedProgram)?;
            if args.len() != helper.params.len() {
                return Err(Error::InvalidArtifact);
            }
            // Arguments run once, left to right in the caller's frame. Move each
            // value into the fresh frame; later local reads charge their own copies.
            let mut frame = BTreeMap::new();
            for (argument, parameter) in args.iter().zip(&helper.params) {
                let value = expression(argument, locals, helpers, meter, depth + 1)?;
                validate(&value, &parameter.ty, meter, depth + 1)?;
                frame.insert(parameter.id.as_str(), value);
            }
            // tariff/3: the call is charged when it starts, so it keeps its
            // `a` when its body fails (R3-F4 of #1268; oracle `Op::Call`).
            helper_body(helper, frame, helpers, meter, depth + 1).inspect_err(|_| {
                meter.tariff_event(0);
            })
        }
        Expr::UnsignedSubtract { max, left, right } | Expr::UnsignedAdd { max, left, right } => {
            let left = expression(left, locals, helpers, meter, depth + 1)?;
            let right = expression(right, locals, helpers, meter, depth + 1)?;
            let ty = RuntimeType::Unsigned(*max);
            validate(&left, &ty, meter, depth + 1)?;
            validate(&right, &ty, meter, depth + 1)?;
            let (Value::Integer(left), Value::Integer(right)) = (left, right) else {
                return Err(Error::InvalidArtifact);
            };
            let difference = if matches!(expr, Expr::UnsignedAdd { .. }) {
                left.checked_add(right)
                    .filter(|value| *value <= i128::from(*max))
            } else {
                left.checked_sub(right)
            }
            .filter(|value| *value >= 0);
            let Some(difference) = difference else {
                // tariff/3: a failed arithmetic event touches its two
                // operands and delivers nothing (F4 of #1268).
                meter.tariff_event(unsigned_width(*max).saturating_mul(2));
                return Err(Error::InvalidArtifact);
            };
            meter.copy(&Value::Integer(difference))
        }
        Expr::ByteUtf8 { min, max, value } => {
            let value = expression(value, locals, helpers, meter, depth + 1)?;
            validate(
                &value,
                &RuntimeType::Bytes {
                    min: *min,
                    max: *max,
                },
                meter,
                depth + 1,
            )?;
            let Value::Bytes(bytes) = value else {
                return Err(Error::InvalidArtifact);
            };
            let length = u64::try_from(bytes.len()).map_err(|_| Error::StepBudgetExceeded)?;
            meter.charge_steps(length)?;
            meter.copy(&Value::Bool(std::str::from_utf8(&bytes).is_ok()))
        }
        Expr::ByteCount {
            min,
            max,
            value,
            needle,
        } => {
            let value = expression(value, locals, helpers, meter, depth + 1)?;
            validate(
                &value,
                &RuntimeType::Bytes {
                    min: *min,
                    max: *max,
                },
                meter,
                depth + 1,
            )?;
            let Value::Bytes(bytes) = value else {
                return Err(Error::InvalidArtifact);
            };
            let length = u64::try_from(bytes.len()).map_err(|_| Error::StepBudgetExceeded)?;
            meter.charge_steps(length)?;
            // Never exceeds the already-charged byte length.
            let count = bytes
                .iter()
                .fold(0_u64, |count, byte| count + u64::from(byte == needle));
            meter.copy(&Value::Integer(i128::from(count)))
        }
        Expr::ByteAt {
            min,
            max,
            value,
            index,
        } => {
            let value = expression(value, locals, helpers, meter, depth + 1)?;
            let index = expression(index, locals, helpers, meter, depth + 1)?;
            validate(
                &value,
                &RuntimeType::Bytes {
                    min: *min,
                    max: *max,
                },
                meter,
                depth + 1,
            )?;
            validate(&index, &RuntimeType::Unsigned(u64::MAX), meter, depth + 1)?;
            let (Value::Bytes(bytes), Value::Integer(index)) = (value, index) else {
                return Err(Error::InvalidArtifact);
            };
            let index = usize::try_from(index).map_err(|_| Error::InvalidArtifact)?;
            let byte = *bytes.get(index).ok_or(Error::InvalidArtifact)?;
            meter.copy(&Value::Integer(i128::from(byte)))
        }
        Expr::ByteLength { min, max, value } => {
            let value = expression(value, locals, helpers, meter, depth + 1)?;
            validate(
                &value,
                &RuntimeType::Bytes {
                    min: *min,
                    max: *max,
                },
                meter,
                depth + 1,
            )?;
            let Value::Bytes(bytes) = value else {
                return Err(Error::InvalidArtifact);
            };
            let length = u64::try_from(bytes.len()).map_err(|_| Error::InvalidArtifact)?;
            meter.copy(&Value::Integer(i128::from(length)))
        }
        Expr::ByteConcat {
            left_min,
            left_max,
            right_min,
            right_max,
            left,
            right,
        } => {
            let left = expression(left, locals, helpers, meter, depth + 1)?;
            let right = expression(right, locals, helpers, meter, depth + 1)?;
            validate(
                &left,
                &RuntimeType::Bytes {
                    min: *left_min,
                    max: *left_max,
                },
                meter,
                depth + 1,
            )?;
            validate(
                &right,
                &RuntimeType::Bytes {
                    min: *right_min,
                    max: *right_max,
                },
                meter,
                depth + 1,
            )?;
            let (Value::Bytes(left), Value::Bytes(right)) = (left, right) else {
                return Err(Error::InvalidArtifact);
            };
            meter.concat_bytes(&left, &right)
        }
        Expr::ByteSlice {
            min,
            max,
            value,
            start,
            end,
        } => {
            let value = expression(value, locals, helpers, meter, depth + 1)?;
            let start = expression(start, locals, helpers, meter, depth + 1)?;
            let end = expression(end, locals, helpers, meter, depth + 1)?;
            byte_slice(
                value,
                start,
                end,
                &RuntimeType::Bytes {
                    min: *min,
                    max: *max,
                },
                meter,
                depth + 1,
            )
        }
    }
}

fn byte_slice(
    value: Value,
    start: Value,
    end: Value,
    ty: &RuntimeType,
    meter: &mut Meter,
    depth: usize,
) -> Result<Value, Error> {
    validate(&value, ty, meter, depth)?;
    validate(&start, &RuntimeType::Unsigned(u64::MAX), meter, depth)?;
    validate(&end, &RuntimeType::Unsigned(u64::MAX), meter, depth)?;
    let (Value::Bytes(bytes), Value::Integer(start), Value::Integer(end)) = (value, start, end)
    else {
        return Err(Error::InvalidArtifact);
    };
    let start = usize::try_from(start).map_err(|_| Error::InvalidArtifact)?;
    let end = usize::try_from(end).map_err(|_| Error::InvalidArtifact)?;
    let selected = bytes.get(start..end).ok_or(Error::InvalidArtifact)?;
    meter.copy_bytes(selected)
}

/// Whether evaluating `expr` to a bytes value is shown to allocate that
/// value's length before a comparison can see it (ruling C011, rule 2).
///
/// The enumeration covers every [`Expr`] variant; a form answers `true` only
/// when the cited site charges the operand's length to allocation:
///
/// | Form | Bytes value? | Allocation of its length |
/// | --- | --- | --- |
/// | `Constant` | yes | `meter.copy`, then `Meter::charge` allocates `len` |
/// | `Local` | yes | `meter.copy`, as `Constant` |
/// | `Field` over `Local`, `Constant` or such a `Field` | yes | the base's copy charges every field recursively (`Meter::charge`); the field is moved without a copy |
/// | `Field` over any other base | yes | not shown: retained |
/// | `ByteSlice`, `ByteConcat` | yes | `Meter::charge_bytes` allocates `len` |
/// | `Identity` | yes | `meter.copy_bytes`, as `ByteSlice` |
/// | `If`, `Match`, `Call`, `Fold`, `ListAt`, `Option` unwrap and default | possibly | not shown: retained |
/// | `List`, `ListAppend`, `ListConcat`, `Record`, `OrderedRecord`, `Variant` | no (array or map) | not applicable: retained |
/// | `Option` some and none | no (option container: one-item array or null) | not applicable: retained |
/// | `Option` isSome, `ListLength`, `Integer`, `UnsignedAdd`, `UnsignedSubtract`, `ByteUtf8`, `ByteAt`, `ByteLength`, `ByteCount` | no (integer or bool) | not applicable: retained |
/// | `Fail` | no value | not applicable: retained |
pub fn allocates_operand_length(expr: &Expr) -> bool {
    match expr {
        Expr::Constant(..)
        | Expr::Local(..)
        | Expr::ByteSlice { .. }
        | Expr::ByteConcat { .. }
        | Expr::Identity(..) => true,
        Expr::Field(base, _) => fully_charged_base(base),
        Expr::Variant { .. }
        | Expr::Match(..)
        | Expr::List(_)
        | Expr::ListLength { .. }
        | Expr::ListAt { .. }
        | Expr::ListAppend { .. }
        | Expr::ListConcat { .. }
        | Expr::Record(_)
        | Expr::OrderedRecord(_)
        | Expr::If(..)
        | Expr::Call(..)
        | Expr::Fold { .. }
        | Expr::ByteUtf8 { .. }
        | Expr::ByteAt { .. }
        | Expr::ByteLength { .. }
        | Expr::ByteCount { .. }
        | Expr::UnsignedSubtract { .. }
        | Expr::UnsignedAdd { .. }
        | Expr::Integer { .. }
        | Expr::Fail(_)
        | Expr::Option { .. } => false,
    }
}

/// A base whose whole value is copied, and so charged recursively.
fn fully_charged_base(base: &Expr) -> bool {
    match base {
        Expr::Constant(..) | Expr::Local(..) => true,
        Expr::Field(inner, _) => fully_charged_base(inner),
        _ => false,
    }
}

pub fn predicate(
    predicate: &Predicate,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
    depth: usize,
) -> Result<bool, Error> {
    meter.step(depth)?;
    let (op, left, right) = match predicate {
        Predicate::Compare { op, left, right } => (op, left, right),
        Predicate::Not(value) => {
            let value = self::predicate(value, locals, helpers, meter, depth + 1)?;
            // tariff/3: one event touching its operand Bool and its result.
            meter.tariff_event(2);
            return Ok(!value);
        }
        Predicate::Any(values) => {
            return junction(values, true, locals, helpers, meter, depth);
        }
        Predicate::All(values) => {
            return junction(values, false, locals, helpers, meter, depth);
        }
    };
    let (left_expr, right_expr) = (left, right);
    let outer = meter.begin_operands();
    let operands = (|| {
        let left = expression(left_expr, locals, helpers, meter, depth + 1)?;
        let right = expression(right_expr, locals, helpers, meter, depth + 1)?;
        Ok::<_, Error>((left, right))
    })();
    let touched = meter.end_operands(outer);
    let (left, right) = operands?;
    // A comparison touches both operands and its Bool result.
    meter.tariff_event(touched.saturating_add(1));
    match (op, left, right) {
        (Comparison::Equal, Value::Bool(left), Value::Bool(right)) => Ok(left == right),
        (Comparison::NotEqual, Value::Bool(left), Value::Bool(right)) => Ok(left != right),
        (Comparison::Equal, Value::Integer(left), Value::Integer(right)) => Ok(left == right),
        (Comparison::LessOrEqual, Value::Integer(left), Value::Integer(right)) => Ok(left <= right),
        (Comparison::Less, Value::Integer(left), Value::Integer(right)) => Ok(left < right),
        (Comparison::Greater, Value::Integer(left), Value::Integer(right)) => Ok(left > right),
        (Comparison::GreaterOrEqual, Value::Integer(left), Value::Integer(right)) => {
            Ok(left >= right)
        }
        (Comparison::NotEqual, Value::Integer(left), Value::Integer(right)) => Ok(left != right),
        (Comparison::Equal | Comparison::NotEqual, Value::Bytes(left), Value::Bytes(right)) => {
            // Charge the full operand aperture before comparing, including unequal
            // lengths. Cost cannot depend on a library's short-circuit behavior.
            // The bounded-read meter drops the per-byte charge only when both
            // operand forms already allocated their length (ruling C011).
            let allocated = meter.byte_steps == ByteStepMeter::BoundedRead
                && allocates_operand_length(left_expr)
                && allocates_operand_length(right_expr);
            if !allocated {
                let count = u64::try_from(left.len().max(right.len()))
                    .map_err(|_| Error::StepBudgetExceeded)?;
                meter.charge_steps(count)?;
            }
            Ok((left == right) == matches!(op, Comparison::Equal))
        }
        _ => Err(Error::UnsupportedProgram),
    }
}

/// `Any` (`decisive` true) or `All` (`decisive` false): stops at the first
/// item equal to `decisive`. Under `ambyte-tariff/3` it is one event that
/// touches the `k` operand Bools it evaluated and its result Bool, `5 + k + 1`;
/// items after the short-circuit are inactive and cost nothing.
fn junction(
    items: &[Predicate],
    decisive: bool,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
    depth: usize,
) -> Result<bool, Error> {
    let mut evaluated = 0_u64;
    let mut result = !decisive;
    for item in items {
        evaluated = evaluated.saturating_add(1);
        if predicate(item, locals, helpers, meter, depth + 1)? == decisive {
            result = decisive;
            break;
        }
    }
    meter.tariff_event(evaluated.saturating_add(1));
    Ok(result)
}

pub fn validate(
    value: &Value,
    ty: &RuntimeType,
    meter: &mut Meter,
    depth: usize,
) -> Result<(), Error> {
    meter.step(depth)?;
    match (value, ty.representation()) {
        (_, RuntimeType::Variant { identity, cases }) => {
            super::variants::validate_value(value, identity, cases, meter, depth)
        }
        (_, RuntimeType::Option(item)) => {
            super::option_operations::validate_value(value, item, meter, depth)
        }
        (Value::Bool(_), RuntimeType::Bool) => Ok(()),
        (Value::Integer(value), RuntimeType::Unsigned(max))
            if *value >= 0 && *value <= i128::from(*max) =>
        {
            Ok(())
        }
        (Value::Bytes(value), RuntimeType::Bytes { min, max })
            if (value.len() as u64) >= *min && (value.len() as u64) <= *max =>
        {
            Ok(())
        }
        (Value::Array(values), RuntimeType::List { item, max }) if values.len() as u64 <= *max => {
            for value in values {
                validate(
                    value,
                    item.as_deref().ok_or(Error::InvalidArtifact)?,
                    meter,
                    depth + 1,
                )?;
            }
            Ok(())
        }
        (Value::Map(fields), RuntimeType::Record(types)) if fields.len() == types.len() => {
            for (name, ty) in types.iter() {
                let value = fields
                    .iter()
                    .find_map(|(key, value)| {
                        if matches!(key, Value::Text(key) if key == name) {
                            Some(value)
                        } else {
                            None
                        }
                    })
                    .ok_or(Error::InvalidArtifact)?;
                validate(value, ty, meter, depth + 1)?;
            }
            Ok(())
        }
        _ => Err(Error::InvalidArtifact),
    }
}

/// Calls and fold iterations use this body evaluator with a fresh frame each
/// time. Values move into that frame; local reads meter their own copies.
fn helper_body<'a>(
    helper: &'a Helper,
    mut frame: BTreeMap<&'a str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
    depth: usize,
) -> Result<Value, Error> {
    for binding in &helper.bindings {
        let value = expression(&binding.value, &frame, helpers, meter, depth)?;
        validate(&value, &binding.ty, meter, depth)?;
        frame.insert(binding.id.as_str(), value);
    }
    let value = expression(&helper.result, &frame, helpers, meter, depth)?;
    validate(&value, &helper.ty, meter, depth)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_addition_checks_both_widths_and_charges_the_result() -> Result<(), Error> {
        let limits = EvaluationLimits {
            max_package_bytes: 1024,
            max_input_bytes: 1024,
            max_steps: 8,
            max_allocated_bytes: 192,
            max_output_bytes: 1024,
        };
        let sum = |max, left, right| Expr::UnsignedAdd {
            max,
            left: Box::new(Expr::constant(Value::Integer(left))),
            right: Box::new(Expr::constant(Value::Integer(right))),
        };
        for max in [u64::from(u32::MAX), u64::MAX] {
            let expr = sum(max, i128::from(max), 0);
            let mut exact = Meter::new(limits);
            assert_eq!(
                expression(&expr, &BTreeMap::new(), &BTreeMap::new(), &mut exact, 0)?,
                Value::Integer(i128::from(max))
            );
            assert_eq!(exact.usage(), (8, 192));
            for (left, right) in [(i128::from(max), 1), (-1, 0), (i128::from(max) + 1, 0)] {
                assert_eq!(
                    expression(
                        &sum(max, left, right),
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut Meter::new(limits),
                        0
                    ),
                    Err(Error::InvalidArtifact)
                );
            }
            assert_eq!(
                expression(
                    &expr,
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut Meter::new(EvaluationLimits {
                        max_steps: 7,
                        ..limits
                    }),
                    0
                ),
                Err(Error::StepBudgetExceeded)
            );
            assert_eq!(
                expression(
                    &expr,
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut Meter::new(EvaluationLimits {
                        max_allocated_bytes: 191,
                        ..limits
                    }),
                    0
                ),
                Err(Error::AllocationBudgetExceeded)
            );
        }
        Ok(())
    }

    #[test]
    fn byte_concat_admits_both_copy_lengths_before_allocation() -> Result<(), Error> {
        let limits = EvaluationLimits {
            max_package_bytes: 1024,
            max_input_bytes: 1024,
            max_steps: 4,
            max_allocated_bytes: 67,
            max_output_bytes: 1024,
        };
        let mut exact = Meter::new(limits);
        assert_eq!(
            exact.concat_bytes(&[0], &[128, 255])?,
            Value::Bytes(vec![0, 128, 255])
        );
        assert_eq!(exact.usage(), (4, 67));
        let mut work = Meter::new(EvaluationLimits {
            max_steps: 3,
            ..limits
        });
        assert_eq!(
            work.concat_bytes(&[0], &[128, 255]),
            Err(Error::StepBudgetExceeded)
        );
        assert_eq!(work.allocated, 0);
        let mut storage = Meter::new(EvaluationLimits {
            max_allocated_bytes: 66,
            ..limits
        });
        assert_eq!(
            storage.concat_bytes(&[0], &[128, 255]),
            Err(Error::AllocationBudgetExceeded)
        );
        let mut empty = Meter::new(EvaluationLimits {
            max_steps: 1,
            max_allocated_bytes: 64,
            ..limits
        });
        assert_eq!(empty.concat_bytes(&[], &[])?, Value::Bytes(vec![]));
        assert_eq!(empty.usage(), (1, 64));
        Ok(())
    }

    #[test]
    fn byte_slice_admits_work_and_storage_before_materializing_result() -> Result<(), Error> {
        let limits = EvaluationLimits {
            max_package_bytes: 1024,
            max_input_bytes: 1024,
            max_steps: 4,
            max_allocated_bytes: 67,
            max_output_bytes: 1024,
        };
        let mut meter = Meter {
            tariff: Tariff3::ZERO,
            limits,
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        assert_eq!(
            meter.copy_bytes(&[0, 128, 255])?,
            Value::Bytes(vec![0, 128, 255])
        );
        assert_eq!((meter.steps, meter.allocated), (4, 67));
        let mut work = Meter {
            tariff: Tariff3::ZERO,
            limits: EvaluationLimits {
                max_steps: 2,
                ..limits
            },
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        assert_eq!(
            work.copy_bytes(&[0, 128, 255]),
            Err(Error::StepBudgetExceeded)
        );
        assert_eq!(work.allocated, 0);
        let mut storage = Meter {
            tariff: Tariff3::ZERO,
            limits: EvaluationLimits {
                max_allocated_bytes: 66,
                ..limits
            },
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        assert_eq!(
            storage.copy_bytes(&[0, 128, 255]),
            Err(Error::AllocationBudgetExceeded)
        );
        Ok(())
    }

    #[test]
    fn byte_length_charges_operand_validation_and_u64_result() -> Result<(), Error> {
        let mut meter = Meter {
            tariff: Tariff3::ZERO,
            limits: EvaluationLimits {
                max_package_bytes: 1024,
                max_input_bytes: 1024,
                max_steps: 100,
                max_allocated_bytes: 1024,
                max_output_bytes: 1024,
            },
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        let length = Expr::ByteLength {
            min: 0,
            max: 32,
            value: Box::new(Expr::constant(Value::Bytes(vec![0, 1, 255]))),
        };
        assert_eq!(
            expression(&length, &BTreeMap::new(), &BTreeMap::new(), &mut meter, 0)?,
            Value::Integer(3)
        );
        // Operator, operand visit/copy, byte-bound validation, result copy.
        assert_eq!(meter.steps, 5);
        assert_eq!(meter.allocated, 131);
        Ok(())
    }

    #[test]
    fn unsigned_subtraction_charges_operands_validation_and_result() -> Result<(), Error> {
        let mut meter = Meter {
            tariff: Tariff3::ZERO,
            limits: EvaluationLimits {
                max_package_bytes: 1024,
                max_input_bytes: 1024,
                max_steps: 100,
                max_allocated_bytes: 1024,
                max_output_bytes: 1024,
            },
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        let subtract = Expr::UnsignedSubtract {
            max: u64::MAX,
            left: Box::new(Expr::constant(Value::Integer(9))),
            right: Box::new(Expr::constant(Value::Integer(4))),
        };
        assert_eq!(
            expression(&subtract, &BTreeMap::new(), &BTreeMap::new(), &mut meter, 0)?,
            Value::Integer(5)
        );
        // Operator, two constant visits/copies, two validations, result copy.
        assert_eq!(meter.steps, 8);
        assert_eq!(meter.allocated, 192);
        Ok(())
    }

    #[test]
    fn value_storage_meter_uses_architecture_independent_units() -> Result<(), Error> {
        let mut meter = Meter {
            tariff: Tariff3::ZERO,
            limits: EvaluationLimits {
                max_package_bytes: 1024,
                max_input_bytes: 1024,
                max_steps: 100,
                max_allocated_bytes: 1024,
                max_output_bytes: 1024,
            },
            steps: 0,
            allocated: 0,
            atomic_charges: false,
            scratch_live: 0,
            scratch_peak: 0,
            order: AdmissionOrder::default(),
            byte_steps: ByteStepMeter::Shared,
        };
        let value = Value::Map(vec![(
            Value::Text("id".into()),
            Value::Bytes(vec![1, 2, 3]),
        )]);
        meter.charge(&value, 0)?;
        // Three fixed 64-byte value cells plus two key bytes and three data bytes.
        assert_eq!(meter.allocated, 197);
        assert_eq!(meter.steps, 3);
        Ok(())
    }
}
