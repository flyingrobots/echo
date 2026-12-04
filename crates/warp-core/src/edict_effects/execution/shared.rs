// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Effect-program execution under the shared-read Core cost schedule,
//! `edict.core-cost/v2`, selected by `core.cost.shared-reads/v1` (echo#1016).
//!
//! Locals hold shared values, so reading one between instructions never
//! copies it, and every expression and predicate is metered by the shared
//! evaluator. The intent's input and output cross the boundary as a pure
//! shared-read program's do: two steps per cell and the value's bytes. Each
//! effect step keeps its copying-schedule charge exactly: every read, graph
//! read, emission and obstruction is validated and charged as the copying
//! executor charges it.
//! A value crosses into an effect step as its canonical form, and a value an
//! effect step returns is shared from then on.
use super::{
    address_value, forget, EffectFrameError, EffectGraphSchema, Evaluation, GraphRead, Instruction,
    Program, RecordedNodeAccess,
};
use crate::edict_effects::mutations::{EffectMutation, MutationKind};
use crate::edict_pure::tariff_size::typed_size;
use crate::edict_pure::{
    evaluate::{validate, Meter, VALUE_CELL_BYTES},
    model::{Expr, Helper, Predicate, RuntimeType},
    shared_reads::{
        admit_expression, admit_helpers, admit_predicate, from_canonical, to_canonical, Evaluator,
        Locals, Shared,
    },
    EvaluationError as Error,
};
use crate::edict_read::{
    closure_guided, closure_read, edge_read, GraphReadSession, GraphReadUsage, Guide,
    NodeAtomAccess, ReadError, ReadLimits, ReadObstruction,
};
use crate::{SlotId, SlotReading};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::collections::BTreeMap;

/// Refuses, before any work, a program using an operation without a
/// shared-read rule, in any helper, constraint, instruction or result.
pub(super) fn admit(program: &Program) -> Result<(), Error> {
    admit_helpers(&program.helpers)?;
    if let Some(basis) = &program.basis {
        admit_expression(basis)?;
    }
    for (_, constraint) in &program.constraints {
        admit_predicate(constraint)?;
    }
    admit_block(&program.instructions)?;
    admit_expression(&program.result)
}

fn admit_block(instructions: &[Instruction]) -> Result<(), Error> {
    for instruction in instructions {
        match instruction {
            Instruction::For { iterable, body, .. } => {
                admit_expression(iterable)?;
                admit_block(body)?;
            }
            Instruction::Branch {
                condition,
                then_body,
                else_body,
            } => {
                admit_predicate(condition)?;
                admit_block(then_body)?;
                admit_block(else_body)?;
            }
            Instruction::Let(binding) | Instruction::Mutation { binding, .. } => {
                admit_expression(&binding.value)?;
            }
            // A read's arm payloads run on this evaluator too
            // (flyingrobots/echo#1312), as an attempt arm's do.
            Instruction::Read {
                binding, failures, ..
            }
            | Instruction::GraphRead {
                binding, failures, ..
            } => {
                admit_expression(&binding.value)?;
                for arm in failures.values() {
                    if let Some(built) = &arm.payload {
                        admit_expression(&built.record)?;
                    }
                }
            }
            Instruction::Require { condition, reason } => {
                admit_predicate(condition)?;
                admit_expression(&reason.payload)?;
            }
            Instruction::Attempt { binding, arms } => {
                admit_expression(&binding.value)?;
                for reason in arms.values() {
                    admit_expression(&reason.payload)?;
                }
            }
        }
    }
    Ok(())
}

/// The state one shared-schedule evaluation threads through its blocks.
struct Run<'p, 'm, 'a, 'b> {
    locals: Locals<'p>,
    mutations: &'m mut Vec<EffectMutation>,
    access: &'m mut RecordedNodeAccess<'a, 'b>,
    schema: &'m EffectGraphSchema,
    meter: &'m mut Meter,
    usage: GraphReadUsage,
    /// The binding of the read whose failure ends the evaluation.
    failed_read: Option<&'p str>,
    /// The continuations' reads of that failure, on a copy of the session.
    peeked: Option<super::super::node_reads::PeekedNodeAccess<'a, 'b>>,
}

