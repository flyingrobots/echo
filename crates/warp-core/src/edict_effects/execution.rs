// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Private ordered or structured authored execution over the existing
//! expression evaluator and recorded reads.
use super::mutations::{EffectMutation, MutationKind};
use super::{EffectFrameError, EffectGraphSchema, RecordedNodeAccess};
#[cfg(test)]
mod continuation_refusal_tests;
mod shared;
mod tariff_continuation;
#[cfg(test)]
mod tariff_continuation_tests;

use crate::edict_pure::{
    evaluate::{expression, predicate, validate, Meter, VALUE_CELL_BYTES},
    functions::CostSchedule,
    model::{Expr, Helper, Predicate, RuntimeType, CERTIFIED_WORK},
    syntax::Parser,
    tariff_size::typed_size,
    values::{array, bytes, exact_fields, field, map, number, text, text_field},
    EvaluationError as Error, EvaluationLimits,
};
use crate::edict_read::{
    closure_read, closure_shape, edge_read, edge_shape, selector_conforms, ClosureShape,
    GraphReadSession, GraphReadUsage, GraphReads, NodeAtomAccess, ReadError, ReadLimits,
    ReadObstruction,
};
use crate::{NodeId, NodeKey, SlotId, SlotReading, TypeId, WarpId};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::collections::BTreeMap;

