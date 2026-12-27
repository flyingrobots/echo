// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Slot state held in an Echo graph (echo#1677).
//!
//! Layout, every id a domain-separated hash of a canonical label:
//! - one `slot` node per place ever written. Its attachment is the cell:
//!   a present flag, the snapshot the slot last changed at, the place's own
//!   encoding, and the value. A removed place keeps its node as a tombstone,
//!   because its version still decides conflicts;
//! - one `range` node per collection and one `children` node per owner,
//!   whose attachment is the snapshot the fact last changed at. An edge from
//!   each to a slot node records membership for exactly the present places;
//! - one `meta` node whose attachment is the committed snapshot.
//!
//! The kernel refuses owner chains deeper than [`MAX_OWNER_DEPTH`] before
//! anything is stored, so the stored cells always decode. A cell that still
//! does not decode is treated as absent and never panics.

use std::collections::BTreeSet;

use bytes::Bytes;

use super::{SlotCollection, SlotCommit, SlotPlace, SlotState, SupportKey, MAX_OWNER_DEPTH};
use crate::{
    make_edge_id, make_node_id, make_type_id, AtomPayload, AttachmentValue, EdgeRecord, GraphStore,
    NodeId, NodeRecord, WarpId,
};

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
}

fn encode_collection(out: &mut Vec<u8>, collection: &SlotCollection) {
    match collection.owner() {
        None => out.push(0),
        Some(owner) => {
            out.push(1);
            encode_place(out, owner);
        }
    }
    put(out, &collection.field);
}

fn encode_place(out: &mut Vec<u8>, place: &SlotPlace) {
    encode_collection(out, &place.collection);
    put(out, &place.key);
}

fn place_bytes(place: &SlotPlace) -> Vec<u8> {
    let mut out = Vec::new();
    encode_place(&mut out, place);
    out
}

fn collection_bytes(collection: &SlotCollection) -> Vec<u8> {
    let mut out = Vec::new();
    encode_collection(&mut out, collection);
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }

    fn u32(&mut self) -> Option<usize> {
        let bytes = <[u8; 4]>::try_from(self.take(4)?).ok()?;
        usize::try_from(u32::from_be_bytes(bytes)).ok()
    }

    fn chunk(&mut self) -> Option<Vec<u8>> {
        let len = self.u32()?;
        Some(self.take(len)?.to_vec())
    }

    fn collection(&mut self, depth: usize) -> Option<SlotCollection> {
        let flag = *self.take(1)?.first()?;
        let owner = match flag {
            0 => None,
            1 => Some(self.place(depth + 1)?),
            _ => return None,
        };
        let field = self.chunk()?;
        Some(match owner {
            None => SlotCollection::root(field),
            Some(owner) => SlotCollection::owned(owner, field),
        })
    }

    fn place(&mut self, depth: usize) -> Option<SlotPlace> {
        if depth > MAX_OWNER_DEPTH {
            return None;
        }
        let collection = self.collection(depth)?;
        Some(SlotPlace::new(collection, self.chunk()?))
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

fn slot_node(place: &SlotPlace) -> NodeId {
    make_node_id(&format!(
        "collections-slot/slot/{}",
        hex(&place_bytes(place))
    ))
}

fn range_node(collection: &SlotCollection) -> NodeId {
    make_node_id(&format!(
        "collections-slot/range/{}",
        hex(&collection_bytes(collection))
    ))
}

fn children_node(owner: &SlotPlace) -> NodeId {
    make_node_id(&format!(
        "collections-slot/children/{}",
        hex(&place_bytes(owner))
    ))
}

fn meta_node() -> NodeId {
    make_node_id("collections-slot/meta")
}

/// A cell: present flag, version, the place's encoding, then the value.
struct Cell {
    present: bool,
    version: u64,
    place: SlotPlace,
    value: Vec<u8>,
}

impl Cell {
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![u8::from(self.present)];
        out.extend_from_slice(&self.version.to_be_bytes());
        put(&mut out, &place_bytes(&self.place));
        out.extend_from_slice(&self.value);
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let present = match *reader.take(1)?.first()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let version = u64::from_be_bytes(<[u8; 8]>::try_from(reader.take(8)?).ok()?);
        let encoded = reader.chunk()?;
        let place = Reader(&encoded).place(0)?;
        Some(Self {
            present,
            version,
            place,
            value: reader.0.to_vec(),
        })
    }
}