impl<'p> Run<'p, '_, '_, '_> {
    fn value(&mut self, program: &'p Program, expr: &'p Expr) -> Result<Shared<'p>, Error> {
        Evaluator {
            helpers: &program.helpers,
            meter: &mut *self.meter,
        }
        .expression(expr, &mut self.locals, 0)
    }

    /// A terminal reason's payload, charged as in the copying schedule
    /// (`reason_payload`).
    fn reason_payload(
        &mut self,
        program: &'p Program,
        payload: &'p Expr,
    ) -> Result<Shared<'p>, Error> {
        reason_payload(&program.helpers, self.meter, &mut self.locals, payload)
    }

    fn holds(&mut self, program: &'p Program, condition: &'p Predicate) -> Result<bool, Error> {
        Evaluator {
            helpers: &program.helpers,
            meter: &mut *self.meter,
        }
        .predicate(condition, &mut self.locals, 0)
    }

    /// Binds a value an effect step produced: validated and charged as the
    /// copying executor does, then shared.
    fn bind(&mut self, name: &'p str, ty: &'p RuntimeType, value: &Value) -> Result<(), Error> {
        validate(value, ty, self.meter, 0)?;
        let shared = from_canonical(value, ty, 0)?;
        self.locals.insert(name, shared);
        Ok(())
    }
}

pub(super) fn run_body(
    program: &Program,
    input: Value,
    access: &mut RecordedNodeAccess<'_, '_>,
    schema: &EffectGraphSchema,
    meter: &mut Meter,
    staged: &mut Vec<EffectMutation>,
) -> Result<Evaluation, EffectFrameError> {
    // The intent boundary converts and validates the input at full size, as
    // a pure shared-read program's does: two steps per cell and its bytes.
    let shared = Evaluator {
        helpers: &program.helpers,
        meter: &mut *meter,
    }
    .input(&input, &program.input)?;
    let mut run = Run {
        locals: Locals::from([("arg.0", shared)]),
        mutations: staged,
        access,
        schema,
        meter,
        usage: GraphReadUsage::default(),
        failed_read: None,
        peeked: None,
    };
    // The basis and the input constraints are admission checks, not events
    // of the authored body, so they are not tariff/3 charges.
    let before_admission = *run.meter;
    if let Some(basis) = &program.basis {
        let Shared::Bytes(basis) = run.value(program, basis)? else {
            return Err(Error::InvalidInput.into());
        };
        if basis.len() != 32 {
            return Err(Error::InvalidInput.into());
        }
    }
    for (name, condition) in &program.constraints {
        if !run.holds(program, condition)? {
            return Err(Error::InputConstraintFailed(name.clone()).into());
        }
    }
    run.meter.adopt_tariff(&before_admission);
    block(program, &program.instructions, &mut run, 0)?;
    let result = run.value(program, &program.result)?;
    // The output crosses the same boundary.
    Evaluator {
        helpers: &program.helpers,
        meter: &mut *run.meter,
    }
    .boundary(result.full_size()?)?;
    let output =
        encode(&to_canonical(&result, &program.output, 0)?).map_err(|_| Error::InvalidArtifact)?;
    if output.len() as u64 > program.limits.max_output_bytes {
        return Err(Error::OutputBudgetExceeded.into());
    }
    Ok(Evaluation {
        output,
        mutations: std::mem::take(run.mutations),
    })
}

/// Runs one block in order, as the copying executor does: a loop binds each
/// item of the list it evaluated on entry, a branch runs one arm, and the
/// locals a block introduces are forgotten when it ends.
fn block<'p>(
    program: &'p Program,
    instructions: &'p [Instruction],
    run: &mut Run<'p, '_, '_, '_>,
    depth: usize,
) -> Result<(), EffectFrameError> {
    for (index, instruction) in instructions.iter().enumerate() {
        let outcome = run_instruction(program, instruction, run, depth);
        if let Err(error @ EffectFrameError::AuthoredObstruction { .. }) = &outcome {
            let failed = match instruction {
                Instruction::Read { binding, .. }
                | Instruction::GraphRead { binding, .. }
                | Instruction::Attempt { binding, .. } => Some(binding.name.as_str()),
                // A read failed inside the branch or loop.
                Instruction::Branch { .. } | Instruction::For { .. } => run.failed_read,
                _ => None,
            };
            if let Some(failed) = failed {
                run.failed_read = Some(failed);
                if let Some(refusal) = charge_independent(
                    program,
                    failed,
                    instructions.get(index + 1..).unwrap_or_default(),
                    depth == 0,
                    run,
                ) {
                    return Err(refusal.into());
                }
            }
            return Err(error.clone());
        }
        outcome?;
    }
    Ok(())
}

