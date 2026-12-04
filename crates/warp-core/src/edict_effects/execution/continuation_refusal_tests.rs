// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! A frame whose charge-only continuation passes a ceiling refuses with the
//! dimension it passed (echo#1285, the `malformed-buffer` row of
//! jedit#448/#452). Each case runs a whole program through an executor: a
//! typed atom read of a node with no atom fails with an authored
//! obstruction, and the events after it allocate past the frame's
//! allocation ceiling without passing its step ceiling. Both the copying
//! (recording) executor and the shared-read one used in the Tick are run,
//! for the rest of a block (`charge_independent`) and for the remaining
//! rounds of a loop (`charge_rounds`).
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]
use super::{Binding, CostSchedule, Instruction, Prepared, Program};
use crate::edict_effects::{
    EffectFootprintLaw, EffectFrameError, EffectGraphSchema, EffectRangeReadSession, NodeAperture,
    RecordedNodeAccess, TypedNodeRead,
};
use crate::edict_pure::{
    evaluate::Meter,
    model::{Expr, RuntimeType},
    EvaluationError, EvaluationLimits,
};
use crate::{
    make_node_id, make_type_id, EchoOperationBudgetV1, GraphStore, NodeKey, NodeRecord,
    WorldlineFrontier, WorldlineId, WorldlineState,
};
use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
use std::collections::{BTreeMap, BTreeSet};

/// The frame's allocation ceiling: the real evaluation up to the failed
/// read fits under it, and one `BIG` constant does not.
const CEILING: u64 = 16_384;
const BIG: usize = 65_536;

fn frontier() -> (WorldlineFrontier, NodeKey) {
    let mut store = GraphStore::default();
    let root = make_node_id("root");
    store.insert_node(
        root,
        NodeRecord {
            ty: make_type_id("node"),
        },
    );
    let key = NodeKey {
        warp_id: store.warp_id(),
        local_id: root,
    };
    let state = WorldlineState::from_root_store(store, root).unwrap();
    (
        WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
        key,
    )
}

fn limits() -> EvaluationLimits {
    EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: CEILING,
        max_output_bytes: 1 << 20,
    }
}

fn binding(name: &str, ty: RuntimeType, value: Expr) -> Binding {
    Binding {
        name: name.into(),
        ty,
        value,
    }
}

/// A typed atom read of `node`, which has no atom: it fails with the
/// authored obstruction `missing`.
fn failing_read(node: NodeKey) -> Instruction {
    let id = |bytes: [u8; 32]| Expr::constant(Value::Bytes(bytes.to_vec()));
    let address = Expr::Record(vec![
        ("nodeId".into(), id(node.local_id.0)),
        ("typeId".into(), id(make_type_id("atom").0)),
        ("warpId".into(), id(node.warp_id.0)),
    ]);
    let failures = [
        "echo.atom-missing/v1",
        "echo.atom-required/v1",
        "echo.atom-type-mismatch/v1",
        "echo.atom-byte-bound-exceeded/v1",
    ]
    .map(|tag| {
        (
            tag.to_owned(),
            super::Arm {
                name: "missing".to_owned(),
                payload: None,
            },
        )
    });
    Instruction::Read {
        binding: binding("read", RuntimeType::Bytes { min: 0, max: 64 }, address),
        failures: BTreeMap::from(failures),
        max_bytes: 64,
    }
}

/// An independent binding of `size` constant bytes.
fn constant_bytes(name: &str, size: usize) -> Instruction {
    Instruction::Let(binding(
        name,
        RuntimeType::Bytes {
            min: 0,
            max: size as u64,
        },
        Expr::constant(Value::Bytes(vec![0; size])),
    ))
}

fn program(schedule: CostSchedule, instructions: Vec<Instruction>) -> Program {
    Program {
        prepared: std::sync::Arc::new(Prepared {
            input: RuntimeType::Bool,
            output: RuntimeType::Bool,
            basis: None,
            constraints: Vec::new(),
            instructions,
            helpers: BTreeMap::new(),
            result: Expr::constant(Value::Bool(true)),
            graph_reads: None,
            schedule,
        }),
        limits: limits(),
    }
}

fn run(program: &Program, node: NodeKey, frontier: &WorldlineFrontier) -> EffectFrameError {
    let mut session = EffectRangeReadSession::new(
        frontier,
        &[],
        0,
        EchoOperationBudgetV1::new(1 << 20, 1 << 20, 0),
    );
    session.law = Some(EffectFootprintLaw {
        nodes: BTreeSet::from([make_type_id("node")]),
        atoms: BTreeSet::from([make_type_id("atom")]),
        portals: BTreeSet::new(),
        ranges: BTreeSet::new(),
        max_reads: 64,
        max_range_edges: 0,
        write_nodes: BTreeSet::new(),
        write_edges: BTreeSet::new(),
        max_writes: 0,
    });
    let aperture = [TypedNodeRead {
        node,
        absent_node_type: make_type_id("node"),
    }];
    let mut access = RecordedNodeAccess {
        reads: &mut session,
        aperture: NodeAperture::Typed(&aperture),
    };
    let schema = Value::Map(vec![
        (Value::Text("edge_types".into()), Value::Map(Vec::new())),
        (Value::Text("node_types".into()), Value::Map(Vec::new())),
    ]);
    let schema = EffectGraphSchema::from_canonical_bytes(&encode(&schema).unwrap()).unwrap();
    let mut meter = Meter::new(limits());
    program
        .run(
            Value::Bool(true),
            &mut access,
            &schema,
            &mut meter,
            &mut Vec::new(),
        )
        .err()
        .unwrap()
}

const SCHEDULES: [CostSchedule; 2] = [CostSchedule::Copying, CostSchedule::SharedReads];

#[test]
fn the_obstruction_stands_when_the_continuation_fits() {
    // The control: the same failure, with the events after it under both
    // ceilings, is the authored obstruction.
    let (frontier, node) = frontier();
    for schedule in SCHEDULES {
        let program = program(
            schedule,
            vec![failing_read(node), constant_bytes("small", 8)],
        );
        let error = run(&program, node, &frontier);
        assert!(
            matches!(&error, EffectFrameError::AuthoredObstruction { reason_kind, .. } if reason_kind == "missing"),
            "{schedule:?}: {error:?}"
        );
    }
}

#[test]
fn a_continuation_past_the_allocation_ceiling_refuses_with_allocation() {
    let (frontier, node) = frontier();
    for schedule in SCHEDULES {
        let program = program(
            schedule,
            vec![failing_read(node), constant_bytes("big", BIG)],
        );
        assert_eq!(
            run(&program, node, &frontier),
            EffectFrameError::from(EvaluationError::AllocationBudgetExceeded),
            "{schedule:?}"
        );
    }
}

#[test]
fn remaining_rounds_past_the_allocation_ceiling_refuse_with_allocation() {
    // Each round's rest fits (one `CEILING / 2` binding); the rounds left
    // after the first failure together pass the ceiling.
    let (frontier, node) = frontier();
    let half = usize::try_from(CEILING / 2).unwrap();
    for schedule in SCHEDULES {
        let program = program(
            schedule,
            vec![Instruction::For {
                binder: "item".into(),
                item: RuntimeType::Bool,
                iterable: Expr::List((0..8).map(|_| Expr::constant(Value::Bool(true))).collect()),
                bound: 8,
                body: vec![failing_read(node), constant_bytes("half", half)],
            }],
        );
        assert_eq!(
            run(&program, node, &frontier),
            EffectFrameError::from(EvaluationError::AllocationBudgetExceeded),
            "{schedule:?}"
        );
    }
}