struct Binding {
    name: String,
    ty: RuntimeType,
    value: Expr,
}
struct Reason {
    name: String,
    payload: Expr,
}
/// An effect failure arm: the obstruction it raises and, when the arm builds
/// one, its payload (Amblicit #448, flyingrobots/echo#1312).
pub(super) struct Arm {
    name: String,
    payload: Option<ArmPayload>,
}
/// An arm's payload record. Its fields read the arm binder, bound to the
/// failure's payload (the effect's input), and what precedes the effect.
pub(super) struct ArmPayload {
    binder: String,
    record: Expr,
}
enum Instruction {
    /// A bounded loop over a list the body sees one item at a time.
    For {
        binder: String,
        item: RuntimeType,
        iterable: Expr,
        bound: u64,
        body: Vec<Instruction>,
    },
    /// A statement branch that runs exactly one arm.
    Branch {
        condition: Predicate,
        then_body: Vec<Instruction>,
        else_body: Vec<Instruction>,
    },
    Let(Binding),
    Mutation {
        kind: MutationKind,
        binding: Binding,
    },
    Read {
        binding: Binding,
        failures: BTreeMap<String, Arm>,
        max_bytes: u64,
    },
    /// A typed outgoing-edge or guided closure read (echo#926) as an effect
    /// step: the bounded-read primitive over the recording frame.
    GraphRead {
        binding: Binding,
        failures: BTreeMap<String, Arm>,
        read: GraphRead,
    },
    Require {
        condition: Predicate,
        reason: Reason,
    },
    /// A call to a failing source helper. A failure it ends with ends the
    /// run with that failure's mapped terminal reason.
    Attempt {
        binding: Binding,
        arms: BTreeMap<String, Reason>,
    },
}
enum GraphRead {
    Edges { max_edges: u64 },
    Closure(ClosureShape),
}
pub(super) struct Evaluation {
    pub(super) output: Vec<u8>,
    pub(super) mutations: Vec<EffectMutation>,
}
/// The executable program, prepared once at installation (C020 T6), and the
/// limits of one evaluation. Evaluation types nothing: it shares the
/// prepared body and meets its limits with the frame's.
#[derive(Clone)]
pub(super) struct Program {
    prepared: std::sync::Arc<Prepared>,
    limits: EvaluationLimits,
}
impl std::ops::Deref for Program {
    type Target = Prepared;
    fn deref(&self) -> &Prepared {
        &self.prepared
    }
}
impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").finish_non_exhaustive()
    }
}
pub(super) struct Prepared {
    input: RuntimeType,
    output: RuntimeType,
    basis: Option<Expr>,
    constraints: Vec<(String, Predicate)>,
    instructions: Vec<Instruction>,
    helpers: BTreeMap<String, Helper>,
    result: Expr,
    graph_reads: Option<GraphReads>,
    /// The Core cost schedule the module requires.
    schedule: CostSchedule,
}
impl Program {
    // The existing ordered relation and lowering/ABI validator establish authority.
    // This decodes that already checked body into the shared evaluator's types.
    pub(super) fn prepare(
        module: &Value,
        intent: &Value,
        target: &Value,
        mut limits: EvaluationLimits,
        graph_reads: Option<&GraphReads>,
        checked: crate::edict_pure::instruction_relation::Checked,
    ) -> Result<Self, Error> {
        // Prepared from the checked certificate: the helpers it judged and
        // the declared types it certified, so nothing is judged or expanded
        // again (C020 T6, #1241). The body was judged under `CERTIFIED_WORK`
        // when the certificate was checked, so it is parsed again under the
        // same budget, never a smaller one (#1243).
        let mut parser = Parser {
            types: field(module, "types")?,
            coordinate: text_field(module, "coordinate")?,
            remaining: CERTIFIED_WORK,
            certified: Some(std::sync::Arc::clone(&checked.types)),
        };
        let (helpers, schedule) = (checked.helpers, checked.schedule);
        let budget = field(intent, "coreEvaluationBudget")?;
        limits.max_steps = limits.max_steps.min(number(field(budget, "maxSteps")?)?);
        limits.max_allocated_bytes = limits
            .max_allocated_bytes
            .min(number(field(budget, "maxAllocatedBytes")?)?);
        limits.max_output_bytes = limits
            .max_output_bytes
            .min(number(field(budget, "maxOutputBytes")?)?);
        let mut constraints = Vec::new();
        for constraint in array(field(intent, "inputConstraints")?)? {
            constraints.push((
                text_field(constraint, "coordinate")?.to_owned(),
                parser.predicate(field(constraint, "predicate")?, 0)?,
            ));
        }
        // The relations already paired each Core instruction with its Target
        // instruction; the effect steps are looked up by the node's address.
        let steps = crate::edict_pure::control_order::instructions(intent, target)?
            .into_iter()
            .map(|(node, step)| (std::ptr::from_ref(node), step))
            .collect::<BTreeMap<_, _>>();
        let body = field(intent, "body")?;
        let instructions = decode_block(body, &steps, &mut parser, 0)?;
        declared_graph_reads(&instructions, &helpers, graph_reads)?;
        let prepared = Prepared {
            input: parser.ty(text_field(intent, "input")?, 0)?,
            output: parser.ty(text_field(intent, "output")?, 0)?,
            basis: field(intent, "basis")
                .ok()
                .map(|v| parser.expr(v, 0))
                .transpose()?,
            constraints,
            instructions,
            helpers,
            result: parser.expr(field(body, "result")?, 0)?,
            graph_reads: graph_reads.cloned(),
            schedule,
        };
        let program = Self {
            prepared: std::sync::Arc::new(prepared),
            limits,
        };
        if schedule == CostSchedule::SharedReads {
            shared::admit(&program)?;
        }
        Ok(program)
    }
    /// The same prepared program under the tighter of its limits and
    /// `frame`'s. Shares the prepared body; parses and types nothing.
    pub(super) fn within(&self, frame: EvaluationLimits) -> Self {
        let mut limits = self.limits;
        limits.max_package_bytes = limits.max_package_bytes.min(frame.max_package_bytes);
        limits.max_input_bytes = limits.max_input_bytes.min(frame.max_input_bytes);
        limits.max_steps = limits.max_steps.min(frame.max_steps);
        limits.max_allocated_bytes = limits.max_allocated_bytes.min(frame.max_allocated_bytes);
        limits.max_output_bytes = limits.max_output_bytes.min(frame.max_output_bytes);
        Self {
            prepared: std::sync::Arc::clone(&self.prepared),
            limits,
        }
    }
    /// Runs the program. Every intent it emits is staged in `staged`, in
    /// emission order; on success they move into the returned evaluation,
    /// and on failure `staged` keeps the intents emitted before it, as
    /// unpublished evidence (Table 11, flyingrobots/echo#1290).
    pub(super) fn run(
        &self,
        input: Value,
        access: &mut RecordedNodeAccess<'_, '_>,
        schema: &EffectGraphSchema,
        meter: &mut Meter,
        staged: &mut Vec<EffectMutation>,
    ) -> Result<Evaluation, EffectFrameError> {
        staged.clear();
        meter.with_component(self.limits, |meter| match self.schedule {
            CostSchedule::Copying => self.run_body(input, access, schema, meter, staged),
            CostSchedule::SharedReads => {
                shared::run_body(self, input, access, schema, meter, staged)
            }
        })
    }
    fn run_body(
        &self,
        input: Value,
        access: &mut RecordedNodeAccess<'_, '_>,
        schema: &EffectGraphSchema,
        meter: &mut Meter,
        staged: &mut Vec<EffectMutation>,
    ) -> Result<Evaluation, EffectFrameError> {
        validate(&input, &self.input, meter, 0).map_err(|e| {
            if e == Error::InvalidArtifact {
                Error::InvalidInput
            } else {
                e
            }
        })?;
        meter.charge(&input, 0)?;
        let locals = BTreeMap::from([("arg.0", input)]);
        let helpers = &self.helpers;
        // The basis and the input constraints are admission checks, not
        // events of the authored body, so they are not tariff/3 charges.
        let before_admission = *meter;
        if let Some(basis) = &self.basis {
            let basis = expression(basis, &locals, helpers, meter, 0)?;
            if bytes(&basis)?.len() != 32 {
                return Err(Error::InvalidInput.into());
            }
        }
        for (name, condition) in &self.constraints {
            if !predicate(condition, &locals, helpers, meter, 0)? {
                return Err(Error::InputConstraintFailed(name.clone()).into());
            }
        }
        meter.adopt_tariff(&before_admission);
        let mut run = Run {
            locals,
            mutations: staged,
            access,
            schema,
            meter,
            usage: GraphReadUsage::default(),
            failed_read: None,
            peeked: None,
        };
        self.run_block(&self.instructions, &mut run, 0)?;
        let value = expression(&self.result, &run.locals, helpers, run.meter, 0)?;
        validate(&value, &self.output, run.meter, 0)?;
        Ok(Evaluation {
            output: self.output_bytes(&value, run.meter)?,
            mutations: std::mem::take(run.mutations),
        })
    }
    /// Runs one block in order. A loop runs its body once per item of the
    /// list it evaluated on entry, binding each item fresh; a branch runs only
    /// the arm its predicate selects. Locals a block introduces are forgotten
    /// when it ends, and every emission joins the one atomic buffer.
    fn run_block<'p>(
        &'p self,
        instructions: &'p [Instruction],
        run: &mut Run<'p, '_, '_, '_>,
        depth: usize,
    ) -> Result<(), EffectFrameError> {
        for (index, instruction) in instructions.iter().enumerate() {
            let outcome = self.run_instruction(instruction, run, depth);
            if let Err(error @ EffectFrameError::AuthoredObstruction { .. }) = &outcome {
                let failed = match instruction {
                    Instruction::Read { binding, .. }
                    | Instruction::GraphRead { binding, .. }
                    | Instruction::Attempt { binding, .. } => Some(binding.name.as_str()),
                    // A read failed inside the branch or loop: the rest of
                    // this block still runs in the specified semantics.
                    Instruction::Branch { .. } | Instruction::For { .. } => run.failed_read,
                    _ => None,
                };
                if let Some(failed) = failed {
                    run.failed_read = Some(failed);
                    if let Some(refusal) = self.charge_independent(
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
    /// After a read fails, charges the tariff/3 events of the rest of the
    /// block that do not depend on it, as the specified semantics run them
    /// (`tariff_continuation`). Steps and allocations of that walk are
    /// discarded; only the tariff charge is kept.
    fn charge_independent<'p>(
        &'p self,
        failed: &'p str,
        rest: &'p [Instruction],
        with_result: bool,
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Option<Error> {
        let mut peeks = ContinuationReads {
            reads: run.peeked.take().unwrap_or_else(|| run.access.peek()),
            program: self,
            schema: run.schema,
            usage: run.usage.clone(),
        };
        let mut continuation = tariff_continuation::Continuation::new(
            &self.helpers,
            run.locals.clone(),
            failed,
            run.meter.for_tariff_continuation(),
            &mut peeks,
        );
        // A graph read that would end the frame stops the walk; the
        // result's independent events are still charged.
        let _finished = continuation.block(rest);
        if with_result {
            continuation.result(&self.result);
        }
        run.meter.adopt_tariff(continuation.meter());
        // The specified events past the frame's ceilings make it over budget.
        let exceeded = continuation_refusal(continuation.meter());
        // One scan allowance per evaluation: the next continuation of this
        // failure starts from what this one used.
        run.usage = peeks.usage;
        run.peeked = Some(peeks.reads);
        exceeded
    }
    /// As `charge_independent`, for the rounds of a loop that remain after a
    /// read failed in its body.
    fn charge_rounds<'p>(
        &'p self,
        failed: &'p str,
        binder: &'p str,
        items: Vec<Value>,
        body: &'p [Instruction],
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Option<Error> {
        let mut peeks = ContinuationReads {
            reads: run.peeked.take().unwrap_or_else(|| run.access.peek()),
            program: self,
            schema: run.schema,
            usage: run.usage.clone(),
        };
        let mut continuation = tariff_continuation::Continuation::new(
            &self.helpers,
            run.locals.clone(),
            failed,
            run.meter.for_tariff_continuation(),
            &mut peeks,
        );
        let _finished = continuation.rounds(binder, items, body);
        run.meter.adopt_tariff(continuation.meter());
        // The specified events past the frame's ceilings make it over budget.
        let exceeded = continuation_refusal(continuation.meter());
        // One scan allowance per evaluation: the next continuation of this
        // failure starts from what this one used.
        run.usage = peeks.usage;
        run.peeked = Some(peeks.reads);
        exceeded
    }
    fn run_instruction<'p>(
        &'p self,
        instruction: &'p Instruction,
        run: &mut Run<'p, '_, '_, '_>,
        depth: usize,
    ) -> Result<(), EffectFrameError> {
        {
            // Mutation's fixed step is admitted atomically with its write
            // bytes and row reservation after evaluating its argument.
            if !matches!(instruction, Instruction::Mutation { .. }) {
                run.meter.step(depth)?;
            }
            match instruction {
                Instruction::For {
                    binder,
                    item,
                    iterable,
                    bound,
                    body,
                } => self.run_loop(binder, item, iterable, *bound, body, run, depth)?,
                Instruction::Branch {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let selected = predicate(condition, &run.locals, &self.helpers, run.meter, 0)?;
                    // tariff/3: the branch-selection event touches its Bool.
                    run.meter.tariff_event(1);
                    let body = if selected { then_body } else { else_body };
                    self.run_block(body, run, depth + 1)?;
                    forget(body, &mut run.locals);
                }
                Instruction::Mutation { kind, binding } => self.emit(*kind, binding, run)?,
                Instruction::Let(binding) => {
                    let value =
                        expression(&binding.value, &run.locals, &self.helpers, run.meter, 0)?;
                    validate(&value, &binding.ty, run.meter, 0)?;
                    run.locals.insert(binding.name.as_str(), value);
                }
                Instruction::Read {
                    binding,
                    failures,
                    max_bytes,
                } => self.read(binding, failures, *max_bytes, run)?,
                Instruction::GraphRead {
                    binding,
                    failures,
                    read,
                } => self.graph_read(binding, failures, read, run)?,
                Instruction::Attempt { binding, arms } => {
                    let value = match expression(
                        &binding.value,
                        &run.locals,
                        &self.helpers,
                        run.meter,
                        0,
                    ) {
                        Err(Error::UnmappedFailure(failure)) => {
                            // Only the selected arm's payload is evaluated.
                            let reason = arms.get(&failure).ok_or(Error::InvalidArtifact)?;
                            let payload = reason_payload(
                                &reason.payload,
                                &run.locals,
                                &self.helpers,
                                run.meter,
                            )?;
                            return Err(self.obstruct(&reason.name, payload, run.meter)?);
                        }
                        value => value?,
                    };
                    validate(&value, &binding.ty, run.meter, 0)?;
                    run.locals.insert(binding.name.as_str(), value);
                }
                Instruction::Require { condition, reason } => {
                    let held = predicate(condition, &run.locals, &self.helpers, run.meter, 0)?;
                    // tariff/3: the guard event touches its Bool.
                    run.meter.tariff_event(1);
                    if !held {
                        let payload =
                            reason_payload(&reason.payload, &run.locals, &self.helpers, run.meter)?;
                        return Err(self.obstruct(&reason.name, payload, run.meter)?);
                    }
                }
            }
        }
        Ok(())
    }
    /// The iterable is evaluated once, in the enclosing scope, and the
    /// evaluator has charged its storage. Each item is validated against the
    /// binder's type and bound fresh for one run of the body.
    #[allow(
        clippy::too_many_arguments,
        reason = "The loop's own fields, with the shared run state."
    )]
    fn run_loop<'p>(
        &'p self,
        binder: &'p str,
        item: &RuntimeType,
        iterable: &Expr,
        bound: u64,
        body: &'p [Instruction],
        run: &mut Run<'p, '_, '_, '_>,
        depth: usize,
    ) -> Result<(), EffectFrameError> {
        let Value::Array(values) = expression(iterable, &run.locals, &self.helpers, run.meter, 0)?
        else {
            return Err(Error::InvalidArtifact.into());
        };
        if u64::try_from(values.len()).map_err(|_| Error::InvalidArtifact)? > bound {
            return Err(Error::InvalidArtifact.into());
        }
        let mut values = values.into_iter();
        while let Some(value) = values.next() {
            run.meter.step(depth + 1)?;
            // tariff/3: one loop-round event per entered round.
            run.meter.tariff_event(0);
            validate(&value, item, run.meter, 0)?;
            run.locals.insert(binder, value);
            if let Err(error) = self.run_block(body, run, depth + 1) {
                if let Some(failed) = run.failed_read {
                    // The remaining rounds still run in the specified
                    // semantics.
                    if let Some(refusal) =
                        self.charge_rounds(failed, binder, values.collect(), body, run)
                    {
                        return Err(refusal.into());
                    }
                }
                return Err(error);
            }
            forget(body, &mut run.locals);
            run.locals.remove(binder);
        }
        Ok(())
    }
    fn emit<'p>(
        &'p self,
        kind: MutationKind,
        binding: &'p Binding,
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Result<(), EffectFrameError> {
        let value = expression(&binding.value, &run.locals, &self.helpers, run.meter, 0)?;
        // tariff/3: the payload's logical size by its static type (Table 1).
        let payload_size = run.meter.last_produced();
        if run.mutations.len() >= super::EFFECT_COUNT_CEILING_V1 {
            return Err(EffectFrameError::BudgetExceeded);
        }
        let mutation = kind.emit(value)?;
        let write_bytes = mutation
            .emission_write_bytes()
            .ok_or(EffectFrameError::BudgetExceeded)?;
        run.access.reads.charge_emission(run.meter, write_bytes)?;
        run.mutations
            .try_reserve(1)
            .map_err(|_| Error::HostAllocationFailed)?;
        run.mutations.push(mutation);
        // tariff/3: a graph write touches the payload it writes.
        run.meter.tariff_event(payload_size);
        let result = Value::Map(Vec::new());
        run.meter.charge(&result, 0)?;
        validate(&result, &binding.ty, run.meter, 0)?;
        run.locals.insert(binding.name.as_str(), result);
        Ok(())
    }
    fn read<'p>(
        &'p self,
        binding: &'p Binding,
        failures: &'p BTreeMap<String, Arm>,
        max_bytes: u64,
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Result<(), EffectFrameError> {
        let address = expression(&binding.value, &run.locals, &self.helpers, run.meter, 0)?;
        let (node, expected) = address_value(&address)?;
        let address = &address;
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
                run.meter.tariff_event(0);
                let tag = match cause {
                    ReadObstruction::Missing => "echo.atom-missing/v1",
                    ReadObstruction::AtomRequired => "echo.atom-required/v1",
                    ReadObstruction::TypeMismatch => "echo.atom-type-mismatch/v1",
                    ReadObstruction::AtomTooLarge => "echo.atom-byte-bound-exceeded/v1",
                    ReadObstruction::Guard => return Err(Error::InvalidArtifact.into()),
                };
                return Err(self.arm_obstruction(
                    failures.get(tag).ok_or(Error::InvalidArtifact)?,
                    address,
                    run,
                )?);
            }
        };
        if !matches!(run.access.reads.readings.get(&SlotId::Node(node)), Some(SlotReading::Node(Some(record))) if run.schema.allows_atom(record.ty, expected))
        {
            return Err(EffectFrameError::GraphSchemaViolation);
        }
        validate(&value, &binding.ty, run.meter, 0)?;
        run.locals.insert(binding.name.as_str(), value);
        Ok(())
    }
    fn graph_read<'p>(
        &'p self,
        binding: &'p Binding,
        failures: &'p BTreeMap<String, Arm>,
        read: &GraphRead,
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Result<(), EffectFrameError> {
        let input = expression(&binding.value, &run.locals, &self.helpers, run.meter, 0)?;
        let graph = self.graph_reads.as_ref().ok_or(Error::InvalidArtifact)?;
        // Attempts and delivered bytes are bounded by the frame's typed law
        // and meter, so the bounded-read route's own read-count and
        // read-byte ceilings impose nothing further here.
        let limits = ReadLimits {
            evaluation: self.limits,
            max_reads: u64::MAX,
            max_read_bytes: u64::MAX,
        };
        let mut session = GraphReadSession {
            graph,
            helpers: &self.helpers,
            view: &mut *run.access,
            meter: &mut *run.meter,
            usage: &mut run.usage,
            limits: &limits,
            shared: false,
        };
        let outcome = match read {
            GraphRead::Edges { max_edges } => edge_read(*max_edges, &input, &mut session)?,
            GraphRead::Closure(shape) => closure_read(shape, &input, &mut session)?,
        };
        let value = match outcome {
            Ok(value) => {
                // tariff/3: a scan touches the list it delivers, sized by
                // the binding's type (Table 1).
                run.meter.tariff_event(typed_size(&value, &binding.ty));
                value
            }
            Err(cause) => {
                // tariff/3: an attempt that delivers nothing costs `a`.
                run.meter.tariff_event(0);
                return Err(self.arm_obstruction(
                    failures
                        .get(cause.runtime_tag())
                        .ok_or(Error::InvalidArtifact)?,
                    &input,
                    run,
                )?);
            }
        };
        validate(&value, &binding.ty, run.meter, 0)?;
        run.locals.insert(binding.name.as_str(), value);
        Ok(())
    }
    /// The obstruction a failed effect raises through `arm`: the empty record
    /// for a bare arm, or the record the arm builds with its binder bound to
    /// the effect's `input` (flyingrobots/echo#1312).
    fn arm_obstruction<'p>(
        &'p self,
        arm: &'p Arm,
        input: &Value,
        run: &mut Run<'p, '_, '_, '_>,
    ) -> Result<EffectFrameError, EffectFrameError> {
        let Some(built) = &arm.payload else {
            return self.obstruct(&arm.name, Value::Map(Vec::new()), run.meter);
        };
        run.locals.insert(built.binder.as_str(), input.clone());
        let payload = arm_payload(&built.record, &run.locals, &self.helpers, run.meter);
        run.locals.remove(built.binder.as_str());
        self.obstruct(&arm.name, payload?, run.meter)
    }
    fn output_bytes(&self, value: &Value, meter: &mut Meter) -> Result<Vec<u8>, EffectFrameError> {
        meter.charge(value, 0)?;
        self.encoded_output(value)
    }
    fn encoded_output(&self, value: &Value) -> Result<Vec<u8>, EffectFrameError> {
        let output = encode(value).map_err(|_| Error::InvalidArtifact)?;
        if output.len() as u64 > self.limits.max_output_bytes {
            return Err(Error::OutputBudgetExceeded.into());
        }
        Ok(output)
    }
    fn obstruct(
        &self,
        name: &str,
        payload: Value,
        meter: &mut Meter,
    ) -> Result<EffectFrameError, EffectFrameError> {
        Ok(EffectFrameError::AuthoredObstruction {
            reason_kind: name.to_owned(),
            payload: self.output_bytes(&payload, meter)?,
        })
    }
    /// As `obstruct`, for a payload whose encoding copy is already charged.
    fn obstruct_charged(
        &self,
        name: &str,
        payload: &Value,
    ) -> Result<EffectFrameError, EffectFrameError> {
        Ok(EffectFrameError::AuthoredObstruction {
            reason_kind: name.to_owned(),
            payload: self.encoded_output(payload)?,
        })
    }
}
/// A graph read is a declared capability, as on the bounded-read route: the
/// declaration is present exactly when a step reads the graph, and every
/// closure is guided by the declared source helper over its own node and
/// guide types.
fn declared_graph_reads(
    instructions: &[Instruction],
    helpers: &BTreeMap<String, Helper>,
    graph: Option<&GraphReads>,
) -> Result<(), Error> {
    if graph.is_some() != (graph_read_count(instructions, helpers, graph)? > 0) {
        return Err(Error::UnsupportedProgram);
    }
    Ok(())
}
/// Counts the graph reads in `instructions` and the blocks nested in them,
/// checking each closure's selector against the declaration on the way.
fn graph_read_count(
    instructions: &[Instruction],
    helpers: &BTreeMap<String, Helper>,
    graph: Option<&GraphReads>,
) -> Result<usize, Error> {
    let mut reads = 0_usize;
    for instruction in instructions {
        match instruction {
            Instruction::GraphRead { read, .. } => {
                reads = reads.saturating_add(1);
                if let GraphRead::Closure(shape) = read {
                    let selector = graph
                        .and_then(|graph| graph.selector.as_deref())
                        .and_then(|name| helpers.get(name))
                        .ok_or(Error::UnsupportedProgram)?;
                    selector_conforms(selector, shape)?;
                }
            }
            Instruction::For { body, .. } => {
                reads = reads.saturating_add(graph_read_count(body, helpers, graph)?);
            }
            Instruction::Branch {
                then_body,
                else_body,
                ..
            } => {
                reads = reads.saturating_add(graph_read_count(then_body, helpers, graph)?);
                reads = reads.saturating_add(graph_read_count(else_body, helpers, graph)?);
            }
            Instruction::Let(_)
            | Instruction::Mutation { .. }
            | Instruction::Read { .. }
            | Instruction::Require { .. }
            | Instruction::Attempt { .. } => {}
        }
    }
    Ok(reads)
}
/// The state one evaluation threads through its blocks.
struct Run<'p, 'm, 'a, 'b> {
    locals: BTreeMap<&'p str, Value>,
    mutations: &'m mut Vec<EffectMutation>,
    access: &'m mut RecordedNodeAccess<'a, 'b>,
    schema: &'m EffectGraphSchema,
    meter: &'m mut Meter,
    /// Graph reads share one scan allowance per evaluation.
    usage: GraphReadUsage,
    /// The binding of the read whose failure ends the evaluation, once one
    /// has failed; enclosing blocks charge their independent rest.
    failed_read: Option<&'p str>,
    /// The continuations' reads of that failure, on a copy of the session.
    peeked: Option<super::node_reads::PeekedNodeAccess<'a, 'b>>,
}
/// Removes the locals `instructions` bound, so none outlives its block.
/// Nested blocks have already forgotten their own.
fn forget<T>(instructions: &[Instruction], locals: &mut BTreeMap<&str, T>) {
    for instruction in instructions {
        match instruction {
            Instruction::Let(binding)
            | Instruction::Read { binding, .. }
            | Instruction::GraphRead { binding, .. }
            | Instruction::Mutation { binding, .. }
            | Instruction::Attempt { binding, .. } => {
                locals.remove(binding.name.as_str());
            }
            Instruction::For { .. } | Instruction::Branch { .. } | Instruction::Require { .. } => {}
        }
    }
}
/// An effect failure arm. Its keys are exactly `binder` and `value`, and
/// `payload` when it builds one, a nonempty record of field expressions: a
/// key the runtime does not execute is refused, never ignored
/// (flyingrobots/echo#1312).
fn effect_arm(arm: &Value, parser: &mut Parser<'_>) -> Result<Arm, Error> {
    let entries = map(arm)?;
    let payload = entries
        .iter()
        .find_map(|(key, value)| (key == &Value::Text("payload".into())).then_some(value));
    exact_fields(
        arm,
        if payload.is_some() {
            &["binder", "value", "payload"]
        } else {
            &["binder", "value"]
        },
    )?;
    let name = text_field(field(arm, "value")?, "callee")?.to_owned();
    let payload = match payload {
        None => None,
        Some(fields) => {
            let fields = map(fields)?;
            if fields.is_empty() {
                return Err(Error::InvalidArtifact);
            }
            let mut record = Vec::new();
            for (key, value) in fields {
                record.push((text(key)?.to_owned(), parser.expr(value, 0)?));
            }
            Some(ArmPayload {
                binder: text_field(field(arm, "binder")?, "id")?.to_owned(),
                record: Expr::Record(record),
            })
        }
    };
    Ok(Arm { name, payload })
}
/// A terminal obstruction reason; its payload fields evaluate as one record.
fn reason(reason: &Value, parser: &mut Parser<'_>) -> Result<Reason, Error> {
    let mut payload = Vec::new();
    for (key, value) in map(field(reason, "payload")?)? {
        payload.push((text(key)?.to_owned(), parser.expr(value, 0)?));
    }
    Ok(Reason {
        name: text_field(reason, "reasonKind")?.to_owned(),
        payload: Expr::Record(payload),
    })
}
/// Decodes one checked Core block. `steps` holds each effect node's Target
/// step by the node's address.
fn decode_block(
    body: &Value,
    steps: &BTreeMap<*const Value, &Value>,
    parser: &mut Parser<'_>,
    depth: usize,
) -> Result<Vec<Instruction>, Error> {
    let mut instructions = Vec::new();
    for node in array(field(body, "nodes")?)? {
        parser.enter(depth)?;
        let instruction = match text_field(node, "kind")? {
            "let" => Instruction::Let(binding(node, "value", parser)?),
            "effect" => {
                let step = steps
                    .get(&std::ptr::from_ref(node))
                    .ok_or(Error::InvalidArtifact)?;
                effect(node, step, parser)?
            }
            "require" => Instruction::Require {
                condition: parser.predicate(field(node, "predicate")?, 0)?,
                reason: reason(field(field(node, "onFailure")?, "reason")?, parser)?,
            },
            "attempt" => {
                let mut arms = BTreeMap::new();
                for (failure, arm) in map(field(node, "failureMap")?)? {
                    arms.insert(text(failure)?.to_owned(), reason(arm, parser)?);
                }
                Instruction::Attempt {
                    binding: binding(node, "value", parser)?,
                    arms,
                }
            }
            "for" => {
                let binder = field(node, "binder")?;
                let bound = field(node, "bound")?;
                if text_field(bound, "kind")? != "literal" {
                    return Err(Error::UnsupportedProgram);
                }
                Instruction::For {
                    binder: text_field(binder, "id")?.to_owned(),
                    item: parser.ty(text_field(binder, "type")?, 0)?,
                    iterable: parser.expr(field(node, "iter")?, 0)?,
                    bound: number(field(bound, "value")?)?,
                    body: decode_block(field(node, "body")?, steps, parser, depth + 1)?,
                }
            }
            "branch" => Instruction::Branch {
                condition: parser.predicate(field(node, "predicate")?, 0)?,
                then_body: decode_block(field(node, "then")?, steps, parser, depth + 1)?,
                else_body: decode_block(field(node, "else")?, steps, parser, depth + 1)?,
            },
            _ => return Err(Error::UnsupportedProgram),
        };
        instructions.push(instruction);
    }
    Ok(instructions)
}
/// An effect node is a mutation, an atom read or a graph read, by its
/// step's intrinsic.
fn effect(node: &Value, step: &Value, parser: &mut Parser<'_>) -> Result<Instruction, Error> {
    let binding = binding(node, "input", parser)?;
    let intrinsic = text_field(step, "targetIntrinsic")?;
    if let Some(kind) = MutationKind::from_intrinsic(intrinsic) {
        return Ok(Instruction::Mutation { kind, binding });
    }
    // Arms are keyed by catalog name; the read raises runtime tags.
    let mut arms = BTreeMap::new();
    for (name, arm) in map(field(step, "obstructionArms")?)? {
        arms.insert(text(name)?.to_owned(), effect_arm(arm, parser)?);
    }
    let failures = super::failure_names::runtime_arms(intrinsic, arms)?;
    Ok(match super::intrinsic_names::operation(intrinsic) {
        Some("outgoing-edge-read") => Instruction::GraphRead {
            read: GraphRead::Edges {
                max_edges: edge_shape(&binding.ty)?,
            },
            binding,
            failures,
        },
        Some("closure-read") => Instruction::GraphRead {
            read: GraphRead::Closure(closure_shape(&binding.ty)?),
            binding,
            failures,
        },
        _ => {
            let RuntimeType::Bytes { max, .. } = binding.ty else {
                return Err(Error::UnsupportedProgram);
            };
            Instruction::Read {
                binding,
                failures,
                max_bytes: max,
            }
        }
    })
}
fn binding(node: &Value, key: &str, parser: &mut Parser<'_>) -> Result<Binding, Error> {
    let local = field(node, "binding")?;
    Ok(Binding {
        name: text_field(local, "id")?.to_owned(),
        ty: parser.ty(text_field(local, "type")?, 0)?,
        value: parser.expr(field(node, key)?, 0)?,
    })
}
/// The reads of the charge-only continuation (echo#1263): none records a
/// node access, a footprint entry or a reading.
/// A graph read starts from the evaluation's scan usage so far, on a copy.
pub(super) struct ContinuationReads<'x, 'r, 'f> {
    /// The recording reads over a copy of the session, carried from one
    /// continuation of a failure to the next, so their authorizations and
    /// budget accumulate as the specified run's do (R3-F2 of #1268).
    pub(super) reads: super::node_reads::PeekedNodeAccess<'r, 'f>,
    pub(super) program: &'x Program,
    pub(super) schema: &'x EffectGraphSchema,
    pub(super) usage: GraphReadUsage,
}

