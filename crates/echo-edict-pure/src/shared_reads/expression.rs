// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! This module owns expression and predicate evaluation under `edict.core-cost/v2`.
//!
//! Every node costs one step. Reading a local, field, element or fold state
//! shares the value. Building a record, list or variant pays its shell. A call
//! pays one step per parameter plus two, and a fold pays one step per
//! iteration plus the call. Each charge is admitted before the work it pays
//! for, and none exceeds the schedule's static rule for the same node.
use super::logical_size;
use super::value::{Shared, Size, Tagged, CELL};
use crate::tariff_size::{event_touched, produced_size, static_type};
use crate::{
    evaluate::Meter,
    integer_operations,
    model::{
        Comparison, Expr, Helper, IdentityIntrinsic, IntegerOperation, MatchArm, OptionOperation,
        Predicate, RuntimeType,
    },
    EvaluationError as Error,
};
use echo_edict_canonical::CanonicalValueV1 as Value;
use std::collections::BTreeMap;
use std::rc::Rc;

/// The values bound in one lexical frame.
pub type Locals<'p> = BTreeMap<&'p str, Shared<'p>>;

pub struct Evaluator<'p, 'm> {
    pub helpers: &'p BTreeMap<String, Helper>,
    pub meter: &'m mut Meter,
}