/// After a read fails, charges the tariff/3 events of the rest of the block
/// that do not depend on it, as the copying executor does
/// (`tariff_continuation`); only the tariff charge of that walk is kept.
fn charge_independent<'p>(
    program: &'p Program,
    failed: &'p str,
    rest: &'p [Instruction],
    with_result: bool,
    run: &mut Run<'p, '_, '_, '_>,
) -> Option<Error> {
    let locals = run
        .locals
        .iter()
        .map(|(name, value)| (*name, value.to_value()))
        .collect();
    let mut peeks = super::ContinuationReads {
        reads: run.peeked.take().unwrap_or_else(|| run.access.peek()),
        program,
        schema: run.schema,
        usage: run.usage.clone(),
    };
    let mut continuation = super::tariff_continuation::Continuation::new(
        &program.helpers,
        locals,
        failed,
        run.meter.for_tariff_continuation(),
        &mut peeks,
    );
    let _finished = continuation.block(rest);
    if with_result {
        continuation.result(&program.result);
    }
    run.meter.adopt_tariff(continuation.meter());
    // The specified events past the frame's ceilings make it over budget.
    let exceeded = super::continuation_refusal(continuation.meter());
    // One scan allowance per evaluation: the next continuation of this
    // failure starts from what this one used.
    run.usage = peeks.usage;
    run.peeked = Some(peeks.reads);
    exceeded
}

/// As `charge_independent`, for the rounds of a loop that remain after a
/// read failed in its body.
fn charge_rounds<'p>(
    program: &'p Program,
    failed: &'p str,
    binder: &'p str,
    items: Vec<echo_edict_canonical::CanonicalValueV1>,
    body: &'p [Instruction],
    run: &mut Run<'p, '_, '_, '_>,
) -> Option<Error> {
    let locals = run
        .locals
        .iter()
        .map(|(name, value)| (*name, value.to_value()))
        .collect();
    let mut peeks = super::ContinuationReads {
        reads: run.peeked.take().unwrap_or_else(|| run.access.peek()),
        program,
        schema: run.schema,
        usage: run.usage.clone(),
    };
    let mut continuation = super::tariff_continuation::Continuation::new(
        &program.helpers,
        locals,
        failed,
        run.meter.for_tariff_continuation(),
        &mut peeks,
    );
    let _finished = continuation.rounds(binder, items, body);
    run.meter.adopt_tariff(continuation.meter());
    // The specified events past the frame's ceilings make it over budget.
    let exceeded = super::continuation_refusal(continuation.meter());
    // One scan allowance per evaluation: the next continuation of this
    // failure starts from what this one used.
    run.usage = peeks.usage;
    run.peeked = Some(peeks.reads);
    exceeded
}

