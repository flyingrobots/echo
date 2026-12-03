// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The charge-only continuation's graph reads conform to the recording
//! reads they stand for (echo#1263): for the same frontier, law and key, the
//! peek delivers what the recording read delivers and refuses what it
//! refuses. The oracle is the recording read itself (`record_graph_range`,
//! `record_material`), which the specified semantics charge.
#![allow(clippy::unwrap_used, clippy::panic, reason = "test code fails loudly")]
use super::super::{EffectFootprintLaw, EffectFrameError, EffectRangeReadSession};
use crate::edict_pure::{evaluate::Meter, EvaluationLimits};
use crate::edict_read::Outgoing;
use crate::{
    make_node_id, make_type_id, make_warp_id, EchoOperationBudgetV1, GraphStore, NodeKey,
    NodeRecord, OutgoingEdgeRange, TypeId, WorldlineFrontier, WorldlineId, WorldlineState,
};
use std::collections::BTreeSet;

fn node_type() -> TypeId {
    make_type_id("peek-node")
}

fn edge_type() -> TypeId {
    make_type_id("peek-edge")
}

fn frontier() -> (WorldlineFrontier, NodeKey) {
    let mut store = GraphStore::default();
    let root = make_node_id("root");
    store.insert_node(root, NodeRecord { ty: node_type() });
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

fn session(frontier: &WorldlineFrontier) -> EffectRangeReadSession<'_> {
    let mut session = EffectRangeReadSession::new(
        frontier,
        &[edge_type()],
        8,
        EchoOperationBudgetV1::new(10_000, 1 << 20, 0),
    );
    session.law = Some(EffectFootprintLaw {
        nodes: BTreeSet::from([node_type()]),
        atoms: BTreeSet::new(),
        portals: BTreeSet::from([node_type()]),
        ranges: BTreeSet::from([edge_type()]),
        max_reads: 64,
        max_range_edges: 8,
        write_nodes: BTreeSet::new(),
        write_edges: BTreeSet::new(),
        max_writes: 0,
    });
    session
}

fn meter() -> Meter {
    Meter::new(EvaluationLimits {
        max_package_bytes: 1 << 20,
        max_input_bytes: 1 << 20,
        max_steps: 1 << 20,
        max_allocated_bytes: 1 << 24,
        max_output_bytes: 1 << 20,
    })
}

/// A key in a warp no portal reaches from the root.
fn unreachable(root: NodeKey) -> NodeKey {
    NodeKey {
        warp_id: make_warp_id("unregistered"),
        ..root
    }
}

#[test]
fn a_peeked_range_in_an_unreachable_warp_is_refused_as_the_recording_read_is() {
    let (frontier, root) = frontier();
    let range = OutgoingEdgeRange {
        source: unreachable(root),
        edge_type: edge_type(),
    };
    let recorded = session(&frontier)
        .record_graph_range(range, node_type(), 8, &mut meter())
        .err();
    let peeked = session(&frontier)
        .peek_graph_range(range, node_type(), 8)
        .err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    assert_eq!(peeked, recorded);
}

#[test]
fn a_peeked_node_in_an_unreachable_warp_is_refused_as_the_recording_read_is() {
    let (frontier, root) = frontier();
    let key = unreachable(root);
    let recorded = session(&frontier)
        .record_material(key, node_type(), 64, &mut meter())
        .err();
    let peeked = session(&frontier).peek_material(key, node_type(), 64).err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    assert_eq!(peeked, recorded);
}

#[test]
fn a_peeked_range_in_the_root_warp_delivers_what_the_recording_read_delivers() {
    let (frontier, root) = frontier();
    let range = OutgoingEdgeRange {
        source: root,
        edge_type: edge_type(),
    };
    let recorded = session(&frontier)
        .record_graph_range(range, node_type(), 8, &mut meter())
        .unwrap();
    let peeked = session(&frontier)
        .peek_graph_range(range, node_type(), 8)
        .unwrap();
    let (
        Outgoing::Edges {
            inspected: a,
            edges: x,
        },
        Outgoing::Edges {
            inspected: b,
            edges: y,
        },
    ) = (peeked, recorded)
    else {
        panic!("both deliver the bucket");
    };
    assert_eq!((a, x), (b, y));
}

fn atom_type() -> TypeId {
    make_type_id("peek-atom")
}

/// The root node carries an atom of [`atom_type`].
fn frontier_with_atom() -> (WorldlineFrontier, NodeKey) {
    let mut store = GraphStore::default();
    let root = make_node_id("root");
    store.insert_node(root, NodeRecord { ty: node_type() });
    store.set_node_attachment(
        root,
        Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
            atom_type(),
            bytes::Bytes::from_static(&[1, 2, 3]),
        ))),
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

#[test]
fn a_peeked_atom_of_a_type_the_law_forbids_is_refused_as_the_recording_read_is() {
    // The law of `session` permits no atom type (F5 of #1268).
    let (frontier, root) = frontier_with_atom();
    let recorded = session(&frontier)
        .record_typed_atom(root, node_type(), atom_type(), 64, &mut meter())
        .err();
    let peeked = session(&frontier)
        .peek_typed_atom(root, Some(node_type()), atom_type(), 64)
        .err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    assert_eq!(peeked, recorded);
}

#[test]
fn a_peeked_atom_in_an_unreachable_warp_is_refused_as_the_recording_read_is() {
    let (frontier, root) = frontier_with_atom();
    let key = unreachable(root);
    let recorded = session(&frontier)
        .record_typed_atom(key, node_type(), atom_type(), 64, &mut meter())
        .err();
    let peeked = session(&frontier)
        .peek_typed_atom(key, Some(node_type()), atom_type(), 64)
        .err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    assert_eq!(peeked, recorded);
}

#[test]
fn a_peeked_atom_the_law_permits_delivers_what_the_recording_read_delivers() {
    let (frontier, root) = frontier_with_atom();
    let permitted = |frontier| {
        let mut session = session(frontier);
        if let Some(law) = session.law.as_mut() {
            law.atoms.insert(atom_type());
        }
        session
    };
    let mut recording = permitted(&frontier);
    let recorded = recording
        .record_typed_atom(root, node_type(), atom_type(), 64, &mut meter())
        .unwrap()
        .unwrap()
        .to_vec();
    let peeking = permitted(&frontier);
    let peeked = peeking
        .peek_typed_atom(root, Some(node_type()), atom_type(), 64)
        .unwrap()
        .unwrap()
        .to_vec();
    assert_eq!(peeked, recorded);
}