impl<'p> Evaluator<'p, '_> {
    /// Admits a value's shell, in cells as steps and in bytes.
    pub(super) fn build(&mut self, size: Size) -> Result<(), Error> {
        self.meter.charge_steps(size.cells)?;
        self.meter.allocate(size.bytes)?;
        #[cfg(any(test, feature = "meter_inspection"))]
        {
            self.meter.order.admitted += 1;
        }
        Ok(())
    }

    /// Runs `body` with an empty vector of room for `slots` operands. The
    /// slots are reserved against the host scratch bound before the vector's
    /// storage is requested, and returned when `body` ends, by success or by
    /// the first failure.
    fn with_scratch<T, R>(
        &mut self,
        slots: usize,
        body: impl FnOnce(&mut Self, Vec<T>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.meter.reserve_scratch(slots)?;
        let mut values = Vec::new();
        let outcome = values
            .try_reserve_exact(slots)
            .map_err(|_| Error::HostAllocationFailed)
            .and_then(|()| body(self, values));
        self.meter.release_scratch(slots);
        outcome
    }

    /// A present Option holding `item`: its shell's storage is created here,
    /// after the caller has admitted it.
    #[allow(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "the receiver records the order only under test"
    )]
    fn present(&mut self, item: Shared<'p>) -> Shared<'p> {
        #[cfg(any(test, feature = "meter_inspection"))]
        {
            self.meter.order.admitted_at_last_allocation = Some(self.meter.order.admitted);
        }
        Shared::Present(Rc::new(item))
    }

    /// Evaluates one expression and charges its `ambyte-tariff/3` event as
    /// the copying schedule does (`crate::evaluate::expression`): the same
    /// events, with values sized by [`logical_size`].
    pub fn expression(
        &mut self,
        expr: &'p Expr,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        let outer = self.meter.begin_operands();
        let result = self.evaluate_expression(expr, locals, depth);
        let operands = self.meter.end_operands(outer);
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                if matches!(expr, Expr::Fail(_)) {
                    self.meter.tariff_event(0);
                }
                return Err(error);
            }
        };
        let size = produced_size(
            expr,
            self.helpers,
            (operands, self.meter.last_produced()),
            |ty| logical_size::typed(&value, ty),
            || logical_size::untyped(&value),
        );
        if let Some(touched) = event_touched(expr, size, operands) {
            self.meter.tariff_event(touched);
        }
        self.meter.produced(size);
        Ok(value)
    }

    fn evaluate_expression(
        &mut self,
        expr: &'p Expr,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        self.meter.step(depth)?;
        match expr {
            Expr::Constant(value, _) => self.constant(value),
            Expr::Local(id, _) => locals
                .get(id.as_str())
                .cloned()
                .ok_or(Error::InvalidArtifact),
            Expr::Field(base, name) => {
                let Shared::Record(fields) = self.expression(base, locals, depth + 1)? else {
                    return Err(Error::InvalidArtifact);
                };
                fields
                    .iter()
                    .find_map(|(key, value)| (*key == name).then(|| value.clone()))
                    .ok_or(Error::InvalidArtifact)
            }
            Expr::List(items) => self.with_scratch(items.len(), |this, mut values| {
                for item in items {
                    values.push(this.expression(item, locals, depth + 1)?);
                }
                this.build(Size::list_shell(values.len())?)?;
                Ok(Shared::List(Rc::from(values)))
            }),
            Expr::Record(fields) => self.with_scratch(fields.len(), |this, mut values| {
                let mut shell = CELL;
                for (key, value) in fields {
                    values.push((key.as_str(), this.expression(value, locals, depth + 1)?));
                    shell = shell.field(key)?;
                }
                this.build(shell)?;
                Ok(Shared::Record(Rc::from(values)))
            }),
            Expr::OrderedRecord(fields) => self.with_scratch(fields.len(), |this, mut values| {
                let mut shell = CELL;
                // Authored order decides which failing field ends the call.
                for (key, value) in fields {
                    values.push((key.as_str(), this.expression(value, locals, depth + 1)?));
                    shell = shell.field(key)?;
                }
                this.build(shell)?;
                // The value is the canonical record, as under copying: keys
                // shorter first, then bytewise. Names are unique, so the order
                // is total and an in-place sort allocates nothing.
                values.sort_unstable_by(|(left, _), (right, _)| {
                    left.len()
                        .cmp(&right.len())
                        .then_with(|| left.as_bytes().cmp(right.as_bytes()))
                });
                Ok(Shared::Record(Rc::from(values)))
            }),
            // A failure returns no value; its step is already charged.
            Expr::Fail(failure) => Err(Error::UnmappedFailure(failure.clone())),
            Expr::Variant {
                identity,
                case,
                payload,
            } => {
                let payload = match payload {
                    Some(payload) => Some(self.expression(payload, locals, depth + 1)?),
                    None => None,
                };
                self.build(Size::variant(CELL, identity, case)?)?;
                Ok(Shared::Variant(Rc::new(Tagged {
                    identity,
                    case,
                    payload,
                })))
            }
            Expr::Match(scrutinee, arms) => self.dispatch(scrutinee, arms, locals, depth),
            Expr::If(condition, yes, no) => {
                let selected = self.predicate(condition, locals, depth + 1)?;
                // The branch-selection event touches its Bool condition.
                self.meter.tariff_event(1);
                let branch = if selected { yes } else { no };
                self.expression(branch, locals, depth + 1)
            }
            Expr::Fold {
                initial,
                step,
                bound,
                state,
            } => self.fold(initial, step, *bound, state, locals, depth),
            Expr::Call(name, args) => {
                let helper = self.helpers.get(name).ok_or(Error::UnsupportedProgram)?;
                if args.len() != helper.params.len() {
                    return Err(Error::InvalidArtifact);
                }
                self.with_scratch(args.len(), |this, mut values| {
                    for argument in args {
                        values.push(this.expression(argument, locals, depth + 1)?);
                    }
                    // tariff/3: the call keeps its `a` when its body fails
                    // (R3-F4 of #1268; oracle `Op::Call`).
                    this.call(helper, values, depth + 1).inspect_err(|_| {
                        this.meter.tariff_event(0);
                    })
                })
            }
            Expr::UnsignedAdd { max, left, right }
            | Expr::UnsignedSubtract { max, left, right } => {
                let (Shared::Integer(left), Shared::Integer(right)) = (
                    self.expression(left, locals, depth + 1)?,
                    self.expression(right, locals, depth + 1)?,
                ) else {
                    return Err(Error::InvalidArtifact);
                };
                // One step per operand cell, and the result is a new value.
                self.meter.charge_steps(2)?;
                self.build(CELL)?;
                let limit = i128::from(*max);
                if !(0..=limit).contains(&left) || !(0..=limit).contains(&right) {
                    return Err(Error::InvalidArtifact);
                }
                let result = if matches!(expr, Expr::UnsignedAdd { .. }) {
                    left.checked_add(right).filter(|value| *value <= limit)
                } else {
                    left.checked_sub(right).filter(|value| *value >= 0)
                };
                if result.is_none() {
                    // tariff/3: a failed arithmetic event touches its two
                    // operands and delivers nothing (F4 of #1268).
                    self.meter
                        .tariff_event(crate::evaluate::unsigned_width(*max).saturating_mul(2));
                }
                result.map(Shared::Integer).ok_or(Error::InvalidArtifact)
            }
            Expr::ListLength { .. }
            | Expr::ListAt { .. }
            | Expr::ListAppend { .. }
            | Expr::ListConcat { .. } => self.list_operation(expr, locals, depth),
            Expr::Integer {
                operation,
                max,
                left,
                right,
            } => {
                let (Shared::Integer(left), Shared::Integer(right)) = (
                    self.expression(left, locals, depth + 1)?,
                    self.expression(right, locals, depth + 1)?,
                ) else {
                    return Err(Error::InvalidArtifact);
                };
                // One step per operand cell; the result, with a checked
                // result's presence cell, is a new value charged in full.
                self.meter.charge_steps(2)?;
                let word = |value: i128| {
                    u64::try_from(value)
                        .ok()
                        .filter(|value| value <= max)
                        .ok_or(Error::InvalidArtifact)
                };
                let value = integer_operations::apply(*operation, *max, word(left)?, word(right)?)
                    .map(|value| Shared::Integer(i128::from(value)));
                // The result's size is known before its storage exists: one
                // cell for a word or an absent result, two for a present
                // checked result. It is admitted, and only then built.
                if matches!(operation, IntegerOperation::Min | IntegerOperation::Max) {
                    let result = value.ok_or(Error::InvalidArtifact)?;
                    self.build(CELL)?;
                    return Ok(result);
                }
                let result = if let Some(value) = value {
                    self.build(CELL.plus(CELL)?)?;
                    self.present(value)
                } else {
                    self.build(CELL)?;
                    Shared::Absent
                };
                Ok(result)
            }
            Expr::Option {
                operation, args, ..
            } => self.option_operation(*operation, args, locals, depth),
            Expr::Identity(intrinsic, args) => self.identity(*intrinsic, args, locals, depth),
            Expr::ByteUtf8 { .. }
            | Expr::ByteAt { .. }
            | Expr::ByteLength { .. }
            | Expr::ByteCount { .. }
            | Expr::ByteSlice { .. }
            | Expr::ByteConcat { .. } => self.byte_operation(expr, locals, depth),
        }
    }

    /// Evaluates a byte operand within its declared length bounds.
    fn bytes(
        &mut self,
        operand: &'p Expr,
        (min, max): (u64, u64),
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Rc<[u8]>, Error> {
        let Shared::Bytes(bytes) = self.expression(operand, locals, depth + 1)? else {
            return Err(Error::InvalidArtifact);
        };
        let length = u64::try_from(bytes.len()).map_err(|_| Error::InvalidArtifact)?;
        if !(min..=max).contains(&length) {
            return Err(Error::InvalidArtifact);
        }
        Ok(bytes)
    }

    /// Evaluates an unsigned index operand.
    fn index(
        &mut self,
        operand: &'p Expr,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<usize, Error> {
        let Shared::Integer(index) = self.expression(operand, locals, depth + 1)? else {
            return Err(Error::InvalidArtifact);
        };
        usize::try_from(index).map_err(|_| Error::InvalidArtifact)
    }

    /// A byte operation keeps its copying call work (amblicit#340; Amblicit's
    /// `edict.core-cost/v2` keeps the v1 charge of every operation without a
    /// shared rule): one step per operand cell plus the full-size bytes of
    /// each operand and of the result, as the provider lowerer and verifier
    /// charge it. A byte operand is one cell of `CELL.bytes` plus its bytes;
    /// an index or needle operand and a scalar result are one cell. Its
    /// result is a new value charged in full. Each charge is admitted before
    /// the work.
    fn byte_operation(
        &mut self,
        expr: &'p Expr,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        /// Operand cells and bytes plus the result's bytes, or `None` on
        /// overflow.
        fn work(operands: &[&[u8]], scalars: u64, result: u64) -> Option<u64> {
            let cell = CELL.cells.checked_add(CELL.bytes)?;
            operands
                .iter()
                .try_fold(scalars.checked_mul(cell)?, |total, bytes| {
                    total
                        .checked_add(cell)?
                        .checked_add(u64::try_from(bytes.len()).ok()?)
                })?
                .checked_add(result)
        }
        let result = match expr {
            Expr::ByteUtf8 { min, max, value } => {
                let bytes = self.bytes(value, (*min, *max), locals, depth)?;
                self.meter.charge_steps(
                    work(&[&bytes], 0, CELL.bytes).ok_or(Error::StepBudgetExceeded)?,
                )?;
                Shared::Bool(std::str::from_utf8(&bytes).is_ok())
            }
            // `len` and `at` read a stored length or one octet, so their byte
            // operand is charged one cell, not its bytes (amblicit#423).
            Expr::ByteLength { min, max, value } => {
                let bytes = self.bytes(value, (*min, *max), locals, depth)?;
                self.meter
                    .charge_steps(work(&[], 1, CELL.bytes).ok_or(Error::StepBudgetExceeded)?)?;
                Shared::Integer(i128::try_from(bytes.len()).map_err(|_| Error::InvalidArtifact)?)
            }
            Expr::ByteCount {
                min,
                max,
                value,
                needle,
            } => {
                let bytes = self.bytes(value, (*min, *max), locals, depth)?;
                self.meter.charge_steps(
                    work(&[&bytes], 1, CELL.bytes).ok_or(Error::StepBudgetExceeded)?,
                )?;
                let count = bytes
                    .iter()
                    .fold(0_usize, |count, byte| count + usize::from(byte == needle));
                Shared::Integer(i128::try_from(count).map_err(|_| Error::InvalidArtifact)?)
            }
            Expr::ByteAt {
                min,
                max,
                value,
                index,
            } => {
                let bytes = self.bytes(value, (*min, *max), locals, depth)?;
                let index = self.index(index, locals, depth)?;
                self.meter
                    .charge_steps(work(&[], 2, CELL.bytes).ok_or(Error::StepBudgetExceeded)?)?;
                Shared::Integer(i128::from(*bytes.get(index).ok_or(Error::InvalidArtifact)?))
            }
            Expr::ByteSlice {
                min,
                max,
                value,
                start,
                end,
            } => {
                let bytes = self.bytes(value, (*min, *max), locals, depth)?;
                let start = self.index(start, locals, depth)?;
                let end = self.index(end, locals, depth)?;
                let selected = bytes.get(start..end).ok_or(Error::InvalidArtifact)?;
                let result = u64::try_from(selected.len())
                    .ok()
                    .and_then(|length| length.checked_add(CELL.bytes));
                self.meter.charge_steps(
                    result
                        // The operand is one cell: only the result is copied
                        // (amblicit#430).
                        .and_then(|result| work(&[], 3, result))
                        .ok_or(Error::StepBudgetExceeded)?,
                )?;
                return self.fresh_bytes(&[selected]);
            }
            Expr::ByteConcat {
                left_min,
                left_max,
                right_min,
                right_max,
                left,
                right,
            } => {
                let left = self.bytes(left, (*left_min, *left_max), locals, depth)?;
                let right = self.bytes(right, (*right_min, *right_max), locals, depth)?;
                let result = u64::try_from(left.len())
                    .ok()
                    .and_then(|left| left.checked_add(u64::try_from(right.len()).ok()?))
                    .and_then(|length| length.checked_add(CELL.bytes));
                self.meter.charge_steps(
                    result
                        .and_then(|result| work(&[&left, &right], 0, result))
                        .ok_or(Error::StepBudgetExceeded)?,
                )?;
                return self.fresh_bytes(&[&left, &right]);
            }
            _ => return Err(Error::InvalidArtifact),
        };
        self.build(result.full_size()?)?;
        Ok(result)
    }

    /// Builds a new byte value from `parts`, admitting its full charge, one
    /// cell and its bytes, before any host storage is reserved or copied.
    fn fresh_bytes(&mut self, parts: &[&[u8]]) -> Result<Shared<'p>, Error> {
        let total = parts
            .iter()
            .try_fold(0_usize, |total, part| total.checked_add(part.len()))
            .ok_or(Error::AllocationBudgetExceeded)?;
        self.build(CELL.plus(Size {
            cells: 0,
            bytes: super::value::length(total)?,
        })?)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(total)
            .map_err(|_| Error::HostAllocationFailed)?;
        for part in parts {
            bytes.extend_from_slice(part);
        }
        Ok(Shared::Bytes(Rc::from(bytes)))
    }

    /// An identity intrinsic runs outside the shared heap: every operand is
    /// copied in and charged at full size, as a target intrinsic is under
    /// Amblicit's schedule, then the call does its copying-schedule work and
    /// returns a new 32-byte value.
    fn identity(
        &mut self,
        intrinsic: IdentityIntrinsic,
        args: &'p [Expr],
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        let types = intrinsic.parameter_types();
        if args.len() != types.len() {
            return Err(Error::InvalidArtifact);
        }
        self.with_scratch(args.len(), |this, mut operands| {
            for (argument, ty) in args.iter().zip(&types) {
                let shared = this.expression(argument, locals, depth + 1)?;
                this.build(shared.full_size()?)?;
                operands.push(super::to_canonical(&shared, ty, depth + 1)?);
            }
            let identity = crate::identity::apply(
                intrinsic,
                &operands,
                this.meter,
                crate::identity::Scratch::InOperandCopy,
                depth,
            )?;
            let Value::Bytes(bytes) = identity else {
                return Err(Error::InvalidArtifact);
            };
            Ok(Shared::Bytes(Rc::from(bytes)))
        })
    }

    /// An `Option` operation keeps its copying (v1) charge, as Amblicit's
    /// `edict.core-cost/v2` keeps it for every prelude operation without a
    /// shared rule, and as the provider lowerer and verifier charge it: call
    /// work of the operand cells plus the bytes of each operand and of the
    /// result, and the result built in full (amblicit#340). A constructed
    /// payload and an unwrapped or defaulted item stay shared in storage; the
    /// charge is the rule's, admitted before the result is returned.
    fn option_operation(
        &mut self,
        operation: OptionOperation,
        args: &'p [Expr],
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        self.with_scratch(args.len(), |this, mut values| {
            let mut work = 0_u64;
            for argument in args {
                let value = this.expression(argument, locals, depth + 1)?;
                let size = value.full_size()?;
                work = work
                    .checked_add(size.cells)
                    .and_then(|work| work.checked_add(size.bytes))
                    .ok_or(Error::StepBudgetExceeded)?;
                values.push(value);
            }
            // Only `some` allocates (its presence shell); every other result is a
            // scalar or an existing shared value. Its size is computed, and its
            // call work and construction admitted, before the shell is created.
            if let (OptionOperation::Some, [item]) = (operation, values.as_slice()) {
                let size = CELL.plus(item.full_size()?)?;
                this.meter.charge_steps(
                    work.checked_add(size.bytes)
                        .ok_or(Error::StepBudgetExceeded)?,
                )?;
                this.build(size)?;
                return Ok(this.present(item.clone()));
            }
            let result = match (operation, values.as_slice()) {
                (OptionOperation::None, []) => Shared::Absent,
                (OptionOperation::IsSome, [operand]) => Shared::Bool(match operand {
                    Shared::Present(_) => true,
                    Shared::Absent => false,
                    _ => return Err(Error::InvalidArtifact),
                }),
                // A checked artifact proved presence; absence is a forged artifact.
                (OptionOperation::Unwrap, [Shared::Present(item)])
                | (OptionOperation::Default, [Shared::Present(item), _]) => Shared::clone(item),
                (OptionOperation::Default, [Shared::Absent, fallback]) => fallback.clone(),
                _ => return Err(Error::InvalidArtifact),
            };
            let size = result.full_size()?;
            this.meter.charge_steps(
                work.checked_add(size.bytes)
                    .ok_or(Error::StepBudgetExceeded)?,
            )?;
            this.build(size)?;
            Ok(result)
        })
    }

    fn constant(&mut self, value: &Value) -> Result<Shared<'p>, Error> {
        match value {
            Value::Bool(value) => {
                self.build(CELL)?;
                Ok(Shared::Bool(*value))
            }
            Value::Integer(value) => {
                self.build(CELL)?;
                Ok(Shared::Integer(*value))
            }
            // Byte constants are copied in full, as under the copying schedule.
            Value::Bytes(bytes) => {
                self.build(CELL.plus(Size {
                    cells: 0,
                    bytes: super::value::length(bytes.len())?,
                })?)?;
                Ok(Shared::Bytes(Rc::from(bytes.as_slice())))
            }
            _ => Err(Error::InvalidArtifact),
        }
    }

    fn dispatch(
        &mut self,
        scrutinee: &'p Expr,
        arms: &'p [MatchArm],
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        let value = self.expression(scrutinee, locals, depth + 1)?;
        // tariff/3: one branch-selection event touching the scrutinee's
        // active payload (0 without one), not its tag.
        let selection = static_type(scrutinee, self.helpers).map_or_else(
            || logical_size::untyped(&value),
            |ty| logical_size::typed(&value, ty),
        );
        self.meter.tariff_event(selection);
        let Shared::Variant(tagged) = value else {
            return Err(Error::InvalidArtifact);
        };
        // Dispatch scans at most every arm.
        self.meter
            .charge_steps(super::value::length(arms.len())?.saturating_add(1))?;
        let arm = arms
            .iter()
            .find(|arm| arm.case == tagged.case)
            .ok_or(Error::InvalidArtifact)?;
        let Some(binder) = &arm.binder else {
            return self.expression(&arm.body, locals, depth + 1);
        };
        // The payload binder is one shared reference in the enclosing frame,
        // removed again when the arm returns.
        self.meter.charge_steps(1)?;
        let payload = tagged.payload.clone().ok_or(Error::InvalidArtifact)?;
        if locals.insert(binder.as_str(), payload).is_some() {
            return Err(Error::InvalidArtifact);
        }
        let result = self.expression(&arm.body, locals, depth + 1);
        locals.remove(binder.as_str());
        result
    }

    fn fold(
        &mut self,
        initial: &'p Expr,
        step: &str,
        bound: u64,
        state: &RuntimeType,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        let helper = self.helpers.get(step).ok_or(Error::UnsupportedProgram)?;
        if !helper.source_owned
            || !helper.fold_capability
            || helper.params.len() != 1
            || helper.params[0].ty != *state
            || helper.ty != *state
        {
            return Err(Error::InvalidArtifact);
        }
        let mut value = self.expression(initial, locals, depth + 1)?;
        for _ in 0..bound {
            self.meter.step(depth + 1)?;
            // One loop-round event per entered round.
            self.meter.tariff_event(0);
            value = self.call(helper, std::iter::once(value), depth + 1)?;
        }
        Ok(value)
    }

    /// Runs a helper body in a fresh frame. Arguments and the result are passed
    /// by reference: one step per parameter plus two.
    pub(super) fn call(
        &mut self,
        helper: &'p Helper,
        arguments: impl IntoIterator<Item = Shared<'p>>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        if !helper.source_owned {
            return Err(Error::UnsupportedProgram);
        }
        self.meter
            .charge_steps(super::value::length(helper.params.len())?.saturating_add(2))?;
        let mut frame = Locals::new();
        for (parameter, value) in helper.params.iter().zip(arguments) {
            if frame.insert(parameter.id.as_str(), value).is_some() {
                return Err(Error::InvalidArtifact);
            }
        }
        for binding in &helper.bindings {
            let value = self.expression(&binding.value, &mut frame, depth)?;
            if frame.insert(binding.id.as_str(), value).is_some() {
                return Err(Error::InvalidArtifact);
            }
        }
        self.expression(&helper.result, &mut frame, depth)
    }

    fn list_operation(
        &mut self,
        expr: &'p Expr,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<Shared<'p>, Error> {
        match expr {
            Expr::ListLength { value, .. } => {
                let Shared::List(items) = self.expression(value, locals, depth + 1)? else {
                    return Err(Error::InvalidArtifact);
                };
                self.build(CELL)?;
                Ok(Shared::Integer(i128::from(super::value::length(
                    items.len(),
                )?)))
            }
            Expr::ListAt { value, index, .. } => {
                let (Shared::List(items), Shared::Integer(index)) = (
                    self.expression(value, locals, depth + 1)?,
                    self.expression(index, locals, depth + 1)?,
                ) else {
                    return Err(Error::InvalidArtifact);
                };
                // An indexed read shares the element; the list is not rescanned.
                let index = usize::try_from(index).map_err(|_| Error::InvalidArtifact)?;
                items.get(index).cloned().ok_or(Error::InvalidArtifact)
            }
            Expr::ListAppend { ty, value, item } => {
                let RuntimeType::List { max, .. } = ty else {
                    return Err(Error::InvalidArtifact);
                };
                let (Shared::List(items), entry) = (
                    self.expression(value, locals, depth + 1)?,
                    self.expression(item, locals, depth + 1)?,
                ) else {
                    return Err(Error::InvalidArtifact);
                };
                if super::value::length(items.len())? >= *max {
                    return Err(Error::InvalidArtifact);
                }
                // A new shell of shared references, one per item.
                self.build(Size::list_shell(items.len().saturating_add(1))?)?;
                let mut values = Vec::new();
                values
                    .try_reserve_exact(items.len().saturating_add(1))
                    .map_err(|_| Error::HostAllocationFailed)?;
                values.extend(items.iter().cloned());
                values.push(entry);
                Ok(Shared::List(Rc::from(values)))
            }
            Expr::ListConcat {
                left_type,
                right_type,
                left,
                right,
            } => {
                let (
                    RuntimeType::List { max: left_max, .. },
                    RuntimeType::List { max: right_max, .. },
                ) = (left_type.as_ref(), right_type.as_ref())
                else {
                    return Err(Error::InvalidArtifact);
                };
                let (Shared::List(left), Shared::List(right)) = (
                    self.expression(left, locals, depth + 1)?,
                    self.expression(right, locals, depth + 1)?,
                ) else {
                    return Err(Error::InvalidArtifact);
                };
                if super::value::length(left.len())? > *left_max
                    || super::value::length(right.len())? > *right_max
                {
                    return Err(Error::InvalidArtifact);
                }
                let total = left.len().saturating_add(right.len());
                self.build(Size::list_shell(total)?)?;
                let mut values = Vec::new();
                values
                    .try_reserve_exact(total)
                    .map_err(|_| Error::HostAllocationFailed)?;
                values.extend(left.iter().cloned());
                values.extend(right.iter().cloned());
                Ok(Shared::List(Rc::from(values)))
            }
            _ => Err(Error::InvalidArtifact),
        }
    }

    pub fn predicate(
        &mut self,
        predicate: &'p Predicate,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<bool, Error> {
        self.meter.step(depth)?;
        let (op, left, right) = match predicate {
            Predicate::Compare { op, left, right } => (op, left, right),
            Predicate::Not(value) => {
                let value = self.predicate(value, locals, depth + 1)?;
                // tariff/3: one event touching its operand and result Bools.
                self.meter.tariff_event(2);
                return Ok(!value);
            }
            Predicate::Any(values) => return self.junction(values, true, locals, depth),
            Predicate::All(values) => return self.junction(values, false, locals, depth),
        };
        let outer = self.meter.begin_operands();
        let operands = (|| {
            let left = self.expression(left, locals, depth + 1)?;
            let right = self.expression(right, locals, depth + 1)?;
            Ok::<_, Error>((left, right))
        })();
        let touched = self.meter.end_operands(outer);
        let (left, right) = operands?;
        // A comparison touches both operands and its Bool result.
        self.meter.tariff_event(touched.saturating_add(1));
        // A comparison scans at most its shorter operand: unequal lengths
        // differ without a scan (amblicit#430).
        let scanned = left.full_size()?.bytes.min(right.full_size()?.bytes);
        self.meter.charge_steps(scanned)?;
        match (op, left, right) {
            (Comparison::Equal, Shared::Bool(left), Shared::Bool(right)) => Ok(left == right),
            (Comparison::NotEqual, Shared::Bool(left), Shared::Bool(right)) => Ok(left != right),
            (Comparison::Equal, Shared::Integer(left), Shared::Integer(right)) => Ok(left == right),
            (Comparison::NotEqual, Shared::Integer(left), Shared::Integer(right)) => {
                Ok(left != right)
            }
            (Comparison::Less, Shared::Integer(left), Shared::Integer(right)) => Ok(left < right),
            (Comparison::LessOrEqual, Shared::Integer(left), Shared::Integer(right)) => {
                Ok(left <= right)
            }
            (Comparison::Greater, Shared::Integer(left), Shared::Integer(right)) => {
                Ok(left > right)
            }
            (Comparison::GreaterOrEqual, Shared::Integer(left), Shared::Integer(right)) => {
                Ok(left >= right)
            }
            (Comparison::Equal, Shared::Bytes(left), Shared::Bytes(right)) => Ok(left == right),
            (Comparison::NotEqual, Shared::Bytes(left), Shared::Bytes(right)) => Ok(left != right),
            _ => Err(Error::UnsupportedProgram),
        }
    }
}