impl tariff_continuation::AtomPeek for ContinuationReads<'_, '_, '_> {
    fn peek_atom(
        &mut self,
        address: &Value,
        max_bytes: u64,
        meter: &mut Meter,
    ) -> tariff_continuation::GraphPeek {
        use tariff_continuation::GraphPeek;
        // As on the recording path (`read`): a malformed address, a node
        // outside the aperture, a refusal of the footprint law or the
        // session's budget and a schema violation end the frame.
        let Ok((node, expected)) = address_value(address) else {
            return GraphPeek::Unknown;
        };
        if !self.reads.contains(node) {
            return GraphPeek::Unknown;
        }
        let bytes = match self.reads.atom(node, expected, max_bytes, meter) {
            Ok(Ok(bytes)) => bytes.to_vec(),
            Ok(Err(_)) => return GraphPeek::Failed,
            Err(_) => return GraphPeek::Unknown,
        };
        if matches!(self.reads.reads.readings.get(&SlotId::Node(node)), Some(SlotReading::Node(Some(record))) if self.schema.allows_atom(record.ty, expected))
        {
            GraphPeek::Delivered(Value::Bytes(bytes))
        } else {
            GraphPeek::Unknown
        }
    }
    fn peek_graph(
        &mut self,
        read: &GraphRead,
        input: &Value,
        meter: &mut Meter,
    ) -> tariff_continuation::GraphPeek {
        use tariff_continuation::GraphPeek;
        let Some(graph) = self.program.graph_reads.as_ref() else {
            return GraphPeek::Unknown;
        };
        // As on the recording path (`graph_read`).
        let limits = ReadLimits {
            evaluation: self.program.limits,
            max_reads: u64::MAX,
            max_read_bytes: u64::MAX,
        };
        let mut session = GraphReadSession {
            graph,
            helpers: &self.program.helpers,
            view: &mut self.reads,
            meter,
            usage: &mut self.usage,
            limits: &limits,
            shared: false,
        };
        let outcome = match read {
            GraphRead::Edges { max_edges } => edge_read(*max_edges, input, &mut session),
            GraphRead::Closure(shape) => closure_read(shape, input, &mut session),
        };
        match outcome {
            Ok(Ok(value)) => GraphPeek::Delivered(value),
            Ok(Err(_)) => GraphPeek::Failed,
            Err(_) => GraphPeek::Unknown,
        }
    }
}