fn run_instruction<'p>(
    program: &'p Program,
    instruction: &'p Instruction,
    run: &mut Run<'p, '_, '_, '_>,
    depth: usize,
) -> Result<(), EffectFrameError> {
    {
        if !matches!(instruction, Instruction::Mutation { .. }) {
            run.meter.step(depth)?;
        }
        match instruction {
            Instruction::For {
                binder,
                iterable,
                bound,
                body,
                ..
            } => {
                let Shared::List(items) = run.value(program, iterable)? else {
                    return Err(Error::InvalidArtifact.into());
                };
                if u64::try_from(items.len()).map_err(|_| Error::InvalidArtifact)? > *bound {
                    return Err(Error::InvalidArtifact.into());
                }
                for (index, item) in items.iter().enumerate() {
                    run.meter.step(depth + 1)?;
                    // tariff/3: one loop-round event per entered round.
                    run.meter.tariff_event(0);
                    run.locals.insert(binder, item.clone());
                    if let Err(error) = block(program, body, run, depth + 1) {
                        if let Some(failed) = run.failed_read {
                            let rest = items.iter().skip(index + 1).map(Shared::to_value);
                            if let Some(refusal) =
                                charge_rounds(program, failed, binder, rest.collect(), body, run)
                            {
                                return Err(refusal.into());
                            }
                        }
                        return Err(error);
                    }
                    forget(body, &mut run.locals);
                    run.locals.remove(binder.as_str());
                }
            }
            Instruction::Branch {
                condition,
                then_body,
                else_body,
            } => {
                let selected = run.holds(program, condition)?;
                // tariff/3: the branch-selection event touches its Bool.
                run.meter.tariff_event(1);
                let body = if selected { then_body } else { else_body };
                block(program, body, run, depth + 1)?;
                forget(body, &mut run.locals);
            }
            Instruction::Let(binding) => {
                let value = run.value(program, &binding.value)?;
                run.locals.insert(binding.name.as_str(), value);
            }
            Instruction::Mutation { kind, binding } => emit(program, *kind, binding, run)?,
            Instruction::Read {
                binding,
                failures,
                max_bytes,
            } => read(program, binding, failures, *max_bytes, run)?,
            Instruction::GraphRead {
                binding,
                failures,
                read,
            } => graph_read(program, binding, failures, read, run)?,
            Instruction::Attempt { binding, arms } => {
                let value = match run.value(program, &binding.value) {
                    Err(Error::UnmappedFailure(failure)) => {
                        // Only the selected arm's payload is evaluated.
                        let reason = arms.get(&failure).ok_or(Error::InvalidArtifact)?;
                        // The encoding copy is admitted before it is materialized.
                        let payload = run.reason_payload(program, &reason.payload)?;
                        payload.charge_canonical(run.meter, 0)?;
                        return Err(program.obstruct_charged(&reason.name, &payload.to_value())?);
                    }
                    value => value?,
                };
                run.locals.insert(binding.name.as_str(), value);
            }
            Instruction::Require { condition, reason } => {
                let held = run.holds(program, condition)?;
                // tariff/3: the guard event touches its Bool.
                run.meter.tariff_event(1);
                if !held {
                    // The encoding copy is admitted before it is materialized.
                    let payload = run.reason_payload(program, &reason.payload)?;
                    payload.charge_canonical(run.meter, 0)?;
                    return Err(program.obstruct_charged(&reason.name, &payload.to_value())?);
                }
            }
        }
    }
    Ok(())
}

fn emit<'p>(
    program: &'p Program,
    kind: MutationKind,
    binding: &'p super::Binding,
    run: &mut Run<'p, '_, '_, '_>,
) -> Result<(), EffectFrameError> {
    let input = run.value(program, &binding.value)?;
    // tariff/3: the payload's logical size by its static type (Table 1).
    let payload_size = run.meter.last_produced();
    if run.mutations.len() >= super::super::EFFECT_COUNT_CEILING_V1 {
        return Err(EffectFrameError::BudgetExceeded);
    }
    // The emission is admitted from the shared input, before its canonical
    // copy and the mutation exist; the charge is the copying executor's.
    let write_bytes = emission_write_bytes(kind, &input)?;
    run.access.reads.charge_emission(run.meter, write_bytes)?;
    run.mutations
        .try_reserve(1)
        .map_err(|_| Error::HostAllocationFailed)?;
    let mutation = kind.emit(input.to_value())?;
    if mutation.emission_write_bytes() != Some(write_bytes) {
        return Err(Error::InvalidArtifact.into());
    }
    run.mutations.push(mutation);
    // tariff/3: a graph write touches the payload it writes.
    run.meter.tariff_event(payload_size);
    let result = Value::Map(Vec::new());
    run.meter.charge(&result, 0)?;
    run.bind(binding.name.as_str(), &binding.ty, &result)?;
    Ok(())
}