impl<'p> Evaluator<'p, '_> {
    /// `Any` (`decisive` true) or `All` (`decisive` false), as the copying
    /// schedule charges it: one event touching the `k` operand Bools it
    /// evaluated before the short-circuit and its result, `5 + k + 1`.
    fn junction(
        &mut self,
        items: &'p [Predicate],
        decisive: bool,
        locals: &mut Locals<'p>,
        depth: usize,
    ) -> Result<bool, Error> {
        let mut evaluated = 0_u64;
        let mut result = !decisive;
        for item in items {
            evaluated = evaluated.saturating_add(1);
            if self.predicate(item, locals, depth + 1)? == decisive {
                result = decisive;
                break;
            }
        }
        self.meter.tariff_event(evaluated.saturating_add(1));
        Ok(result)
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "test fixtures fail loudly")]
mod tests {
    use super::{Evaluator, Locals, Shared};
    use crate::{
        evaluate::Meter,
        model::{Expr, IntegerOperation},
        EvaluationLimits,
    };
    use std::collections::BTreeMap;
    use std::rc::Rc;

    fn limits() -> EvaluationLimits {
        EvaluationLimits {
            max_package_bytes: 0,
            max_input_bytes: 0,
            max_steps: 1_000,
            max_allocated_bytes: 0,
            max_output_bytes: 0,
        }
    }