/// Committed slot state stored as graph nodes, attachments and edges.
#[derive(Clone, Debug)]
pub struct GraphState {
    graph: GraphStore,
}

impl GraphState {
    /// An empty slot state in a new graph for `warp_id`.
    #[must_use]
    pub fn new(warp_id: WarpId) -> Self {
        Self {
            graph: GraphStore::new(warp_id),
        }
    }

    /// The graph that holds the state.
    #[must_use]
    pub const fn graph(&self) -> &GraphStore {
        &self.graph
    }

    fn atom(&self, node: &NodeId) -> Option<&[u8]> {
        match self.graph.node_attachment(node) {
            Some(AttachmentValue::Atom(payload)) => Some(payload.bytes.as_ref()),
            _ => None,
        }
    }

    fn cell(&self, place: &SlotPlace) -> Option<Cell> {
        Cell::decode(self.atom(&slot_node(place))?)
    }

    fn number(&self, node: &NodeId) -> u64 {
        self.atom(node)
            .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
            .map_or(0, u64::from_be_bytes)
    }

    fn write(&mut self, node: NodeId, label: &str, bytes: Vec<u8>) {
        self.graph.insert_node(
            node,
            NodeRecord {
                ty: make_type_id("collections-slot/node"),
            },
        );
        self.graph.set_node_attachment(
            node,
            Some(AttachmentValue::Atom(AtomPayload::new(
                make_type_id(label),
                Bytes::from(bytes),
            ))),
        );
    }

    fn ensure_node(&mut self, node: NodeId) {
        if self.graph.node(&node).is_none() {
            self.graph.insert_node(
                node,
                NodeRecord {
                    ty: make_type_id("collections-slot/node"),
                },
            );
        }
    }

    fn edge_id(kind: &str, from: &NodeId, to: &NodeId) -> crate::EdgeId {
        make_edge_id(&format!(
            "collections-slot/{kind}/{}/{}",
            hex(&from.0),
            hex(&to.0)
        ))
    }

    fn link(&mut self, kind: &str, from: NodeId, to: NodeId) {
        self.ensure_node(from);
        self.ensure_node(to);
        self.graph.insert_edge(
            from,
            EdgeRecord {
                id: Self::edge_id(kind, &from, &to),
                from,
                to,
                ty: make_type_id(&format!("collections-slot/{kind}")),
            },
        );
    }

    fn unlink(&mut self, kind: &str, from: NodeId, to: NodeId) {
        self.graph
            .delete_edge_exact(from, Self::edge_id(kind, &from, &to));
    }

    fn linked(&self, from: &NodeId) -> BTreeSet<SlotPlace> {
        self.graph
            .edges_from(from)
            .filter_map(|edge| self.atom(&edge.to))
            .filter_map(Cell::decode)
            .filter(|cell| cell.present)
            .map(|cell| cell.place)
            .collect()
    }
}

impl SlotState for GraphState {
    fn snapshot(&self) -> u64 {
        self.number(&meta_node())
    }

    fn value(&self, place: &SlotPlace) -> Option<Vec<u8>> {
        self.cell(place)
            .filter(|cell| cell.present)
            .map(|cell| cell.value)
    }

    fn version(&self, key: &SupportKey) -> u64 {
        match key {
            SupportKey::Slot(place) | SupportKey::Owner(place) => {
                self.cell(place).map_or(0, |cell| cell.version)
            }
            SupportKey::Range(collection) => self.number(&range_node(collection)),
            SupportKey::Children(owner) => self.number(&children_node(owner)),
        }
    }

