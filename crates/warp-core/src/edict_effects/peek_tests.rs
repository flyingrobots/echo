// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The charge-only continuation's reads conform to the recording reads they
//! stand for (echo#1263): for the same frontier, law and key, the peek
//! delivers what the recording read delivers and refuses what it refuses,
//! including past the law's `max_reads` and the session's budget (R3-F2 of
//! #1268). The oracle is the recording read itself, which the specified
//! semantics charge.
#![allow(clippy::unwrap_used, clippy::panic, reason = "test code fails loudly")]
use super::super::node_reads::PeekedNodeAccess;
use super::super::{EffectFootprintLaw, EffectFrameError, EffectRangeReadSession};
use crate::edict_pure::{evaluate::Meter, EvaluationLimits};
use crate::edict_read::{NodeAtomAccess, Outgoing};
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
    session.law = Some(session_law());
    session
}

fn session_law() -> EffectFootprintLaw {
    EffectFootprintLaw {
        nodes: BTreeSet::from([node_type()]),
        atoms: BTreeSet::new(),
        portals: BTreeSet::from([node_type()]),
        ranges: BTreeSet::from([edge_type()]),
        max_reads: 64,
        max_range_edges: 8,
        write_nodes: BTreeSet::new(),
        write_edges: BTreeSet::new(),
        max_writes: 0,
    }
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

/// The continuation's access over `session`, with the typed aperture
/// `aperture`.
fn peek<'a, 'f>(
    session: &'a mut EffectRangeReadSession<'f>,
    aperture: &'a [super::super::TypedNodeRead],
) -> PeekedNodeAccess<'a, 'f> {
    super::super::RecordedNodeAccess {
        reads: session,
        aperture: super::super::NodeAperture::Typed(aperture),
    }
    .peek()
}

/// A typed aperture over `nodes`, each absent as [`node_type`].
fn aperture(nodes: &[NodeKey]) -> Vec<super::super::TypedNodeRead> {
    nodes
        .iter()
        .map(|&node| super::super::TypedNodeRead {
            node,
            absent_node_type: node_type(),
        })
        .collect()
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
    let peeked = peek(&mut session(&frontier), &[])
        .outgoing(range, Some(node_type()), 8, &mut meter())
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
    let peeked = peek(&mut session(&frontier), &[])
        .material(key, Some(node_type()), 64, &mut meter())
        .err();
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
    let peeked = peek(&mut session(&frontier), &[])
        .outgoing(range, Some(node_type()), 8, &mut meter())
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
    let peeked = peek(&mut session(&frontier), &aperture(&[root]))
        .atom(root, atom_type(), 64, &mut meter())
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
    let peeked = peek(&mut session(&frontier), &aperture(&[key]))
        .atom(key, atom_type(), 64, &mut meter())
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
    let mut peeking = permitted(&frontier);
    let peeked = peek(&mut peeking, &aperture(&[root]))
        .atom(root, atom_type(), 64, &mut meter())
        .unwrap()
        .unwrap()
        .to_vec();
    assert_eq!(peeked, recorded);
}

/// Two more nodes of [`node_type`] beside the root, and a typed aperture over
/// all three.
fn three_nodes() -> (WorldlineFrontier, [NodeKey; 3]) {
    let mut store = GraphStore::default();
    let ids = [make_node_id("root"), make_node_id("b"), make_node_id("c")];
    for id in ids {
        store.insert_node(id, NodeRecord { ty: node_type() });
    }
    let warp_id = store.warp_id();
    let state = WorldlineState::from_root_store(store, ids[0]).unwrap();
    let mut keys = ids.map(|local_id| NodeKey { warp_id, local_id });
    keys.sort_unstable();
    (
        WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
        keys,
    )
}

#[test]
fn a_continuations_reads_count_toward_the_laws_max_reads() {
    // R3-F2 of #1268. Oracle: the recording reads themselves. Under
    // `max_reads = 2` the first node read retains two authorizations (the
    // node and its alpha slot), so the recording read of a second node is
    // refused; the continuation's read of it must be refused too.
    let (frontier, keys) = three_nodes();
    let aperture = aperture(&keys);
    let limited = |frontier| {
        let mut session = session(frontier);
        session.law.as_mut().unwrap().max_reads = 2;
        session
    };
    let mut recording = limited(&frontier);
    let mut access = super::super::RecordedNodeAccess {
        reads: &mut recording,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    assert!(access.material(keys[1], None, 64, &mut meter()).is_ok());
    let recorded = access.material(keys[2], None, 64, &mut meter()).err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    let mut fresh = limited(&frontier);
    let access = super::super::RecordedNodeAccess {
        reads: &mut fresh,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    let mut peek = access.peek();
    let first = peek.material(keys[1], None, 64, &mut meter()).err();
    assert!(first.is_none(), "{first:?}");
    let peeked = peek.material(keys[2], None, 64, &mut meter()).err();
    assert_eq!(peeked, recorded);
}

#[test]
fn a_continuations_reads_count_toward_the_session_read_budget() {
    // R3-F2 of #1268. The session's delegated read bytes admit one node
    // read (128) and refuse a second; the continuation's second read
    // is refused as the recording read is.
    let (frontier, keys) = three_nodes();
    let aperture = aperture(&keys);
    let limited = |frontier| {
        let mut session = EffectRangeReadSession::new(
            frontier,
            &[edge_type()],
            8,
            EchoOperationBudgetV1::new(10_000, 200, 0),
        );
        session.law = Some(session_law());
        session
    };
    let mut recording = limited(&frontier);
    let mut access = super::super::RecordedNodeAccess {
        reads: &mut recording,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    let first = access.material(keys[1], None, 64, &mut meter()).err();
    assert!(first.is_none(), "{first:?}");
    let recorded = access.material(keys[2], None, 64, &mut meter()).err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    let mut fresh = limited(&frontier);
    let access = super::super::RecordedNodeAccess {
        reads: &mut fresh,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    let mut peek = access.peek();
    let first = peek.material(keys[1], None, 64, &mut meter()).err();
    assert!(first.is_none(), "{first:?}");
    let peeked = peek.material(keys[2], None, 64, &mut meter()).err();
    assert_eq!(peeked, recorded);
}

#[test]
fn a_continuations_atom_reads_count_toward_the_laws_max_reads() {
    // R3-F2 of #1268, for the typed atom read (F5). Under `max_reads = 2`
    // the first atom read retains the node and its alpha slot, so the
    // recording read of a second node is refused, and the continuation's.
    let (frontier, keys) = three_nodes();
    let aperture = aperture(&keys);
    let limited = |frontier| {
        let mut session = session(frontier);
        let law = session.law.as_mut().unwrap();
        law.max_reads = 2;
        law.atoms.insert(atom_type());
        session
    };
    let mut recording = limited(&frontier);
    let mut access = super::super::RecordedNodeAccess {
        reads: &mut recording,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    assert!(access.atom(keys[1], atom_type(), 64, &mut meter()).is_ok());
    let recorded = access.atom(keys[2], atom_type(), 64, &mut meter()).err();
    assert!(
        matches!(recorded, Some(EffectFrameError::Read(_))),
        "{recorded:?}"
    );
    let mut fresh = limited(&frontier);
    let access = super::super::RecordedNodeAccess {
        reads: &mut fresh,
        aperture: super::super::NodeAperture::Typed(&aperture),
    };
    let mut peek = access.peek();
    assert!(peek.atom(keys[1], atom_type(), 64, &mut meter()).is_ok());
    let peeked = peek.atom(keys[2], atom_type(), 64, &mut meter()).err();
    assert_eq!(peeked, recorded);
}