    fn integer(value: i128) -> Expr {
        Expr::constant(echo_edict_canonical::CanonicalValueV1::Integer(value))
    }

    /// Allocation the meter recorded for evaluating `expr` with no locals.
    fn allocated(expr: &Expr) -> u64 {
        let helpers = BTreeMap::new();
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes: 1_000,
            ..limits()
        });
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        assert!(
            evaluator.expression(expr, &mut Locals::new(), 0).is_ok(),
            "evaluates"
        );
        meter.usage().1
    }

    /// Oracle: amblicit#340. A prelude call that builds a new value is
    /// charged that value in full: one cell for a word, and a presence cell
    /// plus its item for a present checked result. The two constant operands
    /// are one cell each.
    #[test]
    fn integer_results_are_charged_as_new_values() {
        let add = Expr::UnsignedAdd {
            max: 9,
            left: Box::new(integer(4)),
            right: Box::new(integer(5)),
        };
        let checked = |operation| Expr::Integer {
            operation,
            max: u64::MAX,
            left: Box::new(integer(4)),
            right: Box::new(integer(5)),
        };
        assert_eq!(allocated(&add), 3 * 64, "unsigned add");
        assert_eq!(allocated(&checked(IntegerOperation::Min)), 3 * 64, "min");
        assert_eq!(
            allocated(&checked(IntegerOperation::CheckedAdd)),
            4 * 64,
            "present checked result"
        );
        assert_eq!(
            allocated(&checked(IntegerOperation::CheckedSub)),
            3 * 64,
            "absent checked result"
        );
    }

    /// Steps the meter recorded for evaluating `expr` over `locals`.
    fn steps<'p>(
        helpers: &'p BTreeMap<String, crate::model::Helper>,
        expr: &'p Expr,
        locals: &mut Locals<'p>,
    ) -> u64 {
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes: 100_000,
            ..limits()
        });
        let mut evaluator = Evaluator {
            helpers,
            meter: &mut meter,
        };
        assert!(evaluator.expression(expr, locals, 0).is_ok(), "evaluates");
        meter.usage().0
    }

    /// Oracle: Amblicit's `edict.core-cost/v2` at the pinned compiler keeps
    /// the copying (v1) charge for every prelude operation without a shared
    /// rule, `core.option.*` among them. Its own work is the value it builds,
    /// `cells + 1` steps (one is the expression's step, the rest the build),
    /// and its call work is the operand cells plus the bytes of each operand
    /// and of the result (`fold_work.rs` `call`). Each local operand read is
    /// one step. Sizes: `Bytes` of n is one cell of 64 + n bytes; `Absent`,
    /// `Bool` and an integer one cell of 64; a present Option one cell more
    /// than its item. With `x` of 10 bytes, (1, 74), and `p = some(x)`,
    /// (2, 138):
    #[test]
    fn option_operations_charge_their_copying_call_work() {
        use crate::model::{OptionOperation, RuntimeType};
        let x = Shared::Bytes(Rc::from(vec![0x61_u8; 10]));
        let present = Shared::Present(Rc::new(x.clone()));
        let option = |operation, args: &[&str]| Expr::Option {
            operation,
            item: RuntimeType::Bytes { min: 0, max: 64 },
            args: args
                .iter()
                .map(|name| Expr::local((*name).into()))
                .collect(),
        };
        let helpers = BTreeMap::new();
        let cases = [
            // 1 + one read + (1 + 74) + result 138 + build 2 cells
            ("some(x)", option(OptionOperation::Some, &["x"]), 217),
            // 1 + result 64 + build 1 cell
            ("none()", option(OptionOperation::None, &[]), 66),
            // 1 + one read + (2 + 138) + result 64 + build 1 cell
            ("isSome(p)", option(OptionOperation::IsSome, &["p"]), 207),
            // 1 + one read + (2 + 138) + result 74 + build 1 cell
            ("unwrap(p)", option(OptionOperation::Unwrap, &["p"]), 217),
            // 1 + two reads + (1 + 64) + (1 + 74) + result 74 + build 1 cell
            (
                "default(a, x)",
                option(OptionOperation::Default, &["a", "x"]),
                218,
            ),
        ];
        for (name, expr, expected) in &cases {
            let mut locals = Locals::from([
                ("x", x.clone()),
                ("p", present.clone()),
                ("a", Shared::Absent),
            ]);
            assert_eq!(steps(&helpers, expr, &mut locals), *expected, "{name}");
        }
    }

    /// `some(x)` one allocation byte short of its result is refused as over
    /// budget, and at the exact budget it is charged exactly: the shell of
    /// 2 cells and 138 bytes (`x` of 10 bytes), nothing else allocated. As in
    /// `an_input_over_the_boundary_budget_is_refused_before_conversion`, this
    /// pins the outcome; that the refusal precedes creating the shell is
    /// structural (the shell is created only after `build` admits it), which
    /// only a counting allocator could observe.
    #[test]
    fn some_is_admitted_before_its_shell_is_created() {
        use crate::model::{OptionOperation, RuntimeType};
        use crate::EvaluationError;
        let helpers = BTreeMap::new();
        let expr = Expr::Option {
            operation: OptionOperation::Some,
            item: RuntimeType::Bytes { min: 0, max: 64 },
            args: vec![Expr::local("x".into())],
        };
        let run = |bytes: u64| {
            let mut meter = Meter::new(EvaluationLimits {
                max_allocated_bytes: bytes,
                ..limits()
            });
            let mut evaluator = Evaluator {
                helpers: &helpers,
                meter: &mut meter,
            };
            let mut locals = Locals::from([("x", Shared::Bytes(Rc::from(vec![0x61_u8; 10])))]);
            let outcome = evaluator.expression(&expr, &mut locals, 0).err();
            (outcome, meter.usage())
        };
        assert_eq!(
            run(137).0,
            Some(EvaluationError::AllocationBudgetExceeded),
            "one byte short"
        );
        assert_eq!(run(138), (None, (217, 138)), "exact");
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes: 1_000,
            ..limits()
        });
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        let mut locals = Locals::from([("x", Shared::Bytes(Rc::from(vec![0x61_u8; 10])))]);
        assert!(evaluator.expression(&expr, &mut locals, 0).is_ok());
        // `x` is a local (no admission); the shell is the one admission.
        assert_eq!(meter.order.admitted_at_last_allocation, Some(1), "order");
    }

    /// A present checked result is admitted before its shell exists: when
    /// the shell is created, three results have been admitted (the two
    /// constant operands, one cell each, and the result itself).
    #[test]
    fn a_checked_result_is_admitted_before_its_shell_is_created() {
        let helpers = BTreeMap::new();
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes: 1_000,
            ..limits()
        });
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        let checked = Expr::Integer {
            operation: IntegerOperation::CheckedAdd,
            max: u64::MAX,
            left: Box::new(integer(4)),
            right: Box::new(integer(5)),
        };
        assert!(evaluator
            .expression(&checked, &mut Locals::new(), 0)
            .is_ok());
        assert_eq!(meter.order.admitted, 3, "admissions");
        assert_eq!(
            meter.order.admitted_at_last_allocation,
            Some(3),
            "the shell was created before its admission"
        );
    }

    fn constants(count: usize) -> Vec<Expr> {
        (0..count).map(|_| integer(1)).collect()
    }

    /// Evaluates `expr` and returns its outcome, the usage, and the meter's
    /// scratch ledger: slots still live and the most that were live at once.
    fn scratch_run(
        expr: &Expr,
    ) -> (
        Result<(), crate::EvaluationError>,
        (u64, u64),
        (usize, usize),
    ) {
        let helpers = BTreeMap::new();
        let mut meter = Meter::new(EvaluationLimits {
            max_steps: u64::MAX,
            max_allocated_bytes: u64::MAX,
            ..limits()
        });
        let outcome = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        }
        .expression(expr, &mut Locals::new(), 0)
        .map(|_| ());
        (outcome, meter.usage(), meter.scratch())
    }

    /// Host scratch is a bound of its own, apart from the tariff: each
    /// literal holds one slot per item while its items are evaluated, so
    /// nested literals hold the sum of their widths, and every slot is
    /// returned on success and on the first failure.
    #[test]
    fn nested_literals_hold_scratch_for_their_widths_and_release_it() {
        let inner = Expr::List(constants(2));
        let list = Expr::List(vec![inner, integer(3)]);
        assert_eq!(scratch_run(&list).2, (0, 4), "list in list");
        let ordered = Expr::OrderedRecord(vec![
            ("a".into(), integer(1)),
            ("b".into(), Expr::Fail("Bad".into())),
        ]);
        let (outcome, _, scratch) = scratch_run(&ordered);
        assert_eq!(
            outcome,
            Err(crate::EvaluationError::UnmappedFailure("Bad".into())),
            "first failure"
        );
        assert_eq!(scratch, (0, 2), "released after the failure");
        // Authored order, not canonical order, decides the failure: "bb" is
        // authored first and sorts after "a".
        let reversed = Expr::OrderedRecord(vec![
            ("bb".into(), Expr::Fail("First".into())),
            ("a".into(), Expr::Fail("Second".into())),
        ]);
        assert_eq!(
            scratch_run(&reversed).0,
            Err(crate::EvaluationError::UnmappedFailure("First".into()))
        );
    }

    /// A literal wider than the bound is refused before any item is
    /// evaluated or any storage is created.
    #[test]
    fn a_literal_wider_than_the_scratch_bound_is_refused_before_evaluation() {
        use crate::{evaluate::MAX_SCRATCH_SLOTS, EvaluationError};
        let exact = Expr::List(constants(MAX_SCRATCH_SLOTS));
        assert_eq!(scratch_run(&exact).0, Ok(()), "exactly the bound");
        let over = Expr::List(constants(MAX_SCRATCH_SLOTS + 1));
        let (outcome, usage, scratch) = scratch_run(&over);
        assert_eq!(outcome, Err(EvaluationError::HostAllocationFailed));
        assert_eq!(usage, (1, 0), "only the literal's own step");
        assert_eq!(scratch, (0, 0));
    }

    /// The bound covers simultaneous live storage: an inner literal that fits
    /// alone is refused while the outer literal's slots are held.
    #[test]
    fn nested_literals_are_bounded_together() {
        use crate::{evaluate::MAX_SCRATCH_SLOTS, EvaluationError};
        let half = MAX_SCRATCH_SLOTS / 2 + 1;
        let mut items = constants(half);
        items[0] = Expr::List(constants(half));
        let (outcome, usage, scratch) = scratch_run(&Expr::List(items));
        assert_eq!(outcome, Err(EvaluationError::HostAllocationFailed));
        assert_eq!(usage, (2, 0), "the two literals' steps only");
        assert_eq!(scratch, (0, half), "released after the refusal");
    }

    /// Reads hand back the stored value itself, never a copy: the property
    /// that makes the schedule's one-step, zero-byte read charge true.
    #[test]
    fn local_field_and_element_reads_share_storage_and_allocate_nothing() {
        let list: Rc<[Shared<'_>]> = Rc::from(vec![Shared::Integer(1), Shared::Integer(2)]);
        let record = Shared::Record(Rc::from(vec![("items", Shared::List(Rc::clone(&list)))]));
        let element = Shared::List(Rc::from(vec![Shared::List(Rc::clone(&list))]));
        let helpers = BTreeMap::new();
        let mut meter = Meter::new(limits());
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        let mut locals = Locals::from([("r", record), ("e", element)]);
        let local = Expr::local("r".into());
        let field = Expr::Field(Box::new(Expr::local("r".into())), "items".into());
        let at = Expr::ListAt {
            ty: crate::model::RuntimeType::List { item: None, max: 1 },
            value: Box::new(Expr::local("e".into())),
            index: Box::new(Expr::constant(
                echo_edict_canonical::CanonicalValueV1::Integer(0),
            )),
        };
        let Ok(Shared::Record(read)) = evaluator.expression(&local, &mut locals, 0) else {
            panic!("local read")
        };
        let Some(Shared::Record(stored)) = locals.get("r") else {
            panic!("stored record")
        };
        assert!(Rc::ptr_eq(&read, stored), "local read copied the record");
        let mut meter = Meter::new(EvaluationLimits {
            max_allocated_bytes: 64,
            ..limits()
        });
        let mut evaluator = Evaluator {
            helpers: &helpers,
            meter: &mut meter,
        };
        let Ok(Shared::List(projected)) = evaluator.expression(&field, &mut locals, 0) else {
            panic!("field read")
        };
        let Ok(Shared::List(indexed)) = evaluator.expression(&at, &mut locals, 0) else {
            panic!("element read")
        };
        assert!(Rc::ptr_eq(&projected, &list), "field read copied the list");
        assert!(Rc::ptr_eq(&indexed, &list), "element read copied the list");
        // Only the index constant allocated: one 64-byte cell.
        assert_eq!(meter.usage(), (6, 64));
    }
}