    fn members(&self, collection: &SlotCollection) -> Vec<SlotPlace> {
        self.linked(&range_node(collection)).into_iter().collect()
    }

    fn children(&self, owner: &SlotPlace) -> Vec<SlotPlace> {
        self.linked(&children_node(owner)).into_iter().collect()
    }

    fn commit(&mut self, commit: &SlotCommit) {
        let version = commit.snapshot.to_be_bytes().to_vec();
        for (place, value) in &commit.values {
            let was_present = self.value(place).is_some();
            let cell = Cell {
                present: value.is_some(),
                version: commit.snapshot,
                place: place.clone(),
                value: value.clone().unwrap_or_default(),
            };
            let node = slot_node(place);
            self.write(node, "collections-slot/cell", cell.encode());
            let range = range_node(&place.collection);
            let owner = place.collection.owner().map(children_node);
            match (was_present, value.is_some()) {
                (false, true) => {
                    self.link("member", range, node);
                    if let Some(owner) = owner {
                        self.link("child", owner, node);
                    }
                }
                (true, false) => {
                    self.unlink("member", range, node);
                    if let Some(owner) = owner {
                        self.unlink("child", owner, node);
                    }
                }
                _ => {}
            }
        }
        for collection in &commit.ranges {
            self.write(
                range_node(collection),
                "collections-slot/version",
                version.clone(),
            );
        }
        for owner in &commit.children {
            self.write(
                children_node(owner),
                "collections-slot/version",
                version.clone(),
            );
        }
        self.write(meta_node(), "collections-slot/snapshot", version);
    }
}

impl GraphState {
    /// Visit each physical edge before deciding whether it is a member.
    pub(super) fn scan_edges(
        &self,
        collection: &SlotCollection,
        mut visit: impl FnMut(Option<SlotPlace>) -> Result<(), super::traversal::Failure>,
    ) -> Result<(), super::traversal::Failure> {
        use super::traversal::Failure;
        for edge in self.graph.edges_from(&range_node(collection)) {
            if edge.ty != make_type_id("collections-slot/member") {
                visit(None)?;
                continue;
            }
            let cell = self
                .atom(&edge.to)
                .and_then(Cell::decode)
                .ok_or(Failure::Incomplete)?;
            if !cell.present
                || &cell.place.collection != collection
                || slot_node(&cell.place) != edge.to
            {
                return Err(Failure::Incomplete);
            }
            visit(Some(cell.place))?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn link_unrelated_for_test(&mut self, owner: &SlotPlace, target: &SlotPlace) {
        self.link("other", children_node(owner), slot_node(target));
    }

    pub(super) fn count_children(
        &self,
        place: &SlotPlace,
        remaining: &mut u64,
    ) -> Result<u64, super::traversal::Failure> {
        use super::traversal::Failure;
        let mut count = 0_u64;
        for edge in self.graph.edges_from(&children_node(place)) {
            *remaining = remaining.checked_sub(1).ok_or(Failure::LocalFence)?;
            if edge.ty != make_type_id("collections-slot/child") {
                continue;
            }
            count = count.checked_add(1).ok_or(Failure::Incomplete)?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod traversal_metering {
    use super::*;
    use crate::collections_slot::traversal::Failure;
    #[test]
    fn unrelated_physical_edge_is_visible_to_the_meter() {
        let mut graph = GraphState::new(crate::make_warp_id("meter"));
        let c = SlotCollection::root(vec![1]);
        graph.link("other", range_node(&c), make_node_id("excluded"));
        let mut seen = 0;
        let result = graph.scan_edges(&c, |edge| {
            assert!(edge.is_none());
            seen += 1;
            Err(Failure::LocalFence)
        });
        assert_eq!(result, Err(Failure::LocalFence));
        assert_eq!(seen, 1);
    }
}