/// The write allowance a mutation's emission needs, read from its shared
/// input without copying it: an atom's bytes plus 64, or 128 for an edge, as
/// `EffectMutation::emission_write_bytes` computes it from the mutation.
fn emission_write_bytes(kind: MutationKind, input: &Shared<'_>) -> Result<u64, Error> {
    if !kind.fields().contains(&"atomBytes") {
        return Ok(128);
    }
    let Shared::Record(fields) = input else {
        return Err(Error::InvalidArtifact);
    };
    let Some((_, Shared::Bytes(atom))) = fields.iter().find(|(key, _)| *key == "atomBytes") else {
        return Err(Error::InvalidArtifact);
    };
    let length = u64::try_from(atom.len()).map_err(|_| Error::InvalidArtifact)?;
    if length > super::super::EFFECT_READ_STORAGE_CEILING_V1 {
        return Err(Error::InvalidArtifact);
    }
    length.checked_add(64).ok_or(Error::InvalidArtifact)
}

fn read<'p>(
    program: &'p Program,
    binding: &'p super::Binding,
    failures: &'p BTreeMap<String, super::Arm>,
    max_bytes: u64,
    run: &mut Run<'p, '_, '_, '_>,
) -> Result<(), EffectFrameError> {
    let shared_address = run.value(program, &binding.value)?;
    let address = shared_address.to_value();
    let (node, expected) = address_value(&address)?;
    if !run.access.contains(node) {
        return Err(ReadError::OutsideAperture(node).into());
    }
    let value = match run.access.atom(node, expected, max_bytes, run.meter)? {
        Ok(value) => {
            let count = value.len() as u64;
            // tariff/3: a typed atom read touches the bytes it delivers.
            run.meter.tariff_event(count);
            run.meter.charge_steps(count)?;
            run.meter.allocate(
                VALUE_CELL_BYTES
                    .checked_add(count)
                    .ok_or(Error::AllocationBudgetExceeded)?,
            )?;
            run.meter.copy_precharged_read_bytes(value)?
        }
        Err(cause) => {
            // tariff/3: a read that delivers nothing costs `a`.
            run.meter.tariff_event(0);
            let tag = match cause {
                ReadObstruction::Missing => "echo.atom-missing/v1",
                ReadObstruction::AtomRequired => "echo.atom-required/v1",
                ReadObstruction::TypeMismatch => "echo.atom-type-mismatch/v1",
                ReadObstruction::AtomTooLarge => "echo.atom-byte-bound-exceeded/v1",
                ReadObstruction::Guard => return Err(Error::InvalidArtifact.into()),
            };
            return Err(arm_obstruction(
                program,
                failures.get(tag).ok_or(Error::InvalidArtifact)?,
                shared_address,
                run,
            )?);
        }
    };
    if !matches!(run.access.reads.readings.get(&SlotId::Node(node)), Some(SlotReading::Node(Some(record))) if run.schema.allows_atom(record.ty, expected))
    {
        return Err(EffectFrameError::GraphSchemaViolation);
    }
    run.bind(binding.name.as_str(), &binding.ty, &value)?;
    Ok(())
}

