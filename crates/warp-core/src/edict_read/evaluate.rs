// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
use super::{
    graph::{self, Session, Usage},
    model::{Instruction, Program, ReadInstruction, ReadKind},
    GraphReadObstruction, NodeAtomAccess, ReadError, ReadObstruction, ReadResult,
};
use crate::edict_pure::{
    evaluate::{expression, predicate, validate, Meter, VALUE_CELL_BYTES},
    values::{bytes, exact_fields, field},
    EvaluationError as Error,
};
use crate::{NodeId, NodeKey, TypeId, WarpId};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::collections::BTreeMap;

pub(super) fn run<A: NodeAtomAccess>(
    program: &Program,
    input: Value,
    access: &mut A,
) -> Result<ReadResult, A::Error> {
    run_component(
        program,
        input,
        access,
        &mut Meter::new(program.limits.evaluation),
    )
}

pub(super) fn run_with_meter<A: NodeAtomAccess>(
    program: &Program,
    input: Value,
    access: &mut A,
    meter: &mut Meter,
) -> Result<ReadResult, A::Error> {
    meter.with_component(program.limits.evaluation, |meter| {
        run_component(program, input, access, meter)
    })
}

/// The one read core of `compiler-produced-bounded-read/v1`: every package
/// the read decoder accepts is of that kind, so every entry point runs it under
/// that kind's meter, restored to the caller's selection afterwards (C011).
pub(super) fn run_component<A: NodeAtomAccess>(
    program: &Program,
    input: Value,
    access: &mut A,
    meter: &mut Meter,
) -> Result<ReadResult, A::Error> {
    meter.with_bounded_read(|meter| run_body(program, input, access, meter))
}

/// The authored application-basis selection: the package's basis
/// expression over the validated input, which must be exactly 32 bytes
/// (ruling C016 N10). The read core and `select_application_basis` both use
/// it, so admission, recovery and evaluation select one value.
fn select_basis(
    program: &Program,
    locals: &BTreeMap<&str, Value>,
    meter: &mut Meter,
) -> Result<[u8; 32], Error> {
    let application_basis = expression(&program.basis, locals, &program.helpers, meter, 0)?;
    bytes(&application_basis)?
        .try_into()
        .map_err(|_| Error::InvalidInput)
}

/// Selects the application basis of `input` without running the program.
pub(super) fn selected_basis(program: &Program, input: Value) -> Result<[u8; 32], Error> {
    let mut meter = Meter::new(program.limits.evaluation);
    validate(&input, &program.input_type, &mut meter, 0).map_err(|error| {
        if error == Error::InvalidArtifact {
            Error::InvalidInput
        } else {
            error
        }
    })?;
    let locals = BTreeMap::from([(program.input_id.as_str(), input)]);
    select_basis(program, &locals, &mut meter)
}

/// Steps 2 to 5 of ruling C016 N10 rule 4 over a decoded program: validate
/// the installed input type, select the basis, compare it with `claimed`,
/// then evaluate the authored input predicates, in that order.
pub(super) fn admit_input(
    program: &Program,
    input: Value,
    claimed: &[u8; 32],
) -> Result<InputAdmission, Error> {
    let mut meter = Meter::new(program.limits.evaluation);
    validate(&input, &program.input_type, &mut meter, 0).map_err(|error| {
        if error == Error::InvalidArtifact {
            Error::InvalidInput
        } else {
            error
        }
    })?;
    let locals = BTreeMap::from([(program.input_id.as_str(), input)]);
    if select_basis(program, &locals, &mut meter)? != *claimed {
        return Ok(InputAdmission::Stale);
    }
    for (coordinate, constraint) in &program.constraints {
        if !predicate(constraint, &locals, &program.helpers, &mut meter, 0)? {
            return Ok(InputAdmission::PredicateFalse(coordinate.clone()));
        }
    }
    Ok(InputAdmission::Admitted)
}

/// The verdict of the shared input check when no step refuses the input as
/// malformed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InputAdmission {
    /// The selection equals the claimed basis and every predicate holds.
    Admitted,
    /// A valid selection unequal to the claimed basis.
    Stale,
    /// The authored input predicate at this coordinate is false.
    PredicateFalse(String),
}