/// An effect arm's payload: evaluated and metered, and under
/// `ambyte-tariff/3` its fields are charged while the record envelope is no
/// event (the tariff/3 decision, "Effect arm payloads"; flyingrobots/echo#1312).
fn arm_payload(
    payload: &Expr,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
) -> Result<Value, Error> {
    let before = *meter;
    let value = expression(payload, locals, helpers, meter, 0)?;
    // The fields' events alone, priced on a copy whose steps and
    // allocations are discarded.
    let mut fields_only = before;
    if let Expr::Record(fields) = payload {
        for (_, field) in fields {
            expression(field, locals, helpers, &mut fields_only, 1)?;
        }
    }
    meter.adopt_tariff(&fields_only);
    Ok(value)
}

/// A terminal reason's payload, evaluated and its fields charged under
/// `ambyte-tariff/3`; the reason envelope is no event: the Ambyte oracle at `a448baf2`
/// (#1307) prices the payload's events on the failing path, so the runtime
/// reports that charge exactly (#1311; supersedes R3-F7 of #1268).
fn reason_payload(
    payload: &Expr,
    locals: &BTreeMap<&str, Value>,
    helpers: &BTreeMap<String, Helper>,
    meter: &mut Meter,
) -> Result<Value, Error> {
    let before = *meter;
    let value = expression(payload, locals, helpers, meter, 0)?;
    // The envelope is no event: the charge is the fields' alone, priced on
    // a copy whose steps and allocations are discarded.
    if let Expr::Record(fields) = payload {
        let mut fields_only = before;
        for (_, field) in fields {
            expression(field, locals, helpers, &mut fields_only, 1)?;
        }
        meter.adopt_tariff(&fields_only);
    }
    Ok(value)
}

fn address_value(value: &Value) -> Result<(NodeKey, TypeId), Error> {
    let id = |key| {
        bytes(field(value, key)?)?
            .try_into()
            .map_err(|_| Error::InvalidInput)
    };
    Ok((
        NodeKey {
            warp_id: WarpId(id("warpId")?),
            local_id: NodeId(id("nodeId")?),
        },
        TypeId(id("typeId")?),
    ))
}

/// The refusal a charge-only continuation's meter makes the frame report
/// once its walk passed a ceiling (echo#1285): the dimension it exceeded,
/// steps first when both were.
pub(super) fn continuation_refusal(meter: &Meter) -> Option<Error> {
    // A zero charge admits nothing new: it fails exactly when that
    // dimension's usage is already past its ceiling.
    let mut probe = *meter;
    probe
        .charge_steps(0)
        .err()
        .or_else(|| probe.allocate(0).err())
}