fn graph_read<'p>(
    program: &'p Program,
    binding: &'p super::Binding,
    failures: &'p BTreeMap<String, super::Arm>,
    read: &GraphRead,
    run: &mut Run<'p, '_, '_, '_>,
) -> Result<(), EffectFrameError> {
    let shared_input = run.value(program, &binding.value)?;
    // Every input field but a closure's guide is a fixed-size id, word or
    // list of at most 16 ids, copied here; the guide stays shared until the
    // read charges its copy.
    let (input, guide) = match (&shared_input, read) {
        (Shared::Record(fields), GraphRead::Closure(_)) => {
            let mut entries = Vec::new();
            let mut guide = None;
            for (key, value) in fields.iter() {
                if *key == "guide" {
                    guide = Some(value);
                    entries.push((Value::Text((*key).into()), Value::Null));
                } else {
                    entries.push((Value::Text((*key).into()), value.to_value()));
                }
            }
            (Value::Map(entries), guide)
        }
        _ => (shared_input.to_value(), None),
    };
    let graph = program.graph_reads.as_ref().ok_or(Error::InvalidArtifact)?;
    // As on the copying route, the frame's typed law and meter bound the
    // read; the bounded-read route's own ceilings impose nothing further.
    let limits = ReadLimits {
        evaluation: program.limits,
        max_reads: u64::MAX,
        max_read_bytes: u64::MAX,
    };
    // A closure's selector is a source helper the read runs itself on the
    // shared evaluator: its candidate is built from canonical copies, then
    // passed by reference.
    let mut session = GraphReadSession {
        graph,
        helpers: &program.helpers,
        view: &mut *run.access,
        meter: &mut *run.meter,
        usage: &mut run.usage,
        limits: &limits,
        shared: true,
    };
    let outcome = match read {
        GraphRead::Edges { max_edges } => edge_read(*max_edges, &input, &mut session)?,
        GraphRead::Closure(shape) => match guide {
            Some(guide) => closure_guided(shape, &input, Guide::Shared(guide), &mut session)?,
            None => closure_read(shape, &input, &mut session)?,
        },
    };
    let value = match outcome {
        Ok(value) => {
            // tariff/3: a scan touches the list it delivers, sized by the
            // binding's type (Table 1).
            run.meter.tariff_event(typed_size(&value, &binding.ty));
            value
        }
        Err(cause) => {
            // tariff/3: an attempt that delivers nothing costs `a`.
            run.meter.tariff_event(0);
            return Err(arm_obstruction(
                program,
                failures
                    .get(cause.runtime_tag())
                    .ok_or(Error::InvalidArtifact)?,
                shared_input,
                run,
            )?);
        }
    };
    run.bind(binding.name.as_str(), &binding.ty, &value)?;
    Ok(())
}

/// The obstruction a failed effect raises through `arm` on the shared-read
/// path: the empty record for a bare arm, or the record the arm builds with
/// its binder bound to the effect's `input`, its encoding copy admitted
/// before it is materialized, as an `attempt` arm's (flyingrobots/echo#1312).
fn arm_obstruction<'p>(
    program: &'p Program,
    arm: &'p super::Arm,
    input: Shared<'p>,
    run: &mut Run<'p, '_, '_, '_>,
) -> Result<EffectFrameError, EffectFrameError> {
    let Some(built) = &arm.payload else {
        return program.obstruct(&arm.name, Value::Map(Vec::new()), run.meter);
    };
    run.locals.insert(built.binder.as_str(), input);
    let payload = arm_payload(&program.helpers, run.meter, &mut run.locals, &built.record);
    run.locals.remove(built.binder.as_str());
    let payload = payload?;
    payload.charge_canonical(run.meter, 0)?;
    program.obstruct_charged(&arm.name, &payload.to_value())
}

/// An effect arm's payload on the shared-read path, charged under
/// `ambyte-tariff/3` as on the copying path (`arm_payload`): its fields, not
/// the record envelope.
fn arm_payload<'p>(
    helpers: &'p BTreeMap<String, Helper>,
    meter: &mut Meter,
    locals: &mut Locals<'p>,
    payload: &'p Expr,
) -> Result<Shared<'p>, Error> {
    let before = *meter;
    let value = Evaluator {
        helpers,
        meter: &mut *meter,
    }
    .expression(payload, locals, 0)?;
    let mut fields_only = before;
    if let Expr::Record(fields) = payload {
        let mut evaluator = Evaluator {
            helpers,
            meter: &mut fields_only,
        };
        for (_, field) in fields {
            evaluator.expression(field, locals, 1)?;
        }
    }
    meter.adopt_tariff(&fields_only);
    Ok(value)
}

/// A terminal reason's payload on the shared-read path, charged under
/// `ambyte-tariff/3` as on the copying path (#1311).
pub(super) fn reason_payload<'p>(
    helpers: &'p BTreeMap<String, Helper>,
    meter: &mut Meter,
    locals: &mut Locals<'p>,
    payload: &'p Expr,
) -> Result<Shared<'p>, Error> {
    let before = *meter;
    let value = Evaluator {
        helpers,
        meter: &mut *meter,
    }
    .expression(payload, locals, 0)?;
    // The envelope is no event, as on the copying path.
    if let Expr::Record(fields) = payload {
        let mut fields_only = before;
        let mut evaluator = Evaluator {
            helpers,
            meter: &mut fields_only,
        };
        for (_, field) in fields {
            evaluator.expression(field, locals, 1)?;
        }
        meter.adopt_tariff(&fields_only);
    }
    Ok(value)
}