pub(super) fn run_body<A: NodeAtomAccess>(
    program: &Program,
    input: Value,
    view: &mut A,
    meter: &mut Meter,
) -> Result<ReadResult, A::Error> {
    validate(&input, &program.input_type, meter, 0).map_err(|error| {
        if error == Error::InvalidArtifact {
            Error::InvalidInput
        } else {
            error
        }
    })?;
    meter.charge(&input, 0)?;
    let mut locals = BTreeMap::from([(program.input_id.as_str(), input)]);
    let helpers = &program.helpers;
    let application_basis = select_basis(program, &locals, meter)?;
    for (coordinate, constraint) in &program.constraints {
        if !predicate(constraint, &locals, helpers, meter, 0)? {
            return Err(Error::InputConstraintFailed(coordinate.clone()).into());
        }
    }
    let mut usage = Usage::default();
    for instruction in &program.instructions {
        meter.step(0)?;
        match instruction {
            Instruction::Read(read) => {
                let input = expression(&read.input, &locals, helpers, meter, 0)?;
                let value = match &read.kind {
                    ReadKind::NodeAtom { max_bytes } => {
                        node_atom(program, read, *max_bytes, &input, view, meter, &mut usage)?
                    }
                    kind => {
                        let mut session = Session {
                            graph: program.graph.as_ref().ok_or(Error::InvalidArtifact)?,
                            helpers,
                            view: &mut *view,
                            meter: &mut *meter,
                            usage: &mut usage,
                            limits: &program.limits,
                            shared: false,
                        };
                        let outcome = if let ReadKind::Closure(shape) = kind {
                            graph::closure(shape, &input, &mut session)?
                        } else if let ReadKind::OutgoingEdges { max_edges } = kind {
                            graph::edges(*max_edges, &input, &mut session)?
                        } else {
                            return Err(Error::InvalidArtifact.into());
                        };
                        outcome.map_err(|cause| graph_obstructed(read, cause))?
                    }
                };
                validate(&value, &read.ty, meter, 0)?;
                locals.insert(read.binding.as_str(), value);
            }
            Instruction::Let { binding, ty, value } => {
                let value = expression(value, &locals, helpers, meter, 0)?;
                validate(&value, ty, meter, 0)?;
                locals.insert(binding.as_str(), value);
            }
            Instruction::Require {
                predicate: condition,
                obstruction,
            } => {
                let held = predicate(condition, &locals, helpers, meter, 0)?;
                view.requirement(condition, held);
                if !held {
                    return Err(ReadError::Obstructed {
                        coordinate: obstruction.clone(),
                        cause: ReadObstruction::Guard,
                    }
                    .into());
                }
            }
        }
    }
    let value = expression(&program.result, &locals, helpers, meter, 0)?;
    validate(&value, &program.output_type, meter, 0)?;
    meter.charge(&value, 0)?;
    let output = encode(&value).map_err(|_| Error::InvalidArtifact)?;
    if output.len() as u64 > program.limits.evaluation.max_output_bytes {
        return Err(Error::OutputBudgetExceeded.into());
    }
    let (steps, allocated_bytes) = meter.usage();
    Ok(ReadResult {
        output,
        basis: view.basis(),
        application_basis,
        steps,
        allocated_bytes,
        reads: usage.reads,
        read_bytes: usage.read_bytes,
        edge_scans: usage.edge_scans,
    })
}

fn address_value(value: &Value) -> Result<(NodeKey, TypeId), Error> {
    exact_fields(value, &["nodeId", "typeId", "warpId"])?;
    let id = |key| -> Result<[u8; 32], Error> {
        bytes(field(value, key)?)?
            .try_into()
            .map_err(|_| Error::InvalidArtifact)
    };
    Ok((
        NodeKey {
            warp_id: WarpId(id("warpId")?),
            local_id: NodeId(id("nodeId")?),
        },
        TypeId(id("typeId")?),
    ))
}

fn obstructed(read: &ReadInstruction, cause: ReadObstruction) -> ReadError {
    let tag = match cause {
        ReadObstruction::Missing => "echo.atom-missing/v1",
        ReadObstruction::AtomRequired => "echo.atom-required/v1",
        ReadObstruction::TypeMismatch => "echo.atom-type-mismatch/v1",
        ReadObstruction::AtomTooLarge => "echo.atom-byte-bound-exceeded/v1",
        ReadObstruction::Guard => return Error::InvalidArtifact.into(),
    };
    read.arms.get(tag).map_or_else(
        || Error::InvalidArtifact.into(),
        |coordinate| ReadError::Obstructed {
            coordinate: coordinate.clone(),
            cause,
        },
    )
}

fn graph_obstructed(read: &ReadInstruction, cause: GraphReadObstruction) -> ReadError {
    read.arms.get(cause.runtime_tag()).map_or_else(
        || Error::InvalidArtifact.into(),
        |coordinate| ReadError::GraphObstructed {
            coordinate: coordinate.clone(),
            cause,
        },
    )
}

fn node_atom<A: NodeAtomAccess>(
    program: &Program,
    read: &ReadInstruction,
    max_bytes: u64,
    address: &Value,
    view: &mut A,
    meter: &mut Meter,
    usage: &mut Usage,
) -> Result<Value, A::Error> {
    let (node, expected_type) = address_value(address)?;
    if !view.contains(node) {
        return Err(ReadError::OutsideAperture(node).into());
    }
    usage.attempt(&program.limits)?;
    let bytes = view
        .atom(node, expected_type, max_bytes, meter)?
        .map_err(|cause| obstructed(read, cause))?;
    let count = bytes.len() as u64;
    usage.deliver(count, &program.limits)?;
    // Charge deterministic I/O work and storage BEFORE copying atom bytes.
    meter.charge_delivered_bytes(count)?;
    meter.allocate(
        VALUE_CELL_BYTES
            .checked_add(count)
            .ok_or(Error::AllocationBudgetExceeded)?,
    )?;
    Ok(meter.copy_precharged_read_bytes(bytes)?)
}
